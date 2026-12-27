//! Claude Code, Codex and an ACP agent. All three follow the same script, chosen by the
//! words of the request, and differ only in how they say it.

use std::fs::File;
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};
use std::{env, fs, process, thread};

use serde_json::{Value, json};

use crate::{family, listen, raw, send};

/// How one kind of agent says things.
trait Voice {
    fn say(&mut self, piece: &str);
    /// Asks to run a command.
    fn may_i(&mut self, command: &str);
    /// The user's answer, if this message is one.
    fn allowed(&self, heard: &Value) -> Option<bool>;
    /// Words added to the running request, if this message brings any.
    fn more(&mut self, heard: &Value) -> Option<String>;
    fn is_stop(&self, heard: &Value) -> bool;
    fn done(&mut self, text: &str);
    fn stopped(&mut self);
}

struct Request {
    words: String,
    /// "image/png 1234", or empty.
    picture: String,
}

/// Lives as long as the program does. Nobody else can delete the file while it is open,
/// which is how a test sees that the program is really gone.
pub fn sign_of_life(name: &str) -> Option<File> {
    let file = format!("../{name}-{}", process::id());
    File::options().write(true).create(true).truncate(true).share_mode(0).open(file).ok()
}

/// A test can put a file there to play a program that is signed out.
fn signed_out() -> bool {
    Path::new("../signed-out").exists()
}

fn act(voice: &mut dyn Voice, heard: &Receiver<Value>, request: &Request, count: u32) {
    // The last line counts. What was said before the program had to be started again
    // stands above it.
    let words = request.words.lines().last().unwrap_or_default();
    match words {
        "hello" => {
            voice.say("Hel");
            voice.say("lo!");
            voice.done(&format!("Hello! ({count})"));
        }
        "repeat" => voice.done(&request.words),
        "picture" => voice.done(&request.picture),
        "setup" => {
            let args: Vec<String> = env::args().skip(1).collect();
            let folder = env::current_dir().map(|d| d.display().to_string()).unwrap_or_default();
            let nested = env::var_os("CLAUDECODE").is_some();
            let no_thinking = env::var_os("CLAUDE_CODE_DISABLE_THINKING").is_some();
            voice.done(&json!({"args": args, "folder": folder, "nested": nested, "console": family::on_our_console(), "no_thinking": no_thinking}).to_string());
        }
        "ask" | "ask twice" => {
            let times = if words == "ask" { 1 } else { 2 };
            let answers: Vec<&str> = (0..times).filter_map(|_| ask(voice, heard)).collect();
            if answers.len() == times {
                voice.done(&answers.join(", "));
            }
        }
        "slow" => slow(voice, heard),
        // Works for a while and shows only that it does. Not one word of it is for the user.
        "think" => {
            for _ in 0..70 {
                let delta = json!({"type": "content_block_delta", "index": 0, "delta": {"type": "thinking_delta", "thinking": "hm"}});
                send(&json!({"type": "stream_event", "event": delta, "parent_tool_use_id": null, "session_id": "s"}));
                thread::sleep(Duration::from_millis(100));
            }
            voice.done("thought");
        }
        // Hangs. It hears nothing, not even that Glider has gone.
        "deaf" => {
            voice.say(".");
            let _hung = sign_of_life("hung");
            thread::sleep(Duration::from_secs(60));
        }
        "noise" => {
            raw(b"npm warn deprecated something@1.0.0\n{\"type\":\n\n\x1b[31mred\x1b[0m\n");
            // Longer than Glider is willing to read.
            raw(&vec![b'x'; 33 * 1024 * 1024]);
            raw(b"\n");
            voice.done("still fine");
        }
        "open an app" => {
            family::start("window");
            family::start("helper");
            voice.done("Opened.");
        }
        "leave" => {
            voice.done("Goodbye.");
            process::exit(0);
        }
        "die" | "die badly" => {
            voice.say("Let me ");
            if words == "die badly" {
                family::start_clinging();
            }
            eprintln!("\x1b[31mError: out of memory\x1b[0m");
            process::exit(3);
        }
        "flood" => {
            for i in 0..20_000 {
                voice.say(&format!("{i} "));
            }
            voice.done("flooded");
        }
        other => voice.done(&format!("I don't know {other:?}.")),
    }
}

