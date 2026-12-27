//! How to talk to Codex: its "app-server", the same door its own apps use.

use std::collections::{BTreeMap, HashMap};

use glider_core::{ChatError, Effort, Picture, Risk, Usage};
use serde_json::{Value, json};

use super::ask::{self, Reply, Wish};
use super::driver::{Step, Tongue};
use super::speech::{Speech, doing, doing_with, file_name, spent, text, trouble};
use crate::{pictures, wording};

const NAME: &str = "Codex";
const SIGN_IN: &str = "Codex is installed but signed out. Open a terminal, type codex, press Enter, and sign in. Then ask Glider again.";

/// What never changes while the program runs.
pub struct Start {
    /// None = whatever the user has set in Codex.
    pub model: Option<String>,
    pub effort: Effort,
    pub prompt: String,
    pub folder: String,
    /// How to start Glider's MCP server.
    pub glider: (String, Vec<String>),
}

/// What we asked Codex, to know what an answer belongs to.
#[derive(Clone, Copy, PartialEq)]
enum Asked {
    Hello,
    Account,
    Thread,
    Turn,
    Steer,
    Stop,
}

/// A question from Codex that waits for the user.
struct Open {
    id: Value,
    method: String,
    params: Value,
}

pub struct Codex {
    start: Start,
    speech: Speech,
    count: u64,
    asked: HashMap<u64, Asked>,
    thread: String,
    /// The running turn. Known only a moment after it was asked for.
    turn: Option<String>,
    working: bool,
    /// Stop as soon as the number of the turn is known.
    stop_soon: bool,
    open: BTreeMap<String, Open>,
    /// Words from the user that could not be added to the running turn.
    more: Vec<String>,
    /// The words on their way into the running turn.
    steering: Option<String>,
    /// The changes to files it has announced, to show them when it asks.
    changes: HashMap<String, String>,
    /// Text that already came in pieces.
    streamed: HashMap<String, usize>,
    last_message: String,
    before: Usage,
    total: Usage,
}

impl Codex {
    pub fn new(start: Start) -> Codex {
        Codex {
            start,
            speech: Speech::default(),
            count: 0,
            asked: HashMap::new(),
            thread: String::new(),
            turn: None,
            working: false,
            stop_soon: false,
            open: BTreeMap::new(),
            more: Vec::new(),
            steering: None,
            changes: HashMap::new(),
            streamed: HashMap::new(),
            last_message: String::new(),
            before: Usage::default(),
            total: Usage::default(),
        }
    }

    fn request(&mut self, what: Asked, method: &str, params: Value) -> Step {
        self.count += 1;
        self.asked.insert(self.count, what);
        Step::Say(json!({"id": self.count, "method": method, "params": params}))
    }

    fn begin_thread(&mut self) -> Step {
        let (command, args) = &self.start.glider;
        // Glider asks the user itself before anything risky, so Codex need not ask as well.
        let hands = json!({"command": command, "args": args, "default_tools_approval_mode": "approve", "startup_timeout_sec": 20, "tool_timeout_sec": 600});
        let mut params = json!({
            "cwd": self.start.folder,
            // Reading is free. Everything else of its own must be asked for.
            "sandbox": "read-only",
            "approvalPolicy": "on-request",
            "developerInstructions": self.start.prompt,
            // Pictures of the screen must not stay behind on the disk.
            "ephemeral": true,
            "serviceName": "glider",
            "config": {"mcp_servers.glider": hands},
        });
        if let Some(model) = &self.start.model {
            params["model"] = model.as_str().into();
        }
        self.request(Asked::Thread, "thread/start", params)
    }

    fn begin_turn(&mut self, words: &str, pictures: &[Picture]) -> Step {
        let mut input = Vec::new();
        for p in pictures {
            input.push(json!({"type": "image", "url": format!("data:{};base64,{}", p.mime, pictures::to_text(p))}));
        }
        input.push(json!({"type": "text", "text": words, "text_elements": []}));
        let effort = match self.start.effort {
            Effort::Quick | Effort::Low => "low",
            Effort::Medium => "medium",
            Effort::High => "high",
            Effort::Extra | Effort::Max => "xhigh",
        };
        (self.turn, self.working, self.stop_soon) = (None, true, false);
        self.request(Asked::Turn, "turn/start", json!({"threadId": self.thread, "input": input, "effort": effort}))
    }

