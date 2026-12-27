//! Claude's built-in computer tool, translated into what Glider can do.
//!
//! The tool is one entry in the request, but the model calls its members by name:
//! `left_click`, `type`, `zoom` and so on.

use glider_core::{Act, Button, Point, Target, Want};
use serde_json::Value;

use crate::keynames;
use crate::view::{View, number, wheel};

/// The longest a key may be held or a pause may last. The tool itself allows five minutes.
const LONGEST: f64 = 300.0;

/// Turns one call into something Glider can do.
pub fn read(member: &str, input: &Value, view: &mut View) -> Want {
    understand(member, input, view).unwrap_or_else(Want::Broken)
}

fn understand(member: &str, input: &Value, view: &mut View) -> Result<Want, String> {
    let act = match member {
        "screenshot" => return Ok(Want::Look(None)),
        "cursor_position" => return Ok(Want::Where),
        "zoom" => return zoom(input, view),
        "left_click" => press(input, view, Button::Left, 1)?,
        "double_click" => press(input, view, Button::Left, 2)?,
        "triple_click" => press(input, view, Button::Left, 3)?,
        "right_click" => press(input, view, Button::Right, 1)?,
        "middle_click" => press(input, view, Button::Middle, 1)?,
        "left_click_drag" => drag(input, view)?,
        "mouse_move" => Act::Hover { on: Target::At(place(input, view)?) },
        "left_mouse_down" => Act::Mouse { down: true, on: view.pointer().map(Target::At) },
        "left_mouse_up" => Act::Mouse { down: false, on: view.pointer().map(Target::At) },
        "scroll" => scroll(input, view)?,
        "type" => match words(input) {
            "" => return Err("There was nothing to type.".into()),
            text => Act::Type { text: text.into(), on: None, replace: false, enter: false },
        },
        "key" => {
            let times = input.get("repeat").and_then(number).unwrap_or(1.0).clamp(1.0, 100.0) as u8;
            return Ok(Want::Screen(keynames::presses(words(input), times)?));
        }
        "hold_key" => Act::Hold { combo: keynames::combo(words(input))?, ms: millis(input)? },
        "wait" => Act::Wait { ms: millis(input)? },
        other => return Err(format!("There is no screen action called \"{other}\".")),
    };
    Ok(Want::Screen(vec![act]))
}

fn press(input: &Value, view: &mut View, button: Button, times: u8) -> Result<Act, String> {
    let on = Target::At(place(input, view)?);
    Ok(Act::Press { on, button, times, hold: keynames::held(words(input))? })
}

fn drag(input: &Value, view: &mut View) -> Result<Act, String> {
    let from = match input.get("start_coordinate").filter(|v| !v.is_null()) {
        Some(spot) => view.point_at(spot)?,
        None => view.pointer().ok_or("Say where the drag starts.")?,
    };
    let to = view.point_at(input.get("coordinate").ok_or("Say where the drag ends.")?)?;
    Ok(Act::Drag { path: vec![Target::At(from), Target::At(to)], hold: keynames::held(words(input))? })
}

fn scroll(input: &Value, view: &mut View) -> Result<Act, String> {
    let on =
        if input.get("coordinate").is_some_and(|v| !v.is_null()) { Some(place(input, view)?) } else { view.pointer() };
    let clicks = wheel(input.get("scroll_amount").and_then(number).unwrap_or(3.0));
    let (mut down, mut right) = match input.get("scroll_direction").and_then(Value::as_str) {
        Some("down") => (clicks, 0),
        Some("up") => (-clicks, 0),
        Some("right") => (0, clicks),
        Some("left") => (0, -clicks),
        _ => return Err("scroll_direction must be up, down, left or right.".into()),
    };
    match keynames::held(words(input))?.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        [] => {}
        // Holding shift turns the wheel sideways.
        ["shift"] => (down, right) = (right, down),
        _ => {
            return Err(
                "Scrolling with that key held is not possible here. To zoom, press ctrl+plus or ctrl+minus.".into()
            );
        }
    }
    Ok(Act::Scroll { on: on.map(Target::At), down, right })
}

fn zoom(input: &Value, view: &View) -> Result<Want, String> {
    let corners: Option<Vec<f64>> =
        input.get("region").and_then(Value::as_array).map(|a| a.iter().filter_map(number).collect());
    match corners.as_deref() {
        Some([x0, y0, x1, y1]) => Ok(Want::Look(Some(view.part(*x0, *y0, *x1, *y1)?))),
        _ => Err("region must be [x0, y0, x1, y1].".into()),
    }
}

/// Where to act. A call without a position means "where the pointer is now", which for the
/// model is where it last pointed.
fn place(input: &Value, view: &mut View) -> Result<Point, String> {
    match input.get("coordinate").filter(|v| !v.is_null()) {
        Some(spot) => view.point_at(spot),
        None => view.pointer().ok_or_else(|| "Say where: add a coordinate.".into()),
    }
}

fn words(input: &Value) -> &str {
    input.get("text").and_then(Value::as_str).unwrap_or_default()
}

