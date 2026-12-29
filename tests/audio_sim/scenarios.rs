use crate::alloc_guard::assert_zero_allocs;
use crate::generators::{
    FaultStreamGenerator, LogChirpGenerator, MultiToneGenerator, SineGenerator,
    UnitImpulseGenerator,
};
use crate::metrics::{
    assert_strictly_finite_bounded, find_peak_index, hann_fft_thd_n_db, max_sample_step, rms,
};
use crate::virtual_sinks::{JitterMode, VirtualRenderSink};
use multi_audio::core::pipeline::{
    CaptureControlCmd, CaptureFanOut, CaptureSource, RenderSink, SinkDspProcessor, SinkFault,
    SinkSlotProducer,
};
use multi_audio::core::types::{
    DeviceTransportKind, SharedTelemetryTable, SinkRuntimeState, SinkTelemetryHandle,
};
use std::sync::atomic::Ordering;

fn frames_for_ms(sample_rate_hz: u32, ms: u32) -> usize {
    ((u64::from(sample_rate_hz) * u64::from(ms)).div_ceil(1000)) as usize
}

struct SimSinkHarness {
    slot_id: u64,
    telemetry: SinkTelemetryHandle,
    consumer: rtrb::Consumer<[f32; 2]>,
    dsp: SinkDspProcessor,
    virtual_sink: VirtualRenderSink,
    scratch: Vec<f32>,
}

