use multi_audio::app::startup::format_startup_command;
use multi_audio::core::types::{
    AppConfig, AppSettings, CaptureModeStatus, DeviceDescriptor, DeviceTransportKind,
    RoutingProfile, SharedTelemetryTable, SinkConfig, SinkRuntimeState,
};
use multi_audio::ui::accessibility::{create_root_provider, UiaShared};
use multi_audio::ui::controls::{DeviceCardVisualState, UiState};
use multi_audio::ui::renderer::{devices_header_rects, status_strip_rects};
use multi_audio::ui::theme::{ThemeKind, ThemePalette};
use multi_audio::ui::tray::TrayMenuModel;
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use windows::core::Interface;
use windows::Win32::Foundation::{HWND, RPC_E_CHANGED_MODE, S_FALSE, S_OK};
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Gdi::{GetSysColor, COLOR_HIGHLIGHT};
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

fn assert_d2d_rgb(actual: D2D1_COLOR_F, expected_hex: u32, label: &str) {
    let er = ((expected_hex >> 16) & 0xFF) as u8;
    let eg = ((expected_hex >> 8) & 0xFF) as u8;
    let eb = (expected_hex & 0xFF) as u8;
    assert!(
        (actual.r - (er as f32 / 255.0)).abs() < 1e-6
            && (actual.g - (eg as f32 / 255.0)).abs() < 1e-6
            && (actual.b - (eb as f32 / 255.0)).abs() < 1e-6
            && (actual.a - 1.0).abs() < 1e-6,
        "{label}: expected #{expected_hex:06X}, got rgba({:.4}, {:.4}, {:.4}, {:.4})",
        actual.r,
        actual.g,
        actual.b,
        actual.a
    );
}

fn assert_d2d_eq(a: D2D1_COLOR_F, b: D2D1_COLOR_F, label: &str) {
    assert!(
        (a.r - b.r).abs() < 1e-6
            && (a.g - b.g).abs() < 1e-6
            && (a.b - b.b).abs() < 1e-6
            && (a.a - b.a).abs() < 1e-6,
        "{label}: color mismatch ({:?} vs {:?})",
        (a.r, a.g, a.b, a.a),
        (b.r, b.g, b.b, b.a)
    );
}

#[test]
fn theme_palette_dark_uses_warm_obsidian_and_3_stop_molten_orange_gradient() {
    let p = ThemePalette::dark();
    assert_eq!(p.kind, ThemeKind::Dark);
    assert_d2d_rgb(p.window_bg, 0x0E0D0C, "dark window_bg");
    assert_d2d_rgb(p.accent_grad_start, 0xFF4D00, "dark accent_grad_start");
    assert_d2d_rgb(p.accent_grad_mid, 0xFF7A1A, "dark accent_grad_mid");
    assert_d2d_rgb(p.accent_grad_end, 0xFFB020, "dark accent_grad_end");
}

#[test]
fn theme_palette_light_uses_warm_alabaster_and_3_stop_molten_orange_gradient() {
    let p = ThemePalette::light();
    assert_eq!(p.kind, ThemeKind::Light);
    assert_d2d_rgb(p.window_bg, 0xF6F3EE, "light window_bg");
    assert_d2d_rgb(p.accent_grad_start, 0xDC3E00, "light accent_grad_start");
    assert_d2d_rgb(p.accent_grad_mid, 0xE8530E, "light accent_grad_mid");
    assert_d2d_rgb(p.accent_grad_end, 0xFF8C1A, "light accent_grad_end");
}

#[test]
fn theme_palette_high_contrast_disables_custom_gradient_and_uses_system_highlight() {
    let p = ThemePalette::high_contrast();
    assert_eq!(p.kind, ThemeKind::HighContrast);
    let colorref = unsafe { GetSysColor(COLOR_HIGHLIGHT) };
    let expected = D2D1_COLOR_F {
        r: ((colorref & 0xFF) as u8) as f32 / 255.0,
        g: (((colorref >> 8) & 0xFF) as u8) as f32 / 255.0,
        b: (((colorref >> 16) & 0xFF) as u8) as f32 / 255.0,
        a: 1.0,
    };
    assert_d2d_eq(
        p.accent,
        expected,
        "high_contrast accent == COLOR_HIGHLIGHT",
    );
    assert_d2d_eq(p.accent_grad_start, p.accent, "high_contrast grad_start");
    assert_d2d_eq(p.accent_grad_mid, p.accent, "high_contrast grad_mid");
    assert_d2d_eq(p.accent_grad_end, p.accent, "high_contrast grad_end");
}

#[test]
fn renderer_status_strip_rects_preserve_gutter_and_bounds_across_widths() {
    for &w in &[640.0_f32, 780.0, 1024.0] {
        let (status_rect, master_peak_rect) = status_strip_rects(w, false);
        assert!(
            status_rect.left >= 16.0
                && status_rect.right <= master_peak_rect.left - 8.0
                && master_peak_rect.right <= w - 16.0,
            "normal status strip out of bounds or overlapping at width {w}: status={status_rect:?}, peak={master_peak_rect:?}"
        );
        assert!(
            status_rect.width() > 0.0 && master_peak_rect.width() > 0.0,
            "normal status strip must have positive widths at width {w}: status={status_rect:?}, peak={master_peak_rect:?}"
        );

        let (err_status_rect, retry_btn_rect) = status_strip_rects(w, true);
        assert!(
            err_status_rect.left >= 16.0
                && err_status_rect.right <= retry_btn_rect.left - 8.0
                && retry_btn_rect.right <= w - 16.0,
            "error status strip out of bounds or overlapping at width {w}: status={err_status_rect:?}, retry={retry_btn_rect:?}"
        );
        assert!(
            err_status_rect.width() > 0.0 && retry_btn_rect.width() > 0.0,
            "error status strip must have positive widths at width {w}: status={err_status_rect:?}, retry={retry_btn_rect:?}"
        );
    }
}

#[test]
fn renderer_devices_header_rects_preserve_gutter_and_bounds_across_widths() {
    for &w in &[640.0_f32, 780.0, 1024.0] {
        let (devices_header_rect, status_notice_rect) = devices_header_rects(w);
        assert!(
            devices_header_rect.left >= 16.0
                && devices_header_rect.right <= status_notice_rect.left - 8.0
                && status_notice_rect.right <= w - 16.0,
            "devices header out of bounds or overlapping at width {w}: header={devices_header_rect:?}, notice={status_notice_rect:?}"
        );
        assert!(
            devices_header_rect.width() > 0.0 && status_notice_rect.width() > 0.0,
            "devices header must have positive widths at width {w}: header={devices_header_rect:?}, notice={status_notice_rect:?}"
        );
    }
}
