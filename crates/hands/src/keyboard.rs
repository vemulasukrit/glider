//! The real keyboard, for fields and shortcuts that nothing quieter reaches. Keys go to
//! whatever is in front, so this makes sure of that before the first key and between
//! any two, and gives the front back to the user's window afterwards.

use std::time::{Duration, Instant};

use glider_core::{Blocked, How, Outcome, Stop};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

use crate::DeskHands;
use crate::act::{Tried, nap};
use crate::aim::{Aim, Control, LOOK, refuse_admin};
use crate::clipboard::{Lent, lend};
use crate::flatten::shorten;
use crate::front::{self, foreground, has_keyboard};
use crate::input::{Event, Held, layout_of, send, strike, user_was_here_since, wait_until_free, write};
use crate::keys::{Chord, Key, parse};
use crate::messages::{self, page_around};
use crate::patterns::Over;
use crate::press::Click;
use crate::win::{Handle, title};
use crate::words::says_something;

/// Longer texts are pasted: typing takes its time, and the user could get in between.
const MOST_TYPED: usize = 80;
/// Between two keys. Some programs lose keys that come faster.
const KEY_GAP_MS: u64 = 15;

impl DeskHands {
    /// Brings a window forward, and remembers whose place it took.
    pub(crate) fn bring_forward(&self, window: Handle, stop: &Stop) -> Tried<()> {
        self.front.end();
        let users = foreground();
        let was_there = has_keyboard(window);
        front::bring_forward(window, &self.desk, &self.crew, stop)?;
        if !was_there && !self.desk.is_ours(users) {
            self.front.took_the_place_of(users, window);
        }
        Ok(())
    }

    pub(crate) fn type_with_keys(&self, field: &Aim, text: &str, over: Over, stop: &Stop) -> Tried<()> {
        self.bring_forward(field.top, stop)?;
        self.put_keyboard_in(field, stop)?;
        self.place_caret_for_keys(field, over, stop)?;
        if text.is_empty() {
            return self.play(&[only(VK_BACK)], 1, Some(field.top), stop);
        }
        let easy = text.chars().count() <= MOST_TYPED && !text.contains(['\n', '\t']);
        let paste = || self.play(&[with_ctrl('v')], 1, Some(field.top), stop).map(|()| true);
        if easy || lend(text, field.top, stop, paste)? != Lent::Taken {
            self.write_letters(field.top, text, stop)?;
        }
        Ok(())
    }

    pub(crate) fn enter_with_keys(&self, field: &Aim, stop: &Stop) -> Tried<()> {
        self.bring_forward(field.top, stop)?;
        self.put_keyboard_in(field, stop)?;
        self.play(&[only(VK_RETURN)], 1, Some(field.top), stop)
    }

    /// Makes sure that keys arrive in this field. Clicks into it if asking was not enough.
    fn put_keyboard_in(&self, field: &Aim, stop: &Stop) -> Tried<()> {
        let Some(control) = &field.control else { return self.refuse_password(stop) };
        if self.keyboard_gets_to(control, Duration::ZERO, false, stop)? {
            return Ok(());
        }
        let (element, maker) = (control.element.clone(), control.node.maker);
        let asked = self.ask_about(LOOK, stop, move |_| element.take_keyboard(maker))?;
        if asked.is_ok() && self.keyboard_gets_to(control, Duration::from_millis(500), false, stop)? {
            return Ok(());
        }
        let spot = self.spot_on(field, stop)?;
        self.click_with_mouse(field.top, spot, &Click::plain(), stop)?;
        if self.keyboard_gets_to(control, Duration::from_millis(500), true, stop)? {
            return Ok(());
        }
        Err(Outcome::failed(format!("the keyboard does not go to {}, so nothing was typed", control.words())))
    }

    /// Whether the keyboard is in this control, or gets there within `patience`.
    /// `vague` also believes a program that only says that one of the things around the
    /// control has it.
    fn keyboard_gets_to(&self, control: &Control, patience: Duration, vague: bool, stop: &Stop) -> Tried<bool> {
        const IN_IT: usize = 6;
        const AROUND_IT: usize = 12;
        let until = Instant::now() + patience;
        loop {
            let wanted = control.element.clone();
            let now = self.ask_about(LOOK, stop, move |client| {
                let (has_it, node) = client.focused()?;
                let near = client.is_inside(&has_it, &wanted, IN_IT) || ((vague || node.is_field()) && client.is_inside(&wanted, &has_it, AROUND_IT));
                Ok((near, node.password))
            })?;
            match now {
                Ok((_, true)) => return Err(password_has_it()),
                Ok((true, _)) => return Ok(true),
                _ if Instant::now() >= until => return Ok(false),
                _ => nap(25, stop)?,
            }
        }
    }

    /// For when nobody knows which field has the keyboard. It must not be a password box.
    fn refuse_password(&self, stop: &Stop) -> Tried<()> {
        match self.ask_about(LOOK, stop, |client| client.focused())? {
            Ok((_, node)) if node.password => Err(password_has_it()),
            _ => Ok(()),
        }
    }

