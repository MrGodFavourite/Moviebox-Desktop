"""Ultra-lightweight Kitty-first launcher & on-demand subcommand router for MovieBox Desktop.

Zero GTK3 / VTE / Cairo imports on default Kitty launch:
  - Runs moviebox-tui natively inside Kitty (or Ghostty / WezTerm) with Kitty Graphics Protocol
    posters — eliminating the GTK3/VTE process and Cairo image drawer overlay completely.
  - Live TV (--livetv), Quick Menu (--menu), Player Picker (--player), and Addons Web UI
    (--addons-web) spawn on demand and exit immediately when closed (0 MB idle RAM).
  - Optional --gtk flag retains the legacy GTK3 + VTE + Cairo overlay window as a fallback.
"""

from __future__ import annotations

import os
import shlex
import shutil
import stat
import subprocess
import sys
from pathlib import Path

from . import __version__, winsupport
from .backup import BackupManager
from .prefs import Prefs

# Background hex colors matching theme.py so Kitty opens seamlessly with zero white flash.
THEME_BG_HEX: dict[str, str] = {
    "OLED": "#000000",
    "Mocha": "#1e1e2e",
    "Nord": "#2e3440",
    "Dracula": "#282a36",
    "Gruvbox": "#282828",
    "TokyoNight": "#1a1b26",
}


def xdg_paths() -> tuple[Path, Path, Path, Path]:
    if winsupport.IS_WINDOWS:
        return winsupport.app_dirs()
    xdg_cfg = Path(os.environ.get("XDG_CONFIG_HOME") or (Path.home() / ".config"))
    xdg_data = Path(os.environ.get("XDG_DATA_HOME") or (Path.home() / ".local/share"))
    xdg_cache = Path(os.environ.get("XDG_CACHE_HOME") or (Path.home() / ".cache"))
    config_dir = xdg_cfg / "moviebox-desktop"
    data_dir = xdg_data / "moviebox-desktop"
    cache_dir = xdg_cache / "moviebox-desktop"
    runtime_dir = cache_dir / "runtime"
    for d in (config_dir, data_dir, cache_dir, runtime_dir):
        d.mkdir(parents=True, exist_ok=True)
    return config_dir, data_dir, cache_dir, runtime_dir


def find_moviebox_binary() -> str | None:
    """Locate the compiled Rust moviebox-tui binary."""
    if winsupport.IS_WINDOWS:
        return winsupport.engine_binary()
    env_bin = os.environ.get("MOVIEBOX_BIN")
    if env_bin and Path(env_bin).is_file():
        return env_bin

    here = Path(__file__).resolve().parent
    candidates = [
        Path("/usr/libexec/moviebox-desktop/moviebox-tui"),
        Path("/usr/local/libexec/moviebox-desktop/moviebox-tui"),
        Path.home() / ".local/libexec/moviebox-desktop/moviebox-tui",
        here.parent / "bin/moviebox-tui",
        here.parent.parent / "moviebox/target/release/moviebox-tui",
        here.parent.parent / "moviebox/target/x86_64-unknown-linux-gnu/release/moviebox-tui",
        Path.home() / ".local/bin/moviebox-tui",
        Path.home() / ".local/bin/moviebox-tui-torrent",
    ]
    for c in candidates:
        if c.is_file() and os.access(c, os.X_OK):
            return str(c)

    for name in ("moviebox-tui", "moviebox-tui-torrent"):
        found = shutil.which(name)
        if found:
            return found
    return None


def find_self_executable() -> str:
    """Resolve the moviebox-desktop launcher command for Kitty keybinds & open-player.sh."""
    found = shutil.which("moviebox-desktop")
    if found:
        return found
    here = Path(__file__).resolve().parent.parent / "moviebox-desktop"
    if here.is_file():
        return str(here)
    return sys.argv[0]


def _resolve_active_player_id(prefs: Prefs) -> str:
    saved = prefs.get("player_id")
    if saved in ("ask", "custom"):
        return saved
    if isinstance(saved, str) and saved and shutil.which(saved):
        return saved
    if shutil.which("mpv"):
        return "mpv"
    for candidate in ("vlc", "celluloid", "smplayer", "haruna", "parole", "totem", "kodi"):
        if shutil.which(candidate):
            return candidate
    return "mpv"


