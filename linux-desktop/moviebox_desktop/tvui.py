"""MovieBox TV style desktop interface, shared by Linux and Windows.

Layout and colors follow the TV app (design canvas 2576x1449). The Rust engine
does all the work; this file draws its ui.json snapshot and sends actions back.
"""

from __future__ import annotations

import hashlib
import json
import math
import threading
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import gi

gi.require_version("Gtk", "3.0")
gi.require_version("Gdk", "3.0")
gi.require_version("PangoCairo", "1.0")
from gi.repository import Gdk, GdkPixbuf, GLib, Gtk, Pango, PangoCairo  # noqa: E402

from .enginehost import Engine  # noqa: E402

W, H = 2576, 1449
BLACK, PANEL, LINE, CHIP = "#000000", "#141418", "#2a2a31", "#1c1c21"
WHITE, GREY, CYAN, RED, LIVE_RED = "#ffffff", "#9a9aa3", "#22d3ee", "#cc001f", "#e50914"
MENU = ["Search", "Browse", "Favorite / Unfavorite", "Download", "Watch History", "Live TV",
        "Addons & Sources", "Settings"]


ICONS = "⌕◎♡↓◷▭✦⚙"


def rgb(value: str) -> tuple[float, ...]:
    return tuple(int(value[i:i + 2], 16) / 255 for i in (1, 3, 5))


class Images:
    """Loads posters and logos off the UI thread, keeping the most recent ones."""

    def __init__(self, cache: Path, redraw) -> None:
        self.cache = cache
        cache.mkdir(parents=True, exist_ok=True)
        self.items: dict = {}
        self.redraw = redraw
        self.pool = ThreadPoolExecutor(max_workers=4)

    def get(self, source: str | None, w: int, h: int):
        if not source:
            return None
        key = (source, w, h)
        if key not in self.items:
            if len(self.items) > 400:
                self.items.pop(next(iter(self.items)))
            self.items[key] = None
            self.pool.submit(self._load, key)
        return self.items.get(key)

    def _load(self, key) -> None:
        source, w, h = key
        try:
            path = Path(source)
            if source.startswith("http"):
                path = self.cache / hashlib.sha1(source.encode()).hexdigest()
                if not path.exists():
                    req = urllib.request.Request(source, headers={"User-Agent": "Mozilla/5.0"})
                    with urllib.request.urlopen(req, timeout=15) as res:
                        path.write_bytes(res.read(8_000_000))
            pix = GdkPixbuf.Pixbuf.new_from_file_at_scale(str(path), w, h, True)
        except Exception:
            return
        GLib.idle_add(self._done, key, pix)

    def _done(self, key, pix) -> bool:
        self.items[key] = pix
        self.redraw()
        return False


