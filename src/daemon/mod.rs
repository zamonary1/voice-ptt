pub mod asr;
pub mod input;
pub mod output;
pub mod recorder;

use anyhow::{bail, Context, Result};
use std::collections::HashSet;
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::mpsc as std_mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::config::{Config, Trigger};
use crate::ipc::{self, Status};
use crate::models;

pub enum Command {
    Reload,
    PttDown(String),
    PttUp(String),
    Capture(std_mpsc::Sender<Result<String>>),
    Type(String, std_mpsc::Sender<Result<()>>),
    TestAsr(PathBuf, std_mpsc::Sender<Result<String>>),
    TestMic(std_mpsc::Sender<Result<String>>),
    Config(std_mpsc::Sender<Result<Config>>),
    SetConfig(Config, std_mpsc::Sender<Result<()>>),
    Models(std_mpsc::Sender<Vec<crate::ipc::ModelInfo>>),
    Devices(std_mpsc::Sender<Vec<String>>),
    DownloadModel(String, std_mpsc::Sender<Result<()>>),
    Shutdown,
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum State {
    Idle,
    Recording,
    Transcribing,
}

impl State {
    fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Recording => "recording",
            Self::Transcribing => "transcribing",
        }
    }
}

struct Daemon {
    cfg: Config,
    triggers: Vec<Trigger>,
    input: input::EvdevHandle,
    recorder: recorder::RecorderHandle,
    asr: asr::AsrHandle,
    output: Box<dyn output::TextOutput>,
    status: Arc<Mutex<Status>>,
    state: State,
    pressed: HashSet<String>,
    capture: Option<std_mpsc::Sender<Result<String>>>,
    capture_deadline: Option<Instant>,
    capture_held: HashSet<Trigger>,
    capture_order: Vec<Trigger>,
    config_mtime: Option<std::time::SystemTime>,
    started: Instant,
}

pub fn run() -> Result<()> {
    init_tracing();
    let _lock = lock_instance()?;
    let cfg = Config::load()?;
    let triggers = cfg.triggers()?;

    let (input_tx, input_rx) = crossbeam_channel::unbounded();
    let (command_tx, command_rx) = crossbeam_channel::unbounded();

    let status = Arc::new(Mutex::new(Status {
        state: State::Idle.as_str().into(),
        backend: "evdev".into(),
        model: cfg.model.id.clone(),
        ..Default::default()
    }));

    let _server = ipc::Server::start(command_tx.clone(), status.clone())?;
    let input = input::EvdevHandle::spawn(triggers.clone(), input_tx)?;
    let recorder = recorder::RecorderHandle::spawn(cfg.audio.clone())?;

    let model_dir = models::resolve(&cfg.model)?;
    let preprocessor = models::ensure_preprocessor()?;
    let asr = asr::AsrHandle::spawn(model_dir, preprocessor, cfg.model.threads)?;
    let (output, output_name) = create_output(&cfg);

    {
        let mut guard = status.lock().unwrap();
        guard.output = output_name;
    }

    let mut daemon = Daemon {
        cfg,
        triggers,
        input,
        recorder,
        asr,
        output,
        status: status.clone(),
        state: State::Idle,
        pressed: HashSet::new(),
        capture: None,
        capture_deadline: None,
        capture_held: HashSet::new(),
        capture_order: Vec::new(),
        config_mtime: config_mtime(),
        started: Instant::now(),
    };

    tracing::info!("демон запущен, триггеры: {:?}", daemon.triggers);
    let tick = crossbeam_channel::tick(Duration::from_millis(500));

    loop {
        crossbeam_channel::select! {
            recv(input_rx) -> message => {
                if let Ok(event) = message {
                    daemon.on_input(event);
                }
            }
            recv(command_rx) -> message => {
                match message {
                    Ok(Command::Shutdown) => break,
                    Ok(command) => daemon.on_command(command),
                    Err(_) => break,
                }
            }
            recv(tick) -> _ => daemon.on_tick(),
        }
    }

    tracing::info!("демон остановлен");
    Ok(())
}

