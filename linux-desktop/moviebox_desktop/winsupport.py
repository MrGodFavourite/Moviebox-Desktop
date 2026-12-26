"""Windows support for the shared desktop UI. Nothing here changes Linux behaviour."""

from __future__ import annotations

import json
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

IS_WINDOWS = os.name == "nt"
NO_WINDOW = 0x08000000  # CREATE_NO_WINDOW
NEW_CONSOLE = 0x00000010  # CREATE_NEW_CONSOLE


def app_dirs() -> tuple[Path, Path, Path, Path]:
    """Same folders as the earlier Windows launcher, so history and favorites carry over."""
    roaming = Path(os.environ.get("APPDATA") or Path.home() / "AppData/Roaming")
    local = Path(os.environ.get("LOCALAPPDATA") or Path.home() / "AppData/Local")
    config = roaming / "moviebox-desktop"
    dirs = (config, config / "data", local / "moviebox-desktop/cache", local / "moviebox-desktop/runtime")
    for d in dirs:
        d.mkdir(parents=True, exist_ok=True)
    return dirs


def extend_path() -> None:
    """Players and WezTerm often install without adding themselves to PATH."""
    pf = os.environ.get("ProgramFiles", r"C:\Program Files")
    pf86 = os.environ.get("ProgramFiles(x86)", r"C:\Program Files (x86)")
    local = os.environ.get("LOCALAPPDATA", "")
    extra = [
        rf"{pf}\mpv", rf"{pf}\MPV Player", rf"{pf}\VideoLAN\VLC", rf"{pf86}\VideoLAN\VLC",
        rf"{pf}\SMPlayer", rf"{pf}\WezTerm", rf"{local}\Programs\WezTerm",
        rf"{local}\Programs\mpv", rf"{local}\Microsoft\WinGet\Links",
        str(Path.home() / "scoop/shims"), r"C:\ProgramData\chocolatey\bin",
    ]
    current = os.environ.get("PATH", "")
    os.environ["PATH"] = os.pathsep.join([current] + [d for d in extra if os.path.isdir(d)])


def engine_binary() -> str | None:
    env = os.environ.get("MOVIEBOX_BIN")
    if env and Path(env).is_file():
        return env
    bases = []
    if getattr(sys, "frozen", False):
        exe_dir = Path(sys.executable).resolve().parent  # {app}\gui
        bases += [exe_dir.parent / "bin", exe_dir]
    root = Path(__file__).resolve().parents[2]
    bases += [root / "windows-desktop/bin", root / "moviebox/target/release",
              root / "moviebox/target/x86_64-pc-windows-msvc/release"]
    for base in bases:
        if (base / "moviebox-tui.exe").is_file():
            return str(base / "moviebox-tui.exe")
    return shutil.which("moviebox-tui")


def self_command() -> list[str]:
    if getattr(sys, "frozen", False):
        return [sys.executable]
    return [sys.executable, str(Path(__file__).resolve().parent.parent / "moviebox-desktop")]


def open_path(target: str) -> None:
    os.startfile(target)  # type: ignore[attr-defined]


def mpv_get_props(pipe: str) -> tuple[float | None, float | None]:
    """mpv's JSON IPC is a named pipe on Windows."""
    found: dict[int, float] = {}
    try:
        with open(pipe, "r+b", buffering=0) as f:
            for rid, prop in ((1, "time-pos"), (2, "duration")):
                f.write((json.dumps({"command": ["get_property", prop], "request_id": rid}) + "\n").encode())
            buf = b""
            deadline = time.monotonic() + 0.6
            while len(found) < 2 and time.monotonic() < deadline:
                chunk = f.read(4096)
                if not chunk:
                    break
                buf += chunk
                while b"\n" in buf:
                    line, buf = buf.split(b"\n", 1)
                    try:
                        obj = json.loads(line)
                    except ValueError:
                        continue
                    if obj.get("error") == "success" and isinstance(obj.get("data"), (int, float)):
                        found[obj.get("request_id")] = float(obj["data"])
    except OSError:
        pass
    return found.get(1), found.get(2)


def removable_drives() -> list[tuple[str, Path]]:
    import ctypes

    kernel32 = ctypes.windll.kernel32  # type: ignore[attr-defined]
    mask = kernel32.GetLogicalDrives()
    out = []
    for i in range(26):
        root = f"{chr(65 + i)}:\\"
        if mask & (1 << i) and kernel32.GetDriveTypeW(root) == 2:  # DRIVE_REMOVABLE
            out.append((root[:2], Path(root)))
    return out


def _wezterm_config(runtime_dir: Path, background: str, font_size: int, maximized: bool) -> Path:
    """Gives WezTerm the same shortcuts the Linux launcher gives Kitty."""

    def lua(s: str) -> str:
        return "[==[" + s + "]==]"

    def bind(key: str, mods: str, flag: str) -> str:
        args = ", ".join(lua(a) for a in self_command() + [flag])
        return (f"  {{ key = '{key}', mods = '{mods}', action = wezterm.action_callback("
                f"function() wezterm.background_child_process({{ {args} }}) end) }},\n")

    text = (
        "local wezterm = require 'wezterm'\n"
        "local config = wezterm.config_builder()\n"
        f"config.font_size = {font_size}\n"
        f"config.colors = {{ background = '{background}' }}\n"
        "config.enable_tab_bar = false\n"
        "config.window_close_confirmation = 'NeverPrompt'\n"
        "config.audible_bell = 'Disabled'\n"
        "config.scrollback_lines = 0\n"
        "config.keys = {\n"
        + bind("F10", "NONE", "--menu")
        + bind("m", "CTRL", "--menu")
        + bind("t", "CTRL", "--livetv")
        + bind("p", "CTRL", "--player")
        + "  { key = 'F11', mods = 'NONE', action = wezterm.action.ToggleFullScreen },\n}\n"
    )
    if maximized:
        text += "wezterm.on('gui-startup', function(cmd)\n  local _, _, w = wezterm.mux.spawn_window(cmd or {})\n  w:gui_window():maximize()\nend)\n"
    text += "return config\n"
    path = runtime_dir / "wezterm-moviebox.lua"
    path.write_text(text, encoding="utf-8")
    return path


def run_engine(bin_path: str, env: dict[str, str], runtime_dir: Path, background: str,
               font_size: int, maximized: bool, use_wezterm: bool) -> int:
    """Start the engine and wait, so the caller can back up afterwards."""
    wezterm = shutil.which("wezterm-gui") if use_wezterm else None
    if wezterm:
        # Windows' ConPTY tends to drop Kitty image codes; iTerm2 images get through.
        env["MOVIEBOX_IMAGE_PROTOCOL"] = "iterm2"
        cfg = _wezterm_config(runtime_dir, background, font_size, maximized)
        cmd = [wezterm, "--config-file", str(cfg), "start", "--always-new-process", "--", bin_path]
        return subprocess.call(cmd, env=env)
    env.pop("MOVIEBOX_IMAGE_PROTOCOL", None)  # let the engine detect Sixel / half blocks
    return subprocess.call([bin_path], env=env, creationflags=NEW_CONSOLE)
