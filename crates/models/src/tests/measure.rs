//! Measures how much time Glider itself takes. The numbers depend on the PC, so nothing is
//! checked here, and it only runs by hand:
//!
//! `cargo test -p glider-models --lib -- measure --ignored --nocapture --test-threads 1`

use std::time::Instant;

use glider_core::{Chat, Engine, News, Service, Stop};
use serde_json::{Value, json};

use super::server::{Say, Server, events};
use super::{claude, good_turn, openai, picture, said, service, shown};

/// A long job: this many looks at the screen, each about as large as a real picture.
const LOOKS: usize = 40;
const PICTURE_BYTES: usize = 120_000;

/// Has a long conversation and prints how long it took until the last requests, with all
/// the pictures before them, had completely arrived at the other side.
async fn long_job(way: &str, server: &Server, chat: &mut dyn Chat) {
    good_turn(chat, vec![said("Do something long")]).await;
    let mut took = Vec::new();
    for look in 1..=LOOKS {
        let letters = char::from(b'a' + (look % 26) as u8).to_string().repeat(PICTURE_BYTES - look);
        let result = shown(&format!("c{look}"), "", picture(1176, 784, &letters));
        let began = Instant::now();
        good_turn(chat, vec![result]).await;
        let seen = server.seen();
        took.push(seen.last().unwrap().arrived - began);
    }
    let size = server.bodies().last().unwrap().to_string().len();
    let (mut last, mut first) = (took.split_off(LOOKS - 9), took[..9].to_vec());
    first.sort();
    last.sort();
    println!("{way}: {:.1?} at the beginning, {:.1?} at the end, for {:.1} MB", first[4], last[4], size as f64 / 1e6);
}

fn id(n: usize) -> String {
    format!("c{}", n + 1)
}

#[tokio::test]
#[ignore = "only measures, see the top of this file"]
async fn measure_requests_with_a_long_history() {
    let look = |n| claude::plain(&[claude::act(&id(n), "screenshot", json!({}))], "tool_use");
    let (server, mut chat) = claude::talk(claude::setup(), (0..=LOOKS).map(look).collect()).await;
    long_job("Claude", &server, &mut chat).await;

    let look = |n| openai::plain(&format!("r{n}"), &[openai::actions(&id(n), json!([{ "type": "screenshot" }]))]);
    let answers = std::iter::once(openai::no_socket()).chain((0..=LOOKS).map(|n| openai::stream(look(n))));
    let (server, mut chat) = openai::talk(openai::setup(), answers.collect()).await;
    long_job("OpenAI over HTTPS", &server, &mut chat).await;
    let (server, mut chat) = openai::talk(openai::setup(), vec![Say::Socket((0..=LOOKS).map(look).collect())]).await;
    long_job("OpenAI over a socket", &server, &mut chat).await;

    let look = |n| {
        let call =
            json!({ "id": id(n), "function": { "name": "computer", "arguments": "{\"steps\":[{\"do\":\"look\"}]}" } });
        service::stream(&[service::delta(json!({ "tool_calls": [call] })), service::end("tool_calls")])
    };
    let (server, mut chat) = service::talk((0..=LOOKS).map(look).collect()).await;
    long_job("A program on this PC (two pictures at most)", &server, &mut chat).await;
}

/// Presses stop at the first word, many times, and prints how long the turn still took.
async fn stops(way: &str, chat: &mut dyn Chat, rounds: usize) {
    let mut took = Vec::new();
    for _ in 0..rounds {
        let stop = Stop::new();
        let mut pressed = None;
        let mut hear = |news: News| {
            if matches!(news, News::Text(_)) && pressed.is_none() {
                pressed = Some(Instant::now());
                stop.cancel();
            }
        };
        let _ = chat.turn(vec![said("Tell me a story")], &mut hear, &stop).await;
        took.push(pressed.expect("the first word came").elapsed());
    }
    took.sort();
    println!("{way}: stopped after {:.2?}, at worst {:.2?}, in {rounds} tries", took[rounds / 2], took[rounds - 1]);
}

/// Everything up to the first words, and then a long pause.
fn begins(list: &[Value], first_words: &str) -> Say {
    let until = list.iter().position(|e| e["type"] == first_words).unwrap();
    Say::Stream(vec![(0, events(&list[..=until])), (60_000, String::new())])
}

#[tokio::test]
#[ignore = "only measures, see the top of this file"]
async fn measure_stopping() {
    const ROUNDS: usize = 50;
    let story = claude::events_of(&[claude::text("Once upon a time")]);
    let answers = (0..ROUNDS).map(|_| begins(&story, "content_block_delta")).collect();
    let (_server, mut chat) = claude::talk(claude::setup(), answers).await;
    stops("Claude", &mut chat, ROUNDS).await;

    let story = openai::plain("r1", &[openai::message("Once upon a time")]);
    let answers = (0..ROUNDS).map(|_| begins(&story, "response.output_text.delta"));
    let (_server, mut chat) =
        openai::talk(openai::setup(), std::iter::once(openai::no_socket()).chain(answers).collect()).await;
    stops("OpenAI over HTTPS", &mut chat, ROUNDS).await;

    let words = format!("data: {}\n\n", service::delta(json!({ "content": "Once" })));
    let answers = (0..ROUNDS).map(|_| Say::Stream(vec![(0, words.clone()), (60_000, String::new())])).collect();
    let (_server, mut chat) = service::talk(answers).await;
    stops("A service", &mut chat, ROUNDS).await;
}

/// What the user waits for when a conversation starts, before anything is sent. The first
/// one also sets up the encryption, which later ones share.
#[tokio::test]
#[ignore = "only measures, see the top of this file"]
async fn measure_opening() {
    let time = |what: &str, open: &mut dyn FnMut()| {
        let mut took: Vec<_> = (0..21)
            .map(|_| {
                let began = Instant::now();
                open();
                began.elapsed()
            })
            .collect();
        let first = took.remove(0);
        took.sort();
        println!("{what}: {first:.2?} the first time, then {:.2?}", took[10]);
    };
    let name = format!("test measure {}", std::process::id());
    crate::keys::save(&name, "sk-only-a-test").unwrap();
    time("Reading a key", &mut || drop(crate::keys::load(&name).unwrap()));
    crate::keys::delete(&name).unwrap();
    let wire = anthropic::Client::builder().api_key("test-key").build().unwrap().http_client();
    time("Claude's library, set up from nothing", &mut || {
        drop(anthropic::Client::builder().api_key("test-key").build().unwrap())
    });
    time("Claude's library, with a shared connection", &mut || {
        drop(anthropic::Client::builder().api_key("test-key").http_client(wire.clone()).build().unwrap());
    });
    time("The connection for OpenAI and services", &mut || drop(crate::http::shared_client(false).unwrap()));

    let server = Server::start_at_localhost(vec![Say::Json(200, &[], json!({ "data": [] }))]).await;
    let settings = Service { name: "Local".into(), url: server.url.clone(), ..Service::default() };
    let began = Instant::now();
    crate::check_key(&Engine::Service("Local".into()), &[settings]).await.unwrap();
    println!("Reaching a program at \"localhost\": {:.1?}", began.elapsed());
}
