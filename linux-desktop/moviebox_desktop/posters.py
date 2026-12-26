"""Off-thread TSV parser, thread-safe pre-rounded Cairo surface LRU cache, and click-through poster overlay."""

from __future__ import annotations

import math
import threading
from collections import OrderedDict
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass
from pathlib import Path

import cairo
import gi

gi.require_version("Gtk", "3.0")
gi.require_version("Gdk", "3.0")
gi.require_version("GdkPixbuf", "2.0")
from gi.repository import Gdk, GdkPixbuf, GLib, Gtk


@dataclass(frozen=True)
class PosterSlot:
    left: int
    top: int
    width: int
    height: int
    path: str


class PosterManager:
    """Optimized, GTK3-thread-safe click-through Cairo poster overlay with pre-rounded surface caching."""

    def __init__(self, posters_file: Path, terminal) -> None:
        self.posters_file = posters_file
        self.terminal = terminal

        self.drawing_area = Gtk.DrawingArea()
        self.drawing_area.set_can_focus(False)
        self.drawing_area.set_app_paintable(True)
        self.drawing_area.set_halign(Gtk.Align.FILL)
        self.drawing_area.set_valign(Gtk.Align.FILL)
        self.drawing_area.set_no_show_all(True)
        self.drawing_area.hide()
        self.drawing_area.connect("draw", self._on_draw)
        self.drawing_area.connect("realize", self._make_click_through)
        self.drawing_area.connect("size-allocate", self._make_click_through)

        self._lock = threading.Lock()
        self._render_gen = 0
        self._shutdown = False
        # Main-thread-only state (zero lock or dict copy inside _on_draw!)
        self._slots: list[PosterSlot] = []
        self._lru: OrderedDict[str, tuple[cairo.ImageSurface, int, int]] = OrderedDict()
        self._in_flight: set[str] = set()
        self._max_cache = 40
        self._draw_timer_id: int = 0
        self._update_timer_id: int = 0
        self._last_click_through_size: tuple[int, int] = (-1, -1)

        self._decode_pool = ThreadPoolExecutor(max_workers=2, thread_name_prefix="mb-poster-dec")

    def _make_click_through(self, widget, *args) -> None:
        # Empty input region ensures all mouse clicks/scrolls pass straight to VTE.
        if args and hasattr(args[0], "width"):
            size = (args[0].width, args[0].height)
            if size == self._last_click_through_size:
                return
            self._last_click_through_size = size
        try:
            widget.input_shape_combine_region(cairo.Region())
        except Exception:
            pass

    @staticmethod
    def _quantize(px: int) -> int:
        clamped = max(48, min(px, 2048))
        return ((clamped + 31) // 32) * 32

    def _cache_key(self, path: str, req_w: int, req_h: int) -> str:
        return f"{path}@{self._quantize(req_w)}x{self._quantize(req_h)}"

    def _schedule_draw(self) -> None:
        """Coalesce bursty poster decode completions into ~30 FPS repaints."""
        if self._shutdown or self._draw_timer_id:
            return
        self._draw_timer_id = GLib.timeout_add(33, self._flush_draw)

    def _flush_draw(self) -> bool:
        self._draw_timer_id = 0
        if not self._shutdown and self.drawing_area.get_visible():
            self.drawing_area.queue_draw()
        return False

    def clear_all(self) -> None:
        with self._lock:
            self._render_gen += 1
        self._slots = []
        if self._update_timer_id:
            GLib.source_remove(self._update_timer_id)
            self._update_timer_id = 0
        GLib.idle_add(self._set_overlay_visible, False)

    def _set_overlay_visible(self, visible: bool) -> bool:
        if self._shutdown:
            return False
        if visible:
            if not self.drawing_area.get_visible():
                self.drawing_area.show()
            self.drawing_area.queue_draw()
        else:
            if self.drawing_area.get_visible():
                self.drawing_area.hide()
        return False

    def update(self) -> None:
        """Coalesce rapid poster updates (scrolling/resizing) to ~30 FPS frames."""
        if self._shutdown or self._update_timer_id:
            return
        self._update_timer_id = GLib.timeout_add(33, self._do_update)

    def _do_update(self) -> bool:
        self._update_timer_id = 0
        if self._shutdown:
            return False
        alloc = self.terminal.get_allocation()
        tw, th = alloc.width, alloc.height
        if tw <= 0 or th <= 0:
            return False
        char_w = self.terminal.get_char_width()
        char_h = self.terminal.get_char_height()
        slots = self._parse_slots(tw, th, char_w, char_h)
        if slots == self._slots:
            return False
        with self._lock:
            self._render_gen += 1
            gen = self._render_gen
        self._apply_slots(slots, gen)
        return False

    def _parse_slots(self, tw: int, th: int, char_w: int, char_h: int) -> list[PosterSlot]:
        if not self.posters_file.is_file():
            return []
        try:
            lines = self.posters_file.read_text(encoding="utf-8", errors="ignore").splitlines()
        except Exception:
            return []
        if len(lines) <= 1:
            return []
        grid = lines[0].split("\t")
        try:
            cols = int(grid[0])
            rows = int(grid[1])
        except (IndexError, ValueError):
            return []
        if cols <= 0 or rows <= 0:
            return []

        cell_w = float(char_w) if char_w > 0 and abs(char_w * cols - tw) <= max(char_w * 2, 24) else tw / float(cols)
        cell_h = float(char_h) if char_h > 0 and abs(char_h * rows - th) <= max(char_h * 2, 24) else th / float(rows)

        result: list[PosterSlot] = []
        for raw in lines[1:]:
            parts = raw.split("\t", 4)
            if len(parts) < 5:
                continue
            try:
                x, y, w, h = int(parts[0]), int(parts[1]), int(parts[2]), int(parts[3])
            except ValueError:
                continue
            path = parts[4].strip()
            if w <= 0 or h <= 0 or not path:
                continue
            result.append(
                PosterSlot(
                    left=int(round(x * cell_w)),
                    top=int(round(y * cell_h)),
                    width=max(1, int(round(w * cell_w))),
                    height=max(1, int(round(h * cell_h))),
                    path=path,
                )
            )
        return result

    def _apply_slots(self, slots: list[PosterSlot], gen: int) -> None:
        if self._shutdown:
            return
        self._slots = slots

        if not slots:
            if self.drawing_area.get_visible():
                self.drawing_area.hide()
            return

        to_decode: list[tuple[PosterSlot, str]] = []
        for slot in slots:
            key = self._cache_key(slot.path, slot.width, slot.height)
            cached = self._lru.get(key)
            if cached is not None:
                self._lru.move_to_end(key)
            elif key not in self._in_flight:
                self._in_flight.add(key)
                to_decode.append((slot, key))

        for slot, key in to_decode:
            self._decode_pool.submit(self._decode_worker, gen, slot, key)

        if not self.drawing_area.get_visible():
            self.drawing_area.show()
        self.drawing_area.queue_draw()

    @staticmethod
    def _rounded_rect(cr: cairo.Context, x: float, y: float, w: float, h: float, r: float) -> None:
        r = min(r, w / 2.0, h / 2.0)
        cr.new_sub_path()
        cr.arc(x + w - r, y + r, r, -math.pi / 2, 0)
        cr.arc(x + w - r, y + h - r, r, 0, math.pi / 2)
        cr.arc(x + r, y + h - r, r, math.pi / 2, math.pi)
        cr.arc(x + r, y + r, r, math.pi, 3 * math.pi / 2)
        cr.close_path()

    @classmethod
    def _prerender_rounded_surface(cls, pb: GdkPixbuf.Pixbuf) -> tuple[cairo.ImageSurface, int, int]:
        """Bake rounded corners on the GTK main thread so GDK calls remain thread-safe."""
        pw, ph = pb.get_width(), pb.get_height()
        surf = cairo.ImageSurface(cairo.FORMAT_ARGB32, pw, ph)
        cr = cairo.Context(surf)
        cls._rounded_rect(cr, 0.0, 0.0, float(pw), float(ph), 6.0)
        cr.clip()
        Gdk.cairo_set_source_pixbuf(cr, pb, 0.0, 0.0)
        cr.paint()
        surf.flush()
        return surf, pw, ph

    def _decode_worker(self, gen: int, slot: PosterSlot, key: str) -> None:
        """Decode & scale image file off-thread without holding locks; hand Pixbuf to main thread."""
        with self._lock:
            if self._shutdown or gen != self._render_gen:
                GLib.idle_add(self._finish_decode_on_main, gen, key, None)
                return
        pb: GdkPixbuf.Pixbuf | None = None
        try:
            pb = GdkPixbuf.Pixbuf.new_from_file_at_scale(
                slot.path,
                max(1, slot.width),
                max(1, slot.height),
                True,
            )
        except Exception:
            pb = None
        GLib.idle_add(self._finish_decode_on_main, gen, key, pb)

    def _finish_decode_on_main(self, gen: int, key: str, pb: GdkPixbuf.Pixbuf | None) -> bool:
        self._in_flight.discard(key)
        if self._shutdown or pb is None:
            return False
        try:
            entry = self._prerender_rounded_surface(pb)
        except Exception:
            return False
        self._lru[key] = entry
        self._lru.move_to_end(key)
        while len(self._lru) > self._max_cache:
            self._lru.popitem(last=False)
        with self._lock:
            stale = gen != self._render_gen
        if not stale:
            self._schedule_draw()
        return False

    def _on_draw(self, _widget, cr: cairo.Context) -> bool:
        if not self._slots:
            return False

        clip_x1, clip_y1, clip_x2, clip_y2 = cr.clip_extents()
        for slot in self._slots:
            if (
                slot.left + slot.width < clip_x1
                or slot.left > clip_x2
                or slot.top + slot.height < clip_y1
                or slot.top > clip_y2
            ):
                continue
            key = self._cache_key(slot.path, slot.width, slot.height)
            entry = self._lru.get(key)
            if entry is None:
                continue
            surf, pw, ph = entry
            draw_x = int(slot.left + (slot.width - pw) / 2.0)
            draw_y = int(slot.top + (slot.height - ph) / 2.0)
            cr.set_source_surface(surf, draw_x, draw_y)
            cr.paint()
        return False

    def shutdown(self) -> None:
        with self._lock:
            self._shutdown = True
        self._slots = []
        self._lru.clear()
        self._in_flight.clear()
        for tid_attr in ("_draw_timer_id", "_update_timer_id"):
            tid = getattr(self, tid_attr, 0)
            if tid:
                try:
                    GLib.source_remove(tid)
                except Exception:
                    pass
                setattr(self, tid_attr, 0)
        self._decode_pool.shutdown(wait=False, cancel_futures=True)
