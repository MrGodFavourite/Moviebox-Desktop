"""Lightweight on-demand local HTTP server to add Stremio/AIOStreams addons from phone or browser.

Ported from MovieBox-Tv's AddonWebServer.kt using only Python's standard library.
"""

from __future__ import annotations

import html
import http.server
import json
import os
import socket
import socketserver
import threading
import urllib.parse
import urllib.request
from pathlib import Path
from typing import Callable


def detect_lan_ipv4() -> str:
    """Best-effort local LAN IPv4 address for opening the page from a phone on the same Wi-Fi."""
    try:
        sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        try:
            sock.connect(("1.1.1.1", 80))
            ip = sock.getsockname()[0]
            if ip and not ip.startswith("127."):
                return ip
        finally:
            sock.close()
    except Exception:
        pass
    return "127.0.0.1"


def normalize_manifest_url(raw_url: str) -> str:
    url = raw_url.strip()
    if url.lower().startswith("stremio://"):
        url = "https://" + url[len("stremio://") :]
    if not url.lower().endswith("/manifest.json"):
        if not url.endswith("/"):
            url += "/"
        if not url.lower().endswith("manifest.json"):
            url += "manifest.json"
    return url


def install_addon_direct(config_dir: Path, raw_url: str) -> tuple[bool, str]:
    """Fetch a Stremio manifest and save it directly into MovieBox's addons.json."""
    url = normalize_manifest_url(raw_url)
    try:
        req = urllib.request.Request(
            url,
            headers={"User-Agent": "MovieBox-Desktop/2.0", "Accept": "application/json"},
        )
        with urllib.request.urlopen(req, timeout=12) as resp:
            data = json.loads(resp.read().decode("utf-8", errors="replace"))
    except Exception as exc:
        return False, f"Failed to fetch manifest: {exc}"

    if not isinstance(data, dict) or not data.get("id") or not data.get("name"):
        return False, "Invalid Stremio manifest (missing id or name)."

    entry = {
        "id": str(data["id"]),
        **{f"provides_{kind}": kind in {r if isinstance(r, str) else r.get("name")
                                       for r in data.get("resources") or []}
           for kind in ("meta", "stream")},
        "provides_catalog": bool(data.get("catalogs")),
        "name": str(data["name"]),
        "version": str(data.get("version") or "0.0.0"),
        "manifest_url": url,
        "enabled": True,
        "description": str(data.get("description") or ""),
    }

    addons_file = config_dir / "addons_config.json"
    config_dir.mkdir(parents=True, exist_ok=True)
    existing: list[dict] = []
    if addons_file.is_file():
        try:
            parsed = json.loads(addons_file.read_text(encoding="utf-8"))
            if isinstance(parsed, list):
                existing = parsed
        except Exception:
            existing = []

    existing = [
        a for a in existing
        if not (isinstance(a, dict) and (a.get("manifest_url") == url or a.get("id") == entry["id"]))
    ]
    existing.append(entry)

    tmp = addons_file.with_suffix(".json.tmp")
    tmp.write_text(json.dumps(existing, indent=2), encoding="utf-8")
    os.replace(tmp, addons_file)
    return True, f"Installed addon: {entry['name']} (restart or reopen /config in MovieBox to reload)."


def _render_html(message: str | None = None, is_error: bool = False) -> bytes:
    banner = ""
    if message:
        bg = "#3b1721" if is_error else "#123426"
        fg = "#fca5a5" if is_error else "#86efac"
        border = "#ef4444" if is_error else "#22c55e"
        banner = (
            f'<div style="background:{bg};color:{fg};border:1px solid {border};'
            f'border-radius:10px;padding:12px 14px;margin-bottom:16px;font-size:14px;">'
            f"{html.escape(message)}</div>"
        )
    page = f"""<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>MovieBox Desktop — Add Stremio Addon</title>
  <style>
    body {{
      margin: 0; padding: 24px; background: #0b0e14; color: #e2e8f0;
      font-family: system-ui, -apple-system, sans-serif;
      display: flex; justify-content: center;
    }}
    .card {{
      width: 100%; max-width: 560px; background: #131823;
      border: 1px solid #263042; border-radius: 14px; padding: 24px;
      box-shadow: 0 12px 32px rgba(0,0,0,0.45);
    }}
    h1 {{ margin: 0 0 8px; font-size: 20px; color: #f8fafc; }}
    p {{ margin: 0 0 16px; color: #94a3b8; font-size: 14px; line-height: 1.45; }}
    input[type=url], input[type=text] {{
      width: 100%; box-sizing: border-box; padding: 12px 14px;
      border-radius: 10px; border: 1px solid #334155; background: #0f141e;
      color: #f8fafc; font-size: 14px; outline: none;
    }}
    input:focus {{ border-color: #7c3aed; }}
    button {{
      margin-top: 12px; width: 100%; padding: 12px; border: 0; border-radius: 10px;
      background: #7c3aed; color: #fff; font-weight: 600; font-size: 15px; cursor: pointer;
    }}
    button:hover {{ background: #6d28d9; }}
  </style>
</head>
<body>
  <div class="card">
    <h1>MovieBox Desktop — Add Stremio Addon</h1>
    <p>Paste a Stremio or AIOStreams <code>manifest.json</code> URL (<code>https://...</code> or <code>stremio://...</code>).</p>
    {banner}
    <form method="POST" action="/add">
      <input type="text" name="url" placeholder="https://torrentio.strem.fun/manifest.json" required autofocus>
      <button type="submit">Add Addon</button>
    </form>
  </div>
</body>
</html>"""
    return page.encode("utf-8")


