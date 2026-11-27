# 0xSay

Lightweight, 100% local, offline speech-to-text dictation tool for Linux/Wayland written in Rust.

## Features

- **Core Pipeline**: Global hotkey (`F9` via `evdev` or `0xsay ctl toggle` via GNOME Custom Shortcuts) + system tray (`ksni`) + 16 kHz PipeWire audio capture (`pw-record` / `arecord`) + Silero VAD v5 ONNX (`ort`) + offline STT (`whisper-cli` / `sherpa-onnx-offline`) + direct Wayland pasting.
- **Live Streaming Injection**: With `stt.live_inject = true`, Silero VAD commits speech clauses on natural pauses and injects them while you keep speaking, while the non-focus-stealing GTK3 status pill shows live previews.
- **Selectable Offline Models**: Switch between `auto`, `whisper-tiny`, `whisper-base`, `whisper-small-q5`, `whisper-medium-q5`, `sensevoice`, and `silero` via `0xsay models select <id>` or the Desktop UI.
- **Reliable Wayland & Terminal Pasting**: Uses a persistent `/dev/uinput` virtual keyboard (with `ydotool`, `wtype`, and `xdotool` fallbacks) and restores previous clipboard contents via `wl-copy` / `wl-paste`.
- **Context-Aware Output**: Classifies focused windows (`Terminal`, `CodeEditor`, `Chat`, `Email`, `Browser`, `General`) across GNOME Shell, Sway, Hyprland, and X11 to adjust punctuation, casing, paste shortcuts (`Ctrl+Shift+V` vs `Ctrl+V`), and Whisper prompt hints.
- **Voice-to-Edit (Command Mode)**: Captures highlighted text (`Shift+F9` or `0xsay ctl command`) and applies spoken edit commands (`make this concise`, `uppercase`, `lowercase`, `title case`, `snake case`, `camel case`, `bullet points`, `code block`, `quote`, `fix punctuation`) via a pluggable `TextRewriter` trait.
- **Quality-of-Life Polish**: Automatic PipeWire volume ducking (`wpctl`), mid-sentence self-correction cleanup, filler removal, custom voice snippets/macros in `~/.config/0xsay/config.toml`, and a native GTK3 Desktop Settings UI (`0xsay ui`).

## Quick Start

```bash
# Build and run tests
cargo test
cargo build --release

# Install binary (~/.local/bin/0xsay) and desktop launcher
chmod +x scripts/install.sh
./scripts/install.sh

# Download Silero VAD and an offline Whisper model
0xsay models download silero
0xsay models download whisper-small-q5
0xsay models list

# Enable /dev/uinput + /dev/input permissions for Wayland pasting & evdev hotkeys
chmod +x scripts/setup-wayland.sh
./scripts/setup-wayland.sh
newgrp input

# Start the background daemon or open the Desktop UI
0xsay daemon
0xsay ui
```

## CLI Commands

- `0xsay daemon` — Run the background dictation daemon (tray + hotkeys + IPC)
- `0xsay ui` — Open the GTK3 Desktop Settings & Model Manager window
- `0xsay ctl <toggle|start|stop|command|reload|status|quit>` — Control a running daemon over `/run/user/$UID/0xsay.sock`
- `0xsay models <list|download <id>|select <id>>` — Manage and switch offline VAD/STT models
- `0xsay test-inject "<text>"` — Test clipboard + keystroke injection into a focused window
- `0xsay context` — Print detected active window context and category
- `0xsay config` — Print config path and effective TOML settings

## GNOME Custom Shortcuts (Optional)

If you prefer GNOME Shortcuts over `evdev`, bind:
- Dictation toggle: `0xsay ctl toggle`
- Voice-to-Edit command mode: `0xsay ctl command`

## Roadmap

- `systemd --user` service unit for login autostart
- GNOME Wayland window-class detection without `Shell.Eval`
- Local LLM backend (e.g. Ollama) for open-ended Voice-to-Edit commands
- Resident in-memory STT inference (`whisper-rs` / `sherpa-onnx` FFI)
