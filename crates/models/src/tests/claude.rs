//! Conversations with a pretend Anthropic. The streams have the documented shapes.

use std::time::{Duration, Instant};

use anthropic::Client;
use glider_core::{Act, Button, Call, Chat, ChatError, Effort, End, Input, News, Point, Setup, Stop, Target, Want};
use serde_json::{Value, json};

use super::server::{Say, Server, events};
use super::{count, done, failed, good_turn, open_tool, picture, said, shown, turn, without};
use crate::claude::{Claude, check};

const NOT_EXECUTED: &str = "Not executed: an earlier computer action in this turn failed.";

/// A whole answer: the blocks, why it ended, and the usage.
fn answer(blocks: &[Value], stop: &str, usage: Value) -> Say {
    Say::Stream(vec![(0, events(&stream(blocks, json!({ "stop_reason": stop, "stop_sequence": null }), usage)))])
}

pub fn plain(blocks: &[Value], stop: &str) -> Say {
    answer(blocks, stop, usage(100, 0, 0, 20))
}

/// The events of a whole answer.
pub fn events_of(blocks: &[Value]) -> Vec<Value> {
    stream(blocks, json!({ "stop_reason": "end_turn", "stop_sequence": null }), usage(100, 0, 0, 20))
}

fn usage(input: u64, cache_read: u64, cache_write: u64, output: u64) -> Value {
    json!({
        "input_tokens": input,
        "cache_read_input_tokens": cache_read,
        "cache_creation_input_tokens": cache_write,
        "output_tokens": output
    })
}

/// Cuts finished blocks into the events that would have brought them.
fn stream(blocks: &[Value], ending: Value, usage: Value) -> Vec<Value> {
    let mut start = usage.clone();
    start["output_tokens"] = json!(1);
    let mut out = vec![json!({ "type": "message_start", "message": {
        "id": "msg_1", "type": "message", "role": "assistant", "model": "claude-haiku-5-5", "content": [],
        "stop_reason": null, "stop_sequence": null, "usage": start
    }})];
    for (index, block) in blocks.iter().enumerate() {
        out.extend(begin(index, block));
        out.push(json!({ "type": "content_block_stop", "index": index }));
    }
    out.push(json!({ "type": "message_delta", "delta": ending, "usage": usage }));
    out.push(json!({ "type": "message_stop" }));
    out
}

/// The events of one block, without the one that ends it.
fn begin(index: usize, block: &Value) -> Vec<Value> {
    let mut empty = block.clone();
    let mut deltas = Vec::new();
    match block["type"].as_str().unwrap() {
        "text" => {
            empty["text"] = json!("");
            let text = block["text"].as_str().unwrap();
            let (a, b) = text.split_at(text.len() / 2);
            deltas.extend([json!({ "type": "text_delta", "text": a }), json!({ "type": "text_delta", "text": b })]);
        }
        "thinking" => {
            (empty["thinking"], empty["signature"]) = (json!(""), json!(""));
            deltas.push(json!({ "type": "thinking_delta", "thinking": block["thinking"] }));
            deltas.push(json!({ "type": "signature_delta", "signature": block["signature"] }));
        }
        "tool_use" | "server_tool_use" => {
            empty["input"] = json!({});
            let input = block["input"].to_string();
            let (a, b) = input.split_at(input.len() / 2);
            deltas.push(json!({ "type": "input_json_delta", "partial_json": "" }));
            deltas.extend([a, b].map(|p| json!({ "type": "input_json_delta", "partial_json": p })));
        }
        _ => {}
    }
    let mut out = vec![json!({ "type": "content_block_start", "index": index, "content_block": empty })];
    out.push(json!({ "type": "ping" }));
    out.extend(deltas.into_iter().map(|d| json!({ "type": "content_block_delta", "index": index, "delta": d })));
    out
}

pub fn text(words: &str) -> Value {
    json!({ "type": "text", "text": words })
}

/// A call of the built-in computer tool.
pub fn act(id: &str, member: &str, input: Value) -> Value {
    json!({ "type": "tool_use", "id": id, "name": member, "toolset_name": "computer", "input": input })
}

/// A call of one of our own tools.
fn own(id: &str, name: &str, input: Value) -> Value {
    json!({ "type": "tool_use", "id": id, "name": name, "input": input })
}

pub fn setup() -> Setup {
    Setup {
        model: "claude-haiku-5-5".into(),
        system: "You are Glider.".into(),
        tools: vec![open_tool()],
        screen: true,
        effort: Effort::Quick,
        max_output: 4_000,
        ..Setup::default()
    }
}

