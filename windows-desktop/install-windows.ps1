<#
.SYNOPSIS
    One-command installer for MovieBox Desktop on Windows 11 (no Admin required).
.EXAMPLE
    irm https://raw.githubusercontent.com/MrGodFavourite/Moviebox-Desktop/main/windows-desktop/install-windows.ps1 | iex
#>
[CmdletBinding()]
param(
    [string]$InstallDir = (Join-Path $env:LOCALAPPDATA "MovieBox-Desktop"),
    [switch]$NoDesktopShortcut,
    [switch]$SkipMpvCheck
)

$ErrorActionPreference = "Stop"
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$Repo = "MrGodFavourite/Moviebox-Desktop"
$ZipUrl = "https://github.com/$Repo/releases/latest/download/moviebox-desktop-windows-x64.zip"

Write-Host ""
Write-Host "=== MovieBox Desktop — Windows 11 Installer ===" -ForegroundColor Magenta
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

        Write-Host "Downloading latest Windows 11 release from GitHub..." -ForegroundColor Cyan
        Invoke-WebRequest -Uri $ZipUrl -OutFile $zipPath -UseBasicParsing

        $extractDir = Join-Path $tempDir "extracted"
        Expand-Archive -Path $zipPath -DestinationPath $extractDir -Force

        # Handle either flat archive or single top-level folder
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
            $deskShortcut.Save()
            Write-Host "Created Desktop shortcut: MovieBox Desktop" -ForegroundColor Green
        }
    }

    # Check for mpv or VLC
    if (-not $SkipMpvCheck) {
        $hasMpv = (Get-Command "mpv.exe" -ErrorAction SilentlyContinue) -or (Test-Path "C:\Program Files\mpv\mpv.exe")
        $hasVlc = (Get-Command "vlc.exe" -ErrorAction SilentlyContinue) -or (Test-Path "C:\Program Files\VideoLAN\VLC\vlc.exe")
        if (-not $hasMpv -and -not $hasVlc) {
            Write-Host ""
            Write-Host "No video player (mpv or VLC) detected yet." -ForegroundColor Yellow
            $winget = Get-Command "winget.exe" -ErrorAction SilentlyContinue
            if ($winget) {
                Write-Host "Install mpv (recommended) with:" -ForegroundColor Cyan
                Write-Host "  winget install --id shinchiro.mpv -e" -ForegroundColor White
            } else {
                Write-Host "Install mpv from https://mpv.io/installation/ or VLC from https://www.videolan.org/" -ForegroundColor Cyan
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
