"""Quick menu, type dialog, DoH DNS settings/benchmark, USB/download folder picker, self-test, and diagnostics."""

from __future__ import annotations

import datetime
import getpass
import os
import platform
import shutil
import subprocess
import threading
from dataclasses import dataclass
from pathlib import Path
from typing import Callable

import gi

gi.require_version("Gtk", "3.0")
from gi.repository import GLib, Gtk

from .doh import (
    DOH_CLOUDFLARE,
    DOH_CUSTOM,
    DOH_PROVIDERS,
    benchmark_providers,
    configure_doh,
    get_doh_config,
    get_doh_provider,
)
from . import winsupport
from .prefs import Prefs


@dataclass(frozen=True)
class DownloadChoice:
    label: str
    path: Path | None
    is_removable: bool = False
    free_bytes: int = -1


def _free_space_bytes(path: Path) -> int:
    cur = path
    while not cur.exists() and cur != cur.parent:
        cur = cur.parent
    try:
        return shutil.disk_usage(cur).free
    except Exception:
        return -1


def _fmt_bytes(n: int) -> str:
    if n < 0:
        return "size unknown"
    val = float(n)
    for unit in ("B", "KB", "MB", "GB", "TB"):
        if val < 1024 or unit == "TB":
            return f"{val:.1f} {unit} free"
        val /= 1024.0
    return f"{val:.1f} TB free"


def _probe_writable(directory: Path) -> bool:
    try:
        directory.mkdir(parents=True, exist_ok=True)
        probe = directory / f".mb_write_probe_{os.getpid()}"
        probe.write_text("ok", encoding="utf-8")
        ok = probe.is_file() and probe.stat().st_size > 0
        probe.unlink(missing_ok=True)
        return ok
    except Exception:
        return False


def _detect_removable_drives() -> list[tuple[str, Path]]:
    if winsupport.IS_WINDOWS:
        return winsupport.removable_drives()
    user = getpass.getuser()
    roots: list[tuple[str, Path]] = []
    seen: set[str] = set()
    for base in (Path("/media") / user, Path("/run/media") / user, Path("/mnt")):
        if not base.is_dir():
            continue
        try:
            for child in sorted(base.iterdir()):
                if child.is_dir() and os.path.ismount(child):
                    key = str(child.resolve())
                    if key not in seen:
                        seen.add(key)
                        roots.append((child.name, child))
        except Exception:
            pass
    return roots