def _write_standalone_open_script(runtime_dir: Path, self_cmd: str) -> Path:
    """Write a tiny POSIX wrapper that invokes moviebox-desktop --open-player on demand."""
    runtime_dir.mkdir(parents=True, exist_ok=True)
    script_path = runtime_dir / "open-player-standalone.sh"
    script = (
        "#!/bin/sh\n"
        'for a; do U="$a"; done\n'
        f'exec {shlex.quote(self_cmd)} --open-player "$U"\n'
    )
    script_path.write_text(script, encoding="utf-8")
    mode = script_path.stat().st_mode
    script_path.chmod(mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)
    return script_path


def build_engine_env(
    prefs: Prefs,
    config_dir: Path,
    data_dir: Path,
    cache_dir: Path,
    runtime_dir: Path,
    *,
    image_protocol: str = "kitty",
    native_posters: bool = False,
    gui_host: bool = False,
) -> dict[str, str]:
    env = dict(os.environ)
    env["COLORTERM"] = "truecolor"
    env["MOVIEBOX_DESKTOP"] = "1"
    if gui_host:
        env["MOVIEBOX_GUI_HOST"] = "1"
    else:
        env.pop("MOVIEBOX_GUI_HOST", None)

    if native_posters:
        env["MOVIEBOX_NATIVE_POSTERS"] = "1"
        env["MOVIEBOX_IMAGE_PROTOCOL"] = "halfblocks"
    else:
        env.pop("MOVIEBOX_NATIVE_POSTERS", None)
        env["MOVIEBOX_IMAGE_PROTOCOL"] = image_protocol

    # Respect DoH preference in Rust engine too (bypasses Indian ISP DNS blocks)
    doh_provider = str(prefs.get("doh_provider") or "cloudflare")
    env["MOVIEBOX_DOH"] = "0" if doh_provider == "system" else "1"

    env["MOVIEBOX_FILES"] = str(runtime_dir)
    env["MOVIEBOX_CONFIG_DIR"] = str(config_dir)
    env["MOVIEBOX_DATA_DIR"] = str(data_dir)
    env["MOVIEBOX_CACHE_DIR"] = str(cache_dir)

    dl_default = Path.home() / "Downloads"
    env["MOVIEBOX_DOWNLOAD_DIR"] = str(dl_default)
    chosen_dl = prefs.get("download_dir")
    if chosen_dl:
        env["MOVIEBOX_DOWNLOAD_DIR_FORCE"] = str(chosen_dl)
    else:
        env.pop("MOVIEBOX_DOWNLOAD_DIR_FORCE", None)

    pid = _resolve_active_player_id(prefs)
    if pid == "mpv":
        env["MOVIEBOX_PLAYER"] = "mpv"
        env.pop("MOVIEBOX_ANDROID_PLAYER_PATH", None)
    elif pid == "vlc":
        env["MOVIEBOX_PLAYER"] = "vlc"
        env.pop("MOVIEBOX_ANDROID_PLAYER_PATH", None)
    elif winsupport.IS_WINDOWS and not getattr(sys, "frozen", False):
        env["MOVIEBOX_PLAYER"] = "mpv"  # custom/ask handoff needs the packaged .exe
    elif winsupport.IS_WINDOWS:
        env["MOVIEBOX_PLAYER"] = "android"  # engine's "external opener" hook
        env["MOVIEBOX_ANDROID_PLAYER_PATH"] = sys.executable
    else:
        open_script = _write_standalone_open_script(runtime_dir, find_self_executable())
        env["MOVIEBOX_PLAYER"] = "android"
        env["MOVIEBOX_ANDROID_PLAYER_PATH"] = str(open_script)

    return env


def _write_session_runner(runtime_dir: Path, bin_path: str, self_cmd: str) -> Path:
    """Tiny POSIX /bin/sh wrapper (<1 MB RAM) that runs moviebox-tui and auto-backs up on exit."""
    runner = runtime_dir / "session-runner.sh"
    script = (
        "#!/bin/sh\n"
        f'{shlex.quote(bin_path)} "$@"\n'
        "RC=$?\n"
        f'{shlex.quote(self_cmd)} --backup-quiet >/dev/null 2>&1 || true\n'
        "exit $RC\n"
    )
    runner.write_text(script, encoding="utf-8")
    mode = runner.stat().st_mode
    runner.chmod(mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)
    return runner


def _detect_graphics_terminal(prefs: Prefs) -> str | None:
    """Pick the lightest installed terminal with native Kitty Graphics Protocol support."""
    backend = str(prefs.get("terminal_backend") or "auto").lower()
    if backend == "gtk":
        return None
    if backend in ("kitty", "ghostty", "wezterm"):
        return backend if shutil.which(backend) else None
    for term in ("kitty", "ghostty", "wezterm"):
        if shutil.which(term):
            return term
    return None


