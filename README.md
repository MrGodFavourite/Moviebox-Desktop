<div align="center">

<img src="linux-desktop/assets/icon.png" alt="Moviebox-Desktop Icon" width="96" />

# Moviebox-Desktop

**An ultra-lightweight desktop port of MovieBox-Tv v2.0.0 for Linux & Windows 10 / 11 — native Kitty / Sixel terminal posters, MX Player, Nuvio pill badges, Live TV, and instant playback in `mpv`, VLC, or any video player.**

<p>
  <a href="https://github.com/MrGodFavourite/Moviebox-Desktop/releases/latest">
    <img src="https://img.shields.io/github/v/release/MrGodFavourite/Moviebox-Desktop?style=for-the-badge&logo=github&color=7c3aed&labelColor=18181b" alt="Latest Release" />
  </a>
  <a href="https://github.com/MrGodFavourite/Moviebox-Desktop/releases">
    <img src="https://img.shields.io/github/downloads/MrGodFavourite/Moviebox-Desktop/total?style=for-the-badge&color=0ea5e9&labelColor=18181b" alt="Total Downloads" />
  </a>
  <a href="https://github.com/MrGodFavourite/Moviebox-Desktop/actions/workflows/build-linux.yml">
    <img src="https://img.shields.io/github/actions/workflow/status/MrGodFavourite/Moviebox-Desktop/build-linux.yml?style=for-the-badge&logo=githubactions&logoColor=white&label=Build&labelColor=18181b" alt="Build Status" />
  </a>
  <img src="https://img.shields.io/badge/Windows%2010%20%2F%2011-x64-0078D6?style=for-the-badge&logo=windows11&logoColor=white&labelColor=18181b" alt="Windows 11 Supported" />
  <img src="https://img.shields.io/badge/Linux-Mint%20%7C%20Ubuntu%20%7C%20Arch%20%7C%20Fedora-87cf3e?style=for-the-badge&logo=linux&logoColor=white&labelColor=18181b" alt="Supported Linux Distros" />
  <a href="LICENSE">
    <img src="https://img.shields.io/github/license/MrGodFavourite/Moviebox-Desktop?style=for-the-badge&color=10b981&labelColor=18181b" alt="MIT License" />
  </a>
  <a href="https://t.me/+zaQZHojweZA2Zjll">
    <img src="https://img.shields.io/badge/Telegram-Community-26A5E4?style=for-the-badge&logo=telegram&logoColor=white&labelColor=18181b" alt="Telegram Group" />
  </a>
</p>

<p>
  <a href="https://github.com/MrGodFavourite/Moviebox-Desktop/releases/latest/download/moviebox-desktop-windows-x64-setup.exe">
    <img src="https://img.shields.io/badge/Download-Windows%2010%2F11%20Installer%20(.exe)-0078D6?style=for-the-badge&logo=windows11&logoColor=white&labelColor=18181b" alt="Download Windows 11 Installer" />
  </a>
  <a href="https://github.com/MrGodFavourite/Moviebox-Desktop/releases/latest/download/moviebox-desktop-windows-x64.zip">
    <img src="https://img.shields.io/badge/Download-Windows%2010%2F11%20Portable%20(.zip)-0284c7?style=for-the-badge&logo=windows11&logoColor=white&labelColor=18181b" alt="Download Windows 11 Portable" />
  </a>
</p>

<p>
  <a href="https://github.com/MrGodFavourite/Moviebox-Desktop/releases/latest/download/moviebox-desktop-amd64.deb">
    <img src="https://img.shields.io/badge/Download-.deb%20(Linux%20Mint%20%2F%20Ubuntu)-2563eb?style=for-the-badge&logo=debian&logoColor=white&labelColor=18181b" alt="Download .deb" />
  </a>
  <a href="https://github.com/MrGodFavourite/Moviebox-Desktop/releases/latest/download/moviebox-desktop-amd64.tar.gz">
    <img src="https://img.shields.io/badge/Download-Portable%20.tar.gz-0f766e?style=for-the-badge&logo=linux&logoColor=white&labelColor=18181b" alt="Download .tar.gz" />
  </a>
</p>

<p>
  <a href="#ui-preview">UI Preview</a> ·
  <a href="#download--install">Download</a> ·
  <a href="#quick-install-on-windows-11">Windows 11</a> ·
  <a href="#supported-platforms">Platforms</a> ·
  <a href="#features">Features</a> ·
  <a href="#keyboard-shortcuts">Shortcuts</a> ·
  <a href="#build-from-source">Build</a> ·
  <a href="#credits">Credits</a> ·
  <a href="https://github.com/MrGodFavourite/Moviebox-Desktop/issues">Issues</a>
</p>

</div>