fn client(server: &Server) -> Client {
    Client::builder().api_key("test-key").base_url(server.url.as_str()).no_proxy().build().unwrap()
}

pub async fn talk(setup: Setup, answers: Vec<Say>) -> (Server, Claude) {
    let server = Server::start(answers).await;
    let chat = Claude::new(setup, client(&server));
    (server, chat)
}

#[tokio::test]
async fn the_first_request_is_exactly_this() {
    let setup = Setup { web: true, adviser: Some("claude-opus-5-6".into()), ..setup() };
    let (server, mut chat) = talk(setup, vec![plain(&[text("Hello there.")], "end_turn")]).await;
    let (reply, _) = good_turn(&mut chat, vec![said("Hi"), Input::Picture(picture(1176, 784, "shot"))]).await;
    assert_eq!((reply.text.as_str(), reply.end), ("Hello there.", End::Finished));

    let seen = server.seen();
    assert_eq!((seen[0].method.as_str(), seen[0].path.split('?').next().unwrap()), ("POST", "/v1/messages"));
    assert_eq!(seen[0].header("authorization"), Some("Bearer test-key"));
    assert_eq!(seen[0].header("anthropic-beta"), Some("advisor-tool-2026-03-01"));
    let schema = open_tool().schema;
    let expected = json!({
        "model": "claude-haiku-5-5",
        "max_tokens": 4000,
        "stream": true,
        "thinking": { "type": "disabled" },
        "output_config": { "effort": "low" },
        "system": [{ "type": "text", "text": "You are Glider.", "cache_control": { "type": "ephemeral" } }],
        "tools": [
            { "type": "computer_toolset_20260801" },
            { "name": "open", "description": "Opens a program.", "input_schema": schema, "eager_input_streaming": true },
            { "type": "web_search_20260318", "name": "web_search", "max_uses": 5, "allowed_callers": ["direct"] },
            { "type": "web_fetch_20260318", "name": "web_fetch", "max_uses": 5, "max_content_tokens": 12000, "allowed_callers": ["direct"] },
            { "type": "advisor_20260301", "name": "advisor", "model": "claude-opus-5-6", "max_uses": 2, "max_tokens": 2048 }
        ],
        "messages": [{ "role": "user", "content": [
            { "type": "text", "text": "Hi" },
            { "type": "image", "source": { "type": "base64", "media_type": "image/jpeg", "data": "c2hvdA==" }, "cache_control": { "type": "ephemeral" } }
        ]}]
    });
    assert_eq!(seen[0].body, expected);
}

#[tokio::test]
async fn news_calls_usage_and_cost() {
    let blocks = [
        json!({ "type": "thinking", "thinking": "", "signature": "sig-1" }),
        text("Opening it."),
        act("toolu_1", "left_click", json!({ "coordinate": [512, 742] })),
        own("toolu_2", "open", json!({ "what": "Paint", "times": "2" })),
        own("toolu_3", "open", json!({ "wat": "Paint" })),
    ];
    let (_server, mut chat) = talk(setup(), vec![answer(&blocks, "tool_use", usage(300, 5_000, 1_000, 80))]).await;
    let (reply, news) = good_turn(&mut chat, vec![said("Open Paint")]).await;

    let press = Act::Press { on: Target::At(Point::new(512, 742)), button: Button::Left, times: 1, hold: vec![] };
    let calls = [
        Call { id: "toolu_1".into(), what: Want::Screen(vec![press]) },
        Call {
            id: "toolu_2".into(),
            what: Want::Tool { name: "open".into(), input: json!({ "what": "Paint", "times": 2 }) },
        },
        Call {
            id: "toolu_3".into(),
            what: Want::Broken("The input of open is not right: \"what\" is missing.".into()),
        },
    ];
    assert_eq!(
        news,
        [
            News::Started,
            News::Text("Openi".into()),
            News::Text("ng it.".into()),
            News::CallStarted { name: "computer".into() },
            News::Call(calls[0].clone()),
            News::CallStarted { name: "open".into() },
            News::Call(calls[1].clone()),
            News::CallStarted { name: "open".into() },
            News::Call(calls[2].clone()),
        ]
    );
    assert_eq!((reply.calls, reply.end, reply.context), (calls.to_vec(), End::Calls, 6_300));
    let dollars = (300.0 * 0.10 + 5_000.0 * 0.01 + 1_000.0 * 0.125 + 80.0 * 0.50) / 1e6;
    assert!((reply.usage.cost - dollars).abs() < 1e-12);
    assert_eq!(chat.spent(), reply.usage);
    assert!(reply.first_ms <= reply.total_ms);
}

