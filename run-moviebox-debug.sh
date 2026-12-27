#!/usr/bin/env bash
# run-moviebox-debug.sh — run MovieBox Desktop and, if anything goes wrong, drop a full
# diagnostic report (.txt) into your Downloads folder.
#
# Works with any version of the code: it finds the binary on its own, never depends on
# particular source files, and collects logs generically (stdout/stderr, the app's own log
# files, and the temporary mpv/VLC logs the app deletes on exit).
#
# Usage:
#   ./run-moviebox-debug.sh [script options] [-- app options]
#
# Script options:
#   --bin PATH      Use this binary (also: MOVIEBOX_BIN=PATH)
#   --build         Build from source first (cargo build --release; embedded-player is
#                   added automatically when libmpv-dev is installed)
#   --always        Write a report even if no problem was detected
#   --no-net        Skip the network/geo checks in the report
#   --out DIR       Where to write the report (default: your Downloads folder)
#   -h, --help      This help
#
# App options go after "--", e.g.:  ./run-moviebox-debug.sh -- --livetv
#
# Environment:
#   MB_PATTERNS     Extra regex (grep -E) of log lines that count as a problem
#   MOVIEBOX_LOG    App log level (default here: debug)

set -u
SCRIPT_VERSION="1.0"

# ---------- helpers ----------
have() { command -v "$1" >/dev/null 2>&1; }
say()  { printf '%s\n' "$*" >&2; }

BIN="${MOVIEBOX_BIN:-}"
DO_BUILD=0
ALWAYS=0
NET=1
OUT_DIR=""
APP_ARGS=()

while [ $# -gt 0 ]; do
  case "$1" in
    --bin)    BIN="${2:-}"; shift 2 ;;
    --build)  DO_BUILD=1; shift ;;
    --always) ALWAYS=1; shift ;;
    --no-net) NET=0; shift ;;
    --out)    OUT_DIR="${2:-}"; shift 2 ;;
    -h|--help) sed -n '2,28p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    --)       shift; APP_ARGS=("$@"); break ;;
    *)        APP_ARGS+=("$1"); shift ;;   # unknown options go to the app
  esac
done

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

# ---------- find the project root (optional) ----------
find_root() {
  local d
  for d in "$SCRIPT_DIR" "$PWD"; do
    while [ -n "$d" ] && [ "$d" != "/" ]; do
      if [ -f "$d/desktop/Cargo.toml" ]; then printf '%s' "$d"; return 0; fi
      if [ -f "$d/Cargo.toml" ] && grep -q 'moviebox-desktop' "$d/Cargo.toml" 2>/dev/null; then
        printf '%s' "$d"; return 0
      fi
      d="$(dirname "$d")"
    done
  done
  return 1
}
ROOT="$(find_root || true)"
CRATE_DIR=""
if [ -n "$ROOT" ]; then
  if [ -f "$ROOT/desktop/Cargo.toml" ]; then CRATE_DIR="$ROOT/desktop"; else CRATE_DIR="$ROOT"; fi
fi

# ---------- optional build ----------
if [ "$DO_BUILD" = 1 ]; then
  if [ -z "$CRATE_DIR" ]; then say "--build: could not find the project (desktop/Cargo.toml)."; exit 2; fi
  have cargo || { say "--build: cargo not found."; exit 2; }
  FEATS="${MB_FEATURES-}"
  if [ -z "${MB_FEATURES+x}" ] && have pkg-config && pkg-config --exists mpv 2>/dev/null; then
    FEATS="embedded-player"
  fi
  say "Building ($CRATE_DIR) features: ${FEATS:-none} ..."
  if [ -n "$FEATS" ]; then
    (cd "$CRATE_DIR" && cargo build --release --features "$FEATS") || { say "Build failed."; BUILD_FAILED=1; }
  else
    (cd "$CRATE_DIR" && cargo build --release) || { say "Build failed."; BUILD_FAILED=1; }
  fi
fi

# ---------- find the binary ----------
if [ -z "$BIN" ]; then
  candidates=()
  [ -n "$ROOT" ] && candidates+=(
    "$ROOT/linux-desktop/bin/moviebox-desktop"
    "$CRATE_DIR/target/release/moviebox-desktop"
    "$CRATE_DIR/target/x86_64-unknown-linux-gnu/release/moviebox-desktop"
    "$CRATE_DIR/target/debug/moviebox-desktop")
  candidates+=("$PWD/moviebox-desktop" "$SCRIPT_DIR/moviebox-desktop")
  # newest build wins when several exist
  newest=""
  for c in "${candidates[@]}"; do
    [ -x "$c" ] || continue
    if [ -z "$newest" ] || [ "$c" -nt "$newest" ]; then newest="$c"; fi
  done
  BIN="$newest"
  if [ -z "$BIN" ] && have moviebox-desktop; then BIN="$(command -v moviebox-desktop)"; fi
