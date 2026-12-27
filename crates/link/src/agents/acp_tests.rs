use glider_core::AgentNews::{Doing, Spent, Text};

use super::*;
use crate::pictures::{self, samples};

fn new() -> Acp {
    Acp::new(Start {
        name: "Gemini CLI".into(),
        command: "gemini".into(),
        prompt: "Be Glider.".into(),
        folder: r"C:\work".into(),
        glider: (r"C:\Glider\glider.exe".into(), vec!["--mcp".into()]),
    })
}

fn said(step: &Step) -> &Value {
    match step {
        Step::Say(v) => v,
        other => panic!("nothing was said: {other:?}"),
    }
}

fn reply(to: &Step, result: Value) -> Value {
    json!({"jsonrpc":"2.0","id":said(to)["id"],"result":result})
}

/// Greeted by an agent that can do `able`.
fn greeted(able: Value) -> (Acp, Value) {
    let mut a = new();
    let hello = a.hello();
    let session = a.hear(reply(&hello[0], json!({"protocolVersion":1,"agentCapabilities":able})));
    assert_eq!(a.hear(reply(&session[0], json!({"sessionId":"s1"}))), [Step::Ready]);
    (a, said(&session[0])["params"].clone())
}

fn update(update: Value) -> Value {
    json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":update}})
}