/// The most important test of all: if the beginning of a request ever changes, the cache
/// misses, and the conversation costs ten times as much without anyone noticing.
#[tokio::test]
async fn the_history_only_ever_grows() {
    let step = |n: usize| {
        let blocks = [
            json!({ "type": "thinking", "thinking": format!("Step {n}"), "signature": format!("sig-{n}") }),
            text(&format!("Step {n}.")),
            act(&format!("a{n}"), "left_click", json!({ "coordinate": [10 * n, 20] })),
            act(&format!("b{n}"), "screenshot", json!({})),
        ];
        plain(&blocks, "tool_use")
    };
    let mut answers: Vec<Say> = (1..=6).map(step).collect();
    answers.push(plain(&[text("Done.")], "end_turn"));
    let (server, mut chat) = talk(setup(), answers).await;
    good_turn(&mut chat, vec![said("Do six things"), Input::Picture(picture(1176, 784, "start"))]).await;
    for n in 1..=6 {
        let mut new = vec![
            done(&format!("a{n}"), "Clicked."),
            shown(&format!("b{n}"), "", picture(1176, 784, &format!("shot {n}"))),
        ];
        if n == 3 {
            new.push(said("Faster, please"));
        }
        good_turn(&mut chat, new).await;
    }

    let bodies = server.bodies();
    assert_eq!(bodies.len(), 7);
    let bare: Vec<Value> = bodies.iter().map(|b| without(b, &["cache_control"])).collect();
    for (earlier, later) in bare.iter().zip(&bare[1..]) {
        for part in ["model", "system", "tools", "thinking", "output_config", "max_tokens"] {
            assert_eq!(earlier[part], later[part], "{part} must never change");
        }
        let (old, new) = (earlier["messages"].as_array().unwrap(), later["messages"].as_array().unwrap());
        assert_eq!(old[..], new[..old.len()], "old messages must stay as they were");
        assert_eq!(new.len(), old.len() + 2, "one answer and one message are added");
    }
    for body in &bodies {
        let marks = count(body, "cache_control");
        assert!((2..=4).contains(&marks), "{marks} cache marks");
        let last = body["messages"].as_array().unwrap().last().unwrap();
        assert!(
            last["content"].as_array().unwrap().last().unwrap().get("cache_control").is_some(),
            "the newest message is marked"
        );
    }
    // Each request finds the mark that the one before it left.
    let marked = |body: &Value| -> Vec<usize> {
        let messages = body["messages"].as_array().unwrap().iter().enumerate();
        messages.filter(|(_, m)| count(m, "cache_control") > 0).map(|(i, _)| i).collect()
    };
    for pair in bodies.windows(2) {
        assert!(marked(&pair[1]).contains(marked(&pair[0]).last().unwrap()));
    }

    // The answers are sent back unchanged, thinking and all.
    let last = &bare[6]["messages"];
    assert_eq!(last[1]["role"], "assistant");
    assert_eq!(
        last[1]["content"],
        json!([
            { "type": "thinking", "thinking": "Step 1", "signature": "sig-1" },
            { "type": "text", "text": "Step 1." },
            { "type": "tool_use", "id": "a1", "name": "left_click", "toolset_name": "computer", "input": { "coordinate": [10, 20] } },
            { "type": "tool_use", "id": "b1", "name": "screenshot", "toolset_name": "computer", "input": {} }
        ])
    );
    // Results come first, one for each call, and the user's words after them.
    let third = &last[6]["content"];
    assert_eq!(
        third[0],
        json!({ "type": "tool_result", "tool_use_id": "a3", "toolset_name": "computer", "content": "Clicked." })
    );
    assert_eq!(third[1]["tool_use_id"], "b3");
    assert_eq!(third[1]["toolset_name"], "computer");
    assert_eq!(third[1]["content"][0]["type"], "image");
    assert_eq!(third[2], json!({ "type": "text", "text": "Faster, please" }));
    assert_eq!(third.as_array().unwrap().len(), 3);
}

