//! 桌面小工具視窗：繪製兩列計數、拖曳移動、右鍵選單、系統匣圖示、每分鐘整點更新。
//!
//! 只在整分鐘時重畫一次，每次都以系統時間重新計算；
//! 從睡眠恢復或系統時間被修改時會立刻重算。

use std::cell::{Cell, RefCell};
use std::ptr::null_mut;

use chrono::{Local, NaiveDateTime, Timelike};
use windows::Win32::Foundation::{
    COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D_SIZE_U, D2D1_COLOR_F};
use windows::Win32::Graphics::Direct2D::{
    D2D1_CAP_STYLE_ROUND, D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_ELLIPSE, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_LINE_JOIN_ROUND, D2D1_PRESENT_OPTIONS_NONE,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_ROUNDED_RECT,
    D2D1_STROKE_STYLE_PROPERTIES, D2D1CreateFactory, ID2D1Factory, ID2D1HwndRenderTarget,
    ID2D1SolidColorBrush, ID2D1StrokeStyle,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_FEATURE, DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_LINE_METRICS,
    DWRITE_TEXT_METRICS, DWRITE_TEXT_RANGE, DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory,
    IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout, IDWriteTypography,
};
use windows::Win32::Graphics::Dwm::{
    DWM_WINDOW_CORNER_PREFERENCE, DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_ROUND, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, GetMonitorInfoW, InvalidateRect, MONITOR_DEFAULTTONEAREST,
    MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromPoint, MonitorFromWindow, PAINTSTRUCT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForSystem, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, Result, w};
use windows_numerics::Vector2;

use crate::settings::Settings;
use crate::theme::{self, Palette};
use crate::timecalc::{self, Status};
use crate::{autostart, icon, settings_dialog};

pub const CLASS_NAME: PCWSTR = w!("WinTimer.Widget");
const TIMER_ID: usize = 1;
const WM_APP_TRAY: u32 = WM_APP + 1;
const TRAY_UID: u32 = 1;

const ID_SETTINGS: usize = 100;
const ID_TOPMOST: usize = 101;
const ID_AUTOSTART: usize = 102;
const ID_EXIT: usize = 103;

// 版面尺寸（DIP；100% 縮放時等於像素）
const WIDTH: f32 = 260.0;
const PAD_X: f32 = 14.0;
const PAD_Y: f32 = 10.0;
const LABEL_H: f32 = 16.0;
const LABEL_GAP: f32 = 3.0;
const ROW_H: f32 = 26.0;
const DIVIDER_GAP: f32 = 8.0;
const ICON: f32 = 14.0;
const ICON_GAP: f32 = 7.0;
const NUM_UNIT_GAP: f32 = 2.0;
const UNIT_GAP: f32 = 7.0;
const NUM_SIZE: f32 = 18.0;
const UNIT_SIZE: f32 = 11.0;
const LABEL_SIZE: f32 = 11.0;
const STATUS_SIZE: f32 = 13.0;

struct State {
    settings: Settings,
    dpi: u32,
    dark: bool,
    /// 目前的寬度（DIP）：平常是 WIDTH，內容放不下時加寬。
    width: f32,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State { settings: Settings::default(), dpi: 96, dark: false, width: WIDTH });
    static RENDERER: RefCell<Option<Renderer>> = const { RefCell::new(None) };
    static WIDGET: Cell<HWND> = const { Cell::new(HWND(null_mut())) };
    static TRAY_ICON: Cell<HICON> = const { Cell::new(HICON(null_mut())) };
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
}

/// 存取共用狀態。不要在閉包裡呼叫會再送訊息回視窗的 API，避免重入。
fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.try_borrow_mut().ok().map(|mut g| f(&mut g)))
}

pub fn current_settings() -> Settings {
    with_state(|s| s.settings.clone()).unwrap_or_default()
}

