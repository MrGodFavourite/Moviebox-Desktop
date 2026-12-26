"""Main GTK3 + VTE 2.91 desktop window for MovieBox Desktop on Linux Mint XFCE."""

from __future__ import annotations

import os
import shutil
import sys
import threading
from pathlib import Path

import gi

gi.require_version("Gtk", "3.0")
gi.require_version("Gdk", "3.0")
gi.require_version("Vte", "2.91")
gi.require_version("Pango", "1.0")
from gi.repository import Gdk, GLib, Gtk, Pango, Vte

from . import __version__
from .backup import BackupManager
from .dialogs import DialogManager, export_diagnostics_async, run_self_test_async
from .doh import DOH_CLOUDFLARE, configure_doh
from typing import TYPE_CHECKING

from .geo import auto_detect_livetv_region
from .player import PlayerBridge

if TYPE_CHECKING:
    from .livetv import LiveTvWindow
from .posters import PosterManager
from .prefs import Prefs
from .theme import ThemePalette


def _find_moviebox_binary() -> str | None:
    """Locate the compiled Rust moviebox-tui binary."""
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


def _find_icon_path() -> Path | None:
    here = Path(__file__).resolve().parent
    for p in (
        Path("/usr/share/icons/hicolor/256x256/apps/moviebox-desktop.png"),
        Path.home() / ".local/share/icons/hicolor/256x256/apps/moviebox-desktop.png",
        here.parent / "assets/icon.png",
    ):
        if p.is_file():
            return p
    return None


