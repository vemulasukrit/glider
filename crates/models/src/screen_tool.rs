//! Our own screen tool, for models without a built-in one.
//!
//! One call can hold several steps, so that filling in a form does not take a turn per
//! click. The names are the ones models know from other computer tools, and the usual
//! variations of them are understood too.

use glider_core::{Act, Button, Target, Tool, Want};
use serde_json::{Map, Value, json};

use crate::calls::COMPUTER;
use crate::keynames;
use crate::view::{View, number, wheel};

/// More steps than this in one go is a runaway model, not a plan.
const MOST_STEPS: usize = 30;

/// The tool as the model sees it.
pub fn tool() -> Tool {
    let whole = |about: &str| json!({ "type": "integer", "description": about });
    Tool {
        name: COMPUTER.into(),
        about: "Use the mouse and keyboard on the user's screen. The steps run in order and stop at the first \
                one that fails. Positions are pixels in the last full picture of the screen, counted from its top \
                left corner."
            .into(),
        schema: json!({
            "type": "object",
            "properties": { "steps": { "type": "array", "items": {
                "type": "object",
                "properties": {
                    "do": {
                        "type": "string",
                        "enum": ["click", "double_click", "right_click", "move", "drag", "scroll", "type", "key", "wait", "look"],
                        "description": "look takes a new picture of the screen"
                    },
                    "x": whole("where to click, scroll or start dragging"),
                    "y": whole("where to click, scroll or start dragging"),
                    "to_x": whole("drag: where to let go"),
                    "to_y": whole("drag: where to let go"),
                    "text": { "type": "string", "description": "type: the words. key: like enter or ctrl+s" },
                    "hold": { "type": "string", "description": "key held during a click, like ctrl" },
                    "down": whole("scroll: wheel clicks down, negative for up"),
                    "right": whole("scroll: wheel clicks to the right, negative for left"),
                    "seconds": { "type": "number", "description": "wait: how long" }
                },
                "required": ["do"]
            } } },
            "required": ["steps"]
        }),
    }
}

/// Turns one call into something Glider can do.
pub fn read(input: &Value, view: &mut View) -> Want {
    match steps(input) {
        Ok(steps) => understand(&steps, view).unwrap_or_else(Want::Broken),
        Err(problem) => Want::Broken(problem),
    }
}

/// Models that are not used to lists sometimes send a single step, or text instead of JSON.
fn steps(input: &Value) -> Result<Vec<Map<String, Value>>, String> {
    let inner = match input {
        Value::Object(o) => o.get("steps").or_else(|| o.get("actions")).unwrap_or(input),
        other => other,
    };
    let unpacked = inner.as_str().and_then(|text| serde_json::from_str(text).ok());
    let list = match unpacked.as_ref().unwrap_or(inner) {
        Value::Array(list) => list.clone(),
        one => vec![one.clone()],
    };
    if list.len() > MOST_STEPS {
        return Err(format!("That is too much at once. Use at most {MOST_STEPS} steps."));
    }
    let steps: Option<Vec<_>> = list.into_iter().map(|s| s.as_object().cloned()).collect();
    match steps {
        Some(steps) if !steps.is_empty() && steps.iter().all(|s| !s.is_empty()) => Ok(steps),
        _ => Err("Give a list of steps, for example {\"steps\":[{\"do\":\"click\",\"x\":10,\"y\":20}]}.".into()),
    }
}

fn understand(steps: &[Map<String, Value>], view: &mut View) -> Result<Want, String> {
    let mut acts = Vec::new();
    for step in steps {
        step_into(&mut acts, step, view)?;
    }
    // Asking for a picture after some actions needs no act of its own: the answer to the
    // actions already shows what the screen looks like now.
    Ok(if acts.is_empty() { Want::Look(None) } else { Want::Screen(acts) })
}

fn step_into(acts: &mut Vec<Act>, step: &Map<String, Value>, view: &mut View) -> Result<(), String> {
    let what = ["do", "action", "type"].iter().find_map(|k| step.get(*k)?.as_str()).unwrap_or_default();
    let name = what.trim().to_ascii_lowercase().replace([' ', '-'], "_");
    let press = |button, times, view: &mut View| -> Result<Act, String> {
        let on = Target::At(spot(step, ["x", "y"], view)?);
        Ok(Act::Press { on, button, times, hold: keynames::held(words(step, "hold"))? })
    };
    acts.push(match name.as_str() {
        "click" | "left_click" | "press" | "tap" => press(Button::Left, 1, view)?,
        "double_click" => press(Button::Left, 2, view)?,
        "triple_click" => press(Button::Left, 3, view)?,
        "right_click" => press(Button::Right, 1, view)?,
        "middle_click" => press(Button::Middle, 1, view)?,
        "move" | "hover" | "mouse_move" => Act::Hover { on: Target::At(spot(step, ["x", "y"], view)?) },
        "drag" | "left_click_drag" => {
            let from = spot(step, ["x", "y"], view)?;
            let to = spot(step, ["to_x", "to_y"], view)?;
            Act::Drag { path: vec![Target::At(from), Target::At(to)], hold: keynames::held(words(step, "hold"))? }
        }
        "scroll" => {
            let on = if step.contains_key("x") { Some(spot(step, ["x", "y"], view)?) } else { view.pointer() };
            let clicks = |name: &str| wheel(step.get(name).and_then(number).unwrap_or_default());
            let (down, right) = (clicks("down"), clicks("right"));
            if down == 0 && right == 0 {
                return Err("Say how far to scroll: \"down\" is a number of wheel clicks, negative for up.".into());
            }
            Act::Scroll { on: on.map(Target::At), down, right }
        }
        "type" | "write" => match words(step, "text") {
            "" => return Err("Say what to type in \"text\".".into()),
            text => Act::Type { text: text.into(), on: None, replace: false, enter: false },
        },
        "key" | "keys" | "keypress" | "hotkey" | "press_key" => {
            let combo = ["text", "key", "keys", "combo"].iter().map(|k| words(step, k)).find(|t| !t.is_empty());
            acts.extend(keynames::presses(combo.unwrap_or_default(), 1)?);
            return Ok(());
        }
        "wait" | "sleep" => {
            let seconds = step.get("seconds").and_then(number).unwrap_or(1.0);
            Act::Wait { ms: (seconds.clamp(0.0, 60.0) * 1000.0) as u32 }
        }
        "look" | "screenshot" => return Ok(()),
        _ => return Err(format!("There is no step called \"{what}\". Use click, double_click, right_click, move, drag, scroll, type, key, wait or look.")),
    });
    Ok(())
}

