# Product Requirements Document (PRD) — Multi-Audio

## 1. Product Vision & Problem Statement

Windows natively routes system audio to a single default multimedia output device at a time. Users who want to listen simultaneously through **laptop built-in speakers**, **external wired/HDMI/DisplayPort/USB DACs**, and **2 or more Bluetooth audio devices** (e.g., two pairs of wireless headphones for co-watching, or a Bluetooth speaker + wired soundbar) must currently resort to heavy virtual-cable drivers, bloated DAWs, or unreliable Stereo Mix workarounds.

**Multi-Audio** solves this as an ultra-lightweight, zero-bloat native Windows desktop utility (`Multi-Audio.exe`, `< 5 MB` portable binary, `< 20 MB` idle RAM, `< 50 ms` cold startup) that captures live system audio and duplicates it across arbitrary combinations of active Windows playback devices in real time.

---

## 2. Target Personas & Primary Scenarios

### 2.1 User Personas
1. **Co-Listeners (Dual Wireless Headphones)**: Two people watching a movie, playing a game, or listening to music together on one Windows laptop using two separate Bluetooth A2DP headphones or earbuds, each needing independent volume and optional delay tuning.
2. **Whole-Room / Multi-Zone Listeners**: A user filling a living room, studio, or desk setup by combining built-in laptop speakers, an external wired/HDMI/USB speaker, and Bluetooth speakers simultaneously, with lip-sync / acoustic echo alignment.
3. **Creators & Streamers**: A user monitoring live desktop audio on wired headphones while simultaneously sending a level-matched feed to an HDMI capture device, secondary monitor, or desk speaker with instant mute control.

### 2.2 Reference Multi-Device Scenario (4+ Transports Baseline, Scaling to Arbitrary `N`)
A single Windows 10/11 user activates arbitrarily many (`N`) connected output endpoints simultaneously—including a baseline multi-transport mix of four or more distinct outputs such as:
1. **Laptop Built-In Speakers** (Realtek/HDA, `48 kHz, 2ch`) — delayed (e.g., `+180 ms`) to acoustically align with Bluetooth.
2. **External Wired / HDMI / USB Speaker(s)** (`48 kHz` or `96 kHz, 2ch`) — independent volume (`0–200%`) and delay alignment (`0–500 ms`).
3. **Bluetooth A2DP Device #1** (Headphones/Speaker, `44.1 kHz` or `48 kHz, 2ch`) — anchor reference (`0 ms` delay) with elevated radio jitter buffering.
4. **Bluetooth A2DP Device #2** (Second Headphones/Speaker, `44.1 kHz` or `48 kHz, 2ch`) — independent crystal clock compensated via adaptive PI resampling while sharing the host Bluetooth ACL radio, alongside any additional connected USB, HDMI, wired, or wireless outputs.

If one Bluetooth device powers off mid-playback, all remaining outputs continue playing seamlessly with zero glitches, and the disconnected device shows as offline/reconnecting and auto-restores when powered back on.

---

## 3. Functional Requirements

