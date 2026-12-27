//! Whole conversations against a pretend provider on this PC. Nothing here uses the
//! internet or a real key.

mod claude;
mod measure;
mod openai;
mod server;
mod service;

use std::sync::Arc;
use std::time::Duration;

use glider_core::{Area, CallResult, Chat, ChatError, Engine, Input, News, Picture, Reply, Service, Setup, Stop, Tool};
use serde_json::{Value, json};

use self::server::{Say, Server};
use crate::http;

/// A turn whose news are kept.
async fn turn(chat: &mut dyn Chat, new: Vec<Input>) -> (Result<Reply, ChatError>, Vec<News>) {
    let mut heard = Vec::new();
    let mut hear = |n: News| heard.push(n);
    let reply = chat.turn(new, &mut hear, &Stop::new()).await;
    (reply, heard)
}

async fn good_turn(chat: &mut dyn Chat, new: Vec<Input>) -> (Reply, Vec<News>) {
    let (reply, news) = turn(chat, new).await;
    (reply.expect("the turn works"), news)
}

fn said(words: &str) -> Input {
    Input::Text(words.into())
}

fn done(id: &str, words: &str) -> Input {
    Input::Result(CallResult { id: id.into(), text: words.into(), picture: None, failed: false })
}

fn failed(id: &str, words: &str) -> Input {
    Input::Result(CallResult { id: id.into(), text: words.into(), picture: None, failed: true })
}

fn shown(id: &str, words: &str, picture: Picture) -> Input {
    Input::Result(CallResult { id: id.into(), text: words.into(), picture: Some(picture), failed: false })
}

/// A pretend picture. Its bytes are only a few letters.
fn picture(w: u32, h: u32, letters: &str) -> Picture {
    let bytes: Arc<[u8]> = Arc::from(letters.as_bytes());
    let print = letters.bytes().fold(7u64, |sum, b| sum.wrapping_mul(31) + u64::from(b));
    Picture { w, h, covers: Area::new(0, 0, w as i32 * 2, h as i32 * 2), bytes, mime: "image/jpeg", print }
}

/// One of Glider's own tools.
fn open_tool() -> Tool {
    Tool {
        name: "open".into(),
        about: "Opens a program.".into(),
        schema: json!({
            "type": "object",
            "properties": { "what": { "type": "string" }, "times": { "type": "integer" } },
            "required": ["what"]
        }),
    }
}

