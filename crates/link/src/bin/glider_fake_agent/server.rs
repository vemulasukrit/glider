//! Two MCP servers: Glider's own with a small deck behind it, and one of somebody else,
//! written by hand so that it can also misbehave.

use std::fs::File;
use std::io::Write;
use std::os::windows::fs::OpenOptionsExt;
use std::process::{self, Command};
use std::sync::Arc;
use std::time::Duration;
use std::{env, thread};

use async_trait::async_trait;
use glider_core::{Area, CallResult, Deck, Picture, Stop, Tool};
use serde_json::{Value, json};

use crate::{family, listen, raw, send};

const FILE_SHARE_READ: u32 = 1;
/// The smallest PNG there is: one see-through pixel.
const PIXEL: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

/// `glider --mcp`, without the app behind it.
pub fn the_real_thing() {
    let tokio = tokio::runtime::Runtime::new().expect("a test can't go on without it");
    if let Err(e) = tokio.block_on(glider_link::mcp::serve(Arc::new(Small))) {
        eprintln!("{e}");
        process::exit(1);
    }
}

struct Small;

#[async_trait]
impl Deck for Small {
    fn tools(&self) -> Vec<Tool> {
        let tool = |name: &str| Tool { name: name.into(), about: format!("A test called {name}."), schema: json!({"type": "object"}) };
        ["echo", "chatter", "wait", "stubborn", "picture"].map(tool).into()
    }

    async fn call(&self, name: &str, input: Value, stop: &Stop) -> CallResult {
        let text = |t: &str| CallResult { text: t.into(), ..CallResult::default() };
        match name {
            "echo" => text(input["text"].as_str().unwrap_or_default()),
            // Everything that must never end up between the messages of the protocol.
            "chatter" => {
                println!("a careless print");
                let _ = std::io::stdout().write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{}}\n");
                let _ = Command::new("cmd").args(["/d", "/c", "echo a careless program"]).status();
                text("quiet")
            }
            "wait" => {
                stop.cancelled().await;
                text("stopped")
            }
            "stubborn" => {
                tokio::time::sleep(Duration::from_secs(60)).await;
                text("too late")
            }
            _ => {
                let size = input["bytes"].as_u64().unwrap_or(1000) as usize;
                let bytes: Vec<u8> = (0..size).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
                CallResult { picture: Some(Picture { w: 9, h: 9, covers: Area::default(), bytes: bytes.into(), mime: "image/jpeg", print: 1 }), ..text("here") }
            }
        }
    }
}

/// Leaves one letter in a file for every start. The file stays open and can only be
/// read, not deleted, so a test sees when the program is really gone.
fn sign_of_life() -> Option<File> {
    let mut file = File::options().append(true).create(true).share_mode(FILE_SHARE_READ).open(env::var_os("LIFE_FILE")?).ok()?;
    file.write_all(b"x").ok()?;
    Some(file)
}

/// Somebody else's server. `has` tells which words it was started with.
pub fn outside(has: &dyn Fn(&str) -> bool) {
    if has("--hand-over") {
        // What "exec" does in Python on Windows: another program takes over the
        // conversation, and this one ends well.
        family::start_in_our_place("mcp-server");
        process::exit(0);
    }
    let mut alive = sign_of_life();
    if has("--die-early") {
        eprintln!("Error: the config file is missing");
        process::exit(1);
    }
    if has("--noisy") {
        raw(b"Server starting...\nlistening\n");
    }
    if has("--slow-start") {
        thread::sleep(Duration::from_secs(2));
    }
    if has("--stuck") {
        thread::sleep(Duration::from_secs(60));
    }
    if has("--clinging") {
        family::start_clinging();
    }
    let heard = listen();
    while let Ok(said) = heard.recv() {
        let answer = |result: Value| send(&json!({"jsonrpc": "2.0", "id": said["id"], "result": result}));
        match said["method"].as_str() {
            Some("initialize") => {
                let me = json!({"name": "fake", "version": "1"});
                answer(json!({"protocolVersion": said["params"]["protocolVersion"], "capabilities": {"tools": {"listChanged": true}}, "serverInfo": me}));
            }
            Some("tools/list") => answer(json!({"tools": tools()})),
            Some("tools/call") => call(&said, &answer),
            // It proves that the cancellation arrived by ending.
            Some("notifications/cancelled") => {
                eprintln!("Error: cancelled as asked");
                process::exit(4);
            }
            _ => {}
        }
    }
    // Real servers may need a moment here to write down what they know.
    thread::sleep(Duration::from_millis(100));
    if let Some(alive) = &mut alive {
        let _ = alive.write_all(b".");
    }
}

fn tools() -> Value {
    let field = json!({"$schema": "http://json-schema.org/draft-07/schema#", "type": "object", "title": "Args",
                       "$defs": {"T": {"type": "string", "title": "T", "minLength": 1}}, "properties": {"text": {"$ref": "#/$defs/T"}}});
    let tool = |name: &str, about: &str| json!({"name": name, "description": about, "inputSchema": field});
    let mut read = tool("read_note", "Reads a note.");
    read["annotations"] = json!({"readOnlyHint": true});
    json!([tool("echo", "Says it again."), tool("huge", "Too much."), tool("shot", "A picture."), tool("die", "Ends."), tool("sleep", "Never ends."),
           tool("setting", "Tells a setting."), tool("refuse", "Says no."), tool("delete_note", "Deletes a note."), read])
}

fn call(said: &Value, answer: &dyn Fn(Value)) {
    let text = |t: &str| json!({"content": [{"type": "text", "text": t}]});
    let input = &said["params"]["arguments"];
    match said["params"]["name"].as_str().unwrap_or_default() {
        "echo" => answer(text(input["text"].as_str().unwrap_or_default())),
        "huge" => answer(text(&format!("begin {} end", "word ".repeat(50_000)))),
        "shot" => answer(json!({"content": [{"type": "text", "text": "look"}, {"type": "image", "mimeType": "image/png", "data": PIXEL}]})),
        "setting" => answer(text(&env::var("FAKE_SETTING").unwrap_or_default())),
        "refuse" => send(&json!({"jsonrpc": "2.0", "id": said["id"], "error": {"code": -32602, "message": "There is no such note."}})),
        "die" => {
            eprintln!("Error: the disk is full");
            process::exit(1);
        }
        // Says nothing at all.
        "sleep" => {}
        other => answer(text(&format!("did {other}"))),
    }
}
