use std::process::Command;
use tracing::{debug, warn};

/// RAII guard that ducks PipeWire default audio sink volume while active and restores it on drop.
pub struct DuckGuard {
    original_volume: Option<f32>,
    was_muted: bool,
}

impl DuckGuard {
    pub fn activate(enabled: bool, factor: f32) -> Self {
        if !enabled {
            return Self {
                original_volume: None,
                was_muted: false,
            };
        }

        let Some((vol, muted)) = read_sink_volume() else {
            return Self {
                original_volume: None,
                was_muted: false,
            };
        };

        if !muted && vol > 0.01 {
            let target = (vol * factor.clamp(0.05, 1.0)).clamp(0.0, 1.0);
            set_sink_volume(target);
            debug!(original = vol, ducked = target, "ducked system audio");
        }

        Self {
            original_volume: Some(vol),
            was_muted: muted,
        }
    }
}

impl Drop for DuckGuard {
    fn drop(&mut self) {
        if let Some(vol) = self.original_volume {
            if !self.was_muted {
                set_sink_volume(vol);
                debug!(restored = vol, "restored system audio volume");
            }
        }
    }
}

fn read_sink_volume() -> Option<(f32, bool)> {
    let out = Command::new("wpctl")
        .args(["get-volume", "@DEFAULT_AUDIO_SINK@"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    parse_wpctl_volume(&text)
}

fn set_sink_volume(volume: f32) {
    let formatted = format!("{:.2}", volume.clamp(0.0, 1.5));
    if let Err(err) = Command::new("wpctl")
        .args(["set-volume", "@DEFAULT_AUDIO_SINK@", &formatted])
        .status()
    {
        warn!("failed to set PipeWire volume via wpctl: {err}");
    }
}

pub fn parse_wpctl_volume(output: &str) -> Option<(f32, bool)> {
    // Example output: "Volume: 0.65" or "Volume: 0.65 [MUTED]"
    let muted = output.contains("[MUTED]");
    let vol_token = output
        .split_whitespace()
        .find_map(|tok| tok.parse::<f32>().ok())?;
    Some((vol_token, muted))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_wpctl_output() {
        assert_eq!(parse_wpctl_volume("Volume: 0.72\n"), Some((0.72, false)));
        assert_eq!(
            parse_wpctl_volume("Volume: 0.35 [MUTED]\n"),
            Some((0.35, true))
        );
        assert_eq!(parse_wpctl_volume("invalid"), None);
    }
}
