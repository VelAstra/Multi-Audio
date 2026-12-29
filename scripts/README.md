# `scripts/` — Local Development, Build, Test & Packaging Helpers

All PowerShell scripts in this folder are path-safe for workspace directories containing spaces (such as `"c:\Users\Rayhan\Documents\AI\Multi Audio"`).

## Available Scripts

| Script | Purpose | Fallback Guard |
|---|---|---|
| [`check-env.ps1`](check-env.ps1) | Read-only audit of Git, `gh`, Rust/Cargo, MSVC/VS, Windows SDK, CMake, .NET, Node/Tauri, and WiX/Inno Setup | Always runs read-only checks (never installs anything) |
| [`test.ps1`](test.ps1) | Runs `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, and `cargo test` across `lib`, `unit`, `integration`, and `audio_sim` | Exits `0` with a skip notice if `Cargo.toml` is absent |
| [`build.ps1`](build.ps1) | Builds `x86_64-pc-windows-msvc` binary (`-Profile release` or `debug`) | Exits `0` with a skip notice if `Cargo.toml` is absent |
| [`package.ps1`](package.ps1) | Stages `dist\Multi-Audio.exe`, `dist\Multi-Audio-vX.Y.Z-win64-portable.exe`, optional `signtool.exe` signing, optional Inno Setup `Multi-Audio-vX.Y.Z-win64-setup.exe`, and BOM-free `SHA256SUMS.txt` | Exits `0` with a notice if `Cargo.toml` or release `.exe` is missing; skips installer cleanly if `ISCC.exe` is absent |

## Usage

From the repository root (if your interactive PowerShell execution policy permits local scripts):

```powershell
.\scripts\check-env.ps1
.\scripts\test.ps1
.\scripts\build.ps1 -Profile release -Target x86_64-pc-windows-msvc
.\scripts\package.ps1 -Target x86_64-pc-windows-msvc
```

Under default Windows PowerShell 5.1 (`ExecutionPolicy` = `Undefined` / `Restricted`), invoke scripts with `-ExecutionPolicy Bypass`:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\check-env.ps1
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\test.ps1
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\build.ps1 -Profile release -Target x86_64-pc-windows-msvc
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\package.ps1 -Target x86_64-pc-windows-msvc
```