def _launch_in_kitty(
    bin_path: str,
    prefs: Prefs,
    config_dir: Path,
    data_dir: Path,
    cache_dir: Path,
    runtime_dir: Path,
) -> int:
    self_cmd = find_self_executable()
    runner = _write_session_runner(runtime_dir, bin_path, self_cmd)
    env = build_engine_env(
        prefs,
        config_dir,
        data_dir,
        cache_dir,
        runtime_dir,
        image_protocol="kitty",
        native_posters=False,
        gui_host=False,
    )

    theme_name = str(prefs.get("ui_theme") or "Mocha")
    bg_hex = THEME_BG_HEX.get(theme_name, "#1e1e2e")
    font_size = int(prefs.get("font_size", 12))
    start_max = bool(prefs.get("start_maximized", True))

    cmd = [
        "kitty",
        "--class",
        "moviebox-desktop",
        "--name",
        "moviebox-desktop",
        "--title",
        "MovieBox Desktop",
    ]
    if start_max:
        cmd.append("--start-as=maximized")

    # Lightweight Kitty overrides: 0 scrollback RAM, instant close, theme-matched bg,
    # and on-demand F10 / Ctrl+M / Ctrl+T / Ctrl+P desktop helper bindings.
    cmd.extend([
        "-o", "scrollback_lines=0",
        "-o", "confirm_os_window_close=0",
        "-o", "enable_audio_bell=no",
        "-o", "cursor_blink_interval=0",
        "-o", "window_padding_width=2",
        "-o", f"background={bg_hex}",
        "-o", f"font_size={font_size}",
        "-o", f"map f10 launch --type=background {self_cmd} --menu",
        "-o", f"map ctrl+m launch --type=background {self_cmd} --menu",
        "-o", f"map ctrl+t launch --type=background {self_cmd} --livetv",
        "-o", f"map ctrl+p launch --type=background {self_cmd} --player",
        "-o", "map f11 toggle_fullscreen",
        str(runner),
    ])
    os.execvpe("kitty", cmd, env)
    return 0


def _launch_in_alt_terminal(
    term: str,
    bin_path: str,
    prefs: Prefs,
    config_dir: Path,
    data_dir: Path,
    cache_dir: Path,
    runtime_dir: Path,
) -> int:
    self_cmd = find_self_executable()
    runner = _write_session_runner(runtime_dir, bin_path, self_cmd)
    env = build_engine_env(
        prefs,
        config_dir,
        data_dir,
        cache_dir,
        runtime_dir,
        image_protocol="kitty",
        native_posters=False,
        gui_host=False,
    )
    if term == "ghostty":
        cmd = ["ghostty", "--title=MovieBox Desktop", "-e", str(runner)]
    else:  # wezterm
        cmd = ["wezterm", "start", "--class", "moviebox-desktop", "--", str(runner)]
    os.execvpe(term, cmd, env)
    return 0


def _launch_windows(
    bin_path: str | None,
    prefs: Prefs,
    config_dir: Path,
    data_dir: Path,
    cache_dir: Path,
    runtime_dir: Path,
) -> int:
    if not bin_path:
        import ctypes

        ctypes.windll.user32.MessageBoxW(0, "moviebox-tui.exe was not found. Please reinstall.", "MovieBox Desktop", 0x10)
        return 1
    env = build_engine_env(prefs, config_dir, data_dir, cache_dir, runtime_dir)
    rc = winsupport.run_engine(
        bin_path,
        env,
        runtime_dir,
        background=THEME_BG_HEX.get(str(prefs.get("ui_theme") or "Mocha"), "#1e1e2e"),
        font_size=int(prefs.get("font_size", 12)),
        maximized=bool(prefs.get("start_maximized", True)),
        use_wezterm=str(prefs.get("terminal_backend") or "auto").lower() in ("auto", "wezterm"),
    )
    BackupManager(config_dir, data_dir, prefs).backup_sync()
    return rc


