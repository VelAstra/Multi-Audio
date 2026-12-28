use crate::audio_engine::com::{parse_wave_format, pwstr_into_string, CoTaskMemPtr};
use crate::core::guard::validate_sink_activation;
use crate::core::types::{CaptureModeStatus, DeviceDescriptor, DeviceTransportKind};
use windows::core::{Error as WinError, BSTR, GUID, HSTRING, PCWSTR};
use windows::Win32::Devices::FunctionDiscovery::{
    PKEY_DeviceInterface_FriendlyName, PKEY_Device_DeviceDesc, PKEY_Device_FriendlyName,
};
use windows::Win32::Media::Audio::{
    eConsole, eRender, IAudioClient, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
    PKEY_AudioEndpoint_FormFactor, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL, STGM_READ};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, PROPERTYKEY};

// `PKEY_Device_EnumeratorName` ({A45C254E-DF1C-4EFD-8020-67D146A850E0}, 24)
const PKEY_DEVICE_ENUMERATOR_NAME: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xa45c_254e_df1c_4efd_8020_67d1_46a8_50e0),
    pid: 24,
};

// EndpointFormFactor constants from `EndpointFormFactor` enum in Windows SDK.
const FORM_FACTOR_SPEAKERS: u32 = 1;
const FORM_FACTOR_LINE_LEVEL: u32 = 2;
const FORM_FACTOR_HEADPHONES: u32 = 3;
const FORM_FACTOR_HEADSET: u32 = 5;
const FORM_FACTOR_HANDSET: u32 = 6;
const FORM_FACTOR_SPDIF: u32 = 8;
const FORM_FACTOR_DIGITAL_DISPLAY: u32 = 9;

#[derive(Debug, Clone)]
pub struct DiscoveredDevice {
    pub descriptor: DeviceDescriptor,
}

pub fn create_device_enumerator() -> Result<IMMDeviceEnumerator, WinError> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}

pub fn get_default_render_endpoint_id(enumerator: &IMMDeviceEnumerator) -> Option<String> {
    let device = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok()? };
    get_device_id(&device).ok()
}

pub fn get_device_by_id(
    enumerator: &IMMDeviceEnumerator,
    endpoint_id: &str,
) -> Result<IMMDevice, WinError> {
    let wide = HSTRING::from(endpoint_id);
    unsafe { enumerator.GetDevice(PCWSTR(wide.as_ptr())) }
}

pub fn get_device_id(device: &IMMDevice) -> Result<String, WinError> {
    let pwstr = unsafe { device.GetId()? };
    Ok(unsafe { pwstr_into_string(pwstr) })
}

