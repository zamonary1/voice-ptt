use anyhow::{bail, Context, Result};
use ort::session::Session;
use ort::value::Tensor;
use std::path::Path;
use std::sync::mpsc::{Receiver, Sender};

pub enum AsrRequest {
    Transcribe(Vec<f32>, Sender<Result<String>>),
    Shutdown,
}

pub struct AsrHandle {
    tx: Sender<AsrRequest>,
}

impl AsrHandle {
    pub fn spawn(
        model_dir: std::path::PathBuf,
        preprocessor: std::path::PathBuf,
        threads: usize,
    ) -> Result<Self> {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("asr".into())
            .spawn(move || worker(rx, model_dir, preprocessor, threads))
            .context("не удалось запустить поток ASR")?;
        Ok(Self { tx })
    }

    pub fn transcribe(&self, samples: Vec<f32>) -> Result<String> {
        let (tx, rx) = std::sync::mpsc::channel();
        self.tx
            .send(AsrRequest::Transcribe(samples, tx))
            .context("поток ASR остановлен")?;
        rx.recv().context("поток ASR не ответил")?
    }
}

impl Drop for AsrHandle {
    fn drop(&mut self) {
        let _ = self.tx.send(AsrRequest::Shutdown);
    }
}

fn worker(
    rx: Receiver<AsrRequest>,
    model_dir: std::path::PathBuf,
    preprocessor: std::path::PathBuf,
    threads: usize,
) {
    let mut engine: Option<Engine> = None;
    while let Ok(request) = rx.recv() {
        match request {
            AsrRequest::Transcribe(samples, reply) => {
                if engine.is_none() {
                    match Engine::load(&model_dir, &preprocessor, threads) {
                        Ok(loaded) => engine = Some(loaded),
                        Err(err) => {
                            let _ = reply.send(Err(err));
                            continue;
                        }
                    }
                }
                let result = engine.as_mut().unwrap().transcribe(&samples);
                let _ = reply.send(result);
            }
            AsrRequest::Shutdown => break,
        }
    }
}

struct Engine {
    preprocessor: Session,
    model: Session,
    vocab: Vec<String>,
    blank: usize,
}

impl Engine {
    fn load(model_dir: &Path, preprocessor_path: &Path, threads: usize) -> Result<Self> {
        let model_path = model_dir.join("model.onnx");
        let vocab_path = model_dir.join("vocab.txt");
        if !model_path.exists() {
            bail!("нет файла модели: {}", model_path.display());
        }
        if !vocab_path.exists() {
            bail!("нет файла словаря: {}", vocab_path.display());
        }

        let env = ort::init()
            .with_name("voice-ptt")
            .build()
            .context("ONNX Runtime")?;
        let preprocessor = Session::builder(&env)
            .map_err(|error| anyhow::anyhow!("ONNX Runtime: {error}"))?
            .with_intra_threads(threads)
            .map_err(|error| anyhow::anyhow!("ONNX Runtime: {error}"))?
            .commit_from_file(preprocessor_path)?;
        let model = Session::builder(&env)
            .map_err(|error| anyhow::anyhow!("ONNX Runtime: {error}"))?
            .with_intra_threads(threads)
            .map_err(|error| anyhow::anyhow!("ONNX Runtime: {error}"))?
            .commit_from_file(&model_path)?;

        let (vocab, blank) = load_vocab(&vocab_path)?;
        Ok(Self {
            preprocessor,
            model,
            vocab,
            blank,
        })
    }

    fn transcribe(&mut self, samples: &[f32]) -> Result<String> {
        let duration = samples.len() as f32 / 16_000.0;
        if duration < 0.4 {
            return Ok(String::new());
        }
        let peak = samples.iter().fold(0.0f32, |acc, s| acc.max(s.abs()));
        if peak < 0.02 {
            return Ok(String::new());
        }
        let samples: Vec<f32> = if peak < 0.5 {
            samples.iter().map(|s| s * (0.9 / peak)).collect()
        } else {
            samples.to_vec()
        };

        let length = samples.len() as i64;
        let waveforms = Tensor::from_array(([1usize, samples.len()], samples.into_boxed_slice()))?;
        let lengths = Tensor::from_array(([1usize], vec![length].into_boxed_slice()))?;
        let outputs = self.preprocessor.run(ort::inputs! {
            "waveforms" => waveforms,
            "waveforms_lens" => lengths,
        })?;
        let (shape, data) = outputs["features"].try_extract_tensor::<f32>()?;
        let (_, lengths) = outputs["features_lens"].try_extract_tensor::<i64>()?;
        let shape: Vec<usize> = shape.iter().map(|d| *d as usize).collect();
        let features = Tensor::from_array((shape, data.to_vec().into_boxed_slice()))?;
        let feature_lengths = Tensor::from_array(([1usize], lengths.to_vec().into_boxed_slice()))?;

        let outputs = self.model.run(ort::inputs! {
            "features" => features,
            "feature_lengths" => feature_lengths,
        })?;
        let (shape, logits) = outputs["e2e_log_probs"].try_extract_tensor::<f32>()?;
        let dims: Vec<usize> = shape.iter().map(|d| *d as usize).collect();
        let (frames, classes) = (dims[1], dims[2]);

        let mut previous = self.blank;
        let mut text = String::new();
        for frame in 0..frames {
            let row = &logits[frame * classes..(frame + 1) * classes];
            let mut best = 0usize;
            for (index, value) in row.iter().enumerate() {
                if *value > row[best] {
                    best = index;
                }
            }
            if best != previous && best != self.blank {
                if let Some(token) = self.vocab.get(best) {
                    text.push_str(token);
                }
            }
            previous = best;
        }
        Ok(text.replace('▁', " ").trim().to_string())
    }
}

fn load_vocab(path: &Path) -> Result<(Vec<String>, usize)> {
    let raw = std::fs::read_to_string(path)?;
    let mut entries: Vec<(usize, String)> = Vec::new();
    for line in raw.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let (token, index) = line
            .rsplit_once(' ')
            .with_context(|| format!("некорректная строка словаря: {line}"))?;
        entries.push((index.parse()?, token.to_string()));
    }
    let size = entries.iter().map(|(index, _)| *index).max().unwrap_or(0) + 1;
    let mut vocab = vec![String::new(); size];
    for (index, token) in entries {
        vocab[index] = token;
    }
    let blank = vocab
        .iter()
        .position(|token| token == "<blk>")
        .context("в словаре нет токена <blk>")?;
    Ok((vocab, blank))
}
