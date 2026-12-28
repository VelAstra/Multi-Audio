use crate::core::types::MIN_DB_X10;

/// Flushes non-finite (`NaN`/`Inf`) and subnormal (`|x| < 1e-24`) samples to `0.0_f32`.
#[inline]
pub fn sanitize_sample(x: f32) -> f32 {
    if !x.is_finite() || x.abs() < 1e-24_f32 {
        0.0_f32
    } else {
        x
    }
}

/// Smooth C1 knee soft-clipper that leaves signals in `[-0.85, 0.85]` untouched
/// and asymptotically limits excursions strictly within `[-1.0, 1.0]`.
#[inline]
pub fn soft_clip(x: f32) -> f32 {
    const THRESHOLD: f32 = 0.85;
    const HEADROOM: f32 = 1.0 - THRESHOLD;

    let s = sanitize_sample(x);
    let ax = s.abs();
    if ax <= THRESHOLD {
        s
    } else {
        let excess = ax - THRESHOLD;
        let shaped = THRESHOLD + HEADROOM * (excess / HEADROOM).tanh();
        (s.signum() * shaped).clamp(-1.0, 1.0)
    }
}

/// Zero-allocation linear gain ramp for zipper-free volume and mute transitions.
#[derive(Debug, Clone, Copy)]
pub struct GainRamp {
    current: f32,
    target: f32,
    step_per_frame: f32,
}

impl GainRamp {
    pub fn new(initial: f32, ramp_ms: f32, sample_rate: u32) -> Self {
        let init = sanitize_sample(initial).max(0.0);
        let ramp_frames = (ramp_ms.max(0.1) * 0.001 * (sample_rate.max(1) as f32)).max(1.0);
        Self {
            current: init,
            target: init,
            step_per_frame: 1.0 / ramp_frames,
        }
    }

    #[inline]
    pub fn retarget_sample_rate(&mut self, ramp_ms: f32, sample_rate: u32) {
        let ramp_frames = (ramp_ms.max(0.1) * 0.001 * (sample_rate.max(1) as f32)).max(1.0);
        self.step_per_frame = 1.0 / ramp_frames;
    }

    #[inline]
    pub fn set_target(&mut self, target: f32) {
        self.target = sanitize_sample(target).max(0.0);
    }

    #[inline]
    pub fn current(&self) -> f32 {
        self.current
    }

    #[inline]
    pub fn target(&self) -> f32 {
        self.target
    }

    #[inline]
    pub fn is_settled(&self) -> bool {
        (self.current - self.target).abs() <= 1e-6_f32
    }

    #[inline]
    pub fn next_gain(&mut self) -> f32 {
        let diff = self.target - self.current;
        if diff.abs() <= self.step_per_frame {
            self.current = self.target;
        } else if diff > 0.0 {
            self.current += self.step_per_frame;
        } else {
            self.current -= self.step_per_frame;
        }
        self.current
    }
}

/// Pre-allocated stereo circular delay line (`0..=max_delay_ms`) with smooth slew.
#[derive(Debug, Clone)]
pub struct DelayLine {
    buffer: Vec<[f32; 2]>,
    capacity_frames: usize,
    write_pos: usize,
    current_delay_frames: f32,
    target_delay_frames: usize,
    has_processed: bool,
}

impl DelayLine {
    /// Pre-allocates the circular buffer once for `max_delay_ms` at `sample_rate`.
    pub fn new(max_delay_ms: u16, sample_rate: u32) -> Self {
        let sr = sample_rate.max(1) as usize;
        let max_frames = (usize::from(max_delay_ms) * sr).div_ceil(1000);
        let capacity_frames = max_frames.saturating_add(4).max(4);
        Self {
            buffer: vec![[0.0, 0.0]; capacity_frames],
            capacity_frames,
            write_pos: 0,
            current_delay_frames: 0.0,
            target_delay_frames: 0,
            has_processed: false,
        }
    }

    /// Resets the delay buffer to silence without reallocating.
    pub fn reset(&mut self) {
        self.buffer.fill([0.0, 0.0]);
        self.write_pos = 0;
        self.current_delay_frames = self.target_delay_frames as f32;
        self.has_processed = false;
    }

    /// Updates target delay in milliseconds with zero heap allocations.
    /// Snaps immediately if no frames have been processed yet; otherwise slews smoothly.
    #[inline]
    pub fn set_delay_ms(&mut self, delay_ms: u16, sample_rate: u32) {
        let sr = u64::from(sample_rate.max(1));
        let frames = ((u64::from(delay_ms) * sr + 500) / 1000) as usize;
        let max_delay = self.capacity_frames.saturating_sub(2);
        let clamped = frames.min(max_delay);
        self.target_delay_frames = clamped;
        if !self.has_processed {
            self.current_delay_frames = clamped as f32;
        }
    }

