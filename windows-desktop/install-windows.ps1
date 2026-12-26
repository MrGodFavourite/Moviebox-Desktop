<#
.SYNOPSIS
    One-command installer for MovieBox Desktop on Windows 10 & 11 (no Admin required).
    Automatically installs WezTerm (for crisp Kitty Graphics posters) and mpv via winget when missing.
.EXAMPLE
    irm https://raw.githubusercontent.com/MrGodFavourite/Moviebox-Desktop/main/windows-desktop/install-windows.ps1 | iex
#>
[CmdletBinding()]
param(
    [string]$InstallDir = (Join-Path $env:LOCALAPPDATA "MovieBox-Desktop"),
    [switch]$NoDesktopShortcut,
    [switch]$SkipDeps
)

$ErrorActionPreference = "Stop"
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$Repo = "MrGodFavourite/Moviebox-Desktop"
$ZipUrl = "https://github.com/$Repo/releases/latest/download/moviebox-desktop-windows-x64.zip"

Write-Host ""
Write-Host "=== MovieBox Desktop — Windows 10 / 11 Installer ===" -ForegroundColor Magenta
Write-Host "Install location: $InstallDir" -ForegroundColor Gray

$scriptDir = $PSScriptRoot
$localBin = $null
if ($scriptDir) {
    foreach ($candidate in @(
        (Join-Path $scriptDir "bin\moviebox-tui.exe"),
        (Join-Path $scriptDir "moviebox-tui.exe")
    )) {
        if (Test-Path -LiteralPath $candidate -PathType Leaf) {
            $localBin = $candidate
            break
        }
    }
}

