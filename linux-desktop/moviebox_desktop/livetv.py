"""Modern dark GTK3 Live TV browser with multi-country selector, AnyFilm TV, IN_GEO,
local DoH/token proxy, ClearKey DRM support, fast fixed-height list, and cached logos."""

from __future__ import annotations

import base64
import gzip
import hashlib
import html
import http.server
import json
import math
import os
import re
import socketserver
import ssl
import threading
import time
import urllib.parse
from collections import OrderedDict
from concurrent.futures import ThreadPoolExecutor, as_completed
from dataclasses import asdict, dataclass, field, fields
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

from .clearkey import (
    HAS_CRYPTOGRAPHY,
    Fmp4CencDecryptor,
    normalize_hex_key,
    parse_clearkey_map,
    primary_clearkey_pair,
)
from .doh import (
    DEFAULT_UA,
    fetch_bytes,
    fetch_text,
    get_doh_config,
    get_doh_provider,
    is_host_recently_dead,
    mark_host_dead,
    merge_cookie_headers,
    open_via_doh,
)
from .geo import DEFAULT_LIVETV_REGION, auto_detect_livetv_region
from .player import PlayerBridge
from .prefs import Prefs

# 30-min cache for IN_GEO (signed tokens), 6-hour cache for AF / worldwide iptv-org countries
IN_GEO_CACHE_EXPIRY_SEC = 30 * 60
GLOBAL_CACHE_EXPIRY_SEC = 6 * 60 * 60
COUNTRIES_CACHE_TTL_SEC = 24 * 3600
LOGO_W = 54
LOGO_H = 36
LOGO_CACHE_TTL_SEC = 7 * 24 * 3600
MAX_LOGO_MEM_CACHE = 200
JIO_COOKIE_TTL_SEC = 15 * 60
WORKER_CACHE_TTL_SEC = 10 * 60

JIO_USER_AGENT = "PlayTV/7.1.5 (Linux;Android 8.1.0) ExoPlayerLib/2.11.7"
SONY_USER_AGENT = (
    "Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 "
    "(KHTML, like Gecko) Chrome/126.0.0.0 Mobile Safari/537.36"
)

_KIDS_KEYWORDS = (
    "cartoon",
    "pogo",
    "hungama",
    "disney",
    "nick",
    "sonic",
    "animax",
    "power kids",
    "gubbare",
)
_DEAD_EVENT_WORDS = (
    "upcoming",
    "finished",
    "ended",
    "completed",
    "not started",
    "starts at",
    "starts in",
)

_M3U8_URI_ATTR_RE = re.compile(r'URI="([^"]+)"')
_MPD_BASEURL_RE = re.compile(r"(<BaseURL[^>]*>)([^<]+)(</BaseURL>)", re.IGNORECASE)
_MPD_OPEN_TAG_RE = re.compile(r"(<MPD\b[^>]*>)", re.IGNORECASE)
_MPD_ATTR_URL_RE = re.compile(r'(\b(?:media|initialization|sourceURL)=["\'])(https?://[^"\']+)(["\'])', re.IGNORECASE)
_MPD_LOCATION_RE = re.compile(r"(<Location[^>]*>)([^<]+)(</Location>)", re.IGNORECASE)
_MPD_CP_BLOCK_RE = re.compile(r"<ContentProtection\b[^>]*>.*?</ContentProtection>", re.IGNORECASE | re.DOTALL)
_MPD_CP_SELF_RE = re.compile(r"<ContentProtection\b[^>]*/\s*>", re.IGNORECASE)
_MPD_DYNAMIC_RE = re.compile(r'\btype\s*=\s*["\']dynamic["\']', re.IGNORECASE)
_MPD_SUGG_DELAY_RE = re.compile(r'(\bsuggestedPresentationDelay\s*=\s*["\'])([^"\']+)(["\'])', re.IGNORECASE)
_ISO_DUR_RE = re.compile(r"^PT(?:(\d+(?:\.\d+)?)H)?(?:(\d+(?:\.\d+)?)M)?(?:(\d+(?:\.\d+)?)S)?$", re.IGNORECASE)
MAX_PROXY_SEG_BYTES = 16 * 1024 * 1024
_HDNEA_EXP_RE = re.compile(r"(?:^|~)exp=(\d+)")
_SAFE_EXT_RE = re.compile(r"\.(m3u8|m3u|mpd|ts|m4s|m4a|m4v|mp4|aac|key|vtt|cmfv|cmfa|webm|mkv)$", re.IGNORECASE)
_CID_RE = re.compile(r"cid=([a-zA-Z0-9_-]+)")
_NON_ALNUM_RE = re.compile(r"[^a-z0-9]")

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


def _norm_name(name: str) -> str:
    return _NON_ALNUM_RE.sub("", (name or "").lower())


def _is_kids_channel(name: str, category: str = "") -> bool:
    low_n = (name or "").lower()
    low_c = (category or "").lower()
    if low_c == "kids" or "kid" in low_c:
        return True
    return any(kw in low_n for kw in _KIDS_KEYWORDS)


def _rewrite_special_stream_url(url: str) -> str:
    """Rewrite Japanese TV relay URLs (jp-primehome :8000) to live active streaming edge."""
    if "cid=" in url and ("jp-primehome" in url or ":8000" in url):
        m = _CID_RE.search(url)
        if m and m.group(1):
            cid = m.group(1)
            return f"http://103.255.250.188:5002/{cid}.m3u8?channel=zhongying&gid={cid}&token=guoziyun"
    elif url.startswith("https://cdns.jp-primehome.com:8000"):
        return url.replace("https://", "http://", 1)
    return url


def get_sony_channel_logo(name: str) -> str:
    """Port of LiveTvScreen.kt getSonyChannelLogo() fallback icons."""
    n = (name or "").lower()
    if "set hd" in n:
        return "https://jiotv.catchup.cdn.jio.com/dare_images/images/Sony_HD.png"
    if "sab" in n:
        return "https://jiotv.catchup.cdn.jio.com/dare_images/images/SonySAB.png"
    if "marathi" in n:
        return "https://jiotv.catchup.cdn.jio.com/dare_images/images/SonyMarathi.png"
    if "pal" in n:
        return "https://jiotv.catchup.cdn.jio.com/dare_images/images/SonyPAL.png"
    if "aath" in n:
        return "https://jiotv.catchup.cdn.jio.com/dare_images/images/SonyAATH.png"
    if "yay" in n:
        return "https://jiotv.catchup.cdn.jio.com/dare_images/images/SonyYAYHin.png"
    if "max 2" in n or "max2" in n:
        return "https://jiotv.catchup.cdn.jio.com/dare_images/images/SonyMAX2.png"
    if "max" in n:
        return "https://jiotv.catchup.cdn.jio.com/dare_images/images/SonyMAX.png"
    if "wah" in n:
        return "https://jiotv.catchup.cdn.jio.com/dare_images/images/SonyWAH.png"
    if "pix" in n:
        return "https://jiotv.catchup.cdn.jio.com/dare_images/images/SonyPIX.png"
    if "ten 1" in n:
        return "https://jiotvimages.cdn.jio.com/dare_images/images/Ten_HD.png"
    if "ten 2" in n:
        return "https://jiotvimages.cdn.jio.com/dare_images/images/Ten2_HD.png"
    if "ten 3" in n:
        return "https://jiotvimages.cdn.jio.com/dare_images/images/Ten3_HD.png"
    if "ten 4" in n:
        return "https://jiotv.catchup.cdn.jio.com/dare_images/images/SonyLivSports4Kan.png"
    if "ten 5" in n:
        return "https://jiotv.catchup.cdn.jio.com/dare_images/images/SonyLIV_Sports_5.png"
    if "bbc" in n or "earth" in n:
        return "https://jiotv.catchup.cdn.jio.com/dare_images/images/SonyBBCEarthEng.png"
    return "https://jiotv.catchup.cdn.jio.com/dare_images/images/Sony_HD.png"


def _logo_referer_for_url(logo_url: str) -> str:
    """Matches LiveTvScreen.kt ChannelLogoImage() domain-specific Referer headers."""
    low = logo_url.lower()
    if "lyngsat" in low:
        return "https://www.lyngsat.com/"
    if "wikimedia" in low:
        return "https://commons.wikimedia.org/"
    if "wikia" in low or "fandom" in low:
        return "https://www.fandom.com/"
    return "https://google.com/"


def _extract_hdnea_token(text: str) -> str | None:
    if not text or "error code" in text.lower():
        return None
    if "__hdnea__=" in text:
        tok = (
            text.split("__hdnea__=", 1)[1]
            .split("&", 1)[0]
            .split(";", 1)[0]
            .split('"', 1)[0]
            .split("}", 1)[0]
            .split(" ", 1)[0]
            .strip()
        )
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
        if sw <= max_w and sh <= max_h:
            scaled = src
            nw, nh = sw, sh
        else:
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


@dataclass(frozen=True)
class CountryItem:
    name: str
    code: str
    flag: str = "🌐"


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
    is_direct_worker: bool = False
    headers: dict[str, str] = field(default_factory=dict)
    keys_map: dict[str, str] = field(default_factory=dict)
    license_url: str | None = None


_LIVE_CHANNEL_FIELDS = {f.name for f in fields(LiveChannel)}


def _parse_kv_headers(raw_hdr: str) -> dict[str, str]:
    hdrs: dict[str, str] = {}
    for chunk in raw_hdr.split("|"):
        for pair in chunk.split("&"):
            if "=" in pair:
                k, v = pair.split("=", 1)
                k = urllib.parse.unquote(k).strip()
                v = urllib.parse.unquote(v).strip()
                if k and v:
                    hdrs[k] = v
    return hdrs


def _parse_pipe_headers(raw_line: str) -> tuple[str, dict[str, str]]:
    if "|" not in raw_line:
        return raw_line.strip(), {}
    url, raw_hdr = raw_line.split("|", 1)
    return url.strip(), _parse_kv_headers(raw_hdr)


def _apply_extvlcopt(line: str, cur_headers: dict[str, str]) -> None:
    opt = line[len("#EXTVLCOPT:") :].strip()
    if "=" not in opt:
        return
    k, v = opt.split("=", 1)
    kl = k.strip().lower()
    v = v.strip()
    if not v:
        return
    if kl == "http-user-agent":
        cur_headers["User-Agent"] = v
    elif kl in ("http-referrer", "http-referer"):
        cur_headers["Referer"] = v
    elif kl == "http-origin":
        cur_headers["Origin"] = v
    elif kl == "http-cookie":
        cur_headers["Cookie"] = v


def _apply_kodiprop(
    line: str,
    cur_keys: dict[str, str],
    cur_headers: dict[str, str],
) -> tuple[str | None, str | None]:
    """Parse #KODIPROP directives for ClearKey keys/URLs and stream/manifest headers.
    Returns (license_url_or_None, cookie_or_None)."""
    prop = line[len("#KODIPROP:") :].strip()
    lic_url: str | None = None
    cookie_val: str | None = None
    if "license_key=" in prop:
        val = prop.split("license_key=", 1)[1].strip()
        if val.startswith(("http://", "https://")):
            lic_url = val.split("|", 1)[0].strip()
        else:
            cur_keys.update(parse_clearkey_map(val))
    elif "stream_headers=" in prop or "manifest_headers=" in prop:
        raw_hdr = prop.split("=", 1)[1].strip()
        parsed_h = _parse_kv_headers(raw_hdr)
        for hk, hv in parsed_h.items():
            cur_headers[hk] = hv
            if hk.lower() == "cookie":
                cookie_val = hv
    return lic_url, cookie_val


def parse_m3u(content: str, default_category: str = "General", is_jiotv: bool = False) -> list[LiveChannel]:
    """Parses standard M3U/M3U8, #EXTVLCOPT, #EXTHTTP, #KODIPROP ClearKey, and pipe-header streams."""
    channels: list[LiveChannel] = []
    cur_name = ""
    cur_logo: str | None = None
    cur_cat = default_category
    cur_id = ""
    cur_headers: dict[str, str] = {}
    cur_keys: dict[str, str] = {}
    cur_cookie: str | None = None
    cur_license_url: str | None = None

    for raw in content.splitlines():
        line = raw.strip()
        if not line:
            continue
        if line.startswith("#EXTINF:"):
            # Only reset if a previous #EXTINF had no stream URL; preserve pre-EXTINF #KODIPROP/#EXTVLCOPT
            if cur_name:
                cur_headers = {}
                cur_keys = {}
                cur_cookie = None
                cur_license_url = None

            m_logo = re.search(r'tvg-logo="([^"]*)"', line, re.IGNORECASE)
            cur_logo = m_logo.group(1).strip() if m_logo and m_logo.group(1).strip() else None

            m_cat = re.search(r'group-title="([^"]*)"', line, re.IGNORECASE)
            raw_cat = m_cat.group(1).strip() if m_cat else ""
            first_cat = raw_cat.split(";", 1)[0].strip() if raw_cat else ""
            cur_cat = first_cat if first_cat else default_category

            m_id = re.search(r'tvg-id="([^"]*)"', line, re.IGNORECASE)
            cur_id = m_id.group(1).strip() if m_id else ""

            comma = line.rfind(",")
            cur_name = line[comma + 1 :].strip() if comma != -1 else "Channel"
        elif line.startswith("#EXTVLCOPT:"):
            _apply_extvlcopt(line, cur_headers)
            if "Cookie" in cur_headers and not cur_cookie:
                cur_cookie = cur_headers["Cookie"]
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
            lic_u, c_val = _apply_kodiprop(line, cur_keys, cur_headers)
            if lic_u:
                cur_license_url = lic_u
            if c_val and not cur_cookie:
                cur_cookie = c_val
        elif "__hdnea__=" in line and not line.startswith(("http://", "https://")):
            tok = _extract_hdnea_token(line)
            if tok and not cur_cookie:
                cur_cookie = tok
        elif line.startswith("http://") or line.startswith("https://"):
            url, pipe_hdrs = _parse_pipe_headers(line)
            if "[geo-blocked]" in cur_name.lower():
                cur_name = ""
                cur_logo = None
                cur_cat = default_category
                cur_id = ""
                cur_headers = {}
                cur_keys = {}
                cur_cookie = None
                continue
            url = _rewrite_special_stream_url(url)
            merged_hdrs = dict(cur_headers)
            merged_hdrs.update(pipe_hdrs)
            if cur_cookie and "Cookie" not in merged_hdrs:
                merged_hdrs["Cookie"] = (
                    cur_cookie if "=" in cur_cookie else f"__hdnea__={cur_cookie}"
                )
            lower_u = url.lower()
            if ("sonyliv" in lower_u or "slivcdn.com" in lower_u) and "Referer" not in merged_hdrs:
                merged_hdrs["Referer"] = "https://www.sonyliv.com/"
                merged_hdrs["Origin"] = "https://www.sonyliv.com"

            pair = primary_clearkey_pair(cur_keys)
            ch_id = cur_id or f"{default_category}_{len(channels)}_{cur_name}"
            channels.append(
                LiveChannel(
                    id=ch_id,
                    name=cur_name or "Channel",
                    stream_url=url,
                    category=cur_cat or default_category,
                    logo=cur_logo,
                    is_jiotv=is_jiotv or ("jio.com" in lower_u) or ("bpk-tv" in lower_u),
                    key_id=pair[0] if pair else None,
                    key=pair[1] if pair else None,
                    cookie=cur_cookie,
                    is_direct_worker=is_jiotv,
                    headers=merged_hdrs,
                    keys_map=dict(cur_keys),
                    license_url=cur_license_url,
                )
            )
            cur_name = ""
            cur_logo = None
            cur_cat = default_category
            cur_id = ""
            cur_headers = {}
            cur_keys = {}
            cur_cookie = None
            cur_license_url = None

    return channels