class DialogManager:
    """Ports DialogManager.kt + AppDohDns settings completely to lightweight GTK3 dialogs."""

    def __init__(
        self,
        window: Gtk.Window,
        prefs: Prefs,
        send: Callable[[str], None],
        show_toast: Callable[[str], None],
        on_pick_player: Callable[[], None],
        on_adjust_text_size: Callable[[int], None],
        on_restart_session: Callable[[], None],
        on_open_livetv: Callable[[], None],
        on_check_updates: Callable[[], None],
        on_run_self_test: Callable[[], None],
        on_export_diagnostics: Callable[[], None],
        on_backup_now: Callable[[], None],
        on_restore_now: Callable[[], None],
        on_toggle_topbar: Callable[[], None],
        on_toggle_fullscreen: Callable[[], None],
        on_exit_app: Callable[[], None],
        config_dir: Path | None = None,
        standalone: bool = False,
    ) -> None:
        self.window = window
        self.prefs = prefs
        self.send = send
        self.show_toast = show_toast
        self.on_pick_player = on_pick_player
        self.on_adjust_text_size = on_adjust_text_size
        self.on_restart_session = on_restart_session
        self.on_open_livetv = on_open_livetv
        self.on_check_updates = on_check_updates
        self.on_run_self_test = on_run_self_test
        self.on_export_diagnostics = on_export_diagnostics
        self.on_backup_now = on_backup_now
        self.on_restore_now = on_restore_now
        self.on_toggle_topbar = on_toggle_topbar
        self.on_toggle_fullscreen = on_toggle_fullscreen
        self.on_exit_app = on_exit_app
        self.config_dir = config_dir or prefs.config_dir
        self.standalone = standalone
        self._menu_dlg: Gtk.Dialog | None = None

    def show_addons_web_dialog(self) -> None:
        """Start on-demand local web server to paste Stremio/AIOStreams manifest URLs (ports AddonWebServer.kt)."""
        from .addons_web import AddonWebServer

        status_lbl = Gtk.Label(label="Waiting for addon URL from browser or phone...")
        status_lbl.set_xalign(0.0)
        status_lbl.set_line_wrap(True)

        def on_status(msg: str) -> None:
            GLib.idle_add(status_lbl.set_text, msg)

        on_add = None if self.standalone else (lambda url: GLib.idle_add(self.send, f"/config add {url}\r"))
        srv = AddonWebServer(self.config_dir, on_add_url=on_add, on_status=on_status)
        url = srv.start()
        if not url:
            self.show_toast("Could not start local Addons Web Server.")
            return

        dlg = Gtk.Dialog(
            title="Addons from Phone / Browser (Web UI)",
            transient_for=self.window if not self.standalone else None,
            flags=Gtk.DialogFlags.MODAL | Gtk.DialogFlags.DESTROY_WITH_PARENT,
        )
        dlg.get_style_context().add_class("mb-dialog")
        dlg.set_default_size(480, 230)

        box = dlg.get_content_area()
        box.set_spacing(10)
        box.set_border_width(14)

        intro = Gtk.Label(
            label="Open this URL on your phone (same Wi-Fi) or desktop browser to paste Stremio/AIOStreams addon links:"
        )
        intro.set_xalign(0.0)
        intro.set_line_wrap(True)
        box.pack_start(intro, False, False, 0)

        url_entry = Gtk.Entry()
        url_entry.set_text(url)
        url_entry.set_editable(False)
        box.pack_start(url_entry, False, False, 0)

        box.pack_start(status_lbl, False, False, 0)

        btn_open = dlg.add_button("Open in Browser", Gtk.ResponseType.APPLY)
        dlg.add_button("Stop Server & Close", Gtk.ResponseType.CLOSE)
        dlg.show_all()

        try:
            while True:
                resp = dlg.run()
                if resp == Gtk.ResponseType.APPLY:
                    if winsupport.IS_WINDOWS:
                        winsupport.open_path(url)
                        continue
                    subprocess.Popen(
                        ["xdg-open", url],
                        stdin=subprocess.DEVNULL,
                        stdout=subprocess.DEVNULL,
                        stderr=subprocess.DEVNULL,
                        start_new_session=True,
                    )
                    continue
                break
        finally:
            srv.stop()
            dlg.destroy()

    def show_terminal_backend_dialog(self) -> None:
        """Choose between Kitty (ultra-lightweight native graphics) and legacy GTK3/VTE."""
        dlg = Gtk.Dialog(
            title="Terminal / Renderer Backend",
            transient_for=self.window if not self.standalone else None,
            flags=Gtk.DialogFlags.MODAL | Gtk.DialogFlags.DESTROY_WITH_PARENT,
        )
        dlg.get_style_context().add_class("mb-dialog")
        dlg.set_default_size(480, 290)

        box = dlg.get_content_area()
        box.set_spacing(8)
        box.set_border_width(14)

        hint = Gtk.Label(
            label="Kitty mode renders native posters directly in the terminal with 0 MB Python/GTK/Cairo overhead."
        )
        hint.set_xalign(0.0)
        hint.set_line_wrap(True)
        hint.get_style_context().add_class("mb-muted")
        box.pack_start(hint, False, False, 0)

        cur = str(self.prefs.get("terminal_backend") or "auto").lower()
        choices = [
            ("auto", "Auto (recommended — Kitty / Ghostty / WezTerm, else GTK3)"),
            ("kitty", "Kitty (native Kitty Graphics Protocol posters, lightest)"),
            ("ghostty", "Ghostty (native Kitty Graphics Protocol posters)"),
            ("wezterm", "WezTerm (native Kitty Graphics Protocol posters)"),
            ("gtk", "Legacy GTK3 + VTE + Cairo poster overlay"),
        ]
        radios: dict[str, Gtk.RadioButton] = {}
        first_rb: Gtk.RadioButton | None = None
        for key, label in choices:
            rb = Gtk.RadioButton.new_with_label_from_widget(first_rb, label)
            if first_rb is None:
                first_rb = rb
            rb.set_active(key == cur)
            radios[key] = rb
            box.pack_start(rb, False, False, 0)

        dlg.add_button("Cancel", Gtk.ResponseType.CANCEL)
        dlg.add_button("Save", Gtk.ResponseType.OK)
        dlg.show_all()

        resp = dlg.run()
        chosen = cur
        if resp == Gtk.ResponseType.OK:
            for key, rb in radios.items():
                if rb.get_active():
                    chosen = key
                    break
        dlg.destroy()

        if resp == Gtk.ResponseType.OK and chosen != cur:
            self.prefs.set("terminal_backend", chosen)
            self.show_toast(f"Backend set to '{chosen}'. Reopen MovieBox Desktop to apply.")

    def show_doh_dialog(self) -> None:
        """Configure DNS-over-HTTPS provider and benchmark latency (ports AppDohDns.kt)."""
        dlg = Gtk.Dialog(
            title="DNS-over-HTTPS (DoH) Settings",
            transient_for=self.window,
            flags=Gtk.DialogFlags.MODAL | Gtk.DialogFlags.DESTROY_WITH_PARENT,
        )
        dlg.get_style_context().add_class("mb-dialog")
        dlg.set_default_size(500, 440)

        box = dlg.get_content_area()
        box.set_spacing(10)
        box.set_border_width(14)

        cur_id = str(self.prefs.get("doh_provider") or DOH_CLOUDFLARE)
        cur_custom = str(self.prefs.get("doh_custom_url") or "")

        hint = Gtk.Label(
            label="Encrypted DNS helps bypass ISP blocks for Live TV playlists, logos, and streams."
        )
        hint.set_xalign(0.0)
        hint.set_line_wrap(True)
        hint.get_style_context().add_class("mb-muted")
        box.pack_start(hint, False, False, 0)

        radios: dict[str, Gtk.RadioButton] = {}
        latency_labels: dict[str, Gtk.Label] = {}
        first_radio: Gtk.RadioButton | None = None

        list_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
        for opt in DOH_PROVIDERS:
            row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
            rb = Gtk.RadioButton.new_from_widget(first_radio)
            if first_radio is None:
                first_radio = rb
            rb.set_active(opt.id == cur_id)
            radios[opt.id] = rb

            text_col = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=1)
            name_lbl = Gtk.Label()
            name_lbl.set_markup(f"<b>{GLib.markup_escape_text(opt.display_name)}</b>")
            name_lbl.set_xalign(0.0)
            sub_lbl = Gtk.Label(label=opt.subtitle)
            sub_lbl.set_xalign(0.0)
            sub_lbl.get_style_context().add_class("mb-muted")
            text_col.pack_start(name_lbl, False, False, 0)
            text_col.pack_start(sub_lbl, False, False, 0)

            rb.add(text_col)
            row.pack_start(rb, True, True, 0)

            lat_lbl = Gtk.Label(label="")
            lat_lbl.get_style_context().add_class("mb-cat-count")
            lat_lbl.set_valign(Gtk.Align.CENTER)
            latency_labels[opt.id] = lat_lbl
            row.pack_end(lat_lbl, False, False, 4)

            list_box.pack_start(row, False, False, 0)

        sc = Gtk.ScrolledWindow()
        sc.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.AUTOMATIC)
        sc.set_min_content_height(230)
        sc.add(list_box)
        box.pack_start(sc, True, True, 0)

        custom_entry = Gtk.Entry()
        custom_entry.set_placeholder_text("Custom DoH URL, e.g. https://dns.nextdns.io/...")
        custom_entry.set_text(cur_custom)
        custom_entry.get_style_context().add_class("mb-entry")
        box.pack_start(custom_entry, False, False, 0)

        bench_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        bench_btn = Gtk.Button(label="⚡ Benchmark DNS")
        bench_btn.get_style_context().add_class("mb-btn")
        bench_status = Gtk.Label(label="")
        bench_status.set_xalign(0.0)
        bench_status.get_style_context().add_class("mb-muted")
        bench_row.pack_start(bench_btn, False, False, 0)
        bench_row.pack_start(bench_status, True, True, 0)
        box.pack_start(bench_row, False, False, 0)

        def run_benchmark(_btn) -> None:
            bench_btn.set_sensitive(False)
            bench_status.set_text("Testing System DNS & DoH providers…")
            for lbl in latency_labels.values():
                lbl.set_text("…")
            custom_val = custom_entry.get_text().strip()

            def worker() -> None:
                res = benchmark_providers(custom_val)
                GLib.idle_add(apply_results, res)

            def apply_results(res: dict[str, int | None]) -> bool:
                if not dlg.get_visible():
                    return False
                best_id: str | None = None
                best_ms = 10**9
                for pid, ms in res.items():
                    lbl = latency_labels.get(pid)
                    if lbl is None:
                        continue
                    if ms is None:
                        lbl.set_text("—")
                    else:
                        lbl.set_text(f"{ms} ms")
                        if ms < best_ms:
                            best_ms = ms
                            best_id = pid
                if best_id is not None:
                    bench_status.set_text(f"Fastest: {get_doh_provider(best_id).display_name} ({best_ms} ms)")
                else:
                    bench_status.set_text("Benchmark finished.")
                bench_btn.set_sensitive(True)
                return False

            threading.Thread(target=worker, daemon=True, name="mb-doh-bench-ui").start()

        bench_btn.connect("clicked", run_benchmark)

        dlg.add_button("Cancel", Gtk.ResponseType.CANCEL)
        dlg.add_button("Save", Gtk.ResponseType.OK)
        dlg.show_all()

        resp = dlg.run()
        selected_id = cur_id
        for pid, rb in radios.items():
            if rb.get_active():
                selected_id = pid
                break
        custom_url = custom_entry.get_text().strip()
        dlg.destroy()

        if resp != Gtk.ResponseType.OK:
            return

        if selected_id == DOH_CUSTOM and not custom_url.lower().startswith("https://"):
            self.show_toast("Custom DoH URL must start with https://")
            return

        self.prefs.set("doh_provider", selected_id)
        self.prefs.set("doh_custom_url", custom_url)
        configure_doh(selected_id, custom_url)
        self.show_toast(f"DNS updated: {get_doh_provider(selected_id).display_name}")

    def show_type_dialog(self) -> None:
        dlg = Gtk.Dialog(
            title="Type text or /command",
            transient_for=self.window,
            flags=Gtk.DialogFlags.MODAL | Gtk.DialogFlags.DESTROY_WITH_PARENT,
        )
        dlg.get_style_context().add_class("mb-dialog")
        dlg.set_default_size(420, 120)

        box = dlg.get_content_area()
        box.set_border_width(14)
        entry = Gtk.Entry()
        entry.set_placeholder_text("Search query or /command (e.g. /browse, /settings)")
        entry.get_style_context().add_class("mb-entry")
        entry.set_activates_default(True)
        box.pack_start(entry, False, False, 0)

        dlg.add_button("Cancel", Gtk.ResponseType.CANCEL)
        send_btn = dlg.add_button("Send", Gtk.ResponseType.OK)
        send_btn.set_can_default(True)
        dlg.set_default_response(Gtk.ResponseType.OK)
        dlg.show_all()
        entry.grab_focus()

        resp = dlg.run()
        text = entry.get_text()
        dlg.destroy()
        if resp == Gtk.ResponseType.OK and text:
            self.send(text + "\r")

    def _save_download_dir(self, path: str | None) -> None:
        if path is None:
            self.prefs.remove("download_dir")
        else:
            self.prefs.set("download_dir", path)
        self.on_restart_session()
        self.show_toast(f"Downloads: {path or 'default (~/Downloads)'}")

    def pick_download_folder(self) -> None:
        choices: list[DownloadChoice] = [DownloadChoice("Default (reset to ~/Downloads)", None)]

        dl = Path.home() / "Downloads"
        choices.append(DownloadChoice(f"Downloads ({_fmt_bytes(_free_space_bytes(dl))})", dl, False, _free_space_bytes(dl)))

        vid = Path.home() / "Videos"
        choices.append(DownloadChoice(f"Videos ({_fmt_bytes(_free_space_bytes(vid))})", vid, False, _free_space_bytes(vid)))

        for name, root in _detect_removable_drives():
            free = _free_space_bytes(root)
            choices.append(
                DownloadChoice(
                    f"USB / Drive: {name} ({_fmt_bytes(free)})",
                    root / "MovieBox",
                    is_removable=True,
                    free_bytes=free,
                )
            )

        dlg = Gtk.Dialog(
            title="Download Folder",
            transient_for=self.window,
            flags=Gtk.DialogFlags.MODAL | Gtk.DialogFlags.DESTROY_WITH_PARENT,
        )
        dlg.get_style_context().add_class("mb-dialog")
        dlg.set_default_size(450, 320)

        box = dlg.get_content_area()
        box.set_spacing(8)
        box.set_border_width(14)

        cur = self.prefs.get("download_dir") or str(dl)
        lbl = Gtk.Label(label=f"Current download folder:\n{cur}")
        lbl.set_xalign(0.0)
        lbl.get_style_context().add_class("mb-muted")
        box.pack_start(lbl, False, False, 0)

        lb = Gtk.ListBox()
        for ch in choices:
            row = Gtk.ListBoxRow()
            rl = Gtk.Label(label=ch.label)
            rl.set_xalign(0.0)
            rl.set_margin_top(7)
            rl.set_margin_bottom(7)
            rl.set_margin_start(8)
            rl.set_margin_end(8)
            row.add(rl)
            lb.add(row)

        sc = Gtk.ScrolledWindow()
        sc.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.AUTOMATIC)
        sc.set_min_content_height(170)
        sc.add(lb)
        box.pack_start(sc, True, True, 0)

        dlg.add_button("Browse any folder...", Gtk.ResponseType.APPLY)
        dlg.add_button("Cancel", Gtk.ResponseType.CANCEL)
        dlg.add_button("Use Selected", Gtk.ResponseType.OK)
        dlg.show_all()

        resp = dlg.run()
        sel = lb.get_selected_row()
        dlg.destroy()

        if resp == Gtk.ResponseType.APPLY:
            fc = Gtk.FileChooserDialog(
                title="Select Download Folder",
                transient_for=self.window,
                action=Gtk.FileChooserAction.SELECT_FOLDER,
            )
            fc.add_buttons(Gtk.STOCK_CANCEL, Gtk.ResponseType.CANCEL, "Select", Gtk.ResponseType.OK)
            if fc.run() == Gtk.ResponseType.OK and fc.get_filename():
                chosen = Path(fc.get_filename())
                fc.destroy()
                if _probe_writable(chosen):
                    self._save_download_dir(str(chosen))
                else:
                    self.show_toast(f"Folder is not writable: {chosen}")
            else:
                fc.destroy()
            return

        if resp != Gtk.ResponseType.OK or sel is None:
            return

        choice = choices[sel.get_index()]
        if choice.path is None:
            self._save_download_dir(None)
            return

        if not _probe_writable(choice.path):
            self.show_toast(f"Could not write to {choice.path}. Check permissions.")
            return

        if choice.is_removable:
            warn = Gtk.MessageDialog(
                transient_for=self.window,
                flags=Gtk.DialogFlags.MODAL | Gtk.DialogFlags.DESTROY_WITH_PARENT,
                message_type=Gtk.MessageType.INFO,
                buttons=Gtk.ButtonsType.OK_CANCEL,
                text="USB download folder ready",
            )
            warn.format_secondary_text(
                f"Saving to {choice.path} ({_fmt_bytes(choice.free_bytes)}).\n\n"
                "Note: FAT32 USB drives cannot store single files larger than 4 GB. "
                "If the drive is unplugged, downloads will pause instead of switching to internal storage."
            )
            ok = warn.run() == Gtk.ResponseType.OK
            warn.destroy()
            if ok:
                self._save_download_dir(str(choice.path))
        else:
            self._save_download_dir(str(choice.path))

    def show_menu(self) -> None:
        if self._menu_dlg is not None:
            self._menu_dlg.present()
            return

        dlg = Gtk.Dialog(
            title="MovieBox Quick Menu",
            transient_for=self.window,
            flags=Gtk.DialogFlags.MODAL | Gtk.DialogFlags.DESTROY_WITH_PARENT,
        )
        dlg.get_style_context().add_class("mb-dialog")
        dlg.set_default_size(360, 560)
        self._menu_dlg = dlg

        content = dlg.get_content_area()
        content.set_border_width(12)

        sc = Gtk.ScrolledWindow()
        sc.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.AUTOMATIC)
        vbox = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
        sc.add(vbox)
        content.pack_start(sc, True, True, 0)

        def close_menu() -> None:
            if self._menu_dlg is not None:
                d = self._menu_dlg
                self._menu_dlg = None
                d.destroy()

        def add_section(title: str) -> None:
            lbl = Gtk.Label(label=title)
            lbl.set_xalign(0.0)
            lbl.get_style_context().add_class("mb-section-title")
            vbox.pack_start(lbl, False, False, 0)

        def add_action(label: str, fn: Callable[[], None]) -> None:
            btn = Gtk.Button(label=label)
            btn.get_style_context().add_class("mb-menu-item")
            child = btn.get_child()
            if isinstance(child, Gtk.Label):
                child.set_xalign(0.0)
            btn.connect("clicked", lambda *_: (close_menu(), fn()))
            vbox.pack_start(btn, False, False, 0)

        if not self.standalone:
            add_section("THIS TITLE")
            add_action("Favorite / Unfavorite  (f)", lambda: self.send("f"))
            add_action("Download  (d)", lambda: self.send("d"))

        add_section("GO TO")
        if not self.standalone:
            add_action("Search  (/)", lambda: self.send("/"))
            add_action("Browse  (/browse)", lambda: self.send("/browse\r"))
            add_action("Watch History  (/history)", lambda: self.send("/history\r"))
            add_action("Favorites  (/favorites)", lambda: self.send("/favorites\r"))
        if not self.standalone:
            add_action("Addons / TV Sources  (/config)", lambda: self.send("/config\r"))
        add_action("Addons from Phone / Browser (Web UI)", self.show_addons_web_dialog)
        add_action("Live TV — Native GUI  (Ctrl+T)", self.on_open_livetv)
        if not self.standalone:
            add_action("Live TV — TUI / M3U  (/list)", lambda: self.send("/list\r"))
            add_action("Live TV Sources  (/list sources)", lambda: self.send("/list sources\r"))
            add_action("Refresh Channels  (/list refresh)", lambda: self.send("/list refresh\r"))

        add_section("APP & SYSTEM")
        if not self.standalone:
            add_action("Settings  (/settings)", lambda: self.send("/settings\r"))
            add_action("Help  (/help)", lambda: self.send("/help\r"))
            add_action("Type Text / Command", self.show_type_dialog)
        add_action("Default Video Player  (Ctrl+P)", self.on_pick_player)
        add_action("Terminal Backend (Kitty / Auto / GTK)", self.show_terminal_backend_dialog)
        add_action("DNS-over-HTTPS (DoH) Settings", self.show_doh_dialog)
        add_action("Download Folder / USB Drive", self.pick_download_folder)
        add_action("Text Bigger  (Ctrl++)", lambda: self.on_adjust_text_size(1))
        add_action("Text Smaller  (Ctrl+-)", lambda: self.on_adjust_text_size(-1))
        add_action("Toggle Top Bar  (Ctrl+Shift+H)", self.on_toggle_topbar)
        add_action("Toggle Fullscreen  (F11)", self.on_toggle_fullscreen)
        add_action("MovieBox Self-Test", self.on_run_self_test)
        add_action("Export Diagnostics", self.on_export_diagnostics)
        add_action("Backup Settings & History Now", self.on_backup_now)
        add_action("Restore from Backup", self.on_restore_now)
        add_action("Check for Updates", self.on_check_updates)
        add_action("Restart Engine", self.on_restart_session)
        add_action("Exit App", self.on_exit_app)

        dlg.connect("destroy", lambda *_: setattr(self, "_menu_dlg", None))
        dlg.show_all()

    def show_scrollable_text(
        self,
        title: str,
        body: str,
        extra_button: tuple[str, Callable[[], None]] | None = None,
    ) -> None:
        dlg = Gtk.Dialog(
            title=title,
            transient_for=self.window,
            flags=Gtk.DialogFlags.MODAL | Gtk.DialogFlags.DESTROY_WITH_PARENT,
        )
        dlg.get_style_context().add_class("mb-dialog")
        dlg.set_default_size(620, 440)

        box = dlg.get_content_area()
        box.set_border_width(12)
        tv = Gtk.TextView()
        tv.set_editable(False)
        tv.set_monospace(True)
        tv.set_wrap_mode(Gtk.WrapMode.WORD_CHAR)
        tv.get_buffer().set_text(body)

        sc = Gtk.ScrolledWindow()
        sc.set_policy(Gtk.PolicyType.AUTOMATIC, Gtk.PolicyType.AUTOMATIC)
        sc.add(tv)
        box.pack_start(sc, True, True, 0)

        if extra_button:
            dlg.add_button(extra_button[0], Gtk.ResponseType.APPLY)
        dlg.add_button("Close", Gtk.ResponseType.CLOSE)
        dlg.show_all()

        resp = dlg.run()
        dlg.destroy()
        if resp == Gtk.ResponseType.APPLY and extra_button:
            extra_button[1]()

    def dismiss_all(self) -> None:
        if self._menu_dlg is not None:
            try:
                self._menu_dlg.destroy()
            except Exception:
                pass
            self._menu_dlg = None


