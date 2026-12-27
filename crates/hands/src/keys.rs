//! Understands key names, whichever way a model spells them:
//! "Return", "Page_Down", "super", "CTRL", "ARROWLEFT", "ctrl+shift+t", "ctrl-c", "ctrl+k ctrl+s".

use windows::Win32::UI::Input::KeyboardAndMouse::*;

/// One key: a fixed one by its Windows number, or a character that has to be
/// looked up in the keyboard layout the user has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Code(u16),
    Letter(char),
}

/// Keys that go down together. `hold` are the ones like Ctrl and Shift.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Chord {
    pub hold: Vec<u16>,
    pub key: Option<Key>,
}

const CTRL: u16 = VK_CONTROL.0;
const SHIFT: u16 = VK_SHIFT.0;
const ALT: u16 = VK_MENU.0;
const WIN: u16 = VK_LWIN.0;

impl Chord {
    fn holds(&self, code: u16) -> bool {
        self.hold.contains(&code)
    }

    /// True if this puts characters into a text field: a plain letter, or a paste.
    pub fn enters_text(&self) -> bool {
        let command = self.holds(CTRL) || self.holds(ALT) || self.holds(WIN);
        match self.key {
            Some(Key::Letter(c)) if c.eq_ignore_ascii_case(&'v') => !self.holds(ALT) || self.holds(CTRL),
            Some(Key::Letter(_)) => !command || (self.holds(CTRL) && self.holds(ALT)),
            Some(Key::Code(k)) if k == VK_INSERT.0 => self.holds(SHIFT),
            Some(Key::Code(k)) => k == VK_SPACE.0 || (VK_NUMPAD0.0..=VK_DIVIDE.0).contains(&k),
            None => false,
        }
    }
}

/// Reads one combination, or several after each other. The error is written for the model.
pub fn parse(combo: &str) -> Result<Vec<Chord>, String> {
    if combo == " " {
        return Ok(vec![Chord { hold: Vec::new(), key: Some(Key::Code(VK_SPACE.0)) }]);
    }
    let combo = close_up(combo.trim());
    if combo.is_empty() {
        return Err("no key was named".into());
    }
    let chords = match chord(&combo) {
        Ok(one) => vec![one],
        Err(trouble) => {
            let steps: Vec<&str> = combo.split([' ', ',']).filter(|s| !s.is_empty()).collect();
            if steps.len() < 2 {
                return Err(trouble);
            }
            join_loose_holds(steps.into_iter().map(chord).collect::<Result<_, _>>()?)
        }
    };
    if chords.iter().any(is_secure_attention) {
        return Err("Windows lets only the user press ctrl+alt+delete".into());
    }
    Ok(chords)
}

/// The keys to hold down during a click, from names like "ctrl" or "shift".
pub fn parse_held(names: &[String]) -> Result<Vec<u16>, String> {
    let mut held = Vec::new();
    for name in names.iter().filter(|n| !n.trim().is_empty()) {
        for one in parse(name)? {
            let code = match one.key {
                None => None,
                Some(Key::Code(code)) => Some(code),
                Some(Key::Letter(c)) if c.is_ascii_alphanumeric() => Some(c.to_ascii_uppercase() as u16),
                Some(Key::Letter(_)) => return Err(format!("\"{name}\" cannot be held during a click")),
            };
            for code in one.hold.into_iter().chain(code) {
                if !held.contains(&code) {
                    held.push(code);
                }
            }
        }
    }
    Ok(held)
}

/// "ctrl shift t" is one combination written without plus signs.
fn join_loose_holds(steps: Vec<Chord>) -> Vec<Chord> {
    let mut out: Vec<Chord> = Vec::with_capacity(steps.len());
    for mut step in steps {
        if let Some(before) = out.pop_if(|c| c.key.is_none()) {
            let own = std::mem::replace(&mut step.hold, before.hold);
            step.hold.extend(own);
            step.hold.dedup();
        }
        out.push(step);
    }
    out
}

fn is_secure_attention(c: &Chord) -> bool {
    c.holds(CTRL) && c.holds(ALT) && c.key == Some(Key::Code(VK_DELETE.0))
}

