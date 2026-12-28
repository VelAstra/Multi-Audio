use multi_audio::core::pipeline::CaptureSource;

pub struct SineGenerator {
    sample_rate_hz: u32,
    freq_hz: f64,
    amplitude_l: f32,
    amplitude_r: f32,
    frame_idx: u64,
}

impl SineGenerator {
    pub fn new(sample_rate_hz: u32, freq_hz: f64, amplitude: f32) -> Self {
        Self::new_stereo(sample_rate_hz, freq_hz, amplitude, amplitude)
    }

    pub fn new_stereo(
        sample_rate_hz: u32,
        freq_hz: f64,
        amplitude_l: f32,
        amplitude_r: f32,
    ) -> Self {
        Self {
            sample_rate_hz,
            freq_hz,
            amplitude_l,
            amplitude_r,
            frame_idx: 0,
        }
    }
}

impl CaptureSource for SineGenerator {
    fn sample_rate(&self) -> u32 {
        self.sample_rate_hz
    }

    fn channels(&self) -> u16 {
        2
    }

    fn next_quantum(&mut self, out_stereo: &mut [[f32; 2]]) -> (usize, bool) {
        let sr = f64::from(self.sample_rate_hz);
        for frame in out_stereo.iter_mut() {
            let phase = 2.0 * core::f64::consts::PI * self.freq_hz * (self.frame_idx as f64) / sr;
            let s = phase.sin() as f32;
            *frame = [self.amplitude_l * s, self.amplitude_r * s];
            self.frame_idx += 1;
        }
        (out_stereo.len(), false)
    }
}

pub struct MultiToneGenerator {
    sample_rate_hz: u32,
    tones: Vec<(f64, f32)>,
    frame_idx: u64,
}

impl MultiToneGenerator {
    pub fn new(sample_rate_hz: u32, tones: Vec<(f64, f32)>) -> Self {
        Self {
            sample_rate_hz,
            tones,
            frame_idx: 0,
        }
    }
}

impl CaptureSource for MultiToneGenerator {
    fn sample_rate(&self) -> u32 {
        self.sample_rate_hz
    }

    fn channels(&self) -> u16 {
        2
    }

    fn next_quantum(&mut self, out_stereo: &mut [[f32; 2]]) -> (usize, bool) {
        let sr = f64::from(self.sample_rate_hz);
        for frame in out_stereo.iter_mut() {
            let mut sum = 0.0_f32;
            let t = (self.frame_idx as f64) / sr;
            for &(freq, amp) in &self.tones {
                sum += amp * ((2.0 * core::f64::consts::PI * freq * t).sin() as f32);
            }
            *frame = [sum, sum];
            self.frame_idx += 1;
        }
        (out_stereo.len(), false)
    }
}

pub struct UnitImpulseGenerator {
    sample_rate_hz: u32,
    impulse_frame: u64,
    amplitude: f32,
    frame_idx: u64,
}

impl UnitImpulseGenerator {
    pub fn new(sample_rate_hz: u32, impulse_frame: u64, amplitude: f32) -> Self {
        Self {
            sample_rate_hz,
            impulse_frame,
            amplitude,
            frame_idx: 0,
        }
    }
}

impl CaptureSource for UnitImpulseGenerator {
    fn sample_rate(&self) -> u32 {
        self.sample_rate_hz
    }

    fn channels(&self) -> u16 {
        2
    }

    fn next_quantum(&mut self, out_stereo: &mut [[f32; 2]]) -> (usize, bool) {
        for frame in out_stereo.iter_mut() {
            if self.frame_idx == self.impulse_frame {
                *frame = [self.amplitude, self.amplitude];
            } else {
                *frame = [0.0, 0.0];
            }
            self.frame_idx += 1;
        }
        (out_stereo.len(), false)
    }
}

pub struct LogChirpGenerator {
    sample_rate_hz: u32,
    f0_hz: f64,
    f1_hz: f64,
    duration_sec: f64,
    amplitude: f32,
    frame_idx: u64,
}

