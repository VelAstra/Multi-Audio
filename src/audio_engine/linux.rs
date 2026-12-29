//! Native Linux multi-device audio backend powered by PipeWire (`pipewire-pulse`) / PulseAudio (`pactl`).
//!
//! Creates and manages a `module-combine-sink` virtual sink (`multi_audio_combined`) across
//! arbitrarily many connected output devices simultaneously, with clock-drift adjustment (`adjust_time=2`),
//! per-sink volume (`0..=200%`), mute, and optional port latency offset (`0..=500 ms`).

use crate::core::types::{DeviceTransportKind, MAX_DELAY_MS, MAX_VOLUME_PERCENT};
use std::process::Command;

pub const COMBINED_SINK_NAME: &str = "multi_audio_combined";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinuxSink {
    pub name: String,
    pub description: String,
    pub sample_rate_hz: u32,
    pub channels: u16,
    pub volume_percent: u16,
    pub muted: bool,
    pub transport: DeviceTransportKind,
    pub active_port: Option<String>,
    pub state: String,
}

/// Classifies a PulseAudio/PipeWire sink name & description into Multi-Audio's transport enum.
pub fn classify_linux_sink(name: &str, description: &str) -> DeviceTransportKind {
    let lower_name = name.to_ascii_lowercase();
    let lower_desc = description.to_ascii_lowercase();
    if lower_name.contains("bluez") || lower_desc.contains("bluetooth") {
        if lower_name.contains("headset")
            || lower_name.contains("hfp")
            || lower_name.contains("hsp")
            || lower_desc.contains("hands-free")
            || lower_desc.contains("hfp")
        {
            DeviceTransportKind::BluetoothHfp
        } else {
            DeviceTransportKind::BluetoothA2dp
        }
    } else if lower_name.contains("usb") || lower_desc.contains("usb") {
        DeviceTransportKind::UsbAudio
    } else if lower_name.contains("hdmi")
        || lower_name.contains("displayport")
        || lower_desc.contains("hdmi")
        || lower_desc.contains("displayport")
    {
        DeviceTransportKind::HdmiDisplayPort
    } else {
        DeviceTransportKind::BuiltInSpeakers
    }
}

/// Parses `pactl list sinks` output, excluding Multi-Audio's own combined sink to prevent feedback loops.
pub fn parse_pactl_sinks(output: &str) -> Vec<LinuxSink> {
    let mut sinks = Vec::new();
    let mut current: Option<LinuxSink> = None;

    let flush = |cur: &mut Option<LinuxSink>, out: &mut Vec<LinuxSink>| {
        if let Some(sink) = cur.take() {
            if !sink.name.is_empty() && sink.name != COMBINED_SINK_NAME {
                let mut sink = sink;
                if sink.description.is_empty() {
                    sink.description = sink.name.clone();
                }
                sink.transport = classify_linux_sink(&sink.name, &sink.description);
                out.push(sink);
            }
        }
    };

    for raw_line in output.lines() {
        let line = raw_line.trim();
        if line.starts_with("Sink #") {
            flush(&mut current, &mut sinks);
            current = Some(LinuxSink {
                name: String::new(),
                description: String::new(),
                sample_rate_hz: 48_000,
                channels: 2,
                volume_percent: 100,
                muted: false,
                transport: DeviceTransportKind::BuiltInSpeakers,
                active_port: None,
                state: "IDLE".to_string(),
            });
            continue;
        }

        let Some(sink) = current.as_mut() else {
            continue;
        };

        if let Some(rest) = line.strip_prefix("State:") {
            sink.state = rest.trim().to_string();
        } else if let Some(rest) = line.strip_prefix("Name:") {
            sink.name = rest.trim().to_string();
        } else if let Some(rest) = line.strip_prefix("Description:") {
            sink.description = rest.trim().to_string();
        } else if let Some(rest) = line.strip_prefix("Mute:") {
            sink.muted = rest.trim().eq_ignore_ascii_case("yes");
        } else if let Some(rest) = line.strip_prefix("Active Port:") {
            let port = rest.trim();
            if !port.is_empty() && port != "(null)" {
                sink.active_port = Some(port.to_string());
            }
        } else if let Some(rest) = line.strip_prefix("Sample Specification:") {
            for token in rest.split_whitespace() {
                if let Some(ch) = token.strip_suffix("ch") {
                    if let Ok(parsed) = ch.parse::<u16>() {
                        sink.channels = parsed;
                    }
                } else if let Some(hz) = token.strip_suffix("Hz") {
                    if let Ok(parsed) = hz.parse::<u32>() {
                        sink.sample_rate_hz = parsed;
                    }
                }
            }
        } else if line.starts_with("Volume:") && !line.contains("Base Volume") {
            if let Some(pct_idx) = line.find('%') {
                let prefix = &line[..pct_idx];
                if let Some(num_str) = prefix.rsplit(['/', ' ', '\t']).next() {
                    if let Ok(pct) = num_str.trim().parse::<u16>() {
                        sink.volume_percent = pct.min(MAX_VOLUME_PERCENT);
                    }
                }
            }
        }
    }

    flush(&mut current, &mut sinks);
    sinks
}

