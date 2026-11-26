pub mod models;

use anyhow::{bail, Context, Result};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use tracing::{debug, info, warn};

use crate::audio::TARGET_SAMPLE_RATE;
use crate::config::SttConfig;
use crate::context::WindowContext;

#[derive(Debug, Clone)]
pub struct TranscriptResult {
    pub text: String,
    #[allow(dead_code)]
    pub is_partial: bool,
}

pub trait SttEngine: Send + Sync {
    fn name(&self) -> &str;
    fn supports_streaming(&self) -> bool {
        true
    }
    fn transcribe(
        &self,
        samples: &[f32],
        ctx: &WindowContext,
        is_partial: bool,
    ) -> Result<TranscriptResult>;
}

/// External `whisper-cli` (whisper.cpp) offline engine.
pub struct WhisperCliEngine {
    bin_path: PathBuf,
    model_path: PathBuf,
    threads: usize,
    language: String,
    custom_words: Vec<String>,
}

impl WhisperCliEngine {
    pub fn discover(models_dir: &Path, cfg: &SttConfig) -> Option<Self> {
        let bin_path = which_path("whisper-cli").or_else(|| which_path("main"))?;

        let selected = if cfg.model != "auto" {
            models::model_filename(&cfg.model)
                .map(|f| models_dir.join(f))
                .filter(|p| p.exists())
        } else {
            None
        };

        let model_path = selected.or_else(|| {
            [
                models_dir.join("ggml-medium.en.bin"),
                models_dir.join("ggml-medium.en-q5_0.bin"),
                models_dir.join("ggml-small.en.bin"),
                models_dir.join("ggml-small.en-q5_1.bin"),
                models_dir.join("ggml-base.en.bin"),
                models_dir.join("ggml-tiny.en.bin"),
            ]
            .into_iter()
            .find(|p| p.exists())
        })?;

        info!(model = %model_path.display(), "using whisper-cli offline STT");
        Some(Self {
            bin_path,
            model_path,
            threads: cfg.threads.max(1),
            language: cfg.language.clone(),
            custom_words: cfg.custom_words.clone(),
        })
    }
}

impl SttEngine for WhisperCliEngine {
    fn name(&self) -> &str {
        "whisper-cli"
    }

    fn transcribe(
        &self,
        samples: &[f32],
        ctx: &WindowContext,
        is_partial: bool,
    ) -> Result<TranscriptResult> {
        if samples.is_empty() {
            return Ok(TranscriptResult {
                text: String::new(),
                is_partial,
            });
        }

        let tmp = tempfile::Builder::new()
            .prefix("0xsay-")
            .suffix(".wav")
            .tempfile()?;
        write_wav_16k_mono(tmp.path(), samples)?;

        let beam_size = if is_partial { "1" } else { "5" };
        let mut cmd = Command::new(&self.bin_path);
        cmd.args([
            "-m",
            &self.model_path.to_string_lossy(),
            "-f",
            &tmp.path().to_string_lossy(),
            "-t",
            &self.threads.to_string(),
            "-l",
            &self.language,
            "-bs",
            beam_size,
            "--no-timestamps",
            "-nt",
        ]);

        let mut prompt_terms: Vec<&str> = ctx.vocabulary_hints().to_vec();
        for w in &self.custom_words {
            if !w.trim().is_empty() {
                prompt_terms.push(w.as_str());
            }
        }
        if !prompt_terms.is_empty() {
            cmd.args(["--prompt", &prompt_terms.join(", ")]);
        }

        let out = cmd.output().context("running whisper-cli")?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            bail!("whisper-cli failed: {err}");
        }

        let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
        Ok(TranscriptResult { text, is_partial })
    }
}

/// External `sherpa-onnx-offline` / `sherpa-onnx` CLI engine for Parakeet & SenseVoice models.
pub struct SherpaCliEngine {
    bin_path: PathBuf,
    model_path: PathBuf,
    tokens_path: PathBuf,
    threads: usize,
    engine_kind: &'static str,
}

impl SherpaCliEngine {
    pub fn discover(models_dir: &Path, cfg: &SttConfig) -> Option<Self> {
        let bin_path = which_path("sherpa-onnx-offline")?;
        let sense_model = models_dir.join("sense-voice-small-int8.onnx");
        let sense_tokens = models_dir.join("sense-voice-tokens.txt");
        if sense_model.exists() && sense_tokens.exists() {
            info!(model = %sense_model.display(), "using sherpa-onnx-offline SenseVoice");
            return Some(Self {
                bin_path,
                model_path: sense_model,
                tokens_path: sense_tokens,
                threads: cfg.threads.max(1),
                engine_kind: "sensevoice-sherpa",
            });
        }
        let parakeet_model = models_dir.join("parakeet-tdt.onnx");
        let parakeet_tokens = models_dir.join("parakeet-tokens.txt");
        if parakeet_model.exists() && parakeet_tokens.exists() {
            info!(model = %parakeet_model.display(), "using sherpa-onnx-offline Parakeet");
            return Some(Self {
                bin_path,
                model_path: parakeet_model,
                tokens_path: parakeet_tokens,
                threads: cfg.threads.max(1),
                engine_kind: "parakeet-sherpa",
            });
        }
        None
    }
}

