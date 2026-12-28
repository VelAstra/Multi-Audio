use multi_audio::core::pipeline::{
    CaptureControlCmd, CaptureFanOut, SinkDspProcessor, SinkSlotProducer,
};
use multi_audio::core::types::{SharedTelemetryTable, SinkRuntimeState};
use std::sync::atomic::Ordering;

fn peak_abs(buf: &[f32]) -> f32 {
    buf.iter().fold(0.0_f32, |acc, &x| acc.max(x.abs()))
}

#[test]
fn live_telemetry_param_updates_propagate_to_sink_dsp() {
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
    telemetry.slots[0].store_params(100, false, 0);
    telemetry.slots[0].store_target_fill_frames(1440);

    let mut dsp = SinkDspProcessor::new(48_000, 48_000, 1440);
    let mut phase = 0.0_f64;
    let mut render_buf = vec![0.0_f32; 480 * 2];

    let mut push_480 = |rate_hz: u32, fanout: &mut CaptureFanOut| {
        let mut chunk = [[0.0_f32; 2]; 480];
        let step = 2.0 * core::f64::consts::PI * 1000.0 / f64::from(rate_hz);
        for frame in &mut chunk {
            let s = (0.4 * phase.sin()) as f32;
            *frame = [s, s];
            phase += step;
        }
        fanout.process_capture_quantum(&chunk, false, &telemetry.master, &telemetry.slots);
    };

    // Prime buffer (~40 ms)
    for _ in 0..4 {
        push_480(48_000, &mut fanout);
    }

    // 1. Steady 100% volume
    for _ in 0..3 {
        push_480(48_000, &mut fanout);
        let silent = dsp.process_render_quantum(
            &mut cons,
            480,
            2,
            &mut render_buf,
            &telemetry.slots[0],
            &telemetry.master,
        );
        assert!(!silent);
    }
    let peak_100 = peak_abs(&render_buf);
    assert!((0.35..=0.45).contains(&peak_100), "peak_100={peak_100}");

    // 2. SetSinkVolume -> 50%
    telemetry.slots[0].store_params(50, false, 0);
    for _ in 0..3 {
        push_480(48_000, &mut fanout);
        dsp.process_render_quantum(
            &mut cons,
            480,
            2,
            &mut render_buf,
            &telemetry.slots[0],
            &telemetry.master,
        );
    }
    let peak_50 = peak_abs(&render_buf);
    assert!((0.16..=0.24).contains(&peak_50), "peak_50={peak_50}");

    // 3. SetSinkMuted -> true -> ramps down and returns silent=true
    telemetry.slots[0].store_params(50, true, 0);
    let mut last_silent = false;
    for _ in 0..4 {
        push_480(48_000, &mut fanout);
        last_silent = dsp.process_render_quantum(
            &mut cons,
            480,
            2,
            &mut render_buf,
            &telemetry.slots[0],
            &telemetry.master,
        );
    }
    assert!(last_silent);
    assert!(peak_abs(&render_buf) <= 1e-6);

    // 4. Unmute + SetMasterMute -> true -> stays silent
    telemetry.slots[0].store_params(100, false, 0);
    telemetry.master.master_muted.store(true, Ordering::Relaxed);
    for _ in 0..3 {
        push_480(48_000, &mut fanout);
        last_silent = dsp.process_render_quantum(
            &mut cons,
            480,
            2,
            &mut render_buf,
            &telemetry.slots[0],
            &telemetry.master,
        );
    }
    assert!(last_silent);

    // 5. Unmute master + SetSinkDelayMs(25 ms) + UpdateSourceSampleRate(96_000 Hz)
    telemetry
        .master
        .master_muted
        .store(false, Ordering::Relaxed);
    telemetry.slots[0].store_params(100, false, 25);
    cmd_tx
        .push(CaptureControlCmd::UpdateSourceSampleRate(96_000))
        .unwrap();

    for _ in 0..10 {
        push_480(96_000, &mut fanout);
        push_480(96_000, &mut fanout);
        last_silent = dsp.process_render_quantum(
            &mut cons,
            480,
            2,
            &mut render_buf,
            &telemetry.slots[0],
            &telemetry.master,
        );
    }
    assert!(!last_silent);
    assert_eq!(telemetry.master.load_snapshot().src_sample_rate_hz, 96_000);
    assert!(peak_abs(&render_buf) > 0.25);

    let _ = fanout.drain_for_shutdown();
}

