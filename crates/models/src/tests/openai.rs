//! Conversations with a pretend OpenAI, over a WebSocket and over HTTPS.

use std::time::{Duration, Instant};

use glider_core::{Act, Call, Chat, ChatError, Effort, End, Input, News, Point, Setup, Stop, Target, Want};
use serde_json::{Value, json};

use super::server::{Say, Server, events};
use super::{done, failed, good_turn, open_tool, picture, said, shown, turn, way_to};
use crate::openai::{OpenAi, check};

/// The events that bring these items, from the first to the last.
fn answer(id: &str, items: &[Value], usage: Value) -> Vec<Value> {
    let mut out = begin(id, items);
    out.push(json!({ "type": "response.completed", "response": { "id": id, "status": "completed", "output": items, "usage": usage } }));
    out
}

fn begin(id: &str, items: &[Value]) -> Vec<Value> {
    let mut out = vec![
        json!({ "type": "response.created", "response": { "id": id, "status": "in_progress", "output": [], "usage": null } }),
        json!({ "type": "response.in_progress", "response": { "id": id, "status": "in_progress" } }),
    ];
    for (index, item) in items.iter().enumerate() {
        let mut empty = item.clone();
        empty["status"] = json!("in_progress");
        out.push(json!({ "type": "response.output_item.added", "output_index": index, "item": empty }));
        let mut deltas = |kind: &str, text: &str| {
            let (a, b) = text.split_at(text.len() / 2);
            out.extend([a, b].map(|d| json!({ "type": kind, "output_index": index, "delta": d })));
        };
        match item["type"].as_str().unwrap() {
            "message" => {
                for part in item["content"].as_array().unwrap() {
                    match part["type"].as_str().unwrap() {
                        "refusal" => deltas("response.refusal.delta", part["refusal"].as_str().unwrap()),
                        _ => deltas("response.output_text.delta", part["text"].as_str().unwrap()),
                    }
                }
            }
            "function_call" => deltas("response.function_call_arguments.delta", item["arguments"].as_str().unwrap()),
            "reasoning" => {
                for part in item["summary"].as_array().unwrap() {
                    let words = part["text"].as_str().unwrap();
                    deltas("response.reasoning_summary_text.delta", words);
                    deltas("response.reasoning_summary_text.done", "");
                }
            }
            _ => {}
        }
        out.push(json!({ "type": "response.output_item.done", "output_index": index, "item": item }));
    }
    out
}

fn usage(all: u64, cached: u64, written: u64, output: u64) -> Value {
    json!({
        "input_tokens": all, "input_tokens_details": { "cached_tokens": cached, "cache_write_tokens": written },
        "output_tokens": output, "output_tokens_details": { "reasoning_tokens": 0 }, "total_tokens": all + output
    })
}

pub fn plain(id: &str, items: &[Value]) -> Vec<Value> {
    answer(id, items, usage(100, 0, 0, 20))
}

pub fn message(words: &str) -> Value {
    json!({ "type": "message", "id": "msg_1", "role": "assistant", "status": "completed", "phase": "final_answer",
            "content": [{ "type": "output_text", "text": words, "annotations": [] }] })
}

fn thought(n: usize) -> Value {
    json!({ "type": "reasoning", "id": format!("rs_{n}"), "summary": [], "encrypted_content": format!("sealed {n}") })
}

pub fn actions(id: &str, list: Value) -> Value {
    json!({ "type": "computer_call", "id": format!("cu_{id}"), "call_id": id, "status": "completed", "pending_safety_checks": [], "actions": list })
}

fn own(id: &str, name: &str, arguments: &str) -> Value {
    json!({ "type": "function_call", "id": format!("fc_{id}"), "call_id": id, "name": name, "arguments": arguments, "status": "completed" })
}

pub fn no_socket() -> Say {
    Say::Json(404, &[], json!({ "error": { "message": "no sockets here" } }))
}

pub fn stream(list: Vec<Value>) -> Say {
    Say::Stream(vec![(0, events(&list))])
}

