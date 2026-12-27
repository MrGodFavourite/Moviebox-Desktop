<#
.SYNOPSIS
    Downloads the libmpv dev package (libmpv-2.dll + headers) and builds the MSVC import
    library (mpv.lib) so `cargo build --features embedded-player` can link on Windows.

    Output: windows-desktop\libmpv\{libmpv-2.dll, mpv.lib}. Also exports LIB for the current
    process and, on GitHub Actions, for later steps.
.NOTES
    Needs 7-Zip (`7z`, preinstalled on GitHub's windows runners) and the MSVC tools (`lib.exe`,
    available in a "Developer PowerShell"). Source: github.com/shinchiro/mpv-winbuild-cmake
#>
$ErrorActionPreference = "Stop"

$Here = Split-Path -Parent $MyInvocation.MyCommand.Path
$Out  = Join-Path $Here "libmpv"
New-Item -ItemType Directory -Path $Out -Force | Out-Null

if (-not (Test-Path (Join-Path $Out "mpv.lib"))) {
    $headers = @{ "User-Agent" = "moviebox-desktop-build" }
    if ($env:GITHUB_TOKEN) { $headers["Authorization"] = "Bearer $env:GITHUB_TOKEN" }
    $rel = Invoke-RestMethod -Headers $headers "https://api.github.com/repos/shinchiro/mpv-winbuild-cmake/releases/latest"
    # Plain x86_64 build (not the -v3 AVX2 one) so it runs on any x64 CPU.
    $asset = $rel.assets | Where-Object { $_.name -match '^mpv-dev-x86_64-\d' } | Select-Object -First 1
    if (-not $asset) { throw "No mpv-dev-x86_64 asset found in the latest shinchiro release." }

    $tmp = Join-Path ([System.IO.Path]::GetTempPath()) "mpvdev-$([guid]::NewGuid())"
    New-Item -ItemType Directory -Path $tmp | Out-Null
    $archive = Join-Path $tmp $asset.name
    Write-Host "Downloading $($asset.name)..."
    Invoke-WebRequest -Uri $asset.browser_download_url -OutFile $archive
    & 7z x -y "-o$tmp" $archive | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "7z extraction failed" }

    $dll = Get-ChildItem -Path $tmp -Recurse -Filter "libmpv-2.dll" | Select-Object -First 1
    $def = Get-ChildItem -Path $tmp -Recurse -Filter "mpv.def" | Select-Object -First 1
    if (-not $dll -or -not $def) { throw "libmpv-2.dll / mpv.def missing from $($asset.name)" }
    Copy-Item $dll.FullName (Join-Path $Out "libmpv-2.dll") -Force

    # MinGW packages ship a .def, not an MSVC import library: generate it.
    & lib.exe "/def:$($def.FullName)" "/name:libmpv-2.dll" "/out:$(Join-Path $Out 'mpv.lib')" /MACHINE:X64
    if ($LASTEXITCODE -ne 0) { throw "lib.exe failed (run from a Developer PowerShell / after ilammy/msvc-dev-cmd)" }
    Remove-Item -Recurse -Force $tmp
}

$env:LIB = "$Out;$env:LIB"
if ($env:GITHUB_ENV) { "LIB=$env:LIB" | Out-File -FilePath $env:GITHUB_ENV -Append -Encoding utf8 }
Write-Host "libmpv ready in $Out" -ForegroundColor Green
