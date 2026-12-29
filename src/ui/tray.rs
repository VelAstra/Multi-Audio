use crate::core::types::EndpointId;
use crate::ui::controls::UiState;
use std::cell::Cell;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CheckMenuRadioItem, CreatePopupMenu, DestroyIcon, DestroyMenu, GetCursorPos,
    GetSystemMetrics, LoadIconW, LoadImageW, PostMessageW, RegisterWindowMessageW,
    SetForegroundWindow, TrackPopupMenu, HICON, HMENU, IDI_APPLICATION, IMAGE_ICON,
    LR_DEFAULTCOLOR, LR_SHARED, MF_BYPOSITION, MF_CHECKED, MF_DISABLED, MF_GRAYED, MF_POPUP,
    MF_SEPARATOR, MF_STRING, MF_UNCHECKED, SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON,
    TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP, WM_NULL,
};

pub const WM_TRAY_CALLBACK: u32 = WM_APP + 1;
const TRAY_ICON_ID: u32 = 1;

const CMD_OPEN: u32 = 100;
const CMD_MASTER_MUTE: u32 = 101;
const CMD_EXIT: u32 = 102;
const CMD_PROFILE_BASE: u32 = 1000;
const CMD_DEVICE_BASE: u32 = 2000;
const MAX_DEVICE_MENU_ITEMS: usize = (u16::MAX as u32 - CMD_DEVICE_BASE) as usize + 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayAction {
    OpenWindow,
    ToggleMasterMute,
    SelectProfile(String),
    ToggleDevice(EndpointId),
    ExitApp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayProfileItem {
    pub id: String,
    pub name: String,
    pub is_active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayDeviceItem {
    pub endpoint_id: EndpointId,
    pub friendly_name: String,
    pub transport_badge: &'static str,
    pub enabled: bool,
    pub blocked: bool,
    pub muted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayMenuModel {
    pub master_muted: bool,
    pub profiles: Vec<TrayProfileItem>,
    pub devices: Vec<TrayDeviceItem>,
}

impl TrayMenuModel {
    pub fn from_state(state: &UiState) -> Self {
        let profiles = state
            .config
            .profiles
            .iter()
            .map(|p| TrayProfileItem {
                id: p.id.clone(),
                name: p.name.clone(),
                is_active: p.id == state.config.active_profile_id,
            })
            .collect();

        let devices = state
            .rows
            .iter()
            .filter(|r| r.is_online)
            .map(|r| TrayDeviceItem {
                endpoint_id: r.endpoint_id.clone(),
                friendly_name: r.friendly_name.clone(),
                transport_badge: r.transport_badge(),
                enabled: r.enabled,
                blocked: r.blocked_by_feedback_guard,
                muted: r.muted,
            })
            .collect();

        Self {
            master_muted: state.config.master_muted,
            profiles,
            devices,
        }
    }
}

pub struct TrayManager {
    hwnd: HWND,
    hicon: HICON,
    owns_icon: bool,
    pub taskbar_created_msg: u32,
    added: bool,
    last_tooltip: Cell<Option<(bool, usize)>>,
}

impl TrayManager {
    pub fn new(hwnd: HWND) -> Self {
        let hicon = load_app_icon_small();
        Self::new_with_icon(hwnd, hicon)
    }

    pub fn new_with_icon(hwnd: HWND, hicon: HICON) -> Self {
        let taskbar_created_msg = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        let mut mgr = Self {
            hwnd,
            hicon,
            owns_icon: false,
            taskbar_created_msg,
            added: false,
            last_tooltip: Cell::new(None),
        };
        mgr.add_or_readd();
        mgr
    }

    pub fn add_or_readd(&mut self) {
        self.last_tooltip.set(None);
        let nid = self.build_nid("Multi-Audio — Multi-Device Audio Router");
        let ok = unsafe { Shell_NotifyIconW(NIM_ADD, &nid) };
        self.added = ok.as_bool();
    }

    pub fn update_tooltip(&self, master_muted: bool, active_sinks: usize) {
        if !self.added {
            return;
        }
        let prev = self.last_tooltip.get();
        if prev == Some((master_muted, active_sinks)) {
            return;
        }
        if prev.is_none() && !master_muted && active_sinks == 0 {
            self.last_tooltip.set(Some((master_muted, active_sinks)));
            return;
        }
        self.last_tooltip.set(Some((master_muted, active_sinks)));
        let tip = if master_muted {
            format!("Multi-Audio (Master Muted) — {active_sinks} active")
        } else {
            format!("Multi-Audio — {active_sinks} active output(s)")
        };
        let nid = self.build_nid(&tip);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    pub fn remove(&mut self) {
        if self.added {
            let nid = self.build_nid("");
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            }
            self.added = false;
        }
    }

    pub fn show_context_menu(&self, model: &TrayMenuModel) -> Option<TrayAction> {
        Self::show_context_menu_for_hwnd(self.hwnd, model)
    }

    pub fn show_context_menu_for_hwnd(hwnd: HWND, model: &TrayMenuModel) -> Option<TrayAction> {
        unsafe {
            let Ok(hmenu) = CreatePopupMenu() else {
                return None;
            };
            let Ok(profiles_menu) = CreatePopupMenu() else {
                let _ = DestroyMenu(hmenu);
                return None;
            };
            let Ok(devices_menu) = CreatePopupMenu() else {
                let _ = DestroyMenu(profiles_menu);
                let _ = DestroyMenu(hmenu);
                return None;
            };

            let _ = AppendMenuW(hmenu, MF_STRING, CMD_OPEN as usize, w!("Open Multi-Audio"));
            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());

            let mute_flags = MF_STRING
                | if model.master_muted {
                    MF_CHECKED
                } else {
                    MF_UNCHECKED
                };
            let _ = AppendMenuW(
                hmenu,
                mute_flags,
                CMD_MASTER_MUTE as usize,
                w!("Master Mute"),
            );
            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());

            // Profiles submenu
            let max_profiles = (CMD_DEVICE_BASE - CMD_PROFILE_BASE) as usize;
            let mut active_profile_idx: Option<u32> = None;
            let mut profile_count = 0usize;
            for (idx, profile) in model.profiles.iter().take(max_profiles).enumerate() {
                profile_count += 1;
                if profile.is_active {
                    active_profile_idx = Some(idx as u32);
                }
                let label: HSTRING = profile.name.as_str().into();
                let _ = AppendMenuW(
                    profiles_menu,
                    MF_STRING,
                    (CMD_PROFILE_BASE as usize) + idx,
                    &label,
                );
            }
            if let Some(active_idx) = active_profile_idx {
                let count = profile_count.saturating_sub(1) as u32;
                let _ = CheckMenuRadioItem(profiles_menu, 0, count, active_idx, MF_BYPOSITION.0);
            }
            let _ = AppendMenuW(hmenu, MF_POPUP, profiles_menu.0 as usize, w!("Profiles"));

            // Devices submenu (bounded only by Win32 16-bit WM_COMMAND / menu ID space)
            for (idx, dev) in model.devices.iter().take(MAX_DEVICE_MENU_ITEMS).enumerate() {
                let mut flags = MF_STRING
                    | if dev.enabled && !dev.blocked {
                        MF_CHECKED
                    } else {
                        MF_UNCHECKED
                    };
                if dev.blocked {
                    flags |= MF_DISABLED | MF_GRAYED;
                }
                let suffix = if dev.blocked {
                    " (Blocked)"
                } else if dev.muted {
                    " (Muted)"
                } else {
                    ""
                };
                let label: HSTRING =
                    format!("[{}] {}{}", dev.transport_badge, dev.friendly_name, suffix).into();
                let _ = AppendMenuW(
                    devices_menu,
                    flags,
                    (CMD_DEVICE_BASE as usize) + idx,
                    &label,
                );
            }
            if model.devices.is_empty() {
                let _ = AppendMenuW(
                    devices_menu,
                    MF_STRING | MF_DISABLED | MF_GRAYED,
                    0,
                    w!("No active playback devices"),
                );
            }
            let _ = AppendMenuW(hmenu, MF_POPUP, devices_menu.0 as usize, w!("Devices"));

            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(hmenu, MF_STRING, CMD_EXIT as usize, w!("Exit Multi-Audio"));

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(hwnd);

            let cmd = TrackPopupMenu(
                hmenu,
                TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_NONOTIFY,
                pt.x,
                pt.y,
                0,
                hwnd,
                None,
            );
            let _ = PostMessageW(hwnd, WM_NULL, None, None);
            let _ = DestroyMenu(hmenu);

            let chosen = cmd.0 as u32;
            if chosen == 0 {
                return None;
            }
            match chosen {
                CMD_OPEN => Some(TrayAction::OpenWindow),
                CMD_MASTER_MUTE => Some(TrayAction::ToggleMasterMute),
                CMD_EXIT => Some(TrayAction::ExitApp),
                n if (CMD_PROFILE_BASE..CMD_DEVICE_BASE).contains(&n) => model
                    .profiles
                    .get((n - CMD_PROFILE_BASE) as usize)
                    .map(|p| TrayAction::SelectProfile(p.id.clone())),
                n if (CMD_DEVICE_BASE..=u32::from(u16::MAX)).contains(&n) => model
                    .devices
                    .get((n - CMD_DEVICE_BASE) as usize)
                    .map(|d| TrayAction::ToggleDevice(d.endpoint_id.clone())),
                _ => None,
            }
        }
    }

    fn build_nid(&self, tooltip: &str) -> NOTIFYICONDATAW {
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: TRAY_ICON_ID,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: WM_TRAY_CALLBACK,
            hIcon: self.hicon,
            ..Default::default()
        };

        let max_units = nid.szTip.len().saturating_sub(1);
        let mut copy_len = 0usize;
        let mut utf16_buf = [0u16; 2];
        for ch in tooltip.chars() {
            let units = ch.encode_utf16(&mut utf16_buf);
            if copy_len + units.len() > max_units {
                break;
            }
            nid.szTip[copy_len..copy_len + units.len()].copy_from_slice(units);
            copy_len += units.len();
        }
        nid.szTip[copy_len] = 0;
        nid
    }
}

