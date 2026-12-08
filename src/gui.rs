slint::include_modules!();

use anyhow::{bail, Context, Result};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::config::{Config, OutputMethod};
use crate::ipc::{self, ModelInfo, Request, Response};

const DEFAULT_DEVICE: &str = "Системный по умолчанию";

pub fn run() -> Result<()> {
    let ui = AppWindow::new()?;
    let models: Arc<Mutex<Vec<ModelInfo>>> = Arc::new(Mutex::new(Vec::new()));
    let devices: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));

    let config = load_config().unwrap_or_default();
    apply_config(&ui, &config);
    refresh_devices(&ui, &devices, config.audio.device.as_deref());
    refresh_models(&ui, &models);
    start_polling(&ui, &models);

    let weak = ui.as_weak();
    ui.on_save(move || {
        let Some(ui) = weak.upgrade() else { return };
        let model = ui.get_model_id().to_string();
        let binding = ui.get_binding().to_string();
        let method = method_from_label(&ui.get_method_value());
        let send_enter = ui.get_send_enter();
        let device = ui.get_device_value().to_string();
        if binding.is_empty() {
            ui.set_error_text("сначала задай комбинацию".into());
            return;
        }
        let weak = ui.as_weak();
        std::thread::spawn(move || {
            let result = (|| -> Result<()> {
                let mut config = load_config()?;
                config.model.id = model;
                config.input.triggers = binding
                    .split('+')
                    .map(str::trim)
                    .filter(|trigger| !trigger.is_empty())
                    .map(str::to_string)
                    .collect();
                config.output.method = method;
                config.output.send_enter = send_enter;
                config.audio.device = if device == DEFAULT_DEVICE {
                    None
                } else {
                    Some(device)
                };
                save_config(&config)
            })();
            report(&weak, result, "сохранено");
        });
    });

    let weak = ui.as_weak();
    ui.on_capture_binding(move || {
        let Some(ui) = weak.upgrade() else { return };
        ui.set_capturing(true);
        let weak = ui.as_weak();
        std::thread::spawn(move || {
            let result = match ipc::request(&Request::Capture) {
                Ok(Response::Captured { trigger }) => Ok(trigger),
                Ok(Response::Error { message }) => Err(anyhow::anyhow!(message)),
                Ok(_) => Err(anyhow::anyhow!("неожиданный ответ демона")),
                Err(err) => Err(err),
            };
            let weak = weak.clone();
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak.upgrade() else { return };
                ui.set_capturing(false);
                match result {
                    Ok(binding) => {
                        ui.set_binding_label(pretty_binding(&binding).into());
                        ui.set_binding(binding.into());
                        ui.set_error_text("".into());
                    }
                    Err(err) => ui.set_error_text(format!("{err:#}").into()),
                }
            });
        });
    });

    let weak = ui.as_weak();
    ui.on_test_mic(move || {
        let weak = weak.clone();
        std::thread::spawn(move || {
            let result = match ipc::request(&Request::TestMic) {
                Ok(Response::Text { text }) => Ok(text),
                Ok(Response::Error { message }) => Err(anyhow::anyhow!(message)),
                Ok(_) => Err(anyhow::anyhow!("неожиданный ответ демона")),
                Err(err) => Err(err),
            };
            let weak = weak.clone();
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak.upgrade() else { return };
                match result {
                    Ok(text) => {
                        ui.set_mic_result(text.into());
                        ui.set_error_text("".into());
                    }
                    Err(err) => ui.set_error_text(format!("{err:#}").into()),
                }
            });
        });
    });

    let weak = ui.as_weak();
    ui.on_test_type(move || {
        let Some(ui) = weak.upgrade() else { return };
        let text = ui.get_test_text().to_string();
        let weak = ui.as_weak();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(250));
            let result = match ipc::request(&Request::Type { text }) {
                Ok(Response::Ok) => Ok(()),
                Ok(Response::Error { message }) => Err(anyhow::anyhow!(message)),
                Ok(_) => Err(anyhow::anyhow!("неожиданный ответ демона")),
                Err(err) => Err(err),
            };
            report(&weak, result, "текст вставлен");
        });
    });

    let weak = ui.as_weak();
    ui.on_download_model(move || {
        let Some(ui) = weak.upgrade() else { return };
        let id = ui.get_model_id().to_string();
        if id.is_empty() {
            ui.set_error_text("сначала выбери модель".into());
            return;
        }
        let weak = ui.as_weak();
        std::thread::spawn(move || {
            let result = match ipc::request(&Request::DownloadModel { id }) {
                Ok(Response::Ok) => Ok(()),
                Ok(Response::Error { message }) => Err(anyhow::anyhow!(message)),
                Ok(_) => Err(anyhow::anyhow!("неожиданный ответ демона")),
                Err(err) => Err(err),
            };
            report(&weak, result, "загрузка началась");
        });
    });

    let weak = ui.as_weak();
    ui.on_start_daemon(move || {
        let weak = weak.clone();
        std::thread::spawn(move || {
            let result = (|| -> Result<()> {
                let exe = std::env::current_exe()?;
                let mut child = std::process::Command::new(exe)
                    .arg("daemon")
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn()
                    .context("не удалось запустить демон")?;
                std::thread::sleep(Duration::from_millis(400));
                if let Ok(Some(status)) = child.try_wait() {
                    bail!("демон завершился: {status}");
                }
                Ok(())
            })();
            report(&weak, result, "демон запущен");
        });
    });

    let weak = ui.as_weak();
    let device_store = devices.clone();
    ui.on_refresh_devices(move || {
        let Some(ui) = weak.upgrade() else { return };
        let current = ui.get_device_value().to_string();
        let preferred = if current == DEFAULT_DEVICE {
            None
        } else {
            Some(current.as_str())
        };
        refresh_devices(&ui, &device_store, preferred);
    });

    let weak = ui.as_weak();
    let model_store = models.clone();
    ui.on_select_model(move |value| {
        let Some(ui) = weak.upgrade() else { return };
        if let Some(model) = model_store
            .lock()
            .unwrap()
            .iter()
            .find(|model| model.title == value.as_str())
        {
            ui.set_model_id(model.id.clone().into());
        }
    });

    let weak = ui.as_weak();
    ui.on_select_method(move |value| {
        if let Some(ui) = weak.upgrade() {
            ui.set_method_hint(method_hint(value.as_str()).into());
        }
    });

    ui.run()?;
    Ok(())
}

