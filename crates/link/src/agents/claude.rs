//! How to talk to Claude Code: one JSON message per line, the way its own SDK does.

use std::collections::BTreeMap;
use std::hash::{BuildHasher, Hasher, RandomState};

use glider_core::{ChatError, Picture, Risk, Usage};
use serde_json::{Value, json};

use super::ask::{self, Reply, Wish};
use super::driver::{Step, Tongue};
use super::speech::{Speech, doing, doing_with, file_name, spent, text, trouble, website};
use crate::{pictures, wording};

const NAME: &str = "Claude Code";
pub const SIGN_IN: &str =
    "Claude Code is installed but signed out. Open a terminal, type claude, press Enter, and sign in. Then ask Glider again.";
/// The name Glider's tools have inside Claude Code.
const OURS: &str = "mcp__glider__";
const HELLO: &str = "hello";

#[derive(Default)]
pub struct Claude {
    speech: Speech,
    /// The number of the message that is being answered.
    current: Option<String>,
    /// It says which message a result belongs to.
    names_messages: bool,
    /// What was streamed since the last finished piece of text.
    streamed: String,
    /// Questions that wait for the user, by the number of the request, with what the
    /// tool was going to get.
    open: BTreeMap<String, Value>,
    /// Said by the user in the middle of a request. It comes right after the interruption.
    more: Option<String>,
    /// What is running was told to stop and has not ended yet.
    stopping: bool,
    stops: u32,
    /// What the program had cost before this request, in dollars.
    paid: f64,
    /// Paid by the token, and not with a subscription.
    by_token: bool,
    spent: Usage,
}

impl Claude {
    fn message(&mut self, words: &str, pictures: &[Picture]) -> Step {
        let id = random_id();
        let mut content = Vec::new();
        for p in pictures {
            let source = json!({"type": "base64", "media_type": p.mime, "data": pictures::to_text(p)});
            content.push(json!({"type": "image", "source": source}));
        }
        content.push(json!({"type": "text", "text": words}));
        let message = json!({"type": "user", "uuid": id, "message": {"role": "user", "content": content}, "parent_tool_use_id": null});
        self.current = Some(id);
        self.stopping = false;
        self.streamed.clear();
        Step::Say(message)
    }

    /// Says no to every open question and interrupts what is running.
    fn interrupt(&mut self) -> Vec<Step> {
        self.stopping = true;
        self.stops += 1;
        let mut steps = Vec::new();
        for key in std::mem::take(&mut self.open).into_keys() {
            steps.push(Step::Say(refusal(&key)));
            steps.push(Step::Withdraw(key));
        }
        let id = format!("stop_{}", self.stops);
        steps.push(Step::Say(json!({"type": "control_request", "request_id": id, "request": {"subtype": "interrupt"}})));
        steps
    }

    fn system(&mut self, said: &Value) -> Vec<Step> {
        match text(said, "subtype") {
            "init" => {
                self.by_token = !matches!(text(said, "apiKeySource"), "" | "none" | "oauth");
                let hands = said["mcp_servers"].as_array().into_iter().flatten().find(|s| s["name"] == "glider");
                if hands.is_some_and(|s| s["status"] == "failed") {
                    let mut steps = self.interrupt();
                    self.current = None;
                    steps.push(Step::Done(Err(ChatError::Other("Claude Code could not start Glider's tools. Restart Glider and try again.".into()))));
                    return steps;
                }
                Vec::new()
            }
            "api_retry" => vec![doing(format!("Claude is busy, trying again ({} of {})", said["attempt"], said["max_retries"]))],
            _ => Vec::new(),
        }
    }

    fn streaming(&mut self, event: &Value) -> Vec<Step> {
        match text(event, "type") {
            "message_start" => self.streamed.clear(),
            "content_block_delta" => {
                let piece = text(&event["delta"], "text");
                self.streamed.push_str(piece);
                return self.speech.add(piece).into_iter().collect();
            }
            _ => {}
        }
        Vec::new()
    }

    fn finished_pieces(&mut self, content: &Value) -> Vec<Step> {
        let mut steps = Vec::new();
        for piece in content.as_array().into_iter().flatten() {
            match text(piece, "type") {
                // Older versions, and short answers of its own, are not streamed.
                "text" if !self.streamed.contains(text(piece, "text").trim()) => {
                    self.speech.pause();
                    steps.extend(self.speech.add(text(piece, "text")));
                }
                "tool_use" => {
                    self.speech.pause();
                    steps.push(busy_with(text(piece, "name"), &piece["input"]));
                }
                _ => {}
            }
        }
        steps
    }