/// 系統匣用的圖示，設定視窗也拿來當視窗圖示。
pub fn app_icon() -> HICON {
    TRAY_ICON.get()
}

fn px(dip: f32, dpi: u32) -> i32 {
    (dip * dpi as f32 / 96.0).round() as i32
}

fn content_height(s: &Settings) -> f32 {
    let label = LABEL_H + LABEL_GAP;
    PAD_Y * 2.0
        + ROW_H * 2.0
        + DIVIDER_GAP * 2.0
        + 1.0
        + if s.show_title_elapsed { label } else { 0.0 }
        + if s.show_title_countdown { label } else { 0.0 }
}

pub fn create() -> Result<()> {
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_DROPSHADOW,
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: CLASS_NAME,
            ..Default::default()
        };
        RegisterClassExW(&wc);

        let settings = Settings::load();
        let dark = theme::is_dark();
        let sys_dpi = GetDpiForSystem();
        let (w, h) = (px(WIDTH, sys_dpi), px(content_height(&settings), sys_dpi));
        let (x, y) = initial_position(&settings, w, sys_dpi);
        let mut ex = WS_EX_TOOLWINDOW;
        if settings.topmost {
            ex |= WS_EX_TOPMOST;
        }
        with_state(|s| {
            s.settings = settings;
            s.dark = dark;
            s.dpi = sys_dpi;
        });
        let renderer = Renderer::new()?;
        RENDERER.with(|r| *r.borrow_mut() = Some(renderer));
        TASKBAR_CREATED.set(RegisterWindowMessageW(w!("TaskbarCreated")));
        TRAY_ICON.set(icon::create_tray_icon());

        let hwnd = CreateWindowExW(
            ex,
            CLASS_NAME,
            w!("WinTimer"),
            WS_POPUP,
            x,
            y,
            w,
            h,
            None,
            None,
            Some(instance),
            None,
        )?;
        WIDGET.set(hwnd);
        let dpi = GetDpiForWindow(hwnd);
        with_state(|s| s.dpi = dpi);
        apply_dwm(hwnd, dark);
        resize_to_content(hwnd);
        add_tray(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        schedule_tick(hwnd);
        Ok(())
    }
}

/// 已經有一個 WinTimer 在執行時，把它叫到前面。
pub fn activate_existing() {
    unsafe {
        if let Ok(hwnd) = FindWindowW(CLASS_NAME, PCWSTR::null()) {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

fn initial_position(s: &Settings, w: i32, dpi: u32) -> (i32, i32) {
    if let (Some(x), Some(y)) = (s.x, s.y) {
        let monitor = unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONULL) };
        if !monitor.is_invalid() {
            return (x, y);
        }
    }
    let mut work = RECT::default();
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut work as *mut RECT as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    let margin = px(24.0, dpi);
    (work.right - w - margin, work.top + margin)
}

/// Windows 11 原生圓角與外框色，由系統合成，幾乎不耗資源。
fn apply_dwm(hwnd: HWND, dark: bool) {
    unsafe {
        let corner = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const _ as *const _,
            size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
        );
        let border = COLORREF(theme::palette(dark).border);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &border as *const _ as *const _,
            size_of::<COLORREF>() as u32,
        );
    }
}