    fn place_caret_for_keys(&self, field: &Aim, over: Over, stop: &Stop) -> Tried<()> {
        if let Some(control) = &field.control {
            // Letters for the cell of a table replace what is in it by themselves,
            // and "select all" would mean the whole table.
            if control.node.is_row() {
                return Ok(());
            }
            let element = control.element.clone();
            if self.ask_about(LOOK, stop, move |_| element.place_caret(over))?.is_ok()
                && self.becomes(control, stop, move |e| e.caret_is_placed(over))?
            {
                return Ok(());
            }
        }
        let keys = match over {
            Over::Caret => return Ok(()),
            Over::Everything => with_ctrl('a'),
            Over::End => Chord { hold: vec![VK_CONTROL.0], ..only(VK_END) },
        };
        self.play(&[keys], 1, Some(field.top), stop)
    }

    fn write_letters(&self, window: Handle, text: &str, stop: &Stop) -> Tried<()> {
        const AT_ONCE: usize = 16;
        let began = Instant::now();
        let letters: Vec<char> = text.chars().collect();
        for (n, some) in letters.chunks(AT_ONCE).enumerate() {
            wait_until_free(stop)?;
            if !has_keyboard(window) {
                return Err(went_elsewhere(began, &format!("{} of {} characters were typed", n * AT_ONCE, letters.len())));
            }
            send(&some.iter().flat_map(|&c| letter(c)).collect::<Vec<_>>()).map_err(Outcome::failed)?;
            nap(KEY_GAP_MS, stop)?;
        }
        Ok(())
    }

    pub(crate) fn press_keys(&self, combo: &str, times: u8, stop: &Stop) -> Tried {
        const MOST_TIMES: u8 = 100;
        let chords = parse(combo).map_err(Outcome::failed)?;
        let times = times.clamp(1, MOST_TIMES);
        let words = if times == 1 { format!("pressed {}", combo.trim()) } else { format!("pressed {} {times} times", combo.trim()) };
        if chords.iter().all(is_for_windows) {
            // Even these keys do not arrive while such a program is in front.
            refuse_admin(foreground())?;
            self.front.end();
            self.front.stays();
            self.play(&chords, times, None, stop)?;
            return Ok(Outcome::done(words, How::Keyboard));
        }
        let window = self.window_for_keys()?;
        let place = in_window(window);
        if !has_keyboard(window) && self.press_quietly(window, &chords, times, stop)? {
            return Ok(Outcome::done(format!("{words}{place}, which stays in the background"), How::Message));
        }
        self.bring_forward(window, stop)?;
        if chords.iter().any(Chord::enters_text) {
            self.refuse_password(stop)?;
        }
        self.play(&chords, times, Some(window), stop)?;
        Ok(Outcome::done(format!("{words}{place}"), How::Keyboard))
    }

    /// Pages take single keys as messages, without coming to the front. Shortcuts with
    /// Ctrl and the like cannot travel that way.
    fn press_quietly(&self, window: Handle, chords: &[Chord], times: u8, stop: &Stop) -> Tried<bool> {
        let Some(keys) = chords.iter().map(single_key).collect::<Option<Vec<u16>>>() else { return Ok(false) };
        let Some(page) = page_around(window, crate::desktop::visible_area(window)) else { return Ok(false) };
        for _ in 0..times {
            for &key in &keys {
                if !messages::strike(page, key) {
                    return Err(Outcome::blocked(Blocked::Gone, "the window closed meanwhile"));
                }
                nap(KEY_GAP_MS, stop)?;
            }
        }
        Ok(true)
    }

    /// Presses combinations with the real keyboard, as long as `window` has it.
    fn play(&self, chords: &[Chord], times: u8, window: Option<Handle>, stop: &Stop) -> Tried<()> {
        let began = Instant::now();
        let layout = layout_of(window.unwrap_or_else(foreground));
        let steps: Vec<Vec<Event>> = chords.iter().map(|c| strike(c, layout)).collect::<Result<_, _>>().map_err(Outcome::failed)?;
        for round in 0..times {
            for step in &steps {
                wait_until_free(stop)?;
                if window.is_some_and(|w| !has_keyboard(w)) {
                    return Err(went_elsewhere(began, &format!("the keys were pressed {round} of {times} times")));
                }
                send(step).map_err(Outcome::failed)?;
                nap(KEY_GAP_MS, stop)?;
            }
        }
        Ok(())
    }

