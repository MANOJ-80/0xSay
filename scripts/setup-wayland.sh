#!/usr/bin/env bash
set -euo pipefail

echo "Configuring Wayland uinput + input permissions for 0xSay..."
echo 'KERNEL=="uinput", GROUP="input", MODE="0660", OPTIONS+="static_node=uinput"' | sudo tee /etc/udev/rules.d/99-0xsay-uinput.rules >/dev/null
sudo usermod -aG input "$USER"
sudo udevadm control --reload-rules
sudo udevadm trigger /dev/uinput || true

echo "Done. Log out and back in (or run 'newgrp input') for group membership to apply."
echo "Alternative without udev: bind a GNOME Custom Shortcut to '0xsay ctl toggle' and install 'ydotool' or 'wtype'."
