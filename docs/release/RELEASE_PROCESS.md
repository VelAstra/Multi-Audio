# Windows Release & Packaging Process — Multi-Audio

## 1. Versioning Policy

Multi-Audio follows **Semantic Versioning 2.0.0** (`vMAJOR.MINOR.PATCH`, e.g., `v0.1.0`):
- `0.x.y`: Initial implementation milestones prior to v1.0 stability.
- `1.0.0+`: Stable public API/config format and multi-Bluetooth routing support.
- Every release requires an updated `CHANGELOG.md` entry before tagging.

---

## 2. Release Binary Engineering (`x86_64-pc-windows-msvc`)

Target profile requirements for Phase 1+ `Cargo.toml` and `build.rs`:
- **Profile**:
  - `lto = "fat"` (or `"thin"`), `codegen-units = 1`, `panic = "abort"`, `strip = "symbols"`.
  - Target `.exe` size: **< 5 MB** (expected ~1.5 – 3.5 MB).
- **Subsystem**: `#![windows_subsystem = "windows"]` in release builds so launching `multi-audio.exe` from Explorer or Startup never flashes a console window.
- **Win32 Resource Embedding (`rc.exe` via Windows SDK `10.0.26100.0`)**:
  - Multi-resolution application icon (`.ico`: 16, 24, 32, 48, 256 px).
  - Version resource (`VERSIONINFO`) synchronized with `Cargo.toml` version and `GPL-3.0` metadata.
  - Application manifest declaring **Per-Monitor V2 DPI Awareness** (`dpiAwareness: PerMonitorV2`), **Common Controls v6**, and **`asInvoker`** execution level (no UAC elevation required).

---

## 3. Distribution Artifacts

1. **Portable Binary (`multi-audio-vX.Y.Z-win64-portable.exe` / `.zip`)**:
   - Single zero-dependency executable + `LICENSE` (GPL-3.0) + `README.md`.
   - Stores user settings in `%APPDATA%\Multi-Audio\` (or adjacent config if portable flag is enabled).
2. **Windows Installer (Phase 2+)**:
   - **Recommended**: **Inno Setup 6** (`ISCC.exe`) for lightweight `.exe` setup with optional Start Menu shortcut and "Launch at Windows startup" toggle; *or* **WiX Toolset v4/v5** for enterprise `.msi`.
   - Note: Neither Inno Setup nor WiX is installed locally in Phase 0; CI (`windows-latest`) or user-approved installation will provide them in Phase 2.
3. **Integrity Checksums (`SHA256SUMS.txt`)**:
   - Generated automatically for all release artifacts via PowerShell `Get-FileHash -Algorithm SHA256`.

---

## 4. Authenticode Code Signing Readiness

- Windows SDK `signtool.exe` (`10.0.26100.0`) is available locally.
- Release scripts and `.github/workflows/release.yml` support optional Authenticode signing when certificate secrets (`CODESIGN_PFX_BASE64` + `CODESIGN_PASSWORD` or cloud HSM/Trusted Signing) are configured, always using RFC 3161 timestamping (`http://timestamp.digicert.com`).
- Unsigned builds must still clearly document SmartScreen behavior and ship `SHA256SUMS.txt`.

---

## 5. GitHub Release Execution Policy

- **Never push commits, tags, or publish GitHub Releases without explicit user approval.**
- Standard release flow (`.agents/skills/github-release-flow/SKILL.md`):
  1. Ensure `scripts/test.ps1`, `scripts/build.ps1`, and `scripts/package.ps1` pass cleanly.
  2. Update `CHANGELOG.md` and commit with `chore(release): prepare vX.Y.Z`.
  3. After explicit user approval, push `main` and annotated tag `vX.Y.Z` to `origin` (`VelAstra/Multi-Audio`).
  4. Verify `.github/workflows/release.yml` builds and attaches `.exe`, `SHA256SUMS.txt`, and GPL-3.0 source/license compliance notices.
