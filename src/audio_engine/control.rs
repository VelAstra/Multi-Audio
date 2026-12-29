use crate::audio_engine::capture::{
    spawn_capture_thread, CaptureExitReport, CaptureSpawnError, CaptureThreadHandle,
};
use crate::audio_engine::com::{ComMtaGuard, WinEvent};
use crate::audio_engine::discovery::{
    create_device_enumerator, enumerate_render_devices, DiscoveredDevice,
};
use crate::audio_engine::hotplug::{HotPlugEvent, HotPlugRegistration};
use crate::audio_engine::render::{
    spawn_render_thread, RenderExitReason, RenderExitReport, RenderThreadHandle, RenderThreadLaunch,
};
use crate::audio_engine::EngineError;
use crate::core::guard::validate_sink_activation;
use crate::core::pipeline::{CaptureControlCmd, CaptureFanOut, SinkSlotProducer};
use crate::core::types::{
    AppConfig, CaptureModeStatus, DeviceDescriptor, DeviceTransportKind, EndpointId, EngineCommand,
    EngineEvent, RoutingProfile, SharedTelemetryTable, SinkConfig, SinkRuntimeState,
    SinkTelemetryHandle, MAX_DELAY_MS, MAX_VOLUME_PERCENT,
};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use windows::Win32::Media::Audio::{eConsole, eRender, IMMDeviceEnumerator, DEVICE_STATE_ACTIVE};
use windows::Win32::System::Threading::WaitForSingleObject;

const CONTROL_IDLE_WAIT_MS: u32 = 250;
const RECONNECT_MAX_BACKOFF_SECS: u32 = 8;
const FANOUT_RING_CAP: usize = 256;

#[inline]
fn normalize_id(id: &str) -> String {
    id.to_ascii_lowercase()
}

struct ActiveSink {
    endpoint_id: EndpointId,
    slot_id: u64,
    telemetry: SinkTelemetryHandle,
    transport: DeviceTransportKind,
    handle: RenderThreadHandle,
}

#[derive(Debug, Clone)]
struct ReconnectEntry {
    endpoint_id: EndpointId,
    attempt: u32,
    next_retry_at: Instant,
}

struct ControlState {
    enumerator: IMMDeviceEnumerator,
    telemetry: Arc<SharedTelemetryTable>,
    event_tx: SyncSender<EngineEvent>,
    cmd_rx: Receiver<EngineCommand>,
    hotplug_rx: Receiver<HotPlugEvent>,
    render_exit_rx: Receiver<RenderExitReport>,
    render_exit_tx: Sender<RenderExitReport>,
    capture_exit_rx: Receiver<CaptureExitReport>,
    capture_exit_tx: SyncSender<CaptureExitReport>,
    wake_event: Arc<WinEvent>,
    shutdown_flag: Arc<AtomicBool>,

    fanout_cmd_tx: rtrb::Producer<CaptureControlCmd>,
    pending_fanout_cmds: VecDeque<CaptureControlCmd>,
    retired_rx: rtrb::Consumer<SinkSlotProducer>,

    capture_handle: Option<CaptureThreadHandle>,
    idle_fanout: Option<CaptureFanOut>,
    capture_mode: CaptureModeStatus,
    captured_endpoint_id: Option<String>,
    src_sample_rate_hz: u32,

    next_slot_id: u64,
    active_sinks: HashMap<String, ActiveSink>,
    desired_sinks: HashMap<String, SinkConfig>,
    online_devices: HashMap<String, DiscoveredDevice>,
    online_order: Vec<String>,
    reconnect_queue: HashMap<String, ReconnectEntry>,

    master_muted: bool,
    pending_refresh: bool,
    last_capture_retry_at: Option<Instant>,
    capture_retry_attempt: u32,
}

pub struct ControlSpawnResult {
    pub wake_event: Arc<WinEvent>,
    pub join_handle: JoinHandle<()>,
}

pub fn spawn_control_thread(
    initial_config: AppConfig,
    telemetry: Arc<SharedTelemetryTable>,
    cmd_rx: Receiver<EngineCommand>,
    event_tx: SyncSender<EngineEvent>,
    shutdown_flag: Arc<AtomicBool>,
) -> Result<ControlSpawnResult, EngineError> {
    let wake_event = Arc::new(
        WinEvent::new(true, false).map_err(|e| EngineError::EventCreationFailed(e.code().0))?,
    );
    let wake_clone = Arc::clone(&wake_event);

    let join_handle = thread::Builder::new()
        .name("multi-audio-control".to_string())
        .spawn(move || {
            control_thread_main(
                initial_config,
                telemetry,
                cmd_rx,
                event_tx,
                wake_clone,
                shutdown_flag,
            );
        })
        .map_err(|e| EngineError::ThreadSpawnFailed(e.to_string()))?;

    Ok(ControlSpawnResult {
        wake_event,
        join_handle,
    })
}

fn emit_init_failure(event_tx: &SyncSender<EngineEvent>, master_muted: bool, hresult: i32) {
    let mode = CaptureModeStatus::Error { hresult };
    let _ = event_tx.try_send(EngineEvent::CaptureHealthChanged(mode));
    let _ = event_tx.try_send(EngineEvent::DevicesSnapshot {
        capture_mode: mode,
        master_muted,
        devices: Vec::new(),
    });
}

