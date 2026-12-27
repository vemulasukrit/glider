//! "Hit don't save", "click discard", "choose don't allow": the user names a button. What stands on it is a
//! name then, and no wish of its own. So the "don't" in it forbids nothing. And "don't save any of those" is
//! at the same time an order for the button that leaves without saving.

use crate::consent::{is_empty_word, split};
use crate::meaning::{Mood, condition, mood};

const PRESS: &[&str] = &["hit", "press", "click", "tap", "choose", "pick", "select", "clicking", "pressing", "hitting", "dabao", "daba"];
const NOT: &[&str] = &["don't", "dont", "not", "never", "no", "without", "mat"];
/// These say how much a button does, and must be said.
const WIDE: &[&str] = &["all", "everyone", "everybody", "everything", "anyone", "public", "permanently", "forever"];

/// The parts of a text, in the user's own words.
fn parts(text: &str) -> Vec<Vec<String>> {
    let text = text.replace(['’', '`'], "'");
    let mut out = Vec::new();
    for part in text.split([',', ';', '!', '?', '\n', '…', '"', '“', '”']).flat_map(|p| p.split(". ")) {
        for piece in split(part).split(|w| matches!(w.as_str(), "and" | "then" | "but" | "or")) {
            if !piece.is_empty() {
                out.push(piece.to_vec());
            }
        }
    }
    out
}

/// "do not save" and "dont save" are "don't save".
fn as_label(words: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in words {
        match w.as_str() {
            "dont" => out.push("don't".into()),
            "not" if out.last().is_some_and(|x| x == "do") => *out.last_mut().unwrap() = "don't".into(),
            _ => out.push(w.clone()),
        }
    }
    out
}

/// The names of the buttons that he wants pressed: "don't save".
pub fn buttons(text: &str) -> Vec<Vec<String>> {
    // "If it asks, click no" hangs on something.
    if condition(text).is_some() {
        return Vec::new();
    }
    let one = |c: &Vec<String>| {
        let at = c.iter().position(|x| PRESS.contains(&x.as_str()))?;
        if c[at.saturating_sub(3)..at].iter().any(|x| NOT.contains(&x.as_str())) || is_report(&c[..at]) {
            return None;
        }
        let rest = c[at + 1..].iter().skip_while(|x| matches!(x.as_str(), "on" | "the" | "that" | "a" | "says" | "where" | "it"));
        let name: Vec<String> = rest.take_while(|x| !matches!(x.as_str(), "button" | "on" | "for" | "in" | "at" | "every" | "each" | "please" | "now" | "again" | "option" | "because" | "so")).cloned().collect();
        let name = as_label(&name);
        (!name.iter().all(|x| is_empty_word(x))).then_some(name)
    };
    parts(text).iter().filter_map(one).collect()
}

/// "I hit send already", "did you press delete".
fn is_report(before: &[String]) -> bool {
    before.iter().any(|x| matches!(x.as_str(), "did" | "didn't" | "why" | "you've" | "he" | "she" | "they" | "already" | "accidentally" | "when" | "if" | "should")) || matches!(before, [x] if x == "i" || x == "you")
}

/// Is this the button that he named?
pub fn is_button(name: &[String], label: &str) -> bool {
    let label = as_label(&split(label));
    let Some(first) = label.first() else { return false };
    let is_said = |x: &String| name.contains(x);
    name.first() == Some(first) && name.iter().all(|x| label.contains(x)) && label.iter().filter(|x| NOT.contains(&x.as_str()) || WIDE.contains(&x.as_str())).all(is_said)
        // "Hit don't": the start of it is enough, unless there is more to say.
        && (name.len() > 1 || !NOT.contains(&name[0].as_str()) || label.len() == 1 || first == "don't")
}

/// "Don't save", "No thanks", "Decline": pressing it does what a "don't" of the user wants.
pub fn turns_down(label: &str) -> bool {
    as_label(&split(label)).first().is_some_and(|x| matches!(x.as_str(), "don't" | "no" | "not" | "never" | "deny" | "decline" | "reject" | "refuse" | "block" | "cancel" | "skip" | "keep"))
}