def _launch_tv(
    bin_path: str,
    prefs: Prefs,
    config_dir: Path,
    data_dir: Path,
    cache_dir: Path,
    runtime_dir: Path,
) -> int:
    """MovieBox TV style window with the engine hidden behind it."""
    import subprocess

    import gi

    gi.require_version("Gtk", "3.0")
    from gi.repository import Gtk

    from .enginehost import Engine
    from .livetv import LiveTvWindow
    from .player import PlayerBridge
    from .tvui import TvWindow

    env = build_engine_env(prefs, config_dir, data_dir, cache_dir, runtime_dir)
    engine = Engine(bin_path, env, runtime_dir / "native")

    def make_livetv(parent):
        # Never shown: it loads channels and handles playback for the TV screen.
        return LiveTvWindow(parent, cache_dir, data_dir, PlayerBridge(parent, runtime_dir, data_dir, prefs, lambda _s: None,
                                                             lambda _m: None, lambda: None), lambda _m: None, prefs)

    def open_dialog(mode: str) -> None:
        cmd = winsupport.self_command() if winsupport.IS_WINDOWS else [find_self_executable()]
        subprocess.Popen(cmd + [f"--{mode}"])

    window = TvWindow(engine, cache_dir, make_livetv, open_dialog)
    window.connect("destroy", Gtk.main_quit)
    if prefs.get("start_maximized", True):
        window.maximize()
    window.show_all()
    Gtk.main()
    engine.close()
    BackupManager(config_dir, data_dir, prefs).backup_sync()
    return 0


def _run_standalone_livetv() -> int:
    import gi

    gi.require_version("Gtk", "3.0")
    from gi.repository import Gtk

    from .doh import DOH_CLOUDFLARE, configure_doh
    from .geo import auto_detect_livetv_region
    from .livetv import LiveTvWindow
    from .player import PlayerBridge
    from .theme import ThemePalette

    config_dir, data_dir, cache_dir, runtime_dir = xdg_paths()
    prefs = Prefs(config_dir)
    configure_doh(
        str(prefs.get("doh_provider") or DOH_CLOUDFLARE),
        str(prefs.get("doh_custom_url") or ""),
    )
    ThemePalette().apply(str(prefs.get("ui_theme") or "Mocha"), terminal=None)

    if not prefs.get("livetv_user_manually_set", False):
        import threading

        threading.Thread(
            target=auto_detect_livetv_region,
            args=(prefs,),
            daemon=True,
            name="mb-geo-detect",
        ).start()

    player = PlayerBridge(
        window=None,
        files_dir=runtime_dir,
        data_dir=data_dir,
        prefs=prefs,
        send_to_terminal=lambda _s: None,
        show_toast=lambda _m: None,
        on_player_changed=lambda: None,
    )

    def _open_doh() -> None:
        from .dialogs import DialogManager

        dm = DialogManager(
            window=win,
            prefs=prefs,
            send=lambda _s: None,
            show_toast=lambda _m: None,
            on_pick_player=player.pick_player,
            on_adjust_text_size=lambda _d: None,
            on_restart_session=lambda: None,
            on_open_livetv=lambda: None,
            on_check_updates=lambda: None,
            on_run_self_test=lambda: None,
            on_export_diagnostics=lambda: None,
            on_backup_now=lambda: None,
            on_restore_now=lambda: None,
            on_toggle_topbar=lambda: None,
            on_toggle_fullscreen=lambda: None,
            on_exit_app=Gtk.main_quit,
        )
        dm.show_doh_dialog()

    win = LiveTvWindow(
        parent=None,
        cache_dir=cache_dir,
        data_dir=data_dir,
        player=player,
        show_toast=lambda _m: None,
        prefs=prefs,
        on_open_doh_settings=_open_doh,
    )
    player.window = win
    win.connect("destroy", lambda *_: Gtk.main_quit())
    win.show_all()
    Gtk.main()
    player.shutdown()
    return 0


