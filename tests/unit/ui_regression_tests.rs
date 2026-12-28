use multi_audio::app::startup::format_startup_command;
use multi_audio::core::types::{
    AppConfig, AppSettings, CaptureModeStatus, DeviceDescriptor, DeviceTransportKind,
    RoutingProfile, SharedTelemetryTable, SinkConfig, SinkRuntimeState,
};
use multi_audio::ui::accessibility::{create_root_provider, UiaShared};
use multi_audio::ui::controls::{DeviceCardVisualState, UiState};
use multi_audio::ui::tray::TrayMenuModel;
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use windows::core::Interface;
use windows::Win32::Foundation::{HWND, RPC_E_CHANGED_MODE, S_FALSE, S_OK};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Accessibility::{
    IRawElementProviderFragment, IRawElementProviderSimple, NavigateDirection_FirstChild,
    ProviderOptions_ServerSideProvider, ProviderOptions_UseComThreading,
};

fn make_device(
    endpoint_id: &str,
    friendly_name: &str,
    transport: DeviceTransportKind,
    is_online: bool,
    telemetry_slot: Option<usize>,
) -> DeviceDescriptor {
    DeviceDescriptor {
        endpoint_id: endpoint_id.to_string(),
        friendly_name: friendly_name.to_string(),
        transport,
        sample_rate_hz: 48_000,
        channels: 2,
        is_default_render: false,
        is_online,
        blocked_by_feedback_guard: false,
        telemetry_slot,
    }
}

struct ComStaGuard {
    should_uninit: bool,
}

impl ComStaGuard {
    fn init() -> Self {
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        assert!(
            hr == S_OK || hr == S_FALSE || hr == RPC_E_CHANGED_MODE,
            "CoInitializeEx failed unexpectedly: 0x{:08x}",
            hr.0 as u32
        );
        Self {
            should_uninit: hr == S_OK || hr == S_FALSE,
        }
    }
}

impl Drop for ComStaGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

#[test]
fn tray_menu_model_releases_ui_state_borrow_before_telemetry_sync_and_tracks_endpoint_ids() {
    let ep_spk = "{0.0.0.0}.{SPK-100}";
    let ep_bt = "{0.0.0.0}.{BT-A2DP-200}";
    let ep_offline = "{0.0.0.0}.{OFFLINE-300}";

    let cfg = AppConfig {
        schema_version: 1,
        master_muted: false,
        active_profile_id: "studio".to_string(),
        app_settings: AppSettings::default(),
        profiles: vec![
            RoutingProfile {
                id: "default".to_string(),
                name: "Default".to_string(),
                sinks: Vec::new(),
            },
            RoutingProfile {
                id: "studio".to_string(),
                name: "Studio".to_string(),
                sinks: vec![
                    SinkConfig {
                        endpoint_id: ep_spk.to_string(),
                        display_name: "Built-in Speakers".to_string(),
                        enabled: true,
                        volume_percent: 100,
                        muted: false,
                        delay_ms: 0,
                    },
                    SinkConfig {
                        endpoint_id: ep_offline.to_string(),
                        display_name: "Offline Headphones".to_string(),
                        enabled: true,
                        volume_percent: 80,
                        muted: false,
                        delay_ms: 10,
                    },
                ],
            },
        ],
    };

    let state = Rc::new(RefCell::new(UiState::new(cfg)));
    state.borrow_mut().apply_devices_snapshot(
        CaptureModeStatus::ProcessLoopbackActive { excluded_pid: 4242 },
        false,
        vec![
            make_device(
                ep_spk,
                "Built-in Speakers",
                DeviceTransportKind::BuiltInSpeakers,
                true,
                Some(0),
            ),
            make_device(
                ep_bt,
                "WH-1000XM5",
                DeviceTransportKind::BluetoothA2dp,
                true,
                None,
            ),
        ],
    );

    let model = {
        let borrowed = state.borrow();
        TrayMenuModel::from_state(&borrowed)
    };

    // No Ref<UiState> borrow may outlive TrayMenuModel::from_state; mutable borrow must succeed.
    assert!(
        state.try_borrow_mut().is_ok(),
        "UiState remained borrowed after TrayMenuModel::from_state"
    );
    let telemetry = SharedTelemetryTable::new(48_000);
    telemetry.slots[0].set_state(SinkRuntimeState::ActiveStreaming);
    state.borrow_mut().sync_from_telemetry(&telemetry);

    assert!(!model.master_muted);
    assert_eq!(model.profiles.len(), 2);
    assert!(!model.profiles[0].is_active);
    assert!(model.profiles[1].is_active);

    // Only online devices appear in the tray device menu, identified by EndpointId.
    assert_eq!(model.devices.len(), 2);
    assert_eq!(model.devices[0].endpoint_id, ep_spk);
    assert!(model.devices[0].enabled);
    assert_eq!(model.devices[1].endpoint_id, ep_bt);
    assert!(!model.devices[1].enabled);
}

