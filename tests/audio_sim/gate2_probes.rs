use crate::alloc_guard::assert_zero_allocs;
use multi_audio::core::pipeline::{
    CaptureControlCmd, CaptureFanOut, SinkDspProcessor, SinkSlotProducer,
};
use multi_audio::core::types::{SharedTelemetryTable, SinkRuntimeState, SinkTelemetryHandle};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Weak};

#[test]
fn gate2_probe_128_sinks_zero_alloc_and_iterative_drop_5000_nodes() {
    const N: usize = 128;
    let src_rate = 48_000u32;
    let telemetry = SharedTelemetryTable::new(src_rate);
    let (mut cmd_tx, cmd_rx) = rtrb::RingBuffer::<CaptureControlCmd>::new(N * 2);
    // Small retired ring (cap 4) to also exercise pending_retire_head under N=128 load.
    let (retired_tx, mut retired_rx) = rtrb::RingBuffer::<SinkSlotProducer>::new(4);
    let mut fanout = CaptureFanOut::new(cmd_rx, retired_tx, src_rate);

    let mut handles = Vec::with_capacity(N);
    let mut consumers = Vec::with_capacity(N);
    for slot_id in 1..=(N as u64) {
        let handle = SinkTelemetryHandle::new_inactive();
        handle.set_state(SinkRuntimeState::ActiveStreaming);
        let (prod, cons) = rtrb::RingBuffer::<[f32; 2]>::new(4096);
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

    let cap_buf = vec![[0.2_f32, -0.2_f32]; 480];
    assert_zero_allocs("gate2_128_sinks_process_capture_quantum", || {
        for i in 0..8 {
            fanout.process_capture_quantum(&cap_buf, i == 7, &telemetry.master);
        }
    });

    assert_eq!(fanout.active_count(), N);
    for (idx, cons) in consumers.iter().enumerate() {
        assert_eq!(cons.slots(), 480 * 8, "sink {idx} missing frames");
        assert_eq!(handles[idx].load_snapshot().overruns, 0);
    }

    // Retire 16 sinks while retired_tx cap=4 inside assert_zero_allocs, then flush off-thread.
    for slot_id in 1..=16_u64 {
        cmd_tx
            .push(CaptureControlCmd::RetireSink { slot_id })
            .unwrap();
    }
    assert_zero_allocs("gate2_128_sinks_retire_16_with_pending_overflow", || {
        fanout.process_capture_quantum(&cap_buf, false, &telemetry.master);
    });
    assert_eq!(fanout.active_count(), N - 16);

    let mut retired_ids = Vec::new();
    for _ in 0..8 {
        while let Ok(retired) = retired_rx.pop() {
            retired_ids.push(retired.slot_id());
        }
        assert_zero_allocs("gate2_128_sinks_flush_pending_retire", || {
            fanout.process_capture_quantum(&[], true, &telemetry.master);
        });
    }
    while let Ok(retired) = retired_rx.pop() {
        retired_ids.push(retired.slot_id());
    }
    retired_ids.sort_unstable();
    assert_eq!(retired_ids, (1..=16_u64).collect::<Vec<_>>());

    let drained = fanout.drain_for_shutdown();
    assert_eq!(drained.len(), N - 16);

    // Probe iterative Drop on 5,120 chained nodes (2,560 active + 2,560 pending_retire) on a 256 KiB stack.
    let drop_handle = std::thread::Builder::new()
        .name("gate2-iterative-drop-probe".to_string())
        .stack_size(256 * 1024)
        .spawn(|| {
            const TOTAL_NODES: usize = 5_120;
            const RETIRE_NODES: usize = 2_560;
            let telem = SharedTelemetryTable::new(48_000);
            let (mut tx, rx) = rtrb::RingBuffer::<CaptureControlCmd>::new(TOTAL_NODES + 16);
            // Capacity 1 ensures 2,559 nodes remain in pending_retire_head when dropped.
            let (r_tx, _r_rx) = rtrb::RingBuffer::<SinkSlotProducer>::new(1);
            let mut fo = CaptureFanOut::new(rx, r_tx, 48_000);

            for id in 1..=(TOTAL_NODES as u64) {
                let (prod, _cons) = rtrb::RingBuffer::<[f32; 2]>::new(16);
                tx.push(CaptureControlCmd::AddSink(SinkSlotProducer::new(
                    id,
                    SinkTelemetryHandle::new_inactive(),
                    prod,
                )))
                .unwrap();
            }
            fo.process_capture_quantum(&[], true, &telem.master);
            assert_eq!(fo.active_count(), TOTAL_NODES);

            for id in 1..=(RETIRE_NODES as u64) {
                tx.push(CaptureControlCmd::RetireSink { slot_id: id })
                    .unwrap();
            }
            fo.process_capture_quantum(&[], true, &telem.master);
            assert_eq!(fo.active_count(), TOTAL_NODES - RETIRE_NODES);

            // Drop `CaptureFanOut` directly with 2,560 active + 2,559 pending_retire nodes.
            drop(fo);
        })
        .expect("failed to spawn 256 KiB stack probe thread");

    drop_handle
        .join()
        .expect("CaptureFanOut iterative Drop overflowed 256 KiB stack");
}

#[test]
fn gate2_probe_off_thread_arc_and_box_reclamation_and_render_rate_change() {
    let src_rate = 48_000u32;
    let telemetry = SharedTelemetryTable::new(src_rate);
    let (mut cmd_tx, cmd_rx) = rtrb::RingBuffer::<CaptureControlCmd>::new(64);
    // Tiny retired ring (cap 1) so retired nodes pile up in pending_retire_head without dropping.
    let (retired_tx, mut retired_rx) = rtrb::RingBuffer::<SinkSlotProducer>::new(1);
    let mut fanout = CaptureFanOut::new(cmd_rx, retired_tx, src_rate);

    let mut weaks: Vec<Weak<_>> = Vec::new();
    for slot_id in 1..=20_u64 {
        let handle = SinkTelemetryHandle::new_inactive();
        weaks.push(Arc::downgrade(handle.as_arc()));
        let (prod, _cons) = rtrb::RingBuffer::<[f32; 2]>::new(1024);
        cmd_tx
            .push(CaptureControlCmd::AddSink(SinkSlotProducer::new(
                slot_id, handle, prod,
            )))
            .unwrap();
        // Caller drops its `SinkTelemetryHandle` so `Arc::strong_count == 1` inside `SinkSlotProducer`.
    }
    assert!(weaks.iter().all(|w| w.strong_count() == 1));

    // Also stage a replacement for slot_id=1 and retire slots 2..=12, plus UpdateSourceSampleRate.
    let repl_handle = SinkTelemetryHandle::new_inactive();
    let repl_weak = Arc::downgrade(repl_handle.as_arc());
    let (repl_prod, mut repl_cons) = rtrb::RingBuffer::<[f32; 2]>::new(16_384);
    cmd_tx
        .push(CaptureControlCmd::AddSink(SinkSlotProducer::new(
            1,
            repl_handle,
            repl_prod,
        )))
        .unwrap();

    let cap_buf = vec![[0.25_f32, -0.25_f32]; 480];
    assert_zero_allocs(
        "gate2_arc_box_fanout_add_replace_retire_rate_change",
        || {
            fanout.process_capture_quantum(&cap_buf, false, &telemetry.master);
        },
    );

    for slot_id in 2..=12_u64 {
        cmd_tx
            .push(CaptureControlCmd::RetireSink { slot_id })
            .unwrap();
    }
    cmd_tx
        .push(CaptureControlCmd::UpdateSourceSampleRate(96_000))
        .unwrap();
    assert_zero_allocs("gate2_arc_box_fanout_retire_overflow_and_rate", || {
        fanout.process_capture_quantum(&cap_buf, false, &telemetry.master);
    });

    // Every single handle (including old slot 1 and slots 2..=12 in retired_tx / pending_retire_head)
    // MUST still have strong_count == 1 (zero deallocations happened on capture thread).
    assert!(
        weaks.iter().all(|w| w.strong_count() == 1),
        "an Arc<AtomicSinkTelemetry> reached strong_count == 0 inside CaptureFanOut"
    );
    assert_eq!(repl_weak.strong_count(), 1);

    // Pop retired nodes one-by-one across capture quanta (zero allocs/deallocs inside CaptureFanOut).
    let mut retired_slots = Vec::new();
    for _ in 0..16 {
        while let Ok(retired) = retired_rx.pop() {
            let id = retired.slot_id();
            retired_slots.push(id);
            // Still alive until dropped off-thread here.
            assert_eq!(weaks[(id - 1) as usize].strong_count(), 1);
            drop(retired);
            assert_eq!(weaks[(id - 1) as usize].strong_count(), 0);
        }
        assert_zero_allocs("gate2_arc_box_fanout_flush_pending", || {
            fanout.process_capture_quantum(&cap_buf, false, &telemetry.master);
        });
    }
    retired_slots.sort_unstable();
    assert_eq!(retired_slots, (1..=12_u64).collect::<Vec<_>>());

    // Remaining active slots 13..=20 + replacement slot 1 still alive.
    assert!(weaks[12..20].iter().all(|w| w.strong_count() == 1));
    assert_eq!(repl_weak.strong_count(), 1);

    // Probe SinkDspProcessor::process_render_quantum with zero allocs across runtime src_rate changes.
    let render_telem = SinkTelemetryHandle::new_inactive();
    render_telem.set_state(SinkRuntimeState::ActiveStreaming);
    render_telem.store_params(200, false, 500);
    render_telem.store_target_fill_frames(1440);
    let mut dsp = SinkDspProcessor::new(48_000, 48_000, 1440);
    let mut out_buf = vec![0.0_f32; 1024 * 2];

    assert_zero_allocs("gate2_sink_dsp_src_rate_transitions", || {
        for &(rate, muted, delay_ms) in &[
            (48_000_u32, false, 500_u16),
            (192_000_u32, false, 500_u16),
            (16_000_u32, true, 120_u16),
            (48_000_u32, false, 0_u16),
        ] {
            telemetry
                .master
                .src_sample_rate_hz
                .store(rate, Ordering::Relaxed);
            render_telem.store_params(200, muted, delay_ms);
            let _ = dsp.process_render_quantum(
                &mut repl_cons,
                1024,
                2,
                &mut out_buf,
                &render_telem,
                &telemetry.master,
            );
        }
    });
    assert!(out_buf.iter().all(|s| s.is_finite() && s.abs() <= 1.0));

    // Reclaim remaining active slots off-thread via drain_for_shutdown().
    let drained = fanout.drain_for_shutdown();
    assert_eq!(drained.len(), 9);
    drop(drained);
    assert!(weaks.iter().all(|w| w.strong_count() == 0));
    assert_eq!(repl_weak.strong_count(), 0);
}