    #[inline]
    pub fn target_delay_frames(&self) -> usize {
        self.target_delay_frames
    }

    /// Processes a single stereo frame with zero heap allocations.
    #[inline]
    pub fn process_frame_stereo(&mut self, input: [f32; 2]) -> [f32; 2] {
        if self.capacity_frames == 0 || self.buffer.len() < self.capacity_frames {
            return [sanitize_sample(input[0]), sanitize_sample(input[1])];
        }
        self.has_processed = true;

        let cap = self.capacity_frames;
        let wp = self.write_pos % cap;
        if let Some(slot) = self.buffer.get_mut(wp) {
            *slot = [sanitize_sample(input[0]), sanitize_sample(input[1])];
        }

        let target = self.target_delay_frames as f32;
        let diff = target - self.current_delay_frames;
        const SLEW_FRAMES_PER_SAMPLE: f32 = 0.05;
        if diff.abs() <= SLEW_FRAMES_PER_SAMPLE {
            self.current_delay_frames = target;
        } else if diff > 0.0 {
            self.current_delay_frames += SLEW_FRAMES_PER_SAMPLE;
        } else {
            self.current_delay_frames -= SLEW_FRAMES_PER_SAMPLE;
        }

        let max_delay = (cap.saturating_sub(2)) as f32;
        let delay = self.current_delay_frames.clamp(0.0, max_delay);
        let d0 = delay.floor() as usize;
        let frac = delay - (d0 as f32);

        let idx0 = (wp + cap - (d0 % cap)) % cap;
        let out = if frac <= 1e-6_f32 {
            self.buffer.get(idx0).copied().unwrap_or([0.0, 0.0])
        } else {
            let d1 = (d0 + 1).min(cap.saturating_sub(1));
            let idx1 = (wp + cap - (d1 % cap)) % cap;
            let s0 = self.buffer.get(idx0).copied().unwrap_or([0.0, 0.0]);
            let s1 = self.buffer.get(idx1).copied().unwrap_or([0.0, 0.0]);
            [
                sanitize_sample(s0[0] + (s1[0] - s0[0]) * frac),
                sanitize_sample(s0[1] + (s1[1] - s0[1]) * frac),
            ]
        };

        self.write_pos = (wp + 1) % cap;
        out
    }
}

/// Zero-allocation channel matrix supporting 1ch, 2ch, 5.1 (6ch), and 7.1 (8ch).
pub struct ChannelMatrix;

impl ChannelMatrix {
    #[inline]
    pub fn mix_frame(src: &[f32], src_channels: usize, dst: &mut [f32], dst_channels: usize) {
        let out_len = dst_channels.min(dst.len());
        if out_len == 0 {
            return;
        }
        let in_len = src_channels.min(src.len());
        if in_len == 0 {
            for sample in dst.iter_mut().take(out_len) {
                *sample = 0.0;
            }
            return;
        }

        if in_len == out_len {
            for (d, s) in dst.iter_mut().take(out_len).zip(src.iter().take(in_len)) {
                *d = sanitize_sample(*s);
            }
            return;
        }

        let stereo = Self::to_stereo(&src[..in_len]);
        match out_len {
            1 => {
                if let Some(d0) = dst.first_mut() {
                    *d0 = sanitize_sample(0.5 * (stereo[0] + stereo[1]));
                }
            }
            2 => {
                if let [d0, d1, ..] = dst {
                    *d0 = stereo[0];
                    *d1 = stereo[1];
                }
            }
            _ => {
                // Multi-channel output (e.g. 5.1 / 7.1): preserve front L/R stereo imaging.
                for sample in dst.iter_mut().take(out_len) {
                    *sample = 0.0;
                }
                if let [d0, d1, ..] = dst {
                    *d0 = stereo[0];
                    *d1 = stereo[1];
                }
            }
        }
    }

