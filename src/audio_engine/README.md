# `src/audio_engine/` — Windows WASAPI Engine (Placeholder)

> **Phase 0 Placeholder** — No `.rs` source files exist yet.

## Planned Responsibilities
- **COM MTA Lifecycle**: Isolated `COINIT_MULTITHREADED` initialization for engine control, capture, and render threads.
- **Endpoint Discovery & Hot-Plug**: `IMMDeviceEnumerator` + `IMMNotificationClient` detecting active speakers, USB/HDMI, and Bluetooth A2DP vs HFP profiles.
- **Loopback Capture**:
  - Windows 10 (Build 20348+) / Windows 11 `PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE` on own PID.
  - Legacy default-endpoint loopback fallback with mandatory **Self-Routing Feedback Guard**.
- **Multi-Sink Rendering**: Universal `IAudioClient` shared-mode event-driven (`AUDCLNT_STREAMFLAGS_EVENTCALLBACK`) render loops under MMCSS `"Pro Audio"`, isolated per-sink `AUDCLNT_E_DEVICE_INVALIDATED` recovery, and `AUDCLNT_BUFFERFLAGS_SILENT` handling.
