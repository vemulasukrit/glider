//! Which window has the keyboard. Brings one forward when there is no other way, and
//! keeps the user's window in front when another one jumps forward by itself.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use glider_core::{Blocked, Outcome, Stop};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::act::{Tried, nap};
use crate::crew::Crew;
use crate::desktop::{Desk, Front, is_minimized, is_on_screen, is_window, main_window_of, popups_of};
use crate::input::{Event, send, user_was_here_since, users_last_touch};
use crate::win::{Handle, hwnd, owner, title};

pub fn foreground() -> Handle {
    unsafe { GetForegroundWindow() }.0 as Handle
}

/// True if keys go to this window, or to a dialog or menu that belongs to it.
pub fn has_keyboard(window: Handle) -> bool {
    let front = foreground();
    front != 0 && (front == window || main_window_of(front) == window)
}

/// Windows only lets the program that was used last bring a window forward. Anybody
/// else would make the taskbar flash.
fn put_in_front(window: Handle) {
    let _ = send(&[Event::Nudge]);
    let _ = unsafe { SetForegroundWindow(hwnd(window)) };
}

/// Brings a window forward without making it flash. The error is ready for the model.
pub fn bring_forward(window: Handle, desk: &Desk, crew: &Crew, stop: &Stop) -> Tried<()> {
    if has_keyboard(window) && !is_minimized(window) {
        return Ok(());
    }
    if !is_window(window) {
        return Err(Outcome::blocked(Blocked::Gone, "that window is closed"));
    }
    wait_for_our_own_typing(desk, stop)?;
    if is_minimized(window) {
        let _ = unsafe { ShowWindowAsync(hwnd(window), SW_RESTORE) };
    }
    for attempt in [ask_windows, ask_through_the_front_program] {
        // A program in trouble can block the thread that asks.
        let _ = crew.ask(Duration::from_millis(700), Some(stop), move || attempt(window));
        for _ in 0..14 {
            if has_keyboard(window) && !is_minimized(window) {
                return Ok(());
            }
            nap(15, stop)?;
        }
    }
    Err(Outcome::failed(format!("Windows did not let \"{}\" come to the front; the user has to click on it", title(window))))
}

/// The user may be in the middle of a word to Glider itself. Taking the keyboard away
/// then would lose letters.
fn wait_for_our_own_typing(desk: &Desk, stop: &Stop) -> Tried<()> {
    const PAUSE: Duration = Duration::from_millis(600);
    const LONGEST: Duration = Duration::from_secs(4);
    let until = Instant::now() + LONGEST;
    let types = || users_last_touch().is_some_and(|age| age < PAUSE);
    while foreground() != 0 && desk.is_ours(foreground()) && types() && Instant::now() < until {
        nap(20, stop)?;
    }
    Ok(())
}

/// The dialog a program has open gets the keyboard, not the window behind it.
fn answering_part(window: Handle) -> Handle {
    let popup = unsafe { GetLastActivePopup(hwnd(window)) }.0 as Handle;
    if popup != 0 && is_on_screen(popup) { popup } else { window }
}

fn ask_windows(window: Handle) {
    put_in_front(answering_part(window));
}

/// Windows trusts the thread that has the keyboard now, so for a moment this thread
/// joins it.
fn ask_through_the_front_program(window: Handle) {
    let front = foreground();
    if front == 0 || unsafe { IsHungAppWindow(hwnd(front)) }.as_bool() {
        return;
    }
    let (_, its_thread) = owner(front);
    unsafe {
        let mut none = MSG::default();
        // Only a thread with a message queue can join another one. Looking for a message makes one.
        let _ = PeekMessageW(&mut none, None, 0, 0, PM_NOREMOVE);
        let me = GetCurrentThreadId();
        let joined = AttachThreadInput(me, its_thread, true).as_bool();
        let target = hwnd(answering_part(window));
        let _ = BringWindowToTop(target);
        let _ = SetForegroundWindow(target);
        if joined {
            let _ = AttachThreadInput(me, its_thread, false);
        }
    }
}

/// Some programs bring themselves forward when one of their controls is used, and at
/// times Glider has to bring one forward. The user may be working in another window all
/// the while, so that one goes back to the front.
#[derive(Default)]
pub struct KeepFront {
    /// Counts up to end older watches.
    turn: Arc<AtomicU64>,
    displaced: Mutex<Option<Displaced>>,
}

/// The user's window, and the one that Glider put in front of it.
#[derive(Clone, Copy)]
struct Displaced {
    users: Handle,
    by: Handle,
}