/// 依內容調整大小並重畫。寬度至少 WIDTH，放不下時往右加寬；碰到螢幕邊緣就往左挪。
fn resize_to_content(hwnd: HWND) {
    let Some(settings) = with_state(|s| s.settings.clone()) else {
        return;
    };
    let now = timecalc::now_minute();
    let width = RENDERER
        .with(|r| {
            r.try_borrow()
                .ok()
                .and_then(|r| r.as_ref().and_then(|r| r.content_width(&settings, now).ok()))
        })
        .unwrap_or(WIDTH);
    let Some(dpi) = with_state(|s| {
        s.width = width;
        s.dpi
    }) else {
        return;
    };
    let (w, h) = (px(width, dpi), px(content_height(&settings), dpi));
    unsafe {
        let mut rc = RECT::default();
        let _ = GetWindowRect(hwnd, &mut rc);
        let mut x = rc.left;
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(monitor, &mut mi).as_bool() && x + w > mi.rcWork.right {
            x = (mi.rcWork.right - w).max(mi.rcWork.left);
        }
        let _ = SetWindowPos(hwnd, None, x, rc.top, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

/// 對齊到下一個整分鐘觸發。
fn schedule_tick(hwnd: HWND) {
    let now = Local::now();
    let into_minute = now.second() * 1000 + now.timestamp_subsec_millis().min(999);
    let delay = 60_000 - into_minute + 30;
    unsafe {
        SetTimer(Some(hwnd), TIMER_ID, delay, None);
    }
}

fn refresh(hwnd: HWND) {
    resize_to_content(hwnd);
    schedule_tick(hwnd);
}

/// 設定視窗按「儲存」時呼叫：立即套用，再寫入設定檔。
pub fn apply_settings(new: Settings) -> std::io::Result<()> {
    let hwnd = WIDGET.get();
    with_state(|s| s.settings = new.clone());
    refresh(hwnd);
    new.save()
}

pub fn error_box(owner: HWND, text: &str) {
    unsafe {
        MessageBoxW(Some(owner), &HSTRING::from(text), w!("WinTimer"), MB_OK | MB_ICONERROR);
    }
}

fn show_menu(hwnd: HWND, x: i32, y: i32) {
    let topmost = with_state(|s| s.settings.topmost).unwrap_or(false);
    let auto = autostart::is_enabled();
    let check = |on: bool| if on { MF_CHECKED } else { MF_UNCHECKED };
    let cmd = unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let _ = AppendMenuW(menu, MF_STRING, ID_SETTINGS, w!("設定"));
        let _ = AppendMenuW(menu, MF_STRING | check(topmost), ID_TOPMOST, w!("釘選在最上層"));
        let _ = AppendMenuW(menu, MF_STRING | check(auto), ID_AUTOSTART, w!("開機時自動啟動"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, ID_EXIT, w!("結束"));
        let _ = SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
            x,
            y,
            None,
            hwnd,
            None,
        );
        let _ = DestroyMenu(menu);
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        cmd.0 as usize
    };
    match cmd {
        ID_SETTINGS => settings_dialog::open(hwnd),
        ID_TOPMOST => set_topmost(hwnd, !topmost),
        ID_AUTOSTART => {
            if let Err(e) = autostart::set(!auto) {
                error_box(hwnd, &format!("無法變更開機自動啟動：{e}"));
            }
        }
        ID_EXIT => unsafe {
            let _ = DestroyWindow(hwnd);
        },
        _ => {}
    }
}

fn set_topmost(hwnd: HWND, on: bool) {
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(if on { HWND_TOPMOST } else { HWND_NOTOPMOST }),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
    if let Some(s) = with_state(|s| {
        s.settings.topmost = on;
        s.settings.clone()
    }) {
        let _ = s.save();
    }
}

fn save_position(hwnd: HWND) {
    let mut rc = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut rc) }.is_err() {
        return;
    }
    if let Some(s) = with_state(|s| {
        s.settings.x = Some(rc.left);
        s.settings.y = Some(rc.top);
        s.settings.clone()
    }) {
        let _ = s.save();
    }
}

fn tray_data(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut nid = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_UID,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: WM_APP_TRAY,
        hIcon: TRAY_ICON.get(),
        ..Default::default()
    };
    for (dst, src) in nid.szTip.iter_mut().zip("WinTimer".encode_utf16()) {
        *dst = src;
    }
    nid
}

fn add_tray(hwnd: HWND) {
    unsafe {
        let _ = Shell_NotifyIconW(NIM_ADD, &tray_data(hwnd));
    }
}

fn remove_tray(hwnd: HWND) {
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &tray_data(hwnd));
    }
}

