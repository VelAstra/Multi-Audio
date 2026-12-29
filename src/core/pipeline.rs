use crate::core::dsp::{
    sanitize_sample, soft_clip, ChannelMatrix, DelayLine, GainRamp, MeterBallistics,
};
use crate::core::resampler::{DriftPiController, WindowedSincResampler};
use crate::core::types::{
    AtomicMasterTelemetry, AtomicSinkTelemetry, SinkTelemetryHandle, MAX_DELAY_MS, MIN_DB_X10,
};
use std::fmt;
use std::sync::atomic::Ordering;

pub const CHUNK_FRAMES: usize = 512;
const STAGING_CAP: usize = 4096;
const GAIN_RAMP_MS: f32 = 10.0;

pub(crate) struct SinkSlotInner {
    slot_id: u64,
    telemetry: SinkTelemetryHandle,
    producer: rtrb::Producer<[f32; 2]>,
    next: Option<Box<SinkSlotInner>>,
}

pub struct SinkSlotProducer {
    inner: Box<SinkSlotInner>,
}

impl SinkSlotProducer {
    pub fn new(
        slot_id: u64,
        telemetry: SinkTelemetryHandle,
        producer: rtrb::Producer<[f32; 2]>,
    ) -> Self {
        Self {
            inner: Box::new(SinkSlotInner {
                slot_id,
                telemetry,
                producer,
                next: None,
            }),
        }
    }

    #[inline]
    pub fn slot_id(&self) -> u64 {
        self.inner.slot_id
    }

    #[inline]
    pub fn telemetry(&self) -> &SinkTelemetryHandle {
        &self.inner.telemetry
    }

    #[inline]
    pub(crate) fn into_inner(self) -> Box<SinkSlotInner> {
        self.inner
    }
}

pub enum CaptureControlCmd {
    AddSink(SinkSlotProducer),
    RetireSink { slot_id: u64 },
    UpdateSourceSampleRate(u32),
}

pub struct CaptureFanOut {
    active_head: Option<Box<SinkSlotInner>>,
    pending_retire_head: Option<Box<SinkSlotInner>>,
    cmd_rx: rtrb::Consumer<CaptureControlCmd>,
    retired_tx: rtrb::Producer<SinkSlotProducer>,
    master_meter: MeterBallistics,
}

impl CaptureFanOut {
    pub fn new(
        cmd_rx: rtrb::Consumer<CaptureControlCmd>,
        retired_tx: rtrb::Producer<SinkSlotProducer>,
        src_sample_rate_hz: u32,
    ) -> Self {
        Self {
            active_head: None,
            pending_retire_head: None,
            cmd_rx,
            retired_tx,
            master_meter: MeterBallistics::new(src_sample_rate_hz.max(8_000)),
        }
    }

    #[inline]
    fn retire_node(&mut self, mut node: Box<SinkSlotInner>) {
        node.next = None;
        if let Err(rtrb::PushError::Full(returned)) =
            self.retired_tx.push(SinkSlotProducer { inner: node })
        {
            let mut back = returned.into_inner();
            back.next = self.pending_retire_head.take();
            self.pending_retire_head = Some(back);
        }
    }

    #[inline]
    fn flush_pending_retire(&mut self) {
        while let Some(mut node) = self.pending_retire_head.take() {
            self.pending_retire_head = node.next.take();
            if let Err(rtrb::PushError::Full(returned)) =
                self.retired_tx.push(SinkSlotProducer { inner: node })
            {
                let mut back = returned.into_inner();
                back.next = self.pending_retire_head.take();
                self.pending_retire_head = Some(back);
                break;
            }
        }
    }