fn control_thread_main(
    initial_config: AppConfig,
    telemetry: Arc<SharedTelemetryTable>,
    cmd_rx: Receiver<EngineCommand>,
    event_tx: SyncSender<EngineEvent>,
    wake_event: Arc<WinEvent>,
    shutdown_flag: Arc<AtomicBool>,
) {
    if shutdown_flag.load(Ordering::Acquire) {
        return;
    }

    let _com = match ComMtaGuard::init() {
        Ok(g) => g,
        Err(err) => {
            emit_init_failure(&event_tx, initial_config.master_muted, err.code().0);
            return;
        }
    };

    let enumerator = match create_device_enumerator() {
        Ok(e) => e,
        Err(err) => {
            emit_init_failure(&event_tx, initial_config.master_muted, err.code().0);
            return;
        }
    };

    let (hotplug_tx, hotplug_rx) = mpsc::sync_channel::<HotPlugEvent>(1024);
    let _hotplug_reg = match HotPlugRegistration::register(
        enumerator.clone(),
        hotplug_tx,
        Arc::clone(&wake_event),
    ) {
        Ok(reg) => reg,
        Err(err) => {
            emit_init_failure(&event_tx, initial_config.master_muted, err.code().0);
            return;
        }
    };

    let (fanout_cmd_tx, fanout_cmd_rx) =
        rtrb::RingBuffer::<CaptureControlCmd>::new(FANOUT_RING_CAP);
    let (retired_tx, retired_rx) = rtrb::RingBuffer::<SinkSlotProducer>::new(FANOUT_RING_CAP);
    let initial_fanout = CaptureFanOut::new(fanout_cmd_rx, retired_tx, 48_000);

    let (render_exit_tx, render_exit_rx) = mpsc::channel::<RenderExitReport>();
    let (capture_exit_tx, capture_exit_rx) = mpsc::sync_channel::<CaptureExitReport>(8);

    telemetry
        .master
        .master_muted
        .store(initial_config.master_muted, Ordering::Relaxed);

    let mut state = ControlState {
        enumerator,
        telemetry,
        event_tx,
        cmd_rx,
        hotplug_rx,
        render_exit_rx,
        render_exit_tx,
        capture_exit_rx,
        capture_exit_tx,
        wake_event,
        shutdown_flag,
        fanout_cmd_tx,
        pending_fanout_cmds: VecDeque::new(),
        retired_rx,
        capture_handle: None,
        idle_fanout: Some(initial_fanout),
        capture_mode: CaptureModeStatus::Error { hresult: 0 },
        captured_endpoint_id: None,
        src_sample_rate_hz: 48_000,
        next_slot_id: 1,
        active_sinks: HashMap::new(),
        desired_sinks: HashMap::new(),
        online_devices: HashMap::new(),
        online_order: Vec::new(),
        reconnect_queue: HashMap::new(),
        master_muted: initial_config.master_muted,
        pending_refresh: false,
        last_capture_retry_at: None,
        capture_retry_attempt: 0,
    };

    if !state.shutdown_flag.load(Ordering::Acquire) {
        state.start_capture();
        if !state.shutdown_flag.load(Ordering::Acquire) {
            state.refresh_devices_internal(true);

            if let Some(active_profile) = initial_config
                .profiles
                .iter()
                .find(|p| p.id == initial_config.active_profile_id)
                .or_else(|| initial_config.profiles.first())
            {
                state.apply_profile(active_profile.clone(), true);
            }
        }
    }

    // Main MTA control loop.
    loop {
        state.reclaim_retired_producers();
        state.flush_fanout_cmds();

        // Reset manual-reset event BEFORE draining queues to avoid missed wakeups.
        state.wake_event.reset();

        if state.shutdown_flag.load(Ordering::Acquire) {
            break;
        }

        if state.drain_commands() {
            break;
        }
        state.drain_capture_exits();
        state.drain_render_exits();
        state.drain_hotplug_events();

        if state.pending_refresh {
            state.pending_refresh = false;
            state.refresh_devices_internal(true);
        }

        state.process_reconnect_timers();
        state.flush_fanout_cmds();
        state.reclaim_retired_producers();

        let wait_ms = state.compute_next_wait_ms();
        if !state.shutdown_flag.load(Ordering::Acquire) {
            unsafe {
                let _ = WaitForSingleObject(state.wake_event.raw(), wait_ms);
            }
        }
    }

    state.shutdown_all();
}

impl ControlState {
    fn emit_event(&self, event: EngineEvent) {
        let _ = self.event_tx.try_send(event);
    }

    fn reclaim_retired_producers(&mut self) {
        while let Ok(retired) = self.retired_rx.pop() {
            drop(retired);
        }
    }

    fn flush_fanout_cmds(&mut self) {
        while let Some(cmd) = self.pending_fanout_cmds.pop_front() {
            if let Err(rtrb::PushError::Full(cmd)) = self.fanout_cmd_tx.push(cmd) {
                self.pending_fanout_cmds.push_front(cmd);
                break;
            }
        }
    }

    fn enqueue_fanout_cmd(&mut self, cmd: CaptureControlCmd) {
        self.flush_fanout_cmds();
        if self.pending_fanout_cmds.is_empty() {
            if let Err(rtrb::PushError::Full(cmd)) = self.fanout_cmd_tx.push(cmd) {
                self.pending_fanout_cmds.push_back(cmd);
            }
        } else {
            self.pending_fanout_cmds.push_back(cmd);
        }
    }