#[tokio::test]
async fn after_a_failed_action_the_later_ones_are_not_executed() {
    let blocks = [
        act("a", "left_click", json!({ "coordinate": [1, 2] })),
        own("b", "open", json!({ "what": "Paint" })),
        act("c", "type", json!({ "text": "hello" })),
        act("d", "screenshot", json!({})),
    ];
    let (server, mut chat) = talk(setup(), vec![plain(&blocks, "tool_use"), plain(&[text("Oh.")], "end_turn")]).await;
    good_turn(&mut chat, vec![said("Type hello")]).await;
    // The caller stopped after the failure, so two results are missing.
    good_turn(&mut chat, vec![failed("a", "Nothing is there."), done("b", "Opened.")]).await;
    let body = without(&server.bodies()[1], &["cache_control"]);
    assert_eq!(
        body["messages"][2]["content"],
        json!([
            { "type": "tool_result", "tool_use_id": "a", "toolset_name": "computer", "content": "Nothing is there.", "is_error": true },
            { "type": "tool_result", "tool_use_id": "b", "content": "Opened." },
            { "type": "tool_result", "tool_use_id": "c", "toolset_name": "computer", "content": NOT_EXECUTED, "is_error": true },
            { "type": "tool_result", "tool_use_id": "d", "toolset_name": "computer", "content": NOT_EXECUTED, "is_error": true }
        ])
    );
}

#[tokio::test]
async fn a_failed_result_keeps_its_picture() {
    let blocks = [act("a", "left_click", json!({ "coordinate": [1, 2] }))];
    let (server, mut chat) = talk(setup(), vec![plain(&blocks, "tool_use"), plain(&[text("Oh.")], "end_turn")]).await;
    good_turn(&mut chat, vec![said("Click")]).await;
    let mut result = shown("a", "The window closed.", picture(1176, 784, "after"));
    if let Input::Result(r) = &mut result {
        r.failed = true;
    }
    good_turn(&mut chat, vec![result, said("Careful")]).await;
    let content = &server.bodies()[1]["messages"][2]["content"];
    assert_eq!(content[0]["content"], "The window closed.");
    assert_eq!((&content[1]["type"], &content[2]["text"]), (&json!("image"), &json!("Careful")));
}

#[tokio::test]
async fn stopping_is_quick_and_loses_nothing() {
    let start = events(&[
        json!({ "type": "message_start", "message": {
            "id": "msg_1", "type": "message", "role": "assistant", "model": "claude-haiku-5-5", "content": [],
            "stop_reason": null, "stop_sequence": null, "usage": usage(2_000, 0, 0, 1)
        }}),
        json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "text", "text": "" } }),
        json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": "Let me think about that for a" } }),
    ]);
    let slow = Say::Stream(vec![(0, start), (20_000, events(&[json!({ "type": "message_stop" })]))]);
    let (server, mut chat) = talk(setup(), vec![slow, plain(&[text("Yes.")], "end_turn")]).await;

    let stop = Stop::new();
    let (pressed, mut heard) = (stop.clone(), Vec::new());
    let mut stopped_at = None;
    let mut hear = |n: News| {
        if matches!(n, News::Text(_)) {
            stopped_at = Some(Instant::now());
            pressed.cancel();
        }
        heard.push(n);
    };
    let result = chat.turn(vec![said("What is this?")], &mut hear, &stop).await;
    let took = stopped_at.unwrap().elapsed();
    assert_eq!(result.unwrap_err(), ChatError::Stopped);
    assert!(took < Duration::from_millis(50), "stopping took {took:?}");
    server.wait_for_hang_up().await;
    let spent = chat.spent();
    assert_eq!((spent.input, spent.output), (2_000, 8), "what was read and written until then is paid for");

    good_turn(&mut chat, vec![said("And this?")]).await;
    let messages = without(&server.bodies()[1]["messages"], &["cache_control"]);
    let both = json!([{ "role": "user", "content": [{ "type": "text", "text": "What is this?" }, { "type": "text", "text": "And this?" }] }]);
    assert_eq!(messages, both);
}

#[tokio::test]
async fn a_dropped_turn_leaves_the_conversation_whole() {
    let blocks = [act("a", "screenshot", json!({}))];
    let answers = vec![plain(&blocks, "tool_use"), Say::Silence, plain(&[text("I see.")], "end_turn")];
    let (server, mut chat) = talk(setup(), answers).await;
    good_turn(&mut chat, vec![said("Look")]).await;
    let mut quiet = |_| {};
    let stop = Stop::new();
    tokio::select! {
        _ = chat.turn(vec![shown("a", "", picture(1176, 784, "one"))], &mut quiet, &stop) => panic!("nobody answered"),
        () = server.wait_for_requests(2) => {}
    }
    good_turn(&mut chat, vec![said("Still there?")]).await;
    let content = server.bodies()[2]["messages"][2]["content"].clone();
    assert_eq!((&content[0]["tool_use_id"], &content[1]["text"]), (&json!("a"), &json!("Still there?")));
    assert_eq!(server.bodies()[2]["messages"].as_array().unwrap().len(), 3);
}

