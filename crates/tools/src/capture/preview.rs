//! The small window that shows what the camera sees. It never takes the keyboard, and it is gone with the camera.

use glider_core::Area;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateSolidBrush, DIB_RGB_COLORS, DeleteObject, FillRect, GetDC, HALFTONE, ReleaseDC, SRCCOPY,
    SetStretchBltMode, StretchDIBits,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, RegisterClassW, SW_SHOWNOACTIVATE, ShowWindow, WNDCLASSW,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::w;

/// Width in units, and the bar below that fills while it looks.
const WIDE: f32 = 300.0;
const BAR: f32 = 3.0;
/// Claude's clay, as Windows writes colours: blue, green, red.
const CLAY: u32 = 0x0057_77D9;

pub struct Preview {
    window: Option<HWND>,
    size: (i32, i32),
    bar: i32,
    camera: (u32, u32),
}

unsafe extern "system" fn quiet(window: HWND, what: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    // SAFETY: passes everything on as it came.
    unsafe { DefWindowProcW(window, what, a, b) }
}

impl Preview {
    /// At the upper right of the free part of the screen.
    pub fn open((free, scale): (Area, f32), w: u32, h: u32) -> Preview {
        let wide = (WIDE * scale) as i32;
        let size = (wide, wide * h as i32 / w.max(1) as i32);
        let gap = (18.0 * scale) as i32;
        // SAFETY: a window of our own on this thread.
        let window = unsafe {
            let own = GetModuleHandleW(None).unwrap_or_default();
            let class = WNDCLASSW { lpfnWndProc: Some(quiet), hInstance: own.into(), lpszClassName: w!("GliderCamera"), ..Default::default() };
            RegisterClassW(&class);
            let style = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT;
            let (x, y) = (free.right() - size.0 - gap, free.y + gap);
            CreateWindowExW(style, w!("GliderCamera"), w!("Glider sees this"), WS_POPUP, x, y, size.0, size.1, None, None, Some(own.into()), None).ok()
        };
        if let Some(window) = window {
            unsafe {
                // Windows rounds it smoothly, with a shadow. Its line in clay says whose window it is.
                let (round, clay) = (DWMWCP_ROUND, CLAY);
                let _ = DwmSetWindowAttribute(window, DWMWA_WINDOW_CORNER_PREFERENCE, (&raw const round).cast(), 4);
                let _ = DwmSetWindowAttribute(window, DWMWA_BORDER_COLOR, (&raw const clay).cast(), 4);
                let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
            }
        }
        Preview { window, size, bar: (BAR * scale).ceil() as i32, camera: (w, h) }
    }

    /// The picture turned round like in a mirror, because nobody can aim otherwise.
    pub fn show(&mut self, px: &[u8], done: f32) {
        let Some(window) = self.window else { return };
        let (w, h) = (self.camera.0 as i32, self.camera.1 as i32);
        let head = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() };
        let about = BITMAPINFO { bmiHeader: head, ..Default::default() };
        debug_assert!(px.len() >= (w * h * 4) as usize);
        // SAFETY: `px` holds the whole picture, and what is made here is given back.
        unsafe {
            let mut m = MSG::default();
            while PeekMessageW(&mut m, Some(window), 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&m);
            }
            let dc = GetDC(Some(window));
            SetStretchBltMode(dc, HALFTONE);
            StretchDIBits(dc, self.size.0 - 1, 0, -self.size.0, self.size.1 - self.bar, 0, 0, w, h, Some(px.as_ptr().cast()), &about, DIB_RGB_COLORS, SRCCOPY);
            let clay = CreateSolidBrush(windows::Win32::Foundation::COLORREF(CLAY));
            let bar = RECT { left: 0, top: self.size.1 - self.bar, right: (self.size.0 as f32 * done) as i32, bottom: self.size.1 };
            FillRect(dc, &bar, clay);
            let _ = DeleteObject(clay.into());
            ReleaseDC(Some(window), dc);
        }
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        if let Some(window) = self.window {
            // SAFETY: made on this thread and destroyed once.
            let _ = unsafe { DestroyWindow(window) };
        }
    }
}
