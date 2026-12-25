<div align="center">

<img src="linux-desktop/assets/icon.png" alt="Moviebox-Desktop Icon" width="96" />

# Moviebox-Desktop

**An ultra-lightweight Kitty-first Linux desktop port of MovieBox-Tv v2.0.0 — native Kitty Graphics Protocol posters (zero Cairo image drawer overhead), MX Player, Nuvio pill badges, Live TV, and instant playback in `mpv`, VLC, or any video player.**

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
  <img src="https://img.shields.io/badge/Linux-Mint%20%7C%20Ubuntu%20%7C%20Arch%20%7C%20Fedora-87cf3e?style=for-the-badge&logo=linux&logoColor=white&labelColor=18181b" alt="Supported Linux Distros" />
  <a href="LICENSE">
    <img src="https://img.shields.io/github/license/MrGodFavourite/Moviebox-Desktop?style=for-the-badge&color=10b981&labelColor=18181b" alt="MIT License" />
  </a>
  <a href="https://t.me/+zaQZHojweZA2Zjll">
    <img src="https://img.shields.io/badge/Telegram-Community-26A5E4?style=for-the-badge&logo=telegram&logoColor=white&labelColor=18181b" alt="Telegram Group" />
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
  <a href="#download--install">Download</a> ·
  <a href="#supported-distributions">Distros</a> ·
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

## Download & Install

