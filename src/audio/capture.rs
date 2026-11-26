use anyhow::{bail, Context, Result};
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::sync::mpsc;
use tracing::{debug, warn};

use super::{TARGET_SAMPLE_RATE, VAD_FRAME_SAMPLES};

/// Streams 16 kHz mono f32 PCM frames from PipeWire (`pw-record`) or ALSA (`arecord`).
pub struct AudioCapturer {
    stop_flag: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl AudioCapturer {
    pub fn start(
        device: Option<String>,
        sample_rate: u32,
        tx: mpsc::Sender<Vec<f32>>,
    ) -> Result<Self> {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stop_flag);

        let backend = detect_capture_backend()?;
        debug!(?backend, sample_rate, "starting audio capture");

        let handle = std::thread::Builder::new()
            .name("0xsay-audio-capture".to_string())
            .spawn(move || {
                if let Err(err) = run_capture_loop(backend, device.as_deref(), sample_rate, stop_clone, tx) {
                    warn!("audio capture loop ended with error: {err:#}");
                }
            })
            .context("spawning audio capture thread")?;

        Ok(Self {
            stop_flag,
            handle: Some(handle),
        })
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for AudioCapturer {
    fn drop(&mut self) {
        self.stop();
    }
}

#[derive(Debug, Clone, Copy)]
enum CaptureBackend {
    PwRecord,
    Arecord,
}

fn detect_capture_backend() -> Result<CaptureBackend> {
    if which_exists("pw-record") {
        return Ok(CaptureBackend::PwRecord);
    }
    if which_exists("arecord") {
        return Ok(CaptureBackend::Arecord);
    }
    bail!("neither `pw-record` (PipeWire) nor `arecord` (ALSA) found in PATH");
}

fn which_exists(bin: &str) -> bool {
    Command::new("which")
        .arg(bin)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn spawn_capture_process(
    backend: CaptureBackend,
    device: Option<&str>,
    sample_rate: u32,
) -> Result<(Child, bool)> {
    match backend {
        CaptureBackend::PwRecord => {
            let mut cmd = Command::new("pw-record");
            cmd.args([
                "--rate",
                &sample_rate.to_string(),
                "--channels",
                "1",
                "--format",
                "f32",
            ]);
            if let Some(dev) = device {
                cmd.args(["--target", dev]);
            }
            cmd.arg("-");
            cmd.stdout(Stdio::piped()).stderr(Stdio::null());
            let child = cmd.spawn().context("spawning pw-record")?;
            Ok((child, true))
        }
        CaptureBackend::Arecord => {
            let mut cmd = Command::new("arecord");
            cmd.args([
                "-q",
                "-t",
                "raw",
                "-f",
                "S16_LE",
                "-c",
                "1",
                "-r",
                &sample_rate.to_string(),
            ]);
            if let Some(dev) = device {
                cmd.args(["-D", dev]);
            }
            cmd.arg("-");
            cmd.stdout(Stdio::piped()).stderr(Stdio::null());
            let child = cmd.spawn().context("spawning arecord")?;
            Ok((child, false))
        }
    }
}

fn run_capture_loop(
    backend: CaptureBackend,
    device: Option<&str>,
    sample_rate: u32,
    stop_flag: Arc<AtomicBool>,
    tx: mpsc::Sender<Vec<f32>>,
) -> Result<()> {
    let rate = if sample_rate == 0 {
        TARGET_SAMPLE_RATE
    } else {
        sample_rate
    };
    let (mut child, is_f32) = spawn_capture_process(backend, device, rate)?;
    let mut stdout = child.stdout.take().context("capture stdout missing")?;

    let bytes_per_sample = if is_f32 { 4 } else { 2 };
    let frame_bytes = VAD_FRAME_SAMPLES * bytes_per_sample;
    let mut buf = vec![0u8; frame_bytes];

    while !stop_flag.load(Ordering::Relaxed) {
        match read_exact_or_stop(&mut stdout, &mut buf, &stop_flag) {
            Ok(true) => {
                let samples = if is_f32 {
                    bytes_to_f32(&buf)
                } else {
                    s16_to_f32(&buf)
                };
                if tx.blocking_send(samples).is_err() {
                    break;
                }
            }
            Ok(false) => break,
            Err(err) => {
                warn!("audio read error: {err}");
                break;
            }
        }
    }

    let _ = child.kill();
    let _ = child.wait();
    Ok(())
}

fn read_exact_or_stop(
    reader: &mut impl Read,
    buf: &mut [u8],
    stop_flag: &AtomicBool,
) -> std::io::Result<bool> {
    let mut offset = 0;
    while offset < buf.len() {
        if stop_flag.load(Ordering::Relaxed) {
            return Ok(false);
        }
        match reader.read(&mut buf[offset..]) {
            Ok(0) => return Ok(false),
            Ok(n) => offset += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(true)
}

pub fn bytes_to_f32(raw: &[u8]) -> Vec<f32> {
    raw.chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

pub fn s16_to_f32(raw: &[u8]) -> Vec<f32> {
    raw.chunks_exact(2)
        .map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_f32_and_s16_samples() {
        let f_bytes = 0.5_f32.to_le_bytes();
        assert!((bytes_to_f32(&f_bytes)[0] - 0.5).abs() < 1e-6);

        let s_bytes = 16384_i16.to_le_bytes();
        assert!((s16_to_f32(&s_bytes)[0] - 0.5).abs() < 1e-4);
    }
}