    fn start_capture(&mut self) {
        if self.capture_handle.is_some() {
            return;
        }
        let Some(fanout) = self.idle_fanout.take() else {
            return;
        };

        match spawn_capture_thread(
            fanout,
            Arc::clone(&self.telemetry),
            self.capture_exit_tx.clone(),
            Arc::clone(&self.wake_event),
        ) {
            Ok((handle, info)) => {
                self.capture_handle = Some(handle);
                self.capture_mode = info.mode;
                self.captured_endpoint_id = info.captured_endpoint_id;
                self.capture_retry_attempt = 0;
                self.last_capture_retry_at = None;
                self.update_source_sample_rate(info.sample_rate_hz);
                self.emit_event(EngineEvent::CaptureHealthChanged(self.capture_mode));
                self.enforce_feedback_guard_on_active_sinks();
            }
            Err(err_box) => {
                let CaptureSpawnError { fanout, hresult } = *err_box;
                if let Some(returned_fanout) = fanout {
                    self.idle_fanout = Some(returned_fanout);
                } else {
                    self.pending_fanout_cmds.clear();
                    let (fanout_cmd_tx, fanout_cmd_rx) =
                        rtrb::RingBuffer::<CaptureControlCmd>::new(FANOUT_RING_CAP);
                    let (retired_tx, retired_rx) =
                        rtrb::RingBuffer::<SinkSlotProducer>::new(FANOUT_RING_CAP);
                    self.fanout_cmd_tx = fanout_cmd_tx;
                    self.retired_rx = retired_rx;
                    self.idle_fanout = Some(CaptureFanOut::new(
                        fanout_cmd_rx,
                        retired_tx,
                        self.src_sample_rate_hz,
                    ));
                }
                self.capture_mode = CaptureModeStatus::Error { hresult };
                self.captured_endpoint_id = None;
                self.capture_retry_attempt = self.capture_retry_attempt.saturating_add(1);
                self.last_capture_retry_at = Some(Instant::now());
                self.emit_event(EngineEvent::CaptureHealthChanged(self.capture_mode));
            }
        }
    }

    fn stop_capture_and_reclaim_fanout(&mut self) {
        if let Some(handle) = self.capture_handle.take() {
            handle.join();
            while let Ok(report) = self.capture_exit_rx.try_recv() {
                match report {
                    CaptureExitReport::Stopped { fanout }
                    | CaptureExitReport::Failed { fanout, .. } => {
                        self.idle_fanout = Some(fanout);
                    }
                }
            }
        }
    }

    fn retry_capture(&mut self) {
        self.stop_capture_and_reclaim_fanout();
        self.start_capture();
        self.refresh_devices_internal(true);
    }

    fn update_source_sample_rate(&mut self, new_hz: u32) {
        let rate = new_hz.max(8_000);
        let rate_changed = rate != self.src_sample_rate_hz;
        if rate_changed {
            self.src_sample_rate_hz = rate;
        }
        self.telemetry
            .master
            .src_sample_rate_hz
            .store(rate, Ordering::Relaxed);
        self.enqueue_fanout_cmd(CaptureControlCmd::UpdateSourceSampleRate(rate));

        if rate_changed && !self.active_sinks.is_empty() {
            // Retire and re-activate all active sinks off-thread so SPSC ring buffers
            // are freshly pre-allocated for the new capture sample rate.
            let old_sinks: Vec<(String, ActiveSink)> = self.active_sinks.drain().collect();
            for (_, active) in &old_sinks {
                active.handle.request_stop();
                self.enqueue_fanout_cmd(CaptureControlCmd::RetireSink {
                    slot_id: active.slot_id,
                });
            }
            let mut reactivate = Vec::with_capacity(old_sinks.len());
            let mut retired_telemetry = Vec::with_capacity(old_sinks.len());
            for (key, active) in old_sinks {
                active.handle.join();
                active.telemetry.set_state(SinkRuntimeState::Inactive);
                active.telemetry.reset_metrics();
                retired_telemetry.push(active.telemetry);
                reactivate.push((key, active.endpoint_id));
            }
            self.flush_fanout_cmds();
            self.reclaim_retired_producers();
            drop(retired_telemetry);

            for (key, endpoint_id) in reactivate {
                if !self.try_activate_sink(&key)
                    && !self.online_devices.contains_key(&key)
                    && validate_sink_activation(
                        self.capture_mode,
                        &endpoint_id,
                        self.captured_endpoint_id.as_deref(),
                    )
                    .is_ok()
                {
                    self.emit_event(EngineEvent::SinkStateChanged {
                        endpoint_id,
                        state: SinkRuntimeState::OfflineSaved,
                        telemetry: None,
                    });
                }
            }
        }

        self.recompute_all_target_fills();
    }

    fn enforce_feedback_guard_on_active_sinks(&mut self) {
        let blocked_keys: Vec<String> = self
            .active_sinks
            .iter()
            .filter_map(|(key, active)| {
                if validate_sink_activation(
                    self.capture_mode,
                    &active.endpoint_id,
                    self.captured_endpoint_id.as_deref(),
                )
                .is_err()
                {
                    Some(key.clone())
                } else {
                    None
                }
            })
            .collect();

        for key in blocked_keys {
            if let Some(active) = self.active_sinks.remove(&key) {
                self.enqueue_fanout_cmd(CaptureControlCmd::RetireSink {
                    slot_id: active.slot_id,
                });
                active.handle.join();
                self.flush_fanout_cmds();
                self.reclaim_retired_producers();
                active.telemetry.set_state(SinkRuntimeState::Inactive);
                active.telemetry.reset_metrics();
                drop(active.telemetry);
                self.emit_event(EngineEvent::SinkStateChanged {
                    endpoint_id: active.endpoint_id,
                    state: SinkRuntimeState::BlockedByFeedbackGuard,
                    telemetry: None,
                });
            }
        }
        self.recompute_all_target_fills();
    }

