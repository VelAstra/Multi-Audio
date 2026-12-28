pub mod accessibility;
pub mod controls;
pub mod renderer;
pub mod theme;
pub mod tray;
pub mod window;

use std::fmt;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};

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

pub(crate) struct StaComGuard {
    initialized: bool,
}

impl StaComGuard {
    pub(crate) fn acquire() -> Result<Self, UiError> {
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if hr.is_err() {
            return Err(UiError::ComInit(format!("HRESULT 0x{:08X}", hr.0)));
        }
        Ok(Self { initialized: true })
    }
}

impl Drop for StaComGuard {
    fn drop(&mut self) {
        if self.initialized {
            unsafe {
                CoUninitialize();
            }
            self.initialized = false;
        }
    }
}

pub fn run_ui_app(cli_minimized: bool) -> Result<(), UiError> {
    window::run_main_window(cli_minimized)
}