def parse_jio_m3u(content: str, default_category: str = "General", is_jiotv: bool = True) -> list[LiveChannel]:
    """Port of LiveTvScreen.kt parseJioM3uChannels() with Kids tagging, Jio logo fallback & ClearKey."""
    channels: list[LiveChannel] = []
    cur_name = ""
    cur_id = ""
    cur_logo: str | None = None
    cur_group = default_category
    cur_keys: dict[str, str] = {}
    cur_cookie: str | None = None
    cur_headers: dict[str, str] = {}
    cur_license_url: str | None = None

    for raw in content.splitlines():
        line = raw.strip()
        if not line:
            continue
        if line.startswith("#EXTINF:"):
            if cur_name:
                cur_keys = {}
                cur_cookie = None
                cur_headers = {}
                cur_license_url = None
            m_id = re.search(r'tvg-id="([^"]*)"', line, re.IGNORECASE)
            cur_id = m_id.group(1).strip() if m_id else ""

            m_logo = re.search(r'tvg-logo="([^"]*)"', line, re.IGNORECASE)
            cur_logo = m_logo.group(1).strip() if m_logo and m_logo.group(1).strip() else None

            m_grp = re.search(r'group-title="([^"]*)"', line, re.IGNORECASE)
            raw_grp = m_grp.group(1).strip() if m_grp else ""
            first_grp = raw_grp.split(";", 1)[0].strip() if raw_grp else ""
            cur_group = first_grp or default_category

            comma = line.rfind(",")
            cur_name = line[comma + 1 :].strip() if comma != -1 else "Live Channel"
        elif line.startswith("#EXTVLCOPT:"):
            _apply_extvlcopt(line, cur_headers)
            if "Cookie" in cur_headers and not cur_cookie:
                cur_cookie = _extract_hdnea_token(cur_headers["Cookie"]) or cur_headers["Cookie"]
        elif line.startswith("#KODIPROP:"):
            lic_u, c_val = _apply_kodiprop(line, cur_keys, cur_headers)
            if lic_u:
                cur_license_url = lic_u
            if c_val and not cur_cookie:
                cur_cookie = _extract_hdnea_token(c_val) or c_val
        elif line.startswith("#EXTHTTP:"):
            try:
                obj = json.loads(line[len("#EXTHTTP:") :].strip())
                if isinstance(obj, dict):
                    for k, v in obj.items():
                        if isinstance(v, str) and v.strip():
                            if k.lower() == "cookie":
                                cur_cookie = _extract_hdnea_token(v) or v.strip()
                            cur_headers[k] = v.strip()
            except Exception:
                pass
        elif "__hdnea__=" in line and not line.startswith(("http://", "https://")):
            tok = _extract_hdnea_token(line)
            if tok:
                cur_cookie = tok
        elif line.startswith("http://") or line.startswith("https://"):
            if cur_name:
                clean_url, pipe_hdrs = _parse_pipe_headers(line)
                clean_url = _rewrite_special_stream_url(clean_url)
                merged_hdrs = dict(cur_headers)
                merged_hdrs.update(pipe_hdrs)
                if cur_cookie and not any(k.lower() == "cookie" for k in merged_hdrs):
                    merged_hdrs["Cookie"] = (
                        cur_cookie if "=" in cur_cookie else f"__hdnea__={cur_cookie}"
                    )
                clean_group = "Kids" if (is_jiotv and _is_kids_channel(cur_name, cur_group)) else cur_group
                ch_id = cur_id or f"jio-{re.sub(r'[^a-z0-9]', '-', cur_name.lower())}"
                logo = cur_logo
                if not logo and is_jiotv:
                    logo = f"https://jiotv.catchup.cdn.jio.com/dare_images/images/{cur_name.replace(' ', '')}.png"
                pair = primary_clearkey_pair(cur_keys)
                channels.append(
                    LiveChannel(
                        id=ch_id,
                        name=cur_name,
                        stream_url=clean_url,
                        category=clean_group,
                        logo=logo,
                        is_jiotv=is_jiotv,
                        key_id=pair[0] if pair else None,
                        key=pair[1] if pair else None,
                        cookie=cur_cookie,
                        is_direct_worker=is_jiotv,
                        headers=merged_hdrs,
                        keys_map=dict(cur_keys),
                        license_url=cur_license_url,
                    )
                )
            cur_name = ""
            cur_id = ""
            cur_logo = None
            cur_group = default_category
            cur_keys = {}
            cur_cookie = None
            cur_headers = {}
            cur_license_url = None

    seen: set[tuple[str, str]] = set()
    deduped: list[LiveChannel] = []
    for ch in channels:
        key = (ch.id, ch.name)
        if key not in seen:
            seen.add(key)
            deduped.append(ch)
    return deduped


def parse_anyfilm_m3u(content: str, override_category: str | None = None) -> list[LiveChannel]:
    """Port of LiveTvScreen.kt parseAnyFilmTvM3u() preserving pre-EXTINF #KODIPROP/#EXTVLCOPT."""
    channels: list[LiveChannel] = []
    cur_name = ""
    cur_id = ""
    cur_logo: str | None = None
    cur_group = "General"
    cur_keys: dict[str, str] = {}
    cur_headers: dict[str, str] = {}
    cur_license_url: str | None = None

    for raw in content.splitlines():
        line = raw.strip()
        if not line:
            continue
        if line.startswith("#EXTINF:"):
            m_id = re.search(r'tvg-id="([^"]*)"', line, re.IGNORECASE)
            cur_id = m_id.group(1).strip() if m_id else ""
            m_logo = re.search(r'tvg-logo="([^"]*)"', line, re.IGNORECASE)
            cur_logo = m_logo.group(1).strip() if m_logo and m_logo.group(1).strip() else None
            m_grp = re.search(r'group-title="([^"]*)"', line, re.IGNORECASE)
            raw_grp = m_grp.group(1).strip() if m_grp else ""
            first_grp = raw_grp.split(";", 1)[0].strip() if raw_grp else ""
            cur_group = first_grp or "General"
            comma = line.rfind(",")
            cur_name = line[comma + 1 :].strip() if comma != -1 else "Live Channel"
            # Do NOT clear cur_keys or cur_headers here: #KODIPROP / #EXTVLCOPT can precede #EXTINF
        elif line.startswith("#KODIPROP:"):
            lic_u, _c_val = _apply_kodiprop(line, cur_keys, cur_headers)
            if lic_u:
                cur_license_url = lic_u
        elif line.startswith("#EXTVLCOPT:"):
            opt = line[len("#EXTVLCOPT:") :].strip()
            if "=" in opt:
                k, v = opt.split("=", 1)
                kl = k.strip().lower()
                if kl == "http-user-agent":
                    cur_headers["User-Agent"] = v.strip()
                elif kl in ("http-referrer", "http-referer"):
                    cur_headers["Referer"] = v.strip()
                elif kl == "http-origin":
                    cur_headers["Origin"] = v.strip()
                else:
                    cur_headers[k.strip()] = v.strip()
        elif line.startswith("#EXTHTTP:"):
            try:
                obj = json.loads(line[len("#EXTHTTP:") :].strip())
                if isinstance(obj, dict):
                    for k, v in obj.items():
                        if isinstance(v, str) and v.strip():
                            cur_headers[k] = v.strip()
            except Exception:
                pass
        elif line.startswith("http://") or line.startswith("https://"):
            if cur_name:
                stream_url, pipe_hdrs = _parse_pipe_headers(line)
                merged_hdrs = dict(cur_headers)
                merged_hdrs.update(pipe_hdrs)
                stream_url = _rewrite_special_stream_url(stream_url)
                ch_id = (
                    f"af-{cur_id}"
                    if cur_id
                    else f"af-{re.sub(r'[^a-z0-9]', '-', cur_name.lower())}"
                )
                pair = primary_clearkey_pair(cur_keys)
                channels.append(
                    LiveChannel(
                        id=ch_id,
                        name=cur_name,
                        stream_url=stream_url,
                        category=override_category or cur_group,
                        logo=cur_logo,
                        is_jiotv=False,
                        key_id=pair[0] if pair else None,
                        key=pair[1] if pair else None,
                        headers=merged_hdrs,
                        keys_map=dict(cur_keys),
                        license_url=cur_license_url,
                    )
                )
            cur_name = ""
            cur_id = ""
            cur_logo = None
            cur_group = "General"
            cur_keys = {}
            cur_headers = {}
            cur_license_url = None

    seen: set[tuple[str, str]] = set()
    deduped: list[LiveChannel] = []
    for ch in channels:
        key = (ch.id, ch.name)
        if key not in seen:
            seen.add(key)
            deduped.append(ch)
    return deduped


_MPD_DEFAULT_KID_RE = re.compile(
    r'default_kid\s*=\s*["\']([0-9a-fA-F-]{32,36})["\']',
    re.IGNORECASE,
)


def _extract_mpd_kids(mpd_text: str) -> list[str]:
    """Extract normalized 32-hex cenc:default_KID values from an MPD manifest."""
    kids: list[str] = []
    seen: set[str] = set()
    for m in _MPD_DEFAULT_KID_RE.finditer(mpd_text):
        norm = normalize_hex_key(m.group(1))
        if norm and norm not in seen:
            seen.add(norm)
            kids.append(norm)
    return kids


def _xml_escape_url(url: str) -> str:
    return url.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;").replace('"', "&quot;")


def _parse_iso_duration_sec(val: str) -> float | None:
    m = _ISO_DUR_RE.match((val or "").strip())
    if not m:
        return None
    h = float(m.group(1) or 0.0)
    mi = float(m.group(2) or 0.0)
    s = float(m.group(3) or 0.0)
    return h * 3600.0 + mi * 60.0 + s


def _set_header_ci(hdrs: dict[str, str], name: str, value: str) -> None:
    target = name.lower()
    for k in list(hdrs.keys()):
        if k.lower() == target:
            hdrs.pop(k, None)
    hdrs[name] = value


@dataclass
class _ProxySession:
    upstream_url: str
    headers: dict[str, str]
    hdnea_token: str | None
    resolved_base_url: str | None = None
    is_jiotv: bool = False
    refresh_token_fn: Callable[[], str | None] | None = None
    failover_fn: Callable[[str], tuple[str, dict[str, str], str | None, dict[str, str]] | None] | None = None
    decryptor: Fmp4CencDecryptor | None = None
    resolve_kids_fn: Callable[[list[str]], dict[str, str]] | None = None
    lock: threading.Lock = field(default_factory=threading.Lock)


class _ThreadingHTTPServer(socketserver.ThreadingMixIn, http.server.HTTPServer):
    daemon_threads = True
    allow_reuse_address = True


