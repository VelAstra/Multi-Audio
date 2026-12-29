# Physical Multi-Device Pre-Release QA Checklist — Multi-Audio `v0.1.0`

Use this manual hardware verification checklist before tagging or publishing a release (`vX.Y.Z`) on physical Windows 10/11 hardware. This complements the automated speaker-less simulation suite (`.\scripts\test.ps1`).

---

## Test Environment & Multi-Device Hardware Setup (`N` Devices, 4+ Transports Minimum Baseline)

Record the test machine and physical endpoints used for this sign-off pass (minimum 4 distinct transports below, plus any additional connected USB/HDMI/wired/Bluetooth endpoints):

| Field | Value |
|---|---|
| **App Version / Git Commit** | `v0.1.0` (`Commit: ________________`) |
| **Windows Edition & Build** | `Windows ___ Build ________` *(e.g. Win11 24H2 26100 or Win10 19045)* |
| **Loopback Mode Expected** | `[ ] Process Loopback (Build 20348+)` / `[ ] Legacy Endpoint Fallback (19041–19045)` |
| **Device 1 — Built-In Laptop Speakers** | `________________________________` *(e.g., Realtek Audio, 48 kHz 2ch)* |
| **Device 2 — External Wired / USB / HDMI** | `________________________________` *(e.g., USB-C DAC / HDMI Monitor)* |
| **Device 3 — Bluetooth A2DP #1** | `________________________________` *(e.g., Headphones Stereo)* |
| **Device 4 — Bluetooth A2DP #2** | `________________________________` *(e.g., Second Headphones / BT Speaker)* |
| **Additional Output Devices (`5..N`, optional)** | `________________________________` *(e.g., secondary USB/HDMI/virtual/BT sinks)* |
| **Tester / Date** | `________________ / YYYY-MM-DD` |

---

## 1. Installation, Portable Mode & Footprint Smoke Checks

- [ ] **1.1 SHA-256 Integrity Check**: Compare `Get-FileHash` on `Multi-Audio.exe`, `Multi-Audio-v0.1.0-win64-portable.exe`, and `Multi-Audio-v0.1.0-win64-setup.exe` against `dist\SHA256SUMS.txt`.
  - *Pass criteria*: All hashes match; `Multi-Audio.exe` `< 5 MB` (expected ~0.5–0.6 MB) and setup `.exe` `< 6 MB` (expected ~2.2 MB).
- [ ] **1.2 Clean Installer Flow (`Multi-Audio-v0.1.0-win64-setup.exe`)**: Run installer as standard user (no UAC prompt required unless choosing system-wide install). Verify Start Menu shortcut launches `Multi-Audio.exe` with **no console window flash** (`< 50 ms` startup, `< 20 MB` idle RAM).
- [ ] **1.3 Portable Mode (`portable.flag`)**: Copy `Multi-Audio.exe` into a fresh empty folder, create an empty `portable.flag` beside it, launch, toggle a sink, and exit.
  - *Pass criteria*: `config.json` is written next to `Multi-Audio.exe` inside the portable folder, leaving `%APPDATA%\Multi-Audio\config.json` untouched.

---

## 2. Multi-Device Simultaneous Routing & Per-Sink Controls (`N` Devices)

- [ ] **2.1 Activate All Connected Devices (`N >= 4`) Simultaneously**: Connect Devices 1–4 (plus any additional available endpoints `5..N`) and enable all of them in Multi-Audio while playing music/video.
  - *Pass criteria*: Audio plays concurrently through Built-In Speakers, Wired/USB/HDMI, Bluetooth A2DP #1, Bluetooth A2DP #2, and all additional enabled endpoints; top status reflects `2+` Bluetooth devices (concurrent BT radio cushion `140 ms` active) and scrollable device list/tray menu render all `N` outputs cleanly.
