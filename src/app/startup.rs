use std::path::{Path, PathBuf};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
};

const RUN_KEY_PATH: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const VALUE_NAME: PCWSTR = w!("Multi-Audio");

pub fn current_exe_path() -> Result<PathBuf, String> {
    let raw = std::env::current_exe()
        .map_err(|e| format!("Failed to resolve current executable path: {e}"))?;
    let s = raw.to_string_lossy();
    if let Some(stripped) = s.strip_prefix("\\\\?\\") {
        Ok(PathBuf::from(stripped))
    } else {
        Ok(raw)
    }
}

pub fn format_startup_command(exe_path: &Path) -> String {
    let raw = exe_path.to_string_lossy();
    let clean = raw.strip_prefix("\\\\?\\").unwrap_or(&raw);
    format!("\"{clean}\" --minimized")
}

pub fn is_start_with_windows_enabled() -> bool {
    unsafe {
        let mut hkey = HKEY::default();
        let status = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            RUN_KEY_PATH,
            0,
            KEY_QUERY_VALUE,
            &mut hkey,
        );
        if status != ERROR_SUCCESS {
            return false;
        }

        let mut data_len = 0u32;
        let query_status =
            RegQueryValueExW(hkey, VALUE_NAME, None, None, None, Some(&mut data_len));
        let _ = RegCloseKey(hkey);
        query_status == ERROR_SUCCESS && data_len > 2
    }
}

pub fn set_start_with_windows(enabled: bool, exe_path: &Path) -> Result<(), String> {
    unsafe {
        let mut hkey = HKEY::default();
        let status = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            RUN_KEY_PATH,
            0,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        );
        if status != ERROR_SUCCESS {
            return Err(format!(
                "Failed to open HKCU Run registry key (error {})",
                status.0
            ));
        }

        let result = if enabled {
            let cmd = format_startup_command(exe_path);
            let wide: HSTRING = cmd.into();
            let slice_u16 = wide.as_wide();
            let mut with_nul = Vec::with_capacity(slice_u16.len() + 1);
            with_nul.extend_from_slice(slice_u16);
            with_nul.push(0);
            let bytes = std::slice::from_raw_parts(
                with_nul.as_ptr() as *const u8,
                with_nul.len() * std::mem::size_of::<u16>(),
            );
            let set_status = RegSetValueExW(hkey, VALUE_NAME, 0, REG_SZ, Some(bytes));
            if set_status == ERROR_SUCCESS {
                Ok(())
            } else {
                Err(format!(
                    "Failed to write Multi-Audio startup entry (error {})",
                    set_status.0
                ))
            }
        } else {
            let del_status = RegDeleteValueW(hkey, VALUE_NAME);
            if del_status == ERROR_SUCCESS || del_status == ERROR_FILE_NOT_FOUND {
                Ok(())
            } else {
                Err(format!(
                    "Failed to remove Multi-Audio startup entry (error {})",
                    del_status.0
                ))
            }
        };

        let _ = RegCloseKey(hkey);
        result
    }
}