impl Daemon {
    fn on_input(&mut self, event: input::InputEvent) {
        if self.capture.is_some() {
            self.capture_event(event.trigger, event.pressed);
            return;
        }
        let id = event.trigger.to_config_string();
        self.pressed_insert(&id, event.pressed);
    }

    fn capture_event(&mut self, trigger: Trigger, pressed: bool) {
        if pressed {
            if self.capture_held.insert(trigger) {
                self.capture_order.push(trigger);
            }
            return;
        }

        self.capture_held.remove(&trigger);
        if self.capture_held.is_empty() && !self.capture_order.is_empty() {
            self.finish_capture();
        }
    }

    fn finish_capture(&mut self) {
        let order = std::mem::take(&mut self.capture_order);
        self.capture_held.clear();
        self.capture_deadline = None;
        self.input.set_capture(false);
        let Some(reply) = self.capture.take() else {
            return;
        };

        if order.len() == 1 && order[0] == Trigger::Key(1) {
            let _ = reply.send(Err(anyhow::anyhow!("отменено")));
            return;
        }
        if order.iter().all(|trigger| trigger.is_modifier()) {
            let _ = reply.send(Err(anyhow::anyhow!(
                "нужна клавиша или кнопка мыши, а не только модификаторы"
            )));
            return;
        }
        let combination = order
            .iter()
            .map(|trigger| trigger.to_config_string())
            .collect::<Vec<_>>()
            .join("+");
        let _ = reply.send(Ok(combination));
    }

    fn on_command(&mut self, command: Command) {
        match command {
            Command::Reload => self.reload(),
            Command::PttDown(trigger) => self.pressed_insert(&trigger, true),
            Command::PttUp(trigger) => self.pressed_insert(&trigger, false),
            Command::Capture(reply) => {
                if self.input.devices().is_empty() {
                    let _ = reply.send(Err(anyhow::anyhow!(
                        "нет доступных устройств ввода. Установи udev-правило и проверь `voice-ptt devices`"
                    )));
                    return;
                }
                self.capture_held.clear();
                self.capture_order.clear();
                self.input.set_capture(true);
                self.capture = Some(reply);
                self.capture_deadline = Some(Instant::now() + Duration::from_secs(55));
            }
            Command::Type(text, reply) => {
                let result = self.output.type_text(&text);
                let _ = reply.send(result);
            }
            Command::TestAsr(path, reply) => {
                let result = self.test_asr(&path);
                let _ = reply.send(result);
            }
            Command::TestMic(reply) => {
                let result = self.test_mic();
                let _ = reply.send(result);
            }
            Command::Config(reply) => {
                let _ = reply.send(Ok(self.cfg.clone()));
            }
            Command::SetConfig(config, reply) => {
                let _ = reply.send(self.apply_config(config, true));
            }
            Command::Devices(reply) => {
                let _ = reply.send(self.input.devices());
            }
            Command::Models(reply) => {
                let list = models::CATALOG
                    .iter()
                    .map(|spec| crate::ipc::ModelInfo {
                        id: spec.id.into(),
                        title: spec.title.into(),
                        installed: models::model_dir(spec.id).join("model.onnx").exists(),
                    })
                    .collect();
                let _ = reply.send(list);
            }
            Command::DownloadModel(id, reply) => {
                let status = self.status.clone();
                std::thread::spawn(move || {
                    let result = models::download(&id, |written, total| {
                        let percent = if total > 0 {
                            written as f64 * 100.0 / total as f64
                        } else {
                            0.0
                        };
                        if let Ok(mut guard) = status.lock() {
                            guard.download = Some(format!("{id}: {percent:.0}%"));
                        }
                    });
                    if let Ok(mut guard) = status.lock() {
                        guard.download = None;
                    }
                    if let Err(err) = result {
                        if let Ok(mut guard) = status.lock() {
                            guard.last_error = Some(format!("{err:#}"));
                        }
                    }
                });
                let _ = reply.send(Ok(()));
            }
            Command::Shutdown => {}
        }
    }

