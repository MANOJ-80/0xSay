use anyhow::Result;
use ndarray::{Array1, Array2, Array3};
use ort::session::Session;
use ort::value::TensorRef;
use std::collections::VecDeque;
use std::path::Path;
use std::sync::OnceLock;
use tracing::{debug, info, warn};

use crate::config::VadConfig;

use super::{rms_energy, TARGET_SAMPLE_RATE, VAD_FRAME_SAMPLES};

#[derive(Debug, Clone, PartialEq)]
pub enum VadEvent {
    SpeechStart,
    SpeechFrame(Vec<f32>),
    SpeechEnd,
}

pub trait VadDetector: Send {
    /// Returns speech probability in [0.0, 1.0] for a 512-sample (32 ms) 16 kHz frame.
    fn speech_probability(&mut self, frame: &[f32]) -> Result<f32>;
    fn reset(&mut self);
    fn name(&self) -> &'static str;
}

/// Silero VAD v5 ONNX detector (`silero_vad.onnx`).
pub struct SileroVad {
    session: Session,
    state: Array3<f32>,
    context: Vec<f32>,
}

static ORT_ENV: OnceLock<ort::environment::Environment> = OnceLock::new();

fn get_ort_env() -> Result<&'static ort::environment::Environment> {
    if let Some(env) = ORT_ENV.get() {
        return Ok(env);
    }
    let env = ort::init()
        .with_name("0xsay-vad")
        .build()
        .map_err(|e| anyhow::anyhow!("creating ort environment: {e}"))?;
    Ok(ORT_ENV.get_or_init(|| env))
}

impl SileroVad {
    const CONTEXT_LEN: usize = 64;

    pub fn from_file(path: &Path, threads: usize) -> Result<Self> {
        let env = get_ort_env()?;
        let session = Session::builder(env)
            .map_err(|e| anyhow::anyhow!("creating ort session builder: {e}"))?
            .with_intra_threads(threads.max(1))
            .map_err(|e| anyhow::anyhow!("setting ort intra threads: {e}"))?
            .commit_from_file(path)
            .map_err(|e| anyhow::anyhow!("loading Silero VAD ONNX from {}: {e}", path.display()))?;

        info!(path = %path.display(), "loaded Silero VAD ONNX model");
        Ok(Self {
            session,
            state: Array3::zeros((2, 1, 128)),
            context: vec![0.0; Self::CONTEXT_LEN],
        })
    }
}

impl VadDetector for SileroVad {
    fn speech_probability(&mut self, frame: &[f32]) -> Result<f32> {
        let mut input_vec = Vec::with_capacity(Self::CONTEXT_LEN + VAD_FRAME_SAMPLES);
        input_vec.extend_from_slice(&self.context);
        if frame.len() >= VAD_FRAME_SAMPLES {
            input_vec.extend_from_slice(&frame[..VAD_FRAME_SAMPLES]);
        } else {
            input_vec.extend_from_slice(frame);
            input_vec.resize(Self::CONTEXT_LEN + VAD_FRAME_SAMPLES, 0.0);
        }

        // Save last 64 samples as context for the next frame.
        let tail_start = input_vec.len() - Self::CONTEXT_LEN;
        self.context.copy_from_slice(&input_vec[tail_start..]);

        let input = Array2::from_shape_vec((1, input_vec.len()), input_vec)?;
        let sr = Array1::from_vec(vec![TARGET_SAMPLE_RATE as i64]);

        let input_ref = TensorRef::from_array_view(input.view())?;
        let state_ref = TensorRef::from_array_view(self.state.view())?;
        let sr_ref = TensorRef::from_array_view(sr.view())?;

        let outputs = self.session.run(ort::inputs![
            "input" => input_ref,
            "state" => state_ref,
            "sr" => sr_ref,
        ])?;

        let (_, prob_data) = outputs["output"].try_extract_tensor::<f32>()?;
        let prob = prob_data.first().copied().unwrap_or(0.0);

        let (state_shape, state_data) = outputs["stateN"].try_extract_tensor::<f32>()?;
        if state_data.len() == 2 * 128 && state_shape.len() == 3 {
            self.state = Array3::from_shape_vec((2, 1, 128), state_data.to_vec())?;
        }

        Ok(prob)
    }

    fn reset(&mut self) {
        self.state.fill(0.0);
        self.context.fill(0.0);
    }

    fn name(&self) -> &'static str {
        "silero-vad-onnx"
    }
}

/// Lightweight RMS + zero-crossing-rate VAD fallback when no ONNX model is present.
pub struct EnergyVad {
    noise_floor: f32,
}

impl EnergyVad {
    pub fn new() -> Self {
        Self { noise_floor: 0.008 }
    }
}

impl Default for EnergyVad {
    fn default() -> Self {
        Self::new()
    }
}

impl VadDetector for EnergyVad {
    fn speech_probability(&mut self, frame: &[f32]) -> Result<f32> {
        let rms = rms_energy(frame);
        // Slowly adapt noise floor when quiet
        if rms < self.noise_floor * 1.5 {
            self.noise_floor = self.noise_floor * 0.95 + rms * 0.05;
        }
        let snr = rms / self.noise_floor.max(0.002);
        let prob = ((snr - 1.5) / 3.0).clamp(0.0, 1.0);
        Ok(prob)
    }

    fn reset(&mut self) {
        self.noise_floor = 0.008;
    }

