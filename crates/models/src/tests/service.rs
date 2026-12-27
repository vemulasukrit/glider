//! Conversations with a pretend service that speaks OpenAI's older chat format.

use std::time::{Duration, Instant};

use glider_core::{Act, Chat, ChatError, Effort, End, Input, News, Point, Service, Setup, Stop, Target, Want};
use serde_json::{Value, json};

use super::server::{Say, Server};
use super::{done, failed, good_turn, open_tool, picture, said, shown, turn};
use crate::http::shared_client;
use crate::service::host::Host;
use crate::service::{Compatible, Place, place};

fn settings(server: &Server) -> Service {
    Service {
        name: "Little Llama".into(),
        url: server.url.clone(),
        needs_key: true,
        model: "llama".into(),
        price_in: 0.5,
        price_out: 2.0,
        sees: true,
    }
}

fn way_to(settings: Service) -> Place {
    let host = Host::read(&settings.url).unwrap();
    Place::new(settings, host, Some("test-key".into()), shared_client(true).unwrap()).unwrap()
}

fn setup() -> Setup {
    Setup {
        system: "You are Glider.".into(),
        tools: vec![open_tool()],
        screen: true,
        effort: Effort::Quick,
        max_output: 4_000,
        ..Setup::default()
    }
}

pub async fn talk(answers: Vec<Say>) -> (Server, Compatible) {
    let server = Server::start(answers).await;
    let chat = Compatible::new(setup(), way_to(settings(&server))).unwrap();
    (server, chat)
}

/// A stream of these chunks, with the usual ending.
pub fn stream(chunks: &[Value]) -> Say {
    let mut text: String = chunks.iter().map(|c| format!("data: {c}\n\n")).collect();
    text.push_str("data: [DONE]\n\n");
    Say::Stream(vec![(0, text)])
}

pub fn delta(piece: Value) -> Value {
    json!({ "id": "x", "object": "chat.completion.chunk", "choices": [{ "index": 0, "delta": piece, "finish_reason": null }] })
}

pub fn end(reason: &str) -> Value {
    json!({ "id": "x", "choices": [{ "index": 0, "delta": {}, "finish_reason": reason }] })
}

fn usage(prompt: u64, cached: u64, output: u64) -> Value {
    json!({ "id": "x", "choices": [], "usage": { "prompt_tokens": prompt, "completion_tokens": output, "prompt_tokens_details": { "cached_tokens": cached } } })
}

fn words(text: &str) -> Say {
    stream(&[delta(json!({ "role": "assistant", "content": text })), end("stop"), usage(10, 0, 5)])
}

fn tool(id: &str, what: &str) -> Value {
    json!({ "index": 0, "id": id, "type": "function", "function": { "name": "open", "arguments": format!("{{\"what\":\"{what}\"}}") } })
}

fn want(what: &str) -> Want {
    Want::Tool { name: "open".into(), input: json!({ "what": what }) }
}

#[tokio::test]
async fn the_first_request_is_exactly_this() {
    let (server, mut chat) = talk(vec![words("Hello there.")]).await;
    let (reply, _) = good_turn(&mut chat, vec![said("Hi"), Input::Picture(picture(1176, 784, "shot"))]).await;
    assert_eq!((reply.text.as_str(), reply.end), ("Hello there.", End::Finished));
    let seen = &server.seen()[0];
    assert_eq!((seen.method.as_str(), seen.path.as_str()), ("POST", "/v1/chat/completions"));
    assert_eq!(seen.header("authorization"), Some("Bearer test-key"));
    let own = |tool: glider_core::Tool| json!({ "type": "function", "function": { "name": tool.name, "description": tool.about, "parameters": tool.schema } });
    let expected = json!({
        "model": "llama",
        "stream": true,
        "max_tokens": 4000,
        "stream_options": { "include_usage": true },
        "reasoning_effort": "none",
        "tools": [own(crate::screen_tool::tool()), own(open_tool())],
        "messages": [
            { "role": "system", "content": "You are Glider." },
            { "role": "user", "content": [
                { "type": "text", "text": "Hi" },
                { "type": "text", "text": "[Picture] 1176 x 784 pixels:" },
                { "type": "image_url", "image_url": { "url": "data:image/jpeg;base64,c2hvdA==" } }
            ]}
        ]
    });
    assert_eq!(seen.body, expected);
}

