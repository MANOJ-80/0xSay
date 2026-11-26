use std::process::Command;
use tracing::{info, warn};

const DESKTOP_UI_SCRIPT: &str = r#"
import json
import os
import socket
import subprocess
import sys
import threading
import tomllib
from pathlib import Path
import gi

gi.require_version("Gtk", "3.0")
from gi.repository import Gtk, GLib

CONFIG_PATH = Path.home() / ".config" / "0xsay" / "config.toml"
MODELS_DIR = Path.home() / ".local" / "share" / "0xsay" / "models"
SOCK_PATH = Path(os.environ.get("XDG_RUNTIME_DIR", "/tmp")) / "0xsay.sock"
BIN_PATH = sys.argv[1] if len(sys.argv) > 1 else "0xsay"

MODELS = [
    ("whisper-tiny", "ggml-tiny.en.bin", "Whisper tiny.en (~75 MB) - fastest"),
    ("whisper-base", "ggml-base.en.bin", "Whisper base.en (~148 MB) - balanced"),
    ("whisper-small-q5", "ggml-small.en-q5_1.bin", "Whisper small.en q5 (~190 MB) - accurate"),
    ("whisper-medium-q5", "ggml-medium.en-q5_0.bin", "Whisper medium.en q5 (~539 MB) - highest accuracy"),
    ("silero", "silero_vad.onnx", "Silero VAD v5 (~2.2 MB) - speech detection"),
]

def send_ctl(cmd: str) -> str:
    try:
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as s:
            s.settimeout(1.0)
            s.connect(str(SOCK_PATH))
            s.sendall((cmd + "\n").encode())
            return s.recv(1024).decode().strip()
    except Exception:
        return "offline"

def load_cfg() -> dict:
    if CONFIG_PATH.exists():
        with open(CONFIG_PATH, "rb") as f:
            return tomllib.load(f)
    return {}

def toml_escape(s: str) -> str:
    return s.replace("\\", "\\\\").replace('"', '\\"')

def dump_cfg(cfg: dict) -> str:
    lines = []
    hk = cfg.get("hotkey", {})
    lines += [
        "[hotkey]",
        f'mode = "{hk.get("mode", "toggle")}"',
        f'dictation_key = "{toml_escape(hk.get("dictation_key", "F9"))}"',
        f'command_key = "{toml_escape(hk.get("command_key", "Shift+F9"))}"',
        "",
    ]
    au = cfg.get("audio", {})
    lines += [
        "[audio]",
        f'sample_rate = {int(au.get("sample_rate", 16000))}',
        f'duck_audio = {"true" if au.get("duck_audio", True) else "false"}',
        f'duck_factor = {float(au.get("duck_factor", 0.25)):.2f}',
        "",
    ]
    vad = cfg.get("vad", {})
    lines += [
        "[vad]",
        f'threshold = {float(vad.get("threshold", 0.5)):.2f}',
        f'min_speech_ms = {int(vad.get("min_speech_ms", 120))}',
        f'hangover_ms = {int(vad.get("hangover_ms", 450))}',
        f'pre_roll_ms = {int(vad.get("pre_roll_ms", 200))}',
        "",
    ]
    stt = cfg.get("stt", {})
    words = ", ".join(f'"{toml_escape(w)}"' for w in stt.get("custom_words", []))
    lines += [
        "[stt]",
        f'engine = "{toml_escape(stt.get("engine", "auto"))}"',
        f'model = "{toml_escape(stt.get("model", "auto"))}"',
        f'live_inject = {"true" if stt.get("live_inject", True) else "false"}',
        f'stream_chunk_ms = {int(stt.get("stream_chunk_ms", 500))}',
        f'threads = {int(stt.get("threads", 8))}',
        f'language = "{toml_escape(stt.get("language", "en"))}"',
        f"custom_words = [{words}]",
        "",
    ]
    inj = cfg.get("inject", {})
    lines += [
        "[inject]",
        f'restore_clipboard = {"true" if inj.get("restore_clipboard", True) else "false"}',
        f'restore_delay_ms = {int(inj.get("restore_delay_ms", 180))}',
        f'use_uinput = {"true" if inj.get("use_uinput", True) else "false"}',
        "",
    ]
    pp = cfg.get("postprocess", {})
    lines += [
        "[postprocess]",
        f'clean_self_corrections = {"true" if pp.get("clean_self_corrections", True) else "false"}',
        f'remove_fillers = {"true" if pp.get("remove_fillers", True) else "false"}',
        f'context_aware_formatting = {"true" if pp.get("context_aware_formatting", True) else "false"}',
        "",
    ]
    ui = cfg.get("ui", {})
    lines += [
        "[ui]",
        f'show_tray = {"true" if ui.get("show_tray", True) else "false"}',
        f'show_floating_indicator = {"true" if ui.get("show_floating_indicator", True) else "false"}',
        "",
    ]
    snips = cfg.get("snippets", {})
    lines.append("[snippets]")
    for k, v in snips.items():
        lines.append(f'"{toml_escape(k)}" = "{toml_escape(v)}"')
    return "\n".join(lines) + "\n"

