# MovieBox Desktop

**Movies, series and Live TV on Linux and Windows, in the style of MovieBox TV.**

A fast Rust engine finds titles and streams. A lightweight GTK interface puts them on a clean black screen you can drive with a keyboard or mouse. Videos play in mpv or VLC.

## Features

- **Home:** Trending Now, Continue Watching and Favorites as poster rows.
- **Details:** seasons, episodes, audio languages and a stream list with quality and size.
- **Live TV:** channel grid with categories, country picker and type-to-search.
- **Quick Menu:** search, browse, history, downloads, addons and settings.
- **Sources:** MovieBox and the other providers built into the engine, plus Stremio-compatible addons.

## Install

**Windows 10 (1809+) / 11:** run the `windows-x64-setup.exe` from [Releases](../../releases/latest). Install a player with `winget install shinchiro.mpv`.

**Debian / Ubuntu:**

```bash
sudo apt install ./moviebox-desktop_*.deb mpv
```

## Controls

| Key | Action |
| --- | --- |
| Arrows / scroll wheel | Move |
| Enter / click | Open or play |
| `M` or `/` | Quick Menu and search |
| `Esc` | Back |
| `Ctrl+T` | Live TV |
| `Ctrl+P` | Choose player |
| `F10` | Desktop settings |
| `F11` | Full screen |

Run `moviebox-desktop --terminal` for the classic terminal interface.

## Build

GitHub Actions builds the Linux and Windows packages on every push to `main`. To build the engine yourself (Rust 1.90+):

```bash
cargo build --release --manifest-path moviebox/Cargo.toml
```

## Credits

- **[MovieBox-Tui](https://github.com/mesamirh/MovieBox-Tui)** by **mesamirh** — Core Rust TUI & streaming engine.
- **[MovieBox-Tv](https://github.com/MrGodFavourite/MovieBox-Tv)** — Upstream Android TV wrapper, provider patches, and native poster protocol.
- **[AnyFilm](https://github.com/solo12345689/AnyFilm)** by **solo12345689** — Live TV catalog inspiration (MIT License).

Released under the **MIT License** — see [`LICENSE`](LICENSE) for details.