    fn recompute_all_target_fills(&self) {
        let active_bt_count = self
            .active_sinks
            .values()
            .filter(|s| s.transport.is_bluetooth())
            .count();

        let sr = u64::from(self.src_sample_rate_hz.max(8_000));
        for active in self.active_sinks.values() {
            let fill_ms = if active_bt_count >= 2 && active.transport.is_bluetooth() {
                active.transport.concurrent_bt_target_fill_ms()
            } else {
                active.transport.baseline_target_fill_ms()
            };
            let fill_frames = ((u64::from(fill_ms) * sr) / 1000).max(64) as u32;
            active.telemetry.store_target_fill_frames(fill_frames);
        }
    }

    fn refresh_devices_internal(&mut self, emit_snapshot: bool) {
        let Ok(list) = enumerate_render_devices(
            &self.enumerator,
            self.capture_mode,
            self.captured_endpoint_id.as_deref(),
        ) else {
            return;
        };

        self.online_devices.clear();
        self.online_order.clear();
        for item in list {
            let key = normalize_id(&item.descriptor.endpoint_id);
            self.online_order.push(key.clone());
            self.online_devices.insert(key, item);
        }

        // Reconcile enabled desired sinks that came back online.
        let keys_to_try: Vec<String> = self
            .desired_sinks
            .iter()
            .filter(|(k, cfg)| {
                cfg.enabled
                    && !self.active_sinks.contains_key(*k)
                    && self.online_devices.contains_key(*k)
                    && !self.reconnect_queue.contains_key(*k)
            })
            .map(|(k, _)| k.clone())
            .collect();

        for key in keys_to_try {
            let _ = self.try_activate_sink(&key);
        }

        // Emit OfflineSaved state for desired sinks not currently present.
        let offline_keys: Vec<(String, EndpointId)> = self
            .desired_sinks
            .iter()
            .filter(|(k, cfg)| {
                cfg.enabled
                    && !self.online_devices.contains_key(*k)
                    && !self.active_sinks.contains_key(*k)
                    && !self.reconnect_queue.contains_key(*k)
            })
            .map(|(k, cfg)| (k.clone(), cfg.endpoint_id.clone()))
            .collect();
        for (_k, endpoint_id) in offline_keys {
            self.emit_event(EngineEvent::SinkStateChanged {
                endpoint_id,
                state: SinkRuntimeState::OfflineSaved,
                telemetry: None,
            });
        }

        if emit_snapshot {
            self.emit_devices_snapshot();
        }
    }

    fn emit_devices_snapshot(&self) {
        let mut devices: Vec<DeviceDescriptor> = Vec::with_capacity(self.online_order.len());
        for key in &self.online_order {
            if let Some(dev) = self.online_devices.get(key) {
                let mut desc = dev.descriptor.clone();
                desc.telemetry = self.active_sinks.get(key).map(|a| a.telemetry.clone());
                desc.blocked_by_feedback_guard = validate_sink_activation(
                    self.capture_mode,
                    &desc.endpoint_id,
                    self.captured_endpoint_id.as_deref(),
                )
                .is_err();
                devices.push(desc);
            }
        }

        // Preserve offline saved profile sinks so UI renders OfflineSaved cards without losing presets.
        for (key, cfg) in &self.desired_sinks {
            if !self.online_devices.contains_key(key) {
                devices.push(DeviceDescriptor {
                    endpoint_id: cfg.endpoint_id.clone(),
                    friendly_name: cfg.display_name.clone(),
                    transport: DeviceTransportKind::Other,
                    sample_rate_hz: 48_000,
                    channels: 2,
                    is_default_render: false,
                    is_online: false,
                    blocked_by_feedback_guard: false,
                    telemetry: None,
                });
            }
        }

        self.emit_event(EngineEvent::DevicesSnapshot {
            capture_mode: self.capture_mode,
            master_muted: self.master_muted,
            devices,
        });
    }

