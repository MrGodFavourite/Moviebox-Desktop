"""Theme palette and live GTK3 CSS + VTE color synchronization."""

from __future__ import annotations

from dataclasses import dataclass

import gi

gi.require_version("Gtk", "3.0")
gi.require_version("Gdk", "3.0")
from gi.repository import Gdk, Gtk


@dataclass(frozen=True)
class PaletteColors:
    name: str
    base: str
    mantle: str
    surface: str
    text: str
    subtext: str
    accent: str


THEMES: dict[str, PaletteColors] = {
    "oled": PaletteColors(
        name="OLED",
        base="#000000",
        mantle="#000000",
        surface="#161616",
        text="#FFFFFF",
        subtext="#A0A8B8",
        accent="#38BDF8",
    ),
    "mocha": PaletteColors(
        name="Mocha",
        base="#1E1E2E",
        mantle="#181825",
        surface="#313244",
        text="#CDD6F4",
        subtext="#A6ADC8",
        accent="#CBA6F7",
    ),
    "nord": PaletteColors(
        name="Nord",
        base="#2E3440",
        mantle="#272C36",
        surface="#3B4252",
        text="#ECEFF4",
        subtext="#D8DEE9",
        accent="#88C0D0",
    ),
    "dracula": PaletteColors(
        name="Dracula",
        base="#282A36",
        mantle="#21222C",
        surface="#44475A",
        text="#F8F8F2",
        subtext="#BD93F9",
        accent="#FF79C6",
    ),
    "gruvbox": PaletteColors(
        name="Gruvbox",
        base="#282828",
        mantle="#1D2021",
        surface="#3C3836",
        text="#EBDBB2",
        subtext="#BDAE93",
        accent="#FABD2F",
    ),
    "tokyonight": PaletteColors(
        name="TokyoNight",
        base="#1A1B26",
        mantle="#16161E",
        surface="#292E42",
        text="#C0CAF5",
        subtext="#9AA5CE",
        accent="#7AA2F7",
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
        self._css_provider = Gtk.CssProvider()
        screen = Gdk.Screen.get_default()
        if screen is not None:
            Gtk.StyleContext.add_provider_for_screen(
                screen,
                self._css_provider,
                Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION,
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

        css = f"""
        .mb-window, .mb-window > box, .mb-dialog, .mb-livetv {{
            background-color: {p.base};
            color: {p.text};
        }}
        .mb-topbar {{
            background-color: {p.mantle};
            border-bottom: 1px solid {p.surface};
            padding: 3px 8px;
        }}
        .mb-topbar button, .mb-btn {{
            background-image: none;
            background-color: {p.surface};
            color: {p.text};
            border: 1px solid transparent;
            border-radius: 6px;
            padding: 3px 10px;
            font-size: 12px;
        }}
        .mb-topbar button:hover, .mb-btn:hover {{
            border-color: {p.accent};
        }}
        .mb-btn-accent {{
            background-image: none;
            background-color: {p.accent};
            color: {p.base};
            font-weight: bold;
            border-radius: 6px;
            padding: 4px 12px;
        }}
        .mb-section-title {{
            color: {p.accent};
            font-weight: bold;
            font-size: 11px;
            margin-top: 8px;
            margin-bottom: 3px;
        }}
        .mb-menu-item {{
            background-image: none;
            background-color: {p.mantle};
            color: {p.text};
            border: 1px solid {p.surface};
            border-radius: 7px;
            padding: 7px 12px;
            margin-bottom: 3px;
        }}
        .mb-menu-item:hover, .mb-menu-item:focus {{
            background-color: {p.surface};
            border-color: {p.accent};
        }}
        .mb-toast {{
            background-color: {p.surface};
            color: {p.text};
            border: 1px solid {p.accent};
            border-radius: 8px;
            padding: 8px 16px;
            font-weight: 600;
            font-size: 13px;
        }}
        .mb-card {{
            background-color: {p.mantle};
            border: 1px solid {p.surface};
            border-radius: 8px;
            padding: 8px;
        }}
        .mb-card:hover {{
            border-color: {p.accent};
        }}
        .mb-heading {{
            color: {p.text};
            font-weight: bold;
            font-size: 15px;
        }}
        .mb-livetv treeview.view, .mb-livetv list, .mb-livetv row {{
            background-color: {p.mantle};
            color: {p.text};
        }}
        .mb-livetv treeview.view:selected, .mb-livetv row:selected,
        .mb-livetv row:selected label {{
            background-color: {p.accent};
            color: {p.base};
        }}
        .mb-livetv treeview.view header button {{
            background-image: none;
            background-color: {p.surface};
            color: {p.text};
        }}
        .mb-livetv label {{
            color: {p.text};
        }}
        .mb-livetv .mb-btn-accent label {{
            color: {p.base};
        }}
        .mb-muted {{
            color: {p.subtext};
            font-size: 12px;
        }}
        .mb-entry {{
            background-color: {p.surface};
            color: {p.text};
            border: 1px solid {p.accent};
            border-radius: 6px;
            padding: 6px 10px;
        }}
        .mb-chip {{
            background-image: none;
            background-color: {p.mantle};
            color: {p.text};
            border: 1px solid {p.surface};
            border-radius: 14px;
            padding: 3px 10px;
            font-size: 12px;
        }}
        .mb-chip-active {{
            background-image: none;
            background-color: {p.accent};
            color: {p.base};
            border: 1px solid {p.accent};
            border-radius: 14px;
            padding: 3px 10px;
            font-size: 12px;
            font-weight: bold;
        }}
        """
        self._css_provider.load_from_data(css.encode("utf-8"))

        if terminal is not None:
            bg = _rgba(p.base)
            fg = _rgba(p.text)
            terminal.set_color_background(bg)
            terminal.set_color_foreground(fg)
            terminal.set_color_cursor(_rgba(p.accent))
        return p
