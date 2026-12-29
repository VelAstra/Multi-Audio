#!/usr/bin/env bash
set -euo pipefail

PREFIX="${PREFIX:-$HOME/.local}"
BIN_PATH="$PREFIX/bin/multi-audio"
APP_DIR="$PREFIX/share/applications"
DESKTOP_PATH="$APP_DIR/multi-audio.desktop"
ICON_PATH="$PREFIX/share/icons/hicolor/scalable/apps/multi-audio.svg"
DATA_DIR="$PREFIX/share/multi-audio"
CONFIG_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/Multi-Audio"

rm -f "$BIN_PATH" "$DESKTOP_PATH" "$ICON_PATH"
rm -rf "$DATA_DIR"

if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "$APP_DIR" >/dev/null 2>&1 || true
fi

if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -q -t "$PREFIX/share/icons/hicolor" >/dev/null 2>&1 || true
fi

echo "Multi-Audio has been uninstalled from $PREFIX."

if [ -d "$CONFIG_DIR" ]; then
  if [ -t 0 ]; then
    read -r -p "Also delete saved settings and profiles ($CONFIG_DIR)? [y/N] " reply
    case "$reply" in
      [yY]|[yY][eE][sS])
        rm -rf "$CONFIG_DIR"
        echo "Removed $CONFIG_DIR."
        ;;
      *)
        echo "Kept $CONFIG_DIR."
        ;;
    esac
  else
    echo "Saved settings kept at $CONFIG_DIR."
  fi
fi
