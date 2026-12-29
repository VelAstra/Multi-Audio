use serde::{Deserialize, Serialize};
use std::fmt;
use std::ops::Deref;
use std::sync::atomic::{AtomicBool, AtomicI16, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::Arc;

pub const MAX_DELAY_MS: u16 = 500;
pub const MAX_VOLUME_PERCENT: u16 = 200;
pub const MIN_DB_X10: i16 = -900;

pub type EndpointId = String;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DeviceTransportKind {
    BuiltInSpeakers,
    WiredHeadphones,
    UsbAudio,
    HdmiDisplayPort,
    BluetoothA2dp,
    BluetoothHfp,
    Other,
}

impl DeviceTransportKind {
    #[inline]
    pub const fn is_bluetooth(self) -> bool {
        matches!(self, Self::BluetoothA2dp | Self::BluetoothHfp)
    }

    #[inline]
    pub const fn baseline_target_fill_ms(self) -> u32 {
        match self {
            Self::BluetoothA2dp | Self::BluetoothHfp => 80,
            _ => 30,
        }
    }

    #[inline]
    pub const fn concurrent_bt_target_fill_ms(self) -> u32 {
        match self {
            Self::BluetoothA2dp | Self::BluetoothHfp => 140,
            _ => 30,
        }
    }

    #[inline]
    pub const fn ring_capacity_ms(self) -> u32 {
        match self {
            Self::BluetoothA2dp | Self::BluetoothHfp => 480,
            _ => 160,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureModeStatus {
    ProcessLoopbackActive { excluded_pid: u32 },
    EndpointLoopbackFallback { captured_endpoint_hash: u64 },
    Error { hresult: i32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SinkRuntimeState {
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

impl SinkRuntimeState {
    #[inline]
    pub const fn pack(self) -> u64 {
        let (tag, payload): (u32, u32) = match self {
            Self::Inactive => (0, 0),
            Self::Starting => (1, 0),
            Self::ActiveStreaming => (2, 0),
            Self::Muted => (3, 0),
            Self::OfflineSaved => (4, 0),
            Self::Reconnecting { attempt } => (5, attempt),
            Self::BlockedByFeedbackGuard => (6, 0),
            Self::HfpQualityWarning => (7, 0),
            Self::DeviceError { hresult } => (8, hresult as u32),
        };
        ((tag as u64) << 32) | (payload as u64)
    }

    #[inline]
    pub const fn unpack(packed: u64) -> Self {
        let tag = (packed >> 32) as u32;
        let payload = (packed & 0xFFFF_FFFF) as u32;
        match tag {
            0 => Self::Inactive,
            1 => Self::Starting,
            2 => Self::ActiveStreaming,
            3 => Self::Muted,
            4 => Self::OfflineSaved,
            5 => Self::Reconnecting { attempt: payload },
            6 => Self::BlockedByFeedbackGuard,
            7 => Self::HfpQualityWarning,
            8 => Self::DeviceError {
                hresult: payload as i32,
            },
            _ => Self::Inactive,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SinkConfig {
    pub endpoint_id: EndpointId,
    pub display_name: String,
    pub enabled: bool,
    pub volume_percent: u16,
    pub muted: bool,
    pub delay_ms: u16,
}

impl SinkConfig {
    pub fn clamped(mut self) -> Self {
        self.volume_percent = self.volume_percent.min(MAX_VOLUME_PERCENT);
        self.delay_ms = self.delay_ms.min(MAX_DELAY_MS);
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RoutingProfile {
    pub id: String,
    pub name: String,
    pub sinks: Vec<SinkConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AppSettings {
    pub start_with_windows: bool,
    pub minimize_to_tray_on_close: bool,
    pub start_minimized: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            start_with_windows: false,
            minimize_to_tray_on_close: true,
            start_minimized: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AppConfig {
    pub schema_version: u32,
    pub master_muted: bool,
    pub active_profile_id: String,
    pub app_settings: AppSettings,
    pub profiles: Vec<RoutingProfile>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            schema_version: 1,
            master_muted: false,
            active_profile_id: "default".to_string(),
            app_settings: AppSettings::default(),
            profiles: vec![RoutingProfile {
                id: "default".to_string(),
                name: "Default".to_string(),
                sinks: Vec::new(),
            }],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceDescriptor {
    pub endpoint_id: EndpointId,
    pub friendly_name: String,
    pub transport: DeviceTransportKind,
    pub sample_rate_hz: u32,
    pub channels: u16,
    pub is_default_render: bool,
    pub is_online: bool,
    pub blocked_by_feedback_guard: bool,
    pub telemetry: Option<SinkTelemetryHandle>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineCommand {
    SetMasterMute(bool),
    SetSinkEnabled {
        endpoint_id: EndpointId,
        enabled: bool,
    },
    SetSinkVolume {
        endpoint_id: EndpointId,
        volume_percent: u16,
    },
    SetSinkMuted {
        endpoint_id: EndpointId,
        muted: bool,
    },
    SetSinkDelayMs {
        endpoint_id: EndpointId,
        delay_ms: u16,
    },
    ApplyProfile(RoutingProfile),
    RefreshDevices,
    RetryCapture,
    Shutdown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineEvent {
    DevicesSnapshot {
        capture_mode: CaptureModeStatus,
        master_muted: bool,
        devices: Vec<DeviceDescriptor>,
    },
    SinkStateChanged {
        endpoint_id: EndpointId,
        state: SinkRuntimeState,
        telemetry: Option<SinkTelemetryHandle>,
    },
    CaptureHealthChanged(CaptureModeStatus),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SinkTelemetrySnapshot {
    pub rms_db_x10: i16,
    pub peak_db_x10: i16,
    pub drift_ppm_x10: i16,
    pub buffer_fill_pct: u8,
    pub underruns: u32,
    pub overruns: u32,
    pub state: SinkRuntimeState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MasterTelemetrySnapshot {
    pub rms_db_x10: i16,
    pub peak_db_x10: i16,
    pub master_muted: bool,
    pub src_sample_rate_hz: u32,
}

#[repr(align(64))]
pub struct AtomicSinkTelemetry {
    pub state_packed: AtomicU64,
    pub rms_db_x10: AtomicI16,
    pub peak_db_x10: AtomicI16,
    pub drift_ppm_x10: AtomicI16,
    pub buffer_fill_pct: AtomicU8,
    pub underruns: AtomicU32,
    pub overruns: AtomicU32,
    pub volume_percent_bits: AtomicU32,
    pub muted: AtomicBool,
    pub delay_ms: AtomicU32,
    pub target_fill_frames: AtomicU32,
}

impl AtomicSinkTelemetry {
    pub fn new_inactive() -> Self {
        Self {
            state_packed: AtomicU64::new(SinkRuntimeState::Inactive.pack()),
            rms_db_x10: AtomicI16::new(MIN_DB_X10),
            peak_db_x10: AtomicI16::new(MIN_DB_X10),
            drift_ppm_x10: AtomicI16::new(0),
            buffer_fill_pct: AtomicU8::new(0),
            underruns: AtomicU32::new(0),
            overruns: AtomicU32::new(0),
            volume_percent_bits: AtomicU32::new(100.0_f32.to_bits()),
            muted: AtomicBool::new(false),
            delay_ms: AtomicU32::new(0),
            target_fill_frames: AtomicU32::new(1440),
        }
    }

    #[inline]
    pub fn set_state(&self, state: SinkRuntimeState) {
        self.state_packed.store(state.pack(), Ordering::Release);
    }

    #[inline]
    pub fn state(&self) -> SinkRuntimeState {
        SinkRuntimeState::unpack(self.state_packed.load(Ordering::Acquire))
    }

    #[inline]
    pub fn store_params(&self, volume_percent: u16, muted: bool, delay_ms: u16) {
        let clamped_vol = volume_percent.min(MAX_VOLUME_PERCENT) as f32;
        let clamped_delay = u32::from(delay_ms.min(MAX_DELAY_MS));
        self.volume_percent_bits
            .store(clamped_vol.to_bits(), Ordering::Relaxed);
        self.muted.store(muted, Ordering::Relaxed);
        self.delay_ms.store(clamped_delay, Ordering::Relaxed);
    }

    #[inline]
    pub fn store_target_fill_frames(&self, target_fill_frames: u32) {
        self.target_fill_frames
            .store(target_fill_frames, Ordering::Relaxed);
    }

    #[inline]
    pub fn load_volume_linear(&self) -> f32 {
        let raw = f32::from_bits(self.volume_percent_bits.load(Ordering::Relaxed));
        let pct = if raw.is_finite() {
            raw.clamp(0.0, MAX_VOLUME_PERCENT as f32)
        } else {
            100.0
        };
        pct * 0.01
    }

    #[inline]
    pub fn load_snapshot(&self) -> SinkTelemetrySnapshot {
        SinkTelemetrySnapshot {
            rms_db_x10: self.rms_db_x10.load(Ordering::Relaxed),
            peak_db_x10: self.peak_db_x10.load(Ordering::Relaxed),
            drift_ppm_x10: self.drift_ppm_x10.load(Ordering::Relaxed),
            buffer_fill_pct: self.buffer_fill_pct.load(Ordering::Relaxed),
            underruns: self.underruns.load(Ordering::Relaxed),
            overruns: self.overruns.load(Ordering::Relaxed),
            state: self.state(),
        }
    }

    #[inline]
    pub fn reset_metrics(&self) {
        self.rms_db_x10.store(MIN_DB_X10, Ordering::Relaxed);
        self.peak_db_x10.store(MIN_DB_X10, Ordering::Relaxed);
        self.drift_ppm_x10.store(0, Ordering::Relaxed);
        self.buffer_fill_pct.store(0, Ordering::Relaxed);
        self.underruns.store(0, Ordering::Relaxed);
        self.overruns.store(0, Ordering::Relaxed);
    }
}

impl Default for AtomicSinkTelemetry {
    fn default() -> Self {
        Self::new_inactive()
    }
}

pub struct AtomicMasterTelemetry {
    pub rms_db_x10: AtomicI16,
    pub peak_db_x10: AtomicI16,
    pub master_muted: AtomicBool,
    pub src_sample_rate_hz: AtomicU32,
}

impl AtomicMasterTelemetry {
    pub fn new(src_sample_rate_hz: u32) -> Self {
        Self {
            rms_db_x10: AtomicI16::new(MIN_DB_X10),
            peak_db_x10: AtomicI16::new(MIN_DB_X10),
            master_muted: AtomicBool::new(false),
            src_sample_rate_hz: AtomicU32::new(src_sample_rate_hz.max(8_000)),
        }
    }

    #[inline]
    pub fn load_snapshot(&self) -> MasterTelemetrySnapshot {
        MasterTelemetrySnapshot {
            rms_db_x10: self.rms_db_x10.load(Ordering::Relaxed),
            peak_db_x10: self.peak_db_x10.load(Ordering::Relaxed),
            master_muted: self.master_muted.load(Ordering::Relaxed),
            src_sample_rate_hz: self.src_sample_rate_hz.load(Ordering::Relaxed),
        }
    }
}

impl Default for AtomicMasterTelemetry {
    fn default() -> Self {
        Self::new(48_000)
    }
}

#[derive(Clone)]
pub struct SinkTelemetryHandle(Arc<AtomicSinkTelemetry>);

impl SinkTelemetryHandle {
    pub fn new_inactive() -> Self {
        Self(Arc::new(AtomicSinkTelemetry::new_inactive()))
    }

    pub fn from_arc(inner: Arc<AtomicSinkTelemetry>) -> Self {
        Self(inner)
    }

    #[inline]
    pub fn as_arc(&self) -> &Arc<AtomicSinkTelemetry> {
        &self.0
    }
}

impl Deref for SinkTelemetryHandle {
    type Target = AtomicSinkTelemetry;

    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl PartialEq for SinkTelemetryHandle {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for SinkTelemetryHandle {}

impl fmt::Debug for SinkTelemetryHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SinkTelemetryHandle")
            .field("ptr", &Arc::as_ptr(&self.0))
            .field("state", &self.0.state())
            .finish()
    }
}

pub struct SharedTelemetryTable {
    pub master: AtomicMasterTelemetry,
}

impl SharedTelemetryTable {
    pub fn new(src_sample_rate_hz: u32) -> Self {
        Self {
            master: AtomicMasterTelemetry::new(src_sample_rate_hz),
        }
    }
}

impl Default for SharedTelemetryTable {
    fn default() -> Self {
        Self::new(48_000)
    }
}
