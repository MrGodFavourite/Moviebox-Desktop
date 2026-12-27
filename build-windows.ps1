<#
.SYNOPSIS
    Build native moviebox-desktop.exe for Windows 10/11 (x86_64-pc-windows-msvc).
#>
param(
    # Set to "" to build without the embedded libmpv Live TV player.
    [string]$Features = "embedded-player"
)
$ErrorActionPreference = "Stop"

$Root = Split-Path -Parent $MyInvocation.MyCommand.Path
$Target = "x86_64-pc-windows-msvc"

Write-Host "Building native moviebox-desktop.exe for $Target..." -ForegroundColor Cyan
Push-Location (Join-Path $Root "desktop")
try {
    $featureArgs = @()
    if ($Features) { $featureArgs = @("--features", $Features) }
    cargo build --release --target $Target @featureArgs
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
} finally {
    Pop-Location
}

$BinDir = Join-Path $Root "windows-desktop\bin"
New-Item -ItemType Directory -Path $BinDir -Force | Out-Null

$BuiltExe = Join-Path $Root "desktop\target\$Target\release\moviebox-desktop.exe"
$OutExe   = Join-Path $BinDir "moviebox-desktop.exe"
Copy-Item -LiteralPath $BuiltExe -Destination $OutExe -Force

# The embedded player links libmpv dynamically, so its DLL must sit next to the exe.
if ($Features -match "embedded-player") {
    $MpvDll = Join-Path $Root "windows-desktop\libmpv\libmpv-2.dll"
    if (-not (Test-Path $MpvDll)) {
        Write-Error "libmpv-2.dll not found. Run windows-desktop\fetch-libmpv.ps1 first."
    }
    Copy-Item -LiteralPath $MpvDll -Destination (Join-Path $BinDir "libmpv-2.dll") -Force
}

$Item = Get-Item -LiteralPath $OutExe
Write-Host ("Built {0} ({1:N2} MB)" -f $Item.FullName, ($Item.Length / 1MB)) -ForegroundColor Green