    fn on_tick(&mut self) {
        if let Some(deadline) = self.capture_deadline {
            if Instant::now() >= deadline {
                self.capture_deadline = None;
                self.capture_held.clear();
                self.capture_order.clear();
                self.input.set_capture(false);
                if let Some(reply) = self.capture.take() {
                    let _ = reply.send(Err(anyhow::anyhow!("время ожидания триггера истекло")));
                }
            }
        }

        let modified = config_mtime();
        if modified != self.config_mtime {
            self.config_mtime = modified;
            match Config::load() {
                Ok(config) => {
                    if let Err(err) = self.apply_config(config, false) {
                        self.set_error(format!("{err:#}"));
                    } else {
                        tracing::info!("конфиг перечитан с диска");
                    }
                }
                Err(err) => self.set_error(format!("{err:#}")),
            }
        }

        self.publish();
    }

    fn pressed_insert(&mut self, id: &str, pressed: bool) {
        if pressed {
            self.pressed.insert(id.to_string());
        } else {
            self.pressed.remove(id);
        }

        let required = self.triggers.len().max(1);
        if self.state == State::Idle && self.pressed.len() >= required {
            self.start_recording();
        } else if self.state == State::Recording && self.pressed.len() < required {
            self.stop_recording();
        }
    }

    fn start_recording(&mut self) {
        match self.recorder.begin() {
            Ok(()) => {
                self.state = State::Recording;
                self.publish();
                tracing::info!("запись началась");
            }
            Err(err) => {
                tracing::error!("не удалось начать запись: {err:#}");
                self.set_error(format!("{err:#}"));
            }
        }
    }

    fn stop_recording(&mut self) {
        let samples = match self.recorder.end() {
            Ok(samples) => samples,
            Err(err) => {
                self.set_error(format!("{err:#}"));
                self.state = State::Idle;
                return;
            }
        };
        self.state = State::Transcribing;
        self.publish();

        let duration = samples.len() as f32 / 16_000.0;
        if duration < 0.4 {
            self.state = State::Idle;
            self.publish();
            return;
        }

        match self.asr.transcribe(samples) {
            Ok(text) if !text.is_empty() => {
                let mut inserted = false;
                match self.output.type_text(&text) {
                    Ok(()) => {
                        inserted = true;
                        let mut guard = self.status.lock().unwrap();
                        guard.last_text = Some(text.clone());
                    }
                    Err(err) => self.set_error(format!("не удалось вставить текст: {err:#}")),
                }
                if inserted && self.cfg.output.send_enter {
                    std::thread::sleep(Duration::from_millis(120));
                    if let Err(err) = self.output.press_enter() {
                        self.set_error(format!("не удалось нажать Enter: {err:#}"));
                    }
                }
                tracing::info!("распознано: {text}");
            }
            Ok(_) => tracing::info!("тишина или слишком короткая запись"),
            Err(err) => self.set_error(format!("распознавание: {err:#}")),
        }
        self.state = State::Idle;
        self.publish();
    }

    fn test_mic(&mut self) -> Result<String> {
        self.recorder.begin()?;
        std::thread::sleep(Duration::from_secs(3));
        let samples = self.recorder.end()?;
        let peak = samples
            .iter()
            .fold(0.0f32, |acc, sample| acc.max(sample.abs()));
        let rms = (samples.iter().map(|sample| sample * sample).sum::<f32>()
            / samples.len().max(1) as f32)
            .sqrt();
        Ok(format!(
            "{:.1} с, пик {:.3}, rms {:.3}",
            samples.len() as f32 / 16_000.0,
            peak,
            rms
        ))
    }

