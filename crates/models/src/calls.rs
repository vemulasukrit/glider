//! Turns a call of one of our own tools into something Glider can do.

use glider_core::{Setup, Want};
use serde_json::Value;

use crate::view::View;
use crate::{schema, screen_tool};

/// The name in `News::CallStarted` when an action on the screen is being written, whatever
/// the provider calls its tool. Our own screen tool has the same name.
pub const COMPUTER: &str = "computer";

/// Checks the input against the tool's description. Whatever is wrong is said in words for
/// the model.
pub fn own_tool(setup: &Setup, name: &str, mut input: Value, view: &mut View) -> Want {
    match setup.tools.iter().find(|t| t.name == name) {
        Some(tool) => match schema::tidy(&tool.schema, &mut input) {
            Ok(()) => Want::Tool { name: name.to_owned(), input },
            Err(problem) => Want::Broken(format!("The input of {name} is not right: {problem}.")),
        },
        None if setup.screen && name == COMPUTER => screen_tool::read(&input, view),
        None => Want::Broken(format!("There is no tool called \"{name}\".")),
    }
}

/// The same for input that arrives as text.
pub fn own_tool_from_text(setup: &Setup, name: &str, input: &str, view: &mut View) -> Want {
    // A tool without any input is often called with nothing at all.
    let input = if input.trim().is_empty() { "{}" } else { input };
    match serde_json::from_str(input) {
        Ok(input) => own_tool(setup, name, input, view),
        Err(_) => Want::Broken(format!("The input of {name} was not valid JSON.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glider_core::Tool;
    use serde_json::json;

    #[test]
    fn calls_are_checked_before_they_are_passed_on() {
        let schema = json!({ "type": "object", "properties": { "what": { "type": "string" } }, "required": ["what"] });
        let tool = Tool { name: "open".into(), about: "Opens things.".into(), schema };
        let setup = Setup { tools: vec![tool], ..Setup::default() };
        let mut view = View::default();
        let mut call = |name: &str, input: &str| own_tool_from_text(&setup, name, input, &mut view);
        assert_eq!(
            call("open", r#"{"what":"mail"}"#),
            Want::Tool { name: "open".into(), input: json!({ "what": "mail" }) }
        );
        for (name, input, says) in [
            ("open", "", "\"what\" is missing"),
            ("open", "{\"what\":", "not valid JSON"),
            ("close", "{}", "no tool called \"close\""),
            ("computer", "{}", "no tool called \"computer\""),
        ] {
            let Want::Broken(problem) = call(name, input) else { panic!("{name} {input} was accepted") };
            assert!(problem.contains(says), "{problem}");
        }
    }
}
