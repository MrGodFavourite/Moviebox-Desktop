"""Modern dark GTK3 Live TV browser with local DoH/token proxy, fast fixed-height list, and cached logos."""

from __future__ import annotations

import base64
import gzip
import hashlib
import http.server
import json
import math
import os
import re
import socketserver
import threading
import time
import urllib.parse
from collections import OrderedDict
from concurrent.futures import ThreadPoolExecutor, as_completed
from dataclasses import asdict, dataclass, field
from pathlib import Path
from typing import Callable

import gi

gi.require_version("Gtk", "3.0")
gi.require_version("Gdk", "3.0")
gi.require_version("GdkPixbuf", "2.0")
gi.require_version("Pango", "1.0")
from gi.repository import Gdk, GdkPixbuf, GLib, Gtk, Pango

try:
    import cairo  # type: ignore

    _HAS_CAIRO = True
except Exception:
    _HAS_CAIRO = False

from .doh import (
    DEFAULT_UA,
    fetch_bytes,
    fetch_text,
    is_host_recently_dead,
    mark_host_dead,
    open_via_doh,
)
from .player import PlayerBridge

# Shorter 30-minute playlist cache so signed JioTV/SonyLIV/FanCode tokens stay fresh.
CACHE_EXPIRY_SEC = 30 * 60
LOGO_W = 54
LOGO_H = 36
LOGO_CACHE_TTL_SEC = 7 * 24 * 3600
MAX_LOGO_MEM_CACHE = 200
JIO_COOKIE_TTL_SEC = 15 * 60

JIO_USER_AGENT = "PlayTV/7.1.5 (Linux;Android 8.1.0) ExoPlayerLib/2.11.7"
SONY_USER_AGENT = (
    "Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 "
    "(KHTML, like Gecko) Chrome/126.0.0.0 Mobile Safari/537.36"
)

_HEX32_RE = re.compile(r"^[0-9a-fA-F]{32}$")
_M3U8_URI_ATTR_RE = re.compile(r'URI="([^"]+)"')
_MPD_BASEURL_RE = re.compile(r"(<BaseURL[^>]*>)([^<]+)(</BaseURL>)", re.IGNORECASE)
_MPD_OPEN_TAG_RE = re.compile(r"(<MPD\b[^>]*>)", re.IGNORECASE)
_MPD_ATTR_URL_RE = re.compile(r'(\b(?:media|initialization|sourceURL)=")(https?://[^"]+)(")', re.IGNORECASE)
_HDNEA_EXP_RE = re.compile(r"(?:^|~)exp=(\d+)")
_SAFE_EXT_RE = re.compile(r"\.(m3u8|m3u|mpd|ts|m4s|m4a|m4v|mp4|aac|key|vtt|cmfv|cmfa|webm|mkv)$", re.IGNORECASE)

# Muted, aesthetic badge hues for channel monogram fallbacks
_BADGE_COLORS: list[tuple[float, float, float]] = [
    (0.45, 0.36, 0.78),  # Indigo / Violet
    (0.18, 0.52, 0.72),  # Ocean Blue
    (0.15, 0.56, 0.48),  # Teal
    (0.68, 0.32, 0.44),  # Rose
    (0.72, 0.43, 0.22),  # Amber
    (0.36, 0.44, 0.62),  # Slate Blue
    (0.56, 0.30, 0.66),  # Plum
    (0.24, 0.54, 0.36),  # Sage
]


def _normalize_clearkey_hex(raw: str | None) -> str | None:
    """Normalize a 32-char hex, UUID, or base64/base64url ClearKey value to 32-char hex."""
    if not raw:
        return None
    cleaned = raw.strip().replace("-", "")
    if _HEX32_RE.match(cleaned):
        return cleaned.lower()
    # Try base64url / base64 decoding (16 bytes -> 32 hex chars)
    b64 = raw.strip().replace("-", "+").replace("_", "/")
    pad = (-len(b64)) % 4
    if pad:
        b64 += "=" * pad
    try:
        decoded = base64.b64decode(b64, validate=False)
        if len(decoded) == 16:
            return decoded.hex()
    except Exception:
        pass
    return None


def _parse_license_key_value(val: str) -> tuple[str | None, str | None]:
    """Parse #KODIPROP license_key in hex kid:key, base64url kid:key, or ClearKey JSON format."""
    val = val.strip()
    if not val or val.startswith(("http://", "https://")):
        return None, None
    if val.startswith("{"):
        try:
            obj = json.loads(val)
            keys = obj.get("keys")
            if isinstance(keys, list) and keys:
                first = keys[0]
                if isinstance(first, dict):
                    kid = _normalize_clearkey_hex(str(first.get("kid") or ""))
                    key = _normalize_clearkey_hex(str(first.get("k") or ""))
                    if key:
                        return kid, key
        except Exception:
            return None, None
    if ":" in val:
        # Handle comma-separated multi-key strings by taking the first valid pair
        for pair in val.split(","):
            if ":" not in pair:
                continue
            raw_kid, raw_key = pair.split(":", 1)
            kid = _normalize_clearkey_hex(raw_kid)
            key = _normalize_clearkey_hex(raw_key)
            if key:
                return kid or raw_kid.strip(), key
    return None, None


def _extract_hdnea_token(text: str) -> str | None:
    if not text or "error code" in text.lower():
        return None
    if "__hdnea__=" in text:
        tok = text.split("__hdnea__=", 1)[1].split("&", 1)[0].split(";", 1)[0].strip()
        return tok or None
    return None


def _is_hdnea_expired(token: str | None, margin_sec: int = 120) -> bool:
    if not token:
        return True
    m = _HDNEA_EXP_RE.search(token)
    if not m:
        return False
    try:
        exp = int(m.group(1))
        return exp <= int(time.time()) + margin_sec
    except ValueError:
        return False


def _replace_hdnea(url: str, token: str | None) -> str:
    if not token:
        return url
    if "__hdnea__=" in url:
        return re.sub(r"__hdnea__=[^&]*", f"__hdnea__={token}", url, count=1)
    sep = "&" if "?" in url else "?"
    return f"{url}{sep}__hdnea__={token}"


def _append_hdnea(url: str, token: str | None) -> str:
    if not token or "__hdnea__" in url:
        return url
    sep = "&" if "?" in url else "?"
    return f"{url}{sep}__hdnea__={token}"


def _b64url_encode(text: str) -> str:
    return base64.urlsafe_b64encode(text.encode("utf-8")).decode("ascii").rstrip("=")


def _b64url_decode(token: str) -> str:
    pad = (-len(token)) % 4
    return base64.urlsafe_b64decode((token + ("=" * pad)).encode("ascii")).decode("utf-8")


def _url_dir(url: str) -> str:
    parsed = urllib.parse.urlsplit(url)
    path = parsed.path or "/"
    dir_path = path.rsplit("/", 1)[0] + "/" if "/" in path else "/"
    return urllib.parse.urlunsplit((parsed.scheme, parsed.netloc, dir_path, "", ""))


def _channel_initials(name: str) -> str:
    cleaned = re.sub(r"[^A-Za-z0-9\s]", " ", name or "TV")
    words = [
        w
        for w in cleaned.split()
        if w.upper() not in ("HD", "FHD", "SD", "4K", "UHD", "ENG", "HIN", "LIVE", "TV")
    ]
    if not words:
        words = cleaned.split() or ["TV"]
    if len(words) == 1:
        return words[0][:2].upper()
    return (words[0][0] + words[1][0]).upper()


def _badge_color_idx(name: str) -> int:
    digest = hashlib.md5(name.encode("utf-8", errors="ignore")).digest()
    return digest[0] % len(_BADGE_COLORS)


def _rounded_rect_path(ctx, x: float, y: float, w: float, h: float, r: float) -> None:
    ctx.new_sub_path()
    ctx.arc(x + w - r, y + r, r, -math.pi / 2, 0)
    ctx.arc(x + w - r, y + h - r, r, 0, math.pi / 2)
    ctx.arc(x + r, y + h - r, r, math.pi / 2, math.pi)
    ctx.arc(x + r, y + r, r, math.pi, 3 * math.pi / 2)
    ctx.close_path()


def _render_monogram_badge(initials: str, color_idx: int) -> GdkPixbuf.Pixbuf | None:
    """Draws a crisp 54x36 rounded monogram pill badge for channels without a logo yet."""
    if not _HAS_CAIRO:
        return None
    surface = cairo.ImageSurface(cairo.FORMAT_ARGB32, LOGO_W, LOGO_H)
    ctx = cairo.Context(surface)

    r, g, b = _BADGE_COLORS[color_idx % len(_BADGE_COLORS)]
    _rounded_rect_path(ctx, 1, 1, LOGO_W - 2, LOGO_H - 2, 7)
    ctx.set_source_rgba(r, g, b, 0.92)
    ctx.fill_preserve()
    ctx.set_source_rgba(1.0, 1.0, 1.0, 0.16)
    ctx.set_line_width(1.0)
    ctx.stroke()

    ctx.select_font_face("Sans", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_BOLD)
    ctx.set_font_size(14)
    xb, yb, tw, th, _xa, _ya = ctx.text_extents(initials)
    ctx.move_to((LOGO_W - tw) / 2 - xb, (LOGO_H - th) / 2 - yb)
    ctx.set_source_rgba(1.0, 1.0, 1.0, 0.96)
    ctx.show_text(initials)

    return Gdk.pixbuf_get_from_surface(surface, 0, 0, LOGO_W, LOGO_H)