class LiveTvProxy:
    """Local 127.0.0.1 DoH + header/token-injecting + CENC-decrypting HTTP proxy for Live TV."""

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

                    with sess.lock:
                        cur_upstream = sess.upstream_url
                        cur_resolved_base = sess.resolved_base_url or sess.upstream_url
                        cur_token = sess.hdnea_token
                        req_hdrs = dict(sess.headers)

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
                        target_url = urllib.parse.urljoin(cur_resolved_base, rel_part)
                        if parsed.query:
                            sep = "&" if "?" in target_url else "?"
                            target_url = f"{target_url}{sep}{parsed.query}"
                    elif rest and rest not in ("manifest.m3u8", "manifest.mpd", "stream"):
                        target_url = urllib.parse.urljoin(cur_resolved_base, rest)
                        if parsed.query:
                            sep = "&" if "?" in target_url else "?"
                            target_url = f"{target_url}{sep}{parsed.query}"
                    else:
                        target_url = cur_upstream
                        is_entry = True

                    if sess.is_jiotv and cur_token:
                        target_url = _replace_hdnea(target_url, cur_token)
                    else:
                        target_url = _append_hdnea(target_url, cur_token)
                    rng = self.headers.get("Range")
                    if rng:
                        _set_header_ci(req_hdrs, "Range", rng)

                    # Match ExoPlayer's 8-attempt segment retry policy (and 4 attempts on manifest entry)
                    max_attempts = 4 if is_entry else 8
                    retry_delays = (0.35, 0.5, 0.7, 0.9, 1.1, 1.4, 1.8)
                    refreshed_once = False
                    failed_over_once = False
                    verify_ssl = True
                    last_exc: Exception | None = None
                    status = 502
                    resp_hdrs: dict[str, str] = {}
                    final_url = target_url
                    buffered_body: bytes | None = None
                    stream_resp = None
                    stream_close: Callable[[], None] = lambda: None

                    for attempt in range(max_attempts):
                        close_fn: Callable[[], None] = lambda: None
                        try:
                            status, resp_hdrs, resp, close_fn, final_url = open_via_doh(
                                target_url,
                                headers=req_hdrs,
                                timeout=25.0,
                                max_redirects=5,
                                method=method,
                                verify_ssl=verify_ssl,
                            )
                            last_exc = None
                        except ssl.SSLCertVerificationError as exc:
                            last_exc = exc
                            if verify_ssl:
                                # Many third-party IPTV relays use self-signed or expired certs
                                verify_ssl = False
                                continue
                            self.send_error(502, f"Upstream TLS failed: {exc}")
                            return
                        except Exception as exc:
                            last_exc = exc
                            if verify_ssl and "CERTIFICATE_VERIFY_FAILED" in str(exc):
                                verify_ssl = False
                                continue
                            if attempt < max_attempts - 1:
                                time.sleep(retry_delays[min(attempt, len(retry_delays) - 1)])
                                continue
                            self.send_error(502, f"Upstream fetch failed: {exc}")
                            return

                        # 401/403 recovery: Step 1 -> refresh dynamic __hdnea__ token
                        if (
                            status in (401, 403)
                            and sess.is_jiotv
                            and sess.refresh_token_fn is not None
                            and not refreshed_once
                        ):
                            refreshed_once = True
                            try:
                                fresh_tok = sess.refresh_token_fn()
                            except Exception:
                                fresh_tok = None
                            if fresh_tok and fresh_tok != cur_token:
                                close_fn()
                                cur_token = fresh_tok
                                with sess.lock:
                                    sess.hdnea_token = fresh_tok
                                    _set_header_ci(sess.headers, "Cookie", f"__hdnea__={fresh_tok}")
                                    sess.upstream_url = _replace_hdnea(sess.upstream_url, fresh_tok)
                                target_url = _replace_hdnea(target_url, fresh_tok)
                                _set_header_ci(req_hdrs, "Cookie", f"__hdnea__={fresh_tok}")
                                continue

                        # 401/403 recovery: Step 2 -> transparent failover to alternate worker/playlist source
                        if (
                            status in (401, 403)
                            and is_entry
                            and sess.failover_fn is not None
                            and not failed_over_once
                        ):
                            failed_over_once = True
                            try:
                                alt = sess.failover_fn(target_url)
                            except Exception:
                                alt = None
                            if alt is not None:
                                alt_url, alt_hdrs, alt_tok, alt_keys = alt
                                close_fn()
                                with sess.lock:
                                    sess.upstream_url = alt_url
                                    sess.resolved_base_url = None
                                    sess.headers = dict(alt_hdrs)
                                    sess.hdnea_token = alt_tok
                                    if alt_keys and sess.decryptor is not None:
                                        sess.decryptor.add_keys(alt_keys)
                                cur_token = alt_tok
                                target_url = _append_hdnea(alt_url, alt_tok)
                                req_hdrs = dict(alt_hdrs)
                                if rng:
                                    _set_header_ci(req_hdrs, "Range", rng)
                                continue

                        # Retry transient 404 (live-edge segment not yet published) & 408/429/5xx
                        if attempt < max_attempts - 1 and (
                            (status == 404 and not is_entry)
                            or status in (408, 429, 500, 502, 503, 504)
                        ):
                            close_fn()
                            time.sleep(retry_delays[min(attempt, len(retry_delays) - 1)])
                            continue

                        # Determine whether to buffer completely (manifests & bounded media segments)
                        ctype = ""
                        cenc = ""
                        clen_val = -1
                        for k, v in resp_hdrs.items():
                            kl = k.lower()
                            if kl == "content-type":
                                ctype = v
                            elif kl == "content-encoding":
                                cenc = v.lower()
                            elif kl == "content-length":
                                try:
                                    clen_val = int(v.strip())
                                except ValueError:
                                    clen_val = -1

                        lower_ct = ctype.lower()
                        lower_final = final_url.lower().split("?", 1)[0]
                        is_explicit_manifest = (
                            "mpegurl" in lower_ct
                            or "dash+xml" in lower_ct
                            or lower_final.endswith((".m3u8", ".mpd"))
                        )
                        is_known_seg_ext = lower_final.endswith(
                            (".m4s", ".m4v", ".m4a", ".mp4", ".cmfv", ".cmfa", ".ts", ".aac", ".key", ".init")
                        )
                        needs_entry_peek = (
                            method == "GET"
                            and status == 200
                            and is_entry
                            and not is_explicit_manifest
                            and clen_val <= 0
                        )
                        is_bounded_seg = (
                            method == "GET"
                            and status in (200, 206)
                            and not needs_entry_peek
                            and (
                                is_explicit_manifest
                                or (0 < clen_val <= MAX_PROXY_SEG_BYTES)
                                or (is_known_seg_ext and not is_entry)
                                or (sess.decryptor is not None and not is_entry and clen_val <= MAX_PROXY_SEG_BYTES)
                            )
                        )

                        if needs_entry_peek:
                            # Peek 8KB first so continuous MPEG-TS/FLV live streams stream immediately
                            # instead of hanging until MAX_PROXY_SEG_BYTES (16MB) is buffered.
                            try:
                                first_blk = resp.read(8192)
                                probe_head = first_blk
                                if len(probe_head) >= 2 and probe_head[0] == 0x1F and probe_head[1] == 0x8B:
                                    looks_manifest = True
                                else:
                                    h_str = probe_head[:512].decode("utf-8", errors="ignore").lstrip("\ufeff \t\r\n")
                                    looks_manifest = (
                                        h_str.startswith("#EXTM3U")
                                        or "<MPD" in h_str
                                        or "<mpd" in h_str
                                        or (h_str.startswith("<?xml") and ("mpd" in h_str.lower() or "dash" in h_str.lower()))
                                    )
                                if looks_manifest:
                                    chunks = [first_blk] if first_blk else []
                                    total = len(first_blk)
                                    overflow = False
                                    while True:
                                        blk = resp.read(65536)
                                        if not blk:
                                            break
                                        total += len(blk)
                                        if total > 4 * 1024 * 1024:
                                            overflow = True
                                            break
                                        chunks.append(blk)
                                    if not overflow:
                                        close_fn()
                                        buffered_body = b"".join(chunks)
                                        break
                                    buffered_body = b"".join(chunks)
                                    stream_resp = resp
                                    stream_close = close_fn
                                    break
                                else:
                                    buffered_body = first_blk
                                    stream_resp = resp
                                    stream_close = close_fn
                                    break
                            except Exception as read_exc:
                                close_fn()
                                last_exc = read_exc
                                if attempt < max_attempts - 1:
                                    time.sleep(retry_delays[min(attempt, len(retry_delays) - 1)])
                                    continue
                                self.send_error(502, f"Upstream read interrupted: {read_exc}")
                                return
                        elif is_bounded_seg:
                            try:
                                chunks = []
                                total = 0
                                overflow = False
                                while True:
                                    blk = resp.read(65536)
                                    if not blk:
                                        break
                                    total += len(blk)
                                    if total > MAX_PROXY_SEG_BYTES:
                                        overflow = True
                                        break
                                    chunks.append(blk)
                                if not overflow:
                                    raw_data = b"".join(chunks)
                                    if clen_val > 0 and len(raw_data) < clen_val:
                                        raise OSError(f"Incomplete upstream body ({len(raw_data)}/{clen_val})")
                                    close_fn()
                                    buffered_body = raw_data
                                    break
                                else:
                                    # Too large for buffer; stream directly
                                    buffered_body = b"".join(chunks)
                                    stream_resp = resp
                                    stream_close = close_fn
                                    break
                            except Exception as read_exc:
                                close_fn()
                                last_exc = read_exc
                                if attempt < max_attempts - 1:
                                    time.sleep(retry_delays[min(attempt, len(retry_delays) - 1)])
                                    continue
                                self.send_error(502, f"Upstream read interrupted: {read_exc}")
                                return
                        else:
                            stream_resp = resp
                            stream_close = close_fn
                            break

                    if last_exc is not None and buffered_body is None and stream_resp is None:
                        self.send_error(502, f"Upstream fetch failed: {last_exc}")
                        return

                    if is_entry and final_url:
                        with sess.lock:
                            sess.resolved_base_url = final_url
                            sc_lines: list[str] = []
                            for k, v in resp_hdrs.items():
                                if k.lower() == "set-cookie" and v:
                                    sc_lines.extend(ln.strip() for ln in v.splitlines() if ln.strip())
                            if sc_lines:
                                existing_c = ""
                                for hk, hv in sess.headers.items():
                                    if hk.lower() == "cookie":
                                        existing_c = hv
                                        break
                                merged_c = merge_cookie_headers(existing_c, sc_lines)
                                if merged_c:
                                    _set_header_ci(sess.headers, "Cookie", merged_c)
                            new_tok = _extract_hdnea_token(final_url)
                            if not new_tok:
                                for sc in sc_lines:
                                    new_tok = _extract_hdnea_token(sc)
                                    if new_tok:
                                        break
                            if new_tok and new_tok != sess.hdnea_token:
                                sess.hdnea_token = new_tok
                                existing_c = ""
                                for hk, hv in sess.headers.items():
                                    if hk.lower() == "cookie":
                                        existing_c = hv
                                        break
                                merged_c = merge_cookie_headers(existing_c, [f"__hdnea__={new_tok}"])
                                _set_header_ci(sess.headers, "Cookie", merged_c or f"__hdnea__={new_tok}")
                                cur_token = new_tok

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

                        if (
                            method == "GET"
                            and status in (200, 206)
                            and buffered_body is not None
                            and stream_resp is None
                        ):
                            raw_body = buffered_body
                            if "gzip" in cenc or (len(raw_body) >= 2 and raw_body[0] == 0x1F and raw_body[1] == 0x8B):
                                try:
                                    raw_body = gzip.decompress(raw_body)
                                except Exception:
                                    pass

                            if status == 200 and not (is_hls or is_dash) and len(raw_body) <= 2 * 1024 * 1024:
                                first_nz = raw_body.lstrip(b"\xef\xbb\xbf \t\r\n")[:1]
                                if first_nz in (b"#", b"<"):
                                    head_str = raw_body[:1024].decode("utf-8", errors="ignore").lstrip("\ufeff \t\r\n")
                                    if head_str.startswith("#EXTM3U"):
                                        is_hls = True
                                    elif "<MPD" in head_str or "<mpd" in head_str:
                                        is_dash = True

                            if status == 200 and (is_hls or is_dash):
                                text = raw_body.decode("utf-8", errors="ignore")
                                if is_hls:
                                    rewritten = proxy_ref.rewrite_m3u8(sid, final_url, text, cur_token)
                                else:
                                    # Dynamically discover any new/rotated KIDs from live MPD
                                    if sess.decryptor is not None and sess.resolve_kids_fn is not None:
                                        live_kids = _extract_mpd_kids(text)
                                        if live_kids:
                                            try:
                                                extra_keys = sess.resolve_kids_fn(live_kids)
                                                if extra_keys:
                                                    sess.decryptor.add_keys(extra_keys)
                                            except Exception:
                                                pass
                                    strip_drm = bool(
                                        sess.decryptor is not None
                                        and sess.decryptor.enabled
                                        and sess.decryptor.has_keys()
                                    )
                                    rewritten = proxy_ref.rewrite_mpd(
                                        sid,
                                        final_url,
                                        text,
                                        cur_token,
                                        strip_drm=strip_drm,
                                    )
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

                            # On-the-fly multi-KID fMP4 CENC/CBCS decryption for DASH init & media segments
                            out_bytes = raw_body
                            if sess.decryptor is not None and sess.decryptor.enabled and sess.decryptor.has_keys():
                                try:
                                    out_bytes = sess.decryptor.process_segment(raw_body, final_url)
                                except Exception:
                                    out_bytes = raw_body

                            self.send_response(status)
                            for k, v in resp_hdrs.items():
                                kl = k.lower()
                                if kl in (
                                    "transfer-encoding",
                                    "connection",
                                    "keep-alive",
                                    "content-encoding",
                                    "content-length",
                                ):
                                    continue
                                self.send_header(k, v)
                            self.send_header("Content-Length", str(len(out_bytes)))
                            self.send_header("Connection", "close")
                            self.end_headers()
                            self.wfile.write(out_bytes)
                            return

                        # Non-200, HEAD, or >16MB streaming pass-through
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
                            if buffered_body is not None and stream_resp is None and kl == "content-length":
                                continue
                            self.send_header(k, v)
                        if buffered_body is not None and stream_resp is None:
                            self.send_header("Content-Length", str(len(buffered_body)))
                        self.send_header("Connection", "close")
                        self.end_headers()
                        if method == "HEAD":
                            return
                        if buffered_body is not None:
                            self.wfile.write(buffered_body)
                        if stream_resp is not None:
                            while True:
                                chunk = stream_resp.read(65536)
                                if not chunk:
                                    break
                                self.wfile.write(chunk)
                    except (BrokenPipeError, ConnectionResetError):
                        pass
                    except Exception:
                        pass
                    finally:
                        stream_close()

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
        is_jiotv: bool = False,
        refresh_token_fn: Callable[[], str | None] | None = None,
        failover_fn: Callable[[str], tuple[str, dict[str, str], str | None, dict[str, str]] | None] | None = None,
        decryptor: Fmp4CencDecryptor | None = None,
        resolve_kids_fn: Callable[[list[str]], dict[str, str]] | None = None,
        manifest_hint: str | None = None,
    ) -> str:
        port = self.ensure_started()
        with self._lock:
            self._counter += 1
            sid = str(self._counter)
            self._sessions[sid] = _ProxySession(
                upstream_url=upstream_url,
                headers=dict(headers),
                hdnea_token=hdnea_token,
                is_jiotv=is_jiotv,
                refresh_token_fn=refresh_token_fn,
                failover_fn=failover_fn,
                decryptor=decryptor,
                resolve_kids_fn=resolve_kids_fn,
            )
            while len(self._sessions) > 16:
                self._sessions.popitem(last=False)

        lower_path = urllib.parse.urlsplit(upstream_url).path.lower()
        if manifest_hint == "mpd" or lower_path.endswith(".mpd"):
            suffix = "manifest.mpd"
        elif manifest_hint == "m3u8" or lower_path.endswith(".m3u8"):
            suffix = "manifest.m3u8"
        else:
            suffix = "stream"
        return f"http://127.0.0.1:{port}/s/{sid}/{suffix}"

    def get_session(self, sid: str) -> _ProxySession | None:
        with self._lock:
            return self._sessions.get(sid)

    def _proxify_url(self, sid: str, base_url: str, ref: str, hdnea_token: str | None) -> str:
        abs_url = _append_hdnea(urllib.parse.urljoin(base_url, ref), hdnea_token)
        path_only = urllib.parse.urlsplit(abs_url).path
        m = _SAFE_EXT_RE.search(path_only)
        ext = m.group(0).lower() if m else ".ts"
        q = urllib.parse.urlencode({"u": abs_url})
        return f"http://127.0.0.1:{self._port}/s/{sid}/seg{ext}?{q}"

    def _proxify_base_dir(self, sid: str, base_dir: str) -> str:
        parts = urllib.parse.urlsplit(base_dir)
        path = parts.path or "/"
        if not path.endswith("/"):
            path = path + "/"
        clean_dir = urllib.parse.urlunsplit((parts.scheme, parts.netloc, path, parts.query, ""))
        return f"http://127.0.0.1:{self._port}/s/{sid}/b64/{_b64url_encode(clean_dir)}/"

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

    def rewrite_mpd(
        self,
        sid: str,
        base_url: str,
        text: str,
        hdnea_token: str | None,
        strip_drm: bool = False,
    ) -> str:
        found_top_baseurl = False
        root_dir = _url_dir(base_url)

        def repl_location(m: re.Match[str]) -> str:
            raw_loc = html.unescape(m.group(2).strip())
            prox = self._proxify_url(sid, base_url, raw_loc, hdnea_token)
            return f"{m.group(1)}{_xml_escape_url(prox)}{m.group(3)}"

        rewritten = _MPD_LOCATION_RE.sub(repl_location, text)

        # Resolve <BaseURL> using a proper XML parent-element stack so sibling
        # <AdaptationSet>/<Representation> BaseURLs never bleed into each other.
        _token_re = re.compile(
            r"(<BaseURL[^>]*>)([^<]+)(</BaseURL>)|<(/?)(MPD|Period|AdaptationSet|Representation)\b([^>]*)>",
            re.IGNORECASE,
        )
        scope_stack: list[tuple[str, str]] = [("ROOT", root_dir)]

        def repl_scoped(m: re.Match[str]) -> str:
            nonlocal found_top_baseurl
            if m.group(1) is not None:
                raw_val = html.unescape(m.group(2).strip())
                parent_name, parent_base = scope_stack[-1]
                abs_base = urllib.parse.urljoin(parent_base, raw_val)
                parsed_b = urllib.parse.urlsplit(abs_base)
                is_file_base = bool(_SAFE_EXT_RE.search(parsed_b.path or "")) and not (parsed_b.path or "").endswith("/")
                if parent_name in ("ROOT", "MPD"):
                    found_top_baseurl = True
                if not is_file_base:
                    scope_stack[-1] = (parent_name, abs_base if abs_base.endswith("/") else _url_dir(abs_base))
                    prox = self._proxify_base_dir(sid, abs_base)
                else:
                    prox = self._proxify_url(sid, parent_base, raw_val, hdnea_token)
                return f"{m.group(1)}{_xml_escape_url(prox)}{m.group(3)}"

            is_close = m.group(4) == "/"
            tag_name = m.group(5)
            attrs_tail = m.group(6) or ""
            is_self_close = attrs_tail.rstrip().endswith("/")
            if is_close:
                if len(scope_stack) > 1 and scope_stack[-1][0].lower() == tag_name.lower():
                    scope_stack.pop()
            elif not is_self_close:
                scope_stack.append((tag_name, scope_stack[-1][1]))
            return m.group(0)

        rewritten = _token_re.sub(repl_scoped, rewritten)

        def repl_attr(m: re.Match[str]) -> str:
            abs_u = html.unescape(m.group(2).strip())
            if "$" in abs_u:
                parsed = urllib.parse.urlsplit(abs_u)
                # Split BEFORE the first path component containing '$' so FFmpeg can
                # substitute $RepresentationID$, $Number$, $Time$, $Bandwidth$ cleanly.
                raw_path = parsed.path or "/"
                segs = raw_path.split("/")
                first_tpl_idx = len(segs) - 1
                for idx, seg in enumerate(segs):
                    if "$" in seg:
                        first_tpl_idx = idx
                        break
                prefix_path = "/".join(segs[:first_tpl_idx]) + "/"
                if not prefix_path.startswith("/"):
                    prefix_path = "/" + prefix_path
                tail_path = "/".join(segs[first_tpl_idx:])
                if parsed.query:
                    tail_path = f"{tail_path}?{parsed.query}"
                dir_url = urllib.parse.urlunsplit((parsed.scheme, parsed.netloc, prefix_path, "", ""))
                prox = f"{self._proxify_base_dir(sid, dir_url)}{tail_path}"
                return f"{m.group(1)}{_xml_escape_url(prox)}{m.group(3)}"
            prox = self._proxify_url(sid, base_url, abs_u, hdnea_token)
            return f"{m.group(1)}{_xml_escape_url(prox)}{m.group(3)}"

        rewritten = _MPD_ATTR_URL_RE.sub(repl_attr, rewritten)

        if not found_top_baseurl:
            root_base = _xml_escape_url(self._proxify_base_dir(sid, root_dir))
            rewritten = _MPD_OPEN_TAG_RE.sub(
                lambda m: f"{m.group(1)}\n  <BaseURL>{root_base}</BaseURL>",
                rewritten,
                count=1,
            )

        # Keep FFmpeg safely behind the live edge on dynamic DASH MPDs to prevent 404 drift
        def patch_mpd_open(m: re.Match[str]) -> str:
            tag = m.group(1)
            if not _MPD_DYNAMIC_RE.search(tag):
                return tag
            dm = _MPD_SUGG_DELAY_RE.search(tag)
            if dm:
                sec = _parse_iso_duration_sec(dm.group(2))
                if sec is not None and sec < 8.0:
                    tag = _MPD_SUGG_DELAY_RE.sub(r"\1PT10S\3", tag, count=1)
            else:
                tag = tag[:-1] + ' suggestedPresentationDelay="PT10S">'
            return tag

        rewritten = _MPD_OPEN_TAG_RE.sub(patch_mpd_open, rewritten, count=1)

        if strip_drm:
            rewritten = _MPD_CP_SELF_RE.sub("", rewritten)
            rewritten = _MPD_CP_BLOCK_RE.sub("", rewritten)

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
    """Fetches and caches Live TV sources, countries, dynamic JioTV tokens, ClearKeys, and logos."""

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
        self._fallback_keys: dict[str, dict[str, str]] | None = None
        self._fallback_keys_by_kid: dict[str, str] = {}
        self._fallback_keys_fail_ts: float = 0.0

        self._zio_lock = threading.Lock()
        self._zio_by_id: dict[str, LiveChannel] | None = None
        self._zio_by_name: dict[str, LiveChannel] | None = None
        self._zio_ts: float = 0.0

        self._manish_lock = threading.Lock()
        self._manish_list: list[LiveChannel] | None = None
        self._manish_by_id: dict[str, LiveChannel] | None = None
        self._manish_by_name: dict[str, LiveChannel] | None = None
        self._manish_ts: float = 0.0

        self._countries_lock = threading.Lock()
        self._countries_cache: list[CountryItem] | None = None

    def logo_cache_path(self, url: str) -> Path:
        digest = hashlib.sha1(url.encode("utf-8", errors="ignore")).hexdigest()
        return self.logo_dir / f"{digest}.png"

    def prewarm_fallback_keys(self) -> None:
        """Background pre-warm of ClearKey fallback database so first tap is instant."""
        self._ensure_fallback_keys()

    def fetch_countries(self) -> list[CountryItem]:
        """Fetch iptv-org countries list with AnyFilm TV pinned at top & India + India Geo-Locked."""
        with self._countries_lock:
            if self._countries_cache is not None:
                return list(self._countries_cache)

        cache_file = self.cache_dir / "countries_cache.json"
        raw_list: list[dict] | None = None
        if cache_file.is_file() and (time.time() - cache_file.stat().st_mtime) < COUNTRIES_CACHE_TTL_SEC:
            try:
                loaded = json.loads(cache_file.read_text(encoding="utf-8"))
                if isinstance(loaded, list) and loaded:
                    raw_list = loaded
            except Exception:
                raw_list = None

        if raw_list is None:
            try:
                body = fetch_text(
                    "https://iptv-org.github.io/api/countries.json",
                    timeout=10.0,
                    prefer_doh=True,
                )
                parsed = json.loads(body)
                if isinstance(parsed, list) and parsed:
                    raw_list = parsed
                    try:
                        tmp = cache_file.with_suffix(".json.tmp")
                        tmp.write_text(body, encoding="utf-8")
                        os.replace(tmp, cache_file)
                    except Exception:
                        pass
            except Exception:
                raw_list = None

        if not raw_list:
            # Offline fallback subset
            fallback = [
                CountryItem("AnyFilm TV", "AF", "🎬"),
                CountryItem("Australia", "AU", "🇦🇺"),
                CountryItem("Bangladesh", "BD", "🇧🇩"),
                CountryItem("Brazil", "BR", "🇧🇷"),
                CountryItem("Canada", "CA", "🇨🇦"),
                CountryItem("France", "FR", "🇫🇷"),
                CountryItem("Germany", "DE", "🇩🇪"),
                CountryItem("India", "IN", "🇮🇳"),
                CountryItem("India Geo-Locked", "IN_GEO", "🇮🇳"),
                CountryItem("Indonesia", "ID", "🇮🇩"),
                CountryItem("Italy", "IT", "🇮🇹"),
                CountryItem("Japan", "JP", "🇯🇵"),
                CountryItem("Malaysia", "MY", "🇲🇾"),
                CountryItem("Mexico", "MX", "🇲🇽"),
                CountryItem("Netherlands", "NL", "🇳🇱"),
                CountryItem("Pakistan", "PK", "🇵🇰"),
                CountryItem("Philippines", "PH", "🇵🇭"),
                CountryItem("United Kingdom", "GB", "🇬🇧"),
                CountryItem("United States", "US", "🇺🇸"),
            ]
            return fallback

        anyfilm = CountryItem(name="AnyFilm TV", code="AF", flag="🎬")
        others: list[CountryItem] = []
        has_india = False
        for item in raw_list:
            if not isinstance(item, dict):
                continue
            code = str(item.get("code") or "").strip().upper()
            name = str(item.get("name") or "").strip()
            flag = str(item.get("flag") or "🌐").strip() or "🌐"
            if not code or not name or code == "AF":
                continue
            if code == "IN":
                has_india = True
                others.append(CountryItem(name="India", code="IN", flag="🇮🇳"))
                others.append(CountryItem(name="India Geo-Locked", code="IN_GEO", flag="🇮🇳"))
            else:
                others.append(CountryItem(name=name, code=code, flag=flag))

        if not has_india:
            others.append(CountryItem(name="India", code="IN", flag="🇮🇳"))
            others.append(CountryItem(name="India Geo-Locked", code="IN_GEO", flag="🇮🇳"))

        others.sort(key=lambda c: c.name.lower())
        result = [anyfilm] + others
        with self._countries_lock:
            self._countries_cache = result
        return list(result)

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
                zio_by_id, _ = self.fetch_zio_channels(force=force)
                for zch in zio_by_id.values():
                    tok = _extract_hdnea_token(zch.stream_url) or _extract_hdnea_token(zch.cookie or "")
                    if tok:
                        token = tok
                        break
            except Exception:
                pass

        with self._jio_cookie_lock:
            if token:
                self._jio_cookie = token
                self._jio_cookie_ts = now
            return self._jio_cookie

    def fetch_zio_channels(self, force: bool = False) -> tuple[dict[str, LiveChannel], dict[str, LiveChannel]]:
        """Ports LiveTvScreen.kt fetchZioChannels() with 10-minute memory cache."""
        now = time.monotonic()
        with self._zio_lock:
            if (
                not force
                and self._zio_by_id is not None
                and self._zio_by_name is not None
                and (now - self._zio_ts) < WORKER_CACHE_TTL_SEC
            ):
                return self._zio_by_id, self._zio_by_name

        by_id: dict[str, LiveChannel] = {}
        by_name: dict[str, LiveChannel] = {}
        try:
            ms = int(time.time() * 1000)
            txt = fetch_text(
                f"https://raw.githubusercontent.com/sportlive18/sportlink-update/main/zio.m3u?t={ms}",
                headers={"Cache-Control": "no-cache"},
                timeout=8.0,
                prefer_doh=True,
            )
            parsed = parse_jio_m3u(txt, default_category="General", is_jiotv=True)
            for ch in parsed:
                if ch.id:
                    by_id[ch.id] = ch
                nn = _norm_name(ch.name)
                if nn:
                    by_name[nn] = ch
            with self._zio_lock:
                self._zio_by_id = by_id
                self._zio_by_name = by_name
                self._zio_ts = now
        except Exception:
            pass

        with self._zio_lock:
            return self._zio_by_id or {}, self._zio_by_name or {}

    def fetch_manish_channels(
        self, force: bool = False
    ) -> tuple[list[LiveChannel], dict[str, LiveChannel], dict[str, LiveChannel]]:
        """Ports LiveTvScreen.kt fetchManishWorkerChannels() with 10-minute memory cache."""
        now = time.monotonic()
        with self._manish_lock:
            if (
                not force
                and self._manish_list is not None
                and self._manish_by_id is not None
                and self._manish_by_name is not None
                and (now - self._manish_ts) < WORKER_CACHE_TTL_SEC
            ):
                return self._manish_list, self._manish_by_id, self._manish_by_name

        ms = int(time.time() * 1000)
        try:
            raw = json.loads(
                fetch_text(
                    f"https://jiotv-api.manishjaiswal.workers.dev/?t={ms}",
                    headers={"Cache-Control": "no-cache"},
                    timeout=8.0,
                    prefer_doh=True,
                )
            )
            items = raw if isinstance(raw, list) else raw.get("channels", []) if isinstance(raw, dict) else []
            out: list[LiveChannel] = []
            by_id: dict[str, LiveChannel] = {}
            by_name: dict[str, LiveChannel] = {}
            for it in items:
                if not isinstance(it, dict):
                    continue
                url = str(it.get("url") or "").strip()
                name = str(it.get("name") or "").strip()
                if not url or not name:
                    continue
                cid = str(it.get("id") or "").strip() or f"mw-{re.sub(r'[^a-z0-9]', '-', name.lower())}"
                cookie = str(it.get("cookie") or "").strip() or None
                hdrs = {"Cookie": cookie} if cookie else {}
                raw_kid = str(it.get("keyId") or "").strip() or None
                raw_key = str(it.get("key") or "").strip() or None
                kmap = parse_clearkey_map(raw_kid, raw_key)
                pair = primary_clearkey_pair(kmap)
                raw_cat = str(it.get("category") or it.get("cat") or "General").strip() or "General"
                ch = LiveChannel(
                    id=cid,
                    name=name,
                    stream_url=url,
                    category="Kids" if _is_kids_channel(name, raw_cat) else raw_cat,
                    logo=str(it.get("logo") or "").strip() or None,
                    is_jiotv=True,
                    key_id=pair[0] if pair else None,
                    key=pair[1] if pair else None,
                    cookie=cookie,
                    is_direct_worker=True,
                    headers=hdrs,
                    keys_map=kmap,
                )
                out.append(ch)
                by_id[cid] = ch
                nn = _norm_name(name)
                if nn:
                    by_name[nn] = ch
            with self._manish_lock:
                self._manish_list = out
                self._manish_by_id = by_id
                self._manish_by_name = by_name
                self._manish_ts = now
            return out, by_id, by_name
        except Exception:
            with self._manish_lock:
                return self._manish_list or [], self._manish_by_id or {}, self._manish_by_name or {}

    def _ensure_fallback_keys(self) -> dict[str, dict[str, str]]:
        """Ports MovieBox-Tv fallback ClearKey DB (jjtvxweb.pages.dev/jstr4web.json) with KID index."""
        now = time.monotonic()
        with self._fallback_keys_lock:
            if self._fallback_keys is not None:
                return self._fallback_keys
            if self._fallback_keys_fail_ts and (now - self._fallback_keys_fail_ts) < 60.0:
                return {}
        loaded: dict[str, dict[str, str]] = {}
        by_kid: dict[str, str] = {}
        try:
            raw = fetch_text("https://jjtvxweb.pages.dev/jstr4web.json", timeout=6.0, prefer_doh=True)
            items = json.loads(raw)
            if isinstance(items, list):
                for it in items:
                    if not isinstance(it, dict):
                        continue
                    cid = str(it.get("id") or "").strip()
                    kmap: dict[str, str] = {}
                    kmap.update(parse_clearkey_map(str(it.get("keyId") or ""), str(it.get("key") or "")))
                    if isinstance(it.get("keys"), list):
                        for pair in it["keys"]:
                            if isinstance(pair, dict):
                                kmap.update(
                                    parse_clearkey_map(
                                        str(pair.get("keyId") or ""), str(pair.get("key") or "")
                                    )
                                )
                    if kmap:
                        if cid:
                            loaded[cid] = kmap
                        for kid, key in kmap.items():
                            nk = normalize_hex_key(kid)
                            nv = normalize_hex_key(key)
                            if nk and nv:
                                by_kid[nk] = nv
        except Exception:
            pass
        with self._fallback_keys_lock:
            if loaded or by_kid:
                self._fallback_keys = loaded
                self._fallback_keys_by_kid = by_kid
                self._fallback_keys_fail_ts = 0.0
            else:
                self._fallback_keys_fail_ts = now
            return loaded

    def lookup_key_by_kid(self, kid: str) -> str | None:
        """Look up a normalized 32-hex ClearKey by its manifest default_KID."""
        norm_kid = normalize_hex_key(kid)
        if not norm_kid:
            return None
        self._ensure_fallback_keys()
        with self._fallback_keys_lock:
            return self._fallback_keys_by_kid.get(norm_kid)

    @staticmethod
    def _is_valid_probe_body(body: str) -> bool:
        """Reject HTTP 200 HTML error pages / empty bodies so failover triggers cleanly."""
        if not body or not body.strip():
            return False
        head = body[:1024].lstrip("\ufeff \t\r\n").lower()
        if head.startswith("#extm3u") or "<mpd" in head:
            return True
        if head.startswith(("<!doctype", "<html", "<head", "<body")) or "error code" in head[:200]:
            return False
        return True

    def _fetch_remote_clearkey_license(
        self, license_url: str, headers: dict[str, str]
    ) -> dict[str, str]:
        """Fetch W3C ClearKey JSON keys from an HTTP(S) #KODIPROP license_key URL."""
        if not license_url or not license_url.startswith(("http://", "https://")):
            return {}
        try:
            raw = fetch_text(license_url, headers=headers, timeout=8.0, prefer_doh=True)
            return parse_clearkey_map(raw)
        except Exception:
            return {}

    @staticmethod
    def _probe_manifest(url: str, headers: dict[str, str], timeout: float = 15.0) -> tuple[int, str, str]:
        """Probe an upstream stream manifest via DoH and return (status, final_url, body_text)."""
        if not url.startswith(("http://", "https://")):
            return 0, url, ""
        close_fn: Callable[[], None] = lambda: None
        try:
            status, resp_hdrs, resp, close_fn, final_url = open_via_doh(
                url,
                headers=headers,
                timeout=timeout,
                max_redirects=5,
                method="GET",
            )
            body_text = ""
            if status == 200:
                raw = resp.read(512 * 1024)
                cenc = ""
                for k, v in resp_hdrs.items():
                    if k.lower() == "content-encoding":
                        cenc = v.lower()
                        break
                if "gzip" in cenc or (len(raw) >= 2 and raw[0] == 0x1F and raw[1] == 0x8B):
                    try:
                        raw = gzip.decompress(raw)
                    except Exception:
                        pass
                body_text = raw.decode("utf-8", errors="ignore")
            return status, final_url or url, body_text
        except Exception:
            return 0, url, ""
        finally:
            try:
                close_fn()
            except Exception:
                pass

    def _collect_keys_for_kids(
        self, mpd_kids: list[str], keys_map: dict[str, str], ch: LiveChannel
    ) -> dict[str, str]:
        """Build a normalized {kid_hex: key_hex} map covering all manifest KIDs across all sources."""
        norm_map: dict[str, str] = {}
        for k, v in keys_map.items():
            nk = normalize_hex_key(k)
            nv = normalize_hex_key(v)
            if nk and nv:
                norm_map[nk] = nv

        missing = [kid for kid in mpd_kids if kid not in norm_map]
        if missing:
            for kid in list(missing):
                fb_key = self.lookup_key_by_kid(kid)
                if fb_key:
                    norm_map[kid] = fb_key
            missing = [kid for kid in mpd_kids if kid not in norm_map]

        if missing:
            try:
                m_list, m_by_id, m_by_name = self.fetch_manish_channels()
                m_candidates: list[LiveChannel] = []
                matched_m = m_by_id.get(ch.id) or m_by_name.get(_norm_name(ch.name))
                if matched_m:
                    m_candidates.append(matched_m)
                m_candidates.extend(m_list)
                for mc in m_candidates:
                    for k, v in mc.keys_map.items():
                        nk = normalize_hex_key(k)
                        if nk in missing:
                            nv = normalize_hex_key(v)
                            if nv:
                                norm_map[nk] = nv
                missing = [kid for kid in mpd_kids if kid not in norm_map]
            except Exception:
                pass

        if missing:
            try:
                z_by_id, z_by_name = self.fetch_zio_channels()
                z_candidates: list[LiveChannel] = []
                matched_z = z_by_id.get(ch.id) or z_by_name.get(_norm_name(ch.name))
                if matched_z:
                    z_candidates.append(matched_z)
                z_candidates.extend(z_by_id.values())
                for zc in z_candidates:
                    for k, v in zc.keys_map.items():
                        nk = normalize_hex_key(k)
                        if nk in missing:
                            nv = normalize_hex_key(v)
                            if nv:
                                norm_map[nk] = nv
            except Exception:
                pass

        return norm_map

    def _resolve_clearkey_for_kids(
        self, mpd_kids: list[str], keys_map: dict[str, str], ch: LiveChannel
    ) -> tuple[str, str] | None:
        """Match the MPD's cenc:default_KID against channel keys, jstr4web.json, Manish Worker, and zio.m3u."""
        norm_map = self._collect_keys_for_kids(mpd_kids, keys_map, ch)
        for kid in mpd_kids:
            if kid in norm_map:
                return (kid, norm_map[kid])

        clearkey = primary_clearkey_pair(norm_map) or primary_clearkey_pair(keys_map)
        if clearkey is None and ch.key:
            norm_k = normalize_hex_key(ch.key)
            if norm_k:
                clearkey = (ch.key_id or "", norm_k)
        return clearkey

    def _try_jio_failover(
        self,
        ch: LiveChannel,
        current_url: str,
        base_headers: dict[str, str],
        hdnea_token: str | None,
        keys_map: dict[str, str],
        skip_same_url: bool = True,
    ) -> tuple[str, dict[str, str], str | None, dict[str, str], list[str]] | None:
        """Try fresh dynamic token, fresh primary Jio playlist, Manish Worker, and zio.m3u until HTTP 200."""
        # Tier 1b: Force-refresh dynamic __hdnea__ cookie
        fresh_tok = self.get_active_dynamic_jio_cookie(force=True)
        if fresh_tok and (fresh_tok != hdnea_token or not skip_same_url):
            cand_url = _replace_hdnea(current_url, fresh_tok)
            cand_hdrs = dict(base_headers)
            _set_header_ci(cand_hdrs, "Cookie", f"__hdnea__={fresh_tok}")
            st2, _fu2, body2 = self._probe_manifest(cand_url, cand_hdrs, timeout=15.0)
            if st2 == 200 and self._is_valid_probe_body(body2):
                kids = _extract_mpd_kids(body2) if "<mpd" in body2.lower() else []
                return cand_url, cand_hdrs, fresh_tok, dict(keys_map), kids

        # Tier 1c: Try all primary & backup Jio playlists (not just the first reachable one)
        ts_now = int(time.time() * 1000)
        norm_target = _norm_name(ch.name)
        for p_url in self._jiotv_playlist_urls(ts_now):
            try:
                txt = self._safe_fetch_text(p_url, timeout=8.0)
                if not ("#EXTM3U" in txt or "#EXTINF" in txt):
                    continue
                fresh_primary = parse_jio_m3u(txt, default_category="General", is_jiotv=True)
                matched_p = None
                for pc in fresh_primary:
                    if (ch.id and pc.id == ch.id) or (_norm_name(pc.name) == norm_target):
                        matched_p = pc
                        break
                if matched_p and matched_p.stream_url:
                    cand_tok = (
                        _extract_hdnea_token(matched_p.stream_url)
                        or _extract_hdnea_token(matched_p.cookie or "")
                        or fresh_tok
                        or hdnea_token
                    )
                    if not cand_tok or _is_hdnea_expired(cand_tok):
                        cand_tok = self.get_active_dynamic_jio_cookie(force=True) or cand_tok
                    cand_url = (
                        _replace_hdnea(matched_p.stream_url.strip(), cand_tok)
                        if cand_tok
                        else matched_p.stream_url.strip()
                    )
                    if skip_same_url and cand_url == current_url:
                        continue
                    cand_hdrs = dict(base_headers)
                    cand_hdrs.update(matched_p.headers)
                    if not any(k.lower() == "user-agent" for k in cand_hdrs):
                        cand_hdrs["User-Agent"] = JIO_USER_AGENT
                    if cand_tok:
                        _set_header_ci(cand_hdrs, "Cookie", f"__hdnea__={cand_tok}")
                    st_p, _fu_p, body_p = self._probe_manifest(cand_url, cand_hdrs, timeout=15.0)
                    if st_p == 200 and self._is_valid_probe_body(body_p):
                        merged_keys = dict(keys_map)
                        if matched_p.keys_map:
                            merged_keys.update(matched_p.keys_map)
                        kids = _extract_mpd_kids(body_p) if "<mpd" in body_p.lower() else []
                        return cand_url, cand_hdrs, cand_tok, merged_keys, kids
            except Exception:
                continue

        # Tier 2: Manish Worker failover
        for force_m in (False, True):
            _, m_by_id, m_by_name = self.fetch_manish_channels(force=force_m)
            matched_m = m_by_id.get(ch.id) or m_by_name.get(_norm_name(ch.name))
            if not matched_m or not matched_m.stream_url:
                continue
            cand_tok = (
                _extract_hdnea_token(matched_m.stream_url)
                or _extract_hdnea_token(matched_m.cookie or "")
                or fresh_tok
                or hdnea_token
            )
            if not cand_tok or _is_hdnea_expired(cand_tok):
                cand_tok = self.get_active_dynamic_jio_cookie(force=True) or cand_tok
            cand_url = (
                _replace_hdnea(matched_m.stream_url.strip(), cand_tok)
                if cand_tok
                else matched_m.stream_url.strip()
            )
            if skip_same_url and cand_url == current_url and not force_m:
                continue
            cand_hdrs = dict(base_headers)
            cand_hdrs.update(matched_m.headers)
            if not any(k.lower() == "user-agent" for k in cand_hdrs):
                cand_hdrs["User-Agent"] = JIO_USER_AGENT
            if cand_tok:
                _set_header_ci(cand_hdrs, "Cookie", f"__hdnea__={cand_tok}")
            st_m, _fu_m, body_m = self._probe_manifest(cand_url, cand_hdrs, timeout=15.0)
            if st_m == 200 and self._is_valid_probe_body(body_m):
                merged_keys = dict(keys_map)
                if matched_m.keys_map:
                    merged_keys.update(matched_m.keys_map)
                kids = _extract_mpd_kids(body_m) if "<mpd" in body_m.lower() else []
                return cand_url, cand_hdrs, cand_tok, merged_keys, kids

        # Tier 3: zio.m3u failover
        for force_z in (False, True):
            z_by_id, z_by_name = self.fetch_zio_channels(force=force_z)
            matched_z = z_by_id.get(ch.id) or z_by_name.get(_norm_name(ch.name))
            if not matched_z or not matched_z.stream_url:
                continue
            cand_tok = (
                _extract_hdnea_token(matched_z.stream_url)
                or _extract_hdnea_token(matched_z.cookie or "")
                or fresh_tok
                or hdnea_token
            )
            if not cand_tok or _is_hdnea_expired(cand_tok):
                cand_tok = self.get_active_dynamic_jio_cookie(force=True) or cand_tok
            cand_url = (
                _replace_hdnea(matched_z.stream_url.strip(), cand_tok)
                if cand_tok
                else matched_z.stream_url.strip()
            )
            if skip_same_url and cand_url == current_url and not force_z:
                continue
            cand_hdrs = dict(base_headers)
            cand_hdrs.update(matched_z.headers)
            if not any(k.lower() == "user-agent" for k in cand_hdrs):
                cand_hdrs["User-Agent"] = JIO_USER_AGENT
            if cand_tok:
                _set_header_ci(cand_hdrs, "Cookie", f"__hdnea__={cand_tok}")
            st_z, _fu_z, body_z = self._probe_manifest(cand_url, cand_hdrs, timeout=15.0)
            if st_z == 200 and self._is_valid_probe_body(body_z):
                merged_keys = dict(keys_map)
                if matched_z.keys_map:
                    merged_keys.update(matched_z.keys_map)
                kids = _extract_mpd_kids(body_z) if "<mpd" in body_z.lower() else []
                return cand_url, cand_hdrs, cand_tok, merged_keys, kids

        return None

    def prepare_playback(
        self, ch: LiveChannel, proxy: LiveTvProxy, force_fresh: bool = False
    ) -> tuple[str, list[tuple[str, str]], tuple[str, str] | None]:
        """Resolve stream URL, pre-flight probe + multi-tier failover, multi-KID proxy CENC decryptor, and DoH proxy URL."""
        url = ch.stream_url.strip()
        keys_map: dict[str, str] = dict(ch.keys_map)
        if not keys_map and (ch.key_id or ch.key):
            keys_map.update(parse_clearkey_map(ch.key_id, ch.key))
        cookie_src = ch.cookie or ""
        headers: dict[str, str] = dict(ch.headers)
        if ch.license_url and not keys_map:
            keys_map.update(self._fetch_remote_clearkey_license(ch.license_url, headers))

        # Seed missing keys from fallback DB / workers if URL is empty
        if ch.is_jiotv:
            if not keys_map and ch.id:
                fb = self._ensure_fallback_keys().get(ch.id)
                if fb:
                    keys_map.update(fb)

            if not url:
                _, m_by_id, m_by_name = self.fetch_manish_channels()
                matched = m_by_id.get(ch.id) or m_by_name.get(_norm_name(ch.name))
                if matched and matched.stream_url:
                    url = matched.stream_url
                    if matched.keys_map:
                        keys_map.update(matched.keys_map)
                    if matched.cookie and not cookie_src:
                        cookie_src = matched.cookie

            if not url:
                z_by_id, z_by_name = self.fetch_zio_channels()
                matched_z = z_by_id.get(ch.id) or z_by_name.get(_norm_name(ch.name))
                if matched_z and matched_z.stream_url:
                    url = matched_z.stream_url
                    if matched_z.keys_map:
                        keys_map = dict(matched_z.keys_map)
                    if matched_z.cookie and not cookie_src:
                        cookie_src = matched_z.cookie

        lower_u = url.lower()
        is_jio_cdn = ch.is_jiotv or ("jio.com" in lower_u) or ("bpk-tv" in lower_u)
        is_sony = (
            ("slivcdn.com" in lower_u)
            or ("sonyliv" in lower_u)
            or (ch.category.lower() in ("sony", "sony liv", "sonyliv"))
        )

        has_ua = any(k.lower() == "user-agent" for k in headers)
        if not has_ua:
            if is_jio_cdn:
                headers["User-Agent"] = JIO_USER_AGENT
            elif is_sony:
                headers["User-Agent"] = SONY_USER_AGENT
            else:
                headers["User-Agent"] = DEFAULT_UA

        hdnea_token = _extract_hdnea_token(url) or _extract_hdnea_token(cookie_src)
        if not hdnea_token:
            for k, v in headers.items():
                if k.lower() == "cookie":
                    hdnea_token = _extract_hdnea_token(v)
                    if hdnea_token:
                        break

        if is_jio_cdn:
            if force_fresh or not hdnea_token or _is_hdnea_expired(hdnea_token):
                fresh = self.get_active_dynamic_jio_cookie(force=force_fresh or _is_hdnea_expired(hdnea_token))
                if fresh:
                    hdnea_token = fresh
            if hdnea_token:
                url = _replace_hdnea(url, hdnea_token)
                _set_header_ci(headers, "Cookie", f"__hdnea__={hdnea_token}")

        if is_sony:
            headers.setdefault("Referer", "https://www.sonyliv.com/")
            headers.setdefault("Origin", "https://www.sonyliv.com")
            if "hdnea=" in url and not any(k.lower() == "cookie" for k in headers):
                s_tok = url.split("hdnea=", 1)[1].split("&", 1)[0].strip()
                if s_tok:
                    _set_header_ci(headers, "Cookie", f"hdnea={s_tok}")

        mpd_kids: list[str] = []
        manifest_hint: str | None = None
        should_probe = url.startswith(("http://", "https://")) and (
            is_jio_cdn
            or ".mpd" in lower_u
            or bool(keys_map)
            or bool(ch.key)
            or bool(ch.license_url)
            or force_fresh
        )
        if should_probe:
            status, final_u, body = self._probe_manifest(url, headers, timeout=15.0)
            if status == 200 and self._is_valid_probe_body(body):
                head_low = body[:1024].lstrip("\ufeff \t\r\n").lower()
                if "<mpd" in head_low or final_u.lower().split("?", 1)[0].endswith(".mpd"):
                    manifest_hint = "mpd"
                    mpd_kids = _extract_mpd_kids(body)
                elif head_low.startswith("#extm3u") or final_u.lower().split("?", 1)[0].endswith(".m3u8"):
                    manifest_hint = "m3u8"
            elif is_jio_cdn:
                alt = self._try_jio_failover(
                    ch,
                    url,
                    headers,
                    hdnea_token,
                    keys_map,
                    skip_same_url=not force_fresh,
                )
                if alt is not None:
                    url, headers, hdnea_token, keys_map, mpd_kids = alt
                    if mpd_kids or ".mpd" in url.lower():
                        manifest_hint = "mpd"
                    elif ".m3u8" in url.lower():
                        manifest_hint = "m3u8"

        # Collect ALL candidate keys for multi-KID proxy decryption
        all_keys = self._collect_keys_for_kids(mpd_kids, keys_map, ch)
        if not all_keys:
            for k, v in keys_map.items():
                nk = normalize_hex_key(k) or k.strip().lower()
                nv = normalize_hex_key(v)
                if nv:
                    all_keys[nk] = nv
        clearkey = self._resolve_clearkey_for_kids(mpd_kids, all_keys or keys_map, ch)
        if clearkey and clearkey[1]:
            all_keys[normalize_hex_key(clearkey[0]) or clearkey[0]] = clearkey[1]

        # Route HTTP(S) streams through the local DoH + header/token-injecting + CENC-decrypting proxy
        if url.startswith(("http://", "https://")):
            refresh_fn = (
                (lambda: self.get_active_dynamic_jio_cookie(force=True))
                if is_jio_cdn
                else None
            )

            def _runtime_failover(failed_url: str):
                if not is_jio_cdn:
                    return None
                res = self._try_jio_failover(
                    ch, failed_url, headers, hdnea_token, all_keys, skip_same_url=True
                )
                if res is None:
                    return None
                new_u, new_h, new_t, new_k, new_kids = res
                resolved_k = self._collect_keys_for_kids(new_kids, new_k, ch)
                return new_u, new_h, new_t, resolved_k

            use_proxy_decrypt = HAS_CRYPTOGRAPHY and (
                bool(all_keys) or ".mpd" in url.lower() or bool(mpd_kids)
            )
            decryptor = (
                Fmp4CencDecryptor(
                    all_keys,
                    lookup_key_fn=self.lookup_key_by_kid,
                )
                if use_proxy_decrypt
                else None
            )

            proxied_url = proxy.register(
                url,
                headers,
                hdnea_token,
                is_jiotv=is_jio_cdn,
                refresh_token_fn=refresh_fn,
                failover_fn=_runtime_failover if is_jio_cdn else None,
                decryptor=decryptor,
                resolve_kids_fn=(
                    (lambda kids: self._collect_keys_for_kids(kids, all_keys, ch))
                    if decryptor is not None
                    else None
                ),
                manifest_hint=manifest_hint,
            )
            # When proxy-side multi-KID CENC decryption is active, mpv receives unencrypted fMP4
            mpv_clearkey = None if (decryptor is not None and decryptor.has_keys()) else clearkey
            return proxied_url, [], mpv_clearkey

        return url, list(headers.items()), clearkey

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
        ttl = IN_GEO_CACHE_EXPIRY_SEC if key in ("IN_GEO", "IN_ALL") else GLOBAL_CACHE_EXPIRY_SEC
        if time.time() - f.stat().st_mtime > ttl:
            return None
        try:
            raw = json.loads(f.read_text(encoding="utf-8"))
            out: list[LiveChannel] = []
            for item in raw:
                if isinstance(item, dict) and item.get("stream_url"):
                    filtered = {k: v for k, v in item.items() if k in _LIVE_CHANNEL_FIELDS}
                    out.append(LiveChannel(**filtered))
            return out or None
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
        norm_code = (code or "IN_GEO").strip().upper()
        if norm_code == "IN_ALL":
            norm_code = "IN_GEO"

        if not force_refresh:
            cached = self.load_cached(norm_code)
            if cached:
                return cached

        if norm_code == "IN_GEO":
            channels = self._fetch_india_geo()
        elif norm_code == "AF":
            channels = self._fetch_anyfilm_tv()
        else:
            channels = self._fetch_iptv_org_country(norm_code)

        if channels:
            self.save_cached(norm_code, channels)
        return channels

    def _safe_fetch_text(self, url: str, timeout: float = 9.0, extra_headers: dict[str, str] | None = None) -> str:
        hdrs = {
            "Cache-Control": "no-cache, no-store, must-revalidate",
            "Pragma": "no-cache",
        }
        if extra_headers:
            hdrs.update(extra_headers)
        try:
            return fetch_text(url, headers=hdrs, timeout=timeout, prefer_doh=True)
        except Exception:
            return ""

    def _fetch_india_playlist(self, urls: list[str], cat_name: str) -> list[LiveChannel]:
        for u in urls:
            txt = self._safe_fetch_text(u, timeout=8.0)
            if "#EXTM3U" in txt or "#EXTINF" in txt:
                parsed = parse_jio_m3u(txt, default_category=cat_name, is_jiotv=False)
                if parsed:
                    for ch in parsed:
                        ch.category = cat_name
                        ch.is_jiotv = False
                    return parsed
        return []

    @staticmethod
    def _jiotv_playlist_urls(ts: int) -> list[str]:
        return [
            "https://tghub.lindahicks827.workers.dev/",
            "https://master.ranasufyan5205007.workers.dev/jiotvplus.m3u?token=jiotvplus",
            "https://master.ranasufyan5205007.workers.dev/jiotv.m3u?token=jiotv",
            f"https://still-haze-50d5.lindahicks827.workers.dev/playlist.m3u?t={ts}",
        ]

    def _fetch_jiotv_primary(self, ts: int) -> list[LiveChannel]:
        for u in self._jiotv_playlist_urls(ts):
            txt = self._safe_fetch_text(u, timeout=8.0)
            if "#EXTM3U" in txt or "#EXTINF" in txt:
                res = parse_jio_m3u(txt, default_category="General", is_jiotv=True)
                if res:
                    return res

        # Secondary fallback: Manish worker
        manish_list, _, _ = self.fetch_manish_channels()
        if manish_list:
            return manish_list

        # Tertiary fallback: zio.m3u
        zio_by_id, _ = self.fetch_zio_channels()
        return list(zio_by_id.values())

    def _fetch_fancode_live(self, ts: int) -> list[LiveChannel]:
        urls = [
            "https://fancodeyash.mehengipadegi.workers.dev/",
            f"https://raw.githubusercontent.com/sayanpal514-hue/FANCODE-AUTO-UPDATED-PLAYLIST/main/fancode.m3u?t={ts}",
            f"https://raw.githubusercontent.com/drmlive/fancode-live-events/refs/heads/main/fancode.m3u?t={ts}",
        ]
        for u in urls:
            txt = self._safe_fetch_text(u, timeout=8.0)
            if "#EXTM3U" in txt or "#EXTINF" in txt:
                parsed = parse_m3u(txt, default_category="Fancode", is_jiotv=False)
                live: list[LiveChannel] = []
                for ch in parsed:
                    label = f"{ch.name} {ch.category}".lower()
                    if any(w in label for w in _DEAD_EVENT_WORDS):
                        continue
                    ch.category = "Fancode"
                    ch.is_jiotv = False
                    live.append(ch)
                if live:
                    return live
        return []

    def _fetch_sony_liv(self, ts: int) -> list[LiveChannel]:
        txt = self._safe_fetch_text(
            f"https://raw.githubusercontent.com/sportlive18/Sonyliv-Playlist-Autoupdate/main/sony.m3u?t={ts}",
            timeout=8.0,
        )
        if not ("#EXTM3U" in txt or "#EXTINF" in txt):
            return []
        out: list[LiveChannel] = []
        for ch in parse_m3u(txt, default_category="Sony LIV", is_jiotv=False):
            ch.category = "Sony LIV"
            ch.is_jiotv = False
            if not ch.logo:
                ch.logo = get_sony_channel_logo(ch.name)
            out.append(ch)
        return out

    def _fetch_cricket_live(self) -> list[LiveChannel]:
        urls = [
            "https://raw.githubusercontent.com/srhady/willow-event/refs/heads/main/primevideo_sports.m3u",
            "https://raw.githubusercontent.com/srhady/willow-event/refs/heads/main/live_sports.m3u",
            "https://raw.githubusercontent.com/abusaeeidx/CricHd-playlists-Auto-Update-permanent/refs/heads/main/ALL.m3u",
        ]
        combined: list[LiveChannel] = []
        with ThreadPoolExecutor(max_workers=3, thread_name_prefix="mb-cricket") as pool:
            futs = [pool.submit(self._fetch_india_playlist, [u], "Cricket Live") for u in urls]
            for fut in futs:
                try:
                    combined.extend(fut.result())
                except Exception:
                    pass
        seen: set[tuple[str, str]] = set()
        out: list[LiveChannel] = []
        for ch in combined:
            label = f"{ch.name} {ch.category}".lower()
            if any(w in label for w in _DEAD_EVENT_WORDS):
                continue
            key = (ch.name.lower(), ch.stream_url)
            if key not in seen:
                seen.add(key)
                out.append(ch)
        return out

    def _fetch_waves(self) -> list[LiveChannel]:
        w = self._fetch_india_playlist(
            [
                "https://playlists-by-playztv.pages.dev/wavesno.m3u",
                "https://raw.githubusercontent.com/alex4528y/m3u/refs/heads/main/waves.m3u",
            ],
            "Waves",
        )
        d = self._fetch_india_playlist(["https://playlists-by-playztv.pages.dev/dangalp.m3u"], "Waves")
        seen: set[tuple[str, str]] = set()
        out: list[LiveChannel] = []
        for ch in w + d:
            key = (ch.name.lower(), ch.stream_url)
            if key not in seen:
                seen.add(key)
                out.append(ch)
        return out

    def _fetch_india_geo(self) -> list[LiveChannel]:
        """Exact port of LiveTvScreen.kt IN_GEO merged sections."""
        ts = int(time.time() * 1000)
        ordered_tasks: list[tuple[str, Callable[[], list[LiveChannel]]]] = [
            ("sony", lambda: self._fetch_sony_liv(ts)),
            ("fancode", lambda: self._fetch_fancode_live(ts)),
            ("cricket", self._fetch_cricket_live),
            (
                "sunxt",
                lambda: self._fetch_india_playlist(
                    [f"https://raw.githubusercontent.com/alexandermail371/cricfytv/refs/heads/main/sunxt.m3u?t={ts}"],
                    "SunXT",
                ),
            ),
            (
                "dishtv",
                lambda: self._fetch_india_playlist(
                    ["https://raw.githubusercontent.com/alex4528y/m3u/refs/heads/main/dishtv.m3u"],
                    "DishTV",
                ),
            ),
            ("waves", self._fetch_waves),
            (
                "lgtv",
                lambda: self._fetch_india_playlist(
                    ["https://raw.githubusercontent.com/himanshu-temp/m3u/main/lgtv.m3u"],
                    "LG TV",
                ),
            ),
            ("jio", lambda: self._fetch_jiotv_primary(ts)),
        ]
        results: dict[str, list[LiveChannel]] = {}
        with ThreadPoolExecutor(max_workers=6, thread_name_prefix="mb-in-geo") as pool:
            fut_map = {pool.submit(fn): key for key, fn in ordered_tasks}
            for fut in as_completed(fut_map):
                key = fut_map[fut]
                try:
                    results[key] = fut.result()
                except Exception:
                    results[key] = []

        merged: list[LiveChannel] = []
        seen_urls: set[str] = set()
        for key, _ in ordered_tasks:
            for ch in results.get(key, []):
                base_u = re.sub(r"[?&]__hdnea__=[^&]*", "", ch.stream_url)
                if base_u not in seen_urls:
                    seen_urls.add(base_u)
                    merged.append(ch)
        return merged

    def _fetch_anyfilm_tv(self) -> list[LiveChannel]:
        """Exact port of LiveTvScreen.kt AF (AnyFilm TV global + FAST TV categories)."""
        def fetch_primary() -> list[LiveChannel]:
            for u in (
                "https://tv-api.isplay.my.id/api/v1/playlist.m3u",
                "https://raw.githubusercontent.com/dhasap/dhanytv/main/dhanytv.m3u",
            ):
                txt = self._safe_fetch_text(u, timeout=10.0, extra_headers={"User-Agent": "Mozilla/5.0"})
                if "#EXTM3U" in txt or "#EXTINF" in txt:
                    parsed = parse_anyfilm_m3u(txt)
                    if parsed:
                        return parsed
            return []

        def fetch_cat(url: str, cat_name: str) -> list[LiveChannel]:
            txt = self._safe_fetch_text(url, timeout=10.0, extra_headers={"User-Agent": "Mozilla/5.0"})
            if "#EXTM3U" in txt or "#EXTINF" in txt:
                return parse_anyfilm_m3u(txt, override_category=cat_name)
            return []

        ordered_tasks: list[tuple[str, Callable[[], list[LiveChannel]]]] = [
            ("primary", fetch_primary),
            ("localnow", lambda: fetch_cat("https://www.apsattv.com/localnow.m3u", "Local Now")),
            ("vizio", lambda: fetch_cat("https://www.apsattv.com/vizio.m3u", "Vizio TV")),
            ("firetv", lambda: fetch_cat("https://www.apsattv.com/firetv.m3u", "Fire TV")),
            ("tdt", lambda: fetch_cat("https://www.tdtchannels.com/lists/tv.m3u", "TDT Global")),
        ]
        results: dict[str, list[LiveChannel]] = {}
        with ThreadPoolExecutor(max_workers=5, thread_name_prefix="mb-anyfilm") as pool:
            fut_map = {pool.submit(fn): key for key, fn in ordered_tasks}
            for fut in as_completed(fut_map):
                key = fut_map[fut]
                try:
                    results[key] = fut.result()
                except Exception:
                    results[key] = []

        merged: list[LiveChannel] = []
        seen: set[tuple[str, str]] = set()
        for key, _ in ordered_tasks:
            for ch in results.get(key, []):
                k = (ch.name.lower(), ch.stream_url)
                if k not in seen:
                    seen.add(k)
                    merged.append(ch)
        return merged

    def _fetch_iptv_org_country(self, code: str) -> list[LiveChannel]:
        country_param = code.lower()
        url = f"https://iptv-org.github.io/iptv/countries/{country_param}.m3u"
        txt = self._safe_fetch_text(url, timeout=10.0)
        if not ("#EXTM3U" in txt or "#EXTINF" in txt):
            return []
        parsed = parse_m3u(txt, default_category="General", is_jiotv=False)
        seen: set[tuple[str, str]] = set()
        out: list[LiveChannel] = []
        for ch in parsed:
            k = (ch.id, ch.name)
            if k not in seen:
                seen.add(k)
                out.append(ch)
        return out


