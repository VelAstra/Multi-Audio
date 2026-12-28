use multi_audio::core::pipeline::{
    CaptureControlCmd, CaptureFanOut, SinkDspProcessor, SinkSlotProducer, CHUNK_FRAMES,
};
use multi_audio::core::types::{SharedTelemetryTable, SinkRuntimeState, MAX_SINKS};

#[test]
fn sink_dsp_extreme_dst_frames_and_max_volume_fault_samples() {
    let telemetry = SharedTelemetryTable::new(48_000);
    let (mut cmd_tx, cmd_rx) = rtrb::RingBuffer::<CaptureControlCmd>::new(16);
    let (retired_tx, _retired_rx) = rtrb::RingBuffer::<SinkSlotProducer>::new(32);
    let mut fanout = CaptureFanOut::new(cmd_rx, retired_tx, 48_000);

    let (prod, mut cons) = rtrb::RingBuffer::<[f32; 2]>::new(16_384);
    cmd_tx
        .push(CaptureControlCmd::AddSink(SinkSlotProducer {
            slot_id: 1,
            telemetry_slot: 0,
            producer: prod,
        }))
        .unwrap();

    telemetry.slots[0].set_state(SinkRuntimeState::ActiveStreaming);
    telemetry.slots[0].store_params(200, false, 0);
    telemetry.slots[0].store_target_fill_frames(1440);

    // Push adversarial capture frames mixing NaN, +Inf, -Inf, denormals, and full-scale 1.0
    let mut cap = Vec::with_capacity(6_000);
    for i in 0..6_000 {
        let frame = match i % 6 {
            0 => [f32::NAN, f32::INFINITY],
            1 => [f32::NEG_INFINITY, 1.0e-38_f32],
            2 => [-1.0e-35_f32, -0.0_f32],
            _ => [1.0_f32, -1.0_f32],
        };
        cap.push(frame);
    }
    for chunk in cap.chunks(512) {
        fanout.process_capture_quantum(chunk, false, &telemetry.master, &telemetry.slots);
    }

    let mut dsp = SinkDspProcessor::new(48_000, 48_000, 1440);

    // 1. dst_frames = 0 -> safe silent return without panicking
    let mut empty_out = Vec::<f32>::new();
    assert!(dsp.process_render_quantum(
        &mut cons,
        0,
        2,
        &mut empty_out,
        &telemetry.slots[0],
        &telemetry.master,
    ));

    // 2. dst_frames = 1 -> writes 1 stereo frame (2 samples)
    let mut one_out = [999.0_f32; 2];
    let _ = dsp.process_render_quantum(
        &mut cons,
        1,
        2,
        &mut one_out,
        &telemetry.slots[0],
        &telemetry.master,
    );
    assert!(one_out
        .iter()
        .all(|s| s.is_finite() && (-1.0..=1.0).contains(s)));

    // 3. dst_frames = 4096 (> CHUNK_FRAMES = 512) at 200% volume with adversarial capture inputs
    let large_frames = 4096usize;
    assert!(large_frames > CHUNK_FRAMES);
    let mut large_out = vec![999.0_f32; large_frames * 2];
    let silent = dsp.process_render_quantum(
        &mut cons,
        large_frames,
        2,
        &mut large_out,
        &telemetry.slots[0],
        &telemetry.master,
    );
    assert!(!silent);
    assert!(
        large_out
            .iter()
            .all(|s| s.is_finite() && (-1.0..=1.0).contains(s)),
        "output contained non-finite or out-of-range sample"
    );
    // Verify tail beyond CHUNK_FRAMES (512) was actually rendered, not left at sentinel 999.0 or 0.0
    assert!(
        large_out[(CHUNK_FRAMES * 2)..]
            .iter()
            .any(|&s| s.abs() > 0.1),
        "frames past CHUNK_FRAMES were not rendered"
    );

    let _ = fanout.drain_for_shutdown();
}