/// None if it was stopped while it waited for the answer.
fn ask(voice: &mut dyn Voice, heard: &Receiver<Value>) -> Option<&'static str> {
    voice.may_i("git push");
    while let Ok(said) = heard.recv() {
        if let Some(yes) = voice.allowed(&said) {
            return Some(if yes { "allowed" } else { "denied" });
        }
        if voice.is_stop(&said) {
            voice.stopped();
            return None;
        }
    }
    process::exit(0);
}

/// Speaks for a minute, unless it is told to stop.
fn slow(voice: &mut dyn Voice, heard: &Receiver<Value>) {
    let began = Instant::now();
    while began.elapsed() < Duration::from_secs(60) {
        voice.say(".");
        match heard.recv_timeout(Duration::from_millis(20)) {
            Ok(said) if voice.is_stop(&said) => return voice.stopped(),
            Ok(said) => {
                if let Some(more) = voice.more(&said) {
                    return voice.done(&format!("Changed to: {more}"));
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => process::exit(0),
        }
    }
    voice.done("a minute later");
}

// ---------------------------------------------------------------- Claude Code

struct Claude;

impl Voice for Claude {
    fn say(&mut self, piece: &str) {
        let delta = json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": piece}});
        send(&json!({"type": "stream_event", "event": delta, "parent_tool_use_id": null, "session_id": "s"}));
    }
    fn may_i(&mut self, command: &str) {
        let request = json!({"subtype": "can_use_tool", "tool_name": "Bash", "input": {"command": command}, "tool_use_id": "toolu_1"});
        send(&json!({"type": "control_request", "request_id": "perm_1", "request": request}));
    }
    fn allowed(&self, heard: &Value) -> Option<bool> {
        let answer = &heard["response"];
        (answer["request_id"] == "perm_1").then(|| {
            let yes = answer["response"]["behavior"] == "allow";
            // The real one runs what comes back here, so it must be complete.
            assert!(!yes || answer["response"]["updatedInput"]["command"] == "git push");
            yes
        })
    }
    fn more(&mut self, _: &Value) -> Option<String> {
        None
    }
    fn is_stop(&self, heard: &Value) -> bool {
        heard["request"]["subtype"] == "interrupt"
    }
    fn done(&mut self, text: &str) {
        send(&json!({"type": "result", "subtype": "success", "is_error": false, "result": text, "total_cost_usd": 0.01, "usage": {"input_tokens": 5, "output_tokens": 2}}));
    }
    fn stopped(&mut self) {
        send(&json!({"type": "result", "subtype": "error_during_execution", "is_error": true, "errors": ["Request was aborted."]}));
    }
}

pub fn claude() {
    let (_alive, heard) = (sign_of_life("alive"), listen());
    let mut count = 0;
    while let Ok(said) = heard.recv() {
        if said["request"]["subtype"] == "initialize" {
            send(&json!({"type": "control_response", "response": {"subtype": "success", "request_id": said["request_id"], "response": {}}}));
        } else if said["type"] == "user" {
            count += 1;
            send(&json!({"type": "system", "subtype": "init", "apiKeySource": "none", "mcp_servers": [{"name": "glider", "status": "connected"}]}));
            if signed_out() {
                send(&json!({"type": "result", "subtype": "success", "is_error": true, "result": "Not logged in · Please run /login"}));
                continue;
            }
            let mut request = Request { words: String::new(), picture: String::new() };
            for part in said["message"]["content"].as_array().into_iter().flatten() {
                match part["type"].as_str() {
                    Some("text") => request.words += part["text"].as_str().unwrap_or_default(),
                    _ => request.picture = describe(&part["source"]["media_type"], &part["source"]["data"]),
                }
            }
            // Glider's brain puts the user's words behind a mark.
            match request.words.lines().last().map(|l| l.trim_start_matches("USER: ")) {
                Some("plan") => {
                    meter("allowed");
                    Claude.done("fine");
                }
                Some("limit") => {
                    meter("rejected");
                    send(&json!({"type": "result", "subtype": "success", "is_error": true, "result": "You've hit your session limit"}));
                }
                Some("lines") => {
                    for piece in ["press \"Ne", "w\"\nset \"To\" ", "\"Maya\"\ndo", "ne \"Ready\""] {
                        Claude.say(piece);
                        thread::sleep(Duration::from_millis(5));
                    }
                    Claude.done("");
                }
                _ => act(&mut Claude, &heard, &request, count),
            }
        }
    }
}

/// How full the plan is, the way Claude Code tells it.
fn meter(status: &str) {
    let info = json!({"status": status, "resetsAt": 1_800_000_000, "rateLimitType": "five_hour", "utilization": 0.42});
    send(&json!({"type": "rate_limit_event", "rate_limit_info": info, "uuid": "u", "session_id": "s"}));
}

fn describe(kind: &Value, data: &Value) -> String {
    format!("{} {}", kind.as_str().unwrap_or_default(), data.as_str().unwrap_or_default().len())
}

// ---------------------------------------------------------------- Codex

struct Codex {
    turn: String,
}

impl Codex {
    fn news(&self, method: &str, mut params: Value) {
        params["threadId"] = "thread-1".into();
        params["turnId"] = self.turn.clone().into();
        send(&json!({"method": method, "params": params}));
    }
    fn over(&self, status: &str) {
        self.news("turn/completed", json!({"turn": {"id": self.turn, "status": status, "error": null}}));
    }
}

impl Voice for Codex {
    fn say(&mut self, piece: &str) {
        self.news("item/agentMessage/delta", json!({"itemId": "m1", "delta": piece}));
    }
    fn may_i(&mut self, command: &str) {
        let params = json!({"threadId": "thread-1", "turnId": self.turn, "itemId": "c1", "command": command, "cwd": "C:\\", "reason": null});
        send(&json!({"id": 900, "method": "item/commandExecution/requestApproval", "params": params}));
    }
    fn allowed(&self, heard: &Value) -> Option<bool> {
        (heard["id"] == 900 && heard.get("result").is_some()).then(|| heard["result"]["decision"] == "accept")
    }
    fn more(&mut self, heard: &Value) -> Option<String> {
        if heard["method"] != "turn/steer" || heard["params"]["expectedTurnId"] != self.turn.as_str() {
            return None;
        }
        send(&json!({"id": heard["id"], "result": {"turnId": self.turn}}));
        heard["params"]["input"][0]["text"].as_str().map(String::from)
    }
    fn is_stop(&self, heard: &Value) -> bool {
        heard["method"] == "turn/interrupt"
    }
    fn done(&mut self, text: &str) {
        self.news("item/completed", json!({"item": {"type": "agentMessage", "id": "m2", "text": text, "phase": "final_answer"}}));
        self.over("completed");
    }
    fn stopped(&mut self) {
        self.over("interrupted");
    }
}

pub fn codex() {
    let (_alive, heard) = (sign_of_life("alive"), listen());
    let mut count = 0;
    while let Ok(said) = heard.recv() {
        let answer = |result: Value| send(&json!({"id": said["id"], "result": result}));
        match said["method"].as_str() {
            Some("initialize") => answer(json!({"userAgent": "fake"})),
            Some("account/read") if signed_out() => answer(json!({"account": null, "requiresOpenaiAuth": true})),
            Some("account/read") => answer(json!({"account": {"type": "apiKey"}, "requiresOpenaiAuth": true})),
            Some("thread/start") => {
                let hands = &said["params"]["config"]["mcp_servers.glider"];
                assert!(hands["command"].is_string() && hands["args"][0] == "--mcp", "no hands: {hands}");
                answer(json!({"thread": {"id": "thread-1"}, "model": "fake"}));
            }
            Some("turn/start") => {
                count += 1;
                let turn = format!("turn-{count}");
                answer(json!({"turn": {"id": turn, "status": "inProgress"}}));
                let mut request = Request { words: String::new(), picture: String::new() };
                for part in said["params"]["input"].as_array().into_iter().flatten() {
                    match part["type"].as_str() {
                        Some("text") => request.words += part["text"].as_str().unwrap_or_default(),
                        _ => {
                            let url = part["url"].as_str().unwrap_or_default().trim_start_matches("data:");
                            let (kind, data) = url.split_once(";base64,").unwrap_or_default();
                            request.picture = describe(&kind.into(), &data.into());
                        }
                    }
                }
                act(&mut Codex { turn }, &heard, &request, count);
            }
            _ => {}
        }
    }
}

// ---------------------------------------------------------------- Agent Client Protocol

struct Acp {
    prompt: Value,
}

impl Acp {
    fn over(&self, reason: &str) {
        send(&json!({"jsonrpc": "2.0", "id": self.prompt, "result": {"stopReason": reason}}));
    }
}

impl Voice for Acp {
    fn say(&mut self, piece: &str) {
        let update = json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": piece}});
        send(&json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "s1", "update": update}}));
    }
    fn may_i(&mut self, command: &str) {
        let call = json!({"toolCallId": "c1", "kind": "execute", "title": command, "rawInput": {"command": command}});
        // In an order that would fool anybody who goes by place.
        let options = json!([{"optionId": "n", "name": "No", "kind": "reject_once"}, {"optionId": "y", "name": "Yes", "kind": "allow_once"}]);
        let params = json!({"sessionId": "s1", "toolCall": call, "options": options});
        send(&json!({"jsonrpc": "2.0", "id": 900, "method": "session/request_permission", "params": params}));
    }
    fn allowed(&self, heard: &Value) -> Option<bool> {
        (heard["id"] == 900 && heard["result"]["outcome"]["outcome"] == "selected").then(|| heard["result"]["outcome"]["optionId"] == "y")
    }
    fn more(&mut self, _: &Value) -> Option<String> {
        None
    }
    fn is_stop(&self, heard: &Value) -> bool {
        heard["method"] == "session/cancel"
    }
    fn done(&mut self, text: &str) {
        // This protocol has no final answer of its own. It is what was said last.
        send(&json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "s1", "update":
            {"sessionUpdate": "tool_call", "toolCallId": "c0", "title": "Thinking", "kind": "think"}}}));
        self.say(text);
        self.over("end_turn");
    }
    fn stopped(&mut self) {
        self.over("cancelled");
    }
}