class LiveTvWindow(Gtk.Window):
    """Fast dark GTK3 Live TV browser with country picker, AnyFilm TV, IN_GEO, DoH proxy & logos."""

    def __init__(
        self,
        parent: Gtk.Window,
        cache_dir: Path,
        data_dir: Path,
        player: PlayerBridge,
        show_toast: Callable[[str], None],
        prefs: Prefs | None = None,
        on_open_doh_settings: Callable[[], None] | None = None,
    ) -> None:
        super().__init__(title="MovieBox Live TV")
        self.set_transient_for(parent)
        self.set_default_size(1140, 690)
        self.get_style_context().add_class("mb-livetv")

        self.repo = LiveTvRepository(cache_dir, data_dir)
        self.proxy = LiveTvProxy()
        self.player = player
        self.show_toast = show_toast
        self.prefs = prefs
        self.on_open_doh_settings = on_open_doh_settings

        # Load saved region (default IN_GEO India Geo-Locked)
        def_code, def_name, def_flag = DEFAULT_LIVETV_REGION
        if self.prefs is not None:
            saved_code = str(self.prefs.get("livetv_country_code") or def_code)
            if saved_code == "IN_ALL":
                saved_code = "IN_GEO"
            self._current_region = saved_code
            self._current_region_name = str(self.prefs.get("livetv_country_name") or def_name)
            self._current_region_flag = str(self.prefs.get("livetv_country_flag") or def_flag)
        else:
            self._current_region = def_code
            self._current_region_name = def_name
            self._current_region_flag = def_flag

        self._all_channels: list[LiveChannel] = []
        self._search_index: list[tuple[str, str]] = []
        self._kids_flags: list[bool] = []
        self._filtered: list[LiveChannel] = []
        self._favorites: set[str] = self.repo.load_favorites()
        self._selected_category = "All"

        self._logo_cache: OrderedDict[str, GdkPixbuf.Pixbuf | None] = OrderedDict()
        self._badge_cache: dict[tuple[str, int], GdkPixbuf.Pixbuf | None] = {}
        self._logo_pending: set[str] = set()
        self._applied_logo_urls: set[str] = set()
        self._url_to_rows: dict[str, list[int]] = {}
        self._logo_timer = 0
        self._search_timer = 0
        self._populate_idle_id = 0
        self._filter_gen = 0
        self._rebuilding_categories = False
        self._closed = False
        self._play_seq = 0
        logo_workers = max(2, min(3, os.cpu_count() or 2))
        self._logo_pool = ThreadPoolExecutor(max_workers=logo_workers, thread_name_prefix="mb-tv-logo")

        self._build_ui()
        self.connect("key-press-event", self._on_key_press)
        self.connect("destroy", self._on_destroy)

        # Pre-warm ClearKey fallback DB in background
        threading.Thread(
            target=self.repo.prewarm_fallback_keys, daemon=True, name="mb-tv-keys-prewarm"
        ).start()

        # Auto-detect country on first run unless user manually picked one
        if self.prefs is not None and not self.prefs.get("livetv_user_manually_set", False):
            threading.Thread(
                target=self._auto_detect_region_bg, daemon=True, name="mb-tv-geodetect"
            ).start()

        self._load_region_async(self._current_region)

    def _auto_detect_region_bg(self) -> None:
        if self.prefs is None:
            return
        try:
            code, name, flag = auto_detect_livetv_region(self.prefs)
            if not self._closed and code != self._current_region and not self.prefs.get("livetv_user_manually_set", False):
                GLib.idle_add(self._apply_region_selection, code, name, flag, False)
        except Exception:
            pass

    def _region_pill_label(self) -> str:
        code = self._current_region
        if code == "IN_GEO":
            return f"{self._current_region_flag}  IN (GEO) ▾"
        if code == "AF":
            return "🎬  AnyFilm TV ▾"
        return f"{self._current_region_flag}  {code} ▾"

    def _build_ui(self) -> None:
        root = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=0)
        self.add(root)

        # ===== Modern Top Header Bar =====
        header = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        header.get_style_context().add_class("mb-tv-header")
        root.pack_start(header, False, False, 0)

        title_box = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        self._title_lbl = Gtk.Label(label=f"{self._current_region_flag}  {self._current_region_name}")
        self._title_lbl.get_style_context().add_class("mb-heading")
        title_box.pack_start(self._title_lbl, False, False, 0)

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
        header.pack_start(self.search_entry, True, True, 6)

        self._btn_country = Gtk.Button(label=self._region_pill_label())
        self._btn_country.get_style_context().add_class("mb-btn")
        self._btn_country.set_tooltip_text("Switch Country / Region (AnyFilm TV, India Geo-Locked, Worldwide)")
        self._btn_country.connect("clicked", lambda *_: self._show_country_dialog())
        header.pack_start(self._btn_country, False, False, 0)

        if self.on_open_doh_settings is not None:
            btn_dns = Gtk.Button(label="🌐 DNS")
            btn_dns.get_style_context().add_class("mb-btn")
            btn_dns.set_tooltip_text("Configure DNS-over-HTTPS (DoH) & benchmark providers")
            btn_dns.connect("clicked", lambda *_: self.on_open_doh_settings())
            header.pack_start(btn_dns, False, False, 0)

        btn_custom = Gtk.Button(label="＋ M3U")
        btn_custom.get_style_context().add_class("mb-btn")
        btn_custom.set_tooltip_text("Load a custom M3U URL or local playlist file")
        btn_custom.connect("clicked", lambda *_: self._load_custom_m3u_dialog())
        header.pack_start(btn_custom, False, False, 0)

        btn_refresh = Gtk.Button(label="↻")
        btn_refresh.get_style_context().add_class("mb-btn-icon")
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

        # ===== Main Split: Styled Categories Sidebar + Channel List =====
        paned = Gtk.Paned(orientation=Gtk.Orientation.HORIZONTAL)
        paned.set_position(235)
        root.pack_start(paned, True, True, 0)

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

        content_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=0)
        content_box.get_style_context().add_class("mb-tv-content")

        ch_sc = Gtk.ScrolledWindow()
        ch_sc.set_policy(Gtk.PolicyType.AUTOMATIC, Gtk.PolicyType.AUTOMATIC)

        # Columns: 0=idx, 1=star_text, 2=logo_pixbuf, 3=name_text, 4=category, 5=url, 6=star_fg
        self.store = Gtk.ListStore(int, str, GdkPixbuf.Pixbuf, str, str, str, str)
        self.tree = Gtk.TreeView(model=self.store)
        self.tree.set_headers_visible(True)
        self.tree.set_enable_search(False)
        self.tree.set_grid_lines(Gtk.TreeViewGridLines.HORIZONTAL)
        self.tree.set_fixed_height_mode(True)
        self.tree.connect("row-activated", self._on_channel_activated)
        self.tree.connect("button-press-event", self._on_tree_button_press)

        star_rend = Gtk.CellRendererText()
        star_rend.set_property("xalign", 0.5)
        star_rend.set_property("yalign", 0.5)
        star_rend.set_property("scale", 1.15)
        star_col = Gtk.TreeViewColumn("★", star_rend, text=1, foreground=6)
        star_col.set_sizing(Gtk.TreeViewColumnSizing.FIXED)
        star_col.set_fixed_width(42)
        star_col.set_alignment(0.5)
        self._star_col = star_col
        self.tree.append_column(star_col)

        logo_rend = Gtk.CellRendererPixbuf()
        logo_rend.set_fixed_size(LOGO_W + 8, LOGO_H + 8)
        logo_rend.set_property("xalign", 0.5)
        logo_rend.set_property("yalign", 0.5)
        logo_col = Gtk.TreeViewColumn("LOGO", logo_rend, pixbuf=2)
        logo_col.set_sizing(Gtk.TreeViewColumnSizing.FIXED)
        logo_col.set_fixed_width(LOGO_W + 18)
        logo_col.set_alignment(0.5)
        self.tree.append_column(logo_col)

        name_rend = Gtk.CellRendererText()
        name_rend.set_property("ellipsize", Pango.EllipsizeMode.END)
        name_rend.set_property("weight", Pango.Weight.SEMIBOLD)
        name_rend.set_property("ypad", 8)
        name_rend.set_property("xpad", 6)
        name_col = Gtk.TreeViewColumn("CHANNEL", name_rend, text=3)
        name_col.set_sizing(Gtk.TreeViewColumnSizing.FIXED)
        name_col.set_expand(True)
        name_col.set_resizable(True)
        name_col.set_fixed_width(460)
        name_col.set_min_width(240)
        self.tree.append_column(name_col)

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

    def _apply_region_selection(self, code: str, name: str, flag: str, manual: bool = True) -> bool:
        if self._closed:
            return False
        self._current_region = code
        self._current_region_name = name
        self._current_region_flag = flag or "🌐"
        if self.prefs is not None:
            updates = {
                "livetv_country_code": code,
                "livetv_country_name": name,
                "livetv_country_flag": self._current_region_flag,
            }
            if manual:
                updates["livetv_user_manually_set"] = True
            self.prefs.set_many(updates)
        self._title_lbl.set_text(f"{self._current_region_flag}  {self._current_region_name}")
        self._btn_country.set_label(self._region_pill_label())
        self.search_entry.set_text("")
        self._load_region_async(code)
        return False

    def _show_country_dialog(self) -> None:
        """Port of LiveTvScreen.kt SelectCountryDialog() with live search and AnyFilm TV pinned."""
        dlg = Gtk.Dialog(
            title="Select Country / Region",
            transient_for=self,
            flags=Gtk.DialogFlags.MODAL | Gtk.DialogFlags.DESTROY_WITH_PARENT,
        )
        dlg.get_style_context().add_class("mb-dialog")
        dlg.set_default_size(460, 560)

        box = dlg.get_content_area()
        box.set_spacing(10)
        box.set_border_width(14)

        search = Gtk.SearchEntry()
        search.set_placeholder_text("Search country (e.g. India, AnyFilm, USA, UK)…")
        search.get_style_context().add_class("mb-entry")
        box.pack_start(search, False, False, 0)

        status = Gtk.Label(label="Loading countries…")
        status.set_xalign(0.0)
        status.get_style_context().add_class("mb-muted")
        box.pack_start(status, False, False, 0)

        sc = Gtk.ScrolledWindow()
        sc.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.AUTOMATIC)
        listbox = Gtk.ListBox()
        listbox.set_selection_mode(Gtk.SelectionMode.SINGLE)
        sc.add(listbox)
        box.pack_start(sc, True, True, 0)

        dlg.add_button("Cancel", Gtk.ResponseType.CANCEL)
        dlg.add_button("Select", Gtk.ResponseType.OK)

        all_countries: list[CountryItem] = []
        shown_countries: list[CountryItem] = []

        def populate(query: str = "") -> None:
            nonlocal shown_countries
            for child in listbox.get_children():
                listbox.remove(child)
            q = query.strip().lower()
            shown_countries = [
                c
                for c in all_countries
                if not q or q in c.name.lower() or q in c.code.lower()
            ]
            selected_row = None
            for c in shown_countries:
                row = Gtk.ListBoxRow()
                hbox = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=10)
                hbox.set_margin_top(6)
                hbox.set_margin_bottom(6)
                hbox.set_margin_start(10)
                hbox.set_margin_end(10)

                is_cur = c.code == self._current_region
                lbl = Gtk.Label(label=f"{c.flag}   {c.name}")
                lbl.set_xalign(0.0)
                if is_cur:
                    lbl.set_markup(f'<b>{GLib.markup_escape_text(f"{c.flag}   {c.name}")}</b>')
                hbox.pack_start(lbl, True, True, 0)

                code_lbl = Gtk.Label(label=c.code)
                code_lbl.get_style_context().add_class("mb-cat-count")
                hbox.pack_end(code_lbl, False, False, 0)

                row.add(hbox)
                listbox.add(row)
                if is_cur:
                    selected_row = row

            listbox.show_all()
            if selected_row is not None:
                listbox.select_row(selected_row)
            status.set_text(f"{len(shown_countries)} regions available")

        def on_loaded(items: list[CountryItem]) -> bool:
            if not dlg.get_visible():
                return False
            all_countries.clear()
            all_countries.extend(items)
            populate(search.get_text())
            return False

        def on_row_activated(_lb, _row) -> None:
            dlg.response(Gtk.ResponseType.OK)

        search.connect("search-changed", lambda e: populate(e.get_text()))
        listbox.connect("row-activated", on_row_activated)

        dlg.show_all()
        search.grab_focus()

        threading.Thread(
            target=lambda: GLib.idle_add(on_loaded, self.repo.fetch_countries()),
            daemon=True,
            name="mb-tv-countries",
        ).start()

        resp = dlg.run()
        sel = listbox.get_selected_row()
        chosen = shown_countries[sel.get_index()] if (sel is not None and sel.get_index() < len(shown_countries)) else None
        dlg.destroy()

        if resp == Gtk.ResponseType.OK and chosen is not None:
            self._apply_region_selection(chosen.code, chosen.name, chosen.flag, manual=True)

    def _badge_for(self, name: str) -> GdkPixbuf.Pixbuf | None:
        key = (_channel_initials(name), _badge_color_idx(name))
        if key not in self._badge_cache:
            self._badge_cache[key] = _render_monogram_badge(key[0], key[1])
        return self._badge_cache[key]

    def _load_region_async(self, code: str, force: bool = False) -> None:
        doh_id, _ = get_doh_config()
        doh_name = get_doh_provider(doh_id).display_name
        self.status_lbl.set_text(f"Fetching {self._current_region_name} playlists ({doh_name})…")

        def worker() -> None:
            channels = self.repo.load_region(code, force_refresh=force)
            GLib.idle_add(self._on_channels_loaded, code, channels)

        threading.Thread(target=worker, daemon=True, name="mb-tv-load").start()

    def _on_channels_loaded(self, code: str, channels: list[LiveChannel]) -> bool:
        if self._closed or (code != self._current_region and code != "CUSTOM"):
            return False
        self._all_channels = channels
        self._search_index = [(c.name.lower(), c.category.lower()) for c in channels]
        self._kids_flags = [_is_kids_channel(c.name, c.category) for c in channels]
        self.count_badge.set_text(f"{len(channels):,}")
        self._selected_category = "All"
        self._rebuild_categories()
        self._apply_filters()
        if channels:
            self.status_lbl.set_text(
                f"Loaded {len(channels):,} channels ({self._current_region_name}) — "
                f"double-click or Enter to play in {self.player.active_player_label()}"
            )
        else:
            self.status_lbl.set_text(
                f"No channels available for {self._current_region_name}. Try Refresh or pick another country."
            )
        return False

    def _rebuild_categories(self) -> None:
        self._rebuilding_categories = True
        try:
            self._rebuild_categories_inner()
        finally:
            self._rebuilding_categories = False

    def _rebuild_categories_inner(self) -> None:
        for child in self.cat_list.get_children():
            self.cat_list.remove(child)

        counts: dict[str, int] = {}
        kids_count = 0
        for i, ch in enumerate(self._all_channels):
            counts[ch.category] = counts.get(ch.category, 0) + 1
            if self._kids_flags[i]:
                kids_count += 1
        if kids_count > 0:
            counts["Kids"] = kids_count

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
        if self._rebuilding_categories or row is None:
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
    def _star_cell(is_fav: bool) -> tuple[str, str]:
        return ("★", "#F9E2AF") if is_fav else ("☆", "#585B70")

    def _cancel_pending_populate(self) -> None:
        if self._populate_idle_id:
            GLib.source_remove(self._populate_idle_id)
            self._populate_idle_id = 0

    def _append_channel_rows(self, start: int, end: int) -> None:
        favs = self._favorites
        logo_cache = self._logo_cache
        append = self.store.append
        filtered = self._filtered
        for idx in range(start, end):
            ch = filtered[idx]
            is_fav = ch.stream_url in favs
            star_txt, star_fg = self._star_cell(is_fav)
            logo_url = ch.logo or ""
            pixbuf = logo_cache.get(logo_url) if logo_url else None
            if pixbuf is not None:
                self._applied_logo_urls.add(logo_url)
            else:
                pixbuf = self._badge_for(ch.name)
            if logo_url:
                self._url_to_rows.setdefault(logo_url, []).append(idx)
            append([idx, star_txt, pixbuf, ch.name, ch.category, ch.stream_url, star_fg])

    def _apply_filters(self) -> None:
        self._cancel_pending_populate()
        self._filter_gen += 1
        gen = self._filter_gen

        q = self.search_entry.get_text().strip().lower()
        cat = self._selected_category
        self._filtered = []
        self._url_to_rows = {}
        self._applied_logo_urls.clear()

        favs = self._favorites
        kids_flags = self._kids_flags
        search_idx = self._search_index

        for i, ch in enumerate(self._all_channels):
            if cat == "★ Favorites" and ch.stream_url not in favs:
                continue
            elif cat == "Kids":
                if not kids_flags[i]:
                    continue
            elif cat not in ("All", "★ Favorites") and ch.category != cat:
                continue
            if q:
                n_low, c_low = search_idx[i]
                if q not in n_low and q not in c_low:
                    continue
            self._filtered.append(ch)

        total = len(self._filtered)
        self.tree.set_model(None)
        self.store.clear()

        initial_batch = min(total, 150) if total > 300 else total
        self._append_channel_rows(0, initial_batch)
        self.tree.set_model(self.store)
        self._schedule_logos()
        self.status_lbl.set_text(
            f"Showing {total:,} of {len(self._all_channels):,} channels"
        )

        if initial_batch < total:
            cursor = [initial_batch]

            def _pump_batch() -> bool:
                if self._closed or gen != self._filter_gen:
                    self._populate_idle_id = 0
                    return False
                start = cursor[0]
                end = min(total, start + 350)
                self._append_channel_rows(start, end)
                cursor[0] = end
                if end >= total:
                    self._populate_idle_id = 0
                    return False
                return True

            self._populate_idle_id = GLib.idle_add(_pump_batch)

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
                if url not in self._applied_logo_urls:
                    self._apply_logo(url)
            elif url not in self._logo_pending and not is_host_recently_dead(url):
                self._logo_pending.add(url)
                self._logo_pool.submit(self._fetch_logo, url)
        return False

    def _fetch_logo(self, url: str) -> None:
        """Fetch and decode logo pixbuf off-thread so disk I/O and decompression never block GTK."""
        cache_file = self.repo.logo_cache_path(url)
        try:
            if cache_file.is_file() and (time.time() - cache_file.stat().st_mtime) < LOGO_CACHE_TTL_SEC:
                pb = GdkPixbuf.Pixbuf.new_from_file(str(cache_file))
                GLib.idle_add(self._on_logo_ready, url, pb)
                return
            data = fetch_bytes(
                url,
                headers={
                    "Accept": "image/webp,image/png,image/jpeg,image/*,*/*;q=0.8",
                    "Referer": _logo_referer_for_url(url),
                },
                timeout=4.0,
            )
            loader = GdkPixbuf.PixbufLoader()
            loader.connect("size-prepared", self._fit_logo)
            try:
                loader.write(data)
            finally:
                loader.close()
            raw_pb = loader.get_pixbuf()
            if raw_pb is not None:
                sw, sh = raw_pb.get_width(), raw_pb.get_height()
                max_w, max_h = LOGO_W - 10, LOGO_H - 8
                if sw > max_w or sh > max_h:
                    scale = min(max_w / sw, max_h / sh)
                    nw = max(1, int(round(sw * scale)))
                    nh = max(1, int(round(sh * scale)))
                    scaled = raw_pb.scale_simple(nw, nh, GdkPixbuf.InterpType.BILINEAR)
                    if scaled is not None:
                        raw_pb = scaled
            GLib.idle_add(self._on_logo_decoded_ready, url, raw_pb, cache_file)
        except Exception:
            mark_host_dead(url, ttl=60.0)
            GLib.idle_add(self._on_logo_ready, url, None)

    @staticmethod
    def _save_logo_cache_bg(pixbuf: GdkPixbuf.Pixbuf, cache_file: Path) -> None:
        try:
            pixbuf.savev(str(cache_file), "png", [], [])
        except Exception:
            pass

    def _on_logo_decoded_ready(
        self, url: str, raw_pb: GdkPixbuf.Pixbuf | None, cache_file: Path
    ) -> bool:
        if self._closed:
            return False
        pixbuf: GdkPixbuf.Pixbuf | None = None
        if raw_pb is not None:
            try:
                pixbuf = _frame_logo_pixbuf(raw_pb)
                self._logo_pool.submit(self._save_logo_cache_bg, pixbuf, cache_file)
            except Exception:
                pixbuf = raw_pb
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
        all_applied = True
        store_len = len(self.store)
        for row_idx in rows:
            if row_idx < store_len:
                itr = self.store.get_iter(Gtk.TreePath.new_from_indices([row_idx]))
                if itr is not None:
                    self.store.set_value(itr, 2, pixbuf)
            else:
                all_applied = False
        if all_applied:
            self._applied_logo_urls.add(url)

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
        self._play_seq += 1
        self._start_channel_attempt(ch, attempt=1, seq=self._play_seq)

    def _start_channel_attempt(self, ch: LiveChannel, attempt: int, seq: int) -> None:
        if self._closed or seq != self._play_seq:
            return
        if attempt == 1:
            self.status_lbl.set_text(f"Preparing {ch.name} (DoH + token)…")
        else:
            self.status_lbl.set_text(f"Re-resolving {ch.name} (Attempt {attempt}/3)…")

        def worker() -> None:
            try:
                play_url, hdrs, clearkey = self.repo.prepare_playback(
                    ch, self.proxy, force_fresh=(attempt > 1)
                )
                GLib.idle_add(
                    self._launch_prepared_channel,
                    ch,
                    play_url,
                    hdrs,
                    clearkey,
                    attempt,
                    seq,
                )
            except Exception as exc:
                if attempt < 3 and not self._closed and seq == self._play_seq:
                    GLib.idle_add(
                        self.status_lbl.set_text,
                        f"{ch.name} failed ({exc}); retrying ({attempt + 1}/3) in 3.5s…",
                    )
                    time.sleep(3.5)
                    if not self._closed and seq == self._play_seq:
                        GLib.idle_add(self._start_channel_attempt, ch, attempt + 1, seq)
                else:
                    GLib.idle_add(self.status_lbl.set_text, f"Failed to prepare {ch.name}: {exc}")

        threading.Thread(target=worker, daemon=True, name="mb-tv-play").start()

    def _launch_prepared_channel(
        self,
        ch: LiveChannel,
        play_url: str,
        hdrs: list[tuple[str, str]],
        clearkey: tuple[str, str] | None,
        attempt: int,
        seq: int,
    ) -> bool:
        if self._closed or seq != self._play_seq:
            return False
        suffix = f" (Attempt {attempt}/3)" if attempt > 1 else ""
        self.status_lbl.set_text(f"Launching {ch.name} in {self.player.active_player_label()}{suffix}…")

        def on_quick_fail(reason: str) -> bool:
            if self._closed or seq != self._play_seq or attempt >= 3:
                return False
            GLib.idle_add(
                self.status_lbl.set_text,
                f"{ch.name} dropped ({reason[:60]}); re-resolving ({attempt + 1}/3)…",
            )

            def delayed_retry() -> None:
                time.sleep(3.5)
                if not self._closed and seq == self._play_seq:
                    GLib.idle_add(self._start_channel_attempt, ch, attempt + 1, seq)

            threading.Thread(target=delayed_retry, daemon=True, name="mb-tv-retry").start()
            return True

        self.player.open_video(
            url=play_url,
            headers=hdrs,
            title=f"Live TV: {ch.name}",
            clearkey=clearkey,
            is_live=True,
            on_quick_fail=on_quick_fail,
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
            star_txt, star_fg = self._star_cell(is_fav)
            self.store.set_value(itr, 1, star_txt)
            self.store.set_value(itr, 6, star_fg)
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
                chs = parse_anyfilm_m3u(txt) or parse_m3u(txt, default_category="Custom M3U")
                GLib.idle_add(self._on_channels_loaded, "CUSTOM", chs)
            except Exception as exc:
                GLib.idle_add(self.status_lbl.set_text, f"Failed to load M3U: {exc}")

        threading.Thread(target=worker, daemon=True, name="mb-tv-custom").start()

    def _on_destroy(self, *_args) -> None:
        self._closed = True
        self._cancel_pending_populate()
        if self._logo_timer:
            GLib.source_remove(self._logo_timer)
            self._logo_timer = 0
        if self._search_timer:
            GLib.source_remove(self._search_timer)
            self._search_timer = 0
        self.proxy.shutdown()
        self._logo_pool.shutdown(wait=False, cancel_futures=True)
