<p align="center">
  <img src="assets/readme/banner.svg" alt="MovieBox Desktop" width="100%">
</p>

<p align="center">
  <b>Movies, series and Live TV in one native desktop app for Linux and Windows.</b><br>
  Built with Rust. Plays in the media player you already love.
</p>

<p align="center">
  <a href="https://github.com/MrGodFavourite/Moviebox-Desktop/actions/workflows/build-linux.yml"><img alt="Build" src="https://github.com/MrGodFavourite/Moviebox-Desktop/actions/workflows/build-linux.yml/badge.svg"></a>
  <a href="../../releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/MrGodFavourite/Moviebox-Desktop?color=7c3aed"></a>
  <img alt="Platforms" src="https://img.shields.io/badge/platform-Linux%20%7C%20Windows-0e7490">
  <img alt="Rust 1.90+" src="https://img.shields.io/badge/rust-1.90%2B-b45309?logo=rust">
  <a href="LICENSE"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-047857"></a>
</p>

<p align="center">
  <a href="../../releases/latest"><b>Download</b></a> ·
  <a href="#-features">Features</a> ·
  <a href="#-installation">Installation</a> ·
  <a href="#-controls">Controls</a> ·
  <a href="#-build-from-source">Build</a> ·
  <a href="#-troubleshooting">Troubleshooting</a>
</p>

---

## 📖 About

MovieBox Desktop is a graphical media browser for your computer. Browse titles, pick a season, episode, audio language and stream, then watch in mpv, VLC or another player. It runs as a single native binary, with no Python, GTK or hidden terminal.

## 🖼 Preview

<p align="center"><img src="assets/readme/home.svg" alt="Home layout illustration" width="100%"></p>
<p align="center"><img src="assets/readme/livetv.svg" alt="Live TV layout illustration" width="100%"></p>
<p align="center"><sub>Layout illustrations with placeholder artwork, not screenshots.</sub></p>

## ✨ Features

| | Feature | What you get |
| :-: | --- | --- |
| 🏠 | **Home** | Trending, Continue Watching and Favorites in poster rows |
| 🎬 | **Details** | Seasons, episodes, audio languages, stream filters and downloads |
| 📺 | **Live TV** | Country picker, categories, Kids, favorites and search |
| 🧩 | **Addons** | Stremio-compatible addons with one-time phone pairing |
| ▶️ | **Players** | mpv, VLC, Celluloid, SMPlayer or your own command |
| 💾 | **Backup** | Back up and restore your data |
| 🔄 | **Updates** | Checksum-verified updates |
| 🌐 | **DNS-over-HTTPS** | Available for Live TV |

## 📦 Installation

Get the latest files from the [**Releases page**](../../releases/latest).

| Platform | File |
| --- | --- |
| Windows 10 / 11 (installer) | `moviebox-desktop-windows-x64-setup.exe` |
| Windows 10 / 11 (portable) | `moviebox-desktop-windows-x64-portable.zip` |
| Debian / Ubuntu | `moviebox-desktop-amd64.deb` |
| Other Linux (x86_64) | `moviebox-desktop-amd64.tar.gz` |

