# Rule 02 — Windows WASAPI & Multi-Device Guidelines

Applies to all COM initialization, endpoint discovery, loopback capture, multi-sink rendering, resampling, clock-drift compensation, and Bluetooth handling under `src/audio_engine/` and `src/app/`.

## 1. COM Apartment Separation (MTA vs. STA)

- **Audio Threads (`COINIT_MULTITHREADED`)**: Every capture, render, and device-management worker thread **must** initialize COM as MTA (`CoInitializeEx(None, COINIT_MULTITHREADED)`) and balance with `CoUninitialize()` on exit.
- **Win32 UI Thread (`COINIT_APARTMENTTHREADED`)**: The main UI / system tray thread **must** use STA (`COINIT_APARTMENTTHREADED`) for Win32 shell integration (`Shell_NotifyIconW`, file dialogs, drag/drop).
- **Zero Cross-Apartment Raw Interface Sharing**: Never pass raw COM pointers (`IAudioClient`, `IMMDevice`) directly between STA and MTA threads without marshaling or confining all WASAPI COM objects exclusively to MTA audio/control threads.

## 2. Rendering Baseline: Shared-Mode Event-Driven `IAudioClient`

- **Universal Baseline**: Use `IAudioClient::Initialize` with `AUDCLNT_SHAREMODE_SHARED` and `AUDCLNT_STREAMFLAGS_EVENTCALLBACK` as the mandatory baseline across built-in speakers, USB DACs, HDMI/DP audio, and Bluetooth endpoints.
- **Do Not Require `IAudioClient3`**: `IAudioClient3::InitializeSharedAudioStream` rejects `AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM` and fails or falls back poorly on many Bluetooth A2DP/HFP, HDMI, and OEM Realtek drivers. `IAudioClient3` may only be used as an opt-in low-latency path when explicitly verified compatible with the endpoint and never for Bluetooth sinks.
- **Format Negotiation**: Query `IAudioClient::GetMixFormat`, inspect `WAVEFORMATEX` / `WAVEFORMATEXTENSIBLE` (`nSamplesPerSec`, `nChannels`, `wBitsPerSample`, `SubFormat` IEEE float vs. PCM), and keep the software DSP graph in canonical interleaved or planar `f32` while adapting per sink via explicit channel mapping and resampling.

## 3. Loopback Capture & Self-Routing Feedback Guard

- **Preferred Path (Windows 10 Build 20348+ / Windows 11)**: Use `ActivateAudioInterfaceAsync` with `VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK` and `PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE` for Multi-Audio's own PID so audio rendered by Multi-Audio is excluded at the OS mixer level.
- **Legacy Fallback Path (Endpoint Loopback)**: When process-exclusion loopback is unavailable on older Windows builds or constrained environments and standard `AUDCLNT_STREAMFLAGS_LOOPBACK` is used on the default render endpoint:
  - **Mandatory Self-Routing Feedback Guard**: Strictly **forbid and block** adding or activating the captured loopback endpoint itself (matching endpoint `Id` / `PKEY_AudioEndpoint_GUID`) as an active output sink. If the user selects the current default loopback device, either refuse activation with a clear status state or redirect/mute the loopback source to avoid catastrophic positive acoustic/digital feedback loops.

## 4. Channel Mapping, Resampling & Adaptive Clock-Drift Compensation

- **Independent Hardware Clocks**: Built-in HDA/SST codecs, USB DACs, HDMI sinks, and Bluetooth radios run on unsynchronized crystal oscillators (`±50–500+ ppm` skew). Never assume two 48 kHz devices consume samples at identical rates.
- **Adaptive Resampling Controller**:
  - Maintain a target fill level (e.g., 50% of the sink's jitter budget) in each sink's SPSC ring buffer.
  - Use a smoothed **EWMA / PI controller** observing ring-buffer fill error (`actual_fill - target_fill`) to compute tiny fractional playback ratio adjustments (`1.0 + delta_ratio`, clamped conservatively, e.g., `±0.5%` / `±5000 ppm` max slewing with smooth rate limiting so pitch wobble stays inaudible).
  - Perform explicit sample-rate conversion (`44.1 kHz ↔ 48 kHz ↔ 96 kHz ↔ 16 kHz`) combined with the adaptive ratio rather than dropping or duplicating raw frames.
- **Explicit Channel Upmix / Downmix**:
  - Support mono (`1ch`), stereo (`2ch`), and multichannel (`5.1`/`7.1`) endpoints cleanly (e.g., `(L + R) * 0.5` for mono HFP downmix; stereo duplication/matrixing for multichannel speakers) without clipping.

## 5. Bluetooth Multi-Device Rules (A2DP vs. HFP)

- **Endpoint Profile Distinction**:
  - **A2DP Stereo** (`"Stereo"` render endpoint, typically `44.1 kHz` or `48 kHz`, `2ch`): Primary music/media profile (`150–250 ms` typical wireless latency).
  - **HFP / Hands-Free AG** (`"Hands-Free AG Audio"` endpoint, typically `16 kHz` or `8 kHz`, `1ch` mono): Treat as distinct bandwidth-limited telephony profile; handle mono/16 kHz resampling cleanly and surface an indicator/warning in UI state when an HFP endpoint is selected alongside A2DP.
- **Per-Sink Latency Offset Delay Lines**:
  - Provide a configurable pre-allocated delay line per sink (e.g., `0–500 ms` in `1 ms` steps) so fast wired/built-in speakers can be delayed to stay lip-synced with slower Bluetooth speakers.
- **Concurrent 2+ Bluetooth Sink Jitter Buffering**:
  - Bluetooth Classic/LE packet scheduling over a shared host radio introduces bursty `GetCurrentPadding` / event wakeups when **2 or more Bluetooth sinks** stream concurrently.
  - Automatically scale up SPSC jitter buffer headroom and target fill watermark (e.g., `80–160 ms` jitter cushion vs. `20–40 ms` wired) whenever `active_bluetooth_sinks >= 2` or elevated packet jitter is detected.

## 6. Hot-Plug & Fault Isolation (`IMMNotificationClient`)

- Register a lightweight `IMMNotificationClient` on the MTA control thread to react to `OnDeviceStateChanged`, `OnDeviceAdded`, `OnDeviceRemoved`, `OnDefaultDeviceChanged`, and `OnPropertyValueChanged`.
- **Per-Sink Fault Isolation**: If one sink returns `AUDCLNT_E_DEVICE_INVALIDATED`, `AUDCLNT_E_ENDPOINT_CREATE_FAILED`, or `AUDCLNT_E_SERVICE_NOT_RUNNING` (e.g., Bluetooth headset powers off or USB DAC is unplugged):
  - Tear down **only** that sink's render thread cleanly, transition its state to `Disconnected / Reconnecting`, and **never** interrupt, reset, or block healthy sinks.
  - Support automatic re-attachment with bounded exponential backoff if the device returns (`DEVICE_STATE_ACTIVE`).
