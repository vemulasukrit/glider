//! The few things the brain asks Windows itself: the time, and what the user's own hands do.
//! Tests bring pretend ones.

use std::sync::Arc;

use glider_core::Point;
use windows::Win32::Foundation::{POINT, SYSTEMTIME};
use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime, GetTickCount};
use windows::Win32::System::Time::SystemTimeToTzSpecificLocalTime;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, GetLastInputInfo, LASTINPUTINFO, VK_LBUTTON};
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

/// The time on the user's clock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Local {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    /// 0 = Sunday.
    pub weekday: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
}

impl Local {
    /// "Thursday 24 December 2026, 18:05"
    pub fn text(&self) -> String {
        const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
        const MONTHS: [&str; 12] =
            ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
        let day = DAYS.get(usize::from(self.weekday)).unwrap_or(&"");
        let month = MONTHS.get(usize::from(self.month).wrapping_sub(1)).unwrap_or(&"");
        format!("{day} {} {month} {}, {}", self.day, self.year, self.time())
    }

    pub fn time(&self) -> String {
        format!("{}:{:02}", self.hour, self.minute)
    }

    /// Seconds from now until the clock shows this the next time.
    pub fn until(&self, hour: u8, minute: u8) -> u64 {
        const DAY: u64 = 24 * 3600;
        let now = u64::from(self.hour) * 3600 + u64::from(self.minute) * 60 + u64::from(self.second);
        let then = u64::from(hour) * 3600 + u64::from(minute) * 60;
        (then + DAY - now) % DAY
    }
}

#[derive(Clone)]
pub struct Senses {
    pub local: Arc<dyn Fn() -> Local + Send + Sync>,
    /// The world's time.
    pub utc: Arc<dyn Fn() -> Local + Send + Sync>,
    /// What the user's clock shows at a moment of the world's time, also in summer.
    pub home: Arc<dyn Fn(&Local) -> Local + Send + Sync>,
    /// Where the left mouse button is held down right now.
    pub pressed: Arc<dyn Fn() -> Option<Point> + Send + Sync>,
    /// Where the mouse is right now.
    pub mouse: Arc<dyn Fn() -> Option<Point> + Send + Sync>,
    /// Milliseconds since the user last touched mouse or keyboard.
    pub quiet_ms: Arc<dyn Fn() -> u32 + Send + Sync>,
}

impl Senses {
    pub fn of_this_pc() -> Senses {
        Senses { local: Arc::new(local), utc: Arc::new(utc), home: Arc::new(home), pressed: Arc::new(pressed), mouse: Arc::new(mouse), quiet_ms: Arc::new(quiet_ms) }
    }
}

fn local() -> Local {
    // SAFETY: no arguments, always succeeds.
    of_windows(&unsafe { GetLocalTime() })
}

fn utc() -> Local {
    // SAFETY: no arguments, always succeeds.
    of_windows(&unsafe { GetSystemTime() })
}

fn home(utc: &Local) -> Local {
    let world = SYSTEMTIME { wYear: utc.year, wMonth: utc.month, wDay: utc.day, wDayOfWeek: utc.weekday, wHour: utc.hour, wMinute: utc.minute, wSecond: utc.second, wMilliseconds: 0 };
    let mut here = SYSTEMTIME::default();
    // SAFETY: reads one variable of ours and writes to the other. None = the zone that Windows is set to.
    match unsafe { SystemTimeToTzSpecificLocalTime(None, &world, &mut here) } {
        Ok(()) => of_windows(&here),
        Err(_) => *utc,
    }
}

fn of_windows(t: &SYSTEMTIME) -> Local {
    Local { year: t.wYear, month: t.wMonth, day: t.wDay, weekday: t.wDayOfWeek, hour: t.wHour, minute: t.wMinute, second: t.wSecond }
}

fn pressed() -> Option<Point> {
    // SAFETY: reads the state of one button. The highest bit says that it is down.
    if unsafe { GetAsyncKeyState(VK_LBUTTON.0.into()) } >= 0 {
        return None;
    }
    mouse()
}

fn mouse() -> Option<Point> {
    let mut at = POINT::default();
    // SAFETY: writes to our own variable.
    unsafe { GetCursorPos(&mut at) }.ok()?;
    Some(Point::new(at.x, at.y))
}

fn quiet_ms() -> u32 {
    let mut info = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    // SAFETY: writes to our own variable, whose size it was told.
    if !unsafe { GetLastInputInfo(&mut info) }.as_bool() {
        return u32::MAX;
    }
    // SAFETY: no arguments. Both count since Windows started and start again at 0 together.
    unsafe { GetTickCount() }.wrapping_sub(info.dwTime)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_said_and_counted() {
        let now = Local { year: 2026, month: 12, day: 24, weekday: 4, hour: 18, minute: 5, second: 30 };
        assert_eq!(now.text(), "Thursday 24 December 2026, 18:05");
        assert_eq!(now.until(18, 6), 30);
        assert_eq!(now.until(18, 5), 24 * 3600 - 30);
        assert_eq!(now.until(0, 0), 5 * 3600 + 54 * 60 + 30);
    }
}
