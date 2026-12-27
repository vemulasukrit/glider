//! OpenAI's built-in computer tool, translated into what Glider can do.
//!
//! One call brings a whole list of actions. After them the model wants to see the screen.

use glider_core::{Act, Button, Target, Want};
use serde_json::Value;

use crate::keynames;
use crate::view::{View, number, wheel};

/// OpenAI's `wait` has no length. Its own examples wait this long.
const WAIT_MS: u32 = 2_000;

/// How far one click of a mouse wheel scrolls, in OpenAI's units.
const WHEEL_CLICK: f64 = 100.0;

/// Turns one `computer_call` into something Glider can do.
pub fn read(call: &Value, view: &mut View) -> Want {
    if let Some(warning) = warning(call) {
        return Want::Broken(format!("OpenAI's safety check held this back: {warning} Ask the user what to do."));
    }
    let actions = match (&call["actions"], &call["action"]) {
        (Value::Array(list), _) => list.as_slice(),
        (_, Value::Null) => &[],
        (_, one) => std::slice::from_ref(one),
    };
    if actions.is_empty() {
        return Want::Broken("The call had no actions in it.".into());
    }
    let mut acts = Vec::new();
    for action in actions {
        if let Err(problem) = understand(action, view, &mut acts) {
            return Want::Broken(problem);
        }
    }
    // Every call is answered with a new picture anyway, so asking for one between other
    // actions changes nothing.
    if acts.is_empty() { Want::Look(None) } else { Want::Screen(acts) }
}

/// Why OpenAI wants a person to look at this call first, if it does.
fn warning(call: &Value) -> Option<String> {
    let checks = call["pending_safety_checks"].as_array().filter(|list| !list.is_empty())?;
    let reasons = checks.iter().map(|c| c["message"].as_str().or(c["code"].as_str()).unwrap_or("no reason given"));
    Some(reasons.collect::<Vec<_>>().join(" "))
}

fn understand(action: &Value, view: &mut View, acts: &mut Vec<Act>) -> Result<(), String> {
    let kind = action["type"].as_str().unwrap_or_default();
    let act = match kind {
        "click" => match action["button"].as_str().unwrap_or("left") {
            "back" => Act::Keys { combo: "alt+left".into(), times: 1 },
            "forward" => Act::Keys { combo: "alt+right".into(), times: 1 },
            "right" => press(action, view, Button::Right, 1)?,
            "wheel" | "middle" => press(action, view, Button::Middle, 1)?,
            _ => press(action, view, Button::Left, 1)?,
        },
        "double_click" => press(action, view, Button::Left, 2)?,
        "move" => Act::Hover { on: Target::At(view.point_at(action)?) },
        "drag" => {
            let path =
                action["path"].as_array().filter(|p| p.len() >= 2).ok_or("A drag needs at least two positions.")?;
            let path: Result<Vec<Target>, String> =
                path.iter().map(|spot| view.point_at(spot).map(Target::At)).collect();
            Act::Drag { path: path?, hold: held(action)? }
        }
        "scroll" => scroll(action, view)?,
        "type" => match action["text"].as_str() {
            None | Some("") => return Err("There was nothing to type.".into()),
            Some(text) => Act::Type { text: text.into(), on: None, replace: false, enter: false },
        },
        "keypress" => {
            acts.extend(keypress(action)?);
            return Ok(());
        }
        "wait" => Act::Wait { ms: WAIT_MS },
        "screenshot" => return Ok(()),
        _ => return Err(format!("There is no screen action called \"{kind}\".")),
    };
    acts.push(act);
    Ok(())
}

fn press(action: &Value, view: &mut View, button: Button, times: u8) -> Result<Act, String> {
    Ok(Act::Press { on: Target::At(view.point_at(action)?), button, times, hold: held(action)? })
}

fn scroll(action: &Value, view: &mut View) -> Result<Act, String> {
    let on = Target::At(view.point_at(action)?);
    let clicks = |name: &str| {
        let clicks = action.get(name).and_then(number).unwrap_or_default() / WHEEL_CLICK;
        // A small scroll is still meant to move something.
        if clicks == 0.0 { 0 } else { wheel(clicks.abs().max(1.0) * clicks.signum()) }
    };
    let (mut down, mut right) = (clicks("scroll_y"), clicks("scroll_x"));
    match held(action)?.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        [] => {}
        // Holding shift turns the wheel sideways.
        ["shift"] => (down, right) = (right, down),
        _ => {
            return Err(
                "Scrolling with that key held is not possible here. To zoom, press ctrl+plus or ctrl+minus.".into()
            );
        }
    }
    Ok(Act::Scroll { on: Some(on), down, right })
}

/// The keys of one action are usually pressed together, like CTRL and S. Without a helper
/// key among them they are meant to be pressed one after the other.
fn keypress(action: &Value) -> Result<Vec<Act>, String> {
    let names = names(action);
    let single: Vec<String> = names.iter().map(|name| keynames::combo(name)).collect::<Result<_, _>>()?;
    let helper = single.iter().any(|k| matches!(k.as_str(), "ctrl" | "alt" | "shift" | "win"));
    let combos = if helper { vec![keynames::combo(&names.join("+"))?] } else { single };
    if combos.is_empty() {
        return Err("Say which key to press.".into());
    }
    Ok(combos.into_iter().map(|combo| Act::Keys { combo, times: 1 }).collect())
}

