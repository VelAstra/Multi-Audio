use multi_audio::core::dsp::{
    normalize_capture_to_stereo, sanitize_sample, soft_clip, CaptureSampleFormat, ChannelMatrix,
    DelayLine, GainRamp, MeterBallistics,
};
use multi_audio::core::types::{MAX_DELAY_MS, MIN_DB_X10};

#[test]
fn sanitize_sample_flushes_non_finite_and_subnormals() {
    assert_eq!(sanitize_sample(f32::NAN), 0.0);
    assert_eq!(sanitize_sample(f32::INFINITY), 0.0);
    assert_eq!(sanitize_sample(f32::NEG_INFINITY), 0.0);
    assert_eq!(sanitize_sample(1.0e-30_f32), 0.0);
    assert_eq!(sanitize_sample(-1.0e-30_f32), 0.0);
    assert_eq!(sanitize_sample(1.0e-38_f32), 0.0);
    assert_eq!(sanitize_sample(-0.0_f32).to_bits(), 0.0_f32.to_bits());

    assert_eq!(sanitize_sample(0.5_f32), 0.5_f32);
    assert_eq!(sanitize_sample(-0.75_f32), -0.75_f32);
    assert_eq!(sanitize_sample(1.0e-12_f32), 1.0e-12_f32);
}

#[test]
fn soft_clip_bounds_and_unity_region() {
    // [-0.85, 0.85] passes untouched
    for &x in &[-0.85_f32, -0.5, 0.0, 0.25, 0.85] {
        assert!((soft_clip(x) - x).abs() < 1e-7);
    }

    // Extreme overdrive stays strictly in [-1.0, 1.0]
    for &x in &[-100.0_f32, -4.0, -2.0, -1.0, 1.0, 2.0, 4.0, 100.0] {
        let y = soft_clip(x);
        assert!(y.is_finite());
        assert!((-1.0..=1.0).contains(&y), "soft_clip({x}) = {y}");
    }

    // Non-finite and subnormals sanitize to 0.0
    assert_eq!(soft_clip(f32::NAN), 0.0);
    assert_eq!(soft_clip(f32::INFINITY), 0.0);
    assert_eq!(soft_clip(1.0e-30_f32), 0.0);
}

