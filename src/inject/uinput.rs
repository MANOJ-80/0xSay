use anyhow::{bail, Context, Result};
use evdev::{uinput::VirtualDevice, uinput::VirtualDeviceBuilder, AttributeSet, EventType, InputEvent, Key};
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::Duration;
use tracing::debug;

#[derive(Debug, Clone, Copy)]
pub enum PasteShortcut {
    CtrlV,
    CtrlShiftV,
    CtrlC,
}

/// Sends a keystroke shortcut using `/dev/uinput` first, falling back to `ydotool`/`wtype`/`xdotool`.
pub fn send_shortcut(shortcut: PasteShortcut, prefer_uinput: bool) -> Result<()> {
    if prefer_uinput && send_via_uinput(shortcut).is_ok() {
        return Ok(());
    }
    if send_via_ydotool(shortcut).is_ok() {
        return Ok(());
    }
    if send_via_wtype(shortcut).is_ok() {
        return Ok(());
    }
    if send_via_xdotool(shortcut).is_ok() {
        return Ok(());
    }
    bail!(
        "no input injection backend available (grant /dev/uinput access via `scripts/setup-wayland.sh` or install ydotool/wtype)"
    )
}

static PERSISTENT_KBD: OnceLock<Mutex<Option<VirtualDevice>>> = OnceLock::new();

fn with_uinput_device<F>(f: F) -> Result<()>
where
    F: FnOnce(&mut VirtualDevice) -> Result<()>,
{
    let lock = PERSISTENT_KBD.get_or_init(|| Mutex::new(None));
    let mut guard = lock
        .lock()
        .map_err(|_| anyhow::anyhow!("uinput device lock poisoned"))?;

    if guard.is_none() {
        let mut keys = AttributeSet::<Key>::new();
        keys.insert(Key::KEY_LEFTCTRL);
        keys.insert(Key::KEY_LEFTSHIFT);
        keys.insert(Key::KEY_V);
        keys.insert(Key::KEY_C);

        let dev = VirtualDeviceBuilder::new()
            .context("opening /dev/uinput")?
            .name("0xSay Virtual Keyboard")
            .with_keys(&keys)?
            .build()
            .context("creating virtual uinput device")?;

        // Give Wayland compositor / libinput time to register the new virtual keyboard once.
        thread::sleep(Duration::from_millis(250));
        *guard = Some(dev);
    }

    let dev = guard.as_mut().expect("virtual keyboard initialized");
    f(dev)
}

fn send_via_uinput(shortcut: PasteShortcut) -> Result<()> {
    let press = |k: Key| InputEvent::new(EventType::KEY, k.code(), 1);
    let release = |k: Key| InputEvent::new(EventType::KEY, k.code(), 0);

    with_uinput_device(|dev| {
        match shortcut {
            PasteShortcut::CtrlV => {
                dev.emit(&[press(Key::KEY_LEFTCTRL), press(Key::KEY_V)])?;
                thread::sleep(Duration::from_millis(20));
                dev.emit(&[release(Key::KEY_V), release(Key::KEY_LEFTCTRL)])?;
            }
            PasteShortcut::CtrlShiftV => {
                dev.emit(&[
                    press(Key::KEY_LEFTCTRL),
                    press(Key::KEY_LEFTSHIFT),
                    press(Key::KEY_V),
                ])?;
                thread::sleep(Duration::from_millis(20));
                dev.emit(&[
                    release(Key::KEY_V),
                    release(Key::KEY_LEFTSHIFT),
                    release(Key::KEY_LEFTCTRL),
                ])?;
            }
            PasteShortcut::CtrlC => {
                dev.emit(&[press(Key::KEY_LEFTCTRL), press(Key::KEY_C)])?;
                thread::sleep(Duration::from_millis(20));
                dev.emit(&[release(Key::KEY_C), release(Key::KEY_LEFTCTRL)])?;
            }
        }
        Ok(())
    })?;

    debug!(?shortcut, "sent shortcut via /dev/uinput");
    Ok(())
}

fn send_via_ydotool(shortcut: PasteShortcut) -> Result<()> {
    // ydotool key codes: 29 = LCtrl, 42 = LShift, 47 = V, 46 = C
    let args: &[&str] = match shortcut {
        PasteShortcut::CtrlV => &["key", "29:1", "47:1", "47:0", "29:0"],
        PasteShortcut::CtrlShiftV => &["key", "29:1", "42:1", "47:1", "47:0", "42:0", "29:0"],
        PasteShortcut::CtrlC => &["key", "29:1", "46:1", "46:0", "29:0"],
    };
    let status = Command::new("ydotool").args(args).status()?;
    if !status.success() {
        bail!("ydotool failed");
    }
    debug!(?shortcut, "sent shortcut via ydotool");
    Ok(())
}

fn send_via_wtype(shortcut: PasteShortcut) -> Result<()> {
    let args: &[&str] = match shortcut {
        PasteShortcut::CtrlV => &["-M", "ctrl", "-k", "v", "-m", "ctrl"],
        PasteShortcut::CtrlShiftV => &[
            "-M", "ctrl", "-M", "shift", "-k", "v", "-m", "shift", "-m", "ctrl",
        ],
        PasteShortcut::CtrlC => &["-M", "ctrl", "-k", "c", "-m", "ctrl"],
    };
    let status = Command::new("wtype").args(args).status()?;
    if !status.success() {
        bail!("wtype failed");
    }
    debug!(?shortcut, "sent shortcut via wtype");
    Ok(())
}

fn send_via_xdotool(shortcut: PasteShortcut) -> Result<()> {
    let combo = match shortcut {
        PasteShortcut::CtrlV => "ctrl+v",
        PasteShortcut::CtrlShiftV => "ctrl+shift+v",
        PasteShortcut::CtrlC => "ctrl+c",
    };
    let status = Command::new("xdotool").args(["key", combo]).status()?;
    if !status.success() {
        bail!("xdotool failed");
    }
    debug!(?shortcut, "sent shortcut via xdotool");
    Ok(())
}