    fn try_activate_sink(&mut self, key: &str) -> bool {
        if self.active_sinks.contains_key(key) {
            return true;
        }
        let Some(discovered) = self.online_devices.get(key).cloned() else {
            return false;
        };
        let endpoint_id = discovered.descriptor.endpoint_id.clone();

        if validate_sink_activation(
            self.capture_mode,
            &endpoint_id,
            self.captured_endpoint_id.as_deref(),
        )
        .is_err()
        {
            self.reconnect_queue.remove(key);
            self.emit_event(EngineEvent::SinkStateChanged {
                endpoint_id,
                state: SinkRuntimeState::BlockedByFeedbackGuard,
                telemetry: None,
            });
            return false;
        }

        let cfg = self.desired_sinks.get(key).cloned().unwrap_or(SinkConfig {
            endpoint_id: endpoint_id.clone(),
            display_name: discovered.descriptor.friendly_name.clone(),
            enabled: true,
            volume_percent: 100,
            muted: false,
            delay_ms: 0,
        });

        let transport = discovered.descriptor.transport;
        let sr = u64::from(self.src_sample_rate_hz.max(8_000));

        // Pre-allocate full Bluetooth capacity (480 ms) up front so connecting a 2nd BT device
        // never reallocates or glitches an active 1st BT ring buffer.
        let cap_ms = transport.ring_capacity_ms();
        let ring_capacity = ((u64::from(cap_ms) * sr).div_ceil(1000) as usize).max(2048);
        let (producer, consumer) = rtrb::RingBuffer::<[f32; 2]>::new(ring_capacity);

        let active_bt_after = self
            .active_sinks
            .values()
            .filter(|s| s.transport.is_bluetooth())
            .count()
            + usize::from(transport.is_bluetooth());

        let fill_ms = if active_bt_after >= 2 && transport.is_bluetooth() {
            transport.concurrent_bt_target_fill_ms()
        } else {
            transport.baseline_target_fill_ms()
        };
        let target_fill_frames = ((u64::from(fill_ms) * sr) / 1000).max(64) as usize;

        let telemetry = SinkTelemetryHandle::new_inactive();
        telemetry.store_params(cfg.volume_percent, cfg.muted, cfg.delay_ms);
        telemetry.store_target_fill_frames(target_fill_frames as u32);
        telemetry.set_state(SinkRuntimeState::Starting);

        let slot_id = self.next_slot_id;
        self.next_slot_id = self.next_slot_id.wrapping_add(1).max(1);

        let slot_producer = SinkSlotProducer::new(slot_id, telemetry.clone(), producer);
        self.enqueue_fanout_cmd(CaptureControlCmd::AddSink(slot_producer));

        let launch = RenderThreadLaunch {
            slot_id,
            sink_telemetry: telemetry.clone(),
            endpoint_id: endpoint_id.clone(),
            transport,
            src_sample_rate_hz: self.src_sample_rate_hz,
            target_fill_frames,
            initially_muted: cfg.muted,
            consumer,
            telemetry: Arc::clone(&self.telemetry),
            exit_tx: self.render_exit_tx.clone(),
            control_wake_event: Arc::clone(&self.wake_event),
        };

        match spawn_render_thread(launch) {
            Ok(handle) => {
                self.reconnect_queue.remove(key);
                self.active_sinks.insert(
                    key.to_string(),
                    ActiveSink {
                        endpoint_id: endpoint_id.clone(),
                        slot_id,
                        telemetry: telemetry.clone(),
                        transport,
                        handle,
                    },
                );
                self.recompute_all_target_fills();
                let state = if cfg.muted {
                    SinkRuntimeState::Muted
                } else if transport == DeviceTransportKind::BluetoothHfp {
                    SinkRuntimeState::HfpQualityWarning
                } else {
                    SinkRuntimeState::ActiveStreaming
                };
                self.emit_event(EngineEvent::SinkStateChanged {
                    endpoint_id,
                    state,
                    telemetry: Some(telemetry),
                });
                true
            }
            Err(err) => {
                self.enqueue_fanout_cmd(CaptureControlCmd::RetireSink { slot_id });
                self.flush_fanout_cmds();
                self.reclaim_retired_producers();
                telemetry.set_state(SinkRuntimeState::Inactive);
                telemetry.reset_metrics();
                drop(telemetry);
                self.emit_event(EngineEvent::SinkStateChanged {
                    endpoint_id,
                    state: SinkRuntimeState::DeviceError {
                        hresult: err.code().0,
                    },
                    telemetry: None,
                });
                false
            }
        }
    }

    fn deactivate_sink(&mut self, key: &str, final_state: SinkRuntimeState) {
        self.reconnect_queue.remove(key);
        if let Some(active) = self.active_sinks.remove(key) {
            self.enqueue_fanout_cmd(CaptureControlCmd::RetireSink {
                slot_id: active.slot_id,
            });
            active.handle.join();
            self.flush_fanout_cmds();
            self.reclaim_retired_producers();
            active.telemetry.set_state(SinkRuntimeState::Inactive);
            active.telemetry.reset_metrics();
            drop(active.telemetry);
            self.recompute_all_target_fills();
            self.emit_event(EngineEvent::SinkStateChanged {
                endpoint_id: active.endpoint_id,
                state: final_state,
                telemetry: None,
            });
        }
    }

