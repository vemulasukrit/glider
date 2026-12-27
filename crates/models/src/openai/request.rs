//! Builds what is sent to OpenAI.
//!
//! The beginning of a request must stay the same from turn to turn, because OpenAI
//! charges a tenth or less for a beginning it has seen before.

use std::hash::{DefaultHasher, Hash, Hasher};

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use glider_core::{CallResult, Effort, Picture, Setup, Tool};
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::inbox::{Extra, Mail, Shows};
use crate::screen_tool;
use crate::view::View;

/// Room for one answer when the caller names none.
const USUAL_ROOM: u32 = 8_000;

/// OpenAI insists on a picture with every answer to its computer tool. When there is none,
/// it gets this white one, and words that say so.
const BLANK: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAQAAAAEAAQAAAAB0CZXLAAAAM0lEQVR42u3KoQEAAAwCIP9/Wk9YXYBMeog\
                     gCIIgCIIgCIIgCIIgCIIgCIIgCIIgCMLvMPPS4dI8z/G7AAAAAElFTkSuQmCC";

/// Parts of a request that some models or accounts do not take. Going on without one is
/// better than failing.
#[derive(Clone, Debug, PartialEq)]
pub struct Extras {
    effort: &'static str,
    /// Short summaries of what the model is thinking.
    summaries: bool,
    /// The built-in computer tool. Without it our own takes its place.
    computer: bool,
    web: bool,
}

impl Extras {
    pub fn wanted(setup: &Setup) -> Extras {
        let quick_model = ["luna", "terra"].iter().any(|name| setup.model.contains(name));
        let effort = match setup.effort {
            // The stronger models always think a little.
            Effort::Quick if quick_model => "none",
            Effort::Quick | Effort::Low => "low",
            Effort::Medium => "medium",
            Effort::High => "high",
            Effort::Extra | Effort::Max => "xhigh",
        };
        let long = !matches!(setup.effort, Effort::Quick | Effort::Low);
        Extras { effort, summaries: long, computer: setup.screen, web: setup.web }
    }

    /// Changes the part that OpenAI complained about. `None` if the complaint was about
    /// something else.
    pub fn without(&self, complaint: &str) -> Option<Extras> {
        let words = complaint.to_lowercase();
        let about = |names: &[&str]| names.iter().any(|n| words.contains(n));
        let mut fewer = self.clone();
        if self.summaries && about(&["reasoning.summary", "reasoning summar"]) {
            fewer.summaries = false;
        } else if self.effort == "none" && about(&["reasoning.effort", "reasoning_effort", "'none'"]) {
            fewer.effort = "low";
        } else if self.web && about(&["web_search", "web search"]) {
            fewer.web = false;
        } else if self.computer && about(&["computer"]) {
            fewer.computer = false;
        } else {
            return None;
        }
        Some(fewer)
    }
}

/// Everything except the conversation. It is the same in every request.
pub fn head(setup: &Setup, extras: &Extras, most_output: u32) -> Map<String, Value> {
    let room = if setup.max_output == 0 { USUAL_ROOM } else { setup.max_output };
    let mut reasoning = json!({ "effort": extras.effort });
    if extras.summaries {
        reasoning["summary"] = json!("auto");
    }
    let mut head = Map::new();
    head.insert("model".into(), json!(setup.model));
    // Nothing is kept at OpenAI. The model's thoughts come back sealed, and are sent along
    // with the next request so that it can go on from them.
    head.insert("store".into(), json!(false));
    head.insert("include".into(), json!(["reasoning.encrypted_content"]));
    head.insert("max_output_tokens".into(), json!(room.min(most_output)));
    head.insert("reasoning".into(), reasoning);
    head.insert("tools".into(), Value::Array(tools(setup, extras)));
    // Leads requests with the same beginning to the same cache.
    let mut hash = DefaultHasher::new();
    (&setup.system, head["tools"].to_string()).hash(&mut hash);
    head.insert("prompt_cache_key".into(), json!(format!("glider-{:016x}", hash.finish())));
    head
}

fn tools(setup: &Setup, extras: &Extras) -> Vec<Value> {
    let mut tools = Vec::new();
    if setup.screen {
        tools.push(if extras.computer { json!({ "type": "computer" }) } else { own(&screen_tool::tool()) });
    }
    tools.extend(setup.tools.iter().map(own));
    if extras.web {
        tools.push(json!({ "type": "web_search" }));
    }
    tools
}