/// Builds the `slaves=` CSV argument for `module-combine-sink`, excluding feedback targets.
pub fn build_combine_slaves_csv(sink_names: &[String]) -> String {
    sink_names
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty() && *s != COMBINED_SINK_NAME)
        .collect::<Vec<_>>()
        .join(",")
}

/// Runs `pactl` and returns stdout on success.
pub fn run_pactl(args: &[&str]) -> Result<String, String> {
    let out = Command::new("pactl")
        .args(args)
        .output()
        .map_err(|e| format!("failed to execute pactl ({}): {e}", args.join(" ")))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "pactl {} failed (exit {:?}): {}",
            args.join(" "),
            out.status.code(),
            stderr.trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

pub fn list_sinks() -> Result<Vec<LinuxSink>, String> {
    let out = run_pactl(&["list", "sinks"])?;
    Ok(parse_pactl_sinks(&out))
}

pub fn get_default_sink() -> Result<String, String> {
    Ok(run_pactl(&["get-default-sink"])?.trim().to_string())
}

pub fn set_default_sink(sink_name: &str) -> Result<(), String> {
    run_pactl(&["set-default-sink", sink_name]).map(|_| ())
}

pub fn set_sink_volume(sink_name: &str, volume_percent: u16) -> Result<(), String> {
    let clamped = volume_percent.min(MAX_VOLUME_PERCENT);
    let pct_arg = format!("{clamped}%");
    run_pactl(&["set-sink-volume", sink_name, &pct_arg]).map(|_| ())
}

pub fn set_sink_mute(sink_name: &str, muted: bool) -> Result<(), String> {
    run_pactl(&["set-sink-mute", sink_name, if muted { "1" } else { "0" }]).map(|_| ())
}

pub fn set_port_latency_offset_ms(
    sink_name: &str,
    port_name: &str,
    delay_ms: u16,
) -> Result<(), String> {
    let clamped_us = i64::from(delay_ms.min(MAX_DELAY_MS)) * 1000;
    let offset_arg = clamped_us.to_string();
    run_pactl(&["set-port-latency-offset", sink_name, port_name, &offset_arg]).map(|_| ())
}

/// Manages a live `module-combine-sink` instance and restores the prior default sink on teardown.
pub struct LinuxCombineRouter {
    module_index: Option<u32>,
    previous_default_sink: Option<String>,
}

impl LinuxCombineRouter {
    pub fn new() -> Self {
        Self {
            module_index: None,
            previous_default_sink: None,
        }
    }

    pub fn apply_sinks(&mut self, sink_names: &[String]) -> Result<(), String> {
        let slaves = build_combine_slaves_csv(sink_names);
        if slaves.is_empty() {
            self.teardown();
            return Err("No output devices enabled for combined routing.".to_string());
        }

        if self.previous_default_sink.is_none() {
            if let Ok(def) = get_default_sink() {
                if !def.is_empty() && def != COMBINED_SINK_NAME {
                    self.previous_default_sink = Some(def);
                }
            }
        }

        self.unload_module();

        let slaves_arg = format!("slaves={slaves}");
        let sink_arg = format!("sink_name={COMBINED_SINK_NAME}");
        let props_arg = "sink_properties=device.description=Multi-Audio_Combined_Output";
        let out = run_pactl(&[
            "load-module",
            "module-combine-sink",
            &sink_arg,
            &slaves_arg,
            "adjust_time=2",
            props_arg,
        ])?;
        if let Ok(idx) = out.trim().parse::<u32>() {
            self.module_index = Some(idx);
        }

        set_default_sink(COMBINED_SINK_NAME)?;
        Ok(())
    }

    fn unload_module(&mut self) {
        if let Some(idx) = self.module_index.take() {
            let idx_str = idx.to_string();
            let _ = run_pactl(&["unload-module", &idx_str]);
        }
    }

    pub fn teardown(&mut self) {
        if let Some(prev) = self.previous_default_sink.take() {
            let _ = set_default_sink(&prev);
        }
        self.unload_module();
    }
}

impl Default for LinuxCombineRouter {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for LinuxCombineRouter {
    fn drop(&mut self) {
        self.teardown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_PACTL_OUTPUT: &str = r#"Sink #0
	State: RUNNING
	Name: alsa_output.pci-0000_00_1f.3.analog-stereo
	Description: Built-in Audio Analog Stereo
	Sample Specification: s32le 2ch 48000Hz
	Mute: no
	Volume: front-left: 49152 /  75% / -7.50 dB,   front-right: 49152 /  75% / -7.50 dB
	Active Port: analog-output-speaker

Sink #1
	State: SUSPENDED
	Name: bluez_output.AA_BB_CC_DD_EE_FF.1
	Description: Sony WH-1000XM5 (Bluetooth)
	Sample Specification: float32le 2ch 48000Hz
	Mute: yes
	Volume: front-left: 65536 / 100% / 0.00 dB
	Active Port: headset-output

Sink #2
	State: IDLE
	Name: multi_audio_combined
	Description: Multi-Audio Combined Output
	Sample Specification: float32le 2ch 48000Hz
	Mute: no
	Volume: front-left: 65536 / 100% / 0.00 dB

Sink #3
	State: IDLE
	Name: alsa_output.usb-Focusrite_Scarlett.analog-stereo
	Description: Scarlett 2i2 USB
	Sample Specification: s24le 2ch 96000Hz
	Mute: no
	Volume: front-left: 78643 / 120% / 4.75 dB
	Active Port: analog-output
"#;

    #[test]
    fn parse_pactl_sinks_extracts_arbitrary_devices_and_excludes_self() {
        let sinks = parse_pactl_sinks(SAMPLE_PACTL_OUTPUT);
        assert_eq!(sinks.len(), 3);
        assert_eq!(sinks[0].name, "alsa_output.pci-0000_00_1f.3.analog-stereo");
        assert_eq!(sinks[0].volume_percent, 75);
        assert_eq!(sinks[0].sample_rate_hz, 48_000);
        assert_eq!(sinks[0].channels, 2);
        assert_eq!(sinks[0].transport, DeviceTransportKind::BuiltInSpeakers);
        assert!(!sinks[0].muted);

        assert_eq!(sinks[1].transport, DeviceTransportKind::BluetoothA2dp);
        assert!(sinks[1].muted);

        assert_eq!(sinks[2].transport, DeviceTransportKind::UsbAudio);
        assert_eq!(sinks[2].sample_rate_hz, 96_000);
        assert_eq!(sinks[2].volume_percent, 120);
    }

    #[test]
    fn classify_linux_bt_hfp_and_hdmi() {
        assert_eq!(
            classify_linux_sink("bluez_output.11_22.headset-head-unit", "Hands-Free AG"),
            DeviceTransportKind::BluetoothHfp
        );
        assert_eq!(
            classify_linux_sink("alsa_output.pci.hdmi-stereo", "HDMI / DisplayPort"),
            DeviceTransportKind::HdmiDisplayPort
        );
    }

    #[test]
    fn build_combine_slaves_csv_filters_self_and_blanks() {
        let list = vec![
            "sink_a".to_string(),
            "".to_string(),
            COMBINED_SINK_NAME.to_string(),
            "sink_b".to_string(),
            "sink_c".to_string(),
        ];
        assert_eq!(build_combine_slaves_csv(&list), "sink_a,sink_b,sink_c");
    }
}
