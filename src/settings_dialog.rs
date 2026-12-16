//! 設定視窗：平常隱藏，從小工具的右鍵選單或系統匣開啟。
//! 按「儲存」才套用並寫入設定檔；按「取消」或關閉視窗則不變更。

use std::cell::{Cell, RefCell};
use std::ptr::null_mut;

use chrono::{Datelike, NaiveDate, NaiveDateTime, Timelike};
use windows::Win32::Foundation::{
    COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, SYSTEMTIME, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    COLOR_WINDOW, COLOR_WINDOWTEXT, CreateFontIndirectW, DeleteObject, GetMonitorInfoW,
    GetSysColor, GetSysColorBrush, HDC, HFONT, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromWindow, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
    BST_CHECKED, DATETIMEPICK_CLASSW, DTM_GETSYSTEMTIME, DTM_SETFORMATW, DTM_SETSYSTEMTIME,
    DTS_SHORTDATEFORMAT, EM_LIMITTEXT, GDT_VALID, WC_BUTTONW, WC_EDITW, WC_STATICW,
};
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow, SystemParametersInfoForDpi};
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

use crate::settings::{self, Settings};
use crate::widget;

const CLASS_NAME: PCWSTR = w!("WinTimer.Settings");

const ID_OK: i32 = 1;
const ID_CANCEL: i32 = 2;
const IDC_LABEL: i32 = 199;
const IDC_TITLE_E: i32 = 200;
const IDC_SHOW_E: i32 = 201;
const IDC_NAME_E: i32 = 202;
const IDC_COUNT_E: i32 = 203;
const IDC_TIME_E: i32 = 204;
const IDC_TITLE_C: i32 = 210;
const IDC_SHOW_C: i32 = 211;
const IDC_NAME_C: i32 = 212;
const IDC_COUNT_C: i32 = 213;
const IDC_TIME_C: i32 = 214;
const IDC_RESET: i32 = 220;

const SS_CENTERIMAGE: u32 = 0x200;
const SS_ETCHEDHORZ: u32 = 0x10;
const EN_CHANGE: u32 = 0x300;

// 版面（DIP）
const CLIENT_W: i32 = 364;
const CLIENT_H: i32 = 326;

struct Controls {
    show_e: HWND,
    name_e: HWND,
    count_e: HWND,
    time_e: HWND,
    show_c: HWND,
    name_c: HWND,
    count_c: HWND,
    time_c: HWND,
    font: HFONT,
    bold: HFONT,
}

thread_local! {
    static DIALOG: Cell<HWND> = const { Cell::new(HWND(null_mut())) };
    static CONTROLS: RefCell<Option<Controls>> = const { RefCell::new(None) };
    static REGISTERED: Cell<bool> = const { Cell::new(false) };
}

/// 設定視窗開著時回傳它的 HWND（訊息迴圈用來處理 Tab、Enter、Esc）。
pub fn hwnd() -> Option<HWND> {
    let h = DIALOG.get();
    (!h.is_invalid()).then_some(h)
}

fn scale(v: i32, dpi: u32) -> i32 {
    (v as i64 * dpi as i64 / 96) as i32
}

