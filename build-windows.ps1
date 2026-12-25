<#
.SYNOPSIS
    Build moviebox-tui.exe for Windows 11 (x86_64-pc-windows-msvc, statically linked CRT).
#>
$ErrorActionPreference = "Stop"

$Root = Split-Path -Parent $MyInvocation.MyCommand.Path
$Target = "x86_64-pc-windows-msvc"

Write-Host "Building moviebox-tui.exe for $Target (statically linked CRT)..." -ForegroundColor Cyan
Push-Location (Join-Path $Root "moviebox")
try {
    cargo build --release --locked --target $Target
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
} finally {
    Pop-Location
}

$BinDir = Join-Path $Root "windows-desktop\bin"
New-Item -ItemType Directory -Path $BinDir -Force | Out-Null

$BuiltExe = Join-Path $Root "moviebox\target\$Target\release\moviebox-tui.exe"
$OutExe   = Join-Path $BinDir "moviebox-tui.exe"
Copy-Item -LiteralPath $BuiltExe -Destination $OutExe -Force

$Item = Get-Item -LiteralPath $OutExe
Write-Host ("Built {0} ({1:N2} MB)" -f $Item.FullName, ($Item.Length / 1MB)) -ForegroundColor Green
