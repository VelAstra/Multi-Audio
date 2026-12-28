use crate::core::types::{AppConfig, RoutingProfile, SinkConfig, MAX_DELAY_MS, MAX_VOLUME_PERCENT};
use std::collections::HashSet;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub const CONFIG_SCHEMA_VERSION: u32 = 1;

/// Resolves `config.json` path:
/// - Portable mode if `exe_dir/portable.flag` exists -> `exe_dir/config.json`
/// - Standard mode -> `appdata_dir/Multi-Audio/config.json`
pub fn resolve_config_path(exe_dir: &Path, appdata_dir: &Path) -> PathBuf {
    if exe_dir.join("portable.flag").is_file() {
        exe_dir.join("config.json")
    } else {
        appdata_dir.join("Multi-Audio").join("config.json")
    }
}

fn sanitize_config(mut cfg: AppConfig) -> AppConfig {
    if cfg.schema_version == 0 {
        cfg.schema_version = CONFIG_SCHEMA_VERSION;
    }
    if cfg.profiles.is_empty() {
        cfg.profiles.push(RoutingProfile {
            id: "default".to_string(),
            name: "Default".to_string(),
            sinks: Vec::new(),
        });
    }
    for profile in &mut cfg.profiles {
        let mut seen_ids: HashSet<String> = HashSet::with_capacity(profile.sinks.len());
        let mut deduped: Vec<SinkConfig> = Vec::with_capacity(profile.sinks.len());
        for mut sink in profile.sinks.drain(..).rev() {
            let trimmed_id = sink.endpoint_id.trim();
            if trimmed_id.is_empty() {
                continue;
            }
            if trimmed_id.len() != sink.endpoint_id.len() {
                sink.endpoint_id = trimmed_id.to_string();
            }
            let normalized_key = sink.endpoint_id.to_ascii_lowercase();
            if !seen_ids.insert(normalized_key) {
                continue;
            }
            sink.volume_percent = sink.volume_percent.min(MAX_VOLUME_PERCENT);
            sink.delay_ms = sink.delay_ms.min(MAX_DELAY_MS);
            deduped.push(sink);
        }
        deduped.reverse();
        profile.sinks = deduped;
    }
    if !cfg.profiles.iter().any(|p| p.id == cfg.active_profile_id) {
        if let Some(first) = cfg.profiles.first() {
            cfg.active_profile_id = first.id.clone();
        }
    }
    cfg
}

/// Loads configuration from `path`.
/// Returns a sensible default profile if missing, and backs up corrupt JSON before falling back.
pub fn load_config(path: &Path) -> AppConfig {
    let Ok(raw) = fs::read_to_string(path) else {
        return AppConfig::default();
    };

    match serde_json::from_str::<AppConfig>(&raw) {
        Ok(cfg) => sanitize_config(cfg),
        Err(_) => {
            let mut backup_os: OsString = path.as_os_str().to_os_string();
            backup_os.push(".corrupt");
            let backup_path = PathBuf::from(backup_os);
            let _ = fs::copy(path, &backup_path);
            AppConfig::default()
        }
    }
}

/// Atomically writes `config` as pretty JSON via `<path>.tmp` + `sync_all` + `rename`.
pub fn save_config_atomic(path: &Path, config: &AppConfig) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }

    let sanitized = sanitize_config(config.clone());
    let json = serde_json::to_string_pretty(&sanitized)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;

    let mut tmp_os: OsString = path.as_os_str().to_os_string();
    tmp_os.push(".tmp");
    let tmp_path = PathBuf::from(tmp_os);

    {
        let mut file = File::create(&tmp_path)?;
        file.write_all(json.as_bytes())?;
        file.sync_all()?;
    }

    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::types::AppSettings;

    fn sink(id: &str, volume_percent: u16, delay_ms: u16, enabled: bool) -> SinkConfig {
        SinkConfig {
            endpoint_id: id.to_string(),
            display_name: id.to_string(),
            enabled,
            volume_percent,
            muted: false,
            delay_ms,
        }
    }

    #[test]
    fn sanitize_deduplicates_sinks_case_insensitively_keeping_last_and_clamps() {
        let cfg = AppConfig {
            schema_version: 0,
            master_muted: false,
            active_profile_id: "missing".to_string(),
            app_settings: AppSettings::default(),
            profiles: vec![RoutingProfile {
                id: "desk".to_string(),
                name: "Desk".to_string(),
                sinks: vec![
                    sink("{0.0.0.0}.{AAA}", 50, 10, false),
                    sink("", 100, 0, true),
                    sink("   \t  ", 100, 0, true),
                    sink("{0.0.0.0}.{BBB}", 80, 25, true),
                    sink("  {0.0.0.0}.{aaa}  ", 999, 1200, true),
                    sink("{0.0.0.0}.{CCC}", 120, 40, false),
                ],
            }],
        };

        let sanitized = sanitize_config(cfg);
        assert_eq!(sanitized.schema_version, CONFIG_SCHEMA_VERSION);
        assert_eq!(sanitized.active_profile_id, "desk");

        let sinks = &sanitized.profiles[0].sinks;
        assert_eq!(sinks.len(), 3);

        // Last occurrence kept at its position, trimmed, and clamped
        assert_eq!(sinks[0].endpoint_id, "{0.0.0.0}.{BBB}");
        assert_eq!(sinks[0].volume_percent, 80);
        assert_eq!(sinks[0].delay_ms, 25);
        assert!(sinks[0].enabled);

        assert_eq!(sinks[1].endpoint_id, "{0.0.0.0}.{aaa}");
        assert_eq!(sinks[1].volume_percent, MAX_VOLUME_PERCENT);
        assert_eq!(sinks[1].delay_ms, MAX_DELAY_MS);
        assert!(sinks[1].enabled);

        assert_eq!(sinks[2].endpoint_id, "{0.0.0.0}.{CCC}");
        assert_eq!(sinks[2].volume_percent, 120);
        assert_eq!(sinks[2].delay_ms, 40);
        assert!(!sinks[2].enabled);
    }
}