fn error(status: u16, headers: &'static [(&'static str, &'static str)], kind: &str, message: &str) -> Say {
    Say::Json(
        status,
        headers,
        json!({ "type": "error", "error": { "type": kind, "message": message }, "request_id": "req_1" }),
    )
}

#[tokio::test]
async fn short_hiccups_are_ridden_out() {
    let answers = vec![
        error(529, &[], "overloaded_error", "Overloaded"),
        error(429, &[("retry-after", "0")], "rate_limit_error", "Too many requests"),
        plain(&[text("Here I am.")], "end_turn"),
    ];
    let (server, mut chat) = talk(setup(), answers).await;
    let (reply, news) = good_turn(&mut chat, vec![said("Hi")]).await;
    assert_eq!(reply.text, "Here I am.");
    assert_eq!(news.iter().filter(|n| **n == News::Started).count(), 1);
    let bodies = server.bodies();
    assert!(bodies.len() == 3 && bodies[0] == bodies[2]);
}

#[tokio::test]
async fn errors_say_what_to_do() {
    for (say, expected) in [
        (error(401, &[], "authentication_error", "invalid x-api-key"), ChatError::Key("Claude refused it.".into())),
        (error(429, &[("retry-after", "42")], "rate_limit_error", "Slow down"), ChatError::Busy(42)),
        (
            error(400, &[], "invalid_request_error", "prompt is too long: 1012000 tokens > 1000000 maximum"),
            ChatError::Full,
        ),
        (error(413, &[], "request_too_large", "Request exceeds the maximum size"), ChatError::Full),
        (
            error(400, &[], "invalid_request_error", "Your credit balance is too low to access the Anthropic API"),
            ChatError::Money("Your credit balance is too low to access the Anthropic API.".into()),
        ),
        (
            error(404, &[], "not_found_error", "model: claude-haiku-9"),
            ChatError::Other("model: claude-haiku-9.".into()),
        ),
    ] {
        let (server, mut chat) = talk(setup(), vec![say]).await;
        let (reply, _) = turn(&mut chat, vec![said("Hi")]).await;
        assert_eq!(reply.unwrap_err(), expected);
        assert_eq!(server.bodies().len(), 1, "{expected:?} must not be tried again");
    }
    let server = Server::start(vec![]).await;
    let chat = &mut Claude::new(setup(), client(&server));
    drop(server);
    let (reply, _) = turn(chat, vec![said("Hi")]).await;
    assert!(matches!(reply, Err(ChatError::Offline(_))), "{reply:?}");
}

#[tokio::test]
async fn a_broken_answer_is_asked_for_again_only_if_nothing_was_said() {
    let silent = events(&stream(&[], json!({}), usage(10, 0, 0, 1))[..1]);
    let (server, mut chat) = talk(setup(), vec![Say::Break(vec![silent]), plain(&[text("Hello.")], "end_turn")]).await;
    let (reply, _) = good_turn(&mut chat, vec![said("Hi")]).await;
    assert_eq!((reply.text.as_str(), server.bodies().len()), ("Hello.", 2));

    let half = events(&stream(&[text("Hello, I am")], json!({}), usage(10, 0, 0, 1))[..5]);
    let (server, mut chat) = talk(setup(), vec![Say::Break(vec![half])]).await;
    let (reply, news) = turn(&mut chat, vec![said("Hi")]).await;
    assert!(matches!(reply, Err(ChatError::Offline(_))), "{reply:?}");
    assert!(news.contains(&News::Text("Hello".into())));
    assert_eq!(server.bodies().len(), 1);
}

#[tokio::test]
async fn an_error_in_the_middle_of_a_stream() {
    let mut broken = stream(&[], json!({}), usage(10, 0, 0, 1))[..1].to_vec();
    broken.push(json!({ "type": "error", "error": { "type": "overloaded_error", "message": "Overloaded" } }));
    let answers = vec![Say::Stream(vec![(0, events(&broken))]), plain(&[text("Hello.")], "end_turn")];
    let (server, mut chat) = talk(setup(), answers).await;
    assert_eq!(good_turn(&mut chat, vec![said("Hi")]).await.0.text, "Hello.");
    assert_eq!(server.bodies().len(), 2);
}

