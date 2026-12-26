"""PyInstaller entry point for the Windows desktop UI (moviebox-desktop.exe)."""

import os
import sys

# A windowed .exe has no console streams.
if sys.stdout is None:
    sys.stdout = open(os.devnull, "w", encoding="utf-8")
if sys.stderr is None:
    sys.stderr = open(os.devnull, "w", encoding="utf-8")


def self_check() -> int:
    """CI smoke test: every UI module loads and GTK can create a window."""
    import gi

    gi.require_version("Gtk", "3.0")
    from gi.repository import Gtk

    from moviebox_desktop import dialogs, launcher, livetv, player, posters, tvui, updater  # noqa: F401
    from moviebox_desktop.theme import ThemePalette

    ThemePalette().apply("Mocha", terminal=None)
    Gtk.Window().destroy()
    return 0


if "--self-check" in sys.argv:
    raise SystemExit(self_check())

from moviebox_desktop.launcher import main

raise SystemExit(main())
