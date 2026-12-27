//! Real mouse and keyboard events, for when nothing quieter works.
//!
//! What to send is written down first as a plain list, which can be tested without
//! moving anything. There is one single door to Windows, `send`. It tags every event,
//! refuses while another desktop has the keyboard, and never leaves a key stuck.

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use glider_core::{Area, Button, Outcome, Point, Stop};
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER, GetLastError, POINT};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_SWAPBUTTON, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};

use crate::OUR_TAG;
use crate::act::{Tried, nap};
use crate::coords::{absolute, from_win};
use crate::keys::{Chord, Key};
use crate::win::{Handle, input_is_ours, owner};

/// One turn of a mouse wheel in Windows' own unit.
pub const WHEEL_CLICK: i32 = 120;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    KeyDown(u16),
    KeyUp(u16),
    /// One 16-bit piece of text, the same in every keyboard layout.
    LetterDown(u16),
    LetterUp(u16),
    Go(Point),
    ButtonDown(Button),
    ButtonUp(Button),
    /// Wheel clicks, positive for down and for right.
    WheelDown(i32),
    WheelRight(i32),
    /// Moves the pointer by nothing. Afterwards Windows takes Glider for the program
    /// that was used last, which is what it lets bring windows forward.
    Nudge,
}

/// What the events mean on this PC right now.
struct Setting {
    desktop: Area,
    swapped: bool,
    layout: HKL,
}

impl Setting {
    fn now() -> Setting {
        Setting {
            desktop: all_screens(),
            swapped: unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0,
            layout: layout_of(unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() }.0 as Handle),
        }
    }

    fn raw(&self, event: Event) -> INPUT {
        match event {
            Event::KeyDown(code) => self.key(code, KEYBD_EVENT_FLAGS(0)),
            Event::KeyUp(code) => self.key(code, KEYEVENTF_KEYUP),
            Event::LetterDown(unit) => keyboard(VIRTUAL_KEY(0), unit, KEYEVENTF_UNICODE),
            Event::LetterUp(unit) => keyboard(VIRTUAL_KEY(0), unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP),
            Event::Go(to) => {
                let (dx, dy) = absolute(to, self.desktop);
                mouse(MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK, dx, dy, 0)
            }
            Event::ButtonDown(button) => mouse(self.switch(button).0, 0, 0, 0),
            Event::ButtonUp(button) => mouse(self.switch(button).1, 0, 0, 0),
            Event::WheelDown(clicks) => mouse(MOUSEEVENTF_WHEEL, 0, 0, -clicks * WHEEL_CLICK),
            Event::WheelRight(clicks) => mouse(MOUSEEVENTF_HWHEEL, 0, 0, clicks * WHEEL_CLICK),
            Event::Nudge => mouse(MOUSEEVENTF_MOVE, 0, 0, 0),
        }
    }

    fn key(&self, code: u16, up: KEYBD_EVENT_FLAGS) -> INPUT {
        let place = unsafe { MapVirtualKeyExW(u32::from(code), MAPVK_VK_TO_VSC, Some(self.layout)) } as u16;
        let extended = if is_extended(code) { KEYEVENTF_EXTENDEDKEY } else { KEYBD_EVENT_FLAGS(0) };
        keyboard(VIRTUAL_KEY(code), place, up | extended)
    }

    /// Windows wants to hear which button of the mouse goes down, not which click comes
    /// out. For people who swapped their buttons those are two different things.
    fn switch(&self, button: Button) -> (MOUSE_EVENT_FLAGS, MOUSE_EVENT_FLAGS) {
        match button {
            Button::Middle => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
            _ if (button == Button::Left) != self.swapped => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
            _ => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
        }
    }
}

fn keyboard(key: VIRTUAL_KEY, place: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    let ki = KEYBDINPUT { wVk: key, wScan: place, dwFlags: flags, time: 0, dwExtraInfo: OUR_TAG };
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki } }
}

fn mouse(flags: MOUSE_EVENT_FLAGS, dx: i32, dy: i32, data: i32) -> INPUT {
    let mi = MOUSEINPUT { dx, dy, mouseData: data as u32, dwFlags: flags, time: 0, dwExtraInfo: OUR_TAG };
    INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi } }
}

