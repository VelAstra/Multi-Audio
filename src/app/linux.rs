//! Linux CLI & interactive multi-device audio router entrypoint (PipeWire / PulseAudio).

use crate::audio_engine::linux::{
    list_sinks, set_port_latency_offset_ms, set_sink_mute, set_sink_volume, LinuxCombineRouter,
    COMBINED_SINK_NAME,
};
use crate::core::config::{load_config, resolve_config_path, save_config_atomic};
use crate::core::types::{AppConfig, SinkConfig, MAX_DELAY_MS, MAX_VOLUME_PERCENT};
use std::io::{self, BufRead, Write};
use std::path::PathBuf;

fn config_path() -> PathBuf {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."));
    let xdg_cfg = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| exe_dir.clone());
    resolve_config_path(&exe_dir, &xdg_cfg)
}

fn print_help() {
    println!(
        "Multi-Audio {} (Linux PipeWire / PulseAudio Multi-Device Router)

USAGE:
  multi-audio [OPTIONS]

OPTIONS:
  --list                     List all connected audio output sinks
  --route-all                Route system audio to ALL connected output sinks simultaneously
  --route <s1,s2,...>        Route system audio to the specified comma-separated sink names
  --volume <sink> <0-200>    Set sink volume percentage
  --mute <sink> <on|off>     Mute or unmute a sink
  --delay <sink> <0-500>     Set active port latency offset in ms
  --version                  Print version and exit
  --help                     Show this help message

Running without options starts an interactive terminal session that keeps the
combined sink ({COMBINED_SINK_NAME}) active until you type 'quit' or press Ctrl+C.",
        env!("CARGO_PKG_VERSION")
    );
}

fn print_sinks() -> Result<Vec<String>, String> {
    let sinks = list_sinks()?;
    if sinks.is_empty() {
        println!("No output sinks detected.");
        return Ok(Vec::new());
    }
    println!(
        "{:<4} {:<14} {:<8} {:<6} {:<6} {:<40} {}",
        "#", "TRANSPORT", "RATE", "VOL", "MUTE", "SINK NAME", "DESCRIPTION"
    );
    let mut names = Vec::with_capacity(sinks.len());
    for (idx, sink) in sinks.iter().enumerate() {
        let badge = format!("{:?}", sink.transport);
        let rate = format!("{:.1}k", (sink.sample_rate_hz as f32) / 1000.0);
        let vol = format!("{}%", sink.volume_percent);
        let mute = if sink.muted { "yes" } else { "no" };
        println!(
            "{:<4} {:<14} {:<8} {:<6} {:<6} {:<40} {}",
            idx + 1,
            badge,
            rate,
            vol,
            mute,
            sink.name,
            sink.description
        );
        names.push(sink.name.clone());
    }
    Ok(names)
}

fn save_active_selection(cfg_path: &PathBuf, cfg: &mut AppConfig, sink_names: &[String]) {
    if let Some(profile) = cfg
        .profiles
        .iter_mut()
        .find(|p| p.id == cfg.active_profile_id)
    {
        for name in sink_names {
            if let Some(existing) = profile.sinks.iter_mut().find(|s| s.endpoint_id == *name) {
                existing.enabled = true;
            } else {
                profile.sinks.push(SinkConfig {
                    endpoint_id: name.clone(),
                    display_name: name.clone(),
                    enabled: true,
                    volume_percent: 100,
                    muted: false,
                    delay_ms: 0,
                });
            }
        }
    }
    let _ = save_config_atomic(cfg_path, cfg);
}