    /// An answer to something we asked.
    fn answered(&mut self, what: Asked, said: &Value) -> Vec<Step> {
        if let Some(error) = said.get("error") {
            return self.refused(what, error);
        }
        let result = &said["result"];
        match what {
            Asked::Hello => vec![
                Step::Say(json!({"method": "initialized"})),
                self.request(Asked::Account, "account/read", json!({"refreshToken": false})),
                self.begin_thread(),
            ],
            Asked::Account if result["account"].is_null() && result["requiresOpenaiAuth"] == true => {
                vec![Step::Done(Err(ChatError::Other(SIGN_IN.into())))]
            }
            Asked::Thread => {
                self.thread = text(&result["thread"], "id").to_string();
                vec![Step::Ready]
            }
            Asked::Turn => self.turn_known(text(&result["turn"], "id").to_string()),
            Asked::Steer => {
                self.steering = None;
                Vec::new()
            }
            Asked::Account | Asked::Stop => Vec::new(),
        }
    }

    fn refused(&mut self, what: Asked, error: &Value) -> Vec<Step> {
        let words = text(error, "message");
        match what {
            Asked::Turn => {
                self.working = false;
                vec![Step::Done(Err(trouble(words, SIGN_IN)))]
            }
            Asked::Hello | Asked::Thread => vec![Step::Done(Err(trouble(words, SIGN_IN)))],
            // The turn ended a moment ago, or is of a kind that can't be changed. The
            // words then start a turn of their own.
            Asked::Steer => {
                self.more.extend(self.steering.take());
                Vec::new()
            }
            // An older Codex may not know the question. The first turn will tell.
            Asked::Account => Vec::new(),
            // Nothing was running any more. `turn/completed` is on its way.
            Asked::Stop => Vec::new(),
        }
    }

    fn turn_known(&mut self, id: String) -> Vec<Step> {
        if self.turn.is_none() && self.working {
            self.turn = Some(id);
        }
        if std::mem::take(&mut self.stop_soon) { self.interrupt() } else { Vec::new() }
    }

    fn interrupt(&mut self) -> Vec<Step> {
        let mut steps = self.say_no_to_all();
        match self.turn.clone() {
            Some(turn) => {
                let params = json!({"threadId": self.thread, "turnId": turn});
                steps.push(self.request(Asked::Stop, "turn/interrupt", params));
            }
            None => self.stop_soon = true,
        }
        steps
    }

    fn say_no_to_all(&mut self) -> Vec<Step> {
        let mut steps = Vec::new();
        for (key, open) in std::mem::take(&mut self.open) {
            steps.push(Step::Say(reply_to(&open, Reply::No)));
            steps.push(Step::Withdraw(key));
        }
        steps
    }

    fn news(&mut self, method: &str, params: &Value) -> Vec<Step> {
        if method == "serverRequest/resolved" {
            let key = params["requestId"].to_string();
            self.open.remove(&key);
            return vec![Step::Withdraw(key)];
        }
        if !self.is_ours(params) {
            return Vec::new();
        }
        if method == "mcpServer/startupStatus/updated" {
            return self.hands(params);
        }
        // Everything else is about a turn. One that is over has nothing more to say.
        if !self.working {
            return Vec::new();
        }
        match method {
            "turn/started" => self.turn_known(text(&params["turn"], "id").to_string()),
            "item/agentMessage/delta" => {
                let piece = text(params, "delta");
                let id = text(params, "itemId");
                if !self.streamed.contains_key(id) {
                    self.speech.pause();
                }
                *self.streamed.entry(id.to_string()).or_default() += piece.len();
                self.speech.add(piece).into_iter().collect()
            }
            "item/started" => self.item_started(&params["item"]),
            "item/completed" => self.item_completed(&params["item"]),
            "thread/tokenUsage/updated" => self.count(&params["tokenUsage"]["total"]),
            "error" if params["willRetry"] == true => vec![doing("Codex lost the connection, trying again".into())],
            "turn/completed" => self.turn_over(&params["turn"]),
            _ => Vec::new(),
        }
    }

