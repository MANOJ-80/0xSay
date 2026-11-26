use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub hotkey: HotkeyConfig,
    pub audio: AudioConfig,
    pub vad: VadConfig,
    pub stt: SttConfig,
    pub inject: InjectConfig,
    pub postprocess: PostprocessConfig,
    pub ui: UiConfig,
    pub snippets: HashMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct HotkeyConfig {
    /// "toggle" or "push_to_talk"
    pub mode: TriggerMode,
    /// Key combination for evdev / portal binding, e.g. "Super+Alt+D" or "F9"
    pub dictation_key: String,
    /// Key combination for Voice-to-Edit command mode
    pub command_key: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TriggerMode {
    Toggle,
    PushToTalk,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioConfig {
    pub sample_rate: u32,
    pub duck_audio: bool,
    /// Target volume factor while recording (0.0 to 1.0, e.g. 0.25 = 25% of original)
    pub duck_factor: f32,
    /// Optional PipeWire/ALSA source name
    pub input_device: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct VadConfig {
    /// Speech probability threshold for Silero VAD (0.0 - 1.0)
    pub threshold: f32,
    /// Minimum speech duration in ms before emitting
    pub min_speech_ms: u32,
    /// Silence hangover in ms before closing a speech segment
    pub hangover_ms: u32,
    /// Pre-roll buffer in ms to keep before speech onset
    pub pre_roll_ms: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SttConfig {
    /// "sensevoice", "parakeet", "whisper", or "auto"
    pub engine: String,
    /// Specific model id ("auto", "whisper-tiny", "whisper-base", "whisper-small-q5", "whisper-medium-q5")
    pub model: String,
    /// Commit and inject stable segments while speaking instead of waiting until stop
    pub live_inject: bool,
    /// Streaming partial transcription interval in ms
    pub stream_chunk_ms: u64,
    /// Number of threads for ONNX Runtime / whisper-cli CPU inference
    pub threads: usize,
    /// Language hint ("en", "auto", etc.)
    pub language: String,
    /// Custom vocabulary / hotwords for context hints
    pub custom_words: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct InjectConfig {
    /// Restore clipboard contents after pasting
    pub restore_clipboard: bool,
    /// Delay in ms before restoring clipboard after paste keystroke
    pub restore_delay_ms: u64,
    /// Prefer uinput direct paste (Ctrl+V / Ctrl+Shift+V)
    pub use_uinput: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PostprocessConfig {
    pub clean_self_corrections: bool,
    pub remove_fillers: bool,
    pub context_aware_formatting: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct UiConfig {
    pub show_tray: bool,
    pub show_floating_indicator: bool,
}

impl Default for Config {
    fn default() -> Self {
        let mut snippets = HashMap::new();
        snippets.insert("shrug".to_string(), "¯\\_(ツ)_/¯".to_string());
        snippets.insert("date today".to_string(), "{{date}}".to_string());
        snippets.insert("time now".to_string(), "{{time}}".to_string());

        Self {
            hotkey: HotkeyConfig::default(),
            audio: AudioConfig::default(),
            vad: VadConfig::default(),
            stt: SttConfig::default(),
            inject: InjectConfig::default(),
            postprocess: PostprocessConfig::default(),
            ui: UiConfig::default(),
            snippets,
        }
    }
}

impl Default for HotkeyConfig {
    fn default() -> Self {
        Self {
            mode: TriggerMode::Toggle,
            dictation_key: "F9".to_string(),
            command_key: "Shift+F9".to_string(),
        }
    }
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            sample_rate: 16_000,
            duck_audio: true,
            duck_factor: 0.25,
            input_device: None,
        }
    }
}

impl Default for VadConfig {
    fn default() -> Self {
        Self {
            threshold: 0.5,
            min_speech_ms: 120,
            hangover_ms: 450,
            pre_roll_ms: 200,
        }
    }
}

impl Default for SttConfig {
    fn default() -> Self {
        Self {
            engine: "auto".to_string(),
            model: "auto".to_string(),
            live_inject: true,
            stream_chunk_ms: 500,
            threads: 8,
            language: "en".to_string(),
            custom_words: Vec::new(),
        }
    }
}

impl Default for InjectConfig {
    fn default() -> Self {
        Self {
            restore_clipboard: true,
            restore_delay_ms: 180,
            use_uinput: true,
        }
    }
}

impl Default for PostprocessConfig {
    fn default() -> Self {
        Self {
            clean_self_corrections: true,
            remove_fillers: true,
            context_aware_formatting: true,
        }
    }
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            show_tray: true,
            show_floating_indicator: true,
        }
    }
}

impl Config {
    pub fn config_path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("~/.config"))
            .join("0xsay")
            .join("config.toml")
    }

    pub fn data_dir() -> PathBuf {
        dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("~/.local/share"))
            .join("0xsay")
    }

    pub fn models_dir() -> PathBuf {
        Self::data_dir().join("models")
    }

    pub fn runtime_socket_path() -> PathBuf {
        dirs::runtime_dir()
            .unwrap_or_else(std::env::temp_dir)
            .join("0xsay.sock")
    }

    pub fn load_or_create(path: Option<&Path>) -> Result<Self> {
        let target = path.map(PathBuf::from).unwrap_or_else(Self::config_path);
        if !target.exists() {
            let cfg = Self::default();
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let toml_str = toml::to_string_pretty(&cfg)?;
            std::fs::write(&target, toml_str)?;
            return Ok(cfg);
        }
        let raw = std::fs::read_to_string(&target)
            .with_context(|| format!("reading config at {}", target.display()))?;
        let cfg: Self = toml::from_str(&raw)
            .with_context(|| format!("parsing config at {}", target.display()))?;
        Ok(cfg)
    }
}