#[tokio::test]
async fn news_calls_usage_and_cost() {
    let chunks = [
        delta(json!({ "role": "assistant", "content": "" })),
        delta(json!({ "content": "<thi" })),
        delta(json!({ "content": "nk>Paint, then.</think>\n\nOpening" })),
        delta(json!({ "content": " it." })),
        delta(
            json!({ "tool_calls": [{ "index": 0, "id": "c1", "type": "function", "function": { "name": "open", "arguments": "" } }] }),
        ),
        delta(json!({ "tool_calls": [{ "index": 0, "function": { "arguments": "{\"what\":" } }] })),
        delta(json!({ "tool_calls": [{ "index": 0, "function": { "arguments": "\"Paint\"}" } }] })),
        delta(
            json!({ "tool_calls": [{ "index": 1, "id": "c2", "type": "function", "function": { "name": "computer", "arguments": "{\"steps\":[{\"do\":\"click\",\"x\":3,\"y\":4}]}" } }] }),
        ),
        end("tool_calls"),
        usage(3_000, 1_000, 200),
    ];
    let (_server, mut chat) = talk(vec![stream(&chunks)]).await;
    let (reply, news) = good_turn(&mut chat, vec![said("Open Paint")]).await;
    let click = Want::Screen(vec![Act::press(Target::At(Point::new(3, 4)))]);
    let told: Vec<String> = news
        .iter()
        .map(|n| match n {
            News::Started => "started".into(),
            News::Text(t) => format!("text {t}"),
            News::Thinking(t) => format!("thinking {t}"),
            News::CallStarted { name } => format!("begins {name}"),
            News::Call(c) => format!("call {}", c.id),
        })
        .collect();
    assert_eq!(
        told,
        [
            "started",
            "thinking Paint, then.",
            "text Opening",
            "text  it.",
            "begins open",
            "call c1",
            "begins computer",
            "call c2"
        ]
    );
    let calls: Vec<Want> = reply.calls.into_iter().map(|c| c.what).collect();
    assert_eq!((calls, reply.end, reply.context), (vec![want("Paint"), click], End::Calls, 3_000));
    // Without a price for cached tokens they are counted in full.
    assert!((reply.usage.cost - (3_000.0 * 0.5 + 200.0 * 2.0) / 1e6).abs() < 1e-12);
    assert_eq!((reply.usage.input, reply.usage.cache_read, reply.usage.output), (2_000, 1_000, 200));
}

#[tokio::test]
async fn the_history_holds_what_the_service_needs() {
    let mut call = tool("c1", "Paint");
    call["extra_content"] = json!({ "google": { "thought_signature": "sig" } });
    let first = [
        delta(json!({ "reasoning_content": "Hm. " })),
        delta(json!({ "reasoning_content": "Paint." })),
        delta(
            json!({ "reasoning_details": [{ "type": "reasoning.text", "index": 0, "text": "Let me", "signature": null }] }),
        ),
        delta(
            json!({ "reasoning_details": [{ "type": "reasoning.text", "index": 0, "text": " see", "signature": "s" }] }),
        ),
        delta(json!({ "tool_calls": [call] })),
        end("tool_calls"),
    ];
    let screen = |id: &str| {
        stream(&[
            delta(
                json!({ "tool_calls": [{ "id": id, "function": { "name": "computer", "arguments": { "steps": [{ "do": "look" }] } } }] }),
            ),
            end("tool_calls"),
        ])
    };
    let answers = vec![stream(&first), screen("c2"), screen("c3"), screen("c4"), words("Done.")];
    let (server, mut chat) = talk(answers).await;
    good_turn(&mut chat, vec![said("Open Paint")]).await;
    good_turn(&mut chat, vec![failed("c1", "No such program."), said("Never mind")]).await;
    for (n, id) in ["c2", "c3", "c4"].iter().enumerate() {
        good_turn(&mut chat, vec![shown(id, "", picture(1176, 784, &format!("shot {n}")))]).await;
    }
    let bodies = server.bodies();
    let messages = bodies[1]["messages"].as_array().unwrap();
    assert_eq!(messages[..2], bodies[0]["messages"].as_array().unwrap()[..]);
    assert_eq!(
        messages[2..],
        [
            json!({
                "role": "assistant", "content": null,
                "reasoning_details": [{ "type": "reasoning.text", "index": 0, "text": "Let me see", "signature": "s" }],
                "reasoning_content": "Hm. Paint.",
                "tool_calls": [{
                    "id": "c1", "type": "function", "function": { "name": "open", "arguments": "{\"what\":\"Paint\"}" },
                    "extra_content": { "google": { "thought_signature": "sig" } }
                }]
            }),
            json!({ "role": "tool", "tool_call_id": "c1", "content": "Error: No such program." }),
            json!({ "role": "user", "content": "Never mind" }),
        ]
    );
    // A program on this PC gets only the two newest pictures.
    let last = bodies[4]["messages"].to_string();
    assert_eq!((last.matches("image_url\":{").count(), last.matches("An older picture").count()), (2, 1));
    let newest = bodies[4]["messages"].as_array().unwrap().last().unwrap();
    assert_eq!(
        newest["content"][0]["text"],
        "[The screen now, sent by the tool and not by the user] 1176 x 784 pixels:"
    );
}

