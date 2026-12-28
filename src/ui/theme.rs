use windows::core::w;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Gdi::{
    GetSysColor, COLOR_BTNFACE, COLOR_GRAYTEXT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_WINDOW,
    COLOR_WINDOWTEXT, SYS_COLOR_INDEX,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE,
    REG_DWORD, REG_VALUE_TYPE,
};
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::WindowsAndMessaging::{
    SystemParametersInfoW, SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeKind {
    Dark,
    Light,
    HighContrast,
}

#[derive(Debug, Clone, Copy)]
pub struct ThemePalette {
    pub kind: ThemeKind,
    pub window_bg: D2D1_COLOR_F,
    pub header_bg: D2D1_COLOR_F,
    pub status_bg: D2D1_COLOR_F,
    pub card_bg: D2D1_COLOR_F,
    pub card_bg_dim: D2D1_COLOR_F,
    pub card_border: D2D1_COLOR_F,
    pub control_bg: D2D1_COLOR_F,
    pub control_hover: D2D1_COLOR_F,
    pub control_border: D2D1_COLOR_F,
    pub text_primary: D2D1_COLOR_F,
    pub text_secondary: D2D1_COLOR_F,
    pub text_on_accent: D2D1_COLOR_F,
    pub accent: D2D1_COLOR_F,
    pub accent_soft: D2D1_COLOR_F,
    pub success: D2D1_COLOR_F,
    pub warning: D2D1_COLOR_F,
    pub danger: D2D1_COLOR_F,
    pub meter_track: D2D1_COLOR_F,
    pub meter_low: D2D1_COLOR_F,
    pub meter_mid: D2D1_COLOR_F,
    pub meter_high: D2D1_COLOR_F,
    pub focus_ring: D2D1_COLOR_F,
    pub scrollbar_track: D2D1_COLOR_F,
    pub scrollbar_thumb: D2D1_COLOR_F,
}

impl ThemePalette {
    pub fn detect() -> Self {
        if is_high_contrast() {
            return Self::high_contrast();
        }
        if is_apps_light_theme() {
            Self::light()
        } else {
            Self::dark()
        }
    }

    pub fn dark() -> Self {
        Self {
            kind: ThemeKind::Dark,
            window_bg: rgba(0x11, 0x16, 0x1E, 255),
            header_bg: rgba(0x17, 0x1E, 0x29, 255),
            status_bg: rgba(0x1A, 0x23, 0x30, 255),
            card_bg: rgba(0x1B, 0x23, 0x2F, 255),
            card_bg_dim: rgba(0x15, 0x1B, 0x24, 255),
            card_border: rgba(0x2D, 0x39, 0x4A, 255),
            control_bg: rgba(0x25, 0x30, 0x40, 255),
            control_hover: rgba(0x31, 0x40, 0x55, 255),
            control_border: rgba(0x3B, 0x4B, 0x62, 255),
            text_primary: rgba(0xF1, 0xF5, 0xF9, 255),
            text_secondary: rgba(0x94, 0xA3, 0xB8, 255),
            text_on_accent: rgba(0x0B, 0x12, 0x1A, 255),
            accent: rgba(0x38, 0xBD, 0xF8, 255),
            accent_soft: rgba(0x1E, 0x3A, 0x5F, 255),
            success: rgba(0x34, 0xD3, 0x99, 255),
            warning: rgba(0xFB, 0xBF, 0x24, 255),
            danger: rgba(0xF8, 0x71, 0x71, 255),
            meter_track: rgba(0x0D, 0x12, 0x18, 255),
            meter_low: rgba(0x34, 0xD3, 0x99, 255),
            meter_mid: rgba(0xFB, 0xBF, 0x24, 255),
            meter_high: rgba(0xEF, 0x44, 0x44, 255),
            focus_ring: rgba(0x7D, 0xD3, 0xFC, 255),
            scrollbar_track: rgba(0x14, 0x1A, 0x22, 255),
            scrollbar_thumb: rgba(0x3D, 0x4C, 0x61, 255),
        }
    }

    pub fn light() -> Self {
        Self {
            kind: ThemeKind::Light,
            window_bg: rgba(0xF3, 0xF6, 0xFA, 255),
            header_bg: rgba(0xFF, 0xFF, 0xFF, 255),
            status_bg: rgba(0xE8, 0xEF, 0xF7, 255),
            card_bg: rgba(0xFF, 0xFF, 0xFF, 255),
            card_bg_dim: rgba(0xF1, 0xF5, 0xF9, 255),
            card_border: rgba(0xCB, 0xD5, 0xE1, 255),
            control_bg: rgba(0xE2, 0xE8, 0xF0, 255),
            control_hover: rgba(0xCB, 0xD5, 0xE1, 255),
            control_border: rgba(0x94, 0xA3, 0xB8, 255),
            text_primary: rgba(0x0F, 0x17, 0x2A, 255),
            text_secondary: rgba(0x47, 0x55, 0x69, 255),
            text_on_accent: rgba(0xFF, 0xFF, 0xFF, 255),
            accent: rgba(0x02, 0x84, 0xC7, 255),
            accent_soft: rgba(0xE0, 0xF2, 0xFE, 255),
            success: rgba(0x05, 0x96, 0x69, 255),
            warning: rgba(0xD9, 0x77, 0x06, 255),
            danger: rgba(0xDC, 0x26, 0x26, 255),
            meter_track: rgba(0xE2, 0xE8, 0xF0, 255),
            meter_low: rgba(0x10, 0xB9, 0x81, 255),
            meter_mid: rgba(0xF5, 0x9E, 0x0B, 255),
            meter_high: rgba(0xEF, 0x44, 0x44, 255),
            focus_ring: rgba(0x03, 0x69, 0xA1, 255),
            scrollbar_track: rgba(0xE2, 0xE8, 0xF0, 255),
            scrollbar_thumb: rgba(0x94, 0xA3, 0xB8, 255),
        }
    }

    pub fn high_contrast() -> Self {
        let win_bg = sys_color(COLOR_WINDOW);
        let win_fg = sys_color(COLOR_WINDOWTEXT);
        let hilight = sys_color(COLOR_HIGHLIGHT);
        let hilight_fg = sys_color(COLOR_HIGHLIGHTTEXT);
        let gray_fg = sys_color(COLOR_GRAYTEXT);
        let btn_face = sys_color(COLOR_BTNFACE);

        Self {
            kind: ThemeKind::HighContrast,
            window_bg: win_bg,
            header_bg: win_bg,
            status_bg: btn_face,
            card_bg: win_bg,
            card_bg_dim: win_bg,
            card_border: win_fg,
            control_bg: btn_face,
            control_hover: hilight,
            control_border: win_fg,
            text_primary: win_fg,
            text_secondary: gray_fg,
            text_on_accent: hilight_fg,
            accent: hilight,
            accent_soft: btn_face,
            success: hilight,
            warning: hilight,
            danger: hilight,
            meter_track: win_bg,
            meter_low: hilight,
            meter_mid: hilight,
            meter_high: win_fg,
            focus_ring: win_fg,
            scrollbar_track: win_bg,
            scrollbar_thumb: win_fg,
        }
    }
}

#[inline]
const fn rgba(r: u8, g: u8, b: u8, a: u8) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: (r as f32) / 255.0,
        g: (g as f32) / 255.0,
        b: (b as f32) / 255.0,
        a: (a as f32) / 255.0,
    }
}

