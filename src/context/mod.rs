use std::process::Command;
use tracing::debug;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowCategory {
    Terminal,
    CodeEditor,
    Chat,
    Email,
    Browser,
    General,
}

#[derive(Debug, Clone)]
pub struct WindowContext {
    pub app_id: String,
    pub title: String,
    pub category: WindowCategory,
}

impl Default for WindowContext {
    fn default() -> Self {
        Self {
            app_id: String::new(),
            title: String::new(),
            category: WindowCategory::General,
        }
    }
}

impl WindowContext {
    pub fn is_terminal(&self) -> bool {
        self.category == WindowCategory::Terminal
    }

    /// Context-specific vocabulary hints that can be passed to STT or post-processing.
    pub fn vocabulary_hints(&self) -> &'static [&'static str] {
        match self.category {
            WindowCategory::Terminal => &[
                "git", "cargo", "docker", "kubectl", "sudo", "grep", "chmod", "systemctl",
                "pipewire", "wayland", "ssh", "tmux",
            ],
            WindowCategory::CodeEditor => &[
                "async", "await", "impl", "struct", "enum", "trait", "tokio", "serde", "Result",
                "Option", "println", "unwrap",
            ],
            WindowCategory::Email => &["Best regards", "Thanks", "Hi", "Please find attached"],
            WindowCategory::Chat => &[],
            WindowCategory::Browser | WindowCategory::General => &[],
        }
    }
}

/// Detect the currently focused window across GNOME Wayland, Sway, Hyprland, or X11.
pub fn detect_active_window() -> WindowContext {
    if let Some(ctx) = detect_gnome_wayland() {
        debug!(?ctx, "detected active window via GNOME Shell");
        return ctx;
    }
    if let Some(ctx) = detect_sway() {
        debug!(?ctx, "detected active window via Sway");
        return ctx;
    }
    if let Some(ctx) = detect_hyprland() {
        debug!(?ctx, "detected active window via Hyprland");
        return ctx;
    }
    if let Some(ctx) = detect_x11() {
        debug!(?ctx, "detected active window via X11");
        return ctx;
    }
    WindowContext::default()
}

pub fn classify_window(app_id: &str, title: &str) -> WindowCategory {
    let app = app_id.to_lowercase();
    let ttl = title.to_lowercase();

    let terminal_apps = [
        "gnome-terminal",
        "org.gnome.terminal",
        "org.gnome.console",
        "kgx",
        "alacritty",
        "kitty",
        "wezterm",
        "foot",
        "konsole",
        "tilix",
        "terminator",
        "xterm",
        "ghostty",
        "rio",
    ];
    if terminal_apps.iter().any(|k| app.contains(k))
        || ttl.contains("tmux")
        || ttl.ends_with("bash")
        || ttl.ends_with("zsh")
    {
        return WindowCategory::Terminal;
    }

    let editor_apps = [
        "code",
        "codium",
        "zed",
        "antigravity",
        "cursor",
        "windsurf",
        "neovim",
        "nvim",
        "jetbrains",
        "idea",
        "clion",
        "rustrover",
        "pycharm",
        "sublime",
        "emacs",
    ];
    if editor_apps.iter().any(|k| app.contains(k)) {
        return WindowCategory::CodeEditor;
    }

    let chat_apps = [
        "slack",
        "discord",
        "telegram",
        "signal",
        "element",
        "whatsapp",
        "teams",
        "mattermost",
        "zulip",
    ];
    if chat_apps.iter().any(|k| app.contains(k))
        || ttl.contains("slack")
        || ttl.contains("discord")
    {
        return WindowCategory::Chat;
    }

    let email_apps = ["thunderbird", "geary", "evolution", "mailspring"];
    if email_apps.iter().any(|k| app.contains(k))
        || ttl.contains("gmail")
        || ttl.contains("outlook")
        || ttl.contains("proton mail")
    {
        return WindowCategory::Email;
    }

    let browser_apps = ["firefox", "chromium", "chrome", "brave", "vivaldi", "epiphany"];
    if browser_apps.iter().any(|k| app.contains(k)) {
        return WindowCategory::Browser;
    }

    WindowCategory::General
}

fn detect_gnome_wayland() -> Option<WindowContext> {
    // Works when GNOME Shell unsafe-mode / Eval is enabled or Window Calls extension is installed.
    let out = Command::new("gdbus")
        .args([
            "call",
            "--session",
            "--dest",
            "org.gnome.Shell",
            "--object-path",
            "/org/gnome/Shell",
            "--method",
            "org.gnome.Shell.Eval",
            "global.display.focus_window ? (global.display.focus_window.get_wm_class() + '||' + global.display.focus_window.get_title()) : ''",
        ])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    if !stdout.starts_with("(true,") {
        return None;
    }
    let inner = stdout
        .trim_start_matches("(true, '")
        .trim_end_matches("')\n")
        .trim_end_matches("')");
    if inner.is_empty() {
        return None;
    }
    let (app_id, title) = inner.split_once("||").unwrap_or((inner, ""));
    Some(WindowContext {
        app_id: app_id.to_string(),
        title: title.to_string(),
        category: classify_window(app_id, title),
    })
}

fn detect_sway() -> Option<WindowContext> {
    if std::env::var_os("SWAYSOCK").is_none() {
        return None;
    }
    let out = Command::new("swaymsg")
        .args(["-t", "get_tree"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    find_focused_sway_node(&json)
}

fn find_focused_sway_node(node: &serde_json::Value) -> Option<WindowContext> {
    if node.get("focused").and_then(|v| v.as_bool()) == Some(true) {
        let app_id = node
            .get("app_id")
            .and_then(|v| v.as_str())
            .or_else(|| {
                node.get("window_properties")
                    .and_then(|wp| wp.get("class"))
                    .and_then(|v| v.as_str())
            })
            .unwrap_or("")
            .to_string();
        let title = node
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        return Some(WindowContext {
            category: classify_window(&app_id, &title),
            app_id,
            title,
        });
    }
    for key in ["nodes", "floating_nodes"] {
        if let Some(arr) = node.get(key).and_then(|v| v.as_array()) {
            for child in arr {
                if let Some(found) = find_focused_sway_node(child) {
                    return Some(found);
                }
            }
        }
    }
    None
}

fn detect_hyprland() -> Option<WindowContext> {
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_none() {
        return None;
    }
    let out = Command::new("hyprctl")
        .args(["activewindow", "-j"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    let app_id = json
        .get("class")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let title = json
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    Some(WindowContext {
        category: classify_window(&app_id, &title),
        app_id,
        title,
    })
}

fn detect_x11() -> Option<WindowContext> {
    let out = Command::new("xdotool")
        .args(["getactivewindow", "getwindowname"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let title = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let class_out = Command::new("xdotool")
        .args(["getactivewindow", "getwindowclassname"])
        .output()
        .ok();
    let app_id = class_out
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    Some(WindowContext {
        category: classify_window(&app_id, &title),
        app_id,
        title,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_common_apps() {
        assert_eq!(
            classify_window("org.gnome.Terminal", "itachi@host: ~"),
            WindowCategory::Terminal
        );
        assert_eq!(
            classify_window("Code", "main.rs - Visual Studio Code"),
            WindowCategory::CodeEditor
        );
        assert_eq!(
            classify_window("Slack", "Slack | #general"),
            WindowCategory::Chat
        );
        assert_eq!(
            classify_window("firefox", "Inbox - Gmail - Mozilla Firefox"),
            WindowCategory::Email
        );
    }
}