    pub(crate) fn hold_keys(&self, combo: &str, ms: u32, stop: &Stop) -> Tried {
        const LONGEST: Duration = Duration::from_secs(10);
        const BEFORE_REPEAT_MS: u64 = 400;
        const REPEAT_MS: u64 = 35;
        let chords = parse(combo).map_err(Outcome::failed)?;
        let [chord] = &chords[..] else { return Err(Outcome::failed("only one combination can be held at a time")) };
        let window = self.window_for_keys()?;
        self.bring_forward(window, stop)?;
        if chord.enters_text() {
            self.refuse_password(stop)?;
        }
        wait_until_free(stop)?;
        let mut down = strike(chord, layout_of(window)).map_err(Outcome::failed)?;
        down.retain(|e| matches!(e, Event::KeyDown(_) | Event::LetterDown(_)));
        let began = Instant::now();
        let until = began + Duration::from_millis(ms.into()).min(LONGEST);
        let _held = Held::press(&down).map_err(Outcome::failed)?;
        // A real key repeats while it is held, and some programs only listen to that.
        let again = down.last().copied().filter(|_| chord.key.is_some());
        let left = || until.saturating_duration_since(Instant::now()).as_millis() as u64;
        nap(left().min(BEFORE_REPEAT_MS), stop)?;
        while left() > 0 {
            if !has_keyboard(window) {
                return Err(went_elsewhere(began, "the keys were let go"));
            }
            send(again.as_slice()).map_err(Outcome::failed)?;
            nap(left().min(REPEAT_MS), stop)?;
        }
        Ok(Outcome::done(format!("held {} for {} ms{}", combo.trim(), ms.min(LONGEST.as_millis() as u32), in_window(window)), How::Keyboard))
    }
}

fn password_has_it() -> Outcome {
    Outcome::blocked(Blocked::Password, "the keyboard is in a password box; only the user may type there")
}

/// `since` is when the typing began.
fn went_elsewhere(since: Instant, so_far: &str) -> Outcome {
    if user_was_here_since(since) {
        return Outcome::blocked(Blocked::UserTookOver, format!("the user went to another window; {so_far}"));
    }
    let name = shorten(&title(foreground()), 60);
    Outcome::failed(format!("another window came to the front{}; {so_far}", if name.is_empty() { String::new() } else { format!(", \"{name}\"") }))
}

fn in_window(window: Handle) -> String {
    let name = title(window);
    if says_something(&name) { format!(" in \"{}\"", shorten(&name, 60)) } else { String::new() }
}

fn only(key: VIRTUAL_KEY) -> Chord {
    Chord { hold: Vec::new(), key: Some(Key::Code(key.0)) }
}

fn with_ctrl(letter: char) -> Chord {
    Chord { hold: vec![VK_CONTROL.0], key: Some(Key::Letter(letter)) }
}

/// A plain Enter would send a half finished message in most chats. With Shift it only
/// starts a new line there, and in other programs too.
fn letter(c: char) -> Vec<Event> {
    if c != '\n' {
        return write(c.encode_utf8(&mut [0; 4]));
    }
    let (shift, enter) = (VK_SHIFT.0, VK_RETURN.0);
    vec![Event::KeyDown(shift), Event::KeyDown(enter), Event::KeyUp(enter), Event::KeyUp(shift)]
}

/// Shortcuts that belong to Windows and not to the window in front.
fn is_for_windows(c: &Chord) -> bool {
    let holds = |key: VIRTUAL_KEY| c.hold.contains(&key.0);
    let Some(Key::Code(key)) = c.key else { return holds(VK_LWIN) };
    // With the Windows key, the arrows move the window in front.
    let arrow = (VK_LEFT.0..=VK_DOWN.0).contains(&key);
    let sound = (VK_VOLUME_MUTE.0..=VK_MEDIA_PLAY_PAUSE.0).contains(&key);
    (holds(VK_LWIN) && !arrow) || (holds(VK_MENU) && key == VK_TAB.0) || (holds(VK_CONTROL) && key == VK_ESCAPE.0) || sound || key == VK_SNAPSHOT.0
}

/// A key like Enter, Escape or an arrow, alone.
fn single_key(c: &Chord) -> Option<u16> {
    match c.key {
        Some(Key::Code(key)) if c.hold.is_empty() && !c.enters_text() => Some(key),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::still_down;

    fn chord(combo: &str) -> Chord {
        parse(combo).expect(combo).remove(0)
    }

    #[test]
    fn a_line_break_never_becomes_a_plain_enter() {
        let events = letter('\n');
        assert_eq!(events[0], Event::KeyDown(VK_SHIFT.0));
        assert!(still_down(&events).is_empty());
        assert_eq!(letter('é'), write("é"));
    }

    #[test]
    fn shortcuts_of_windows_need_no_window() {
        for combo in ["win", "win+d", "super+e", "alt+tab", "ctrl+esc", "volume_up", "printscreen", "win+shift+s"] {
            assert!(is_for_windows(&chord(combo)), "{combo}");
        }
        for combo in ["win+left", "ctrl+s", "enter", "alt+f4", "a", "tab", "browser_back"] {
            assert!(!is_for_windows(&chord(combo)), "{combo}");
        }
    }

    #[test]
    fn only_single_keys_travel_as_messages() {
        assert_eq!(single_key(&chord("Return")), Some(VK_RETURN.0));
        assert_eq!(single_key(&chord("Page_Down")), Some(VK_NEXT.0));
        for combo in ["ctrl+a", "a", "space", "shift+tab", "win"] {
            assert_eq!(single_key(&chord(combo)), None, "{combo}");
        }
    }
}
