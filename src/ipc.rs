use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::daemon::Command;
use crate::paths;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Request {
    Status,
    Reload,
    Ptt { action: PttAction, trigger: String },
    Capture,
    Type { text: String },
    TestAsr { path: PathBuf },
    TestMic,
    GetConfig,
    SetConfig { config: crate::config::Config },
    Models,
    Devices,
    DownloadModel { id: String },
    Shutdown,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PttAction {
    Down,
    Up,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Response {
    Ok,
    Status(Status),
    Captured { trigger: String },
    Text { text: String },
    Config(crate::config::Config),
    Models { models: Vec<ModelInfo> },
    Devices { names: Vec<String> },
    Error { message: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelInfo {
    pub id: String,
    pub title: String,
    pub installed: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Status {
    pub state: String,
    pub backend: String,
    pub output: String,
    pub model: String,
    pub last_text: Option<String>,
    pub last_error: Option<String>,
    pub download: Option<String>,
    pub input_devices: usize,
    pub uptime_secs: u64,
}

pub struct Server {
    path: PathBuf,
}

impl Server {
    pub fn start(
        tx: crossbeam_channel::Sender<Command>,
        status: Arc<Mutex<Status>>,
    ) -> Result<Self> {
        let dir = paths::runtime_dir();
        paths::ensure_dir(&dir)?;
        let path = paths::socket_path();
        let _ = std::fs::remove_file(&path);

        let listener = UnixListener::bind(&path)
            .with_context(|| format!("не удалось открыть сокет {}", path.display()))?;
        let _ =
            std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o600));

        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                let tx = tx.clone();
                let status = status.clone();
                std::thread::spawn(move || {
                    if let Err(err) = handle(stream, tx, status) {
                        tracing::warn!("ipc: {err:#}");
                    }
                });
            }
        });

        Ok(Self { path })
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

fn handle(
    stream: UnixStream,
    tx: crossbeam_channel::Sender<Command>,
    status: Arc<Mutex<Status>>,
) -> Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let request: Request = serde_json::from_str(line.trim()).context("некорректный запрос")?;
    let response = dispatch(request, tx, status);
    let mut stream = stream;
    stream.write_all(serde_json::to_string(&response)?.as_bytes())?;
    stream.write_all(b"\n")?;
    Ok(())
}

fn dispatch(
    request: Request,
    tx: crossbeam_channel::Sender<Command>,
    status: Arc<Mutex<Status>>,
) -> Response {
    let reply = |result: Result<Response>| match result {
        Ok(response) => response,
        Err(err) => Response::Error {
            message: format!("{err:#}"),
        },
    };

    match request {
        Request::Status => Response::Status(status.lock().unwrap().clone()),
        Request::Reload => reply(send(&tx, Command::Reload)),
        Request::Shutdown => reply(send(&tx, Command::Shutdown)),
        Request::Ptt { action, trigger } => {
            let command = match action {
                PttAction::Down => Command::PttDown(trigger),
                PttAction::Up => Command::PttUp(trigger),
            };
            reply(send(&tx, command))
        }
        Request::Type { text } => {
            let (tx_reply, rx_reply) = std::sync::mpsc::channel();
            if let Err(err) = tx.send(Command::Type(text, tx_reply)) {
                return Response::Error {
                    message: err.to_string(),
                };
            }
            match rx_reply.recv_timeout(Duration::from_secs(10)) {
                Ok(Ok(())) => Response::Ok,
                Ok(Err(err)) => Response::Error {
                    message: format!("{err:#}"),
                },
                Err(err) => Response::Error {
                    message: err.to_string(),
                },
            }
        }
        Request::Capture => {
            let (tx_reply, rx_reply) = std::sync::mpsc::channel();
            if let Err(err) = tx.send(Command::Capture(tx_reply)) {
                return Response::Error {
                    message: err.to_string(),
                };
            }
            match rx_reply.recv_timeout(Duration::from_secs(60)) {
                Ok(Ok(trigger)) => Response::Captured { trigger },
                Ok(Err(err)) => Response::Error {
                    message: format!("{err:#}"),
                },
                Err(err) => Response::Error {
                    message: err.to_string(),
                },
            }
        }
        Request::GetConfig => {
            let (tx_reply, rx_reply) = std::sync::mpsc::channel();
            if let Err(err) = tx.send(Command::Config(tx_reply)) {
                return Response::Error {
                    message: err.to_string(),
                };
            }
            match rx_reply.recv_timeout(Duration::from_secs(5)) {
                Ok(Ok(config)) => Response::Config(config),
                Ok(Err(err)) => Response::Error {
                    message: format!("{err:#}"),
                },
                Err(err) => Response::Error {
                    message: err.to_string(),
                },
            }
        }
        Request::SetConfig { config } => {
            let (tx_reply, rx_reply) = std::sync::mpsc::channel();
            if let Err(err) = tx.send(Command::SetConfig(config, tx_reply)) {
                return Response::Error {
                    message: err.to_string(),
                };
            }
            match rx_reply.recv_timeout(Duration::from_secs(10)) {
                Ok(Ok(())) => Response::Ok,
                Ok(Err(err)) => Response::Error {
                    message: format!("{err:#}"),
                },
                Err(err) => Response::Error {
                    message: err.to_string(),
                },
            }
        }
        Request::Devices => {
            let (tx_reply, rx_reply) = std::sync::mpsc::channel();
            if let Err(err) = tx.send(Command::Devices(tx_reply)) {
                return Response::Error {
                    message: err.to_string(),
                };
            }
            match rx_reply.recv_timeout(Duration::from_secs(5)) {
                Ok(names) => Response::Devices { names },
                Err(err) => Response::Error {
                    message: err.to_string(),
                },
            }
        }
        Request::Models => {
            let (tx_reply, rx_reply) = std::sync::mpsc::channel();
            if let Err(err) = tx.send(Command::Models(tx_reply)) {
                return Response::Error {
                    message: err.to_string(),
                };
            }
            match rx_reply.recv_timeout(Duration::from_secs(5)) {
                Ok(models) => Response::Models { models },
                Err(err) => Response::Error {
                    message: err.to_string(),
                },
            }
        }
        Request::DownloadModel { id } => {
            let (tx_reply, rx_reply) = std::sync::mpsc::channel();
            if let Err(err) = tx.send(Command::DownloadModel(id, tx_reply)) {
                return Response::Error {
                    message: err.to_string(),
                };
            }
            match rx_reply.recv_timeout(Duration::from_secs(5)) {
                Ok(Ok(())) => Response::Ok,
                Ok(Err(err)) => Response::Error {
                    message: format!("{err:#}"),
                },
                Err(err) => Response::Error {
                    message: err.to_string(),
                },
            }
        }
        Request::TestMic => {
            let (tx_reply, rx_reply) = std::sync::mpsc::channel();
            if let Err(err) = tx.send(Command::TestMic(tx_reply)) {
                return Response::Error {
                    message: err.to_string(),
                };
            }
            match rx_reply.recv_timeout(Duration::from_secs(15)) {
                Ok(Ok(text)) => Response::Text { text },
                Ok(Err(err)) => Response::Error {
                    message: format!("{err:#}"),
                },
                Err(err) => Response::Error {
                    message: err.to_string(),
                },
            }
        }
        Request::TestAsr { path } => {
            let (tx_reply, rx_reply) = std::sync::mpsc::channel();
            if let Err(err) = tx.send(Command::TestAsr(path, tx_reply)) {
                return Response::Error {
                    message: err.to_string(),
                };
            }
            match rx_reply.recv_timeout(Duration::from_secs(120)) {
                Ok(Ok(text)) => Response::Text { text },
                Ok(Err(err)) => Response::Error {
                    message: format!("{err:#}"),
                },
                Err(err) => Response::Error {
                    message: err.to_string(),
                },
            }
        }
    }
}

fn send(tx: &crossbeam_channel::Sender<Command>, command: Command) -> Result<Response> {
    tx.send(command).context("демон не запущен")?;
    Ok(Response::Ok)
}

pub fn request(request: &Request) -> Result<Response> {
    let path = paths::socket_path();
    let mut stream = UnixStream::connect(&path)
        .with_context(|| format!("демон не запущен ({})", path.display()))?;
    stream.set_read_timeout(Some(Duration::from_secs(120)))?;
    let mut payload = serde_json::to_string(request)?;
    payload.push('\n');
    stream.write_all(payload.as_bytes())?;

    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    if line.trim().is_empty() {
        bail!("пустой ответ от демона");
    }
    Ok(serde_json::from_str(line.trim())?)
}