fn apply_config(ui: &AppWindow, config: &Config) {
    ui.set_model_id(config.model.id.clone().into());
    let binding = config.input.triggers.join("+");
    ui.set_binding_label(pretty_binding(&binding).into());
    ui.set_binding(binding.into());
    let method = method_label(config.output.method);
    ui.set_method_value(method.into());
    ui.set_send_enter(config.output.send_enter);
    ui.set_method_hint(method_hint(method).into());
}

fn load_config() -> Result<Config> {
    match ipc::request(&Request::GetConfig) {
        Ok(Response::Config(config)) => Ok(config),
        Ok(Response::Error { message }) => bail!(message),
        Ok(_) => bail!("неожиданный ответ демона"),
        Err(_) => Config::load(),
    }
}

fn save_config(config: &Config) -> Result<()> {
    match ipc::request(&Request::SetConfig {
        config: config.clone(),
    }) {
        Ok(Response::Ok) => Ok(()),
        Ok(Response::Error { message }) => bail!(message),
        Ok(_) => bail!("неожиданный ответ демона"),
        Err(_) => config.save(),
    }
}

fn method_label(method: OutputMethod) -> &'static str {
    match method {
        OutputMethod::Auto => "Автоматически",
        OutputMethod::Type => "Печать",
        OutputMethod::Paste => "Клипборд",
    }
}

