"""Theme palette and high-priority GTK3 CSS + VTE color synchronization.

Explicitly overrides light desktop themes (such as Linux Mint's Mint-Y) so
every MovieBox window, sidebar, TreeView, entry, and dialog stays dark,
high-contrast, and visually cohesive.
"""

from __future__ import annotations

from dataclasses import dataclass

import gi

gi.require_version("Gtk", "3.0")
gi.require_version("Gdk", "3.0")
from gi.repository import Gdk, Gtk


@dataclass(frozen=True)
class PaletteColors:
    name: str
    crust: str
    mantle: str
    base: str
    surface: str
    surface_alt: str
    border: str
    text: str
    subtext: str
    accent: str
    accent_soft: str
    gold: str = "#F9E2AF"


THEMES: dict[str, PaletteColors] = {
    "oled": PaletteColors(
        name="OLED",
        crust="#000000",
        mantle="#070709",
        base="#0A0A0E",
        surface="#16161D",
        surface_alt="#1F202A",
        border="#262836",
        text="#F4F6FA",
        subtext="#949CB2",
        accent="#38BDF8",
        accent_soft="rgba(56, 189, 248, 0.16)",
        gold="#FACC15",
    ),
    "mocha": PaletteColors(
        name="Mocha",
        crust="#11111B",
        mantle="#181825",
        base="#1E1E2E",
        surface="#2A2B3D",
        surface_alt="#33354A",
        border="#3C3E56",
        text="#E6ECFF",
        subtext="#A0A8C5",
        accent="#B4A1FF",
        accent_soft="rgba(180, 161, 255, 0.18)",
        gold="#F9E2AF",
    ),
    "nord": PaletteColors(
        name="Nord",
        crust="#212630",
        mantle="#272D38",
        base="#2E3440",
        surface="#38404F",
        surface_alt="#434C5E",
        border="#4C566A",
        text="#ECEFF4",
        subtext="#B8C2D4",
        accent="#88C0D0",
        accent_soft="rgba(136, 192, 208, 0.18)",
        gold="#EBCB8B",
    ),
    "dracula": PaletteColors(
        name="Dracula",
        crust="#191A21",
        mantle="#21222C",
        base="#282A36",
        surface="#343746",
        surface_alt="#414558",
        border="#4B5066",
        text="#F8F8F2",
        subtext="#A9B0CE",
        accent="#BD93F9",
        accent_soft="rgba(189, 147, 249, 0.18)",
        gold="#F1FA8C",
    ),
    "gruvbox": PaletteColors(
        name="Gruvbox",
        crust="#17191A",
        mantle="#1F2122",
        base="#282828",
        surface="#343230",
        surface_alt="#423E3B",
        border="#504945",
        text="#F2E5BC",
        subtext="#BDAE93",
        accent="#FABD2F",
        accent_soft="rgba(250, 189, 47, 0.16)",
        gold="#FABD2F",
    ),
    "tokyonight": PaletteColors(
        name="TokyoNight",
        crust="#11121A",
        mantle="#16161E",
        base="#1A1B26",
        surface="#24283B",
        surface_alt="#2E334B",
        border="#39405E",
        text="#D5DCFA",
        subtext="#9AA5CE",
        accent="#7AA2F7",
        accent_soft="rgba(122, 162, 247, 0.18)",
        gold="#E0AF68",
    ),
}


def _rgba(hex_color: str) -> Gdk.RGBA:
    c = Gdk.RGBA()
    c.parse(hex_color)
    return c