pub fn acp() {
    let (_alive, heard) = (sign_of_life("alive"), listen());
    let mut count = 0;
    while let Ok(said) = heard.recv() {
        let answer = |result: Value| send(&json!({"jsonrpc": "2.0", "id": said["id"], "result": result}));
        match said["method"].as_str() {
            Some("initialize") => {
                answer(json!({"protocolVersion": 1, "agentCapabilities": {"promptCapabilities": {"image": true}, "sessionCapabilities": {"systemPrompt": {}}}}));
            }
            Some("session/new") if signed_out() => {
                send(&json!({"jsonrpc": "2.0", "id": said["id"], "error": {"code": -32000, "message": "Authentication required"}}));
            }
            Some("session/new") => {
                let hands = &said["params"]["mcpServers"][0];
                assert!(Path::new(hands["command"].as_str().unwrap_or_default()).is_absolute() && hands["args"][0] == "--mcp", "no hands: {hands}");
                assert!(fs::metadata(said["params"]["cwd"].as_str().unwrap_or_default()).is_ok_and(|m| m.is_dir()));
                answer(json!({"sessionId": "s1"}));
            }
            Some("session/prompt") => {
                count += 1;
                let mut request = Request { words: String::new(), picture: String::new() };
                for part in said["params"]["prompt"].as_array().into_iter().flatten() {
                    match part["type"].as_str() {
                        Some("text") => request.words += part["text"].as_str().unwrap_or_default(),
                        _ => request.picture = describe(&part["mimeType"], &part["data"]),
                    }
                }
                act(&mut Acp { prompt: said["id"].clone() }, &heard, &request, count);
            }
            _ => {}
        }
    }
}
