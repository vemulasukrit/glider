//! Key names. Every provider spells them its own way; Glider uses one spelling.
//!
//! A combination is written like "ctrl+shift+t": helpers first, then one key. Names used
//! here: ctrl, alt, shift, win, enter, esc, tab, space, backspace, delete, insert, home,
//! end, pageup, pagedown, up, down, left, right, f1 to f24, printscreen, pause, capslock,
//! numlock, scrolllock, apps, the media keys, "plus" for +, and any single character.

use glider_core::Act;

const HELPERS: [&str; 4] = ["ctrl", "alt", "shift", "win"];

/// More presses than this in one go is a runaway model, not a plan.
const MOST_PRESSES: usize = 200;

/// Rewrites one combination in Glider's spelling. A name that is not known here is passed
/// on in small letters: the part that presses keys knows even more of them, and explains
/// what it can't press.
pub fn combo(text: &str) -> Result<String, String> {
    if text == " " {
        return Ok("space".into());
    }
    let text = text.trim();
    let mut keys: Vec<String> = Vec::new();
    for part in parts(text) {
        match known(part) {
            Some(name) => keys.push(name),
            // "ctrl-s" is a common way to write it, but "-" is also a key of its own.
            None => match part.split('-').map(known).collect::<Option<Vec<_>>>() {
                Some(names) => keys.extend(names),
                None => keys.push(part.to_lowercase()),
            },
        }
    }
    if let Some(mac) = keys.iter().position(|k| k == "cmd") {
        keys.remove(mac);
        keys.push(instead_of_cmd(&keys).into());
    }
    // A capital letter on its own needs shift. In "ctrl+S" it is only a way of writing.
    let mut letters = text.chars();
    if letters.next().is_some_and(char::is_uppercase) && letters.next().is_none() {
        keys.push("shift".into());
    }
    let mut ordered: Vec<String> = Vec::new();
    for helper in HELPERS {
        if keys.iter().any(|k| k == helper) {
            ordered.push(helper.into());
        }
    }
    ordered.extend(keys.into_iter().filter(|k| !HELPERS.contains(&k.as_str())));
    if ordered.is_empty() { Err("Say which key to press.".into()) } else { Ok(ordered.join("+")) }
}

/// A model that writes "cmd+c" or "cmd+tab" wants what a Mac user gets from it. Alone, or
/// with a key like an arrow, it means the Windows key.
fn instead_of_cmd(others: &[String]) -> &'static str {
    match others.iter().find(|k| !HELPERS.contains(&k.as_str())).map(String::as_str) {
        Some("tab") => "alt",
        Some(key) if key == "plus" || key.chars().count() == 1 => "ctrl",
        _ => "win",
    }
}

/// Presses one combination `times` times, or several with spaces between them, like
/// "ctrl+a delete", one after the other and all of them `times` times.
pub fn presses(text: &str, times: u8) -> Result<Vec<Act>, String> {
    let combos = combos(text)?;
    if let [one] = combos.as_slice() {
        return Ok(vec![Act::Keys { combo: one.clone(), times }]);
    }
    if combos.len() * usize::from(times) > MOST_PRESSES {
        return Err(format!("That is too much at once. Press at most {MOST_PRESSES} keys."));
    }
    let round = combos.into_iter().map(|combo| Act::Keys { combo, times: 1 });
    Ok((0..times).flat_map(|_| round.clone()).collect())
}

fn combos(text: &str) -> Result<Vec<String>, String> {
    // "ctrl + s" is one combination, not three, and "Page Down" is one key.
    let joined = text.trim().replace(" + ", "+");
    if text == " " || known(&joined).is_some() {
        return Ok(vec![combo(text)?]);
    }
    let found: Vec<String> = joined.split_whitespace().map(combo).collect::<Result<_, _>>()?;
    if found.is_empty() { Err("Say which key to press.".into()) } else { Ok(found) }
}

/// Keys that are held down during a click.
pub fn held(text: &str) -> Result<Vec<String>, String> {
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    Ok(combo(text)?.split('+').map(str::to_owned).collect())
}

/// Splits at "+", where "ctrl++" and "+" mean the plus key.
fn parts(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        // Looking after the first character keeps a leading "+" as a key.
        let first = rest.chars().next().map_or(1, char::len_utf8);
        match rest[first..].find('+') {
            Some(at) => {
                found.push(rest[..first + at].trim());
                rest = &rest[first + at + 1..];
            }
            None => {
                found.push(rest.trim());
                rest = "";
            }
        }
    }
    found
}

