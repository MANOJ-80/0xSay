pub mod clipboard;
pub mod uinput;

use anyhow::Result;
use std::thread;
use std::time::Duration;

use crate::config::InjectConfig;
use crate::context::WindowContext;

use clipboard::{read_primary_selection, restore_clipboard, snapshot_clipboard, write_clipboard};
use uinput::{send_shortcut, PasteShortcut};

/// Inserts `text` into the currently focused window without polluting clipboard history.
pub fn inject_text(text: &str, ctx: &WindowContext, cfg: &InjectConfig) -> Result<()> {
    if text.is_empty() {
        return Ok(());
    }

    let snapshot = if cfg.restore_clipboard {
        Some(snapshot_clipboard())
    } else {
        None
    };

    write_clipboard(text)?;
    // Allow wl-copy to publish the Wayland selection before emitting paste keystrokes.
    thread::sleep(Duration::from_millis(40));

    let shortcut = if ctx.is_terminal() {
        PasteShortcut::CtrlShiftV
    } else {
        PasteShortcut::CtrlV
    };

    let res = send_shortcut(shortcut, cfg.use_uinput);

    if let Some(snap) = snapshot {
        thread::sleep(Duration::from_millis(cfg.restore_delay_ms));
        restore_clipboard(&snap);
    }

    res
}

/// Captures currently highlighted text (primary selection first, falling back to Ctrl+C).
pub fn capture_selection(cfg: &InjectConfig) -> Option<String> {
    if let Some(primary) = read_primary_selection() {
        return Some(primary);
    }

    let snapshot = snapshot_clipboard();
    if send_shortcut(PasteShortcut::CtrlC, cfg.use_uinput).is_ok() {
        thread::sleep(Duration::from_millis(80));
        let copied = clipboard::read_clipboard();
        restore_clipboard(&snapshot);
        return copied;
    }
    None
}
