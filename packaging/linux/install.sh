#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PREFIX="${PREFIX:-$HOME/.local}"
BIN_DIR="$PREFIX/bin"
APP_DIR="$PREFIX/share/applications"
ICON_DIR="$PREFIX/share/icons/hicolor/scalable/apps"
DATA_DIR="$PREFIX/share/multi-audio"

install -d "$BIN_DIR" "$APP_DIR" "$ICON_DIR" "$DATA_DIR"
install -m 755 "$SCRIPT_DIR/multi-audio" "$BIN_DIR/multi-audio"
install -m 644 "$SCRIPT_DIR/multi-audio.desktop" "$APP_DIR/multi-audio.desktop"
install -m 644 "$SCRIPT_DIR/multi-audio.svg" "$ICON_DIR/multi-audio.svg"
install -m 755 "$SCRIPT_DIR/uninstall.sh" "$DATA_DIR/uninstall.sh"

# Point .desktop Exec to installed binary path when PREFIX differs from PATH defaults
if [ "$PREFIX" != "/usr" ] && [ "$PREFIX" != "/usr/local" ]; then
  sed -i "s|^Exec=.*|Exec=$BIN_DIR/multi-audio|" "$APP_DIR/multi-audio.desktop"
fi

if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "$APP_DIR" >/dev/null 2>&1 || true
fi

if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -q -t "$PREFIX/share/icons/hicolor" >/dev/null 2>&1 || true
fi

echo "Installed Multi-Audio to $BIN_DIR/multi-audio"
echo "To uninstall later, run: $DATA_DIR/uninstall.sh"
case ":$PATH:" in
  *":$BIN_DIR:"*) ;;
  *) echo "Note: add '$BIN_DIR' to your PATH to run 'multi-audio' from any terminal." ;;
esac
