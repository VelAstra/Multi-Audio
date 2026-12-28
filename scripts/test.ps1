<#
.SYNOPSIS
    Runs formatting, lint, and test gates for Multi-Audio.
.DESCRIPTION
    Executes cargo fmt --check, cargo clippy --all-targets -- -D warnings, and cargo test.
    Phase-0 Guard: If Cargo.toml does not exist yet, prints an informative Phase-0
    notice and exits 0 cleanly.
#>
[CmdletBinding()]
param()

$ErrorActionPreference = "Stop"

$repoRoot = (Resolve-Path -LiteralPath (Join-Path -Path "$PSScriptRoot" -ChildPath "..")).Path
$cargoToml = Join-Path -Path "$repoRoot" -ChildPath "Cargo.toml"

if (-not (Test-Path -LiteralPath "$cargoToml")) {
    Write-Host "[Phase 0] Cargo.toml not found at `"$cargoToml`". Skipping fmt/clippy/test cleanly (application code starts in Phase 1)." -ForegroundColor Yellow
    exit 0
}

Push-Location -LiteralPath "$repoRoot"
try {
    Write-Host "1/3 Running cargo fmt --check..." -ForegroundColor Cyan
    & cargo fmt --check
    if ($LASTEXITCODE -ne 0) { throw "cargo fmt --check failed (exit $LASTEXITCODE)" }

    Write-Host "2/3 Running cargo clippy --all-targets -- -D warnings..." -ForegroundColor Cyan
    & cargo clippy --all-targets -- -D warnings
    if ($LASTEXITCODE -ne 0) { throw "cargo clippy failed (exit $LASTEXITCODE)" }

    Write-Host "3/3 Running cargo test..." -ForegroundColor Cyan
    & cargo test
    if ($LASTEXITCODE -ne 0) { throw "cargo test failed (exit $LASTEXITCODE)" }

    Write-Host "All test and lint gates passed." -ForegroundColor Green
} finally {
    Pop-Location
}
exit 0
