use std::path::{Path, PathBuf};

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"))
}

fn env_dir(var: &str, fallback: PathBuf) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).unwrap_or(fallback)
}

pub fn config_dir() -> PathBuf {
    env_dir("XDG_CONFIG_HOME", home().join(".config")).join("voice-ptt")
}

pub fn config_file() -> PathBuf {
    config_dir().join("config.toml")
}

pub fn cache_dir() -> PathBuf {
    env_dir("XDG_CACHE_HOME", home().join(".cache")).join("voice-ptt")
}

pub fn models_dir() -> PathBuf {
    cache_dir().join("models")
}

pub fn state_dir() -> PathBuf {
    env_dir("XDG_STATE_HOME", home().join(".local/state")).join("voice-ptt")
}

pub fn runtime_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("VOICE_PTT_RUNTIME_DIR") {
        return PathBuf::from(dir);
    }
    match std::env::var_os("XDG_RUNTIME_DIR") {
        Some(dir) => PathBuf::from(dir).join("voice-ptt"),
        None => PathBuf::from(format!("/tmp/voice-ptt-{}", unsafe { libc::getuid() })),
    }
}

pub fn socket_path() -> PathBuf {
    runtime_dir().join("sock")
}

pub fn log_file() -> PathBuf {
    state_dir().join("voice-ptt.log")
}

pub fn ensure_dir(path: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(path)
}
