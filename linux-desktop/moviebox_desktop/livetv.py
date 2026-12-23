"""Lightweight native GTK3 Live TV window porting all sources and features from LiveTvScreen.kt."""

from __future__ import annotations

import json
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
gi.require_version("GdkPixbuf", "2.0")
from gi.repository import GdkPixbuf, GLib, Gtk

from .doh import fetch_bytes, fetch_text
from .player import PlayerBridge

CACHE_EXPIRY_SEC = 6 * 3600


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
    """Fetches and caches all Live TV sources from LiveTvScreen.kt with Cloudflare DoH."""

    def __init__(self, cache_dir: Path, data_dir: Path) -> None:
        self.cache_dir = cache_dir / "livetv"
        self.cache_dir.mkdir(parents=True, exist_ok=True)
        self.fav_path = data_dir / "livetv_favorites.json"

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

    def fetch_countries(self) -> list[tuple[str, str]]:
        """Returns list of (code, label) with India & Global pinned at top."""
        pinned = [
            ("IN_ALL", "🇮🇳 India (All-in-One: JioTV, FanCode, SonyLIV, Sports, DishTV)"),
            ("GLOBAL", "🌍 Global Free TV (Fire TV, Local Now, Vizio, TDT, DhanyTV)"),
        ]
        try:
            raw = json.loads(fetch_text("https://iptv-org.github.io/api/countries.json", timeout=10.0))
            others: list[tuple[str, str]] = []
            for c in raw:
                code = str(c.get("code") or "").strip().upper()
                name = str(c.get("name") or "").strip()
                flag = str(c.get("flag") or "").strip()
                if code and name:
                    others.append((code, f"{flag} {name}".strip()))
            others.sort(key=lambda x: x[1])
            return pinned + others
        except Exception:
            return pinned + [
                ("IN", "🇮🇳 India (iptv-org)"),
                ("US", "🇺🇸 United States"),
                ("GB", "🇬🇧 United Kingdom"),
                ("CA", "🇨🇦 Canada"),
                ("AU", "🇦🇺 Australia"),
            ]

    def load_region(self, code: str, force_refresh: bool = False) -> list[LiveChannel]:
        if not force_refresh:
            cached = self.load_cached(code)
            if cached:
                return cached

        if code == "IN_ALL":
            channels = self._fetch_india_all()
        elif code == "GLOBAL":
            channels = self._fetch_global_all()
        else:
            channels = self._fetch_iptv_org_country(code)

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

    def _fetch_global_all(self) -> list[LiveChannel]:
        tasks: list[Callable[[], list[LiveChannel]]] = [
            lambda: self._safe_m3u("https://www.apsattv.com/localnow.m3u", "Local Now"),
            lambda: self._safe_m3u("https://www.apsattv.com/vizio.m3u", "Vizio TV"),
            lambda: self._safe_m3u("https://www.apsattv.com/firetv.m3u", "Fire TV"),
            lambda: self._safe_m3u("https://www.tdtchannels.com/lists/tv.m3u", "TDT Global"),
            lambda: self._fetch_first_working_m3u(
                [
                    "https://tv-api.isplay.my.id/api/v1/playlist.m3u",
                    "https://raw.githubusercontent.com/dhasap/dhanytv/main/dhanytv.m3u",
                ],
                "Global IPTV",
            ),
        ]
        return self._run_parallel(tasks)

    def _fetch_iptv_org_country(self, code: str) -> list[LiveChannel]:
        return self._safe_m3u(f"https://iptv-org.github.io/iptv/countries/{code.lower()}.m3u", code.upper())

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
    """Lightweight GTK3 Live TV browser that opens any channel in mpv or the chosen video player."""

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
        self.set_default_size(1020, 640)
        self.get_style_context().add_class("mb-livetv")

        self.repo = LiveTvRepository(cache_dir, data_dir)
        self.player = player
        self.show_toast = show_toast

        self._countries: list[tuple[str, str]] = []
        self._all_channels: list[LiveChannel] = []
        self._filtered: list[LiveChannel] = []
        self._favorites: set[str] = self.repo.load_favorites()
        self._selected_category = "All"
        self._current_region = "IN_ALL"
        self._logo_cache: dict[str, GdkPixbuf.Pixbuf] = {}
        self._logo_pool = ThreadPoolExecutor(max_workers=4, thread_name_prefix="mb-tv-logo")

        self._build_ui()
        self.connect("destroy", self._on_destroy)
        self._load_countries_async()

    def _build_ui(self) -> None:
        root = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
        root.set_border_width(10)
        self.add(root)

        # Top control bar
        top = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        root.pack_start(top, False, False, 0)

        self.region_combo = Gtk.ComboBoxText()
        self.region_combo.append("IN_ALL", "🇮🇳 India (All-in-One)")
        self.region_combo.append("GLOBAL", "🌍 Global Free TV")
        self.region_combo.set_active_id("IN_ALL")
        self.region_combo.connect("changed", self._on_region_changed)
        top.pack_start(self.region_combo, False, False, 0)

        self.search_entry = Gtk.SearchEntry()
        self.search_entry.set_placeholder_text("Search channels...")
        self.search_entry.get_style_context().add_class("mb-entry")
        self.search_entry.connect("search-changed", lambda *_: self._apply_filters())
        top.pack_start(self.search_entry, True, True, 0)

        btn_custom = Gtk.Button(label="Load M3U")
        btn_custom.get_style_context().add_class("mb-btn")
        btn_custom.connect("clicked", lambda *_: self._load_custom_m3u_dialog())
        top.pack_start(btn_custom, False, False, 0)

        btn_refresh = Gtk.Button(label="Refresh")
        btn_refresh.get_style_context().add_class("mb-btn")
        btn_refresh.connect("clicked", lambda *_: self._load_region_async(self._current_region, force=True))
        top.pack_start(btn_refresh, False, False, 0)

        btn_player = Gtk.Button(label=f"Player: {self.player.active_player_label()}")
        btn_player.get_style_context().add_class("mb-btn")
        btn_player.connect("clicked", lambda *_: (self.player.pick_player(), btn_player.set_label(f"Player: {self.player.active_player_label()}")))
        self._btn_player = btn_player
        top.pack_start(btn_player, False, False, 0)

        # Main split: Categories on left, Channels list on right
        paned = Gtk.Paned(orientation=Gtk.Orientation.HORIZONTAL)
        paned.set_position(200)
        root.pack_start(paned, True, True, 0)

        cat_sc = Gtk.ScrolledWindow()
        cat_sc.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.AUTOMATIC)
        self.cat_list = Gtk.ListBox()
        self.cat_list.connect("row-selected", self._on_category_selected)
        cat_sc.add(self.cat_list)
        paned.pack1(cat_sc, False, False)

        # Channels TreeView (fast & ultra-low RAM even with 2,000+ channels!)
        ch_sc = Gtk.ScrolledWindow()
        ch_sc.set_policy(Gtk.PolicyType.AUTOMATIC, Gtk.PolicyType.AUTOMATIC)
        # Columns: index, star, name, category, url
        self.store = Gtk.ListStore(int, str, str, str, str)
        self.tree = Gtk.TreeView(model=self.store)
        self.tree.set_headers_visible(True)
        self.tree.set_enable_search(False)
        self.tree.connect("row-activated", self._on_channel_activated)

        for idx, (title, expand, width) in enumerate(
            [("★", False, 34), ("Channel", True, 320), ("Category", False, 160)]
        ):
            renderer = Gtk.CellRendererText()
            col = Gtk.TreeViewColumn(title, renderer, text=idx + 1)
            col.set_resizable(True)
            col.set_expand(expand)
            col.set_min_width(width)
            self.tree.append_column(col)

        ch_sc.add(self.tree)
        paned.pack2(ch_sc, True, False)

        # Bottom action / status bar
        bottom = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        root.pack_start(bottom, False, False, 0)

        self.status_lbl = Gtk.Label(label="Loading Live TV channels...")
        self.status_lbl.set_xalign(0.0)
        self.status_lbl.get_style_context().add_class("mb-muted")
        bottom.pack_start(self.status_lbl, True, True, 0)

        btn_fav = Gtk.Button(label="★ Favorite")
        btn_fav.get_style_context().add_class("mb-btn")
        btn_fav.connect("clicked", lambda *_: self._toggle_selected_favorite())
        bottom.pack_start(btn_fav, False, False, 0)

        btn_play = Gtk.Button(label="▶ Play Selected")
        btn_play.get_style_context().add_class("mb-btn-accent")
        btn_play.connect("clicked", lambda *_: self._play_selected())
        bottom.pack_start(btn_play, False, False, 0)

    def _load_countries_async(self) -> None:
        def worker() -> None:
            countries = self.repo.fetch_countries()
            GLib.idle_add(self._populate_countries, countries)

        threading.Thread(target=worker, daemon=True, name="mb-tv-countries").start()
        self._load_region_async("IN_ALL", force=False)

    def _populate_countries(self, countries: list[tuple[str, str]]) -> bool:
        self._countries = countries
        self.region_combo.handler_block_by_func(self._on_region_changed)
        self.region_combo.remove_all()
        for code, label in countries:
            self.region_combo.append(code, label)
        self.region_combo.set_active_id(self._current_region)
        self.region_combo.handler_unblock_by_func(self._on_region_changed)
        return False

    def _on_region_changed(self, combo: Gtk.ComboBoxText) -> None:
        code = combo.get_active_id()
        if code and code != self._current_region:
            self._current_region = code
            self._load_region_async(code, force=False)

    def _load_region_async(self, code: str, force: bool = False) -> None:
        self.status_lbl.set_text(f"Loading channels for {code} (using Cloudflare DoH fallback)...")

        def worker() -> None:
            channels = self.repo.load_region(code, force_refresh=force)
            GLib.idle_add(self._on_channels_loaded, code, channels)

        threading.Thread(target=worker, daemon=True, name="mb-tv-load").start()

    def _on_channels_loaded(self, code: str, channels: list[LiveChannel]) -> bool:
        if code != self._current_region and code != "CUSTOM":
            return False
        self._all_channels = channels
        self._selected_category = "All"
        self._rebuild_categories()
        self._apply_filters()
        self.status_lbl.set_text(f"Loaded {len(channels)} channels — double-click or press Enter to play in {self.player.active_player_label()}.")
        return False

    def _rebuild_categories(self) -> None:
        for child in self.cat_list.get_children():
            self.cat_list.remove(child)

        counts: dict[str, int] = {}
        for ch in self._all_channels:
            counts[ch.category] = counts.get(ch.category, 0) + 1

        items = [("All", len(self._all_channels)), ("★ Favorites", sum(1 for c in self._all_channels if c.stream_url in self._favorites))]
        for cat, cnt in sorted(counts.items(), key=lambda kv: (-kv[1], kv[0].lower())):
            items.append((cat, cnt))

        for cat, cnt in items:
            row = Gtk.ListBoxRow()
            row._cat_name = cat  # type: ignore[attr-defined]
            lbl = Gtk.Label(label=f"{cat} ({cnt})")
            lbl.set_xalign(0.0)
            lbl.set_margin_top(6)
            lbl.set_margin_bottom(6)
            lbl.set_margin_start(8)
            lbl.set_margin_end(8)
            row.add(lbl)
            self.cat_list.add(row)
        self.cat_list.show_all()
        first = self.cat_list.get_row_at_index(0)
        if first:
            self.cat_list.select_row(first)

    def _on_category_selected(self, _lb: Gtk.ListBox, row: Gtk.ListBoxRow | None) -> None:
        if row is None:
            return
        self._selected_category = getattr(row, "_cat_name", "All")
        self._apply_filters()

    def _apply_filters(self) -> None:
        q = self.search_entry.get_text().strip().lower()
        cat = self._selected_category
        self._filtered = []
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
            star = "★" if ch.stream_url in self._favorites else ""
            self.store.append([idx, star, ch.name, ch.category, ch.stream_url])

        self.status_lbl.set_text(f"Showing {len(self._filtered)} of {len(self._all_channels)} channels.")

    def _selected_channel(self) -> LiveChannel | None:
        sel = self.tree.get_selection()
        model, itr = sel.get_selected()
        if itr is None:
            return None
        idx = model[itr][0]
        if 0 <= idx < len(self._filtered):
            return self._filtered[idx]
        return None

    def _on_channel_activated(self, _tree, _path, _col) -> None:
        self._play_selected()

    def _play_selected(self) -> None:
        ch = self._selected_channel()
        if ch is None:
            return
        hdrs = list(ch.headers.items())
        clearkey = (ch.key_id or "", ch.key or "") if ch.key else None
        self.status_lbl.set_text(f"Launching {ch.name} in {self.player.active_player_label()}...")
        self.player.open_video(
            url=ch.stream_url,
            headers=hdrs,
            title=f"Live TV: {ch.name}",
            clearkey=clearkey,
        )

    def _toggle_selected_favorite(self) -> None:
        ch = self._selected_channel()
        if ch is None:
            return
        if ch.stream_url in self._favorites:
            self._favorites.remove(ch.stream_url)
        else:
            self._favorites.add(ch.stream_url)
        self.repo.save_favorites(self._favorites)
        self._apply_filters()

    def _load_custom_m3u_dialog(self) -> None:
        dlg = Gtk.Dialog(
            title="Load Custom M3U URL or File",
            transient_for=self,
            flags=Gtk.DialogFlags.MODAL | Gtk.DialogFlags.DESTROY_WITH_PARENT,
        )
        dlg.get_style_context().add_class("mb-dialog")
        dlg.set_default_size(480, 140)
        box = dlg.get_content_area()
        box.set_spacing(8)
        box.set_border_width(14)

        entry = Gtk.Entry()
        entry.set_placeholder_text("https://...m3u  or  /path/to/playlist.m3u")
        entry.get_style_context().add_class("mb-entry")
        box.pack_start(entry, False, False, 0)

        dlg.add_button("Browse File...", Gtk.ResponseType.APPLY)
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

        self.status_lbl.set_text(f"Loading custom playlist: {val}...")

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
        self._logo_pool.shutdown(wait=False, cancel_futures=True)