fn theme_changed(hwnd: HWND) {
    let dark = theme::is_dark();
    with_state(|s| s.dark = dark);
    apply_dwm(hwnd, dark);
    unsafe {
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

fn on_dpi_changed(hwnd: HWND, wp: WPARAM, lp: LPARAM) {
    let dpi = (wp.0 & 0xFFFF) as u32;
    let suggested = unsafe { *(lp.0 as *const RECT) };
    let Some((width, h)) = with_state(|s| {
        s.dpi = dpi;
        (s.width, content_height(&s.settings))
    }) else {
        return;
    };
    RENDERER.with(|r| {
        if let Ok(r) = r.try_borrow() {
            if let Some(t) = r.as_ref().and_then(|r| r.target.as_ref()) {
                unsafe { t.SetDpi(dpi as f32, dpi as f32) };
            }
        }
    });
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            None,
            suggested.left,
            suggested.top,
            px(width, dpi),
            px(h, dpi),
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

fn resize_target(hwnd: HWND) {
    let mut rc = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut rc);
    }
    RENDERER.with(|r| {
        if let Ok(r) = r.try_borrow() {
            if let Some(t) = r.as_ref().and_then(|r| r.target.as_ref()) {
                let size = D2D_SIZE_U {
                    width: (rc.right - rc.left).max(1) as u32,
                    height: (rc.bottom - rc.top).max(1) as u32,
                };
                unsafe {
                    let _ = t.Resize(&size);
                }
            }
        }
    });
}

fn paint(hwnd: HWND) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        BeginPaint(hwnd, &mut ps);
        if let Some((settings, dark, dpi, width)) =
            with_state(|s| (s.settings.clone(), s.dark, s.dpi, s.width))
        {
            RENDERER.with(|r| {
                if let Ok(mut r) = r.try_borrow_mut() {
                    if let Some(r) = r.as_mut() {
                        if r.render(hwnd, &settings, dark, dpi, width).is_err() {
                            // 繪製目標失效（例如顯示卡重設），下次重建。
                            r.target = None;
                            let _ = InvalidateRect(Some(hwnd), None, false);
                        }
                    }
                }
            });
        }
        let _ = EndPaint(hwnd, &ps);
    }
}

/// 在視窗關閉時就釋放 Direct2D／DirectWrite 物件與圖示。
/// 不能留給 thread-local 的解構：那時系統正在卸載 DLL，再呼叫 Release 會讓程式當掉。
fn release_resources() {
    let renderer = RENDERER.with(|r| r.try_borrow_mut().ok().and_then(|mut r| r.take()));
    drop(renderer);
    let icon = TRAY_ICON.replace(HICON(null_mut()));
    if !icon.is_invalid() {
        unsafe {
            let _ = DestroyIcon(icon);
        }
    }
}

fn lo_word_signed(lp: LPARAM) -> i32 {
    (lp.0 & 0xFFFF) as u16 as i16 as i32
}

