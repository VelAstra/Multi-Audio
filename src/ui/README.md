# `src/ui/` — Win32 Tray & Direct2D Control UI (Placeholder)

> **Phase 0 Placeholder** — No `.rs` source files exist yet.

## Planned Responsibilities
- **COM STA Thread**: `COINIT_APARTMENTTHREADED` Win32 message pump.
- **System Tray (`Shell_NotifyIconW`)**: Tray icon, context menu, balloon/status indicators, and automatic re-registration on `TaskbarCreated` (Explorer restart).
- **Direct2D Control Surface**: Hardware-accelerated, Per-Monitor V2 DPI-aware lightweight window displaying active endpoints, A2DP/HFP badges, per-device toggle/volume/mute/delay-offset sliders, and atomic peak meters.
- **Win32 Resources**: Embedded `.ico`, `VERSIONINFO`, and DPI/UAC manifest (`asInvoker`).
