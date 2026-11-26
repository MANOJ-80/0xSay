#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
mkdir -p "$HOME/.local/bin" "$HOME/.local/share/applications"

cp "$ROOT_DIR/target/release/0xsay" "$HOME/.local/bin/0xsay"
chmod +x "$HOME/.local/bin/0xsay"
cp "$ROOT_DIR/scripts/0xsay.desktop" "$HOME/.local/share/applications/0xsay.desktop"

echo "Installed 0xsay to $HOME/.local/bin/0xsay"
echo "Installed desktop entry to $HOME/.local/share/applications/0xsay.desktop"
