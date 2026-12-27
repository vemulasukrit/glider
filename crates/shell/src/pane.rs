//! One bare window with one layer of our own drawing in it.

use std::sync::Once;

use anyhow::{Context, Result};
use glider_core::Area;
use glider_ui::{Behind, Canvas, Gpu, Layer};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D11::ID3D11Device;
use windows::Win32::Graphics::DirectComposition::{IDCompositionDevice, IDCompositionTarget};
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

use crate::input;

const CLASS: PCWSTR = w!("GliderPane");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Covers a whole screen and never catches the mouse: pointer, ink, bubbles.
    Ink,
    /// Small, always on top, can be pressed without taking the focus: the orb.
    Float,
    /// The main window: a normal citizen of the taskbar, but drawn by us alone.
    Window,
}

pub struct Pane {
    pub kind: Kind,
    hwnd: HWND,
    layer: Layer,
    // Both keep the drawing attached to the window for as long as it lives.
    _target: IDCompositionTarget,
    dcomp: IDCompositionDevice,
    device: ID3D11Device,
    area: Area,
    shown: bool,
}

impl Pane {
    /// `recorded`: whether screenshots and screen shares may see it. The window is made
    /// hidden; `show` brings it up without taking the focus.
    pub fn new(gpu: &Gpu, kind: Kind, area: Area, title: &str, recorded: bool) -> Result<Pane> {
        register();
        let (style, ex) = match kind {
            Kind::Window => (WS_POPUP | WS_THICKFRAME | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX, WS_EX_NOREDIRECTIONBITMAP | WS_EX_APPWINDOW),
            _ => (WS_POPUP, WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE),
        };
        let name: Vec<u16> = title.encode_utf16().chain([0]).collect();
        let (w, h) = (area.w.max(1), area.h.max(1));
        unsafe {
            let module = GetModuleHandleW(None)?;
            let hwnd = CreateWindowExW(ex, CLASS, PCWSTR(name.as_ptr()), style, area.x, area.y, w, h, None, None, Some(module.into()), None)?;
            input::know(hwnd, kind);
            // Windows refuses to hide a window from captures once it is see-through for the
            // mouse, so this comes first.
            keep_out_of_captures(hwnd, !recorded);
            if kind == Kind::Ink {
                let now = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, now | (WS_EX_LAYERED | WS_EX_TRANSPARENT).0 as isize);
                // Without this a layered window stays invisible.
                SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA)?;
            }
            if kind == Kind::Window {
                windows::Win32::UI::Shell::DragAcceptFiles(hwnd, true);
                dress(hwnd);
            }
            let layer = Layer::new(gpu, w as u32, h as u32)?;
            // The browser is a child window, and lies over the drawing of the main window.
            let target = gpu.dcomp.CreateTargetForHwnd(hwnd, kind != Kind::Window).context("window cannot show our drawing")?;
            target.SetRoot(&layer.visual)?;
            gpu.dcomp.Commit()?;
            Ok(Pane { kind, hwnd, layer, _target: target, dcomp: gpu.dcomp.clone(), device: gpu.dev.clone(), area, shown: false })
        }
    }

    /// How messages name this window.
    pub fn id(&self) -> isize {
        self.hwnd.0 as isize
    }
    pub fn area(&self) -> Area {
        self.area
    }
    pub fn is_shown(&self) -> bool {
        self.shown
    }

    /// Pixels per unit on the screen it is on.
    pub fn scale(&self) -> f32 {
        unsafe { GetDpiForWindow(self.hwnd) }.max(96) as f32 / 96.0
    }

    /// Moves and resizes it. Call `draw` right after a new size.
    pub fn place(&mut self, area: Area) -> Result<()> {
        if area == self.area {
            return Ok(());
        }
        let flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
        unsafe { SetWindowPos(self.hwnd, None, area.x, area.y, area.w.max(1), area.h.max(1), flags)? };
        self.follow(area)
    }

    /// The user moved or resized it; the drawing follows.
    pub fn follow(&mut self, area: Area) -> Result<()> {
        self.layer.resize(area.w.max(1) as u32, area.h.max(1) as u32)?;
        self.area = area;
        Ok(())
    }

    pub fn draw(&mut self, gpu: &mut Gpu, c: &Canvas, behind: Option<Behind>, time: f32) -> Result<()> {
        debug_assert!(gpu.dev == self.device, "a window is drawn by the graphics device it was made with");
        self.layer.draw(gpu, c, behind, time)
    }

    pub fn show(&mut self) {
        if !std::mem::replace(&mut self.shown, true) {
            unsafe {
                let _ = self.dcomp.Commit();
                let how = if self.kind == Kind::Window { SW_SHOW } else { SW_SHOWNOACTIVATE };
                let _ = ShowWindow(self.hwnd, how);
            }
            self.raise();
        }
    }
    pub fn hide(&mut self) {
        if std::mem::replace(&mut self.shown, false) {
            let _ = unsafe { ShowWindow(self.hwnd, SW_HIDE) };
        }
    }

    /// Other programs can put themselves on top of us. This takes the place back, without
    /// taking the focus. The main window is left where the user put it.
    pub fn raise(&self) {
        if self.kind != Kind::Window {
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
            let _ = unsafe { SetWindowPos(self.hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, flags) };
        }
    }

    /// Gives the keyboard back to the window that had it.
    pub fn give_focus(to: isize) {
        if to != 0 {
            let _ = unsafe { SetForegroundWindow(HWND(to as *mut _)) };
        }
    }

    /// Lets the user type here. Returns the window that had the focus, to give it back.
    pub fn take_focus(&self) -> isize {
        unsafe {
            let before = GetForegroundWindow();
            let _ = SetForegroundWindow(self.hwnd);
            before.0 as isize
        }
    }

    pub fn minimise(&self) {
        let _ = unsafe { ShowWindow(self.hwnd, SW_MINIMIZE) };
    }
    pub fn maximise(&self) {
        let how = if unsafe { IsZoomed(self.hwnd) }.as_bool() { SW_RESTORE } else { SW_MAXIMIZE };
        let _ = unsafe { ShowWindow(self.hwnd, how) };
    }

    /// Lets Windows move the window from here on, so snapping to edges works. Call it when
    /// the button goes down on an empty part of the title.
    pub fn drag(&self) {
        unsafe {
            let _ = windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture();
            let mut p = POINT::default();
            let _ = GetCursorPos(&mut p);
            let place = (p.x as u16 as u32 | (p.y as u16 as u32) << 16) as i32 as isize;
            // Posted, not sent: moving runs a loop of its own, and nothing may be borrowed then.
            let _ = PostMessageW(Some(self.hwnd), WM_NCLBUTTONDOWN, WPARAM(HTCAPTION as usize), LPARAM(place));
        }
    }

    /// Whether screenshots and screen shares see it. Says if Windows agreed.
    pub fn set_recorded(&self, yes: bool) -> bool {
        keep_out_of_captures(self.hwnd, !yes)
    }
}