fn run_interactive(cfg_path: &PathBuf, cfg: &mut AppConfig, initial_sinks: Vec<String>) -> i32 {
    let mut router = LinuxCombineRouter::new();
    let mut selected = initial_sinks;

    if !selected.is_empty() {
        match router.apply_sinks(&selected) {
            Ok(()) => {
                println!(
                    "Routing active across {} device(s) via '{COMBINED_SINK_NAME}'.",
                    selected.len()
                );
                save_active_selection(cfg_path, cfg, &selected);
            }
            Err(err) => {
                eprintln!("Warning: could not activate combined sink: {err}");
            }
        }
    }

    println!("Commands: list | all | use <s1,s2,...> | vol <sink> <0-200> | mute <sink> <on|off> | delay <sink> <0-500> | quit");
    let stdin = io::stdin();
    let mut stdout = io::stdout();

    loop {
        print!("multi-audio> ");
        let _ = stdout.flush();
        let mut line = String::new();
        match stdin.lock().read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(err) => {
                eprintln!("Input error: {err}");
                break;
            }
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.is_empty() {
            continue;
        }
        match parts[0] {
            "quit" | "exit" | "q" => break,
            "list" | "ls" => {
                if let Err(err) = print_sinks() {
                    eprintln!("Error: {err}");
                }
            }
            "all" => match list_sinks() {
                Ok(sinks) => {
                    selected = sinks.into_iter().map(|s| s.name).collect();
                    match router.apply_sinks(&selected) {
                        Ok(()) => {
                            println!("Routing active across {} device(s).", selected.len());
                            save_active_selection(cfg_path, cfg, &selected);
                        }
                        Err(err) => eprintln!("Error: {err}"),
                    }
                }
                Err(err) => eprintln!("Error: {err}"),
            },
            "use" if parts.len() >= 2 => {
                selected = parts[1]
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
                match router.apply_sinks(&selected) {
                    Ok(()) => {
                        println!("Routing active across {} device(s).", selected.len());
                        save_active_selection(cfg_path, cfg, &selected);
                    }
                    Err(err) => eprintln!("Error: {err}"),
                }
            }
            "vol" if parts.len() >= 3 => match parts[2].parse::<u16>() {
                Ok(pct) => {
                    let clamped = pct.min(MAX_VOLUME_PERCENT);
                    if let Err(err) = set_sink_volume(parts[1], clamped) {
                        eprintln!("Error: {err}");
                    } else {
                        println!("Set {} volume to {clamped}%", parts[1]);
                    }
                }
                Err(_) => eprintln!("Invalid volume percentage (expected 0..200)."),
            },
            "mute" if parts.len() >= 3 => {
                let muted = matches!(parts[2].to_ascii_lowercase().as_str(), "on" | "true" | "1");
                if let Err(err) = set_sink_mute(parts[1], muted) {
                    eprintln!("Error: {err}");
                } else {
                    println!(
                        "Set {} mute to {}",
                        parts[1],
                        if muted { "on" } else { "off" }
                    );
                }
            }
            "delay" if parts.len() >= 3 => match parts[2].parse::<u16>() {
                Ok(ms) => {
                    let clamped = ms.min(MAX_DELAY_MS);
                    match list_sinks() {
                        Ok(sinks) => {
                            if let Some(port) = sinks
                                .iter()
                                .find(|s| s.name == parts[1])
                                .and_then(|s| s.active_port.as_deref())
                            {
                                if let Err(err) =
                                    set_port_latency_offset_ms(parts[1], port, clamped)
                                {
                                    eprintln!("Error: {err}");
                                } else {
                                    println!("Set {} latency offset to {clamped} ms", parts[1]);
                                }
                            } else {
                                eprintln!("No active port found for sink '{}'.", parts[1]);
                            }
                        }
                        Err(err) => eprintln!("Error: {err}"),
                    }
                }
                Err(_) => eprintln!("Invalid delay in ms (expected 0..500)."),
            },
            _ => {
                println!("Unknown command. Use: list | all | use <s1,s2,...> | vol | mute | delay | quit");
            }
        }
    }

    router.teardown();
    println!("Multi-Audio stopped and restored previous default output.");
    0
}

pub fn run() -> i32 {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cfg_path = config_path();
    let mut cfg = load_config(&cfg_path);

    if args.is_empty() {
        let sinks = match list_sinks() {
            Ok(list) => list.into_iter().map(|s| s.name).collect(),
            Err(err) => {
                eprintln!("Error querying PipeWire/PulseAudio sinks via pactl: {err}");
                return 1;
            }
        };
        return run_interactive(&cfg_path, &mut cfg, sinks);
    }

    match args[0].as_str() {
        "--version" | "-V" => {
            println!("Multi-Audio {}", env!("CARGO_PKG_VERSION"));
            0
        }
        "--help" | "-h" => {
            print_help();
            0
        }
        "--list" => match print_sinks() {
            Ok(_) => 0,
            Err(err) => {
                eprintln!("Error: {err}");
                1
            }
        },
        "--route-all" => match list_sinks() {
            Ok(sinks) => {
                let names: Vec<String> = sinks.into_iter().map(|s| s.name).collect();
                run_interactive(&cfg_path, &mut cfg, names)
            }
            Err(err) => {
                eprintln!("Error: {err}");
                1
            }
        },
        "--route" if args.len() >= 2 => {
            let names: Vec<String> = args[1]
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            run_interactive(&cfg_path, &mut cfg, names)
        }
        "--volume" if args.len() >= 3 => match args[2].parse::<u16>() {
            Ok(pct) => match set_sink_volume(&args[1], pct) {
                Ok(()) => 0,
                Err(err) => {
                    eprintln!("Error: {err}");
                    1
                }
            },
            Err(_) => {
                eprintln!("Invalid volume percentage (expected 0..200).");
                1
            }
        },
        "--mute" if args.len() >= 3 => {
            let muted = matches!(args[2].to_ascii_lowercase().as_str(), "on" | "true" | "1");
            match set_sink_mute(&args[1], muted) {
                Ok(()) => 0,
                Err(err) => {
                    eprintln!("Error: {err}");
                    1
                }
            }
        }
        "--delay" if args.len() >= 3 => match args[2].parse::<u16>() {
            Ok(ms) => match list_sinks() {
                Ok(sinks) => {
                    if let Some(port) = sinks
                        .iter()
                        .find(|s| s.name == args[1])
                        .and_then(|s| s.active_port.as_deref())
                    {
                        match set_port_latency_offset_ms(&args[1], port, ms) {
                            Ok(()) => 0,
                            Err(err) => {
                                eprintln!("Error: {err}");
                                1
                            }
                        }
                    } else {
                        eprintln!("No active port found for sink '{}'.", args[1]);
                        1
                    }
                }
                Err(err) => {
                    eprintln!("Error: {err}");
                    1
                }
            },
            Err(_) => {
                eprintln!("Invalid delay ms (expected 0..500).");
                1
            }
        },
        other => {
            eprintln!("Unknown or incomplete argument: {other}\n");
            print_help();
            1
        }
    }
}