pub fn open(owner: HWND) {
    unsafe {
        if let Some(h) = hwnd() {
            let _ = ShowWindow(h, SW_SHOWNORMAL);
            let _ = SetForegroundWindow(h);
            return;
        }
        let Ok(module) = GetModuleHandleW(None) else { return };
        let instance: HINSTANCE = module.into();
        if !REGISTERED.get() {
            let wc = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(wndproc),
                hInstance: instance,
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                hbrBackground: GetSysColorBrush(COLOR_WINDOW),
                lpszClassName: CLASS_NAME,
                ..Default::default()
            };
            RegisterClassExW(&wc);
            REGISTERED.set(true);
        }

        let dpi = GetDpiForWindow(owner);
        let style = WS_POPUP | WS_CAPTION | WS_SYSMENU;
        let ex = WS_EX_DLGMODALFRAME | WS_EX_APPWINDOW;
        let mut rc = RECT { left: 0, top: 0, right: scale(CLIENT_W, dpi), bottom: scale(CLIENT_H, dpi) };
        let _ = AdjustWindowRectExForDpi(&mut rc, style, false, ex, dpi);
        let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
        let (x, y) = centered_on_monitor(owner, w, h);
        let Ok(dlg) = CreateWindowExW(
            ex,
            CLASS_NAME,
            w!("WinTimer 設定"),
            style,
            x,
            y,
            w,
            h,
            Some(owner),
            None,
            Some(instance),
            None,
        ) else {
            return;
        };
        DIALOG.set(dlg);
        let icon = widget::app_icon();
        if !icon.is_invalid() {
            SendMessageW(dlg, WM_SETICON, Some(WPARAM(ICON_SMALL as usize)), Some(LPARAM(icon.0 as isize)));
            SendMessageW(dlg, WM_SETICON, Some(WPARAM(ICON_BIG as usize)), Some(LPARAM(icon.0 as isize)));
        }
        let first = create_controls(dlg, instance, dpi);
        load(&widget::current_settings());
        let _ = ShowWindow(dlg, SW_SHOWNORMAL);
        let _ = SetForegroundWindow(dlg);
        let _ = SetFocus(Some(first));
    }
}

fn centered_on_monitor(owner: HWND, w: i32, h: i32) -> (i32, i32) {
    unsafe {
        let monitor = MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(monitor, &mut mi).as_bool() {
            let r = mi.rcWork;
            (r.left + (r.right - r.left - w) / 2, r.top + (r.bottom - r.top - h) / 2)
        } else {
            (CW_USEDEFAULT, CW_USEDEFAULT)
        }
    }
}

fn make_fonts(dpi: u32) -> (HFONT, HFONT) {
    unsafe {
        let mut ncm = NONCLIENTMETRICSW { cbSize: size_of::<NONCLIENTMETRICSW>() as u32, ..Default::default() };
        let _ = SystemParametersInfoForDpi(
            SPI_GETNONCLIENTMETRICS.0,
            ncm.cbSize,
            Some(&mut ncm as *mut _ as *mut _),
            0,
            dpi,
        );
        let mut lf = ncm.lfMessageFont;
        if lf.lfHeight == 0 {
            lf.lfHeight = -scale(12, dpi);
        }
        let face: Vec<u16> = "Microsoft JhengHei UI".encode_utf16().collect();
        lf.lfFaceName = [0; 32];
        lf.lfFaceName[..face.len()].copy_from_slice(&face);
        let font = CreateFontIndirectW(&lf);
        lf.lfWeight = 700;
        let bold = CreateFontIndirectW(&lf);
        (font, bold)
    }
}