class TvWindow(Gtk.Window):
    def __init__(self, engine: Engine, cache_dir: Path, make_livetv, open_dialog) -> None:
        super().__init__(title="MovieBox Desktop")
        self.engine = engine
        self.make_livetv, self.open_dialog = make_livetv, open_dialog
        self.state: dict = {}
        self.stamp = 0
        self.hits: list = []
        self.row, self.cols = 0, {}
        self.zone, self.index, self.stream = "buttons", 0, 0
        self.menu: int | None = None
        self.query = ""
        self.live = None
        self.live_sel, self.live_cat, self.live_query = 0, "All", ""
        self.area = Gtk.DrawingArea()
        self.images = Images(cache_dir / "tvui", self.area.queue_draw)
        self.area.add_events(Gdk.EventMask.BUTTON_PRESS_MASK | Gdk.EventMask.SCROLL_MASK)
        self.area.connect("draw", self._draw)
        self.area.connect("button-press-event", self._click)
        self.area.connect("scroll-event", self._scroll)
        self.connect("key-press-event", self._key)
        self.add(self.area)
        self.set_default_size(1280, 720)
        GLib.timeout_add(50, self._poll)

    # ---------------------------------------------------------------- state
    def _poll(self) -> bool:
        if self.engine.exited.is_set():
            self.destroy()
            return False
        try:
            path = self.engine.files / "ui.json"
            stamp = path.stat().st_mtime_ns
            if stamp != self.stamp:
                state = json.loads(path.read_text(encoding="utf-8"))
                old = (self.state.get("details") or {}).get("title")
                self.stamp, self.state = stamp, state
                if (state.get("details") or {}).get("title") != old:
                    self.zone, self.index, self.stream = "buttons", 0, 0
                count = len((state.get("details") or {}).get("streams", []))
                self.stream = max(0, min(self.stream, count - 1))
                self.area.queue_draw()
        except (OSError, ValueError):
            pass
        if self.live:
            sig = (len(self.live._all_channels), self.live.status_lbl.get_text())
            if sig != getattr(self, "live_sig", None):
                self.live_sig = sig
                self.area.queue_draw()
        return True

    def rows(self) -> list:
        home = self.state.get("home") or {}
        plain = not home.get("query")
        out = [("cw", "Continue Watching", home.get("continueWatching") if plain else []),
               ("results", home.get("title") or "Results", home.get("results")),
               ("fav", "Favorites", home.get("favorites") if plain else [])]
        return [r for r in out if r[2]]

    def channels(self) -> list:
        q = self.live_query.lower()
        kids = self.live_cat == "Kids"
        return [c for c, kid in zip(self.live._all_channels, self.live._kids_flags)
                if (self.live_cat == "All" or (kid if kids else c.category == self.live_cat)) and q in c.name.lower()]

    # ---------------------------------------------------------------- drawing
    def box(self, c, x, y, w, h, fill=None, r=18, stroke=None, width=2) -> None:
        r = min(r, w / 2, h / 2)
        c.new_sub_path()
        for cx, cy, a in ((x + w - r, y + r, -90), (x + w - r, y + h - r, 0),
                          (x + r, y + h - r, 90), (x + r, y + r, 180)):
            c.arc(cx, cy, r, math.radians(a), math.radians(a + 90))
        c.close_path()
        if fill:
            c.set_source_rgb(*rgb(fill))
            c.fill_preserve()
        if stroke:
            c.set_source_rgb(*rgb(stroke))
            c.set_line_width(width)
            c.stroke_preserve()
        c.new_path()

    def text(self, c, s, x, y, size=29, color=WHITE, width=None, bold=False, center=False, lines=1) -> None:
        layout = PangoCairo.create_layout(c)
        font = Pango.FontDescription("Roboto, Segoe UI, Sans")
        font.set_absolute_size(size * Pango.SCALE)
        font.set_weight(Pango.Weight.BOLD if bold else Pango.Weight.NORMAL)
        layout.set_font_description(font)
        layout.set_text(str(s), -1)
        if width:
            layout.set_width(int(width * Pango.SCALE))
            layout.set_height(-lines)
            layout.set_wrap(Pango.WrapMode.WORD_CHAR)
            layout.set_ellipsize(Pango.EllipsizeMode.END)
            if center:
                layout.set_alignment(Pango.Alignment.CENTER)
        c.set_source_rgb(*rgb(color))
        c.move_to(x, y)
        PangoCairo.show_layout(c, layout)

    def hit(self, x, y, w, h, action) -> None:
        self.hits.append((x, y, w, h, action))

    def button(self, c, label, x, y, w, h, on, action, fill=CHIP, active=WHITE, fg=BLACK, size=29) -> None:
        self.box(c, x, y, w, h, active if on else fill, h / 2)
        self.text(c, label, x + 8, y + (h - size * 1.3) / 2, size, fg if on else WHITE, w - 16, center=True)
        self.hit(x, y, w, h, action)

    def picture(self, c, source, x, y, w, h, cover=True) -> None:
        pix = self.images.get(source, w, h * 2 if cover else h)
        if not pix:
            return
        c.save()
        c.rectangle(x, y, w, h)
        c.clip()
        Gdk.cairo_set_source_pixbuf(c, pix, x + (w - pix.get_width()) / 2, y + (h - pix.get_height()) / 2)
        c.paint()
        c.restore()

    def _draw(self, area, c) -> None:
        aw, ah = area.get_allocated_width(), area.get_allocated_height()
        self.scale = min(aw / W, ah / H)
        self.ox, self.oy = (aw - W * self.scale) / 2, (ah - H * self.scale) / 2
        c.set_source_rgb(0, 0, 0)
        c.paint()
        c.translate(self.ox, self.oy)
        c.scale(self.scale, self.scale)
        self.hits = []
        s = self.state
        if self.live:
            self.draw_live(c)
        elif s and not s.get("visible"):
            self.text(c, "This step needs typing in the engine. Press Esc to go back.", 130, 640, 40, GREY)
            self.button(c, "Back", 130, 720, 220, 80, True, lambda: self.engine.key("\x1b"))
        elif s.get("screen") == "details" and s.get("details"):
            self.draw_details(c, s["details"])
        else:
            self.draw_home(c, s)
        if self.menu is not None:
            self.draw_menu(c)
        if s.get("popup") and not self.live:
            self.draw_popup(c, s["popup"])
        note = s.get("download") or s.get("status") or ((s.get("note") or {}).get("message"))
        if s.get("loading") or s.get("resolving"):
            note = note or "Loading…"
        if note and not self.live:
            self.box(c, 738, 1220, 1100, 76, "#1c1c21", 38)
            self.text(c, note, 758, 1238, 28, WHITE, 1060, center=True)

    def draw_home(self, c, s) -> None:
        home = s.get("home") or {}
        self.text(c, "MOVIEBOX", 130, 143, 46, bold=True)
        self.box(c, 390, 146, 14, 14, CYAN, 7)
        self.box(c, 791, 134, 625, 73, "#17171b", 37, LINE)
        self.text(c, home.get("query") or "Search movies, series & anime...", 830, 152, 29, GREY, 560)
        self.hit(791, 134, 625, 73, lambda: self.open_menu(0))
        self.box(c, 1735, 134, 711, 73, "#17171b", 37)
        tabs = [(s.get("provider", "MovieBox"), lambda: self.engine.command("home")),
                ("Live TV", self.open_live), ("Favorites", lambda: self.engine.command("favorites")),
                ("Settings", lambda: self.engine.command("settings"))]
        for i, (label, action) in enumerate(tabs):
            x = 1741 + i * 175
            self.button(c, label, x, 140, 172, 61, i == 0 or (self.row == -1 and self.cols.get("top") == i),
                        action, fill="#17171b", active="#2c2c33", fg=WHITE)
        rows = self.rows()
        if not rows:
            self.text(c, home.get("error") or ("Loading…" if s.get("loading", True) else "Nothing here yet."),
                      130, 300, 34, GREY, 2300)
            return
        self.row = max(-1, min(self.row, len(rows) - 1))
        current = None
        first = max(0, self.row - 1)
        for n, (kind, title, cards) in enumerate(rows[first:first + 2], first):
            y = 290 + (n - first) * 540
            self.text(c, title, 130, y, 40, bold=True)
            sel = min(self.cols.get(kind, 0), len(cards) - 1)
            start = max(0, sel - 5)
            for i in range(start, min(len(cards), start + 7)):
                card, x = cards[i], 130 + (i - start) * 392
                on = n == self.row and i == sel
                if on:
                    current = card
                    self.box(c, x - 7, y + 63, 358, 506, None, 26, CYAN, 8)
                self.box(c, x, y + 70, 344, 492, "#121216", 18, LINE)
                self.text(c, card.get("title", ""), x + 12, y + 280, 30, GREY, 320, center=True, lines=3)
                self.picture(c, card.get("image"), x, y + 70, 344, 492)
                if on and card.get("rating"):
                    self.box(c, x + 230, y + 82, 102, 46, "#17171b", 10)
                    self.text(c, "★ " + card["rating"], x + 240, y + 86, 27, bold=True)
                if card.get("progress") is not None:
                    self.box(c, x + 14, y + 540, 316, 8, "#55555c", 4)
                    self.box(c, x + 14, y + 540, 316 * min(card["progress"], 100) / 100, 8, "#e5e5e5", 4)
                self.hit(x, y + 70, 344, 492, lambda k=kind, i=i, n=n: self.open_card(n, k, i))
        self.box(c, 0, 1328, W, 121, "#121216", 0)
        if current:
            meta = [current.get(k) for k in ("year", "duration", "genres")]
            meta.append("Series" if current.get("series") else "Movie")
            self.text(c, current.get("title", "").upper(), 68, 1368, 32, bold=True, width=700)
            self.text(c, "   •   ".join(str(m) for m in meta if m), 800, 1372, 29, GREY, 700)
        self.button(c, "Enter   Play", 1560, 1356, 280, 66, False, self.select, fill="#1a1a1f")
        self.button(c, "M   Quick Menu", 1870, 1356, 340, 66, False, lambda: self.open_menu(0), fill="#1a1a1f")

    def draw_details(self, c, d) -> None:
        self.button(c, "← Back", 130, 100, 200, 70, False, lambda: self.engine.key("\x1b"))
        self.box(c, 130, 278, 540, 800, "#121216", 22)
        self.picture(c, d.get("image"), 130, 278, 540, 800)
        self.text(c, d.get("title", "").upper(), 752, 270, 82, width=1700, bold=True)
        meta = [d.get("year"), d.get("duration"), d.get("rating") and "★ " + d["rating"], *d.get("genres", [])]
        self.text(c, "   •   ".join(str(m) for m in meta if m), 752, 400, 29, GREY, 1700)
        self.text(c, d.get("description") or "", 752, 460, 31, "#b4b4bc", 1650, lines=2)
        streams = d.get("streams", [])
        fav = "Remove favorite" if d.get("favorite") else "Favorite"
        for i, label in enumerate(["▶  Play", "♥  " + fav, "↓  Download"]):
            self.button(c, label, 752 + i * 380, 580, 350, 90, self.zone == "buttons" and self.index == i,
                        lambda i=i: self.detail_button(i), size=33)
        y = 700
        for zone, items, chosen in self.pickers(d):
            start = max(0, (self.index if self.zone == zone else chosen) - 9)
            for i in range(start, min(len(items), start + 11)):
                on = i == (self.index if self.zone == zone else chosen)
                x = 752 + (i - start) * 155
                if self.zone == zone and on:
                    self.box(c, x - 5, y - 5, 150, 70, None, 35, CYAN, 4)
                self.button(c, items[i], x, y, 140, 60, i == chosen,
                            lambda z=zone, i=i: self.engine.command(f"{z} {i}"), size=26)
            y += 80
        shown = max(1, int((1400 - y) // 84))
        start = max(0, self.stream - shown + 1)
        for i in range(start, min(len(streams), start + shown)):
            st, yy = streams[i], y + (i - start) * 84
            on = i == self.stream and self.zone == "streams"
            self.box(c, 752, yy, 1716, 76, "#0c1a20" if i == self.stream else "#101014", 18,
                     CYAN if on else None, 4)
            res = st.get("resolution") or 0
            gib = (st.get("size") or 0) / 1073741824
            tags = [st.get("codec"), st.get("source"), st.get("hdr"), st.get("language")]
            self.text(c, f"Stream #{i + 1:02d} • {str(res) + 'p' if res else 'Auto'}", 780, yy + 18, 30, width=400)
            self.text(c, f"{gib:.2f} GB" if gib else "", 1200, yy + 18, 30, GREY, 200)
            self.text(c, "  ·  ".join(t for t in tags if t).upper(), 1420, yy + 20, 26, CYAN, 620)
            self.text(c, st.get("server", ""), 2070, yy + 20, 26, GREY, 380)
            self.hit(752, yy, 1716, 76, lambda i=i: self.play(i))
        if not streams:
            self.text(c, d.get("error") or ("Finding streams…" if d.get("fetching") else "No streams."),
                      752, y, 32, GREY, 1700)

    def draw_menu(self, c) -> None:
        c.set_source_rgba(0, 0, 0, 0.85)
        c.paint()
        self.hit(0, 0, W, H, self.close_menu)
        self.box(c, 109, 210, 596, 1042, PANEL, 30, LINE)
        self.box(c, 155, 264, 11, 68, RED, 0)
        self.text(c, "MOVIEBOX", 196, 264, 50, bold=True)
        for i, label in enumerate(MENU):
            y = 418 + i * 99
            if i == self.menu:
                self.box(c, 155, y, 504, 90, "#26262d", 18)
            self.text(c, ICONS[i], 184, y + 20, 37, WHITE if i == self.menu else GREY)
            self.text(c, label, 254, y + 20, 37, WHITE if i == self.menu else GREY)
            self.hit(155, y, 504, 90, lambda i=i: self.menu_select(i))
        providers = self.state.get("providers", [])
        for i, name in enumerate(providers[:5]):
            self.button(c, name, 1033 + i * 245, 258, 230, 80, name == self.state.get("provider"),
                        lambda n=name: self.engine.command(f"provider {n}"), active=RED, fg=WHITE)
        self.box(c, 1033, 425, 1207, 126, "#1a1a20", 63, "#34343e", 6)
        self.text(c, self.query or "Type to search, then press Enter", 1100, 460, 43,
                  WHITE if self.query else GREY, 1080)

    def draw_popup(self, c, p) -> None:
        c.set_source_rgba(0, 0, 0, 0.9)
        c.paint()
        self.hits = []
        self.box(c, 588, 150, 1400, 1150, PANEL, 30, LINE)
        self.text(c, p.get("title", ""), 630, 190, 44, width=1300, bold=True)
        y = 270
        for i, tab in enumerate(p.get("tabs", [])):
            self.button(c, tab, 630 + i * 330, y, 310, 60, i == p.get("tab"), lambda: None, size=26)
        y += 90 if p.get("tabs") else 0
        if p.get("kind") == "text":
            self.text(c, "\n".join(p.get("lines", [])), 630, y, 30, "#d4d4da", 1320, lines=22)
            return
        rows, sel = p.get("rows", []), p.get("selected", 0)
        start = max(0, sel - 9)
        for i in range(start, min(len(rows), start + 11)):
            yy = y + (i - start) * 82
            if i == sel:
                self.box(c, 620, yy, 1336, 76, "#0e3a46", 18)
            self.text(c, rows[i]["label"], 650, yy + 16, 34, width=800)
            self.text(c, rows[i]["value"], 1470, yy + 18, 31, CYAN, 460)
            self.hit(620, yy, 1336, 76, lambda i=i: self.pick_row(i))

    def draw_live(self, c) -> None:
        items = self.channels()
        self.button(c, "←", 24, 28, 128, 128, False, self.close_live, fill="#17161c", size=48)
        self.box(c, 158, 64, 10, 56, LIVE_RED, 4)
        self.text(c, "Live TV", 190, 58, 58, bold=True)
        self.text(c, f"{len(items)} channels", 430, 76, 36, GREY)
        self.button(c, f"🌐  {self.live._current_region_flag}  {self.live._current_region_name}", 2180, 42, 370, 96,
                    False, self.live._show_country_dialog, fill="#17161c")
        self.box(c, 42, 170, 2492, 150, "#17161c", 30)
        self.text(c, "⌕   " + (self.live_query or "Search channel..."), 110, 220, 36, WHITE if self.live_query else GREY)
        cats = ["All", *sorted({ch.category for ch in self.live._all_channels}
                               | ({"Kids"} if any(self.live._kids_flags) else set()))]
        x, start = 42, max(0, cats.index(self.live_cat) - 8 if self.live_cat in cats else 0)
        for cat in cats[start:]:
            w = 70 + len(cat) * 19
            if x + w > W - 40:
                break
            self.button(c, cat, x, 355, w, 98, cat == self.live_cat, lambda k=cat: self.pick_category(k),
                        fill="#17161c", active=LIVE_RED, fg=WHITE, size=32)
            x += w + 22
        self.live_sel = max(0, min(self.live_sel, len(items) - 1))
        first = max(0, self.live_sel // 5 - 1) * 5
        for i in range(first, min(len(items), first + 15)):
            ch = items[i]
            x, y = 33 + (i - first) % 5 * 507, 486 + (i - first) // 5 * 310
            on = i == self.live_sel
            self.box(c, x, y, 484, 290, "#17161c", 32, LIVE_RED if on else None, 8)
            self.box(c, x + 22, y + 22, 440, 190, "#111015", 24)
            self.picture(c, ch.logo, x + 142, y + 34, 200, 166, cover=False)
            self.text(c, ch.name, x + 22, y + 232, 30, width=440, bold=True, center=True)
            self.hit(x, y, 484, 290, lambda i=i: self.play_channel(i))
        status = self.live.status_lbl.get_text()
        self.text(c, status, 42, 1415, 24, GREY, 2490)

    # ---------------------------------------------------------------- actions
    def open_menu(self, side: int) -> None:
        self.menu, self.query = side, ""
        self.area.queue_draw()

    def close_menu(self) -> None:
        self.menu = None
        self.area.queue_draw()

    def menu_select(self, i: int) -> None:
        card = self.focused()
        self.menu = None
        if self.query and i == 0:
            self.engine.command("search " + self.query)
        elif i == 0:
            self.open_menu(0)
        elif i == 1:
            self.engine.command("browse")
        elif i == 2:
            if self.state.get("screen") == "details":
                self.engine.command("favorite")
            elif card:
                self.engine.command(f"favorite-card {card[0]} {card[1]}")
        elif i == 3:
            if self.state.get("screen") == "details":
                self.engine.command(f"download {self.stream}")
            else:
                self.select()
        elif i == 4:
            self.engine.command("search /history")
        elif i == 5:
            self.open_live()
        elif i == 6:
            self.engine.command("addons")
        else:
            self.engine.command("settings")
        self.area.queue_draw()

    def pick_row(self, i: int) -> None:
        popup = self.state.get("popup") or {}
        for _ in range(abs(i - popup.get("selected", 0))):
            self.engine.key("\x1b[B" if i > popup.get("selected", 0) else "\x1b[A")
        self.confirm_popup(popup["rows"][i]["label"])

    def confirm_popup(self, label: str) -> None:
        # These two need text entry, so use the desktop dialogs instead.
        mode = {"Add addon URL": "addons-web", "Download Folder": "menu"}.get(label)
        if mode:
            self.engine.key("\x1b")
            self.open_dialog(mode)
        else:
            self.engine.key("\r")

    def open_live(self) -> None:
        self.live = self.live or getattr(self, "live_kept", None) or self.make_livetv(self)
        self.live_sel, self.live_query = 0, ""
        self.area.queue_draw()

    def close_live(self) -> None:
        self.live_kept, self.live = self.live, None  # keep its proxy running
        self.area.queue_draw()

    def pick_category(self, cat: str) -> None:
        self.live_cat, self.live_sel = cat, 0
        self.area.queue_draw()

    def play_channel(self, i: int) -> None:
        self.live_sel = i
        self.live._play_seq += 1
        self.live._start_channel_attempt(self.channels()[i], 1, self.live._play_seq)

    def focused(self):
        rows = self.rows()
        if not rows or self.row < 0:
            return None
        kind, _, cards = rows[min(self.row, len(rows) - 1)]
        return kind, min(self.cols.get(kind, 0), len(cards) - 1)

    def open_card(self, row: int, kind: str, i: int) -> None:
        self.row, self.cols[kind] = row, i
        self.engine.command(f"open {kind} {i}")

    def play(self, i: int) -> None:
        self.stream = i
        streams = self.state["details"]["streams"]
        self.engine.command(f"play {streams[i]['index']}")

    def detail_button(self, i: int) -> None:
        streams = (self.state.get("details") or {}).get("streams", [])
        if i == 1:
            self.engine.command("favorite")
        elif streams:
            self.engine.command(f"{'play' if i == 0 else 'download'} {streams[self.stream]['index']}")

    def pickers(self, d) -> list:
        out = []
        if d.get("series"):
            out.append(("season", [f"S{n}" for n in d.get("seasons", [])], d.get("seasonIndex", 0)))
            out.append(("episode", [f"E{n}" for n in d.get("episodes", [])], d.get("episodeIndex", 0)))
        if len(d.get("languages", [])) > 1:
            out.append(("language", d["languages"], d.get("languageIndex", 0)))
        return [p for p in out if p[1]]

    def select(self) -> None:
        if self.state.get("screen") == "details":
            if self.zone == "buttons":
                self.detail_button(self.index)
            elif self.zone == "streams":
                self.play(self.stream)
            else:
                self.engine.command(f"{self.zone} {self.index}")
            return
        card = self.focused()
        if card:
            self.engine.command(f"open {card[0]} {card[1]}")
        else:
            tab = self.cols.get("top", 0)
            [lambda: self.engine.command("home"), self.open_live,
             lambda: self.engine.command("favorites"), lambda: self.engine.command("settings")][tab]()

    def move(self, dx: int, dy: int) -> None:
        if self.live:
            self.live_sel += dx + dy * 5
        elif self.menu is not None:
            self.menu = max(0, min(self.menu + dy, len(MENU) - 1))
        elif self.state.get("screen") == "details":
            d = self.state["details"]
            count = len(d.get("streams", []))
            zones = ["buttons", *[p[0] for p in self.pickers(d)]] + (["streams"] if count else [])
            z = zones.index(self.zone) if self.zone in zones else 0
            if self.zone == "streams" and dy and 0 <= self.stream + dy < count:
                self.stream += dy
            elif dy:
                self.zone = zones[max(0, min(z + dy, len(zones) - 1))]
                self.index = next((p[2] for p in self.pickers(d) if p[0] == self.zone), 0)
            else:
                sizes = {"buttons": 3, **{p[0]: len(p[1]) for p in self.pickers(d)}}
                self.index = max(0, min(self.index + dx, sizes.get(self.zone, 1) - 1))
        else:
            rows = self.rows()
            if dy:
                self.row = max(-1, min(self.row + dy, len(rows) - 1))
            elif self.row == -1:
                self.cols["top"] = max(0, min(self.cols.get("top", 0) + dx, 3))
            elif rows:
                kind, _, cards = rows[self.row]
                self.cols[kind] = max(0, min(self.cols.get(kind, 0) + dx, len(cards) - 1))
        self.area.queue_draw()

    # ---------------------------------------------------------------- input
    def _click(self, _w, e) -> None:
        x, y = (e.x - self.ox) / self.scale, (e.y - self.oy) / self.scale
        for hx, hy, hw, hh, action in reversed(self.hits):
            if hx <= x <= hx + hw and hy <= y <= hy + hh:
                action()
                break
        self.area.queue_draw()

    def _scroll(self, _w, e) -> None:
        step = {Gdk.ScrollDirection.UP: (0, -1), Gdk.ScrollDirection.DOWN: (0, 1),
                Gdk.ScrollDirection.LEFT: (-1, 0), Gdk.ScrollDirection.RIGHT: (1, 0)}.get(e.direction)
        if step:
            self.move(*step)

    def _key(self, _w, e) -> bool:
        name = Gdk.keyval_name(e.keyval) or ""
        arrows = {"Up": (0, -1), "Down": (0, 1), "Left": (-1, 0), "Right": (1, 0)}
        ctrl = e.state & Gdk.ModifierType.CONTROL_MASK
        char = chr(Gdk.keyval_to_unicode(e.keyval) or 0)
        popup = None if self.live else self.state.get("popup")
        if name == "F11":
            full = self.get_window().get_state() & Gdk.WindowState.FULLSCREEN
            (self.unfullscreen if full else self.fullscreen)()
        elif popup:
            if name in ("Return", "KP_Enter"):
                if popup.get("kind") == "text":
                    self.engine.key("\x1b")
                elif popup.get("rows"):
                    self.confirm_popup(popup["rows"][popup.get("selected", 0)]["label"])
            elif name in arrows:
                self.engine.key({"Up": "\x1b[A", "Down": "\x1b[B", "Left": "\x1b[D", "Right": "\x1b[C"}[name])
            elif name == "Escape":
                self.engine.key("\x1b")
        elif ctrl and name.lower() == "t":
            self.open_live()
        elif ctrl and name.lower() == "p":
            self.open_dialog("player")
        elif name == "F10" or (ctrl and name.lower() == "m"):
            self.open_dialog("menu")
        elif name in arrows:
            self.move(*arrows[name])
        elif name in ("Return", "KP_Enter"):
            if self.live:
                if self.channels():
                    self.play_channel(self.live_sel)
            elif self.menu is not None:
                self.menu_select(0 if self.query else self.menu)
            else:
                self.select()
        elif name == "Escape":
            if self.live:
                self.close_live()
            elif self.menu is not None:
                self.close_menu()
            elif self.state.get("screen") == "details" or not self.state.get("visible", True):
                self.engine.key("\x1b")
            else:
                self.engine.command("home")
        elif name == "BackSpace":
            self.query, self.live_query = self.query[:-1], self.live_query[:-1]
        elif self.live and char.isprintable() and not ctrl:
            self.live_query, self.live_sel = self.live_query + char, 0
        elif self.menu is not None and char.isprintable() and not ctrl:
            self.query += char
        elif name.lower() == "m":
            self.open_menu(0)
        elif char == "/":
            self.open_menu(0)
        self.area.queue_draw()
        return True
