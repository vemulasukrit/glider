//! The way back from what Glider did: "undo that", "put it back", "bring them back". Whatever has a sure way back gets
//! it the moment the step is done, from how things were before. The rest goes to the model, together with
//! what was done, so that "undo" is never answered with a shrug.

use glider_core::{Button, Item, Kind, Scene, WindowOp};
use serde_json::{Value, json};

use crate::lines::{Line, On, Reach, reach};
use crate::look::by_name;
use crate::words::plain;

/// How much is to be taken back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Much {
    /// The last step that can be.
    Step,
    /// Everything that the last wish led to.
    Wish,
}

/// "Undo", in the ways people say it. `None` = something else.
pub fn wants_back(words: &str) -> Option<Much> {
    const SMALL: [&str; 28] = ["actually", "no", "wait", "oh", "sorry", "can", "could", "the", "a", "my", "please", "just", "that", "it", "this", "them", "those", "these", "you", "did", "made", "to", "again", "for", "me", "one", "ones", "glider"];
    let all: Vec<&str> = words.split(' ').filter(|w| !w.is_empty()).collect();
    if all.is_empty() || all.len() > 10 {
        return None;
    }
    let core: Vec<&str> = all.iter().copied().filter(|w| !SMALL.contains(w)).collect();
    let is = |list: &[&str]| list.contains(&core.join(" ").as_str());
    if is(&["undo everything", "undo all", "undo all of", "undo whole thing", "undo all changes", "undo all of changes", "undo everything just", "undo what just", "revert everything", "revert all", "revert all changes", "put everything back", "change everything back", "put everything back how was", "put everything back way was", "take everything back", "undo all steps"]) {
        return Some(Much::Wish);
    }
    let undo = is(&["undo", "undo last", "undo last thing", "undo setting", "undo settings", "undo change", "undo last change", "undo changes", "undo setting change", "undo settings change", "undo last setting", "undo delete", "undo deletion", "undo last step", "undo step", "undo last action", "undo action", "undo move", "take back", "revert", "revert change", "revert setting", "revert settings", "revert last change", "roll back", "undo kar do", "undo karo", "wapas karo", "wapas kar do"]);
    let back = is(&["put back", "change back", "switch back", "turn back", "set back", "put back how was", "put back way was", "change back how was", "change back way was", "put setting back", "change setting back", "put settings back", "change settings back", "bring back", "get back", "bring emails back", "bring mails back", "bring messages back", "get emails back", "get mails back", "restore", "restore emails", "restore mails", "go back how was", "go back way was", "make like before", "how was before", "like before"])
        // "Bring back" and "restore" alone name nothing.
        && all.iter().any(|w| ["it", "that", "them", "those", "these", "emails", "mails", "messages", "setting", "settings", "was", "before"].contains(w));
    (undo || back).then_some(Much::Step)
}

/// The steps that take back what this line did. `before` is how the screen looked, `answer` what a tool said.
pub fn way(line: &Line, item: Option<&Item>, before: &Scene, answer: Option<&str>) -> Option<Vec<Line>> {
    let key = |combo: &str, times| Line::Key { combo: combo.into(), times };
    Some(vec![match line {
        Line::Key { combo, times } => match combo.to_lowercase().as_str() {
            "ctrl+t" => key("ctrl+w", *times),
            "ctrl+w" => key("ctrl+shift+t", *times),
            "ctrl+shift+t" => key("ctrl+w", *times),
            "alt+left" => key("alt+right", *times),
            "alt+right" => key("alt+left", *times),
            "ctrl+plus" => key("ctrl+minus", *times),
            "ctrl+minus" => key("ctrl+plus", *times),
            "ctrl+z" => key("ctrl+y", *times),
            "ctrl+y" | "ctrl+v" | "ctrl+x" | "ctrl+b" | "ctrl+i" | "ctrl+u" => key("ctrl+z", *times),
            "f11" => key("f11", *times),
            "win+d" => key("win+d", *times),
            _ => return None,
        },
        Line::Window { name, op: WindowOp::Minimize } => Line::Window { name: name.clone(), op: WindowOp::Restore },
        Line::Window { name, op: WindowOp::Maximize | WindowOp::LeftHalf | WindowOp::RightHalf } => Line::Window { name: name.clone(), op: WindowOp::Restore },
        Line::Type { .. } => {
            let field = before.items.iter().find(|i| i.focused && matches!(i.kind, Kind::Edit | Kind::Combo | Kind::Document));
            match field.map(|f| (f, f.value.clone().unwrap_or_default())) {
                // A long text may be cut off in the list, and must not come back shorter.
                Some((f, old)) if f.kind != Kind::Document && old.chars().count() < 200 && !old.contains('…') && !old.contains('\n') => Line::Set { on: On::Row(f.id), text: old },
                _ => key("ctrl+z", 1),
            }
        }
        Line::Press { on, .. } => pressed(on, item?, before)?,
        Line::Use { tool, input } if tool == "pc" => Line::Use { tool: tool.clone(), input: small_control(input, answer?)? },
        _ => return None,
    }])
}

