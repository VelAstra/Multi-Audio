#[cfg(windows)]
pub mod accessibility;
#[cfg(windows)]
pub mod controls;
#[cfg(windows)]
pub mod renderer;
#[cfg(windows)]
pub mod theme;
#[cfg(windows)]
pub mod tray;
#[cfg(windows)]
pub mod window;

use std::fmt;

#[derive(Debug)]
pub enum UiError {
    ComInit(String),
    Win32(String),
    EngineInit {
        message: String,
        start_minimized: bool,
    },
}

impl fmt::Display for UiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ComInit(msg) => write!(f, "COM STA initialization failed: {msg}"),
            Self::Win32(msg) => write!(f, "Win32 UI error: {msg}"),
            Self::EngineInit { message, .. } => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for UiError {}

#[cfg(windows)]
pub(crate) struct StaComGuard {
    initialized: bool,
}

#[cfg(windows)]
impl StaComGuard {
    pub(crate) fn acquire() -> Result<Self, UiError> {
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if hr.is_err() {
            return Err(UiError::ComInit(format!("HRESULT 0x{:08X}", hr.0)));
        }
        Ok(Self { initialized: true })
    }
}

#[cfg(windows)]
impl Drop for StaComGuard {
    fn drop(&mut self) {
        use windows::Win32::System::Com::CoUninitialize;
        if self.initialized {
            unsafe {
                CoUninitialize();
            }
            self.initialized = false;
        }
    }
}

#[cfg(windows)]
pub fn run_ui_app(cli_minimized: bool) -> Result<(), UiError> {
    window::run_main_window(cli_minimized)
}

#[cfg(not(windows))]
pub fn run_ui_app(_cli_minimized: bool) -> Result<(), UiError> {
    Err(UiError::Win32(
        "Win32/Direct2D GUI is Windows-only; use the Linux CLI/interactive router on Linux."
            .to_string(),
    ))
}
