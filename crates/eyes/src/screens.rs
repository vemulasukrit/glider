//! Which screens there are, and noticing when that changes.

use std::sync::mpsc;
use std::thread;

use glider_core::{Area, Screen};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PCWSTR, w};

use crate::card::text;

/// One screen and what Windows calls it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Place {
    pub screen: Screen,
    /// For example `\\.\DISPLAY1`.
    pub device: String,
}

impl Place {
    /// True if both describe the same pixels. Scaling and taskbar don't matter for that.
    pub fn same_pixels(&self, other: &Place) -> bool {
        self.device == other.device && self.screen.area == other.screen.area
    }
}

/// While this exists, Windows talks to this thread in real pixels, whatever the rest of the
/// program asked for. Without it, positions on scaled screens are made up.
pub(crate) struct RealPixels(DPI_AWARENESS_CONTEXT);

impl RealPixels {
    pub fn on() -> RealPixels {
        RealPixels(unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) })
    }
}

impl Drop for RealPixels {
    fn drop(&mut self) {
        if !self.0.0.is_null() {
            unsafe { SetThreadDpiAwarenessContext(self.0) };
        }
    }
}

pub(crate) fn area(r: &RECT) -> Area {
    Area::new(r.left, r.top, r.right - r.left, r.bottom - r.top)
}

pub(crate) fn rect(a: Area) -> RECT {
    RECT { left: a.x, top: a.y, right: a.right(), bottom: a.bottom() }
}

/// A box of the desktop, counted from the corner of a screen.
pub(crate) fn rect_on(screen: Area, a: Area) -> RECT {
    rect(Area::new(a.x - screen.x, a.y - screen.y, a.w, a.h))
}

/// All screens, the main one first.
pub(crate) fn list() -> Vec<Place> {
    unsafe extern "system" fn found(monitor: HMONITOR, _: HDC, _: *mut RECT, out: LPARAM) -> BOOL {
        // Safety: `out` is the vector below, which outlives the listing.
        let out = unsafe { &mut *(out.0 as *mut Vec<HMONITOR>) };
        out.push(monitor);
        true.into()
    }
    let _real = RealPixels::on();
    let mut monitors: Vec<HMONITOR> = Vec::new();
    let listed = unsafe { EnumDisplayMonitors(None, None, Some(found), LPARAM(&raw mut monitors as isize)) };
    if !listed.as_bool() {
        return Vec::new();
    }
    let mut places: Vec<Place> = monitors.into_iter().filter_map(describe).collect();
    places.sort_by_key(|p| (!p.screen.main, p.screen.area.x, p.screen.area.y));
    places
}

fn describe(monitor: HMONITOR) -> Option<Place> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    // A screen can vanish between listing it and asking about it.
    unsafe { GetMonitorInfoW(monitor, (&raw mut info).cast()) }.as_bool().then_some(())?;
    let (mut dpi, mut dpi_y) = (96, 96);
    if unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y) }.is_err() {
        dpi = 96;
    }
    Some(Place {
        screen: Screen {
            area: area(&info.monitorInfo.rcMonitor),
            work: area(&info.monitorInfo.rcWork),
            scale: dpi as f32 / 96.0,
            main: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
            name: friendly_name(&info.szDevice),
        },
        device: text(&info.szDevice),
    })
}

/// The name on the box if Windows knows it, otherwise "Screen 1".
fn friendly_name(device: &[u16; 32]) -> String {
    let mut about = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
    let known = unsafe { EnumDisplayDevicesW(PCWSTR(device.as_ptr()), 0, &mut about, 0) }.as_bool();
    let name = text(&about.DeviceString);
    if known && !name.is_empty() && !name.starts_with("Generic") {
        return name;
    }
    let number: String = text(device).chars().filter(char::is_ascii_digit).collect();
    format!("Screen {number}")
}

/// Calls back whenever screens may have been added, removed, moved, resized or rescaled. If the
/// answer is true, it calls back once more after a moment.
///
/// Windows only tells windows about this, so there is one that is never shown.
pub(crate) struct ScreenWatch {
    window: isize,
}

type Changed = Box<dyn Fn() -> bool + Send>;