/// Real services bend the format in all of these ways.
#[tokio::test]
async fn every_known_way_of_writing_calls_is_understood() {
    let named = |id: Value, index: Value, arguments: Value| json!({ "index": index, "id": id, "function": { "name": "open", "arguments": arguments } });
    let (one, two) = ("{\"what\":\"a\"}", "{\"what\":\"b\"}");
    let cases: Vec<(&str, Vec<Value>)> = vec![
        (
            "both calls have the number 0",
            vec![named(json!("x"), json!(0), json!(one)), named(json!("y"), json!(0), json!(two))],
        ),
        ("no numbers", vec![named(json!("x"), Value::Null, json!(one)), named(json!("y"), Value::Null, json!(two))]),
        ("no ids", vec![named(Value::Null, json!(0), json!(one)), named(Value::Null, json!(1), json!(two))]),
        ("neither", vec![named(Value::Null, Value::Null, json!(one)), named(Value::Null, Value::Null, json!(two))]),
        ("the same id twice", vec![named(json!("x"), json!(0), json!(one)), named(json!("x"), json!(1), json!(two))]),
        (
            "input as JSON",
            vec![
                named(json!("x"), json!(0), json!({ "what": "a" })),
                named(json!("y"), json!(1), json!({ "what": "b" })),
            ],
        ),
        (
            "mixed pieces with the name repeated",
            vec![
                named(json!("x"), json!(0), json!("{\"what\":")),
                named(json!("y"), json!(1), json!("{\"what\":")),
                named(json!("x"), json!(0), json!("\"a\"}")),
                named(json!("y"), json!(1), json!("\"b\"}")),
            ],
        ),
    ];
    for (what, pieces) in cases {
        let mut chunks: Vec<Value> = pieces.into_iter().map(|p| delta(json!({ "tool_calls": [p] }))).collect();
        // Some services say "stop" although they are waiting for results.
        chunks.push(end("stop"));
        let (server, mut chat) = talk(vec![stream(&chunks), words("Done.")]).await;
        let (reply, _) = good_turn(&mut chat, vec![said("Open both")]).await;
        let wants: Vec<Want> = reply.calls.iter().map(|c| c.what.clone()).collect();
        assert_eq!((wants, reply.end), (vec![want("a"), want("b")], End::Calls), "{what}");
        let ids: Vec<&str> = reply.calls.iter().map(|c| c.id.as_str()).collect();
        assert!(ids[0] != ids[1] && ids.iter().all(|id| !id.is_empty()), "{what}: {ids:?}");
        good_turn(&mut chat, vec![done(ids[0], "A is open."), done(ids[1], "B is open.")]).await;
        let messages = &server.bodies()[1]["messages"];
        for n in 0..2 {
            assert_eq!(messages[2]["tool_calls"][n]["id"], messages[3 + n]["tool_call_id"], "{what}");
        }
    }
}