    fn apply_profile(&mut self, profile: RoutingProfile, emit_snapshot: bool) {
        let mut new_desired: HashMap<String, SinkConfig> = HashMap::new();
        for sink in profile.sinks {
            let clamped = sink.clamped();
            new_desired.insert(normalize_id(&clamped.endpoint_id), clamped);
        }

        // Deactivate sinks that are no longer in profile or are disabled.
        let to_deactivate: Vec<String> = self
            .active_sinks
            .keys()
            .filter(|k| !matches!(new_desired.get(*k), Some(cfg) if cfg.enabled))
            .cloned()
            .collect();
        for key in to_deactivate {
            self.deactivate_sink(&key, SinkRuntimeState::Inactive);
        }

        self.desired_sinks = new_desired;

        // Update params on kept active sinks.
        for (key, active) in &self.active_sinks {
            if let Some(cfg) = self.desired_sinks.get(key) {
                active
                    .telemetry
                    .store_params(cfg.volume_percent, cfg.muted, cfg.delay_ms);
                let new_state = if cfg.muted {
                    SinkRuntimeState::Muted
                } else if active.transport == DeviceTransportKind::BluetoothHfp {
                    SinkRuntimeState::HfpQualityWarning
                } else {
                    SinkRuntimeState::ActiveStreaming
                };
                active.telemetry.set_state(new_state);
                self.emit_event(EngineEvent::SinkStateChanged {
                    endpoint_id: active.endpoint_id.clone(),
                    state: new_state,
                    telemetry: Some(active.telemetry.clone()),
                });
            }
        }

        // Activate newly enabled online sinks; mark offline saved ones.
        let keys: Vec<String> = self
            .desired_sinks
            .iter()
            .filter(|(_, cfg)| cfg.enabled)
            .map(|(k, _)| k.clone())
            .collect();

        for key in keys {
            if self.active_sinks.contains_key(&key) {
                continue;
            }
            if self.online_devices.contains_key(&key) {
                let _ = self.try_activate_sink(&key);
            } else if let Some(cfg) = self.desired_sinks.get(&key) {
                self.emit_event(EngineEvent::SinkStateChanged {
                    endpoint_id: cfg.endpoint_id.clone(),
                    state: SinkRuntimeState::OfflineSaved,
                    telemetry: None,
                });
            }
        }

        if emit_snapshot {
            self.emit_devices_snapshot();
        }
    }

    fn drain_commands(&mut self) -> bool {
        while let Ok(cmd) = self.cmd_rx.try_recv() {
            match cmd {
                EngineCommand::SetMasterMute(muted) => {
                    self.master_muted = muted;
                    self.telemetry
                        .master
                        .master_muted
                        .store(muted, Ordering::Relaxed);
                    self.emit_devices_snapshot();
                }
                EngineCommand::SetSinkEnabled {
                    endpoint_id,
                    enabled,
                } => {
                    let key = normalize_id(&endpoint_id);
                    let friendly = self
                        .online_devices
                        .get(&key)
                        .map(|d| d.descriptor.friendly_name.clone())
                        .unwrap_or_else(|| endpoint_id.clone());

                    let entry = self.desired_sinks.entry(key.clone()).or_insert(SinkConfig {
                        endpoint_id: endpoint_id.clone(),
                        display_name: friendly,
                        enabled,
                        volume_percent: 100,
                        muted: false,
                        delay_ms: 0,
                    });
                    entry.enabled = enabled;

                    if enabled {
                        if self.online_devices.contains_key(&key) {
                            let _ = self.try_activate_sink(&key);
                        } else {
                            self.emit_event(EngineEvent::SinkStateChanged {
                                endpoint_id,
                                state: SinkRuntimeState::OfflineSaved,
                                telemetry: None,
                            });
                        }
                    } else {
                        self.deactivate_sink(&key, SinkRuntimeState::Inactive);
                    }
                    self.emit_devices_snapshot();
                }
                EngineCommand::SetSinkVolume {
                    endpoint_id,
                    volume_percent,
                } => {
                    let key = normalize_id(&endpoint_id);
                    let clamped = volume_percent.min(MAX_VOLUME_PERCENT);
                    let friendly = self
                        .online_devices
                        .get(&key)
                        .map(|d| d.descriptor.friendly_name.clone())
                        .unwrap_or_else(|| endpoint_id.clone());
                    let entry = self.desired_sinks.entry(key.clone()).or_insert(SinkConfig {
                        endpoint_id,
                        display_name: friendly,
                        enabled: false,
                        volume_percent: clamped,
                        muted: false,
                        delay_ms: 0,
                    });
                    entry.volume_percent = clamped;

                    if let Some(active) = self.active_sinks.get(&key) {
                        let muted = active.telemetry.muted.load(Ordering::Relaxed);
                        let delay = active.telemetry.delay_ms.load(Ordering::Relaxed) as u16;
                        active.telemetry.store_params(clamped, muted, delay);
                    }
                }
                EngineCommand::SetSinkMuted { endpoint_id, muted } => {
                    let key = normalize_id(&endpoint_id);
                    let friendly = self
                        .online_devices
                        .get(&key)
                        .map(|d| d.descriptor.friendly_name.clone())
                        .unwrap_or_else(|| endpoint_id.clone());
                    let entry = self.desired_sinks.entry(key.clone()).or_insert(SinkConfig {
                        endpoint_id,
                        display_name: friendly,
                        enabled: false,
                        volume_percent: 100,
                        muted,
                        delay_ms: 0,
                    });
                    entry.muted = muted;

                    if let Some(active) = self.active_sinks.get(&key) {
                        active.telemetry.muted.store(muted, Ordering::Relaxed);
                        let state = if muted {
                            SinkRuntimeState::Muted
                        } else if active.transport == DeviceTransportKind::BluetoothHfp {
                            SinkRuntimeState::HfpQualityWarning
                        } else {
                            SinkRuntimeState::ActiveStreaming
                        };
                        active.telemetry.set_state(state);
                        self.emit_event(EngineEvent::SinkStateChanged {
                            endpoint_id: active.endpoint_id.clone(),
                            state,
                            telemetry: Some(active.telemetry.clone()),
                        });
                    }
                }
                EngineCommand::SetSinkDelayMs {
                    endpoint_id,
                    delay_ms,
                } => {
                    let key = normalize_id(&endpoint_id);
                    let clamped = delay_ms.min(MAX_DELAY_MS);
                    let friendly = self
                        .online_devices
                        .get(&key)
                        .map(|d| d.descriptor.friendly_name.clone())
                        .unwrap_or_else(|| endpoint_id.clone());
                    let entry = self.desired_sinks.entry(key.clone()).or_insert(SinkConfig {
                        endpoint_id,
                        display_name: friendly,
                        enabled: false,
                        volume_percent: 100,
                        muted: false,
                        delay_ms: clamped,
                    });
                    entry.delay_ms = clamped;

                    if let Some(active) = self.active_sinks.get(&key) {
                        active
                            .telemetry
                            .delay_ms
                            .store(u32::from(clamped), Ordering::Relaxed);
                    }
                }
                EngineCommand::ApplyProfile(profile) => {
                    self.apply_profile(profile, true);
                }
                EngineCommand::RefreshDevices => {
                    self.refresh_devices_internal(true);
                }
                EngineCommand::RetryCapture => {
                    self.retry_capture();
                }
                EngineCommand::Shutdown => {
                    self.shutdown_flag.store(true, Ordering::Release);
                    return true;
                }
            }
        }
        false
    }

