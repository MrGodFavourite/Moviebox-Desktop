"""External video player bridge (mpv, VLC, Celluloid, SMPlayer, custom) with resume sync."""

from __future__ import annotations

import json
import os
import shlex
import shutil
import socket
import stat
import subprocess
import tempfile
import threading
import time
from dataclasses import dataclass
from pathlib import Path
from typing import Callable

import gi

gi.require_version("Gtk", "3.0")
from gi.repository import Gio, GLib, Gtk

from . import winsupport
from .prefs import Prefs


@dataclass(frozen=True)
class PlayerOption:
    id: str
    label: str
    binary: str


KNOWN_PLAYERS: list[PlayerOption] = [
    PlayerOption("mpv", "mpv (recommended — full resume & headers)", "mpv"),
    PlayerOption("vlc", "VLC Media Player", "vlc"),
    PlayerOption("celluloid", "Celluloid (GNOME MPV)", "celluloid"),
    PlayerOption("smplayer", "SMPlayer", "smplayer"),
    PlayerOption("haruna", "Haruna Video Player", "haruna"),
    PlayerOption("parole", "Parole (XFCE)", "parole"),
    PlayerOption("totem", "Videos (Totem)", "totem"),
    PlayerOption("kodi", "Kodi", "kodi"),
]


class PlayerBridge:
    """Ports PlayerBridge.kt to Linux Mint XFCE with mpv IPC resume sync and multi-player support."""

    def __init__(
        self,
        window: Gtk.Window,
        files_dir: Path,
        data_dir: Path,
        prefs: Prefs,
        send_to_terminal: Callable[[str], None],
        show_toast: Callable[[str], None],
        on_player_changed: Callable[[], None],
    ) -> None:
        self.window = window
        self.files_dir = files_dir
        self.data_dir = data_dir
        self.prefs = prefs
        self.send_to_terminal = send_to_terminal
        self.show_toast = show_toast
        self.on_player_changed = on_player_changed

        self.play_file = files_dir / "play-request.txt"
        self.open_script = files_dir / "open-player.sh"
        self._monitor: Gio.FileMonitor | None = None
        self._shutdown = False
        self._which_cache: dict[str, bool] = {}

    def _has_binary(self, binary: str) -> bool:
        cached = self._which_cache.get(binary)
        if cached is not None:
            return cached
        found = shutil.which(binary) is not None
        self._which_cache[binary] = found
        return found

    def detect_installed_players(self, refresh: bool = False) -> list[PlayerOption]:
        if refresh:
            self._which_cache.clear()
        return [p for p in KNOWN_PLAYERS if self._has_binary(p.binary)]

    def active_player_id(self) -> str:
        saved = self.prefs.get("player_id")
        if saved in ("ask", "custom"):
            return saved
        if isinstance(saved, str) and saved:
            if self._has_binary(saved):
                return saved
        if self._has_binary("mpv"):
            return "mpv"
        installed = self.detect_installed_players()
        return installed[0].id if installed else "mpv"

    def active_player_label(self) -> str:
        pid = self.active_player_id()
        if pid == "ask":
            return "Ask every time"
        if pid == "custom":
            cmd = (self.prefs.get("custom_player_cmd") or "").strip()
            return f"Custom ({cmd.split()[0]})" if cmd else "Custom"
        for p in KNOWN_PLAYERS:
            if p.id == pid:
                return p.id.upper() if p.id in ("vlc",) else p.id
        return pid

    def write_open_script(self) -> None:
        self.files_dir.mkdir(parents=True, exist_ok=True)
        script = (
            "#!/bin/sh\n"
            'for a; do U="$a"; done\n'
            'TMP="$MOVIEBOX_FILES/play-request.tmp"\n'
            'printf \'%s\\n%s\\n%s\\n%s\\n\' "$U" "${MOVIEBOX_PLAYBACK_STATE_FILE:-}" '
            '"${MOVIEBOX_PLAYBACK_SUBTITLE:-}" "${MOVIEBOX_RESUME_SECONDS:-}" > "$TMP"\n'
            'if [ -n "${MOVIEBOX_PLAYBACK_HEADERS:-}" ]; then\n'
            '  printf \'%s\\n\' "$MOVIEBOX_PLAYBACK_HEADERS" >> "$TMP"\n'
            "fi\n"
            'mv "$TMP" "$MOVIEBOX_FILES/play-request.txt"\n'
        )
        self.open_script.write_text(script, encoding="utf-8")
        mode = self.open_script.stat().st_mode
        self.open_script.chmod(mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)

    def start_observer(self) -> None:
        self.stop_observer()
        self.files_dir.mkdir(parents=True, exist_ok=True)
        gfile = Gio.File.new_for_path(str(self.files_dir))
        try:
            self._monitor = gfile.monitor_directory(Gio.FileMonitorFlags.NONE, None)
            self._monitor.connect("changed", self._on_dir_changed)
        except Exception:
            self._monitor = None

    def stop_observer(self) -> None:
        if self._monitor is not None:
            try:
                self._monitor.cancel()
            except Exception:
                pass
            self._monitor = None

    def _on_dir_changed(self, _monitor, gfile, _other_file, event_type) -> None:
        if gfile is None or gfile.get_basename() != self.play_file.name:
            return
        if event_type in (
            Gio.FileMonitorEvent.CREATED,
            Gio.FileMonitorEvent.CHANGED,
            Gio.FileMonitorEvent.CHANGES_DONE_HINT,
            Gio.FileMonitorEvent.MOVED_IN,
        ):
            self.consume_play_request()

    def consume_play_request(self) -> None:
        if self._shutdown or not self.play_file.is_file():
            return
        try:
            lines = self.play_file.read_text(encoding="utf-8", errors="ignore").splitlines()
            try:
                self.play_file.unlink()
            except FileNotFoundError:
                pass
            url = lines[0].strip() if len(lines) > 0 else ""
            state_path = lines[1].strip() if len(lines) > 1 else ""
            subtitle = lines[2].strip() if len(lines) > 2 else ""
            resume_raw = lines[3].strip() if len(lines) > 3 else ""
            resume_sec = int(resume_raw) if resume_raw.isdigit() else 0
            headers: list[tuple[str, str]] = []
            for raw in lines[4:]:
                if ":" in raw:
                    k, v = raw.split(":", 1)
                    k, v = k.strip(), v.strip()
                    if k and v:
                        headers.append((k, v))
            if url:
                GLib.idle_add(
                    self.open_video,
                    url,
                    headers,
                    subtitle or None,
                    resume_sec,
                    state_path or None,
                    None,
                )
        except Exception:
            pass

    def open_video(
        self,
        url: str,
        headers: list[tuple[str, str]] | None = None,
        subtitle: str | None = None,
        resume_seconds: int = 0,
        state_path: str | None = None,
        title: str | None = None,
        clearkey: tuple[str, str] | None = None,
        is_live: bool = False,
        on_quick_fail: Callable[[str], bool] | None = None,
    ) -> bool:
        hdrs = headers or []
        pid = self.active_player_id()
        if pid == "ask":
            self.pick_player(
                url=url,
                headers=hdrs,
                subtitle=subtitle,
                resume_seconds=resume_seconds,
                state_path=state_path,
                title=title,
                clearkey=clearkey,
                is_live=is_live,
                on_quick_fail=on_quick_fail,
            )
            return False
        self._launch(
            pid,
            url,
            headers=hdrs,
            subtitle=subtitle,
            resume_seconds=resume_seconds,
            state_path=state_path,
            title=title,
            clearkey=clearkey,
            is_live=is_live,
            on_quick_fail=on_quick_fail,
        )
        return False

    def _build_command(
        self,
        player_id: str,
        url: str,
        headers: list[tuple[str, str]],
        subtitle: str | None,
        resume_seconds: int,
        title: str | None,
        ipc_socket: str | None,
        clearkey: tuple[str, str] | None,
        is_live: bool = False,
    ) -> list[str]:
        if player_id == "custom":
            raw = (self.prefs.get("custom_player_cmd") or "mpv").strip()
            if winsupport.IS_WINDOWS:  # keep backslashes in Windows paths
                parts = [p.strip('"') for p in shlex.split(raw, posix=False)] or ["mpv"]
            else:
                parts = shlex.split(raw) if raw else ["mpv"]
            if "{url}" in parts:
                return [url if p == "{url}" else p for p in parts]
            return parts + [url]

        if player_id == "mpv":
            cmd = ["mpv"]
            if title:
                cmd.append(f"--force-media-title={title}")
            if resume_seconds > 0:
                cmd.append(f"--start=+{resume_seconds}")
            if subtitle:
                cmd.append(f"--sub-file={subtitle}")
            if ipc_socket:
                cmd.append(f"--input-ipc-server={ipc_socket}")

            # Override tiny user mpv.conf probe limits so HLS/DASH/proxied streams open reliably.
            cmd.extend(
                [
                    "--demuxer-lavf-probesize=2097152",
                    f"--demuxer-lavf-analyzeduration={'5' if is_live else '3'}",
                ]
            )

            if is_live:
                # Bypass ytdl_hook, allow proxied/extensionless segments on FFmpeg 6+,
                # prioritize Hindi/English audio tracks, and match ExoPlayer's 25s timeout & 30-60s buffer.
                cmd.extend(
                    [
                        "--ytdl=no",
                        "--hwdec=auto-safe",
                        "--framedrop=vo",
                        "--demuxer-lavf-o-add=allowed_extensions=ALL",
                        "--alang=hi,hin,en,eng",
                        "--network-timeout=25",
                        "--cache=yes",
                        "--cache-secs=30",
                        "--demuxer-readahead-secs=20",
                        "--demuxer-max-bytes=48MiB",
                        "--force-seekable=no",
                        "--stream-lavf-o-add=reconnect=1",
                        "--stream-lavf-o-add=reconnect_streamed=1",
                        "--stream-lavf-o-add=reconnect_on_network_error=1",
                        "--stream-lavf-o-add=reconnect_delay_max=5",
                    ]
                )

            for k, v in headers:
                kl = k.lower()
                if kl == "user-agent":
                    cmd.append(f"--user-agent={v}")
                elif kl == "referer":
                    cmd.append(f"--referrer={v}")
                else:
                    # Use -add per header so Cookie values containing commas never get split.
                    cmd.append(f"--http-header-fields-add={k}: {v}")
            if clearkey and clearkey[1]:
                clean_key = clearkey[1].strip().replace("-", "").lower()
                if len(clean_key) == 32:
                    # Fallback only when proxy-side fMP4 CENC decryption is unavailable.
                    cmd.append(f"--demuxer-lavf-o-add=cenc_decryption_key={clean_key}")
            cmd.append(url)
            return cmd

        if player_id == "vlc":
            cmd = ["vlc"]
            if title:
                cmd.append(f"--meta-title={title}")
            if resume_seconds > 0:
                cmd.append(f"--start-time={resume_seconds}")
            if subtitle:
                cmd.append(f"--sub-file={subtitle}")
            for k, v in headers:
                kl = k.lower()
                if kl == "user-agent":
                    cmd.append(f"--http-user-agent={v}")
                elif kl == "referer":
                    cmd.append(f"--http-referrer={v}")
            cmd.append(url)
            return cmd

        if player_id == "celluloid":
            cmd = ["celluloid"]
            if resume_seconds > 0:
                cmd.append(f"--mpv-start=+{resume_seconds}")
            if subtitle:
                cmd.append(f"--mpv-sub-file={subtitle}")
            for k, v in headers:
                kl = k.lower()
                if kl == "user-agent":
                    cmd.append(f"--mpv-user-agent={v}")
                elif kl == "referer":
                    cmd.append(f"--mpv-referrer={v}")
            cmd.append(url)
            return cmd

        if player_id == "smplayer":
            cmd = ["smplayer"]
            if subtitle:
                cmd.extend(["-sub", subtitle])
            cmd.append(url)
            return cmd

        # Generic fallback (haruna, parole, totem, kodi, etc.)
        return [player_id, url]

    def _launch(
        self,
        player_id: str,
        url: str,
        headers: list[tuple[str, str]],
        subtitle: str | None = None,
        resume_seconds: int = 0,
        state_path: str | None = None,
        title: str | None = None,
        clearkey: tuple[str, str] | None = None,
        is_live: bool = False,
        on_quick_fail: Callable[[str], bool] | None = None,
    ) -> None:
        ipc_socket: str | None = None
        if player_id == "mpv" and state_path:
            ipc_socket = os.path.join(
                tempfile.gettempdir(),
                f"mb-mpv-{os.getpid()}-{int(time.time() * 1000)}.sock",
            )

        if ipc_socket and winsupport.IS_WINDOWS:
            ipc_socket = rf"\\.\pipe\mb-mpv-{os.getpid()}-{int(time.time() * 1000)}"

        cmd = self._build_command(
            player_id=player_id,
            url=url,
            headers=headers,
            subtitle=subtitle,
            resume_seconds=resume_seconds,
            title=title,
            ipc_socket=ipc_socket,
            clearkey=clearkey,
            is_live=is_live,
        )

        log_path = self.data_dir / "logs" / "player-mpv.log"
        log_fh = None
        try:
            log_path.parent.mkdir(parents=True, exist_ok=True)
            log_fh = open(log_path, "wb")
            log_fh.write(f"CMD: {' '.join(cmd)}\n".encode("utf-8", errors="replace"))
            log_fh.flush()
            proc = subprocess.Popen(
                cmd,
                stdout=log_fh,
                stderr=log_fh,
                start_new_session=True,
            )
        except FileNotFoundError:
            if log_fh is not None:
                log_fh.close()
            self.show_toast(f"Player '{cmd[0]}' not found. Install it or pick another player.")
            return
        except Exception as exc:
            if log_fh is not None:
                log_fh.close()
            self.show_toast(f"Could not launch player: {exc}")
            return
        finally:
            if log_fh is not None:
                try:
                    log_fh.close()
                except Exception:
                    pass

        threading.Thread(
            target=self._watch_quick_exit,
            args=(proc, log_path, title or "stream", on_quick_fail, 18.0 if is_live else 8.0),
            daemon=True,
            name="mb-player-exit",
        ).start()

        if ipc_socket and state_path:
            threading.Thread(
                target=self._watch_mpv_progress,
                args=(proc, ipc_socket, state_path),
                daemon=True,
                name="mb-mpv-sync",
            ).start()

    @staticmethod
    def _mpv_get_props(sock_path: str) -> tuple[float | None, float | None]:
        if winsupport.IS_WINDOWS:
            return winsupport.mpv_get_props(sock_path)
        pos: float | None = None
        dur: float | None = None
        try:
            with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as s:
                s.settimeout(0.6)
                s.connect(sock_path)
                req = (
                    json.dumps({"command": ["get_property", "time-pos"], "request_id": 1})
                    + "\n"
                    + json.dumps({"command": ["get_property", "duration"], "request_id": 2})
                    + "\n"
                )
                s.sendall(req.encode("utf-8"))
                buf = ""
                deadline = time.monotonic() + 0.6
                while time.monotonic() < deadline and (pos is None or dur is None):
                    chunk = s.recv(4096)
                    if not chunk:
                        break
                    buf += chunk.decode("utf-8", errors="ignore")
                    while "\n" in buf:
                        line, buf = buf.split("\n", 1)
                        if not line.strip():
                            continue
                        try:
                            obj = json.loads(line)
                        except Exception:
                            continue
                        rid = obj.get("request_id")
                        if obj.get("error") == "success" and isinstance(obj.get("data"), (int, float)):
                            if rid == 1:
                                pos = float(obj["data"])
                            elif rid == 2:
                                dur = float(obj["data"])
        except Exception:
            pass
        return pos, dur

    def _watch_mpv_progress(self, proc: subprocess.Popen, ipc_socket: str, state_path: str) -> None:
        last_pos = -1.0
        last_dur = -1.0
        while proc.poll() is None and not self._shutdown:
            if winsupport.IS_WINDOWS or os.path.exists(ipc_socket):
                pos, dur = self._mpv_get_props(ipc_socket)
                if pos is not None and pos >= 0:
                    last_pos = pos
                if dur is not None and dur > 0:
                    last_dur = dur
            time.sleep(4.0)

        try:
            if os.path.exists(ipc_socket):
                os.unlink(ipc_socket)
        except Exception:
            pass

        if last_pos >= 0:
            done = last_dur > 0 and last_pos >= last_dur * 0.9
            self._sync_progress(state_path, int(last_pos), int(last_dur), done)

    def _watch_quick_exit(
        self,
        proc: subprocess.Popen,
        log_path: Path,
        label: str,
        on_quick_fail: Callable[[str], bool] | None = None,
        wait_timeout: float = 8.0,
    ) -> None:
        try:
            rc = proc.wait(timeout=wait_timeout)
        except subprocess.TimeoutExpired:
            return
        except Exception:
            return
        if rc == 0 or self._shutdown:
            return
        reason = f"exit code {rc}"
        try:
            lines = [
                ln.strip()
                for ln in log_path.read_text(encoding="utf-8", errors="ignore").splitlines()
                if ln.strip() and not ln.startswith("CMD:")
            ]
            for ln in reversed(lines):
                low = ln.lower()
                if low.startswith("exiting"):
                    continue
                if any(
                    k in low
                    for k in (
                        "error",
                        "failed",
                        "403",
                        "404",
                        "410",
                        "427",
                        "timed out",
                        "denied",
                        "invalid",
                        "unable",
                    )
                ):
                    reason = ln[:140]
                    break
            else:
                if lines:
                    reason = lines[-1][:140]
        except Exception:
            pass

        if "427" in reason:
            reason = f"{reason} (If Cloudflare WARP is active, run: warp-cli disconnect)"

        if on_quick_fail is not None:
            try:
                if on_quick_fail(reason):
                    return
            except Exception:
                pass
        GLib.idle_add(self.show_toast, f"Player failed ({label}): {reason}", 5500)

    def _sync_progress(self, state_path: str, pos_sec: int, dur_sec: int, completed: bool) -> None:
        try:
            target = Path(state_path)
            if not target.is_file():
                pb_dir = self.data_dir / "playback"
                if pb_dir.is_dir():
                    files = sorted(pb_dir.glob("*.json"), key=lambda p: p.stat().st_mtime, reverse=True)
                    if files:
                        target = files[0]
                    else:
                        return
                else:
                    return
            obj = json.loads(target.read_text(encoding="utf-8"))
            obj["progress_seconds"] = pos_sec
            if dur_sec > 0:
                obj["duration_seconds"] = dur_sec
            obj["timestamp"] = int(time.time())
            obj["completed"] = completed
            tmp = target.with_suffix(".json.tmp")
            tmp.write_text(json.dumps(obj), encoding="utf-8")
            os.replace(tmp, target)
            GLib.idle_add(self.send_to_terminal, "\x1b[I")
        except Exception:
            pass

    def pick_player(
        self,
        url: str | None = None,
        headers: list[tuple[str, str]] | None = None,
        subtitle: str | None = None,
        resume_seconds: int = 0,
        state_path: str | None = None,
        title: str | None = None,
        clearkey: tuple[str, str] | None = None,
        is_live: bool = False,
        on_quick_fail: Callable[[str], bool] | None = None,
    ) -> None:
        installed = self.detect_installed_players(refresh=True)
        dlg = Gtk.Dialog(
            title="Play with" if url else "Choose Default Video Player",
            transient_for=self.window,
            flags=Gtk.DialogFlags.MODAL | Gtk.DialogFlags.DESTROY_WITH_PARENT,
        )
        dlg.get_style_context().add_class("mb-dialog")
        dlg.set_default_size(430, 360)

        box = dlg.get_content_area()
        box.set_spacing(8)
        box.set_border_width(14)

        current = self.active_player_id()
        hint = Gtk.Label(
            label=(
                "Select a video player for this stream:"
                if url
                else f"Current player: {self.active_player_label()}\n"
                "mpv uses your ~/.config/mpv/mpv.conf with automatic resume sync."
            )
        )
        hint.set_xalign(0.0)
        hint.set_line_wrap(True)
        hint.get_style_context().add_class("mb-muted")
        box.pack_start(hint, False, False, 0)

        listbox = Gtk.ListBox()
        listbox.set_selection_mode(Gtk.SelectionMode.SINGLE)
        row_ids: list[str] = []

        def add_row(pid: str, text: str) -> None:
            row = Gtk.ListBoxRow()
            lbl = Gtk.Label(label=("● " if pid == current else "   ") + text)
            lbl.set_xalign(0.0)
            lbl.set_margin_top(7)
            lbl.set_margin_bottom(7)
            lbl.set_margin_start(8)
            lbl.set_margin_end(8)
            row.add(lbl)
            listbox.add(row)
            row_ids.append(pid)

        for p in installed:
            add_row(p.id, p.label)
        if not installed:
            add_row("mpv", "mpv (not installed — winget install shinchiro.mpv)" if winsupport.IS_WINDOWS else "mpv (not installed — sudo apt install mpv)")
        add_row("custom", f"Custom command ({self.prefs.get('custom_player_cmd') or 'set command...'})")
        if url is None:
            add_row("ask", "Ask every time")

        sc = Gtk.ScrolledWindow()
        sc.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.AUTOMATIC)
        sc.set_min_content_height(190)
        sc.add(listbox)
        box.pack_start(sc, True, True, 0)

        custom_entry = Gtk.Entry()
        custom_entry.set_placeholder_text("Custom command, e.g. mpv --profile=fast {url}")
        custom_entry.set_text(self.prefs.get("custom_player_cmd") or "")
        custom_entry.get_style_context().add_class("mb-entry")
        box.pack_start(custom_entry, False, False, 0)

        if url:
            dlg.add_button("Cancel", Gtk.ResponseType.CANCEL)
            dlg.add_button("Just once", Gtk.ResponseType.NO)
            dlg.add_button("Always", Gtk.ResponseType.OK)
        else:
            dlg.add_button("Cancel", Gtk.ResponseType.CANCEL)
            dlg.add_button("Save", Gtk.ResponseType.OK)

        dlg.show_all()

        if current in row_ids:
            idx = row_ids.index(current)
            row = listbox.get_row_at_index(idx)
            if row:
                listbox.select_row(row)

        resp = dlg.run()
        selected_row = listbox.get_selected_row()
        custom_val = custom_entry.get_text().strip()
        dlg.destroy()

        if resp not in (Gtk.ResponseType.OK, Gtk.ResponseType.NO) or selected_row is None:
            return

        chosen_id = row_ids[selected_row.get_index()]
        if chosen_id == "custom":
            if not custom_val:
                self.show_toast("Enter a custom player command first.")
                return
            self.prefs.set("custom_player_cmd", custom_val)

        if url is None or resp == Gtk.ResponseType.OK:
            self.prefs.set("player_id", chosen_id)
            self.on_player_changed()
            self.show_toast(f"Default player: {self.active_player_label()}")

        if url is not None:
            self._launch(
                chosen_id,
                url,
                headers=headers or [],
                subtitle=subtitle,
                resume_seconds=resume_seconds,
                state_path=state_path,
                title=title,
                clearkey=clearkey,
                is_live=is_live,
                on_quick_fail=on_quick_fail,
            )

    def shutdown(self) -> None:
        self._shutdown = True
        self.stop_observer()
