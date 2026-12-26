<#
.SYNOPSIS
    Build native moviebox-desktop.exe for Windows 10/11 (x86_64-pc-windows-msvc).
#>
$ErrorActionPreference = "Stop"

$Root = Split-Path -Parent $MyInvocation.MyCommand.Path
$Target = "x86_64-pc-windows-msvc"

Write-Host "Building native moviebox-desktop.exe for $Target..." -ForegroundColor Cyan
Push-Location (Join-Path $Root "desktop")
try {
    cargo build --release --target $Target
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
} finally {
    Pop-Location
}

$BinDir = Join-Path $Root "windows-desktop\bin"
New-Item -ItemType Directory -Path $BinDir -Force | Out-Null

$BuiltExe = Join-Path $Root "desktop\target\$Target\release\moviebox-desktop.exe"
$OutExe   = Join-Path $BinDir "moviebox-desktop.exe"
Copy-Item -LiteralPath $BuiltExe -Destination $OutExe -Force

$Item = Get-Item -LiteralPath $OutExe
Write-Host ("Built {0} ({1:N2} MB)" -f $Item.FullName, ($Item.Length / 1MB)) -ForegroundColor Green