def _run_standalone_dialog(mode: str) -> int:
    """On-demand GTK3 helper for --menu, --player, or --addons-web (exits immediately when closed)."""
    import threading

    import gi

    gi.require_version("Gtk", "3.0")
    from gi.repository import GLib, Gtk

    from .dialogs import DialogManager, export_diagnostics_async, run_self_test_async
    from .doh import DOH_CLOUDFLARE, configure_doh
    from .player import PlayerBridge
    from .theme import ThemePalette
    from .updater import UpdateManager

    config_dir, data_dir, cache_dir, runtime_dir = xdg_paths()
    prefs = Prefs(config_dir)
    configure_doh(
        str(prefs.get("doh_provider") or DOH_CLOUDFLARE),
        str(prefs.get("doh_custom_url") or ""),
    )
    ThemePalette().apply(str(prefs.get("ui_theme") or "Mocha"), terminal=None)

    backup = BackupManager(config_dir, data_dir, prefs)
    anchor = Gtk.Window(title="MovieBox Desktop")
    anchor.set_default_size(1, 1)

    def _notify(msg: str) -> None:
        if not msg:
            return
        dlg = Gtk.MessageDialog(
            transient_for=anchor if anchor.get_visible() else None,
            flags=Gtk.DialogFlags.MODAL,
            message_type=Gtk.MessageType.INFO,
            buttons=Gtk.ButtonsType.OK,
            text=msg,
        )
        dlg.run()
        dlg.destroy()

    player = PlayerBridge(
        window=anchor,
        files_dir=runtime_dir,
        data_dir=data_dir,
        prefs=prefs,
        send_to_terminal=lambda _s: None,
        show_toast=_notify,
        on_player_changed=lambda: None,
    )
    updater = UpdateManager(anchor, prefs, _notify)

    def _open_livetv_detached() -> None:
        subprocess.Popen(
            (winsupport.self_command() if winsupport.IS_WINDOWS else [find_self_executable()])
            + ["--livetv"],
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            start_new_session=True,
        )

    def _run_self_test() -> None:
        bin_path = find_moviebox_binary()
        if not bin_path:
            _notify("moviebox-tui binary not found.")
            return
        env = build_engine_env(prefs, config_dir, data_dir, cache_dir, runtime_dir)
        run_self_test_async(
            bin_path=bin_path,
            env=env,
            log_dir=data_dir / "logs",
            on_done=lambda out: dm.show_scrollable_text(
                "MovieBox Self-Test",
                out,
                extra_button=("Export Diagnostics", _export_diag),
            ),
        )

    def _export_diag() -> None:
        export_diagnostics_async(
            log_dir=data_dir / "logs",
            player_label=player.active_player_label(),
            on_done=lambda msg: dm.show_scrollable_text("Export Diagnostics", msg),
        )

    def _backup_now() -> None:
        count = backup.backup_sync()
        _notify(f"Backed up {count} files to {backup.backup_dir()}")

    def _restore_now() -> None:
        count = backup.restore_sync(force=True)
        if count > 0:
            _notify(f"Restored {count} files from backup. Restart MovieBox to apply.")
        else:
            _notify(f"No backup files found in {backup.backup_dir()}")

    dm = DialogManager(
        window=anchor,
        prefs=prefs,
        send=lambda _s: None,
        show_toast=_notify,
        on_pick_player=player.pick_player,
        on_adjust_text_size=lambda d: prefs.set("font_size", max(8, min(28, int(prefs.get("font_size", 12)) + d))),
        on_restart_session=lambda: _notify("Close and reopen MovieBox Desktop to apply changes."),
        on_open_livetv=_open_livetv_detached,
        on_check_updates=lambda: updater.check_for_updates(manual=True),
        on_run_self_test=_run_self_test,
        on_export_diagnostics=_export_diag,
        on_backup_now=_backup_now,
        on_restore_now=_restore_now,
        on_toggle_topbar=lambda: None,
        on_toggle_fullscreen=lambda: None,
        on_exit_app=Gtk.main_quit,
        config_dir=config_dir,
        standalone=True,
    )

    if mode == "player":
        player.pick_player()
        return 0
    if mode == "addons-web":
        dm.show_addons_web_dialog()
        return 0

    dm.show_menu()
    if dm._menu_dlg is not None:
        def quit_when_idle() -> bool:
            jobs = {"mb-updater", "mb-upd-dl", "mb-upd-install", "mb-selftest", "mb-diag"}
            if any(t.name in jobs for t in threading.enumerate()) or any(
                    w.get_visible() for w in Gtk.Window.list_toplevels() if w is not anchor):
                return True
            Gtk.main_quit()
            return False

        dm._menu_dlg.connect("destroy", lambda *_: GLib.timeout_add(500, quit_when_idle))
        Gtk.main()
    updater.cancel()
    player.shutdown()
    return 0