    fn asked(&mut self, said: &Value) -> Vec<Step> {
        let (id, request) = (text(said, "request_id").to_string(), &said["request"]);
        if request["subtype"] != "can_use_tool" {
            let answer = json!({"subtype": "error", "request_id": id, "error": "Glider does not do this."});
            return vec![Step::Say(json!({"type": "control_response", "response": answer}))];
        }
        let (tool, input) = (text(request, "tool_name"), &request["input"]);
        // The user has pressed stop, or has asked for nothing at all.
        if self.stopping || self.current.is_none() {
            return vec![Step::Say(refusal(&id))];
        }
        // Glider asks the user itself before anything risky.
        if tool.starts_with(OURS) {
            return vec![Step::Say(permission(&id, input.clone()))];
        }
        self.open.insert(id.clone(), input.clone());
        vec![Step::Ask { key: id, wish: wish(tool, input) }]
    }

    fn finished(&mut self, said: &Value) -> Vec<Step> {
        let Some(current) = &self.current else { return Vec::new() };
        let named = said["user_message_uuids"].as_array().into_iter().flatten().chain([&said["user_message_uuid"]]);
        let named: Vec<&str> = named.filter_map(Value::as_str).collect();
        let ours = named.contains(&current.as_str());
        self.names_messages |= ours;
        // Work it left running in the background can end in an answer nobody asked for.
        // Versions that never say what they answer are believed, and so is an ending
        // without a name right after it was told to stop.
        let nameless_end = named.is_empty() && (self.stopping || !self.names_messages);
        if !ours && !nameless_end {
            return Vec::new();
        }
        self.open.clear();
        self.count(said);
        if let Some(more) = self.more.take() {
            self.speech.pause();
            return vec![self.message(&more, &[])];
        }
        self.current = None;
        let result = if said["is_error"] == true || said["subtype"] != "success" {
            let listed: Vec<&str> = said["errors"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            let words = if text(said, "result").is_empty() { listed.join(" ") } else { text(said, "result").to_string() };
            Err(match text(said, "subtype") {
                "error_max_turns" => ChatError::Other("Claude Code stopped because this took too many steps.".into()),
                "error_max_budget_usd" => ChatError::Money("Claude Code reached the most it may spend.".into()),
                _ => trouble(&words, SIGN_IN),
            })
        } else {
            let result = text(said, "result").trim();
            Ok(if result.is_empty() { self.speech.answer() } else { result.to_string() })
        };
        vec![spent(self.spent), Step::Done(result)]
    }

    fn count(&mut self, said: &Value) {
        let (used, number) = (&said["usage"], |v: &Value| v.as_u64().unwrap_or_default());
        let total = said["total_cost_usd"].as_f64().unwrap_or(self.paid);
        self.spent += Usage {
            input: number(&used["input_tokens"]),
            cache_read: number(&used["cache_read_input_tokens"]),
            cache_write: number(&used["cache_creation_input_tokens"]),
            output: number(&used["output_tokens"]),
            // With a subscription this is only what it would have cost.
            cost: if self.by_token { (total - self.paid).max(0.0) } else { 0.0 },
        };
        self.paid = total;
    }
}

impl Tongue for Claude {
    fn hello(&mut self) -> Vec<Step> {
        vec![Step::Say(json!({"type": "control_request", "request_id": HELLO, "request": {"subtype": "initialize", "hooks": null}}))]
    }

    fn ask(&mut self, words: &str, pictures: &[Picture]) -> Vec<Step> {
        self.speech = Speech::default();
        self.spent = Usage::default();
        self.more = None;
        vec![self.message(words, pictures)]
    }

    fn hear(&mut self, said: Value) -> Vec<Step> {
        // The helpers it sends out talk to it and not to us.
        let ours = said["parent_tool_use_id"].is_null();
        match text(&said, "type") {
            "control_response" if said["response"]["request_id"] == HELLO => match text(&said["response"], "subtype") {
                "error" => vec![Step::Done(Err(trouble(text(&said["response"], "error"), SIGN_IN)))],
                _ => vec![Step::Ready],
            },
            "control_request" => self.asked(&said),
            "control_cancel_request" => {
                let key = text(&said, "request_id").to_string();
                self.open.remove(&key);
                vec![Step::Withdraw(key)]
            }
            "system" => self.system(&said),
            "stream_event" if ours => self.streaming(&said["event"]),
            "assistant" if ours && said["error"].is_null() => self.finished_pieces(&said["message"]["content"]),
            "result" => self.finished(&said),
            _ => Vec::new(),
        }
    }

