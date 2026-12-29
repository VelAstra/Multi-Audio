# `src/audio_engine/` — Windows WASAPI Engine (`v0.1.0`)

## Implemented Modules
- **`mod.rs`**: `AudioEngine` lifecycle, `EngineEvent` / `UiSnapshot` state synchronization, and UI-to-engine control interface.
- **`com.rs`**: Isolated `ComMtaGuard` (`COINIT_MULTITHREADED`), `MmcssGuard("Pro Audio")`, MXCSR `FTZ + DAZ` subnormal flushing, and `ActivateAudioInterfaceAsync` Process Loopback helpers.
- **`discovery.rs`**: `IMMDeviceEnumerator` endpoint inspection and transport classification (Bluetooth A2DP stereo vs HFP mono/telephony vs wired/USB/HDMI).
- **`capture.rs`**: Windows 10 `20348+` / Windows 11 `PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE` capture with automatic default-endpoint loopback fallback and `AUDCLNT_BUFFERFLAGS_SILENT` handling.
- **`render.rs`**: Universal `IAudioClient` shared-mode event-driven (`AUDCLNT_STREAMFLAGS_EVENTCALLBACK`) per-sink render loops, `SinkDspProcessor` execution, and `AUDCLNT_E_DEVICE_INVALIDATED` isolation.
- **`control.rs`**: MTA control thread handling off-thread `SinkTelemetryHandle` + `Box<SinkSlotInner>` / SPSC ring allocation and reclamation (`FANOUT_RING_CAP = 256` with FIFO `pending_fanout_cmds` staging and unbounded `render_exit_tx` so arbitrary `N` sinks never drop commands or deadlock shutdown), dynamic `>= 2` BT jitter fill scaling (`80 ms -> 140 ms`), and exponential reconnect backoff.
- **`hotplug.rs`**: `IMMNotificationClient` callbacks routing device add/remove/state/default changes without interrupting healthy sinks.