class OxSayWindow(Gtk.Window):
    def __init__(self):
        super().__init__(title="0xSay — Offline Voice Dictation")
        self.set_default_size(640, 560)
        self.set_border_width(12)
        self.cfg = load_cfg()

        hb = Gtk.HeaderBar()
        hb.set_show_close_button(True)
        hb.set_title("0xSay")
        hb.set_subtitle("100% Local Offline Speech-to-Text")
        self.set_titlebar(hb)

        self.status_label = Gtk.Label(label="Checking...")
        hb.pack_start(self.status_label)

        self.toggle_btn = Gtk.Button(label="Toggle Dictation")
        self.toggle_btn.connect("clicked", lambda _: send_ctl("toggle"))
        hb.pack_end(self.toggle_btn)

        vbox = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10)
        self.add(vbox)

        notebook = Gtk.Notebook()
        vbox.pack_start(notebook, True, True, 0)

        notebook.append_page(self.build_models_tab(), Gtk.Label(label="Models"))
        notebook.append_page(self.build_streaming_tab(), Gtk.Label(label="Streaming & Hotkeys"))
        notebook.append_page(self.build_audio_tab(), Gtk.Label(label="Audio & Polish"))

        footer = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        self.msg_label = Gtk.Label(label="")
        self.msg_label.set_halign(Gtk.Align.START)
        footer.pack_start(self.msg_label, True, True, 0)

        save_btn = Gtk.Button(label="Save & Apply")
        save_btn.get_style_context().add_class("suggested-action")
        save_btn.connect("clicked", self.on_save)
        footer.pack_end(save_btn, False, False, 0)
        vbox.pack_start(footer, False, False, 0)

        GLib.timeout_add(1000, self.refresh_status)
        self.refresh_status()

    def build_models_tab(self):
        box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10)
        box.set_border_width(12)

        row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        row.pack_start(Gtk.Label(label="Active Whisper Model:"), False, False, 0)
        self.model_combo = Gtk.ComboBoxText()
        options = ["auto", "whisper-tiny", "whisper-base", "whisper-small-q5", "whisper-medium-q5"]
        current = self.cfg.get("stt", {}).get("model", "auto")
        for idx, opt in enumerate(options):
            self.model_combo.append_text(opt)
            if opt == current:
                self.model_combo.set_active(idx)
        if self.model_combo.get_active() == -1:
            self.model_combo.set_active(0)
        row.pack_start(self.model_combo, True, True, 0)
        box.pack_start(row, False, False, 0)

        self.model_rows = {}
        listbox = Gtk.ListBox()
        listbox.set_selection_mode(Gtk.SelectionMode.NONE)
        for mid, fname, desc in MODELS:
            r = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
            r.set_border_width(6)
            lbl = Gtk.Label(label=f"{mid}  —  {desc}")
            lbl.set_halign(Gtk.Align.START)
            r.pack_start(lbl, True, True, 0)

            installed = (MODELS_DIR / fname).exists()
            badge = Gtk.Label(label="Installed" if installed else "Missing")
            r.pack_start(badge, False, False, 6)

            btn = Gtk.Button(label="Download" if not installed else "Re-check")
            btn.connect("clicked", self.on_download_model, mid, badge, btn)
            r.pack_end(btn, False, False, 0)
            listbox.add(r)
            self.model_rows[mid] = (fname, badge, btn)

        box.pack_start(listbox, True, True, 0)
        return box

    def on_download_model(self, _btn, mid, badge, btn):
        btn.set_sensitive(False)
        badge.set_text("Downloading...")
        self.msg_label.set_text(f"Downloading {mid}...")

        def worker():
            res = subprocess.run([BIN_PATH, "models", "download", mid], capture_output=True, text=True)
            def done():
                btn.set_sensitive(True)
                if res.returncode == 0:
                    badge.set_text("Installed")
                    btn.set_label("Re-check")
                    self.msg_label.set_text(f"Downloaded {mid}.")
                else:
                    badge.set_text("Error")
                    self.msg_label.set_text(f"Failed to download {mid}.")
                return False
            GLib.idle_add(done)

        threading.Thread(target=worker, daemon=True).start()

    def build_streaming_tab(self):
        grid = Gtk.Grid(column_spacing=12, row_spacing=10)
        grid.set_border_width(12)

        stt = self.cfg.get("stt", {})
        hk = self.cfg.get("hotkey", {})

        self.live_inject_sw = Gtk.Switch()
        self.live_inject_sw.set_active(bool(stt.get("live_inject", True)))
        grid.attach(Gtk.Label(label="Live Streaming Injection (paste on pauses while speaking):", xalign=0), 0, 0, 1, 1)
        grid.attach(self.live_inject_sw, 1, 0, 1, 1)

        self.mode_combo = Gtk.ComboBoxText()
        for idx, m in enumerate(["toggle", "push_to_talk"]):
            self.mode_combo.append_text(m)
            if m == hk.get("mode", "toggle"):
                self.mode_combo.set_active(idx)
        grid.attach(Gtk.Label(label="Trigger Mode:", xalign=0), 0, 1, 1, 1)
        grid.attach(self.mode_combo, 1, 1, 1, 1)

        self.dict_key_entry = Gtk.Entry(text=hk.get("dictation_key", "F9"))
        grid.attach(Gtk.Label(label="Dictation Hotkey:", xalign=0), 0, 2, 1, 1)
        grid.attach(self.dict_key_entry, 1, 2, 1, 1)

        self.cmd_key_entry = Gtk.Entry(text=hk.get("command_key", "Shift+F9"))
        grid.attach(Gtk.Label(label="Command Mode Hotkey:", xalign=0), 0, 3, 1, 1)
        grid.attach(self.cmd_key_entry, 1, 3, 1, 1)

        self.threads_spin = Gtk.SpinButton.new_with_range(1, 16, 1)
        self.threads_spin.set_value(int(stt.get("threads", 8)))
        grid.attach(Gtk.Label(label="CPU Threads:", xalign=0), 0, 4, 1, 1)
        grid.attach(self.threads_spin, 1, 4, 1, 1)

        self.words_entry = Gtk.Entry(text=", ".join(stt.get("custom_words", [])))
        grid.attach(Gtk.Label(label="Custom Vocabulary (comma-separated):", xalign=0), 0, 5, 1, 1)
        grid.attach(self.words_entry, 1, 5, 1, 1)

        return grid

    def build_audio_tab(self):
        grid = Gtk.Grid(column_spacing=12, row_spacing=10)
        grid.set_border_width(12)

        au = self.cfg.get("audio", {})
        pp = self.cfg.get("postprocess", {})
        ui = self.cfg.get("ui", {})

        self.duck_sw = Gtk.Switch()
        self.duck_sw.set_active(bool(au.get("duck_audio", True)))
        grid.attach(Gtk.Label(label="Auto-duck system audio while recording:", xalign=0), 0, 0, 1, 1)
        grid.attach(self.duck_sw, 1, 0, 1, 1)

        self.corr_sw = Gtk.Switch()
        self.corr_sw.set_active(bool(pp.get("clean_self_corrections", True)))
        grid.attach(Gtk.Label(label="Clean mid-sentence self-corrections:", xalign=0), 0, 1, 1, 1)
        grid.attach(self.corr_sw, 1, 1, 1, 1)

        self.filler_sw = Gtk.Switch()
        self.filler_sw.set_active(bool(pp.get("remove_fillers", True)))
        grid.attach(Gtk.Label(label="Remove filler words (um, uh, erm):", xalign=0), 0, 2, 1, 1)
        grid.attach(self.filler_sw, 1, 2, 1, 1)

        self.ctx_sw = Gtk.Switch()
        self.ctx_sw.set_active(bool(pp.get("context_aware_formatting", True)))
        grid.attach(Gtk.Label(label="Context-aware formatting:", xalign=0), 0, 3, 1, 1)
        grid.attach(self.ctx_sw, 1, 3, 1, 1)

        self.pill_sw = Gtk.Switch()
        self.pill_sw.set_active(bool(ui.get("show_floating_indicator", True)))
        grid.attach(Gtk.Label(label="Show floating status pill:", xalign=0), 0, 4, 1, 1)
        grid.attach(self.pill_sw, 1, 4, 1, 1)

        return grid

    def on_save(self, _btn):
        self.cfg.setdefault("stt", {})["model"] = self.model_combo.get_active_text() or "auto"
        self.cfg["stt"]["live_inject"] = self.live_inject_sw.get_active()
        self.cfg["stt"]["threads"] = int(self.threads_spin.get_value())
        self.cfg["stt"]["custom_words"] = [w.strip() for w in self.words_entry.get_text().split(",") if w.strip()]

        self.cfg.setdefault("hotkey", {})["mode"] = self.mode_combo.get_active_text() or "toggle"
        self.cfg["hotkey"]["dictation_key"] = self.dict_key_entry.get_text().strip() or "F9"
        self.cfg["hotkey"]["command_key"] = self.cmd_key_entry.get_text().strip() or "Shift+F9"

        self.cfg.setdefault("audio", {})["duck_audio"] = self.duck_sw.get_active()
        self.cfg.setdefault("postprocess", {})["clean_self_corrections"] = self.corr_sw.get_active()
        self.cfg["postprocess"]["remove_fillers"] = self.filler_sw.get_active()
        self.cfg["postprocess"]["context_aware_formatting"] = self.ctx_sw.get_active()
        self.cfg.setdefault("ui", {})["show_floating_indicator"] = self.pill_sw.get_active()

        CONFIG_PATH.parent.mkdir(parents=True, exist_ok=True)
        CONFIG_PATH.write_text(dump_cfg(self.cfg))
        res = send_ctl("reload")
        self.msg_label.set_text(f"Saved config ({res}).")

    def refresh_status(self):
        st = send_ctl("status")
        self.status_label.set_text(f"Daemon: {st}")
        self.toggle_btn.set_sensitive(st != "offline")
        return True

win = OxSayWindow()
win.connect("destroy", Gtk.main_quit)
win.show_all()
Gtk.main()
"#;

pub fn spawn_settings_window() {
    let exe = std::env::current_exe()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| "0xsay".to_string());

    match Command::new("python3")
        .args(["-c", DESKTOP_UI_SCRIPT, &exe])
        .spawn()
    {
        Ok(_) => info!("launched 0xSay desktop settings UI"),
        Err(err) => warn!("failed to launch desktop settings UI: {err}"),
    }
}