/// Without `strict: false` OpenAI refuses every schema with an optional field. The input is
/// checked here instead.
fn own(tool: &Tool) -> Value {
    json!({ "type": "function", "name": tool.name, "description": tool.about, "parameters": tool.schema, "strict": false })
}

/// A request over HTTPS, or over a socket.
#[derive(Serialize)]
pub struct Request<'a> {
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<&'static str>,
    #[serde(flatten)]
    pub head: &'a Map<String, Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stream: Option<bool>,
    /// The answer this one follows, if the other side still remembers it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous_response_id: Option<&'a str>,
    /// False only to have the beginning of a conversation read and stored.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generate: Option<bool>,
    pub input: &'a [Value],
}

/// The fixed instructions, the first item of every conversation.
pub fn instructions(system: &str) -> Option<Value> {
    let words = json!([{ "type": "input_text", "text": system }]);
    (!system.trim().is_empty()).then(|| json!({ "type": "message", "role": "developer", "content": words }))
}

/// Turns the mail into items: one answer per call, in the order of the calls, then one
/// message with everything else. `view` learns which pictures the model sees.
///
/// `history` is needed to find the warnings that came with a call, because OpenAI wants
/// them back.
pub fn items(mail: &Mail, history: &[Value], view: &mut View) -> Vec<Value> {
    let mut items = Vec::new();
    let mut content = Vec::new();
    for (call, result) in &mail.results {
        if call.built_in {
            items.push(screen_result(result, history));
            content.extend(report(result).map(|words| json!({ "type": "input_text", "text": words })));
        } else {
            items.push(json!({ "type": "function_call_output", "call_id": result.id, "output": output(result) }));
        }
        if let Some(picture) = &result.picture {
            match call.shows {
                Shows::Everything => view.show(picture),
                Shows::Unknown => view.glance(picture),
                Shows::Part => {}
            }
        }
    }
    for extra in &mail.extras {
        content.push(match extra {
            Extra::Text(words) => json!({ "type": "input_text", "text": words }),
            Extra::Picture(p) => {
                view.glance(p);
                image(p)
            }
        });
    }
    if !content.is_empty() {
        items.push(json!({ "type": "message", "role": "user", "content": content }));
    }
    items
}

fn screen_result(result: &CallResult, history: &[Value]) -> Value {
    let is_its_call = |item: &&Value| item["type"] == "computer_call" && item["call_id"] == result.id.as_str();
    let warnings = history.iter().rev().find(is_its_call).and_then(|call| call["pending_safety_checks"].as_array());
    let picture = result.picture.as_ref().map_or_else(|| BLANK.to_owned(), data_url);
    json!({
        "type": "computer_call_output",
        "call_id": result.id,
        // This only says that the warnings were seen. A call that came with one is never
        // carried out.
        "acknowledged_safety_checks": warnings.cloned().unwrap_or_default(),
        "output": { "type": "computer_screenshot", "image_url": picture, "detail": "original" }
    })
}

/// The answer to the computer tool has no place for words, so they follow in a message.
/// It says who is talking: words from the screen must never pass for the user's.
fn report(result: &CallResult) -> Option<String> {
    let words = result.text.trim();
    let blank = result.picture.is_none();
    if words.is_empty() && !blank && !result.failed {
        return None;
    }
    let mut lines = vec!["[A report from the screen tool, not from the user]"];
    if result.failed {
        lines.push("The last screen actions did not work.");
    }
    if blank {
        lines.push("No new picture was taken. Ignore the blank one.");
    }
    lines.extend((!words.is_empty()).then_some(words));
    Some(lines.join("\n"))
}

fn output(result: &CallResult) -> Value {
    let words = match result.text.trim() {
        "" if result.failed => "It did not work.",
        "" if result.picture.is_none() => "Done.",
        words => words,
    };
    // There is no field for failure, so it has to be said.
    let words = if result.failed { format!("Error: {words}") } else { words.to_owned() };
    let Some(picture) = &result.picture else { return json!(words) };
    let mut parts = Vec::new();
    if !words.is_empty() {
        parts.push(json!({ "type": "input_text", "text": words }));
    }
    parts.push(image(picture));
    json!(parts)
}

fn image(picture: &Picture) -> Value {
    json!({ "type": "input_image", "image_url": data_url(picture), "detail": "original" })
}

/// A picture as text, the way every OpenAI-style service takes it.
pub fn data_url(picture: &Picture) -> String {
    let mut url = format!("data:{};base64,", picture.mime);
    BASE64_STANDARD.encode_string(&picture.bytes, &mut url);
    url
}
