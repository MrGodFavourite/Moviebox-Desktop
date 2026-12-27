#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
TARGET="x86_64-unknown-linux-gnu"
# Cargo features. The embedded Live TV player needs libmpv (apt: libmpv-dev) at build time.
# Use MB_FEATURES="" ./build-linux.sh for a build without it.
FEATURES="${MB_FEATURES-embedded-player}"
FEATURE_ARGS=()
if [ -n "$FEATURES" ]; then FEATURE_ARGS=(--features "$FEATURES"); fi

echo "Building native moviebox-desktop for ${TARGET} (baseline x86-64, no AVX/AVX2), features: ${FEATURES:-none}..."
cd "$ROOT/desktop"
RUSTFLAGS="-C target-cpu=x86-64" cargo build --release --target "$TARGET" "${FEATURE_ARGS[@]}"

mkdir -p "$ROOT/linux-desktop/bin"
cp -f "$ROOT/desktop/target/${TARGET}/release/moviebox-desktop" "$ROOT/linux-desktop/bin/moviebox-desktop"
chmod +x "$ROOT/linux-desktop/bin/moviebox-desktop"
ls -lh "$ROOT/linux-desktop/bin/moviebox-desktop"