    #[inline]
    fn drain_commands(&mut self, master_telemetry: &AtomicMasterTelemetry) {
        while let Ok(cmd) = self.cmd_rx.pop() {
            match cmd {
                CaptureControlCmd::AddSink(new_slot) => {
                    let mut new_node = new_slot.into_inner();
                    new_node.next = None;
                    let id = new_node.slot_id;

                    let mut cursor = &mut self.active_head;
                    while matches!(cursor, Some(ref n) if n.slot_id != id) {
                        if let Some(ref mut n) = *cursor {
                            cursor = &mut n.next;
                        }
                    }

                    if let Some(mut old) = cursor.take() {
                        new_node.next = old.next.take();
                        *cursor = Some(new_node);
                        self.retire_node(old);
                    } else {
                        *cursor = Some(new_node);
                    }
                }
                CaptureControlCmd::RetireSink { slot_id } => {
                    let mut cursor = &mut self.active_head;
                    while matches!(cursor, Some(ref n) if n.slot_id != slot_id) {
                        if let Some(ref mut n) = *cursor {
                            cursor = &mut n.next;
                        }
                    }

                    if let Some(mut old) = cursor.take() {
                        *cursor = old.next.take();
                        self.retire_node(old);
                    }
                }
                CaptureControlCmd::UpdateSourceSampleRate(new_hz) => {
                    let rate = new_hz.max(8_000);
                    self.master_meter.set_sample_rate(rate);
                    master_telemetry
                        .src_sample_rate_hz
                        .store(rate, Ordering::Relaxed);
                }
            }
        }
    }

    /// Real-time safe capture fan-out: zero allocations, zero locks, zero drops.
    pub fn process_capture_quantum(
        &mut self,
        stereo_frames: &[[f32; 2]],
        silent: bool,
        master_telemetry: &AtomicMasterTelemetry,
    ) {
        self.flush_pending_retire();
        self.drain_commands(master_telemetry);

        let master_muted = master_telemetry.master_muted.load(Ordering::Relaxed);
        let (rms, peak) = if silent || master_muted || stereo_frames.is_empty() {
            self.master_meter.update_silence(stereo_frames.len())
        } else {
            self.master_meter.update_stereo(stereo_frames)
        };
        master_telemetry.rms_db_x10.store(rms, Ordering::Relaxed);
        master_telemetry.peak_db_x10.store(peak, Ordering::Relaxed);

        if stereo_frames.is_empty() {
            return;
        }

        let frame_count = stereo_frames.len();
        let mut cursor = self.active_head.as_deref_mut();
        while let Some(slot) = cursor {
            let avail = slot.producer.slots();
            let to_write = avail.min(frame_count);

            if to_write < frame_count {
                slot.telemetry.overruns.fetch_add(1, Ordering::Relaxed);
            }

            if to_write > 0 {
                if let Ok(chunk) = slot.producer.write_chunk_uninit(to_write) {
                    if silent {
                        chunk.fill_from_iter(std::iter::repeat_n([0.0_f32, 0.0_f32], to_write));
                    } else {
                        chunk.fill_from_iter(
                            stereo_frames
                                .iter()
                                .take(to_write)
                                .map(|&f| [sanitize_sample(f[0]), sanitize_sample(f[1])]),
                        );
                    }
                }
            }

            cursor = slot.next.as_deref_mut();
        }
    }

    pub fn active_count(&self) -> usize {
        let mut count = 0usize;
        let mut cursor = self.active_head.as_deref();
        while let Some(slot) = cursor {
            count += 1;
            cursor = slot.next.as_deref();
        }
        count
    }

    /// Reclaims all remaining `SinkSlotProducer` handles strictly off the capture thread
    /// (called by the MTA control thread after the capture thread exits).
    pub fn drain_for_shutdown(mut self) -> Vec<SinkSlotProducer> {
        let mut drained = Vec::new();
        while let Some(mut node) = self.active_head.take() {
            self.active_head = node.next.take();
            drained.push(SinkSlotProducer { inner: node });
        }
        while let Some(mut node) = self.pending_retire_head.take() {
            self.pending_retire_head = node.next.take();
            drained.push(SinkSlotProducer { inner: node });
        }
        while let Ok(cmd) = self.cmd_rx.pop() {
            if let CaptureControlCmd::AddSink(slot) = cmd {
                drained.push(slot);
            }
        }
        drained
    }
}

impl Drop for CaptureFanOut {
    fn drop(&mut self) {
        while let Some(mut node) = self.active_head.take() {
            self.active_head = node.next.take();
        }
        while let Some(mut node) = self.pending_retire_head.take() {
            self.pending_retire_head = node.next.take();
        }
    }
}

