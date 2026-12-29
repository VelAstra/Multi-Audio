use multi_audio::core::types::{
    AtomicMasterTelemetry, AtomicSinkTelemetry, SharedTelemetryTable, SinkRuntimeState,
    SinkTelemetryHandle, MAX_DELAY_MS, MAX_VOLUME_PERCENT,
};
use std::sync::atomic::Ordering;

#[test]
fn atomic_sink_telemetry_round_trip_all_nine_states() {
    let slot = AtomicSinkTelemetry::new_inactive();
    let states = [
        SinkRuntimeState::Inactive,
        SinkRuntimeState::Starting,
        SinkRuntimeState::ActiveStreaming,
        SinkRuntimeState::Muted,
        SinkRuntimeState::OfflineSaved,
        SinkRuntimeState::Reconnecting { attempt: 0 },
        SinkRuntimeState::Reconnecting { attempt: 7 },
        SinkRuntimeState::Reconnecting { attempt: u32::MAX },
        SinkRuntimeState::BlockedByFeedbackGuard,
        SinkRuntimeState::HfpQualityWarning,
        SinkRuntimeState::DeviceError { hresult: 0 },
        SinkRuntimeState::DeviceError {
            hresult: 0x8889_0004_u32 as i32, // AUDCLNT_E_DEVICE_INVALIDATED
        },
        SinkRuntimeState::DeviceError { hresult: i32::MIN },
    ];

    for &state in &states {
        slot.set_state(state);
        let snap = slot.load_snapshot();
        assert_eq!(snap.state, state, "failed round-trip for {state:?}");
    }
}

#[test]
fn atomic_sink_params_clamping_and_master_telemetry() {
    let _table = SharedTelemetryTable::new(48_000);
    let sink = SinkTelemetryHandle::new_inactive();

    sink.store_params(250, true, 900);
    assert!((sink.load_volume_linear() - 2.0).abs() < 1e-6);
    assert!(sink.muted.load(Ordering::Relaxed));
    assert_eq!(sink.delay_ms.load(Ordering::Relaxed), 500);

    sink.store_params(75, false, 180);
    assert!((sink.load_volume_linear() - 0.75).abs() < 1e-6);
    assert!(!sink.muted.load(Ordering::Relaxed));
    assert_eq!(sink.delay_ms.load(Ordering::Relaxed), 180);

    let master = AtomicMasterTelemetry::new(96_000);
    let m_snap = master.load_snapshot();
    assert_eq!(m_snap.src_sample_rate_hz, 96_000);
    assert!(!m_snap.master_muted);
}

#[test]
fn thirty_two_independent_sink_telemetry_handles_round_trip_and_clamp() {
    let table = SharedTelemetryTable::new(48_000);
    assert_eq!(table.master.load_snapshot().src_sample_rate_hz, 48_000);

    let handles: Vec<SinkTelemetryHandle> = (0..32)
        .map(|_| SinkTelemetryHandle::new_inactive())
        .collect();
    assert_eq!(handles.len(), 32);

    let states = [
        SinkRuntimeState::Inactive,
        SinkRuntimeState::Starting,
        SinkRuntimeState::ActiveStreaming,
        SinkRuntimeState::Muted,
        SinkRuntimeState::OfflineSaved,
        SinkRuntimeState::Reconnecting { attempt: 3 },
        SinkRuntimeState::BlockedByFeedbackGuard,
        SinkRuntimeState::HfpQualityWarning,
        SinkRuntimeState::DeviceError {
            hresult: 0x8889_0004_u32 as i32,
        },
    ];

    // Pointer-identity equality for clones and inequality across distinct handles.
    for i in 0..handles.len() {
        let cloned = handles[i].clone();
        assert_eq!(handles[i], cloned);
        for (j, other) in handles.iter().enumerate() {
            if i != j {
                assert_ne!(handles[i], *other);
            }
        }
    }

    for (idx, handle) in handles.iter().enumerate() {
        let expected_state = states[idx % states.len()];
        let vol_in = (idx as u16) * 15;
        let delay_in = (idx as u16) * 25;
        let muted = idx % 2 == 1;

        handle.set_state(expected_state);
        handle.store_params(vol_in, muted, delay_in);
        handle
            .rms_db_x10
            .store(-120 - (idx as i16), Ordering::Relaxed);
        handle
            .peak_db_x10
            .store(-60 - (idx as i16), Ordering::Relaxed);
        handle
            .drift_ppm_x10
            .store((idx as i16 - 16) * 25, Ordering::Relaxed);
        handle
            .buffer_fill_pct
            .store(((idx * 3) % 100) as u8, Ordering::Relaxed);
        handle.underruns.store(idx as u32, Ordering::Relaxed);
        handle.overruns.store((idx * 2) as u32, Ordering::Relaxed);
    }

    for (idx, handle) in handles.iter().enumerate() {
        let expected_state = states[idx % states.len()];
        let expected_vol = ((idx as u16) * 15).min(MAX_VOLUME_PERCENT) as f32 * 0.01;
        let expected_delay = u32::from(((idx as u16) * 25).min(MAX_DELAY_MS));
        let expected_muted = idx % 2 == 1;

        let snap = handle.load_snapshot();
        assert_eq!(snap.state, expected_state);
        assert_eq!(snap.rms_db_x10, -120 - (idx as i16));
        assert_eq!(snap.peak_db_x10, -60 - (idx as i16));
        assert_eq!(snap.drift_ppm_x10, (idx as i16 - 16) * 25);
        assert_eq!(snap.buffer_fill_pct, ((idx * 3) % 100) as u8);
        assert_eq!(snap.underruns, idx as u32);
        assert_eq!(snap.overruns, (idx * 2) as u32);
        assert!((handle.load_volume_linear() - expected_vol).abs() < 1e-6);
        assert_eq!(handle.muted.load(Ordering::Relaxed), expected_muted);
        assert_eq!(handle.delay_ms.load(Ordering::Relaxed), expected_delay);
    }
}
