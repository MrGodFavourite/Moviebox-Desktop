#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
TARGET="x86_64-unknown-linux-gnu"

echo "Building native moviebox-desktop for ${TARGET} (baseline x86-64, no AVX/AVX2)..."
cd "$ROOT/desktop"
RUSTFLAGS="-C target-cpu=x86-64" cargo build --release --target "$TARGET"

mkdir -p "$ROOT/linux-desktop/bin"
cp -f "$ROOT/desktop/target/${TARGET}/release/moviebox-desktop" "$ROOT/linux-desktop/bin/moviebox-desktop"
chmod +x "$ROOT/linux-desktop/bin/moviebox-desktop"
ls -lh "$ROOT/linux-desktop/bin/moviebox-desktop"
