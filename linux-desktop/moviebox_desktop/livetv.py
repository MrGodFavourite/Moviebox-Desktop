"""Modern dark GTK3 Live TV browser with channel logos, disk cache, and monogram fallbacks."""

from __future__ import annotations

import hashlib
import json
import math
import os
import re
import threading
import time
import urllib.parse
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

from .doh import fetch_bytes, fetch_text
from .player import PlayerBridge

CACHE_EXPIRY_SEC = 6 * 3600
LOGO_W = 54
LOGO_H = 36
LOGO_CACHE_TTL_SEC = 7 * 24 * 3600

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


def _channel_initials(name: str) -> str:
    cleaned = re.sub(r"[^A-Za-z0-9\s]", " ", name or "TV")
    # Strip common pipe/quality noise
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


def _badge_color_for(name: str) -> tuple[float, float, float]:
    digest = hashlib.md5(name.encode("utf-8", errors="ignore")).digest()
    return _BADGE_COLORS[digest[0] % len(_BADGE_COLORS)]


def _rounded_rect_path(ctx, x: float, y: float, w: float, h: float, r: float) -> None:
    ctx.new_sub_path()
    ctx.arc(x + w - r, y + r, r, -math.pi / 2, 0)
    ctx.arc(x + w - r, y + h - r, r, 0, math.pi / 2)
    ctx.arc(x + r, y + h - r, r, math.pi / 2, math.pi)
    ctx.arc(x + r, y + r, r, math.pi, 3 * math.pi / 2)
    ctx.close_path()


def _render_monogram_badge(name: str) -> GdkPixbuf.Pixbuf | None:
    """Draws a crisp 54x36 rounded monogram pill badge for channels without a logo yet."""
    if not _HAS_CAIRO:
        return None
    surface = cairo.ImageSurface(cairo.FORMAT_ARGB32, LOGO_W, LOGO_H)
    ctx = cairo.Context(surface)

    r, g, b = _badge_color_for(name)
    _rounded_rect_path(ctx, 1, 1, LOGO_W - 2, LOGO_H - 2, 7)
    ctx.set_source_rgba(r, g, b, 0.92)
    ctx.fill_preserve()
    ctx.set_source_rgba(1.0, 1.0, 1.0, 0.16)
    ctx.set_line_width(1.0)
    ctx.stroke()

    initials = _channel_initials(name)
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

    # Light-neutral translucent tile so both dark and white broadcaster logos remain legible
    _rounded_rect_path(ctx, 1, 1, LOGO_W - 2, LOGO_H - 2, 7)
    ctx.set_source_rgba(0.95, 0.96, 0.98, 0.92)
    ctx.fill_preserve()
    ctx.set_source_rgba(1.0, 1.0, 1.0, 0.25)
    ctx.set_line_width(1.0)
    ctx.stroke()

    # Clip logo inside rounded rectangle with slight padding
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
    """Parses standard M3U/M3U8, #EXTVLCOPT, #KODIPROP ClearKey, and pipe-header streams."""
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
                if ":" in val and not val.startswith("http"):
                    kid, key = val.split(":", 1)
                    cur_key_id = kid.strip()
                    cur_key = key.strip()
        elif line.startswith("http://") or line.startswith("https://"):
            url, pipe_hdrs = _parse_pipe_headers(line)
            if url.startswith("https://cdns.jp-primehome.com:8000"):
                url = url.replace("https://", "http://", 1)
            merged_hdrs = dict(cur_headers)
            merged_hdrs.update(pipe_hdrs)
            if cur_cookie and "Cookie" not in merged_hdrs:
                merged_hdrs["Cookie"] = cur_cookie
            if "sonyliv" in url.lower() and "Referer" not in merged_hdrs:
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
                    is_jiotv=is_jiotv,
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