#[test]
fn uia_root_and_child_providers_expose_use_com_threading_option() {
    let _com = ComStaGuard::init();

    let state = Rc::new(RefCell::new(UiState::new(AppConfig::default())));
    state.borrow_mut().apply_devices_snapshot(
        CaptureModeStatus::ProcessLoopbackActive { excluded_pid: 1234 },
        false,
        vec![make_device(
            "{0.0.0.0}.{USB-DAC}",
            "USB DAC",
            DeviceTransportKind::UsbAudio,
            true,
            Some(0),
        )],
    );

    let shared = UiaShared::new(HWND::default(), Rc::clone(&state));
    let root = create_root_provider(shared);

    unsafe {
        let root_opts = root
            .ProviderOptions()
            .expect("root IRawElementProviderSimple::ProviderOptions failed");
        assert_ne!(
            root_opts.0 & ProviderOptions_UseComThreading.0,
            0,
            "root ProviderOptions missing ProviderOptions_UseComThreading"
        );
        assert_ne!(
            root_opts.0 & ProviderOptions_ServerSideProvider.0,
            0,
            "root ProviderOptions missing ProviderOptions_ServerSideProvider"
        );

        let root_frag: IRawElementProviderFragment = root
            .cast()
            .expect("root should implement IRawElementProviderFragment");
        let first_child = root_frag
            .Navigate(NavigateDirection_FirstChild)
            .expect("root Navigate(FirstChild) failed");
        let child_simple: IRawElementProviderSimple = first_child
            .cast()
            .expect("child fragment should implement IRawElementProviderSimple");

        let child_opts = child_simple
            .ProviderOptions()
            .expect("child IRawElementProviderSimple::ProviderOptions failed");
        assert_ne!(
            child_opts.0 & ProviderOptions_UseComThreading.0,
            0,
            "child ProviderOptions missing ProviderOptions_UseComThreading"
        );
        assert_ne!(
            child_opts.0 & ProviderOptions_ServerSideProvider.0,
            0,
            "child ProviderOptions missing ProviderOptions_ServerSideProvider"
        );
    }
}