pub struct SinkDspProcessor {
    src_sample_rate_hz: u32,
    dst_sample_rate_hz: u32,
    delay_line: DelayLine,
    drift_pi: DriftPiController,
    resampler: WindowedSincResampler,
    gain_ramp: GainRamp,
    meter: MeterBallistics,
    staging: Vec<[f32; 2]>,
    staging_len: usize,
    resampled_scratch: Vec<[f32; 2]>,
    last_delay_ms: u16,
}

impl SinkDspProcessor {
    pub fn new(
        src_sample_rate_hz: u32,
        dst_sample_rate_hz: u32,
        target_fill_frames: usize,
    ) -> Self {
        let src_rate = src_sample_rate_hz.max(8_000);
        let dst_rate = dst_sample_rate_hz.max(8_000);
        Self {
            src_sample_rate_hz: src_rate,
            dst_sample_rate_hz: dst_rate,
            delay_line: DelayLine::new(MAX_DELAY_MS, src_rate.max(192_000)),
            drift_pi: DriftPiController::new(target_fill_frames, dst_rate),
            resampler: WindowedSincResampler::new(),
            gain_ramp: GainRamp::new(0.0, GAIN_RAMP_MS, dst_rate),
            meter: MeterBallistics::new(dst_rate),
            staging: vec![[0.0_f32; 2]; STAGING_CAP],
            staging_len: 0,
            resampled_scratch: vec![[0.0_f32; 2]; CHUNK_FRAMES],
            last_delay_ms: 0,
        }
    }

