<#
.SYNOPSIS
    Builds the Multi-Audio native Windows release binary (x86_64-pc-windows-msvc).
.DESCRIPTION
    Phase-0 Guard: If Cargo.toml does not exist yet, prints an informative Phase-0
    notice and exits 0 without modifying anything.
#>
[CmdletBinding()]
param(
    [ValidateSet("release", "debug")]
    [string]$Profile = "release",
    [string]$Target = "x86_64-pc-windows-msvc"
)

$ErrorActionPreference = "Stop"

$repoRoot = (Resolve-Path -LiteralPath (Join-Path -Path "$PSScriptRoot" -ChildPath "..")).Path
$cargoToml = Join-Path -Path "$repoRoot" -ChildPath "Cargo.toml"

if (-not (Test-Path -LiteralPath "$cargoToml")) {
    Write-Host "[Phase 0] Cargo.toml not found at `"$cargoToml`". Skipping Cargo build cleanly (application code starts in Phase 1)." -ForegroundColor Yellow
    exit 0
}

Push-Location -LiteralPath "$repoRoot"
try {
    $buildArgs = @("build", "--target", "$Target")
    if ($Profile -eq "release") {
        $buildArgs += "--release"
    }
    Write-Host "Running: cargo $($buildArgs -join ' ') in `"$repoRoot`"" -ForegroundColor Cyan
    & cargo @buildArgs
    if ($LASTEXITCODE -ne 0) {
        throw "cargo build failed with exit code $LASTEXITCODE"
    }
    Write-Host "Build succeeded ($Profile / $Target)." -ForegroundColor Green
} finally {
    Pop-Location
}
exit 0
