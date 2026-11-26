use anyhow::{bail, Context, Result};
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use tracing::info;

#[derive(Debug, Clone)]
pub struct ModelSpec {
    pub id: &'static str,
    pub description: &'static str,
    pub filename: &'static str,
    pub url: &'static str,
}

pub const AVAILABLE_MODELS: &[ModelSpec] = &[
    ModelSpec {
        id: "silero",
        description: "Silero VAD v5 ONNX (~2.2 MB) for 16 kHz speech/silence detection",
        filename: "silero_vad.onnx",
        url: "https://github.com/snakers4/silero-vad/raw/master/src/silero_vad/data/silero_vad.onnx",
    },
    ModelSpec {
        id: "sensevoice",
        description: "SenseVoice-Small int8 ONNX (~228 MB) multilingual fast CPU STT",
        filename: "sense-voice-small-int8.onnx",
        url: "https://huggingface.co/csukuangfj/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17/resolve/main/model.int8.onnx",
    },
    ModelSpec {
        id: "sensevoice-tokens",
        description: "SenseVoice-Small tokens.txt",
        filename: "sense-voice-tokens.txt",
        url: "https://huggingface.co/csukuangfj/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17/resolve/main/tokens.txt",
    },
    ModelSpec {
        id: "whisper-tiny",
        description: "Whisper tiny.en ggml (~75 MB) fast, lower accuracy",
        filename: "ggml-tiny.en.bin",
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-tiny.en.bin",
    },
    ModelSpec {
        id: "whisper-base",
        description: "Whisper base.en ggml (~148 MB) balanced speed and accuracy",
        filename: "ggml-base.en.bin",
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.en.bin",
    },
    ModelSpec {
        id: "whisper-small-q5",
        description: "Whisper small.en q5_1 ggml (~190 MB) high accuracy on CPU",
        filename: "ggml-small.en-q5_1.bin",
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small.en-q5_1.bin",
    },
    ModelSpec {
        id: "whisper-medium-q5",
        description: "Whisper medium.en q5_0 ggml (~539 MB) highest English accuracy on CPU",
        filename: "ggml-medium.en-q5_0.bin",
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-medium.en-q5_0.bin",
    },
];

pub fn list_models(models_dir: &Path) -> Vec<(&'static ModelSpec, bool)> {
    AVAILABLE_MODELS
        .iter()
        .map(|spec| (spec, models_dir.join(spec.filename).exists()))
        .collect()
}

pub fn model_filename(id: &str) -> Option<&'static str> {
    AVAILABLE_MODELS
        .iter()
        .find(|m| m.id == id)
        .map(|m| m.filename)
}

pub fn download_model(id: &str, models_dir: &Path) -> Result<PathBuf> {
    if id == "sensevoice" {
        let model_path = download_single("sensevoice", models_dir)?;
        let _ = download_single("sensevoice-tokens", models_dir)?;
        return Ok(model_path);
    }
    download_single(id, models_dir)
}

fn download_single(id: &str, models_dir: &Path) -> Result<PathBuf> {
    let spec = AVAILABLE_MODELS
        .iter()
        .find(|m| m.id == id)
        .with_context(|| format!("unknown model id `{id}`"))?;

    std::fs::create_dir_all(models_dir)?;
    let dest = models_dir.join(spec.filename);
    if dest.exists() {
        info!(path = %dest.display(), "model already downloaded");
        return Ok(dest);
    }

    info!(id = spec.id, url = spec.url, "downloading model");
    let resp = ureq::get(spec.url)
        .call()
        .with_context(|| format!("downloading {}", spec.url))?;

    if resp.status() >= 400 {
        bail!("HTTP {} downloading {}", resp.status(), spec.url);
    }

    let tmp_path = dest.with_extension("part");
    let mut reader = resp.into_reader();
    let mut file = File::create(&tmp_path)?;
    let mut buf = [0u8; 64 * 1024];
    let mut total: u64 = 0;

    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])?;
        total += n as u64;
    }
    file.flush()?;
    std::fs::rename(&tmp_path, &dest)?;
    info!(path = %dest.display(), bytes = total, "model download complete");
    Ok(dest)
}
