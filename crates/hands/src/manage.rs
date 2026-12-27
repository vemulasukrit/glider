//! Moving whole windows about: to the front, away, into half of the screen, closed.

use std::time::{Duration, Instant};

use glider_core::{Area, How, Outcome, Stop, WindowInfo, WindowOp};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::DeskHands;
use crate::act::{Tried, nap};
use crate::coords::{area_of, half, with_hidden_border};
use crate::desktop::{is_minimized, is_window, outer_area, visible_area};
use crate::flatten::shorten;
use crate::front::has_keyboard;
use crate::win::{Handle, hwnd, title};

/// Longest a window may take to move, grow or shrink. Animations run a third of a second.
const MOVING: Duration = Duration::from_millis(1200);
/// Longest a window may take to close. Some save things first.
const CLOSING: Duration = Duration::from_millis(2500);

impl DeskHands {
    pub(crate) fn manage(&self, name: &str, what: WindowOp, stop: &Stop) -> Tried {
        let window = self.desk.find(name).map_err(Outcome::failed)?;
        let words = format!("\"{}\"", shorten(&window.title, 60));
        self.front.end();
        if what != WindowOp::Focus {
            // Windows lets everybody bring an administrator's window forward, but no more.
            self.may_touch(window.hwnd)?;
        }
        let note = match what {
            WindowOp::Focus => {
                self.show_window(window.hwnd, stop)?;
                format!("{words} is in front now")
            }
            WindowOp::Minimize => self.minimize(&window, &words, stop)?,
            WindowOp::Maximize => {
                self.resize(window.hwnd, SW_MAXIMIZE, stop, is_maximized)?;
                format!("{words} fills the screen now")
            }
            WindowOp::Restore if is_minimized(window.hwnd) => {
                self.unminimize(window.hwnd, stop)?;
                format!("{words} shows again, as big as before")
            }
            WindowOp::Restore if is_maximized(window.hwnd) => {
                self.unmaximize(window.hwnd, stop)?;
                format!("{words} has its normal size again")
            }
            WindowOp::Restore => format!("{words} has its normal size already"),
            WindowOp::Close => close(window.hwnd, &words, stop)?,
            WindowOp::LeftHalf | WindowOp::RightHalf => {
                let note = self.put_in_half(window.hwnd, &words, what == WindowOp::LeftHalf, stop)?;
                self.show_window(window.hwnd, stop)?;
                note
            }
        };
        if matches!(what, WindowOp::Close | WindowOp::Minimize) {
            self.workplace.forget(window.hwnd);
        } else {
            self.workplace.note(window.hwnd, &self.desk);
        }
        Ok(Outcome::done(note, How::Direct))
    }

    /// Brings a window to the front because the user wants it there, so it stays.
    pub(crate) fn show_window(&self, window: Handle, stop: &Stop) -> Tried<()> {
        self.bring_forward(window, stop)?;
        self.front.stays();
        Ok(())
    }

    fn resize(&self, window: Handle, how: SHOW_WINDOW_CMD, stop: &Stop, done: fn(Handle) -> bool) -> Tried<()> {
        let _ = unsafe { ShowWindowAsync(hwnd(window), how) };
        if !wait_until(MOVING, stop, || done(window))? {
            return Err(refuses(window));
        }
        settle(window, stop)
    }

    /// A window that filled the screen before it was minimized fills it again after this.
    fn unminimize(&self, window: Handle, stop: &Stop) -> Tried<()> {
        self.resize(window, SW_RESTORE, stop, |w| !is_minimized(w))
    }

    fn unmaximize(&self, window: Handle, stop: &Stop) -> Tried<()> {
        self.resize(window, SW_RESTORE, stop, |w| !is_maximized(w))
    }

    fn minimize(&self, window: &WindowInfo, words: &str, stop: &Stop) -> Tried<String> {
        // The gentle kind does not pull another window forward. Only for the window in
        // front that is wanted, or the keyboard would stay in something nobody sees.
        let how = if has_keyboard(window.hwnd) { SW_MINIMIZE } else { SW_SHOWMINNOACTIVE };
        self.resize(window.hwnd, how, stop, is_minimized)?;
        Ok(format!("{words} is minimized now"))
    }

    fn put_in_half(&self, window: Handle, words: &str, left: bool, stop: &Stop) -> Tried<String> {
        if is_minimized(window) {
            self.unminimize(window, stop)?;
        }
        if is_maximized(window) {
            self.unmaximize(window, stop)?;
        }
        let screen = free_part_of_screen(window).ok_or_else(|| refuses(window))?;
        let wanted = half(screen, left);
        // Twice, because a window that comes from a screen with another scaling changes
        // its borders on the way.
        for _ in 0..2 {
            place(window, with_hidden_border(wanted, outer_area(window), visible_area(window)));
            if wait_until(MOVING / 2, stop, || is_close(visible_area(window), wanted))? {
                break;
            }
        }
        let side = if left { "left" } else { "right" };
        let now = visible_area(window);
        Ok(if is_close(now, wanted) {
            format!("{words} fills the {side} half of the screen now")
        } else {
            format!("{words} is on the {side} side now, but does not get smaller than {} by {} pixels", now.w, now.h)
        })
    }
}

