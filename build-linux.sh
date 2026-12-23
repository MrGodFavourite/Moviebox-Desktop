#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
TARGET="x86_64-unknown-linux-gnu"

echo "Building moviebox-tui for ${TARGET} (baseline x86-64, no AVX/AVX2)..."
cd "$ROOT/moviebox"
RUSTFLAGS="-C target-cpu=x86-64" cargo build --release --locked --target "$TARGET"

mkdir -p "$ROOT/linux-desktop/bin"
cp -f "$ROOT/moviebox/target/${TARGET}/release/moviebox-tui" "$ROOT/linux-desktop/bin/moviebox-tui"
chmod +x "$ROOT/linux-desktop/bin/moviebox-tui"
ls -lh "$ROOT/linux-desktop/bin/moviebox-tui"
