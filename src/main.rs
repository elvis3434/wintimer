//! WinTimer：Windows 桌面計時器。
//! 顯示從起始時間「已經過」多久，以及到截止時間「倒數」還剩多久（年、月、日、時、分）。

#![windows_subsystem = "windows"]

mod autostart;
mod icon;
mod settings;
mod settings_dialog;
mod theme;
mod timecalc;
mod widget;

use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Controls::{
    ICC_DATE_CLASSES, ICC_STANDARD_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, IsDialogMessageW, MB_ICONERROR, MB_OK, MSG, MessageBoxW,
    TranslateMessage,
};
use windows::core::{HSTRING, w};

fn main() {
    if let Err(e) = run() {
        unsafe {
            MessageBoxW(
                None,
                &HSTRING::from(format!("WinTimer 無法啟動：{e}")),
                w!("WinTimer"),
                MB_OK | MB_ICONERROR,
            );
        }
    }
}

fn run() -> windows::core::Result<()> {
    unsafe {
        // 只允許同時執行一個；重複啟動時把原本那個叫到前面。
        let _single = CreateMutexW(None, true, w!("Local\\WinTimer.SingleInstance"))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            widget::activate_existing();
            return Ok(());
        }

        let icc = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_DATE_CLASSES | ICC_STANDARD_CLASSES,
        };
        let _ = InitCommonControlsEx(&icc);

        widget::create()?;

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            if let Some(dialog) = settings_dialog::hwnd() {
                if IsDialogMessageW(dialog, &msg).as_bool() {
                    continue;
                }
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        Ok(())
    }
}