#[tokio::test]
async fn parts_an_account_may_not_use_are_left_out() {
    let setup = Setup { web: true, adviser: Some("claude-opus-5-6".into()), effort: Effort::Medium, ..setup() };
    let answers = vec![
        error(
            400,
            &[],
            "invalid_request_error",
            "tools.4: the advisor model claude-opus-5-6 requires 30-day data retention",
        ),
        error(400, &[], "invalid_request_error", "tools.4: advisor tool is not available"),
        error(400, &[], "invalid_request_error", "Web search is not enabled for this organization"),
        error(
            400,
            &[],
            "invalid_request_error",
            "thinking.display: titles is not available for HIPAA-enabled organizations",
        ),
        plain(&[text("Fine without.")], "end_turn"),
    ];
    let (server, mut chat) = talk(setup, answers).await;
    assert_eq!(good_turn(&mut chat, vec![said("Hi")]).await.0.text, "Fine without.");
    let tools = |n: usize| -> Vec<String> {
        let names = server.bodies()[n]["tools"].as_array().unwrap().clone();
        names.iter().map(|t| t["name"].as_str().or(t["type"].as_str()).unwrap().to_owned()).collect()
    };
    assert_eq!(server.bodies()[1]["tools"][4]["model"], "claude-opus-5-5");
    assert_eq!(tools(2), ["computer_toolset_20260801", "open", "web_search", "web_fetch"]);
    assert_eq!(tools(4), ["computer_toolset_20260801", "open"]);
    let seen = server.seen();
    assert_eq!(seen[0].header("anthropic-beta"), Some("advisor-tool-2026-03-01,thinking-display-titles-2026-12-01"));
    assert_eq!(seen[3].body["thinking"], json!({ "type": "adaptive", "display": "titles" }));
    assert_eq!((seen[4].header("anthropic-beta"), seen[4].body.get("thinking")), (None, None));
}

#[tokio::test]
async fn a_refusal_is_told_and_forgotten() {
    let ending = json!({
        "stop_reason": "refusal", "stop_sequence": null,
        "stop_details": { "type": "refusal", "category": "cyber", "explanation": "This looks like an attack" }
    });
    let refused = Say::Stream(vec![(0, events(&stream(&[], ending, usage(50, 0, 0, 1))))]);
    let (server, mut chat) = talk(setup(), vec![refused, plain(&[text("Sure.")], "end_turn")]).await;
    let (reply, _) = good_turn(&mut chat, vec![said("Something bad")]).await;
    assert_eq!((reply.end, reply.text.as_str()), (End::Refused, "This looks like an attack."));
    good_turn(&mut chat, vec![said("Something nice")]).await;
    let messages = without(&server.bodies()[1]["messages"], &["cache_control"]);
    assert_eq!(messages, json!([{ "role": "user", "content": [{ "type": "text", "text": "Something nice" }] }]));
}

#[tokio::test]
async fn an_answer_that_runs_out_of_room_keeps_what_is_whole() {
    let mut cut = vec![json!({ "type": "message_start", "message": {
        "id": "msg_1", "type": "message", "role": "assistant", "model": "claude-haiku-5-5", "content": [],
        "stop_reason": null, "stop_sequence": null, "usage": usage(100, 0, 0, 1)
    }})];
    cut.extend(begin(0, &text("I will type it.")));
    cut.push(json!({ "type": "content_block_stop", "index": 0 }));
    let mut half = begin(1, &own("x", "open", json!({ "what": "Paint" })));
    half.pop();
    cut.extend(half);
    cut.push(json!({ "type": "message_delta", "delta": { "stop_reason": "max_tokens", "stop_sequence": null }, "usage": usage(100, 0, 0, 4_000) }));
    cut.push(json!({ "type": "message_stop" }));
    let (server, mut chat) =
        talk(setup(), vec![Say::Stream(vec![(0, events(&cut))]), plain(&[text("Done.")], "end_turn")]).await;
    let (reply, _) = good_turn(&mut chat, vec![said("Write a lot")]).await;
    assert_eq!((reply.end, reply.calls.len()), (End::TooLong, 0));
    good_turn(&mut chat, vec![said("Go on")]).await;
    let messages = without(&server.bodies()[1]["messages"], &["cache_control"]);
    assert_eq!(messages[1], json!({ "role": "assistant", "content": [{ "type": "text", "text": "I will type it." }] }));
    assert_eq!(messages[2]["content"][0]["text"], "Go on");
}

