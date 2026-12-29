use crate::core::types::{
    AppConfig, CaptureModeStatus, DeviceDescriptor, DeviceTransportKind, EndpointId,
    RoutingProfile, SharedTelemetryTable, SinkConfig, SinkRuntimeState, SinkTelemetryHandle,
    MAX_DELAY_MS, MAX_VOLUME_PERCENT, MIN_DB_X10,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DipRect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl DipRect {
    pub const fn new(left: f32, top: f32, right: f32, bottom: f32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub fn width(self) -> f32 {
        (self.right - self.left).max(0.0)
    }

    pub fn height(self) -> f32 {
        (self.bottom - self.top).max(0.0)
    }

    pub fn contains(self, x: f32, y: f32) -> bool {
        x >= self.left && x <= self.right && y >= self.top && y <= self.bottom
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ControlId {
    MasterMute,
    HideToTray,
    RetryCapture,
    ProfileDropdown,
    ProfileSave,
    ProfileNew,
    ProfileDelete,
    DeviceEnable(usize),
    DeviceVolume(usize),
    DeviceMute(usize),
    DeviceDelayMinus(usize),
    DeviceDelayBar(usize),
    DeviceDelayPlus(usize),
    DeviceRemoveOffline(usize),
    StartWithWindows,
    MinimizeToTrayOnClose,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlRole {
    Button,
    Checkbox,
    Slider,
    Dropdown,
}

#[derive(Debug, Clone)]
pub struct ControlNode {
    pub id: ControlId,
    pub rect: DipRect,
    pub role: ControlRole,
    pub name: String,
    pub enabled: bool,
    pub checked: bool,
    pub range_min: f64,
    pub range_max: f64,
    pub range_val: f64,
    pub range_small: f64,
    pub range_large: f64,
}

fn device_runtime_id(idx: usize, offset: i32) -> i32 {
    let base = i32::try_from(idx).unwrap_or(i32::MAX);
    2000i32
        .saturating_add(base.saturating_mul(16))
        .saturating_add(offset)
}

impl ControlNode {
    /// Stable integer runtime ID for Win32 UI Automation fragment tracking.
    pub fn uia_runtime_id(&self) -> i32 {
        match self.id {
            ControlId::MasterMute => 1001,
            ControlId::HideToTray => 1002,
            ControlId::RetryCapture => 1003,
            ControlId::ProfileDropdown => 1004,
            ControlId::ProfileSave => 1005,
            ControlId::ProfileNew => 1006,
            ControlId::ProfileDelete => 1007,
            ControlId::StartWithWindows => 1008,
            ControlId::MinimizeToTrayOnClose => 1009,
            ControlId::DeviceEnable(i) => device_runtime_id(i, 1),
            ControlId::DeviceVolume(i) => device_runtime_id(i, 2),
            ControlId::DeviceMute(i) => device_runtime_id(i, 3),
            ControlId::DeviceDelayMinus(i) => device_runtime_id(i, 4),
            ControlId::DeviceDelayBar(i) => device_runtime_id(i, 5),
            ControlId::DeviceDelayPlus(i) => device_runtime_id(i, 6),
            ControlId::DeviceRemoveOffline(i) => device_runtime_id(i, 7),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceCardVisualState {
    Inactive,
    Starting,
    ActiveStreaming,
    Muted,
    OfflineSaved,
    Reconnecting { attempt: u32 },
    BlockedByFeedbackGuard,
    HfpQualityWarning,
    DeviceError { hresult: i32 },
}

#[derive(Debug, Clone)]
pub struct DeviceRowState {
    pub endpoint_id: EndpointId,
    pub friendly_name: String,
    pub transport: DeviceTransportKind,
    pub sample_rate_hz: u32,
    pub channels: u16,
    pub is_default_render: bool,
    pub is_online: bool,
    pub blocked_by_feedback_guard: bool,
    pub telemetry: Option<SinkTelemetryHandle>,
    pub runtime_state: SinkRuntimeState,
    pub enabled: bool,
    pub volume_percent: u16,
    pub muted: bool,
    pub delay_ms: u16,
    pub rms_db_x10: i16,
    pub peak_db_x10: i16,
    pub drift_ppm_x10: i16,
    pub buffer_fill_pct: u8,
    pub card_rect: DipRect,
}

impl DeviceRowState {
    pub fn visual_state(&self) -> DeviceCardVisualState {
        if !self.is_online {
            return DeviceCardVisualState::OfflineSaved;
        }
        if self.blocked_by_feedback_guard
            || self.runtime_state == SinkRuntimeState::BlockedByFeedbackGuard
        {
            return DeviceCardVisualState::BlockedByFeedbackGuard;
        }
        match self.runtime_state {
            SinkRuntimeState::Reconnecting { attempt } => {
                DeviceCardVisualState::Reconnecting { attempt }
            }
            SinkRuntimeState::DeviceError { hresult } => {
                DeviceCardVisualState::DeviceError { hresult }
            }
            SinkRuntimeState::HfpQualityWarning => DeviceCardVisualState::HfpQualityWarning,
            SinkRuntimeState::BlockedByFeedbackGuard => {
                DeviceCardVisualState::BlockedByFeedbackGuard
            }
            SinkRuntimeState::Muted => DeviceCardVisualState::Muted,
            SinkRuntimeState::ActiveStreaming => {
                if self.transport == DeviceTransportKind::BluetoothHfp {
                    DeviceCardVisualState::HfpQualityWarning
                } else if self.muted {
                    DeviceCardVisualState::Muted
                } else {
                    DeviceCardVisualState::ActiveStreaming
                }
            }
            SinkRuntimeState::Starting => DeviceCardVisualState::Starting,
            SinkRuntimeState::OfflineSaved => DeviceCardVisualState::OfflineSaved,
            SinkRuntimeState::Inactive => {
                if self.enabled && self.transport == DeviceTransportKind::BluetoothHfp {
                    DeviceCardVisualState::HfpQualityWarning
                } else if self.enabled && self.muted {
                    DeviceCardVisualState::Muted
                } else {
                    DeviceCardVisualState::Inactive
                }
            }
        }
    }

    pub fn transport_badge(&self) -> &'static str {
        match self.transport {
            DeviceTransportKind::BuiltInSpeakers => "SPK",
            DeviceTransportKind::WiredHeadphones => "WIRE",
            DeviceTransportKind::UsbAudio => "USB",
            DeviceTransportKind::HdmiDisplayPort => "HDMI",
            DeviceTransportKind::BluetoothA2dp => "BT A2DP",
            DeviceTransportKind::BluetoothHfp => "BT HFP",
            DeviceTransportKind::Other => "DEV",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveDrag {
    VolumeSlider { row: usize },
    DelayBar { row: usize },
    Scrollbar { grab_offset_y: i32 },
}

pub struct UiState {
    pub config: AppConfig,
    pub capture_mode: CaptureModeStatus,
    pub master_rms_db_x10: i16,
    pub master_peak_db_x10: i16,
    pub src_sample_rate_hz: u32,
    pub live_devices: Vec<DeviceDescriptor>,
    pub rows: Vec<DeviceRowState>,
    pub controls: Vec<ControlNode>,
    pub focused: Option<ControlId>,
    pub focus_via_keyboard: bool,
    pub hovered: Option<ControlId>,
    pub active_drag: Option<ActiveDrag>,
    pub scroll_offset_dip: f32,
    pub max_scroll_dip: f32,
    pub list_viewport: DipRect,
    pub scrollbar_track: Option<DipRect>,
    pub scrollbar_thumb: Option<DipRect>,
    pub viewport_w_dip: f32,
    pub viewport_h_dip: f32,
    pub profile_dirty: bool,
    pub status_notice: Option<String>,
}

impl UiState {
    pub fn new(config: AppConfig) -> Self {
        let mut state = Self {
            config,
            capture_mode: CaptureModeStatus::ProcessLoopbackActive {
                excluded_pid: std::process::id(),
            },
            master_rms_db_x10: MIN_DB_X10,
            master_peak_db_x10: MIN_DB_X10,
            src_sample_rate_hz: 48_000,
            live_devices: Vec::new(),
            rows: Vec::new(),
            controls: Vec::new(),
            focused: None,
            focus_via_keyboard: false,
            hovered: None,
            active_drag: None,
            scroll_offset_dip: 0.0,
            max_scroll_dip: 0.0,
            list_viewport: DipRect::new(0.0, 126.0, 760.0, 520.0),
            scrollbar_track: None,
            scrollbar_thumb: None,
            viewport_w_dip: 760.0,
            viewport_h_dip: 580.0,
            profile_dirty: false,
            status_notice: None,
        };
        state.rebuild_rows();
        state
    }

    pub fn active_profile(&self) -> Option<&RoutingProfile> {
        self.config
            .profiles
            .iter()
            .find(|p| p.id == self.config.active_profile_id)
            .or_else(|| self.config.profiles.first())
    }

    pub fn active_profile_mut(&mut self) -> &mut RoutingProfile {
        let active_id = self.config.active_profile_id.clone();
        if let Some(idx) = self.config.profiles.iter().position(|p| p.id == active_id) {
            return &mut self.config.profiles[idx];
        }
        if self.config.profiles.is_empty() {
            self.config.profiles.push(RoutingProfile {
                id: "default".to_string(),
                name: "Default".to_string(),
                sinks: Vec::new(),
            });
            self.config.active_profile_id = "default".to_string();
        }
        &mut self.config.profiles[0]
    }

    pub fn active_bt_count(&self) -> usize {
        self.rows
            .iter()
            .filter(|r| r.is_online && r.enabled && r.transport.is_bluetooth())
            .count()
    }

    pub fn active_streaming_count(&self) -> usize {
        self.rows
            .iter()
            .filter(|r| {
                r.is_online
                    && r.enabled
                    && !r.blocked_by_feedback_guard
                    && r.telemetry.is_some()
                    && matches!(
                        r.runtime_state,
                        SinkRuntimeState::ActiveStreaming
                            | SinkRuntimeState::Muted
                            | SinkRuntimeState::HfpQualityWarning
                            | SinkRuntimeState::Starting
                    )
            })
            .count()
    }

    pub fn apply_devices_snapshot(
        &mut self,
        capture_mode: CaptureModeStatus,
        master_muted: bool,
        devices: Vec<DeviceDescriptor>,
    ) {
        self.capture_mode = capture_mode;
        self.config.master_muted = master_muted;
        self.live_devices = devices;
        self.rebuild_rows();
        self.relayout();
    }

    pub fn apply_sink_state_changed(
        &mut self,
        endpoint_id: &str,
        state: SinkRuntimeState,
        telemetry: Option<SinkTelemetryHandle>,
    ) {
        if let Some(dev) = self
            .live_devices
            .iter_mut()
            .find(|d| d.endpoint_id.eq_ignore_ascii_case(endpoint_id))
        {
            dev.telemetry = telemetry.clone();
            if state == SinkRuntimeState::BlockedByFeedbackGuard {
                dev.blocked_by_feedback_guard = true;
            }
        }
        if let Some(row) = self
            .rows
            .iter_mut()
            .find(|r| r.endpoint_id.eq_ignore_ascii_case(endpoint_id))
        {
            row.runtime_state = state;
            row.telemetry = telemetry;
            if state == SinkRuntimeState::BlockedByFeedbackGuard {
                row.blocked_by_feedback_guard = true;
            }
        }
        self.relayout();
    }

    pub fn sync_from_telemetry(&mut self, table: &SharedTelemetryTable) {
        let master = table.master.load_snapshot();
        self.master_rms_db_x10 = master.rms_db_x10;
        self.master_peak_db_x10 = master.peak_db_x10;
        self.src_sample_rate_hz = master.src_sample_rate_hz;

        for row in &mut self.rows {
            if let Some(snap) = row.telemetry.as_ref().map(|t| t.load_snapshot()) {
                row.rms_db_x10 = snap.rms_db_x10;
                row.peak_db_x10 = snap.peak_db_x10;
                row.drift_ppm_x10 = snap.drift_ppm_x10;
                row.buffer_fill_pct = snap.buffer_fill_pct;
                row.runtime_state = snap.state;
            } else {
                row.rms_db_x10 = MIN_DB_X10;
                row.peak_db_x10 = MIN_DB_X10;
                row.drift_ppm_x10 = 0;
                row.buffer_fill_pct = 0;
            }
        }
    }

    pub fn rebuild_rows(&mut self) {
        let profile_sinks: Vec<SinkConfig> = self
            .active_profile()
            .map(|p| p.sinks.clone())
            .unwrap_or_default();

        let prev_runtime: Vec<(EndpointId, SinkRuntimeState)> = self
            .rows
            .iter()
            .map(|r| (r.endpoint_id.clone(), r.runtime_state))
            .collect();

        let mut rows = Vec::new();

        for dev in &self.live_devices {
            let saved = profile_sinks
                .iter()
                .find(|s| s.endpoint_id.eq_ignore_ascii_case(&dev.endpoint_id));
            let prev_state = prev_runtime
                .iter()
                .find(|(id, _)| id.eq_ignore_ascii_case(&dev.endpoint_id))
                .map(|(_, s)| *s);

            let (enabled, volume_percent, muted, delay_ms) = match saved {
                Some(s) => (
                    s.enabled && !dev.blocked_by_feedback_guard,
                    s.volume_percent.min(MAX_VOLUME_PERCENT),
                    s.muted,
                    s.delay_ms.min(MAX_DELAY_MS),
                ),
                None => (false, 100, false, 0),
            };

            let runtime_state = if dev.blocked_by_feedback_guard {
                SinkRuntimeState::BlockedByFeedbackGuard
            } else if !dev.is_online {
                SinkRuntimeState::OfflineSaved
            } else if !enabled {
                SinkRuntimeState::Inactive
            } else if dev.telemetry.is_none() {
                match prev_state {
                    Some(SinkRuntimeState::DeviceError { hresult }) => {
                        SinkRuntimeState::DeviceError { hresult }
                    }
                    Some(SinkRuntimeState::Reconnecting { attempt }) => {
                        SinkRuntimeState::Reconnecting { attempt }
                    }
                    _ => SinkRuntimeState::Starting,
                }
            } else {
                match prev_state {
                    Some(SinkRuntimeState::OfflineSaved)
                    | Some(SinkRuntimeState::Inactive)
                    | Some(SinkRuntimeState::BlockedByFeedbackGuard)
                    | None => {
                        if dev.transport == DeviceTransportKind::BluetoothHfp {
                            SinkRuntimeState::HfpQualityWarning
                        } else if muted {
                            SinkRuntimeState::Muted
                        } else {
                            SinkRuntimeState::Starting
                        }
                    }
                    Some(s) => s,
                }
            };

            rows.push(DeviceRowState {
                endpoint_id: dev.endpoint_id.clone(),
                friendly_name: dev.friendly_name.clone(),
                transport: dev.transport,
                sample_rate_hz: dev.sample_rate_hz,
                channels: dev.channels,
                is_default_render: dev.is_default_render,
                is_online: dev.is_online,
                blocked_by_feedback_guard: dev.blocked_by_feedback_guard,
                telemetry: dev.telemetry.clone(),
                runtime_state,
                enabled,
                volume_percent,
                muted,
                delay_ms,
                rms_db_x10: MIN_DB_X10,
                peak_db_x10: MIN_DB_X10,
                drift_ppm_x10: 0,
                buffer_fill_pct: 0,
                card_rect: DipRect::new(0.0, 0.0, 0.0, 0.0),
            });
        }

        // Preserve offline saved sinks from the active profile
        for saved in &profile_sinks {
            let already_live = self
                .live_devices
                .iter()
                .any(|d| d.endpoint_id.eq_ignore_ascii_case(&saved.endpoint_id));
            if !already_live {
                rows.push(DeviceRowState {
                    endpoint_id: saved.endpoint_id.clone(),
                    friendly_name: saved.display_name.clone(),
                    transport: DeviceTransportKind::Other,
                    sample_rate_hz: 0,
                    channels: 0,
                    is_default_render: false,
                    is_online: false,
                    blocked_by_feedback_guard: false,
                    telemetry: None,
                    runtime_state: SinkRuntimeState::OfflineSaved,
                    enabled: saved.enabled,
                    volume_percent: saved.volume_percent.min(MAX_VOLUME_PERCENT),
                    muted: saved.muted,
                    delay_ms: saved.delay_ms.min(MAX_DELAY_MS),
                    rms_db_x10: MIN_DB_X10,
                    peak_db_x10: MIN_DB_X10,
                    drift_ppm_x10: 0,
                    buffer_fill_pct: 0,
                    card_rect: DipRect::new(0.0, 0.0, 0.0, 0.0),
                });
            }
        }

        self.rows = rows;
    }

    pub fn upsert_sink_in_active_profile(&mut self, row_idx: usize) {
        let Some(row) = self.rows.get(row_idx).cloned() else {
            return;
        };
        let sink_cfg = SinkConfig {
            endpoint_id: row.endpoint_id.clone(),
            display_name: row.friendly_name.clone(),
            enabled: row.enabled,
            volume_percent: row.volume_percent.min(MAX_VOLUME_PERCENT),
            muted: row.muted,
            delay_ms: row.delay_ms.min(MAX_DELAY_MS),
        };
        let profile = self.active_profile_mut();
        if let Some(existing) = profile
            .sinks
            .iter_mut()
            .find(|s| s.endpoint_id.eq_ignore_ascii_case(&row.endpoint_id))
        {
            *existing = sink_cfg;
        } else {
            profile.sinks.push(sink_cfg);
        }
        self.profile_dirty = true;
    }

    pub fn snapshot_rows_into_active_profile(&mut self) {
        let sinks: Vec<SinkConfig> = self
            .rows
            .iter()
            .filter(|r| {
                r.enabled || !r.is_online || r.volume_percent != 100 || r.muted || r.delay_ms != 0
            })
            .map(|r| SinkConfig {
                endpoint_id: r.endpoint_id.clone(),
                display_name: r.friendly_name.clone(),
                enabled: r.enabled,
                volume_percent: r.volume_percent.min(MAX_VOLUME_PERCENT),
                muted: r.muted,
                delay_ms: r.delay_ms.min(MAX_DELAY_MS),
            })
            .collect();
        let profile = self.active_profile_mut();
        profile.sinks = sinks;
        self.profile_dirty = false;
    }

    pub fn remove_offline_row(&mut self, row_idx: usize) -> Option<RoutingProfile> {
        let row = self.rows.get(row_idx)?;
        if row.is_online {
            return None;
        }
        let endpoint_id = row.endpoint_id.clone();
        let updated_profile = {
            let profile = self.active_profile_mut();
            profile
                .sinks
                .retain(|s| !s.endpoint_id.eq_ignore_ascii_case(&endpoint_id));
            profile.clone()
        };
        self.rebuild_rows();
        self.relayout();
        Some(updated_profile)
    }

    pub fn relayout(&mut self) {
        let w = self.viewport_w_dip.max(480.0);
        let h = self.viewport_h_dip.max(360.0);

        self.controls.clear();

        // Header controls (0..52)
        self.controls.push(ControlNode {
            id: ControlId::MasterMute,
            rect: DipRect::new(w - 224.0, 11.0, w - 84.0, 41.0),
            role: ControlRole::Button,
            name: if self.config.master_muted {
                "Master Mute: ON".to_string()
            } else {
                "Master Mute: OFF".to_string()
            },
            enabled: true,
            checked: self.config.master_muted,
            range_min: 0.0,
            range_max: 1.0,
            range_val: 0.0,
            range_small: 1.0,
            range_large: 1.0,
        });
        self.controls.push(ControlNode {
            id: ControlId::HideToTray,
            rect: DipRect::new(w - 76.0, 11.0, w - 16.0, 41.0),
            role: ControlRole::Button,
            name: "Hide to Tray".to_string(),
            enabled: true,
            checked: false,
            range_min: 0.0,
            range_max: 1.0,
            range_val: 0.0,
            range_small: 1.0,
            range_large: 1.0,
        });

        // Capture error Retry button (52..88)
        if matches!(self.capture_mode, CaptureModeStatus::Error { .. }) {
            self.controls.push(ControlNode {
                id: ControlId::RetryCapture,
                rect: DipRect::new(w - 134.0, 56.0, w - 16.0, 82.0),
                role: ControlRole::Button,
                name: "Retry Capture".to_string(),
                enabled: true,
                checked: false,
                range_min: 0.0,
                range_max: 1.0,
                range_val: 0.0,
                range_small: 1.0,
                range_large: 1.0,
            });
        }

        // Profile bar (88..126)
        let profile_name = self
            .active_profile()
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "Default".to_string());
        let dropdown_right = (w - 228.0).max(240.0);
        self.controls.push(ControlNode {
            id: ControlId::ProfileDropdown,
            rect: DipRect::new(78.0, 93.0, dropdown_right, 121.0),
            role: ControlRole::Dropdown,
            name: format!("Active Profile: {profile_name}"),
            enabled: true,
            checked: false,
            range_min: 0.0,
            range_max: 1.0,
            range_val: 0.0,
            range_small: 1.0,
            range_large: 1.0,
        });
        self.controls.push(ControlNode {
            id: ControlId::ProfileSave,
            rect: DipRect::new(dropdown_right + 8.0, 93.0, dropdown_right + 68.0, 121.0),
            role: ControlRole::Button,
            name: "Save Profile".to_string(),
            enabled: true,
            checked: false,
            range_min: 0.0,
            range_max: 1.0,
            range_val: 0.0,
            range_small: 1.0,
            range_large: 1.0,
        });
        self.controls.push(ControlNode {
            id: ControlId::ProfileNew,
            rect: DipRect::new(dropdown_right + 74.0, 93.0, dropdown_right + 132.0, 121.0),
            role: ControlRole::Button,
            name: "New Profile".to_string(),
            enabled: true,
            checked: false,
            range_min: 0.0,
            range_max: 1.0,
            range_val: 0.0,
            range_small: 1.0,
            range_large: 1.0,
        });
        self.controls.push(ControlNode {
            id: ControlId::ProfileDelete,
            rect: DipRect::new(dropdown_right + 138.0, 93.0, dropdown_right + 206.0, 121.0),
            role: ControlRole::Button,
            name: "Delete Profile".to_string(),
            enabled: self.config.profiles.len() > 1,
            checked: false,
            range_min: 0.0,
            range_max: 1.0,
            range_val: 0.0,
            range_small: 1.0,
            range_large: 1.0,
        });

        // Device list viewport (152..h - 46)
        let list_top = 154.0;
        let list_bottom = (h - 46.0).max(list_top + 60.0);
        let list_left = 16.0;
        let list_right = w - 24.0;
        self.list_viewport = DipRect::new(list_left, list_top, list_right, list_bottom);

        let card_gap = 10.0;
        let total_content_h: f32 = self
            .rows
            .iter()
            .map(|r| if r.is_online { 104.0 } else { 64.0 } + card_gap)
            .sum();
        let viewport_h = self.list_viewport.height();
        self.max_scroll_dip = (total_content_h - viewport_h).max(0.0);
        self.scroll_offset_dip = self.scroll_offset_dip.clamp(0.0, self.max_scroll_dip);

        // Scrollbar geometry
        if self.max_scroll_dip > 0.5 {
            let track = DipRect::new(w - 14.0, list_top, w - 6.0, list_bottom);
            let ratio = (viewport_h / total_content_h).clamp(0.12, 1.0);
            let thumb_h = (track.height() * ratio).max(28.0);
            let travel = (track.height() - thumb_h).max(1.0);
            let thumb_top = track.top + (self.scroll_offset_dip / self.max_scroll_dip) * travel;
            self.scrollbar_track = Some(track);
            self.scrollbar_thumb = Some(DipRect::new(
                track.left,
                thumb_top,
                track.right,
                thumb_top + thumb_h,
            ));
        } else {
            self.scrollbar_track = None;
            self.scrollbar_thumb = None;
        }

        let card_w = self.list_viewport.width();
        let mut cursor_y = list_top - self.scroll_offset_dip;
        for idx in 0..self.rows.len() {
            let is_online = self.rows[idx].is_online;
            let card_h = if is_online { 104.0 } else { 64.0 };
            let card_rect =
                DipRect::new(list_left, cursor_y, list_left + card_w, cursor_y + card_h);
            self.rows[idx].card_rect = card_rect;

            let name = self.rows[idx].friendly_name.clone();
            let blocked = self.rows[idx].blocked_by_feedback_guard;
            let enabled = self.rows[idx].enabled;
            let vol = self.rows[idx].volume_percent;
            let muted = self.rows[idx].muted;
            let delay = self.rows[idx].delay_ms;

            if is_online {
                // Enable checkbox
                self.controls.push(ControlNode {
                    id: ControlId::DeviceEnable(idx),
                    rect: DipRect::new(
                        card_rect.left + 12.0,
                        card_rect.top + 11.0,
                        card_rect.left + 32.0,
                        card_rect.top + 31.0,
                    ),
                    role: ControlRole::Checkbox,
                    name: format!("Enable {name}"),
                    enabled: !blocked,
                    checked: enabled && !blocked,
                    range_min: 0.0,
                    range_max: 1.0,
                    range_val: 0.0,
                    range_small: 1.0,
                    range_large: 1.0,
                });

                // Row 2: Volume slider, Mute button, Delay - / bar / +
                let row2_y = card_rect.top + 42.0;
                let vol_left = card_rect.left + 44.0;
                let vol_right = (card_rect.left + card_w * 0.43).max(vol_left + 100.0);
                self.controls.push(ControlNode {
                    id: ControlId::DeviceVolume(idx),
                    rect: DipRect::new(vol_left, row2_y, vol_right, row2_y + 22.0),
                    role: ControlRole::Slider,
                    name: format!("{name} Volume"),
                    enabled: !blocked,
                    checked: false,
                    range_min: 0.0,
                    range_max: MAX_VOLUME_PERCENT as f64,
                    range_val: vol as f64,
                    range_small: 1.0,
                    range_large: 10.0,
                });

                let mute_left = vol_right + 48.0;
                let mute_right = mute_left + 54.0;
                self.controls.push(ControlNode {
                    id: ControlId::DeviceMute(idx),
                    rect: DipRect::new(mute_left, row2_y, mute_right, row2_y + 22.0),
                    role: ControlRole::Button,
                    name: if muted {
                        format!("Mute {name}: ON")
                    } else {
                        format!("Mute {name}: OFF")
                    },
                    enabled: !blocked,
                    checked: muted,
                    range_min: 0.0,
                    range_max: 1.0,
                    range_val: 0.0,
                    range_small: 1.0,
                    range_large: 1.0,
                });

                let delay_minus_left = mute_right + 52.0;
                let delay_minus_right = delay_minus_left + 24.0;
                let delay_plus_right = (card_rect.right - 12.0).max(delay_minus_right + 90.0);
                let delay_plus_left = delay_plus_right - 24.0;
                let delay_bar_left = delay_minus_right + 4.0;
                let delay_bar_right = (delay_plus_left - 4.0).max(delay_bar_left + 40.0);

                self.controls.push(ControlNode {
                    id: ControlId::DeviceDelayMinus(idx),
                    rect: DipRect::new(delay_minus_left, row2_y, delay_minus_right, row2_y + 22.0),
                    role: ControlRole::Button,
                    name: format!("Decrease delay for {name}"),
                    enabled: !blocked,
                    checked: false,
                    range_min: 0.0,
                    range_max: 1.0,
                    range_val: 0.0,
                    range_small: 1.0,
                    range_large: 1.0,
                });
                self.controls.push(ControlNode {
                    id: ControlId::DeviceDelayBar(idx),
                    rect: DipRect::new(delay_bar_left, row2_y, delay_bar_right, row2_y + 22.0),
                    role: ControlRole::Slider,
                    name: format!("{name} Delay Offset (milliseconds)"),
                    enabled: !blocked,
                    checked: false,
                    range_min: 0.0,
                    range_max: MAX_DELAY_MS as f64,
                    range_val: delay as f64,
                    range_small: 1.0,
                    range_large: 10.0,
                });
                self.controls.push(ControlNode {
                    id: ControlId::DeviceDelayPlus(idx),
                    rect: DipRect::new(delay_plus_left, row2_y, delay_plus_right, row2_y + 22.0),
                    role: ControlRole::Button,
                    name: format!("Increase delay for {name}"),
                    enabled: !blocked,
                    checked: false,
                    range_min: 0.0,
                    range_max: 1.0,
                    range_val: 0.0,
                    range_small: 1.0,
                    range_large: 1.0,
                });
            } else {
                self.controls.push(ControlNode {
                    id: ControlId::DeviceRemoveOffline(idx),
                    rect: DipRect::new(
                        card_rect.right - 134.0,
                        card_rect.top + 18.0,
                        card_rect.right - 12.0,
                        card_rect.top + 46.0,
                    ),
                    role: ControlRole::Button,
                    name: format!("Remove offline device {name} from preset"),
                    enabled: true,
                    checked: false,
                    range_min: 0.0,
                    range_max: 1.0,
                    range_val: 0.0,
                    range_small: 1.0,
                    range_large: 1.0,
                });
            }

            cursor_y += card_h + card_gap;
        }

        // Footer settings (h - 42 .. h - 10)
        let footer_y = h - 34.0;
        self.controls.push(ControlNode {
            id: ControlId::StartWithWindows,
            rect: DipRect::new(16.0, footer_y, 260.0, footer_y + 24.0),
            role: ControlRole::Checkbox,
            name: "Start with Windows (--minimized)".to_string(),
            enabled: true,
            checked: self.config.app_settings.start_with_windows,
            range_min: 0.0,
            range_max: 1.0,
            range_val: 0.0,
            range_small: 1.0,
            range_large: 1.0,
        });
        self.controls.push(ControlNode {
            id: ControlId::MinimizeToTrayOnClose,
            rect: DipRect::new(280.0, footer_y, 520.0, footer_y + 24.0),
            role: ControlRole::Checkbox,
            name: "Minimize to tray on close".to_string(),
            enabled: true,
            checked: self.config.app_settings.minimize_to_tray_on_close,
            range_min: 0.0,
            range_max: 1.0,
            range_val: 0.0,
            range_small: 1.0,
            range_large: 1.0,
        });
    }

    pub fn hit_test_control(&self, x_dip: f32, y_dip: f32) -> Option<ControlId> {
        for ctrl in &self.controls {
            let is_device_ctrl = matches!(
                ctrl.id,
                ControlId::DeviceEnable(_)
                    | ControlId::DeviceVolume(_)
                    | ControlId::DeviceMute(_)
                    | ControlId::DeviceDelayMinus(_)
                    | ControlId::DeviceDelayBar(_)
                    | ControlId::DeviceDelayPlus(_)
                    | ControlId::DeviceRemoveOffline(_)
            );
            if is_device_ctrl && !self.list_viewport.contains(x_dip, y_dip) {
                continue;
            }
            if ctrl.rect.contains(x_dip, y_dip) {
                return Some(ctrl.id);
            }
        }
        None
    }

    pub fn move_focus(&mut self, forward: bool) -> Option<ControlId> {
        let enabled_ids: Vec<ControlId> = self
            .controls
            .iter()
            .filter(|c| c.enabled)
            .map(|c| c.id)
            .collect();
        if enabled_ids.is_empty() {
            self.focused = None;
            return None;
        }
        let next = match self
            .focused
            .and_then(|f| enabled_ids.iter().position(|id| *id == f))
        {
            Some(pos) => {
                if forward {
                    enabled_ids[(pos + 1) % enabled_ids.len()]
                } else if pos == 0 {
                    enabled_ids[enabled_ids.len() - 1]
                } else {
                    enabled_ids[pos - 1]
                }
            }
            None => {
                if forward {
                    enabled_ids[0]
                } else {
                    enabled_ids[enabled_ids.len() - 1]
                }
            }
        };
        self.focused = Some(next);
        self.focus_via_keyboard = true;
        self.ensure_control_visible(next);
        Some(next)
    }

    pub fn ensure_control_visible(&mut self, id: ControlId) {
        let row_idx = match id {
            ControlId::DeviceEnable(i)
            | ControlId::DeviceVolume(i)
            | ControlId::DeviceMute(i)
            | ControlId::DeviceDelayMinus(i)
            | ControlId::DeviceDelayBar(i)
            | ControlId::DeviceDelayPlus(i)
            | ControlId::DeviceRemoveOffline(i) => Some(i),
            _ => None,
        };
        let Some(idx) = row_idx else {
            return;
        };
        let Some(row) = self.rows.get(idx) else {
            return;
        };
        if row.card_rect.top < self.list_viewport.top {
            self.scroll_offset_dip =
                (self.scroll_offset_dip - (self.list_viewport.top - row.card_rect.top) - 6.0)
                    .clamp(0.0, self.max_scroll_dip);
            self.relayout();
        } else if row.card_rect.bottom > self.list_viewport.bottom {
            self.scroll_offset_dip =
                (self.scroll_offset_dip + (row.card_rect.bottom - self.list_viewport.bottom) + 6.0)
                    .clamp(0.0, self.max_scroll_dip);
            self.relayout();
        }
    }

    pub fn control_by_id(&self, id: ControlId) -> Option<&ControlNode> {
        self.controls.iter().find(|c| c.id == id)
    }
}