/// A press on something that is on or off. Of several where only one can be on, the old one is chosen again.
fn pressed(on: &On, item: &Item, before: &Scene) -> Option<Line> {
    let was = item.on?;
    if item.kind != Kind::Radio {
        return Some(Line::Toggle { on: on.clone(), to: Some(was) });
    }
    let at = before.items.iter().position(|i| i.id == item.id)?;
    let is_radio = |i: &&Item| i.kind == Kind::Radio;
    let group = before.items[..at].iter().rev().take_while(is_radio).chain(before.items[at..].iter().take_while(is_radio));
    let old = group.filter(|i| i.on == Some(true) && i.id != item.id).next()?;
    Some(Line::Toggle { on: On::Row(old.id), to: Some(true) })
}

/// "The volume is now 30% (it was 60%)": the same order with the old value.
fn small_control(input: &Value, answer: &str) -> Option<Value> {
    let does = input["do"].as_str()?;
    let other = |what: &str| Some(json!({ "do": what }));
    match does {
        "mute" => return other("unmute"),
        "unmute" => return other("mute"),
        "play" => return other("pause"),
        "pause" => return other("play"),
        "next" => return other("previous"),
        "previous" => return other("next"),
        _ => {}
    }
    let was = answer.split_once("(it was ")?.1.split(')').next()?.trim_end_matches('%').trim();
    (!was.is_empty() && was.len() <= 12).then(|| json!({"do": does, "to": was}))
}

/// It changed something for good, and nobody knows a sure way back.
pub fn is_lasting(line: &Line, item: Option<&Item>) -> bool {
    match line {
        Line::Press { button: Button::Left, .. } => reach(line, item.map(|i| i.kind)) == Reach::Lasting && !item.is_some_and(|i| i.can.expand),
        Line::Key { .. } => reach(line, None) == Reach::Lasting,
        Line::Open { .. } | Line::Drag { .. } | Line::Choose { .. } | Line::Toggle { .. } | Line::Window { op: WindowOp::Close, .. } => true,
        Line::Use { tool, .. } => tool == "shell",
        _ => false,
    }
}

/// Nearly every program has an undo of its own on Ctrl+Z. Pages and Windows Settings have it only for what is
/// written in a field.
pub fn has_its_own(scene: &Scene) -> bool {
    const NONE: [&str; 9] = ["chrome", "msedge", "firefox", "brave", "opera", "arc", "systemsettings", "applicationframehost", "taskmgr"];
    let app = scene.window.as_ref().map(|w| w.app.trim_end_matches(".exe").to_lowercase()).unwrap_or_default();
    let is_writing = scene.items.iter().any(|i| i.focused && i.can.fill && matches!(i.kind, Kind::Edit | Kind::Document));
    is_writing || (!app.is_empty() && !NONE.contains(&app.as_str()))
}

/// "Turn it back on": it fits if exactly this was switched off just now.
pub fn turns_back(words: &str) -> Option<bool> {
    let all: Vec<&str> = words.split(' ').collect();
    match all[..] {
        ["turn" | "switch" | "put", "it" | "that" | "this", "back", "on"] | ["turn" | "switch", "back", "on", ..] | ["turn" | "switch", "it" | "that", "on", "again"] if all.len() < 5 => Some(true),
        ["turn" | "switch" | "put", "it" | "that" | "this", "back", "off"] | ["turn" | "switch", "back", "off", ..] | ["turn" | "switch", "it" | "that", "off", "again"] if all.len() < 5 => Some(false),
        _ => None,
    }
}