/// Keys that exist twice on a keyboard. Without this flag Windows would take the arrow
/// keys for the ones on the number pad.
pub fn is_extended(code: u16) -> bool {
    const TWICE: [VIRTUAL_KEY; 18] = [
        VK_INSERT, VK_DELETE, VK_HOME, VK_END, VK_PRIOR, VK_NEXT, VK_UP, VK_DOWN, VK_LEFT, VK_RIGHT, VK_RCONTROL, VK_RMENU, VK_LWIN,
        VK_RWIN, VK_APPS, VK_DIVIDE, VK_NUMLOCK, VK_SNAPSHOT,
    ];
    TWICE.iter().any(|k| k.0 == code) || (VK_BROWSER_BACK.0..=VK_LAUNCH_APP2.0).contains(&code)
}

/// Plays the events in one go, so that nothing of the user's gets in between.
/// The error is written for the model.
pub fn send(events: &[Event]) -> Result<(), String> {
    if events.is_empty() {
        return Ok(());
    }
    if !input_is_ours() {
        return Err("mouse and keyboard belong to another Windows desktop right now".into());
    }
    let setting = Setting::now();
    let play = |events: &[Event]| {
        let raw: Vec<INPUT> = events.iter().map(|&e| setting.raw(e)).collect();
        unsafe { SendInput(&raw, size_of::<INPUT>() as i32) as usize }
    };
    let played = play(events);
    note_our_touch();
    if played >= events.len() {
        return Ok(());
    }
    let trouble = unsafe { GetLastError() };
    let_go(still_down(&events[..played]));
    Err(match trouble {
        // Seen while some full screen games run.
        ERROR_INVALID_PARAMETER => "a running game keeps other programs away from mouse and keyboard".into(),
        ERROR_ACCESS_DENIED => "Windows does not let Glider use mouse and keyboard right now".into(),
        other => format!("Windows did not accept mouse or keyboard input (error {})", other.0),
    })
}

/// Lets go of keys and buttons. If the lock screen came up in the meantime, Windows takes
/// nothing from us, so then this happens as soon as it is gone. Nothing may stay stuck.
pub fn let_go(events: Vec<Event>) {
    const LONGEST: Duration = Duration::from_secs(3600);
    if events.is_empty() || send(&events).is_ok() {
        return;
    }
    let until = Instant::now() + LONGEST;
    let later = move || {
        while Instant::now() < until && send(&events).is_err() {
            std::thread::sleep(Duration::from_millis(250));
        }
    };
    let _ = std::thread::Builder::new().name("glider-hands-release".into()).spawn(later);
}

/// The events that let go of everything these events leave pressed, last one first.
pub fn still_down(events: &[Event]) -> Vec<Event> {
    let mut down: Vec<Event> = Vec::new();
    for &event in events {
        let up = match event {
            Event::KeyDown(code) => Event::KeyUp(code),
            Event::LetterDown(unit) => Event::LetterUp(unit),
            Event::ButtonDown(button) => Event::ButtonUp(button),
            up => {
                down.retain(|d| *d != up);
                continue;
            }
        };
        if !down.contains(&up) {
            down.push(up);
        }
    }
    down.reverse();
    down
}

/// Keeps keys or buttons down for as long as it lives, whatever happens meanwhile.
pub struct Held(Vec<Event>);

impl Held {
    pub fn keys(codes: &[u16]) -> Result<Held, String> {
        Held::press(&codes.iter().map(|&k| Event::KeyDown(k)).collect::<Vec<_>>())
    }

    pub fn press(events: &[Event]) -> Result<Held, String> {
        send(events)?;
        Ok(Held(still_down(events)))
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let_go(std::mem::take(&mut self.0));
    }
}

/// A click with the user's own pointer, which is back where it was before it is drawn again.
pub fn click(at: Point, home: Option<Point>, button: Button, times: u8, held: &[u16]) -> Vec<Event> {
    let mut events: Vec<Event> = held.iter().map(|&k| Event::KeyDown(k)).collect();
    events.push(Event::Go(at));
    for _ in 0..times.max(1) {
        events.extend([Event::ButtonDown(button), Event::ButtonUp(button)]);
    }
    events.extend(held.iter().rev().map(|&k| Event::KeyUp(k)));
    events.extend(home.map(Event::Go));
    events
}

/// Text as key events that mean the same in every keyboard layout.
pub fn write(text: &str) -> Vec<Event> {
    text.encode_utf16().flat_map(|unit| [Event::LetterDown(unit), Event::LetterUp(unit)]).collect()
}

