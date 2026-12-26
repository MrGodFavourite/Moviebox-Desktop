<#
.SYNOPSIS
    MovieBox Desktop launcher for Windows 10 & Windows 11.
.DESCRIPTION
    Launches the native Rust moviebox-tui engine inside WezTerm (Kitty Graphics posters),
    Windows Terminal (truecolor + Sixel support), or a visible PowerShell console on Windows 10,
    with built-in DNS-over-HTTPS (DoH) and automatic mpv / VLC detection.
#>
[CmdletBinding()]
param(
    [ValidateSet("auto", "mpv", "vlc")]
    [string]$Player = "auto",

    [ValidateSet("auto", "kitty", "sixel", "halfblocks", "none")]
    [string]$Protocol = "auto",

    [switch]$NoTerminal,
    [switch]$Update,
    [switch]$Version,
    [switch]$Help
)

$ErrorActionPreference = "Stop"
$AppVersion = "2.0.0"

if ($Version) {
    Write-Host "MovieBox Desktop $AppVersion (Windows 10 / 11)"
    exit 0
}

if ($Help) {
    Write-Host "MovieBox Desktop $AppVersion (Windows 10 / 11)"
    Write-Host ""
    Write-Host "Usage: moviebox-desktop [OPTIONS]"
    Write-Host ""
    Write-Host "Options:"
    Write-Host "  -Player <auto|mpv|vlc>                       Select preferred external video player"
    Write-Host "  -Protocol <auto|kitty|sixel|halfblocks|none> Force terminal image protocol"
    Write-Host "  -NoTerminal                                  Run directly in the current terminal"
    Write-Host "  -Update                                      Download and install the latest release"
    Write-Host "  -Version                                     Show version"
    Write-Host "  -Help                                        Show this help"
    exit 0
}

if ($Update) {
    Write-Host "Checking for the latest MovieBox Desktop release..." -ForegroundColor Cyan
    $installerUrl = "https://raw.githubusercontent.com/MrGodFavourite/Moviebox-Desktop/main/windows-desktop/install-windows.ps1"
    Invoke-RestMethod -Uri $installerUrl | Invoke-Expression
    exit $LASTEXITCODE
}

function Find-MovieBoxBinary {
    if ($env:MOVIEBOX_BIN -and (Test-Path -LiteralPath $env:MOVIEBOX_BIN -PathType Leaf)) {
        return $env:MOVIEBOX_BIN
    }

    $candidates = @(
        (Join-Path $PSScriptRoot "bin\moviebox-tui.exe"),
        (Join-Path $PSScriptRoot "moviebox-tui.exe"),
        (Join-Path $env:LOCALAPPDATA "MovieBox-Desktop\bin\moviebox-tui.exe"),
        (Join-Path $env:LOCALAPPDATA "MovieBox-Desktop\moviebox-tui.exe"),
        (Join-Path (Split-Path $PSScriptRoot -Parent) "moviebox\target\x86_64-pc-windows-msvc\release\moviebox-tui.exe"),
        (Join-Path (Split-Path $PSScriptRoot -Parent) "moviebox\target\release\moviebox-tui.exe")
    )

    foreach ($c in $candidates) {
        if ($c -and (Test-Path -LiteralPath $c -PathType Leaf)) {
            return $c
        }
    }

    $cmd = Get-Command "moviebox-tui.exe" -ErrorAction SilentlyContinue
    if ($cmd) { return $cmd.Source }
    return $null
}

function Find-WezTerm {
    foreach ($name in @("wezterm-gui.exe", "wezterm.exe")) {
        $cmd = Get-Command $name -ErrorAction SilentlyContinue
        if ($cmd) { return $cmd.Source }
    }
    $paths = @(
        "C:\Program Files\WezTerm\wezterm-gui.exe",
        "C:\Program Files\WezTerm\wezterm.exe",
        (Join-Path $env:LOCALAPPDATA "Programs\WezTerm\wezterm-gui.exe"),
        (Join-Path $env:LOCALAPPDATA "Programs\WezTerm\wezterm.exe")
    )
    foreach ($p in $paths) {
        if ($p -and (Test-Path -LiteralPath $p -PathType Leaf)) {
            return $p
        }
    }
    return $null
}

# Prefer the full desktop UI when it is installed.
$gui = Join-Path $PSScriptRoot "gui\moviebox-desktop.exe"
if ((Test-Path -LiteralPath $gui) -and $Player -eq "auto" -and $Protocol -eq "auto" -and -not $NoTerminal) {
    Start-Process -FilePath $gui
    exit 0
}

