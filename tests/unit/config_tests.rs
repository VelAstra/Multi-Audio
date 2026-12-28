use multi_audio::core::config::{
    load_config, resolve_config_path, save_config_atomic, CONFIG_SCHEMA_VERSION,
};
use multi_audio::core::types::{AppConfig, AppSettings, RoutingProfile, SinkConfig};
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
            "multi_audio_test_{prefix}_{}_{nanos}",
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
fn resolve_config_path_portable_vs_appdata() {
    let dir = TempDirGuard::new("resolve_cfg");
    let exe_dir = dir.path.join("exe");
    let appdata_dir = dir.path.join("appdata");
    fs::create_dir_all(&exe_dir).unwrap();
    fs::create_dir_all(&appdata_dir).unwrap();

    // Standard mode when portable.flag is absent
    assert_eq!(
        resolve_config_path(&exe_dir, &appdata_dir),
        appdata_dir.join("Multi-Audio").join("config.json")
    );

    // Portable mode when portable.flag exists
    fs::write(exe_dir.join("portable.flag"), b"").unwrap();
    assert_eq!(
        resolve_config_path(&exe_dir, &appdata_dir),
        exe_dir.join("config.json")
    );
}

#[test]
fn save_and_load_config_round_trip_and_offline_device_preservation() {
    let dir = TempDirGuard::new("round_trip");
    let cfg_path = dir.path.join("sub").join("config.json");

    let cfg = AppConfig {
        schema_version: CONFIG_SCHEMA_VERSION,
        master_muted: true,
        active_profile_id: "desk".to_string(),
        app_settings: AppSettings {
            start_with_windows: true,
            minimize_to_tray_on_close: false,
            start_minimized: true,
        },
        profiles: vec![RoutingProfile {
            id: "desk".to_string(),
            name: "Desk Setup".to_string(),
            sinks: vec![
                SinkConfig {
                    endpoint_id: "{0.0.0.00000000}.{offline-bt-device}".to_string(),
                    display_name: "Sony WH-1000XM5 (Offline)".to_string(),
                    enabled: true,
                    volume_percent: 135,
                    muted: false,
                    delay_ms: 45,
                },
                SinkConfig {
                    endpoint_id: "{0.0.0.00000000}.{out-of-range-clamp}".to_string(),
                    display_name: "Built-in Speakers".to_string(),
                    enabled: true,
                    volume_percent: 999,
                    muted: true,
                    delay_ms: 1200,
                },
            ],
        }],
    };

    save_config_atomic(&cfg_path, &cfg).unwrap();
    assert!(cfg_path.is_file());
    assert!(!dir.path.join("sub").join("config.json.tmp").exists());

    let loaded = load_config(&cfg_path);
    assert_eq!(loaded.schema_version, CONFIG_SCHEMA_VERSION);
    assert!(loaded.master_muted);
    assert_eq!(loaded.active_profile_id, "desk");
    assert_eq!(loaded.app_settings, cfg.app_settings);
    assert_eq!(loaded.profiles[0].sinks.len(), 2);
    // Offline device preserved verbatim
    assert_eq!(
        loaded.profiles[0].sinks[0].endpoint_id,
        "{0.0.0.00000000}.{offline-bt-device}"
    );
    assert_eq!(loaded.profiles[0].sinks[0].volume_percent, 135);
    // Out-of-range values sanitized on save/load
    assert_eq!(loaded.profiles[0].sinks[1].volume_percent, 200);
    assert_eq!(loaded.profiles[0].sinks[1].delay_ms, 500);
}

#[test]
fn missing_and_corrupt_config_handling() {
    let dir = TempDirGuard::new("corrupt_cfg");
    let missing_path = dir.path.join("does_not_exist.json");
    assert_eq!(load_config(&missing_path), AppConfig::default());

    let corrupt_path = dir.path.join("config.json");
    let corrupt_bytes = b"{ not valid json !!!";
    fs::write(&corrupt_path, corrupt_bytes).unwrap();

    let recovered = load_config(&corrupt_path);
    assert_eq!(recovered, AppConfig::default());

    let backup_path = dir.path.join("config.json.corrupt");
    assert!(backup_path.is_file());
    assert_eq!(fs::read(&backup_path).unwrap(), corrupt_bytes);
}

#[test]
fn load_and_save_config_deduplicate_mixed_case_sinks_last_wins_and_clamp() {
    use multi_audio::core::types::{MAX_DELAY_MS, MAX_VOLUME_PERCENT};

    let dir = TempDirGuard::new("dedup_sinks");
    let cfg_path = dir.path.join("config.json");

    let mk_sink =
        |id: &str, name: &str, enabled: bool, vol: u16, muted: bool, delay: u16| SinkConfig {
            endpoint_id: id.to_string(),
            display_name: name.to_string(),
            enabled,
            volume_percent: vol,
            muted,
            delay_ms: delay,
        };

    let cfg = AppConfig {
        schema_version: CONFIG_SCHEMA_VERSION,
        master_muted: false,
        active_profile_id: "desk".to_string(),
        app_settings: AppSettings::default(),
        profiles: vec![RoutingProfile {
            id: "desk".to_string(),
            name: "Desk".to_string(),
            sinks: vec![
                mk_sink("{0.0.0.0}.{AAA-111}", "Old AAA", false, 40, true, 15),
                mk_sink("", "Empty ID", true, 100, false, 0),
                mk_sink("   \t\n ", "Whitespace ID", true, 100, false, 0),
                mk_sink(
                    "  {0.0.0.0}.{BBB-222}  ",
                    "Trimmed BBB",
                    true,
                    85,
                    false,
                    30,
                ),
                mk_sink("  {0.0.0.0}.{aaa-111} ", "New aaa", true, 999, false, 1_200),
                mk_sink("{0.0.0.0}.{bbb-222}", "Last bbb", false, 250, true, 750),
            ],
        }],
    };

    save_config_atomic(&cfg_path, &cfg).unwrap();
    let loaded = load_config(&cfg_path);
    let sinks = &loaded.profiles[0].sinks;
    assert_eq!(sinks.len(), 2);

    // Last-wins case-insensitive deduplication preserves relative order of last occurrences.
    assert_eq!(sinks[0].endpoint_id, "{0.0.0.0}.{aaa-111}");
    assert_eq!(sinks[0].display_name, "New aaa");
    assert!(sinks[0].enabled);
    assert!(!sinks[0].muted);
    assert_eq!(sinks[0].volume_percent, MAX_VOLUME_PERCENT);
    assert_eq!(sinks[0].delay_ms, MAX_DELAY_MS);

    assert_eq!(sinks[1].endpoint_id, "{0.0.0.0}.{bbb-222}");
    assert_eq!(sinks[1].display_name, "Last bbb");
    assert!(!sinks[1].enabled);
    assert!(sinks[1].muted);
    assert_eq!(sinks[1].volume_percent, MAX_VOLUME_PERCENT);
    assert_eq!(sinks[1].delay_ms, MAX_DELAY_MS);

    // Also verify load_config sanitizes unsanitized raw JSON directly on read.
    let raw_json = serde_json::to_string_pretty(&cfg).unwrap();
    let raw_path = dir.path.join("raw_unsanitized.json");
    fs::write(&raw_path, raw_json).unwrap();
    let loaded_raw = load_config(&raw_path);
    assert_eq!(loaded_raw.profiles[0].sinks, *sinks);
}
