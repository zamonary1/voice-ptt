use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};

use crate::config::ModelConfig;
use crate::paths;

pub struct ModelFile {
    pub name: &'static str,
    pub source: &'static str,
    pub sha256: &'static str,
}

pub struct ModelSpec {
    pub id: &'static str,
    pub title: &'static str,
    pub files: &'static [ModelFile],
}

pub const GIGAAM_V4_CTC_INT8: ModelSpec = ModelSpec {
    id: "gigaam-v4-e2e-ctc-int8",
    title: "GigaAM v4 e2e CTC int8",
    files: &[
        ModelFile {
            name: "model.onnx",
            source: "v4_ctc.int8.onnx",
            sha256: "0baf443323183ebd8570fdf22c2221820dd37a2d4f2e22cd44ba53c35ea7479a",
        },
        ModelFile {
            name: "vocab.txt",
            source: "v4_ctc_e2e_vocab.txt",
            sha256: "c6a37fab667d53c37e66835c90083808daa116c3993c5e93ce518b5a3896de6e",
        },
    ],
};

pub const CATALOG: &[&ModelSpec] = &[&GIGAAM_V4_CTC_INT8];

pub fn find(id: &str) -> Option<&'static ModelSpec> {
    CATALOG.iter().copied().find(|spec| spec.id == id)
}

pub fn model_dir(id: &str) -> PathBuf {
    paths::models_dir().join(id)
}

pub fn shared_preprocessor() -> PathBuf {
    paths::models_dir().join("_shared").join("preprocess.onnx")
}

pub fn resolve(cfg: &ModelConfig) -> Result<PathBuf> {
    if let Some(path) = &cfg.path {
        return normalize_override(path);
    }
    let dir = model_dir(&cfg.id);
    if !dir.join("model.onnx").exists() {
        bail!(
            "модель {} не найдена в {} — запусти `voice-ptt models download {}`",
            cfg.id,
            dir.display(),
            cfg.id
        );
    }
    Ok(dir)
}

fn normalize_override(path: &Path) -> Result<PathBuf> {
    let path = path.to_path_buf();
    if path.is_dir() {
        return Ok(path);
    }
    if path.is_file() {
        return Ok(path.parent().unwrap().to_path_buf());
    }
    bail!("путь к модели не существует: {}", path.display())
}

pub fn ensure_preprocessor() -> Result<PathBuf> {
    let cached = shared_preprocessor();
    if cached.exists() {
        return Ok(cached);
    }
    if let Some(dir) = cached.parent() {
        paths::ensure_dir(dir)?;
    }
    let bundled = bundled_asset("gigaam_v4_conv.onnx");
    std::fs::copy(&bundled, &cached).with_context(|| {
        format!(
            "не удалось скопировать препроцессор из {}",
            bundled.display()
        )
    })?;
    Ok(cached)
}

pub fn bundled_asset(name: &str) -> PathBuf {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("assets").join(name));
            candidates.push(dir.join("../assets").join(name));
            candidates.push(dir.join("../share/voice-ptt").join(name));
        }
    }
    candidates.push(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("assets")
            .join(name),
    );
    for candidate in &candidates {
        if candidate.exists() {
            return candidate.clone();
        }
    }
    candidates.remove(0)
}

pub fn download(id: &str, mut on_progress: impl FnMut(u64, u64)) -> Result<()> {
    use anyhow::Context;
    use sha2::{Digest, Sha256};
    use std::io::{Read, Write};

    let spec = find(id).with_context(|| format!("неизвестная модель: {id}"))?;
    let dir = model_dir(id);
    paths::ensure_dir(&dir)?;
    for file in spec.files {
        let target = dir.join(file.name);
        if target.exists() {
            println!("{} уже скачан", file.name);
            continue;
        }
        let url = format!(
            "https://huggingface.co/istupakov/gigaam-v4-onnx/resolve/main/{}",
            file.source
        );
        println!("скачиваю {}…", file.name);
        let response = ureq::get(&url)
            .call()
            .with_context(|| format!("запрос {url}"))?;
        let total: u64 = response
            .header("Content-Length")
            .and_then(|value| value.parse().ok())
            .unwrap_or(0);
        let tmp = target.with_extension("part");
        let mut reader = response.into_reader();
        let mut writer = std::fs::File::create(&tmp)?;
        let mut hasher = Sha256::new();
        let mut buffer = vec![0u8; 1 << 16];
        let mut written = 0u64;
        loop {
            let read = reader.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            writer.write_all(&buffer[..read])?;
            hasher.update(&buffer[..read]);
            written += read as u64;
            if total > 0 {
                on_progress(written, total);
            }
        }
        on_progress(written, total);
        let digest = format!("{:x}", hasher.finalize());
        if digest != file.sha256 {
            let _ = std::fs::remove_file(&tmp);
            bail!(
                "не совпала контрольная сумма {} (получено {digest})",
                file.name
            );
        }
        std::fs::rename(&tmp, &target)?;
    }
    Ok(())
}
