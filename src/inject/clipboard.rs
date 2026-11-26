use anyhow::{bail, Context, Result};
use std::io::Write;
use std::process::{Command, Stdio};

#[derive(Debug, Clone)]
pub struct ClipboardSnapshot {
    pub text: Option<String>,
}

pub fn read_clipboard() -> Option<String> {
    if let Ok(out) = Command::new("wl-paste").arg("--no-newline").output() {
        if out.status.success() {
            return Some(String::from_utf8_lossy(&out.stdout).to_string());
        }
    }
    if let Ok(out) = Command::new("xclip")
        .args(["-o", "-selection", "clipboard"])
        .output()
    {
        if out.status.success() {
            return Some(String::from_utf8_lossy(&out.stdout).to_string());
        }
    }
    None
}

pub fn read_primary_selection() -> Option<String> {
    if let Ok(out) = Command::new("wl-paste")
        .args(["--primary", "--no-newline"])
        .output()
    {
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout).to_string();
            if !s.trim().is_empty() {
                return Some(s);
            }
        }
    }
    None
}

pub fn write_clipboard(text: &str) -> Result<()> {
    if let Ok(mut child) = Command::new("wl-copy")
        .args(["--type", "text/plain;charset=utf-8"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(text.as_bytes())?;
        }
        let status = child.wait()?;
        if status.success() {
            return Ok(());
        }
    }

    if let Ok(mut child) = Command::new("xclip")
        .args(["-i", "-selection", "clipboard"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(text.as_bytes())?;
        }
        let status = child.wait().context("waiting on xclip")?;
        if status.success() {
            return Ok(());
        }
    }

    bail!("failed to write to clipboard via wl-copy or xclip")
}

pub fn snapshot_clipboard() -> ClipboardSnapshot {
    ClipboardSnapshot {
        text: read_clipboard(),
    }
}

pub fn restore_clipboard(snapshot: &ClipboardSnapshot) {
    if let Some(prev) = &snapshot.text {
        let _ = write_clipboard(prev);
    } else {
        let _ = Command::new("wl-copy").arg("--clear").status();
    }
}