    fn drain_capture_exits(&mut self) {
        while let Ok(report) = self.capture_exit_rx.try_recv() {
            if let Some(handle) = self.capture_handle.take() {
                handle.join();
            }
            match report {
                CaptureExitReport::Stopped { fanout } => {
                    self.idle_fanout = Some(fanout);
                }
                CaptureExitReport::Failed { fanout, hresult } => {
                    self.idle_fanout = Some(fanout);
                    self.capture_mode = CaptureModeStatus::Error { hresult };
                    self.captured_endpoint_id = None;
                    self.capture_retry_attempt = self.capture_retry_attempt.saturating_add(1);
                    self.last_capture_retry_at = Some(Instant::now());
                    self.emit_event(EngineEvent::CaptureHealthChanged(self.capture_mode));
                    self.emit_devices_snapshot();
                }
            }
        }
    }

    fn drain_render_exits(&mut self) {
        while let Ok(report) = self.render_exit_rx.try_recv() {
            let key = normalize_id(&report.endpoint_id);
            let removed = match self.active_sinks.get(&key) {
                Some(active) if active.slot_id == report.slot_id => self.active_sinks.remove(&key),
                _ => None,
            };

            if let Some(active) = removed {
                self.enqueue_fanout_cmd(CaptureControlCmd::RetireSink {
                    slot_id: active.slot_id,
                });
                active.handle.join();
                self.flush_fanout_cmds();
                self.reclaim_retired_producers();
                active.telemetry.set_state(SinkRuntimeState::Inactive);
                active.telemetry.reset_metrics();
                drop(report.sink_telemetry);
                drop(active.telemetry);
                self.recompute_all_target_fills();

                match report.reason {
                    RenderExitReason::StoppedByControl => {}
                    RenderExitReason::DeviceInvalidated { .. } => {
                        let still_desired = self
                            .desired_sinks
                            .get(&key)
                            .map(|c| c.enabled)
                            .unwrap_or(false);
                        if still_desired {
                            let attempt = 1;
                            self.reconnect_queue.insert(
                                key.clone(),
                                ReconnectEntry {
                                    endpoint_id: report.endpoint_id.clone(),
                                    attempt,
                                    next_retry_at: Instant::now() + Duration::from_secs(1),
                                },
                            );
                            self.emit_event(EngineEvent::SinkStateChanged {
                                endpoint_id: report.endpoint_id,
                                state: SinkRuntimeState::Reconnecting { attempt },
                                telemetry: None,
                            });
                        } else {
                            self.emit_event(EngineEvent::SinkStateChanged {
                                endpoint_id: report.endpoint_id,
                                state: SinkRuntimeState::Inactive,
                                telemetry: None,
                            });
                        }
                        self.pending_refresh = true;
                    }
                    RenderExitReason::FatalError { hresult } => {
                        self.emit_event(EngineEvent::SinkStateChanged {
                            endpoint_id: report.endpoint_id,
                            state: SinkRuntimeState::DeviceError { hresult },
                            telemetry: None,
                        });
                    }
                }
            }
        }
    }

    fn drain_hotplug_events(&mut self) {
        let mut saw_any = false;
        while let Ok(ev) = self.hotplug_rx.try_recv() {
            match ev {
                HotPlugEvent::DeviceStateChanged {
                    endpoint_id,
                    new_state,
                } => {
                    saw_any = true;
                    let key = normalize_id(&endpoint_id);
                    if new_state == DEVICE_STATE_ACTIVE.0 {
                        if let Some(entry) = self.reconnect_queue.get_mut(&key) {
                            entry.attempt = 1;
                            entry.next_retry_at = Instant::now() + Duration::from_millis(250);
                        }
                        if matches!(self.capture_mode, CaptureModeStatus::Error { .. }) {
                            self.last_capture_retry_at = Some(Instant::now());
                        }
                    }
                }
                HotPlugEvent::DefaultDeviceChanged {
                    flow,
                    role,
                    default_endpoint_id,
                } => {
                    if flow == eRender && role == eConsole {
                        saw_any = true;
                        if let CaptureModeStatus::EndpointLoopbackFallback { .. } =
                            self.capture_mode
                        {
                            // Legacy loopback must re-evaluate feedback guard and/or follow default device.
                            if let Some(ref def_id) = default_endpoint_id {
                                let def_key = normalize_id(def_id);
                                if self.active_sinks.contains_key(&def_key) {
                                    // Immediately isolate the sink if it became the default loopback endpoint.
                                    self.deactivate_sink(
                                        &def_key,
                                        SinkRuntimeState::BlockedByFeedbackGuard,
                                    );
                                }
                            }
                            self.retry_capture();
                        } else if matches!(self.capture_mode, CaptureModeStatus::Error { .. }) {
                            self.retry_capture();
                        }
                    }
                }
                HotPlugEvent::DeviceAdded { .. }
                | HotPlugEvent::DeviceRemoved { .. }
                | HotPlugEvent::PropertyValueChanged { .. } => {
                    saw_any = true;
                }
            }
        }
        if saw_any {
            self.pending_refresh = true;
        }
    }

