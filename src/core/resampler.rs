use crate::core::dsp::sanitize_sample;

const HISTORY_LEN: usize = 256;
const HISTORY_MASK: usize = HISTORY_LEN - 1;
const MAX_HALF_TAPS: usize = 96;
const KAISER_LUT_LEN: usize = 1025;
const KAISER_BETA: f64 = 6.5;

/// Adaptive EWMA + PI clock-drift controller producing a bounded resampling ratio multiplier.
#[derive(Debug, Clone)]
pub struct DriftPiController {
    target_fill_frames: usize,
    sample_rate_dst: u32,
    err_ewma: f64,
    err_int: f64,
    current_adj: f64,
    last_drift_ppm_x10: i16,
}

impl DriftPiController {
    pub fn new(target_fill_frames: usize, sample_rate_dst: u32) -> Self {
        Self {
            target_fill_frames: target_fill_frames.max(64),
            sample_rate_dst: sample_rate_dst.max(8_000),
            err_ewma: 0.0,
            err_int: 0.0,
            current_adj: 0.0,
            last_drift_ppm_x10: 0,
        }
    }

    #[inline]
    pub fn set_target_fill_frames(&mut self, target_fill_frames: usize) {
        self.target_fill_frames = target_fill_frames.max(64);
    }

    #[inline]
    pub fn set_sample_rate_dst(&mut self, sample_rate_dst: u32) {
        self.sample_rate_dst = sample_rate_dst.max(8_000);
    }

    #[inline]
    pub fn reset(&mut self) {
        self.err_ewma = 0.0;
        self.err_int = 0.0;
        self.current_adj = 0.0;
        self.last_drift_ppm_x10 = 0;
    }

    /// Updates the PI loop given the current ring-buffer fill and elapsed time `dt_sec`.
    /// Returns a bounded ratio multiplier in `[0.995, 1.005]`.
    #[inline]
    pub fn update(&mut self, current_fill_frames: usize, dt_sec: f64) -> f64 {
        const TAU_SEC: f64 = 1.5;
        const MAX_ADJ: f64 = 0.005;
        const MAX_SLEW_PER_SEC: f64 = 400.0e-6; // 400 ppm/s

        if !dt_sec.is_finite() || dt_sec <= 0.0 {
            return (1.0 + self.current_adj).clamp(0.995, 1.005);
        }
        let dt = dt_sec.min(0.25);

        let target = self.target_fill_frames.max(64) as f64;
        let fill = current_fill_frames as f64;
        let err = ((fill - target) / target).clamp(-2.0, 2.0);

        // Smooth error with EWMA (tau = 1.5 s) to reject scheduler / Bluetooth burst jitter.
        let alpha = 1.0 - (-dt / TAU_SEC).exp();
        self.err_ewma += alpha * (err - self.err_ewma);

        // Clamped integral term with conditional anti-windup bounded to +/- 5000 ppm.
        // Gains give crossover omega_c = 0.08 rad/s (well below 1/tau = 0.67 rad/s, ~66 deg phase margin).
        let t_fill = (target / f64::from(self.sample_rate_dst.max(8_000))).clamp(0.015, 0.25);
        let kp = 0.08 * t_fill;
        let ki = 0.002 * t_fill;
        let max_err_int = MAX_ADJ / ki;
        let pre_desired = kp * self.err_ewma + ki * self.err_int;
        let saturated_high = pre_desired >= MAX_ADJ;
        let saturated_low = pre_desired <= -MAX_ADJ;
        if (!saturated_high && !saturated_low)
            || (saturated_high && self.err_ewma < 0.0)
            || (saturated_low && self.err_ewma > 0.0)
        {
            self.err_int = (self.err_int + self.err_ewma * dt).clamp(-max_err_int, max_err_int);
        }

        let desired_adj = (kp * self.err_ewma + ki * self.err_int).clamp(-MAX_ADJ, MAX_ADJ);

        // Slew-rate limit <= 400 ppm/s so pitch stays imperceptible.
        let max_delta = MAX_SLEW_PER_SEC * dt;
        let delta = (desired_adj - self.current_adj).clamp(-max_delta, max_delta);
        self.current_adj = (self.current_adj + delta).clamp(-MAX_ADJ, MAX_ADJ);

        let ppm_x10 = (self.current_adj * 1_000_000.0 * 10.0).round();
        self.last_drift_ppm_x10 = ppm_x10.clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16;

        (1.0 + self.current_adj).clamp(0.995, 1.005)
    }

    #[inline]
    pub fn last_drift_ppm_x10(&self) -> i16 {
        self.last_drift_ppm_x10
    }
}

