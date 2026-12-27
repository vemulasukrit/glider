//! Which window the user is working in, and the real Windows behind the eyes.

use anyhow::Result;
use glider_core::{Area, Point};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::card::{self, Card};
use crate::desk::World;
use crate::port::{Port, ScreenPort};
use crate::screens::{self, Place, RealPixels};

pub(crate) struct Windows {
    /// Windows of this program are ours: the user works in what lies behind them.
    pub ignore_pid: u32,
}

impl World for Windows {
    fn places(&self) -> Vec<Place> {
        screens::list()
    }

    fn port(&self, place: &Place) -> Box<dyn Port> {
        Box::new(ScreenPort::new(place))
    }

    fn front(&self) -> Option<Area> {
        let _real = RealPixels::on();
        front_window(self.ignore_pid).and_then(visible_area)
    }

    fn pointer(&self) -> Option<Point> {
        let _real = RealPixels::on();
        let mut p = POINT::default();
        unsafe { GetCursorPos(&mut p) }.ok()?;
        Some(Point::new(p.x, p.y))
    }

    fn home(&self) -> Result<i64> {
        let factory = card::factory()?;
        let first = card::first(&factory).or_else(|_| card::software(&factory))?;
        Ok(card::luid_number(unsafe { first.GetDesc()? }.AdapterLuid))
    }

    fn card(&self, luid: i64) -> Result<Card> {
        Card::new(&card::adapter(&card::factory()?, luid)?)
    }
}

/// The window in front, or the first one behind it that is not ours. `None` if that is the desktop.
fn front_window(ignore_pid: u32) -> Option<HWND> {
    let front = unsafe { GetForegroundWindow() };
    if !front.is_invalid() && pid(front) != ignore_pid {
        return (!is_desktop(front)).then_some(front);
    }
    let mut next = if front.is_invalid() {
        unsafe { GetTopWindow(None) }
    } else {
        unsafe { GetWindow(front, GW_HWNDNEXT) }
    };
    // Windows can be reordered while we walk, so this could go round in circles without a limit.
    for _ in 0..2000 {
        let window = next.ok()?;
        if pid(window) != ignore_pid && is_app_window(window) {
            return (!is_desktop(window)).then_some(window);
        }
        next = unsafe { GetWindow(window, GW_HWNDNEXT) };
    }
    None
}

fn pid(window: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    pid
}

/// True for windows a user would call a window, and not for tooltips, bars and hidden helpers.
fn is_app_window(window: HWND) -> bool {
    let style = WINDOW_EX_STYLE(unsafe { GetWindowLongW(window, GWL_EXSTYLE) } as u32);
    let helper = style.contains(WS_EX_TOOLWINDOW) || style.contains(WS_EX_NOACTIVATE);
    visible_area(window).is_some() && !helper || is_desktop(window)
}

fn is_desktop(window: HWND) -> bool {
    let mut name = [0u16; 16];
    let length = unsafe { GetClassNameW(window, &mut name) }.max(0) as usize;
    matches!(String::from_utf16_lossy(&name[..length]).as_str(), "Progman" | "WorkerW")
}

/// The part of a window that can be seen, without the invisible border for resizing.
fn visible_area(window: HWND) -> Option<Area> {
    unsafe {
        if !IsWindowVisible(window).as_bool() || IsIconic(window).as_bool() {
            return None;
        }
        // Apps from the Store keep windows around that are "visible" but never drawn.
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&raw mut cloaked).cast(), size_of::<u32>() as u32);
        let mut frame = RECT::default();
        let size = size_of::<RECT>() as u32;
        if DwmGetWindowAttribute(window, DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut frame).cast(), size).is_err() {
            GetWindowRect(window, &mut frame).ok()?;
        }
        let area = screens::area(&frame);
        (cloaked == 0 && !area.is_empty()).then_some(area)
    }
}