impl Drop for TrayManager {
    fn drop(&mut self) {
        self.remove();
        if self.owns_icon && !self.hicon.is_invalid() {
            unsafe {
                let _ = DestroyIcon(self.hicon);
            }
        }
    }
}

#[allow(clippy::manual_dangling_ptr)]
const fn make_int_resource(id: u16) -> PCWSTR {
    PCWSTR(id as usize as *const u16)
}

fn load_app_icon_sized(cx: i32, cy: i32) -> HICON {
    unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        if let Ok(handle) = LoadImageW(
            hinst,
            make_int_resource(1),
            IMAGE_ICON,
            cx.max(1),
            cy.max(1),
            LR_DEFAULTCOLOR | LR_SHARED,
        ) {
            if !handle.is_invalid() {
                return HICON(handle.0);
            }
        }
        LoadIconW(None, IDI_APPLICATION).unwrap_or_default()
    }
}

pub fn load_app_icon_large() -> HICON {
    let cx = unsafe { GetSystemMetrics(SM_CXICON) };
    let cy = unsafe { GetSystemMetrics(SM_CYICON) };
    load_app_icon_sized(if cx > 0 { cx } else { 32 }, if cy > 0 { cy } else { 32 })
}

pub fn load_app_icon_small() -> HICON {
    let cx = unsafe { GetSystemMetrics(SM_CXSMICON) };
    let cy = unsafe { GetSystemMetrics(SM_CYSMICON) };
    load_app_icon_sized(if cx > 0 { cx } else { 16 }, if cy > 0 { cy } else { 16 })
}

pub fn load_app_window_icon() -> HICON {
    load_app_icon_large()
}

/// Suppresses unused import warning if HMENU is only used via CreatePopupMenu return type.
#[allow(dead_code)]
fn _hmenu_marker(_: HMENU) {}