def run_self_test_async(
    bin_path: str,
    env: dict[str, str],
    log_dir: Path,
    on_done: Callable[[str], None],
) -> None:
    def worker() -> None:
        try:
            proc = subprocess.run(
                [bin_path, "--moviebox-self-test"],
                env=env,
                stdout=subprocess.PIPE,
                stderr=subprocess.STDOUT,
                text=True,
                timeout=45,
                creationflags=winsupport.NO_WINDOW if winsupport.IS_WINDOWS else 0,
            )
            text = (proc.stdout or "").strip()
            if not text:
                text = f"Self-test exited with code {proc.returncode} (no output)."
        except subprocess.TimeoutExpired as exc:
            partial = (exc.stdout or "").decode("utf-8", errors="ignore") if isinstance(exc.stdout, bytes) else (exc.stdout or "")
            text = (partial.strip() + "\n\n" if partial.strip() else "") + "Timed out after 45 seconds."
        except Exception as exc:
            text = f"Self-test failed to start: {exc}"

        try:
            log_dir.mkdir(parents=True, exist_ok=True)
            (log_dir / "moviebox_selftest.txt").write_text(text + "\n", encoding="utf-8")
        except Exception:
            pass
        GLib.idle_add(on_done, text)

    threading.Thread(target=worker, daemon=True, name="mb-selftest").start()


