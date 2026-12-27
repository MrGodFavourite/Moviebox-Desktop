#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
VERSION="${1:-$(grep -m1 '^version' "$ROOT/desktop/Cargo.toml" | cut -d'"' -f2)}"
ARCH="amd64"
PKG_NAME="moviebox-desktop"
BIN_PATH="$ROOT/linux-desktop/bin/moviebox-desktop"

if [ ! -x "$BIN_PATH" ]; then
  echo "Error: $BIN_PATH not found. Run ./build-linux.sh first." >&2
  exit 1
fi

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT

mkdir -p \
  "$STAGE/DEBIAN" \
  "$STAGE/usr/bin" \
  "$STAGE/usr/share/applications" \
  "$STAGE/usr/share/icons/hicolor/256x256/apps"

# Single native Rust binary (no Python, no GTK, no VTE, no hidden terminal)
cp "$BIN_PATH" "$STAGE/usr/bin/moviebox-desktop"
chmod 755 "$STAGE/usr/bin/moviebox-desktop"

# Desktop entry and icon
cp "$ROOT/linux-desktop/moviebox-desktop.desktop" "$STAGE/usr/share/applications/moviebox-desktop.desktop"
cp "$ROOT/linux-desktop/assets/icon.png" "$STAGE/usr/share/icons/hicolor/256x256/apps/moviebox-desktop.png"

INSTALLED_SIZE="$(du -sk "$STAGE/usr" | awk '{print $1}')"
GLIBC_VER="$(ldd --version 2>/dev/null | head -n1 | grep -oE '[0-9]+\.[0-9]+$' || echo '2.39')"

cat > "$STAGE/DEBIAN/control" <<EOF
Package: ${PKG_NAME}
Version: ${VERSION}
Section: video
Priority: optional
Architecture: ${ARCH}
Installed-Size: ${INSTALLED_SIZE}
Maintainer: MrGodFavourite <https://github.com/MrGodFavourite>
Depends: libc6 (>= ${GLIBC_VER}), libgl1 | libgl1-mesa-glx, libx11-6, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, libmpv2 | libmpv1
Recommends: mpv, yt-dlp, ffmpeg
Description: Native Rust MovieBox Desktop app for Linux
 Native egui/eframe desktop client matching MovieBox-Tv with Home poster rows,
 Quick Menu search, Details with stream filters, Live TV (5-column grid,
 ClearKey & local stream proxy, DoH), Stremio addons, multi-player handoff
 (mpv, VLC, Celluloid, SMPlayer, custom), downloads, backup/restore, and
 checksum-verified updates. In-app Live TV player via libmpv. Zero Python or GTK dependencies.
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
