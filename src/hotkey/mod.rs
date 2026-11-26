use anyhow::{Context, Result};
use evdev::{Device, EventType, Key};
use std::collections::HashSet;
use std::path::PathBuf;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::mpsc;
use tracing::{debug, info, warn};

use crate::config::{HotkeyConfig, TriggerMode};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TriggerEvent {
    ToggleDictation,
    StartDictation,
    StopDictation,
    ToggleCommand,
    ReloadConfig,
    OpenSettings,
    Quit,
}

/// Starts the Unix socket IPC listener for `0xsay ctl <cmd>` and GNOME custom shortcuts.
pub async fn start_ipc_listener(
    socket_path: PathBuf,
    tx: mpsc::Sender<TriggerEvent>,
    status_rx: tokio::sync::watch::Receiver<String>,
) -> Result<()> {
    if socket_path.exists() {
        let _ = std::fs::remove_file(&socket_path);
    }
    if let Some(parent) = socket_path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let listener = UnixListener::bind(&socket_path)
        .with_context(|| format!("binding IPC socket at {}", socket_path.display()))?;
    info!(socket = %socket_path.display(), "IPC control socket listening");

    tokio::spawn(async move {
        loop {
            match listener.accept().await {
                Ok((stream, _)) => {
                    let tx_clone = tx.clone();
                    let status_clone = status_rx.clone();
                    tokio::spawn(async move {
                        let _ = handle_ipc_client(stream, tx_clone, status_clone).await;
                    });
                }
                Err(err) => {
                    warn!("IPC accept error: {err}");
                    break;
                }
            }
        }
    });

    Ok(())
}

async fn handle_ipc_client(
    stream: UnixStream,
    tx: mpsc::Sender<TriggerEvent>,
    status_rx: tokio::sync::watch::Receiver<String>,
) -> Result<()> {
    let (reader, mut writer) = stream.into_split();
    let mut lines = BufReader::new(reader).lines();
    if let Some(line) = lines.next_line().await? {
        let cmd = line.trim().to_lowercase();
        let reply = match cmd.as_str() {
            "toggle" => {
                let _ = tx.send(TriggerEvent::ToggleDictation).await;
                "ok: toggle\n".to_string()
            }
            "start" | "ptt-down" => {
                let _ = tx.send(TriggerEvent::StartDictation).await;
                "ok: start\n".to_string()
            }
            "stop" | "ptt-up" => {
                let _ = tx.send(TriggerEvent::StopDictation).await;
                "ok: stop\n".to_string()
            }
            "command" => {
                let _ = tx.send(TriggerEvent::ToggleCommand).await;
                "ok: command\n".to_string()
            }
            "reload" => {
                let _ = tx.send(TriggerEvent::ReloadConfig).await;
                "ok: reload\n".to_string()
            }
            "ui" | "settings" => {
                let _ = tx.send(TriggerEvent::OpenSettings).await;
                "ok: ui\n".to_string()
            }
            "quit" => {
                let _ = tx.send(TriggerEvent::Quit).await;
                "ok: quit\n".to_string()
            }
            "status" => format!("{}\n", *status_rx.borrow()),
            other => format!("err: unknown command `{other}`\n"),
        };
        writer.write_all(reply.as_bytes()).await?;
    }
    Ok(())
}

pub async fn send_ipc_command(socket_path: &PathBuf, cmd: &str) -> Result<String> {
    let mut stream = UnixStream::connect(socket_path).await.with_context(|| {
        format!(
            "could not connect to 0xSay daemon at {} (is `0xsay daemon` running?)",
            socket_path.display()
        )
    })?;
    stream.write_all(format!("{cmd}\n").as_bytes()).await?;
    let mut buf = String::new();
    let mut reader = BufReader::new(stream);
    reader.read_line(&mut buf).await?;
    Ok(buf.trim().to_string())
}

/// Best-effort XDG Desktop Portal GlobalShortcuts probe on Wayland.
pub async fn probe_wayland_global_shortcuts_portal() {
    match zbus::Connection::session().await {
        Ok(conn) => {
            let proxy = zbus::Proxy::new(
                &conn,
                "org.freedesktop.portal.Desktop",
                "/org/freedesktop/portal/desktop",
                "org.freedesktop.portal.GlobalShortcuts",
            )
            .await;
            match proxy {
                Ok(p) => {
                    if let Ok(ver) = p.get_property::<u32>("version").await {
                        debug!(version = ver, "XDG GlobalShortcuts portal detected");
                    } else {
                        debug!("XDG GlobalShortcuts portal not exposed by current compositor; use evdev or `0xsay ctl toggle`");
                    }
                }
                Err(err) => debug!("GlobalShortcuts portal proxy unavailable: {err}"),
            }
        }
        Err(err) => debug!("session D-Bus unavailable: {err}"),
    }
}