impl ScreenWatch {
    pub fn start(changed: Changed) -> anyhow::Result<ScreenWatch> {
        let (tell, told) = mpsc::channel();
        thread::Builder::new().name("glider screens".into()).spawn(move || {
            let _real = RealPixels::on();
            // The window owns nothing, so the callback must outlive it. This stack does.
            let changed: Changed = changed;
            let window = unsafe { hidden_window(&changed) };
            let made = window.is_ok();
            let _ = tell.send(window.map(|w| w.0 as isize));
            if made {
                let mut message = MSG::default();
                while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
                    unsafe { DispatchMessageW(&message) };
                }
            }
        })?;
        Ok(ScreenWatch { window: told.recv()?? })
    }
}

impl Drop for ScreenWatch {
    fn drop(&mut self) {
        // If the window is gone already there is nothing left to close.
        let _ = unsafe { PostMessageW(Some(HWND(self.window as _)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
}

/// Changes come in bursts. The answer waits until they are over.
const BURST_TIMER: usize = 1;
const BURST_MS: u32 = 120;
/// How soon to look again after an answer that makes no sense.
const AGAIN_MS: u32 = 250;

unsafe fn hidden_window(changed: &Changed) -> windows::core::Result<HWND> {
    let name = w!("GliderScreens");
    unsafe {
        let module = HINSTANCE(GetModuleHandleW(None)?.0);
        // Fails if an earlier watch registered it, which is just as good.
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(on_message),
            hInstance: module,
            lpszClassName: name,
            ..Default::default()
        });
        let style = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let window = CreateWindowExW(style, name, name, WS_POPUP, 0, 0, 0, 0, None, None, Some(module), None)?;
        SetWindowLongPtrW(window, GWLP_USERDATA, &raw const *changed as isize);
        Ok(window)
    }
}

unsafe extern "system" fn on_message(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match message {
            WM_DISPLAYCHANGE | WM_DPICHANGED => {
                SetTimer(Some(window), BURST_TIMER, BURST_MS, None);
            }
            WM_SETTINGCHANGE if w.0 == SPI_SETWORKAREA.0 as usize => {
                SetTimer(Some(window), BURST_TIMER, BURST_MS, None);
            }
            WM_TIMER if w.0 == BURST_TIMER => {
                let _ = KillTimer(Some(window), BURST_TIMER);
                let changed = GetWindowLongPtrW(window, GWLP_USERDATA) as *const Changed;
                if changed.as_ref().is_some_and(|changed| changed()) {
                    SetTimer(Some(window), BURST_TIMER, AGAIN_MS, None);
                }
            }
            WM_DESTROY => PostQuitMessage(0),
            _ => return DefWindowProcW(window, message, w, l),
        }
        LRESULT(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::{Duration, Instant};

    #[test]
    fn the_list_makes_sense() {
        // Only facts about the screens, never what is on them.
        let places = list();
        assert_eq!(places.iter().filter(|p| p.screen.main).count(), usize::from(!places.is_empty()));
        for p in &places {
            let s = &p.screen;
            assert!(!s.area.is_empty() && s.area.intersect(s.work) == s.work, "{s:?}");
            assert!((0.9..=6.0).contains(&s.scale) && !s.name.is_empty(), "{s:?}");
        }
        assert!(places.first().is_none_or(|p| p.screen.main && (p.screen.area.x, p.screen.area.y) == (0, 0)));
    }

    #[test]
    fn a_burst_of_changes_is_told_once() {
        let told = Arc::new(AtomicU32::new(0));
        let count = told.clone();
        let watch = ScreenWatch::start(Box::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
            false
        }))
        .unwrap();
        let window = HWND(watch.window as _);
        assert!(!unsafe { IsWindowVisible(window) }.as_bool());
        for _ in 0..5 {
            unsafe { PostMessageW(Some(window), WM_DISPLAYCHANGE, WPARAM(32), LPARAM(0)) }.unwrap();
        }
        let start = Instant::now();
        while told.load(Ordering::SeqCst) == 0 && start.elapsed() < Duration::from_secs(5) {
            thread::sleep(Duration::from_millis(10));
        }
        thread::sleep(Duration::from_millis(3 * BURST_MS as u64));
        assert_eq!(told.load(Ordering::SeqCst), 1);
        drop(watch);
        let start = Instant::now();
        while unsafe { IsWindow(Some(window)) }.as_bool() && start.elapsed() < Duration::from_secs(5) {
            thread::sleep(Duration::from_millis(5));
        }
        assert!(!unsafe { IsWindow(Some(window)) }.as_bool(), "the hidden window must go away with the watch");
    }
}
