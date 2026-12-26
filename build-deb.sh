#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
VERSION="${1:-$(grep -m1 '^version' "$ROOT/moviebox/Cargo.toml" | cut -d'"' -f2)}"
BUILD_NUM="${GITHUB_RUN_NUMBER:-0}"
ARCH="amd64"
PKG_NAME="moviebox-desktop"
BIN_PATH="$ROOT/linux-desktop/bin/moviebox-tui"

if [ ! -x "$BIN_PATH" ]; then
  echo "Error: $BIN_PATH not found. Run ./build-linux.sh first." >&2
  exit 1
fi

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT

mkdir -p \
  "$STAGE/DEBIAN" \
  "$STAGE/usr/bin" \
  "$STAGE/usr/libexec/moviebox-desktop" \
  "$STAGE/usr/share/moviebox-desktop/moviebox_desktop" \
  "$STAGE/usr/share/applications" \
  "$STAGE/usr/share/icons/hicolor/256x256/apps"

# Copy Rust engine binary
cp "$BIN_PATH" "$STAGE/usr/libexec/moviebox-desktop/moviebox-tui"
chmod 755 "$STAGE/usr/libexec/moviebox-desktop/moviebox-tui"

# Copy Python GTK3/VTE app
cp "$ROOT/linux-desktop/moviebox_desktop/"*.py "$STAGE/usr/share/moviebox-desktop/moviebox_desktop/"
sed -i "s/^__version__ = .*/__version__ = \"${VERSION}\"/" "$STAGE/usr/share/moviebox-desktop/moviebox_desktop/__init__.py"
sed -i "s/^__build_number__ = .*/__build_number__ = ${BUILD_NUM}/" "$STAGE/usr/share/moviebox-desktop/moviebox_desktop/__init__.py"

cp "$ROOT/linux-desktop/moviebox-desktop" "$STAGE/usr/bin/moviebox-desktop"
chmod 755 "$STAGE/usr/bin/moviebox-desktop"

# Desktop entry and icon
cp "$ROOT/linux-desktop/moviebox-desktop.desktop" "$STAGE/usr/share/applications/moviebox-desktop.desktop"
cp "$ROOT/linux-desktop/assets/icon.png" "$STAGE/usr/share/icons/hicolor/256x256/apps/moviebox-desktop.png"

INSTALLED_SIZE="$(du -sk "$STAGE/usr" | awk '{print $1}')"

cat > "$STAGE/DEBIAN/control" <<EOF
Package: ${PKG_NAME}
Version: ${VERSION}
Section: video
Priority: optional
Architecture: ${ARCH}
Installed-Size: ${INSTALLED_SIZE}
Maintainer: MrGodFavourite <https://github.com/MrGodFavourite>
Depends: python3 (>= 3.10), kitty | gir1.2-vte-2.91, python3-gi, gir1.2-gtk-3.0, python3-gi-cairo, gir1.2-gdkpixbuf-2.0
Recommends: kitty, mpv, yt-dlp, ffmpeg, python3-cryptography
Description: Ultra-lightweight MovieBox Desktop app for Linux Mint XFCE
 Kitty-first desktop port of MovieBox-Tv v2.0.0 with native Kitty Graphics
 Protocol posters (zero Cairo image drawer overhead), MX Player & Nuvio badges,
 multi-player handoff (mpv, VLC, Celluloid, SMPlayer, custom), Live TV
 browser (India/JioTV/FanCode/SonyLIV/Global/iptv-org/M3U), fast downloads,
 USB drive picker, backup/restore, diagnostics, and GitHub Releases updater.
EOF

cat > "$STAGE/DEBIAN/postinst" <<'EOF'
#!/bin/sh
set -e
if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database -q /usr/share/applications || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -q -t -f /usr/share/icons/hicolor || true
fi
EOF
chmod 755 "$STAGE/DEBIAN/postinst"

mkdir -p "$ROOT/dist"
OUT_DEB="$ROOT/dist/${PKG_NAME}_${VERSION}_${ARCH}.deb"
dpkg-deb --build --root-owner-group "$STAGE" "$OUT_DEB"
ls -lh "$OUT_DEB"