#[test]
fn capture_fanout_max_sinks_16_saturation_and_17th_rejection() {
    let telemetry = SharedTelemetryTable::new(48_000);
    let (mut cmd_tx, cmd_rx) = rtrb::RingBuffer::<CaptureControlCmd>::new(64);
    let (retired_tx, mut retired_rx) = rtrb::RingBuffer::<SinkSlotProducer>::new(MAX_SINKS * 2);
    let mut fanout = CaptureFanOut::new(cmd_rx, retired_tx, 48_000);

    let mut consumers = Vec::with_capacity(MAX_SINKS);
    for (i, slot) in telemetry.slots.iter().enumerate().take(MAX_SINKS) {
        let (prod, cons) = rtrb::RingBuffer::<[f32; 2]>::new(2048);
        slot.set_state(SinkRuntimeState::ActiveStreaming);
        cmd_tx
            .push(CaptureControlCmd::AddSink(SinkSlotProducer {
                slot_id: (i as u32) + 1,
                telemetry_slot: i,
                producer: prod,
            }))
            .unwrap();
        consumers.push(cons);
    }

    // 17th sink must be rejected from active slots and routed to retired_rx (off-thread drop)
    let (prod_17, cons_17) = rtrb::RingBuffer::<[f32; 2]>::new(2048);
    cmd_tx
        .push(CaptureControlCmd::AddSink(SinkSlotProducer {
            slot_id: 17,
            telemetry_slot: 15,
            producer: prod_17,
        }))
        .unwrap();

    let src = vec![[0.25_f32, -0.25_f32]; 480];
    fanout.process_capture_quantum(&src, false, &telemetry.master, &telemetry.slots);

    let rejected = retired_rx
        .pop()
        .expect("17th sink producer should be routed to retired_rx");
    assert_eq!(rejected.slot_id, 17);
    drop(rejected);

    // 17th consumer received zero frames
    assert_eq!(cons_17.slots(), 0);
    // All 16 active sinks received the full 480 frames with zero overruns
    for (i, cons) in consumers.iter_mut().enumerate() {
        assert_eq!(cons.slots(), 480, "slot {i} missing frames");
        assert_eq!(telemetry.slots[i].load_snapshot().overruns, 0);
    }

    let drained = fanout.drain_for_shutdown();
    assert_eq!(drained.len(), MAX_SINKS);
}

#[test]
fn sink_dsp_192khz_to_16khz_negative_drift_and_8khz_decimation_stay_bounded() {
    // Reproduces ratio clamping ceiling (12.0) when src=192 kHz and dst=16 kHz (with -350 ppm
    // sink drift -> effective_ratio = 12.0042) or dst=8 kHz (base_ratio = 24.0).
    for &(dst_rate, sink_drift_ppm) in &[(16_000_u32, -350.0_f64), (8_000_u32, 0.0_f64)] {
        let src_rate = 192_000_u32;
        let telemetry = SharedTelemetryTable::new(src_rate);
        let (mut cmd_tx, cmd_rx) = rtrb::RingBuffer::<CaptureControlCmd>::new(16);
        let (retired_tx, _retired_rx) = rtrb::RingBuffer::<SinkSlotProducer>::new(32);
        let mut fanout = CaptureFanOut::new(cmd_rx, retired_tx, src_rate);

        // 480 ms BT HFP ring at 192 kHz = 92,160 frames; target = 80 ms = 15,360 frames
        let cap_frames = 92_160usize;
        let target_frames = 15_360usize;
        let (mut prod, mut cons) = rtrb::RingBuffer::<[f32; 2]>::new(cap_frames);
        if let Ok(chunk) = prod.write_chunk_uninit(target_frames) {
            chunk.fill_from_iter(std::iter::repeat_n([0.0_f32, 0.0_f32], target_frames));
        }

        telemetry.slots[0].set_state(SinkRuntimeState::ActiveStreaming);
        telemetry.slots[0].store_params(100, false, 0);
        telemetry.slots[0].store_target_fill_frames(target_frames as u32);

        cmd_tx
            .push(CaptureControlCmd::AddSink(SinkSlotProducer {
                slot_id: 1,
                telemetry_slot: 0,
                producer: prod,
            }))
            .unwrap();
        fanout.process_capture_quantum(&[], false, &telemetry.master, &telemetry.slots);

        let mut dsp = SinkDspProcessor::new(src_rate, dst_rate, target_frames);
        let cap_chunk = vec![[0.25_f32, -0.25_f32]; 1_920]; // 10 ms at 192 kHz
        let mut dst_acc = 0.0_f64;
        let dst_per_10ms = f64::from(dst_rate) * (1.0 + sink_drift_ppm * 1.0e-6) * 0.01;
        let mut render_buf = vec![0.0_f32; 1024];

        // 30 s of virtual audio = 3000 x 10 ms quanta
        for _ in 0..3_000 {
            dst_acc += dst_per_10ms;
            let dst_frames = dst_acc.floor() as usize;
            dst_acc -= dst_frames as f64;
            if dst_frames > 0 {
                let _ = dsp.process_render_quantum(
                    &mut cons,
                    dst_frames,
                    1,
                    &mut render_buf[..dst_frames],
                    &telemetry.slots[0],
                    &telemetry.master,
                );
            }
            fanout.process_capture_quantum(&cap_chunk, false, &telemetry.master, &telemetry.slots);
        }

        let snap = telemetry.slots[0].load_snapshot();
        assert_eq!(
            snap.overruns,
            0,
            "192k -> {dst_rate} ({sink_drift_ppm} ppm) suffered {} ring overruns (fill={}/{cap_frames})",
            snap.overruns,
            cons.slots()
        );
        assert_eq!(
            snap.underruns, 0,
            "192k -> {dst_rate} ({sink_drift_ppm} ppm) suffered {} underruns",
            snap.underruns
        );
        assert!(
            cons.slots() <= target_frames + 1_000,
            "192k -> {dst_rate} ({sink_drift_ppm} ppm) fill drifted uncontrolled: fill={} > {}",
            cons.slots(),
            target_frames + 1_000
        );

        let _ = fanout.drain_for_shutdown();
    }
}
