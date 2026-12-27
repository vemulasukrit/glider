use glider_core::AgentNews::{Doing, Spent, Text};

use super::*;
use crate::pictures::samples;

fn new() -> Codex {
    Codex::new(Start {
        model: Some("gpt-6-sol".into()),
        effort: Effort::Quick,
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
    json!({"id": said(to)["id"], "result": result})
}

fn news(method: &str, params: Value) -> Value {
    json!({"method": method, "params": params})
}

/// In the middle of a turn called "t1".
fn working() -> Codex {
    let mut c = new();
    let hello = c.hello();
    let steps = c.hear(reply(&hello[0], json!({"userAgent":"codex"})));
    assert_eq!(c.hear(reply(&steps[1], json!({"account":{"type":"chatgpt"},"requiresOpenaiAuth":true}))), []);
    assert_eq!(c.hear(reply(&steps[2], json!({"thread":{"id":"th1"}}))), [Step::Ready]);
    let turn = c.ask("do it", &[]);
    assert_eq!(c.hear(reply(&turn[0], json!({"turn":{"id":"t1"}}))), []);
    c
}

fn over(status: &str, error: Value) -> Value {
    news("turn/completed", json!({"threadId":"th1","turn":{"id":"t1","status":status,"error":error}}))
}

#[test]
fn the_beginning_is_as_the_protocol_wants_it() {
    let mut c = new();
    let hello = c.hello();
    assert_eq!(said(&hello[0])["method"], "initialize");
    assert!(said(&hello[0]).get("jsonrpc").is_none());
    let steps = c.hear(reply(&hello[0], json!({})));
    assert_eq!(said(&steps[0]), &json!({"method":"initialized"}));
    let thread = &said(&steps[2])["params"];
    assert_eq!((&thread["sandbox"], &thread["approvalPolicy"], &thread["ephemeral"]), (&json!("read-only"), &json!("on-request"), &json!(true)));
    assert_eq!(thread["config"]["mcp_servers.glider"]["command"], r"C:\Glider\glider.exe");
    assert_eq!((&thread["model"], &thread["developerInstructions"]), (&json!("gpt-6-sol"), &json!("Be Glider.")));
    c.hear(reply(&steps[2], json!({"thread":{"id":"th1"}})));
    let p = samples::png(8, 8, 60);
    let turn = c.ask("look", std::slice::from_ref(&p));
    let params = &said(&turn[0])["params"];
    assert_eq!((&params["threadId"], &params["effort"]), (&json!("th1"), &json!("low")));
    assert_eq!(params["input"][0], json!({"type":"image","url":format!("data:image/png;base64,{}", pictures::to_text(&p))}));
    assert_eq!(params["input"][1]["text"], "look");
}

#[test]
fn signed_out_is_said_before_anything_else() {
    let mut c = new();
    let hello = c.hello();
    let steps = c.hear(reply(&hello[0], json!({})));
    let got = c.hear(reply(&steps[1], json!({"account":null,"requiresOpenaiAuth":true})));
    assert_eq!(got, [Step::Done(Err(ChatError::Other(SIGN_IN.into())))]);
}

#[test]
fn a_turn_with_everything_in_it() {
    let mut c = working();
    let about = |item: Value| json!({"threadId":"th1","turnId":"t1","item":item});
    let delta = |id: &str, d: &str| news("item/agentMessage/delta", json!({"threadId":"th1","turnId":"t1","itemId":id,"delta":d}));
    assert_eq!(c.hear(delta("m1", "I'll lo")), [Step::News(Text("I'll lo".into()))]);
    assert_eq!(c.hear(delta("m1", "ok.")), [Step::News(Text("ok.".into()))]);
    let whole = json!({"type":"agentMessage","id":"m1","text":"I'll look.","phase":"commentary"});
    assert_eq!(c.hear(news("item/completed", about(whole))), []);
    let click = json!({"type":"mcpToolCall","id":"x","server":"glider","tool":"read_screen","status":"inProgress"});
    assert_eq!(c.hear(news("item/started", about(click))), [Step::News(Doing("Read screen".into()))]);
    // Codex counts what came from the cache as input too.
    let usage = json!({"threadId":"th1","turnId":"t1","tokenUsage":{"total":{"inputTokens":1000,"cachedInputTokens":900,"outputTokens":50}}});
    let used = Usage { input: 100, cache_read: 900, output: 50, ..Usage::default() };
    assert_eq!(c.hear(news("thread/tokenUsage/updated", usage)), [Step::News(Spent(used))]);
    // The last message was not streamed.
    let last = json!({"type":"agentMessage","id":"m2","text":"Done.","phase":"final_answer"});
    assert_eq!(c.hear(news("item/completed", about(last))), [Step::News(Text("\n\nDone.".into()))]);
    assert_eq!(c.hear(over("completed", Value::Null)), [Step::Done(Ok("Done.".into()))]);

    // The next request counts from here.
    let turn = c.ask("and now", &[]);
    c.hear(reply(&turn[0], json!({"turn":{"id":"t2"}})));
    let usage = json!({"threadId":"th1","turnId":"t2","tokenUsage":{"total":{"inputTokens":1100,"cachedInputTokens":950,"outputTokens":60}}});
    let used = Usage { input: 50, cache_read: 50, output: 10, ..Usage::default() };
    assert_eq!(c.hear(news("thread/tokenUsage/updated", usage)), [Step::News(Spent(used))]);
    // Something late about the turn before.
    assert_eq!(c.hear(delta("m1", "late")), []);
}

#[test]
fn a_helper_that_is_done_does_not_end_the_request() {
    let mut c = working();
    let helper = |method: &str, mut more: Value| {
        more["threadId"] = "th2".into();
        news(method, more)
    };
    for theirs in [
        helper("turn/started", json!({"turn":{"id":"t9"}})),
        helper("item/agentMessage/delta", json!({"turnId":"t9","itemId":"m9","delta":"Hello, boss."})),
        helper("turn/completed", json!({"turn":{"id":"t9","status":"completed"}})),
        helper("mcpServer/startupStatus/updated", json!({"name":"glider","status":"failed"})),
        // An older turn of our own.
        news("turn/completed", json!({"threadId":"th1","turn":{"id":"t0","status":"interrupted"}})),
    ] {
        assert_eq!(c.hear(theirs.clone()), [], "{theirs}");
    }
    // But what it wants to do, the user must allow.
    let may_i = json!({"id":3,"method":"item/commandExecution/requestApproval","params":{"threadId":"th2","turnId":"t9","command":"git push"}});
    assert!(matches!(c.hear(may_i)[..], [Step::Ask { .. }]));
    assert_eq!(c.hear(helper("serverRequest/resolved", json!({"requestId":3}))), [Step::Withdraw("3".into())]);
    assert!(matches!(c.hear(over("completed", Value::Null))[..], [Step::Done(Ok(_))]));
}

#[test]
fn approvals_go_to_the_user_and_back() {
    let mut c = working();
    let ask = |id: Value, method: &str, params: Value| json!({"id":id,"method":method,"params":params});
    let steps = c.hear(ask(json!(7), "item/commandExecution/requestApproval", json!({"command":"git push","reason":"Needs the network","itemId":"i1"})));
    let Step::Ask { key, wish: Wish::Allow { what, .. } } = &steps[0] else { panic!("{steps:?}") };
    assert_eq!((what.title.as_str(), what.detail.as_str()), ("Let Codex run this command?", "git push\n\nNeeds the network"));
    assert_eq!(c.answer(key, Reply::Yes), [Step::Say(json!({"id":7,"result":{"decision":"accept"}}))]);

    // The change itself was announced earlier.
    let change = json!({"type":"fileChange","id":"i2","changes":[{"path":"C:\\work\\a.txt","kind":"add","diff":"+hello"}]});
    assert_eq!(c.hear(news("item/started", json!({"turnId":"t1","item":change}))), [Step::News(Doing("Writing: a.txt".into()))]);
    let steps = c.hear(ask(json!("s8"), "item/fileChange/requestApproval", json!({"itemId":"i2","reason":null})));
    let Step::Ask { key, wish: Wish::Allow { what, .. } } = &steps[0] else { panic!("{steps:?}") };
    assert!(what.detail.contains("a.txt") && what.detail.contains("+hello"), "{}", what.detail);
    assert_eq!(c.answer(key, Reply::No), [Step::Say(json!({"id":"s8","result":{"decision":"decline"}}))]);

    let steps = c.hear(ask(json!(9), "item/permissions/requestApproval", json!({"reason":"to download","permissions":{"network":{"enabled":true}}})));
    let Step::Ask { key, wish: Wish::Allow { what, .. } } = &steps[0] else { panic!("{steps:?}") };
    assert_eq!(what.risk, Risk::Security);
    assert_eq!(c.answer(key, Reply::Yes), [Step::Say(json!({"id":9,"result":{"permissions":{"network":{"enabled":true}},"scope":"turn"}}))]);

    let glider = json!({"serverName":"glider","mode":"form","message":"?","_meta":{"codex_approval_kind":"mcp_tool_call","tool_name":"click"}});
    assert_eq!(c.hear(ask(json!(10), "mcpServer/elicitation/request", glider.clone())), [Step::Say(json!({"id":10,"result":{"action":"accept","content":{},"_meta":null}}))]);
    let mut other = glider;
    other["serverName"] = "mail".into();
    let steps = c.hear(ask(json!(11), "mcpServer/elicitation/request", other));
    let Step::Ask { key, .. } = &steps[0] else { panic!("{steps:?}") };
    assert_eq!(c.answer(key, Reply::No), [Step::Say(json!({"id":11,"result":{"action":"decline","content":null,"_meta":null}}))]);
}

#[test]
fn questions_and_secrets() {
    let mut c = working();
    let ask = |secret: bool| {
        let q = json!({"id":"q1","header":"H","question":"Which one?","isSecret":secret,"options":[{"label":"A","description":""},{"label":"B","description":""}]});
        json!({"id":5,"method":"item/tool/requestUserInput","params":{"questions":[q]}})
    };
    let steps = c.hear(ask(false));
    let Step::Ask { key, wish: Wish::Ask(questions) } = &steps[0] else { panic!("{steps:?}") };
    assert_eq!(questions[0].choices, ["A", "B"]);
    assert_eq!(c.answer(key, Reply::Said(vec!["B".into()])), [Step::Say(json!({"id":5,"result":{"answers":{"q1":{"answers":["B"]}}}}))]);
    assert_eq!(c.hear(ask(true)), [Step::Say(json!({"id":5,"result":{"answers":{}}}))]);
    // Things we never promised.
    let steps = c.hear(json!({"id":6,"method":"attestation/generate","params":{}}));
    assert_eq!(said(&steps[0])["error"]["code"], -32601);
}

#[test]
fn new_words_go_into_the_running_turn() {
    let mut c = working();
    let steps = c.steer("the blue one");
    let sent = said(&steps[0]);
    assert_eq!((&sent["method"], &sent["params"]["expectedTurnId"]), (&json!("turn/steer"), &json!("t1")));
    assert_eq!(sent["params"]["input"][0]["text"], "the blue one");
    assert_eq!(c.hear(reply(&steps[0], json!({"turnId":"t1"}))), []);
    assert_eq!(c.hear(over("completed", Value::Null)), [Step::Done(Ok(String::new()))]);

    // This time the turn can't take them. They become the next turn.
    let mut c = working();
    let steps = c.steer("the red one");
    c.hear(json!({"id":said(&steps[0])["id"],"error":{"code":-32600,"message":"activeTurnNotSteerable"}}));
    c.steer("no, green");
    let steps = c.hear(over("completed", Value::Null));
    assert_eq!(said(&steps[0])["method"], "turn/start");
    // Sent on its own: only one can be on its way at a time.
    assert_eq!(said(&steps[0])["params"]["input"][0]["text"], "the red one\nno, green");
}

#[test]
fn stopping_works_at_any_moment() {
    let mut c = working();
    c.hear(json!({"id":7,"method":"item/commandExecution/requestApproval","params":{"command":"dir"}}));
    let steps = c.stop();
    assert_eq!(steps[0], Step::Say(json!({"id":7,"result":{"decision":"decline"}})));
    assert_eq!(steps[1], Step::Withdraw("7".into()));
    assert_eq!((&said(&steps[2])["method"], &said(&steps[2])["params"]["turnId"]), (&json!("turn/interrupt"), &json!("t1")));
    assert_eq!(c.hear(over("interrupted", Value::Null)), [Step::Done(Err(ChatError::Stopped))]);
    assert_eq!(c.stop(), [Step::Done(Err(ChatError::Stopped))]);

    // Right after asking, before the turn has a number.
    let turn = c.ask("again", &[]);
    assert_eq!(c.stop(), []);
    let steps = c.hear(reply(&turn[0], json!({"turn":{"id":"t9"}})));
    assert_eq!(said(&steps[0])["params"]["turnId"], "t9");
}

#[test]
fn failures_are_sorted() {
    let fail = |info: Value| {
        let mut c = working();
        match c.hear(over("failed", json!({"message":"Some words","codexErrorInfo":info}))).pop() {
            Some(Step::Done(Err(e))) => e,
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(fail(json!("unauthorized")), ChatError::Other(SIGN_IN.into()));
    assert_eq!(fail(json!("usageLimitExceeded")), ChatError::Money("Some words".into()));
    assert_eq!(fail(json!("rateLimitExceeded")), ChatError::Busy(60));
    assert_eq!(fail(json!("contextWindowExceeded")), ChatError::Full);
    assert_eq!(fail(json!({"httpConnectionFailed":{"httpStatusCode":null}})), ChatError::Offline("Some words".into()));
    assert_eq!(fail(json!("badRequest")), ChatError::Other("Some words".into()));
    assert_eq!(fail(Value::Null), ChatError::Other("Some words".into()));
}

#[test]
fn missing_hands_are_noticed() {
    let mut c = working();
    let status = |name: &str, status: &str| news("mcpServer/startupStatus/updated", json!({"name":name,"status":status,"error":"no such file"}));
    assert_eq!(c.hear(status("glider", "ready")), []);
    assert_eq!(c.hear(status("mail", "failed")), []);
    assert!(matches!(&c.hear(status("glider", "failed"))[0], Step::Done(Err(ChatError::Other(w))) if w.contains("no such file")));
}

#[test]
fn odd_messages_do_no_harm() {
    let mut c = working();
    for odd in [json!(null), json!([1]), json!({"id":999,"result":{}}), json!({"id":"x"}), json!({"method":"turn/completed"}), json!({"method":5})] {
        c.hear(odd);
    }
    assert_eq!(new().hear(json!({"id":1,"method":"item/commandExecution/requestApproval","params":{}})), [Step::Say(json!({"id":1,"result":{"decision":"decline"}}))]);
}
