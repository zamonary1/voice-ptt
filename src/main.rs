mod cli;
mod config;
mod daemon;
mod gui;
mod ipc;
mod models;
mod paths;

use anyhow::{bail, Result};
use clap::Parser;

use crate::cli::{Cli, Command, ModelsCommand};
use crate::ipc::{PttAction, Request, Response};

fn main() {
    if let Err(err) = run() {
        eprintln!("voice-ptt: {err:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        None => {
            use clap::CommandFactory;
            Cli::command().print_help()?;
            println!();
            Ok(())
        }
        Some(Command::Daemon(_)) => daemon::run(),
        Some(Command::Gui) => gui::run(),
        Some(Command::Status) => match ipc::request(&Request::Status)? {
            Response::Status(status) => {
                println!("state:   {}", status.state);
                println!("backend: {}", status.backend);
                println!("output:  {}", status.output);
                println!("model:   {}", status.model);
                if let Some(text) = status.last_text {
                    println!("last:    {text}");
                }
                if let Some(err) = status.last_error {
                    println!("error:   {err}");
                }
                Ok(())
            }
            Response::Error { message } => bail!(message),
            _ => bail!("неожиданный ответ демона"),
        },
        Some(Command::Devices) => match ipc::request(&Request::Devices)? {
            Response::Devices { names } if names.is_empty() => {
                println!("демон не видит ни одного устройства ввода");
                println!();
                println!("1. Поставь udev-правило:");
                println!("   sudo install -m644 packaging/70-voice-ptt.rules /etc/udev/rules.d/");
                println!("   sudo udevadm control --reload && sudo udevadm trigger --subsystem-match=input");
                println!("2. Проверь ACL: getfacl /dev/input/event* | head");
                println!("3. Альтернатива: sudo usermod -aG input $USER (и перелогиниться)");
                Ok(())
            }
            Response::Devices { names } => {
                for name in names {
                    println!("{name}");
                }
                Ok(())
            }
            Response::Error { message } => bail!(message),
            _ => bail!("неожиданный ответ демона"),
        },
        Some(Command::Reload) => expect_ok(ipc::request(&Request::Reload)?),
        Some(Command::Ptt(args)) => {
            let action = if args.action == "down" {
                PttAction::Down
            } else {
                PttAction::Up
            };
            expect_ok(ipc::request(&Request::Ptt {
                action,
                trigger: args.trigger,
            })?)
        }
        Some(Command::Capture) => match ipc::request(&Request::Capture)? {
            Response::Captured { trigger } => {
                println!("{trigger}");
                Ok(())
            }
            Response::Error { message } => bail!(message),
            _ => bail!("неожиданный ответ демона"),
        },
        Some(Command::Type { text }) => expect_ok(ipc::request(&Request::Type { text })?),
        Some(Command::TestAsr { path }) => match ipc::request(&Request::TestAsr { path })? {
            Response::Text { text } => {
                println!("{text}");
                Ok(())
            }
            Response::Error { message } => bail!(message),
            _ => bail!("неожиданный ответ демона"),
        },
        Some(Command::TestMic) => match ipc::request(&Request::TestMic)? {
            Response::Text { text } => {
                println!("{text}");
                Ok(())
            }
            Response::Error { message } => bail!(message),
            _ => bail!("неожиданный ответ демона"),
        },
        Some(Command::Paths) => {
            println!("config: {}", paths::config_file().display());
            println!("models: {}", paths::models_dir().display());
            println!("socket: {}", paths::socket_path().display());
            println!("log:    {}", paths::log_file().display());
            Ok(())
        }
        Some(Command::Models(args)) => match args.command {
            ModelsCommand::List => {
                for spec in models::CATALOG {
                    let dir = models::model_dir(spec.id);
                    let state = if dir.join("model.onnx").exists() {
                        "installed"
                    } else {
                        "missing"
                    };
                    println!("{:<28} {:<10} {}", spec.id, state, spec.title);
                }
                Ok(())
            }
            ModelsCommand::Download { id } => models::download(&id, |written, total| {
                if total > 0 {
                    eprint!("\r  {:.0}%", written as f64 * 100.0 / total as f64);
                }
            })
            .map(|()| eprintln!()),
        },
    }
}

fn expect_ok(response: Response) -> Result<()> {
    match response {
        Response::Ok => Ok(()),
        Response::Error { message } => bail!(message),
        _ => bail!("неожиданный ответ демона"),
    }
}
