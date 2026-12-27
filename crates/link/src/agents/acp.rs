//! How to talk to any agent that speaks the Agent Client Protocol, version 1:
//! Gemini CLI, Copilot, opencode, Cursor and many more.

use std::collections::{BTreeMap, HashMap};

use glider_core::{ChatError, Picture, Risk, Usage};
use serde_json::{Value, json};

use super::ask::{self, Reply, Wish};
use super::driver::{Step, Tongue};
use super::speech::{Speech, doing, spent, text, trouble};
use crate::wording;

const VERSION: u64 = 1;
const SIGN_IN_NEEDED: i64 = -32000;

/// What never changes while the program runs.
pub struct Start {
    /// "Gemini CLI"
    pub name: String,
    /// What the user types in a terminal to sign in: "gemini".
    pub command: String,
    pub prompt: String,
    pub folder: String,
    /// How to start Glider's MCP server.
    pub glider: (String, Vec<String>),
}

#[derive(Clone, Copy, PartialEq)]
enum Asked {
    Hello,
    Session,
    Prompt,
}

/// A question that waits for the user, with the answer for yes and for no.
struct Open {
    id: Value,
    yes: Option<String>,
    no: Option<String>,
}

pub struct Acp {
    start: Start,
    speech: Speech,
    count: u64,
    asked: HashMap<u64, Asked>,
    session: String,
    /// It understands pictures.
    sees: bool,
    /// Our instructions still have to be told, together with the first request.
    untold: bool,
    working: bool,
    /// What is running was told to stop and has not ended yet.
    stopping: bool,
    open: BTreeMap<String, Open>,
    more: Option<String>,
    /// What each running tool is called, because later messages only give its number.
    tools: HashMap<String, String>,
    /// Dollars the session had cost before this request, and until now.
    paid: (f64, f64),
}

impl Acp {
    pub fn new(start: Start) -> Acp {
        Acp {
            start,
            speech: Speech::default(),
            count: 0,
            asked: HashMap::new(),
            session: String::new(),
            sees: false,
            untold: true,
            working: false,
            stopping: false,
            open: BTreeMap::new(),
            more: None,
            tools: HashMap::new(),
            paid: (0.0, 0.0),
        }
    }

    fn request(&mut self, what: Asked, method: &str, params: Value) -> Step {
        self.count += 1;
        self.asked.insert(self.count, what);
        Step::Say(json!({"jsonrpc": "2.0", "id": self.count, "method": method, "params": params}))
    }

    fn begin_session(&mut self, able: &Value) -> Step {
        self.sees = able["promptCapabilities"]["image"] == true;
        let (command, args) = &self.start.glider;
        let mut params = json!({
            "cwd": self.start.folder,
            "mcpServers": [{"name": "glider", "command": command, "args": args, "env": []}],
        });
        if !able["sessionCapabilities"]["systemPrompt"].is_null() {
            params["systemPrompt"] = json!({"mode": "append", "content": [{"type": "text", "text": self.start.prompt}]});
            self.untold = false;
        }
        self.request(Asked::Session, "session/new", params)
    }

    fn prompt(&mut self, words: &str, pictures: &[Picture]) -> Step {
        let mut parts = Vec::new();
        if std::mem::take(&mut self.untold) {
            parts.push(json!({"type": "text", "text": format!("[How to work in this conversation:\n{}\n]", self.start.prompt)}));
        }
        if self.sees {
            parts.extend(pictures.iter().map(|p| json!({"type": "image", "mimeType": p.mime, "data": crate::pictures::to_text(p)})));
        } else if !pictures.is_empty() {
            parts.push(json!({"type": "text", "text": "[A picture of the screen could not be passed on. Use Glider's tools to look at it.]"}));
        }
        parts.push(json!({"type": "text", "text": words}));
        (self.working, self.stopping) = (true, false);
        self.request(Asked::Prompt, "session/prompt", json!({"sessionId": self.session, "prompt": parts}))
    }

    fn answered(&mut self, what: Asked, said: &Value) -> Vec<Step> {
        if let Some(error) = said.get("error") {
            let mut steps = self.say_no_to_all();
            self.working = false;
            // Some agents answer an interruption with an error. The user's new words still count.
            steps.push(self.go_on().unwrap_or_else(|| Step::Done(Err(self.failure(error)))));
            return steps;
        }
        let result = &said["result"];
        match what {
            Asked::Hello if result["protocolVersion"] != VERSION => {
                let words = format!("{} speaks another version of the agent protocol than Glider.", self.start.name);
                vec![Step::Done(Err(ChatError::Other(words)))]
            }
            Asked::Hello => vec![self.begin_session(&result["agentCapabilities"])],
            Asked::Session => {
                self.session = text(result, "sessionId").to_string();
                vec![Step::Ready]
            }
            Asked::Prompt => self.finished(result),
        }
    }