fi
if [ -z "$BIN" ] || [ ! -x "$BIN" ]; then
  say "Could not find the moviebox-desktop binary."
  say "Pass it with --bin PATH, set MOVIEBOX_BIN, or use --build from the project folder."
  exit 2
fi
say "Using binary: $BIN"

STALE_NOTE=""
if [ -n "$CRATE_DIR" ]; then
  newer="$(find "$CRATE_DIR/src" "$ROOT/moviebox/src" -name '*.rs' -newer "$BIN" 2>/dev/null | head -3)"
  if [ -n "$newer" ]; then
    STALE_NOTE="The binary is OLDER than the source (changed e.g.: $(echo "$newer" | head -1)). Use --build to rebuild."
    say "Note: $STALE_NOTE"
  fi
fi

# ---------- report location ----------
if [ -z "$OUT_DIR" ]; then
  if have xdg-user-dir; then OUT_DIR="$(xdg-user-dir DOWNLOAD 2>/dev/null || true)"; fi
  [ -z "$OUT_DIR" ] || [ "$OUT_DIR" = "$HOME" ] && OUT_DIR="$HOME/Downloads"
fi
mkdir -p "$OUT_DIR" 2>/dev/null || { OUT_DIR="$HOME"; }
STAMP="$(date +%Y%m%d-%H%M%S)"
REPORT="$OUT_DIR/moviebox-debug-$STAMP.txt"

# ---------- run ----------
WORK="$(mktemp -d "${TMPDIR:-/tmp}/mbdebug.XXXXXX")"
trap 'rm -rf "$WORK"' EXIT
mkdir -p "$WORK/playerlogs"
: > "$WORK/output.log.start"
OUTLOG="$WORK/output.log"
START_EPOCH="$(date +%s)"
TMP_ROOT="${TMPDIR:-/tmp}"

export RUST_BACKTRACE="${RUST_BACKTRACE:-full}"
export MOVIEBOX_LOG="${MOVIEBOX_LOG:-debug}"

# The app deletes its temporary mpv/VLC logs when the player exits, so keep copies while it runs.
(
  while :; do
    for f in "$TMP_ROOT"/moviebox-player-*.log; do
      # only logs created/updated after this run started (ignore leftovers from older runs)
      [ -f "$f" ] && [ "$f" -nt "$WORK/output.log.start" ] && cp -f "$f" "$WORK/playerlogs/$(basename "$f")" 2>/dev/null
    done
    sleep 0.5
  done
) &
WATCHER=$!

USER_INT=0
child=0
on_int() { USER_INT=1; [ "$child" -gt 0 ] && kill -INT "$child" 2>/dev/null; }
trap on_int INT TERM

say "Starting app (log level: $MOVIEBOX_LOG). Close the app or press Ctrl+C to finish."
"$BIN" "${APP_ARGS[@]}" > >(tee "$OUTLOG") 2>&1 &
child=$!
wait "$child"; EXIT=$?
# a trapped signal interrupts the first wait; wait again for the real status
if [ "$USER_INT" = 1 ]; then wait "$child" 2>/dev/null; EXIT=$?; fi
sleep 0.7   # let the process substitution (tee) flush
kill "$WATCHER" 2>/dev/null; wait "$WATCHER" 2>/dev/null
END_EPOCH="$(date +%s)"

# ---------- collect app log files (generic: any moviebox log changed during this run) ----------
APPLOGS="$WORK/applogs"; mkdir -p "$APPLOGS"
for base in "${MOVIEBOX_CONFIG_DIR:-}" "${XDG_CONFIG_HOME:-$HOME/.config}" "${XDG_DATA_HOME:-$HOME/.local/share}" "${XDG_STATE_HOME:-$HOME/.local/state}" "${XDG_CACHE_HOME:-$HOME/.cache}" "$HOME/.moviebox" ; do
  [ -n "$base" ] && [ -d "$base" ] || continue
  find "$base" -maxdepth 5 -type f \( -iname '*moviebox*.log' -o -path '*moviebox*/logs/*' \) \
       -newermt "@$((START_EPOCH-5))" 2>/dev/null
done | sort -u | head -8 | while read -r f; do
  cp -f "$f" "$APPLOGS/$(echo "$f" | tr '/' '_')" 2>/dev/null
