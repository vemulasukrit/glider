//! Pretend programs for the tests of this crate. The real ones belong to the user, cost
//! money and must never be started by a test.
//!
//! One program plays them all. Which one is decided by the words it is started with,
//! and those are exactly the words the real one would get.

mod agents;
mod family;
mod server;

use std::io::{BufRead, Write};
use std::sync::mpsc::{Receiver, channel};
use std::{env, thread};

use serde_json::Value;

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let has = |word: &str| args.iter().any(|a| a == word);
    if has("--mcp") {
        server::the_real_thing();
    } else if has("mcp-server") {
        server::outside(&has);
    } else if has("window") {
        family::window();
    } else if has("helper") {
        family::helper();
    } else if has("clinger") {
        family::clinger();
    } else if has("host") {
        family::host();
    } else if has("app-server") {
        agents::codex();
    } else if has("--acp") {
        agents::acp();
    } else if has("-p") {
        agents::claude();
    } else {
        eprintln!("This only pretends to be other programs, for tests.");
        std::process::exit(2);
    }
}

/// Everything that arrives, line by line, on a thread of its own. So a pretend program
/// can listen while it speaks.
fn listen() -> Receiver<Value> {
    let (tell, heard) = channel();
    thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            let said = serde_json::from_str(&line).unwrap_or_else(|e| panic!("Glider sent something that is no JSON: {e}"));
            if tell.send(said).is_err() {
                return;
            }
        }
    });
    heard
}

/// Writes one message. Nothing else can be done if nobody reads any more.
fn send(message: &Value) {
    raw(format!("{message}\n").as_bytes());
}

fn raw(bytes: &[u8]) {
    let mut out = std::io::stdout().lock();
    if out.write_all(bytes).and_then(|()| out.flush()).is_err() {
        std::process::exit(0);
    }
}