/// Zero-allocation bandlimited Kaiser-windowed sinc fractional resampler.
pub struct WindowedSincResampler {
    kaiser_lut: Vec<f32>,
    history: [[f32; 2]; HISTORY_LEN],
    total_pushed: u64,
    read_frame: u64,
    frac: f64,
}

impl WindowedSincResampler {
    pub fn new() -> Self {
        let mut kaiser_lut = Vec::with_capacity(KAISER_LUT_LEN);
        let denom = bessel_i0(KAISER_BETA);
        let last = (KAISER_LUT_LEN - 1) as f64;
        for i in 0..KAISER_LUT_LEN {
            let x = (i as f64) / last; // [0, 1]
            let arg = KAISER_BETA * (1.0 - x * x).max(0.0).sqrt();
            kaiser_lut.push((bessel_i0(arg) / denom) as f32);
        }

        Self {
            kaiser_lut,
            history: [[0.0, 0.0]; HISTORY_LEN],
            total_pushed: MAX_HALF_TAPS as u64,
            read_frame: MAX_HALF_TAPS as u64,
            frac: 0.0,
        }
    }

    /// Resets the internal history ring and fractional phase without reallocating.
    pub fn reset(&mut self) {
        self.history.fill([0.0, 0.0]);
        self.total_pushed = MAX_HALF_TAPS as u64;
        self.read_frame = MAX_HALF_TAPS as u64;
        self.frac = 0.0;
    }

    #[inline]
    fn kaiser_lookup(&self, norm_dist: f64) -> f64 {
        let x = norm_dist.abs();
        if x >= 1.0 {
            return 0.0;
        }
        let pos = x * ((KAISER_LUT_LEN - 1) as f64);
        let idx = pos.floor() as usize;
        let frac = pos - (idx as f64);
        let a = f64::from(self.kaiser_lut.get(idx).copied().unwrap_or(0.0));
        let b = f64::from(self.kaiser_lut.get(idx + 1).copied().unwrap_or(0.0));
        a + (b - a) * frac
    }

    /// Returns the exact upper-bound number of input frames required to generate `out_frames`.
    #[inline]
    pub fn needed_input_frames(&self, out_frames: usize, ratio: f64) -> usize {
        if out_frames == 0 {
            return 0;
        }
        let safe_ratio = if ratio.is_finite() {
            ratio.clamp(0.04, 24.5)
        } else {
            1.0
        };
        let cutoff = 0.92_f64 * (1.0_f64 / safe_ratio).min(1.0_f64);
        let half_taps = ((8.0_f64 / cutoff).clamp(8.0, MAX_HALF_TAPS as f64).ceil() as usize)
            .clamp(8, MAX_HALF_TAPS) as u64;
        let last_step = (self.frac + ((out_frames - 1) as f64) * safe_ratio).floor() as u64;
        let needed_total = self
            .read_frame
            .saturating_add(last_step)
            .saturating_add(half_taps + 1);
        (needed_total.saturating_sub(self.total_pushed) as usize).saturating_add(1)
    }