/// One key combination: held keys down, the key, held keys up.
/// The error is written for the model.
pub fn strike(chord: &Chord, layout: HKL) -> Result<Vec<Event>, String> {
    let alone = chord.hold.is_empty();
    let (key, more) = match chord.key {
        None => (None, Vec::new()),
        Some(Key::Code(code)) => (Some(code), Vec::new()),
        Some(Key::Letter(c)) => match key_for(c, layout) {
            // On its own, a character that needs AltGr is safer as plain text.
            Some((code, more)) if !alone || more.len() < 2 => (Some(code), more),
            _ if alone => return Ok(write(&c.to_string())),
            _ => return Err(format!("this keyboard has no key for \"{c}\"")),
        },
    };
    let mut hold = chord.hold.clone();
    hold.extend(more.into_iter().filter(|k| !chord.hold.contains(k)));
    let mut events: Vec<Event> = hold.iter().map(|&k| Event::KeyDown(k)).collect();
    events.extend(key.into_iter().flat_map(|k| [Event::KeyDown(k), Event::KeyUp(k)]));
    events.extend(hold.iter().rev().map(|&k| Event::KeyUp(k)));
    Ok(events)
}

/// The key that makes this character, and what has to be held with it.
fn key_for(c: char, layout: HKL) -> Option<(u16, Vec<u16>)> {
    let mut units = [0u16; 2];
    let [unit] = *c.encode_utf16(&mut units) else { return None };
    let found = unsafe { VkKeyScanExW(unit, layout) };
    // A Hindi or Greek layout has no key for "s". The key is still there, though, and
    // Ctrl with it still means save.
    if found == -1 { us_key(c) } else { Some(read_scan(found)) }
}

/// Windows packs the key into the low byte and Shift, Ctrl, Alt into the high one.
fn read_scan(found: i16) -> (u16, Vec<u16>) {
    let [key, with] = found.to_le_bytes();
    let more = [(1, VK_SHIFT), (2, VK_CONTROL), (4, VK_MENU)];
    (u16::from(key), more.iter().filter(|(bit, _)| with & bit != 0).map(|(_, k)| k.0).collect())
}

/// Where a character is on a US keyboard.
fn us_key(c: char) -> Option<(u16, Vec<u16>)> {
    const SIGNS: [(char, char, VIRTUAL_KEY); 11] = [
        (';', ':', VK_OEM_1),
        ('=', '+', VK_OEM_PLUS),
        (',', '<', VK_OEM_COMMA),
        ('-', '_', VK_OEM_MINUS),
        ('.', '>', VK_OEM_PERIOD),
        ('/', '?', VK_OEM_2),
        ('`', '~', VK_OEM_3),
        ('[', '{', VK_OEM_4),
        ('\\', '|', VK_OEM_5),
        (']', '}', VK_OEM_6),
        ('\'', '"', VK_OEM_7),
    ];
    let shift = |yes: bool| if yes { vec![VK_SHIFT.0] } else { Vec::new() };
    if c.is_ascii_alphanumeric() {
        return Some((c.to_ascii_uppercase() as u16, shift(c.is_ascii_uppercase())));
    }
    if let Some(digit) = ")!@#$%^&*(".find(c) {
        return Some((u16::from(b'0') + digit as u16, shift(true)));
    }
    SIGNS.iter().find(|(plain, shifted, _)| c == *plain || c == *shifted).map(|(plain, _, key)| (key.0, shift(c != *plain)))
}

/// The keyboard layout used in a window.
pub fn layout_of(window: Handle) -> HKL {
    unsafe { GetKeyboardLayout(owner(window).1) }
}

pub fn all_screens() -> Area {
    let size = |what| unsafe { GetSystemMetrics(what) };
    Area::new(size(SM_XVIRTUALSCREEN), size(SM_YVIRTUALSCREEN), size(SM_CXVIRTUALSCREEN), size(SM_CYVIRTUALSCREEN))
}

pub fn pointer() -> Option<Point> {
    let mut at = POINT::default();
    unsafe { GetCursorPos(&mut at) }.ok().map(|()| from_win(at))
}

/// When Glider last used mouse, keyboard or pen itself, on Windows' own clock.
static OURS: AtomicU32 = AtomicU32::new(0);

pub fn note_our_touch() {
    OURS.store(unsafe { GetTickCount() }, Ordering::Relaxed);
}

