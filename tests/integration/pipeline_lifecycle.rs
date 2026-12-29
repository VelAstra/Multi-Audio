use multi_audio::core::pipeline::{
    CaptureControlCmd, CaptureFanOut, SinkDspProcessor, SinkSlotProducer,
};
use multi_audio::core::types::{SharedTelemetryTable, SinkRuntimeState, SinkTelemetryHandle};

#[test]
fn capture_fanout_slot_add_replace_retire_and_shutdown_reclaim() {
    let telemetry = SharedTelemetryTable::new(48_000);
    let (mut cmd_tx, cmd_rx) = rtrb::RingBuffer::<CaptureControlCmd>::new(64);
    let (retired_tx, mut retired_rx) = rtrb::RingBuffer::<SinkSlotProducer>::new(64);

    let mut fanout = CaptureFanOut::new(cmd_rx, retired_tx, 48_000);
    let quantum = vec![[0.25_f32, -0.25_f32]; 480];

    let sink_telem_1 = SinkTelemetryHandle::new_inactive();
    let sink_telem_2 = SinkTelemetryHandle::new_inactive();
    let sink_telem_3 = SinkTelemetryHandle::new_inactive();

    // Add Sink 1 and Sink 2
    let (prod1, mut cons1) = rtrb::RingBuffer::<[f32; 2]>::new(4096);
    let (prod2, mut cons2) = rtrb::RingBuffer::<[f32; 2]>::new(4096);
    cmd_tx
        .push(CaptureControlCmd::AddSink(SinkSlotProducer::new(
            1,
            sink_telem_1.clone(),
            prod1,
        )))
        .unwrap();
    cmd_tx
        .push(CaptureControlCmd::AddSink(SinkSlotProducer::new(
            2,
            sink_telem_2.clone(),
            prod2,
        )))
        .unwrap();

    sink_telem_1.set_state(SinkRuntimeState::ActiveStreaming);
    sink_telem_1.store_params(100, false, 0);
    sink_telem_2.set_state(SinkRuntimeState::ActiveStreaming);
    sink_telem_2.store_params(100, false, 0);

    for _ in 0..5 {
        fanout.process_capture_quantum(&quantum, false, &telemetry.master);
    }
    assert_eq!(fanout.active_count(), 2);

    let mut dsp1 = SinkDspProcessor::new(48_000, 48_000, 1440);
    let mut dsp2 = SinkDspProcessor::new(48_000, 48_000, 1440);
    let mut out = vec![0.0_f32; 480 * 2];

    let silent1 = dsp1.process_render_quantum(
        &mut cons1,
        480,
        2,
        &mut out,
        &sink_telem_1,
        &telemetry.master,
    );
    let silent2 = dsp2.process_render_quantum(
        &mut cons2,
        480,
        2,
        &mut out,
        &sink_telem_2,
        &telemetry.master,
    );
    assert!(!silent1 && !silent2);

    // Replace Sink 1 with a new producer for slot_id=1 -> old producer retired via retired_rx
    let (prod1_v2, _cons1_v2) = rtrb::RingBuffer::<[f32; 2]>::new(4096);
    cmd_tx
        .push(CaptureControlCmd::AddSink(SinkSlotProducer::new(
            1,
            sink_telem_1,
            prod1_v2,
        )))
        .unwrap();
    fanout.process_capture_quantum(&quantum, false, &telemetry.master);
    let retired_old_1 = retired_rx.pop().expect("replaced slot should be retired");
    assert_eq!(retired_old_1.slot_id(), 1);

    // Explicitly retire Sink 2 -> arrives in retired_rx
    cmd_tx
        .push(CaptureControlCmd::RetireSink { slot_id: 2 })
        .unwrap();
    fanout.process_capture_quantum(&quantum, false, &telemetry.master);
    let retired_2 = retired_rx.pop().expect("retired sink 2 should be emitted");
    assert_eq!(retired_2.slot_id(), 2);

    // Pending command + active slot 1 are reclaimed cleanly during shutdown
    let (prod3, _cons3) = rtrb::RingBuffer::<[f32; 2]>::new(4096);
    cmd_tx
        .push(CaptureControlCmd::AddSink(SinkSlotProducer::new(
            3,
            sink_telem_3,
            prod3,
        )))
        .unwrap();

    let drained = fanout.drain_for_shutdown();
    let drained_ids: Vec<u64> = drained.into_iter().map(|s| s.slot_id()).collect();
    assert_eq!(drained_ids, vec![1, 3]);
}