- [ ] **2.2 Independent Volume (`0%–200%`) & Anti-Zipper Ramp**: Sweep each device's volume slider smoothly from `0%` to `100%` to `200%` while audio plays.
  - *Pass criteria*: Only the adjusted device changes loudness; zero clicks, zipper noise, or harsh digital clipping at `200%`.
- [ ] **2.3 Independent Mute & Master Mute (`Ctrl+M`)**: Mute Device 3 individually, confirm all other active devices keep playing and Device 3 shows `MUTED` with silenced meter. Toggle **Master Mute** (`Ctrl+M` and via tray menu).
  - *Pass criteria*: All active devices silence cleanly without pops; unmuting restores prior per-device mute states.
- [ ] **2.4 Live RMS / Peak-Hold Meters**: Play dynamic speech/music and pause playback.
  - *Pass criteria*: Active device meters track RMS + decaying peak-hold smoothly (~30–60 Hz) and drop to `-90 dB` silence cleanly when audio stops.

---

## 3. Wired-to-Bluetooth Latency Alignment (`0–500 ms` Delay)

- [ ] **3.1 Impulse / Clap Acoustic Sync Test**: Play a sharp metronome/clap track (e.g., 60–120 BPM click) through Device 1 (Built-In Speakers), Device 2 (Wired/USB/HDMI), and Device 3 (Bluetooth A2DP #1) together.
  - *Pass criteria*: Initially BT lags wired/built-in; raising Delay on Device 1 and Device 2 (`150–250 ms` typical) using the slider and `-`/`+` buttons aligns the clicks into a single crisp transient with no zipper clicks during adjustment.
- [ ] **3.2 Profile Persistence & Offline Saved Device**: Save the multi-device alignment as a named profile (`New` / `Save`). Power off Device 4 (Bluetooth #2), switch away to another profile and back, or restart Multi-Audio.
  - *Pass criteria*: Device 4 remains listed in `OFFLINE - SAVED IN PROFILE` state with its saved volume/delay preserved (not deleted), and automatically resumes streaming when powered back on.

---

## 4. 30-Minute Continuous Soak, Drift, RAM & CPU Check

- [ ] **4.1 30-Minute Multi-Device (`N >= 4`) Playback Soak**: Stream continuous audio across all connected devices (`Devices 1–N`) for 30 minutes. Record Task Manager / Performance metrics at T=1 min and T=30 min:
  - T=1 min: RAM `_______ MB` | CPU `______ %`
  - T=30 min: RAM `_______ MB` | CPU `______ %`
  - *Pass criteria*: Resident RAM stays `< 20 MB` with zero unbounded growth; steady-state CPU `< 2%`; no audible pitch wobble, buffer underrun crackles, or progressive A/V lip-sync drift between wired and Bluetooth devices.

---

## 5. Bluetooth Profile Switch (A2DP Stereo ↔ HFP Hands-Free Mono)

- [ ] **5.1 Trigger HFP Microphone Activation**: While playing audio to Devices 1–4, open **Windows Sound Settings → Recording** (or join a Discord/Teams test call using the Bluetooth headset's microphone) to force a headset into HFP `16 kHz` mono mode.
  - *Pass criteria*: Multi-Audio does not crash or freeze; other wired and A2DP devices continue uninterrupted; the switched headset shows the **`HFP`** quality warning badge; closing the Recording tab / releasing the mic restores A2DP stereo cleanly.

---

## 6. Hot-Plug Isolation, Sleep/Resume & Capture Recovery

- [ ] **6.1 Mid-Playback Bluetooth Disconnect (`AUDCLNT_E_DEVICE_INVALIDATED`)**: Power off or walk out of range with Bluetooth A2DP #2 mid-song while Devices 1, 2, and 3 are playing.
  - *Pass criteria*: Devices 1, 2, and 3 play continuously with **zero** glitches or drops; Device 4 transitions cleanly to offline/reconnecting.
- [ ] **6.2 Mid-Playback Reconnect**: Power Bluetooth A2DP #2 back on.
  - *Pass criteria*: Multi-Audio re-attaches Device 4 automatically with its saved volume, mute, and delay settings.
- [ ] **6.3 Windows Sleep & Resume**: Put the laptop to Modern Standby / S3 Sleep for 30+ seconds with Multi-Audio running, then wake and resume playback.
  - *Pass criteria*: Audio capture and all connected sinks recover automatically (or via `Retry Capture` if `Audiosrv` reset) without hanging the UI.
- [ ] **6.4 Audio Service Restart (`Audiosrv`)**: Restart Windows Audio service (`Restart-Service Audiosrv` as admin) or click **Retry Capture** if an error banner appears.
  - *Pass criteria*: Capture recovers cleanly without requiring an application restart.

---

## 7. Capture Mode & Self-Routing Feedback Guard Matrix

- [ ] **7.1 Windows 10 `20348+` / Windows 11 (Process Loopback)**: Verify capture banner displays **Process Loopback (Self-Excluded)** and that the **Windows default playback device** can be enabled simultaneously with zero echo/feedback loop.
- [ ] **7.2 Windows 10 `19041–19045` (Legacy Fallback, if applicable)**: Verify capture banner indicates legacy endpoint loopback, the captured default endpoint is marked **`BLOCKED: DEFAULT LOOPBACK SOURCE`**, cannot be enabled, and switches safely if Windows default device changes mid-playback.

---

## 8. System Tray, Accessibility, Startup & Clean Uninstall

- [ ] **8.1 Explorer Restart (`TaskbarCreated`)**: Run `taskkill /f /im explorer.exe; start explorer.exe`.
  - *Pass criteria*: Multi-Audio's tray icon automatically reappears in the notification area and its right-click context menu remains responsive.
- [ ] **8.2 Single-Instance Activation**: With Multi-Audio minimized to tray, launch `Multi-Audio.exe` again from Explorer or Start Menu.
  - *Pass criteria*: Existing window restores to the foreground (`< 50 ms`) and only one process / tray icon exists.
- [ ] **8.3 Start with Windows (`--minimized`)**: Enable **Start with Windows** in Multi-Audio, confirm `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` `"Multi-Audio"` exists with `--minimized`, sign out and back in.
  - *Pass criteria*: Multi-Audio starts silently into the system tray with no console flash or visible window popup.
- [ ] **8.4 High Contrast & Keyboard-Only / Screen Reader Navigation**: Enable Windows High Contrast (`Left Alt + Left Shift + Print Screen`), navigate all controls solely with `Tab`, `Shift+Tab`, `Space`/`Enter`, `Left`/`Right`, `PageUp`/`PageDown`, `Ctrl+M`, and `Esc`, and check focus rings + Narrator announcements.
  - *Pass criteria*: High Contrast colors update immediately; focus rings are clearly visible; Narrator announces control names, toggle states, and slider values accurately.
- [ ] **8.5 Clean Uninstall**: Run the Windows uninstaller (`Apps & Features` / Inno Setup uninstaller).
  - *Pass criteria*: Program files, shortcuts, and `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` `"Multi-Audio"` registry entry are cleanly removed.

---

## Release Sign-Off

| Check Category | Status (`PASS` / `FAIL` / `N/A`) | Notes |
|---|---|---|
| Install / Portable / Footprint | | |
| Multi-Device Simultaneous Routing (`N >= 4`) | | |
| Delay Alignment & 30-Min Soak | | |
| Bluetooth Disconnect / Reconnect / HFP | | |
| Feedback Guard / Sleep / `Audiosrv` | | |
| Tray / Startup / Accessibility / Uninstall | | |

**Overall Release Recommendation**: `[ ] APPROVED FOR RELEASE`  `[ ] BLOCKED (see notes)`

**Reviewer Signature / Timestamp**: `________________________________________`