/// The same JSON without any of these fields, at any depth.
fn without(value: &Value, names: &[&str]) -> Value {
    match value {
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .filter(|(k, _)| !names.contains(&k.as_str()))
                .map(|(k, v)| (k.clone(), without(v, names)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(|v| without(v, names)).collect()),
        other => other.clone(),
    }
}

/// A way to the pretend provider.
fn way_to(server: &Server, who: &str) -> http::Service {
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    http::Service {
        who: who.into(),
        base: server.url.clone(),
        key: Some("test-key".into()),
        patience: Duration::from_secs(5),
        client,
    }
}

/// How often a field appears, at any depth.
fn count(value: &Value, name: &str) -> usize {
    match value {
        Value::Object(fields) => fields.iter().map(|(k, v)| usize::from(k == name) + count(v, name)).sum(),
        Value::Array(items) => items.iter().map(|v| count(v, name)).sum(),
        _ => 0,
    }
}

/// Setting up a new connection for each turn would cost the user a third of a second or more.
#[tokio::test]
async fn a_conversation_keeps_its_connection() {
    let hello = || claude::plain(&[claude::text("Hello.")], "end_turn");
    let (server, mut chat) = claude::talk(claude::setup(), vec![hello(), hello(), hello()]).await;
    three_turns(&mut chat).await;
    assert_eq!(server.connections(), 1, "Claude");

    let hello = || openai::stream(openai::plain("r1", &[openai::message("Hello.")]));
    let (server, mut chat) = openai::talk(openai::setup(), vec![openai::no_socket(), hello(), hello(), hello()]).await;
    three_turns(&mut chat).await;
    assert_eq!(server.connections(), 2, "OpenAI, with the one that was tried as a socket");

    let hello = || service::stream(&[service::delta(json!({ "content": "Hello." })), service::end("stop")]);
    let (server, mut chat) = service::talk(vec![hello(), hello(), hello()]).await;
    three_turns(&mut chat).await;
    assert_eq!(server.connections(), 1, "a service");
}

async fn three_turns(chat: &mut dyn Chat) {
    for words in ["One", "Two", "Three"] {
        assert_eq!(good_turn(chat, vec![said(words)]).await.0.text, "Hello.");
    }
}

/// The whole way, as the rest of Glider goes it: a key from Windows, a service from the
/// settings, and the model's words.
#[tokio::test]
async fn from_the_saved_key_to_the_answer() {
    let hello = json!({ "choices": [{ "message": { "content": "Hello." }, "finish_reason": "stop" }] });
    let server =
        Server::start_at_localhost(vec![Say::Json(200, &[], json!({ "data": [] })), Say::Json(200, &[], hello)]).await;
    let name = format!("Glider test {}", std::process::id());
    let service = Service {
        name: name.clone(),
        url: server.url.clone(),
        needs_key: true,
        model: "llama".into(),
        ..Service::default()
    };
    let engine = Engine::Service(name);
    let saved_as = crate::keys::name_of(&engine).unwrap();
    crate::keys::save(&saved_as, "sk-only-a-test").unwrap();
    let services = [service];
    let checked = crate::check_key(&engine, &services).await;
    let opened = crate::open(Setup::default(), &engine, &services);
    crate::keys::delete(&saved_as).unwrap();
    assert_eq!(checked, Ok(()));
    let mut chat = opened.unwrap();
    let reply = chat.turn(vec![said("Hi")], &mut |_| {}, &Stop::new()).await.unwrap();
    assert_eq!(reply.text, "Hello.");
    for seen in server.seen() {
        assert_eq!(seen.header("authorization"), Some("Bearer sk-only-a-test"), "{}", seen.path);
    }
    assert!(matches!(crate::check_key(&engine, &services).await, Err(ChatError::Key(_))), "the key is gone");
}

/// The rest of Glider may open a conversation from any thread, also from one without Tokio.
#[test]
fn opening_works_on_any_thread() {
    let library = anthropic::Client::builder().api_key("test-key").build().unwrap();
    let claude = crate::claude::Claude::new(claude::setup(), library);
    let way = http::Service {
        who: "OpenAI".into(),
        base: "http://127.0.0.1:1".into(),
        key: None,
        patience: Duration::from_secs(5),
        client: http::shared_client(false).unwrap(),
    };
    let openai = crate::openai::OpenAi::new(openai::setup(), way);
    let name = format!("Glider test without a key {}", std::process::id());
    let service = Service { name: name.clone(), url: "http://localhost:1".into(), ..Service::default() };
    let service = crate::open(Setup::default(), &Engine::Service(name), &[service]).unwrap();
    let all: [&dyn Chat; 3] = [&claude, &openai, service.as_ref()];
    assert!(all.iter().all(|chat| chat.spent().cost == 0.0));
}

#[test]
fn the_front_door_explains_what_is_wrong() {
    let with = |model: &str| Setup { model: model.into(), ..Setup::default() };
    let refused = |setup, engine: &Engine| match crate::open(setup, engine, &[]) {
        Err(ChatError::Other(why)) => why,
        Err(other) => panic!("{other:?}"),
        Ok(_) => panic!("it was opened"),
    };
    assert!(refused(with("claude-haiku-5-5"), &Engine::OpenAi).contains("Haiku 5.5 belongs to another provider"));
    assert!(refused(with("gpt-6-luna"), &Engine::Claude).contains("GPT-6 Luna"));
    assert!(refused(with(""), &Engine::Service("Nobody".into())).contains("Nobody"));
    assert!(refused(with(""), &Engine::ClaudeCode).contains("Claude Code"));
}