/// Waits until a window stands still. Windows knows its new state before its new place.
fn settle(window: Handle, stop: &Stop) -> Tried<()> {
    const A_LOOK: u64 = 40;
    let until = Instant::now() + MOVING / 2;
    let mut before = visible_area(window);
    loop {
        nap(A_LOOK, stop)?;
        let now = visible_area(window);
        if now == before || Instant::now() >= until {
            return Ok(());
        }
        before = now;
    }
}

fn is_maximized(window: Handle) -> bool {
    unsafe { IsZoomed(hwnd(window)) }.as_bool()
}

/// Without waiting for the program: one that hangs would take Glider with it.
fn place(window: Handle, at: Area) {
    let _ = unsafe { SetWindowPos(hwnd(window), None, at.x, at.y, at.w, at.h, SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS) };
}

fn is_close(a: Area, b: Area) -> bool {
    const A_LITTLE: i32 = 12;
    [(a.x, b.x), (a.y, b.y), (a.right(), b.right()), (a.bottom(), b.bottom())].iter().all(|(a, b)| (a - b).abs() <= A_LITTLE)
}

/// The screen a window is on, without the taskbar.
fn free_part_of_screen(window: Handle) -> Option<Area> {
    let mut about = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let found = unsafe { GetMonitorInfoW(MonitorFromWindow(hwnd(window), MONITOR_DEFAULTTONEAREST), &mut about) };
    found.as_bool().then(|| area_of(about.rcWork)).filter(|a| !a.is_empty())
}

/// Asks a window to close, the way its own X button does.
fn close(window: Handle, words: &str, stop: &Stop) -> Tried<String> {
    unsafe { PostMessageW(Some(hwnd(window)), WM_CLOSE, WPARAM(0), LPARAM(0)) }.map_err(|_| refuses(window))?;
    let gone = || !is_window(window) || !unsafe { IsWindowVisible(hwnd(window)) }.as_bool();
    let asks = || question_of(window).is_some();
    wait_until(CLOSING, stop, || gone() || asks())?;
    if gone() {
        return Ok(format!("{words} is closed"));
    }
    Err(Outcome::failed(match question_of(window) {
        Some(question) if question != window && !title(question).is_empty() => {
            format!("{words} asks something before it closes, in \"{}\"; read that window and answer it", shorten(&title(question), 60))
        }
        Some(_) => format!("{words} asks something before it closes; read it and answer"),
        None => format!("{words} is still open; it may be saving, or asking something inside its window"),
    }))
}

/// The dialog a window waits for, if it is switched off meanwhile.
fn question_of(window: Handle) -> Option<Handle> {
    if !is_window(window) || unsafe { IsWindowEnabled(hwnd(window)) }.as_bool() {
        return None;
    }
    let popup = unsafe { GetLastActivePopup(hwnd(window)) }.0 as Handle;
    Some(if popup != 0 { popup } else { window })
}

fn refuses(window: Handle) -> Outcome {
    let name = shorten(&title(window), 60);
    if unsafe { IsHungAppWindow(hwnd(window)) }.as_bool() {
        return Outcome::failed(format!("\"{name}\" is not responding right now"));
    }
    Outcome::failed(format!("\"{name}\" does not allow that"))
}

/// Looks again and again until something is true, or it takes too long.
fn wait_until(limit: Duration, stop: &Stop, is_true: impl Fn() -> bool) -> Tried<bool> {
    let until = Instant::now() + limit;
    while !is_true() {
        if Instant::now() >= until {
            return Ok(false);
        }
        nap(20, stop)?;
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_may_miss_its_place_by_a_little() {
        let wanted = Area::new(0, 0, 960, 1040);
        assert!(is_close(Area::new(4, 0, 950, 1038), wanted));
        assert!(!is_close(Area::new(0, 0, 1100, 1040), wanted), "a window with a smallest size");
        assert!(!is_close(Area::new(-1920, 0, 960, 1040), wanted), "on another screen");
    }

    #[test]
    fn waiting_ends_in_time_and_on_stop() {
        let started = Instant::now();
        assert_eq!(wait_until(Duration::from_millis(50), &Stop::new(), || false), Ok(false));
        assert_eq!(wait_until(Duration::from_secs(30), &Stop::new(), || true), Ok(true));
        let stop = Stop::new();
        stop.cancel();
        assert!(wait_until(Duration::from_secs(30), &stop, || false).is_err());
        assert!(started.elapsed() < Duration::from_secs(15));
    }

    #[test]
    fn a_window_that_is_gone_asks_nothing() {
        assert_eq!(question_of(0), None);
        assert!(free_part_of_screen(0).is_some(), "Windows names the main screen for a window that does not exist");
    }
}
