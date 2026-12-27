//! Carries out one action after the other, and ends early when told to stop.

use std::sync::TryLockError;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use glider_core::{Act, Blocked, How, Outcome, Stop};

use crate::DeskHands;
use crate::crew::TICK;
use crate::keys::parse_held;
use crate::press::Click;
use crate::win::{RealPixels, secure_screen};

/// What came of trying something. The error side is final: it ends the action.
pub type Tried<T = Outcome> = Result<T, Outcome>;

impl DeskHands {
    /// Runs one action when no other one is running. Two at once would type into each
    /// other's windows.
    pub(crate) fn alone(&self, stop: &Stop, action: impl FnOnce() -> Tried) -> Outcome {
        let _pixels = RealPixels::enter();
        let _turn = loop {
            match self.busy.try_lock() {
                Ok(turn) => break turn,
                Err(TryLockError::Poisoned(turn)) => break turn.into_inner(),
                Err(TryLockError::WouldBlock) => {
                    if let Err(stopped) = nap(10, stop) {
                        return stopped;
                    }
                }
            }
        };
        if stop.is_cancelled() {
            return stopped();
        }
        if secure_screen() {
            let note = "the lock screen or a question from Windows itself is open; only the user can go on from there";
            return Outcome::blocked(Blocked::SecureScreen, note);
        }
        action().unwrap_or_else(|end| end)
    }

    pub(crate) fn carry_out(&self, act: &Act, stop: &Stop) -> Tried {
        self.front.end();
        let done = self.do_it(act, stop);
        // Hovering only makes sense together with the next action.
        let goes_on = matches!(act, Act::Hover { .. } | Act::Wait { .. }) && done.is_ok();
        if !goes_on && !self.pointer.holds_button() {
            self.pointer.give_back();
            self.front.give_back();
        }
        done
    }

    fn do_it(&self, act: &Act, stop: &Stop) -> Tried {
        const MOST_CLICKS: u8 = 20;
        let fits_a_drag = matches!(act, Act::Hover { .. } | Act::Mouse { .. } | Act::Wait { .. });
        if self.pointer.holds_button() && !fits_a_drag {
            return Err(Outcome::failed("the mouse button is still down from before; release it first"));
        }
        match act {
            Act::Press { on, button, times, hold } => {
                let held = parse_held(hold).map_err(Outcome::failed)?;
                self.press(*on, &Click { button: *button, times: (*times).clamp(1, MOST_CLICKS), held }, stop)
            }
            Act::Hover { on } => self.hover(*on, stop),
            Act::Drag { path, hold } => self.drag(path, hold, stop),
            Act::Mouse { down, on } => self.mouse_button(*down, *on, stop),
            Act::Scroll { on, down, right } => self.scroll(*on, *down, *right, stop),
            Act::Type { text, on, replace, enter } => self.type_text(text, *on, *replace, *enter, stop),
            Act::Keys { combo, times } => self.press_keys(combo, *times, stop),
            Act::Hold { combo, ms } => self.hold_keys(combo, *ms, stop),
            Act::Choose { on, option } => self.choose(*on, option, stop),
            Act::Toggle { on, to } => self.toggle(*on, *to, stop),
            Act::Wait { ms } => wait(*ms, stop),
        }
    }
}

fn wait(ms: u32, stop: &Stop) -> Tried {
    const LONGEST_MS: u32 = 60_000;
    let ms = ms.min(LONGEST_MS);
    nap(ms.into(), stop)?;
    Ok(Outcome::done(format!("waited {:.1} seconds", f64::from(ms) / 1000.0), How::Direct))
}

pub fn stopped() -> Outcome {
    Outcome::blocked(Blocked::Stopped, "stopped")
}

/// Waits, unless told to stop.
pub fn nap(ms: u64, stop: &Stop) -> Tried<()> {
    let until = Instant::now() + Duration::from_millis(ms);
    loop {
        if stop.is_cancelled() {
            return Err(stopped());
        }
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(());
        }
        std::thread::sleep(left.min(TICK));
    }
}

/// Waits for an answer from another thread. `None` if there is none in time, or never
/// will be.
pub fn wait_for<T>(answer: &Receiver<T>, limit: Duration, stop: &Stop) -> Tried<Option<T>> {
    let until = Instant::now() + limit;
    loop {
        match answer.recv_timeout(TICK) {
            Ok(value) => return Ok(Some(value)),
            Err(RecvTimeoutError::Disconnected) => return Ok(None),
            Err(RecvTimeoutError::Timeout) if stop.is_cancelled() => return Err(stopped()),
            Err(RecvTimeoutError::Timeout) if Instant::now() >= until => return Ok(None),
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waiting_ends_in_time_and_at_once_when_stopped() {
        let stop = Stop::new();
        let started = Instant::now();
        assert!(nap(40, &stop).is_ok() && started.elapsed() >= Duration::from_millis(40));
        let later = stop.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            later.cancel();
        });
        let started = Instant::now();
        assert_eq!(wait(30_000, &stop), Err(stopped()));
        assert!(started.elapsed() < Duration::from_secs(15), "it did not wait to the end");
    }

    #[test]
    fn an_answer_that_never_comes_is_not_waited_for() {
        let (tell, answer) = std::sync::mpsc::channel::<u8>();
        drop(tell);
        let started = Instant::now();
        assert_eq!(wait_for(&answer, Duration::from_secs(30), &Stop::new()), Ok(None));
        assert!(started.elapsed() < Duration::from_secs(15));
    }
}