    /// Whether this is about our conversation and the turn that runs. Helpers that Codex
    /// sends out have conversations of their own, and those end earlier.
    fn is_ours(&self, params: &Value) -> bool {
        let same = |ours: &str, theirs: &Value| ours.is_empty() || theirs.as_str().is_none_or(|theirs| theirs == ours);
        let turn = self.turn.as_deref().unwrap_or_default();
        same(&self.thread, &params["threadId"]) && same(turn, &params["turnId"]) && same(turn, &params["turn"]["id"])
    }

    /// Without Glider's tools Codex could only talk.
    fn hands(&mut self, params: &Value) -> Vec<Step> {
        if text(params, "name") != "glider" || text(params, "status") != "failed" {
            return Vec::new();
        }
        self.working = false;
        let why = wording::cut(&wording::plain(text(params, "error")), 200);
        vec![Step::Done(Err(ChatError::Other(format!("Codex could not start Glider's tools. Restart Glider and try again. {why}").trim().to_string())))]
    }

    fn item_started(&mut self, item: &Value) -> Vec<Step> {
        let step = match text(item, "type") {
            "commandExecution" => doing_with("Running", text(item, "command")),
            "fileChange" => {
                let changes = item["changes"].as_array().into_iter().flatten();
                let list: Vec<String> = changes.map(|c| format!("{}\n{}", text(c, "path"), text(c, "diff"))).collect();
                self.changes.insert(text(item, "id").to_string(), list.join("\n\n"));
                doing_with("Writing", file_name(text(&item["changes"][0], "path")))
            }
            "mcpToolCall" => doing(wording::title(text(item, "tool"))),
            "webSearch" => doing_with("Searching the web", text(item, "query")),
            _ => return Vec::new(),
        };
        self.speech.pause();
        vec![step]
    }

    fn item_completed(&mut self, item: &Value) -> Vec<Step> {
        if text(item, "type") != "agentMessage" {
            return Vec::new();
        }
        let whole = text(item, "text");
        // Remarks on the way are news, but not the answer.
        if text(item, "phase") != "commentary" {
            self.last_message = whole.to_string();
        }
        if self.streamed.contains_key(text(item, "id")) {
            return Vec::new();
        }
        self.speech.pause();
        self.speech.add(whole).into_iter().collect()
    }

    fn count(&mut self, total: &Value) -> Vec<Step> {
        let number = |name: &str| total[name].as_u64().unwrap_or_default();
        let (read, write) = (number("cachedInputTokens"), number("cacheWriteInputTokens"));
        // OpenAI counts what came from the cache as input too.
        let input = number("inputTokens").saturating_sub(read + write);
        self.total = Usage { input, cache_read: read, cache_write: write, output: number("outputTokens"), cost: 0.0 };
        let since = |now: u64, before: u64| now.saturating_sub(before);
        vec![spent(Usage {
            input: since(self.total.input, self.before.input),
            cache_read: since(self.total.cache_read, self.before.cache_read),
            cache_write: since(self.total.cache_write, self.before.cache_write),
            output: since(self.total.output, self.before.output),
            cost: 0.0,
        })]
    }

    fn turn_over(&mut self, turn: &Value) -> Vec<Step> {
        let mut steps = self.say_no_to_all();
        (self.turn, self.working, self.stop_soon) = (None, false, false);
        self.more.extend(self.steering.take());
        if !self.more.is_empty() {
            self.speech.pause();
            let more = std::mem::take(&mut self.more).join("\n");
            steps.push(self.begin_turn(&more, &[]));
            return steps;
        }
        steps.push(Step::Done(match text(turn, "status") {
            "completed" if self.last_message.trim().is_empty() => Ok(self.speech.answer()),
            "completed" => Ok(self.last_message.trim().to_string()),
            "interrupted" => Err(ChatError::Stopped),
            _ => Err(failure(&turn["error"])),
        }));
        steps
    }

