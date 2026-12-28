use windows::core::w;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, FindWindowW, GetWindowThreadProcessId, PostMessageW,
    RegisterWindowMessageW, ASFW_ANY,
};

pub const MAIN_WINDOW_CLASS_STR: &str = "VelAstra.MultiAudio.MainWindow";
pub const SHOW_WINDOW_MESSAGE_STR: &str = "VelAstra.MultiAudio.ShowWindow";

pub struct SingleInstanceGuard {
    handle: HANDLE,
}

pub enum SingleInstanceOutcome {
    Acquired(SingleInstanceGuard),
    AlreadyRunning,
}

impl SingleInstanceGuard {
    pub fn acquire() -> Result<SingleInstanceOutcome, String> {
        let handle =
            unsafe { CreateMutexW(None, false, w!("Local\\VelAstra.MultiAudio.Singleton")) }
                .map_err(|e| format!("Failed to create single-instance mutex: {e}"))?;

        let last_err = unsafe { GetLastError() };
        if last_err == ERROR_ALREADY_EXISTS {
            unsafe {
                let _ = CloseHandle(handle);
            }
            notify_existing_instance();
            return Ok(SingleInstanceOutcome::AlreadyRunning);
        }

        Ok(SingleInstanceOutcome::Acquired(Self { handle }))
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if !self.handle.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.handle);
            }
            self.handle = HANDLE::default();
        }
    }
}

fn notify_existing_instance() {
    const MAX_ATTEMPTS: usize = 30;
    const RETRY_DELAY: std::time::Duration = std::time::Duration::from_millis(10);

    unsafe {
        for attempt in 0..MAX_ATTEMPTS {
            if let Ok(hwnd) = FindWindowW(w!("VelAstra.MultiAudio.MainWindow"), None) {
                let mut pid = 0u32;
                let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
                let _ = AllowSetForegroundWindow(if pid != 0 { pid } else { ASFW_ANY });
                let msg = RegisterWindowMessageW(w!("VelAstra.MultiAudio.ShowWindow"));
                if msg != 0 {
                    let _ = PostMessageW(hwnd, msg, None, None);
                }
                return;
            }
            if attempt + 1 < MAX_ATTEMPTS {
                std::thread::sleep(RETRY_DELAY);
            }
        }
    }
}
