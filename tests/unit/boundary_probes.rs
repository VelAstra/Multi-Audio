use multi_audio::core::config::{load_config, save_config_atomic, CONFIG_SCHEMA_VERSION};
use multi_audio::core::dsp::DelayLine;
use multi_audio::core::guard::{endpoint_id_hash, validate_sink_activation, FeedbackGuardError};
use multi_audio::core::resampler::WindowedSincResampler;
use multi_audio::core::types::{
    AppConfig, AppSettings, CaptureModeStatus, RoutingProfile, SinkConfig, MAX_DELAY_MS,
};
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "multi_audio_boundary_{prefix}_{}_{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[test]
fn resampler_extreme_sample_rates_preserve_time_scale() {
    // Supported endpoint rates span 8 kHz .. 192 kHz (ratios 1/24 .. 24, plus +/-5000 ppm drift).
    let pairs: &[(u32, u32)] = &[
        (8_000, 48_000),
        (16_000, 48_000),
        (48_000, 8_000),
        (48_000, 16_000),
        (44_100, 192_000),
        (192_000, 44_100),
        (8_000, 192_000),
        (16_000, 192_000),
        (192_000, 16_000),
        (192_000, 8_000),
    ];

    for &(src_rate, dst_rate) in pairs {
        let mut resampler = WindowedSincResampler::new();
        let ratio = f64::from(src_rate) / f64::from(dst_rate);

        // 0.5 s of 250 Hz sine (well below 8 kHz Nyquist = 4 kHz)
        let src_len = (src_rate as usize) / 2;
        let mut src = Vec::with_capacity(src_len);
        for n in 0..src_len {
            let phase = 2.0 * core::f64::consts::PI * 250.0 * (n as f64) / f64::from(src_rate);
            let s = (0.5 * phase.sin()) as f32;
            src.push([s, -s]);
        }

        let expected_out = (dst_rate as usize) / 2;
        let mut out = vec![[0.0_f32; 2]; expected_out * 3];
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

        assert!(
            out[..out_off]
                .iter()
                .all(|f| f[0].is_finite() && f[1].is_finite()),
            "{src_rate} -> {dst_rate} produced non-finite sample"
        );

        let tolerance = (expected_out as f64) * 0.05 + 128.0;
        let diff = (out_off as f64 - expected_out as f64).abs();
        assert!(
            diff <= tolerance,
            "time-scale mismatch for {src_rate} -> {dst_rate} (ratio={ratio:.5}): wrote {out_off} frames, expected ~{expected_out} (diff={diff:.1} > {tolerance:.1})"
        );
    }
}

#[test]
fn delay_line_rapid_0ms_to_500ms_slew_and_extreme_rates() {
    for &sr in &[8_000_u32, 48_000, 192_000] {
        let mut dl = DelayLine::new(MAX_DELAY_MS, sr);
        dl.set_delay_ms(0, sr);
        assert_eq!(dl.target_delay_frames(), 0);

        let mut prev = [0.0_f32; 2];
        let mut max_step = 0.0_f32;

        // Alternate target delay between 0 ms and 500 ms every 50 ms on a 100 Hz sine
        let step_interval = (sr as usize) / 20;
        let total = sr as usize * 2;
        for i in 0..total {
            if i % step_interval == 0 {
                let target = if (i / step_interval).is_multiple_of(2) {
                    MAX_DELAY_MS
                } else {
                    0
                };
                dl.set_delay_ms(target, sr);
            }
            let phase = 2.0 * core::f32::consts::PI * 100.0 * (i as f32) / (sr as f32);
            let s = 0.5 * phase.sin();
            let out = dl.process_frame_stereo([s, -s]);
            assert!(out[0].is_finite() && out[1].is_finite());
            assert!(out[0].abs() <= 0.5001 && out[1].abs() <= 0.5001);
            if i > 8 {
                max_step = max_step.max((out[0] - prev[0]).abs());
            }
            prev = out;
        }
        assert!(
            max_step < 0.25,
            "sr={sr} rapid 0<->500ms slew produced large step: {max_step}"
        );
    }
}

#[test]
fn config_unicode_whitespace_and_appsettings_edge_cases() {
    let dir = TempDirGuard::new("unicode_edge");
    let cfg_path = dir.path.join("config.json");

    let unicode_id_upper = "{0.0.0.0}.{スピーカー-αβγ-AAA}";
    let unicode_id_lower_ws = "  {0.0.0.0}.{スピーカー-αβγ-aaa} \t";

    let raw_cfg = AppConfig {
        schema_version: 0,
        master_muted: true,
        active_profile_id: "missing-id".to_string(),
        app_settings: AppSettings {
            start_with_windows: true,
            minimize_to_tray_on_close: false,
            start_minimized: true,
        },
        profiles: vec![RoutingProfile {
            id: "unicode-prof".to_string(),
            name: "日本語🎧Profile".to_string(),
            sinks: vec![
                SinkConfig {
                    endpoint_id: unicode_id_upper.to_string(),
                    display_name: "スピーカー 🎧".to_string(),
                    enabled: false,
                    volume_percent: 100,
                    muted: false,
                    delay_ms: 0,
                },
                SinkConfig {
                    endpoint_id: unicode_id_lower_ws.to_string(),
                    display_name: "スピーカー 🎧 Updated".to_string(),
                    enabled: true,
                    volume_percent: 250,
                    muted: true,
                    delay_ms: 900,
                },
            ],
        }],
    };

    save_config_atomic(&cfg_path, &raw_cfg).unwrap();
    let loaded = load_config(&cfg_path);
    assert_eq!(loaded.schema_version, CONFIG_SCHEMA_VERSION);
    assert_eq!(loaded.active_profile_id, "unicode-prof");
    assert_eq!(loaded.app_settings, raw_cfg.app_settings);
    assert_eq!(loaded.profiles[0].name, "日本語🎧Profile");
    assert_eq!(loaded.profiles[0].sinks.len(), 1);
    assert_eq!(
        loaded.profiles[0].sinks[0].endpoint_id,
        "{0.0.0.0}.{スピーカー-αβγ-aaa}"
    );
    assert_eq!(loaded.profiles[0].sinks[0].volume_percent, 200);
    assert_eq!(loaded.profiles[0].sinks[0].delay_ms, 500);
}

#[test]
fn feedback_guard_case_insensitive_and_unicode_ids() {
    let unicode_cap = "{0.0.0.0}.{デバイス-AbC}";
    let unicode_same_ascii_case = "{0.0.0.0}.{デバイス-aBc}";
    let mode = CaptureModeStatus::EndpointLoopbackFallback {
        captured_endpoint_hash: endpoint_id_hash(unicode_cap),
    };

    assert_eq!(
        validate_sink_activation(mode, unicode_same_ascii_case, Some(unicode_cap)),
        Err(FeedbackGuardError::SelfRoutingLoopbackForbidden {
            endpoint_id: unicode_same_ascii_case.to_string(),
        })
    );

    let err_mode = CaptureModeStatus::Error { hresult: -1 };
    assert_eq!(
        validate_sink_activation(err_mode, unicode_same_ascii_case, Some(unicode_cap)),
        Err(FeedbackGuardError::SelfRoutingLoopbackForbidden {
            endpoint_id: unicode_same_ascii_case.to_string(),
        })
    );
}
