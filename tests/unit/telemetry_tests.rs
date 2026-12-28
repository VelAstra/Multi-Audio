use multi_audio::core::types::{
    AtomicMasterTelemetry, AtomicSinkTelemetry, SharedTelemetryTable, SinkRuntimeState, MAX_SINKS,
};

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
    let table = SharedTelemetryTable::new(48_000);
    assert_eq!(table.slots.len(), MAX_SINKS);

    table.slots[0].store_params(250, true, 900);
    assert!((table.slots[0].load_volume_linear() - 2.0).abs() < 1e-6);
    assert!(table.slots[0]
        .muted
        .load(std::sync::atomic::Ordering::Relaxed));
    assert_eq!(
        table.slots[0]
            .delay_ms
            .load(std::sync::atomic::Ordering::Relaxed),
        500
    );

    table.slots[0].store_params(75, false, 180);
    assert!((table.slots[0].load_volume_linear() - 0.75).abs() < 1e-6);
    assert!(!table.slots[0]
        .muted
        .load(std::sync::atomic::Ordering::Relaxed));
    assert_eq!(
        table.slots[0]
            .delay_ms
            .load(std::sync::atomic::Ordering::Relaxed),
        180
    );

    let master = AtomicMasterTelemetry::new(96_000);
    let m_snap = master.load_snapshot();
    assert_eq!(m_snap.src_sample_rate_hz, 96_000);
    assert!(!m_snap.master_muted);
}