/// 建立所有控制項，回傳第一個可取得焦點的控制項。
fn create_controls(dlg: HWND, instance: HINSTANCE, dpi: u32) -> HWND {
    let (font, bold) = make_fonts(dpi);
    let tab = WS_TABSTOP.0;
    #[allow(clippy::too_many_arguments)]
    let make = |class: PCWSTR, text: &str, style: u32, ex: WINDOW_EX_STYLE, x: i32, y: i32, w: i32, h: i32, id: i32, f: HFONT| -> HWND {
        unsafe {
            let hwnd = CreateWindowExW(
                ex,
                class,
                &HSTRING::from(text),
                WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style),
                scale(x, dpi),
                scale(y, dpi),
                scale(w, dpi),
                scale(h, dpi),
                Some(dlg),
                Some(HMENU(id as isize as *mut _)),
                Some(instance),
                None,
            )
            .unwrap_or_default();
            SendMessageW(hwnd, WM_SETFONT, Some(WPARAM(f.0 as usize)), Some(LPARAM(1)));
            hwnd
        }
    };
    let none = WINDOW_EX_STYLE(0);

    // 一個區塊：標題、顯示標題列、項目名稱（含字數）、時間。
    let section = |top: i32, title: &str, ids: [i32; 5], time_label: &str| -> [HWND; 4] {
        let [title_id, show_id, name_id, count_id, time_id] = ids;
        make(WC_STATICW, title, 0, none, 20, top, 300, 20, title_id, bold);
        let show = make(WC_BUTTONW, "顯示標題列", BS_AUTOCHECKBOX as u32 | tab, none, 20, top + 26, 200, 20, show_id, font);
        make(WC_STATICW, "項目名稱", SS_CENTERIMAGE, none, 20, top + 54, 76, 24, IDC_LABEL, font);
        let name = make(WC_EDITW, "", ES_AUTOHSCROLL as u32 | tab, WS_EX_CLIENTEDGE, 100, top + 54, 170, 24, name_id, font);
        let count = make(WC_STATICW, "0/8", SS_CENTERIMAGE, none, 278, top + 54, 60, 24, count_id, font);
        make(WC_STATICW, time_label, SS_CENTERIMAGE, none, 20, top + 86, 76, 24, IDC_LABEL, font);
        let time = make(DATETIMEPICK_CLASSW, "", DTS_SHORTDATEFORMAT | tab, none, 100, top + 86, 170, 24, time_id, font);
        unsafe {
            SendMessageW(name, EM_LIMITTEXT, Some(WPARAM(settings::NAME_MAX)), None);
            SendMessageW(time, DTM_SETFORMATW, None, Some(LPARAM(w!("yyyy/MM/dd  HH:mm").0 as isize)));
        }
        [show, name, count, time]
    };

    let [show_e, name_e, count_e, time_e] =
        section(16, "已經過", [IDC_TITLE_E, IDC_SHOW_E, IDC_NAME_E, IDC_COUNT_E, IDC_TIME_E], "起始時間");
    make(WC_STATICW, "", SS_ETCHEDHORZ, none, 20, 138, CLIENT_W - 40, 2, IDC_LABEL, font);
    let [show_c, name_c, count_c, time_c] =
        section(152, "倒數", [IDC_TITLE_C, IDC_SHOW_C, IDC_NAME_C, IDC_COUNT_C, IDC_TIME_C], "截止時間");

    make(WC_BUTTONW, "恢復預設", BS_PUSHBUTTON as u32 | tab, none, 20, 282, 88, 28, IDC_RESET, font);
    make(WC_BUTTONW, "取消", BS_PUSHBUTTON as u32 | tab, none, CLIENT_W - 188, 282, 80, 28, ID_CANCEL, font);
    make(WC_BUTTONW, "儲存", BS_DEFPUSHBUTTON as u32 | tab, none, CLIENT_W - 100, 282, 80, 28, ID_OK, font);

    CONTROLS.with(|c| {
        *c.borrow_mut() = Some(Controls { show_e, name_e, count_e, time_e, show_c, name_c, count_c, time_c, font, bold });
    });
    show_e
}

fn set_check(h: HWND, on: bool) {
    let state = if on { BST_CHECKED.0 as usize } else { 0 };
    unsafe {
        SendMessageW(h, BM_SETCHECK, Some(WPARAM(state)), None);
    }
}

fn get_check(h: HWND) -> bool {
    unsafe { SendMessageW(h, BM_GETCHECK, None, None).0 == BST_CHECKED.0 as isize }
}

fn set_text(h: HWND, s: &str) {
    unsafe {
        let _ = SetWindowTextW(h, &HSTRING::from(s));
    }
}

fn get_text(h: HWND) -> String {
    let mut buf = [0u16; 64];
    let n = unsafe { GetWindowTextW(h, &mut buf) }.max(0) as usize;
    String::from_utf16_lossy(&buf[..n])
}

fn set_time(h: HWND, t: NaiveDateTime) {
    let st = SYSTEMTIME {
        wYear: t.year() as u16,
        wMonth: t.month() as u16,
        wDay: t.day() as u16,
        wHour: t.hour() as u16,
        wMinute: t.minute() as u16,
        ..Default::default()
    };
    unsafe {
        SendMessageW(h, DTM_SETSYSTEMTIME, Some(WPARAM(GDT_VALID.0 as usize)), Some(LPARAM(&st as *const _ as isize)));
    }
}