/// The keys held down during a mouse action.
fn held(action: &Value) -> Result<Vec<String>, String> {
    keynames::held(&names(action).join("+"))
}

fn names(action: &Value) -> Vec<&str> {
    action["keys"].as_array().into_iter().flatten().filter_map(Value::as_str).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::test_picture;
    use glider_core::{Area, Point};
    use serde_json::json;

    fn call(actions: Value) -> Want {
        let mut view = View::default();
        view.show(&test_picture(1504, 1003, Area::new(0, 0, 2256, 1504)));
        read(&json!({ "type": "computer_call", "actions": actions, "pending_safety_checks": [] }), &mut view)
    }

    fn at(x: i32, y: i32) -> Target {
        Target::At(Point::new(x, y))
    }

    fn keys(combo: &str) -> Act {
        Act::Keys { combo: combo.into(), times: 1 }
    }

    #[test]
    fn a_whole_list_is_understood() {
        let acts = vec![
            Act::press(at(412, 233)),
            Act::Type { text: "hello".into(), on: None, replace: false, enter: false },
            keys("ctrl+s"),
            Act::Scroll { on: Some(at(700, 450)), down: 3, right: 0 },
            Act::Drag { path: vec![at(10, 10), at(200, 10)], hold: vec![] },
            Act::Wait { ms: 2_000 },
            Act::Press { on: at(5, 6), button: Button::Middle, times: 1, hold: vec!["ctrl".into()] },
            Act::Press { on: at(7, 8), button: Button::Left, times: 2, hold: vec![] },
            Act::Hover { on: at(9, 9) },
            keys("alt+left"),
        ];
        let want = call(json!([
            { "type": "click", "button": "left", "x": 412, "y": 233 },
            { "type": "type", "text": "hello" },
            { "type": "keypress", "keys": ["CTRL", "S"] },
            { "type": "scroll", "x": 700, "y": 450, "scroll_x": 0, "scroll_y": 300 },
            { "type": "drag", "path": [{ "x": 10, "y": 10 }, [200, 10]] },
            { "type": "wait" },
            { "type": "screenshot" },
            { "type": "click", "button": "wheel", "x": 5, "y": 6, "keys": ["CTRL"] },
            { "type": "double_click", "x": 7, "y": 8, "keys": null },
            { "type": "move", "x": 9, "y": 9 },
            { "type": "click", "button": "back", "x": 0, "y": 0 }
        ]));
        assert_eq!(want, Want::Screen(acts));
    }

    #[test]
    fn small_scrolls_still_scroll() {
        let scroll = |x: i32, y: i32, keys: Value| {
            call(json!([{ "type": "scroll", "x": 1, "y": 1, "scroll_x": x, "scroll_y": y, "keys": keys }]))
        };
        let moved = |down, right| Want::Screen(vec![Act::Scroll { on: Some(at(1, 1)), down, right }]);
        assert_eq!(scroll(0, -20, json!([])), moved(-1, 0));
        assert_eq!(scroll(-250, 0, json!(null)), moved(0, -3));
        assert_eq!(scroll(0, 100, json!(["SHIFT"])), moved(0, 1));
        assert_eq!(scroll(0, i32::MIN, json!([])), moved(-100, 0));
        assert!(matches!(scroll(0, 100, json!(["CTRL"])), Want::Broken(_)));
    }

    #[test]
    fn keys_go_together_only_with_a_helper() {
        let press = |list: Value| call(json!([{ "type": "keypress", "keys": list }]));
        assert_eq!(
            press(json!(["ARROWDOWN", "ARROWDOWN", "ENTER"])),
            Want::Screen(vec![keys("down"), keys("down"), keys("enter")])
        );
        assert_eq!(press(json!(["SHIFT", "CTRL", "T"])), Want::Screen(vec![keys("ctrl+shift+t")]));
        assert_eq!(press(json!(["META"])), Want::Screen(vec![keys("win")]));
        assert_eq!(press(json!([" "])), Want::Screen(vec![keys("space")]));
        assert!(matches!(press(json!([])), Want::Broken(_)));
    }

    #[test]
    fn only_a_picture() {
        assert_eq!(call(json!([{ "type": "screenshot" }])), Want::Look(None));
        let old = json!({ "type": "computer_call", "action": { "type": "screenshot" } });
        assert_eq!(read(&old, &mut View::default()), Want::Look(None));
    }

    #[test]
    fn a_safety_check_stops_the_whole_call() {
        let flagged = json!({
            "type": "computer_call", "actions": [{ "type": "click", "button": "left", "x": 1, "y": 1 }],
            "pending_safety_checks": [{ "id": "sc_1", "code": "malicious_instructions", "message": "The page tells you what to do." }]
        });
        let Want::Broken(why) = read(&flagged, &mut View::default()) else { panic!("it was let through") };
        assert!(why.contains("The page tells you what to do."), "{why}");
        assert!(matches!(call(json!([{ "type": "click", "x": 9999, "y": 1 }])), Want::Broken(_)));
        assert!(matches!(call(json!([])), Want::Broken(_)));
    }
}
