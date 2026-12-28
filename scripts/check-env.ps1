<#
.SYNOPSIS
    Read-only Windows toolchain verifier for Multi-Audio.
.DESCRIPTION
    Checks installed versions/locations for Git, gh CLI, Rust/Cargo, Visual Studio / MSVC,
    Windows SDK, CMake, .NET SDK, Node.js / Tauri, and WiX / Inno Setup.
    Never installs, modifies, or downloads anything.
#>
[CmdletBinding()]
param()

$ErrorActionPreference = "Stop"

$repoRoot = (Resolve-Path -LiteralPath (Join-Path -Path "$PSScriptRoot" -ChildPath "..")).Path
Write-Host "Multi-Audio Environment Audit (Read-Only)" -ForegroundColor Cyan
Write-Host "Workspace: `"$repoRoot`""
Write-Host ("-" * 72)

function Report-Tool {
    param(
        [string]$Name,
        [bool]$Found,
        [string]$Detail
    )
    $status = if ($Found) { "[OK]     " } else { "[MISSING]" }
    $color  = if ($Found) { "Green" } else { "Yellow" }
    Write-Host ("{0} {1,-26} {2}" -f $status, $Name, $Detail) -ForegroundColor $color
}

function Try-CommandVersion {
    param(
        [string]$Cmd,
        [string[]]$CmdArgs
    )
    $cmdInfo = Get-Command -Name $Cmd -ErrorAction SilentlyContinue | Select-Object -First 1
    if (-not $cmdInfo) {
        return @{ Found = $false; Detail = "Not found on PATH" }
    }
    try {
        $output = & $cmdInfo.Source @CmdArgs 2>&1 | Select-Object -First 1
        return @{ Found = $true; Detail = "$output ($($cmdInfo.Source))" }
    } catch {
        return @{ Found = $true; Detail = "Found at $($cmdInfo.Source) (version probe failed)" }
    }
}

# 1. Git
$gitRes = Try-CommandVersion -Cmd "git" -CmdArgs @("--version")
Report-Tool -Name "Git" -Found $gitRes.Found -Detail $gitRes.Detail

# 2. GitHub CLI
$ghRes = Try-CommandVersion -Cmd "gh" -CmdArgs @("--version")
if (-not $ghRes.Found) {
    $shimMatches = Get-ChildItem -Path "$env:USERPROFILE\.gemini\antigravity" -Filter "gh.cmd" -Recurse -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($shimMatches) {
        $ghOut = & "$($shimMatches.FullName)" --version 2>&1 | Select-Object -First 1
        $ghRes = @{ Found = $true; Detail = "$ghOut (shim: $($shimMatches.FullName))" }
    }
}
Report-Tool -Name "GitHub CLI (gh)" -Found $ghRes.Found -Detail $ghRes.Detail

# 3. Rust / Cargo / Clippy / Rustfmt
$rustcRes = Try-CommandVersion -Cmd "rustc" -CmdArgs @("--version")
Report-Tool -Name "Rust (rustc)" -Found $rustcRes.Found -Detail $rustcRes.Detail

$cargoRes = Try-CommandVersion -Cmd "cargo" -CmdArgs @("--version")
Report-Tool -Name "Cargo" -Found $cargoRes.Found -Detail $cargoRes.Detail

$clippyRes = Try-CommandVersion -Cmd "cargo" -CmdArgs @("clippy", "--version")
Report-Tool -Name "Clippy" -Found $clippyRes.Found -Detail $clippyRes.Detail

$rustfmtRes = Try-CommandVersion -Cmd "rustfmt" -CmdArgs @("--version")
Report-Tool -Name "Rustfmt" -Found $rustfmtRes.Found -Detail $rustfmtRes.Detail

# 4. Visual Studio / MSVC
$vswhere = Join-Path -Path "${env:ProgramFiles(x86)}" -ChildPath "Microsoft Visual Studio\Installer\vswhere.exe"
if (Test-Path -LiteralPath "$vswhere") {
    $vsJsonRaw = & "$vswhere" -latest -products * -format json 2>$null
    $vsData = $null
    if ($vsJsonRaw) {
        $vsData = $vsJsonRaw | ConvertFrom-Json | Select-Object -First 1
    }
    if ($vsData) {
        $vsPath = $vsData.installationPath
        $vsVer  = $vsData.installationVersion
        $vsComplete = $vsData.isComplete
        Report-Tool -Name "Visual Studio" -Found $true -Detail "$($vsData.displayName) ($vsVer, isComplete=$vsComplete) at `"$vsPath`""
        $clMatches = Get-ChildItem -Path (Join-Path -Path "$vsPath" -ChildPath "VC\Tools\MSVC") -Filter "cl.exe" -Recurse -ErrorAction SilentlyContinue |
            Where-Object { $_.FullName -like "*\Hostx64\x64\cl.exe" } | Select-Object -First 1
        if ($clMatches) {
            Report-Tool -Name "MSVC Toolset (x64)" -Found $true -Detail "$($clMatches.FullName)"
        } else {
            Report-Tool -Name "MSVC Toolset (x64)" -Found $false -Detail "cl.exe (Hostx64\x64) not found under `"$vsPath`""
        }
    } else {
        Report-Tool -Name "Visual Studio" -Found $false -Detail "vswhere returned no installations"
    }
} else {
    $clRes = Try-CommandVersion -Cmd "cl" -CmdArgs @()
    Report-Tool -Name "MSVC (cl.exe)" -Found $clRes.Found -Detail $clRes.Detail
}

# 5. Windows SDK
$kitsRoot = Join-Path -Path "${env:ProgramFiles(x86)}" -ChildPath "Windows Kits\10\bin"
if (Test-Path -LiteralPath "$kitsRoot") {
    $sdkDirs = Get-ChildItem -LiteralPath "$kitsRoot" -Directory -ErrorAction SilentlyContinue |
        Where-Object { $_.Name -match '^\d+\.\d+\.\d+\.\d+$' } |
        Sort-Object Name -Descending
    $latestSdk = $sdkDirs | Select-Object -First 1
    if ($latestSdk) {
        $signtool = Join-Path -Path "$($latestSdk.FullName)" -ChildPath "x64\signtool.exe"
        $rcExe    = Join-Path -Path "$($latestSdk.FullName)" -ChildPath "x64\rc.exe"
        $extras = @()
        if (Test-Path -LiteralPath "$rcExe") { $extras += "rc.exe" }
        if (Test-Path -LiteralPath "$signtool") { $extras += "signtool.exe" }
        Report-Tool -Name "Windows SDK" -Found $true -Detail "$($latestSdk.Name) ($($extras -join ', '))"
    } else {
        Report-Tool -Name "Windows SDK" -Found $false -Detail "No versioned SDK folder under `"$kitsRoot`""
    }
} else {
    Report-Tool -Name "Windows SDK" -Found $false -Detail "`"$kitsRoot`" not found"
}

# 6. CMake
$cmakeRes = Try-CommandVersion -Cmd "cmake" -CmdArgs @("--version")
if (-not $cmakeRes.Found) {
    $vsCmake = "${env:ProgramFiles}\Microsoft Visual Studio\2022\Community\Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin\cmake.exe"
    if (Test-Path -LiteralPath "$vsCmake") {
        $verLine = & "$vsCmake" --version 2>&1 | Select-Object -First 1
        $cmakeRes = @{ Found = $true; Detail = "$verLine (VS bundled, not on PATH: `"$vsCmake`")" }
    }
}
Report-Tool -Name "CMake" -Found $cmakeRes.Found -Detail $cmakeRes.Detail

