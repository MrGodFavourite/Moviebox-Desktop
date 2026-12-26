<#
.SYNOPSIS
    Downloads and runs the latest MovieBox Desktop installer (no Admin required).
#>
$ErrorActionPreference = "Stop"
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$Base = "https://github.com/MrGodFavourite/Moviebox-Desktop/releases/latest/download"
$Name = "moviebox-desktop-windows-x64-setup.exe"
$Temp = Join-Path $env:TEMP ("moviebox-" + [Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $Temp -Force | Out-Null

try {
    $Setup = Join-Path $Temp $Name
    $Sums = Join-Path $Temp "SHA256SUMS.txt"
    Invoke-WebRequest -Uri "$Base/$Name" -OutFile $Setup -UseBasicParsing
    Invoke-WebRequest -Uri "$Base/SHA256SUMS.txt" -OutFile $Sums -UseBasicParsing

    $Line = Get-Content $Sums | Where-Object { $_ -match [Regex]::Escape($Name) } | Select-Object -First 1
    if (-not $Line) { throw "No checksum listed for $Name." }
    $Expected = ($Line -split '\s+')[0]
    if ((Get-FileHash -LiteralPath $Setup -Algorithm SHA256).Hash -ine $Expected) {
        throw "Checksum mismatch. Installer was not run."
    }
    Start-Process -FilePath $Setup -Wait
} finally {
    Remove-Item -LiteralPath $Temp -Recurse -Force -ErrorAction SilentlyContinue
}