class MovieBoxDesktopApp(Gtk.Window):
    """Lightweight GTK3/VTE desktop port of MovieBox-Tv MainActivity."""

    def __init__(self) -> None:
        super().__init__(title="MovieBox Desktop")
        self.set_default_size(1240, 740)
        self.get_style_context().add_class("mb-window")

        icon = _find_icon_path()
        if icon:
            try:
                self.set_icon_from_file(str(icon))
            except Exception:
                pass

        # XDG-compliant directories
        xdg_cfg = Path(os.environ.get("XDG_CONFIG_HOME") or (Path.home() / ".config"))
        xdg_data = Path(os.environ.get("XDG_DATA_HOME") or (Path.home() / ".local/share"))
        xdg_cache = Path(os.environ.get("XDG_CACHE_HOME") or (Path.home() / ".cache"))

        self.config_dir = xdg_cfg / "moviebox-desktop"
        self.data_dir = xdg_data / "moviebox-desktop"
        self.cache_dir = xdg_cache / "moviebox-desktop"
        self.runtime_dir = self.cache_dir / "runtime"
        for d in (self.config_dir, self.data_dir, self.cache_dir, self.runtime_dir):
            d.mkdir(parents=True, exist_ok=True)

        self.posters_file = self.runtime_dir / "posters.tsv"
        self.prefs = Prefs(self.config_dir)
        configure_doh(
            str(self.prefs.get("doh_provider") or DOH_CLOUDFLARE),
            str(self.prefs.get("doh_custom_url") or ""),
        )
        self.palette = ThemePalette()
        self.backup = BackupManager(self.config_dir, self.data_dir, self.prefs)
        if not (self.config_dir / "config.json").is_file():
            self.backup.restore_sync(force=False)

        self._font_size = int(self.prefs.get("font_size", 12))
        self._is_fullscreen = False
        self._topbar_visible = bool(self.prefs.get("topbar_visible", True))
        self._toast_timer_id: int | None = None
        self._resize_timer_id: int | None = None
        self._last_term_size: tuple[int, int] = (0, 0)
        self._livetv_win: LiveTvWindow | None = None
        self._child_pid: int | None = None

        self._build_ui()

        self.player = PlayerBridge(
            window=self,
            files_dir=self.runtime_dir,
            data_dir=self.data_dir,
            prefs=self.prefs,
            send_to_terminal=self.send_to_terminal,
            show_toast=self.show_toast,
            on_player_changed=self._on_player_changed,
        )
        self.player.write_open_script()
        self.player.start_observer()

        from .updater import UpdateManager

        self.updater = UpdateManager(self, self.prefs, self.show_toast)
        self.dialogs = DialogManager(
            window=self,
            prefs=self.prefs,
            send=self.send_to_terminal,
            show_toast=self.show_toast,
            on_pick_player=lambda: self.player.pick_player(),
            on_adjust_text_size=self.adjust_font_size,
            on_restart_session=self.restart_session,
            on_open_livetv=self.open_livetv,
            on_check_updates=lambda: self.updater.check_for_updates(manual=True),
            on_run_self_test=self.run_self_test,
            on_export_diagnostics=self.export_diagnostics,
            on_backup_now=self._backup_now,
            on_restore_now=self._restore_now,
            on_toggle_topbar=self.toggle_topbar,
            on_toggle_fullscreen=self.toggle_fullscreen,
            on_exit_app=self.close,
            config_dir=self.config_dir,
        )

        self._refresh_player_button()
        initial_theme = str(self.prefs.get("ui_theme", "Mocha"))
        self.palette.apply(initial_theme, self.terminal)

        self.connect("key-press-event", self._on_key_press)
        self.connect("delete-event", self._on_delete_event)

        if self.prefs.get("start_maximized", True):
            self.maximize()

        self.show_all()
        if not self._topbar_visible:
            self.topbar.hide()
        self.toast_box.hide()

        self.start_session()
        GLib.timeout_add(3000, self._auto_check_updates)
        if not self.prefs.get("livetv_user_manually_set", False):
            threading.Thread(
                target=auto_detect_livetv_region,
                args=(self.prefs,),
                daemon=True,
                name="mb-geo-detect",
            ).start()

    def _build_ui(self) -> None:
        root = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=0)
        self.add(root)

        # Compact, hideable top bar
        self.topbar = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=6)
        self.topbar.get_style_context().add_class("mb-topbar")
        root.pack_start(self.topbar, False, False, 0)

        btn_menu = Gtk.Button(label="☰ Menu (F10)")
        btn_menu.connect("clicked", lambda *_: self.dialogs.show_menu())
        self.topbar.pack_start(btn_menu, False, False, 0)

        btn_tv = Gtk.Button(label="📺  Live TV")
        btn_tv.get_style_context().add_class("mb-btn-accent")
        btn_tv.connect("clicked", lambda *_: self.open_livetv())
        self.topbar.pack_start(btn_tv, False, False, 0)

        self.btn_player = Gtk.Button(label="▶ Player: mpv")
        self.btn_player.connect("clicked", lambda *_: self.player.pick_player())
        self.topbar.pack_start(self.btn_player, False, False, 0)

        btn_dl = Gtk.Button(label="📁 Downloads")
        btn_dl.connect("clicked", lambda *_: self.dialogs.pick_download_folder())
        self.topbar.pack_start(btn_dl, False, False, 0)

        spacer = Gtk.Box()
        self.topbar.pack_start(spacer, True, True, 0)

        btn_smaller = Gtk.Button(label="A-")
        btn_smaller.get_style_context().add_class("mb-btn-icon")
        btn_smaller.set_tooltip_text("Smaller text (Ctrl+-)")
        btn_smaller.connect("clicked", lambda *_: self.adjust_font_size(-1))
        self.topbar.pack_start(btn_smaller, False, False, 0)

        btn_bigger = Gtk.Button(label="A+")
        btn_bigger.get_style_context().add_class("mb-btn-icon")
        btn_bigger.set_tooltip_text("Bigger text (Ctrl++)")
        btn_bigger.connect("clicked", lambda *_: self.adjust_font_size(1))
        self.topbar.pack_start(btn_bigger, False, False, 0)

        btn_fs = Gtk.Button(label="⛶")
        btn_fs.get_style_context().add_class("mb-btn-icon")
        btn_fs.set_tooltip_text("Toggle fullscreen (F11)")
        btn_fs.connect("clicked", lambda *_: self.toggle_fullscreen())
        self.topbar.pack_start(btn_fs, False, False, 0)

        # Overlay: VTE terminal + click-through native PosterOverlay + in-app toast
        self.overlay = Gtk.Overlay()
        root.pack_start(self.overlay, True, True, 0)

        self.terminal = Vte.Terminal()
        self.terminal.set_scrollback_lines(0)
        self.terminal.set_mouse_autohide(False)
        self.terminal.set_audible_bell(False)
        self.terminal.set_cursor_blink_mode(Vte.CursorBlinkMode.OFF)
        if hasattr(self.terminal, "set_rewrap_on_resize"):
            self.terminal.set_rewrap_on_resize(False)
        if hasattr(self.terminal, "set_enable_sixel"):
            self.terminal.set_enable_sixel(False)
        self._apply_font()
        self.terminal.connect("window-title-changed", self._on_terminal_title_changed)
        self.terminal.connect("child-exited", self._on_child_exited)
        self.terminal.connect("size-allocate", self._on_terminal_resized)
        self.overlay.add(self.terminal)

        self.posters = PosterManager(self.posters_file, self.terminal)
        self.overlay.add_overlay(self.posters.drawing_area)
        self.overlay.set_overlay_pass_through(self.posters.drawing_area, True)

        # In-app toast banner (no XFCE desktop notification popup spam)
        self.toast_box = Gtk.Box()
        self.toast_box.set_halign(Gtk.Align.CENTER)
        self.toast_box.set_valign(Gtk.Align.END)
        self.toast_box.set_margin_bottom(24)
        self.toast_lbl = Gtk.Label()
        self.toast_lbl.get_style_context().add_class("mb-toast")
        self.toast_box.pack_start(self.toast_lbl, False, False, 0)
        self.overlay.add_overlay(self.toast_box)
        self.overlay.set_overlay_pass_through(self.toast_box, True)

    def _apply_font(self) -> None:
        font = Pango.FontDescription(f"Monospace {self._font_size}")
        self.terminal.set_font(font)

    def adjust_font_size(self, delta: int) -> None:
        self._font_size = max(8, min(28, self._font_size + delta))
        self.prefs.set("font_size", self._font_size)
        self._apply_font()
        GLib.idle_add(self.posters.update)

    def toggle_topbar(self) -> None:
        self._topbar_visible = not self._topbar_visible
        self.prefs.set("topbar_visible", self._topbar_visible)
        if self._topbar_visible:
            self.topbar.show()
        else:
            self.topbar.hide()
        self.terminal.grab_focus()

    def toggle_fullscreen(self) -> None:
        self._is_fullscreen = not self._is_fullscreen
        if self._is_fullscreen:
            self.fullscreen()
            self.topbar.hide()
        else:
            self.unfullscreen()
            if self._topbar_visible:
                self.topbar.show()
        self.terminal.grab_focus()

    def show_toast(self, message: str, duration_ms: int = 3200) -> bool:
        if not message:
            return False
        self.toast_lbl.set_text(message)
        self.toast_box.show_all()
        if self._toast_timer_id is not None:
            GLib.source_remove(self._toast_timer_id)
        self._toast_timer_id = GLib.timeout_add(duration_ms, self._hide_toast)
        return False

    def _hide_toast(self) -> bool:
        self._toast_timer_id = None
        self.toast_box.hide()
        return False

    def send_to_terminal(self, text: str) -> bool:
        if text:
            self.terminal.feed_child(text.encode("utf-8"))
        return False

    def _refresh_player_button(self) -> None:
        self.btn_player.set_label(f"▶ Player: {self.player.active_player_label()}")

    def _on_player_changed(self) -> None:
        self._refresh_player_button()
        self.restart_session()

    def _build_engine_env(self) -> dict[str, str]:
        env = dict(os.environ)
        env["TERM"] = "xterm-256color"
        env["COLORTERM"] = "truecolor"
        env["MOVIEBOX_GUI_HOST"] = "1"
        env["MOVIEBOX_NATIVE_POSTERS"] = "1"
        env["MOVIEBOX_IMAGE_PROTOCOL"] = "halfblocks"
        env["MOVIEBOX_FILES"] = str(self.runtime_dir)
        env["MOVIEBOX_CONFIG_DIR"] = str(self.config_dir)
        env["MOVIEBOX_DATA_DIR"] = str(self.data_dir)
        env["MOVIEBOX_CACHE_DIR"] = str(self.cache_dir)

        dl_default = Path.home() / "Downloads"
        env["MOVIEBOX_DOWNLOAD_DIR"] = str(dl_default)
        chosen_dl = self.prefs.get("download_dir")
        if chosen_dl:
            env["MOVIEBOX_DOWNLOAD_DIR_FORCE"] = str(chosen_dl)
        else:
            env.pop("MOVIEBOX_DOWNLOAD_DIR_FORCE", None)

        pid = self.player.active_player_id()
        if pid == "mpv":
            env["MOVIEBOX_PLAYER"] = "mpv"
            env.pop("MOVIEBOX_ANDROID_PLAYER_PATH", None)
        elif pid == "vlc":
            env["MOVIEBOX_PLAYER"] = "vlc"
            env.pop("MOVIEBOX_ANDROID_PLAYER_PATH", None)
        else:
            # Celluloid, SMPlayer, Haruna, Parole, Totem, Custom, or Ask Every Time
            env["MOVIEBOX_PLAYER"] = "android"
            env["MOVIEBOX_ANDROID_PLAYER_PATH"] = str(self.player.open_script)
        return env

    def start_session(self) -> None:
        bin_path = _find_moviebox_binary()
        if not bin_path:
            self.terminal.feed(
                (
                    "\r\n  MovieBox engine binary (moviebox-tui) not found.\r\n"
                    "  Build it with ./build-linux.sh or install the .deb release package.\r\n\r\n"
                ).encode("utf-8")
            )
            self.show_toast("moviebox-tui binary not found. See terminal message.", 6000)
            return

        env_map = self._build_engine_env()
        envv = [f"{k}={v}" for k, v in env_map.items()]
        self.terminal.spawn_async(
            Vte.PtyFlags.DEFAULT,
            str(Path.home()),
            [bin_path],
            envv,
            GLib.SpawnFlags.DEFAULT,
            None,
            None,
            -1,
            None,
            self._on_spawn_done,
        )
        self.terminal.grab_focus()

    def _on_spawn_done(self, _term, pid: int, err) -> None:
        if err:
            self.show_toast(f"Failed to start MovieBox engine: {err}", 5000)
            return
        self._child_pid = pid
        self.terminal.grab_focus()

    def restart_session(self) -> None:
        self.posters.clear_all()
        self.posters_file.unlink(missing_ok=True)
        if self._child_pid:
            try:
                os.kill(self._child_pid, 15)
            except Exception:
                pass
            self._child_pid = None
        self.terminal.reset(True, True)
        GLib.timeout_add(150, lambda: (self.start_session(), False)[1])

    def _on_terminal_title_changed(self, term: Vte.Terminal) -> None:
        title = term.get_window_title() or ""
        if title == "mb:livetv":
            self.open_livetv()
        elif title.startswith("mb:posters:"):
            self.posters.update()
        elif title.startswith("mb:toast:"):
            msg = title[len("mb:toast:") :].strip()
            if msg:
                self.show_toast(msg)
        elif title.startswith("mb:theme:"):
            theme_name = title[len("mb:theme:") :].strip()
            if theme_name:
                self.prefs.set("ui_theme", theme_name)
                self.palette.apply(theme_name, self.terminal)

    def _on_terminal_resized(self, _widget, alloc) -> None:
        size = (alloc.width, alloc.height)
        if size == self._last_term_size:
            return
        self._last_term_size = size
        if self._resize_timer_id is not None:
            GLib.source_remove(self._resize_timer_id)
        self._resize_timer_id = GLib.timeout_add(120, self._flush_terminal_resize)

    def _flush_terminal_resize(self) -> bool:
        self._resize_timer_id = None
        self.posters.update()
        return False

    def _on_child_exited(self, _term, status: int) -> None:
        self._child_pid = None
        self.posters.clear_all()
        if status == 0:
            self.close()
        else:
            self.show_toast(f"MovieBox engine exited (code {status}). Press Menu -> Restart Engine.", 6000)

    def _on_key_press(self, _widget, event: Gdk.EventKey) -> bool:
        ctrl = bool(event.state & Gdk.ModifierType.CONTROL_MASK)
        shift = bool(event.state & Gdk.ModifierType.SHIFT_MASK)
        key = event.keyval

        if key in (Gdk.KEY_F10, Gdk.KEY_Menu) or (ctrl and key in (Gdk.KEY_m, Gdk.KEY_M)):
            self.dialogs.show_menu()
            return True
        if key == Gdk.KEY_F11:
            self.toggle_fullscreen()
            return True
        if ctrl and key in (Gdk.KEY_t, Gdk.KEY_T):
            self.open_livetv()
            return True
        if ctrl and key in (Gdk.KEY_p, Gdk.KEY_P):
            self.player.pick_player()
            return True
        if ctrl and shift and key in (Gdk.KEY_H, Gdk.KEY_h):
            self.toggle_topbar()
            return True
        if ctrl and key in (Gdk.KEY_plus, Gdk.KEY_equal, Gdk.KEY_KP_Add):
            self.adjust_font_size(1)
            return True
        if ctrl and key in (Gdk.KEY_minus, Gdk.KEY_KP_Subtract):
            self.adjust_font_size(-1)
            return True
        if ctrl and key == Gdk.KEY_0:
            self._font_size = 12
            self.prefs.set("font_size", 12)
            self._apply_font()
            self.posters.update()
            return True
        return False

    def open_livetv(self) -> None:
        if self._livetv_win is not None:
            self._livetv_win.present()
            return
        from .livetv import LiveTvWindow

        win = LiveTvWindow(
            parent=self,
            cache_dir=self.cache_dir,
            data_dir=self.data_dir,
            player=self.player,
            show_toast=self.show_toast,
            prefs=self.prefs,
            on_open_doh_settings=self.dialogs.show_doh_dialog,
        )
        win.connect("destroy", lambda *_: setattr(self, "_livetv_win", None))
        self._livetv_win = win
        win.show_all()

    def run_self_test(self) -> None:
        bin_path = _find_moviebox_binary()
        if not bin_path:
            self.show_toast("moviebox-tui binary not found.")
            return
        self.show_toast("Running MovieBox self-test...")
        run_self_test_async(
            bin_path=bin_path,
            env=self._build_engine_env(),
            log_dir=self.data_dir / "logs",
            on_done=lambda out: self.dialogs.show_scrollable_text(
                "MovieBox Self-Test",
                out,
                extra_button=("Export Diagnostics", self.export_diagnostics),
            ),
        )

    def export_diagnostics(self) -> None:
        export_diagnostics_async(
            log_dir=self.data_dir / "logs",
            player_label=self.player.active_player_label(),
            on_done=lambda msg: self.dialogs.show_scrollable_text("Export Diagnostics", msg),
        )

    def _backup_now(self) -> None:
        count = self.backup.backup_sync()
        self.show_toast(f"Backed up {count} files to {self.backup.backup_dir()}")

    def _restore_now(self) -> None:
        count = self.backup.restore_sync(force=True)
        if count > 0:
            self.show_toast(f"Restored {count} files from backup. Restarting engine...")
            self.restart_session()
        else:
            self.show_toast(f"No backup files found in {self.backup.backup_dir()}")

    def _auto_check_updates(self) -> bool:
        self.updater.check_for_updates(manual=False)
        return False

    def _on_delete_event(self, *_args) -> bool:
        if self._resize_timer_id is not None:
            GLib.source_remove(self._resize_timer_id)
            self._resize_timer_id = None
        self.dialogs.dismiss_all()
        self.updater.cancel()
        self.player.shutdown()
        self.posters.shutdown()
        self.posters_file.unlink(missing_ok=True)
        self.backup.backup_sync()
        if self._child_pid:
            try:
                os.kill(self._child_pid, 15)
            except Exception:
                pass
        Gtk.main_quit()
        return False


def main() -> int:
    if "--version" in sys.argv:
        print(f"MovieBox Desktop {__version__}")
        return 0
    MovieBoxDesktopApp()
    Gtk.main()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