/// "ctrl + s" and "<ctrl>+s" become "ctrl+s".
fn close_up(combo: &str) -> String {
    let mut out = String::with_capacity(combo.len());
    let bracketed = combo.contains('<') && combo.contains('>') && combo.len() > 2;
    for c in combo.chars() {
        match c {
            '<' | '>' if bracketed => {}
            '+' => {
                out.truncate(out.trim_end().len());
                out.push('+');
            }
            c if c.is_whitespace() => {
                if !out.ends_with('+') && !out.ends_with(' ') {
                    out.push(' ');
                }
            }
            c => out.push(c),
        }
    }
    out.trim_end().to_owned()
}

fn chord(text: &str) -> Result<Chord, String> {
    let by_plus = chord_of(&pieces(text));
    if by_plus.is_ok() || text.len() < 2 || !text.contains('-') {
        return by_plus;
    }
    // "ctrl-shift-t" joins with dashes, "page-down" has one inside a name.
    chord_of(&pieces(&text.replace('-', "+"))).or_else(|_| chord_of(&pieces(&text.replace('-', "")))).or(by_plus)
}

/// Splits at plus signs. The last one of "ctrl++" is the plus key itself.
fn pieces(text: &str) -> Vec<&str> {
    match text.strip_suffix('+') {
        Some("") => vec!["+"],
        Some(rest) => rest.trim_end_matches('+').split('+').chain(["+"]).collect(),
        None => text.split('+').collect(),
    }
}

enum Piece {
    Hold(u16),
    /// The Mac key. What it means here depends on what is pressed with it.
    Mac,
    Press(Key),
}

fn chord_of(parts: &[&str]) -> Result<Chord, String> {
    let mut out = Chord::default();
    let mut mac = false;
    for part in parts {
        match piece(part)? {
            Piece::Hold(code) if !out.hold.contains(&code) => out.hold.push(code),
            Piece::Hold(_) => {}
            Piece::Mac => mac = true,
            Piece::Press(_) if out.key.is_some() => {
                return Err(format!("\"{}\" names two keys at once; send them one after the other", parts.join("+")));
            }
            Piece::Press(key) => out.key = Some(key),
        }
    }
    if mac {
        let stand_in = mac_key(out.key);
        if !out.hold.contains(&stand_in) {
            out.hold.insert(0, stand_in);
        }
    }
    let alone = out.hold.is_empty();
    if let Some(Key::Letter(c)) = &mut out.key
        && !alone
    {
        // "ctrl+S" means the S key, not a capital letter.
        *c = c.to_lowercase().next().unwrap_or(*c);
    }
    Ok(out)
}

/// A model that writes "cmd+c" or "cmd+tab" wants what a Mac user gets from it.
/// On its own, or with a key like an arrow, it is the Windows key.
fn mac_key(with: Option<Key>) -> u16 {
    match with {
        Some(Key::Letter(_)) => CTRL,
        Some(Key::Code(k)) if k == VK_TAB.0 => ALT,
        _ => WIN,
    }
}

fn piece(raw: &str) -> Result<Piece, String> {
    let unknown = || format!("there is no key called \"{raw}\"");
    let mut letters = raw.chars();
    if let (Some(only), None) = (letters.next(), letters.next()) {
        return Ok(match only {
            '⌘' => Piece::Mac,
            '⌃' => Piece::Hold(CTRL),
            '⌥' => Piece::Hold(ALT),
            '⇧' => Piece::Hold(SHIFT),
            _ => Piece::Press(Key::Letter(only)),
        });
    }
    // "ctrl r" is Ctrl with R. Only "Control_R" is the right hand Ctrl key.
    if raw.rsplit(' ').next().is_some_and(|last| last.len() < 2) {
        return Err(unknown());
    }
    let name: String = raw.chars().filter(|c| !matches!(c, '_' | ' ')).flat_map(char::to_lowercase).collect();
    if let Some(hold) = modifier(&name) {
        return Ok(hold);
    }
    named(&name)
        .or_else(|| function_key(&name))
        .or_else(|| number_pad(&name))
        .or_else(|| symbol(&name))
        .map(Piece::Press)
        .ok_or_else(unknown)
}