done

# ---------- decide whether something went wrong ----------
REASONS=()
SIGNAL=""
if [ "$EXIT" -ne 0 ]; then
  if [ "$EXIT" -gt 128 ]; then
    sig=$((EXIT-128)); SIGNAL="$(kill -l "$sig" 2>/dev/null || echo "$sig")"
    if [ "$USER_INT" = 1 ] && { [ "$SIGNAL" = INT ] || [ "$SIGNAL" = TERM ]; }; then
      : # you pressed Ctrl+C: not a problem by itself
    else
      REASONS+=("app was killed by signal $SIGNAL (exit code $EXIT)")
    fi
  else
    REASONS+=("app exited with code $EXIT")
  fi
fi

PATTERNS='panicked at|stack backtrace|\bERROR\b|error while loading shared libraries|cannot open shared object|Segmentation|SIGSEGV|failed to open display|Failed to start|Player failed|Couldn.t play|dropped \(|re-resolving|stream stalled|libmpv .*failed|No supported media player|Exiting\.\.\. \(Errors|HTTP error [45][0-9][0-9]|Forbidden|Failed to open|Errors when loading|\[e\]|[Ee]rror:'
[ -n "${MB_PATTERNS:-}" ] && PATTERNS="$PATTERNS|$MB_PATTERNS"
ALLTXT="$WORK/all.txt"
cat "$OUTLOG" "$APPLOGS"/* "$WORK/playerlogs"/* > "$ALLTXT" 2>/dev/null
HITS="$(grep -aEc "$PATTERNS" "$ALLTXT" 2>/dev/null || true)"
HITS="${HITS:-0}"
[ "$HITS" -gt 0 ] && REASONS+=("$HITS suspicious log line(s) matched")
[ -n "${BUILD_FAILED:-}" ] && REASONS+=("the --build step failed (ran the previous binary)")

if [ "${#REASONS[@]}" -eq 0 ] && [ "$ALWAYS" = 0 ]; then
  say "App finished (exit code $EXIT). No problems detected — no report written. (Use --always to force one.)"
  exit "$EXIT"
fi

# ---------- build the report ----------
redact() { sed -E 's/("?[A-Za-z0-9_-]*(token|key|secret|password|passwd|cookie|auth|hdnea)[A-Za-z0-9_-]*"?[[:space:]]*[:=][[:space:]]*)"?[^",}[:space:]]+"?/\1"<redacted>"/Ig; s/(__hdnea__=)[^&"[:space:]]+/\1<redacted>/g; s/(Authorization: ).*/\1<redacted>/Ig'; }
section() { printf '\n==================== %s ====================\n' "$1"; }
run() { # run "title" cmd...
  local title="$1"; shift
  printf '\n--- %s ---\n' "$title"
  if have "$1"; then timeout 10 "$@" 2>&1 | head -${LINES_MAX:-60}; else echo "($1 not installed)"; fi
}
tail_file() { # tail_file file lines
  [ -s "$1" ] && tail -n "$2" "$1" | redact || echo "(empty)"
}

