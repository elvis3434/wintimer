//! 系統匣圖示：執行時畫一個藍色時鐘，不需要額外的圖示檔。

use std::ptr::null_mut;

use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
    DeleteObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, GetSystemMetrics, HICON, ICONINFO, SM_CXSMICON,
};

/// 點 (px, py) 到線段 a-b 的距離。
fn segment_distance(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let (dx, dy) = (bx - ax, by - ay);
    let t = (((px - ax) * dx + (py - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    let (qx, qy) = (ax + t * dx, ay + t * dy);
    ((px - qx).powi(2) + (py - qy).powi(2)).sqrt()
}

/// 產生系統匣大小的時鐘圖示（反鋸齒、透明背景）。
pub fn create_tray_icon() -> HICON {
    let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16);
    let s = size as f32;
    let c = s / 2.0;
    let r = s / 2.0 - 0.5;
    let half_width = (s * 0.055).max(0.75);
    let (blue, white) = ([0x37u8 as f32, 0x8A as f32, 0xDD as f32], [255.0f32; 3]);

    let mut pixels = vec![0u32; (size * size) as usize];
    for y in 0..size {
        for x in 0..size {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let d = ((fx - c).powi(2) + (fy - c).powi(2)).sqrt();
            let alpha = (r - d + 0.5).clamp(0.0, 1.0);
            if alpha == 0.0 {
                continue;
            }
            // 時針指向 12 點，分針指向 3 點。
            let h1 = half_width - segment_distance(fx, fy, c, c, c, c - r * 0.62) + 0.5;
            let h2 = half_width - segment_distance(fx, fy, c, c, c + r * 0.48, c) + 0.5;
            let hand = h1.max(h2).clamp(0.0, 1.0);
            let ch = |i: usize| (blue[i] + (white[i] - blue[i]) * hand).round() as u32;
            let a = (alpha * 255.0).round() as u32;
            pixels[(y * size + x) as usize] = (a << 24) | (ch(0) << 16) | (ch(1) << 8) | ch(2);
        }
    }

    unsafe {
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size,
                biHeight: -size,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = null_mut();
        let Ok(color) = CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
            return HICON::default();
        };
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits as *mut u32, pixels.len());
        let mask_bytes = vec![0u8; (((size + 15) / 16) * 2 * size) as usize];
        let mask = CreateBitmap(size, size, 1, 1, Some(mask_bytes.as_ptr() as *const _));
        let info = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask,
            hbmColor: color,
        };
        let icon = CreateIconIndirect(&info).unwrap_or_default();
        let _ = DeleteObject(color.into());
        let _ = DeleteObject(mask.into());
        icon
    }
}
