<#
.SYNOPSIS
    Stages portable Windows .exe artifacts, optional Authenticode signature, optional Inno Setup installer, and SHA-256 checksums.
.DESCRIPTION
    Phase-0 Guard: If Cargo.toml or the compiled release .exe does not exist yet,
    prints an informative Phase-0 notice and exits 0 cleanly.
#>
[CmdletBinding()]
param(
    [string]$Target = "x86_64-pc-windows-msvc",
    [string]$BinaryName = "Multi-Audio.exe",
    [string]$CertThumbprint = "",
    [string]$CertPfxPath = "",
    [string]$CertPassword = "",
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

# Read package version from Cargo.toml
$cargoContent = Get-Content -LiteralPath "$cargoToml" -Raw
$appVersion = "0.1.0"
if ($cargoContent -match '(?ms)^\[package\].*?^\s*version\s*=\s*"([^"]+)"') {
    $appVersion = $Matches[1]
}

$distDir = Join-Path -Path "$repoRoot" -ChildPath "dist"
New-Item -ItemType Directory -Path "$distDir" -Force | Out-Null

$stagedExe = Join-Path -Path "$distDir" -ChildPath "$BinaryName"
$portableName = "Multi-Audio-v$appVersion-win64-portable.exe"
$portableExe = Join-Path -Path "$distDir" -ChildPath "$portableName"

Copy-Item -LiteralPath "$releaseExe" -Destination "$stagedExe" -Force
Copy-Item -LiteralPath "$releaseExe" -Destination "$portableExe" -Force
Copy-Item -LiteralPath (Join-Path -Path "$repoRoot" -ChildPath "LICENSE") -Destination (Join-Path -Path "$distDir" -ChildPath "LICENSE") -Force
Copy-Item -LiteralPath (Join-Path -Path "$repoRoot" -ChildPath "README.md") -Destination (Join-Path -Path "$distDir" -ChildPath "README.md") -Force

$shouldSign = (-not [string]::IsNullOrWhiteSpace($CertThumbprint)) -or (-not [string]::IsNullOrWhiteSpace($CertPfxPath))
$signtoolPath = $null
if ($shouldSign) {
    $kitsRoot = Join-Path -Path "${env:ProgramFiles(x86)}" -ChildPath "Windows Kits\10\bin"
    $signtool = Get-ChildItem -Path "$kitsRoot" -Filter "signtool.exe" -Recurse -ErrorAction SilentlyContinue |
        Where-Object { $_.FullName -like "*\x64\signtool.exe" } |
        Sort-Object FullName -Descending |
        Select-Object -First 1
    if (-not $signtool) {
        throw "signtool.exe not found under `"$kitsRoot`""
    }
    $signtoolPath = $signtool.FullName
}

function Invoke-AuthenticodeSign {
    param([string]$ArtifactPath)

    if (-not $shouldSign) {
        return
    }
    if (-not [string]::IsNullOrWhiteSpace($CertThumbprint)) {
        & "$signtoolPath" sign /sha1 "$CertThumbprint" /fd SHA256 /tr "$TimestampUrl" /td SHA256 "$ArtifactPath"
    } else {
        if (-not (Test-Path -LiteralPath "$CertPfxPath")) {
            throw "Signing PFX not found at `"$CertPfxPath`""
        }
        & "$signtoolPath" sign /f "$CertPfxPath" /p "$CertPassword" /fd SHA256 /tr "$TimestampUrl" /td SHA256 "$ArtifactPath"
    }
    if ($LASTEXITCODE -ne 0) {
        throw "signtool.exe failed for `"$ArtifactPath`" with exit code $LASTEXITCODE"
    }
}

Invoke-AuthenticodeSign -ArtifactPath "$stagedExe"
Invoke-AuthenticodeSign -ArtifactPath "$portableExe"

$checksumTargets = @($BinaryName, $portableName)

# Optional Inno Setup 6 installer build
$issPath = Join-Path -Path "$repoRoot" -ChildPath "installer\multi-audio.iss"
if (Test-Path -LiteralPath "$issPath") {
    $innoCandidates = @(
        (Join-Path -Path "${env:ProgramFiles(x86)}" -ChildPath "Inno Setup 6\ISCC.exe"),
        (Join-Path -Path "${env:ProgramFiles}" -ChildPath "Inno Setup 6\ISCC.exe"),
        (Join-Path -Path "$env:LOCALAPPDATA" -ChildPath "Programs\Inno Setup 6\ISCC.exe")
    )
    $isccPath = $innoCandidates | Where-Object { Test-Path -LiteralPath "$_" } | Select-Object -First 1
    $isccCmd = Get-Command -Name "ISCC.exe" -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($isccCmd) {
        $isccPath = $isccCmd.Source
    }

    if ($isccPath) {
        Write-Host "Building Inno Setup installer via `"$isccPath`" (/DAppVersion=$appVersion)..." -ForegroundColor Cyan
        & "$isccPath" "/DAppVersion=$appVersion" "$issPath"
        if ($LASTEXITCODE -ne 0) {
            throw "ISCC.exe failed with exit code $LASTEXITCODE"
        }
        $setupName = "Multi-Audio-v$appVersion-win64-setup.exe"
        $setupExe = Join-Path -Path "$distDir" -ChildPath "$setupName"
        if (-not (Test-Path -LiteralPath "$setupExe")) {
            throw "Expected installer output not found at `"$setupExe`""
        }
        Invoke-AuthenticodeSign -ArtifactPath "$setupExe"
        $checksumTargets += $setupName
    } else {
        Write-Host "[Notice] Inno Setup (ISCC.exe) not found; skipping installer build. Portable artifacts are staged in `"$distDir`"." -ForegroundColor Yellow
    }
} else {
    Write-Host "[Notice] Installer script not found at `"$issPath`"; skipping installer build." -ForegroundColor Yellow
}

$checksumLines = foreach ($artifactName in $checksumTargets) {
    $artifactPath = Join-Path -Path "$distDir" -ChildPath "$artifactName"
    $hash = Get-FileHash -LiteralPath "$artifactPath" -Algorithm SHA256
    "$($hash.Hash.ToLowerInvariant()) *$artifactName"
}
$checksumFile = Join-Path -Path "$distDir" -ChildPath "SHA256SUMS.txt"
[System.IO.File]::WriteAllLines($checksumFile, [string[]]$checksumLines, [System.Text.UTF8Encoding]::new($false))

Write-Host "Packaged artifacts into `"$distDir`": $($checksumTargets -join ', ')" -ForegroundColor Green
exit 0
