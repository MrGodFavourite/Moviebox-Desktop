<#
.SYNOPSIS
    Uninstaller for MovieBox Desktop on Windows 11.
.PARAMETER PurgeData
    Also delete preferences, history, favorites and cache (shared with moviebox-tui).
#>
[CmdletBinding()]
param(
    [string]$InstallDir = (Join-Path $env:LOCALAPPDATA "MovieBox-Desktop"),
    [switch]$PurgeData
)

$ErrorActionPreference = "SilentlyContinue"

Write-Host "Removing MovieBox Desktop..." -ForegroundColor Cyan

# Remove shortcuts
$startLnk = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\MovieBox Desktop.lnk"
$deskLnk  = Join-Path ([Environment]::GetFolderPath("Desktop")) "MovieBox Desktop.lnk"
foreach ($lnk in @($startLnk, $deskLnk)) {
    if ($lnk -and (Test-Path -LiteralPath $lnk)) {
        Remove-Item -LiteralPath $lnk -Force
    }
}

# Remove InstallDir from User PATH
$userPath = [Environment]::GetEnvironmentVariable("Path", "User")
if ($userPath) {
    $filtered = $userPath.Split(";") | Where-Object {
        $_ -and ($_.TrimEnd("\") -ine $InstallDir.TrimEnd("\"))
    }
    [Environment]::SetEnvironmentVariable("Path", ($filtered -join ";"), "User")
}

# Remove installed binaries and scripts
if (Test-Path -LiteralPath $InstallDir) {
    Remove-Item -LiteralPath $InstallDir -Recurse -Force
}

if ($PurgeData) {
    foreach ($d in @(
        (Join-Path $env:APPDATA "moviebox-tui"),
        (Join-Path $env:LOCALAPPDATA "moviebox-tui")
    )) {
        if (Test-Path -LiteralPath $d) {
            Remove-Item -LiteralPath $d -Recurse -Force
        }
    }
    Write-Host "Removed MovieBox Desktop and all saved user data." -ForegroundColor Yellow
} else {
    Write-Host "MovieBox Desktop removed. (Your watch history/config in %APPDATA%\moviebox-tui was preserved; pass -PurgeData to delete it.)" -ForegroundColor Green
}