    /// Processes `dst_frames` into `out_interleaved` with zero heap allocations.
    /// Returns `true` when `AUDCLNT_BUFFERFLAGS_SILENT` is safe (muted or starved after ramp-down).
    pub fn process_render_quantum(
        &mut self,
        consumer: &mut rtrb::Consumer<[f32; 2]>,
        dst_frames: usize,
        dst_channels: usize,
        out_interleaved: &mut [f32],
        sink_telemetry: &AtomicSinkTelemetry,
        master_telemetry: &AtomicMasterTelemetry,
    ) -> bool {
        if dst_frames == 0 || dst_channels == 0 {
            return true;
        }
        let max_by_slice = out_interleaved.len() / dst_channels;
        let safe_dst_frames = dst_frames.min(max_by_slice);
        if safe_dst_frames == 0 {
            return true;
        }

        let src_rate = master_telemetry
            .src_sample_rate_hz
            .load(Ordering::Relaxed)
            .max(8_000);
        let master_muted = master_telemetry.master_muted.load(Ordering::Relaxed);
        let sink_muted = sink_telemetry.muted.load(Ordering::Relaxed);
        let vol_linear = sink_telemetry.load_volume_linear();
        let delay_ms = sink_telemetry
            .delay_ms
            .load(Ordering::Relaxed)
            .min(u32::from(MAX_DELAY_MS)) as u16;
        let target_fill = sink_telemetry
            .target_fill_frames
            .load(Ordering::Relaxed)
            .max(64) as usize;

        if src_rate != self.src_sample_rate_hz {
            self.src_sample_rate_hz = src_rate;
            self.resampler.reset();
            self.drift_pi.reset();
            self.delay_line.reset();
            self.delay_line.set_delay_ms(delay_ms, src_rate);
            self.last_delay_ms = delay_ms;
            self.staging_len = 0;
        } else if delay_ms != self.last_delay_ms {
            self.delay_line.set_delay_ms(delay_ms, src_rate);
            self.last_delay_ms = delay_ms;
        }

        let ring_cap = consumer.buffer().capacity().max(1);
        let current_fill = consumer.slots().saturating_add(self.staging_len);
        let fill_pct = ((current_fill.saturating_mul(100)) / ring_cap).min(100) as u8;
        sink_telemetry
            .buffer_fill_pct
            .store(fill_pct, Ordering::Relaxed);

        self.drift_pi.set_target_fill_frames(target_fill);
        let dt_sec = (safe_dst_frames as f64) / f64::from(self.dst_sample_rate_hz);
        let drift_mult = self.drift_pi.update(current_fill, dt_sec);
        sink_telemetry
            .drift_ppm_x10
            .store(self.drift_pi.last_drift_ppm_x10(), Ordering::Relaxed);

        let base_ratio = f64::from(self.src_sample_rate_hz) / f64::from(self.dst_sample_rate_hz);
        let effective_ratio = (base_ratio * drift_mult).clamp(0.04, 24.5);
        let max_dst_per_staging =
            (((STAGING_CAP.saturating_sub(128)) as f64) / effective_ratio).floor() as usize;
        let max_chunk_dst = CHUNK_FRAMES.min(max_dst_per_staging.max(1));

        let mut dst_offset = 0usize;
        let mut remaining = safe_dst_frames;
        let mut any_non_silent = false;
        let mut underrun_in_quantum = false;

        while remaining > 0 {
            let chunk_dst = remaining.min(max_chunk_dst);
            let needed_in = self
                .resampler
                .needed_input_frames(chunk_dst, effective_ratio)
                .min(STAGING_CAP);

            if self.staging_len < needed_in {
                let avail = consumer.slots();
                let space = STAGING_CAP.saturating_sub(self.staging_len);
                let to_pop = (needed_in - self.staging_len).min(avail).min(space);
                if to_pop > 0 {
                    if let Ok(chunk) = consumer.read_chunk(to_pop) {
                        let (s0, s1) = chunk.as_slices();
                        for &raw_frame in s0.iter().chain(s1.iter()) {
                            let delayed = self.delay_line.process_frame_stereo(raw_frame);
                            if let Some(dst) = self.staging.get_mut(self.staging_len) {
                                *dst = delayed;
                                self.staging_len += 1;
                            }
                        }
                        chunk.commit_all();
                    }
                }
            }

            let staging_end = self.staging_len.min(self.staging.len());
            let scratch_end = chunk_dst.min(self.resampled_scratch.len());
            let (consumed, written) = match (
                self.staging.get(..staging_end),
                self.resampled_scratch.get_mut(..scratch_end),
            ) {
                (Some(in_slice), Some(out_slice)) => {
                    self.resampler.process(in_slice, effective_ratio, out_slice)
                }
                _ => (0, 0),
            };

            if consumed > 0 && consumed <= staging_end {
                let rem = staging_end - consumed;
                self.staging.copy_within(consumed..staging_end, 0);
                self.staging_len = rem;
            } else {
                self.staging_len = staging_end;
            }

            if written < scratch_end {
                underrun_in_quantum = true;
                if let Some(tail) = self.resampled_scratch.get_mut(written..scratch_end) {
                    tail.fill([0.0, 0.0]);
                }
            }

            let starved = written == 0;
            let target_gain = if master_muted || sink_muted || starved {
                0.0
            } else {
                vol_linear
            };
            self.gain_ramp.set_target(target_gain);

            let chunk_is_silent = target_gain == 0.0
                && self.gain_ramp.is_settled()
                && self.gain_ramp.current() <= 1e-6;

            if chunk_is_silent {
                let (rms, peak) = self.meter.update_silence(scratch_end);
                sink_telemetry.rms_db_x10.store(rms, Ordering::Relaxed);
                sink_telemetry.peak_db_x10.store(peak, Ordering::Relaxed);

                let start = dst_offset * dst_channels;
                let end = start + scratch_end * dst_channels;
                if let Some(out_slice) = out_interleaved.get_mut(start..end) {
                    out_slice.fill(0.0);
                }
            } else {
                any_non_silent = true;
                if let Some(scratch_slice) = self.resampled_scratch.get_mut(..scratch_end) {
                    for frame in scratch_slice.iter_mut() {
                        let g = self.gain_ramp.next_gain();
                        frame[0] = soft_clip(frame[0] * g);
                        frame[1] = soft_clip(frame[1] * g);
                    }

                    let (rms, peak) = self.meter.update_stereo(scratch_slice);
                    sink_telemetry.rms_db_x10.store(rms, Ordering::Relaxed);
                    sink_telemetry.peak_db_x10.store(peak, Ordering::Relaxed);
                }

                for i in 0..scratch_end {
                    let start = (dst_offset + i) * dst_channels;
                    let end = start + dst_channels;
                    if let (Some(&stereo), Some(out_slice)) = (
                        self.resampled_scratch.get(i),
                        out_interleaved.get_mut(start..end),
                    ) {
                        ChannelMatrix::mix_frame(&stereo, 2, out_slice, dst_channels);
                        for sample in out_slice {
                            *sample = soft_clip(*sample);
                        }
                    }
                }
            }

            dst_offset += scratch_end;
            remaining -= scratch_end;
        }

        if underrun_in_quantum {
            sink_telemetry.underruns.fetch_add(1, Ordering::Relaxed);
        }

        if !any_non_silent {
            sink_telemetry.rms_db_x10.store(
                MIN_DB_X10.max(self.meter.update_silence(0).0),
                Ordering::Relaxed,
            );
            true
        } else {
            false
        }
    }
}