impl Drop for Pane {
    fn drop(&mut self) {
        input::forget(self.hwnd);
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}

fn keep_out_of_captures(hwnd: HWND, out: bool) -> bool {
    let want = if out { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE };
    let mut now = 0;
    unsafe { SetWindowDisplayAffinity(hwnd, want).is_ok() && GetWindowDisplayAffinity(hwnd, &mut now).is_ok() && now == want.0 }
}

/// Nothing of the native frame stays: our own drawing brings its corners and its edge.
unsafe fn dress(hwnd: HWND) {
    const NO_BORDER: u32 = 0xFFFF_FFFE;
    unsafe {
        let set = |what: DWMWINDOWATTRIBUTE, v: u32| {
            let _ = DwmSetWindowAttribute(hwnd, what, (&raw const v).cast(), 4);
        };
        set(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND.0 as u32);
        set(DWMWA_NCRENDERING_POLICY, DWMNCRP_DISABLED.0 as u32);
        set(DWMWA_BORDER_COLOR, NO_BORDER);
        set(DWMWA_USE_IMMERSIVE_DARK_MODE, 1);
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED;
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, flags);
    }
}

fn register() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe {
        let module = GetModuleHandleW(None).map(HINSTANCE::from).unwrap_or_default();
        let c = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(input::proc),
            hInstance: module,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassExW(&c);
    });
}

/// Pixels per unit of the screen a point is on.
pub fn scale_at(x: i32, y: i32) -> f32 {
    let (mut dx, mut dy) = (96, 96);
    unsafe {
        let m = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
    }
    dx.max(96) as f32 / 96.0
}