fn modifier(name: &str) -> Option<Piece> {
    Some(match name {
        "ctrl" | "control" | "ctl" | "lctrl" | "ctrll" | "controll" | "controlleft" | "leftctrl" | "leftcontrol" | "ctrlleft" => {
            Piece::Hold(CTRL)
        }
        "rctrl" | "ctrlr" | "controlr" | "controlright" | "rightctrl" | "rightcontrol" | "ctrlright" => Piece::Hold(VK_RCONTROL.0),
        "shift" | "shiftl" | "lshift" | "shiftleft" | "leftshift" => Piece::Hold(SHIFT),
        "shiftr" | "rshift" | "shiftright" | "rightshift" => Piece::Hold(VK_RSHIFT.0),
        "alt" | "altl" | "lalt" | "altleft" | "leftalt" | "option" | "opt" | "optionleft" => Piece::Hold(ALT),
        "altgr" | "altr" | "ralt" | "altright" | "rightalt" | "optionright" | "isolevel3shift" => Piece::Hold(VK_RMENU.0),
        "win" | "windows" | "super" | "superl" | "superr" | "meta" | "metal" | "metar" | "metaleft" | "metaright" | "lwin" | "rwin"
        | "os" | "winkey" | "windowskey" | "hyper" | "start" => Piece::Hold(WIN),
        "cmd" | "command" | "cmdl" | "commandleft" | "cmdorctrl" | "commandorcontrol" => Piece::Mac,
        _ => return None,
    })
}

fn named(name: &str) -> Option<Key> {
    let code = match name {
        "enter" | "return" | "linefeed" | "kpenter" | "numpadenter" | "ret" => VK_RETURN,
        "esc" | "escape" => VK_ESCAPE,
        "tab" => VK_TAB,
        "space" | "spacebar" => VK_SPACE,
        "backspace" | "bksp" | "back" | "bs" => VK_BACK,
        "delete" | "del" | "kpdelete" | "forwarddelete" => VK_DELETE,
        "insert" | "ins" | "kpinsert" => VK_INSERT,
        "home" | "kphome" => VK_HOME,
        "end" | "kpend" => VK_END,
        "pageup" | "pgup" | "prior" | "kppageup" | "kpprior" => VK_PRIOR,
        "pagedown" | "pgdn" | "pgdown" | "pagedn" | "next" | "kppagedown" | "kpnext" => VK_NEXT,
        "up" | "arrowup" | "uparrow" | "kpup" => VK_UP,
        "down" | "arrowdown" | "downarrow" | "kpdown" => VK_DOWN,
        "left" | "arrowleft" | "leftarrow" | "kpleft" => VK_LEFT,
        "right" | "arrowright" | "rightarrow" | "kpright" => VK_RIGHT,
        "capslock" | "caps" => VK_CAPITAL,
        "numlock" => VK_NUMLOCK,
        "scrolllock" | "scroll" => VK_SCROLL,
        "printscreen" | "prtsc" | "prtscn" | "prtscr" | "print" | "snapshot" | "sysrq" => VK_SNAPSHOT,
        "pause" | "break" => VK_PAUSE,
        "menu" | "apps" | "contextmenu" | "application" => VK_APPS,
        "volumeup" | "audiovolumeup" | "xf86audioraisevolume" => VK_VOLUME_UP,
        "volumedown" | "audiovolumedown" | "xf86audiolowervolume" => VK_VOLUME_DOWN,
        "volumemute" | "mute" | "audiovolumemute" | "xf86audiomute" => VK_VOLUME_MUTE,
        "playpause" | "mediaplaypause" | "play" | "xf86audioplay" => VK_MEDIA_PLAY_PAUSE,
        "nexttrack" | "mediatracknext" | "medianexttrack" | "xf86audionext" => VK_MEDIA_NEXT_TRACK,
        "previoustrack" | "prevtrack" | "mediatrackprevious" | "mediaprevtrack" | "xf86audioprev" => VK_MEDIA_PREV_TRACK,
        "mediastop" | "xf86audiostop" => VK_MEDIA_STOP,
        "browserback" | "xf86back" => VK_BROWSER_BACK,
        "browserforward" | "xf86forward" => VK_BROWSER_FORWARD,
        "browserrefresh" | "xf86refresh" | "xf86reload" => VK_BROWSER_REFRESH,
        _ => return None,
    };
    Some(Key::Code(code.0))
}

fn function_key(name: &str) -> Option<Key> {
    let number: u16 = name.strip_prefix('f')?.parse().ok()?;
    (1..=24).contains(&number).then(|| Key::Code(VK_F1.0 + number - 1))
}