    /// Few agents say how much they used. Those that do say it at the end.
    fn used(&self, result: &Value) -> Option<Step> {
        let number = |name: &str| result["usage"][name].as_u64().unwrap_or_default();
        let (input, output) = (number("inputTokens"), number("outputTokens"));
        let cost = (self.paid.1 - self.paid.0).max(0.0);
        let usage = Usage { input, cache_read: number("cachedReadTokens"), cache_write: number("cachedWriteTokens"), output, cost };
        (input + output > 0).then(|| spent(usage))
    }

    fn failure(&self, error: &Value) -> ChatError {
        if error["code"] == SIGN_IN_NEEDED {
            return ChatError::Other(self.sign_in());
        }
        // The real reason is often only in the details.
        let details = match &error["data"] {
            Value::String(s) => s.as_str(),
            data => data["details"].as_str().or(data["message"].as_str()).unwrap_or_default(),
        };
        trouble(format!("{} {details}", text(error, "message")).trim(), &self.sign_in())
    }

    fn finished(&mut self, result: &Value) -> Vec<Step> {
        let mut steps = self.say_no_to_all();
        self.working = false;
        if let Some(next) = self.go_on() {
            steps.push(next);
            return steps;
        }
        let answer = self.speech.answer();
        let name = &self.start.name;
        steps.extend(self.used(result));
        steps.push(Step::Done(match text(result, "stopReason") {
            "cancelled" => Err(ChatError::Stopped),
            "refusal" => Err(ChatError::Other(format!("{name} refused to do this."))),
            "max_turn_requests" => Err(ChatError::Other(format!("{name} stopped because this took too many steps."))),
            "max_tokens" if answer.is_empty() => Err(ChatError::Full),
            _ => Ok(answer),
        }));
        steps
    }

    /// What was interrupted has ended. Now comes what the user said in the meantime.
    fn go_on(&mut self) -> Option<Step> {
        let more = self.more.take()?;
        self.speech.pause();
        Some(self.prompt(&more, &[]))
    }

    fn update(&mut self, update: &Value) -> Vec<Step> {
        match text(update, "sessionUpdate") {
            "agent_message_chunk" => self.speech.add(text(&update["content"], "text")).into_iter().collect(),
            "tool_call" | "tool_call_update" => self.tool(update),
            "usage_update" => {
                let cost = &update["cost"];
                let Some(total) = cost["amount"].as_f64().filter(|_| cost["currency"] == "USD") else { return Vec::new() };
                self.paid.1 = total;
                vec![spent(Usage { cost: (total - self.paid.0).max(0.0), ..Usage::default() })]
            }
            _ => Vec::new(),
        }
    }

    fn tool(&mut self, update: &Value) -> Vec<Step> {
        self.speech.pause();
        let id = text(update, "toolCallId").to_string();
        let title = wording::cut(&wording::plain(text(update, "title").lines().next().unwrap_or_default()), 80);
        if title.is_empty() || self.tools.get(&id) == Some(&title) {
            return Vec::new();
        }
        self.tools.insert(id, title.clone());
        vec![doing(title)]
    }

    fn wants(&mut self, id: Value, method: &str, params: &Value) -> Vec<Step> {
        if method != "session/request_permission" {
            // We promised none of these, but an unanswered question would block the agent.
            let error = json!({"code": -32601, "message": "Glider does not do this."});
            return vec![Step::Say(json!({"jsonrpc": "2.0", "id": id, "error": error}))];
        }
        let options = params["options"].as_array().map_or(&[][..], Vec::as_slice);
        // The order and the wording are up to the agent. Only the kind can be trusted.
        let of_kind = |kind: &str| options.iter().find(|o| o["kind"] == kind).map(|o| text(o, "optionId").to_string());
        let open = Open { id, yes: of_kind("allow_once").or_else(|| of_kind("allow_always")), no: of_kind("reject_once") };
        // The user has pressed stop, or has asked for nothing at all.
        if self.stopping || !self.working {
            return vec![Step::Say(cancelled(&open.id))];
        }
        let call = &params["toolCall"];
        if is_ours(call) {
            return vec![Step::Say(reply_to(&open, true))];
        }
        let for_ever = of_kind("allow_once").is_none();
        let key = open.id.to_string();
        self.open.insert(key.clone(), open);
        vec![Step::Ask { key, wish: self.wish(call, for_ever) }]
    }