You also need a media player for movies and series. [mpv](https://mpv.io) is recommended. Live TV plays inside the app via libmpv, which the packages below already take care of (see *Embedded Live TV player*).

### Windows

Run the setup file. The installer can install mpv for you through `winget`.

### Debian / Ubuntu

```bash
sudo apt install ./moviebox-desktop-amd64.deb mpv
```

### Portable Linux

```bash
tar -xzf moviebox-desktop-amd64.tar.gz
cd Moviebox-Desktop-*-linux-amd64
./moviebox-desktop
```

### Verify your download

Each release includes `SHA256SUMS.txt`.

```bash
sha256sum --check --ignore-missing SHA256SUMS.txt
```

## 🎮 Controls

| Key | Action |
| --- | --- |
| `Arrows` | Move |
| `Enter` / click | Open or play |
| `M` or `/` | Quick Menu and search |
| `Esc` | Close or go back |
| `F5` | Reload Home |
| `Ctrl` + `T` | Live TV |
| `Ctrl` + `P` | Choose player |
| `F10` | Settings |
| `F11` | Full screen |

### Command-line options

| Option | Description |
| --- | --- |
| `--livetv` | Start in Live TV |
| `--menu` | Start with the Quick Menu open |
| `--addons-web` | Start the web page for managing addons |
| `--self-check` | Run diagnostics |
| `--version` | Show the version |

## 🛠 Build from source

Requires **Rust 1.90 or newer**.

```bash
git clone https://github.com/MrGodFavourite/Moviebox-Desktop.git
cd Moviebox-Desktop
```

**Linux** (Debian / Ubuntu dependencies):

```bash
sudo apt install libx11-dev libxcb1-dev libxkbcommon-dev libwayland-dev libgl1-mesa-dev
bash build-linux.sh
bash install-local.sh    # optional: install for the current user
```

**Windows** (PowerShell, MSVC toolchain):

```powershell
.\build-windows.ps1
```

**Tests and lint:**

```bash
cd desktop
cargo test
cargo clippy --all-targets
```

GitHub Actions builds Linux and Windows packages on every push to `main`. Releases are published when the workflow is run manually.

## 🗂 Project structure

```text
Moviebox-Desktop/
├── desktop/           Native GUI app (egui / eframe)
├── moviebox/          Core engine and providers
├── linux-desktop/     Linux icon and desktop entry
├── windows-desktop/   Windows installer and scripts
├── assets/            README artwork
└── .github/           Build and release workflow
```

## 🩺 Troubleshooting

| Problem | Try this |
| --- | --- |
| Video does not play | Install mpv or VLC, then press `Ctrl` + `P` to select it |
| Home looks empty or outdated | Press `F5` |
| Anything else | Run `moviebox-desktop --self-check` and include the output in your issue |

## 🤝 Contributing

Bug reports and pull requests are welcome.

1. [Open an issue](../../issues) to report a bug or suggest a feature.
2. Fork the repository and create a branch.
3. Run the tests and Clippy, then open a pull request.

## 🙏 Credits

- [MovieBox-Tui](https://github.com/mesamirh/MovieBox-Tui) by mesamirh: core engine
- [MovieBox-Tv](https://github.com/MrGodFavourite/MovieBox-Tv): Android TV design reference
- [AnyFilm](https://github.com/solo12345689/AnyFilm) by solo12345689: Live TV inspiration

## ⚖️ Disclaimer

MovieBox Desktop hosts no media and is not affiliated with any content provider. You are responsible for using only sources you have the right to access.

## 📄 License

Released under the [MIT License](LICENSE). The core engine in `moviebox/` is declared as MIT OR Apache-2.0.

<p align="center"><sub>If you find this project useful, consider giving it a ⭐</sub></p>


## 📺 Embedded Live TV player (optional)

Official builds ship with it enabled (`build-linux.sh` / `build-windows.ps1` use `--features embedded-player`; pass `MB_FEATURES=""` or `-Features ""` to opt out).

- **Debian/Ubuntu `.deb`:** depends on `libmpv2`, so `apt` installs it automatically. Build machines need `libmpv-dev`.
- **Linux `.tar.gz`:** install `libmpv2` yourself (Fedora: `mpv-libs`, Arch: `mpv`).
- **Windows installer and portable zip:** include `libmpv-2.dll` next to the exe. To build, run `windows-desktop\fetch-libmpv.ps1` from a Developer PowerShell first.

- Keys: `Esc` back, `Space` pause, `M` mute, `←/→` volume, `↑/↓` previous/next channel, `F`/`F11` fullscreen, `R` retry.
- Dropped or stalled streams are re-resolved automatically (3 tries, 3.5 s apart; the budget resets after 30 s of good playback).
- Set `"livetv_embedded": false` in `desktop_prefs.json` to use the external player anyway.
- External mpv/VLC playback now also re-resolves and relaunches if the player exits abnormally mid-stream.