    #[inline]
    fn to_stereo(src: &[f32]) -> [f32; 2] {
        const INV_SQRT2: f32 = core::f32::consts::FRAC_1_SQRT_2;
        match src.len() {
            0 => [0.0, 0.0],
            1 => {
                let m = sanitize_sample(src.first().copied().unwrap_or(0.0));
                [m, m]
            }
            2 => [
                sanitize_sample(src.first().copied().unwrap_or(0.0)),
                sanitize_sample(src.get(1).copied().unwrap_or(0.0)),
            ],
            3 => {
                // FL, FR, FC
                let fl = sanitize_sample(src.first().copied().unwrap_or(0.0));
                let fr = sanitize_sample(src.get(1).copied().unwrap_or(0.0));
                let fc = sanitize_sample(src.get(2).copied().unwrap_or(0.0));
                let norm = 1.0 / (1.0 + INV_SQRT2);
                [
                    sanitize_sample((fl + INV_SQRT2 * fc) * norm),
                    sanitize_sample((fr + INV_SQRT2 * fc) * norm),
                ]
            }
            4 => {
                // FL, FR, BL, BR
                let fl = sanitize_sample(src.first().copied().unwrap_or(0.0));
                let fr = sanitize_sample(src.get(1).copied().unwrap_or(0.0));
                let bl = sanitize_sample(src.get(2).copied().unwrap_or(0.0));
                let br = sanitize_sample(src.get(3).copied().unwrap_or(0.0));
                let norm = 1.0 / (1.0 + INV_SQRT2);
                [
                    sanitize_sample((fl + INV_SQRT2 * bl) * norm),
                    sanitize_sample((fr + INV_SQRT2 * br) * norm),
                ]
            }
            5 => {
                // FL, FR, FC, BL, BR
                let fl = sanitize_sample(src.first().copied().unwrap_or(0.0));
                let fr = sanitize_sample(src.get(1).copied().unwrap_or(0.0));
                let fc = sanitize_sample(src.get(2).copied().unwrap_or(0.0));
                let bl = sanitize_sample(src.get(3).copied().unwrap_or(0.0));
                let br = sanitize_sample(src.get(4).copied().unwrap_or(0.0));
                let norm = 1.0 / (1.0 + 2.0 * INV_SQRT2);
                [
                    sanitize_sample((fl + INV_SQRT2 * fc + INV_SQRT2 * bl) * norm),
                    sanitize_sample((fr + INV_SQRT2 * fc + INV_SQRT2 * br) * norm),
                ]
            }
            6 | 7 => {
                // 5.1: FL, FR, FC, LFE, BL, BR (ignore LFE to prevent bass clipping)
                let fl = sanitize_sample(src.first().copied().unwrap_or(0.0));
                let fr = sanitize_sample(src.get(1).copied().unwrap_or(0.0));
                let fc = sanitize_sample(src.get(2).copied().unwrap_or(0.0));
                let bl = sanitize_sample(src.get(4).copied().unwrap_or(0.0));
                let br = sanitize_sample(src.get(5).copied().unwrap_or(0.0));
                let norm = 1.0 / (1.0 + 2.0 * INV_SQRT2);
                [
                    sanitize_sample((fl + INV_SQRT2 * fc + INV_SQRT2 * bl) * norm),
                    sanitize_sample((fr + INV_SQRT2 * fc + INV_SQRT2 * br) * norm),
                ]
            }
            _ => {
                // 7.1+: FL, FR, FC, LFE, BL, BR, SL, SR
                let fl = sanitize_sample(src.first().copied().unwrap_or(0.0));
                let fr = sanitize_sample(src.get(1).copied().unwrap_or(0.0));
                let fc = sanitize_sample(src.get(2).copied().unwrap_or(0.0));
                let bl = sanitize_sample(src.get(4).copied().unwrap_or(0.0));
                let br = sanitize_sample(src.get(5).copied().unwrap_or(0.0));
                let sl = sanitize_sample(src.get(6).copied().unwrap_or(0.0));
                let sr = sanitize_sample(src.get(7).copied().unwrap_or(0.0));
                let norm = 1.0 / (1.0 + 3.0 * INV_SQRT2);
                [
                    sanitize_sample((fl + INV_SQRT2 * fc + INV_SQRT2 * bl + INV_SQRT2 * sl) * norm),
                    sanitize_sample((fr + INV_SQRT2 * fc + INV_SQRT2 * br + INV_SQRT2 * sr) * norm),
                ]
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureSampleFormat {
    F32,
    I16,
    I24Packed,
    I32,
}

/// Zero-allocation capture buffer normalization to canonical `[f32; 2]` stereo frames.
pub fn normalize_capture_to_stereo(
    raw_bytes: &[u8],
    fmt: CaptureSampleFormat,
    src_channels: usize,
    out_stereo: &mut [[f32; 2]],
) -> usize {
    if src_channels == 0 || out_stereo.is_empty() {
        return 0;
    }

    let bps: usize = match fmt {
        CaptureSampleFormat::F32 => 4,
        CaptureSampleFormat::I16 => 2,
        CaptureSampleFormat::I24Packed => 3,
        CaptureSampleFormat::I32 => 4,
    };

    let Some(bytes_per_frame) = bps.checked_mul(src_channels) else {
        return 0;
    };
    if bytes_per_frame == 0 {
        return 0;
    }

    let available_frames = raw_bytes.len() / bytes_per_frame;
    let frames = available_frames.min(out_stereo.len());
    let used_channels = src_channels.min(16);
    let mut ch_buf = [0.0_f32; 16];

    for (frame_idx, dst_frame) in out_stereo.iter_mut().take(frames).enumerate() {
        let frame_base = frame_idx * bytes_per_frame;
        for (ch, slot) in ch_buf.iter_mut().take(used_channels).enumerate() {
            let offset = frame_base + ch * bps;
            let sample = match fmt {
                CaptureSampleFormat::F32 => {
                    if let Some(chunk) = raw_bytes.get(offset..offset + 4) {
                        f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]])
                    } else {
                        0.0
                    }
                }
                CaptureSampleFormat::I16 => {
                    if let Some(chunk) = raw_bytes.get(offset..offset + 2) {
                        f32::from(i16::from_le_bytes([chunk[0], chunk[1]])) / 32768.0_f32
                    } else {
                        0.0
                    }
                }
                CaptureSampleFormat::I24Packed => {
                    if let Some(chunk) = raw_bytes.get(offset..offset + 3) {
                        let raw = i32::from_le_bytes([chunk[0], chunk[1], chunk[2], 0]);
                        let signed = (raw << 8) >> 8;
                        (signed as f32) / 8_388_608.0_f32
                    } else {
                        0.0
                    }
                }
                CaptureSampleFormat::I32 => {
                    if let Some(chunk) = raw_bytes.get(offset..offset + 4) {
                        let raw = i32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                        ((raw as f64) / 2_147_483_648.0_f64) as f32
                    } else {
                        0.0
                    }
                }
            };
            *slot = sanitize_sample(sample);
        }

        ChannelMatrix::mix_frame(&ch_buf[..used_channels], used_channels, dst_frame, 2);
    }

    frames
}

/// RMS and decaying peak-hold ballistics (`~15 dB/s` falloff) in `0.1 dBFS` (`-900..=0`).
#[derive(Debug, Clone, Copy)]
pub struct MeterBallistics {
    sample_rate: u32,
    rms_linear: f32,
    peak_linear: f32,
    decay_per_frame: f32,
}

impl MeterBallistics {
    pub fn new(sample_rate: u32) -> Self {
        let sr = sample_rate.max(1);
        Self {
            sample_rate: sr,
            rms_linear: 0.0,
            peak_linear: 0.0,
            decay_per_frame: Self::compute_decay_per_frame(sr),
        }
    }