impl LogChirpGenerator {
    pub fn new(
        sample_rate_hz: u32,
        f0_hz: f64,
        f1_hz: f64,
        duration_sec: f64,
        amplitude: f32,
    ) -> Self {
        Self {
            sample_rate_hz,
            f0_hz,
            f1_hz,
            duration_sec: duration_sec.max(0.01),
            amplitude,
            frame_idx: 0,
        }
    }
}

impl CaptureSource for LogChirpGenerator {
    fn sample_rate(&self) -> u32 {
        self.sample_rate_hz
    }

    fn channels(&self) -> u16 {
        2
    }

    fn next_quantum(&mut self, out_stereo: &mut [[f32; 2]]) -> (usize, bool) {
        let sr = f64::from(self.sample_rate_hz);
        let k = (self.f1_hz / self.f0_hz).ln() / self.duration_sec;
        for frame in out_stereo.iter_mut() {
            let t = ((self.frame_idx as f64) / sr) % self.duration_sec;
            let phase = 2.0 * core::f64::consts::PI * self.f0_hz * (((k * t).exp() - 1.0) / k);
            let s = self.amplitude * (phase.sin() as f32);
            *frame = [s, s];
            self.frame_idx += 1;
        }
        (out_stereo.len(), false)
    }
}

pub struct FaultStreamGenerator {
    sample_rate_hz: u32,
    quantum_idx: u64,
    frame_idx: u64,
}

impl FaultStreamGenerator {
    pub fn new(sample_rate_hz: u32) -> Self {
        Self {
            sample_rate_hz,
            quantum_idx: 0,
            frame_idx: 0,
        }
    }
}

impl CaptureSource for FaultStreamGenerator {
    fn sample_rate(&self) -> u32 {
        self.sample_rate_hz
    }

    fn channels(&self) -> u16 {
        2
    }

    fn next_quantum(&mut self, out_stereo: &mut [[f32; 2]]) -> (usize, bool) {
        let q = self.quantum_idx;
        self.quantum_idx += 1;
        let sr = f64::from(self.sample_rate_hz);

        // Pattern:
        // q % 16 in 0..8 -> valid full-scale 1 kHz sine (for 200% overdrive test)
        // q % 16 == 8    -> adversarial NaN / Inf / -Inf / subnormal / -0.0 injection
        // q % 16 in 9..16 -> AUDCLNT_BUFFERFLAGS_SILENT chunk (contains garbage values that must be ignored)
        match q % 16 {
            0..=7 => {
                for frame in out_stereo.iter_mut() {
                    let phase = 2.0 * core::f64::consts::PI * 1000.0 * (self.frame_idx as f64) / sr;
                    let s = phase.sin() as f32;
                    *frame = [s, s];
                    self.frame_idx += 1;
                }
                (out_stereo.len(), false)
            }
            8 => {
                let bad_values = [
                    f32::NAN,
                    f32::INFINITY,
                    f32::NEG_INFINITY,
                    -0.0_f32,
                    1.0e-38_f32,
                    -1.0e-30_f32,
                    0.5_f32,
                    -0.5_f32,
                ];
                for (i, frame) in out_stereo.iter_mut().enumerate() {
                    let l = bad_values[i % bad_values.len()];
                    let r = bad_values[(i + 3) % bad_values.len()];
                    *frame = [l, r];
                    self.frame_idx += 1;
                }
                (out_stereo.len(), false)
            }
            _ => {
                // Intentionally place non-zero/NaN values in buffer while setting silent=true;
                // CaptureFanOut must ignore buffer contents and push 0.0.
                for (i, frame) in out_stereo.iter_mut().enumerate() {
                    *frame = if i % 2 == 0 {
                        [f32::NAN, 0.99]
                    } else {
                        [1.0e-37, f32::INFINITY]
                    };
                    self.frame_idx += 1;
                }
                (out_stereo.len(), true)
            }
        }
    }
}