/// Pressing it closes something, and what was not saved is gone.
pub fn leaves_unsaved(label: &str, around: impl IntoIterator<Item = String>) -> bool {
    let words = as_label(&split(label));
    let has = |a: &str, b: &str| words.windows(2).any(|p| p[0] == a && p[1] == b);
    match words.first().map(String::as_str) {
        Some("discard") => true,
        _ if has("don't", "save") || has("without", "saving") => true,
        Some("no" | "leave" | "close" | "exit" | "quit") if words.len() < 3 => around.into_iter().any(|t| split(&t).iter().any(|x| matches!(x.as_str(), "save" | "saved" | "unsaved"))),
        _ => false,
    }
}

/// Shall what is open be thrown away or saved? None = he says nothing about it.
pub fn throws_away(text: &str) -> Option<bool> {
    if condition(text).is_some() {
        return None;
    }
    let one = |c: &Vec<String>| {
        if mood(c) == Mood::Question {
            return None;
        }
        let is_denied = |n: usize| c[n.saturating_sub(4)..n].iter().any(|x| NOT.contains(&x.as_str()));
        for (n, x) in c.iter().enumerate() {
            match x.as_str() {
                "discard" | "discarding" => return Some(!is_denied(n)),
                "throw" if c[n..].iter().any(|x| x == "away") => return Some(!is_denied(n)),
                "save" | "saving" if is_denied(n) => return Some(true),
                "keep" if is_denied(n) && c[n..].iter().any(|x| matches!(x.as_str(), "changes" | "it" | "them" | "any" | "those")) => return Some(true),
                // "Save it", but not "the save button".
                "save" if mood(c) == Mood::Order && (n == 0 || !matches!(c[n - 1].as_str(), "the" | "a" | "to")) => return Some(false),
                _ => {}
            }
        }
        None
    };
    // The last word on it counts.
    parts(text).iter().filter_map(one).next_back()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_button_is_named_and_its_dont_forbids_nothing() {
        for (said, label) in [
            ("Hit don't save.", "Don't save"), ("hit don’t save, hit don't save on every other prompt you get", "Don't save"), ("press do not save", "Don’t Save"), ("click the discard button", "Discard"),
            ("please click on don't allow", "Don't allow"), ("tap no", "No"), ("choose discard", "Discard changes"), ("okay click allow", "Allow"),
        ] {
            assert!(buttons(said).iter().any(|b| is_button(b, label)), "{said}: {:?}", buttons(said));
        }
        for (said, label) in [
            ("don't hit save", "Save"), ("don't press delete", "Delete"), ("I pressed delete", "Delete"), ("press delete", "Delete all"), ("hit save", "Don't save"), ("press it", "Delete"), ("if it asks, click allow", "Allow"),
            ("did you hit delete", "Delete"), ("click allow", "Don't allow"),
        ] {
            assert!(!buttons(said).iter().any(|b| is_button(b, label)), "{said}");
        }
    }

    #[test]
    fn throwing_away_is_told_from_saving() {
        for s in ["Don't save any of those.", "Discard everything.", "Hit don't save.", "close it without saving", "no need to save it", "throw it all away", "don't keep the changes"] {
            assert_eq!(throws_away(s), Some(true), "{s}");
        }
        for s in ["save it", "please save them all", "don't discard it", "don't save, no wait, save it"] {
            assert_eq!(throws_away(s), Some(false), "{s}");
        }
        for s in ["close notepad", "did you save it?", "is it saved", "if it is empty, don't save it", "press the save button"] {
            assert_eq!(throws_away(s), None, "{s}");
        }
    }

    #[test]
    fn leaving_without_saving_is_known_by_its_button() {
        let text = |t: &str| vec![t.to_string()];
        assert!(leaves_unsaved("Don't save", text("")) && leaves_unsaved("Don’t Save", text("")) && leaves_unsaved("Discard", text("")) && leaves_unsaved("Close without saving", text("")));
        assert!(leaves_unsaved("No", text("Do you want to save changes to Letter?")) && leaves_unsaved("Leave", text("Changes you made may not be saved.")));
        assert!(!leaves_unsaved("No", text("Delete it?")) && !leaves_unsaved("Save", text("Do you want to save?")) && !leaves_unsaved("Delete", text("save")));
    }
}