def _frame_logo_pixbuf(src: GdkPixbuf.Pixbuf) -> GdkPixbuf.Pixbuf:
    """Centers a downloaded logo inside a subtle 54x36 rounded pill so dark logos stay visible."""
    if not _HAS_CAIRO:
        return src
    surface = cairo.ImageSurface(cairo.FORMAT_ARGB32, LOGO_W, LOGO_H)
    ctx = cairo.Context(surface)

    _rounded_rect_path(ctx, 1, 1, LOGO_W - 2, LOGO_H - 2, 7)
    ctx.set_source_rgba(0.95, 0.96, 0.98, 0.92)
    ctx.fill_preserve()
    ctx.set_source_rgba(1.0, 1.0, 1.0, 0.25)
    ctx.set_line_width(1.0)
    ctx.stroke()

    _rounded_rect_path(ctx, 3, 3, LOGO_W - 6, LOGO_H - 6, 5)
    ctx.clip()

    sw, sh = src.get_width(), src.get_height()
    if sw > 0 and sh > 0:
        max_w, max_h = LOGO_W - 10, LOGO_H - 8
        scale = min(max_w / sw, max_h / sh)
        nw = max(1, int(round(sw * scale)))
        nh = max(1, int(round(sh * scale)))
        scaled = src.scale_simple(nw, nh, GdkPixbuf.InterpType.BILINEAR)
        if scaled is not None:
            dx = (LOGO_W - nw) // 2
            dy = (LOGO_H - nh) // 2
            Gdk.cairo_set_source_pixbuf(ctx, scaled, dx, dy)
            ctx.paint()

    out = Gdk.pixbuf_get_from_surface(surface, 0, 0, LOGO_W, LOGO_H)
    return out if out is not None else src


@dataclass
class LiveChannel:
    id: str
    name: str
    stream_url: str
    category: str = "General"
    logo: str | None = None
    is_jiotv: bool = False
    key_id: str | None = None
    key: str | None = None
    cookie: str | None = None
    headers: dict[str, str] = field(default_factory=dict)


def _parse_pipe_headers(raw_line: str) -> tuple[str, dict[str, str]]:
    if "|" not in raw_line:
        return raw_line.strip(), {}
    url, raw_hdr = raw_line.split("|", 1)
    hdrs: dict[str, str] = {}
    for pair in raw_hdr.split("&"):
        if "=" in pair:
            k, v = pair.split("=", 1)
            k = urllib.parse.unquote(k).strip()
            v = urllib.parse.unquote(v).strip()
            if k and v:
                hdrs[k] = v
    return url.strip(), hdrs


def parse_m3u(content: str, default_category: str = "General", is_jiotv: bool = False) -> list[LiveChannel]:
    """Parses standard M3U/M3U8, #EXTVLCOPT, #EXTHTTP, #KODIPROP ClearKey, and pipe-header streams."""
    channels: list[LiveChannel] = []
    cur_name = ""
    cur_logo: str | None = None
    cur_cat = default_category
    cur_id = ""
    cur_headers: dict[str, str] = {}
    cur_key_id: str | None = None
    cur_key: str | None = None
    cur_cookie: str | None = None

    for raw in content.splitlines():
        line = raw.strip()
        if not line:
            continue
        if line.startswith("#EXTINF:"):
            cur_headers = {}
            cur_key_id = None
            cur_key = None
            cur_cookie = None

            m_logo = re.search(r'tvg-logo="([^"]*)"', line, re.IGNORECASE)
            cur_logo = m_logo.group(1).strip() if m_logo and m_logo.group(1).strip() else None

            m_cat = re.search(r'group-title="([^"]*)"', line, re.IGNORECASE)
            cat_val = m_cat.group(1).strip() if m_cat else ""
            cur_cat = cat_val if cat_val else default_category

            m_id = re.search(r'tvg-id="([^"]*)"', line, re.IGNORECASE)
            cur_id = m_id.group(1).strip() if m_id else ""

            comma = line.rfind(",")
            cur_name = line[comma + 1 :].strip() if comma != -1 else "Channel"
        elif line.startswith("#EXTVLCOPT:"):
            opt = line[len("#EXTVLCOPT:") :].strip()
            if "=" in opt:
                k, v = opt.split("=", 1)
                kl = k.strip().lower()
                if kl == "http-user-agent":
                    cur_headers["User-Agent"] = v.strip()
                elif kl == "http-referrer":
                    cur_headers["Referer"] = v.strip()
                elif kl == "http-origin":
                    cur_headers["Origin"] = v.strip()
        elif line.startswith("#EXTHTTP:"):
            try:
                obj = json.loads(line[len("#EXTHTTP:") :].strip())
                if isinstance(obj, dict):
                    for k, v in obj.items():
                        if isinstance(v, str) and v.strip():
                            if k.lower() == "cookie":
                                cur_cookie = v.strip()
                            cur_headers[k] = v.strip()
            except Exception:
                pass
        elif line.startswith("#KODIPROP:"):
            prop = line[len("#KODIPROP:") :].strip()
            if "license_key=" in prop:
                val = prop.split("license_key=", 1)[1].strip()
                kid, key = _parse_license_key_value(val)
                if key:
                    cur_key_id = kid
                    cur_key = key
        elif line.startswith("http://") or line.startswith("https://"):
            url, pipe_hdrs = _parse_pipe_headers(line)
            if "[geo-blocked]" in cur_name.lower():
                cur_name = ""
                cur_logo = None
                cur_cat = default_category
                cur_id = ""
                cur_headers = {}
                cur_key_id = None
                cur_key = None
                cur_cookie = None
                continue
            if url.startswith("https://cdns.jp-primehome.com:8000"):
                url = url.replace("https://", "http://", 1)
            merged_hdrs = dict(cur_headers)
            merged_hdrs.update(pipe_hdrs)
            if cur_cookie and "Cookie" not in merged_hdrs:
                merged_hdrs["Cookie"] = cur_cookie
            lower_u = url.lower()
            if ("sonyliv" in lower_u or "slivcdn.com" in lower_u) and "Referer" not in merged_hdrs:
                merged_hdrs["Referer"] = "https://www.sonyliv.com/"
                merged_hdrs["Origin"] = "https://www.sonyliv.com"

            ch_id = cur_id or f"{default_category}_{len(channels)}_{cur_name}"
            channels.append(
                LiveChannel(
                    id=ch_id,
                    name=cur_name or "Channel",
                    stream_url=url,
                    category=cur_cat or default_category,
                    logo=cur_logo,
                    is_jiotv=is_jiotv or ("jio.com" in lower_u) or ("bpk-tv" in lower_u),
                    key_id=cur_key_id,
                    key=cur_key,
                    cookie=cur_cookie,
                    headers=merged_hdrs,
                )
            )
            cur_name = ""
            cur_logo = None
            cur_cat = default_category
            cur_id = ""
            cur_headers = {}
            cur_key_id = None
            cur_key = None
            cur_cookie = None

    return channels


@dataclass
class _ProxySession:
    upstream_url: str
    headers: dict[str, str]
    hdnea_token: str | None
    resolved_base_url: str | None = None


class _ThreadingHTTPServer(socketserver.ThreadingMixIn, http.server.HTTPServer):
    daemon_threads = True
    allow_reuse_address = True