fn search(id: &str) -> Value {
    json!({ "type": "server_tool_use", "id": id, "name": "web_search", "input": { "query": "weather" } })
}

fn found(id: &str) -> Value {
    json!({ "type": "web_search_tool_result", "tool_use_id": id, "content": [
        { "type": "web_search_result", "url": "https://example.com", "title": "Weather", "encrypted_content": "abc", "page_age": null }
    ]})
}

#[tokio::test]
async fn a_pause_in_web_research_is_bridged() {
    let used = json!({
        "input_tokens": 100, "output_tokens": 20, "cache_read_input_tokens": 0, "cache_creation_input_tokens": 0,
        "server_tool_use": { "web_search_requests": 1, "web_fetch_requests": 0 }
    });
    let first = answer(&[text("Let me look."), search("s1"), found("s1")], "pause_turn", used);
    let (server, mut chat) =
        talk(Setup { web: true, ..setup() }, vec![first, plain(&[text("It is sunny.")], "end_turn")]).await;
    let (reply, news) = good_turn(&mut chat, vec![said("Weather?")]).await;
    assert_eq!((reply.text.as_str(), reply.end), ("Let me look.\n\nIt is sunny.", End::Finished));
    assert!(news.contains(&News::CallStarted { name: "web_search".into() }));
    assert!((reply.usage.cost - (0.01 + (200.0 * 0.10 + 40.0 * 0.50) / 1e6)).abs() < 1e-12);

    let messages = without(&server.bodies()[1]["messages"], &["cache_control"]);
    assert_eq!(messages.as_array().unwrap().len(), 2, "nothing is added to a pause");
    let kept = &messages[1]["content"];
    assert_eq!(
        (&kept[1]["type"], &kept[2]["content"][0]["encrypted_content"]),
        (&json!("server_tool_use"), &json!("abc"))
    );
}

#[tokio::test]
async fn a_picture_that_is_refused_does_not_spoil_every_turn_after_it() {
    let words = "messages.0.content.1.image.source.base64.data: image dimensions exceed max allowed size: 2576 pixels";
    let refusal = json!({ "type": "error", "error": { "type": "invalid_request_error", "message": words } });
    let answers = vec![Say::Json(400, &[], refusal), plain(&[text("I can't see it.")], "end_turn")];
    let (server, mut chat) = talk(setup(), answers).await;
    let new = vec![said("What is this?"), Input::Picture(picture(9_000, 9_000, "huge"))];
    assert!(matches!(turn(&mut chat, new).await.0, Err(ChatError::Other(_))));
    good_turn(&mut chat, vec![said("Well?")]).await;
    let sent = without(&server.bodies()[1]["messages"], &["cache_control", "type"]);
    let gone = "(There was a picture here, but it could not be sent.)";
    assert_eq!(
        sent,
        json!([{ "role": "user", "content": [{ "text": "What is this?" }, { "text": gone }, { "text": "Well?" }] }])
    );
}

#[tokio::test]
async fn new_words_come_before_old_research() {
    let paused = plain(&[text("Let me look."), search("s1"), found("s1")], "pause_turn");
    let answers = vec![paused, Say::Silence, plain(&[text("Fine, no weather.")], "end_turn")];
    let (server, mut chat) = talk(Setup { web: true, ..setup() }, answers).await;
    let (stop, mut quiet) = (Stop::new(), |_| {});
    tokio::select! {
        _ = chat.turn(vec![said("Weather?")], &mut quiet, &stop) => panic!("the research never ends"),
        () = server.wait_for_requests(2) => {}
    }
    let (reply, _) = good_turn(&mut chat, vec![said("Forget it")]).await;
    assert_eq!(reply.text, "Fine, no weather.");
    let bodies = server.bodies();
    assert_eq!(bodies[1]["messages"].as_array().unwrap().len(), 2, "the research was going on");
    let messages = without(&bodies[2]["messages"], &["cache_control"]);
    assert_eq!(messages[2], json!({ "role": "user", "content": [{ "type": "text", "text": "Forget it" }] }));
}