fn words<'a>(step: &'a Map<String, Value>, name: &str) -> &'a str {
    step.get(name).and_then(Value::as_str).unwrap_or_default()
}

/// Reads a position from two fields, or from the `coordinate` pair other tools use.
fn spot(step: &Map<String, Value>, [x, y]: [&str; 2], view: &mut View) -> Result<glider_core::Point, String> {
    if let (Some(x), Some(y)) = (step.get(x).and_then(number), step.get(y).and_then(number)) {
        return view.point(x, y);
    }
    let pair = if x == "x" { ["coordinate", "position", "x"] } else { ["to", "end", "to_x"] };
    match pair.iter().find_map(|name| step.get(*name)) {
        Some(value) => view.point_at(value),
        None => Err(format!("Say where: \"{x}\" and \"{y}\" are missing.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::test_picture;
    use glider_core::{Area, Point};

    fn read_with_picture(input: Value) -> Want {
        let mut view = View::default();
        view.show(&test_picture(1176, 784, Area::new(0, 0, 1176, 784)));
        read(&input, &mut view)
    }

    fn at(x: i32, y: i32) -> Target {
        Target::At(Point::new(x, y))
    }

    #[test]
    fn steps_become_acts() {
        let want = read_with_picture(json!({ "steps": [
            { "do": "click", "x": 10, "y": 20, "hold": "ctrl" },
            { "do": "type", "text": "hello" },
            { "do": "key", "text": "ctrl+a Delete" },
            { "do": "scroll", "down": -3 },
            { "do": "drag", "x": 1, "y": 2, "to_x": 3, "to_y": 4 },
            { "do": "wait", "seconds": 0.5 },
            { "do": "look" }
        ] }));
        assert_eq!(
            want,
            Want::Screen(vec![
                Act::Press { on: at(10, 20), button: Button::Left, times: 1, hold: vec!["ctrl".into()] },
                Act::Type { text: "hello".into(), on: None, replace: false, enter: false },
                Act::Keys { combo: "ctrl+a".into(), times: 1 },
                Act::Keys { combo: "delete".into(), times: 1 },
                Act::Scroll { on: Some(at(10, 20)), down: -3, right: 0 },
                Act::Drag { path: vec![at(1, 2), at(3, 4)], hold: vec![] },
                Act::Wait { ms: 500 },
            ])
        );
    }

    #[test]
    fn other_ways_of_writing_it_are_understood() {
        let click = Want::Screen(vec![Act::press(at(10, 20))]);
        for input in [
            json!({ "do": "click", "x": "10", "y": "20" }),
            json!({ "action": "left_click", "coordinate": [10, 20] }),
            json!({ "steps": "[{\"do\":\"click\",\"x\":10,\"y\":20}]" }),
            json!({ "steps": { "do": "Click", "x": 10, "y": 20 } }),
            json!({ "do": "click", "x": [10, 20] }),
        ] {
            assert_eq!(read_with_picture(input.clone()), click, "{input}");
        }
        assert_eq!(read_with_picture(json!({ "do": "screenshot" })), Want::Look(None));
    }

    #[test]
    fn mistakes_are_explained() {
        for (input, says) in [
            (json!({}), "Give a list"),
            (json!({ "steps": [] }), "Give a list"),
            (json!({ "do": "click" }), "\"x\" and \"y\" are missing"),
            (json!({ "do": "click", "x": 5000, "y": 1 }), "outside the picture"),
            (json!({ "do": "dance" }), "\"dance\""),
            (json!({ "do": "scroll", "x": 1, "y": 1 }), "how far"),
            (json!({ "do": "type" }), "what to type"),
            (json!({ "steps": vec![json!({ "do": "look" }); 31] }), "too much"),
        ] {
            let Want::Broken(problem) = read_with_picture(input.clone()) else { panic!("{input} was accepted") };
            assert!(problem.contains(says), "{input}: {problem}");
        }
    }

    #[test]
    fn the_description_is_valid_and_short() {
        let t = tool();
        let size = t.about.len() + t.schema.to_string().len();
        assert!(size < 1_800, "{size} bytes are sent with every new conversation");
        let mut example = json!({ "steps": [{ "do": "click", "x": 1, "y": 2 }] });
        assert!(crate::schema::tidy(&t.schema, &mut example).is_ok());
    }
}
