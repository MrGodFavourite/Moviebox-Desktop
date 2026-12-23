#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"

echo "Installing GTK3 + VTE runtime dependencies (if missing)..."
if command -v apt-get >/dev/null 2>&1; then
  sudo apt-get update -qq
  sudo apt-get install -y python3 python3-gi python3-gi-cairo gir1.2-gtk-3.0 gir1.2-vte-2.91 gir1.2-gdkpixbuf-2.0 mpv
fi

APP_DIR="$HOME/.local/share/moviebox-desktop/app"
BIN_DIR="$HOME/.local/bin"
LIBEXEC_DIR="$HOME/.local/libexec/moviebox-desktop"
ICON_DIR="$HOME/.local/share/icons/hicolor/256x256/apps"
DESKTOP_DIR="$HOME/.local/share/applications"

mkdir -p "$APP_DIR/moviebox_desktop" "$BIN_DIR" "$LIBEXEC_DIR" "$ICON_DIR" "$DESKTOP_DIR"

cp -f "$ROOT/linux-desktop/moviebox_desktop/"*.py "$APP_DIR/moviebox_desktop/"
cp -f "$ROOT/linux-desktop/moviebox-desktop" "$BIN_DIR/moviebox-desktop"
chmod +x "$BIN_DIR/moviebox-desktop"
cp -f "$ROOT/linux-desktop/assets/icon.png" "$ICON_DIR/moviebox-desktop.png"

if [ -x "$ROOT/linux-desktop/bin/moviebox-tui" ]; then
  cp -f "$ROOT/linux-desktop/bin/moviebox-tui" "$LIBEXEC_DIR/moviebox-tui"
  chmod +x "$LIBEXEC_DIR/moviebox-tui"
elif command -v cargo >/dev/null 2>&1; then
  bash "$ROOT/build-linux.sh"
  cp -f "$ROOT/linux-desktop/bin/moviebox-tui" "$LIBEXEC_DIR/moviebox-tui"
  chmod +x "$LIBEXEC_DIR/moviebox-tui"
else
  echo "Note: moviebox-tui binary not found and cargo is not installed."
  echo "Download the .deb from GitHub Releases or place moviebox-tui in $LIBEXEC_DIR/moviebox-tui."
fi

sed "s|^Exec=.*|Exec=$BIN_DIR/moviebox-desktop|" "$ROOT/linux-desktop/moviebox-desktop.desktop" > "$DESKTOP_DIR/moviebox-desktop.desktop"
update-desktop-database "$DESKTOP_DIR" 2>/dev/null || true

echo "Installed MovieBox Desktop! Launch it from your XFCE Applications menu or run: moviebox-desktop"