class _ReusableThreadingHTTPServer(socketserver.ThreadingMixIn, http.server.HTTPServer):
    daemon_threads = True
    allow_reuse_address = True


class AddonWebServer:
    """On-demand local HTTP server (port 8765, fallback random) for adding Stremio addons."""

    def __init__(
        self,
        config_dir: Path,
        on_add_url: Callable[[str], None] | None = None,
        on_status: Callable[[str], None] | None = None,
    ) -> None:
        self.config_dir = config_dir
        self.on_add_url = on_add_url
        self.on_status = on_status
        self._server: _ReusableThreadingHTTPServer | None = None
        self._thread: threading.Thread | None = None
        self.port: int = 0
        self.url: str = ""

    def start(self) -> str | None:
        self.stop()
        parent = self

        class Handler(http.server.BaseHTTPRequestHandler):
            def log_message(self, _fmt: str, *_args) -> None:
                return

            def _send_html(self, status: int, body: bytes) -> None:
                self.send_response(status)
                self.send_header("Content-Type", "text/html; charset=utf-8")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def do_GET(self) -> None:
                self._send_html(200, _render_html())

            def do_POST(self) -> None:
                if not self.path.startswith("/add"):
                    self._send_html(404, _render_html("Not found.", is_error=True))
                    return
                try:
                    length = int(self.headers.get("Content-Length", "0"))
                except ValueError:
                    length = 0
                length = max(0, min(length, 8192))
                raw_body = self.rfile.read(length).decode("utf-8", errors="replace")
                form = urllib.parse.parse_qs(raw_body)
                raw_url = (form.get("url") or [""])[0].strip()

                has_ctrl = any(ord(c) < 32 or ord(c) == 127 for c in raw_url)
                valid_scheme = raw_url.lower().startswith(("http://", "https://", "stremio://"))
                if not raw_url or has_ctrl or not valid_scheme:
                    self._send_html(
                        400,
                        _render_html(
                            "Invalid URL. Must start with http://, https://, or stremio://.",
                            is_error=True,
                        ),
                    )
                    return

                if parent.on_add_url is not None:
                    parent.on_add_url(raw_url)
                    msg = f"Sent addon URL to MovieBox: {raw_url}"
                    if parent.on_status:
                        parent.on_status(msg)
                    self._send_html(200, _render_html(msg, is_error=False))
                else:
                    ok, msg = install_addon_direct(parent.config_dir, raw_url)
                    if parent.on_status:
                        parent.on_status(msg)
                    self._send_html(200 if ok else 400, _render_html(msg, is_error=not ok))

        for candidate_port in (8765, 0):
            try:
                self._server = _ReusableThreadingHTTPServer(("0.0.0.0", candidate_port), Handler)
                break
            except OSError:
                self._server = None
        if self._server is None:
            return None

        self.port = int(self._server.server_address[1])
        ip = detect_lan_ipv4()
        self.url = f"http://{ip}:{self.port}"
        self._thread = threading.Thread(
            target=self._server.serve_forever,
            kwargs={"poll_interval": 0.25},
            daemon=True,
            name="mb-addon-web",
        )
        self._thread.start()
        return self.url

    def stop(self) -> None:
        srv = self._server
        self._server = None
        if srv is not None:
            try:
                srv.shutdown()
                srv.server_close()
            except Exception:
                pass
        self._thread = None
