# `src/ui/` — Win32 Tray, Direct2D Control UI & Accessibility (`v0.1.0`)

## Implemented Modules
- **`mod.rs`**: UI module exports and COM STA guard (`COINIT_APARTMENTTHREADED`).
- **`theme.rs`**: Warm Obsidian (`#0E0D0C`), Warm Alabaster (`#F6F3EE`), 3-stop Molten Orange gradients, and `ThemeKind::HighContrast` (`GetSysColor` / `SPI_GETHIGHCONTRAST`) palettes.
- **`controls.rs`**: `UiState`, focusable control tree (`Tab`/`Shift+Tab`, arrow keys, `Ctrl+M`, `Esc`), preset bar, and device cards.
- **`renderer.rs`**: Hardware-accelerated Direct2D / DirectWrite renderer with `Segoe UI` typography, `Consolas` tabular telemetry, acoustic fan-out vector emblem, and Per-Monitor V2 DPI layout.
- **`tray.rs`**: `Shell_NotifyIconW` notification-area icon, `TrayMenuModel` context menu, and automatic re-registration on `TaskbarCreated` (Explorer restart).
- **`accessibility.rs`**: COM-threaded UI Automation (`IRawElementProviderSimple`) root and control providers for Narrator/NVDA screen readers.
- **`window.rs`**: Win32 message loop, DWM dark titlebar, DPI scaling, keyboard/mouse dispatch, and hide-to-tray lifecycle.