#[tokio::test]
async fn an_answer_in_one_piece_is_fine_too() {
    let whole = json!({
        "id": "x", "object": "chat.completion",
        "choices": [{ "index": 0, "message": { "role": "assistant", "content": "Opening.", "tool_calls": [{ "id": "c1", "type": "function", "function": { "name": "open", "arguments": "{\"what\":\"Paint\"}" } }] }, "finish_reason": "tool_calls" }],
        "usage": { "prompt_tokens": 7, "completion_tokens": 3, "cost": 0.25 }
    });
    let (_server, mut chat) = talk(vec![Say::Json(200, &[], whole)]).await;
    let (reply, _) = good_turn(&mut chat, vec![said("Open Paint")]).await;
    assert_eq!((reply.text.as_str(), &reply.calls[0].what), ("Opening.", &want("Paint")));
    assert_eq!(reply.usage.cost, 0.25, "a service that names the price knows it best");
}

#[tokio::test]
async fn a_service_that_forgets_to_hang_up_is_not_waited_for() {
    let all = format!("data: {}\n\ndata: [DONE]\n\n", delta(json!({ "content": "Hello." })));
    let (server, mut chat) = talk(vec![Say::Stream(vec![(0, all), (60_000, String::new())]), words("Again.")]).await;
    let began = Instant::now();
    assert_eq!(good_turn(&mut chat, vec![said("Hi")]).await.0.text, "Hello.");
    assert!(began.elapsed() < Duration::from_secs(2));
    server.wait_for_hang_up().await;
    assert_eq!(good_turn(&mut chat, vec![said("Hi")]).await.0.text, "Again.");
}

#[tokio::test]
async fn an_answer_that_runs_out_of_room_drops_the_half_call() {
    let chunks = [
        delta(json!({ "tool_calls": [tool("c1", "Paint")] })),
        delta(
            json!({ "tool_calls": [{ "index": 1, "id": "c2", "function": { "name": "open", "arguments": "{\"wh" } }] }),
        ),
        end("length"),
    ];
    let (_server, mut chat) = talk(vec![stream(&chunks)]).await;
    let (reply, _) = good_turn(&mut chat, vec![said("Open two")]).await;
    assert_eq!((reply.end, reply.calls.len()), (End::TooLong, 1));
}

#[tokio::test]
async fn parts_that_are_refused_are_left_out_from_then_on() {
    let refuse =
        |words: &str| Say::Json(400, &[], json!({ "error": { "message": words, "type": "invalid_request_error" } }));
    let answers = vec![
        refuse("`reasoning_effort` must be one of `low`, `medium` or `high`"),
        refuse("`reasoning_effort` is not supported with this model"),
        refuse("Unknown parameter: stream_options"),
        words("Fine."),
        words("Hello again."),
    ];
    let (server, mut chat) = talk(answers).await;
    assert_eq!(good_turn(&mut chat, vec![said("Hi")]).await.0.text, "Fine.");
    // The next conversation with the same model has learned from it.
    let mut second = Compatible::new(setup(), way_to(settings(&server))).unwrap();
    good_turn(&mut second, vec![said("Hi")]).await;
    let bodies = server.bodies();
    let efforts: Vec<Option<&str>> = bodies.iter().map(|b| b["reasoning_effort"].as_str()).collect();
    assert_eq!(efforts, [Some("none"), Some("low"), None, None, None]);
    assert!(bodies[3].get("stream_options").is_none() && bodies[4].get("stream_options").is_none());
}

/// A service that takes fewer pictures than expected says so in the middle of the work.
#[tokio::test]
async fn too_many_pictures_are_not_the_end() {
    let look = |id: &str| {
        stream(&[
            delta(
                json!({ "tool_calls": [{ "id": id, "function": { "name": "computer", "arguments": "{\"steps\":[{\"do\":\"look\"}]}" } }] }),
            ),
            end("tool_calls"),
        ])
    };
    let refusal = json!({ "error": { "message": "At most 1 image(s) may be provided in one prompt.", "code": 400 } });
    let (server, mut chat) = talk(vec![look("c1"), look("c2"), Say::Json(400, &[], refusal), words("I see.")]).await;
    good_turn(&mut chat, vec![said("Look twice")]).await;
    good_turn(&mut chat, vec![shown("c1", "", picture(1176, 784, "one"))]).await;
    let (reply, _) = good_turn(&mut chat, vec![shown("c2", "", picture(1176, 784, "two"))]).await;
    assert_eq!(reply.text, "I see.");
    let pictures: Vec<usize> = server.bodies().iter().map(|b| b.to_string().matches("image_url\":{").count()).collect();
    assert_eq!(pictures, [0, 1, 2, 1]);
    assert!(server.bodies()[3].to_string().contains("dHdv"), "the newest one stays");
}

