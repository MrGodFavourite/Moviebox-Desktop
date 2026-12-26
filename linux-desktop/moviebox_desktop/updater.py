"""GitHub Releases auto-updater for MovieBox Desktop (.deb / .tar.gz)."""

from __future__ import annotations

import json
import os
import re
import shutil
import subprocess
import tempfile
import threading
import time
import urllib.request
from dataclasses import dataclass
from pathlib import Path
from typing import Callable

import gi

gi.require_version("Gtk", "3.0")
from gi.repository import GLib, Gtk

from . import __build_number__, __default_update_repo__, __version__
from . import winsupport
from .prefs import Prefs


@dataclass(frozen=True)
class ReleaseAsset:
    name: str
    download_url: str
    size_bytes: int


@dataclass(frozen=True)
class ReleaseInfo:
    tag_name: str
    run_number: int
    title: str
    notes: str
    asset: ReleaseAsset


class UpdateManager:
    """Ports UpdateManager.kt to Linux Mint XFCE (.deb / .tar.gz via GitHub Releases)."""

    CHECK_INTERVAL_SEC = 6 * 3600

    def __init__(
        self,
        window: Gtk.Window,
        prefs: Prefs,
        show_toast: Callable[[str], None],
    ) -> None:
        self.window = window
        self.prefs = prefs
        self.show_toast = show_toast
        self._checking = False
        self._cancelled = False

    def _repo(self) -> str:
        return (
            os.environ.get("MOVIEBOX_UPDATE_REPO")
            or self.prefs.get("update_repo")
            or __default_update_repo__
        ).strip()

    def check_for_updates(self, manual: bool = False) -> None:
        if self._checking:
            return
        current_run = __build_number__
        if not manual:
            if current_run <= 0:
                return
            last_check = float(self.prefs.get("last_update_check_ts", 0))
            if time.time() - last_check < self.CHECK_INTERVAL_SEC:
                return
        else:
            self.show_toast("Checking for updates...")

        self._checking = True
        threading.Thread(
            target=self._check_worker,
            args=(manual, current_run),
            daemon=True,
            name="mb-updater",
        ).start()

    def _check_worker(self, manual: bool, current_run: int) -> None:
        try:
            release = self._fetch_latest_release()
            self.prefs.set("last_update_check_ts", time.time())
            if release is None:
                if manual:
                    GLib.idle_add(self.show_toast, "Could not check for updates right now.")
                return

            is_newer = release.run_number > current_run if current_run > 0 else (release.tag_name.lstrip("v") != __version__)
            if not is_newer:
                if manual:
                    ver = f"v{__version__} (#{current_run})" if current_run > 0 else f"v{__version__}"
                    GLib.idle_add(self.show_toast, f"MovieBox Desktop is up to date ({ver}).")
                return

            if not manual and self.prefs.get("skipped_release_run") == release.run_number:
                return

            GLib.idle_add(self._show_update_prompt, release, manual)
        except Exception:
            if manual:
                GLib.idle_add(self.show_toast, "Update check failed. Check your internet connection.")
        finally:
            self._checking = False

    def _fetch_latest_release(self) -> ReleaseInfo | None:
        url = f"https://api.github.com/repos/{self._repo()}/releases/latest"
        req = urllib.request.Request(
            url,
            headers={
                "Accept": "application/vnd.github+json",
                "User-Agent": f"MovieBox-Linux-Desktop/{__version__}",
            },
        )
        with urllib.request.urlopen(req, timeout=15) as resp:
            if resp.status != 200:
                return None
            data = json.loads(resp.read().decode("utf-8", errors="ignore"))

        tag = (data.get("tag_name") or "").strip()
        m = re.search(r"(\d+)", tag)
        run_number = int(m.group(1)) if m else 0
        title = (data.get("name") or tag).strip() or tag
        notes = (data.get("body") or "").strip()

        assets: list[ReleaseAsset] = []
        for item in data.get("assets") or []:
            name = str(item.get("name") or "")
            dl = str(item.get("browser_download_url") or "")
            size = int(item.get("size") or 0)
            wanted = ("windows-x64-setup.exe",) if winsupport.IS_WINDOWS else (".deb", ".tar.gz")
            if dl and name.endswith(wanted):
                assets.append(ReleaseAsset(name, dl, size))

        chosen = self._select_best_asset(assets)
        if chosen is None:
            return None
        return ReleaseInfo(tag, run_number, title, notes, chosen)

    @staticmethod
    def _select_best_asset(assets: list[ReleaseAsset]) -> ReleaseAsset | None:
        if not assets:
            return None
        for a in assets:
            if a.name.endswith(".deb") and "amd64" in a.name.lower():
                return a
        for a in assets:
            if a.name.endswith(".deb"):
                return a
        return assets[0]

    @staticmethod
    def _fmt_size(n: int) -> str:
        if n <= 0:
            return "unknown size"
        for unit in ("B", "KB", "MB", "GB"):
            if n < 1024 or unit == "GB":
                return f"{n:.1f} {unit}" if unit != "B" else f"{n} B"
            n /= 1024.0
        return f"{n:.1f} GB"

    def _show_update_prompt(self, release: ReleaseInfo, manual: bool) -> bool:
        notes = release.notes[:450] + ("..." if len(release.notes) > 450 else "")
        msg = f"{release.title}\nPackage: {release.asset.name} ({self._fmt_size(release.asset.size_bytes)})"
        if notes:
            msg += f"\n\n{notes}"

        dlg = Gtk.MessageDialog(
            transient_for=self.window,
            flags=Gtk.DialogFlags.MODAL | Gtk.DialogFlags.DESTROY_WITH_PARENT,
            message_type=Gtk.MessageType.INFO,
            buttons=Gtk.ButtonsType.NONE,
            text=f"Update available ({release.tag_name})",
        )
        dlg.format_secondary_text(msg)
        dlg.get_style_context().add_class("mb-dialog")
        if not manual:
            dlg.add_button("Skip this version", Gtk.ResponseType.REJECT)
        dlg.add_button("Later", Gtk.ResponseType.CANCEL)
        dlg.add_button("Update now", Gtk.ResponseType.OK)
        resp = dlg.run()
        dlg.destroy()

        if resp == Gtk.ResponseType.REJECT:
            self.prefs.set("skipped_release_run", release.run_number)
        elif resp == Gtk.ResponseType.OK:
            self._download_and_install(release)
        return False

    def _download_and_install(self, release: ReleaseInfo) -> None:
        self._cancelled = False
        dlg = Gtk.Dialog(
            title=f"Downloading {release.tag_name}",
            transient_for=self.window,
            flags=Gtk.DialogFlags.MODAL | Gtk.DialogFlags.DESTROY_WITH_PARENT,
        )
        dlg.get_style_context().add_class("mb-dialog")
        dlg.set_default_size(400, 140)
        box = dlg.get_content_area()
        box.set_spacing(10)
        box.set_border_width(14)

        status_lbl = Gtk.Label(label="Starting download...")
        status_lbl.set_xalign(0.0)
        pbar = Gtk.ProgressBar()
        pbar.set_show_text(True)
        box.pack_start(status_lbl, False, False, 0)
        box.pack_start(pbar, False, False, 0)

        cancel_btn = dlg.add_button("Cancel", Gtk.ResponseType.CANCEL)
        cancel_btn.connect("clicked", lambda *_: setattr(self, "_cancelled", True))
        dlg.show_all()

        def worker() -> None:
            dest = Path(tempfile.mkdtemp(prefix="mb-update-")) / release.asset.name
            try:
                req = urllib.request.Request(
                    release.asset.download_url,
                    headers={"User-Agent": f"MovieBox-Linux-Desktop/{__version__}"},
                )
                with urllib.request.urlopen(req, timeout=60) as resp, open(dest, "wb") as out:
                    total = int(resp.headers.get("Content-Length") or release.asset.size_bytes or 0)
                    done = 0
                    while not self._cancelled:
                        chunk = resp.read(65536)
                        if not chunk:
                            break
                        out.write(chunk)
                        done += len(chunk)
                        frac = (done / total) if total > 0 else 0.0
                        txt = f"{self._fmt_size(done)} / {self._fmt_size(total)}" if total > 0 else self._fmt_size(done)
                        GLib.idle_add(self._update_progress, status_lbl, pbar, txt, frac)

                if self._cancelled:
                    dest.unlink(missing_ok=True)
                    GLib.idle_add(dlg.destroy)
                    return

                if release.asset.size_bytes and done != release.asset.size_bytes:
                    raise OSError("incomplete download")
                GLib.idle_add(dlg.destroy)
                GLib.idle_add(self._install_package, dest)
            except Exception as exc:
                dest.unlink(missing_ok=True)
                GLib.idle_add(dlg.destroy)
                GLib.idle_add(self.show_toast, f"Download failed: {exc}")

        threading.Thread(target=worker, daemon=True, name="mb-upd-dl").start()

    @staticmethod
    def _update_progress(lbl: Gtk.Label, pbar: Gtk.ProgressBar, text: str, frac: float) -> bool:
        lbl.set_text(f"Downloading... {text}")
        if frac > 0:
            pbar.set_fraction(min(1.0, frac))
            pbar.set_text(f"{int(frac * 100)}%")
        else:
            pbar.pulse()
        return False

    def _install_package(self, pkg_path: Path) -> bool:
        if pkg_path.suffix == ".deb":
            if shutil.which("gdebi-gtk"):
                subprocess.Popen(["gdebi-gtk", str(pkg_path)], start_new_session=True)
                self.show_toast("Opened update package in GDebi installer.")
                return False
            if shutil.which("pkexec"):
                self.show_toast("Installing update package (enter password if prompted)...")
                threading.Thread(
                    target=self._run_pkexec_apt,
                    args=(pkg_path,),
                    daemon=True,
                    name="mb-upd-install",
                ).start()
                return False
        if winsupport.IS_WINDOWS:
            winsupport.open_path(str(pkg_path))
            self.show_toast("Installer opened. Close MovieBox to finish updating.")
            return False
        # Fallback: copy to ~/Downloads and open folder
        dl = Path.home() / "Downloads"
        dl.mkdir(parents=True, exist_ok=True)
        final = dl / pkg_path.name
        shutil.copy2(pkg_path, final)
        self.show_toast(f"Update saved to {final}")
        if shutil.which("xdg-open"):
            subprocess.Popen(["xdg-open", str(dl)], start_new_session=True)
        return False

    def _run_pkexec_apt(self, deb_path: Path) -> None:
        res = subprocess.run(
            ["pkexec", "apt-get", "install", "-y", str(deb_path)],
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
        )
        if res.returncode == 0:
            GLib.idle_add(self.show_toast, "Update installed! Restart MovieBox Desktop to apply.")
        else:
            GLib.idle_add(self.show_toast, f"Install exited with code {res.returncode}. Package kept at {deb_path}")

    def cancel(self) -> None:
        self._cancelled = True