    /// A question from Codex.
    fn wants(&mut self, id: Value, method: &str, params: Value) -> Vec<Step> {
        let wish = match self.wish(method, &params) {
            Some(wish) if self.working => wish,
            // Not in the middle of anything, or something we don't do.
            _ => return vec![Step::Say(decline(&id, method))],
        };
        let open = Open { id, method: method.to_string(), params };
        // Its own tools were approved when the conversation began. Some versions ask all the same.
        if open.method == "mcpServer/elicitation/request" && open.params["serverName"] == "glider" {
            return vec![Step::Say(reply_to(&open, Reply::Yes))];
        }
        let key = open.id.to_string();
        self.open.insert(key.clone(), open);
        vec![Step::Ask { key, wish }]
    }

    fn wish(&self, method: &str, params: &Value) -> Option<Wish> {
        let why = params["reason"].as_str();
        Some(match method {
            "item/commandExecution/requestApproval" | "execCommandApproval" => ask::command(NAME, &command_line(&params["command"]), why),
            "item/fileChange/requestApproval" => {
                let changes = self.changes.get(text(params, "itemId")).map_or("", String::as_str);
                change_files(&format!("{}\n\n{changes}", why.unwrap_or_default()))
            }
            "applyPatchApproval" => {
                let names: Vec<&str> = params["fileChanges"].as_object().into_iter().flatten().map(|(name, _)| name.as_str()).collect();
                change_files(&format!("{}\n\n{}", why.unwrap_or_default(), names.join("\n")))
            }
            "item/permissions/requestApproval" => {
                let detail = format!("{}\n\n{}", why.unwrap_or_default(), wording::fields(&params["permissions"]));
                ask::allow("Let Codex do more on this PC for now?".into(), &detail, "Allow", Risk::Security, format!("permissions {}", params["permissions"]))
            }
            "mcpServer/elicitation/request" if params["_meta"]["codex_approval_kind"] == "mcp_tool_call" => {
                let meta = &params["_meta"];
                let tool = wording::title(text(meta, "tool_name"));
                let title = format!("Let {NAME} do this: {tool}?");
                ask::allow(title, &wording::fields(&meta["tool_params"]), "Allow", Risk::Command, format!("use {} {tool}", params["serverName"]))
            }
            // What is asked for in secret is a password or a key. Those don't go through Glider.
            "item/tool/requestUserInput" => {
                let questions = params["questions"].as_array().filter(|all| all.iter().all(|q| q["isSecret"] != true))?;
                Wish::Ask(questions.iter().map(ask::question).collect())
            }
            _ => return None,
        })
    }
}

impl Tongue for Codex {
    fn hello(&mut self) -> Vec<Step> {
        let me = json!({"name": "glider", "title": "Glider", "version": env!("CARGO_PKG_VERSION")});
        let can = json!({"experimentalApi": false, "requestAttestation": false});
        vec![self.request(Asked::Hello, "initialize", json!({"clientInfo": me, "capabilities": can}))]
    }

    fn ask(&mut self, words: &str, pictures: &[Picture]) -> Vec<Step> {
        self.speech = Speech::default();
        self.last_message.clear();
        self.streamed.clear();
        self.changes.clear();
        self.more.clear();
        self.steering = None;
        self.before = self.total;
        vec![self.begin_turn(words, pictures)]
    }

    fn hear(&mut self, said: Value) -> Vec<Step> {
        let id = said.get("id").filter(|id| !id.is_null()).cloned();
        match (id, said.get("method").and_then(Value::as_str)) {
            (Some(id), Some(method)) => self.wants(id, method, said["params"].clone()),
            (Some(id), None) => match id.as_u64().and_then(|id| self.asked.remove(&id)) {
                Some(what) => self.answered(what, &said),
                None => Vec::new(),
            },
            (None, Some(method)) => self.news(method, &said["params"]),
            (None, None) => Vec::new(),
        }
    }

    fn answer(&mut self, key: &str, reply: Reply) -> Vec<Step> {
        self.open.remove(key).map(|open| Step::Say(reply_to(&open, reply))).into_iter().collect()
    }