/// Speaker-less capture source abstraction for simulation testing (`tests/audio_sim/`).
pub trait CaptureSource {
    fn sample_rate(&self) -> u32;
    fn channels(&self) -> u16;
    fn next_quantum(&mut self, out_stereo: &mut [[f32; 2]]) -> (usize, bool);
}

/// Fault returned by a simulated or hardware `RenderSink`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SinkFault {
    DeviceInvalidated { hresult: i32 },
    BufferError { code: i32 },
    Other { code: i32 },
}

impl fmt::Display for SinkFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DeviceInvalidated { hresult } => {
                write!(f, "sink device invalidated (HRESULT 0x{hresult:08x})")
            }
            Self::BufferError { code } => write!(f, "sink buffer error ({code})"),
            Self::Other { code } => write!(f, "sink fault ({code})"),
        }
    }
}

impl std::error::Error for SinkFault {}

/// Speaker-less render sink abstraction for simulation testing (`tests/audio_sim/`).
pub trait RenderSink {
    fn sample_rate(&self) -> u32;
    fn channels(&self) -> u16;
    fn consume_frames(&mut self, frames: &[f32], silent: bool) -> Result<(), SinkFault>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::types::{SharedTelemetryTable, SinkRuntimeState};

    #[test]
    fn fanout_and_sink_dsp_end_to_end_smoke() {
        let telemetry = SharedTelemetryTable::new(48_000);
        let (mut cmd_tx, cmd_rx) = rtrb::RingBuffer::<CaptureControlCmd>::new(32);
        let (retired_tx, mut retired_rx) = rtrb::RingBuffer::<SinkSlotProducer>::new(32);
        let mut fanout = CaptureFanOut::new(cmd_rx, retired_tx, 48_000);

        let sink_telemetry = SinkTelemetryHandle::new_inactive();
        sink_telemetry.set_state(SinkRuntimeState::ActiveStreaming);
        sink_telemetry.store_params(100, false, 0);
        sink_telemetry.store_target_fill_frames(1440);

        let (prod, mut cons) = rtrb::RingBuffer::<[f32; 2]>::new(4096);
        cmd_tx
            .push(CaptureControlCmd::AddSink(SinkSlotProducer::new(
                1,
                sink_telemetry.clone(),
                prod,
            )))
            .unwrap();

        let mut dsp = SinkDspProcessor::new(48_000, 48_000, 1440);
        let src_chunk = vec![[0.25_f32, -0.25_f32]; 1024];

        for _ in 0..4 {
            fanout.process_capture_quantum(&src_chunk, false, &telemetry.master);
        }
        assert_eq!(fanout.active_count(), 1);

        // Test > CHUNK_FRAMES render quantum (e.g., 1024 frames = 2 * 512)
        let mut out = vec![0.0_f32; 1024 * 2];
        let silent = dsp.process_render_quantum(
            &mut cons,
            1024,
            2,
            &mut out,
            &sink_telemetry,
            &telemetry.master,
        );
        assert!(!silent);
        assert!(out.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
        assert!(out.iter().any(|&s| s.abs() > 0.1));

        // Retire and reclaim off-thread
        cmd_tx
            .push(CaptureControlCmd::RetireSink { slot_id: 1 })
            .unwrap();
        fanout.process_capture_quantum(&src_chunk, false, &telemetry.master);
        assert_eq!(fanout.active_count(), 0);
        assert!(retired_rx.pop().is_ok());

        let drained = fanout.drain_for_shutdown();
        assert!(drained.is_empty());
    }
}