impl SttEngine for SherpaCliEngine {
    fn name(&self) -> &str {
        self.engine_kind
    }

    fn transcribe(
        &self,
        samples: &[f32],
        _ctx: &WindowContext,
        is_partial: bool,
    ) -> Result<TranscriptResult> {
        if samples.is_empty() {
            return Ok(TranscriptResult {
                text: String::new(),
                is_partial,
            });
        }
        let tmp = tempfile::Builder::new()
            .prefix("0xsay-")
            .suffix(".wav")
            .tempfile()?;
        write_wav_16k_mono(tmp.path(), samples)?;

        let out = Command::new(&self.bin_path)
            .args([
                &format!("--num-threads={}", self.threads),
                &format!("--tokens={}", self.tokens_path.display()),
                &format!("--sense-voice-model={}", self.model_path.display()),
                &tmp.path().to_string_lossy().into_owned(),
            ])
            .output()
            .context("running sherpa-onnx-offline")?;

        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            bail!("sherpa-onnx-offline failed: {err}");
        }

        // sherpa-onnx-offline prints JSON or text lines; take the last non-empty line.
        let stdout = String::from_utf8_lossy(&out.stdout);
        let text = stdout
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("")
            .trim()
            .to_string();

        Ok(TranscriptResult { text, is_partial })
    }
}

/// Fallback engine when no local STT model/binary is installed yet.
pub struct UnconfiguredSttEngine {
    models_dir: PathBuf,
}

impl SttEngine for UnconfiguredSttEngine {
    fn name(&self) -> &str {
        "unconfigured"
    }

    fn supports_streaming(&self) -> bool {
        false
    }

    fn transcribe(
        &self,
        _samples: &[f32],
        _ctx: &WindowContext,
        is_partial: bool,
    ) -> Result<TranscriptResult> {
        if is_partial {
            return Ok(TranscriptResult {
                text: String::new(),
                is_partial: true,
            });
        }
        bail!(
            "no offline STT model/runner found in {}. Run `0xsay models download whisper-tiny` (or `sensevoice`) and ensure `whisper-cli` or `sherpa-onnx-offline` is in PATH.",
            self.models_dir.display()
        )
    }
}

pub fn load_stt_engine(models_dir: &Path, cfg: &SttConfig) -> Box<dyn SttEngine> {
    let pref = cfg.engine.to_lowercase();
    if pref == "auto" || pref == "sensevoice" || pref == "parakeet" {
        if let Some(engine) = SherpaCliEngine::discover(models_dir, cfg) {
            return Box::new(engine);
        }
    }
    if pref == "auto" || pref == "whisper" {
        if let Some(engine) = WhisperCliEngine::discover(models_dir, cfg) {
            return Box::new(engine);
        }
    }
    warn!(
        dir = %models_dir.display(),
        "no offline STT model/runner discovered; starting in unconfigured STT mode"
    );
    debug!("supported runners: whisper-cli, sherpa-onnx-offline");
    Box::new(UnconfiguredSttEngine {
        models_dir: models_dir.to_path_buf(),
    })
}

fn which_path(bin: &str) -> Option<PathBuf> {
    let local_bin = crate::config::Config::data_dir().join("bin").join(bin);
    if local_bin.exists() {
        return Some(local_bin);
    }
    let out = Command::new("which").arg(bin).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let p = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if p.is_empty() {
        None
    } else {
        Some(PathBuf::from(p))
    }
}

pub fn write_wav_16k_mono(path: &Path, samples: &[f32]) -> Result<()> {
    let mut f = std::fs::File::create(path)?;
    let num_samples = samples.len() as u32;
    let data_bytes = num_samples * 2;
    let file_bytes = 36 + data_bytes;

    f.write_all(b"RIFF")?;
    f.write_all(&file_bytes.to_le_bytes())?;
    f.write_all(b"WAVE")?;
    f.write_all(b"fmt ")?;
    f.write_all(&16u32.to_le_bytes())?; // PCM chunk size
    f.write_all(&1u16.to_le_bytes())?; // PCM format
    f.write_all(&1u16.to_le_bytes())?; // Mono
    f.write_all(&TARGET_SAMPLE_RATE.to_le_bytes())?;
    f.write_all(&(TARGET_SAMPLE_RATE * 2).to_le_bytes())?;
    f.write_all(&2u16.to_le_bytes())?; // Block align
    f.write_all(&16u16.to_le_bytes())?; // Bits per sample
    f.write_all(b"data")?;
    f.write_all(&data_bytes.to_le_bytes())?;

    for &s in samples {
        let clamped = s.clamp(-1.0, 1.0);
        let pcm = (clamped * 32767.0) as i16;
        f.write_all(&pcm.to_le_bytes())?;
    }
    f.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_valid_wav_header() {
        let tmp = tempfile::NamedTempFile::new().unwrap();
        let samples = vec![0.0_f32; 160];
        write_wav_16k_mono(tmp.path(), &samples).unwrap();
        let bytes = std::fs::read(tmp.path()).unwrap();
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"WAVE");
        assert_eq!(bytes.len(), 44 + 320);
    }
}
