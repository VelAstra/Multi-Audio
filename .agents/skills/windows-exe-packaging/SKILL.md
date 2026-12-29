---
name: windows-exe-packaging
description: >-
  Build, resource-embed, sign, and package Multi-Audio as a lightweight native Windows x64 portable .exe and optional installer. Use when configuring Cargo release profiles (LTO, strip, x86_64-pc-windows-msvc), Windows GUI subsystem (no console flash), rc.exe icon and Per-Monitor V2 DPI / asInvoker UAC manifest embedding, Authenticode signtool.exe workflows, Inno Setup 6 or WiX installer templates, or verifying clean startup and Shell_NotifyIconW system tray recovery on Explorer restart. Do NOT use for WASAPI audio DSP code (use wasapi-audio-engine), audio simulation tests (use audio-qa-harness), or GitHub PR/release tagging workflows (use github-release-flow).
license: GPL-3.0
metadata:
  author: VelAstra
  domain: windows-native-packaging
  version: "1.0.0"
---

# Windows Native `.exe` & Installer Packaging Skill

## Prerequisites & Mandatory Rules
Before modifying build scripts (`scripts/build.ps1`, `scripts/package.ps1`), manifests, or release Cargo profiles, review:
- [`docs/release/RELEASE_PROCESS.md`](../../../docs/release/RELEASE_PROCESS.md)
- [`docs/architecture/TOOLCHAIN_AUDIT.md`](../../../docs/architecture/TOOLCHAIN_AUDIT.md)
- [`.agents/rules/03-git-and-verification-gates.md`](../../rules/03-git-and-verification-gates.md)

## 1. Release Binary Size & Subsystem Configuration

Target: Portable `.exe` **`~0.61 MB` measured** (`< 5 MB` hard ceiling), zero external VC++ or dynamic CRT runtime dependencies, zero console window flash.

### `Cargo.toml` Release Profile & `.cargo/config.toml`
```toml
[profile.release]
opt-level = "s"          # Optimizes binary size cleanly
lto = "fat"              # Maximum dead-code/COM vtable stripping
codegen-units = 1
panic = "abort"          # Eliminates unwinding tables; pairs with zero-panic audio callbacks
strip = "symbols"
```
- **Windows GUI Subsystem**: Mark `src/main.rs` with `#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]` so launching `Multi-Audio.exe` from Explorer or Startup never flashes a console host window.
- **Target Triple**: Always build explicitly for `--target x86_64-pc-windows-msvc`.
- **Static CRT Linking (`.cargo/config.toml`)**: Configured with `rustflags = ["-C", "target-feature=+crt-static"]` so `Multi-Audio.exe` embeds the CRT statically with zero dynamic VC++ runtime or `ucrtbase.dll` / `api-ms-win-crt-*` DLL dependencies, while staying `~0.61 MB` (`< 5 MB` ceiling). Avoid pulling heavy C++ runtimes or OpenSSL.

## 2. Windows Resources: Icon, Version Info & Application Manifest

Embed native Win32 resources at compile time via `build.rs` (`winresource` with Windows SDK `rc.exe`):
1. **Multi-Resolution `.ico`**: Include `16x16`, `24x24`, `32x32`, `48x48`, and `256x256` (PNG-compressed) layers for crisp tray icons, Alt+Tab, and Explorer scaling.
2. **Application Manifest (`app.manifest`)**:
   - `<requestedExecutionLevel level="asInvoker" uiAccess="false" />` — never request UAC elevation (`requireAdministrator`) for an audio tray utility.
   - `<dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>` — crisp Win32/Direct2D rendering across mixed-DPI multi-monitor setups.
   - `<supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>` — Windows 10 / 11 compatibility GUID.
   - `<longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>`.
3. **Version Resource (`VS_VERSION_INFO`)**: Populate `FileVersion`, `ProductVersion`, `ProductName = "Multi-Audio"`, `LegalCopyright = "GPL-3.0"`, and `OriginalFilename = "Multi-Audio.exe"` so Task Manager and SmartScreen reputation inspect clean metadata.

