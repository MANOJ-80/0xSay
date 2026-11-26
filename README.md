# 0xSay

Lightweight, 100% local, offline speech-to-text dictation tool for Linux/Wayland written in Rust.

## Features

- **Core Pipeline**: Global hotkey (`Alt+Space` via `evdev` or `0xsay ctl toggle` via GNOME Custom Shortcuts) + system tray (`ksni`) + 16 kHz PipeWire audio capture (`pw-record`) + Silero VAD v5 ONNX (`ort`) + offline STT (`sherpa-onnx-offline` / `whisper-cli`) + direct pasting.
- **Near-Zero Latency Streaming**: Transcribes incremental speech chunks while you speak and updates the floating GTK3 status pill.
- **Reliable Wayland & Terminal Pasting**: Detects terminals to send `Ctrl+Shift+V` (or `Ctrl+V` elsewhere) via `/dev/uinput` (`ydotool`/`wtype`/`xdotool` fallbacks) and restores the previous clipboard contents.
- **Context-Aware Output**: Detects the focused window (`Terminal`, `CodeEditor`, `Chat`, `Email`, `Browser`, `General`) to adjust punctuation, casing, and vocabulary hints.
- **Voice-to-Edit (Command Mode)**: Captures highlighted text and applies spoken edit commands (`make this concise`, `uppercase`, `snake case`, `bullet points`, `fix punctuation`, etc.) via a pluggable `TextRewriter` trait.
- **Polish**: Automatic PipeWire volume ducking (`wpctl`), mid-sentence self-correction cleanup, custom voice snippets/macros in `config.toml`, and a non-focus-stealing floating status pill.

## Quick Start

```bash
# Build
cargo build --release

# Download Silero VAD (and optionally an STT model)
cargo run --release -- models download silero
cargo run --release -- models list

# Optional: enable /dev/uinput + /dev/input access for direct Wayland pasting & evdev hotkeys
chmod +x scripts/setup-wayland.sh
./scripts/setup-wayland.sh

# Start the daemon
cargo run --release -- daemon
```

## CLI Control (for GNOME Custom Shortcuts)

Bind GNOME Keyboard Shortcuts to:
- Dictation toggle: `0xsay ctl toggle`
- Voice-to-Edit command mode: `0xsay ctl command`
