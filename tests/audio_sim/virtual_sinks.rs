use multi_audio::core::pipeline::{RenderSink, SinkFault};

#[derive(Debug, Clone, Copy)]
pub enum JitterMode {
    Steady,
    BurstyBt { max_stall_quanta: u8, seed: u64 },
}

pub struct VirtualRenderSink {
    sample_rate_hz: u32,
    channels: u16,
    pub drift_ppm: f64,
    pub bt_air_latency_ms: f64,
    pub rendered: Vec<f32>,
    pub silent_quanta: usize,
    pub non_silent_quanta: usize,
    pub fault_at_frame: Option<u64>,
    pub fault_injected: bool,
    total_frames_consumed: u64,
    frac_frame_accum: f64,
    jitter_mode: JitterMode,
    rng_state: u64,
    stall_remaining: u8,
    pending_catchup_quanta: usize,
}

impl VirtualRenderSink {
    pub fn new(
        sample_rate_hz: u32,
        channels: u16,
        drift_ppm: f64,
        bt_air_latency_ms: f64,
        jitter_mode: JitterMode,
    ) -> Self {
        let seed = match jitter_mode {
            JitterMode::Steady => 1,
            JitterMode::BurstyBt { seed, .. } => seed.max(1),
        };
        Self {
            sample_rate_hz,
            channels,
            drift_ppm,
            bt_air_latency_ms,
            rendered: Vec::new(),
            silent_quanta: 0,
            non_silent_quanta: 0,
            fault_at_frame: None,
            fault_injected: false,
            total_frames_consumed: 0,
            frac_frame_accum: 0.0,
            jitter_mode,
            rng_state: seed,
            stall_remaining: 0,
            pending_catchup_quanta: 0,
        }
    }

    pub fn with_fault_at_frame(mut self, frame: u64) -> Self {
        self.fault_at_frame = Some(frame);
        self
    }

    pub fn total_frames_consumed(&self) -> u64 {
        self.total_frames_consumed
    }

    pub fn channel_samples(&self, ch: usize) -> Vec<f32> {
        let stride = usize::from(self.channels);
        if ch >= stride {
            return Vec::new();
        }
        self.rendered
            .iter()
            .skip(ch)
            .step_by(stride)
            .copied()
            .collect()
    }

    #[inline]
    fn next_u64(&mut self) -> u64 {
        let mut x = self.rng_state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng_state = x;
        x
    }

    /// Computes how many frames this sink wants to consume during a `dt_sec` virtual tick,
    /// incorporating clock drift (`±ppm`) and optional Bluetooth `0..60 ms` jitter bursts.
    pub fn next_consume_frames(&mut self, dt_sec: f64) -> usize {
        let nominal_frames =
            f64::from(self.sample_rate_hz) * (1.0 + self.drift_ppm * 1.0e-6) * dt_sec;
        self.frac_frame_accum += nominal_frames;
        let whole = self.frac_frame_accum.floor() as usize;
        self.frac_frame_accum -= whole as f64;

        match self.jitter_mode {
            JitterMode::Steady => whole,
            JitterMode::BurstyBt {
                max_stall_quanta, ..
            } => {
                if self.stall_remaining > 0 {
                    self.stall_remaining -= 1;
                    self.pending_catchup_quanta += 1;
                    return 0;
                }

                // ~12% chance of entering a 1..=max_stall_quanta (10..60 ms) BT HCI stall
                if self.pending_catchup_quanta == 0 && self.next_u64().is_multiple_of(8) {
                    let span = ((self.next_u64() % u64::from(max_stall_quanta)) + 1) as u8;
                    self.stall_remaining = span - 1;
                    self.pending_catchup_quanta += 1;
                    return 0;
                }

                let quanta_to_drain = 1 + self.pending_catchup_quanta;
                self.pending_catchup_quanta = 0;
                whole.saturating_mul(quanta_to_drain)
            }
        }
    }
}

impl RenderSink for VirtualRenderSink {
    fn sample_rate(&self) -> u32 {
        self.sample_rate_hz
    }

    fn channels(&self) -> u16 {
        self.channels
    }

    fn consume_frames(&mut self, frames: &[f32], silent: bool) -> Result<(), SinkFault> {
        let ch = usize::from(self.channels);
        let frame_count = frames.len().checked_div(ch).unwrap_or(0);

        if let Some(fault_frame) = self.fault_at_frame {
            if !self.fault_injected && self.total_frames_consumed >= fault_frame {
                self.fault_injected = true;
                return Err(SinkFault::DeviceInvalidated {
                    hresult: 0x8889_0004_u32 as i32,
                });
            }
        }

        if silent {
            self.silent_quanta += 1;
        } else {
            self.non_silent_quanta += 1;
        }
        self.rendered.extend_from_slice(frames);
        self.total_frames_consumed += frame_count as u64;
        Ok(())
    }
}
