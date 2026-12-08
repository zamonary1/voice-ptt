use anyhow::{Context, Result};
use crossbeam_channel::Sender;
use evdev::{Device, EventType};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use crate::config::Trigger;

#[derive(Debug, Clone, Copy)]
pub struct InputEvent {
    pub trigger: Trigger,
    pub pressed: bool,
}

pub struct EvdevHandle {
    triggers: Arc<RwLock<HashSet<Trigger>>>,
    capture: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    devices: Arc<Mutex<Vec<String>>>,
}

impl EvdevHandle {
    pub fn spawn(triggers: Vec<Trigger>, tx: Sender<InputEvent>) -> Result<Self> {
        let handle = Self {
            triggers: Arc::new(RwLock::new(triggers.into_iter().collect())),
            capture: Arc::new(AtomicBool::new(false)),
            stop: Arc::new(AtomicBool::new(false)),
            devices: Arc::new(Mutex::new(Vec::new())),
        };
        let triggers = handle.triggers.clone();
        let capture = handle.capture.clone();
        let stop = handle.stop.clone();
        let devices = handle.devices.clone();
        std::thread::Builder::new()
            .name("evdev".into())
            .spawn(move || manager(triggers, capture, stop, devices, tx))
            .context("не удалось запустить поток ввода")?;
        Ok(handle)
    }

    pub fn set_triggers(&self, triggers: Vec<Trigger>) {
        *self.triggers.write().unwrap() = triggers.into_iter().collect();
    }

    pub fn set_capture(&self, enabled: bool) {
        self.capture.store(enabled, Ordering::Relaxed);
    }

    pub fn devices(&self) -> Vec<String> {
        self.devices.lock().unwrap().clone()
    }
}

impl Drop for EvdevHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn manager(
    triggers: Arc<RwLock<HashSet<Trigger>>>,
    capture: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    devices: Arc<Mutex<Vec<String>>>,
    tx: Sender<InputEvent>,
) {
    let active: Arc<Mutex<HashSet<PathBuf>>> = Arc::new(Mutex::new(HashSet::new()));
    let mut reported_empty = false;
    while !stop.load(Ordering::Relaxed) {
        let mut opened = 0;
        for (path, device) in evdev::enumerate() {
            let name = device.name().unwrap_or("unknown").to_string();
            if active.lock().unwrap().contains(&path) {
                opened += 1;
                continue;
            }
            if !is_interesting(&device) {
                continue;
            }
            active.lock().unwrap().insert(path.clone());
            opened += 1;
            tracing::info!("ввод: {} ({})", name, path.display());
            devices.lock().unwrap().push(name.clone());
            let triggers = triggers.clone();
            let capture = capture.clone();
            let active = active.clone();
            let devices = devices.clone();
            let tx = tx.clone();
            let path_clone = path.clone();
            std::thread::spawn(move || {
                if let Err(err) = read_device(&path_clone, triggers, capture, tx) {
                    tracing::debug!("устройство {}: {err:#}", path_clone.display());
                }
                active.lock().unwrap().remove(&path_clone);
                devices.lock().unwrap().retain(|device| device != &name);
            });
        }
        if opened == 0 && !reported_empty {
            reported_empty = true;
            tracing::warn!(
                "нет доступных устройств ввода — проверь udev-правило (см. packaging/70-voice-ptt.rules)"
            );
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

fn is_interesting(device: &Device) -> bool {
    if !device.supported_events().contains(EventType::KEY) {
        return false;
    }
    device
        .supported_keys()
        .map(|keys| keys.iter().any(|code| is_relevant_code(code.code())))
        .unwrap_or(false)
}

fn is_relevant_code(code: u16) -> bool {
    (272..=279).contains(&code) || code < 256
}

fn read_device(
    path: &PathBuf,
    triggers: Arc<RwLock<HashSet<Trigger>>>,
    capture: Arc<AtomicBool>,
    tx: Sender<InputEvent>,
) -> Result<()> {
    let mut device = Device::open(path).context("open")?;
    loop {
        let events = device.fetch_events().context("read")?;
        for event in events {
            if event.event_type() != EventType::KEY {
                continue;
            }
            let value = event.value();
            if value == 2 {
                continue;
            }
            let code = event.code();
            let trigger = if (272..=279).contains(&code) {
                Trigger::Button(code)
            } else {
                Trigger::Key(code)
            };
            if capture.load(Ordering::Relaxed) {
                let _ = tx.send(InputEvent {
                    trigger,
                    pressed: value == 1,
                });
                continue;
            }
            if !triggers.read().unwrap().contains(&trigger) {
                continue;
            }
            let _ = tx.send(InputEvent {
                trigger,
                pressed: value == 1,
            });
        }
    }
}