| ID | Requirement | Priority | Acceptance Criteria |
|---|---|---|---|
| **FR-1** | **Device Discovery & Hot-Plug** | P0 | Enumerate all active `eRender` WASAPI endpoints (`PKEY_Device_FriendlyName`, form factor, channels, sample rate, Bluetooth profile A2DP Stereo vs HFP Hands-Free). React dynamically to plug/unplug, default-device changes, and Bluetooth connect/disconnect via `IMMNotificationClient` without crashing or interrupting unaffected sinks. |
| **FR-2** | **Simultaneous Multi-Sink Output** | P0 | Route captured system audio simultaneously to arbitrarily many (`N`) connected output endpoints with no fixed device or slot limit (including built-in, wired/HDMI/USB, and **2+ concurrent Bluetooth A2DP devices**). |
| **FR-3** | **Capture Modes & Self-Routing Feedback Guard** | P0 | On Windows 10 Build `20348+` / Windows 11, use Process Loopback excluding Multi-Audio's own PID tree (`PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE`). On older Windows 10 builds (`19041–19045`) or when process loopback is unavailable, fall back to default-endpoint loopback (`AUDCLNT_STREAMFLAGS_LOOPBACK`) and enforce a mandatory **Self-Routing Feedback Guard** that blocks activating the captured endpoint as an output sink and displays a clear blocked status badge. |
| **FR-4** | **Per-Device Controls & Live Level Meters** | P0 | Every device card provides: (a) **Enable/Disable toggle**, (b) **Independent volume slider (`0%–200%`)** with smooth `5–15 ms` anti-zipper gain ramping and soft-clip protection, (c) **Per-device Mute toggle**, (d) **Latency/Delay offset control (`0–500 ms` in `1 ms` steps)**, and (e) **Live audio level meter** displaying real-time RMS level and decaying peak-hold indicator. |
| **FR-5** | **Format, Channel & Clock-Drift Adaptation** | P0 | Transparently adapt mixed sample rates (`44.1 kHz`, `48 kHz`, `96 kHz`, `16 kHz` / `8 kHz` HFP) and channel layouts (`1ch` mono HFP via `0.5*(L+R)`, `2ch` stereo, `5.1`/`7.1` surround). Run an adaptive EWMA/PI clock-drift resampler per sink to absorb `±ppm` hardware crystal skew over multi-hour sessions without underruns/overflows. Automatically scale up Bluetooth jitter headroom when **2+ BT sinks** are active and display a clear warning badge if an HFP mono/telephony profile is active. |
| **FR-6** | **System Tray, Master Mute & Window Behavior** | P0 | Run in the Windows notification area (`Shell_NotifyIconW`) with automatic recovery on `TaskbarCreated` (Explorer restart). Closing or minimizing the window hides to the system tray (optional exit via tray menu or `Alt+F4` with tray exit). Tray context menu provides **Show/Hide Window**, **Master Mute toggle**, **Quick-Toggle Sinks**, **Switch Preset**, and **Exit**. Main window includes a prominent **Master Mute** toggle and enforces single-instance activation (re-launching focuses the existing window). |
| **FR-7** | **Saved Device Presets / Profiles & Persistence** | P0 | Users can **create, switch, update, and delete** named routing profiles/presets (storing enabled sink IDs, per-sink volume, mute, and delay ms). Persist active settings and presets locally in JSON (`%APPDATA%\Multi-Audio\config.json`, or `./config.json` when `portable.flag` exists next to `Multi-Audio.exe`). If a saved device is offline at launch or when switching presets, display it in an **Offline (Saved)** state and auto-restore routing gracefully when it reconnects. |
| **FR-8** | **Optional "Start with Windows"** | P1 | Provide a UI toggle to launch Multi-Audio automatically on user sign-in via per-user registry entry `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` using `--minimized` (starts straight to tray without flashing a console or requiring UAC elevation). |
| **FR-9** | **Accessibility & High-DPI Native UX** | P1 | Full **Per-Monitor V2 DPI** scaling (`100%–250%+`). Complete keyboard-only operation with logical `Tab`/`Shift+Tab` order, arrow-key slider adjustments, `Ctrl+M` Master Mute shortcut, `Esc` minimize to tray, and visible keyboard focus indicators. Honor Windows High Contrast mode (`SPI_GETHIGHCONTRAST` / system palette) and expose UI Automation (UIA) / MSAA accessible names, roles, states, and values for screen readers (Narrator/NVDA). |
| **FR-10** | **Per-App / Process Target Capture** | P2 | Optional post-v1 enhancement on Windows 10 `20348+` allowing users to isolate and duplicate audio from a single selected media application instead of all system audio. |

---

## 4. Non-Functional Requirements & Resource Budgets

| Metric | Target Budget | Measurement & Notes |
|---|---|---|
| **Portable `.exe` Size (`Multi-Audio.exe`)** | **< 5 MB** (`~0.61 MB` measured) | Release build (`x86_64-pc-windows-msvc`, `+crt-static`, LTO + symbol stripping); zero external VC++ or OS-extra runtime DLLs beyond standard Windows 10/11 components. |
| **Installer Artifact** | **< 6 MB** (`Multi-Audio-vX.Y.Z-win64-setup.exe`) | Inno Setup 6 installer (or optional WiX `.msi`) installing `Multi-Audio.exe`, Start Menu shortcuts, optional Startup entry, and clean uninstaller. |
| **Idle Resident RAM** | **< 20 MB** (target `~6–15 MB`) | Measured with tray active under typical multi-sink routing (`2–4+` sinks). |
| **Steady-State CPU Usage** | **< 2%** (typical multi-sink routing on modern x64 CPU) | MMCSS `"Pro Audio"` audio threads; zero-allocation lock-free DSP; throttled UI meter repaint (~30–60 Hz only when window is visible). |
| **Cold Startup Time** | **< 50 ms** | Native Win32 entrypoint to single-instance check and `Shell_NotifyIconW` tray registration. |
| **Added Engine Latency** | **`<= 35–45 ms`** (wired/USB baseline) | Shared-mode event-driven WASAPI (`10 ms` quanta + small wired SPSC cushion); auto-scaled `80–160 ms` jitter cushion when 2+ Bluetooth sinks are active; user-configurable `0–500 ms` delay offset. |
| **Audio Path Reliability** | **Zero allocations, zero locks, zero panics on audio threads** | Proven deterministically via speaker-less simulation harness (`tests/audio_sim/`) including `±ppm` drift, BT jitter bursts, `AUDCLNT_BUFFERFLAGS_SILENT`, and `AUDCLNT_E_DEVICE_INVALIDATED` fault injection. |
| **Supported Operating Systems** | **Windows 10 x64 (`19041+`; `20348+` preferred) & Windows 11 x64** | `19041+` uses default-endpoint loopback + Feedback Guard; `20348+` / Win11 uses PID-excluded Process Loopback. |

---

## 5. Non-Goals (Out of Scope for v1)

- Kernel-mode virtual audio drivers (WDM/KS `.sys`), APO installation, or administrator/UAC elevation (`asInvoker` user-mode WASAPI only).
- Cross-platform macOS or Linux builds.
- Built-in parametric EQ, compressor, spatializer, or VST/CLAP plugin hosting (keep binary and DSP footprint lean).
- Networked audio streaming (AirPlay, DLNA, Dante, RTP, or LAN multi-room).
- Audio recording/export to disk (`.wav`/`.mp3`) or virtual microphone routing.
