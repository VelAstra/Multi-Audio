# Product Requirements Document (PRD) — Multi-Audio

## 1. Product Vision & Problem Statement

Windows natively routes system audio to a single default multimedia output device at a time. Users who want to listen simultaneously through **laptop built-in speakers**, **external HDMI/DisplayPort/USB DACs**, and **2 or more Bluetooth audio devices** (e.g., two pairs of wireless headphones for co-watching, or a Bluetooth speaker + wired soundbar) must currently resort to heavy virtual-cable drivers, bloated DAWs, or unreliable Stereo Mix workarounds.

**Multi-Audio** solves this as an ultra-lightweight, zero-bloat native Windows `.exe` utility (`< 5 MB` binary, `< 20 MB` RAM) that duplicates live system audio across arbitrary combinations of active Windows playback devices in real time.

---

## 2. Target Users & Primary Scenarios

1. **Co-Listening / Dual-Headphone Users**: Route movie, game, or music audio to 2+ Bluetooth headphones/earbuds simultaneously with independent volume and lip-sync delay adjustment.
2. **Whole-Room / Multi-Zone Playback**: Combine built-in laptop speakers, USB/HDMI monitors, and Bluetooth speakers simultaneously.
3. **Creators & Streamers**: Monitor live desktop audio on wired studio headphones while simultaneously sending a level-matched feed to an HDMI capture device or secondary monitor.

---

## 3. Functional Requirements

| ID | Requirement | Priority | Acceptance Criteria |
|---|---|---|---|
| **FR-1** | **Device Discovery & Hot-Plug** | P0 | Enumerate all active `eRender` WASAPI endpoints (`PKEY_Device_FriendlyName`, form factor, channels, sample rate, Bluetooth profile A2DP vs HFP). Automatically reflect plug/unplug and Bluetooth connect/disconnect via `IMMNotificationClient` without crashing or interrupting unaffected sinks. |
| **FR-2** | **Simultaneous Multi-Sink Output** | P0 | Route captured audio simultaneously to 2–8+ active sinks (built-in, USB/HDMI, and 2+ concurrent Bluetooth devices). |
| **FR-3** | **Capture Modes & Feedback Guard** | P0 | Support Windows 10 (Build 20348+) / Windows 11 Process Loopback excluding Multi-Audio's own PID tree (`PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE`). When unavailable, use default-device endpoint loopback with an explicit self-routing feedback guard that blocks routing back into the captured endpoint. |
| **FR-4** | **Per-Device Volume, Mute & Latency Offset** | P0 | Provide per-sink gain slider (0%–200% or dB scale with smooth ramping), mute toggle, and manual latency/delay offset (`0–500 ms`) to align wired/HDMI speakers with higher-latency Bluetooth A2DP sinks. |
| **FR-5** | **Format, Channel & Clock-Drift Adaptation** | P0 | Handle mixed endpoint sample rates (e.g., 44.1 kHz, 48 kHz, 96 kHz, 16 kHz HFP) and channel layouts (mono HFP, stereo A2DP, 5.1/7.1) plus adaptive PI clock-drift compensation so multi-hour sessions do not drift, stutter, or overflow. |
| **FR-6** | **System Tray & Lightweight Control UI** | P0 | Run silently in the Windows notification area (`Shell_NotifyIconW`, surviving `TaskbarCreated`), open a crisp Per-Monitor V2 DPI-aware Win32/Direct2D popover/window for quick toggles, and support clean exit / single-instance activation. |
| **FR-7** | **Routing Presets & Persistent Config** | P1 | Save/restore last active devices, gains, and delay offsets locally (JSON/TOML under `%APPDATA%\Multi-Audio\`) with graceful handling if a saved device is offline at launch. |
| **FR-8** | **Per-App / Process Exclusion or Target** | P2 | Allow optionally capturing only a selected foreground/media application on supported Windows builds. |

---

## 4. Non-Functional Requirements & Resource Budgets

| Metric | Target Budget | Notes |
|---|---|---|
| **Portable `.exe` Size** | **< 5 MB** (target ~1.5 – 3.5 MB) | Release LTO + symbol strip; zero external runtime DLLs beyond Windows OS components. |
| **Idle Resident RAM** | **< 20 MB** (target ~6 – 15 MB) | Measured while tray active and routing 2 sinks. |
| **CPU Usage** | **< 2%** (1–3 sinks on modern x64 CPU) | MMCSS `"Pro Audio"` threads; SIMD-friendly resampling/mixing. |
| **Cold Startup Time** | **< 50 ms** | Native Win32 entrypoint to tray icon registration. |
| **Audio Path Reliability** | **Zero allocations/locks/panics on audio threads** | Verified via unit/audio-sim harness and stress tests. |
| **Supported OS** | **Windows 10 (19041+ / 20348+ preferred) & Windows 11 x64** | `x86_64-pc-windows-msvc`. |

---

## 5. Non-Goals (Out of Scope for v1)

- Kernel-mode virtual audio driver (WDM/KS `.sys`) signing or custom APO installation (user-mode WASAPI only for zero-admin portability).
- Cross-platform macOS/Linux support.
- Built-in parametric EQ / VST plugin host (keep core lean).
- Networked audio streaming (AirPlay/DLNA/RTP).
