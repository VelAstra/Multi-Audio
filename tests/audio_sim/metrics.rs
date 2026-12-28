#[derive(Clone, Copy)]
struct Complex {
    re: f64,
    im: f64,
}

impl Complex {
    #[inline]
    fn norm_sq(self) -> f64 {
        self.re * self.re + self.im * self.im
    }
}

/// In-place iterative Cooley-Tukey Radix-2 FFT (`n` must be a power of 2).
fn fft_radix2(buf: &mut [Complex]) {
    let n = buf.len();
    assert!(n.is_power_of_two());

    // Bit-reversal permutation
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            buf.swap(i, j);
        }
    }

    let mut len = 2usize;
    while len <= n {
        let half = len / 2;
        let angle = -2.0 * core::f64::consts::PI / (len as f64);
        let wlen = Complex {
            re: angle.cos(),
            im: angle.sin(),
        };
        for start in (0..n).step_by(len) {
            let mut w = Complex { re: 1.0, im: 0.0 };
            for k in 0..half {
                let u = buf[start + k];
                let v_raw = buf[start + k + half];
                let v = Complex {
                    re: v_raw.re * w.re - v_raw.im * w.im,
                    im: v_raw.re * w.im + v_raw.im * w.re,
                };
                buf[start + k] = Complex {
                    re: u.re + v.re,
                    im: u.im + v.im,
                };
                buf[start + k + half] = Complex {
                    re: u.re - v.re,
                    im: u.im - v.im,
                };
                w = Complex {
                    re: w.re * wlen.re - w.im * wlen.im,
                    im: w.re * wlen.im + w.im * wlen.re,
                };
            }
        }
        len <<= 1;
    }
}

/// Computes THD+N (in dB) using a Hann-windowed Radix-2 FFT spectral analysis.
/// `fft_len` must be a power of 2 and `samples.len() >= fft_len`.
pub fn hann_fft_thd_n_db(
    samples: &[f32],
    sample_rate_hz: u32,
    tone_hz: f64,
    fft_len: usize,
) -> f64 {
    assert!(fft_len.is_power_of_two() && fft_len >= 1024);
    assert!(samples.len() >= fft_len);

    // Take from the middle/steady tail of `samples`
    let start = samples.len() - fft_len;
    let slice = &samples[start..start + fft_len];

    let mut spectrum = Vec::with_capacity(fft_len);
    let denom = (fft_len - 1) as f64;
    for (i, &x) in slice.iter().enumerate() {
        let win = 0.5 * (1.0 - (2.0 * core::f64::consts::PI * (i as f64) / denom).cos());
        spectrum.push(Complex {
            re: f64::from(x) * win,
            im: 0.0,
        });
    }

    fft_radix2(&mut spectrum);

    let nyquist_bin = fft_len / 2;
    let expected_bin = (tone_hz * (fft_len as f64) / f64::from(sample_rate_hz)).round() as isize;
    // For non-coherent frequencies, Hann sidelobes decay at -18 dB/octave; +/- 20 bins
    // keeps spectral leakage below -85 dB while preserving all harmonics (>= 2*f0).
    let mask_radius = (expected_bin / 8).clamp(4, 20);
    let fund_lo = (expected_bin - mask_radius).max(1) as usize;
    let fund_hi = (expected_bin + mask_radius).min((nyquist_bin - 1) as isize) as usize;

    let mut fund_power = 0.0_f64;
    let mut noise_power = 0.0_f64;
    for (bin, c) in spectrum.iter().enumerate().take(nyquist_bin).skip(1) {
        let p = c.norm_sq();
        if (fund_lo..=fund_hi).contains(&bin) {
            fund_power += p;
        } else if bin >= 8 {
            // Skip DC + Hann DC sidelobe
            noise_power += p;
        }
    }

    10.0 * (noise_power / fund_power.max(1.0e-24)).max(1.0e-18).log10()
}

pub fn rms(samples: &[f32]) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum_sq: f64 = samples.iter().map(|&x| f64::from(x) * f64::from(x)).sum();
    (sum_sq / (samples.len() as f64)).sqrt()
}

pub fn find_peak_index(samples: &[f32]) -> (usize, f32) {
    let mut best_idx = 0usize;
    let mut best_val = 0.0_f32;
    for (i, &s) in samples.iter().enumerate() {
        let a = s.abs();
        if a > best_val {
            best_val = a;
            best_idx = i;
        }
    }
    (best_idx, best_val)
}

pub fn max_sample_step(samples: &[f32]) -> f32 {
    samples
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0_f32, f32::max)
}

pub fn assert_strictly_finite_bounded(samples: &[f32], label: &str) {
    for (idx, &s) in samples.iter().enumerate() {
        assert!(s.is_finite(), "{label}: non-finite sample at {idx}: {s}");
        assert!(
            (-1.0..=1.0).contains(&s),
            "{label}: out-of-bounds sample at {idx}: {s}"
        );
    }
}