$tempDir = $null
try {
    if ($localBin) {
        Write-Host "Installing from local bundle: $scriptDir" -ForegroundColor Cyan
        $sourceRoot = $scriptDir
    } else {
        $tempDir = Join-Path $env:TEMP ("moviebox-install-" + [Guid]::NewGuid().ToString("N"))
        New-Item -ItemType Directory -Path $tempDir -Force | Out-Null
        $zipPath = Join-Path $tempDir "moviebox-desktop-windows-x64.zip"

        Write-Host "Downloading latest Windows release from GitHub..." -ForegroundColor Cyan
        Invoke-WebRequest -Uri $ZipUrl -OutFile $zipPath -UseBasicParsing

        $extractDir = Join-Path $tempDir "extracted"
        Expand-Archive -Path $zipPath -DestinationPath $extractDir -Force

        $foundExe = Get-ChildItem -Path $extractDir -Filter "moviebox-tui.exe" -Recurse | Select-Object -First 1
        if (-not $foundExe) {
            throw "Downloaded archive does not contain moviebox-tui.exe."
        }
        $parent = $foundExe.Directory
        if ($parent.Name -ieq "bin") {
            $sourceRoot = $parent.Parent.FullName
        } else {
            $sourceRoot = $parent.FullName
        }
    }

    # Prepare target directories
    $binDir = Join-Path $InstallDir "bin"
    $assetsDir = Join-Path $InstallDir "assets"
    New-Item -ItemType Directory -Path $binDir -Force | Out-Null
    New-Item -ItemType Directory -Path $assetsDir -Force | Out-Null

    # Copy binary
    $exeSrc = Join-Path $sourceRoot "bin\moviebox-tui.exe"
    if (-not (Test-Path -LiteralPath $exeSrc)) {
        $exeSrc = Join-Path $sourceRoot "moviebox-tui.exe"
    }
    Copy-Item -LiteralPath $exeSrc -Destination (Join-Path $binDir "moviebox-tui.exe") -Force

    # Copy launcher scripts & uninstaller
    foreach ($f in @("moviebox-desktop.ps1", "moviebox-desktop.cmd", "uninstall-windows.ps1")) {
        $src = Join-Path $sourceRoot $f
        if (Test-Path -LiteralPath $src) {
            Copy-Item -LiteralPath $src -Destination (Join-Path $InstallDir $f) -Force
        }
    }

    # Copy the desktop UI (Live TV, menus, player picker)
    $guiSrc = Join-Path $sourceRoot "gui"
    if (Test-Path -LiteralPath $guiSrc) {
        $guiDst = Join-Path $InstallDir "gui"
        if (Test-Path -LiteralPath $guiDst) { Remove-Item -LiteralPath $guiDst -Recurse -Force }
        Copy-Item -LiteralPath $guiSrc -Destination $guiDst -Recurse -Force
    }

    # Copy icon if present
    $iconSrc = Join-Path $sourceRoot "assets\icon.ico"
    $iconDst = Join-Path $assetsDir "icon.ico"
    if (Test-Path -LiteralPath $iconSrc) {
        Copy-Item -LiteralPath $iconSrc -Destination $iconDst -Force
    }

    # Add InstallDir to User PATH (idempotent)
    $userPath = [Environment]::GetEnvironmentVariable("Path", "User")
    $parts = @()
    if ($userPath) {
        $parts = $userPath.Split(";") | Where-Object { $_ -and $_.Trim() -ne "" }
    }
    $alreadyInPath = $false
    foreach ($p in $parts) {
        if ($p.TrimEnd("\") -ieq $InstallDir.TrimEnd("\")) {
            $alreadyInPath = $true
            break
        }
    }
    if (-not $alreadyInPath) {
        $newPath = (($parts + $InstallDir) -join ";")
        [Environment]::SetEnvironmentVariable("Path", $newPath, "User")
        $env:Path = "$InstallDir;$env:Path"
        Write-Host "Added $InstallDir to your User PATH." -ForegroundColor Green
    }

    # Create Start Menu & Desktop shortcuts
    $wsh = New-Object -ComObject WScript.Shell
    $guiExe = Join-Path $InstallDir "gui\moviebox-desktop.exe"
    $launcherPs1 = Join-Path $InstallDir "moviebox-desktop.ps1"
    $psExe = Join-Path $env:SystemRoot "System32\WindowsPowerShell\v1.0\powershell.exe"
    $shortcutArgs = "-NoProfile -WindowStyle Hidden -ExecutionPolicy Bypass -File `"$launcherPs1`""

    $startMenuDir = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs"
    $startShortcut = $wsh.CreateShortcut((Join-Path $startMenuDir "MovieBox Desktop.lnk"))
    $startShortcut.TargetPath = $psExe
    $startShortcut.Arguments = $shortcutArgs
    $startShortcut.WorkingDirectory = $InstallDir
    $startShortcut.Description = "MovieBox Desktop - Stream movies, TV shows, and live TV"
    if (Test-Path -LiteralPath $iconDst) { $startShortcut.IconLocation = "$iconDst,0" }
    if (Test-Path -LiteralPath $guiExe) { $startShortcut.TargetPath = $guiExe; $startShortcut.Arguments = "" }
    $startShortcut.Save()
    Write-Host "Created Start Menu shortcut: MovieBox Desktop" -ForegroundColor Green

    if (-not $NoDesktopShortcut) {
        $desktopDir = [Environment]::GetFolderPath("Desktop")
        if ($desktopDir -and (Test-Path -LiteralPath $desktopDir)) {
            $deskShortcut = $wsh.CreateShortcut((Join-Path $desktopDir "MovieBox Desktop.lnk"))
            $deskShortcut.TargetPath = $psExe
            $deskShortcut.Arguments = $shortcutArgs
            $deskShortcut.WorkingDirectory = $InstallDir
            $deskShortcut.Description = "MovieBox Desktop - Stream movies, TV shows, and live TV"
            if (Test-Path -LiteralPath $iconDst) { $deskShortcut.IconLocation = "$iconDst,0" }
            if (Test-Path -LiteralPath $guiExe) { $deskShortcut.TargetPath = $guiExe; $deskShortcut.Arguments = "" }
    $deskShortcut.Save()
            Write-Host "Created Desktop shortcut: MovieBox Desktop" -ForegroundColor Green
        }
    }

    # Auto-install WezTerm (Kitty Graphics posters) and mpv via winget when missing
    if (-not $SkipDeps) {
        $winget = Get-Command "winget.exe" -ErrorAction SilentlyContinue

        $hasWezTerm = (Get-Command "wezterm.exe" -ErrorAction SilentlyContinue) `
            -or (Test-Path "C:\Program Files\WezTerm\wezterm.exe") `
            -or (Test-Path (Join-Path $env:LOCALAPPDATA "Programs\WezTerm\wezterm.exe"))

        $hasMpv = (Get-Command "mpv.exe" -ErrorAction SilentlyContinue) `
            -or (Test-Path "C:\Program Files\mpv\mpv.exe") `
            -or (Test-Path (Join-Path $env:LOCALAPPDATA "Microsoft\WinGet\Links\mpv.exe"))
        $hasVlc = (Get-Command "vlc.exe" -ErrorAction SilentlyContinue) `
            -or (Test-Path "C:\Program Files\VideoLAN\VLC\vlc.exe")

        if (-not $hasWezTerm) {
            if ($winget) {
                Write-Host ""
                Write-Host "Installing WezTerm via winget (for crisp Kitty Graphics posters)..." -ForegroundColor Cyan
                try {
                    & $winget.Source install --id wez.wezterm -e --accept-source-agreements --accept-package-agreements
                } catch {
                    Write-Host "Could not auto-install WezTerm. You can install it later with: winget install wez.wezterm" -ForegroundColor Yellow
                }
            } else {
                Write-Host "Optional: install WezTerm (https://wezfurlong.org/wezterm/) for crisp Kitty Graphics posters." -ForegroundColor Yellow
            }
        }

        if (-not $hasMpv -and -not $hasVlc) {
            if ($winget) {
                Write-Host ""
                Write-Host "Installing mpv video player via winget..." -ForegroundColor Cyan
                try {
                    & $winget.Source install --id shinchiro.mpv -e --accept-source-agreements --accept-package-agreements
                } catch {
                    Write-Host "Could not auto-install mpv. You can install it later with: winget install shinchiro.mpv" -ForegroundColor Yellow
                }
            } else {
                Write-Host "Install mpv from https://mpv.io/installation/ or VLC from https://www.videolan.org/" -ForegroundColor Yellow
            }
        }
    }

    Write-Host ""
    Write-Host "MovieBox Desktop installed successfully!" -ForegroundColor Green
    Write-Host "Launch from Start Menu ('MovieBox Desktop') or open a new terminal and run: moviebox-desktop" -ForegroundColor White
    Write-Host ""
} finally {
    if ($tempDir -and (Test-Path -LiteralPath $tempDir)) {
        Remove-Item -LiteralPath $tempDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}