class LiveTvProxy:
    """Local 127.0.0.1 DoH + header/token-injecting HTTP proxy for mpv/VLC Live TV playback."""

    def __init__(self) -> None:
        self._lock = threading.Lock()
        self._sessions: OrderedDict[str, _ProxySession] = OrderedDict()
        self._counter = 0
        self._server: _ThreadingHTTPServer | None = None
        self._port = 0

    def ensure_started(self) -> int:
        with self._lock:
            if self._server is not None:
                return self._port
            proxy_ref = self

            class Handler(http.server.BaseHTTPRequestHandler):
                protocol_version = "HTTP/1.1"

                def log_message(self, _fmt: str, *_args) -> None:
                    return

                def do_HEAD(self) -> None:
                    self._handle("HEAD")

                def do_GET(self) -> None:
                    self._handle("GET")

                def _handle(self, method: str) -> None:
                    parsed = urllib.parse.urlsplit(self.path)
                    parts = parsed.path.strip("/").split("/", 2)
                    if len(parts) < 2 or parts[0] != "s":
                        self.send_error(404)
                        return
                    sid = parts[1]
                    sess = proxy_ref.get_session(sid)
                    if sess is None:
                        self.send_error(404)
                        return

                    qs = urllib.parse.parse_qs(parsed.query, keep_blank_values=True)
                    rest = parts[2] if len(parts) == 3 else ""
                    is_entry = False

                    if "u" in qs and qs["u"]:
                        target_url = qs["u"][0]
                    elif rest.startswith("b64/"):
                        sub = rest[4:]
                        if "/" in sub:
                            b64_part, rel_part = sub.split("/", 1)
                        else:
                            b64_part, rel_part = sub, ""
                        try:
                            base_dir = _b64url_decode(b64_part)
                        except Exception:
                            self.send_error(400, "Invalid base64 route")
                            return
                        target_url = urllib.parse.urljoin(base_dir, rel_part)
                        if parsed.query:
                            sep = "&" if "?" in target_url else "?"
                            target_url = f"{target_url}{sep}{parsed.query}"
                    elif rest.startswith("rel/"):
                        rel_part = rest[4:]
                        base = sess.resolved_base_url or sess.upstream_url
                        target_url = urllib.parse.urljoin(base, rel_part)
                        if parsed.query:
                            sep = "&" if "?" in target_url else "?"
                            target_url = f"{target_url}{sep}{parsed.query}"
                    elif rest and rest not in ("manifest.m3u8", "manifest.mpd", "stream"):
                        base = sess.resolved_base_url or sess.upstream_url
                        target_url = urllib.parse.urljoin(base, rest)
                        if parsed.query:
                            sep = "&" if "?" in target_url else "?"
                            target_url = f"{target_url}{sep}{parsed.query}"
                    else:
                        target_url = sess.upstream_url
                        is_entry = True

                    target_url = _append_hdnea(target_url, sess.hdnea_token)

                    req_hdrs = dict(sess.headers)
                    rng = self.headers.get("Range")
                    if rng:
                        req_hdrs["Range"] = rng

                    try:
                        status, resp_hdrs, resp, close_fn, final_url = open_via_doh(
                            target_url,
                            headers=req_hdrs,
                            timeout=14.0,
                            max_redirects=5,
                            method=method,
                        )
                    except Exception as exc:
                        self.send_error(502, f"Upstream fetch failed: {exc}")
                        return

                    if is_entry and final_url:
                        sess.resolved_base_url = final_url

                    try:
                        ctype = ""
                        cenc = ""
                        for k, v in resp_hdrs.items():
                            kl = k.lower()
                            if kl == "content-type":
                                ctype = v
                            elif kl == "content-encoding":
                                cenc = v.lower()
                        lower_ct = ctype.lower()
                        lower_final = final_url.lower().split("?", 1)[0]
                        is_hls = "mpegurl" in lower_ct or lower_final.endswith(".m3u8")
                        is_dash = "dash+xml" in lower_ct or lower_final.endswith(".mpd")

                        # For extensionless entry URLs, sniff the first chunk if Content-Type is generic.
                        peek_body: bytes | None = None
                        if method == "GET" and status == 200 and not (is_hls or is_dash) and is_entry:
                            if not lower_ct or "text/" in lower_ct or "xml" in lower_ct or "octet-stream" in lower_ct:
                                raw_all = resp.read(2 * 1024 * 1024)
                                if "gzip" in cenc or (len(raw_all) >= 2 and raw_all[0] == 0x1F and raw_all[1] == 0x8B):
                                    try:
                                        raw_all = gzip.decompress(raw_all)
                                    except Exception:
                                        pass
                                head_str = raw_all[:256].decode("utf-8", errors="ignore").lstrip()
                                if head_str.startswith("#EXTM3U"):
                                    is_hls = True
                                    peek_body = raw_all
                                elif "<MPD" in head_str or "<mpd" in head_str:
                                    is_dash = True
                                    peek_body = raw_all
                                else:
                                    peek_body = raw_all

                        if method == "GET" and status == 200 and (is_hls or is_dash):
                            raw_body = peek_body if peek_body is not None else resp.read()
                            if peek_body is None and (
                                "gzip" in cenc or (len(raw_body) >= 2 and raw_body[0] == 0x1F and raw_body[1] == 0x8B)
                            ):
                                try:
                                    raw_body = gzip.decompress(raw_body)
                                except Exception:
                                    pass
                            text = raw_body.decode("utf-8", errors="ignore")
                            if is_hls:
                                rewritten = proxy_ref.rewrite_m3u8(sid, final_url, text, sess.hdnea_token)
                            else:
                                rewritten = proxy_ref.rewrite_mpd(sid, final_url, text, sess.hdnea_token)
                            out_bytes = rewritten.encode("utf-8")
                            self.send_response(200)
                            self.send_header(
                                "Content-Type",
                                ctype or ("application/vnd.apple.mpegurl" if is_hls else "application/dash+xml"),
                            )
                            self.send_header("Content-Length", str(len(out_bytes)))
                            self.send_header("Connection", "close")
                            self.end_headers()
                            self.wfile.write(out_bytes)
                            return

                        self.send_response(status)
                        for k, v in resp_hdrs.items():
                            kl = k.lower()
                            if kl in (
                                "transfer-encoding",
                                "connection",
                                "keep-alive",
                                "content-encoding",
                            ):
                                continue
                            if peek_body is not None and kl == "content-length":
                                continue
                            self.send_header(k, v)
                        self.send_header("Connection", "close")
                        self.end_headers()
                        if method == "HEAD":
                            return
                        if peek_body is not None:
                            self.wfile.write(peek_body)
                        while True:
                            chunk = resp.read(65536)
                            if not chunk:
                                break
                            self.wfile.write(chunk)
                    except (BrokenPipeError, ConnectionResetError):
                        pass
                    except Exception:
                        pass
                    finally:
                        close_fn()

            srv = _ThreadingHTTPServer(("127.0.0.1", 0), Handler)
            self._server = srv
            self._port = int(srv.server_address[1])
            threading.Thread(
                target=srv.serve_forever,
                kwargs={"poll_interval": 0.5},
                daemon=True,
                name="mb-livetv-proxy",
            ).start()
            return self._port

    def register(
        self,
        upstream_url: str,
        headers: dict[str, str],
        hdnea_token: str | None,
    ) -> str:
        port = self.ensure_started()
        with self._lock:
            self._counter += 1
            sid = str(self._counter)
            self._sessions[sid] = _ProxySession(
                upstream_url=upstream_url,
                headers=dict(headers),
                hdnea_token=hdnea_token,
            )
            while len(self._sessions) > 16:
                self._sessions.popitem(last=False)

        lower_path = urllib.parse.urlsplit(upstream_url).path.lower()
        if lower_path.endswith(".mpd"):
            suffix = "manifest.mpd"
        elif lower_path.endswith(".m3u8"):
            suffix = "manifest.m3u8"
        else:
            suffix = "stream"
        return f"http://127.0.0.1:{port}/s/{sid}/{suffix}"

    def get_session(self, sid: str) -> _ProxySession | None:
        with self._lock:
            return self._sessions.get(sid)

    def _proxify_url(self, sid: str, base_url: str, ref: str, hdnea_token: str | None) -> str:
        abs_url = _append_hdnea(urllib.parse.urljoin(base_url, ref), hdnea_token)
        # Preserve media extension in the proxy path so FFmpeg 6+ allowed_extensions never rejects it.
        path_only = urllib.parse.urlsplit(abs_url).path
        m = _SAFE_EXT_RE.search(path_only)
        ext = m.group(0).lower() if m else ".ts"
        q = urllib.parse.urlencode({"u": abs_url})
        return f"http://127.0.0.1:{self._port}/s/{sid}/seg{ext}?{q}"

    def _proxify_base_dir(self, sid: str, base_dir: str) -> str:
        if not base_dir.endswith("/"):
            base_dir = base_dir + "/"
        return f"http://127.0.0.1:{self._port}/s/{sid}/b64/{_b64url_encode(base_dir)}/"

    def rewrite_m3u8(self, sid: str, base_url: str, text: str, hdnea_token: str | None) -> str:
        out_lines: list[str] = []
        for raw in text.splitlines():
            s = raw.strip()
            if not s:
                out_lines.append(raw)
            elif s.startswith("#"):
                if 'URI="' in raw:
                    out_lines.append(
                        _M3U8_URI_ATTR_RE.sub(
                            lambda m: f'URI="{self._proxify_url(sid, base_url, m.group(1), hdnea_token)}"',
                            raw,
                        )
                    )
                else:
                    out_lines.append(raw)
            else:
                out_lines.append(self._proxify_url(sid, base_url, s, hdnea_token))
        return "\n".join(out_lines) + "\n"

    def rewrite_mpd(self, sid: str, base_url: str, text: str, hdnea_token: str | None) -> str:
        # Preserve DASH template placeholders ($Number$, $Time$, $RepresentationID$) by routing
        # via /s/{sid}/b64/{b64_dir}/<filename> instead of URL-encoding into ?u=...
        found_baseurl = False

        def repl_baseurl(m: re.Match[str]) -> str:
            nonlocal found_baseurl
            found_baseurl = True
            raw_val = m.group(2).strip()
            abs_base = urllib.parse.urljoin(base_url, raw_val)
            return f"{m.group(1)}{self._proxify_base_dir(sid, abs_base)}{m.group(3)}"

        rewritten = _MPD_BASEURL_RE.sub(repl_baseurl, text)

        def repl_attr(m: re.Match[str]) -> str:
            abs_u = m.group(2).strip()
            if "$" in abs_u:
                # Split directory and template filename so $Number$/$Time$ remain intact.
                parsed = urllib.parse.urlsplit(abs_u)
                dir_url = _url_dir(abs_u)
                fname = (parsed.path or "").rsplit("/", 1)[-1]
                if parsed.query:
                    fname = f"{fname}?{parsed.query}"
                return f"{m.group(1)}{self._proxify_base_dir(sid, dir_url)}{fname}{m.group(3)}"
            return f"{m.group(1)}{self._proxify_url(sid, base_url, abs_u, hdnea_token)}{m.group(3)}"

        rewritten = _MPD_ATTR_URL_RE.sub(repl_attr, rewritten)

        if not found_baseurl:
            # Inject a root <BaseURL> pointing at our proxy's b64 route for the redirected CDN dir.
            root_base = self._proxify_base_dir(sid, _url_dir(base_url))
            rewritten = _MPD_OPEN_TAG_RE.sub(
                lambda m: f"{m.group(1)}\n  <BaseURL>{root_base}</BaseURL>",
                rewritten,
                count=1,
            )
        return rewritten

    def shutdown(self) -> None:
        with self._lock:
            srv = self._server
            self._server = None
            self._sessions.clear()
        if srv is not None:
            try:
                srv.shutdown()
                srv.server_close()
            except Exception:
                pass