fn method_from_label(label: &str) -> OutputMethod {
    match label {
        "Печать" => OutputMethod::Type,
        "Клипборд" => OutputMethod::Paste,
        _ => OutputMethod::Auto,
    }
}

fn pretty_binding(binding: &str) -> String {
    if binding.is_empty() {
        return String::new();
    }
    binding
        .split('+')
        .map(pretty_trigger)
        .collect::<Vec<_>>()
        .join(" + ")
}

fn pretty_trigger(trigger: &str) -> String {
    match trigger {
        "key:LeftCtrl" => "Ctrl".into(),
        "key:RightCtrl" => "Правый Ctrl".into(),
        "key:LeftShift" => "Shift".into(),
        "key:RightShift" => "Правый Shift".into(),
        "key:LeftAlt" => "Alt".into(),
        "key:RightAlt" => "AltGr".into(),
        "key:LeftMeta" => "Super".into(),
        "key:RightMeta" => "Правый Super".into(),
        "key:Escape" => "Esc".into(),
        "key:Minus" => "-".into(),
        "key:Equal" => "=".into(),
        "key:LeftBrace" => "[".into(),
        "key:RightBrace" => "]".into(),
        "key:Backslash" => "\\".into(),
        "key:Semicolon" => ";".into(),
        "key:Apostrophe" => "'".into(),
        "key:Grave" => "`".into(),
        "key:Comma" => ",".into(),
        "key:Dot" => ".".into(),
        "key:Slash" => "/".into(),
        "key:Space" => "Space".into(),
        "mouse:left" => "ЛКМ".into(),
        "mouse:right" => "ПКМ".into(),
        "mouse:middle" => "Средняя".into(),
        "mouse:side" => "Боковая".into(),
        "mouse:extra" => "Дополнительная".into(),
        "mouse:back" => "Назад".into(),
        "mouse:forward" => "Вперёд".into(),
        other => other.strip_prefix("key:").unwrap_or(other).to_string(),
    }
}

fn method_hint(label: &str) -> &'static str {
    match label {
        "Печать" => "Текст печатается виртуальной клавиатурой, раскладка не важна",
        "Клипборд" => "Текст копируется в буфер и вставляется через Ctrl+V (скоро)",
        _ => "Печать, если доступна, иначе клипборд",
    }
}

fn refresh_models(ui: &AppWindow, store: &Arc<Mutex<Vec<ModelInfo>>>) {
    let models = match ipc::request(&Request::Models) {
        Ok(Response::Models { models }) => models,
        _ => crate::models::CATALOG
            .iter()
            .map(|spec| ModelInfo {
                id: spec.id.into(),
                title: spec.title.into(),
                installed: crate::models::model_dir(spec.id)
                    .join("model.onnx")
                    .exists(),
            })
            .collect(),
    };

    *store.lock().unwrap() = models.clone();
    let names: Vec<slint::SharedString> = models
        .iter()
        .map(|model| model.title.as_str().into())
        .collect();
    ui.set_model_names(slint::ModelRc::new(slint::VecModel::from(names)));

    let status = models
        .iter()
        .map(|model| format!("{} {}", if model.installed { "✓" } else { "·" }, model.id))
        .collect::<Vec<_>>()
        .join("\n");
    ui.set_model_status(status.into());

    let current = ui.get_model_id().to_string();
    if let Some(model) = models.iter().find(|model| model.id == current) {
        ui.set_model_value(model.title.clone().into());
    } else if let Some(first) = models.first() {
        ui.set_model_id(first.id.clone().into());
        ui.set_model_value(first.title.clone().into());
    }
}