/// One key in Glider's spelling, or "cmd", which has no key of its own here.
fn known(name: &str) -> Option<String> {
    let mut letters = name.chars();
    if let (Some(c), None) = (letters.next(), letters.next()) {
        return Some(if c == '+' { "plus".into() } else { c.to_lowercase().collect() });
    }
    let plain: String = name.chars().filter(|c| !matches!(c, '_' | ' ' | '-')).collect::<String>().to_lowercase();
    let known = match plain.as_str() {
        "ctrl" | "control" | "controll" | "controlr" | "ctrll" | "ctrlr" | "leftctrl" | "rightctrl" | "controlleft"
        | "controlright" => "ctrl",
        "alt" | "option" | "opt" | "altl" | "altr" | "leftalt" | "rightalt" | "altleft" | "altright" => "alt",
        "shift" | "shiftl" | "shiftr" | "leftshift" | "rightshift" | "shiftleft" | "shiftright" => "shift",
        "win" | "windows" | "super" | "superl" | "superr" | "meta" | "metal" | "metar" | "metaleft" | "metaright"
        | "lwin" | "rwin" => "win",
        "cmd" | "command" => "cmd",
        "enter" | "return" | "kpenter" | "numpadenter" => "enter",
        "esc" | "escape" => "esc",
        "tab" => "tab",
        "space" | "spacebar" => "space",
        "backspace" => "backspace",
        "delete" | "del" => "delete",
        "insert" | "ins" => "insert",
        "home" => "home",
        "end" => "end",
        "pageup" | "pgup" | "prior" => "pageup",
        "pagedown" | "pgdn" | "pgdown" | "next" => "pagedown",
        "up" | "arrowup" | "uparrow" => "up",
        "down" | "arrowdown" | "downarrow" => "down",
        "left" | "arrowleft" | "leftarrow" => "left",
        "right" | "arrowright" | "rightarrow" => "right",
        "printscreen" | "print" | "prtsc" | "prtscn" | "sysrq" => "printscreen",
        "pause" | "break" => "pause",
        "capslock" | "caps" => "capslock",
        "numlock" => "numlock",
        "scrolllock" => "scrolllock",
        "apps" | "menu" | "contextmenu" => "apps",
        "volumeup" | "audiovolumeup" | "xf86audioraisevolume" => "volumeup",
        "volumedown" | "audiovolumedown" | "xf86audiolowervolume" => "volumedown",
        "volumemute" | "mute" | "audiovolumemute" | "xf86audiomute" => "volumemute",
        "playpause" | "mediaplaypause" | "xf86audioplay" => "playpause",
        "nexttrack" | "mediatracknext" | "xf86audionext" => "nexttrack",
        "prevtrack" | "previoustrack" | "mediatrackprevious" | "xf86audioprev" => "prevtrack",
        "plus" | "add" | "kpadd" => "plus",
        "minus" | "subtract" | "kpsubtract" | "hyphen" => "-",
        "equal" | "equals" => "=",
        "comma" => ",",
        "period" | "dot" => ".",
        "slash" => "/",
        "backslash" => "\\",
        "semicolon" => ";",
        "apostrophe" | "quote" | "quoteright" => "'",
        "grave" | "backtick" | "quoteleft" => "`",
        "bracketleft" => "[",
        "bracketright" => "]",
        other => return is_function_key(other).then(|| other.to_owned()),
    };
    Some(known.to_owned())
}

fn is_function_key(name: &str) -> bool {
    let number = name.strip_prefix('f').filter(|n| !n.starts_with(['0', '+']));
    number.and_then(|n| n.parse::<u8>().ok()).is_some_and(|n| (1..=24).contains(&n))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_spelling_ends_up_the_same() {
        for (given, wanted) in [
            ("Return", "enter"),
            ("Page_Down", "pagedown"),
            ("ARROWLEFT", "left"),
            ("ctrl+s", "ctrl+s"),
            ("CTRL+Shift+T", "ctrl+shift+t"),
            ("shift+Control_L+t", "ctrl+shift+t"),
            ("cmd+c", "ctrl+c"),
            ("shift+cmd+s", "ctrl+shift+s"),
            ("Command+Tab", "alt+tab"),
            ("cmd", "win"),
            ("cmd+left", "win+left"),
            ("super", "win"),
            ("Meta+r", "win+r"),
            ("ctrl-s", "ctrl+s"),
            ("ctrl+-", "ctrl+-"),
            ("ctrl+minus", "ctrl+-"),
            ("ctrl++", "ctrl+plus"),
            ("ctrl+plus", "ctrl+plus"),
            ("+", "plus"),
            ("-", "-"),
            ("A", "shift+a"),
            ("ctrl+A", "ctrl+a"),
            ("ENTER", "enter"),
            ("ctrl + s", "ctrl+s"),
            ("F5", "f5"),
            ("alt+F4", "alt+f4"),
            ("é", "é"),
            (" ", "space"),
        ] {
            assert_eq!(combo(given).as_deref(), Ok(wanted), "{given}");
        }
    }

    #[test]
    fn unknown_keys_are_passed_on() {
        for (given, wanted) in
            [("ctrl+KP_7", "ctrl+kp_7"), ("NumPad5", "numpad5"), ("F25", "f25"), ("hello-world", "hello-world")]
        {
            assert_eq!(combo(given).as_deref(), Ok(wanted));
        }
        assert!(combo("").is_err());
        assert!(combo("  ").is_err());
    }

    #[test]
    fn several_in_a_row() {
        assert_eq!(combos("ctrl+a Delete").unwrap(), ["ctrl+a", "delete"]);
        assert_eq!(combos("ctrl + a").unwrap(), ["ctrl+a"]);
        assert_eq!(combos("Page Down").unwrap(), ["pagedown"]);
        assert_eq!(combos(" ").unwrap(), ["space"]);
        assert_eq!(combos("A").unwrap(), ["shift+a"]);
        assert!(combos("  ").is_err());
    }

    #[test]
    fn repeating_has_a_limit() {
        let key = |combo: &str, times| Act::Keys { combo: combo.into(), times };
        assert_eq!(presses("down", 100).unwrap(), [key("down", 100)]);
        assert_eq!(presses("a b", 2).unwrap(), [key("a", 1), key("b", 1), key("a", 1), key("b", 1)]);
        assert_eq!(presses("a b", 100).unwrap().len(), 200);
        assert!(presses("a b c", 100).is_err());
        assert!(presses(&"tab ".repeat(201), 1).is_err());
    }

    #[test]
    fn held_keys_are_a_list() {
        assert_eq!(held("shift+ctrl").unwrap(), ["ctrl", "shift"]);
        assert!(held(" ").unwrap().is_empty());
    }
}