/// How long ago the user last used mouse or keyboard. `None` if that was before Glider
/// last did, because Windows only remembers the last event of all.
pub fn users_last_touch() -> Option<Duration> {
    let mut last = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    if !unsafe { GetLastInputInfo(&mut last) }.as_bool() {
        return None;
    }
    let now = unsafe { GetTickCount() };
    let age = touched(last.dwTime, OURS.load(Ordering::Relaxed), now)?;
    Some(Duration::from_millis(age.into()))
}

/// The age of the last event, unless it was one of ours. Windows' clock only ticks every
/// 16 milliseconds, so events that close to ours count as ours.
fn touched(last: u32, ours: u32, now: u32) -> Option<u32> {
    const TICKS: i32 = 40;
    let after_ours = last.wrapping_sub(ours) as i32;
    (after_ours > TICKS).then(|| now.wrapping_sub(last))
}

/// True if the user did something with mouse or keyboard since then.
pub fn user_was_here_since(then: Instant) -> bool {
    users_last_touch().is_some_and(|age| age < then.elapsed())
}

fn is_down(key: VIRTUAL_KEY) -> bool {
    let state = unsafe { GetAsyncKeyState(i32::from(key.0)) };
    state < 0
}

/// Waits until the user lets go of keys and buttons that would change what ours mean:
/// a held Ctrl turns typed letters into commands.
pub fn wait_until_free(stop: &Stop) -> Tried<()> {
    const PATIENCE: Duration = Duration::from_millis(1500);
    const IN_THE_WAY: [(VIRTUAL_KEY, &str); 8] = [
        (VK_SHIFT, "Shift"),
        (VK_CONTROL, "Ctrl"),
        (VK_MENU, "Alt"),
        (VK_LWIN, "the Windows key"),
        (VK_RWIN, "the Windows key"),
        (VK_LBUTTON, "a mouse button"),
        (VK_RBUTTON, "a mouse button"),
        (VK_MBUTTON, "a mouse button"),
    ];
    let until = Instant::now() + PATIENCE;
    while let Some((_, name)) = IN_THE_WAY.iter().find(|(key, _)| is_down(*key)) {
        if Instant::now() >= until {
            return Err(Outcome::failed(format!("the user is holding {name} down; try again in a moment")));
        }
        nap(15, stop)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::parse;

    const US: HKL = HKL(std::ptr::null_mut());

    fn setting(swapped: bool) -> Setting {
        Setting { desktop: Area::new(-1920, 0, 3840, 1080), swapped, layout: US }
    }

    #[test]
    fn every_event_carries_our_tag() {
        let all = [
            Event::KeyDown(0x41),
            Event::KeyUp(0x41),
            Event::LetterDown(0x20AC),
            Event::LetterUp(0x20AC),
            Event::Go(Point::new(-5, 5)),
            Event::ButtonDown(Button::Left),
            Event::ButtonUp(Button::Middle),
            Event::WheelDown(2),
            Event::WheelRight(-1),
            Event::Nudge,
        ];
        for event in all {
            let raw = setting(false).raw(event);
            let tag = if raw.r#type == INPUT_KEYBOARD { unsafe { raw.Anonymous.ki.dwExtraInfo } } else { unsafe { raw.Anonymous.mi.dwExtraInfo } };
            assert_eq!(tag, OUR_TAG, "{event:?}");
        }
    }

    #[test]
    fn swapped_buttons_still_give_the_click_that_was_meant() {
        let flags = |swapped, event| unsafe { setting(swapped).raw(event).Anonymous.mi.dwFlags };
        assert_eq!(flags(false, Event::ButtonDown(Button::Left)), MOUSEEVENTF_LEFTDOWN);
        assert_eq!(flags(true, Event::ButtonDown(Button::Left)), MOUSEEVENTF_RIGHTDOWN);
        assert_eq!(flags(true, Event::ButtonUp(Button::Right)), MOUSEEVENTF_LEFTUP);
        assert_eq!(flags(true, Event::ButtonDown(Button::Middle)), MOUSEEVENTF_MIDDLEDOWN);
    }

    #[test]
    fn wheel_and_arrow_keys_go_the_right_way() {
        let wheel = unsafe { setting(false).raw(Event::WheelDown(2)).Anonymous.mi };
        assert_eq!((wheel.dwFlags, wheel.mouseData as i32), (MOUSEEVENTF_WHEEL, -240));
        let wheel = unsafe { setting(false).raw(Event::WheelRight(1)).Anonymous.mi };
        assert_eq!((wheel.dwFlags, wheel.mouseData as i32), (MOUSEEVENTF_HWHEEL, 120));
        let flags = |code: VIRTUAL_KEY| unsafe { setting(false).raw(Event::KeyDown(code.0)).Anonymous.ki.dwFlags };
        assert_eq!(flags(VK_LEFT), KEYEVENTF_EXTENDEDKEY);
        assert_eq!(flags(VK_NUMPAD4), KEYBD_EVENT_FLAGS(0));
        assert_eq!(flags(VK_RETURN), KEYBD_EVENT_FLAGS(0));
    }

    #[test]
    fn a_click_leaves_nothing_pressed_and_goes_home() {
        let (at, home) = (Point::new(10, 20), Point::new(-7, 3));
        let events = click(at, Some(home), Button::Left, 2, &[VK_CONTROL.0]);
        assert_eq!(events[0], Event::KeyDown(VK_CONTROL.0));
        assert_eq!(events[1], Event::Go(at));
        assert_eq!(events.iter().filter(|e| **e == Event::ButtonDown(Button::Left)).count(), 2);
        assert_eq!(events.last(), Some(&Event::Go(home)));
        assert!(still_down(&events).is_empty());
    }

    #[test]
    fn whatever_was_cut_off_is_let_go_again() {
        let events = click(Point::default(), None, Button::Right, 1, &[VK_CONTROL.0, VK_SHIFT.0]);
        assert_eq!(still_down(&events[..4]), [Event::ButtonUp(Button::Right), Event::KeyUp(VK_SHIFT.0), Event::KeyUp(VK_CONTROL.0)]);
        assert_eq!(still_down(&events[..1]), [Event::KeyUp(VK_CONTROL.0)]);
        // A key that repeats while it is held is still only one key.
        assert_eq!(still_down(&[Event::KeyDown(0x57), Event::KeyDown(0x57)]), [Event::KeyUp(0x57)]);
        assert!(still_down(&write("ab")).is_empty());
    }

    #[test]
    fn our_own_events_are_not_taken_for_the_users() {
        assert_eq!(touched(5_000, 5_010, 5_100), None, "ours came last");
        assert_eq!(touched(5_016, 5_000, 5_100), None, "ours, noted one tick early");
        assert_eq!(touched(5_080, 5_000, 5_100), Some(20));
        // Windows' clock starts again from zero every 50 days.
        assert_eq!(touched(30, u32::MAX - 100, 130), Some(100));
        assert_eq!(touched(u32::MAX - 100, 30, 130), None);
    }

    #[test]
    fn text_is_sent_as_it_is_written() {
        assert_eq!(write("é"), [Event::LetterDown(0xE9), Event::LetterUp(0xE9)]);
        assert_eq!(write("😀").len(), 4, "two halves, each down and up");
    }

    #[test]
    fn combinations_hold_what_has_to_be_held() {
        let ctrl = VK_CONTROL.0;
        let events = |combo: &str| strike(&parse(combo).expect(combo)[0], US).expect(combo);
        assert_eq!(events("ctrl+a"), [Event::KeyDown(ctrl), Event::KeyDown(0x41), Event::KeyUp(0x41), Event::KeyUp(ctrl)]);
        assert_eq!(events("win"), [Event::KeyDown(VK_LWIN.0), Event::KeyUp(VK_LWIN.0)]);
        for combo in ["ctrl+shift+t", "alt+f4", "enter", "ctrl++", "字", "A", "win+left"] {
            assert!(still_down(&events(combo)).is_empty(), "{combo}");
        }
        assert_eq!(events("字"), write("字"));
        assert!(strike(&parse("ctrl+字").expect("a combination")[0], US).is_err());
    }

    #[test]
    fn keys_are_found_even_when_the_layout_lacks_them() {
        assert_eq!(us_key('s'), Some((0x53, vec![])));
        assert_eq!(us_key('S'), Some((0x53, vec![VK_SHIFT.0])));
        assert_eq!(us_key('!'), Some((0x31, vec![VK_SHIFT.0])));
        assert_eq!(us_key(')'), Some((0x30, vec![VK_SHIFT.0])));
        assert_eq!(us_key('/'), Some((VK_OEM_2.0, vec![])));
        assert_eq!(us_key('?'), Some((VK_OEM_2.0, vec![VK_SHIFT.0])));
        assert_eq!(us_key('ß'), None);
        // Euro sign on a German keyboard: E with AltGr, which is Ctrl and Alt.
        assert_eq!(read_scan(0x0645), (0x45, vec![VK_CONTROL.0, VK_MENU.0]));
    }
}