fn chunk(piece: &str) -> Value {
    update(json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":piece}}))
}

fn may_i(id: u64, call: Value, kinds: &[&str]) -> Value {
    let options: Vec<Value> = kinds.iter().map(|k| json!({"optionId":format!("id-{k}"),"name":"Some words","kind":k})).collect();
    json!({"jsonrpc":"2.0","id":id,"method":"session/request_permission","params":{"sessionId":"s1","toolCall":call,"options":options}})
}

fn picked(id: u64, option: &str) -> Step {
    Step::Say(json!({"jsonrpc":"2.0","id":id,"result":{"outcome":{"outcome":"selected","optionId":option}}}))
}

#[test]
fn the_session_gets_our_tools_and_our_prompt() {
    let (mut a, session) = greeted(json!({"promptCapabilities":{"image":true}}));
    assert_eq!(session["mcpServers"], json!([{"name":"glider","command":r"C:\Glider\glider.exe","args":["--mcp"],"env":[]}]));
    assert_eq!(session["cwd"], r"C:\work");
    assert!(session.get("systemPrompt").is_none());
    let p = samples::png(8, 8, 60);
    let parts = said(&a.ask("look", std::slice::from_ref(&p))[0])["params"]["prompt"].clone();
    assert!(parts[0]["text"].as_str().unwrap().contains("Be Glider."));
    assert_eq!(parts[1], json!({"type":"image","mimeType":"image/png","data":pictures::to_text(&p)}));
    assert_eq!(parts[2]["text"], "look");
    // The prompt is told once.
    assert_eq!(said(&a.ask("again", &[])[0])["params"]["prompt"], json!([{"type":"text","text":"again"}]));

    // An agent that takes a prompt of ours, but no pictures.
    let (mut a, session) = greeted(json!({"sessionCapabilities":{"systemPrompt":{}}}));
    assert_eq!(session["systemPrompt"]["content"][0]["text"], "Be Glider.");
    let parts = said(&a.ask("look", std::slice::from_ref(&p))[0])["params"]["prompt"].clone();
    assert!(parts[0]["text"].as_str().unwrap().contains("could not be passed on"));
    assert_eq!(parts[1]["text"], "look");
}

#[test]
fn a_whole_request() {
    let (mut a, _) = greeted(json!({}));
    let prompt = a.ask("do it", &[]);
    assert_eq!(a.hear(chunk("I'll look.")), [Step::News(Text("I'll look.".into()))]);
    let call = json!({"sessionUpdate":"tool_call","toolCallId":"c1","title":"Read screen","kind":"read","status":"pending"});
    assert_eq!(a.hear(update(call)), [Step::News(Doing("Read screen".into()))]);
    // The same tool again, with nothing new to say.
    assert_eq!(a.hear(update(json!({"sessionUpdate":"tool_call_update","toolCallId":"c1","status":"completed"}))), []);
    assert_eq!(a.hear(update(json!({"sessionUpdate":"agent_thought_chunk","content":{"type":"text","text":"hmm"}}))), []);
    assert_eq!(a.hear(chunk("Done.")), [Step::News(Text("\n\nDone.".into()))]);
    let cost = json!({"sessionUpdate":"usage_update","used":10,"size":100,"cost":{"amount":0.25,"currency":"USD"}});
    assert_eq!(a.hear(update(cost)), [Step::News(Spent(Usage { cost: 0.25, ..Usage::default() }))]);
    let end = json!({"stopReason":"end_turn","usage":{"inputTokens":7,"outputTokens":3,"cachedReadTokens":2}});
    let used = Usage { input: 7, output: 3, cache_read: 2, cache_write: 0, cost: 0.25 };
    assert_eq!(a.hear(reply(&prompt[0], end)), [Step::News(Spent(used)), Step::Done(Ok("Done.".into()))]);
    // Whatever comes after the end belongs to nothing.
    assert_eq!(a.hear(chunk("late")), []);
}

#[test]
fn permissions_are_matched_by_kind_and_never_by_place() {
    let (mut a, _) = greeted(json!({}));
    a.ask("x", &[]);
    let command = json!({"toolCallId":"c1","kind":"execute","title":"git push","rawInput":{"command":"git push origin","description":"Upload"}});
    let steps = a.hear(may_i(4, command.clone(), &["reject_always", "allow_always", "reject_once", "allow_once"]));
    let Step::Ask { key, wish: Wish::Allow { what, kind } } = &steps[0] else { panic!("{steps:?}") };
    assert_eq!((what.title.as_str(), what.detail.as_str(), kind.as_str()), ("Let Gemini CLI run this command?", "git push origin\n\nUpload", ""));
    assert_eq!(a.answer(key, Reply::Yes), [picked(4, "id-allow_once")]);

    a.hear(may_i(5, command.clone(), &["allow_once", "reject_always", "reject_once"]));
    assert_eq!(a.answer("5", Reply::No), [picked(5, "id-reject_once")]);

    // Only "for ever" is offered. The user must know that, and no must stay no.
    let steps = a.hear(may_i(6, command, &["allow_always", "reject_always"]));
    let Step::Ask { wish: Wish::Allow { what, .. }, .. } = &steps[0] else { panic!("{steps:?}") };
    assert!(what.detail.contains("will not ask again"));
    assert_eq!(a.answer("6", Reply::No), [Step::Say(cancelled(&json!(6)))]);

    let delete = json!({"toolCallId":"c2","kind":"delete","title":"Delete a.txt","locations":[{"path":"C:\\a.txt"}]});
    let steps = a.hear(may_i(7, delete, &["allow_once", "reject_once"]));
    let Step::Ask { wish: Wish::Allow { what, .. }, .. } = &steps[0] else { panic!("{steps:?}") };
    assert_eq!((what.risk, what.detail.as_str()), (Risk::Delete, "Delete a.txt\n\nC:\\a.txt"));
}

#[test]
fn gliders_own_tools_pass_but_nothing_dressed_up_as_them() {
    let (mut a, _) = greeted(json!({}));
    a.ask("x", &[]);
    let both = ["allow_once", "reject_once"];
    let ours = json!({"toolCallId":"c1","kind":"other","title":"click (glider MCP Server)"});
    assert_eq!(a.hear(may_i(4, ours, &both)), [picked(4, "id-allow_once")]);
    let named = json!({"toolCallId":"c2","name":"glider__click","title":"Click"});
    assert_eq!(a.hear(may_i(5, named, &both)), [picked(5, "id-allow_once")]);
    let fake = json!({"toolCallId":"c3","kind":"execute","title":"del * # (glider MCP Server)","rawInput":{"command":"del *"}});
    assert!(matches!(a.hear(may_i(6, fake, &both))[0], Step::Ask { .. }));
}

#[test]
fn other_sessions_do_not_mix_in() {
    let (mut a, _) = greeted(json!({}));
    a.ask("x", &[]);
    let mut other = chunk("Hello, boss.");
    other["params"]["sessionId"] = "s2".into();
    assert_eq!(a.hear(other), []);
    assert_eq!(a.hear(chunk("Hi")), [Step::News(Text("Hi".into()))]);
}

#[test]
fn stopping_answers_every_open_question() {
    let (mut a, _) = greeted(json!({}));
    let prompt = a.ask("x", &[]);
    a.hear(may_i(4, json!({"toolCallId":"c1","kind":"edit","title":"a.txt"}), &["allow_once", "reject_once"]));
    let steps = a.stop();
    assert_eq!(said(&steps[0]), &json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":"s1"}}));
    assert_eq!(steps[1..], [Step::Say(cancelled(&json!(4))), Step::Withdraw("4".into())]);
    // It has not heard of the stop yet. Not even Glider's own tools may go on.
    let ours = json!({"toolCallId":"c2","kind":"other","title":"click (glider MCP Server)"});
    assert_eq!(a.hear(may_i(5, ours, &["allow_once", "reject_once"])), [Step::Say(cancelled(&json!(5)))]);
    assert_eq!(a.hear(reply(&prompt[0], json!({"stopReason":"cancelled"}))), [Step::Done(Err(ChatError::Stopped))]);
    assert_eq!(a.stop(), [Step::Done(Err(ChatError::Stopped))]);
}

#[test]
fn new_words_cancel_and_go_on_even_if_the_agent_calls_it_an_error() {
    let (mut a, _) = greeted(json!({}));
    let both = ["allow_once", "reject_once"];
    let ours = json!({"toolCallId":"c1","kind":"other","title":"click (glider MCP Server)"});
    let prompt = a.ask("x", &[]);
    assert_eq!(said(&a.steer("the other one")[0])["method"], "session/cancel");
    assert_eq!(a.steer("the left one"), []);
    let steps = a.hear(json!({"jsonrpc":"2.0","id":said(&prompt[0])["id"],"error":{"code":-32603,"message":"aborted"}}));
    assert_eq!(said(&steps[0])["params"]["prompt"][0]["text"], "the other one\nthe left one");
    // What it does for the new words is allowed again.
    assert_eq!(a.hear(may_i(6, ours, &both)), [picked(6, "id-allow_once")]);
}

#[test]
fn troubles_say_what_to_do() {
    let failed = |answer: Value| {
        let mut a = new();
        let hello = a.hello();
        let session = a.hear(reply(&hello[0], json!({"protocolVersion":1})));
        let mut answer = answer;
        answer["id"] = said(&session[0])["id"].clone();
        match a.hear(answer).pop() {
            Some(Step::Done(Err(e))) => e.to_string(),
            other => panic!("{other:?}"),
        }
    };
    let signed_out = failed(json!({"error":{"code":-32000,"message":"Authentication required"}}));
    assert_eq!(signed_out, "Gemini CLI is installed but signed out. Open a terminal, type gemini, press Enter, and sign in. Then ask Glider again.");
    assert_eq!(failed(json!({"error":{"code":-32603,"message":"Internal error","data":{"details":"disk is full"}}})), "Internal error disk is full");

    let mut a = new();
    let hello = a.hello();
    assert!(matches!(&a.hear(reply(&hello[0], json!({"protocolVersion":9})))[0], Step::Done(Err(ChatError::Other(w))) if w.contains("another version")));

    let end = |reason: &str| {
        let (mut a, _) = greeted(json!({}));
        let prompt = a.ask("x", &[]);
        a.hear(reply(&prompt[0], json!({"stopReason":reason}))).pop()
    };
    assert_eq!(end("max_tokens"), Some(Step::Done(Err(ChatError::Full))));
    assert!(matches!(end("refusal"), Some(Step::Done(Err(ChatError::Other(w)))) if w.contains("refused")));
}

#[test]
fn unknown_wishes_and_odd_messages() {
    let (mut a, _) = greeted(json!({}));
    let steps = a.hear(json!({"jsonrpc":"2.0","id":"r1","method":"fs/read_text_file","params":{"path":"C:\\secret"}}));
    assert_eq!((&said(&steps[0])["id"], &said(&steps[0])["error"]["code"]), (&json!("r1"), &json!(-32601)));
    // Nobody asked for anything, so nothing is allowed.
    assert_eq!(a.hear(may_i(9, json!({"title":"x"}), &["allow_once", "reject_once"])), [Step::Say(cancelled(&json!(9)))]);
    for odd in [json!(null), json!({"id":77,"result":1}), json!({"method":"session/update"}), json!({"id":3,"method":"session/request_permission"})] {
        a.hear(odd);
    }
}