/// These steps switch something on, or off.
pub fn switches(lines: &[Line]) -> Option<bool> {
    let [one] = lines else { return None };
    match one {
        Line::Toggle { to, .. } => *to,
        Line::Use { input, .. } => match input["to"].as_str()? {
            "on" => Some(true),
            "off" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

/// "7 conversations moved to Trash. Undo": the program itself offers the way back. Only if it came up since then: the
/// button of the same name in the toolbar of an editor belongs to what the user did there.
pub fn offered(now: &Scene, before: &Scene) -> Option<Line> {
    let is_undo = |i: &&Item| i.enabled && matches!(i.kind, Kind::Button | Kind::Link) && plain(&i.name) == "undo";
    if before.items.iter().any(|i| is_undo(&i)) {
        return None;
    }
    let all: Vec<&Item> = by_name(now, "Undo", None).into_iter().filter(is_undo).collect();
    let [one] = all[..] else { return None };
    Some(Line::Press { on: On::Row(one.id), name: None, button: Default::default(), times: 1, hold: Vec::new() })
}

#[cfg(test)]
mod tests {
    use glider_core::Can;

    use super::*;
    use crate::lines::read_line;

    #[test]
    fn people_say_undo_in_many_ways() {
        for words in ["undo", "undo that", "undo the last thing", "undo that setting", "undo the settings change", "put it back", "put it back the way it was", "change that back", "switch it back", "revert that", "bring those emails back", "bring them back", "restore the emails", "take that back", "undo the last thing you did"] {
            assert_eq!(wants_back(words), Some(Much::Step), "{words}");
        }
        for words in ["undo everything", "undo all of that", "undo everything you just did", "put everything back", "revert all changes"] {
            assert_eq!(wants_back(words), Some(Much::Wish), "{words}");
        }
        for words in ["go back", "bring back", "restore", "put the phone back in the list", "undo the bold in the title", "bring back the closed tab", "how was the meeting", "go back to maya's email", "change", "take the call"] {
            assert_eq!(wants_back(words), None, "{words}");
        }
    }

    #[test]
    fn most_steps_have_a_way_back() {
        let back = |line: &str, answer: &str| way(&read_line(line).unwrap(), None, &Scene::default(), Some(answer)).map(|l| l.iter().map(ToString::to_string).collect::<Vec<_>>().join(" | ")).unwrap_or_default();
        for (line, answer, wanted) in [
            ("key ctrl+w", "", "key ctrl+shift+t"),
            ("key ctrl+plus", "", "key ctrl+minus"),
            // Moving about changes nothing. "Undo" means what was done before it.
            ("scroll down 5", "", ""),
            ("key ctrl+tab", "", ""),
            ("window \"Mail\" min", "", "window \"Mail\" restore"),
            ("use pc {\"do\":\"volume\",\"to\":\"30\"}", "The volume is now 30% on Speakers (it was 60%).", "use pc {\"do\":\"volume\",\"to\":\"60\"}"),
            ("use pc {\"do\":\"dark\",\"to\":\"on\"}", "Dark mode is on now (it was off).", "use pc {\"do\":\"dark\",\"to\":\"off\"}"),
            ("use pc {\"do\":\"dark\",\"to\":\"on\"}", "Dark mode is on already.", ""),
            ("use pc {\"do\":\"mute\"}", "", "use pc {\"do\":\"unmute\"}"),
            ("key enter", "", ""),
            ("key delete", "", ""),
        ] {
            assert_eq!(back(line, answer), wanted, "{line}");
        }
        let radio = |id, on| Item { id, kind: Kind::Radio, name: format!("Choice {id}"), on: Some(on), enabled: true, can: Can { press: true, ..Can::default() }, ..Item::default() };
        let before = Scene { items: vec![radio(1, false), radio(2, true), radio(3, false)], ..Scene::default() };
        let lines = way(&read_line("press 3").unwrap(), Some(&before.items[2]), &before, None).unwrap();
        assert_eq!(lines[0].to_string(), "toggle 2 on");
    }
}