    fn steer(&mut self, more: &str) -> Vec<Step> {
        let Some(turn) = self.turn.clone().filter(|_| self.steering.is_none()) else {
            self.more.push(more.to_string());
            return Vec::new();
        };
        self.steering = Some(more.to_string());
        let input = json!([{"type": "text", "text": more, "text_elements": []}]);
        let params = json!({"threadId": self.thread, "expectedTurnId": turn, "input": input});
        vec![self.request(Asked::Steer, "turn/steer", params)]
    }

    fn stop(&mut self) -> Vec<Step> {
        self.more.clear();
        self.steering = None;
        if !self.working {
            return vec![Step::Done(Err(ChatError::Stopped))];
        }
        self.interrupt()
    }

    fn sign_in(&self) -> String {
        SIGN_IN.into()
    }
}

fn change_files(detail: &str) -> Wish {
    ask::allow(format!("Let {NAME} change these files?"), detail, "Allow", Risk::Command, "change files".into())
}

/// Older versions send the command as a list of words.
fn command_line(command: &Value) -> String {
    match command {
        Value::Array(words) => words.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" "),
        other => other.as_str().unwrap_or_default().to_string(),
    }
}

/// The user's answer, in the words each kind of question expects.
fn reply_to(open: &Open, reply: Reply) -> Value {
    let yes = reply != Reply::No;
    let result = match open.method.as_str() {
        "execCommandApproval" | "applyPatchApproval" if yes => json!({"decision": "approved"}),
        "execCommandApproval" | "applyPatchApproval" => json!({"decision": {"denied": {"rejection": "The user said no."}}}),
        "item/permissions/requestApproval" => {
            let granted = if yes { open.params["permissions"].clone() } else { json!({}) };
            json!({"permissions": granted, "scope": "turn"})
        }
        "mcpServer/elicitation/request" => json!({"action": if yes { "accept" } else { "decline" }, "content": if yes { json!({}) } else { Value::Null }, "_meta": null}),
        "item/tool/requestUserInput" => {
            let said = if let Reply::Said(said) = reply { said } else { Vec::new() };
            let ids = open.params["questions"].as_array().into_iter().flatten().map(|q| text(q, "id").to_string());
            let answers: serde_json::Map<String, Value> = ids.zip(said).map(|(id, said)| (id, json!({"answers": [said]}))).collect();
            json!({"answers": answers})
        }
        _ => json!({"decision": if yes { "accept" } else { "decline" }}),
    };
    json!({"id": open.id, "result": result})
}

/// "No" to something we don't do or don't know. Leaving it unanswered would block Codex.
fn decline(id: &Value, method: &str) -> Value {
    let known = ["requestApproval", "elicitation/request", "requestUserInput", "execCommandApproval", "applyPatchApproval"];
    if known.iter().any(|k| method.ends_with(k)) {
        return reply_to(&Open { id: id.clone(), method: method.into(), params: Value::Null }, Reply::No);
    }
    json!({"id": id, "error": {"code": -32601, "message": "Glider does not do this."}})
}

fn failure(error: &Value) -> ChatError {
    let words = text(error, "message");
    let info = &error["codexErrorInfo"];
    // Either a plain word, or an object with one field that is the word.
    let kind = info.as_str().or_else(|| info.as_object().and_then(|o| o.keys().next()).map(String::as_str)).unwrap_or_default();
    let shown = || wording::cut(&wording::plain(words), 400);
    match kind {
        "unauthorized" => ChatError::Other(SIGN_IN.into()),
        "contextWindowExceeded" => ChatError::Full,
        "rateLimitExceeded" | "serverOverloaded" | "flexUnavailable" | "policyCapacityUnavailable" => ChatError::Busy(60),
        "httpConnectionFailed" | "responseStreamConnectionFailed" | "responseStreamDisconnected" | "responseTooManyFailedAttempts" => {
            ChatError::Offline(shown())
        }
        kind if kind.ends_with("LimitExceeded") || kind.ends_with("BudgetExceeded") => ChatError::Money(shown()),
        _ => trouble(words, SIGN_IN),
    }
}

#[cfg(test)]
#[path = "codex_tests.rs"]
mod tests;