#[tokio::test]
async fn words_wait_while_a_tool_of_the_provider_is_at_work() {
    let both = [search("s1"), own("a", "open", json!({ "what": "Paint" }))];
    let answers = vec![
        plain(&both, "tool_use"),
        plain(&[found("s1"), text("Sunny.")], "end_turn"),
        plain(&[text("Good night.")], "end_turn"),
    ];
    let (server, mut chat) = talk(Setup { web: true, ..setup() }, answers).await;
    good_turn(&mut chat, vec![said("Weather, and open Paint")]).await;
    let (reply, _) = good_turn(&mut chat, vec![done("a", "Opened."), said("Then say good night")]).await;
    assert_eq!(reply.text, "Sunny.\n\nGood night.");
    let bodies = server.bodies();
    let content = |body: &Value| {
        without(body["messages"].as_array().unwrap().last().unwrap(), &["cache_control"])["content"].clone()
    };
    assert_eq!(content(&bodies[1]), json!([{ "type": "tool_result", "tool_use_id": "a", "content": "Opened." }]));
    assert_eq!(content(&bodies[2]), json!([{ "type": "text", "text": "Then say good night" }]));
}

#[tokio::test]
async fn warming_up_fills_the_cache_once() {
    let empty = Say::Json(
        200,
        &[],
        json!({
            "id": "msg_0", "type": "message", "role": "assistant", "model": "claude-haiku-5-5", "content": [],
            "stop_reason": "max_tokens", "stop_sequence": null, "usage": usage(3, 0, 6_000, 0)
        }),
    );
    let (server, mut chat) =
        talk(Setup { effort: Effort::Medium, ..setup() }, vec![empty, plain(&[text("Hi.")], "end_turn")]).await;
    chat.warm().await.unwrap();
    chat.warm().await.unwrap();
    good_turn(&mut chat, vec![said("Hi")]).await;
    chat.warm().await.unwrap();
    let bodies = server.bodies();
    assert_eq!(bodies.len(), 2);
    assert_eq!((&bodies[0]["max_tokens"], bodies[0].get("stream").filter(|s| **s != json!(false))), (&json!(0), None));
    for part in ["model", "system", "tools", "output_config"] {
        assert_eq!(bodies[0][part], bodies[1][part], "{part} must match or the cache is useless");
    }
    let dollars = (3.0 * 0.10 + 6_000.0 * 0.125 + 100.0 * 0.10 + 20.0 * 0.50) / 1e6;
    assert!((chat.spent().cost - dollars).abs() < 1e-12);
}

#[tokio::test]
async fn thinking_titles_become_status_lines() {
    let blocks = [
        json!({ "type": "thinking", "thinking": "Reading the page\nComparing prices\n", "signature": "s" }),
        text("The first."),
    ];
    let (_server, mut chat) = talk(Setup { effort: Effort::High, ..setup() }, vec![plain(&blocks, "end_turn")]).await;
    let (_, news) = good_turn(&mut chat, vec![said("Which is cheaper?")]).await;
    assert_eq!(news[1..3], [News::Thinking("Reading the page".into()), News::Thinking("Comparing prices".into())]);
}

#[tokio::test]
async fn an_older_model_gets_our_own_computer_tool() {
    let click = own("a", "computer", json!({ "steps": [{ "do": "click", "x": 30, "y": 40 }] }));
    let answers = vec![plain(&[click], "tool_use"), plain(&[text("Clicked.")], "end_turn")];
    let (server, mut chat) = talk(Setup { model: "claude-haiku-4-5".into(), ..setup() }, answers).await;
    let (reply, news) = good_turn(&mut chat, vec![said("Click it")]).await;
    assert!(news.contains(&News::CallStarted { name: "computer".into() }));
    assert_eq!(reply.calls[0].what, Want::Screen(vec![Act::press(Target::At(Point::new(30, 40)))]));
    good_turn(&mut chat, vec![shown("a", "Done", picture(1176, 784, "x"))]).await;
    let bodies = server.bodies();
    assert_eq!((bodies[0].get("thinking"), bodies[0].get("output_config")), (None, None));
    assert_eq!(bodies[0]["tools"][0]["name"], "computer");
    let result = &bodies[1]["messages"][2]["content"][0];
    assert_eq!((result.get("toolset_name"), &result["content"][0]["text"]), (None, &json!("Done")));
}

#[tokio::test]
async fn checking_a_key_is_free() {
    let models = json!({ "data": [], "has_more": false, "first_id": null, "last_id": null });
    let server =
        Server::start(vec![Say::Json(200, &[], models), error(401, &[], "authentication_error", "invalid x-api-key")])
            .await;
    let client = client(&server);
    assert_eq!(check(&client).await, Ok(()));
    assert!(matches!(check(&client).await, Err(ChatError::Key(_))));
    assert!(server.seen().iter().all(|s| s.method == "GET" && s.path.starts_with("/v1/models")));
}