{
  echo "MovieBox Desktop debug report"
  echo "script version : $SCRIPT_VERSION"
  echo "generated      : $(date -R)"
  echo "command        : $BIN ${APP_ARGS[*]:-}"
  echo "exit code      : $EXIT ${SIGNAL:+(signal $SIGNAL)}"
  echo "ran for        : $((END_EPOCH-START_EPOCH)) s"
  echo "why this report: ${REASONS[*]:-requested with --always}" | sed 's/  */ /g'
  [ "${#REASONS[@]}" -gt 1 ] && printf '                 - %s\n' "${REASONS[@]}"
  [ -n "$STALE_NOTE" ] && echo "WARNING        : $STALE_NOTE"

  section "SUSPICIOUS LINES (first 40)"
  grep -aEn "$PATTERNS" "$ALLTXT" 2>/dev/null | redact | head -40 || true
  [ "$HITS" = 0 ] && echo "(none)"

  section "APP OUTPUT (stdout+stderr, last 300 lines)"
  tail_file "$OUTLOG" 300

  section "APP LOG FILES (last 250 lines each)"
  if ls "$APPLOGS"/* >/dev/null 2>&1; then
    for f in "$APPLOGS"/*; do printf '\n--- %s ---\n' "$(basename "$f" | tr '_' '/')"; tail_file "$f" 250; done
  else
    echo "(no moviebox log file changed during this run)"
  fi

  section "PLAYER (mpv/VLC) LOGS captured while the app ran"
  if ls "$WORK/playerlogs"/* >/dev/null 2>&1; then
    for f in "$WORK/playerlogs"/*; do printf '\n--- %s ---\n' "$(basename "$f")"; tail_file "$f" 150; done
  else
    echo "(no external player was started)"
  fi

  section "BINARY"
  echo "path : $BIN"
  ls -l "$BIN" 2>&1
  [ -n "$ROOT" ] && echo "project root : $ROOT"
  if [ -n "$ROOT" ] && have git && git -C "$ROOT" rev-parse --git-dir >/dev/null 2>&1; then
    echo "git  : $(git -C "$ROOT" rev-parse --short HEAD 2>/dev/null) $(git -C "$ROOT" status --porcelain 2>/dev/null | wc -l) uncommitted file(s)"
  fi
  printf -- '--version : '; timeout 5 "$BIN" --version 2>&1 | head -2
  if have ldd; then
    echo "--- missing shared libraries ---"
    ldd "$BIN" 2>&1 | grep -i "not found" || echo "(none)"
    echo "--- libmpv linked? ---"; ldd "$BIN" 2>&1 | grep -i mpv || echo "(not linked: built without embedded-player)"
  fi

  section "SYSTEM"
  echo "kernel   : $(uname -srm)"
  [ -r /etc/os-release ] && grep -E '^(PRETTY_NAME|VERSION_ID)=' /etc/os-release
  echo "session  : XDG_SESSION_TYPE=${XDG_SESSION_TYPE:-?} WAYLAND_DISPLAY=${WAYLAND_DISPLAY:-} DISPLAY=${DISPLAY:-} DESKTOP=${XDG_CURRENT_DESKTOP:-?}"
  echo "cpu      : $(grep -m1 'model name' /proc/cpuinfo 2>/dev/null | cut -d: -f2- | sed 's/^ //')"
  echo "memory   : $(awk '/MemTotal|MemAvailable/ {printf "%s %.1f GB  ", $1, $2/1048576}' /proc/meminfo 2>/dev/null)"
  LINES_MAX=6 run "GPU" bash -c 'lspci 2>/dev/null | grep -iE "vga|3d|display"'
  LINES_MAX=14 run "OpenGL" bash -c 'glxinfo -B 2>/dev/null || eglinfo -B 2>/dev/null || echo "(glxinfo/eglinfo not installed)"'
  LINES_MAX=3 run "mpv" mpv --version
  LINES_MAX=1 run "vlc" vlc --version
  LINES_MAX=1 run "ffmpeg" ffmpeg -version
  echo; echo "--- libmpv on this system ---"
  { ldconfig -p 2>/dev/null | grep -i libmpv; } || echo "(libmpv not found by ldconfig)"

  section "APP SETTINGS (desktop_prefs.json, secrets redacted)"
  PREFS="$(find "${MOVIEBOX_CONFIG_DIR:-/nonexistent}" "${XDG_CONFIG_HOME:-$HOME/.config}" "$HOME/.local/share" -maxdepth 4 -name desktop_prefs.json 2>/dev/null | head -1)"
  if [ -n "$PREFS" ]; then echo "$PREFS"; redact < "$PREFS" | head -80; else echo "(not found)"; fi

  section "KERNEL MESSAGES ABOUT THE APP (crashes)"
  { dmesg 2>/dev/null | grep -i moviebox | tail -10; } || true
  { have journalctl && journalctl -k --since "@$START_EPOCH" --no-pager 2>/dev/null | grep -i -E "moviebox|segfault" | tail -10; } || true
  echo "(empty if none or not permitted)"

  if [ "$NET" = 1 ]; then
    section "NETWORK"
    if have curl; then
      printf 'public IP country : '; timeout 6 curl -s https://ipinfo.io/country 2>/dev/null || echo "(lookup failed)"
      echo
      for u in https://www.google.com https://github.com; do
        printf '%-26s ' "$u"; timeout 8 curl -s -o /dev/null -w '%{http_code} in %{time_total}s\n' "$u" 2>/dev/null || echo "FAILED"
      done
    else echo "(curl not installed)"; fi
    printf 'DNS (example.com)  : '; { getent hosts example.com | head -1; } 2>/dev/null || echo "FAILED"
    echo "proxy env: http_proxy=${http_proxy:-} https_proxy=${https_proxy:-} (VPN/proxy can change Live TV geo results)"
  fi
} > "$REPORT" 2>&1

say ""
say "Problem report written to: $REPORT"
say "Reason: ${REASONS[*]:-requested with --always}"
exit "$EXIT"
