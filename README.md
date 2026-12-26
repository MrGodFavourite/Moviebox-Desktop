<p align="center">
  <img src="assets/readme/banner.svg" alt="MovieBox Desktop" width="100%">
</p>

<h3 align="center">A native movie, series and Live TV app for Linux and Windows</h3>

<p align="center">
  <a href="../../releases/latest"><b>⬇ Download</b></a> •
  <a href="#-features">Features</a> •
  <a href="#-controls">Controls</a> •
  <a href="#-build">Build</a>
</p>

<p align="center">
  <img alt="Build" src="https://github.com/MrGodFavourite/Moviebox-Desktop/actions/workflows/build-linux.yml/badge.svg">
</p>

---

## 🖼 Preview

<p align="center"><img src="assets/readme/home.svg" alt="Home layout illustration" width="100%"></p>
<p align="center"><img src="assets/readme/livetv.svg" alt="Live TV layout illustration" width="100%"></p>
<p align="center"><sub>Layout illustrations with placeholder artwork, not screenshots.</sub></p>

## ✨ Features

| | |
| --- | --- |
| 🏠 **Home** | Trending, Continue Watching and Favorites as poster rows |
| 🎬 **Details** | Seasons, episodes, audio languages, stream filters and downloads |
| 📺 **Live TV** | Country picker, categories, Kids, favorites and search |
| 🧩 **Addons** | Stremio-compatible addons, with one-time phone pairing |
| ▶️ **Players** | mpv, VLC, Celluloid, SMPlayer or your own command |
| 🔒 **Extras** | Backup and restore, checksum-verified updates, DNS-over-HTTPS for Live TV |

## 📦 Install

**Windows 10 / 11:** run `moviebox-desktop-windows-x64-setup.exe` from [Releases](../../releases/latest).

**Debian / Ubuntu:**

```bash
sudo apt install ./moviebox-desktop-amd64.deb mpv
```

## 🎮 Controls

| Key | Action |
| --- | --- |
| Arrows | Move |
| `Enter` / click | Open or play |
| `M` or `/` | Quick Menu and search |
| `Esc` | Close or go back |
| `F5` | Reload Home |
| `Ctrl+T` | Live TV |
| `Ctrl+P` | Choose player |
| `F10` | Settings |
| `F11` | Full screen |

Launch options: `--livetv`, `--menu`, `--addons-web`, `--self-check`, `--version`.

## 🛠 Build

GitHub Actions builds Linux and Windows packages on every push to `main`. A release is published only when you run the workflow manually.

```bash
bash build-linux.sh      # Linux (Rust 1.90+)
.\build-windows.ps1      # Windows
```

## 🙏 Credits

- [MovieBox-Tui](https://github.com/mesamirh/MovieBox-Tui) by mesamirh: core engine
- [MovieBox-Tv](https://github.com/MrGodFavourite/MovieBox-Tv): Android TV design reference
- [AnyFilm](https://github.com/solo12345689/AnyFilm) by solo12345689: Live TV inspiration

## ⚖️ Disclaimer

This app hosts no media. You are responsible for using only sources you have the right to access.

Released under the MIT License, see [`LICENSE`](LICENSE).
