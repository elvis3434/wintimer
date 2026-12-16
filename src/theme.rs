//! 配色：跟隨 Windows 的淺色／深色模式。文字一律用灰色，數字比單位字深一點。

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::core::w;

pub struct Palette {
    pub bg: D2D1_COLOR_F,
    pub divider: D2D1_COLOR_F,
    /// 數字
    pub num: D2D1_COLOR_F,
    /// 單位字（年、月、日、時、分）與標題列的日期
    pub unit: D2D1_COLOR_F,
    /// 標題列的項目名稱
    pub name: D2D1_COLOR_F,
    /// 「尚未開始」、「已到達」
    pub status: D2D1_COLOR_F,
    pub icon_elapsed: D2D1_COLOR_F,
    pub icon_countdown: D2D1_COLOR_F,
    pub badge_elapsed_bg: D2D1_COLOR_F,
    pub badge_elapsed_fg: D2D1_COLOR_F,
    pub badge_countdown_bg: D2D1_COLOR_F,
    pub badge_countdown_fg: D2D1_COLOR_F,
    /// 視窗外框（COLORREF，0x00BBGGRR）
    pub border: u32,
}

fn rgb(hex: u32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((hex >> 16) & 0xFF) as f32 / 255.0,
        g: ((hex >> 8) & 0xFF) as f32 / 255.0,
        b: (hex & 0xFF) as f32 / 255.0,
        a: 1.0,
    }
}

fn colorref(hex: u32) -> u32 {
    ((hex & 0xFF) << 16) | (hex & 0xFF00) | ((hex >> 16) & 0xFF)
}

pub fn palette(dark: bool) -> Palette {
    if dark {
        Palette {
            bg: rgb(0x262626),
            divider: rgb(0x3A3A3A),
            num: rgb(0xADADAD),
            unit: rgb(0x767676),
            name: rgb(0x9A9A9A),
            status: rgb(0x9A9A9A),
            icon_elapsed: rgb(0x85B7EB),
            icon_countdown: rgb(0xEF9F27),
            badge_elapsed_bg: rgb(0x16324F),
            badge_elapsed_fg: rgb(0xB5D4F4),
            badge_countdown_bg: rgb(0x45300C),
            badge_countdown_fg: rgb(0xFAC775),
            border: colorref(0x3A3A3A),
        }
    } else {
        Palette {
            bg: rgb(0xFFFFFF),
            divider: rgb(0xECECEC),
            num: rgb(0x7A7A7A),
            unit: rgb(0xABABAB),
            name: rgb(0x8C8C8C),
            status: rgb(0x8C8C8C),
            icon_elapsed: rgb(0x378ADD),
            icon_countdown: rgb(0xBA7517),
            badge_elapsed_bg: rgb(0xE6F1FB),
            badge_elapsed_fg: rgb(0x185FA5),
            badge_countdown_bg: rgb(0xFAEEDA),
            badge_countdown_fg: rgb(0x854F0B),
            border: colorref(0xDDDDDD),
        }
    }
}

/// Windows 的應用程式是否使用深色模式。
pub fn is_dark() -> bool {
    let mut value: u32 = 1;
    let mut size = size_of::<u32>() as u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut value as *mut u32 as *mut _),
            Some(&mut size),
        )
    };
    result == ERROR_SUCCESS && value == 0
}
