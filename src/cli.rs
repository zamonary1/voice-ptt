use clap::{Args, Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "voice-ptt", version, about = "Голосовой ввод на GigaAM v4")]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Subcommand)]
pub enum Command {
    /// Запустить фоновый демон
    Daemon(DaemonArgs),
    /// Открыть окно настроек
    Gui,
    /// Показать состояние демона
    Status,
    /// Показать устройства ввода, доступные демону
    Devices,
    /// Перечитать конфиг
    Reload,
    /// Имитировать нажатие/отпускание триггера (для биндов Hyprland)
    Ptt(PttArgs),
    /// Захватить следующее нажатие и напечатать его
    Capture,
    /// Вставить текст через активный output-бэкенд
    Type { text: String },
    /// Распознать WAV-файл (16 кГц, моно)
    TestAsr { path: PathBuf },
    /// Записать 3 секунды с микрофона и показать уровень
    TestMic,
    /// Показать путь к конфигу и кэшу
    Paths,
    /// Управление моделями
    Models(ModelsArgs),
}

#[derive(Args)]
pub struct DaemonArgs {
    /// Запустить без демонизации (для systemd/exec-once)
    #[arg(long, default_value_t = true, hide = true)]
    pub foreground: bool,
}

#[derive(Args)]
pub struct PttArgs {
    #[arg(value_parser = ["down", "up"])]
    pub action: String,
    /// Имя триггера из конфига (например, side)
    #[arg(long)]
    pub trigger: String,
}

#[derive(Args)]
pub struct ModelsArgs {
    #[command(subcommand)]
    pub command: ModelsCommand,
}

#[derive(Subcommand)]
pub enum ModelsCommand {
    /// Список моделей и их состояние
    List,
    /// Скачать модель в кэш
    Download { id: String },
}