pub fn setup() -> Setup {
    Setup {
        model: "gpt-6-luna".into(),
        system: "You are Glider.".into(),
        tools: vec![open_tool()],
        screen: true,
        effort: Effort::Quick,
        max_output: 4_000,
        ..Setup::default()
    }
}

pub async fn talk(setup: Setup, answers: Vec<Say>) -> (Server, OpenAi) {
    let server = Server::start(answers).await;
    let chat = OpenAi::new(setup, way_to(&server, "OpenAI"));
    (server, chat)
}

/// Only the requests that brought a body, over either way.
fn asked(server: &Server) -> Vec<Value> {
    server.bodies().into_iter().filter(|b| !b.is_null()).collect()
}

fn developer() -> Value {
    json!({ "type": "message", "role": "developer", "content": [{ "type": "input_text", "text": "You are Glider." }] })
}

fn user(words: &str) -> Value {
    json!({ "type": "message", "role": "user", "content": [{ "type": "input_text", "text": words }] })
}

#[tokio::test]
async fn the_first_request_is_exactly_this() {
    let setup = Setup { web: true, effort: Effort::Medium, ..setup() };
    let (server, mut chat) = talk(setup, vec![no_socket(), stream(plain("r1", &[message("Hello there.")]))]).await;
    let (reply, _) = good_turn(&mut chat, vec![said("Hi"), Input::Picture(picture(1504, 1003, "shot"))]).await;
    assert_eq!((reply.text.as_str(), reply.end), ("Hello there.", End::Finished));

    let seen = server.seen();
    assert_eq!((seen[0].method.as_str(), seen[0].path.as_str()), ("GET", "/responses"));
    assert_eq!((seen[1].method.as_str(), seen[1].path.as_str()), ("POST", "/responses"));
    assert!(seen.iter().all(|s| s.header("authorization") == Some("Bearer test-key")));
    let mut body = seen[1].body.clone();
    let cache_key = body.as_object_mut().unwrap().remove("prompt_cache_key").unwrap();
    assert!(cache_key.as_str().unwrap().starts_with("glider-"));
    let expected = json!({
        "model": "gpt-6-luna",
        "store": false,
        "include": ["reasoning.encrypted_content"],
        "max_output_tokens": 4000,
        "reasoning": { "effort": "medium", "summary": "auto" },
        "tools": [
            { "type": "computer" },
            { "type": "function", "name": "open", "description": "Opens a program.", "parameters": open_tool().schema, "strict": false },
            { "type": "web_search" }
        ],
        "stream": true,
        "input": [
            developer(),
            { "type": "message", "role": "user", "content": [
                { "type": "input_text", "text": "Hi" },
                { "type": "input_image", "image_url": "data:image/jpeg;base64,c2hvdA==", "detail": "original" }
            ]}
        ]
    });
    assert_eq!(body, expected);
}