fn refresh_devices(ui: &AppWindow, store: &Arc<Mutex<Vec<String>>>, preferred: Option<&str>) {
    let mut names = list_input_devices();
    *store.lock().unwrap() = names.clone();

    let mut values: Vec<slint::SharedString> = vec![DEFAULT_DEVICE.into()];
    values.extend(names.iter().map(|name| name.as_str().into()));

    let preferred = preferred.unwrap_or("");
    let selected = if preferred.is_empty() {
        DEFAULT_DEVICE.to_string()
    } else if let Some(name) = names.iter().find(|name| name.contains(preferred)) {
        name.clone()
    } else {
        names.push(preferred.to_string());
        values.push(preferred.into());
        preferred.to_string()
    };
    let _ = names;

    ui.set_device_names(slint::ModelRc::new(slint::VecModel::from(values)));
    ui.set_device_value(selected.into());
}

fn list_input_devices() -> Vec<String> {
    use cpal::traits::{DeviceTrait, HostTrait};
    let host = cpal::default_host();
    let mut names = Vec::new();
    if let Ok(devices) = host.input_devices() {
        for (index, device) in devices.enumerate() {
            let name = device
                .description()
                .map(|description| description.name().to_string())
                .unwrap_or_else(|_| format!("Устройство {}", index + 1));
            if useful_device(&name) {
                names.push(name);
            }
        }
    }
    names.sort();
    names.dedup();
    names
}

fn useful_device(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    const SKIP: &[&str] = &[
        "discard all samples",
        "rate converter",
        "plugin",
        "sound server",
        "sysdefault",
        "default",
        "dmix",
        "dsnoop",
        "null",
        "surround",
        "front",
        "rear",
        "center",
        "woofer",
        "side",
        "hdmi",
        "spdif",
        "iec958",
        "plughw",
        "hw:",
        "jack",
        "pulse",
        "open sound system",
        "oss",
    ];
    !SKIP.iter().any(|skip| name.contains(skip))
}

fn start_polling(ui: &AppWindow, models: &Arc<Mutex<Vec<ModelInfo>>>) {
    let weak = ui.as_weak();
    let models = models.clone();
    let mut was_downloading = false;
    let timer = slint::Timer::default();
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(700),
        move || {
            let Some(ui) = weak.upgrade() else { return };
            match ipc::request(&Request::Status) {
                Ok(Response::Status(status)) => {
                    ui.set_state(status.state.clone().into());
                    ui.set_state_ru(state_label(&status.state).into());
                    ui.set_status_line(
                    format!(
                        "{} · {} устр. · {}",
                        status.backend, status.input_devices, status.model
                    )
                    .into(),
                );
                if status.input_devices == 0 {
                    ui.set_input_hint(
                        "Демон не видит устройства ввода. Установи udev-правило из packaging/70-voice-ptt.rules и проверь `voice-ptt devices`."
                            .into(),
                    );
                } else {
                    ui.set_input_hint("".into());
                }
                    ui.set_last_text(status.last_text.unwrap_or_default().into());
                    ui.set_error_text(status.last_error.unwrap_or_default().into());
                    let downloading = status.download.is_some();
                    ui.set_download_state(status.download.unwrap_or_default().into());
                    if was_downloading && !downloading {
                        refresh_models(&ui, &models);
                    }
                    was_downloading = downloading;
                }
                _ => {
                    ui.set_state("idle".into());
                    ui.set_state_ru("демон не запущен".into());
                    ui.set_status_line("voice-ptt daemon".into());
                }
            }
        },
    );
    std::mem::forget(timer);
}

fn state_label(state: &str) -> &'static str {
    match state {
        "recording" => "запись",
        "transcribing" => "распознавание",
        _ => "ожидание",
    }
}

fn report(weak: &slint::Weak<AppWindow>, result: Result<()>, ok: &str) {
    let message = match result {
        Ok(()) => format!("{ok}"),
        Err(err) => format!("ошибка: {err:#}"),
    };
    let failed = message.starts_with("ошибка");
    let weak = weak.clone();
    let _ = slint::invoke_from_event_loop(move || {
        let Some(ui) = weak.upgrade() else { return };
        if failed {
            ui.set_error_text(message.as_str().into());
        } else {
            ui.set_error_text("".into());
            ui.set_status_line(message.as_str().into());
        }
    });
}