fn hi_word_signed(lp: LPARAM) -> i32 {
    ((lp.0 >> 16) & 0xFFFF) as u16 as i16 as i32
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_PAINT => {
                paint(hwnd);
                LRESULT(0)
            }
            WM_ERASEBKGND => LRESULT(1),
            WM_SIZE => {
                resize_target(hwnd);
                LRESULT(0)
            }
            WM_TIMER if wp.0 == TIMER_ID => {
                refresh(hwnd);
                LRESULT(0)
            }
            WM_TIMECHANGE => {
                refresh(hwnd);
                LRESULT(0)
            }
            WM_POWERBROADCAST => {
                let event = wp.0 as u32;
                if event == PBT_APMRESUMEAUTOMATIC || event == PBT_APMRESUMESUSPEND {
                    refresh(hwnd);
                }
                LRESULT(1)
            }
            WM_LBUTTONDOWN => {
                // 按住任何地方都能拖曳移動。
                let _ = ReleaseCapture();
                SendMessageW(hwnd, WM_NCLBUTTONDOWN, Some(WPARAM(HTCAPTION as usize)), Some(LPARAM(0)));
                LRESULT(0)
            }
            WM_EXITSIZEMOVE => {
                save_position(hwnd);
                LRESULT(0)
            }
            WM_CONTEXTMENU => {
                let (mut x, mut y) = (lo_word_signed(lp), hi_word_signed(lp));
                if lp.0 == -1 {
                    let mut rc = RECT::default();
                    let _ = GetWindowRect(hwnd, &mut rc);
                    (x, y) = (rc.left, rc.bottom);
                }
                show_menu(hwnd, x, y);
                LRESULT(0)
            }
            WM_APP_TRAY => {
                match (lp.0 as u32) & 0xFFFF {
                    WM_RBUTTONUP => {
                        let mut pt = POINT::default();
                        let _ = GetCursorPos(&mut pt);
                        show_menu(hwnd, pt.x, pt.y);
                    }
                    WM_LBUTTONUP => {
                        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                        let _ = SetForegroundWindow(hwnd);
                    }
                    _ => {}
                }
                LRESULT(0)
            }
            WM_SETTINGCHANGE => {
                if lp.0 != 0
                    && PCWSTR(lp.0 as *const u16)
                        .to_string()
                        .is_ok_and(|s| s == "ImmersiveColorSet")
                {
                    theme_changed(hwnd);
                }
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_DPICHANGED => {
                on_dpi_changed(hwnd, wp, lp);
                LRESULT(0)
            }
            WM_DESTROY => {
                remove_tray(hwnd);
                let _ = KillTimer(Some(hwnd), TIMER_ID);
                release_resources();
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ if msg != 0 && msg == TASKBAR_CREATED.get() => {
                // 檔案總管重新啟動後，系統匣圖示要重新加入。
                add_tray(hwnd);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

// ---------------------------------------------------------------------------
// 繪製
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
enum Icon {
    Clock,
    Hourglass,
}

struct Text {
    layout: IDWriteTextLayout,
    width: f32,
    height: f32,
    baseline: f32,
}

/// 文字片段用哪種顏色。
#[derive(Clone, Copy)]
enum Ink {
    Num,
    Unit,
    Status,
    Badge,
    Name,
    Date,
}

/// 排好位置的文字片段；x 從該列文字的起點算起。
struct Piece {
    text: Text,
    x: f32,
    ink: Ink,
}

fn pieces_width(pieces: &[Piece]) -> f32 {
    pieces.last().map_or(0.0, |p| p.x + p.text.width)
}

const BADGE_PAD: f32 = 6.0;
const LABEL_SPACING: f32 = 6.0;

struct Renderer {
    d2d: ID2D1Factory,
    dwrite: IDWriteFactory,
    target: Option<ID2D1HwndRenderTarget>,
    stroke: ID2D1StrokeStyle,
    num_fmt: IDWriteTextFormat,
    unit_fmt: IDWriteTextFormat,
    label_fmt: IDWriteTextFormat,
    status_fmt: IDWriteTextFormat,
    tabular: IDWriteTypography,
}

impl Renderer {
    fn new() -> Result<Self> {
        unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let format = |family: PCWSTR, weight: DWRITE_FONT_WEIGHT, size: f32| -> Result<IDWriteTextFormat> {
                let f = dwrite.CreateTextFormat(
                    family,
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("zh-TW"),
                )?;
                f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                Ok(f)
            };
            let num_fmt = format(w!("Segoe UI Variable Display"), DWRITE_FONT_WEIGHT_SEMI_BOLD, NUM_SIZE)?;
            let unit_fmt = format(w!("Microsoft JhengHei UI"), DWRITE_FONT_WEIGHT_NORMAL, UNIT_SIZE)?;
            let label_fmt = format(w!("Microsoft JhengHei UI"), DWRITE_FONT_WEIGHT_NORMAL, LABEL_SIZE)?;
            let status_fmt = format(w!("Microsoft JhengHei UI"), DWRITE_FONT_WEIGHT_NORMAL, STATUS_SIZE)?;
            // 等寬數字：數字變化時寬度不跳動。
            let tabular = dwrite.CreateTypography()?;
            tabular.AddFontFeature(DWRITE_FONT_FEATURE {
                nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
                parameter: 1,
            })?;
            let stroke = d2d.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    dashCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    ..Default::default()
                },
                None,
            )?;
            Ok(Self {
                d2d,
                dwrite,
                target: None,
                stroke,
                num_fmt,
                unit_fmt,
                label_fmt,
                status_fmt,
                tabular,
            })
        }
    }

    /// 內容需要的寬度（DIP），至少 WIDTH。
    fn content_width(&self, s: &Settings, now: NaiveDateTime) -> Result<f32> {
        let row_start = ICON + ICON_GAP;
        let mut w = 0.0f32;
        w = w.max(row_start + pieces_width(&self.row_pieces(&timecalc::elapsed(s.start, now))?));
        w = w.max(row_start + pieces_width(&self.row_pieces(&timecalc::countdown(now, s.end))?));
        if s.show_title_elapsed {
            w = w.max(pieces_width(&self.label_pieces("已經過", &s.name_elapsed, s.start)?));
        }
        if s.show_title_countdown {
            w = w.max(pieces_width(&self.label_pieces("倒數", &s.name_countdown, s.end)?));
        }
        Ok((w + PAD_X * 2.0).ceil().max(WIDTH))
    }

    fn render(&mut self, hwnd: HWND, s: &Settings, dark: bool, dpi: u32, width: f32) -> Result<()> {
        unsafe {
            if self.target.is_none() {
                let mut rc = RECT::default();
                GetClientRect(hwnd, &mut rc)?;
                // 軟體繪製：每分鐘只畫一次，不需要載入顯示卡驅動，記憶體占用較低。
                let props = D2D1_RENDER_TARGET_PROPERTIES {
                    r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                    dpiX: dpi as f32,
                    dpiY: dpi as f32,
                    ..Default::default()
                };
                let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                    hwnd,
                    pixelSize: D2D_SIZE_U {
                        width: (rc.right - rc.left).max(1) as u32,
                        height: (rc.bottom - rc.top).max(1) as u32,
                    },
                    presentOptions: D2D1_PRESENT_OPTIONS_NONE,
                };
                self.target = Some(self.d2d.CreateHwndRenderTarget(&props, &hwnd_props)?);
            }
            let Some(t) = self.target.clone() else {
                return Ok(());
            };
            let p = theme::palette(dark);
            let now = timecalc::now_minute();

            t.BeginDraw();
            t.Clear(Some(&p.bg));
            let mut y = PAD_Y;
            if s.show_title_elapsed {
                self.draw_label(&t, y, "已經過", &s.name_elapsed, s.start, p.badge_elapsed_bg, p.badge_elapsed_fg, &p)?;
                y += LABEL_H + LABEL_GAP;
            }
            self.draw_row(&t, y, Icon::Clock, p.icon_elapsed, &timecalc::elapsed(s.start, now), &p)?;
            y += ROW_H + DIVIDER_GAP;

            let hairline = 96.0 / dpi as f32;
            let divider = t.CreateSolidColorBrush(&p.divider, None)?;
            t.FillRectangle(
                &D2D_RECT_F { left: PAD_X, top: y, right: width - PAD_X, bottom: y + hairline },
                &divider,
            );
            y += 1.0 + DIVIDER_GAP;

            if s.show_title_countdown {
                self.draw_label(&t, y, "倒數", &s.name_countdown, s.end, p.badge_countdown_bg, p.badge_countdown_fg, &p)?;
                y += LABEL_H + LABEL_GAP;
            }
            self.draw_row(&t, y, Icon::Hourglass, p.icon_countdown, &timecalc::countdown(now, s.end), &p)?;
            t.EndDraw(None, None)
        }
    }

    fn text(&self, s: &str, format: &IDWriteTextFormat, tabular: bool) -> Result<Text> {
        unsafe {
            let wide: Vec<u16> = s.encode_utf16().collect();
            let layout = self.dwrite.CreateTextLayout(&wide, format, 1000.0, 200.0)?;
            if tabular {
                layout.SetTypography(
                    &self.tabular,
                    DWRITE_TEXT_RANGE { startPosition: 0, length: wide.len() as u32 },
                )?;
            }
            let mut metrics = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut metrics)?;
            let mut lines = [DWRITE_LINE_METRICS::default(); 1];
            let mut count = 0;
            let _ = layout.GetLineMetrics(Some(&mut lines), &mut count);
            Ok(Text {
                layout,
                width: metrics.widthIncludingTrailingWhitespace,
                height: lines[0].height,
                baseline: lines[0].baseline,
            })
        }
    }

    fn brush(&self, t: &ID2D1HwndRenderTarget, color: &D2D1_COLOR_F) -> Result<ID2D1SolidColorBrush> {
        unsafe { t.CreateSolidColorBrush(color, None) }
    }

    fn draw_text(&self, t: &ID2D1HwndRenderTarget, text: &Text, x: f32, y: f32, brush: &ID2D1SolidColorBrush) {
        unsafe {
            t.DrawTextLayout(Vector2 { x, y }, &text.layout, brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
        }
    }

    /// 一列計數的文字：數字與單位；過了截止時間前面加「已超過」；起始時間未到時是「尚未開始」。
    fn row_pieces(&self, status: &Status) -> Result<Vec<Piece>> {
        let mut pieces = Vec::new();
        let mut x = 0.0;
        let mut push = |text: Text, ink: Ink, gap: f32| {
            let w = text.width;
            pieces.push(Piece { text, x, ink });
            x += w + gap;
        };
        match status {
            Status::Running(values) | Status::Overdue(values) => {
                if matches!(status, Status::Overdue(_)) {
                    push(self.text("已超過", &self.unit_fmt, false)?, Ink::Unit, UNIT_GAP);
                }
                for (n, unit) in timecalc::visible_parts(values) {
                    push(self.text(&n.to_string(), &self.num_fmt, true)?, Ink::Num, NUM_UNIT_GAP);
                    push(self.text(unit, &self.unit_fmt, false)?, Ink::Unit, UNIT_GAP);
                }
            }
            Status::NotStarted => push(self.text("尚未開始", &self.status_fmt, false)?, Ink::Status, 0.0),
        }
        Ok(pieces)
    }

    /// 標題列的文字：標籤 + 項目名稱（空白時省略）+ 日期時間。
    fn label_pieces(&self, badge: &str, name: &str, when: NaiveDateTime) -> Result<Vec<Piece>> {
        let mut pieces = Vec::new();
        let badge = self.text(badge, &self.label_fmt, false)?;
        let mut x = badge.width + BADGE_PAD * 2.0 + LABEL_SPACING;
        pieces.push(Piece { text: badge, x: BADGE_PAD, ink: Ink::Badge });
        if !name.is_empty() {
            let name = self.text(name, &self.label_fmt, false)?;
            let w = name.width;
            pieces.push(Piece { text: name, x, ink: Ink::Name });
            x += w + LABEL_SPACING;
        }
        let date = self.text(&when.format("%Y/%m/%d %H:%M").to_string(), &self.label_fmt, true)?;
        pieces.push(Piece { text: date, x, ink: Ink::Date });
        Ok(pieces)
    }

    /// 一列計數：圖示 + 文字。
    fn draw_row(
        &self,
        t: &ID2D1HwndRenderTarget,
        top: f32,
        icon: Icon,
        icon_color: D2D1_COLOR_F,
        status: &Status,
        p: &Palette,
    ) -> Result<()> {
        let probe = self.text("0", &self.num_fmt, true)?;
        let baseline = top + (ROW_H - probe.height) / 2.0 + probe.baseline;
        // 圖示對齊數字的視覺中線。
        let icon_brush = self.brush(t, &icon_color)?;
        self.draw_icon(t, icon, PAD_X + ICON / 2.0, baseline - NUM_SIZE * 0.36, &icon_brush);
        let x0 = PAD_X + ICON + ICON_GAP;
        let num = self.brush(t, &p.num)?;
        let unit = self.brush(t, &p.unit)?;
        let status_brush = self.brush(t, &p.status)?;
        for piece in self.row_pieces(status)? {
            let (brush, y) = match piece.ink {
                Ink::Num => (&num, baseline - piece.text.baseline),
                Ink::Unit => (&unit, baseline - piece.text.baseline),
                _ => (&status_brush, top + (ROW_H - piece.text.height) / 2.0),
            };
            self.draw_text(t, &piece.text, x0 + piece.x, y, brush);
        }
        Ok(())
    }

    /// 標題列：圓角標籤 + 項目名稱 + 日期時間。
    #[allow(clippy::too_many_arguments)]
    fn draw_label(
        &self,
        t: &ID2D1HwndRenderTarget,
        top: f32,
        badge: &str,
        name: &str,
        when: NaiveDateTime,
        bg: D2D1_COLOR_F,
        fg: D2D1_COLOR_F,
        p: &Palette,
    ) -> Result<()> {
        let center = |h: f32| top + (LABEL_H - h) / 2.0;
        let bg_brush = self.brush(t, &bg)?;
        let fg_brush = self.brush(t, &fg)?;
        let name_brush = self.brush(t, &p.name)?;
        let date_brush = self.brush(t, &p.unit)?;
        for piece in self.label_pieces(badge, name, when)? {
            let brush = match piece.ink {
                Ink::Badge => {
                    let right = PAD_X + piece.text.width + BADGE_PAD * 2.0;
                    unsafe {
                        t.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F { left: PAD_X, top, right, bottom: top + LABEL_H },
                                radiusX: 4.0,
                                radiusY: 4.0,
                            },
                            &bg_brush,
                        );
                    }
                    &fg_brush
                }
                Ink::Name => &name_brush,
                _ => &date_brush,
            };
            self.draw_text(t, &piece.text, PAD_X + piece.x, center(piece.text.height), brush);
        }
        Ok(())
    }

    fn draw_icon(&self, t: &ID2D1HwndRenderTarget, icon: Icon, cx: f32, cy: f32, brush: &ID2D1SolidColorBrush) {
        let sw = 1.3;
        let st = &self.stroke;
        let v = |x: f32, y: f32| Vector2 { x, y };
        unsafe {
            match icon {
                Icon::Clock => {
                    t.DrawEllipse(&D2D1_ELLIPSE { point: v(cx, cy), radiusX: 6.0, radiusY: 6.0 }, brush, sw, st);
                    t.DrawLine(v(cx, cy), v(cx, cy - 3.5), brush, sw, st);
                    t.DrawLine(v(cx, cy), v(cx + 2.6, cy + 1.6), brush, sw, st);
                }
                Icon::Hourglass => {
                    let (hw, hh, iw) = (4.5, 6.0, 3.5);
                    t.DrawLine(v(cx - hw, cy - hh), v(cx + hw, cy - hh), brush, sw, st);
                    t.DrawLine(v(cx - hw, cy + hh), v(cx + hw, cy + hh), brush, sw, st);
                    t.DrawLine(v(cx - iw, cy - hh), v(cx + iw, cy + hh), brush, sw, st);
                    t.DrawLine(v(cx + iw, cy - hh), v(cx - iw, cy + hh), brush, sw, st);
                }
            }
        }
    }
}
