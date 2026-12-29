#[cfg(not(windows))]
pub mod linux;
#[cfg(windows)]
pub mod single_instance;
#[cfg(windows)]
pub mod startup;

#[cfg(windows)]
pub fn run() -> i32 {
    use crate::ui::{self, UiError};
    use single_instance::{SingleInstanceGuard, SingleInstanceOutcome};
    use windows::core::HSTRING;
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};

    fn show_fatal_error(title: &str, body: &str) {
        let title_w: HSTRING = title.into();
        let body_w: HSTRING = body.into();
        unsafe {
            let _ = MessageBoxW(None, &body_w, &title_w, MB_OK | MB_ICONERROR);
        }
    }

    let cli_minimized = std::env::args().any(|arg| arg.eq_ignore_ascii_case("--minimized"));

    let _instance_guard = match SingleInstanceGuard::acquire() {
        Ok(SingleInstanceOutcome::Acquired(guard)) => guard,
        Ok(SingleInstanceOutcome::AlreadyRunning) => return 0,
        Err(err) => {
            if !cli_minimized {
                show_fatal_error("Multi-Audio Startup Error", &err);
            }
            return 1;
        }
    };

    if let Err(err) = ui::run_ui_app(cli_minimized) {
        match &err {
            UiError::EngineInit {
                message,
                start_minimized,
            } => {
                if !*start_minimized {
                    show_fatal_error("Multi-Audio Audio Engine Error", message);
                }
            }
            _ => {
                if !cli_minimized {
                    show_fatal_error("Multi-Audio UI Error", &err.to_string());
                }
            }
        }
        return 1;
    }

    0
}

#[cfg(not(windows))]
pub fn run() -> i32 {
    linux::run()
}
