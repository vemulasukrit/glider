//! Builds what is sent to a service with OpenAI's chat format.

use glider_core::{Effort, Picture, Setup, Tool};
use serde::Serialize;
use serde_json::{Map, Value, json};

use super::host::{Host, Kind};
use crate::inbox::{Extra, Mail, Shows};
use crate::openai::data_url;
use crate::screen_tool;
use crate::view::View;

/// Room for one answer when the caller names none.
const USUAL_ROOM: u32 = 8_000;

/// Parts of a request that not every service knows. One that is refused is left out.
#[derive(Clone, Debug, PartialEq)]
pub struct Extras {
    /// How hard to think. Quick asks for no thinking at all.
    effort: Option<&'static str>,
    /// Ask for the token counts at the end of the stream.
    usage: bool,
    /// The newer name for the limit on the length of an answer.
    new_limit_name: bool,
    /// How many pictures one request may hold.
    pub pictures: usize,
}

impl Extras {
    pub fn wanted(setup: &Setup, host: &Host) -> Extras {
        let effort = match setup.effort {
            Effort::Quick => "none",
            Effort::Low => "low",
            Effort::Medium => "medium",
            // Many services know nothing above high and would refuse.
            Effort::High | Effort::Extra | Effort::Max => "high",
        };
        Extras {
            effort: Some(effort),
            usage: true,
            new_limit_name: host.kind == Kind::OpenAi,
            pictures: host.most_pictures(),
        }
    }

    /// Changes the part that the service complained about. `None` if the complaint was
    /// about something else.
    pub fn without(&self, complaint: &str) -> Option<Extras> {
        let words = complaint.to_lowercase();
        let about = |names: &[&str]| names.iter().any(|n| words.contains(n));
        let mut fewer = self.clone();
        if self.usage && about(&["stream_options", "include_usage"]) {
            fewer.usage = false;
        } else if !self.new_limit_name && about(&["max_completion_tokens"]) {
            fewer.new_limit_name = true;
        } else if self.effort.is_some() && about(&["reasoning", "effort", "think"]) {
            // Some models always think. Asking for a little comes before not asking at all.
            fewer.effort = if self.effort == Some("none") { Some("low") } else { None };
        } else {
            return None;
        }
        Some(fewer)
    }

    /// The same with fewer pictures, if the service complained that there were too many.
    pub fn with_fewer_pictures(&self, complaint: &str) -> Option<Extras> {
        let words = complaint.to_lowercase();
        let too_many = ["too many", "at most", "up to", "maximum", "exceed", "limit"].iter().any(|n| words.contains(n));
        let pictures = match self.pictures {
            0 | 1 => return None,
            2 | 3 => 1,
            4..=10 => 3,
            _ => 10,
        };
        (too_many && words.contains("image")).then(|| Extras { pictures, ..self.clone() })
    }
}

/// Everything except the conversation. It is the same in every request.
pub fn head(setup: &Setup, extras: &Extras, host: &Host) -> Map<String, Value> {
    let room = if setup.max_output == 0 { USUAL_ROOM } else { setup.max_output };
    let mut head = Map::new();
    head.insert("model".into(), json!(setup.model));
    head.insert("stream".into(), json!(true));
    let limit = if extras.new_limit_name { "max_completion_tokens" } else { "max_tokens" };
    head.insert(limit.into(), json!(room));
    if extras.usage {
        head.insert("stream_options".into(), json!({ "include_usage": true }));
    }
    match extras.effort {
        Some(effort) if host.kind == Kind::OpenRouter => head.insert("reasoning".into(), json!({ "effort": effort })),
        Some(effort) => head.insert("reasoning_effort".into(), json!(effort)),
        None => None,
    };
    let screen = setup.screen.then(screen_tool::tool);
    let tools: Vec<Value> = screen.iter().chain(&setup.tools).map(own).collect();
    if !tools.is_empty() {
        head.insert("tools".into(), Value::Array(tools));
    }
    head
}

fn own(tool: &Tool) -> Value {
    json!({ "type": "function", "function": { "name": tool.name, "description": tool.about, "parameters": tool.schema } })
}

