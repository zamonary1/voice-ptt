use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::paths;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Trigger {
    Button(u16),
    Key(u16),
}

impl Trigger {
    pub fn parse(raw: &str) -> Result<Self> {
        let raw = raw.trim();
        let (kind, name) = raw
            .split_once(':')
            .with_context(|| format!("триггер должен быть вида mouse:side или key:F13: {raw}"))?;
        match kind {
            "mouse" => Ok(Self::Button(parse_button(name)?)),
            "key" => Ok(Self::Key(parse_key(name)?)),
            _ => bail!("неизвестный тип триггера: {kind}"),
        }
    }

    pub fn is_modifier(self) -> bool {
        matches!(self, Self::Key(code) if matches!(code, 29 | 97 | 42 | 54 | 56 | 100 | 125 | 126))
    }

    pub fn to_config_string(self) -> String {
        match self {
            Self::Button(code) => format!("mouse:{}", button_name(code)),
            Self::Key(code) => format!("key:{}", key_name(code)),
        }
    }
}

fn button_name(code: u16) -> String {
    match code {
        272 => "left".into(),
        273 => "right".into(),
        274 => "middle".into(),
        275 => "side".into(),
        276 => "extra".into(),
        277 => "forward".into(),
        278 => "back".into(),
        279 => "task".into(),
        other => other.to_string(),
    }
}

fn key_name(code: u16) -> String {
    let name = match code {
        1 => "Escape",
        2 => "1",
        3 => "2",
        4 => "3",
        5 => "4",
        6 => "5",
        7 => "6",
        8 => "7",
        9 => "8",
        10 => "9",
        11 => "0",
        12 => "Minus",
        13 => "Equal",
        16 => "Q",
        17 => "W",
        18 => "E",
        19 => "R",
        20 => "T",
        21 => "Y",
        22 => "U",
        23 => "I",
        24 => "O",
        25 => "P",
        26 => "LeftBrace",
        27 => "RightBrace",
        30 => "A",
        31 => "S",
        32 => "D",
        33 => "F",
        34 => "G",
        35 => "H",
        36 => "J",
        37 => "K",
        38 => "L",
        39 => "Semicolon",
        40 => "Apostrophe",
        41 => "Grave",
        43 => "Backslash",
        44 => "Z",
        45 => "X",
        46 => "C",
        47 => "V",
        48 => "B",
        49 => "N",
        50 => "M",
        51 => "Comma",
        52 => "Dot",
        53 => "Slash",
        57 => "Space",
        29 => "LeftCtrl",
        97 => "RightCtrl",
        42 => "LeftShift",
        54 => "RightShift",
        56 => "LeftAlt",
        100 => "RightAlt",
        125 => "LeftMeta",
        126 => "RightMeta",
        59..=68 => return format!("F{}", code - 58),
        87 => "F11",
        88 => "F12",
        183..=194 => return format!("F{}", code - 170),
        119 => "Pause",
        70 => "ScrollLock",
        110 => "Insert",
        102 => "Home",
        104 => "PageUp",
        111 => "Delete",
        107 => "End",
        109 => "PageDown",
        127 => "Compose",
        other => return other.to_string(),
    };
    name.to_string()
}

fn parse_button(name: &str) -> Result<u16> {
    let code = match name {
        "left" => 272,
        "right" => 273,
        "middle" => 274,
        "side" => 275,
        "extra" => 276,
        "forward" => 277,
        "back" => 278,
        "task" => 279,
        _ => name
            .parse::<u16>()
            .with_context(|| format!("неизвестная кнопка мыши: {name}"))?,
    };
    Ok(code)
}