| Package | Direct Download | Best For |
| :--- | :--- | :--- |
| **Debian / Linux Mint `.deb`** | [**Download `moviebox-desktop-amd64.deb`**](https://github.com/MrGodFavourite/Moviebox-Desktop/releases/latest/download/moviebox-desktop-amd64.deb) | Linux Mint 22.x (XFCE/Cinnamon/MATE), Ubuntu 24.04+, Debian 13+ |
| **Portable `.tar.gz`** | [**Download `moviebox-desktop-amd64.tar.gz`**](https://github.com/MrGodFavourite/Moviebox-Desktop/releases/latest/download/moviebox-desktop-amd64.tar.gz) | Arch, EndeavourOS, Manjaro, Fedora 40+, openSUSE Tumbleweed, or user-local `~/.local` install |
| **All Releases** | [**Browse GitHub Releases**](https://github.com/MrGodFavourite/Moviebox-Desktop/releases/latest) | Versioned builds, changelogs, and older packages |

### Quick Install on Linux Mint / Ubuntu 24.04+

```bash
wget https://github.com/MrGodFavourite/Moviebox-Desktop/releases/latest/download/moviebox-desktop-amd64.deb
sudo apt install ./moviebox-desktop-amd64.deb
```

Launch **MovieBox Desktop** from your Applications menu (*Multimedia → MovieBox Desktop*) or run `moviebox-desktop` in a terminal.

> [!NOTE]
> Prebuilt releases are compiled with baseline **`x86-64` (no AVX / AVX2)** flags so they run smoothly on older dual-core CPUs (such as Intel Pentium G2010) and low-RAM laptops (4 GB RAM) without `SIGILL` crashes.

---

## Supported Distributions

Prebuilt releases target **`x86_64` with `glibc >= 2.39`** (built on Ubuntu 24.04) and use standard **GTK3 + VTE 2.91 + Python 3**, so they work across most modern 64-bit Linux desktops (XFCE, Cinnamon, MATE, GNOME, KDE, etc.):

| Family | Supported Distros | Install Method |
| :--- | :--- | :--- |
| **Ubuntu / Mint / Debian** | Linux Mint 22.x (XFCE, Cinnamon, MATE), Ubuntu 24.04+ (Ubuntu, Xubuntu, Lubuntu, Kubuntu, MATE, Budgie), Pop!\_OS 24.04+, elementary OS 8+, KDE neon (24.04), Zorin OS 18+, Debian 13 (Trixie) / Sid, LMDE 7+ | Direct `.deb` install via `sudo apt install ./moviebox-desktop-amd64.deb` |
| **Arch-based** | Arch Linux, EndeavourOS, Manjaro, CachyOS | Install `gtk3 vte3 python-gobject mpv`, extract `.tar.gz`, and run `./install-local.sh` |
| **Fedora / openSUSE** | Fedora 40+, Nobara, openSUSE Tumbleweed | Install GTK3 + VTE + PyGObject + `mpv`, extract `.tar.gz`, and run `./install-local.sh` |
| **Older / ARM64 / musl** | Linux Mint 21.x, Ubuntu 22.04, Debian 12 Bookworm (`glibc < 2.39`), Alpine Linux (musl), Raspberry Pi / ARM64 | Build locally from source (see [Build from Source](#build-from-source)) |

<details>
<summary><strong>Install commands for Arch, Fedora &amp; openSUSE (using the portable <code>.tar.gz</code>)</strong></summary>

**Arch / EndeavourOS / Manjaro:**
```bash
sudo pacman -S --needed gtk3 vte3 python-gobject mpv
wget https://github.com/MrGodFavourite/Moviebox-Desktop/releases/latest/download/moviebox-desktop-amd64.tar.gz
tar -xzf moviebox-desktop-amd64.tar.gz && cd Moviebox-Desktop-*-amd64
./install-local.sh
```

**Fedora 40+ / Nobara:**
```bash
sudo dnf install gtk3 vte291 python3-gobject mpv
wget https://github.com/MrGodFavourite/Moviebox-Desktop/releases/latest/download/moviebox-desktop-amd64.tar.gz
tar -xzf moviebox-desktop-amd64.tar.gz && cd Moviebox-Desktop-*-amd64
./install-local.sh
```

**openSUSE Tumbleweed:**
```bash
sudo zypper install gtk3 typelib-1_0-Vte-2_91 python3-gobject mpv
wget https://github.com/MrGodFavourite/Moviebox-Desktop/releases/latest/download/moviebox-desktop-amd64.tar.gz
tar -xzf moviebox-desktop-amd64.tar.gz && cd Moviebox-Desktop-*-amd64
./install-local.sh
```

</details>

---

## Features

### Ultra-Lightweight Kitty-First Architecture (0 MB Idle Python/GTK RAM)
- **Native Kitty Graphics Protocol Posters:** Launches `moviebox-tui` directly in **Kitty** (or **Ghostty** / **WezTerm**) via `exec` — eliminating the resident Python/GTK3/VTE process and software Cairo poster drawer overlay completely.
- **On-Demand Desktop Helpers:** Live TV (`--livetv` / <kbd>Ctrl</kbd>+<kbd>T</kbd>), Quick Menu (`--menu` / <kbd>F10</kbd>), Player Picker (`--player` / <kbd>Ctrl</kbd>+<kbd>P</kbd>), and Addons Web UI (`--addons-web`) spawn only when opened and free 100% of their RAM when closed.
- **Optional GTK3/VTE Fallback:** Pass `--gtk` (or switch in Quick Menu → *Terminal Backend*) if Kitty/Ghostty/WezTerm is not installed.
- **Live Synced Themes:** Pure-black **OLED (`#000000`)**, **Catppuccin Mocha**, **Nord**, **Dracula**, **Gruvbox**, and **Tokyo Night** synced live between the Rust engine and GTK3 window.
- **Clean Desktop UX:** Hideable top toolbar (<kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>H</kbd>), fullscreen mode (<kbd>F11</kbd>), live text zoom (<kbd>Ctrl</kbd>+<kbd>+</kbd> / <kbd>-</kbd>), and non-intrusive in-app toasts.

### Plays in `mpv` or Any External Video Player
- **First-class `mpv` integration:** Uses your `~/.config/mpv/mpv.conf` directly with automatic **resume progress sync** back to Watch History.
- **Multi-player switcher (<kbd>Ctrl</kbd>+<kbd>P</kbd>):** Switch anytime between **mpv**, **VLC**, **Celluloid**, **SMPlayer**, **Haruna**, **Parole**, **Totem**, **Kodi**, a **Custom command**, or **Ask every time**.
- **Full stream forwarding:** Passes `User-Agent`, `Referer`, `Origin`, `Cookie`, subtitle tracks, and resume timestamps cleanly to your player.

### Native Live TV Window (<kbd>Ctrl</kbd>+<kbd>T</kbd>)
- **India (All-in-One):** JioTV (multi-worker & ManishWorker API fallbacks), FanCode, SonyLIV, SunXT, Live Sports / CricHD, DishTV, Waves, Dangal, LG TV, and India IPTV.
- **India only & Custom M3U:** Indian sources plus local `.m3u` file or remote URL loading.
- **Fast & Resilient:** Built-in **Cloudflare DNS-over-HTTPS (`1.1.1.1`)** fallback, 6-hour disk cache, category sidebar, instant search, persistent favorites, and 1-click playback in `mpv` / VLC.

### Movies, Series, Addons & Fast Downloads
- **Synced with MovieBox-Tv v2.0.0:** Includes the new **MX Player** provider, **Nuvio-style color-coded pill badges** with `b`/`B` badge-group filtering (`0` to reset), **stale-while-revalidate addon caching**, **Addons from Phone/Browser Web UI** (`--addons-web`, port `8765`), MovieBox TV session/caption/IMAX/UGC fixes, RAM-aware DASH segment caching, torrent free-space guards, and dead-code removal (no Node.js required).
- **High-speed downloads & USB drive picker:** Multi-chunk downloader with auto-detected mounted USB/SD drives (`/media/$USER`), free-space readout, and FAT32 4 GB warnings.
- **Built-in Maintenance Tools:** Quick Menu (<kbd>F10</kbd>), automatic Backup & Restore (`~/Documents/MovieBox-backup/`), **MovieBox Self-Test**, **Export Diagnostics**, and **In-App GitHub Releases Auto-Updater**.

---

## Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| <kbd>F10</kbd> · <kbd>Ctrl</kbd>+<kbd>M</kbd> | Open the Quick Menu |
| <kbd>Ctrl</kbd>+<kbd>T</kbd> | Open Native Live TV window |
| <kbd>Ctrl</kbd>+<kbd>P</kbd> | Choose default video player (`mpv`, VLC, custom, etc.) |
| <kbd>Ctrl</kbd>+<kbd>+</kbd> / <kbd>Ctrl</kbd>+<kbd>-</kbd> / <kbd>Ctrl</kbd>+<kbd>0</kbd> | Increase / decrease / reset text size |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>H</kbd> | Show or hide the top toolbar |
| <kbd>F11</kbd> | Toggle fullscreen mode |
| <kbd>/</kbd> · <kbd>f</kbd> · <kbd>d</kbd> | Search · Favorite · Download (inside TUI) |

---

## Build from Source

<details>
<summary><strong>Click to expand local build instructions (also for older distros / ARM64)</strong></summary>

```bash
git clone https://github.com/MrGodFavourite/Moviebox-Desktop.git
cd Moviebox-Desktop
./build-linux.sh
./build-deb.sh
sudo apt install ./dist/moviebox-desktop_*_amd64.deb
```

On non-Debian or ARM64 systems, build the Rust binary directly and run `./install-local.sh`:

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
