# `scripts/` — Local Development, Build, Test & Packaging Helpers

All PowerShell scripts in this folder are path-safe for workspace directories containing spaces (such as `"c:\Users\Rayhan\Documents\AI\Multi Audio"`).

## Available Scripts

| Script | Purpose | Phase-0 Behavior |
|---|---|---|
| [`check-env.ps1`](check-env.ps1) | Read-only audit of Git, `gh`, Rust/Cargo, MSVC/VS, Windows SDK, CMake, .NET, Node/Tauri, and WiX/Inno Setup | Always runs read-only checks (never installs anything) |
| [`test.ps1`](test.ps1) | Runs `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, and `cargo test` | Prints informative Phase-0 skip notice and exits `0` until `Cargo.toml` exists |
| [`build.ps1`](build.ps1) | Builds `x86_64-pc-windows-msvc` release binary | Prints informative Phase-0 skip notice and exits `0` until `Cargo.toml` exists |
| [`package.ps1`](package.ps1) | Stages portable `.exe`, optional `signtool.exe` signing, `SHA256SUMS.txt`, and optional installer | Prints informative Phase-0 skip notice and exits `0` until `Cargo.toml` and release `.exe` exist |

## Usage

From the repository root:

```powershell
.\scripts\check-env.ps1
.\scripts\test.ps1
.\scripts\build.ps1
.\scripts\package.ps1
```