fn sys_color(index: SYS_COLOR_INDEX) -> D2D1_COLOR_F {
    let colorref = unsafe { GetSysColor(index) };
    let r = (colorref & 0xFF) as u8;
    let g = ((colorref >> 8) & 0xFF) as u8;
    let b = ((colorref >> 16) & 0xFF) as u8;
    rgba(r, g, b, 255)
}

pub fn is_high_contrast() -> bool {
    let mut hc = HIGHCONTRASTW {
        cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            hc.cbSize,
            Some((&mut hc as *mut HIGHCONTRASTW).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    ok.is_ok() && (hc.dwFlags.0 & HCF_HIGHCONTRASTON.0) != 0
}

fn is_apps_light_theme() -> bool {
    unsafe {
        let mut hkey = HKEY::default();
        let status = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            0,
            KEY_QUERY_VALUE,
            &mut hkey,
        );
        if status != ERROR_SUCCESS {
            return false;
        }
        let mut val = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        let mut reg_type = REG_VALUE_TYPE(0);
        let q = RegQueryValueExW(
            hkey,
            w!("AppsUseLightTheme"),
            None,
            Some(&mut reg_type),
            Some((&mut val as *mut u32).cast()),
            Some(&mut size),
        );
        let _ = RegCloseKey(hkey);
        q == ERROR_SUCCESS && reg_type == REG_DWORD && val == 1
    }
}