    fn process_reconnect_timers(&mut self) {
        let now = Instant::now();

        // Exponential backoff for failed capture (1s, 2s, 4s, 8s).
        if self.capture_handle.is_none() {
            if let Some(last) = self.last_capture_retry_at {
                let shift = self.capture_retry_attempt.saturating_sub(1).min(3);
                let backoff = Duration::from_secs(
                    (1_u64 << shift).min(u64::from(RECONNECT_MAX_BACKOFF_SECS)),
                );
                if now.duration_since(last) >= backoff {
                    self.retry_capture();
                }
            }
        }

        let due_keys: Vec<String> = self
            .reconnect_queue
            .iter()
            .filter(|(_, entry)| now >= entry.next_retry_at)
            .map(|(k, _)| k.clone())
            .collect();

        if due_keys.is_empty() {
            return;
        }

        self.refresh_devices_internal(false);
        let mut changed = false;

        for key in due_keys {
            let still_desired = self
                .desired_sinks
                .get(&key)
                .map(|c| c.enabled)
                .unwrap_or(false);
            if !still_desired {
                self.reconnect_queue.remove(&key);
                continue;
            }

            if self.online_devices.contains_key(&key) && self.try_activate_sink(&key) {
                changed = true;
                continue;
            }

            let is_online = self.online_devices.contains_key(&key);
            let pending_event = if let Some(entry) = self.reconnect_queue.get_mut(&key) {
                entry.attempt = entry.attempt.saturating_add(1);
                let shift = entry.attempt.saturating_sub(1).min(3);
                let backoff_secs = (1_u64 << shift).min(u64::from(RECONNECT_MAX_BACKOFF_SECS));
                entry.next_retry_at = now + Duration::from_secs(backoff_secs);
                let state = if is_online {
                    SinkRuntimeState::Reconnecting {
                        attempt: entry.attempt,
                    }
                } else {
                    SinkRuntimeState::OfflineSaved
                };
                Some(EngineEvent::SinkStateChanged {
                    endpoint_id: entry.endpoint_id.clone(),
                    state,
                    telemetry: None,
                })
            } else {
                None
            };
            if let Some(ev) = pending_event {
                self.emit_event(ev);
                changed = true;
            }
        }

        if changed {
            self.emit_devices_snapshot();
        }
    }

    fn compute_next_wait_ms(&self) -> u32 {
        let now = Instant::now();
        let mut min_ms = CONTROL_IDLE_WAIT_MS;

        for entry in self.reconnect_queue.values() {
            let rem = entry.next_retry_at.saturating_duration_since(now);
            let rem_ms = rem.as_millis().min(u128::from(u32::MAX)) as u32;
            min_ms = min_ms.min(rem_ms.max(10));
        }

        if self.capture_handle.is_none() {
            if let Some(last) = self.last_capture_retry_at {
                let shift = self.capture_retry_attempt.saturating_sub(1).min(3);
                let backoff = Duration::from_secs(
                    (1_u64 << shift).min(u64::from(RECONNECT_MAX_BACKOFF_SECS)),
                );
                let target = last + backoff;
                let rem_ms = target
                    .saturating_duration_since(now)
                    .as_millis()
                    .min(u128::from(u32::MAX)) as u32;
                min_ms = min_ms.min(rem_ms.max(10));
            }
        }

        if self.capture_handle.is_some() && !self.pending_fanout_cmds.is_empty() {
            min_ms = min_ms.min(10);
        }

        min_ms
    }

    fn shutdown_all(mut self) {
        // 1. Signal all render threads in parallel before joining each one.
        for active in self.active_sinks.values() {
            active.handle.request_stop();
        }

        let drained_sinks: Vec<(String, ActiveSink)> = self.active_sinks.drain().collect();
        let mut retired_telemetry = Vec::with_capacity(drained_sinks.len());
        for (_key, active) in drained_sinks {
            self.enqueue_fanout_cmd(CaptureControlCmd::RetireSink {
                slot_id: active.slot_id,
            });
            active.handle.join();
            active.telemetry.set_state(SinkRuntimeState::Inactive);
            active.telemetry.reset_metrics();
            retired_telemetry.push(active.telemetry);
        }
        self.flush_fanout_cmds();

        // 2. Stop capture thread and reclaim `CaptureFanOut` strictly on the control thread.
        self.stop_capture_and_reclaim_fanout();

        // 3. Clear any unsent pending commands and drop all retired/active `SinkSlotProducer`s safely off-thread.
        self.pending_fanout_cmds.clear();
        if let Some(fanout) = self.idle_fanout.take() {
            let drained = fanout.drain_for_shutdown();
            drop(drained);
        }
        self.reclaim_retired_producers();
        drop(retired_telemetry);
    }
}