#[test]
fn channel_matrix_conversions_without_clipping() {
    // 1ch -> 2ch (dual mono)
    let mut stereo = [0.0_f32; 2];
    ChannelMatrix::mix_frame(&[0.6], 1, &mut stereo, 2);
    assert_eq!(stereo, [0.6, 0.6]);

    // 2ch -> 1ch (0.5 * (L + R), no +6 dB clip when L=R=1.0)
    let mut mono = [0.0_f32; 1];
    ChannelMatrix::mix_frame(&[1.0, 1.0], 2, &mut mono, 1);
    assert!((mono[0] - 1.0).abs() < 1e-6);

    ChannelMatrix::mix_frame(&[0.8, -0.4], 2, &mut mono, 1);
    assert!((mono[0] - 0.2).abs() < 1e-6);

    // 5.1 -> 2ch ITU-R BS.775 normalized (full-scale inputs must not exceed 1.0)
    let src_51 = [1.0_f32, 1.0, 1.0, 1.0, 1.0, 1.0];
    ChannelMatrix::mix_frame(&src_51, 6, &mut stereo, 2);
    assert!(stereo[0].abs() <= 1.0001 && stereo[1].abs() <= 1.0001);
    assert!((stereo[0] - 1.0).abs() < 1e-5);
    assert!((stereo[1] - 1.0).abs() < 1e-5);

    // 7.1 -> 2ch ITU-R BS.775 normalized
    let src_71 = [1.0_f32; 8];
    ChannelMatrix::mix_frame(&src_71, 8, &mut stereo, 2);
    assert!(stereo[0].abs() <= 1.0001 && stereo[1].abs() <= 1.0001);
    assert!((stereo[0] - 1.0).abs() < 1e-5);

    // 2ch -> 5.1 and 2ch -> 7.1 (front L/R preserved, rest zeroed)
    let mut out_51 = [9.0_f32; 6];
    ChannelMatrix::mix_frame(&[0.3, -0.7], 2, &mut out_51, 6);
    assert_eq!(out_51, [0.3, -0.7, 0.0, 0.0, 0.0, 0.0]);

    let mut out_71 = [9.0_f32; 8];
    ChannelMatrix::mix_frame(&[-0.25, 0.5], 2, &mut out_71, 8);
    assert_eq!(out_71, [-0.25, 0.5, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
}

#[test]
fn normalize_capture_formats_and_zero_guards() {
    // I16 stereo
    let i16_bytes: Vec<u8> = [16_384_i16, -16_384_i16]
        .into_iter()
        .flat_map(|s| s.to_le_bytes())
        .collect();
    let mut out = [[0.0_f32; 2]; 4];
    let n = normalize_capture_to_stereo(&i16_bytes, CaptureSampleFormat::I16, 2, &mut out);
    assert_eq!(n, 1);
    assert!((out[0][0] - 0.5).abs() < 1e-4);
    assert!((out[0][1] + 0.5).abs() < 1e-4);

    // I24 packed mono (+0.5 -> 4_194_304 = 0x400000)
    let val_24: i32 = 4_194_304;
    let b24 = val_24.to_le_bytes();
    let n24 = normalize_capture_to_stereo(&b24[0..3], CaptureSampleFormat::I24Packed, 1, &mut out);
    assert_eq!(n24, 1);
    assert!((out[0][0] - 0.5).abs() < 1e-5);
    assert!((out[0][1] - 0.5).abs() < 1e-5);

    // I32 stereo
    let i32_bytes: Vec<u8> = [1_073_741_824_i32, -1_073_741_824_i32]
        .into_iter()
        .flat_map(|s| s.to_le_bytes())
        .collect();
    let n32 = normalize_capture_to_stereo(&i32_bytes, CaptureSampleFormat::I32, 2, &mut out);
    assert_eq!(n32, 1);
    assert!((out[0][0] - 0.5).abs() < 1e-6);
    assert!((out[0][1] + 0.5).abs() < 1e-6);

    // F32 with NaN and subnormal
    let f32_bytes: Vec<u8> = [f32::NAN, 1.0e-35_f32]
        .into_iter()
        .flat_map(|s| s.to_le_bytes())
        .collect();
    let nf = normalize_capture_to_stereo(&f32_bytes, CaptureSampleFormat::F32, 2, &mut out);
    assert_eq!(nf, 1);
    assert_eq!(out[0], [0.0, 0.0]);

    // Zero channels / empty buffer safety
    assert_eq!(
        normalize_capture_to_stereo(&i16_bytes, CaptureSampleFormat::I16, 0, &mut out),
        0
    );
    assert_eq!(
        normalize_capture_to_stereo(&[], CaptureSampleFormat::F32, 2, &mut out),
        0
    );
}

#[test]
fn gain_ramp_smooth_without_zipper_step() {
    let sr = 48_000u32;
    let ramp_ms = 10.0_f32;
    let mut ramp = GainRamp::new(0.0, ramp_ms, sr);
    ramp.set_target(1.0);

    let max_step = 1.0_f32 / (ramp_ms * 0.001 * sr as f32) + 1e-6_f32;
    let mut prev = ramp.current();
    for _ in 0..480 {
        let cur = ramp.next_gain();
        let diff = (cur - prev).abs();
        assert!(
            diff <= max_step,
            "zipper jump detected: {diff} > {max_step}"
        );
        prev = cur;
    }
    assert!(ramp.is_settled());
    assert!((ramp.current() - 1.0).abs() < 1e-5);

    // Ramp down to 0
    ramp.set_target(0.0);
    for _ in 0..480 {
        let cur = ramp.next_gain();
        let diff = (cur - prev).abs();
        assert!(diff <= max_step, "zipper jump down: {diff} > {max_step}");
        prev = cur;
    }
    assert!(ramp.is_settled());
    assert!(ramp.current() <= 1e-6);
}

#[test]
fn delay_line_exact_sample_delay_and_smooth_slew() {
    let sr = 48_000u32;
    for &delay_ms in &[0_u16, 10, 180, 500] {
        let mut dl = DelayLine::new(MAX_DELAY_MS, sr);
        dl.set_delay_ms(delay_ms, sr);
        let expected_frames = (usize::from(delay_ms) * sr as usize + 500) / 1000;
        assert_eq!(dl.target_delay_frames(), expected_frames);

        let total = expected_frames + 100;
        let mut peak_idx = None;
        for i in 0..total {
            let inp = if i == 0 { [1.0, -0.5] } else { [0.0, 0.0] };
            let out = dl.process_frame_stereo(inp);
            if out[0] > 0.5 {
                assert!(peak_idx.is_none());
                peak_idx = Some(i);
                assert!((out[0] - 1.0).abs() < 1e-6);
                assert!((out[1] + 0.5).abs() < 1e-6);
            }
        }
        assert_eq!(peak_idx, Some(expected_frames));
    }

    // Smooth slew during live delay change on a steady 200 Hz sine wave
    let mut dl = DelayLine::new(MAX_DELAY_MS, sr);
    dl.set_delay_ms(10, sr);
    let mut max_delta = 0.0_f32;
    let mut prev = [0.0_f32; 2];

    for i in 0..12_000 {
        if i == 2_000 {
            dl.set_delay_ms(60, sr);
        }
        let phase = 2.0 * core::f32::consts::PI * 200.0 * (i as f32) / (sr as f32);
        let s = 0.5 * phase.sin();
        let out = dl.process_frame_stereo([s, s]);
        assert!(out[0].is_finite() && out[1].is_finite());
        if i > 600 {
            max_delta = max_delta.max((out[0] - prev[0]).abs());
        }
        prev = out;
    }
    // 200 Hz sine max derivative at 48 kHz is ~0.013/sample; with 0.05x slew it stays < 0.03
    assert!(
        max_delta < 0.03,
        "delay slew produced discontinuity: max_delta={max_delta}"
    );
}

#[test]
fn meter_ballistics_peak_hold_and_silence_decay() {
    let mut meter = MeterBallistics::new(48_000);
    let full_scale = vec![[1.0_f32, 1.0_f32]; 480];
    let (rms, peak) = meter.update_stereo(&full_scale);
    assert_eq!(rms, 0);
    assert_eq!(peak, 0);

    // 1 second of silence should decay by ~15 dB (-150 in 0.1 dB)
    let (rms_after, peak_after) = meter.update_silence(48_000);
    assert!((-160..=-140).contains(&rms_after), "rms_after={rms_after}");
    assert!(
        (-160..=-140).contains(&peak_after),
        "peak_after={peak_after}"
    );

    // 10 seconds of silence hits MIN_DB_X10 (-900)
    let (rms_floor, peak_floor) = meter.update_silence(480_000);
    assert_eq!(rms_floor, MIN_DB_X10);
    assert_eq!(peak_floor, MIN_DB_X10);
}