fn number_pad(name: &str) -> Option<Key> {
    let which = name.strip_prefix("numpad").or_else(|| name.strip_prefix("kp")).or_else(|| name.strip_prefix("num"))?;
    let code = match which {
        "add" | "plus" => VK_ADD.0,
        "subtract" | "minus" => VK_SUBTRACT.0,
        "multiply" | "asterisk" => VK_MULTIPLY.0,
        "divide" | "slash" => VK_DIVIDE.0,
        "decimal" | "separator" | "period" => VK_DECIMAL.0,
        digit => VK_NUMPAD0.0 + digit.parse::<u16>().ok().filter(|d| *d <= 9)?,
    };
    Some(Key::Code(code))
}

fn symbol(name: &str) -> Option<Key> {
    Some(Key::Letter(match name {
        "plus" => '+',
        "minus" | "hyphen" | "dash" => '-',
        "equal" | "equals" => '=',
        "comma" => ',',
        "period" | "dot" | "fullstop" => '.',
        "slash" | "forwardslash" => '/',
        "backslash" => '\\',
        "semicolon" => ';',
        "colon" => ':',
        "quote" | "apostrophe" | "singlequote" | "quoteright" => '\'',
        "doublequote" | "quotedbl" => '"',
        "grave" | "backtick" | "backquote" | "quoteleft" => '`',
        "tilde" | "asciitilde" => '~',
        "bracketleft" | "leftbracket" | "openbracket" => '[',
        "bracketright" | "rightbracket" | "closebracket" => ']',
        "braceleft" | "leftbrace" | "openbrace" => '{',
        "braceright" | "rightbrace" | "closebrace" => '}',
        "parenleft" | "leftparen" => '(',
        "parenright" | "rightparen" => ')',
        "underscore" => '_',
        "exclam" | "exclamation" | "exclamationmark" => '!',
        "at" => '@',
        "numbersign" | "hash" | "pound" => '#',
        "dollar" => '$',
        "percent" => '%',
        "asciicircum" | "caret" => '^',
        "ampersand" => '&',
        "asterisk" | "star" => '*',
        "question" | "questionmark" => '?',
        "less" | "lessthan" => '<',
        "greater" | "greaterthan" => '>',
        "bar" | "pipe" => '|',
        _ => return None,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(combo: &str) -> Chord {
        let mut all = parse(combo).unwrap_or_else(|e| panic!("{combo}: {e}"));
        assert_eq!(all.len(), 1, "{combo}");
        all.remove(0)
    }

    fn code(hold: &[u16], key: VIRTUAL_KEY) -> Chord {
        Chord { hold: hold.to_vec(), key: Some(Key::Code(key.0)) }
    }

    fn letter(hold: &[u16], c: char) -> Chord {
        Chord { hold: hold.to_vec(), key: Some(Key::Letter(c)) }
    }

    #[test]
    fn every_spelling_of_the_same_key() {
        for name in ["Return", "enter", "ENTER", "KP_Enter", "\n Enter "] {
            assert_eq!(one(name), code(&[], VK_RETURN), "{name}");
        }
        for name in ["Page_Down", "pagedown", "PageDown", "page down", "PGDN", "Next", "page-down"] {
            assert_eq!(one(name), code(&[], VK_NEXT), "{name}");
        }
        for name in ["ARROWLEFT", "Left", "left arrow", "arrow_left", "ArrowLeft"] {
            assert_eq!(one(name), code(&[], VK_LEFT), "{name}");
        }
        for name in ["ctrl+shift+t", "CTRL+SHIFT+T", "Control_L+Shift_L+t", "ctrl + shift + t", "<ctrl>+<shift>+t", "ctrl-shift-t"] {
            assert_eq!(one(name), letter(&[CTRL, SHIFT], 't'), "{name}");
        }
        for name in ["super", "win", "Meta", "cmd", "Super_L", "windows key"] {
            assert_eq!(one(name).hold, vec![WIN], "{name}");
        }
        assert_eq!(one("F12"), code(&[], VK_F12));
        assert_eq!(one("numpad7"), code(&[], VK_NUMPAD7));
        assert_eq!(one("KP_7"), code(&[], VK_NUMPAD7));
        assert_eq!(one(" "), code(&[], VK_SPACE));
    }

    #[test]
    fn left_and_right_keys_are_not_mixed_up_with_the_letters() {
        for name in ["ctrl-r", "ctrl r", "ctrl+r", "Ctrl-R"] {
            assert_eq!(one(name), letter(&[CTRL], 'r'), "{name}");
        }
        assert_eq!(one("alt-l"), letter(&[ALT], 'l'));
        assert_eq!(one("Control_R").hold, vec![VK_RCONTROL.0]);
        assert_eq!(one("ctrl+page-down"), code(&[CTRL], VK_NEXT));
        assert_eq!(one("⌘+c"), letter(&[CTRL], 'c'));
    }

    #[test]
    fn plus_and_minus_are_also_keys() {
        assert_eq!(one("ctrl++"), letter(&[CTRL], '+'));
        assert_eq!(one("ctrl+plus"), letter(&[CTRL], '+'));
        assert_eq!(one("+"), letter(&[], '+'));
        assert_eq!(one("ctrl+-"), letter(&[CTRL], '-'));
        assert_eq!(one("-"), letter(&[], '-'));
        assert_eq!(one("ctrl+shift++"), letter(&[CTRL, SHIFT], '+'));
    }

    #[test]
    fn the_mac_key_does_what_was_meant() {
        assert_eq!(one("cmd+c"), letter(&[CTRL], 'c'));
        assert_eq!(one("cmd+shift+S"), letter(&[CTRL, SHIFT], 's'));
        assert_eq!(one("command+tab"), code(&[ALT], VK_TAB));
        assert_eq!(one("cmd+left"), code(&[WIN], VK_LEFT));
        assert_eq!(one("win+r"), letter(&[WIN], 'r'));
        assert_eq!(one("cmd+ctrl+f"), letter(&[CTRL], 'f'), "not held twice");
    }

    #[test]
    fn capitals_matter_only_on_their_own() {
        assert_eq!(one("A"), letter(&[], 'A'));
        assert_eq!(one("ctrl+A"), letter(&[CTRL], 'a'));
    }

    #[test]
    fn several_after_each_other() {
        let keys = parse("ctrl+k ctrl+s").expect("two steps");
        assert_eq!(keys, vec![letter(&[CTRL], 'k'), letter(&[CTRL], 's')]);
        assert_eq!(parse("Down Down Return").expect("three steps").len(), 3);
        assert_eq!(parse("ctrl+a, delete").expect("two steps").len(), 2);
        assert_eq!(parse("tab tab enter").expect("three steps").len(), 3);
        assert_eq!(parse("ctrl shift t").expect("one combination"), vec![letter(&[CTRL, SHIFT], 't')]);
    }

    #[test]
    fn unknown_keys_are_named_in_the_error() {
        assert!(parse("ctrl+banana").expect_err("no such key").contains("banana"));
        assert!(parse("").is_err());
        assert!(parse("a+b").is_err());
        assert!(parse("Ctrl+Alt+Del").expect_err("not allowed").contains("only the user"));
        assert!(parse("f99").is_err());
    }

    #[test]
    fn keys_that_would_put_text_in_a_password_box() {
        for combo in ["a", "A", "5", "space", "ctrl+v", "shift+insert", "ctrl+shift+v", "cmd+v", "numpad3", "win+v", "shift+a"] {
            assert!(one(combo).enters_text(), "{combo}");
        }
        for combo in ["enter", "tab", "escape", "ctrl+a", "ctrl+c", "alt+f4", "shift+tab", "left", "backspace", "win", "ctrl+t", "alt+v"] {
            assert!(!one(combo).enters_text(), "{combo}");
        }
    }

    #[test]
    fn held_keys_for_a_click() {
        let names = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(parse_held(&names(&["ctrl", "Shift"])), Ok(vec![CTRL, SHIFT]));
        assert_eq!(parse_held(&names(&["ctrl+shift", "ctrl"])), Ok(vec![CTRL, SHIFT]));
        assert_eq!(parse_held(&names(&["", "space"])), Ok(vec![VK_SPACE.0]));
        assert_eq!(parse_held(&names(&["w"])), Ok(vec![0x57]));
        assert!(parse_held(&names(&["nonsense"])).is_err());
    }
}