#[derive(Serialize)]
pub struct Request<'a> {
    #[serde(flatten)]
    pub head: &'a Map<String, Value>,
    pub messages: &'a [Value],
}

/// The fixed instructions, the first message of every conversation.
pub fn instructions(system: &str) -> Option<Value> {
    (!system.trim().is_empty()).then(|| json!({ "role": "system", "content": system }))
}

/// Turns the mail into messages: one answer per call, in the order of the calls, then one
/// message with the pictures and everything else. Most services take pictures only in
/// messages from the user, so each comes with a line that says what it is.
///
/// `view` learns which pictures the model sees. A model that does not see gets words.
pub fn messages(mail: &Mail, sees: bool, view: &mut View) -> Vec<Value> {
    let mut messages = Vec::new();
    let mut parts = Vec::new();
    for (call, result) in &mail.results {
        let words = match result.text.trim() {
            "" if result.failed => "It did not work.",
            "" if result.picture.is_some() && sees => "Done. The picture follows.",
            "" => "Done.",
            words => words,
        };
        let words = if result.failed { format!("Error: {words}") } else { words.to_owned() };
        messages.push(json!({ "role": "tool", "tool_call_id": result.id, "content": words }));
        let Some(picture) = result.picture.as_ref().filter(|_| sees) else { continue };
        let what = match call.shows {
            Shows::Everything => {
                view.show(picture);
                "The screen now"
            }
            Shows::Unknown => {
                view.glance(picture);
                "The picture"
            }
            Shows::Part => "A close-up",
        };
        parts.extend(with_picture(&format!("[{what}, sent by the tool and not by the user]"), picture));
    }
    for extra in &mail.extras {
        match extra {
            Extra::Text(words) => parts.push(text(words)),
            Extra::Picture(p) if sees => {
                view.glance(p);
                parts.extend(with_picture("[Picture]", p));
            }
            Extra::Picture(_) => parts.push(text("[There was a picture here that this model can't see.]")),
        }
    }
    match parts.as_slice() {
        [] => {}
        // Words alone are sent in the oldest form, which every service understands.
        [only] if only["type"] == "text" => messages.push(json!({ "role": "user", "content": only["text"] })),
        _ => messages.push(json!({ "role": "user", "content": parts })),
    }
    messages
}

fn text(words: &str) -> Value {
    json!({ "type": "text", "text": words })
}

/// The size helps the model to give positions in pixels.
fn with_picture(label: &str, picture: &Picture) -> [Value; 2] {
    let line = format!("{label} {} x {} pixels:", picture.w, picture.h);
    [text(&line), json!({ "type": "image_url", "image_url": { "url": data_url(picture) } })]
}

/// Replaces the oldest pictures if there are more than the service takes. Changing old
/// messages makes the provider read them again, so where there is room for many pictures,
/// half of them go at once and then none for a long time.
pub fn forget_old_pictures(messages: &mut [Value], most: usize) {
    let is_picture = |part: &Value| part["type"] == "image_url";
    let parts = messages.iter_mut().filter_map(|m| m["content"].as_array_mut()).flatten();
    let mut pictures: Vec<&mut Value> = parts.filter(|p| is_picture(p)).collect();
    if pictures.len() <= most {
        return;
    }
    let keep = if most >= 10 { most / 2 } else { most };
    let old = pictures.len() - keep;
    for picture in &mut pictures[..old] {
        **picture = text("(An older picture, no longer shown.)");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_newest_pictures_stay() {
        let with = |n: usize| -> Vec<Value> {
            let message = |i| json!({ "role": "user", "content": [{ "type": "text", "text": i }, { "type": "image_url", "image_url": { "url": i } }] });
            (0..n).map(message).collect()
        };
        let shown = |messages: &[Value]| messages.iter().filter(|m| m["content"][1]["type"] == "image_url").count();
        for (have, most, left) in [(3, 3, 3), (4, 3, 3), (9, 2, 2), (50, 50, 50), (51, 50, 25)] {
            let mut messages = with(have);
            forget_old_pictures(&mut messages, most);
            assert_eq!(shown(&messages), left, "{have} pictures, at most {most}");
            assert_eq!(messages.last().unwrap()["content"][1]["type"], "image_url", "the newest stays");
        }
    }
}