#[tokio::test]
async fn errors_say_what_to_do() {
    let problem = |words: &str| json!({ "error": { "message": words } });
    for (status, body, expected) in [
        (401, problem("Invalid key"), ChatError::Key("Little Llama refused it.".into())),
        (402, problem("Insufficient credits"), ChatError::Money("Insufficient credits.".into())),
        (429, problem("Please try again in 1m2s"), ChatError::Busy(62)),
        (400, problem("This model's maximum context length is 8192 tokens"), ChatError::Full),
    ] {
        let (_server, mut chat) = talk(vec![Say::Json(status, &[], body)]).await;
        assert_eq!(turn(&mut chat, vec![said("Hi")]).await.0.unwrap_err(), expected);
    }
    let (_server, mut chat) =
        talk(vec![Say::Json(400, &[], json!({ "error": "registry.ollama.ai/library/llama does not support tools" }))])
            .await;
    let Err(ChatError::Other(why)) = turn(&mut chat, vec![said("Hi")]).await.0 else { panic!() };
    assert!(why.starts_with("llama can't use tools"), "{why}");
}

#[tokio::test]
async fn a_stream_that_breaks_off_is_an_error() {
    let piece = format!("data: {}\n\n", delta(json!({ "content": "Hello" })));
    for say in [Say::Break(vec![piece.clone()]), Say::Stream(vec![(0, piece.clone())])] {
        let (_server, mut chat) = talk(vec![say]).await;
        assert!(matches!(turn(&mut chat, vec![said("Hi")]).await.0, Err(ChatError::Offline(_))));
    }
    let mut late = delta(json!({ "content": "" }));
    late["error"] = json!({ "code": 502, "message": "Provider disconnected" });
    let (server, mut chat) = talk(vec![stream(&[late]), words("Hello.")]).await;
    assert_eq!(good_turn(&mut chat, vec![said("Hi")]).await.0.text, "Hello.");
    assert_eq!(server.bodies().len(), 2);
}

#[tokio::test]
async fn stopping_hangs_up_at_once() {
    let half = vec![
        (0, format!("data: {}\n\n", delta(json!({ "content": "One, " })))),
        (5_000, "data: [DONE]\n\n".to_owned()),
    ];
    let (server, mut chat) = talk(vec![Say::Stream(half), words("Fine.")]).await;
    let stop = Stop::new();
    let (mut pressed, mut said_so_far) = (None, String::new());
    let mut hear = |news: News| {
        if let News::Text(words) = news {
            said_so_far.push_str(&words);
            pressed = Some(Instant::now());
            stop.cancel();
        }
    };
    let end = chat.turn(vec![said("Count")], &mut hear, &stop).await.unwrap_err();
    let took = pressed.unwrap().elapsed();
    assert_eq!((end, said_so_far.as_str()), (ChatError::Stopped, "One, "));
    assert!(took < Duration::from_millis(50), "{took:?}");
    server.wait_for_hang_up().await;
    assert!(chat.spent().cost > 0.0, "what was read and written until then is paid for");
    good_turn(&mut chat, vec![said("Stop counting")]).await;
    let messages = server.bodies()[1]["messages"].clone();
    assert_eq!(
        messages[1]["content"],
        json!([{ "type": "text", "text": "Count" }, { "type": "text", "text": "Stop counting" }])
    );
}

#[tokio::test]
async fn warming_up_loads_a_model_on_this_pc() {
    let (server, mut chat) = talk(vec![words("H"), words("Hello.")]).await;
    chat.warm().await.unwrap();
    chat.warm().await.unwrap();
    good_turn(&mut chat, vec![said("Hi")]).await;
    let bodies = server.bodies();
    assert_eq!((bodies.len(), &bodies[0]["max_tokens"]), (2, &json!(1)));
    assert_eq!((&bodies[0]["tools"], &bodies[0]["messages"][0]), (&bodies[1]["tools"], &bodies[1]["messages"][0]));
}

