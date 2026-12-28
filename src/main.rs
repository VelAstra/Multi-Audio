#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let exit_code = multi_audio::app::run();
    if exit_code != 0 {
        std::process::exit(exit_code);
    }
}