class LiveTvRepository:
    """Fetches and caches all Live TV sources and logos with Cloudflare DoH."""

    def __init__(self, cache_dir: Path, data_dir: Path) -> None:
        self.cache_dir = cache_dir / "livetv"
        self.logo_dir = self.cache_dir / "logos"
        self.cache_dir.mkdir(parents=True, exist_ok=True)
        self.logo_dir.mkdir(parents=True, exist_ok=True)
        self.fav_path = data_dir / "livetv_favorites.json"

    def logo_cache_path(self, url: str) -> Path:
        digest = hashlib.sha1(url.encode("utf-8", errors="ignore")).hexdigest()
        return self.logo_dir / f"{digest}.png"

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
            txt = fetch_text(url, timeout=10.0)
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
            raw = json.loads(fetch_text(f"https://jiotv-api.manishjaiswal.workers.dev/?t={now}", timeout=10.0))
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
                out.append(
                    LiveChannel(
                        id=str(it.get("id") or f"jio_{len(out)}"),
                        name=name,
                        stream_url=url,
                        category=str(it.get("category") or it.get("cat") or "JioTV"),
                        logo=str(it.get("logo") or "").strip() or None,
                        is_jiotv=True,
                        key_id=str(it.get("keyId") or "").strip() or None,
                        key=str(it.get("key") or "").strip() or None,
                        cookie=cookie,
                        headers=hdrs,
                    )
                )
            return out
        except Exception:
            return []

    def _fetch_india_all(self) -> list[LiveChannel]:
        ts = int(time.time())
        tasks: list[Callable[[], list[LiveChannel]]] = [
            self._fetch_manish_worker,
            lambda: self._fetch_first_working_m3u(
                [
                    "https://tghub.lindahicks827.workers.dev/",
                    "https://master.ranasufyan5205007.workers.dev/jiotvplus.m3u?token=jiotvplus",
                    "https://master.ranasufyan5205007.workers.dev/jiotv.m3u?token=jiotv",
                    f"https://still-haze-50d5.lindahicks827.workers.dev/playlist.m3u?t={ts}",
                ],
                "JioTV",
                is_jiotv=True,
            ),
            lambda: self._safe_m3u(f"https://raw.githubusercontent.com/sportlive18/sportlink-update/main/zio.m3u?t={ts}", "JioTV", True),
            lambda: self._fetch_first_working_m3u(
                [
                    "https://fancodeyash.mehengipadegi.workers.dev/",
                    f"https://raw.githubusercontent.com/sayanpal514-hue/FANCODE-AUTO-UPDATED-PLAYLIST/main/fancode.m3u?t={ts}",
                    f"https://raw.githubusercontent.com/drmlive/fancode-live-events/refs/heads/main/fancode.m3u?t={ts}",
                ],
                "FanCode",
            ),
            lambda: self._safe_m3u(f"https://raw.githubusercontent.com/sportlive18/Sonyliv-Playlist-Autoupdate/main/sony.m3u?t={ts}", "SonyLIV"),
            lambda: self._safe_m3u(f"https://raw.githubusercontent.com/alexandermail371/cricfytv/refs/heads/main/sunxt.m3u?t={ts}", "SunXT"),
            lambda: self._safe_m3u("https://raw.githubusercontent.com/srhady/willow-event/refs/heads/main/live_sports.m3u", "Sports"),
            lambda: self._safe_m3u("https://raw.githubusercontent.com/srhady/willow-event/refs/heads/main/primevideo_sports.m3u", "Sports"),
            lambda: self._safe_m3u("https://raw.githubusercontent.com/abusaeeidx/CricHd-playlists-Auto-Update-permanent/refs/heads/main/ALL.m3u", "Sports"),
            lambda: self._safe_m3u("https://raw.githubusercontent.com/alex4528y/m3u/refs/heads/main/dishtv.m3u", "DishTV"),
            lambda: self._fetch_first_working_m3u(
                [
                    "https://playlists-by-playztv.pages.dev/wavesno.m3u",
                    "https://raw.githubusercontent.com/alex4528y/m3u/refs/heads/main/waves.m3u",
                ],
                "Waves",
            ),
            lambda: self._safe_m3u("https://playlists-by-playztv.pages.dev/dangalp.m3u", "Waves"),
            lambda: self._safe_m3u("https://raw.githubusercontent.com/himanshu-temp/m3u/main/lgtv.m3u", "LG TV"),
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
                        if ch.stream_url not in seen_urls:
                            seen_urls.add(ch.stream_url)
                            merged.append(ch)
                except Exception:
                    pass
        return merged


class LiveTvWindow(Gtk.Window):
    """Modern dark GTK3 Live TV browser with cached channel logos and monogram fallbacks."""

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
        self.player = player
        self.show_toast = show_toast

        self._all_channels: list[LiveChannel] = []
        self._filtered: list[LiveChannel] = []
        self._favorites: set[str] = self.repo.load_favorites()
        self._selected_category = "All"
        self._current_region = "IN_ALL"

        self._logo_cache: dict[str, GdkPixbuf.Pixbuf | None] = {}
        self._badge_cache: dict[str, GdkPixbuf.Pixbuf | None] = {}
        self._logo_pending: set[str] = set()
        self._url_to_rows: dict[str, list[int]] = {}
        self._logo_timer = 0
        self._closed = False
        self._logo_pool = ThreadPoolExecutor(max_workers=6, thread_name_prefix="mb-tv-logo")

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
        self.search_entry.connect("search-changed", lambda *_: self._apply_filters())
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

        # Channel List Area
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
        self.tree.set_fixed_height_mode(False)
        self.tree.connect("row-activated", self._on_channel_activated)
        self.tree.connect("button-press-event", self._on_tree_button_press)

        # ★ Favorite column
        star_rend = Gtk.CellRendererText()
        star_rend.set_property("xalign", 0.5)
        star_rend.set_property("yalign", 0.5)
        star_col = Gtk.TreeViewColumn("★", star_rend, markup=1)
        star_col.set_min_width(42)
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
        logo_col.set_min_width(LOGO_W + 16)
        logo_col.set_alignment(0.5)
        self.tree.append_column(logo_col)

        # Channel Name column
        name_rend = Gtk.CellRendererText()
        name_rend.set_property("ellipsize", Pango.EllipsizeMode.END)
        name_rend.set_property("ypad", 8)
        name_rend.set_property("xpad", 6)
        name_col = Gtk.TreeViewColumn("CHANNEL", name_rend, markup=3)
        name_col.set_expand(True)
        name_col.set_resizable(True)
        name_col.set_min_width(280)
        self.tree.append_column(name_col)

        # Category column
        cat_rend = Gtk.CellRendererText()
        cat_rend.set_property("ellipsize", Pango.EllipsizeMode.END)
        cat_rend.set_property("ypad", 8)
        cat_rend.set_property("xpad", 8)
        cat_rend.set_property("foreground", "#A0A8C5")
        cat_col = Gtk.TreeViewColumn("CATEGORY", cat_rend, text=4)
        cat_col.set_resizable(True)
        cat_col.set_min_width(150)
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
        key = _channel_initials(name) + "|" + str(hash(name) % 8)
        if key not in self._badge_cache:
            self._badge_cache[key] = _render_monogram_badge(name)
        return self._badge_cache[key]

    def _load_region_async(self, code: str, force: bool = False) -> None:
        self.status_lbl.set_text("Fetching India Live TV playlists (with Cloudflare DoH fallback)…")

        def worker() -> None:
            channels = self.repo.load_region(code, force_refresh=force)
            GLib.idle_add(self._on_channels_loaded, code, channels)

        threading.Thread(target=worker, daemon=True, name="mb-tv-load").start()

    def _on_channels_loaded(self, code: str, channels: list[LiveChannel]) -> bool:
        if code != self._current_region and code != "CUSTOM":
            return False
        self._all_channels = channels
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
        self.store.clear()

        for ch in self._all_channels:
            if cat == "★ Favorites" and ch.stream_url not in self._favorites:
                continue
            elif cat not in ("All", "★ Favorites") and ch.category != cat:
                continue
            if q and q not in ch.name.lower() and q not in ch.category.lower():
                continue

            idx = len(self._filtered)
            self._filtered.append(ch)
            is_fav = ch.stream_url in self._favorites
            logo_url = ch.logo or ""
            pixbuf = self._logo_cache.get(logo_url) if logo_url else None
            if pixbuf is None:
                pixbuf = self._badge_for(ch.name)
            if logo_url:
                self._url_to_rows.setdefault(logo_url, []).append(idx)

            self.store.append(
                [idx, self._star_markup(is_fav), pixbuf, self._name_markup(ch), ch.category, ch.stream_url]
            )

        self._schedule_logos()
        self.status_lbl.set_text(
            f"Showing {len(self._filtered):,} of {len(self._all_channels):,} channels"
        )

    def _schedule_logos(self, *_args) -> None:
        if not self._logo_timer and not self._closed:
            self._logo_timer = GLib.timeout_add(90, self._load_visible_logos)

    def _load_visible_logos(self) -> bool:
        self._logo_timer = 0
        visible = self.tree.get_visible_range()
        if not visible:
            return False
        first, last = (p.get_indices()[0] for p in visible)
        end = min(len(self._filtered), last + 8)
        for ch in self._filtered[max(0, first - 2) : end]:
            url = (ch.logo or "").strip()
            if not url.startswith(("http://", "https://")):
                continue
            if url in self._logo_cache:
                self._apply_logo(url)
            elif url not in self._logo_pending:
                self._logo_pending.add(url)
                self._logo_pool.submit(self._fetch_logo, url)
        return False

    def _fetch_logo(self, url: str) -> None:
        pixbuf: GdkPixbuf.Pixbuf | None = None
        cache_file = self.repo.logo_cache_path(url)
        try:
            # 1. Fast disk cache lookup
            if cache_file.is_file() and (time.time() - cache_file.stat().st_mtime) < LOGO_CACHE_TTL_SEC:
                pixbuf = GdkPixbuf.Pixbuf.new_from_file(str(cache_file))
            else:
                # 2. Fetch via urllib + Cloudflare DoH fallback
                data = fetch_bytes(
                    url,
                    headers={"Accept": "image/avif,image/webp,image/png,image/svg+xml,image/*,*/*;q=0.8"},
                    timeout=8.0,
                )
                loader = GdkPixbuf.PixbufLoader()
                loader.connect("size-prepared", self._fit_logo)
                try:
                    loader.write(data)
                finally:
                    loader.close()
                raw_pb = loader.get_pixbuf()
                if raw_pb is not None:
                    framed = _frame_logo_pixbuf(raw_pb)
                    pixbuf = framed
                    try:
                        framed.savev(str(cache_file), "png", [], [])
                    except Exception:
                        pass
        except Exception:
            pixbuf = None
        GLib.idle_add(self._on_logo_ready, url, pixbuf)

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
        # Single-click on the ★ column toggles favorite immediately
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
        hdrs = list(ch.headers.items())
        clearkey = (ch.key_id or "", ch.key or "") if ch.key else None
        self.status_lbl.set_text(f"Launching {ch.name} in {self.player.active_player_label()}…")
        self.player.open_video(
            url=ch.stream_url,
            headers=hdrs,
            title=f"Live TV: {ch.name}",
            clearkey=clearkey,
        )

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
                    txt = fetch_text(val, timeout=15.0)
                chs = parse_m3u(txt, default_category="Custom M3U")
                GLib.idle_add(self._on_channels_loaded, "CUSTOM", chs)
            except Exception as exc:
                GLib.idle_add(self.status_lbl.set_text, f"Failed to load M3U: {exc}")

        threading.Thread(target=worker, daemon=True, name="mb-tv-custom").start()

    def _on_destroy(self, *_args) -> None:
        self._closed = True
        if self._logo_timer:
            GLib.source_remove(self._logo_timer)
        self._logo_pool.shutdown(wait=False, cancel_futures=True)
