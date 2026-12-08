use anyhow::{bail, Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, SampleFormat, Stream, StreamConfig};
use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::config::AudioConfig;

pub enum RecorderCommand {
    Open(Sender<Result<()>>),
    Begin(Sender<Result<()>>),
    End(Sender<Result<Vec<f32>>>),
    Shutdown,
}

pub struct RecorderHandle {
    tx: Sender<RecorderCommand>,
}

impl RecorderHandle {
    pub fn spawn(cfg: AudioConfig) -> Result<Self> {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("recorder".into())
            .spawn(move || worker(rx, cfg))
            .context("не удалось запустить поток записи")?;
        Ok(Self { tx })
    }

    #[allow(dead_code)]
    pub fn open(&self) -> Result<()> {
        let (tx, rx) = std::sync::mpsc::channel();
        self.tx
            .send(RecorderCommand::Open(tx))
            .context("поток записи остановлен")?;
        rx.recv().context("поток записи не ответил")?
    }

    pub fn begin(&self) -> Result<()> {
        let (tx, rx) = std::sync::mpsc::channel();
        self.tx
            .send(RecorderCommand::Begin(tx))
            .context("поток записи остановлен")?;
        rx.recv().context("поток записи не ответил")?
    }

    pub fn end(&self) -> Result<Vec<f32>> {
        let (tx, rx) = std::sync::mpsc::channel();
        self.tx
            .send(RecorderCommand::End(tx))
            .context("поток записи остановлен")?;
        rx.recv().context("поток записи не ответил")?
    }
}

impl Drop for RecorderHandle {
    fn drop(&mut self) {
        let _ = self.tx.send(RecorderCommand::Shutdown);
    }
}

struct Shared {
    ring: VecDeque<f32>,
    recording: Vec<f32>,
    is_recording: bool,
    capacity: usize,
}

impl Shared {
    fn push(&mut self, sample: f32) {
        if self.is_recording {
            self.recording.push(sample);
        }
        self.ring.push_back(sample);
        if self.ring.len() > self.capacity {
            self.ring.pop_front();
        }
    }
}

fn worker(rx: Receiver<RecorderCommand>, cfg: AudioConfig) {
    let shared = Arc::new(Mutex::new(Shared {
        ring: VecDeque::new(),
        recording: Vec::new(),
        is_recording: false,
        capacity: (cfg.preroll_ms as usize * cfg.sample_rate as usize) / 1000,
    }));
    let mut stream: Option<Stream> = None;
    let mut capture_rate = cfg.sample_rate;
    let mut last_activity = Instant::now();

    loop {
        let command = match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(command) => Some(command),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => None,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        };

        match command {
            Some(RecorderCommand::Open(reply)) => {
                let _ = reply.send(ensure_stream(&mut stream, &mut capture_rate, &cfg, &shared));
                last_activity = Instant::now();
            }
            Some(RecorderCommand::Begin(reply)) => {
                match ensure_stream(&mut stream, &mut capture_rate, &cfg, &shared) {
                    Ok(()) => {
                        let mut guard = shared.lock().unwrap();
                        let preroll: Vec<f32> = guard.ring.iter().copied().collect();
                        guard.recording.clear();
                        guard.recording.extend(preroll);
                        guard.is_recording = true;
                        drop(guard);
                        let _ = reply.send(Ok(()));
                    }
                    Err(err) => {
                        let _ = reply.send(Err(err));
                    }
                }
                last_activity = Instant::now();
            }
            Some(RecorderCommand::End(reply)) => {
                let result = {
                    let mut guard = shared.lock().unwrap();
                    guard.is_recording = false;
                    let samples = std::mem::take(&mut guard.recording);
                    Ok(resample(&samples, capture_rate, cfg.sample_rate))
                };
                let _ = reply.send(result);
                last_activity = Instant::now();
            }
            Some(RecorderCommand::Shutdown) => break,
            None => {
                if stream.is_some()
                    && !shared.lock().unwrap().is_recording
                    && last_activity.elapsed() > Duration::from_millis(cfg.keep_warm_ms as u64)
                {
                    stream = None;
                }
            }
        }
    }
}

fn ensure_stream(
    stream: &mut Option<Stream>,
    capture_rate: &mut u32,
    cfg: &AudioConfig,
    shared: &Arc<Mutex<Shared>>,
) -> Result<()> {
    if stream.is_some() {
        return Ok(());
    }
    let (opened, rate) = open_stream(cfg, shared)?;
    *stream = Some(opened);
    *capture_rate = rate;
    Ok(())
}