def _run_open_player(url: str) -> int:
    """Standalone external player handoff invoked by open-player-standalone.sh in Kitty mode."""
    import gi

    gi.require_version("Gtk", "3.0")
    from gi.repository import Gtk

    from .player import PlayerBridge

    config_dir, data_dir, _cache_dir, runtime_dir = xdg_paths()
    prefs = Prefs(config_dir)
    anchor = Gtk.Window(title="MovieBox Player")
    player = PlayerBridge(
        window=anchor,
        files_dir=runtime_dir,
        data_dir=data_dir,
        prefs=prefs,
        send_to_terminal=lambda _s: None,
        show_toast=lambda _m: None,
        on_player_changed=lambda: None,
    )
    state_file = os.environ.get("MOVIEBOX_PLAYBACK_STATE_FILE") or None
    subtitle = os.environ.get("MOVIEBOX_PLAYBACK_SUBTITLE") or None
    resume_raw = os.environ.get("MOVIEBOX_RESUME_SECONDS") or ""
    try:
        resume_sec = int(float(resume_raw)) if resume_raw else 0
    except ValueError:
        resume_sec = 0
    headers: list[tuple[str, str]] = []
    for line in (os.environ.get("MOVIEBOX_PLAYBACK_HEADERS") or "").splitlines():
        if ":" in line:
            k, v = line.split(":", 1)
            headers.append((k.strip(), v.strip()))

    player.open_video(
        url=url,
        headers=headers,
        subtitle=subtitle,
        resume_seconds=resume_sec,
        state_path=state_file,
    )
    # Stay alive until the player closes, so the resume position gets saved.
    import threading

    for t in threading.enumerate():
        if t.name in ("mb-player-exit", "mb-mpv-sync"):
            t.join()
    return 0


def main(argv: list[str] | None = None) -> int:
    args = list(sys.argv[1:] if argv is None else argv)
    if winsupport.IS_WINDOWS:
        winsupport.extend_path()
        # The engine calls its external opener as: <exe> --chooser ... <url>
        if "--chooser" in args:
            return _run_open_player(args[-1])

    if "--version" in args or "-v" in args:
        print(f"MovieBox Desktop {__version__}")
        return 0

    if "--help" in args or "-h" in args:
        print(
            f"MovieBox Desktop {__version__} (Kitty-first lightweight Linux desktop port)\n\n"
            "Usage: moviebox-desktop [OPTION]\n\n"
            "Options:\n"
            "  (default)        Launch in Kitty (native Kitty Graphics posters, 0 MB GTK/Python overhead)\n"
            "  --livetv         Open standalone Native Live TV window\n"
            "  --menu           Open Quick Menu & Settings dialog\n"
            "  --player         Open Default Video Player picker\n"
            "  --addons-web     Open Addons Web Server (add Stremio addons from phone/browser)\n"
            "  --gtk            Force legacy GTK3 + VTE + Cairo poster overlay window\n"
            "  --backup-quiet   Sync config/history backup and exit\n"
            "  -v, --version    Show version\n"
        )
        return 0

    if "--backup-quiet" in args:
        config_dir, data_dir, _cache_dir, _runtime_dir = xdg_paths()
        prefs = Prefs(config_dir)
        BackupManager(config_dir, data_dir, prefs).backup_sync()
        return 0

    if "--livetv" in args:
        return _run_standalone_livetv()

    if "--menu" in args:
        return _run_standalone_dialog("menu")

    if "--player" in args:
        return _run_standalone_dialog("player")

    if "--addons-web" in args:
        return _run_standalone_dialog("addons-web")

    if "--open-player" in args:
        idx = args.index("--open-player")
        url = args[idx + 1] if idx + 1 < len(args) else ""
        if not url:
            return 1
        return _run_open_player(url)

    force_gtk = "--gtk" in args

    config_dir, data_dir, cache_dir, runtime_dir = xdg_paths()
    prefs = Prefs(config_dir)
    if not (config_dir / "config.json").is_file():
        BackupManager(config_dir, data_dir, prefs).restore_sync(force=False)

    bin_path = find_moviebox_binary()

    # TV-style interface by default; --terminal keeps the old terminal screens.
    if bin_path and "--terminal" not in args and "--gtk" not in args:
        return _launch_tv(bin_path, prefs, config_dir, data_dir, cache_dir, runtime_dir)

    if winsupport.IS_WINDOWS:
        return _launch_windows(bin_path, prefs, config_dir, data_dir, cache_dir, runtime_dir)

    # Default ultra-lightweight path: launch directly in Kitty (or Ghostty / WezTerm)
    if not force_gtk and bin_path:
        term = _detect_graphics_terminal(prefs)
        if term == "kitty":
            return _launch_in_kitty(bin_path, prefs, config_dir, data_dir, cache_dir, runtime_dir)
        if term in ("ghostty", "wezterm"):
            return _launch_in_alt_terminal(
                term, bin_path, prefs, config_dir, data_dir, cache_dir, runtime_dir
            )

    # Fallback: legacy GTK3 + VTE + Cairo overlay window
    from .app import main as gtk_main

    return gtk_main()