#[test]
fn ui_state_case_insensitive_match_reconnect_remove_offline_and_slot_exhaustion() {
    let saved_id = "{0.0.0.00000000}.{AbCd-Ef01-2345}";
    let live_mixed_case_id = "{0.0.0.00000000}.{aBcD-eF01-2345}";
    let offline_id = "{0.0.0.00000000}.{OffLine-9999}";
    let exhausted_id = "{0.0.0.00000000}.{Slot-Exhausted}";

    let cfg = AppConfig {
        schema_version: 1,
        master_muted: false,
        active_profile_id: "default".to_string(),
        app_settings: AppSettings::default(),
        profiles: vec![RoutingProfile {
            id: "default".to_string(),
            name: "Default".to_string(),
            sinks: vec![
                SinkConfig {
                    endpoint_id: saved_id.to_string(),
                    display_name: "Desk Speakers".to_string(),
                    enabled: true,
                    volume_percent: 125,
                    muted: false,
                    delay_ms: 40,
                },
                SinkConfig {
                    endpoint_id: offline_id.to_string(),
                    display_name: "Travel BT".to_string(),
                    enabled: true,
                    volume_percent: 90,
                    muted: false,
                    delay_ms: 120,
                },
                SinkConfig {
                    endpoint_id: exhausted_id.to_string(),
                    display_name: "Extra Monitor HDMI".to_string(),
                    enabled: true,
                    volume_percent: 100,
                    muted: false,
                    delay_ms: 0,
                },
            ],
        }],
    };

    let mut state = UiState::new(cfg);

    // 1. Mixed-case live endpoint matches saved SinkConfig and renders 1 card (no duplicate).
    //    `offline_id` is absent -> OfflineSaved; `exhausted_id` is online but has telemetry_slot: None.
    state.apply_devices_snapshot(
        CaptureModeStatus::ProcessLoopbackActive { excluded_pid: 100 },
        false,
        vec![
            make_device(
                live_mixed_case_id,
                "Desk Speakers",
                DeviceTransportKind::BuiltInSpeakers,
                true,
                Some(0),
            ),
            make_device(
                exhausted_id,
                "Extra Monitor HDMI",
                DeviceTransportKind::HdmiDisplayPort,
                true,
                None,
            ),
        ],
    );

    // Expect 3 rows total: Desk Speakers (live, matched case-insensitively), Extra Monitor HDMI (live, no slot), Travel BT (offline).
    assert_eq!(state.rows.len(), 3);
    let desk_matches: Vec<_> = state
        .rows
        .iter()
        .filter(|r| r.endpoint_id.eq_ignore_ascii_case(saved_id))
        .collect();
    assert_eq!(desk_matches.len(), 1);
    assert!(desk_matches[0].enabled);
    assert_eq!(desk_matches[0].volume_percent, 125);
    assert_eq!(desk_matches[0].delay_ms, 40);

    // 2. Slot exhaustion / error (enabled == true, is_online == true, telemetry_slot == None)
    //    must NOT inflate active_streaming_count().
    assert_eq!(state.rows[0].telemetry_slot, Some(0));
    assert_eq!(state.rows[1].endpoint_id, exhausted_id);
    assert!(state.rows[1].enabled);
    assert!(state.rows[1].is_online);
    assert_eq!(state.rows[1].telemetry_slot, None);
    assert_eq!(state.active_streaming_count(), 1);

    state.apply_sink_state_changed(
        exhausted_id,
        SinkRuntimeState::DeviceError {
            hresult: -2147024882, // E_OUTOFMEMORY
        },
        None,
    );
    assert_eq!(state.active_streaming_count(), 1);

    // 3. Remove offline row removes it and returns Some(RoutingProfile) omitting it.
    //    Calling remove_offline_row on an online row must return None.
    assert!(state.remove_offline_row(0).is_none());
    let offline_idx = state
        .rows
        .iter()
        .position(|r| r.endpoint_id.eq_ignore_ascii_case(offline_id))
        .expect("offline row should exist");
    assert_eq!(
        state.rows[offline_idx].visual_state(),
        DeviceCardVisualState::OfflineSaved
    );

    let updated_profile = state
        .remove_offline_row(offline_idx)
        .expect("remove_offline_row should succeed for offline row");
    assert!(!updated_profile
        .sinks
        .iter()
        .any(|s| s.endpoint_id.eq_ignore_ascii_case(offline_id)));
    assert!(!state
        .rows
        .iter()
        .any(|r| r.endpoint_id.eq_ignore_ascii_case(offline_id)));

    // 4. Reconnect transition: an OfflineSaved device coming back online + enabled transitions
    //    to Starting (not stuck in OfflineSaved).
    let reconnect_id = "{0.0.0.00000000}.{ReConnect-BT}";
    state.active_profile_mut().sinks.push(SinkConfig {
        endpoint_id: reconnect_id.to_string(),
        display_name: "Reconnecting BT".to_string(),
        enabled: true,
        volume_percent: 100,
        muted: false,
        delay_ms: 80,
    });
    state.rebuild_rows();
    let rec_row_offline = state
        .rows
        .iter()
        .find(|r| r.endpoint_id.eq_ignore_ascii_case(reconnect_id))
        .unwrap();
    assert_eq!(
        rec_row_offline.runtime_state,
        SinkRuntimeState::OfflineSaved
    );
    assert_eq!(
        rec_row_offline.visual_state(),
        DeviceCardVisualState::OfflineSaved
    );

    // Device comes back online with enabled == true and telemetry_slot == Some(1)
    state.apply_devices_snapshot(
        CaptureModeStatus::ProcessLoopbackActive { excluded_pid: 100 },
        false,
        vec![
            make_device(
                live_mixed_case_id,
                "Desk Speakers",
                DeviceTransportKind::BuiltInSpeakers,
                true,
                Some(0),
            ),
            make_device(
                "{0.0.0.00000000}.{reconnect-bt}",
                "Reconnecting BT",
                DeviceTransportKind::BluetoothA2dp,
                true,
                Some(1),
            ),
        ],
    );
    let rec_row_online = state
        .rows
        .iter()
        .find(|r| r.endpoint_id.eq_ignore_ascii_case(reconnect_id))
        .unwrap();
    assert_eq!(rec_row_online.runtime_state, SinkRuntimeState::Starting);
    assert_eq!(
        rec_row_online.visual_state(),
        DeviceCardVisualState::Starting
    );
}

#[test]
fn format_startup_command_quotes_paths_with_spaces_and_strips_verbatim_prefix() {
    let spaced = Path::new(r"c:\Users\Rayhan\Documents\AI\Multi Audio\Multi-Audio.exe");
    assert_eq!(
        format_startup_command(spaced),
        r#""c:\Users\Rayhan\Documents\AI\Multi Audio\Multi-Audio.exe" --minimized"#
    );

    let extended = Path::new(r"\\?\c:\Users\Rayhan\Documents\AI\Multi Audio\Multi-Audio.exe");
    assert_eq!(
        format_startup_command(extended),
        r#""c:\Users\Rayhan\Documents\AI\Multi Audio\Multi-Audio.exe" --minimized"#
    );
}
