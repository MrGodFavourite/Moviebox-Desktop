#!/usr/bin/env bash
# Installs a locally built MovieBox Desktop for the current user.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
BIN="$ROOT/linux-desktop/bin/moviebox-desktop"
BIN_DIR="$HOME/.local/bin"
ICON_DIR="$HOME/.local/share/icons/hicolor/256x256/apps"
DESKTOP_DIR="$HOME/.local/share/applications"

if [ ! -x "$BIN" ]; then
  echo "Binary not found. Run ./build-linux.sh first, or install the .deb from Releases." >&2
  exit 1
fi

mkdir -p "$BIN_DIR" "$ICON_DIR" "$DESKTOP_DIR"
install -m 755 "$BIN" "$BIN_DIR/moviebox-desktop"
install -m 644 "$ROOT/linux-desktop/assets/icon.png" "$ICON_DIR/moviebox-desktop.png"
sed "s|/usr/bin/moviebox-desktop|$BIN_DIR/moviebox-desktop|g" \
  "$ROOT/linux-desktop/moviebox-desktop.desktop" > "$DESKTOP_DIR/moviebox-desktop.desktop"
update-desktop-database "$DESKTOP_DIR" 2>/dev/null || true

echo "Installed. Launch from the applications menu or run: moviebox-desktop"