fn millis(input: &Value) -> Result<u32, String> {
    let seconds = input.get("duration").and_then(number).ok_or("Say how long: duration is a number of seconds.")?;
    Ok((seconds.clamp(0.0, LONGEST) * 1000.0) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::test_picture;
    use glider_core::Area;
    use serde_json::json;

    fn view() -> View {
        let mut view = View::default();
        view.show(&test_picture(1176, 784, Area::new(0, 0, 2256, 1504)));
        view
    }

    fn at(x: i32, y: i32) -> Target {
        Target::At(Point::new(x, y))
    }

    fn one(member: &str, input: Value) -> Act {
        match read(member, &input, &mut view()) {
            Want::Screen(mut acts) if acts.len() == 1 => acts.remove(0),
            other => panic!("{member} became {other:?}"),
        }
    }

    #[test]
    fn every_member_is_understood() {
        let press = |button, times, hold: &[&str]| Act::Press {
            on: at(512, 742),
            button,
            times,
            hold: hold.iter().map(|h| (*h).into()).collect(),
        };
        let spot = json!({ "coordinate": [512, 742] });
        assert_eq!(one("left_click", spot.clone()), press(Button::Left, 1, &[]));
        assert_eq!(
            one("left_click", json!({ "coordinate": [512, 742], "text": "shift+ctrl" })),
            press(Button::Left, 1, &["ctrl", "shift"])
        );
        assert_eq!(one("double_click", spot.clone()), press(Button::Left, 2, &[]));
        assert_eq!(one("triple_click", spot.clone()), press(Button::Left, 3, &[]));
        assert_eq!(one("right_click", spot.clone()), press(Button::Right, 1, &[]));
        assert_eq!(one("middle_click", spot.clone()), press(Button::Middle, 1, &[]));
        assert_eq!(one("mouse_move", spot), Act::Hover { on: at(512, 742) });
        assert_eq!(
            one("left_click_drag", json!({ "start_coordinate": [1, 2], "coordinate": [30, 40] })),
            Act::Drag { path: vec![at(1, 2), at(30, 40)], hold: vec![] }
        );
        assert_eq!(one("left_mouse_down", json!({})), Act::Mouse { down: true, on: None });
        assert_eq!(one("left_mouse_up", json!({})), Act::Mouse { down: false, on: None });
        assert_eq!(
            one("scroll", json!({ "coordinate": [5, 6], "scroll_direction": "up", "scroll_amount": 4 })),
            Act::Scroll { on: Some(at(5, 6)), down: -4, right: 0 }
        );
        assert_eq!(
            one("scroll", json!({ "scroll_direction": "down", "scroll_amount": 2, "text": "shift" })),
            Act::Scroll { on: None, down: 0, right: 2 }
        );
        assert_eq!(
            one("scroll", json!({ "scroll_direction": "up", "scroll_amount": -1e300 })),
            Act::Scroll { on: None, down: 100, right: 0 }
        );
        assert_eq!(
            one("type", json!({ "text": "Hi\n" })),
            Act::Type { text: "Hi\n".into(), on: None, replace: false, enter: false }
        );
        assert_eq!(
            one("key", json!({ "text": "Page_Down", "repeat": 3 })),
            Act::Keys { combo: "pagedown".into(), times: 3 }
        );
        assert_eq!(
            one("hold_key", json!({ "text": "Down", "duration": 1.5 })),
            Act::Hold { combo: "down".into(), ms: 1500 }
        );
        assert_eq!(one("wait", json!({ "duration": 2 })), Act::Wait { ms: 2000 });
        let mut v = view();
        assert_eq!(read("screenshot", &json!({}), &mut v), Want::Look(None));
        assert_eq!(read("cursor_position", &json!({}), &mut v), Want::Where);
        assert_eq!(
            read("zoom", &json!({ "region": [300, 200, 100, 50] }), &mut v),
            Want::Look(Some([100, 50, 300, 200]))
        );
    }

    #[test]
    fn a_click_without_a_position_means_where_it_last_pointed() {
        let mut v = view();
        assert!(matches!(read("left_click", &json!({}), &mut v), Want::Broken(_)));
        read("mouse_move", &json!({ "coordinate": [70, 80] }), &mut v);
        assert_eq!(read("left_click", &json!({ "text": "" }), &mut v), Want::Screen(vec![Act::press(at(70, 80))]));
        assert_eq!(
            read("left_mouse_down", &json!({}), &mut v),
            Want::Screen(vec![Act::Mouse { down: true, on: Some(at(70, 80)) }])
        );
        let sideways = json!({ "scroll_direction": "right", "scroll_amount": 1 });
        assert_eq!(
            read("scroll", &sideways, &mut v),
            Want::Screen(vec![Act::Scroll { on: Some(at(70, 80)), down: 0, right: 1 }])
        );
    }

    #[test]
    fn several_keys_in_a_row_are_pressed_one_after_the_other() {
        let want = read("key", &json!({ "text": "ctrl+a Delete", "repeat": 2 }), &mut view());
        let Want::Screen(acts) = want else { panic!() };
        let combos: Vec<_> =
            acts.iter().map(|a| if let Act::Keys { combo, .. } = a { combo.as_str() } else { "?" }).collect();
        assert_eq!(combos, ["ctrl+a", "delete", "ctrl+a", "delete"]);
    }

    #[test]
    fn mistakes_are_explained() {
        for (member, input, says) in [
            ("left_click", json!({ "coordinate": [1300, 20] }), "outside the picture"),
            ("left_click", json!({ "coordinate": "there" }), "not a position"),
            ("zoom", json!({ "region": [1, 2, 3] }), "region"),
            ("scroll", json!({ "scroll_direction": "sideways" }), "scroll_direction"),
            ("scroll", json!({ "scroll_direction": "up", "text": "ctrl" }), "ctrl+plus"),
            ("key", json!({}), "which key"),
            ("wait", json!({}), "how long"),
            ("teleport", json!({}), "teleport"),
        ] {
            let Want::Broken(problem) = read(member, &input, &mut view()) else { panic!("{member} was accepted") };
            assert!(problem.contains(says), "{member}: {problem}");
        }
    }
}