fn get_time(h: HWND) -> Option<NaiveDateTime> {
    let mut st = SYSTEMTIME::default();
    let result = unsafe { SendMessageW(h, DTM_GETSYSTEMTIME, None, Some(LPARAM(&mut st as *mut _ as isize))) };
    if result.0 != GDT_VALID.0 as isize {
        return None;
    }
    NaiveDate::from_ymd_opt(st.wYear as i32, st.wMonth as u32, st.wDay as u32)?
        .and_hms_opt(st.wHour as u32, st.wMinute as u32, 0)
}

fn update_counts() {
    CONTROLS.with(|c| {
        if let Ok(c) = c.try_borrow() {
            if let Some(c) = c.as_ref() {
                for (edit, label) in [(c.name_e, c.count_e), (c.name_c, c.count_c)] {
                    let n = get_text(edit).chars().count();
                    set_text(label, &format!("{n}/{}", settings::NAME_MAX));
                }
            }
        }
    });
}

/// 把設定值填進表單。
fn load(s: &Settings) {
    CONTROLS.with(|c| {
        if let Ok(c) = c.try_borrow() {
            if let Some(c) = c.as_ref() {
                set_check(c.show_e, s.show_title_elapsed);
                set_text(c.name_e, &s.name_elapsed);
                set_time(c.time_e, s.start);
                set_check(c.show_c, s.show_title_countdown);
                set_text(c.name_c, &s.name_countdown);
                set_time(c.time_c, s.end);
            }
        }
    });
    update_counts();
}

/// 從表單讀出設定；位置、釘選等其他欄位沿用 `base`。
fn read(base: Settings) -> Option<Settings> {
    CONTROLS.with(|c| {
        let c = c.try_borrow().ok()?;
        let c = c.as_ref()?;
        Some(Settings {
            show_title_elapsed: get_check(c.show_e),
            name_elapsed: settings::clamp_name(&get_text(c.name_e)),
            start: get_time(c.time_e).unwrap_or(base.start),
            show_title_countdown: get_check(c.show_c),
            name_countdown: settings::clamp_name(&get_text(c.name_c)),
            end: get_time(c.time_c).unwrap_or(base.end),
            ..base
        })
    })
}

fn save(hwnd: HWND) {
    let Some(new) = read(widget::current_settings()) else { return };
    if let Err(e) = widget::apply_settings(new) {
        widget::error_box(hwnd, &format!("設定已套用，但無法寫入設定檔：{e}"));
    }
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_COMMAND => {
                let id = (wp.0 & 0xFFFF) as i32;
                let code = ((wp.0 >> 16) & 0xFFFF) as u32;
                match id {
                    ID_OK => save(hwnd),
                    ID_CANCEL => {
                        let _ = DestroyWindow(hwnd);
                    }
                    // 只填回表單，按「儲存」才生效。
                    IDC_RESET => load(&Settings::default()),
                    IDC_NAME_E | IDC_NAME_C if code == EN_CHANGE => update_counts(),
                    _ => {}
                }
                LRESULT(0)
            }
            WM_CTLCOLORSTATIC => {
                let hdc = HDC(wp.0 as *mut _);
                let color = match GetDlgCtrlID(HWND(lp.0 as *mut _)) {
                    IDC_TITLE_E => 0x00A55F18, // #185FA5
                    IDC_TITLE_C => 0x000B4F85, // #854F0B
                    IDC_COUNT_E | IDC_COUNT_C => 0x00999999,
                    _ => GetSysColor(COLOR_WINDOWTEXT),
                };
                SetTextColor(hdc, COLORREF(color));
                SetBkMode(hdc, TRANSPARENT);
                LRESULT(GetSysColorBrush(COLOR_WINDOW).0 as isize)
            }
            WM_CLOSE => {
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                DIALOG.set(HWND(null_mut()));
                let taken = CONTROLS.with(|c| c.try_borrow_mut().ok().and_then(|mut c| c.take()));
                if let Some(c) = taken {
                    let _ = DeleteObject(c.font.into());
                    let _ = DeleteObject(c.bold.into());
                }
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}
