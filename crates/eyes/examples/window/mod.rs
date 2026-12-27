//! A small window for measuring and for tests on the real desktop. It never takes the focus, lets
//! clicks through to what is behind it, and goes away after a moment.

use std::time::{Duration, Instant};

use glider_core::{Area, Screen};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

pub struct Window {
    handle: HWND,
    pub area: Area,
}

impl Window {
    /// A quiet corner of a screen, above the taskbar.
    pub fn corner(screen: &Screen, w: i32, h: i32) -> Area {
        Area::new(screen.work.right() - w - 12, screen.work.bottom() - h - 12, w, h)
    }

    pub fn show(area: Area, colour: [u8; 3]) -> windows::core::Result<Window> {
        unsafe extern "system" fn on_message(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            unsafe { DefWindowProcW(window, message, w, l) }
        }
        unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let module = HINSTANCE(GetModuleHandleW(None)?.0);
            let name = w!("GliderEyesTest");
            // Fails when a window like this was shown before, and then the name is known already.
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(on_message), hInstance: module, lpszClassName: name, ..Default::default() });
            let style = WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT | WS_EX_LAYERED;
            let Area { x, y, w, h } = area;
            let handle = CreateWindowExW(style, name, name, WS_POPUP, x, y, w, h, None, None, Some(module), None)?;
            let window = Window { handle, area };
            SetLayeredWindowAttributes(handle, COLORREF(0), 255, LWA_ALPHA)?;
            let _ = ShowWindow(handle, SW_SHOWNOACTIVATE);
            window.paint(colour);
            Ok(window)
        }
    }

    /// Fills the window with one colour, given as [blue, green, red].
    pub fn paint(&self, colour: [u8; 3]) {
        self.paint_part(Area::new(0, 0, self.area.w, self.area.h), colour);
    }

    /// Fills part of the window, counted from its corner.
    pub fn paint_part(&self, part: Area, [b, g, r]: [u8; 3]) {
        unsafe {
            let brush = CreateSolidBrush(COLORREF((b as u32) << 16 | (g as u32) << 8 | r as u32));
            let dc = GetDC(Some(self.handle));
            FillRect(dc, &RECT { left: part.x, top: part.y, right: part.right(), bottom: part.bottom() }, brush);
            ReleaseDC(Some(self.handle), dc);
            let _ = GdiFlush();
            let _ = DeleteObject(brush.into());
        }
        self.answer_windows();
    }

    /// Lets everybody but screen captures see it.
    #[allow(dead_code)] // measuring does not need it
    pub fn hide_from_capture(&self) -> windows::core::Result<()> {
        unsafe { SetWindowDisplayAffinity(self.handle, WDA_EXCLUDEFROMCAPTURE) }
    }

    #[allow(dead_code)] // the tests have their own way
    /// Waits until something is true. False if that took too long.
    pub fn wait(&self, limit: Duration, done: impl Fn() -> bool) -> bool {
        let start = Instant::now();
        while !done() {
            if start.elapsed() > limit {
                return false;
            }
            self.answer_windows();
            std::thread::sleep(Duration::from_micros(200));
        }
        true
    }

    /// Windows asks every window something now and then, and calls it stuck if it never answers.
    fn answer_windows(&self) {
        let mut message = MSG::default();
        unsafe {
            while PeekMessageW(&mut message, Some(self.handle), 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&message);
            }
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // If it is gone already, that is what we want.
        let _ = unsafe { DestroyWindow(self.handle) };
    }
}