class LiveTvRepository:
    """Fetches and caches Live TV sources, dynamic JioTV tokens, and logos with Cloudflare DoH."""

    def __init__(self, cache_dir: Path, data_dir: Path) -> None:
        self.cache_dir = cache_dir / "livetv"
        self.logo_dir = self.cache_dir / "logos"
        self.cache_dir.mkdir(parents=True, exist_ok=True)
        self.logo_dir.mkdir(parents=True, exist_ok=True)
        self.fav_path = data_dir / "livetv_favorites.json"

        self._jio_cookie_lock = threading.Lock()
        self._jio_cookie: str | None = None
        self._jio_cookie_ts: float = 0.0
        self._fallback_keys_lock = threading.Lock()
        self._fallback_keys: dict[str, tuple[str, str]] | None = None

    def logo_cache_path(self, url: str) -> Path:
        digest = hashlib.sha1(url.encode("utf-8", errors="ignore")).hexdigest()
        return self.logo_dir / f"{digest}.png"

    def get_active_dynamic_jio_cookie(self, force: bool = False) -> str | None:
        """Ports LiveTvScreen.kt getActiveDynamicJioCookie() with 15-min caching + zio.m3u fallback."""
        now = time.monotonic()
        with self._jio_cookie_lock:
            if not force and self._jio_cookie and (now - self._jio_cookie_ts) < JIO_COOKIE_TTL_SEC:
                return self._jio_cookie

        token: str | None = None
        ms = int(time.time() * 1000)
        try:
            raw = fetch_text(
                f"https://allinonereborn2.online/jstrweb2/cookies.json?t={ms}",
                headers={"User-Agent": "Mozilla/5.0"},
                timeout=6.0,
                prefer_doh=True,
            )
            items = json.loads(raw)
            if isinstance(items, list):
                for item in items:
                    if isinstance(item, dict):
                        tok = _extract_hdnea_token(str(item.get("cookie") or ""))
                        if tok:
                            token = tok
                            break
        except Exception:
            pass

        if not token:
            try:
                zio = fetch_text(
                    f"https://raw.githubusercontent.com/sportlive18/sportlink-update/main/zio.m3u?t={int(time.time())}",
                    timeout=8.0,
                    prefer_doh=True,
                )
                tok = _extract_hdnea_token(zio)
                if tok:
                    token = tok
            except Exception:
                pass

        with self._jio_cookie_lock:
            if token:
                self._jio_cookie = token
                self._jio_cookie_ts = now
            return self._jio_cookie

    def prepare_playback(
        self, ch: LiveChannel, proxy: LiveTvProxy
    ) -> tuple[str, list[tuple[str, str]], tuple[str, str] | None]:
        """Resolve fresh JioTV/SonyLIV tokens, proper User-Agent/Cookie headers, and local DoH proxy URL."""
        url = ch.stream_url.strip()
        lower_u = url.lower()
        is_jio_cdn = ch.is_jiotv or ("jio.com" in lower_u) or ("bpk-tv" in lower_u)
        is_sony = ("slivcdn.com" in lower_u) or ("sonyliv" in lower_u) or (ch.category.lower() in ("sony", "sonyliv"))

        headers: dict[str, str] = dict(ch.headers)
        has_ua = any(k.lower() == "user-agent" for k in headers)
        if not has_ua:
            if is_jio_cdn:
                headers["User-Agent"] = JIO_USER_AGENT
            elif is_sony:
                headers["User-Agent"] = SONY_USER_AGENT
            else:
                headers["User-Agent"] = DEFAULT_UA

        hdnea_token = _extract_hdnea_token(url) or _extract_hdnea_token(ch.cookie or "")
        if not hdnea_token:
            for k, v in headers.items():
                if k.lower() == "cookie":
                    hdnea_token = _extract_hdnea_token(v)
                    if hdnea_token:
                        break

        if is_jio_cdn:
            # Refresh live JioTV token if missing OR expired (cached playlists often hold expired __hdnea__!)
            if not hdnea_token or _is_hdnea_expired(hdnea_token):
                fresh = self.get_active_dynamic_jio_cookie(force=_is_hdnea_expired(hdnea_token))
                if fresh:
                    hdnea_token = fresh
            if hdnea_token:
                url = _replace_hdnea(url, hdnea_token)
                headers["Cookie"] = f"__hdnea__={hdnea_token}"

        if is_sony:
            headers.setdefault("Referer", "https://www.sonyliv.com/")
            headers.setdefault("Origin", "https://www.sonyliv.com")
            if "hdnea=" in url and not any(k.lower() == "cookie" for k in headers):
                s_tok = url.split("hdnea=", 1)[1].split("&", 1)[0].strip()
                if s_tok:
                    headers["Cookie"] = f"hdnea={s_tok}"

        clearkey: tuple[str, str] | None = None
        if ch.key:
            norm_key = _normalize_clearkey_hex(ch.key)
            if norm_key:
                clearkey = (ch.key_id or "", norm_key)
        if clearkey is None and is_jio_cdn:
            clearkey = self._lookup_fallback_clearkey(ch.id)

        # Route JioTV, SonyLIV, ClearKey, or header/token-bearing streams through the local DoH proxy
        # so mpv bypasses ISP DNS blocks and appends __hdnea__ to every DASH/HLS segment.
        needs_proxy = (
            is_jio_cdn
            or is_sony
            or bool(hdnea_token)
            or bool(clearkey)
            or bool(headers.get("Cookie"))
            or bool(headers.get("Referer"))
            or ".workers.dev" in lower_u
            or ".pages.dev" in lower_u
        )
        if needs_proxy:
            proxied_url = proxy.register(url, headers, hdnea_token)
            return proxied_url, [], clearkey

        return url, list(headers.items()), clearkey

    def _lookup_fallback_clearkey(self, channel_id: str) -> tuple[str, str] | None:
        """Ports MovieBox-Tv fallback ClearKey DB (jjtvxweb.pages.dev/jstr4web.json)."""
        if not channel_id:
            return None
        with self._fallback_keys_lock:
            keys_map = self._fallback_keys
        if keys_map is None:
            loaded: dict[str, tuple[str, str]] = {}
            try:
                raw = fetch_text("https://jjtvxweb.pages.dev/jstr4web.json", timeout=6.0, prefer_doh=True)
                items = json.loads(raw)
                if isinstance(items, list):
                    for it in items:
                        if not isinstance(it, dict):
                            continue
                        cid = str(it.get("id") or "").strip()
                        if not cid:
                            continue
                        kid = _normalize_clearkey_hex(str(it.get("keyId") or ""))
                        key = _normalize_clearkey_hex(str(it.get("key") or ""))
                        if not key and isinstance(it.get("keys"), list):
                            for pair in it["keys"]:
                                if isinstance(pair, dict):
                                    kid = _normalize_clearkey_hex(str(pair.get("keyId") or ""))
                                    key = _normalize_clearkey_hex(str(pair.get("key") or ""))
                                    if key:
                                        break
                        if key:
                            loaded[cid] = (kid or "", key)
            except Exception:
                pass
            with self._fallback_keys_lock:
                self._fallback_keys = loaded
                keys_map = loaded
        return keys_map.get(channel_id)

    def load_favorites(self) -> set[str]:
        try:
            if self.fav_path.is_file():
                raw = json.loads(self.fav_path.read_text(encoding="utf-8"))
                if isinstance(raw, list):
                    return {str(x) for x in raw}
        except Exception:
            pass
        return set()

    def save_favorites(self, favs: set[str]) -> None:
        try:
            self.fav_path.parent.mkdir(parents=True, exist_ok=True)
            tmp = self.fav_path.with_suffix(".json.tmp")
            tmp.write_text(json.dumps(sorted(favs), indent=2), encoding="utf-8")
            os.replace(tmp, self.fav_path)
        except Exception:
            pass

    def _cache_file(self, key: str) -> Path:
        safe = re.sub(r"[^a-zA-Z0-9_-]", "_", key.lower())
        return self.cache_dir / f"channels_cache_{safe}.json"

    def load_cached(self, key: str) -> list[LiveChannel] | None:
        f = self._cache_file(key)
        if not f.is_file():
            return None
        if time.time() - f.stat().st_mtime > CACHE_EXPIRY_SEC:
            return None
        try:
            raw = json.loads(f.read_text(encoding="utf-8"))
            return [LiveChannel(**item) for item in raw if isinstance(item, dict) and item.get("stream_url")]
        except Exception:
            return None

    def save_cached(self, key: str, channels: list[LiveChannel]) -> None:
        if not channels:
            return
        try:
            f = self._cache_file(key)
            tmp = f.with_suffix(".json.tmp")
            tmp.write_text(json.dumps([asdict(c) for c in channels]), encoding="utf-8")
            os.replace(tmp, f)
        except Exception:
            pass

    def load_region(self, code: str, force_refresh: bool = False) -> list[LiveChannel]:
        if not force_refresh:
            cached = self.load_cached(code)
            if cached:
                return cached

        channels = self._fetch_india_all() if code == "IN_ALL" else []
        if channels:
            self.save_cached(code, channels)
        return channels

    def _safe_m3u(self, url: str, cat: str, is_jiotv: bool = False) -> list[LiveChannel]:
        try:
            txt = fetch_text(url, timeout=8.0, prefer_doh=True)
            if "#EXTM3U" in txt or "#EXTINF" in txt:
                return parse_m3u(txt, default_category=cat, is_jiotv=is_jiotv)
        except Exception:
            pass
        return []

    def _fetch_first_working_m3u(self, urls: list[str], cat: str, is_jiotv: bool = False) -> list[LiveChannel]:
        for u in urls:
            res = self._safe_m3u(u, cat, is_jiotv=is_jiotv)
            if res:
                return res
        return []

    def _fetch_manish_worker(self) -> list[LiveChannel]:
        now = int(time.time() * 1000)
        try:
            raw = json.loads(
                fetch_text(
                    f"https://jiotv-api.manishjaiswal.workers.dev/?t={now}",
                    timeout=8.0,
                    prefer_doh=True,
                )
            )
            items = raw if isinstance(raw, list) else raw.get("channels", []) if isinstance(raw, dict) else []
            out: list[LiveChannel] = []
            for it in items:
                if not isinstance(it, dict):
                    continue
                url = str(it.get("url") or "").strip()
                name = str(it.get("name") or "").strip()
                if not url or not name:
                    continue
                cookie = str(it.get("cookie") or "").strip() or None
                hdrs = {"Cookie": cookie} if cookie else {}
                raw_kid = str(it.get("keyId") or "").strip() or None
                raw_key = str(it.get("key") or "").strip() or None
                if raw_kid and ":" in raw_kid and not raw_key:
                    kid, key = _parse_license_key_value(raw_kid)
                else:
                    kid = _normalize_clearkey_hex(raw_kid) or raw_kid
                    key = _normalize_clearkey_hex(raw_key)
                out.append(
                    LiveChannel(
                        id=str(it.get("id") or f"jio_{len(out)}"),
                        name=name,
                        stream_url=url,
                        category=str(it.get("category") or it.get("cat") or "JioTV"),
                        logo=str(it.get("logo") or "").strip() or None,
                        is_jiotv=True,
                        key_id=kid,
                        key=key,
                        cookie=cookie,
                        headers=hdrs,
                    )
                )
            return out
        except Exception:
            return []

    def _fetch_jiotv_primary(self, ts: int) -> list[LiveChannel]:
        # Match MovieBox-Tv: try primary worker M3U first, fall back to Manish worker & zio.m3u only if empty.
        chs = self._fetch_first_working_m3u(
            [
                "https://tghub.lindahicks827.workers.dev/",
                "https://master.ranasufyan5205007.workers.dev/jiotvplus.m3u?token=jiotvplus",
                "https://master.ranasufyan5205007.workers.dev/jiotv.m3u?token=jiotv",
                f"https://still-haze-50d5.lindahicks827.workers.dev/playlist.m3u?t={ts}",
            ],
            "JioTV",
            is_jiotv=True,
        )
        if not chs:
            chs = self._fetch_manish_worker()
        if not chs:
            chs = self._safe_m3u(
                f"https://raw.githubusercontent.com/sportlive18/sportlink-update/main/zio.m3u?t={ts}",
                "JioTV",
                True,
            )
        return chs

    def _fetch_fancode_live(self, ts: int) -> list[LiveChannel]:
        # Match MovieBox-Tv: filter out upcoming/finished/ended FanCode placeholders.
        dead_words = ("upcoming", "finished", "ended", "completed", "not started", "starts at", "starts in")
        chs = self._fetch_first_working_m3u(
            [
                "https://fancodeyash.mehengipadegi.workers.dev/",
                f"https://raw.githubusercontent.com/sayanpal514-hue/FANCODE-AUTO-UPDATED-PLAYLIST/main/fancode.m3u?t={ts}",
                f"https://raw.githubusercontent.com/drmlive/fancode-live-events/refs/heads/main/fancode.m3u?t={ts}",
            ],
            "FanCode",
        )
        out: list[LiveChannel] = []
        for ch in chs:
            label = f"{ch.name} {ch.category}".lower()
            if any(w in label for w in dead_words):
                continue
            ch.category = "FanCode"
            ch.is_jiotv = False
            out.append(ch)
        return out

    def _fetch_india_all(self) -> list[LiveChannel]:
        ts = int(time.time())
        tasks: list[Callable[[], list[LiveChannel]]] = [
            lambda: self._fetch_jiotv_primary(ts),
            lambda: self._fetch_fancode_live(ts),
            lambda: self._safe_m3u(
                f"https://raw.githubusercontent.com/sportlive18/Sonyliv-Playlist-Autoupdate/main/sony.m3u?t={ts}",
                "SonyLIV",
            ),
            lambda: self._safe_m3u(
                f"https://raw.githubusercontent.com/alexandermail371/cricfytv/refs/heads/main/sunxt.m3u?t={ts}",
                "SunXT",
            ),
            lambda: self._safe_m3u(
                "https://raw.githubusercontent.com/srhady/willow-event/refs/heads/main/live_sports.m3u",
                "Sports",
            ),
            lambda: self._safe_m3u(
                "https://raw.githubusercontent.com/srhady/willow-event/refs/heads/main/primevideo_sports.m3u",
                "Sports",
            ),
            lambda: self._safe_m3u(
                "https://raw.githubusercontent.com/abusaeeidx/CricHd-playlists-Auto-Update-permanent/refs/heads/main/ALL.m3u",
                "Sports",
            ),
            lambda: self._safe_m3u(
                "https://raw.githubusercontent.com/alex4528y/m3u/refs/heads/main/dishtv.m3u",
                "DishTV",
            ),
            lambda: self._fetch_first_working_m3u(
                [
                    "https://playlists-by-playztv.pages.dev/wavesno.m3u",
                    "https://raw.githubusercontent.com/alex4528y/m3u/refs/heads/main/waves.m3u",
                ],
                "Waves",
            ),
            lambda: self._safe_m3u("https://playlists-by-playztv.pages.dev/dangalp.m3u", "Waves"),
            lambda: self._safe_m3u("https://raw.githubusercontent.com/himanshu-temp/m3u/main/lgtv.m3u", "LG TV"),
            lambda: self._safe_m3u("https://iptv-org.github.io/iptv/languages/hin.m3u", "Hindi IPTV"),
            lambda: self._safe_m3u("https://iptv-org.github.io/iptv/countries/in.m3u", "India IPTV"),
        ]
        return self._run_parallel(tasks)

    @staticmethod
    def _run_parallel(tasks: list[Callable[[], list[LiveChannel]]]) -> list[LiveChannel]:
        merged: list[LiveChannel] = []
        seen_urls: set[str] = set()
        with ThreadPoolExecutor(max_workers=6, thread_name_prefix="mb-livetv") as pool:
            futs = [pool.submit(fn) for fn in tasks]
            for fut in as_completed(futs):
                try:
                    for ch in fut.result():
                        base_u = re.sub(r"[?&]__hdnea__=[^&]*", "", ch.stream_url)
                        if base_u not in seen_urls:
                            seen_urls.add(base_u)
                            merged.append(ch)
                except Exception:
                    pass
        return merged