fn open_stream(cfg: &AudioConfig, shared: &Arc<Mutex<Shared>>) -> Result<(Stream, u32)> {
    let host = cpal::default_host();
    let device = select_device(&host, cfg.device.as_deref())?;
    let config = pick_config(&device, cfg.sample_rate)?;
    let rate = config.sample_rate();
    let channels = config.channels() as usize;
    let format = config.sample_format();
    let stream_config: StreamConfig = config.config();

    let error_callback = |err| tracing::error!("audio stream: {err}");
    let stream = match format {
        SampleFormat::F32 => {
            let shared = shared.clone();
            device.build_input_stream(
                stream_config,
                move |data: &[f32], _: &_| push_f32(data, channels, &shared),
                error_callback,
                None,
            )?
        }
        SampleFormat::I16 => {
            let shared = shared.clone();
            device.build_input_stream(
                stream_config,
                move |data: &[i16], _: &_| push_i16(data, channels, &shared),
                error_callback,
                None,
            )?
        }
        SampleFormat::U16 => {
            let shared = shared.clone();
            device.build_input_stream(
                stream_config,
                move |data: &[u16], _: &_| push_u16(data, channels, &shared),
                error_callback,
                None,
            )?
        }
        SampleFormat::I32 => {
            let shared = shared.clone();
            device.build_input_stream(
                stream_config,
                move |data: &[i32], _: &_| push_i32(data, channels, &shared),
                error_callback,
                None,
            )?
        }
        SampleFormat::U8 => {
            let shared = shared.clone();
            device.build_input_stream(
                stream_config,
                move |data: &[u8], _: &_| push_u8(data, channels, &shared),
                error_callback,
                None,
            )?
        }
        other => bail!("неподдерживаемый формат сэмплов: {other:?}"),
    };
    stream.play()?;
    tracing::info!(
        "микрофон открыт: {} Гц, {} канал(ов), {format:?}",
        rate,
        channels
    );
    Ok((stream, rate))
}

fn select_device(host: &cpal::Host, name: Option<&str>) -> Result<Device> {
    if let Some(name) = name {
        if name != "default" {
            for device in host.input_devices()? {
                let device_name = device
                    .description()
                    .map(|d| d.name().to_string())
                    .unwrap_or_default();
                if device_name.contains(name) {
                    return Ok(device);
                }
            }
            bail!("микрофон не найден: {name}");
        }
    }
    host.default_input_device()
        .context("нет устройства ввода по умолчанию")
}

fn pick_config(device: &Device, target_rate: u32) -> Result<cpal::SupportedStreamConfig> {
    let mut ranges: Vec<cpal::SupportedStreamConfigRange> = device
        .supported_input_configs()?
        .filter(|range| range.channels() == 1)
        .collect();

    let priority = |format: SampleFormat| match format {
        SampleFormat::F32 => 5,
        SampleFormat::I16 => 4,
        SampleFormat::U16 => 3,
        SampleFormat::I32 => 2,
        SampleFormat::U8 => 1,
        _ => 0,
    };

    let mut best: Option<(usize, i32, bool)> = None;
    for (index, range) in ranges.iter().enumerate() {
        let rate_ok =
            range.min_sample_rate() <= target_rate && range.max_sample_rate() >= target_rate;
        let score = priority(range.sample_format()) * 2 + i32::from(rate_ok);
        if best.map_or(true, |(_, current, _)| score > current) {
            best = Some((index, score, rate_ok));
        }
    }

    if let Some((index, _, rate_ok)) = best {
        let range = ranges.swap_remove(index);
        return Ok(if rate_ok {
            range.with_sample_rate(target_rate)
        } else {
            range.with_max_sample_rate()
        });
    }
    Ok(device.default_input_config()?)
}

fn push_f32(data: &[f32], channels: usize, shared: &Arc<Mutex<Shared>>) {
    let mut guard = shared.lock().unwrap();
    for frame in data.chunks(channels) {
        guard.push(frame.iter().sum::<f32>() / channels as f32);
    }
}

fn push_i16(data: &[i16], channels: usize, shared: &Arc<Mutex<Shared>>) {
    let mut guard = shared.lock().unwrap();
    for frame in data.chunks(channels) {
        let sum: i32 = frame.iter().map(|sample| *sample as i32).sum();
        guard.push((sum as f32 / channels as f32) / 32768.0);
    }
}

fn push_u16(data: &[u16], channels: usize, shared: &Arc<Mutex<Shared>>) {
    let mut guard = shared.lock().unwrap();
    for frame in data.chunks(channels) {
        let sum: i64 = frame.iter().map(|sample| *sample as i64 - 32768).sum();
        guard.push((sum as f32 / channels as f32) / 32768.0);
    }
}

fn push_u8(data: &[u8], channels: usize, shared: &Arc<Mutex<Shared>>) {
    let mut guard = shared.lock().unwrap();
    for frame in data.chunks(channels) {
        let sum: i32 = frame.iter().map(|sample| *sample as i32 - 128).sum();
        guard.push((sum as f32 / channels as f32) / 128.0);
    }
}

fn push_i32(data: &[i32], channels: usize, shared: &Arc<Mutex<Shared>>) {
    let mut guard = shared.lock().unwrap();
    for frame in data.chunks(channels) {
        let sum: i64 = frame.iter().map(|sample| *sample as i64).sum();
        guard.push((sum as f32 / channels as f32) / 2147483648.0);
    }
}

pub fn resample(input: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || input.is_empty() {
        return input.to_vec();
    }
    let ratio = from as f64 / to as f64;
    let out_len = (input.len() as f64 / ratio).floor() as usize;
    let mut output = Vec::with_capacity(out_len);
    for index in 0..out_len {
        let position = index as f64 * ratio;
        let left = position.floor() as usize;
        let right = (left + 1).min(input.len() - 1);
        let fraction = (position - left as f64) as f32;
        output.push(input[left] + (input[right] - input[left]) * fraction);
    }
    output
}