#[test]
fn pending_retire_flushes_when_retired_ring_is_full_and_handles_zero_frames() {
    let telemetry = SharedTelemetryTable::new(48_000);
    let (mut cmd_tx, cmd_rx) = rtrb::RingBuffer::<CaptureControlCmd>::new(64);
    // Intentionally tiny retired ring (capacity 1) to exercise pending_retire queue
    let (retired_tx, mut retired_rx) = rtrb::RingBuffer::<SinkSlotProducer>::new(1);
    let mut fanout = CaptureFanOut::new(cmd_rx, retired_tx, 48_000);

    for slot_id in 1..=3_u64 {
        let (prod, _cons) = rtrb::RingBuffer::<[f32; 2]>::new(512);
        cmd_tx
            .push(CaptureControlCmd::AddSink(SinkSlotProducer::new(
                slot_id,
                SinkTelemetryHandle::new_inactive(),
                prod,
            )))
            .unwrap();
    }
    fanout.process_capture_quantum(&[], false, &telemetry.master);

    // Retire 2 slots at once while retired_tx capacity is 1
    cmd_tx
        .push(CaptureControlCmd::RetireSink { slot_id: 1 })
        .unwrap();
    cmd_tx
        .push(CaptureControlCmd::RetireSink { slot_id: 2 })
        .unwrap();
    fanout.process_capture_quantum(&[], false, &telemetry.master);

    // One retired slot came out; the other waits in pending_retire without dropping
    let first = retired_rx.pop().unwrap().slot_id();
    assert!(first == 1 || first == 2);
    assert!(retired_rx.pop().is_err());

    // Next quantum flushes pending_retire into retired_tx
    fanout.process_capture_quantum(&[], false, &telemetry.master);
    let second = retired_rx.pop().unwrap().slot_id();
    assert_ne!(first, second);
    assert!(second == 1 || second == 2);

    // Remaining active slot 3 drained on shutdown
    let drained = fanout.drain_for_shutdown();
    assert_eq!(drained.len(), 1);
    assert_eq!(drained[0].slot_id(), 3);
}

#[test]
fn capture_fanout_32_sink_lifecycle_add_replace_retire_pending_flush_and_shutdown() {
    let telemetry = SharedTelemetryTable::new(48_000);
    let (mut cmd_tx, cmd_rx) = rtrb::RingBuffer::<CaptureControlCmd>::new(128);
    // Deliberately keep retired_tx capacity = 1 to force pending_retire buffering across 32 sinks.
    let (retired_tx, mut retired_rx) = rtrb::RingBuffer::<SinkSlotProducer>::new(1);
    let mut fanout = CaptureFanOut::new(cmd_rx, retired_tx, 48_000);

    let mut handles = Vec::with_capacity(32);
    let mut consumers = Vec::with_capacity(32);
    for slot_id in 1..=32_u64 {
        let handle = SinkTelemetryHandle::new_inactive();
        handle.set_state(SinkRuntimeState::ActiveStreaming);
        let (prod, cons) = rtrb::RingBuffer::<[f32; 2]>::new(2048);
        cmd_tx
            .push(CaptureControlCmd::AddSink(SinkSlotProducer::new(
                slot_id,
                handle.clone(),
                prod,
            )))
            .unwrap();
        handles.push(handle);
        consumers.push(cons);
    }

    let quantum = vec![[0.2_f32, -0.2_f32]; 480];
    fanout.process_capture_quantum(&quantum, false, &telemetry.master);
    assert_eq!(fanout.active_count(), 32);
    for (idx, cons) in consumers.iter().enumerate() {
        assert_eq!(
            cons.slots(),
            480,
            "sink {} did not receive quantum",
            idx + 1
        );
    }

    // Replace 4 sinks (slots 1..=4) and retire 12 sinks (slots 5..=16) with retired_tx cap = 1.
    let mut replaced_consumers = Vec::with_capacity(4);
    for slot_id in 1..=4_u64 {
        let (prod, cons) = rtrb::RingBuffer::<[f32; 2]>::new(2048);
        cmd_tx
            .push(CaptureControlCmd::AddSink(SinkSlotProducer::new(
                slot_id,
                handles[(slot_id - 1) as usize].clone(),
                prod,
            )))
            .unwrap();
        replaced_consumers.push(cons);
    }
    for slot_id in 5..=16_u64 {
        cmd_tx
            .push(CaptureControlCmd::RetireSink { slot_id })
            .unwrap();
    }

    fanout.process_capture_quantum(&quantum, false, &telemetry.master);
    assert_eq!(fanout.active_count(), 20);

    // Pop 1 retired node per quantum until all 16 retired nodes (4 replaced + 12 retired) are reclaimed.
    let mut retired_ids = Vec::new();
    for _ in 0..20 {
        while let Ok(retired) = retired_rx.pop() {
            retired_ids.push(retired.slot_id());
        }
        fanout.process_capture_quantum(&[], false, &telemetry.master);
    }
    while let Ok(retired) = retired_rx.pop() {
        retired_ids.push(retired.slot_id());
    }
    retired_ids.sort_unstable();
    assert_eq!(retired_ids, (1..=16_u64).collect::<Vec<_>>());

    // Remaining 20 active sinks (1..=4 replaced + 17..=32 original) are drained cleanly on shutdown.
    let drained = fanout.drain_for_shutdown();
    let mut drained_ids: Vec<u64> = drained.into_iter().map(|s| s.slot_id()).collect();
    drained_ids.sort_unstable();
    let mut expected_remaining: Vec<u64> = (1..=4).chain(17..=32).collect();
    expected_remaining.sort_unstable();
    assert_eq!(drained_ids, expected_remaining);
}