class ThemePalette:
    """Applies active palette to GTK3 windows/dialogs and the embedded VTE terminal."""

    def __init__(self) -> None:
        self.current: PaletteColors = THEMES["mocha"]
        self._applied_css_name: str | None = None
        settings = Gtk.Settings.get_default()
        if settings is not None:
            try:
                settings.set_property("gtk-application-prefer-dark-theme", True)
            except Exception:
                pass
        self._css_provider = Gtk.CssProvider()
        screen = Gdk.Screen.get_default()
        if screen is not None:
            # PRIORITY_USER beats light desktop themes like Mint-Y on XFCE.
            Gtk.StyleContext.add_provider_for_screen(
                screen,
                self._css_provider,
                Gtk.STYLE_PROVIDER_PRIORITY_USER,
            )

    def resolve(self, theme_name: str) -> PaletteColors:
        key = (theme_name or "Mocha").strip().lower().replace(" ", "").replace("-", "").replace("_", "")
        if key in THEMES:
            return THEMES[key]
        if "oled" in key or "black" in key:
            return THEMES["oled"]
        if "nord" in key:
            return THEMES["nord"]
        if "dracula" in key:
            return THEMES["dracula"]
        if "gruv" in key:
            return THEMES["gruvbox"]
        if "tokyo" in key:
            return THEMES["tokyonight"]
        return THEMES["mocha"]

    def apply(self, theme_name: str, terminal=None) -> PaletteColors:
        p = self.resolve(theme_name)
        self.current = p
        if self._applied_css_name == p.name:
            if terminal is not None:
                terminal.set_color_background(_rgba(p.base))
                terminal.set_color_foreground(_rgba(p.text))
                terminal.set_color_cursor(_rgba(p.accent))
                terminal.set_color_highlight(_rgba(p.surface_alt))
                terminal.set_color_highlight_foreground(_rgba(p.text))
            return p

        css = f"""
        /* ===== Base Surfaces & Light-Theme Override ===== */
        .mb-window, .mb-window > box,
        .mb-dialog, .mb-dialog > box,
        .mb-livetv, .mb-livetv > box {{
            background-image: none;
            background-color: {p.base};
            color: {p.text};
            font-family: "Inter", "Noto Sans", "Ubuntu", sans-serif;
        }}
        .mb-window label, .mb-dialog label, .mb-livetv label {{
            color: {p.text};
        }}
        .mb-dialog scrolledwindow, .mb-dialog viewport,
        .mb-livetv scrolledwindow, .mb-livetv viewport,
        .mb-livetv frame, .mb-livetv frame > border {{
            background-image: none;
            background-color: transparent;
            border: none;
        }}

        /* ===== Top Bar (Main Window) ===== */
        .mb-topbar {{
            background-image: none;
            background-color: {p.crust};
            border-bottom: 1px solid {p.border};
            padding: 6px 10px;
        }}
        .mb-topbar button, .mb-btn {{
            background-image: none;
            background-color: {p.surface};
            color: {p.text};
            border: 1px solid {p.border};
            border-radius: 8px;
            padding: 5px 12px;
            font-size: 12.5px;
            font-weight: 500;
            box-shadow: none;
            text-shadow: none;
            min-height: 26px;
        }}
        .mb-topbar button:hover, .mb-btn:hover {{
            background-color: {p.surface_alt};
            border-color: {p.accent};
        }}
        .mb-topbar button:active, .mb-btn:active {{
            background-color: {p.accent_soft};
        }}
        .mb-btn-accent {{
            background-image: none;
            background-color: {p.accent};
            color: {p.crust};
            border: 1px solid {p.accent};
            border-radius: 8px;
            padding: 5px 14px;
            font-size: 12.5px;
            font-weight: 700;
            box-shadow: none;
            text-shadow: none;
            min-height: 26px;
        }}
        .mb-btn-accent:hover {{
            opacity: 0.92;
        }}
        .mb-btn-accent label,
        .mb-livetv .mb-btn-accent label,
        .mb-topbar .mb-btn-accent label {{
            color: {p.crust};
            font-weight: 700;
        }}
        .mb-btn-icon {{
            background-image: none;
            background-color: {p.surface};
            color: {p.text};
            border: 1px solid {p.border};
            border-radius: 8px;
            padding: 4px 10px;
            font-size: 12px;
            font-weight: 600;
            box-shadow: none;
            min-width: 28px;
            min-height: 26px;
        }}
        .mb-btn-icon:hover {{
            background-color: {p.surface_alt};
            border-color: {p.accent};
        }}

        /* ===== Section Titles, Headings, Badges & Keycaps ===== */
        .mb-section-title {{
            color: {p.subtext};
            font-weight: 700;
            font-size: 10.5px;
            letter-spacing: 0.8px;
            margin-top: 6px;
            margin-bottom: 4px;
        }}
        .mb-heading {{
            color: {p.text};
            font-weight: 700;
            font-size: 16px;
        }}
        .mb-muted {{
            color: {p.subtext};
            font-size: 12px;
        }}
        .mb-badge {{
            background-image: none;
            background-color: {p.accent_soft};
            color: {p.accent};
            border: 1px solid {p.accent};
            border-radius: 10px;
            padding: 1px 8px;
            font-size: 11px;
            font-weight: 700;
        }}
        .mb-kbd {{
            background-image: none;
            background-color: {p.surface};
            color: {p.subtext};
            border: 1px solid {p.border};
            border-radius: 5px;
            padding: 1px 6px;
            font-size: 10.5px;
            font-weight: 600;
        }}

        /* ===== Menus, Cards, Toasts & Dialogs ===== */
        .mb-menu-item {{
            background-image: none;
            background-color: {p.mantle};
            color: {p.text};
            border: 1px solid {p.border};
            border-radius: 8px;
            padding: 8px 12px;
            margin-bottom: 4px;
            box-shadow: none;
        }}
        .mb-menu-item:hover, .mb-menu-item:focus {{
            background-color: {p.surface};
            border-color: {p.accent};
        }}
        .mb-dialog action-area button,
        .mb-dialog .dialog-action-area button {{
            background-image: none;
            background-color: {p.surface};
            color: {p.text};
            border: 1px solid {p.border};
            border-radius: 7px;
            padding: 5px 14px;
            box-shadow: none;
        }}
        .mb-dialog action-area button:hover,
        .mb-dialog .dialog-action-area button:hover {{
            border-color: {p.accent};
            background-color: {p.surface_alt};
        }}
        .mb-toast {{
            background-image: none;
            background-color: {p.surface};
            color: {p.text};
            border: 1px solid {p.accent};
            border-radius: 10px;
            padding: 8px 18px;
            font-weight: 600;
            font-size: 13px;
        }}
        .mb-card {{
            background-image: none;
            background-color: {p.mantle};
            border: 1px solid {p.border};
            border-radius: 10px;
            padding: 10px;
        }}
        .mb-card:hover {{
            border-color: {p.accent};
        }}

        /* ===== Entries & Search Boxes ===== */
        .mb-entry,
        .mb-livetv entry,
        .mb-dialog entry {{
            background-image: none;
            background-color: {p.mantle};
            color: {p.text};
            caret-color: {p.accent};
            border: 1px solid {p.border};
            border-radius: 8px;
            padding: 6px 10px;
            font-size: 13px;
            box-shadow: none;
        }}
        .mb-entry:focus,
        .mb-livetv entry:focus,
        .mb-dialog entry:focus {{
            background-color: {p.surface};
            border-color: {p.accent};
        }}
        .mb-livetv entry image {{
            color: {p.subtext};
        }}

        /* ===== Live TV Header & Footer ===== */
        .mb-tv-header {{
            background-image: none;
            background-color: {p.crust};
            border-bottom: 1px solid {p.border};
            padding: 10px 14px;
        }}
        .mb-tv-footer {{
            background-image: none;
            background-color: {p.crust};
            border-top: 1px solid {p.border};
            padding: 8px 14px;
        }}

        /* ===== Live TV Sidebar Categories ===== */
        .mb-tv-sidebar {{
            background-image: none;
            background-color: {p.mantle};
            border-right: 1px solid {p.border};
            padding: 8px 6px;
        }}
        .mb-livetv list,
        .mb-tv-sidebar list {{
            background-image: none;
            background-color: {p.mantle};
            color: {p.text};
            border: none;
        }}
        .mb-livetv list row,
        .mb-tv-sidebar list row {{
            background-image: none;
            background-color: transparent;
            color: {p.text};
            border-radius: 8px;
            margin: 1px 4px;
            padding: 2px 2px;
            border: 1px solid transparent;
        }}
        .mb-livetv list row label,
        .mb-tv-sidebar list row label {{
            color: {p.text};
            font-size: 12.5px;
            font-weight: 500;
        }}
        .mb-livetv list row:hover,
        .mb-tv-sidebar list row:hover {{
            background-color: {p.surface};
        }}
        .mb-livetv list row:selected,
        .mb-tv-sidebar list row:selected {{
            background-image: none;
            background-color: {p.accent_soft};
            border: 1px solid {p.accent};
        }}
        .mb-livetv list row:selected label,
        .mb-tv-sidebar list row:selected label {{
            color: {p.accent};
            font-weight: 700;
        }}
        .mb-cat-count {{
            background-image: none;
            background-color: {p.surface};
            color: {p.subtext};
            border-radius: 9px;
            padding: 1px 7px;
            font-size: 10.5px;
            font-weight: 600;
        }}
        .mb-livetv list row:selected .mb-cat-count {{
            background-color: {p.accent};
            color: {p.crust};
        }}

        /* ===== Live TV Channel TreeView ===== */
        .mb-tv-content {{
            background-image: none;
            background-color: {p.base};
        }}
        .mb-livetv treeview,
        .mb-livetv treeview.view {{
            background-image: none;
            background-color: {p.base};
            color: {p.text};
            font-size: 13px;
            border: none;
            -GtkTreeView-horizontal-separator: 8;
            -GtkTreeView-vertical-separator: 4;
            -GtkTreeView-grid-line-width: 1;
            border-color: {p.surface};
        }}
        .mb-livetv treeview.view:selected,
        .mb-livetv treeview.view:selected:focus {{
            background-image: none;
            background-color: {p.accent_soft};
            color: {p.text};
        }}
        .mb-livetv treeview.view:hover {{
            background-color: {p.surface};
        }}
        .mb-livetv treeview.view header button {{
            background-image: none;
            background-color: {p.mantle};
            color: {p.subtext};
            border: none;
            border-bottom: 1px solid {p.border};
            border-right: 1px solid transparent;
            border-radius: 0px;
            padding: 8px 10px;
            font-size: 11px;
            font-weight: 700;
            box-shadow: none;
            text-shadow: none;
        }}
        .mb-livetv treeview.view header button label {{
            color: {p.subtext};
            font-size: 11px;
            font-weight: 700;
        }}
        .mb-livetv treeview.view header button:hover {{
            background-color: {p.surface};
        }}

        /* ===== Paned Separator & Dark Scrollbars ===== */
        .mb-livetv paned > separator {{
            background-image: none;
            background-color: {p.border};
            min-width: 1px;
            min-height: 1px;
        }}
        .mb-livetv scrollbar,
        .mb-dialog scrollbar {{
            background-image: none;
            background-color: transparent;
            border: none;
        }}
        .mb-livetv scrollbar trough,
        .mb-dialog scrollbar trough {{
            background-image: none;
            background-color: transparent;
            border: none;
        }}
        .mb-livetv scrollbar slider,
        .mb-dialog scrollbar slider {{
            background-image: none;
            background-color: {p.border};
            border-radius: 6px;
            min-width: 6px;
            min-height: 36px;
            border: 2px solid transparent;
            background-clip: content-box;
        }}
        .mb-livetv scrollbar slider:hover,
        .mb-dialog scrollbar slider:hover {{
            background-color: {p.accent};
        }}

        /* ===== Chips ===== */
        .mb-chip {{
            background-image: none;
            background-color: {p.mantle};
            color: {p.text};
            border: 1px solid {p.border};
            border-radius: 14px;
            padding: 3px 10px;
            font-size: 12px;
        }}
        .mb-chip-active {{
            background-image: none;
            background-color: {p.accent};
            color: {p.crust};
            border: 1px solid {p.accent};
            border-radius: 14px;
            padding: 3px 10px;
            font-size: 12px;
            font-weight: bold;
        }}
        """
        self._css_provider.load_from_data(css.encode("utf-8"))
        self._applied_css_name = p.name

        if terminal is not None:
            terminal.set_color_background(_rgba(p.base))
            terminal.set_color_foreground(_rgba(p.text))
            terminal.set_color_cursor(_rgba(p.accent))
            terminal.set_color_highlight(_rgba(p.surface_alt))
            terminal.set_color_highlight_foreground(_rgba(p.text))
        return p