> [!WARNING]
> **Community / AI-assisted port.** Based on [MovieBox-Tui](https://github.com/mesamirh/MovieBox-Tui) by **mesamirh** and [MovieBox-Tv](https://github.com/MrGodFavourite/MovieBox-Tv), with Live TV catalogs adapted from [AnyFilm](https://github.com/solo12345689/AnyFilm) by **solo12345689**. Full credit for the original concepts and upstream code goes to their creators.

---

## UI Preview

<p align="center">
  <img src="assets/screenshots/tui-home.png" alt="Moviebox-Desktop v2.0.0 Main TUI with Native Terminal Posters and Pill Badges" width="100%" />
</p>

<p align="center">
  <em>Main TUI — native terminal poster rendering, Nuvio-style quality pill badges (4K HDR, Dolby Vision, 1080p), and zero idle GUI overhead.</em>
</p>

<p align="center">
  <img src="assets/screenshots/livetv-ui.png" alt="Moviebox-Desktop Native Live TV Window" width="100%" />
</p>

<p align="center">
  <em>On-demand Native Live TV Browser — category sidebar, instant search, favorites, and 1-click playback in <code>mpv</code>.</em>
</p>

---

## Download & Install

| Platform / Package | Direct Download | Best For |
| :--- | :--- | :--- |
| **Windows 10 / 11 Installer (`.exe`)** | [**Download `moviebox-desktop-windows-x64-setup.exe`**](https://github.com/MrGodFavourite/Moviebox-Desktop/releases/latest/download/moviebox-desktop-windows-x64-setup.exe) | 1-click Windows 11 (x64) install with Start Menu / Desktop shortcuts & PATH setup (no Admin needed) |
| **Windows 10 / 11 Portable (`.zip`)** | [**Download `moviebox-desktop-windows-x64.zip`**](https://github.com/MrGodFavourite/Moviebox-Desktop/releases/latest/download/moviebox-desktop-windows-x64.zip) | Portable USB/folder run on Windows 11 (x64) — zero Visual C++ Redistributable required |
| **Debian / Linux Mint `.deb`** | [**Download `moviebox-desktop-amd64.deb`**](https://github.com/MrGodFavourite/Moviebox-Desktop/releases/latest/download/moviebox-desktop-amd64.deb) | Linux Mint 22.x (XFCE/Cinnamon/MATE), Ubuntu 24.04+, Debian 13+ |
| **Linux Portable `.tar.gz`** | [**Download `moviebox-desktop-amd64.tar.gz`**](https://github.com/MrGodFavourite/Moviebox-Desktop/releases/latest/download/moviebox-desktop-amd64.tar.gz) | Arch, EndeavourOS, Manjaro, Fedora 40+, openSUSE Tumbleweed, or user-local `~/.local` install |
| **All Releases** | [**Browse GitHub Releases**](https://github.com/MrGodFavourite/Moviebox-Desktop/releases/latest) | Versioned builds, changelogs, and older packages |

### Quick Install on Windows 10 / 11

**Option 1 — 1-Click Installer (Recommended):**
Download and run [**`moviebox-desktop-windows-x64-setup.exe`**](https://github.com/MrGodFavourite/Moviebox-Desktop/releases/latest/download/moviebox-desktop-windows-x64-setup.exe). It installs per-user into `%LOCALAPPDATA%\MovieBox-Desktop` (no Admin/UAC prompt required), adds `moviebox-desktop` to your `PATH`, and creates Start Menu & Desktop shortcuts.

**Option 2 — 1-Line PowerShell Install:**
Open **Windows Terminal** (PowerShell) and run:

```powershell
irm https://raw.githubusercontent.com/MrGodFavourite/Moviebox-Desktop/main/windows-desktop/install-windows.ps1 | iex
```

**Recommended Video Player on Windows 11 (`mpv`):**
If you don't already have `mpv` or VLC installed, install `mpv` in one command:

```powershell
winget install --id shinchiro.mpv -e
```

Launch **MovieBox Desktop** from the **Start Menu**, **Desktop shortcut**, or by running `moviebox-desktop` in Windows Terminal.

> [!TIP]
> **Windows 10 / 11 Poster Rendering & Dependencies:** Both the `.exe` installer and 1-line PowerShell installer can automatically install **WezTerm** (native Kitty Graphics posters — since Kitty is Linux/macOS-only) and **`mpv`** via `winget`. If WezTerm isn't installed, MovieBox Desktop automatically falls back to **Windows Terminal** (Sixel/truecolor) or PowerShell. To update anytime on Windows, run `moviebox-desktop -Update`.

### Quick Install on Linux Mint / Ubuntu 24.04+

```bash
wget https://github.com/MrGodFavourite/Moviebox-Desktop/releases/latest/download/moviebox-desktop-amd64.deb
sudo apt install ./moviebox-desktop-amd64.deb
```

Launch **MovieBox Desktop** from your Applications menu (*Multimedia → MovieBox Desktop*) or run `moviebox-desktop` in a terminal.

> [!NOTE]
> Prebuilt Linux releases are compiled with baseline **`x86-64` (no AVX / AVX2)** flags so they run smoothly on older dual-core CPUs (such as Intel Pentium G2010) and low-RAM laptops (4 GB RAM) without `SIGILL` crashes. Windows 11 builds are statically linked (`+crt-static`) with zero external runtime DLLs required.

---

## Supported Platforms

| OS / Family | Supported Systems | Install Method |
| :--- | :--- | :--- |
| **Windows 10 / 11** | Windows 10 & Windows 11 (x64) — Windows Terminal / WezTerm | Run [**`moviebox-desktop-windows-x64-setup.exe`**](https://github.com/MrGodFavourite/Moviebox-Desktop/releases/latest/download/moviebox-desktop-windows-x64-setup.exe) or 1-line PowerShell installer |
| **Ubuntu / Mint / Debian** | Linux Mint 22.x (XFCE, Cinnamon, MATE), Ubuntu 24.04+, Pop!\_OS 24.04+, elementary OS 8+, KDE neon (24.04), Zorin OS 18+, Debian 13 (Trixie) / Sid, LMDE 7+ | Direct `.deb` install via `sudo apt install ./moviebox-desktop-amd64.deb` |
| **Arch-based** | Arch Linux, EndeavourOS, Manjaro, CachyOS | Install `kitty mpv` (or `gtk3 vte3 python-gobject mpv`), extract `.tar.gz`, and run `./install-local.sh` |
| **Fedora / openSUSE** | Fedora 40+, Nobara, openSUSE Tumbleweed | Install `kitty mpv` (or GTK3 + VTE + PyGObject + `mpv`), extract `.tar.gz`, and run `./install-local.sh` |
| **Older / ARM64 / musl** | Linux Mint 21.x, Ubuntu 22.04, Debian 12 Bookworm (`glibc < 2.39`), Alpine Linux (musl), Raspberry Pi / ARM64 | Build locally from source (see [Build from Source](#build-from-source)) |

<details>
<summary><strong>Install commands for Arch, Fedora &amp; openSUSE (using the portable <code>.tar.gz</code>)</strong></summary>

**Arch / EndeavourOS / Manjaro:**
```bash
sudo pacman -S --needed kitty gtk3 vte3 python-gobject mpv
wget https://github.com/MrGodFavourite/Moviebox-Desktop/releases/latest/download/moviebox-desktop-amd64.tar.gz
tar -xzf moviebox-desktop-amd64.tar.gz && cd Moviebox-Desktop-*-amd64
./install-local.sh
```

**Fedora 40+ / Nobara:**
```bash
sudo dnf install kitty gtk3 vte291 python3-gobject mpv
wget https://github.com/MrGodFavourite/Moviebox-Desktop/releases/latest/download/moviebox-desktop-amd64.tar.gz
tar -xzf moviebox-desktop-amd64.tar.gz && cd Moviebox-Desktop-*-amd64
./install-local.sh
```

**openSUSE Tumbleweed:**
```bash
sudo zypper install kitty gtk3 typelib-1_0-Vte-2_91 python3-gobject mpv
wget https://github.com/MrGodFavourite/Moviebox-Desktop/releases/latest/download/moviebox-desktop-amd64.tar.gz
tar -xzf moviebox-desktop-amd64.tar.gz && cd Moviebox-Desktop-*-amd64
./install-local.sh
```

</details>

---

## Features

### Ultra-Lightweight Terminal-First Architecture (0 MB Idle GUI RAM)
- **Native Terminal Graphics Posters:** Runs `moviebox-tui` directly in **Kitty** / **Ghostty** / **WezTerm** on Linux and **WezTerm** / **Windows Terminal** on Windows 11 — eliminating heavy resident GUI wrappers completely.
- **On-Demand Linux Desktop Helpers:** Live TV (`--livetv` / <kbd>Ctrl</kbd>+<kbd>T</kbd>), Quick Menu (`--menu` / <kbd>F10</kbd>), Player Picker (`--player` / <kbd>Ctrl</kbd>+<kbd>P</kbd>), and Addons Web UI (`--addons-web`) spawn only when opened and free 100% of their RAM when closed.
- **Optional GTK3/VTE Fallback (Linux):** Pass `--gtk` (or switch in Quick Menu → *Terminal Backend*) if Kitty/Ghostty/WezTerm is not installed.
- **Live Synced Themes:** Pure-black **OLED (`#000000`)**, **Catppuccin Mocha**, **Nord**, **Dracula**, **Gruvbox**, and **Tokyo Night**.

### Plays in `mpv` or Any External Video Player
- **First-class `mpv` integration:** Auto-detected on both Windows 11 (PATH, Winget, Scoop, Chocolatey, Program Files) and Linux, using your `mpv.conf` directly with automatic **resume progress sync** back to Watch History.
- **Multi-player support:** Switch anytime between **mpv**, **VLC**, **Celluloid**, **SMPlayer**, **Haruna**, **Parole**, **Totem**, **Kodi**, a **Custom command**, or **Ask every time** (Linux <kbd>Ctrl</kbd>+<kbd>P</kbd>; Windows `-Player mpv|vlc`).
- **Full stream forwarding:** Passes `User-Agent`, `Referer`, `Origin`, `Cookie`, subtitle tracks, and resume timestamps cleanly to your player.

### Native Live TV Window (<kbd>Ctrl</kbd>+<kbd>T</kbd> on Linux)
- **India (All-in-One):** JioTV (multi-worker & ManishWorker API fallbacks), FanCode, SonyLIV, SunXT, Live Sports / CricHD, DishTV, Waves, Dangal, LG TV, and India IPTV.
- **India only & Custom M3U:** Indian sources plus local `.m3u` file or remote URL loading.
- **Fast & Resilient:** Built-in **Cloudflare DNS-over-HTTPS (`1.1.1.1`)** fallback, 6-hour disk cache, category sidebar, instant search, persistent favorites, and 1-click playback in `mpv` / VLC.

### Movies, Series, Addons & Fast Downloads
- **Synced with MovieBox-Tv v2.0.0:** Includes the **MX Player** provider, **Nuvio-style color-coded pill badges** with `b`/`B` badge-group filtering (`0` to reset), **stale-while-revalidate addon caching**, **Addons from Phone/Browser Web UI** (`--addons-web`, port `8765`), MovieBox TV session/caption/IMAX/UGC fixes, RAM-aware DASH segment caching, torrent free-space guards, and zero Node.js dependency.
- **Built-in DNS-over-HTTPS (DoH):** Enabled by default on both Linux and Windows 11 to bypass ISP DNS blocks automatically.
- **High-speed downloads & maintenance tools:** Multi-chunk downloader, Backup & Restore, Self-Test, Export Diagnostics, and GitHub Releases updater (`moviebox-desktop -Update` on Windows 11; in-app updater on Linux).

---

## Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| <kbd>/</kbd> · <kbd>f</kbd> · <kbd>d</kbd> | Search · Favorite · Download (inside TUI, Linux & Windows 11) |
| <kbd>b</kbd> · <kbd>B</kbd> · <kbd>0</kbd> | Cycle / reverse / reset Nuvio-style stream badge filters |
| <kbd>F10</kbd> · <kbd>Ctrl</kbd>+<kbd>M</kbd> | Open the Quick Menu (Linux) |
| <kbd>Ctrl</kbd>+<kbd>T</kbd> | Open Native Live TV window (Linux) |
| <kbd>Ctrl</kbd>+<kbd>P</kbd> | Choose default video player (`mpv`, VLC, custom, etc. — Linux) |
| <kbd>Ctrl</kbd>+<kbd>+</kbd> / <kbd>Ctrl</kbd>+<kbd>-</kbd> / <kbd>Ctrl</kbd>+<kbd>0</kbd> | Increase / decrease / reset text size |
| <kbd>F11</kbd> | Toggle fullscreen mode |

---

## Build from Source

<details>
<summary><strong>Click to expand local build instructions (Windows 11 &amp; Linux)</strong></summary>

### Windows 11 (PowerShell)

Requires [Rust (MSVC toolchain)](https://rustup.rs/):

```powershell
git clone https://github.com/MrGodFavourite/Moviebox-Desktop.git
cd Moviebox-Desktop
.\build-windows.ps1
.\windows-desktop\install-windows.ps1
```

### Linux (Debian / Mint / Ubuntu)

```bash
git clone https://github.com/MrGodFavourite/Moviebox-Desktop.git
cd Moviebox-Desktop
./build-linux.sh
./build-deb.sh
sudo apt install ./dist/moviebox-desktop_*_amd64.deb
```

On non-Debian or ARM64 Linux systems:

```bash
cd moviebox && cargo build --release --locked
mkdir -p ../linux-desktop/bin && cp target/release/moviebox-tui ../linux-desktop/bin/
cd .. && ./install-local.sh
```

</details>

---

## Credits

- **[MovieBox-Tui](https://github.com/mesamirh/MovieBox-Tui)** by **mesamirh** — Core Rust TUI & streaming engine.
- **[MovieBox-Tv](https://github.com/MrGodFavourite/MovieBox-Tv)** — Upstream Android TV wrapper, provider patches, and native poster protocol.
- **[AnyFilm](https://github.com/solo12345689/AnyFilm)** by **solo12345689** — Live TV catalog inspiration (MIT License).

Released under the **MIT License** — see [`LICENSE`](LICENSE) for details.