fn read_prop_string(store: &IPropertyStore, key: &PROPERTYKEY) -> Option<String> {
    let prop = unsafe { store.GetValue(key).ok()? };
    if prop.is_empty() {
        return None;
    }
    let bstr = BSTR::try_from(&prop).ok()?;
    let s = bstr.to_string();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

fn read_prop_u32(store: &IPropertyStore, key: &PROPERTYKEY) -> Option<u32> {
    let prop = unsafe { store.GetValue(key).ok()? };
    if prop.is_empty() {
        return None;
    }
    u32::try_from(&prop).ok()
}

fn query_mix_format(device: &IMMDevice) -> (u32, u16) {
    let Ok(client) = (unsafe { device.Activate::<IAudioClient>(CLSCTX_ALL, None) }) else {
        return (48_000, 2);
    };
    let Ok(raw_fmt) = (unsafe { client.GetMixFormat() }) else {
        return (48_000, 2);
    };
    let Some(fmt_guard) = CoTaskMemPtr::from_raw(raw_fmt) else {
        return (48_000, 2);
    };
    if let Some(parsed) = unsafe { parse_wave_format(fmt_guard.as_ptr()) } {
        (parsed.sample_rate_hz, parsed.channels)
    } else {
        (48_000, 2)
    }
}

pub fn classify_transport(
    friendly_name: &str,
    device_desc: &str,
    interface_name: &str,
    enumerator_name: &str,
    form_factor: Option<u32>,
    sample_rate_hz: u32,
    channels: u16,
) -> DeviceTransportKind {
    let fname = friendly_name.to_ascii_lowercase();
    let ddesc = device_desc.to_ascii_lowercase();
    let iname = interface_name.to_ascii_lowercase();
    let ename = enumerator_name.to_ascii_lowercase();

    let is_bt_enumerator = ename.contains("bth") || ename.contains("bluetooth");
    let has_bt_hint = is_bt_enumerator
        || fname.contains("bluetooth")
        || iname.contains("bluetooth")
        || fname.contains("a2dp")
        || fname.contains("hands-free")
        || ddesc.contains("hands-free")
        || fname.contains("ag audio");

    let is_hfp_hint = ename.contains("bthhfenum")
        || fname.contains("hands-free")
        || ddesc.contains("hands-free")
        || fname.contains("hfp")
        || fname.contains("ag audio");

    if is_hfp_hint {
        return DeviceTransportKind::BluetoothHfp;
    }

    if has_bt_hint {
        if (channels <= 1 || sample_rate_hz <= 16_000)
            && matches!(
                form_factor,
                Some(FORM_FACTOR_HEADSET | FORM_FACTOR_HANDSET) | None
            )
        {
            return DeviceTransportKind::BluetoothHfp;
        }
        return DeviceTransportKind::BluetoothA2dp;
    }

    if matches!(
        form_factor,
        Some(FORM_FACTOR_DIGITAL_DISPLAY | FORM_FACTOR_SPDIF)
    ) || fname.contains("hdmi")
        || fname.contains("displayport")
        || fname.contains("display audio")
        || iname.contains("hdmi")
        || iname.contains("nvidia high definition")
        || iname.contains("amd high definition")
        || iname.contains("intel(r) display")
    {
        return DeviceTransportKind::HdmiDisplayPort;
    }

    if ename.contains("usb")
        || fname.contains("usb")
        || iname.contains("usb")
        || ddesc.contains("usb")
    {
        return DeviceTransportKind::UsbAudio;
    }

    if matches!(
        form_factor,
        Some(FORM_FACTOR_HEADPHONES | FORM_FACTOR_HEADSET)
    ) || fname.contains("headphone")
        || fname.contains("headset")
        || ddesc.contains("headphone")
    {
        return DeviceTransportKind::WiredHeadphones;
    }

    if matches!(
        form_factor,
        Some(FORM_FACTOR_SPEAKERS | FORM_FACTOR_LINE_LEVEL)
    ) || ename.contains("hdaudio")
        || ename.contains("intelaudio")
        || fname.contains("speaker")
        || iname.contains("realtek")
    {
        return DeviceTransportKind::BuiltInSpeakers;
    }

    DeviceTransportKind::Other
}

/// Enumerates all active `eRender` endpoints with transport classification and feedback-guard state.
pub fn enumerate_render_devices(
    enumerator: &IMMDeviceEnumerator,
    capture_mode: CaptureModeStatus,
    captured_endpoint_id: Option<&str>,
) -> Result<Vec<DiscoveredDevice>, WinError> {
    let default_id = get_default_render_endpoint_id(enumerator);
    let collection = unsafe { enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)? };
    let count = unsafe { collection.GetCount()? };

    let mut out = Vec::with_capacity(count as usize);
    for idx in 0..count {
        let Ok(device) = (unsafe { collection.Item(idx) }) else {
            continue;
        };
        let Ok(endpoint_id) = get_device_id(&device) else {
            continue;
        };

        let (friendly_name, device_desc, interface_name, enumerator_name, form_factor) =
            if let Ok(store) = unsafe { device.OpenPropertyStore(STGM_READ) } {
                let friendly = read_prop_string(&store, &PKEY_Device_FriendlyName)
                    .unwrap_or_else(|| endpoint_id.clone());
                let desc = read_prop_string(&store, &PKEY_Device_DeviceDesc).unwrap_or_default();
                let iface = read_prop_string(&store, &PKEY_DeviceInterface_FriendlyName)
                    .unwrap_or_default();
                let enumerator_str =
                    read_prop_string(&store, &PKEY_DEVICE_ENUMERATOR_NAME).unwrap_or_default();
                let ff = read_prop_u32(&store, &PKEY_AudioEndpoint_FormFactor);
                (friendly, desc, iface, enumerator_str, ff)
            } else {
                (
                    endpoint_id.clone(),
                    String::new(),
                    String::new(),
                    String::new(),
                    None,
                )
            };

        let (sample_rate_hz, channels) = query_mix_format(&device);
        let transport = classify_transport(
            &friendly_name,
            &device_desc,
            &interface_name,
            &enumerator_name,
            form_factor,
            sample_rate_hz,
            channels,
        );

        let is_default_render = default_id
            .as_deref()
            .map(|def| def.eq_ignore_ascii_case(&endpoint_id))
            .unwrap_or(false);

        let blocked_by_feedback_guard =
            validate_sink_activation(capture_mode, &endpoint_id, captured_endpoint_id).is_err();

        out.push(DiscoveredDevice {
            descriptor: DeviceDescriptor {
                endpoint_id,
                friendly_name,
                transport,
                sample_rate_hz,
                channels,
                is_default_render,
                is_online: true,
                blocked_by_feedback_guard,
                telemetry_slot: None,
            },
        });
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_bluetooth_a2dp_vs_hfp() {
        assert_eq!(
            classify_transport(
                "WH-1000XM5 (Stereo)",
                "Bluetooth Audio",
                "Bluetooth",
                "BTHENUM",
                Some(FORM_FACTOR_HEADPHONES),
                44_100,
                2,
            ),
            DeviceTransportKind::BluetoothA2dp
        );
        assert_eq!(
            classify_transport(
                "Bose QC (Hands-Free AG Audio)",
                "Bluetooth Hands-Free",
                "Bluetooth",
                "BTHHFENUM",
                Some(FORM_FACTOR_HEADSET),
                16_000,
                1,
            ),
            DeviceTransportKind::BluetoothHfp
        );
    }

    #[test]
    fn classify_wired_usb_and_hdmi() {
        assert_eq!(
            classify_transport(
                "DELL U2720Q (NVIDIA High Definition Audio)",
                "HDMI",
                "NVIDIA High Definition Audio",
                "HDAUDIO",
                Some(FORM_FACTOR_DIGITAL_DISPLAY),
                48_000,
                2,
            ),
            DeviceTransportKind::HdmiDisplayPort
        );
        assert_eq!(
            classify_transport(
                "DAC (USB Audio 2.0)",
                "USB Audio Device",
                "USB Audio",
                "USB",
                Some(FORM_FACTOR_LINE_LEVEL),
                96_000,
                2,
            ),
            DeviceTransportKind::UsbAudio
        );
        assert_eq!(
            classify_transport(
                "Speakers (Realtek(R) Audio)",
                "High Definition Audio Device",
                "Realtek(R) Audio",
                "HDAUDIO",
                Some(FORM_FACTOR_SPEAKERS),
                48_000,
                2,
            ),
            DeviceTransportKind::BuiltInSpeakers
        );
    }
}
