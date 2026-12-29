# Windows Release & Packaging Process — Multi-Audio

## 1. Versioning Policy

Multi-Audio follows **Semantic Versioning 2.0.0** (`vMAJOR.MINOR.PATCH`, e.g., `v0.1.0`):
- `0.x.y`: Initial implementation milestones prior to v1.0 stability.
- `1.0.0+`: Stable public API/config format and multi-Bluetooth routing support.
- Every release requires an updated `CHANGELOG.md` entry before tagging.

---

## 2. Release Binary Engineering (`x86_64-pc-windows-msvc`)

Target profile requirements in `Cargo.toml` and `build.rs`:
- **Profile**:
  - `opt-level = "s"`, `lto = "fat"`, `codegen-units = 1`, `panic = "abort"`, `strip = "symbols"`, plus `+crt-static` in `.cargo/config.toml`.
  - Target `.exe` size: **< 5 MB** (`~0.61 MB` measured for `v0.1.0`).
- **Subsystem**: `#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]` in release builds so launching `Multi-Audio.exe` from Explorer or Startup never flashes a console window.
- **Win32 Resource Embedding (`rc.exe` via `winresource` + Windows SDK `10.0.26100.0`)**:
  - Multi-resolution application icon (`assets/multi-audio.ico`: 16, 24, 32, 48, 256 px).
  - Version resource (`VERSIONINFO`) synchronized with `Cargo.toml` version and `GPL-3.0` metadata (`OriginalFilename = "Multi-Audio.exe"`).
  - Application manifest declaring **Per-Monitor V2 DPI Awareness** (`dpiAwareness: PerMonitorV2`), **Common Controls v6**, and **`asInvoker`** execution level (no UAC elevation required).

---

## 3. Distribution Artifacts

`scripts/package.ps1` reads the version from `Cargo.toml` and stages all release deliverables into `dist/`:

1. **Portable Binary (`Multi-Audio.exe` + `Multi-Audio-vX.Y.Z-win64-portable.exe`)**:
   - Single zero-dependency executable + `LICENSE` (GPL-3.0) + `README.md`.
   - Stores user settings in `%APPDATA%\Multi-Audio\config.json` (or adjacent `config.json` when `portable.flag` is present next to the executable).
2. **Windows Installer (`Multi-Audio-vX.Y.Z-win64-setup.exe`)**:
   - Built via **Inno Setup 6** (`ISCC.exe /DAppVersion=X.Y.Z installer\multi-audio.iss`).
   - Defaults to per-user `%LOCALAPPDATA%\Programs\Multi-Audio` (`PrivilegesRequired=lowest`, with `PrivilegesRequiredOverridesAllowed=dialog` for optional system-wide installation), creates Start Menu shortcuts, an optional Desktop shortcut, and an optional "Start Multi-Audio when Windows signs in" `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` entry (cleanly removed on uninstall).
   - `scripts/package.ps1` compiles the installer automatically whenever `ISCC.exe` is installed (both locally and on `windows-latest` CI runners) and logs a clear skip notice (exit `0`) when `ISCC.exe` is absent.
3. **Integrity Checksums (`SHA256SUMS.txt`)**:
   - Generated automatically for all staged `.exe` artifacts (`Multi-Audio.exe`, `Multi-Audio-vX.Y.Z-win64-portable.exe`, and `Multi-Audio-vX.Y.Z-win64-setup.exe` when built) via PowerShell `Get-FileHash -Algorithm SHA256`.

---

## 4. Authenticode Code Signing Readiness

- Windows SDK `signtool.exe` (`10.0.26100.0`) is available locally.
- `scripts/package.ps1` (via `-CertThumbprint` or `-CertPfxPath` / `-CertPassword`) and `.github/workflows/release.yml` (via `CODESIGN_PFX_BASE64` + `CODESIGN_PASSWORD`) support optional Authenticode signing across both the portable `.exe` and setup installer `.exe`, always using SHA-256 + RFC 3161 timestamping (`http://timestamp.digicert.com`).
- Unsigned builds must still clearly document SmartScreen behavior and ship `SHA256SUMS.txt`.

---

## 5. GitHub Release Execution Policy

- **Never push commits, tags, or publish GitHub Releases without explicit user approval.**
- Standard release flow (`.agents/skills/github-release-flow/SKILL.md`):
  1. Ensure `scripts/test.ps1`, `scripts/build.ps1`, and `scripts/package.ps1` pass cleanly.
  2. Update `CHANGELOG.md` and commit with `chore(release): prepare vX.Y.Z`.
  3. After explicit user approval, push `main` and annotated tag `vX.Y.Z` to `origin` (`VelAstra/Multi-Audio`).
  4. Verify `.github/workflows/release.yml` builds and attaches `Multi-Audio.exe`, `Multi-Audio-vX.Y.Z-win64-portable.exe`, `Multi-Audio-vX.Y.Z-win64-setup.exe`, `SHA256SUMS.txt`, `LICENSE`, and `README.md`.
