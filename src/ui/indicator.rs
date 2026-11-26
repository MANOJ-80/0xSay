use std::io::Write;
use std::process::{Child, ChildStdin, Command, Stdio};
use tracing::debug;

use super::UiState;

const GTK_PILL_SCRIPT: &str = r#"
import sys, json, gi
gi.require_version('Gtk', '3.0')
from gi.repository import Gtk, GLib, Gdk

win = Gtk.Window(type=Gtk.WindowType.TOPLEVEL)
win.set_type_hint(Gdk.WindowTypeHint.NOTIFICATION)
win.set_keep_above(True)
win.set_accept_focus(False)
win.set_focus_on_map(False)
win.set_decorated(False)
win.set_resizable(False)
win.set_skip_taskbar_hint(True)
win.set_skip_pager_hint(True)

css = Gtk.CssProvider()
css.load_from_data(b"""
window { background-color: rgba(20, 22, 28, 0.92); border-radius: 16px; border: 1px solid rgba(255,255,255,0.14); }
label { color: #f3f4f6; font-family: sans-serif; font-size: 13px; padding: 8px 14px; }
""")
Gtk.StyleContext.add_provider_for_screen(Gdk.Screen.get_default(), css, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION)

label = Gtk.Label(label="")
win.add(label)

def position_pill():
    display = Gdk.Display.get_default()
    mon = display.get_primary_monitor() or display.get_monitor(0)
    if mon:
        geo = mon.get_geometry()
        w, _ = win.get_size()
        win.move(geo.x + (geo.width - w) // 2, geo.y + geo.height - 96)

def on_stdin(source, condition):
    line = sys.stdin.readline()
    if not line:
        Gtk.main_quit()
        return False
    try:
        msg = json.loads(line)
        if msg.get("visible"):
            label.set_text(msg.get("text", ""))
            win.show_all()
            position_pill()
        else:
            win.hide()
    except Exception:
        pass
    return True

GLib.io_add_watch(sys.stdin, GLib.IO_IN | GLib.IO_HUP, on_stdin)
Gtk.main()
"#;

/// Minimal floating status pill backed by system `python3` + GTK3 (non-focus-stealing).
pub struct FloatingIndicator {
    child: Option<Child>,
    stdin: Option<ChildStdin>,
}

impl FloatingIndicator {
    pub fn spawn(enabled: bool) -> Self {
        if !enabled {
            return Self {
                child: None,
                stdin: None,
            };
        }

        let spawned = Command::new("python3")
            .args(["-c", GTK_PILL_SCRIPT])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();

        match spawned {
            Ok(mut child) => {
                let stdin = child.stdin.take();
                debug!("floating GTK3 status indicator started");
                Self {
                    child: Some(child),
                    stdin,
                }
            }
            Err(err) => {
                debug!("floating indicator unavailable ({err}); continuing headless");
                Self {
                    child: None,
                    stdin: None,
                }
            }
        }
    }

    pub fn update(&mut self, state: &UiState, preview: Option<&str>) {
        let Some(stdin) = self.stdin.as_mut() else {
            return;
        };
        let payload = match state {
            UiState::Idle => serde_json::json!({ "visible": false }),
            UiState::Listening => {
                let txt = match preview {
                    Some(p) if !p.is_empty() => format!("● Listening: {p}"),
                    _ => "● Listening...".to_string(),
                };
                serde_json::json!({ "visible": true, "text": txt })
            }
            UiState::CommandListening => {
                let txt = match preview {
                    Some(p) if !p.is_empty() => format!("⌘ Command: {p}"),
                    _ => "⌘ Speak edit command...".to_string(),
                };
                serde_json::json!({ "visible": true, "text": txt })
            }
            UiState::Transcribing => {
                serde_json::json!({ "visible": true, "text": "◐ Finalizing..." })
            }
            UiState::Error(msg) => {
                serde_json::json!({ "visible": true, "text": format!("⚠ {msg}") })
            }
        };
        let _ = writeln!(stdin, "{payload}");
        let _ = stdin.flush();
    }
}

impl Drop for FloatingIndicator {
    fn drop(&mut self) {
        self.stdin.take();
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