    /// Resamples interleaved stereo `[f32; 2]` frames with zero heap allocations.
    /// `ratio = (src_rate / dst_rate) * drift_multiplier`.
    /// Returns `(in_frames_consumed, out_frames_written)`.
    pub fn process(
        &mut self,
        input: &[[f32; 2]],
        ratio: f64,
        out: &mut [[f32; 2]],
    ) -> (usize, usize) {
        if out.is_empty() {
            return (0, 0);
        }

        let safe_ratio = if ratio.is_finite() {
            ratio.clamp(0.04, 24.5)
        } else {
            1.0
        };

        // Bandlimited downsampling cutoff: scales lowpass below destination Nyquist.
        let cutoff = 0.92_f64 * (1.0_f64 / safe_ratio).min(1.0_f64);
        let half_taps_f = (8.0_f64 / cutoff).clamp(8.0, MAX_HALF_TAPS as f64);
        let half_taps = (half_taps_f.ceil() as usize).clamp(8, MAX_HALF_TAPS);
        let inv_half_taps = 1.0_f64 / (half_taps as f64);

        let omega_step = core::f64::consts::PI * cutoff;
        let (sin_step, cos_step) = omega_step.sin_cos();

        let mut in_consumed = 0usize;
        let mut out_written = 0usize;

        while out_written < out.len() {
            let needed_ahead = self.read_frame.saturating_add(half_taps as u64);
            while self.total_pushed <= needed_ahead {
                if let Some(&frame) = input.get(in_consumed) {
                    let slot_idx = (self.total_pushed as usize) & HISTORY_MASK;
                    if let Some(slot) = self.history.get_mut(slot_idx) {
                        *slot = [sanitize_sample(frame[0]), sanitize_sample(frame[1])];
                    }
                    self.total_pushed = self.total_pushed.saturating_add(1);
                    in_consumed += 1;
                } else {
                    return (in_consumed, out_written);
                }
            }

            let k_start = -(half_taps as isize);
            let k_end = half_taps as isize;

            let d0 = (k_start as f64) - self.frac;
            let theta0 = omega_step * d0;
            let (mut s_val, mut c_val) = theta0.sin_cos();

            let mut sum_l = 0.0_f64;
            let mut sum_r = 0.0_f64;
            let mut w_sum = 0.0_f64;

            for k in k_start..=k_end {
                let d = (k as f64) - self.frac;
                let theta = omega_step * d;
                let sinc_val = if theta.abs() < 1.0e-7 {
                    1.0 - (theta * theta) / 6.0
                } else {
                    s_val / theta
                };

                let win = self.kaiser_lookup(d * inv_half_taps);
                let w = sinc_val * win;

                let frame_abs = (self.read_frame as isize + k) as usize;
                let ring_idx = frame_abs & HISTORY_MASK;
                let sample = self.history.get(ring_idx).copied().unwrap_or([0.0, 0.0]);

                sum_l += f64::from(sample[0]) * w;
                sum_r += f64::from(sample[1]) * w;
                w_sum += w;

                // Advance trig recurrence by omega_step.
                let next_s = s_val * cos_step + c_val * sin_step;
                let next_c = c_val * cos_step - s_val * sin_step;
                s_val = next_s;
                c_val = next_c;
            }

            let inv_w = if w_sum.abs() > 1.0e-12 {
                1.0 / w_sum
            } else {
                0.0
            };

            if let Some(dst) = out.get_mut(out_written) {
                *dst = [
                    sanitize_sample((sum_l * inv_w) as f32),
                    sanitize_sample((sum_r * inv_w) as f32),
                ];
            }
            out_written += 1;

            let next_frac = self.frac + safe_ratio;
            let advance = next_frac.floor();
            self.read_frame = self.read_frame.saturating_add(advance as u64);
            self.frac = next_frac - advance;
        }

        (in_consumed, out_written)
    }
}

impl Default for WindowedSincResampler {
    fn default() -> Self {
        Self::new()
    }
}