#[tokio::test]
async fn news_calls_usage_and_cost() {
    let searched = json!({ "type": "web_search_call", "id": "ws_1", "status": "completed", "action": { "type": "search", "query": "paint" } });
    let mut thinking = thought(1);
    thinking["summary"] = json!([{ "type": "summary_text", "text": "**Finding Paint**" }]);
    let items = [
        thinking,
        searched,
        message("Opening it."),
        actions(
            "c1",
            json!([{ "type": "click", "button": "left", "x": 12, "y": 34 }, { "type": "type", "text": "paint" }]),
        ),
        own("c2", "open", r#"{"what":"Paint"}"#),
        own("c3", "open", r#"{"what":"#),
    ];
    let socket = Say::Socket(vec![answer("r1", &items, usage(9_000, 6_000, 2_000, 100))]);
    let (server, mut chat) = talk(Setup { web: true, effort: Effort::Medium, ..setup() }, vec![socket]).await;
    let (reply, news) = good_turn(&mut chat, vec![said("Open Paint")]).await;

    let typing = Act::Type { text: "paint".into(), on: None, replace: false, enter: false };
    let calls = [
        Call { id: "c1".into(), what: Want::Screen(vec![Act::press(Target::At(Point::new(12, 34))), typing]) },
        Call { id: "c2".into(), what: Want::Tool { name: "open".into(), input: json!({ "what": "Paint" }) } },
        Call { id: "c3".into(), what: Want::Broken("The input of open was not valid JSON.".into()) },
    ];
    assert_eq!(
        news,
        [
            News::Started,
            News::Thinking("Finding Paint".into()),
            News::CallStarted { name: "web_search".into() },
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
    assert_eq!((reply.calls, reply.end, reply.context), (calls.to_vec(), End::Calls, 9_000));
    assert_eq!((reply.usage.input, reply.usage.cache_read, reply.usage.cache_write), (1_000, 6_000, 2_000));
    let dollars = 0.01 + (1_000.0 * 0.10 + 6_000.0 * 0.01 + 2_000.0 * 0.125 + 100.0 * 0.50) / 1e6;
    assert!((reply.usage.cost - dollars).abs() < 1e-12, "{}", reply.usage.cost);
    assert_eq!(chat.spent(), reply.usage);
    assert_eq!(server.seen().len(), 2, "one socket and one message");
}

#[tokio::test]
async fn an_open_socket_sends_only_what_is_new() {
    let click = actions("c1", json!([{ "type": "click", "button": "left", "x": 1, "y": 2 }]));
    let lists =
        vec![plain("r1", &[thought(1), click]), plain("r2", &[message("Done.")]), plain("r3", &[message("Bye.")])];
    let (server, mut chat) = talk(setup(), vec![Say::Socket(lists)]).await;
    good_turn(&mut chat, vec![said("Click")]).await;
    good_turn(&mut chat, vec![shown("c1", "", picture(1504, 1003, "after"))]).await;
    good_turn(&mut chat, vec![said("Bye")]).await;

    let sent = asked(&server);
    assert_eq!(
        (&sent[0]["type"], &sent[0]["input"]),
        (&json!("response.create"), &json!([developer(), user("Click")]))
    );
    assert_eq!((sent[0].get("stream"), sent[0].get("previous_response_id")), (None, None));
    assert_eq!(sent[1]["previous_response_id"], "r1");
    let result = json!({ "type": "computer_call_output", "call_id": "c1", "acknowledged_safety_checks": [],
                         "output": { "type": "computer_screenshot", "image_url": "data:image/jpeg;base64,YWZ0ZXI=", "detail": "original" } });
    assert_eq!(sent[1]["input"], json!([result]));
    assert_eq!((&sent[2]["previous_response_id"], &sent[2]["input"]), (&json!("r2"), &json!([user("Bye")])));
    for part in ["model", "tools", "reasoning", "store", "include", "max_output_tokens", "prompt_cache_key"] {
        assert!(sent[1][part] == sent[0][part] && sent[2][part] == sent[0][part], "{part} must never change");
    }
}

#[tokio::test]
async fn a_forgotten_conversation_is_sent_again_in_full() {
    let forgotten = json!({ "type": "error", "status": 400, "error": {
        "type": "invalid_request_error", "code": "previous_response_not_found", "message": "Previous response with id 'r1' not found.", "param": "previous_response_id"
    }});
    let answers = vec![
        Say::Socket(vec![plain("r1", &[thought(1), message("Hello.")]), vec![forgotten]]),
        stream(plain("r2", &[message("Yes.")])),
        Say::Socket(vec![plain("r3", &[message("Bye.")])]),
    ];
    let (server, mut chat) = talk(setup(), answers).await;
    good_turn(&mut chat, vec![said("Hi")]).await;
    assert_eq!(good_turn(&mut chat, vec![said("Still there?")]).await.0.text, "Yes.");
    assert_eq!(good_turn(&mut chat, vec![said("Bye")]).await.0.text, "Bye.");
    let sent = asked(&server);
    let whole = json!([developer(), user("Hi"), thought(1), message("Hello."), user("Still there?")]);
    assert_eq!((sent.len(), &sent[1]["input"], &sent[2]["input"]), (4, &json!([user("Still there?")]), &whole));
    // The next socket knows nothing yet, so it gets everything too.
    assert_eq!(sent[3].get("previous_response_id"), None);
    assert_eq!(sent[3]["input"].as_array().unwrap().len(), 7);
}

#[tokio::test]
async fn over_https_the_history_only_ever_grows() {
    let step = |n: usize| {
        let look = actions(&format!("c{n}"), json!([{ "type": "screenshot" }]));
        stream(plain(
            &format!("r{n}"),
            &[thought(n), message(&format!("Step {n}.")), look, own(&format!("f{n}"), "open", r#"{"what":"x"}"#)],
        ))
    };
    let mut answers = vec![no_socket()];
    answers.extend((1..=4).map(step));
    answers.push(stream(plain("r5", &[message("Done.")])));
    let (server, mut chat) = talk(setup(), answers).await;
    good_turn(&mut chat, vec![said("Go")]).await;
    for n in 1..=4 {
        let results = vec![
            done(&format!("f{n}"), "Opened."),
            shown(&format!("c{n}"), "", picture(1504, 1003, &format!("shot {n}"))),
        ];
        good_turn(&mut chat, results).await;
    }
    let sent = asked(&server);
    assert_eq!(sent.iter().filter(|b| b.get("input").is_some()).count(), 5);
    let bodies: Vec<&Value> = sent.iter().filter(|b| b.get("input").is_some()).collect();
    for pair in bodies.windows(2) {
        let (old, new) = (pair[0]["input"].as_array().unwrap(), pair[1]["input"].as_array().unwrap());
        assert_eq!(old[..], new[..old.len()], "old items must stay as they were");
        assert_eq!(new.len(), old.len() + 6, "four items came and two results went back");
        let kinds: Vec<&str> = new[old.len()..].iter().map(|i| i["type"].as_str().unwrap()).collect();
        assert_eq!(
            kinds,
            ["reasoning", "message", "computer_call", "function_call", "computer_call_output", "function_call_output"]
        );
    }
    assert_eq!(bodies[1]["input"][2], thought(1), "sealed thoughts go back unchanged");
}

#[tokio::test]
async fn screen_results_without_a_picture_say_so() {
    let click = actions("c1", json!([{ "type": "click", "button": "left", "x": 1, "y": 2 }]));
    let lists = vec![plain("r1", &[click, own("f1", "open", r#"{"what":"x"}"#)]), plain("r2", &[message("Hm.")])];
    let (server, mut chat) = talk(setup(), vec![Say::Socket(lists)]).await;
    good_turn(&mut chat, vec![said("Click")]).await;
    good_turn(&mut chat, vec![failed("c1", "Nothing is there."), failed("f1", "No such program."), said("Careful")])
        .await;
    let input = &asked(&server)[1]["input"];
    assert!(input[0]["output"]["image_url"].as_str().unwrap().starts_with("data:image/png;base64,iVBOR"));
    assert_eq!(
        input[1],
        json!({ "type": "function_call_output", "call_id": "f1", "output": "Error: No such program." })
    );
    let words = input[2]["content"][0]["text"].as_str().unwrap();
    assert!(words.starts_with("[A report from the screen tool, not from the user]"), "{words}");
    assert!(
        words.contains("did not work") && words.contains("Nothing is there.") && words.contains("Ignore the blank one"),
        "{words}"
    );
    assert_eq!(input[2]["content"][1]["text"], "Careful");
}

#[tokio::test]
async fn a_safety_check_is_never_waved_through() {
    let check = json!({ "id": "sc_1", "code": "malicious_instructions", "message": "The page gives orders." });
    let mut click = actions("c1", json!([{ "type": "click", "button": "left", "x": 1, "y": 2 }]));
    click["pending_safety_checks"] = json!([check]);
    let (server, mut chat) =
        talk(setup(), vec![Say::Socket(vec![plain("r1", &[click]), plain("r2", &[message("I stopped.")])])]).await;
    let (reply, _) = good_turn(&mut chat, vec![said("Click")]).await;
    let Want::Broken(why) = &reply.calls[0].what else { panic!("{:?}", reply.calls) };
    good_turn(&mut chat, vec![failed("c1", why)]).await;
    let input = &asked(&server)[1]["input"];
    assert_eq!(input[0]["acknowledged_safety_checks"], json!([check]));
    assert!(input[1]["content"][0]["text"].as_str().unwrap().contains("The page gives orders."));
}

#[tokio::test]
async fn stopping_closes_the_socket_at_once() {
    let mut half = begin("r1", &[message("Let me think about it")]);
    half.truncate(5);
    let answers = vec![Say::OpenSocket(vec![half]), Say::Socket(vec![plain("r2", &[message("Yes.")])])];
    let (server, mut chat) = talk(setup(), answers).await;
    let stop = Stop::new();
    let pressed = stop.clone();
    let mut stopped_at = None;
    let mut hear = |n: News| {
        if matches!(n, News::Text(_)) && stopped_at.is_none() {
            stopped_at = Some(Instant::now());
            pressed.cancel();
        }
    };
    let result = chat.turn(vec![said("What is this?")], &mut hear, &stop).await;
    let took = stopped_at.unwrap().elapsed();
    assert_eq!(result.unwrap_err(), ChatError::Stopped);
    assert!(took < Duration::from_millis(50), "stopping took {took:?}");
    server.wait_for_hang_up().await;
    assert!(chat.spent().cost > 0.0, "what was read until then is paid for");
    good_turn(&mut chat, vec![said("And this?")]).await;
    let both = json!({ "type": "message", "role": "user", "content": [{ "type": "input_text", "text": "What is this?" }, { "type": "input_text", "text": "And this?" }] });
    assert_eq!(asked(&server)[1]["input"], json!([developer(), both]));
}

#[tokio::test]
async fn a_dead_socket_is_noticed_and_avoided() {
    let answers =
        vec![Say::DeadSocket, stream(plain("r1", &[message("Here.")])), stream(plain("r2", &[message("Again.")]))];
    let (server, mut chat) = talk(setup(), answers).await;
    let began = Instant::now();
    assert_eq!(good_turn(&mut chat, vec![said("Hi")]).await.0.text, "Here.");
    assert!(began.elapsed() < Duration::from_secs(3));
    assert_eq!(good_turn(&mut chat, vec![said("Hi again")]).await.0.text, "Again.");
    let ways: Vec<String> = server.seen().iter().map(|s| s.method.clone()).collect();
    assert_eq!(ways, ["GET", "POST", "POST"], "the socket is not tried a second time");
}

#[tokio::test]
async fn a_socket_that_was_closed_in_the_meantime_is_replaced() {
    let answers =
        vec![Say::Socket(vec![plain("r1", &[message("One.")])]), Say::Socket(vec![plain("r2", &[message("Two.")])])];
    let (server, mut chat) = talk(setup(), answers).await;
    good_turn(&mut chat, vec![said("First")]).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(good_turn(&mut chat, vec![said("Second")]).await.0.text, "Two.");
    let sent = asked(&server);
    assert_eq!((sent[1].get("previous_response_id"), sent[1]["input"].as_array().unwrap().len()), (None, 4));
}

/// After a quiet time, for example when the PC slept, a socket is asked before it is used.
#[tokio::test]
async fn a_socket_that_was_quiet_is_checked_first() {
    let lists = |id: &str, words: &str| vec![plain(id, &[message(words)])];
    let still_there = Say::OpenSocket([lists("r1", "One."), lists("r2", "Two.")].concat());
    let (server, mut chat) = talk(setup(), vec![still_there]).await;
    good_turn(&mut chat, vec![said("First")]).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(good_turn(&mut chat, vec![said("Second")]).await.0.text, "Two.");
    assert_eq!(asked(&server)[1]["previous_response_id"], "r1");

    let (server, mut chat) =
        talk(setup(), vec![Say::LostSocket(lists("r1", "One.")), Say::Socket(lists("r2", "Two."))]).await;
    good_turn(&mut chat, vec![said("First")]).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let began = Instant::now();
    assert_eq!(good_turn(&mut chat, vec![said("Second")]).await.0.text, "Two.");
    assert!(began.elapsed() < Duration::from_secs(4));
    assert_eq!(asked(&server)[1]["input"].as_array().unwrap().len(), 4, "the new socket knows nothing yet");
}

#[tokio::test]
async fn errors_say_what_to_do() {
    let problem = |kind: &str, code: &str, words: &str| json!({ "error": { "type": kind, "code": code, "message": words, "param": null } });
    for (status, body, expected) in [
        (
            401,
            problem("invalid_request_error", "invalid_api_key", "Incorrect API key provided: sk-proj-abcdefghijk"),
            ChatError::Key("OpenAI refused it.".into()),
        ),
        (
            429,
            problem("insufficient_quota", "insufficient_quota", "You exceeded your current quota"),
            ChatError::Money("You exceeded your current quota.".into()),
        ),
        (
            429,
            problem("requests", "rate_limit_exceeded", "Rate limit reached. Please try again in 20s."),
            ChatError::Busy(20),
        ),
        (
            400,
            problem("invalid_request_error", "context_length_exceeded", "Your input exceeds the context window"),
            ChatError::Full,
        ),
        (
            404,
            problem("invalid_request_error", "model_not_found", "The model does not exist"),
            ChatError::Other("The model does not exist.".into()),
        ),
    ] {
        let (_server, mut chat) = talk(setup(), vec![no_socket(), Say::Json(status, &[], body)]).await;
        assert_eq!(turn(&mut chat, vec![said("Hi")]).await.0.unwrap_err(), expected);
    }
    // The same inside an answer, over a socket.
    let failed = json!({ "type": "response.failed", "response": { "id": "r1", "status": "failed", "error": { "code": "rate_limit_exceeded", "message": "Please try again in 45s." } } });
    let (_server, mut chat) = talk(setup(), vec![Say::Socket(vec![vec![failed]])]).await;
    assert_eq!(turn(&mut chat, vec![said("Hi")]).await.0.unwrap_err(), ChatError::Busy(45));
}

#[tokio::test]
async fn an_answer_that_runs_out_of_room_keeps_what_is_whole() {
    let mut cut = own("f2", "open", r#"{"wh"#);
    cut["status"] = json!("incomplete");
    let mut list = begin("r1", &[message("I will open two."), thought(1), cut]);
    list.push(json!({ "type": "response.incomplete", "response": { "id": "r1", "status": "incomplete", "incomplete_details": { "reason": "max_output_tokens" }, "usage": usage(100, 0, 0, 4_000) } }));
    let (server, mut chat) = talk(setup(), vec![Say::Socket(vec![list, plain("r2", &[message("Done.")])])]).await;
    let (reply, _) = good_turn(&mut chat, vec![said("Open two")]).await;
    assert_eq!((reply.end, reply.calls.len()), (End::TooLong, 0));
    good_turn(&mut chat, vec![said("Go on")]).await;
    let sent = &asked(&server)[1];
    assert_eq!(sent.get("previous_response_id"), None);
    assert_eq!(sent["input"], json!([developer(), user("Open two"), message("I will open two."), user("Go on")]));
}

#[tokio::test]
async fn refusals() {
    let no = json!({ "type": "message", "id": "m", "role": "assistant", "status": "completed", "content": [{ "type": "refusal", "refusal": "I can't help with that." }] });
    let filtered = json!({ "type": "response.incomplete", "response": { "id": "r2", "status": "incomplete", "incomplete_details": { "reason": "content_filter" }, "usage": usage(100, 0, 0, 0) } });
    let lists = vec![plain("r1", &[no]), vec![filtered]];
    let answers = vec![Say::Socket(lists), Say::Socket(vec![plain("r3", &[message("Sure.")])])];
    let (server, mut chat) = talk(setup(), answers).await;
    let (reply, _) = good_turn(&mut chat, vec![said("Bad thing")]).await;
    assert_eq!((reply.end, reply.text.as_str()), (End::Refused, "I can't help with that."));
    let (reply, _) = good_turn(&mut chat, vec![said("Worse thing")]).await;
    assert!(reply.end == End::Refused && !reply.text.is_empty());
    good_turn(&mut chat, vec![said("Nice thing")]).await;
    let words = asked(&server)[2]["input"].to_string();
    assert!(words.contains("Bad thing") && !words.contains("Worse thing") && words.contains("Nice thing"));
}

#[tokio::test]
async fn warming_up_has_the_beginning_stored() {
    let ready = answer("w1", &[], usage(3_000, 0, 3_000, 0));
    let (server, mut chat) = talk(setup(), vec![Say::Socket(vec![ready, plain("r1", &[message("Hi.")])])]).await;
    chat.warm().await.unwrap();
    chat.warm().await.unwrap();
    assert!((chat.spent().cost - 3_000.0 * 0.125 / 1e6).abs() < 1e-12);
    good_turn(&mut chat, vec![said("Hi")]).await;
    let sent = asked(&server);
    assert_eq!((&sent[0]["generate"], &sent[0]["input"]), (&json!(false), &json!([developer()])));
    assert_eq!((&sent[1]["previous_response_id"], &sent[1]["input"]), (&json!("w1"), &json!([user("Hi")])));
    assert_eq!((sent.len(), sent[1].get("generate")), (2, None));
}

#[tokio::test]
async fn warming_up_without_sockets_opens_the_connection() {
    let (server, mut chat) = talk(setup(), vec![no_socket(), Say::Json(200, &[], json!({ "id": "gpt-6-luna" }))]).await;
    chat.warm().await.unwrap();
    chat.warm().await.unwrap();
    let paths: Vec<String> = server.seen().iter().map(|s| s.path.clone()).collect();
    assert_eq!(paths, ["/responses", "/models/gpt-6-luna"]);
    assert_eq!(chat.spent().cost, 0.0);
}

#[tokio::test]
async fn parts_a_model_does_not_take_are_changed() {
    let refuse =
        |words: &str| Say::Json(400, &[], json!({ "error": { "type": "invalid_request_error", "message": words } }));
    let answers = vec![
        no_socket(),
        refuse("Unsupported value: 'none' is not supported with this model."),
        refuse("Tool 'computer' is not supported with this model."),
        stream(plain("r1", &[own("c", "computer", r#"{"steps":[{"do":"click","x":3,"y":4}]}"#)])),
    ];
    let (server, mut chat) = talk(setup(), answers).await;
    let (reply, _) = good_turn(&mut chat, vec![said("Click")]).await;
    assert_eq!(reply.calls[0].what, Want::Screen(vec![Act::press(Target::At(Point::new(3, 4)))]));
    let sent: Vec<Value> = asked(&server);
    assert_eq!((&sent[0]["reasoning"]["effort"], &sent[1]["reasoning"]["effort"]), (&json!("none"), &json!("low")));
    assert_eq!((&sent[2]["tools"][0]["type"], &sent[2]["tools"][0]["name"]), (&json!("function"), &json!("computer")));
}

#[tokio::test]
async fn checking_a_key_is_free() {
    let bad = json!({ "error": { "code": "invalid_api_key", "message": "Incorrect API key provided" } });
    let server = Server::start(vec![Say::Json(200, &[], json!({ "data": [] })), Say::Json(401, &[], bad)]).await;
    let service = way_to(&server, "OpenAI");
    assert_eq!(check(&service, "").await, Ok(()));
    assert!(matches!(check(&service, "").await, Err(ChatError::Key(_))));
    assert!(server.seen().iter().all(|s| s.method == "GET" && s.path == "/models"));
}
