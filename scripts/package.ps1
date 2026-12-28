<#
.SYNOPSIS
    Stages portable Windows .exe artifacts, optional Authenticode signature, SHA-256 checksums, and optional installer.
.DESCRIPTION
    Phase-0 Guard: If Cargo.toml or the compiled release .exe does not exist yet,
    prints an informative Phase-0 notice and exits 0 cleanly.
#>
[CmdletBinding()]
param(
    [string]$Target = "x86_64-pc-windows-msvc",
    [string]$BinaryName = "multi-audio.exe",
    [string]$CertThumbprint = "",
    [string]$TimestampUrl = "http://timestamp.digicert.com"
)

$ErrorActionPreference = "Stop"

$repoRoot = (Resolve-Path -LiteralPath (Join-Path -Path "$PSScriptRoot" -ChildPath "..")).Path
$cargoToml = Join-Path -Path "$repoRoot" -ChildPath "Cargo.toml"

if (-not (Test-Path -LiteralPath "$cargoToml")) {
    Write-Host "[Phase 0] Cargo.toml not found at `"$cargoToml`". Skipping packaging cleanly (application code starts in Phase 1)." -ForegroundColor Yellow
    exit 0
}

$releaseExe = Join-Path -Path "$repoRoot" -ChildPath "target\$Target\release\$BinaryName"
if (-not (Test-Path -LiteralPath "$releaseExe")) {
    Write-Host "[Phase 0 / Pre-Build] Release binary not found at `"$releaseExe`". Run `"$PSScriptRoot\build.ps1`" first; skipping packaging cleanly." -ForegroundColor Yellow
    exit 0
}

$distDir = Join-Path -Path "$repoRoot" -ChildPath "dist"
New-Item -ItemType Directory -Path "$distDir" -Force | Out-Null

$stagedExe = Join-Path -Path "$distDir" -ChildPath "$BinaryName"
Copy-Item -LiteralPath "$releaseExe" -Destination "$stagedExe" -Force
Copy-Item -LiteralPath (Join-Path -Path "$repoRoot" -ChildPath "LICENSE") -Destination (Join-Path -Path "$distDir" -ChildPath "LICENSE") -Force
Copy-Item -LiteralPath (Join-Path -Path "$repoRoot" -ChildPath "README.md") -Destination (Join-Path -Path "$distDir" -ChildPath "README.md") -Force

if ($CertThumbprint) {
    $kitsRoot = Join-Path -Path "${env:ProgramFiles(x86)}" -ChildPath "Windows Kits\10\bin"
    $signtool = Get-ChildItem -Path "$kitsRoot" -Filter "signtool.exe" -Recurse -ErrorAction SilentlyContinue |
        Where-Object { $_.FullName -like "*\x64\signtool.exe" } |
        Sort-Object FullName -Descending |
        Select-Object -First 1
    if (-not $signtool) {
        throw "signtool.exe not found under `"$kitsRoot`""
    }
    & "$($signtool.FullName)" sign /sha1 "$CertThumbprint" /fd SHA256 /tr "$TimestampUrl" /td SHA256 "$stagedExe"
    if ($LASTEXITCODE -ne 0) {
        throw "signtool.exe failed with exit code $LASTEXITCODE"
    }
}

$hash = Get-FileHash -LiteralPath "$stagedExe" -Algorithm SHA256
$checksumFile = Join-Path -Path "$distDir" -ChildPath "SHA256SUMS.txt"
"$($hash.Hash.ToLowerInvariant()) *$BinaryName" | Set-Content -LiteralPath "$checksumFile" -Encoding UTF8

Write-Host "Packaged portable artifacts into `"$distDir`"" -ForegroundColor Green
exit 0
