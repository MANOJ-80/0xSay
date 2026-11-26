pub mod capture;
pub mod ducking;
pub mod vad;

pub const TARGET_SAMPLE_RATE: u32 = 16_000;
/// Silero VAD v5 expects 512 samples (32 ms) per frame at 16 kHz.
pub const VAD_FRAME_SAMPLES: usize = 512;

/// Compute RMS energy of a normalized f32 audio slice.
pub fn rms_energy(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum_sq: f32 = samples.iter().map(|s| s * s).sum();
    (sum_sq / samples.len() as f32).sqrt()
}