impl KeepFront {
    /// Watches for a moment whether `window` puts itself in front of `users`, the window
    /// that had the keyboard before. It may stay there for as long as `allowed`, because
    /// a menu that is just opening would close again if its window lost the keyboard.
    pub fn watch(&self, window: Handle, users: Handle, allowed: Duration) {
        const LONG_ENOUGH: Duration = Duration::from_millis(1200);
        if users == 0 || users == window || !is_window(users) {
            return;
        }
        let current = self.turn.clone();
        let mine = current.fetch_add(1, Ordering::Relaxed) + 1;
        let watching = move || {
            let started = Instant::now();
            let mut in_front_since: Option<Instant> = None;
            while started.elapsed() < LONG_ENOUGH && current.load(Ordering::Relaxed) == mine {
                if foreground() == users || !has_keyboard(window) {
                    in_front_since = None;
                } else if in_front_since.get_or_insert_with(Instant::now).elapsed() >= allowed {
                    if has_menu_open(window) {
                        return;
                    }
                    put_in_front(users);
                }
                std::thread::sleep(Duration::from_millis(15));
                if user_was_here_since(started) {
                    // Perhaps the user went to that window on purpose.
                    return;
                }
            }
        };
        let _ = std::thread::Builder::new().name("glider-hands-front".into()).spawn(watching);
    }

    /// Ends watching, because the next action may want that window in front.
    pub fn end(&self) {
        self.turn.fetch_add(1, Ordering::Relaxed);
    }

    /// Notes that Glider itself put `by` in front of the user's window.
    pub fn took_the_place_of(&self, users: Handle, by: Handle) {
        let mut displaced = self.displaced.lock().unwrap_or_else(PoisonError::into_inner);
        // The first one is the user's. Any later one was only in front because of Glider.
        if displaced.is_none() && users != 0 && users != by {
            *displaced = Some(Displaced { users, by });
        }
    }

    /// Forgets about it, because the user wants the new window in front.
    pub fn stays(&self) {
        *self.displaced.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// Puts the user's window back in front. A menu that just opened would close again
    /// without the keyboard, so then this waits for the next action to be over.
    pub fn give_back(&self) {
        const A_MENU_OPENS: Duration = Duration::from_millis(200);
        let Some(Displaced { users, by }) = *self.displaced.lock().unwrap_or_else(PoisonError::into_inner) else { return };
        if has_keyboard(by) && is_window(users) {
            let until = Instant::now() + A_MENU_OPENS;
            while Instant::now() < until {
                if has_menu_open(by) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            put_in_front(users);
        }
        self.stays();
    }
}

fn has_menu_open(window: Handle) -> bool {
    let (pid, thread) = owner(window);
    let mut state = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    let known = unsafe { GetGUIThreadInfo(thread, &mut state) }.is_ok();
    let in_menu = known && (state.flags.contains(GUI_INMENUMODE) || state.flags.contains(GUI_POPUPMENUMODE));
    in_menu || !popups_of(window, pid).is_empty()
}

/// The window Glider works in. It can be one behind the user's: keys then have to go
/// there and not to whatever the user looks at.
#[derive(Default)]
pub struct Workplace(Mutex<Option<Worked>>);

#[derive(Clone, Copy)]
struct Worked {
    window: Handle,
    /// What the user had in front at that time.
    front: Handle,
    when: Instant,
}

impl Workplace {
    pub fn note(&self, window: Handle, desk: &Desk) {
        let worked = Worked { window, front: handle_of(&desk.front()), when: Instant::now() };
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(worked);
    }

    /// The window is closed or put away, so nobody works there any more.
    pub fn forget(&self, window: Handle) {
        let mut worked = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if worked.is_some_and(|w| w.window == window) {
            *worked = None;
        }
    }

    /// Where keys without a target belong.
    pub fn now(&self, desk: &Desk) -> Front {
        let front = desk.front();
        let worked = *self.0.lock().unwrap_or_else(PoisonError::into_inner);
        match worked {
            Some(w) if is_window(w.window) && w.keeps_the_keys_from(handle_of(&front), user_was_here_since(w.when)) => {
                Front::Window(crate::desktop::info(w.window))
            }
            _ => front,
        }
    }
}

impl Worked {
    /// Something that came to the front by itself, like a dialog, gets the keys. The
    /// window the user went to meanwhile does not: what was meant for Glider's window
    /// must not end up in the user's.
    fn keeps_the_keys_from(&self, front: Handle, user_did_something: bool) -> bool {
        const FORGOTTEN: Duration = Duration::from_secs(180);
        let is_its_own = front == self.window || (front > 0 && main_window_of(front) == self.window);
        !is_its_own && self.when.elapsed() < FORGOTTEN && (front == self.front || user_did_something)
    }
}

fn handle_of(front: &Front) -> Handle {
    match front {
        Front::Window(w) => w.hwnd,
        Front::Hidden => -1,
        Front::Desktop => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_stay_with_the_window_glider_works_in() {
        // None of these windows exist, so each one stands for itself.
        let (glider, users, other) = (0x7FFF_0010, 0x7FFF_0020, 0x7FFF_0030);
        let worked = Worked { window: glider, front: users, when: Instant::now() };
        assert!(worked.keeps_the_keys_from(users, false), "the user looks at something else all the while");
        assert!(worked.keeps_the_keys_from(other, true), "the user went on to another window");
        assert!(!worked.keeps_the_keys_from(other, false), "another window opened by itself");
        assert!(!worked.keeps_the_keys_from(glider, true));
        // Time only goes back to when the PC was started.
        if let Some(long_ago) = Instant::now().checked_sub(Duration::from_secs(600)) {
            assert!(!Worked { when: long_ago, ..worked }.keeps_the_keys_from(users, false));
        }
    }
}