impl SimSinkHarness {
    #[allow(clippy::too_many_arguments)]
    fn create(
        slot_id: u64,
        src_rate: u32,
        dst_rate: u32,
        dst_channels: u16,
        transport: DeviceTransportKind,
        concurrent_bt: bool,
        delay_ms: u16,
        drift_ppm: f64,
        bt_air_latency_ms: f64,
        jitter_mode: JitterMode,
        cmd_tx: &mut rtrb::Producer<CaptureControlCmd>,
        pre_fill_silence: bool,
    ) -> Self {
        let target_ms = if concurrent_bt {
            transport.concurrent_bt_target_fill_ms()
        } else {
            transport.baseline_target_fill_ms()
        };
        let pre_fill_frames = if pre_fill_silence {
            frames_for_ms(src_rate, target_ms).max(128)
        } else {
            0
        };
        Self::create_with_initial_fill(
            slot_id,
            src_rate,
            dst_rate,
            dst_channels,
            transport,
            concurrent_bt,
            delay_ms,
            drift_ppm,
            bt_air_latency_ms,
            jitter_mode,
            cmd_tx,
            pre_fill_frames,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn create_with_initial_fill(
        slot_id: u64,
        src_rate: u32,
        dst_rate: u32,
        dst_channels: u16,
        transport: DeviceTransportKind,
        concurrent_bt: bool,
        delay_ms: u16,
        drift_ppm: f64,
        bt_air_latency_ms: f64,
        jitter_mode: JitterMode,
        cmd_tx: &mut rtrb::Producer<CaptureControlCmd>,
        pre_fill_frames: usize,
    ) -> Self {
        let cap_ms = transport.ring_capacity_ms();
        let target_ms = if concurrent_bt {
            transport.concurrent_bt_target_fill_ms()
        } else {
            transport.baseline_target_fill_ms()
        };

        let cap_frames = frames_for_ms(src_rate, cap_ms).max(512);
        let target_frames = frames_for_ms(src_rate, target_ms).max(128);
        let clamped_pre_fill = pre_fill_frames.min(cap_frames);

        let (mut prod, cons) = rtrb::RingBuffer::<[f32; 2]>::new(cap_frames);
        if clamped_pre_fill > 0 {
            if let Ok(chunk) = prod.write_chunk_uninit(clamped_pre_fill) {
                chunk.fill_from_iter(std::iter::repeat_n([0.0_f32, 0.0_f32], clamped_pre_fill));
            }
        }

        let telemetry = SinkTelemetryHandle::new_inactive();
        telemetry.reset_metrics();
        telemetry.set_state(SinkRuntimeState::ActiveStreaming);
        telemetry.store_params(100, false, delay_ms);
        telemetry.store_target_fill_frames(target_frames as u32);

        cmd_tx
            .push(CaptureControlCmd::AddSink(SinkSlotProducer::new(
                slot_id,
                telemetry.clone(),
                prod,
            )))
            .unwrap();

        let dsp = SinkDspProcessor::new(src_rate, dst_rate, target_frames);
        let virtual_sink = VirtualRenderSink::new(
            dst_rate,
            dst_channels,
            drift_ppm,
            bt_air_latency_ms,
            jitter_mode,
        );

        Self {
            slot_id,
            telemetry,
            consumer: cons,
            dsp,
            virtual_sink,
            scratch: vec![0.0_f32; 16_384 * usize::from(dst_channels.max(1))],
        }
    }

    fn tick(&mut self, dt_sec: f64, telemetry: &SharedTelemetryTable) -> Result<(), SinkFault> {
        let frames = self.virtual_sink.next_consume_frames(dt_sec);
        if frames == 0 {
            return Ok(());
        }
        let ch = usize::from(self.virtual_sink.channels());
        let needed_len = frames * ch;
        if self.scratch.len() < needed_len {
            self.scratch.resize(needed_len, 0.0);
        }
        let slice = &mut self.scratch[..needed_len];
        let silent = self.dsp.process_render_quantum(
            &mut self.consumer,
            frames,
            ch,
            slice,
            &self.telemetry,
            &telemetry.master,
        );
        self.virtual_sink.consume_frames(slice, silent)
    }

    fn tick_zero_alloc(
        &mut self,
        dt_sec: f64,
        telemetry: &SharedTelemetryTable,
    ) -> Result<(), SinkFault> {
        let frames = self.virtual_sink.next_consume_frames(dt_sec);
        if frames == 0 {
            return Ok(());
        }
        let ch = usize::from(self.virtual_sink.channels());
        let needed_len = frames * ch;
        if self.scratch.len() < needed_len {
            self.scratch.resize(needed_len, 0.0);
        }
        let slice = &mut self.scratch[..needed_len];
        let dsp = &mut self.dsp;
        let consumer = &mut self.consumer;
        let sink_telem = &self.telemetry;
        let master = &telemetry.master;
        let silent = assert_zero_allocs("SinkDspProcessor::process_render_quantum", || {
            dsp.process_render_quantum(consumer, frames, ch, slice, sink_telem, master)
        });
        self.virtual_sink.consume_frames(slice, silent)
    }
}

#[test]
fn sim_01_mixed_rates_and_profiles_thd_n_and_hfp_downmix() {
    let src_rate = 48_000u32;
    let telemetry = SharedTelemetryTable::new(src_rate);
    let (mut cmd_tx, cmd_rx) = rtrb::RingBuffer::<CaptureControlCmd>::new(64);
    let (retired_tx, _retired_rx) = rtrb::RingBuffer::<SinkSlotProducer>::new(32);
    let mut fanout = CaptureFanOut::new(cmd_rx, retired_tx, src_rate);

    let mut sinks = vec![
        SimSinkHarness::create(
            1,
            src_rate,
            48_000,
            2,
            DeviceTransportKind::BuiltInSpeakers,
            false,
            0,
            0.0,
            0.0,
            JitterMode::Steady,
            &mut cmd_tx,
            true,
        ),
        SimSinkHarness::create(
            2,
            src_rate,
            44_100,
            2,
            DeviceTransportKind::BluetoothA2dp,
            false,
            0,
            0.0,
            0.0,
            JitterMode::Steady,
            &mut cmd_tx,
            true,
        ),
        SimSinkHarness::create(
            3,
            src_rate,
            96_000,
            2,
            DeviceTransportKind::UsbAudio,
            false,
            0,
            0.0,
            0.0,
            JitterMode::Steady,
            &mut cmd_tx,
            true,
        ),
        SimSinkHarness::create(
            4,
            src_rate,
            16_000,
            1,
            DeviceTransportKind::BluetoothHfp,
            false,
            0,
            0.0,
            0.0,
            JitterMode::Steady,
            &mut cmd_tx,
            true,
        ),
    ];

    let mut gen = SineGenerator::new(src_rate, 1000.0, 0.5);
    let mut cap_buf = vec![[0.0_f32; 2]; 480]; // 10 ms quanta
    let dt_sec = 0.01_f64;

    // 60 s of virtual audio = 6000 quanta
    for _ in 0..6_000 {
        let (n, silent) = gen.next_quantum(&mut cap_buf);
        fanout.process_capture_quantum(&cap_buf[..n], silent, &telemetry.master);
        for sink in &mut sinks {
            sink.tick(dt_sec, &telemetry).unwrap();
        }
    }

    for (idx, sink) in sinks.iter().enumerate() {
        let snap = sink.telemetry.load_snapshot();
        assert_eq!(snap.underruns, 0, "sink {idx} underruns={}", snap.underruns);
        assert_eq!(snap.overruns, 0, "sink {idx} overruns={}", snap.overruns);
        assert_strictly_finite_bounded(&sink.virtual_sink.rendered, &format!("SIM-01 sink {idx}"));

        let ch0 = sink.virtual_sink.channel_samples(0);
        let thd_n = hann_fft_thd_n_db(&ch0, sink.virtual_sink.sample_rate(), 1000.0, 16_384);
        assert!(
            thd_n < -70.0,
            "SIM-01 sink {idx} ({} Hz, {} ch) THD+N = {thd_n:.2} dB (expected < -70 dB)",
            sink.virtual_sink.sample_rate(),
            sink.virtual_sink.channels()
        );
    }

    let _ = fanout.drain_for_shutdown();

    // Verify HFP mono (L+R)*0.5 downmix energy and 48k -> 16k log-chirp anti-aliasing
    let telemetry2 = SharedTelemetryTable::new(src_rate);
    let (mut cmd_tx2, cmd_rx2) = rtrb::RingBuffer::<CaptureControlCmd>::new(16);
    let (retired_tx2, _retired_rx2) = rtrb::RingBuffer::<SinkSlotProducer>::new(32);
    let mut fanout2 = CaptureFanOut::new(cmd_rx2, retired_tx2, src_rate);
    let mut hfp_sink = SimSinkHarness::create(
        10,
        src_rate,
        16_000,
        1,
        DeviceTransportKind::BluetoothHfp,
        false,
        0,
        0.0,
        0.0,
        JitterMode::Steady,
        &mut cmd_tx2,
        true,
    );

    // Asymmetric stereo: L = 0.8 sin, R = 0.0 -> (L+R)*0.5 = 0.4 sin -> RMS = 0.4 / sqrt(2) = 0.2828
    let mut asym_gen = SineGenerator::new_stereo(src_rate, 1000.0, 0.8, 0.0);
    for _ in 0..200 {
        let (n, silent) = asym_gen.next_quantum(&mut cap_buf);
        fanout2.process_capture_quantum(&cap_buf[..n], silent, &telemetry2.master);
        hfp_sink.tick(dt_sec, &telemetry2).unwrap();
    }
    let tail = &hfp_sink.virtual_sink.rendered[hfp_sink.virtual_sink.rendered.len() / 2..];
    let expected_rms = 0.4_f64 / 2.0_f64.sqrt();
    let actual_rms = rms(tail);
    assert!(
        (actual_rms - expected_rms).abs() < 0.02,
        "HFP downmix RMS mismatch: actual={actual_rms:.4}, expected={expected_rms:.4}"
    );

    // Feed 20 Hz - 20 kHz log chirp to HFP (Nyquist = 8 kHz) and verify finite bounded anti-aliased output
    let mut hfp_chirp_sink = SimSinkHarness::create(
        11,
        src_rate,
        16_000,
        1,
        DeviceTransportKind::BluetoothHfp,
        false,
        0,
        0.0,
        0.0,
        JitterMode::Steady,
        &mut cmd_tx2,
        true,
    );
    let mut chirp = LogChirpGenerator::new(src_rate, 20.0, 20_000.0, 2.5, 0.5);
    for _ in 0..250 {
        let (n, silent) = chirp.next_quantum(&mut cap_buf);
        fanout2.process_capture_quantum(&cap_buf[..n], silent, &telemetry2.master);
        hfp_chirp_sink.tick(dt_sec, &telemetry2).unwrap();
    }
    assert_strictly_finite_bounded(&hfp_chirp_sink.virtual_sink.rendered, "SIM-01 HFP chirp");
    // In the final 100 ms (after 80 ms ring buffer lag -> f > 12 kHz, well above 8 kHz HFP Nyquist),
    // anti-aliasing filter attenuates stopband energy by > 50 dB.
    let len = hfp_chirp_sink.virtual_sink.rendered.len();
    let stopband_rms = rms(&hfp_chirp_sink.virtual_sink.rendered[len - 1_600..]);
    assert!(
        stopband_rms < 0.002,
        "HFP anti-aliasing stopband RMS too high: {stopband_rms:.5}"
    );

    let _ = fanout2.drain_for_shutdown();
}

fn run_sim_02_drift_case(initial_fill_frames: usize) {
    let src_rate = 48_000u32;
    let telemetry = SharedTelemetryTable::new(src_rate);
    let (mut cmd_tx, cmd_rx) = rtrb::RingBuffer::<CaptureControlCmd>::new(64);
    let (retired_tx, _retired_rx) = rtrb::RingBuffer::<SinkSlotProducer>::new(32);
    let mut fanout = CaptureFanOut::new(cmd_rx, retired_tx, src_rate);

    let drifts = [350.0_f64, -350.0_f64, 0.0_f64];
    let mut sinks: Vec<SimSinkHarness> = drifts
        .iter()
        .enumerate()
        .map(|(i, &ppm)| {
            SimSinkHarness::create_with_initial_fill(
                (i + 1) as u64,
                src_rate,
                48_000,
                2,
                DeviceTransportKind::UsbAudio,
                false,
                0,
                ppm,
                0.0,
                JitterMode::Steady,
                &mut cmd_tx,
                initial_fill_frames,
            )
        })
        .collect();

    let mut gen = SineGenerator::new(src_rate, 440.0, 0.3);
    let mut cap_buf = vec![[0.0_f32; 2]; 480];
    let dt_sec = 0.01_f64;

    let ring_cap = frames_for_ms(src_rate, DeviceTransportKind::UsbAudio.ring_capacity_ms());
    let target_frames = frames_for_ms(
        src_rate,
        DeviceTransportKind::UsbAudio.baseline_target_fill_ms(),
    );
    assert_eq!(target_frames, 1_440);
    let target_pct = (target_frames as f64) * 100.0 / (ring_cap as f64);

    // Drain AddSink commands on capture fan-out before starting the 300 s virtual clock.
    fanout.process_capture_quantum(&[], false, &telemetry.master);

    // 300 s of virtual audio = 30,000 quanta of 10 ms
    // Render ticks first from `initial_fill_frames` so `DriftPiController` observes the initial
    // watermark before capture tops the ring back up.
    for step in 0..30_000 {
        for sink in &mut sinks {
            sink.tick(dt_sec, &telemetry).unwrap();
        }
        let (n, silent) = gen.next_quantum(&mut cap_buf);
        fanout.process_capture_quantum(&cap_buf[..n], silent, &telemetry.master);

        // After 200 s convergence window, buffer fill must stay within +/- 5% of target
        if step >= 20_000 {
            for (i, sink) in sinks.iter().enumerate() {
                let fill_frames = sink.consumer.slots() as f64;
                let err_pct =
                    ((fill_frames - target_frames as f64) / target_frames as f64).abs() * 100.0;
                assert!(
                    err_pct <= 5.0,
                    "SIM-02 (init={initial_fill_frames}) sink {i} ({} ppm) step={step}: fill={fill_frames} target={target_frames} (target_pct={target_pct:.1}%), err={err_pct:.2}%",
                    drifts[i]
                );
            }
        }
    }

    for (i, sink) in sinks.iter().enumerate() {
        let snap = sink.telemetry.load_snapshot();
        assert_eq!(
            snap.underruns, 0,
            "SIM-02 (init={initial_fill_frames}) sink {i} underruns={}",
            snap.underruns
        );
        assert_eq!(
            snap.overruns, 0,
            "SIM-02 (init={initial_fill_frames}) sink {i} overruns={}",
            snap.overruns
        );
        let expected_ppm_x10 = (-drifts[i] * 10.0).round() as i16;
        assert!(
            (snap.drift_ppm_x10 - expected_ppm_x10).abs() <= 50,
            "SIM-02 (init={initial_fill_frames}) sink {i} drift_ppm_x10={} (expected ~{expected_ppm_x10})",
            snap.drift_ppm_x10
        );
    }

    let _ = fanout.drain_for_shutdown();
}

#[test]
fn sim_02_clock_drift_stress_300s_convergence() {
    run_sim_02_drift_case(1_440);
}

#[test]
fn sim_02_clock_drift_initial_excess_33pct_300s_convergence() {
    // Cover +33% initial fill excess (1920 frames vs 1440 target) under +350 / -350 / 0 ppm drift.
    run_sim_02_drift_case(1_920);
}

#[test]
fn sim_03_concurrent_bt_jitter_and_wired_impulse_alignment() {
    let src_rate = 48_000u32;
    let telemetry = SharedTelemetryTable::new(src_rate);
    let (mut cmd_tx, cmd_rx) = rtrb::RingBuffer::<CaptureControlCmd>::new(64);
    let (retired_tx, _retired_rx) = rtrb::RingBuffer::<SinkSlotProducer>::new(32);
    let mut fanout = CaptureFanOut::new(cmd_rx, retired_tx, src_rate);

    // 2 BT sinks (target_fill = 140 ms + simulated 70 ms BT air latency = 210 ms)
    // + 1 Wired sink (target_fill = 30 ms + 180 ms DelayLine = 210 ms)
    let mut sinks = vec![
        SimSinkHarness::create(
            1,
            src_rate,
            48_000,
            2,
            DeviceTransportKind::BluetoothA2dp,
            true,
            0,
            0.0,
            70.0,
            JitterMode::BurstyBt {
                max_stall_quanta: 6, // 0..60 ms bursts
                seed: 0x000D_EADB_EEF1,
            },
            &mut cmd_tx,
            true,
        ),
        SimSinkHarness::create(
            2,
            src_rate,
            44_100,
            2,
            DeviceTransportKind::BluetoothA2dp,
            true,
            0,
            0.0,
            70.0,
            JitterMode::BurstyBt {
                max_stall_quanta: 6, // 0..60 ms bursts
                seed: 0x000C_AFEB_ABE2,
            },
            &mut cmd_tx,
            true,
        ),
        SimSinkHarness::create(
            3,
            src_rate,
            48_000,
            2,
            DeviceTransportKind::BuiltInSpeakers,
            false,
            180,
            0.0,
            0.0,
            JitterMode::Steady,
            &mut cmd_tx,
            true,
        ),
    ];

    // Phase A: Impulse alignment test (impulse emitted at t = 500 ms so GainRamp is fully settled)
    let mut impulse_gen = UnitImpulseGenerator::new(src_rate, 24_000, 0.9);
    let mut cap_buf = vec![[0.0_f32; 2]; 480];
    let dt_sec = 0.01_f64;

    for _ in 0..150 {
        let (n, silent) = impulse_gen.next_quantum(&mut cap_buf);
        fanout.process_capture_quantum(&cap_buf[..n], silent, &telemetry.master);
        for sink in &mut sinks {
            sink.tick(dt_sec, &telemetry).unwrap();
        }
    }

    let mut acoustic_peak_ms = Vec::new();
    for (i, sink) in sinks.iter().enumerate() {
        let ch0 = sink.virtual_sink.channel_samples(0);
        let (peak_idx, peak_val) = find_peak_index(&ch0);
        assert!(
            peak_val > 0.4,
            "SIM-03 sink {i} impulse peak missing (peak_val={peak_val})"
        );
        let peak_ms = (peak_idx as f64) * 1000.0 / f64::from(sink.virtual_sink.sample_rate())
            + sink.virtual_sink.bt_air_latency_ms;
        acoustic_peak_ms.push(peak_ms);
    }

    let min_ms = acoustic_peak_ms
        .iter()
        .copied()
        .fold(f64::INFINITY, f64::min);
    let max_ms = acoustic_peak_ms
        .iter()
        .copied()
        .fold(f64::NEG_INFINITY, f64::max);
    assert!(
        (max_ms - min_ms) <= 2.0,
        "SIM-03 impulse alignment spread {:.3} ms > 2.0 ms (peaks={acoustic_peak_ms:?})",
        max_ms - min_ms
    );

    // Phase B: 120 s continuous multi-tone under concurrent 0..60 ms BT jitter bursts
    let mut tone_gen = MultiToneGenerator::new(src_rate, vec![(440.0, 0.25), (5_000.0, 0.2)]);
    for _ in 0..12_000 {
        let (n, silent) = tone_gen.next_quantum(&mut cap_buf);
        fanout.process_capture_quantum(&cap_buf[..n], silent, &telemetry.master);
        for sink in &mut sinks {
            sink.tick(dt_sec, &telemetry).unwrap();
        }
    }

    for (i, sink) in sinks.iter().enumerate() {
        let snap = sink.telemetry.load_snapshot();
        assert_eq!(
            snap.underruns, 0,
            "SIM-03 sink {i} underruns={}",
            snap.underruns
        );
        assert_eq!(
            snap.overruns, 0,
            "SIM-03 sink {i} overruns={}",
            snap.overruns
        );
        assert_strictly_finite_bounded(&sink.virtual_sink.rendered, &format!("SIM-03 sink {i}"));
    }

    let _ = fanout.drain_for_shutdown();
}

#[test]
fn sim_04_hotplug_device_invalidated_fault_isolation() {
    let src_rate = 48_000u32;
    let telemetry = SharedTelemetryTable::new(src_rate);
    let (mut cmd_tx, cmd_rx) = rtrb::RingBuffer::<CaptureControlCmd>::new(64);
    let (retired_tx, mut retired_rx) = rtrb::RingBuffer::<SinkSlotProducer>::new(32);
    let mut fanout = CaptureFanOut::new(cmd_rx, retired_tx, src_rate);

    let mut sink1 = SimSinkHarness::create(
        1,
        src_rate,
        48_000,
        2,
        DeviceTransportKind::BuiltInSpeakers,
        false,
        0,
        0.0,
        0.0,
        JitterMode::Steady,
        &mut cmd_tx,
        true,
    );
    let mut sink2 = Some(SimSinkHarness::create(
        2,
        src_rate,
        44_100,
        2,
        DeviceTransportKind::BluetoothA2dp,
        false,
        0,
        0.0,
        0.0,
        JitterMode::Steady,
        &mut cmd_tx,
        true,
    ));
    if let Some(ref mut s2) = sink2 {
        // Inject AUDCLNT_E_DEVICE_INVALIDATED at t = 10 s (441,000 frames)
        s2.virtual_sink = std::mem::replace(
            &mut s2.virtual_sink,
            VirtualRenderSink::new(44_100, 2, 0.0, 0.0, JitterMode::Steady),
        )
        .with_fault_at_frame(441_000);
    }
    let mut sink3 = SimSinkHarness::create(
        3,
        src_rate,
        96_000,
        2,
        DeviceTransportKind::UsbAudio,
        false,
        0,
        0.0,
        0.0,
        JitterMode::Steady,
        &mut cmd_tx,
        true,
    );

    let mut chirp = LogChirpGenerator::new(src_rate, 200.0, 4_000.0, 30.0, 0.45);
    let mut cap_buf = vec![[0.0_f32; 2]; 480];
    let dt_sec = 0.01_f64;

    let mut sink2_disconnected_at = None;
    let mut sink2_reconnected = false;
    let mut sink2_reconnected_samples = 0usize;

    // 30 s = 3000 quanta
    for step in 0..3_000 {
        let (n, silent) = chirp.next_quantum(&mut cap_buf);
        fanout.process_capture_quantum(&cap_buf[..n], silent, &telemetry.master);

        // Drain retired producers on control thread
        while let Ok(retired) = retired_rx.pop() {
            drop(retired);
        }

        sink1.tick(dt_sec, &telemetry).unwrap();
        sink3.tick(dt_sec, &telemetry).unwrap();

        if let Some(ref mut s2) = sink2 {
            match s2.tick(dt_sec, &telemetry) {
                Ok(()) => {}
                Err(SinkFault::DeviceInvalidated { hresult }) => {
                    sink2_disconnected_at = Some(step);
                    s2.telemetry
                        .set_state(SinkRuntimeState::DeviceError { hresult });
                    cmd_tx
                        .push(CaptureControlCmd::RetireSink {
                            slot_id: s2.slot_id,
                        })
                        .unwrap();
                    s2.telemetry
                        .set_state(SinkRuntimeState::Reconnecting { attempt: 1 });
                    sink2 = None;
                }
                Err(other) => panic!("unexpected fault: {other}"),
            }
        }

        // Reconnect Sink #2 at t = 15 s (step = 1500)
        if step == 1_500 && sink2.is_none() {
            let new_s2 = SimSinkHarness::create(
                2,
                src_rate,
                44_100,
                2,
                DeviceTransportKind::BluetoothA2dp,
                false,
                0,
                0.0,
                0.0,
                JitterMode::Steady,
                &mut cmd_tx,
                true,
            );
            sink2 = Some(new_s2);
            sink2_reconnected = true;
        }
    }

    assert!(
        sink2_disconnected_at.is_some(),
        "fault should have fired at t=10s"
    );
    assert!(sink2_reconnected);
    if let Some(ref s2) = sink2 {
        sink2_reconnected_samples = s2.virtual_sink.rendered.len();
    }
    assert!(sink2_reconnected_samples > 44_100 * 10);

    // Healthy peer sinks (#1 and #3) must have ZERO underruns, ZERO overruns, and ZERO discontinuities
    for (name, sink) in [("sink1", &sink1), ("sink3", &sink3)] {
        assert!(sink.virtual_sink.total_frames_consumed() > 0);
        let snap = sink.telemetry.load_snapshot();
        assert_eq!(snap.underruns, 0, "{name} underruns={}", snap.underruns);
        assert_eq!(snap.overruns, 0, "{name} overruns={}", snap.overruns);
        let ch0 = sink.virtual_sink.channel_samples(0);
        // Skip first 20 ms ramp-in; max 4 kHz sine step at 48 kHz is 2*pi*4000/48000*0.45 ~ 0.24
        let skip = (sink.virtual_sink.sample_rate() as usize) / 50;
        let max_step = max_sample_step(&ch0[skip..]);
        assert!(
            max_step < 0.35,
            "{name} experienced discontinuity during peer disconnect: max_step={max_step}"
        );
    }

    let _ = fanout.drain_for_shutdown();
}

#[test]
fn sim_05_flagship_4_device_scenario_end_to_end() {
    let src_rate = 48_000u32;
    let telemetry = SharedTelemetryTable::new(src_rate);
    let (mut cmd_tx, cmd_rx) = rtrb::RingBuffer::<CaptureControlCmd>::new(64);
    let (retired_tx, _retired_rx) = rtrb::RingBuffer::<SinkSlotProducer>::new(32);
    let mut fanout = CaptureFanOut::new(cmd_rx, retired_tx, src_rate);

    let mut sinks = vec![
        // 1. Built-in speakers (+180 ms delay)
        SimSinkHarness::create(
            1,
            src_rate,
            48_000,
            2,
            DeviceTransportKind::BuiltInSpeakers,
            true,
            180,
            0.0,
            0.0,
            JitterMode::Steady,
            &mut cmd_tx,
            true,
        ),
        // 2. External USB/HDMI DAC (96 kHz)
        SimSinkHarness::create(
            2,
            src_rate,
            96_000,
            2,
            DeviceTransportKind::UsbAudio,
            true,
            0,
            0.0,
            0.0,
            JitterMode::Steady,
            &mut cmd_tx,
            true,
        ),
        // 3. BT A2DP #1 (44.1 kHz, +150 ppm, jitter)
        SimSinkHarness::create(
            3,
            src_rate,
            44_100,
            2,
            DeviceTransportKind::BluetoothA2dp,
            true,
            0,
            150.0,
            70.0,
            JitterMode::BurstyBt {
                max_stall_quanta: 4,
                seed: 101,
            },
            &mut cmd_tx,
            true,
        ),
        // 4. BT A2DP #2 (48 kHz, -180 ppm, jitter bursts up to 60 ms)
        SimSinkHarness::create(
            4,
            src_rate,
            48_000,
            2,
            DeviceTransportKind::BluetoothA2dp,
            true,
            0,
            -180.0,
            70.0,
            JitterMode::BurstyBt {
                max_stall_quanta: 6,
                seed: 202,
            },
            &mut cmd_tx,
            true,
        ),
    ];

    let mut gen = SineGenerator::new(src_rate, 1000.0, 0.4);
    let mut cap_buf = vec![[0.0_f32; 2]; 480];
    let dt_sec = 0.01_f64;

    // 60 s concurrent flagship execution
    for _ in 0..6_000 {
        let (n, silent) = gen.next_quantum(&mut cap_buf);
        fanout.process_capture_quantum(&cap_buf[..n], silent, &telemetry.master);
        for sink in &mut sinks {
            sink.tick(dt_sec, &telemetry).unwrap();
        }
    }

    for (i, sink) in sinks.iter().enumerate() {
        let snap = sink.telemetry.load_snapshot();
        assert_eq!(
            snap.underruns, 0,
            "SIM-05 sink {i} underruns={}",
            snap.underruns
        );
        assert_eq!(
            snap.overruns, 0,
            "SIM-05 sink {i} overruns={}",
            snap.overruns
        );
        assert_strictly_finite_bounded(&sink.virtual_sink.rendered, &format!("SIM-05 sink {i}"));

        let ch0 = sink.virtual_sink.channel_samples(0);
        let thd_n = hann_fft_thd_n_db(&ch0, sink.virtual_sink.sample_rate(), 1000.0, 16_384);
        assert!(
            thd_n < -70.0,
            "SIM-05 sink {i} THD+N = {thd_n:.2} dB (expected < -70 dB)"
        );
    }

    let _ = fanout.drain_for_shutdown();
}

#[test]
fn sim_06_mute_ramp_overdrive_and_silent_nan_subnormal_transitions() {
    let src_rate = 48_000u32;
    let telemetry = SharedTelemetryTable::new(src_rate);
    let (mut cmd_tx, cmd_rx) = rtrb::RingBuffer::<CaptureControlCmd>::new(32);
    let (retired_tx, _retired_rx) = rtrb::RingBuffer::<SinkSlotProducer>::new(32);
    let mut fanout = CaptureFanOut::new(cmd_rx, retired_tx, src_rate);

    let mut sink = SimSinkHarness::create(
        1,
        src_rate,
        48_000,
        2,
        DeviceTransportKind::UsbAudio,
        false,
        0,
        0.0,
        0.0,
        JitterMode::Steady,
        &mut cmd_tx,
        true,
    );

    // 200% overdrive gain
    sink.telemetry.store_params(200, false, 0);

    let mut fault_gen = FaultStreamGenerator::new(src_rate);
    let mut cap_buf = vec![[0.0_f32; 2]; 480];
    let mut render_buf = vec![0.0_f32; 480 * 2];

    let mut saw_silent_return = false;
    let mut saw_non_silent_return = false;

    for step in 0..500 {
        // Rapidly toggle mute every 400 ms
        let muted = (step / 40) % 2 == 1;
        sink.telemetry.muted.store(muted, Ordering::Relaxed);

        let (n, silent_in) = fault_gen.next_quantum(&mut cap_buf);
        fanout.process_capture_quantum(&cap_buf[..n], silent_in, &telemetry.master);

        let silent_out = sink.dsp.process_render_quantum(
            &mut sink.consumer,
            480,
            2,
            &mut render_buf,
            &sink.telemetry,
            &telemetry.master,
        );
        if silent_out {
            saw_silent_return = true;
            assert!(
                render_buf.iter().all(|&x| x == 0.0),
                "AUDCLNT_BUFFERFLAGS_SILENT returned non-zero samples"
            );
        } else {
            saw_non_silent_return = true;
        }
        assert_strictly_finite_bounded(&render_buf, "SIM-06 fault stream");
    }

    assert!(
        saw_silent_return,
        "must emit AUDCLNT_BUFFERFLAGS_SILENT when muted"
    );
    assert!(saw_non_silent_return, "must emit audio when unmuted");

    let _ = fanout.drain_for_shutdown();

    // Verify smooth click-free mute ramp step bound on a clean full-scale 500 Hz sine @ 200% gain
    let telemetry2 = SharedTelemetryTable::new(src_rate);
    let (mut cmd_tx2, cmd_rx2) = rtrb::RingBuffer::<CaptureControlCmd>::new(16);
    let (retired_tx2, _retired_rx2) = rtrb::RingBuffer::<SinkSlotProducer>::new(32);
    let mut fanout2 = CaptureFanOut::new(cmd_rx2, retired_tx2, src_rate);
    let mut clean_sink = SimSinkHarness::create(
        2,
        src_rate,
        48_000,
        2,
        DeviceTransportKind::UsbAudio,
        false,
        0,
        0.0,
        0.0,
        JitterMode::Steady,
        &mut cmd_tx2,
        true,
    );
    clean_sink.telemetry.store_params(200, false, 0);
    let mut clean_gen = SineGenerator::new(src_rate, 500.0, 0.9);
    let mut rendered_ch0 = Vec::new();
    for step in 0..100 {
        if step == 40 {
            clean_sink.telemetry.muted.store(true, Ordering::Relaxed);
        } else if step == 60 {
            clean_sink.telemetry.muted.store(false, Ordering::Relaxed);
        }
        let (n, silent_in) = clean_gen.next_quantum(&mut cap_buf);
        fanout2.process_capture_quantum(&cap_buf[..n], silent_in, &telemetry2.master);
        let _ = clean_sink.dsp.process_render_quantum(
            &mut clean_sink.consumer,
            480,
            2,
            &mut render_buf,
            &clean_sink.telemetry,
            &telemetry2.master,
        );
        assert_strictly_finite_bounded(&render_buf, "SIM-06 mute ramp");
        rendered_ch0.extend(render_buf.iter().step_by(2).copied());
    }
    let max_step = max_sample_step(&rendered_ch0);
    // 500 Hz full-scale sine max step at 48 kHz is ~0.13; ramp adds < 0.005 -> zero clicks
    assert!(
        max_step < 0.18,
        "click detected during mute/overdrive ramp: max_step={max_step}"
    );

    let _ = fanout2.drain_for_shutdown();
}

#[test]
fn sim_07_arbitrary_many_sinks_beyond_16_zero_alloc_and_drift() {
    const INITIAL_SINKS: usize = 24;
    const RETIRE_COUNT: usize = 4;

    let src_rate = 48_000u32;
    let telemetry = SharedTelemetryTable::new(src_rate);
    let (mut cmd_tx, cmd_rx) = rtrb::RingBuffer::<CaptureControlCmd>::new(128);
    let (retired_tx, mut retired_rx) = rtrb::RingBuffer::<SinkSlotProducer>::new(128);
    let mut fanout = CaptureFanOut::new(cmd_rx, retired_tx, src_rate);

    let profiles = [
        (
            DeviceTransportKind::BuiltInSpeakers,
            48_000_u32,
            2_u16,
            180_u16,
            0.0_f64,
            false,
        ),
        (
            DeviceTransportKind::WiredHeadphones,
            48_000_u32,
            2_u16,
            120_u16,
            -90.0_f64,
            false,
        ),
        (
            DeviceTransportKind::UsbAudio,
            96_000_u32,
            2_u16,
            40_u16,
            120.0_f64,
            false,
        ),
        (
            DeviceTransportKind::HdmiDisplayPort,
            44_100_u32,
            2_u16,
            0_u16,
            -180.0_f64,
            false,
        ),
        (
            DeviceTransportKind::BluetoothA2dp,
            44_100_u32,
            2_u16,
            0_u16,
            250.0_f64,
            true,
        ),
        (
            DeviceTransportKind::BluetoothA2dp,
            48_000_u32,
            2_u16,
            0_u16,
            -350.0_f64,
            true,
        ),
        (
            DeviceTransportKind::BluetoothHfp,
            16_000_u32,
            1_u16,
            0_u16,
            350.0_f64,
            true,
        ),
        (
            DeviceTransportKind::UsbAudio,
            44_100_u32,
            2_u16,
            60_u16,
            0.0_f64,
            false,
        ),
    ];

    let mut next_slot_id = 1_u64;
    let mut sinks: Vec<SimSinkHarness> = Vec::with_capacity(INITIAL_SINKS);
    for i in 0..INITIAL_SINKS {
        let (transport, dst_rate, dst_ch, delay_ms, drift_ppm, bursty) =
            profiles[i % profiles.len()];
        let jitter = if bursty {
            JitterMode::BurstyBt {
                max_stall_quanta: 5,
                seed: 0x000A_0001_u64 + (i as u64) * 97,
            }
        } else {
            JitterMode::Steady
        };
        let slot_id = next_slot_id;
        next_slot_id += 1;
        sinks.push(SimSinkHarness::create(
            slot_id,
            src_rate,
            dst_rate,
            dst_ch,
            transport,
            true,
            delay_ms,
            drift_ppm,
            if transport.is_bluetooth() { 70.0 } else { 0.0 },
            jitter,
            &mut cmd_tx,
            true,
        ));
    }

    let mut gen = SineGenerator::new(src_rate, 1000.0, 0.45);
    let mut cap_buf = vec![[0.0_f32; 2]; 480];
    let dt_sec = 0.01_f64;

    let mut retired_harnesses: Vec<SimSinkHarness> = Vec::new();
    let mut reclaimed_ids: Vec<u64> = Vec::new();

    // 30 s virtual audio (3000 x 10 ms quanta):
    // - step 500 (t=5s): retire 4 sinks (slots 1..=4)
    // - step 1000 (t=10s): add 4 new sinks (slots 25..=28, covering all 4 sample rates + BT jitter)
    for step in 0..3_000 {
        if step == 500 {
            for sink in sinks.drain(..RETIRE_COUNT) {
                cmd_tx
                    .push(CaptureControlCmd::RetireSink {
                        slot_id: sink.slot_id,
                    })
                    .unwrap();
                retired_harnesses.push(sink);
            }
        } else if step == 1_000 {
            let added_profiles = [
                (
                    DeviceTransportKind::UsbAudio,
                    96_000_u32,
                    2_u16,
                    20_u16,
                    180.0_f64,
                    false,
                ),
                (
                    DeviceTransportKind::BluetoothA2dp,
                    44_100_u32,
                    2_u16,
                    0_u16,
                    -240.0_f64,
                    true,
                ),
                (
                    DeviceTransportKind::BluetoothHfp,
                    16_000_u32,
                    1_u16,
                    0_u16,
                    150.0_f64,
                    true,
                ),
                (
                    DeviceTransportKind::BuiltInSpeakers,
                    48_000_u32,
                    2_u16,
                    90_u16,
                    -120.0_f64,
                    false,
                ),
            ];
            for (idx, &(transport, dst_rate, dst_ch, delay_ms, drift_ppm, bursty)) in
                added_profiles.iter().enumerate()
            {
                let jitter = if bursty {
                    JitterMode::BurstyBt {
                        max_stall_quanta: 5,
                        seed: 0x000B_0001_u64 + (idx as u64) * 131,
                    }
                } else {
                    JitterMode::Steady
                };
                let slot_id = next_slot_id;
                next_slot_id += 1;
                sinks.push(SimSinkHarness::create(
                    slot_id,
                    src_rate,
                    dst_rate,
                    dst_ch,
                    transport,
                    true,
                    delay_ms,
                    drift_ppm,
                    if transport.is_bluetooth() { 70.0 } else { 0.0 },
                    jitter,
                    &mut cmd_tx,
                    true,
                ));
            }
        }

        let (n, silent) = gen.next_quantum(&mut cap_buf);
        assert_zero_allocs("sim_07 CaptureFanOut::process_capture_quantum", || {
            fanout.process_capture_quantum(&cap_buf[..n], silent, &telemetry.master);
        });

        // Reclaim retired SinkSlotProducers strictly off-thread.
        while let Ok(retired) = retired_rx.pop() {
            reclaimed_ids.push(retired.slot_id());
            drop(retired);
        }

        for sink in &mut sinks {
            sink.tick_zero_alloc(dt_sec, &telemetry).unwrap();
        }
    }

    assert_eq!(reclaimed_ids, vec![1, 2, 3, 4]);
    assert_eq!(sinks.len(), INITIAL_SINKS);
    assert_eq!(fanout.active_count(), INITIAL_SINKS);

    for (idx, sink) in retired_harnesses.iter().chain(sinks.iter()).enumerate() {
        let snap = sink.telemetry.load_snapshot();
        assert_eq!(
            snap.underruns, 0,
            "SIM-07 sink {idx} (slot_id={}) underruns={}",
            sink.slot_id, snap.underruns
        );
        assert_eq!(
            snap.overruns, 0,
            "SIM-07 sink {idx} (slot_id={}) overruns={}",
            sink.slot_id, snap.overruns
        );
        assert_strictly_finite_bounded(
            &sink.virtual_sink.rendered,
            &format!("SIM-07 sink {idx} (slot_id={})", sink.slot_id),
        );

        let ch0 = sink.virtual_sink.channel_samples(0);
        let thd_n = hann_fft_thd_n_db(&ch0, sink.virtual_sink.sample_rate(), 1000.0, 16_384);
        assert!(
            thd_n < -70.0,
            "SIM-07 sink {idx} (slot_id={}, {} Hz, {} ch) THD+N = {thd_n:.2} dB (expected < -70 dB)",
            sink.slot_id,
            sink.virtual_sink.sample_rate(),
            sink.virtual_sink.channels()
        );
    }

    let drained = fanout.drain_for_shutdown();
    assert_eq!(drained.len(), INITIAL_SINKS);
}

#[test]
fn zero_alloc_hot_path_audit() {
    let src_rate = 48_000u32;
    let telemetry = SharedTelemetryTable::new(src_rate);
    let (mut cmd_tx, cmd_rx) = rtrb::RingBuffer::<CaptureControlCmd>::new(32);
    let (retired_tx, mut retired_rx) = rtrb::RingBuffer::<SinkSlotProducer>::new(32);
    let mut fanout = CaptureFanOut::new(cmd_rx, retired_tx, src_rate);

    let (mut prod1, mut cons1) = rtrb::RingBuffer::<[f32; 2]>::new(16_384);
    if let Ok(chunk) = prod1.write_chunk_uninit(1440) {
        chunk.fill_from_iter(std::iter::repeat_n([0.0_f32, 0.0_f32], 1440));
    }
    let (prod2, _cons2) = rtrb::RingBuffer::<[f32; 2]>::new(512);

    let telem1 = SinkTelemetryHandle::new_inactive();
    let telem2 = SinkTelemetryHandle::new_inactive();
    telem1.set_state(SinkRuntimeState::ActiveStreaming);
    telem1.store_params(150, false, 20);
    telem1.store_target_fill_frames(1440);

    cmd_tx
        .push(CaptureControlCmd::AddSink(SinkSlotProducer::new(
            1,
            telem1.clone(),
            prod1,
        )))
        .unwrap();
    cmd_tx
        .push(CaptureControlCmd::AddSink(SinkSlotProducer::new(
            2, telem2, prod2,
        )))
        .unwrap();

    let mut dsp = SinkDspProcessor::new(src_rate, 44_100, 1440);
    let cap_buf = vec![[0.25_f32, -0.25_f32]; 480];
    let mut out_buf = vec![0.0_f32; 1024 * 2];

    // Audit CaptureFanOut::process_capture_quantum across AddSink, RetireSink, UpdateSourceSampleRate,
    // steady audio, silent flag, and ring overrun.
    assert_zero_allocs("CaptureFanOut::process_capture_quantum", || {
        for i in 0..20 {
            if i == 5 {
                let _ = cmd_tx.push(CaptureControlCmd::RetireSink { slot_id: 2 });
            } else if i == 10 {
                let _ = cmd_tx.push(CaptureControlCmd::UpdateSourceSampleRate(96_000));
            } else if i == 15 {
                let _ = cmd_tx.push(CaptureControlCmd::UpdateSourceSampleRate(48_000));
            }
            fanout.process_capture_quantum(&cap_buf, i % 4 == 3, &telemetry.master);
        }
    });

    // Reclaim retired slot off-thread
    assert_eq!(retired_rx.pop().unwrap().slot_id(), 2);

    // Audit SinkDspProcessor::process_render_quantum across steady resampling, mute toggle,
    // delay slew, 200% overdrive, > CHUNK_FRAMES (1024 frames), and underrun/starvation.
    assert_zero_allocs("SinkDspProcessor::process_render_quantum", || {
        for i in 0..40 {
            if i == 10 {
                telem1.store_params(200, true, 40);
            } else if i == 20 {
                telem1.store_params(200, false, 0);
            }
            let _ = dsp.process_render_quantum(
                &mut cons1,
                1024,
                2,
                &mut out_buf,
                &telem1,
                &telemetry.master,
            );
        }
    });

    let _ = fanout.drain_for_shutdown();
}