# 7. .NET SDK
$dotnetRes = Try-CommandVersion -Cmd "dotnet" -CmdArgs @("--version")
Report-Tool -Name ".NET SDK" -Found $dotnetRes.Found -Detail $dotnetRes.Detail

# 8. Node.js / Tauri
$nodeRes = Try-CommandVersion -Cmd "node" -CmdArgs @("--version")
Report-Tool -Name "Node.js" -Found $nodeRes.Found -Detail $nodeRes.Detail

$tauriFound = $false
$tauriDetail = "cargo-tauri not installed (not required for Win32/Direct2D stack)"
$cargoCmd = Get-Command -Name "cargo" -ErrorAction SilentlyContinue | Select-Object -First 1
if ($cargoCmd) {
    $listOut = & "$($cargoCmd.Source)" --list 2>&1
    if ($listOut -match '\btauri\b') {
        $tauriFound = $true
        $tauriDetail = "cargo-tauri subcommand detected"
    }
}
Report-Tool -Name "Tauri CLI" -Found $tauriFound -Detail $tauriDetail

# 9. WiX / Inno Setup
$innoCandidates = @(
    (Join-Path -Path "${env:ProgramFiles(x86)}" -ChildPath "Inno Setup 6\ISCC.exe"),
    (Join-Path -Path "${env:ProgramFiles}" -ChildPath "Inno Setup 6\ISCC.exe"),
    (Join-Path -Path "$env:LOCALAPPDATA" -ChildPath "Programs\Inno Setup 6\ISCC.exe")
)
$innoPath = $innoCandidates | Where-Object { Test-Path -LiteralPath "$_" } | Select-Object -First 1
$innoCmd = Get-Command -Name "ISCC.exe" -ErrorAction SilentlyContinue | Select-Object -First 1
if ($innoCmd) { $innoPath = $innoCmd.Source }
Report-Tool -Name "Inno Setup (ISCC)" -Found ([bool]$innoPath) -Detail $(if ($innoPath) { "$innoPath" } else { "Not installed (optional for Phase 2+ installer)" })

$wixCmd = Get-Command -Name "wix.exe", "candle.exe" -ErrorAction SilentlyContinue | Select-Object -First 1
Report-Tool -Name "WiX Toolset" -Found ([bool]$wixCmd) -Detail $(if ($wixCmd) { "$($wixCmd.Source)" } else { "Not installed (optional for Phase 2+ MSI)" })

Write-Host ("-" * 72)
Write-Host "Environment check complete (read-only)." -ForegroundColor Cyan
exit 0
