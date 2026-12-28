use multi_audio::core::pipeline::{
    CaptureControlCmd, CaptureFanOut, SinkDspProcessor, SinkSlotProducer,
};
use multi_audio::core::types::{SharedTelemetryTable, SinkRuntimeState, MAX_SINKS};

#[test]
fn capture_fanout_slot_add_replace_retire_and_shutdown_reclaim() {
    let telemetry = SharedTelemetryTable::new(48_000);
    let (mut cmd_tx, cmd_rx) = rtrb::RingBuffer::<CaptureControlCmd>::new(64);
    let (retired_tx, mut retired_rx) = rtrb::RingBuffer::<SinkSlotProducer>::new(MAX_SINKS * 2);

    let mut fanout = CaptureFanOut::new(cmd_rx, retired_tx, 48_000);
    let quantum = vec![[0.25_f32, -0.25_f32]; 480];

    // Add Sink 1 and Sink 2
    let (prod1, mut cons1) = rtrb::RingBuffer::<[f32; 2]>::new(4096);
    let (prod2, mut cons2) = rtrb::RingBuffer::<[f32; 2]>::new(4096);
    cmd_tx
        .push(CaptureControlCmd::AddSink(SinkSlotProducer {
            slot_id: 1,
            telemetry_slot: 0,
            producer: prod1,
        }))
        .unwrap();
    cmd_tx
        .push(CaptureControlCmd::AddSink(SinkSlotProducer {
            slot_id: 2,
            telemetry_slot: 1,
            producer: prod2,
        }))
        .unwrap();

    telemetry.slots[0].set_state(SinkRuntimeState::ActiveStreaming);
    telemetry.slots[0].store_params(100, false, 0);
    telemetry.slots[1].set_state(SinkRuntimeState::ActiveStreaming);
    telemetry.slots[1].store_params(100, false, 0);

    for _ in 0..5 {
        fanout.process_capture_quantum(&quantum, false, &telemetry.master, &telemetry.slots);
    }

    let mut dsp1 = SinkDspProcessor::new(48_000, 48_000, 1440);
    let mut dsp2 = SinkDspProcessor::new(48_000, 48_000, 1440);
    let mut out = vec![0.0_f32; 480 * 2];

    let silent1 = dsp1.process_render_quantum(
        &mut cons1,
        480,
        2,
        &mut out,
        &telemetry.slots[0],
        &telemetry.master,
    );
    let silent2 = dsp2.process_render_quantum(
        &mut cons2,
        480,
        2,
        &mut out,
        &telemetry.slots[1],
        &telemetry.master,
    );
    assert!(!silent1 && !silent2);

    // Replace Sink 1 with a new producer for slot_id=1 -> old producer retired via retired_rx
    let (prod1_v2, _cons1_v2) = rtrb::RingBuffer::<[f32; 2]>::new(4096);
    cmd_tx
        .push(CaptureControlCmd::AddSink(SinkSlotProducer {
            slot_id: 1,
            telemetry_slot: 0,
            producer: prod1_v2,
        }))
        .unwrap();
    fanout.process_capture_quantum(&quantum, false, &telemetry.master, &telemetry.slots);
    let retired_old_1 = retired_rx.pop().expect("replaced slot should be retired");
    assert_eq!(retired_old_1.slot_id, 1);

    // Explicitly retire Sink 2 -> arrives in retired_rx
    cmd_tx
        .push(CaptureControlCmd::RetireSink { slot_id: 2 })
        .unwrap();
    fanout.process_capture_quantum(&quantum, false, &telemetry.master, &telemetry.slots);
    let retired_2 = retired_rx.pop().expect("retired sink 2 should be emitted");
    assert_eq!(retired_2.slot_id, 2);

    // Pending command + active slot 1 are reclaimed cleanly during shutdown
    let (prod3, _cons3) = rtrb::RingBuffer::<[f32; 2]>::new(4096);
    cmd_tx
        .push(CaptureControlCmd::AddSink(SinkSlotProducer {
            slot_id: 3,
            telemetry_slot: 2,
            producer: prod3,
        }))
        .unwrap();

    let drained = fanout.drain_for_shutdown();
    let drained_ids: Vec<u32> = drained.into_iter().map(|s| s.slot_id).collect();
    assert_eq!(drained_ids, vec![1, 3]);
}

#[test]
fn pending_retire_flushes_when_retired_ring_is_full_and_handles_zero_frames() {
    let telemetry = SharedTelemetryTable::new(48_000);
    let (mut cmd_tx, cmd_rx) = rtrb::RingBuffer::<CaptureControlCmd>::new(64);
    // Intentionally tiny retired ring (capacity 1) to exercise pending_retire queue
    let (retired_tx, mut retired_rx) = rtrb::RingBuffer::<SinkSlotProducer>::new(1);
    let mut fanout = CaptureFanOut::new(cmd_rx, retired_tx, 48_000);

    for slot_id in 1..=3_u32 {
        let (prod, _cons) = rtrb::RingBuffer::<[f32; 2]>::new(512);
        cmd_tx
            .push(CaptureControlCmd::AddSink(SinkSlotProducer {
                slot_id,
                telemetry_slot: (slot_id - 1) as usize,
                producer: prod,
            }))
            .unwrap();
    }
    fanout.process_capture_quantum(&[], false, &telemetry.master, &telemetry.slots);

    // Retire 2 slots at once while retired_tx capacity is 1
    cmd_tx
        .push(CaptureControlCmd::RetireSink { slot_id: 1 })
        .unwrap();
    cmd_tx
        .push(CaptureControlCmd::RetireSink { slot_id: 2 })
        .unwrap();
    fanout.process_capture_quantum(&[], false, &telemetry.master, &telemetry.slots);

    // First retired slot came out; second waits in pending_retire without dropping
    assert_eq!(retired_rx.pop().unwrap().slot_id, 1);
    assert!(retired_rx.pop().is_err());

    // Next quantum flushes pending_retire into retired_tx
    fanout.process_capture_quantum(&[], false, &telemetry.master, &telemetry.slots);
    assert_eq!(retired_rx.pop().unwrap().slot_id, 2);

    // Remaining active slot 3 drained on shutdown
    let drained = fanout.drain_for_shutdown();
    assert_eq!(drained.len(), 1);
    assert_eq!(drained[0].slot_id, 3);
}