#[tokio::test]
async fn warming_up_also_finds_out_what_a_service_does_not_take() {
    let refusal =
        json!({ "error": { "message": "\"llama\" does not support thinking", "type": "invalid_request_error" } });
    let server = Server::start(vec![Say::Json(400, &[], refusal), words("H"), words("Hello.")]).await;
    let named = Setup { effort: Effort::Low, ..setup() };
    let mut chat = Compatible::new(named, way_to(settings(&server))).unwrap();
    chat.warm().await.unwrap();
    good_turn(&mut chat, vec![said("Hi")]).await;
    let asked: Vec<bool> = server.bodies().iter().map(|b| b.get("reasoning_effort").is_some()).collect();
    assert_eq!(asked, [true, false, false]);
}

#[tokio::test]
async fn checking_a_service() {
    let list = json!({ "object": "list", "data": [{ "id": "llama:latest" }, { "id": "qwen3:8b" }] });
    let server = Server::start(vec![Say::Json(200, &[], list.clone()), Say::Json(200, &[], list)]).await;
    assert_eq!(way_to(settings(&server)).check().await, Ok(()));
    let missing = Service { model: "gemma".into(), ..settings(&server) };
    let Err(ChatError::Other(why)) = way_to(missing).check().await else { panic!() };
    assert_eq!(why, "Little Llama does not have the model \"gemma\". It has: llama:latest, qwen3:8b.");
    assert!(server.seen().iter().all(|s| s.path == "/v1/models"));
}

#[tokio::test]
async fn settings_that_can_not_work_are_explained() {
    let reach = |url: &str, key: Option<&str>| {
        let cloud = Service { name: "Cloud".into(), url: url.into(), needs_key: true, ..Service::default() };
        Place::new(cloud, Host::read(url).unwrap(), key.map(Into::into), shared_client(true).unwrap())
    };
    let Err(ChatError::Other(why)) = reach("http://cloud.example.com/v1", Some("secret")) else { panic!() };
    assert!(why.contains("https://"), "{why}");
    assert!(matches!(reach("https://cloud.example.com/v1", None), Err(ChatError::Key(_))));
    assert!(matches!(place("Nowhere", &[]), Err(ChatError::Other(_))));
    // Without a model a service on the internet can't know what to do.
    let unnamed = Service { url: "https://cloud.example.com/v1".into(), needs_key: false, ..Service::default() };
    assert!(matches!(Compatible::new(setup(), way_to(unnamed)), Err(ChatError::Other(_))));
}

#[tokio::test]
async fn the_model_of_the_service_counts_and_not_one_left_over_from_claude() {
    let server = Server::start(vec![words("Hello."), words("Hello.")]).await;
    for (named, used) in [("claude-haiku-5-5", "llama"), ("qwen3:8b", "qwen3:8b")] {
        let mut chat = Compatible::new(Setup { model: named.into(), ..setup() }, way_to(settings(&server))).unwrap();
        good_turn(&mut chat, vec![said("Hi")]).await;
        assert_eq!(server.bodies().last().unwrap()["model"], used);
    }
}

#[tokio::test]
async fn a_model_without_eyes_gets_words() {
    let call = stream(&[delta(json!({ "tool_calls": [tool("c1", "Paint")] })), end("tool_calls")]);
    let server = Server::start(vec![call, words("Fine.")]).await;
    let mut chat = Compatible::new(setup(), way_to(Service { sees: false, ..settings(&server) })).unwrap();
    assert!(!chat.sees());
    good_turn(&mut chat, vec![said("Hi"), Input::Picture(picture(1176, 784, "x"))]).await;
    good_turn(&mut chat, vec![shown("c1", "", picture(1176, 784, "y"))]).await;
    let sent = server.bodies()[1]["messages"].to_string();
    assert!(!sent.contains("image_url") && sent.contains("can't see") && sent.contains("Done."), "{sent}");
}