    fn wish(&self, call: &Value, for_ever: bool) -> Wish {
        let name = &self.start.name;
        let known = self.tools.get(text(call, "toolCallId")).map_or("", String::as_str);
        let title = Some(text(call, "title")).filter(|t| !t.is_empty()).unwrap_or(known);
        let input = wording::fields(&call["rawInput"]);
        let places: Vec<&str> = call["locations"].as_array().into_iter().flatten().map(|l| text(l, "path")).collect();
        let warning = if for_ever { "\n\nIt will not ask again for this kind of thing." } else { "" };
        let detail = [title, input.as_str(), &places.join("\n")].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join("\n\n") + warning;
        let (question, risk) = match text(call, "kind") {
            "execute" => {
                let line = call["rawInput"]["command"].as_str().unwrap_or(title);
                return ask::command(name, line, Some(&format!("{}{warning}", text(&call["rawInput"], "description"))));
            }
            "delete" => ("delete this", Risk::Delete),
            "edit" | "move" => ("change this", Risk::Command),
            "read" | "search" => ("read this", Risk::Command),
            "fetch" => ("open this", Risk::Command),
            _ => ("do this", Risk::Command),
        };
        // Another file is the same kind of change. A deletion or an unknown tool is asked about
        // each time, and its title is the program's own words, so it decides nothing.
        let kind = match question {
            "change this" => "change files".to_string(),
            "read this" => format!("read {detail}"),
            "open this" => format!("open {detail}"),
            _ => String::new(),
        };
        ask::allow(format!("Let {name} {question}?"), &detail, "Allow", risk, kind)
    }

    fn say_no_to_all(&mut self) -> Vec<Step> {
        let mut steps = Vec::new();
        for (key, open) in std::mem::take(&mut self.open) {
            steps.push(Step::Say(cancelled(&open.id)));
            steps.push(Step::Withdraw(key));
        }
        steps
    }

    fn cancel(&mut self) -> Vec<Step> {
        self.stopping = true;
        let mut steps = vec![Step::Say(json!({"jsonrpc": "2.0", "method": "session/cancel", "params": {"sessionId": self.session}}))];
        steps.extend(self.say_no_to_all());
        steps
    }
}

impl Tongue for Acp {
    fn hello(&mut self) -> Vec<Step> {
        let able = json!({"fs": {"readTextFile": false, "writeTextFile": false}, "terminal": false});
        let me = json!({"name": "glider", "title": "Glider", "version": env!("CARGO_PKG_VERSION")});
        vec![self.request(Asked::Hello, "initialize", json!({"protocolVersion": VERSION, "clientCapabilities": able, "clientInfo": me}))]
    }

    fn ask(&mut self, words: &str, pictures: &[Picture]) -> Vec<Step> {
        self.speech = Speech::default();
        self.more = None;
        self.tools.clear();
        self.paid.0 = self.paid.1;
        vec![self.prompt(words, pictures)]
    }

    fn hear(&mut self, said: Value) -> Vec<Step> {
        let id = said.get("id").filter(|id| !id.is_null()).cloned();
        match (id, said.get("method").and_then(Value::as_str)) {
            (Some(id), Some(method)) => self.wants(id, method, &said["params"]),
            (Some(id), None) => match id.as_u64().and_then(|id| self.asked.remove(&id)) {
                Some(what) => self.answered(what, &said),
                None => Vec::new(),
            },
            // Helpers it sends out may have sessions of their own.
            (None, Some("session/update")) if self.working && said["params"]["sessionId"] == self.session.as_str() => {
                self.update(&said["params"]["update"])
            }
            _ => Vec::new(),
        }
    }

    fn answer(&mut self, key: &str, reply: Reply) -> Vec<Step> {
        self.open.remove(key).map(|open| Step::Say(reply_to(&open, reply != Reply::No))).into_iter().collect()
    }

    fn steer(&mut self, more: &str) -> Vec<Step> {
        if let Some(waiting) = &mut self.more {
            // The interruption is already on its way.
            waiting.push('\n');
            waiting.push_str(more);
            return Vec::new();
        }
        self.more = Some(more.to_string());
        self.cancel()
    }

    fn stop(&mut self) -> Vec<Step> {
        self.more = None;
        if !self.working {
            return vec![Step::Done(Err(ChatError::Stopped))];
        }
        self.cancel()
    }

    fn sign_in(&self) -> String {
        let (name, command) = (&self.start.name, &self.start.command);
        format!("{name} is installed but signed out. Open a terminal, type {command}, press Enter, and sign in. Then ask Glider again.")
    }
}

/// Glider asks the user itself before anything risky, so its own tools need no second yes.
/// Not every agent says which server a tool belongs to. Gemini says it in the title.
fn is_ours(call: &Value) -> bool {
    // A command could be written to look like one of ours, but its kind gives it away:
    // that comes from the agent and not from the model.
    let could_be = matches!(text(call, "kind"), "" | "other" | "read");
    let name = text(call, "name");
    let named = ["mcp__glider__", "glider__", "glider/", "glider_", "glider-"].iter().any(|ours| name.starts_with(ours));
    could_be && (named || text(call, "title").ends_with("(glider MCP Server)"))
}

fn reply_to(open: &Open, yes: bool) -> Value {
    match if yes { &open.yes } else { &open.no } {
        Some(option) => json!({"jsonrpc": "2.0", "id": open.id, "result": {"outcome": {"outcome": "selected", "optionId": option}}}),
        // There is no such choice. This is the only other way to say no.
        None => cancelled(&open.id),
    }
}

fn cancelled(id: &Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": {"outcome": {"outcome": "cancelled"}}})
}

#[cfg(test)]
#[path = "acp_tests.rs"]
mod tests;
