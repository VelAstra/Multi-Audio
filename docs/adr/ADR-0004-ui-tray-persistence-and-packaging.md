# ADR-0004: Native UI, Tray, Persistence, Accessibility & Windows Packaging

- **Status**: Accepted
- **Date**: 2026-12-28
- **Deciders**: VelAstra / Multi-Audio Architecture Bootstrap

---

## Context

Multi-Audio requires a responsive desktop UI, persistent system tray presence, single-instance activation, saved device presets/profiles, optional "Start with Windows", keyboard/High-Contrast/screen-reader accessibility, and both a `< 5 MB` portable `Multi-Audio.exe` and a Windows installer — all while keeping idle resident RAM `< 20 MB` and cold startup `< 50 ms`.

---

## Decisions

1. **Native Win32 + Direct2D / DirectWrite UI (`STA`)**:
   - Host a single lightweight Win32 window (`COINIT_APARTMENTTHREADED`) rendered via Direct2D (`ID2D1HwndRenderTarget` / DXGI swapchain) and DirectWrite, avoiding WebView2, Chromium, or heavy retained-mode GUI frameworks.
   - Maintain a deterministic focusable control tree inside `src/ui/` supporting keyboard traversal (`Tab`/`Shift+Tab`, `Arrow` keys, `PageUp`/`PageDown`, `Space`/`Enter`, `Ctrl+M`, `Esc`), visible 2px focus rings, Per-Monitor V2 DPI scaling, Windows High Contrast detection (`SPI_GETHIGHCONTRAST` + `WM_THEMECHANGED`), and UIA/MSAA (`IRawElementProviderSimple` / `IAccessible`) properties for screen readers.
2. **System Tray (`Shell_NotifyIconW`) & Single-Instance IPC**:
   - Register the tray icon on startup and handle `RegisterWindowMessageW("TaskbarCreated")` to re-register automatically if `explorer.exe` restarts.
   - Enforce single-instance execution with `Local\VelAstra.MultiAudio.Singleton` (`CreateMutexW`) and activate the running window via `FindWindowW` + registered window message (`VelAstra.MultiAudio.ShowWindow`) + `AllowSetForegroundWindow`.
3. **JSON Persistence (`serde` + `serde_json`) & Portable Flag**:
   - Persist routing presets/profiles, active sink configuration, and app settings in `%APPDATA%\Multi-Audio\config.json` (or `./config.json` when `portable.flag` sits beside `Multi-Audio.exe`) using atomic write-temp-then-rename (`config.json.tmp` -> `config.json`).
   - `serde` + `serde_json` (`MIT OR Apache-2.0`) add negligible binary size (~100–150 KB stripped) while ensuring strict schema-versioned (`schema_version: 1`) deserialization and preserving offline saved devices without silent loss.
4. **Per-User "Start with Windows" (No UAC Elevation)**:
   - Manage startup launch solely through `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` (`"Multi-Audio"` -> `"\"<exe_path>\" --minimized"`) under `<requestedExecutionLevel level="asInvoker" />`.
5. **Binary Naming & Installer Distribution**:
   - Harmonize the Cargo binary target to `[[bin]] name = "Multi-Audio"` so the compiled Windows executable is `Multi-Audio.exe` (`< 5 MB`, `windows` GUI subsystem, `lto = "fat"`, `codegen-units = 1`, `panic = "abort"`, `strip = "symbols"`).
   - Embed multi-resolution `.ico`, `VERSIONINFO` (`GPL-3.0`), and Per-Monitor V2 DPI + `asInvoker` `app.manifest` via `build.rs` + `winresource` (`rc.exe`).
   - Package both a portable binary (`Multi-Audio.exe` / `Multi-Audio-vX.Y.Z-win64-portable.exe`) and an Inno Setup 6 installer (`installer/multi-audio.iss` -> `Multi-Audio-vX.Y.Z-win64-setup.exe`), with `SHA256SUMS.txt` and optional `signtool.exe` Authenticode signing.

---

## Consequences

- Keeps the portable `Multi-Audio.exe` well under the `5 MB` ceiling (expected `~1.5–3.0 MB`), idle RAM under `20 MB`, and cold startup under `50 ms`.
- Requires explicit focus/UIA bookkeeping in `src/ui/`, which is testable and self-contained without pulling external UI runtimes.
- `scripts/package.ps1` and `.github/workflows/release.yml` will be aligned in Phase 5 (M5) to reference `Multi-Audio.exe` and `installer/multi-audio.iss` consistently.