def export_diagnostics_async(
    log_dir: Path,
    player_label: str,
    on_done: Callable[[str], None],
) -> None:
    def worker() -> None:
        try:
            dl = Path.home() / "Downloads"
            dl.mkdir(parents=True, exist_ok=True)
            stamp = datetime.datetime.now().strftime("%Y%m%d-%H%M%S")
            out_file = dl / f"moviebox-diagnostics-{stamp}.txt"

            doh_id, doh_custom = get_doh_config()
            doh_label = get_doh_provider(doh_id).display_name
            if doh_id == DOH_CUSTOM and doh_custom:
                doh_label = f"{doh_label} ({doh_custom})"

            parts: list[str] = [
                f"MovieBox Linux Desktop Diagnostics ({stamp})\n",
                f"System: {platform.system()} {platform.release()} ({platform.machine()})\n",
                f"Desktop: {os.environ.get('XDG_CURRENT_DESKTOP', 'unknown')}\n",
                f"Player: {player_label}\n",
                f"DNS (DoH): {doh_label}\n\n",
            ]

            def append_tail(title: str, path: Path, max_bytes: int) -> None:
                parts.append(f"=== {title} ===\n")
                if not path.is_file():
                    parts.append("(not found)\n\n")
                    return
                raw = path.read_bytes()
                if len(raw) > max_bytes:
                    raw = raw[-max_bytes:]
                parts.append(raw.decode("utf-8", errors="replace") + "\n\n")

            append_tail("Self-test", log_dir / "moviebox_selftest.txt", 32 * 1024)
            append_tail("App log", log_dir / "moviebox-tui_rCURRENT.log", 128 * 1024)
            append_tail("Proxy log", log_dir / "proxy.log", 64 * 1024)
            append_tail("Player log", log_dir / "player-mpv.log", 32 * 1024)

            out_file.write_text("".join(parts), encoding="utf-8")
            msg = f"Saved diagnostics to:\n{out_file}"
        except Exception as exc:
            msg = f"Failed to export diagnostics: {exc}"
        GLib.idle_add(on_done, msg)

    threading.Thread(target=worker, daemon=True, name="mb-diag").start()