    fn apply_config(&mut self, config: Config, save: bool) -> Result<()> {
        config.validate()?;
        let triggers = config.triggers()?;
        let model_changed = config.model.id != self.cfg.model.id
            || config.model.path != self.cfg.model.path
            || config.model.threads != self.cfg.model.threads;
        let output_changed = config.output.method != self.cfg.output.method;

        if model_changed {
            let dir = models::resolve(&config.model)?;
            let preprocessor = models::ensure_preprocessor()?;
            self.asr = asr::AsrHandle::spawn(dir, preprocessor, config.model.threads)?;
        }
        if output_changed {
            let (output, name) = create_output(&config);
            self.output = output;
            self.status.lock().unwrap().output = name;
        }

        if save {
            config.save()?;
        }
        self.config_mtime = config_mtime();
        self.triggers = triggers.clone();
        self.input.set_triggers(triggers);
        self.cfg = config;
        self.publish();
        Ok(())
    }

    fn test_asr(&self, path: &Path) -> Result<String> {
        let samples = read_wav(path)?;
        self.asr.transcribe(samples)
    }

    fn reload(&mut self) {
        match Config::load() {
            Ok(config) => {
                if let Err(err) = self.apply_config(config, false) {
                    self.set_error(format!("{err:#}"));
                } else {
                    tracing::info!("конфиг перечитан");
                }
            }
            Err(err) => self.set_error(format!("{err:#}")),
        }
    }

    fn set_error(&self, message: String) {
        let mut guard = self.status.lock().unwrap();
        guard.last_error = if message.is_empty() {
            None
        } else {
            Some(message)
        };
    }

    fn publish(&self) {
        let mut guard = self.status.lock().unwrap();
        guard.state = self.state.as_str().into();
        guard.uptime_secs = self.started.elapsed().as_secs();
        guard.model = self.cfg.model.id.clone();
        guard.output = self.output.name().into();
        guard.input_devices = self.input.devices().len();
    }
}

fn create_output(cfg: &Config) -> (Box<dyn output::TextOutput>, String) {
    match output::create(cfg.output.method) {
        Ok(output) => {
            let name = output.name().to_string();
            (output, name)
        }
        Err(err) => {
            tracing::warn!("вывод недоступен: {err:#}");
            (Box::new(output::NullOutput), "none".into())
        }
    }
}

fn read_wav(path: &Path) -> Result<Vec<f32>> {
    let mut reader = hound::WavReader::open(path)
        .with_context(|| format!("не удалось открыть {}", path.display()))?;
    let spec = reader.spec();
    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Int => reader
            .samples::<i16>()
            .map(|sample| sample.map(|value| value as f32 / 32768.0))
            .collect::<std::result::Result<_, _>>()?,
        hound::SampleFormat::Float => reader
            .samples::<f32>()
            .collect::<std::result::Result<_, _>>()?,
    };
    let channels = spec.channels as usize;
    let mono: Vec<f32> = if channels > 1 {
        samples
            .chunks(channels)
            .map(|frame| frame.iter().sum::<f32>() / channels as f32)
            .collect()
    } else {
        samples
    };
    Ok(recorder::resample(&mono, spec.sample_rate, 16_000))
}

fn config_mtime() -> Option<std::time::SystemTime> {
    std::fs::metadata(crate::paths::config_file())
        .and_then(|metadata| metadata.modified())
        .ok()
}

fn lock_instance() -> Result<std::fs::File> {
    let dir = crate::paths::runtime_dir();
    crate::paths::ensure_dir(&dir)?;
    let path = dir.join("daemon.lock");
    let file = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .open(&path)?;
    let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if rc != 0 {
        bail!("демон уже запущен ({})", path.display());
    }
    Ok(file)
}

fn init_tracing() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let filter = tracing_subscriber::EnvFilter::try_from_default_env()
            .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("voice_ptt=info"));
        let _ = tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_writer(std::io::stderr)
            .try_init();
    });
}
