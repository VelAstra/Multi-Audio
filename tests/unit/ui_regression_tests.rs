use multi_audio::app::startup::format_startup_command;
use multi_audio::core::types::{
    AppConfig, AppSettings, CaptureModeStatus, DeviceDescriptor, DeviceTransportKind,
    RoutingProfile, SharedTelemetryTable, SinkConfig, SinkRuntimeState, SinkTelemetryHandle,
};
use multi_audio::ui::accessibility::{create_root_provider, UiaShared};
use multi_audio::ui::controls::{ControlId, DeviceCardVisualState, UiState};
use multi_audio::ui::renderer::{devices_header_rects, status_strip_rects};
use multi_audio::ui::theme::{ThemeKind, ThemePalette};
use multi_audio::ui::tray::TrayMenuModel;
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::Ordering;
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
    telemetry: Option<SinkTelemetryHandle>,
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
        telemetry,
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

    let spk_telemetry = SinkTelemetryHandle::new_inactive();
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
                Some(spk_telemetry.clone()),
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
    spk_telemetry.set_state(SinkRuntimeState::ActiveStreaming);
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
            Some(SinkTelemetryHandle::new_inactive()),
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

    let desk_telemetry = SinkTelemetryHandle::new_inactive();

    // 1. Mixed-case live endpoint matches saved SinkConfig and renders 1 card (no duplicate).
    //    `offline_id` is absent -> OfflineSaved; `exhausted_id` is online but has telemetry: None.
    state.apply_devices_snapshot(
        CaptureModeStatus::ProcessLoopbackActive { excluded_pid: 100 },
        false,
        vec![
            make_device(
                live_mixed_case_id,
                "Desk Speakers",
                DeviceTransportKind::BuiltInSpeakers,
                true,
                Some(desk_telemetry.clone()),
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

    // Expect 3 rows total: Desk Speakers (live, matched case-insensitively), Extra Monitor HDMI (live, no telemetry handle), Travel BT (offline).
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

    // 2. Missing telemetry handle / error (enabled == true, is_online == true, telemetry == None)
    //    must NOT inflate active_streaming_count().
    assert_eq!(state.rows[0].telemetry.as_ref(), Some(&desk_telemetry));
    assert_eq!(state.rows[1].endpoint_id, exhausted_id);
    assert!(state.rows[1].enabled);
    assert!(state.rows[1].is_online);
    assert_eq!(state.rows[1].telemetry, None);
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

    // Device comes back online with enabled == true and an active SinkTelemetryHandle
    let reconnect_telemetry = SinkTelemetryHandle::new_inactive();
    state.apply_devices_snapshot(
        CaptureModeStatus::ProcessLoopbackActive { excluded_pid: 100 },
        false,
        vec![
            make_device(
                live_mixed_case_id,
                "Desk Speakers",
                DeviceTransportKind::BuiltInSpeakers,
                true,
                Some(desk_telemetry),
            ),
            make_device(
                "{0.0.0.00000000}.{reconnect-bt}",
                "Reconnecting BT",
                DeviceTransportKind::BluetoothA2dp,
                true,
                Some(reconnect_telemetry),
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

#[test]
fn ui_state_and_tray_support_24_simultaneous_devices_scroll_focus_uia_and_telemetry() {
    const N: usize = 24;
    let transports = [
        DeviceTransportKind::BuiltInSpeakers,
        DeviceTransportKind::WiredHeadphones,
        DeviceTransportKind::UsbAudio,
        DeviceTransportKind::HdmiDisplayPort,
        DeviceTransportKind::BluetoothA2dp,
    ];

    let mut sink_configs = Vec::with_capacity(N);
    let mut handles = Vec::with_capacity(N);
    let mut devices = Vec::with_capacity(N);

    for i in 0..N {
        let ep_id = format!("{{0.0.0.0}}.{{DEV-{i:02}}}");
        let name = format!("Output Device {i:02}");
        let handle = SinkTelemetryHandle::new_inactive();
        handle.set_state(SinkRuntimeState::ActiveStreaming);
        handle
            .rms_db_x10
            .store(-180 + (i as i16) * 2, Ordering::Relaxed);
        handle
            .peak_db_x10
            .store(-90 + (i as i16) * 2, Ordering::Relaxed);
        handle
            .drift_ppm_x10
            .store((i as i16 - 12) * 15, Ordering::Relaxed);
        handle
            .buffer_fill_pct
            .store(30 + ((i * 2) % 60) as u8, Ordering::Relaxed);

        sink_configs.push(SinkConfig {
            endpoint_id: ep_id.clone(),
            display_name: name.clone(),
            enabled: true,
            volume_percent: 100 + (i as u16),
            muted: false,
            delay_ms: (i as u16) * 5,
        });
        devices.push(make_device(
            &ep_id,
            &name,
            transports[i % transports.len()],
            true,
            Some(handle.clone()),
        ));
        handles.push(handle);
    }

    let cfg = AppConfig {
        schema_version: 1,
        master_muted: false,
        active_profile_id: "many24".to_string(),
        app_settings: AppSettings::default(),
        profiles: vec![RoutingProfile {
            id: "many24".to_string(),
            name: "24 Devices".to_string(),
            sinks: sink_configs,
        }],
    };

    let mut state = UiState::new(cfg);
    state.apply_devices_snapshot(
        CaptureModeStatus::ProcessLoopbackActive { excluded_pid: 9001 },
        false,
        devices,
    );

    assert_eq!(state.rows.len(), N);
    let table = SharedTelemetryTable::new(48_000);
    state.sync_from_telemetry(&table);

    assert_eq!(state.active_streaming_count(), N);
    for (i, row) in state.rows.iter().enumerate() {
        assert_eq!(row.runtime_state, SinkRuntimeState::ActiveStreaming);
        assert_eq!(row.rms_db_x10, -180 + (i as i16) * 2);
        assert_eq!(row.peak_db_x10, -90 + (i as i16) * 2);
        assert_eq!(row.drift_ppm_x10, (i as i16 - 12) * 15);
        assert_eq!(row.buffer_fill_pct, 30 + ((i * 2) % 60) as u8);
    }

    // Scrolling & scrollbar thumb checks
    assert!(
        state.max_scroll_dip > 0.0,
        "expected positive max_scroll_dip for {N} devices"
    );
    let thumb = state
        .scrollbar_thumb
        .expect("scrollbar_thumb should be present for 24 devices");
    assert!(
        thumb.height() >= 28.0,
        "scrollbar_thumb height {:.2} < 28.0 DIP",
        thumb.height()
    );

    // At scroll=0, row 23 is off-viewport and must not be hit-tested.
    let offscreen_ctrl = state
        .control_by_id(ControlId::DeviceEnable(N - 1))
        .expect("DeviceEnable(23) control must exist")
        .rect;
    assert_eq!(
        state.hit_test_control(
            (offscreen_ctrl.left + offscreen_ctrl.right) * 0.5,
            (offscreen_ctrl.top + offscreen_ctrl.bottom) * 0.5,
        ),
        None
    );

    // ensure_control_visible brings row 23 into list_viewport and makes hit-testing work.
    state.ensure_control_visible(ControlId::DeviceVolume(N - 1));
    assert!(state.scroll_offset_dip > 0.0);
    let row23 = &state.rows[N - 1];
    assert!(
        row23.card_rect.top >= state.list_viewport.top - 1.0
            && row23.card_rect.bottom <= state.list_viewport.bottom + 1.0,
        "row 23 card_rect={:?} not visible in viewport={:?}",
        row23.card_rect,
        state.list_viewport
    );
    let vol23_rect = state
        .control_by_id(ControlId::DeviceVolume(N - 1))
        .unwrap()
        .rect;
    assert_eq!(
        state.hit_test_control(
            (vol23_rect.left + vol23_rect.right) * 0.5,
            (vol23_rect.top + vol23_rect.bottom) * 0.5,
        ),
        Some(ControlId::DeviceVolume(N - 1))
    );

    // While scrolled to the bottom, row 0 is above list_viewport and must not be hit-tested.
    let row0_enable_rect = state
        .control_by_id(ControlId::DeviceEnable(0))
        .unwrap()
        .rect;
    assert_eq!(
        state.hit_test_control(
            (row0_enable_rect.left + row0_enable_rect.right) * 0.5,
            (row0_enable_rect.top + row0_enable_rect.bottom) * 0.5,
        ),
        None
    );

    // Keyboard focus traversal wraps back cleanly and auto-scrolls row 0 back into view.
    state.focused = Some(ControlId::MinimizeToTrayOnClose);
    let moved = state.move_focus(true);
    assert_eq!(moved, Some(ControlId::MasterMute));
    state.ensure_control_visible(ControlId::DeviceEnable(0));
    assert!(
        state.rows[0].card_rect.top >= state.list_viewport.top - 1.0,
        "row 0 did not scroll back into view: {:?}",
        state.rows[0].card_rect
    );

    // Every UIA runtime ID across all 24 devices + chrome controls must be unique and positive.
    let mut uia_ids = HashSet::new();
    for ctrl in &state.controls {
        let id = ctrl.uia_runtime_id();
        assert!(id > 0, "non-positive uia_runtime_id {id} for {:?}", ctrl.id);
        assert!(
            uia_ids.insert(id),
            "duplicate uia_runtime_id {id} for {:?}",
            ctrl.id
        );
    }

    // TrayMenuModel must expose all 24 devices without truncation.
    let tray_model = TrayMenuModel::from_state(&state);
    assert_eq!(tray_model.devices.len(), N);
    for (i, item) in tray_model.devices.iter().enumerate() {
        assert_eq!(item.endpoint_id, format!("{{0.0.0.0}}.{{DEV-{i:02}}}"));
        assert!(item.enabled);
    }
}

#[test]
fn ui_state_and_tray_64_plus_devices_surrogate_emoji_scrollbar_and_uia_bounds() {
    use multi_audio::ui::controls::{ControlNode, ControlRole, DipRect};
    use multi_audio::ui::tray::TrayManager;
    use windows::Win32::UI::WindowsAndMessaging::HICON;

    const ONLINE_N: usize = 64;
    const OFFLINE_N: usize = 2;
    const TOTAL_N: usize = ONLINE_N + OFFLINE_N;

    let mut sink_configs = Vec::with_capacity(TOTAL_N);
    let mut devices = Vec::with_capacity(ONLINE_N);

    for i in 0..ONLINE_N {
        let ep_id = format!("{{0.0.0.0}}.{{DEV64-{i:03}}}");
        // Include 4-byte UTF-8 / UTF-16 surrogate-pair emoji in friendly names.
        let name = format!("🎧 Studio Output 🔊 #{i:02} 🎶");
        let handle = SinkTelemetryHandle::new_inactive();
        handle.set_state(SinkRuntimeState::ActiveStreaming);
        sink_configs.push(SinkConfig {
            endpoint_id: ep_id.clone(),
            display_name: name.clone(),
            enabled: i != 0,
            volume_percent: 100,
            muted: false,
            delay_ms: 0,
        });
        let mut desc = make_device(
            &ep_id,
            &name,
            DeviceTransportKind::UsbAudio,
            true,
            if i == 0 { None } else { Some(handle) },
        );
        if i == 0 {
            desc.blocked_by_feedback_guard = true;
        }
        devices.push(desc);
    }

    for j in 0..OFFLINE_N {
        sink_configs.push(SinkConfig {
            endpoint_id: format!("{{0.0.0.0}}.{{OFFLINE64-{j:02}}}"),
            display_name: format!("🔊 Saved BT Offline #{j:02} 🎧"),
            enabled: true,
            volume_percent: 85,
            muted: false,
            delay_ms: 50,
        });
    }

    let cfg = AppConfig {
        schema_version: 1,
        master_muted: false,
        active_profile_id: "many66".to_string(),
        app_settings: AppSettings::default(),
        profiles: vec![RoutingProfile {
            id: "many66".to_string(),
            name: "🎧 66 Devices".to_string(),
            sinks: sink_configs,
        }],
    };

    let mut state = UiState::new(cfg);
    state.apply_devices_snapshot(
        CaptureModeStatus::EndpointLoopbackFallback {
            captured_endpoint_hash: 0xDEAD_BEEF,
        },
        false,
        devices,
    );

    assert_eq!(state.rows.len(), TOTAL_N);
    assert_eq!(state.active_streaming_count(), ONLINE_N - 1);
    assert!(state.max_scroll_dip > 5_000.0);

    // Check scrollbar geometry at top, middle, and bottom scroll positions.
    for &frac in &[0.0_f32, 0.5_f32, 1.0_f32] {
        state.scroll_offset_dip = state.max_scroll_dip * frac;
        state.relayout();
        let track = state
            .scrollbar_track
            .expect("scrollbar_track must exist at N=66");
        let thumb = state
            .scrollbar_thumb
            .expect("scrollbar_thumb must exist at N=66");
        assert!(
            thumb.height() >= 28.0,
            "thumb height {} < 28.0 at frac={frac}",
            thumb.height()
        );
        assert!(
            thumb.top >= track.top - 0.01 && thumb.bottom <= track.bottom + 0.01,
            "thumb {thumb:?} escaped track {track:?} at frac={frac}"
        );
    }

    // UIA runtime IDs must remain strictly unique and positive across all 66 rows + chrome.
    let mut uia_ids = HashSet::new();
    for ctrl in &state.controls {
        let id = ctrl.uia_runtime_id();
        assert!(id > 0);
        assert!(uia_ids.insert(id), "duplicate uia_runtime_id {id}");
    }

    // Extreme usize::MAX index in uia_runtime_id must saturate without panic/overflow.
    let extreme_node = ControlNode {
        id: ControlId::DeviceDelayPlus(usize::MAX),
        rect: DipRect::new(0.0, 0.0, 10.0, 10.0),
        role: ControlRole::Button,
        name: "extreme".to_string(),
        enabled: true,
        checked: false,
        range_min: 0.0,
        range_max: 1.0,
        range_val: 0.0,
        range_small: 1.0,
        range_large: 1.0,
    };
    assert_eq!(extreme_node.uia_runtime_id(), i32::MAX);

    // TrayMenuModel preserves all 64 online devices including surrogate-pair emoji names.
    let model = TrayMenuModel::from_state(&state);
    assert_eq!(model.devices.len(), ONLINE_N);
    assert!(model.devices[0].blocked);
    assert!(model.devices[63].friendly_name.contains("🎧"));
    assert!(model.devices[63].friendly_name.contains("🎶"));

    // Exercise TrayManager tooltip builder safely with null HWND (non-intrusive).
    let mut mgr = TrayManager::new_with_icon(HWND::default(), HICON::default());
    mgr.update_tooltip(false, ONLINE_N);
    mgr.update_tooltip(true, ONLINE_N);
    mgr.remove();
}
