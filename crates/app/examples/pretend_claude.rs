//! A pretend Claude Code for tests of the whole program: it answers with the lines of a script
//! instead of thinking, so nothing of the user's plan is used. What Glider sent goes into a log.
//!
//! `GLIDER_PRETEND_SCRIPT`: `[{"when": "words in the request", "say": "lines"}]`. Each entry is used
//! once, the first that fits. `GLIDER_PRETEND_LOG`: one line of JSON per request.

use std::io::{BufRead, Write};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

fn send(v: Value) {
    let mut out = std::io::stdout().lock();
    if writeln!(out, "{v}").and_then(|()| out.flush()).is_err() {
        std::process::exit(0);
    }
}

fn main() {
    let start = Instant::now();
    let args: Vec<String> = std::env::args().collect();
    let after = |w: &str| args.iter().position(|a| a == w).and_then(|n| args.get(n + 1)).cloned().unwrap_or_default();
    let (model, effort) = (after("--model"), after("--effort"));
    let system = std::fs::read_to_string(after("--system-prompt-file")).unwrap_or_default();
    let mut script: Vec<Value> =
        std::env::var("GLIDER_PRETEND_SCRIPT").ok().and_then(|p| std::fs::read(p).ok()).and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default();
    let now = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    let log = |mut v: Value| {
        v["clock"] = now().into();
        let Ok(path) = std::env::var("GLIDER_PRETEND_LOG") else { return };
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(f, "{v}");
        }
    };
    log(json!({"started": model, "effort": effort, "system_letters": system.len(), "system": system}));
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let Ok(said) = serde_json::from_str::<Value>(&line) else { continue };
        if said["request"]["subtype"] == "initialize" {
            send(json!({"type": "control_response", "response": {"subtype": "success", "request_id": said["request_id"], "response": {}}}));
        }
        if said["type"] != "user" {
            continue;
        }
        let (mut words, mut picture) = (String::new(), 0);
        for part in said["message"]["content"].as_array().into_iter().flatten() {
            match part["text"].as_str() {
                Some(t) => words += t,
                None => picture = part["source"]["data"].as_str().map_or(0, str::len),
            }
        }
        let fits = script.iter().position(|e| e["when"].as_str().is_some_and(|w| words.contains(w)));
        let answer = fits.map(|n| script.remove(n)["say"].as_str().unwrap_or_default().to_owned()).unwrap_or_else(|| "skip".into());
        log(json!({"model": model, "at_ms": start.elapsed().as_millis() as u64, "letters": words.len(), "picture": picture, "words": words, "answer": answer}));
        send(json!({"type": "system", "subtype": "init", "apiKeySource": "none", "mcp_servers": []}));
        // About as quick as a small model really is: half a second, then words.
        std::thread::sleep(Duration::from_millis(500));
        let letters: Vec<char> = answer.chars().collect();
        for piece in letters.chunks(12) {
            let delta = json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": piece.iter().collect::<String>()}});
            send(json!({"type": "stream_event", "event": delta, "parent_tool_use_id": null, "session_id": "s"}));
            std::thread::sleep(Duration::from_millis(18));
        }
        let usage = json!({"input_tokens": words.len() / 4, "output_tokens": answer.len() / 4});
        log(json!({"answered": true}));
        send(json!({"type": "result", "subtype": "success", "is_error": false, "result": answer, "total_cost_usd": 0.0, "usage": usage}));
    }
}