    fn name(&self) -> &'static str {
        "energy-vad-fallback"
    }
}

/// Loads Silero VAD if available in `models_dir`, otherwise falls back to `EnergyVad`.
pub fn load_vad(models_dir: &Path, threads: usize) -> Box<dyn VadDetector> {
    let silero_path = models_dir.join("silero_vad.onnx");
    if silero_path.exists() {
        match SileroVad::from_file(&silero_path, threads) {
            Ok(vad) => return Box::new(vad),
            Err(err) => warn!("failed to initialize Silero VAD, using energy fallback: {err:#}"),
        }
    } else {
        debug!(
            path = %silero_path.display(),
            "silero_vad.onnx not found; using energy VAD fallback (run `0xsay models download silero`)"
        );
    }
    Box::new(EnergyVad::new())
}

/// Segments continuous 512-sample frames into speech regions with pre-roll and hangover.
pub struct VadSegmenter {
    detector: Box<dyn VadDetector>,
    threshold: f32,
    min_speech_frames: usize,
    hangover_frames: usize,
    pre_roll_frames: usize,
    pre_roll: VecDeque<Vec<f32>>,
    pending_speech: Vec<Vec<f32>>,
    in_speech: bool,
    silence_frames: usize,
}

impl VadSegmenter {
    pub fn new(detector: Box<dyn VadDetector>, cfg: &VadConfig) -> Self {
        let frame_ms = (VAD_FRAME_SAMPLES as f32 / TARGET_SAMPLE_RATE as f32) * 1000.0; // 32 ms
        let min_speech_frames = ((cfg.min_speech_ms as f32 / frame_ms).ceil() as usize).max(1);
        let hangover_frames = ((cfg.hangover_ms as f32 / frame_ms).ceil() as usize).max(1);
        let pre_roll_frames = (cfg.pre_roll_ms as f32 / frame_ms).ceil() as usize;

        Self {
            detector,
            threshold: cfg.threshold,
            min_speech_frames,
            hangover_frames,
            pre_roll_frames,
            pre_roll: VecDeque::with_capacity(pre_roll_frames + 1),
            pending_speech: Vec::new(),
            in_speech: false,
            silence_frames: 0,
        }
    }

    pub fn detector_name(&self) -> &'static str {
        self.detector.name()
    }

    pub fn process_frame(&mut self, frame: Vec<f32>) -> Result<Vec<VadEvent>> {
        let prob = self.detector.speech_probability(&frame)?;
        let is_speech = prob >= self.threshold;
        let mut events = Vec::new();

        if self.in_speech {
            if is_speech {
                self.silence_frames = 0;
                events.push(VadEvent::SpeechFrame(frame));
            } else {
                self.silence_frames += 1;
                events.push(VadEvent::SpeechFrame(frame));
                if self.silence_frames >= self.hangover_frames {
                    self.in_speech = false;
                    self.silence_frames = 0;
                    events.push(VadEvent::SpeechEnd);
                }
            }
        } else if is_speech {
            self.pending_speech.push(frame);
            if self.pending_speech.len() >= self.min_speech_frames {
                self.in_speech = true;
                self.silence_frames = 0;
                events.push(VadEvent::SpeechStart);
                for pre in self.pre_roll.drain(..) {
                    events.push(VadEvent::SpeechFrame(pre));
                }
                for pending in self.pending_speech.drain(..) {
                    events.push(VadEvent::SpeechFrame(pending));
                }
            }
        } else {
            self.pending_speech.clear();
            if self.pre_roll_frames > 0 {
                if self.pre_roll.len() >= self.pre_roll_frames {
                    self.pre_roll.pop_front();
                }
                self.pre_roll.push_back(frame);
            }
        }

        Ok(events)
    }

    pub fn flush(&mut self) -> Vec<VadEvent> {
        let mut events = Vec::new();
        if self.in_speech {
            self.in_speech = false;
            self.silence_frames = 0;
            events.push(VadEvent::SpeechEnd);
        }
        self.pending_speech.clear();
        self.pre_roll.clear();
        self.detector.reset();
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segmenter_emits_speech_start_frames_and_end() {
        let cfg = VadConfig {
            threshold: 0.5,
            min_speech_ms: 64, // 2 frames
            hangover_ms: 64,   // 2 frames
            pre_roll_ms: 32,   // 1 frame
        };
        let mut seg = VadSegmenter::new(Box::new(EnergyVad::new()), &cfg);

        let silence = vec![0.0_f32; VAD_FRAME_SAMPLES];
        let loud = vec![0.4_f32; VAD_FRAME_SAMPLES];

        assert!(seg.process_frame(silence.clone()).unwrap().is_empty());
        assert!(seg.process_frame(loud.clone()).unwrap().is_empty());

        let evs = seg.process_frame(loud.clone()).unwrap();
        assert_eq!(evs[0], VadEvent::SpeechStart);
        // 1 pre-roll + 2 speech frames
        assert_eq!(
            evs.iter().filter(|e| matches!(e, VadEvent::SpeechFrame(_))).count(),
            3
        );

        // Two silent frames trigger hangover end
        let evs_s1 = seg.process_frame(silence.clone()).unwrap();
        assert!(!evs_s1.contains(&VadEvent::SpeechEnd));
        let evs_s2 = seg.process_frame(silence).unwrap();
        assert!(evs_s2.contains(&VadEvent::SpeechEnd));
    }
}