#[test]
fn source_sample_rate_step_up_44100_to_192000_reallocates_bt_ring_without_overruns() {
    use multi_audio::core::types::DeviceTransportKind;

    let bt = DeviceTransportKind::BluetoothA2dp;
    assert_eq!(bt.ring_capacity_ms(), 480);
    assert_eq!(bt.concurrent_bt_target_fill_ms(), 140);

    // 1. Start at 44_100 Hz with BT 480 ms ring and 140 ms concurrent-BT target fill.
    let sr_low = 44_100_u32;
    let cap_44 =
        ((u64::from(bt.ring_capacity_ms()) * u64::from(sr_low)).div_ceil(1000) as usize).max(2048);
    let target_44 = ((u64::from(bt.concurrent_bt_target_fill_ms()) * u64::from(sr_low)) / 1000)
        .max(64) as usize;
    assert_eq!(cap_44, 21_168);
    assert_eq!(target_44, 6_174);
    assert!(target_44 < cap_44);

    let telemetry = SharedTelemetryTable::new(sr_low);
    let (mut cmd_tx, cmd_rx) = rtrb::RingBuffer::<CaptureControlCmd>::new(32);
    let (retired_tx, mut retired_rx) = rtrb::RingBuffer::<SinkSlotProducer>::new(32);
    let mut fanout = CaptureFanOut::new(cmd_rx, retired_tx, sr_low);

    let (prod_44, mut cons_44) = rtrb::RingBuffer::<[f32; 2]>::new(cap_44);
    cmd_tx
        .push(CaptureControlCmd::AddSink(SinkSlotProducer {
            slot_id: 1,
            telemetry_slot: 0,
            producer: prod_44,
        }))
        .unwrap();

    telemetry.slots[0].set_state(SinkRuntimeState::ActiveStreaming);
    telemetry.slots[0].store_params(100, false, 0);
    telemetry.slots[0].store_target_fill_frames(target_44 as u32);

    let mut dsp = SinkDspProcessor::new(sr_low, 48_000, target_44);
    let mut phase = 0.0_f64;
    let mut render_buf = vec![0.0_f32; 480 * 2];

    let mut push_frames = |rate_hz: u32, count: usize, fanout: &mut CaptureFanOut| {
        let step = 2.0 * core::f64::consts::PI * 1000.0 / f64::from(rate_hz);
        let mut chunk = vec![[0.0_f32; 2]; count];
        for frame in &mut chunk {
            let s = (0.35 * phase.sin()) as f32;
            *frame = [s, s];
            phase += step;
        }
        fanout.process_capture_quantum(&chunk, false, &telemetry.master, &telemetry.slots);
    };

    // Prime ~140 ms at 44_100 Hz (14 * 441 = 6174 frames) and render a few quanta.
    for _ in 0..14 {
        push_frames(sr_low, 441, &mut fanout);
    }
    for _ in 0..10 {
        push_frames(sr_low, 441, &mut fanout);
        let silent = dsp.process_render_quantum(
            &mut cons_44,
            480,
            2,
            &mut render_buf,
            &telemetry.slots[0],
            &telemetry.master,
        );
        assert!(!silent);
    }
    assert_eq!(telemetry.slots[0].load_snapshot().overruns, 0);

    // 2. Step up source sample rate: 44_100 -> 192_000 Hz.
    //    Retire old ring, update source sample rate, and re-allocate BT 480 ms ring:
    //    ceil(0.480 * 192_000) = 92_160 frames; 140 ms target_fill_frames = 26_880 frames.
    let sr_high = 192_000_u32;
    let cap_192 =
        ((u64::from(bt.ring_capacity_ms()) * u64::from(sr_high)).div_ceil(1000) as usize).max(2048);
    let target_192 = ((u64::from(bt.concurrent_bt_target_fill_ms()) * u64::from(sr_high)) / 1000)
        .max(64) as usize;
    assert_eq!(cap_192, 92_160);
    assert_eq!(target_192, 26_880);
    assert!(target_192 < cap_192);

    cmd_tx
        .push(CaptureControlCmd::RetireSink { slot_id: 1 })
        .unwrap();
    cmd_tx
        .push(CaptureControlCmd::UpdateSourceSampleRate(sr_high))
        .unwrap();

    let (prod_192, mut cons_192) = rtrb::RingBuffer::<[f32; 2]>::new(cap_192);
    telemetry.slots[0].store_target_fill_frames(target_192 as u32);
    cmd_tx
        .push(CaptureControlCmd::AddSink(SinkSlotProducer {
            slot_id: 2,
            telemetry_slot: 0,
            producer: prod_192,
        }))
        .unwrap();

    // Prime ~140 ms at 192_000 Hz (14 * 1920 = 26_880 frames) in 480-frame quanta.
    for _ in 0..56 {
        push_frames(sr_high, 480, &mut fanout);
    }

    let retired = retired_rx
        .pop()
        .expect("old 44.1 kHz sink producer should be retired");
    assert_eq!(retired.slot_id, 1);
    drop(retired);
    drop(cons_44);

    // Run 30 cycles of 10 ms (4 * 480 capture frames @ 192 kHz -> 480 render frames @ 48 kHz).
    let mut last_silent = true;
    for _ in 0..30 {
        for _ in 0..4 {
            push_frames(sr_high, 480, &mut fanout);
        }
        last_silent = dsp.process_render_quantum(
            &mut cons_192,
            480,
            2,
            &mut render_buf,
            &telemetry.slots[0],
            &telemetry.master,
        );
        assert!(render_buf.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
    }

    assert!(!last_silent);
    assert_eq!(telemetry.master.load_snapshot().src_sample_rate_hz, 192_000);
    assert_eq!(telemetry.slots[0].load_snapshot().overruns, 0);
    assert!(peak_abs(&render_buf) > 0.2);

    let drained = fanout.drain_for_shutdown();
    assert_eq!(drained.len(), 1);
    assert_eq!(drained[0].slot_id, 2);
}