    #[inline]
    fn compute_decay_per_frame(sample_rate: u32) -> f32 {
        // 15 dB/s falloff -> 10^(-15 / (20 * sr)) per frame
        10.0_f32.powf(-15.0_f32 / (20.0_f32 * (sample_rate.max(1) as f32)))
    }

    #[inline]
    pub fn set_sample_rate(&mut self, sample_rate: u32) {
        let sr = sample_rate.max(1);
        if sr != self.sample_rate {
            self.sample_rate = sr;
            self.decay_per_frame = Self::compute_decay_per_frame(sr);
        }
    }

    #[inline]
    pub fn linear_to_db_x10(linear: f32) -> i16 {
        if !linear.is_finite() || linear <= 3.162_277_7e-5_f32 {
            return MIN_DB_X10;
        }
        let db_x10 = (20.0_f32 * linear.log10()) * 10.0_f32;
        db_x10.round().clamp(MIN_DB_X10 as f32, 0.0_f32) as i16
    }

    #[inline]
    pub fn update_stereo(&mut self, frames: &[[f32; 2]]) -> (i16, i16) {
        if frames.is_empty() {
            return (
                Self::linear_to_db_x10(self.rms_linear),
                Self::linear_to_db_x10(self.peak_linear),
            );
        }

        let mut sum_sq = 0.0_f64;
        let mut block_peak = 0.0_f32;
        for frame in frames {
            let l = sanitize_sample(frame[0]);
            let r = sanitize_sample(frame[1]);
            let abs_max = l.abs().max(r.abs());
            if abs_max > block_peak {
                block_peak = abs_max;
            }
            sum_sq += f64::from(l) * f64::from(l) + f64::from(r) * f64::from(r);
        }

        let block_rms = (sum_sq / (2.0_f64 * (frames.len() as f64))).sqrt() as f32;
        let decay = self
            .decay_per_frame
            .powi(frames.len().min(i32::MAX as usize) as i32);

        self.rms_linear = block_rms.max(sanitize_sample(self.rms_linear * decay));
        self.peak_linear = block_peak.max(sanitize_sample(self.peak_linear * decay));

        (
            Self::linear_to_db_x10(self.rms_linear),
            Self::linear_to_db_x10(self.peak_linear),
        )
    }

    #[inline]
    pub fn update_silence(&mut self, frame_count: usize) -> (i16, i16) {
        if frame_count > 0 {
            let decay = self
                .decay_per_frame
                .powi(frame_count.min(i32::MAX as usize) as i32);
            self.rms_linear = sanitize_sample(self.rms_linear * decay);
            self.peak_linear = sanitize_sample(self.peak_linear * decay);
        }
        (
            Self::linear_to_db_x10(self.rms_linear),
            Self::linear_to_db_x10(self.peak_linear),
        )
    }
}