## 3. Distribution Formats: Portable `.exe` vs. Installer

| Artifact Type | Tooling | When to Produce | Notes |
|---|---|---|---|
| **Portable `.exe` (`Multi-Audio.exe` / `Multi-Audio-vX.Y.Z-win64-portable.exe`)** | `cargo build --release` + `scripts/package.ps1` | Every release | Single self-contained executable; stores config in `%APPDATA%\Multi-Audio\config.json` (or adjacent `config.json` when `portable.flag` is present) |
| **Installer (`Multi-Audio-vX.Y.Z-win64-setup.exe`)** | Inno Setup 6 (`ISCC.exe /DAppVersion=X.Y.Z installer\multi-audio.iss`) | Releases where Start Menu / optional Launch-at-Login registry entry / uninstaller is desired | `scripts/package.ps1` builds the installer automatically when `ISCC.exe` is present and logs a clean skip notice (exit `0`) when absent |

## 4. Authenticode Code Signing Readiness (`signtool.exe`)

Windows SDK `10.0.26100.0` `signtool.exe` is available locally. Never commit `.pfx`/`.p12` certificates or passwords to git.
- Read signing parameters strictly from environment variables / CI secrets (`CODESIGN_PFX_BASE64`, `CODESIGN_PASSWORD`, `TIMESTAMP_URL`) or `-CertThumbprint` / `-CertPfxPath` parameters to `scripts/package.ps1`.
- Sign **all** staged `.exe` artifacts (`Multi-Audio.exe`, `Multi-Audio-vX.Y.Z-win64-portable.exe`, and `Multi-Audio-vX.Y.Z-win64-setup.exe`) using SHA-256 + RFC 3161 timestamping:
  ```powershell
  signtool.exe sign /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 /f "$env:SIGNING_CERT_PATH" /p "$env:SIGNING_CERT_PASSWORD" "$ArtifactPath"
  signtool.exe verify /pa /v "$ArtifactPath"
  ```
- When signing credentials are absent (local unsigned dev builds or unsigned PR builds), skip signing explicitly with a clear warning and still emit `SHA256SUMS.txt` covering all staged `.exe` files.

## 5. Clean Startup & System Tray Verification Checklist

Before declaring any packaged `.exe` release-ready on Windows:
- [ ] **Script Path Safety**: `scripts/build.ps1` and `scripts/package.ps1` quote all paths (supporting `"c:\Users\Rayhan\Documents\AI\Multi Audio"`).
- [ ] **Binary Footprint**: Release `.exe` size is `< 5 MB` (`~0.61 MB` measured); `dumpbin /dependents` (or PE import check) confirms zero dynamic CRT/VC++ DLLs (`+crt-static`) and only standard Windows system DLLs (`KERNEL32`, `USER32`, `SHELL32`, and `/DELAYLOAD` DLLs `d2d1.dll`, `dwrite.dll`, `dwmapi.dll`, `uiautomationcore.dll`, `mmdevapi.dll`, `propsys.dll`, `avrt.dll`, `ole32.dll`, `OLEAUT32.dll`, `advapi32.dll`, `gdi32.dll`).
- [ ] **Zero Console Flash**: Launching from Explorer or `Start-Process` opens no console window.
- [ ] **Single-Instance Guard**: Launching a second copy detects the existing named mutex (`Local\VelAstra.MultiAudio.Singleton`), focuses/opens the existing window, and exits cleanly.
- [ ] **Tray Icon & Explorer Recovery**: `Shell_NotifyIconW(NIM_ADD, ...)` registers the tray icon; handling `RegisterWindowMessageW("TaskbarCreated")` re-adds the tray icon automatically if `explorer.exe` restarts.
- [ ] **Clean Exit**: Selecting "Exit" from the tray menu stops audio threads cleanly, removes the tray icon (`NIM_DELETE`), and leaves zero background processes.