fn parse_key(name: &str) -> Result<u16> {
    let code = match name.to_ascii_uppercase().as_str() {
        "ESC" | "ESCAPE" => 1,
        "1" => 2,
        "2" => 3,
        "3" => 4,
        "4" => 5,
        "5" => 6,
        "6" => 7,
        "7" => 8,
        "8" => 9,
        "9" => 10,
        "0" => 11,
        "MINUS" | "-" => 12,
        "EQUAL" | "=" => 13,
        "Q" => 16,
        "W" => 17,
        "E" => 18,
        "R" => 19,
        "T" => 20,
        "Y" => 21,
        "U" => 22,
        "I" => 23,
        "O" => 24,
        "P" => 25,
        "LEFTBRACE" | "LEFT_BRACE" | "LBRACKET" | "[" => 26,
        "RIGHTBRACE" | "RIGHT_BRACE" | "RBRACKET" | "]" => 27,
        "A" => 30,
        "S" => 31,
        "D" => 32,
        "F" => 33,
        "G" => 34,
        "H" => 35,
        "J" => 36,
        "K" => 37,
        "L" => 38,
        "SEMICOLON" | ";" => 39,
        "APOSTROPHE" | "'" => 40,
        "GRAVE" | "`" => 41,
        "BACKSLASH" | "\\" => 43,
        "Z" => 44,
        "X" => 45,
        "C" => 46,
        "V" => 47,
        "B" => 48,
        "N" => 49,
        "M" => 50,
        "COMMA" | "," => 51,
        "DOT" | "." => 52,
        "SLASH" | "/" => 53,
        "SPACE" => 57,
        "CTRL" | "LEFTCTRL" | "LEFT_CONTROL" => 29,
        "RIGHTCTRL" | "RIGHT_CONTROL" => 97,
        "SHIFT" | "LEFTSHIFT" | "LEFT_SHIFT" => 42,
        "RIGHTSHIFT" | "RIGHT_SHIFT" => 54,
        "ALT" | "LEFTALT" | "LEFT_ALT" => 56,
        "RIGHTALT" | "ALTGR" | "RIGHT_ALT" => 100,
        "SUPER" | "META" | "LEFTMETA" | "LEFT_META" => 125,
        "RIGHTMETA" | "RIGHT_META" => 126,
        "F1" => 59,
        "F2" => 60,
        "F3" => 61,
        "F4" => 62,
        "F5" => 63,
        "F6" => 64,
        "F7" => 65,
        "F8" => 66,
        "F9" => 67,
        "F10" => 68,
        "F11" => 87,
        "F12" => 88,
        "F13" => 183,
        "F14" => 184,
        "F15" => 185,
        "F16" => 186,
        "F17" => 187,
        "F18" => 188,
        "F19" => 189,
        "F20" => 190,
        "F21" => 191,
        "F22" => 192,
        "F23" => 193,
        "F24" => 194,
        "PAUSE" => 119,
        "SCROLLLOCK" => 70,
        "INSERT" => 110,
        "HOME" => 102,
        "PAGEUP" => 104,
        "DELETE" => 111,
        "END" => 107,
        "PAGEDOWN" => 109,
        "COMPOSE" => 127,
        _ => name.parse::<u16>().with_context(|| {
            format!("неизвестная клавиша: {name} (можно указать код, например key:183)")
        })?,
    };
    Ok(code)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub model: ModelConfig,
    pub input: InputConfig,
    pub output: OutputConfig,
    pub audio: AudioConfig,
    pub ui: UiConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ModelConfig {
    pub id: String,
    pub path: Option<PathBuf>,
    pub threads: usize,
    pub keep_loaded: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct InputConfig {
    pub backend: InputBackend,
    pub triggers: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct OutputConfig {
    pub method: OutputMethod,
    pub send_enter: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioConfig {
    pub device: Option<String>,
    pub sample_rate: u32,
    pub preroll_ms: u32,
    pub keep_warm_ms: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct UiConfig {
    pub beep: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InputBackend {
    Auto,
    Evdev,
    Hyprland,
    Portal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OutputMethod {
    Auto,
    Type,
    Paste,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            model: ModelConfig::default(),
            input: InputConfig::default(),
            output: OutputConfig::default(),
            audio: AudioConfig::default(),
            ui: UiConfig::default(),
        }
    }
}

impl Default for ModelConfig {
    fn default() -> Self {
        Self {
            id: "gigaam-v4-e2e-ctc-int8".into(),
            path: None,
            threads: 2,
            keep_loaded: true,
        }
    }
}

impl Default for InputConfig {
    fn default() -> Self {
        Self {
            backend: InputBackend::Auto,
            triggers: vec!["mouse:side".into(), "mouse:extra".into()],
        }
    }
}

impl Default for OutputConfig {
    fn default() -> Self {
        Self {
            method: OutputMethod::Auto,
            send_enter: false,
        }
    }
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            device: None,
            sample_rate: 16_000,
            preroll_ms: 300,
            keep_warm_ms: 1_500,
        }
    }
}

impl Default for UiConfig {
    fn default() -> Self {
        Self { beep: true }
    }
}

impl Config {
    pub fn load() -> Result<Self> {
        let path = paths::config_file();
        if !path.exists() {
            let cfg = Self::default();
            cfg.save()?;
            return Ok(cfg);
        }
        let raw = std::fs::read_to_string(&path)
            .with_context(|| format!("не удалось прочитать {}", path.display()))?;
        let cfg: Config = toml::from_str(&raw)
            .with_context(|| format!("не удалось разобрать {}", path.display()))?;
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn save(&self) -> Result<()> {
        let path = paths::config_file();
        paths::ensure_dir(path.parent().unwrap())?;
        let text = toml::to_string_pretty(self)?;
        std::fs::write(&path, text)
            .with_context(|| format!("не удалось записать {}", path.display()))?;
        Ok(())
    }

    pub fn triggers(&self) -> Result<Vec<Trigger>> {
        self.input
            .triggers
            .iter()
            .map(|t| Trigger::parse(t))
            .collect()
    }

    pub fn validate(&self) -> Result<()> {
        if self.audio.sample_rate < 8_000 || self.audio.sample_rate > 192_000 {
            bail!("audio.sample_rate вне разумных пределов");
        }
        if self.model.threads == 0 {
            bail!("model.threads должен быть больше нуля");
        }
        self.triggers()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_mouse_and_key_triggers() {
        assert_eq!(Trigger::parse("mouse:side").unwrap(), Trigger::Button(275));
        assert_eq!(Trigger::parse("mouse:extra").unwrap(), Trigger::Button(276));
        assert_eq!(Trigger::parse("key:F13").unwrap(), Trigger::Key(183));
        assert_eq!(Trigger::parse("key:183").unwrap(), Trigger::Key(183));
    }

    #[test]
    fn renders_trigger_names() {
        assert_eq!(Trigger::Button(275).to_config_string(), "mouse:side");
        assert_eq!(Trigger::Key(183).to_config_string(), "key:F13");
        assert_eq!(Trigger::Key(44).to_config_string(), "key:Z");
        assert_eq!(Trigger::Key(45).to_config_string(), "key:X");
        assert_eq!(Trigger::Key(2).to_config_string(), "key:1");
    }

    #[test]
    fn parses_letters_and_digits() {
        assert_eq!(Trigger::parse("key:Z").unwrap(), Trigger::Key(44));
        assert_eq!(Trigger::parse("key:x").unwrap(), Trigger::Key(45));
        assert_eq!(Trigger::parse("key:1").unwrap(), Trigger::Key(2));
        assert_eq!(Trigger::parse("key:Space").unwrap(), Trigger::Key(57));
    }

    #[test]
    fn rejects_unknown_trigger() {
        assert!(Trigger::parse("joystick:1").is_err());
        assert!(Trigger::parse("mouse:unknown").is_err());
        assert!(Trigger::parse("key:unknown").is_err());
    }
}