/// Starts direct `evdev` keyboard listeners if `/dev/input/event*` devices are readable.
pub fn start_evdev_listener(cfg: HotkeyConfig, tx: mpsc::Sender<TriggerEvent>) {
    let Some((dict_mods, dict_key)) = parse_hotkey(&cfg.dictation_key) else {
        warn!(hotkey = %cfg.dictation_key, "invalid dictation hotkey syntax");
        return;
    };
    let cmd_binding = parse_hotkey(&cfg.command_key);

    let mut keyboards = Vec::new();
    if let Ok(entries) = std::fs::read_dir("/dev/input") {
        for entry in entries.flatten() {
            let path = entry.path();
            if path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("event"))
            {
                if let Ok(dev) = Device::open(&path) {
                    let is_kbd = dev
                        .supported_keys()
                        .is_some_and(|keys| keys.contains(Key::KEY_SPACE) && keys.contains(Key::KEY_A));
                    if is_kbd {
                        keyboards.push((path, dev));
                    }
                }
            }
        }
    }

    if keyboards.is_empty() {
        info!(
            "no readable /dev/input keyboard devices (use `scripts/setup-wayland.sh` or GNOME custom shortcuts calling `0xsay ctl toggle`)"
        );
        return;
    }

    info!(count = keyboards.len(), "listening for global hotkeys via evdev");

    for (path, mut dev) in keyboards {
        let tx_clone = tx.clone();
        let mode = cfg.mode;
        let dict_mods = dict_mods.clone();
        let cmd_binding = cmd_binding.clone();

        std::thread::Builder::new()
            .name(format!("0xsay-evdev-{}", path.display()))
            .spawn(move || {
                let mut pressed: HashSet<Key> = HashSet::new();
                let mut dict_active = false;

                loop {
                    let Ok(events) = dev.fetch_events() else {
                        break;
                    };
                    for ev in events {
                        if ev.event_type() != EventType::KEY {
                            continue;
                        }
                        let key = Key::new(ev.code());
                        match ev.value() {
                            1 => {
                                pressed.insert(key);
                                if key == dict_key && modifiers_held(&pressed, &dict_mods) {
                                    match mode {
                                        TriggerMode::Toggle => {
                                            let _ = tx_clone.blocking_send(TriggerEvent::ToggleDictation);
                                        }
                                        TriggerMode::PushToTalk => {
                                            if !dict_active {
                                                dict_active = true;
                                                let _ = tx_clone.blocking_send(TriggerEvent::StartDictation);
                                            }
                                        }
                                    }
                                } else if let Some((ref c_mods, c_key)) = cmd_binding {
                                    if key == c_key && modifiers_held(&pressed, c_mods) {
                                        let _ = tx_clone.blocking_send(TriggerEvent::ToggleCommand);
                                    }
                                }
                            }
                            0 => {
                                pressed.remove(&key);
                                if mode == TriggerMode::PushToTalk
                                    && dict_active
                                    && (key == dict_key || dict_mods.contains(&key))
                                {
                                    dict_active = false;
                                    let _ = tx_clone.blocking_send(TriggerEvent::StopDictation);
                                }
                            }
                            _ => {}
                        }
                    }
                }
            })
            .ok();
    }
}

fn modifiers_held(pressed: &HashSet<Key>, required: &[Key]) -> bool {
    required.iter().all(|m| match *m {
        Key::KEY_LEFTALT => pressed.contains(&Key::KEY_LEFTALT) || pressed.contains(&Key::KEY_RIGHTALT),
        Key::KEY_LEFTCTRL => pressed.contains(&Key::KEY_LEFTCTRL) || pressed.contains(&Key::KEY_RIGHTCTRL),
        Key::KEY_LEFTSHIFT => pressed.contains(&Key::KEY_LEFTSHIFT) || pressed.contains(&Key::KEY_RIGHTSHIFT),
        Key::KEY_LEFTMETA => pressed.contains(&Key::KEY_LEFTMETA) || pressed.contains(&Key::KEY_RIGHTMETA),
        other => pressed.contains(&other),
    })
}

pub fn parse_hotkey(spec: &str) -> Option<(Vec<Key>, Key)> {
    let parts: Vec<&str> = spec.split('+').map(str::trim).filter(|s| !s.is_empty()).collect();
    if parts.is_empty() {
        return None;
    }
    let mut mods = Vec::new();
    for &part in &parts[..parts.len() - 1] {
        let key = match part.to_lowercase().as_str() {
            "alt" => Key::KEY_LEFTALT,
            "ctrl" | "control" => Key::KEY_LEFTCTRL,
            "shift" => Key::KEY_LEFTSHIFT,
            "super" | "meta" | "win" => Key::KEY_LEFTMETA,
            _ => return None,
        };
        mods.push(key);
    }
    let main_key = match parts.last()?.to_lowercase().as_str() {
        "space" => Key::KEY_SPACE,
        "f8" => Key::KEY_F8,
        "f9" => Key::KEY_F9,
        "f10" => Key::KEY_F10,
        "f11" => Key::KEY_F11,
        "f12" => Key::KEY_F12,
        "d" => Key::KEY_D,
        "s" => Key::KEY_S,
        "r" => Key::KEY_R,
        _ => return None,
    };
    Some((mods, main_key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hotkey_strings() {
        let (mods, key) = parse_hotkey("Alt+Space").unwrap();
        assert_eq!(mods, vec![Key::KEY_LEFTALT]);
        assert_eq!(key, Key::KEY_SPACE);

        let (mods2, key2) = parse_hotkey("Super+Shift+F9").unwrap();
        assert_eq!(mods2, vec![Key::KEY_LEFTMETA, Key::KEY_LEFTSHIFT]);
        assert_eq!(key2, Key::KEY_F9);
    }
}