$binPath = Find-MovieBoxBinary
if (-not $binPath) {
    Write-Host "ERROR: moviebox-tui.exe was not found." -ForegroundColor Red
    Write-Host "Reinstall with: irm https://raw.githubusercontent.com/MrGodFavourite/Moviebox-Desktop/main/windows-desktop/install-windows.ps1 | iex" -ForegroundColor Yellow
    if (-not $NoTerminal) { Read-Host "Press Enter to exit" }
    exit 1
}

# Re-launch inside a visible WezTerm, Windows Terminal, or PowerShell console window
# when invoked from a Start Menu / Desktop shortcut (which may start hidden).
$inModernTerm = ($env:WT_SESSION -or $env:TERM_PROGRAM -eq "WezTerm" -or $env:TERM_PROGRAM -eq "mintty")
if (-not $NoTerminal -and -not $inModernTerm) {
    $selfScript = $MyInvocation.MyCommand.Path
    $quotedSelf = '"' + $selfScript + '"'
    $psExe = Join-Path $env:SystemRoot "System32\WindowsPowerShell\v1.0\powershell.exe"
    $psArgs = "-NoProfile -ExecutionPolicy Bypass -File $quotedSelf -NoTerminal"
    if ($Player -ne "auto") { $psArgs += " -Player $Player" }
    if ($Protocol -ne "auto") { $psArgs += " -Protocol $Protocol" }

    $wezterm = Find-WezTerm
    if ($wezterm) {
        Start-Process -FilePath $wezterm -ArgumentList "start -- `"$psExe`" $psArgs"
        exit 0
    }

    $wt = Get-Command "wt.exe" -ErrorAction SilentlyContinue
    if ($wt) {
        Start-Process -FilePath $wt.Source -ArgumentList "--title `"MovieBox Desktop`" --maximized `"$psExe`" $psArgs"
        exit 0
    }

    # Windows 10 fallback when neither WezTerm nor Windows Terminal is installed:
    # always open a visible console window so the TUI has an interactive TTY.
    Start-Process -FilePath $psExe -ArgumentList $psArgs
    exit 0
}

# Ensure UTF-8 console rendering for TUI borders/icons on Windows 10 & 11
try {
    $utf8NoBom = New-Object System.Text.UTF8Encoding($false)
    [Console]::OutputEncoding = $utf8NoBom
    [Console]::InputEncoding = $utf8NoBom
} catch {
    # Ignore if host does not expose Console encodings
}

# Ensure Windows config/data/cache directories exist
$configDir  = Join-Path $env:APPDATA "moviebox-desktop"
$dataDir    = Join-Path $env:APPDATA "moviebox-desktop\data"
$cacheDir   = Join-Path $env:LOCALAPPDATA "moviebox-desktop\cache"
$runtimeDir = Join-Path $env:LOCALAPPDATA "moviebox-desktop\runtime"
$dlDir      = Join-Path $env:USERPROFILE "Downloads"

foreach ($d in @($configDir, $dataDir, $cacheDir, $runtimeDir)) {
    if (-not (Test-Path -LiteralPath $d)) {
        New-Item -ItemType Directory -Path $d -Force | Out-Null
    }
}

$env:COLORTERM = "truecolor"
$env:MOVIEBOX_DESKTOP = "1"
if (-not $env:MOVIEBOX_DOH) {
    $env:MOVIEBOX_DOH = "1"
}
$env:MOVIEBOX_CONFIG_DIR   = $configDir
$env:MOVIEBOX_DATA_DIR     = $dataDir
$env:MOVIEBOX_CACHE_DIR    = $cacheDir
$env:MOVIEBOX_FILES        = $runtimeDir
$env:MOVIEBOX_DOWNLOAD_DIR = $dlDir

if ($Player -ne "auto") {
    $env:MOVIEBOX_PLAYER = $Player
}

if ($Protocol -ne "auto") {
    $env:MOVIEBOX_IMAGE_PROTOCOL = $Protocol
} elseif ($env:TERM_PROGRAM -eq "WezTerm") {
    $env:MOVIEBOX_IMAGE_PROTOCOL = "kitty"
}

try {
    $Host.UI.RawUI.WindowTitle = "MovieBox Desktop"
} catch {
    # Ignore if console host does not allow setting title
}

& $binPath
$rc = $LASTEXITCODE
if ($rc -ne 0) {
    Write-Host ""
    Write-Host "MovieBox Desktop exited with code $rc." -ForegroundColor Red
    Read-Host "Press Enter to close"
}
exit $rc