class LiveTvWindow(Gtk.Window):
    """Fast dark GTK3 Live TV browser with fixed-height TreeView, local DoH proxy, and cached logos."""

    def __init__(
        self,
        parent: Gtk.Window,
        cache_dir: Path,
        data_dir: Path,
        player: PlayerBridge,
        show_toast: Callable[[str], None],
    ) -> None:
        super().__init__(title="MovieBox Live TV")
        self.set_transient_for(parent)
        self.set_default_size(1120, 680)
        self.get_style_context().add_class("mb-livetv")

        self.repo = LiveTvRepository(cache_dir, data_dir)
        self.proxy = LiveTvProxy()
        self.player = player
        self.show_toast = show_toast

        self._all_channels: list[LiveChannel] = []
        self._search_index: list[tuple[str, str]] = []
        self._filtered: list[LiveChannel] = []
        self._favorites: set[str] = self.repo.load_favorites()
        self._selected_category = "All"
        self._current_region = "IN_ALL"

        self._logo_cache: OrderedDict[str, GdkPixbuf.Pixbuf | None] = OrderedDict()
        self._badge_cache: dict[tuple[str, int], GdkPixbuf.Pixbuf | None] = {}
        self._logo_pending: set[str] = set()
        self._url_to_rows: dict[str, list[int]] = {}
        self._logo_timer = 0
        self._search_timer = 0
        self._closed = False
        self._logo_pool = ThreadPoolExecutor(max_workers=4, thread_name_prefix="mb-tv-logo")

        self._build_ui()
        self.connect("key-press-event", self._on_key_press)
        self.connect("destroy", self._on_destroy)
        self._load_region_async("IN_ALL")

    def _build_ui(self) -> None:
        root = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=0)
        self.add(root)

        # ===== Modern Top Header Bar =====
        header = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=10)
        header.get_style_context().add_class("mb-tv-header")
        root.pack_start(header, False, False, 0)

        title_box = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        title = Gtk.Label(label="🇮🇳  India Live TV")
        title.get_style_context().add_class("mb-heading")
        title_box.pack_start(title, False, False, 0)

        self.count_badge = Gtk.Label(label="—")
        self.count_badge.get_style_context().add_class("mb-badge")
        self.count_badge.set_valign(Gtk.Align.CENTER)
        title_box.pack_start(self.count_badge, False, False, 0)
        header.pack_start(title_box, False, False, 4)

        self.search_entry = Gtk.SearchEntry()
        self.search_entry.set_placeholder_text("Search channels or categories…  (Ctrl+F)")
        self.search_entry.get_style_context().add_class("mb-entry")
        self.search_entry.set_hexpand(True)
        self.search_entry.connect("search-changed", self._on_search_changed)
        header.pack_start(self.search_entry, True, True, 8)

        btn_custom = Gtk.Button(label="＋ Load M3U")
        btn_custom.get_style_context().add_class("mb-btn")
        btn_custom.set_tooltip_text("Load a custom M3U URL or local playlist file")
        btn_custom.connect("clicked", lambda *_: self._load_custom_m3u_dialog())
        header.pack_start(btn_custom, False, False, 0)

        btn_refresh = Gtk.Button(label="↻ Refresh")
        btn_refresh.get_style_context().add_class("mb-btn")
        btn_refresh.set_tooltip_text("Refresh channel lists (R)")
        btn_refresh.connect("clicked", lambda *_: self._load_region_async(self._current_region, force=True))
        header.pack_start(btn_refresh, False, False, 0)

        btn_player = Gtk.Button(label=f"▶ {self.player.active_player_label()}")
        btn_player.get_style_context().add_class("mb-btn")
        btn_player.set_tooltip_text("Switch video player")
        btn_player.connect(
            "clicked",
            lambda *_: (
                self.player.pick_player(),
                btn_player.set_label(f"▶ {self.player.active_player_label()}"),
            ),
        )
        self._btn_player = btn_player
        header.pack_start(btn_player, False, False, 0)

        # ===== Main Split: Styled Categories Sidebar + Channel Grid =====
        paned = Gtk.Paned(orientation=Gtk.Orientation.HORIZONTAL)
        paned.set_position(235)
        root.pack_start(paned, True, True, 0)

        # Sidebar
        sidebar = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
        sidebar.get_style_context().add_class("mb-tv-sidebar")

        cat_hdr = Gtk.Label(label="CATEGORIES")
        cat_hdr.set_xalign(0.0)
        cat_hdr.set_margin_start(10)
        cat_hdr.set_margin_top(4)
        cat_hdr.set_margin_bottom(4)
        cat_hdr.get_style_context().add_class("mb-section-title")
        sidebar.pack_start(cat_hdr, False, False, 0)

        cat_sc = Gtk.ScrolledWindow()
        cat_sc.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.AUTOMATIC)
        self.cat_list = Gtk.ListBox()
        self.cat_list.set_selection_mode(Gtk.SelectionMode.SINGLE)
        self.cat_list.connect("row-selected", self._on_category_selected)
        cat_sc.add(self.cat_list)
        sidebar.pack_start(cat_sc, True, True, 0)
        paned.pack1(sidebar, False, False)

        # Channel List Area (fixed-height mode = O(1) layout for thousands of rows)
        content_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=0)
        content_box.get_style_context().add_class("mb-tv-content")

        ch_sc = Gtk.ScrolledWindow()
        ch_sc.set_policy(Gtk.PolicyType.AUTOMATIC, Gtk.PolicyType.AUTOMATIC)

        # Columns: 0=idx, 1=star, 2=logo_pixbuf, 3=name_markup, 4=category, 5=url
        self.store = Gtk.ListStore(int, str, GdkPixbuf.Pixbuf, str, str, str)
        self.tree = Gtk.TreeView(model=self.store)
        self.tree.set_headers_visible(True)
        self.tree.set_enable_search(False)
        self.tree.set_grid_lines(Gtk.TreeViewGridLines.HORIZONTAL)
        self.tree.set_fixed_height_mode(True)
        self.tree.connect("row-activated", self._on_channel_activated)
        self.tree.connect("button-press-event", self._on_tree_button_press)

        # ★ Favorite column
        star_rend = Gtk.CellRendererText()
        star_rend.set_property("xalign", 0.5)
        star_rend.set_property("yalign", 0.5)
        star_col = Gtk.TreeViewColumn("★", star_rend, markup=1)
        star_col.set_sizing(Gtk.TreeViewColumnSizing.FIXED)
        star_col.set_fixed_width(42)
        star_col.set_alignment(0.5)
        self._star_col = star_col
        self.tree.append_column(star_col)

        # Logo column (54x36 rounded tile)
        logo_rend = Gtk.CellRendererPixbuf()
        logo_rend.set_fixed_size(LOGO_W + 8, LOGO_H + 8)
        logo_rend.set_property("xalign", 0.5)
        logo_rend.set_property("yalign", 0.5)
        logo_col = Gtk.TreeViewColumn("LOGO", logo_rend, pixbuf=2)
        logo_col.set_sizing(Gtk.TreeViewColumnSizing.FIXED)
        logo_col.set_fixed_width(LOGO_W + 18)
        logo_col.set_alignment(0.5)
        self.tree.append_column(logo_col)

        # Channel Name column
        name_rend = Gtk.CellRendererText()
        name_rend.set_property("ellipsize", Pango.EllipsizeMode.END)
        name_rend.set_property("ypad", 8)
        name_rend.set_property("xpad", 6)
        name_col = Gtk.TreeViewColumn("CHANNEL", name_rend, markup=3)
        name_col.set_sizing(Gtk.TreeViewColumnSizing.FIXED)
        name_col.set_expand(True)
        name_col.set_resizable(True)
        name_col.set_fixed_width(460)
        name_col.set_min_width(240)
        self.tree.append_column(name_col)

        # Category column
        cat_rend = Gtk.CellRendererText()
        cat_rend.set_property("ellipsize", Pango.EllipsizeMode.END)
        cat_rend.set_property("ypad", 8)
        cat_rend.set_property("xpad", 8)
        cat_rend.set_property("foreground", "#A0A8C5")
        cat_col = Gtk.TreeViewColumn("CATEGORY", cat_rend, text=4)
        cat_col.set_sizing(Gtk.TreeViewColumnSizing.FIXED)
        cat_col.set_resizable(True)
        cat_col.set_fixed_width(180)
        cat_col.set_min_width(120)
        self.tree.append_column(cat_col)

        ch_sc.add(self.tree)
        adj = ch_sc.get_vadjustment()
        adj.connect("value-changed", self._schedule_logos)
        adj.connect("changed", self._schedule_logos)
        content_box.pack_start(ch_sc, True, True, 0)
        paned.pack2(content_box, True, False)

        # ===== Footer Status & Action Bar =====
        footer = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=10)
        footer.get_style_context().add_class("mb-tv-footer")
        root.pack_start(footer, False, False, 0)

        self.status_lbl = Gtk.Label(label="Loading Live TV channels…")
        self.status_lbl.set_xalign(0.0)
        self.status_lbl.set_ellipsize(Pango.EllipsizeMode.END)
        self.status_lbl.get_style_context().add_class("mb-muted")
        footer.pack_start(self.status_lbl, True, True, 0)

        hints = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=5)
        for key, desc in [("Enter", "Play"), ("F", "Fav"), ("Ctrl+F", "Search")]:
            k_lbl = Gtk.Label(label=key)
            k_lbl.get_style_context().add_class("mb-kbd")
            d_lbl = Gtk.Label(label=desc)
            d_lbl.get_style_context().add_class("mb-muted")
            hints.pack_start(k_lbl, False, False, 0)
            hints.pack_start(d_lbl, False, False, 4)
        footer.pack_start(hints, False, False, 8)

        btn_fav = Gtk.Button(label="★ Favorite")
        btn_fav.get_style_context().add_class("mb-btn")
        btn_fav.connect("clicked", lambda *_: self._toggle_selected_favorite())
        footer.pack_start(btn_fav, False, False, 0)

        btn_play = Gtk.Button(label="▶  Play Channel")
        btn_play.get_style_context().add_class("mb-btn-accent")
        btn_play.connect("clicked", lambda *_: self._play_selected())
        footer.pack_start(btn_play, False, False, 0)

    def _badge_for(self, name: str) -> GdkPixbuf.Pixbuf | None:
        key = (_channel_initials(name), _badge_color_idx(name))
        if key not in self._badge_cache:
            self._badge_cache[key] = _render_monogram_badge(key[0], key[1])
        return self._badge_cache[key]

    def _load_region_async(self, code: str, force: bool = False) -> None:
        self.status_lbl.set_text("Fetching India Live TV playlists (with Cloudflare DoH)…")

        def worker() -> None:
            channels = self.repo.load_region(code, force_refresh=force)
            GLib.idle_add(self._on_channels_loaded, code, channels)

        threading.Thread(target=worker, daemon=True, name="mb-tv-load").start()

    def _on_channels_loaded(self, code: str, channels: list[LiveChannel]) -> bool:
        if self._closed or (code != self._current_region and code != "CUSTOM"):
            return False
        self._all_channels = channels
        self._search_index = [(c.name.lower(), c.category.lower()) for c in channels]
        self.count_badge.set_text(f"{len(channels):,}")
        self._selected_category = "All"
        self._rebuild_categories()
        self._apply_filters()
        self.status_lbl.set_text(
            f"Loaded {len(channels):,} channels — double-click or press Enter to play in {self.player.active_player_label()}"
        )
        return False

    def _rebuild_categories(self) -> None:
        for child in self.cat_list.get_children():
            self.cat_list.remove(child)

        counts: dict[str, int] = {}
        for ch in self._all_channels:
            counts[ch.category] = counts.get(ch.category, 0) + 1

        fav_count = sum(1 for c in self._all_channels if c.stream_url in self._favorites)
        items: list[tuple[str, str, int]] = [
            ("All", "All Channels", len(self._all_channels)),
            ("★ Favorites", "★ Favorites", fav_count),
        ]
        for cat, cnt in sorted(counts.items(), key=lambda kv: (-kv[1], kv[0].lower())):
            items.append((cat, cat, cnt))

        target_row = None
        for cat_key, display_name, cnt in items:
            row = Gtk.ListBoxRow()
            row._cat_name = cat_key  # type: ignore[attr-defined]
            hbox = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=6)
            hbox.set_margin_top(6)
            hbox.set_margin_bottom(6)
            hbox.set_margin_start(10)
            hbox.set_margin_end(8)

            lbl = Gtk.Label(label=display_name)
            lbl.set_xalign(0.0)
            lbl.set_ellipsize(Pango.EllipsizeMode.END)
            hbox.pack_start(lbl, True, True, 0)

            cnt_lbl = Gtk.Label(label=str(cnt))
            cnt_lbl.get_style_context().add_class("mb-cat-count")
            cnt_lbl.set_valign(Gtk.Align.CENTER)
            hbox.pack_end(cnt_lbl, False, False, 0)

            row.add(hbox)
            self.cat_list.add(row)
            if cat_key == self._selected_category:
                target_row = row

        self.cat_list.show_all()
        if target_row is None:
            target_row = self.cat_list.get_row_at_index(0)
        if target_row is not None:
            self.cat_list.select_row(target_row)

    def _on_category_selected(self, _lb: Gtk.ListBox, row: Gtk.ListBoxRow | None) -> None:
        if row is None:
            return
        cat = getattr(row, "_cat_name", "All")
        if cat != self._selected_category or not self._filtered:
            self._selected_category = cat
            self._apply_filters()

    def _on_search_changed(self, *_args) -> None:
        if self._search_timer:
            GLib.source_remove(self._search_timer)
        self._search_timer = GLib.timeout_add(150, self._flush_search)

    def _flush_search(self) -> bool:
        self._search_timer = 0
        if not self._closed:
            self._apply_filters()
        return False

    @staticmethod
    def _star_markup(is_fav: bool) -> str:
        if is_fav:
            return '<span foreground="#F9E2AF" size="large">★</span>'
        return '<span foreground="#585B70" size="large">☆</span>'

    @staticmethod
    def _name_markup(ch: LiveChannel) -> str:
        safe_name = GLib.markup_escape_text(ch.name)
        return f'<span weight="semibold">{safe_name}</span>'

    def _apply_filters(self) -> None:
        q = self.search_entry.get_text().strip().lower()
        cat = self._selected_category
        self._filtered = []
        self._url_to_rows = {}

        # Detach model while repopulating so GTK doesn't fire thousands of per-row layout signals.
        self.tree.set_model(None)
        self.store.clear()

        favs = self._favorites
        logo_cache = self._logo_cache
        append = self.store.append
        star_yes = self._star_markup(True)
        star_no = self._star_markup(False)

        for i, ch in enumerate(self._all_channels):
            if cat == "★ Favorites" and ch.stream_url not in favs:
                continue
            elif cat not in ("All", "★ Favorites") and ch.category != cat:
                continue
            if q:
                n_low, c_low = self._search_index[i]
                if q not in n_low and q not in c_low:
                    continue

            idx = len(self._filtered)
            self._filtered.append(ch)
            is_fav = ch.stream_url in favs
            logo_url = ch.logo or ""
            pixbuf = logo_cache.get(logo_url) if logo_url else None
            if pixbuf is None:
                pixbuf = self._badge_for(ch.name)
            if logo_url:
                self._url_to_rows.setdefault(logo_url, []).append(idx)

            append([idx, star_yes if is_fav else star_no, pixbuf, self._name_markup(ch), ch.category, ch.stream_url])

        self.tree.set_model(self.store)
        self._schedule_logos()
        self.status_lbl.set_text(
            f"Showing {len(self._filtered):,} of {len(self._all_channels):,} channels"
        )

    def _schedule_logos(self, *_args) -> None:
        if not self._logo_timer and not self._closed:
            self._logo_timer = GLib.timeout_add(120, self._load_visible_logos)

    def _load_visible_logos(self) -> bool:
        self._logo_timer = 0
        if self._closed or self.tree.get_model() is None:
            return False
        visible = self.tree.get_visible_range()
        if not visible:
            return False
        first, last = (p.get_indices()[0] for p in visible)
        end = min(len(self._filtered), last + 6)
        for ch in self._filtered[max(0, first - 2) : end]:
            url = (ch.logo or "").strip()
            if not url.startswith(("http://", "https://")):
                continue
            if url in self._logo_cache:
                self._logo_cache.move_to_end(url)
                self._apply_logo(url)
            elif url not in self._logo_pending and not is_host_recently_dead(url):
                self._logo_pending.add(url)
                self._logo_pool.submit(self._fetch_logo, url)
        return False

    def _fetch_logo(self, url: str) -> None:
        """Fetch raw logo bytes off-thread; decode & Cairo-frame on the GTK main thread for X11/GDK safety."""
        cache_file = self.repo.logo_cache_path(url)
        try:
            if cache_file.is_file() and (time.time() - cache_file.stat().st_mtime) < LOGO_CACHE_TTL_SEC:
                GLib.idle_add(self._on_logo_bytes_ready, url, None, cache_file)
                return
            data = fetch_bytes(
                url,
                headers={"Accept": "image/webp,image/png,image/jpeg,image/*,*/*;q=0.8"},
                timeout=4.0,
            )
            GLib.idle_add(self._on_logo_bytes_ready, url, data, cache_file)
        except Exception:
            mark_host_dead(url, ttl=60.0)
            GLib.idle_add(self._on_logo_ready, url, None)

    def _on_logo_bytes_ready(self, url: str, data: bytes | None, cache_file: Path) -> bool:
        if self._closed:
            return False
        pixbuf: GdkPixbuf.Pixbuf | None = None
        try:
            if data is None:
                pixbuf = GdkPixbuf.Pixbuf.new_from_file(str(cache_file))
            else:
                loader = GdkPixbuf.PixbufLoader()
                loader.connect("size-prepared", self._fit_logo)
                try:
                    loader.write(data)
                finally:
                    loader.close()
                raw_pb = loader.get_pixbuf()
                if raw_pb is not None:
                    pixbuf = _frame_logo_pixbuf(raw_pb)
                    try:
                        pixbuf.savev(str(cache_file), "png", [], [])
                    except Exception:
                        pass
        except Exception:
            pixbuf = None
        return self._on_logo_ready(url, pixbuf)

    @staticmethod
    def _fit_logo(loader: GdkPixbuf.PixbufLoader, width: int, height: int) -> None:
        if width <= 0 or height <= 0:
            return
        max_w, max_h = (LOGO_W - 10) * 2, (LOGO_H - 8) * 2
        scale = min(max_w / width, max_h / height, 1.0)
        loader.set_size(max(1, int(width * scale)), max(1, int(height * scale)))

    def _on_logo_ready(self, url: str, pixbuf: GdkPixbuf.Pixbuf | None) -> bool:
        if not self._closed:
            self._logo_pending.discard(url)
            self._logo_cache[url] = pixbuf
            self._logo_cache.move_to_end(url)
            while len(self._logo_cache) > MAX_LOGO_MEM_CACHE:
                self._logo_cache.popitem(last=False)
            if pixbuf is not None:
                self._apply_logo(url)
        return False

    def _apply_logo(self, url: str) -> None:
        pixbuf = self._logo_cache.get(url)
        if pixbuf is None:
            return
        rows = self._url_to_rows.get(url)
        if not rows:
            return
        for row_idx in rows:
            if row_idx < len(self.store):
                itr = self.store.get_iter(Gtk.TreePath.new_from_indices([row_idx]))
                if itr is not None:
                    self.store.set_value(itr, 2, pixbuf)

    def _selected_channel(self) -> LiveChannel | None:
        sel = self.tree.get_selection()
        model, itr = sel.get_selected()
        if itr is None:
            return None
        idx = model[itr][0]
        if 0 <= idx < len(self._filtered):
            return self._filtered[idx]
        return None

    def _on_tree_button_press(self, tree: Gtk.TreeView, event: Gdk.EventButton) -> bool:
        if event.button == 1 and event.type == Gdk.EventType.BUTTON_PRESS:
            info = tree.get_path_at_pos(int(event.x), int(event.y))
            if info is not None:
                path, col, _cx, _cy = info
                if col is self._star_col:
                    self._toggle_favorite_at_path(path)
                    return True
        return False

    def _on_channel_activated(self, _tree, _path, _col) -> None:
        self._play_selected()

    def _play_selected(self) -> None:
        ch = self._selected_channel()
        if ch is None:
            return
        self.status_lbl.set_text(f"Preparing {ch.name} (DoH + token)…")

        def worker() -> None:
            try:
                play_url, hdrs, clearkey = self.repo.prepare_playback(ch, self.proxy)
                GLib.idle_add(self._launch_prepared_channel, ch.name, play_url, hdrs, clearkey)
            except Exception as exc:
                GLib.idle_add(self.status_lbl.set_text, f"Failed to prepare {ch.name}: {exc}")

        threading.Thread(target=worker, daemon=True, name="mb-tv-play").start()

    def _launch_prepared_channel(
        self,
        name: str,
        play_url: str,
        hdrs: list[tuple[str, str]],
        clearkey: tuple[str, str] | None,
    ) -> bool:
        if self._closed:
            return False
        self.status_lbl.set_text(f"Launching {name} in {self.player.active_player_label()}…")
        self.player.open_video(
            url=play_url,
            headers=hdrs,
            title=f"Live TV: {name}",
            clearkey=clearkey,
            is_live=True,
        )
        return False

    def _toggle_favorite_at_path(self, path: Gtk.TreePath) -> None:
        itr = self.store.get_iter(path)
        if itr is None:
            return
        idx = self.store.get_value(itr, 0)
        if not (0 <= idx < len(self._filtered)):
            return
        ch = self._filtered[idx]
        if ch.stream_url in self._favorites:
            self._favorites.remove(ch.stream_url)
            is_fav = False
        else:
            self._favorites.add(ch.stream_url)
            is_fav = True
        self.repo.save_favorites(self._favorites)

        if self._selected_category == "★ Favorites" and not is_fav:
            self._apply_filters()
        else:
            self.store.set_value(itr, 1, self._star_markup(is_fav))
        self._rebuild_fav_count()

    def _rebuild_fav_count(self) -> None:
        fav_count = sum(1 for c in self._all_channels if c.stream_url in self._favorites)
        row = self.cat_list.get_row_at_index(1)
        if row is not None:
            hbox = row.get_child()
            if isinstance(hbox, Gtk.Box):
                children = hbox.get_children()
                if len(children) >= 2 and isinstance(children[1], Gtk.Label):
                    children[1].set_text(str(fav_count))

    def _toggle_selected_favorite(self) -> None:
        sel = self.tree.get_selection()
        _model, itr = sel.get_selected()
        if itr is None:
            return
        path = self.store.get_path(itr)
        if path is not None:
            self._toggle_favorite_at_path(path)

    def _on_key_press(self, _win: Gtk.Window, event: Gdk.EventKey) -> bool:
        ctrl = bool(event.state & Gdk.ModifierType.CONTROL_MASK)
        if ctrl and event.keyval in (Gdk.KEY_f, Gdk.KEY_F):
            self.search_entry.grab_focus()
            return True
        if event.keyval == Gdk.KEY_Escape:
            if self.search_entry.has_focus() and self.search_entry.get_text():
                self.search_entry.set_text("")
                return True
            self.close()
            return True
        if not self.search_entry.has_focus():
            if event.keyval in (Gdk.KEY_f, Gdk.KEY_F):
                self._toggle_selected_favorite()
                return True
            if event.keyval in (Gdk.KEY_r, Gdk.KEY_R):
                self._load_region_async(self._current_region, force=True)
                return True
        return False

    def _load_custom_m3u_dialog(self) -> None:
        dlg = Gtk.Dialog(
            title="Load Custom M3U URL or File",
            transient_for=self,
            flags=Gtk.DialogFlags.MODAL | Gtk.DialogFlags.DESTROY_WITH_PARENT,
        )
        dlg.get_style_context().add_class("mb-dialog")
        dlg.set_default_size(500, 150)
        box = dlg.get_content_area()
        box.set_spacing(10)
        box.set_border_width(16)

        lbl = Gtk.Label(label="Enter an M3U / M3U8 playlist URL or choose a local file:")
        lbl.set_xalign(0.0)
        lbl.get_style_context().add_class("mb-muted")
        box.pack_start(lbl, False, False, 0)

        entry = Gtk.Entry()
        entry.set_placeholder_text("https://...m3u  or  /path/to/playlist.m3u")
        entry.get_style_context().add_class("mb-entry")
        box.pack_start(entry, False, False, 0)

        dlg.add_button("Browse File…", Gtk.ResponseType.APPLY)
        dlg.add_button("Cancel", Gtk.ResponseType.CANCEL)
        dlg.add_button("Load", Gtk.ResponseType.OK)
        dlg.show_all()

        resp = dlg.run()
        val = entry.get_text().strip()
        dlg.destroy()

        if resp == Gtk.ResponseType.APPLY:
            fc = Gtk.FileChooserDialog(
                title="Select M3U Playlist",
                transient_for=self,
                action=Gtk.FileChooserAction.OPEN,
            )
            fc.add_buttons(Gtk.STOCK_CANCEL, Gtk.ResponseType.CANCEL, "Open", Gtk.ResponseType.OK)
            if fc.run() == Gtk.ResponseType.OK and fc.get_filename():
                val = fc.get_filename()
                resp = Gtk.ResponseType.OK
            fc.destroy()

        if resp != Gtk.ResponseType.OK or not val:
            return

        self.status_lbl.set_text(f"Loading custom playlist: {val}…")

        def worker() -> None:
            try:
                p = Path(val).expanduser()
                if p.is_file():
                    txt = p.read_text(encoding="utf-8", errors="ignore")
                else:
                    txt = fetch_text(val, timeout=15.0, prefer_doh=True)
                chs = parse_m3u(txt, default_category="Custom M3U")
                GLib.idle_add(self._on_channels_loaded, "CUSTOM", chs)
            except Exception as exc:
                GLib.idle_add(self.status_lbl.set_text, f"Failed to load M3U: {exc}")

        threading.Thread(target=worker, daemon=True, name="mb-tv-custom").start()

    def _on_destroy(self, *_args) -> None:
        self._closed = True
        if self._logo_timer:
            GLib.source_remove(self._logo_timer)
            self._logo_timer = 0
        if self._search_timer:
            GLib.source_remove(self._search_timer)
            self._search_timer = 0
        self.proxy.shutdown()
        self._logo_pool.shutdown(wait=False, cancel_futures=True)