/// Zeroth-order modified Bessel function of the first kind `I0(x)`.
fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0_f64;
    let mut term = 1.0_f64;
    let half_x_sq = 0.25 * x * x;
    for k in 1..=32 {
        let kf = k as f64;
        term *= half_x_sq / (kf * kf);
        sum += term;
        if term < 1.0e-16 * sum {
            break;
        }
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    fn measure_thd_n_db(src_rate: u32, dst_rate: u32, tone_hz: f64) -> f64 {
        let mut resampler = WindowedSincResampler::new();
        let ratio = f64::from(src_rate) / f64::from(dst_rate);

        // Generate 0.5 s of pure sine wave at src_rate
        let src_len = (src_rate as usize) / 2;
        let mut src = Vec::with_capacity(src_len);
        for n in 0..src_len {
            let phase = 2.0 * core::f64::consts::PI * tone_hz * (n as f64) / f64::from(src_rate);
            let s = (0.5 * phase.sin()) as f32;
            src.push([s, s]);
        }

        let mut out = vec![[0.0_f32; 2]; dst_rate as usize / 2];
        let mut src_off = 0usize;
        let mut out_off = 0usize;
        while src_off < src.len() && out_off < out.len() {
            let in_end = (src_off + 512).min(src.len());
            let out_end = (out_off + 512).min(out.len());
            let (c, w) =
                resampler.process(&src[src_off..in_end], ratio, &mut out[out_off..out_end]);
            src_off += c;
            out_off += w;
            if c == 0 && w == 0 {
                break;
            }
        }

        // Skip initial filter transient (first 20 ms) and measure coherent DFT residual
        let skip = (dst_rate as usize) / 50;
        let analyze = &out[skip..out_off.saturating_sub(skip)];
        let n_len = analyze.len();
        assert!(n_len > 1000);

        // Least-squares fit of A*cos(w*n) + B*sin(w*n) + C (Hann-free coherent fit)
        let w = 2.0 * core::f64::consts::PI * tone_hz / f64::from(dst_rate);
        let mut sum_c2 = 0.0;
        let mut sum_s2 = 0.0;
        let mut sum_cs = 0.0;
        let mut sum_yc = 0.0;
        let mut sum_ys = 0.0;

        for (i, frame) in analyze.iter().enumerate() {
            let t = i as f64;
            let cv = (w * t).cos();
            let sv = (w * t).sin();
            let y = f64::from(frame[0]);
            sum_c2 += cv * cv;
            sum_s2 += sv * sv;
            sum_cs += cv * sv;
            sum_yc += y * cv;
            sum_ys += y * sv;
        }

        let det = sum_c2 * sum_s2 - sum_cs * sum_cs;
        let a = (sum_yc * sum_s2 - sum_ys * sum_cs) / det;
        let b = (sum_ys * sum_c2 - sum_yc * sum_cs) / det;

        let mut sig_pow = 0.0;
        let mut err_pow = 0.0;
        for (i, frame) in analyze.iter().enumerate() {
            let t = i as f64;
            let ideal = a * (w * t).cos() + b * (w * t).sin();
            let diff = f64::from(frame[0]) - ideal;
            sig_pow += ideal * ideal;
            err_pow += diff * diff;
        }

        10.0 * (err_pow / sig_pow).max(1.0e-18).log10()
    }

    #[test]
    fn resampler_thd_n_all_rates() {
        let cases = [
            (48_000, 48_000, 1_000.0),
            (48_000, 44_100, 1_000.0),
            (44_100, 48_000, 1_000.0),
            (48_000, 16_000, 1_000.0),
            (96_000, 44_100, 1_000.0),
        ];
        for (src, dst, hz) in cases {
            let thd = measure_thd_n_db(src, dst, hz);
            assert!(
                thd < -70.0,
                "{src} -> {dst} @ {hz} Hz THD+N = {thd:.2} dB (expected < -70 dB)"
            );
        }
    }

    #[test]
    fn pi_controller_converges_for_350_ppm_drift() {
        for &ppm in &[350.0_f64, -350.0_f64, 0.0_f64] {
            let target = 1440_usize;
            let mut pi = DriftPiController::new(target, 48_000);
            let mut fill = target as f64;
            let dt = 0.01_f64;
            let src_rate = 48_000.0 * (1.0 + ppm * 1.0e-6);

            for step in 0..30_000 {
                // 300 seconds
                let mult = pi.update(fill.round().max(0.0) as usize, dt);
                let produced = src_rate * dt;
                let consumed = 48_000.0 * mult * dt;
                fill = (fill + produced - consumed).max(0.0);
                if step > 20_000 {
                    let err_pct = ((fill - target as f64) / target as f64).abs() * 100.0;
                    assert!(
                        err_pct < 5.0,
                        "ppm={ppm} step={step} fill={fill:.1} err={err_pct:.2}%"
                    );
                }
            }
        }
    }

    #[test]
    fn pi_controller_converges_from_33pct_initial_excess() {
        let target = 1440_usize;
        let dt = 0.01_f64;
        for &initial_fill in &[1920.0_f64, 960.0_f64] {
            for &ppm in &[350.0_f64, -350.0_f64, 0.0_f64] {
                let mut pi = DriftPiController::new(target, 48_000);
                let mut fill = initial_fill;
                let src_rate = 48_000.0 * (1.0 + ppm * 1.0e-6);
                let mut underruns = 0_usize;
                let mut min_ppm_x10 = i16::MAX;
                let mut max_ppm_x10 = i16::MIN;

                for step in 0..30_000 {
                    let mult = pi.update(fill.round().max(0.0) as usize, dt);
                    let produced = src_rate * dt;
                    let consumed = 48_000.0 * mult * dt;
                    fill += produced - consumed;
                    if fill <= 0.0 {
                        underruns += 1;
                        fill = 0.0;
                    }
                    if step >= 20_000 {
                        let ppm_x10 = pi.last_drift_ppm_x10();
                        min_ppm_x10 = min_ppm_x10.min(ppm_x10);
                        max_ppm_x10 = max_ppm_x10.max(ppm_x10);
                        let err_pct = ((fill - target as f64) / target as f64).abs() * 100.0;
                        assert!(
                            err_pct < 5.0,
                            "initial={initial_fill} ppm={ppm} step={step} fill={fill:.1} err={err_pct:.2}%"
                        );
                    }
                }

                assert_eq!(
                    underruns, 0,
                    "initial={initial_fill} ppm={ppm} had {underruns} underruns"
                );
                let swing_ppm = f64::from(max_ppm_x10 - min_ppm_x10) / 10.0;
                assert!(
                    swing_ppm < 20.0,
                    "initial={initial_fill} ppm={ppm} oscillated: swing={swing_ppm:.1} ppm"
                );
            }
        }
    }
}