    fn answer(&mut self, key: &str, reply: Reply) -> Vec<Step> {
        let Some(input) = self.open.remove(key) else { return Vec::new() };
        let answer = match reply {
            Reply::Yes => permission(key, input),
            Reply::No => refusal(key),
            Reply::Said(said) => {
                let questions = input["questions"].as_array().into_iter().flatten().map(|q| text(q, "question").to_string());
                let answers: serde_json::Map<String, Value> = questions.zip(said.into_iter().map(Value::from)).collect();
                permission(key, json!({"questions": input["questions"], "answers": answers}))
            }
        };
        vec![Step::Say(answer)]
    }

    fn steer(&mut self, more: &str) -> Vec<Step> {
        if let Some(waiting) = &mut self.more {
            // The interruption is already on its way.
            waiting.push('\n');
            waiting.push_str(more);
            return Vec::new();
        }
        self.more = Some(more.to_string());
        self.interrupt()
    }

    fn stop(&mut self) -> Vec<Step> {
        self.more = None;
        if self.current.is_none() {
            return vec![Step::Done(Err(ChatError::Stopped))];
        }
        self.interrupt()
    }

    fn sign_in(&self) -> String {
        SIGN_IN.into()
    }
}

fn permission(id: &str, input: Value) -> Value {
    let input = if input.is_object() { input } else { json!({}) };
    json!({"type": "control_response", "response": {"subtype": "success", "request_id": id, "response": {"behavior": "allow", "updatedInput": input}}})
}

fn refusal(id: &str) -> Value {
    let message = "The user said no. Do not try to do the same thing another way. If you need it, tell them why.";
    json!({"type": "control_response", "response": {"subtype": "success", "request_id": id, "response": {"behavior": "deny", "message": message}}})
}

/// What it is doing, in a few words.
fn busy_with(tool: &str, input: &Value) -> Step {
    let field = |name: &str| text(input, name);
    match tool {
        "Bash" | "PowerShell" => doing_with("Running", field("command")),
        "Read" | "NotebookRead" => doing_with("Reading", file_name(field("file_path"))),
        "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => doing_with("Writing", file_name(first(input, &["file_path", "notebook_path"]))),
        "Glob" | "Grep" => doing_with("Looking for", field("pattern")),
        "WebSearch" => doing_with("Searching the web", field("query")),
        "WebFetch" => doing_with("Reading", website(field("url"))),
        "Task" | "Agent" => doing_with("Working on", field("description")),
        "AskUserQuestion" => doing("Waiting for you".into()),
        "TodoWrite" | "ToolSearch" => doing("Planning".into()),
        _ => doing(wording::title(tool.rsplit("__").next().unwrap_or(tool))),
    }
}

/// The question for the user when Claude Code wants to use one of its own tools.
fn wish(tool: &str, input: &Value) -> Wish {
    let field = |name: &str| text(input, name);
    match tool {
        "AskUserQuestion" => Wish::Ask(input["questions"].as_array().into_iter().flatten().map(ask::question).collect()),
        "Bash" | "PowerShell" => ask::command(NAME, field("command"), input["description"].as_str()),
        "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => {
            let new = first(input, &["new_string", "content", "new_source"]);
            let detail = format!("{}\n\n{new}", first(input, &["file_path", "notebook_path"]));
            ask::allow(format!("Let {NAME} change this file?"), &detail, "Allow", Risk::Command, "change files".into())
        }
        "Read" | "NotebookRead" | "Glob" | "Grep" | "LS" => {
            let place = first(input, &["file_path", "notebook_path", "path", "pattern"]);
            ask::allow(format!("Let {NAME} read this?"), place, "Allow", Risk::Command, format!("read {place}"))
        }
        "WebFetch" => {
            let site = website(field("url"));
            ask::allow(format!("Let {NAME} open {}?", wording::cut(&wording::plain(site), 60)), field("url"), "Allow", Risk::Command, format!("open {site}"))
        }
        _ => {
            let title = wording::title(tool.rsplit("__").next().unwrap_or(tool));
            ask::allow(format!("Let {NAME} do this: {title}?"), &wording::fields(input), "Allow", Risk::Command, format!("use {tool}"))
        }
    }
}

/// The first of these fields that is there.
fn first<'a>(input: &'a Value, names: &[&str]) -> &'a str {
    names.iter().map(|n| text(input, n)).find(|t| !t.is_empty()).unwrap_or_default()
}

/// A number no other message has, in the form Claude Code expects (a random UUID).
fn random_id() -> String {
    // Every RandomState has secret keys of its own, so even the hash of nothing is new.
    let part = || RandomState::new().build_hasher().finish();
    let (a, b) = (part(), part());
    format!("{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}", a >> 32, a >> 16 & 0xFFFF, a & 0xFFF, b >> 48 & 0x3FFF | 0x8000, b & 0xFFFF_FFFF_FFFF)
}

#[cfg(test)]
#[path = "claude_tests.rs"]
mod tests;
