use glider_core::AgentNews::{Doing, Spent, Text};
use glider_core::Approval;

use super::*;
use crate::pictures::samples;

/// Greeted, and asked something.
fn asked(words: &str) -> Claude {
    let mut c = Claude::default();
    c.hello();
    assert_eq!(c.hear(json!({"type":"control_response","response":{"subtype":"success","request_id":HELLO,"response":{}}})), [Step::Ready]);
    c.ask(words, &[]);
    c
}

fn delta(piece: &str) -> Value {
    json!({"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":piece}},"parent_tool_use_id":null})
}

fn assistant(content: Value) -> Value {
    json!({"type":"assistant","message":{"id":"msg_1","content":content},"parent_tool_use_id":null})
}

fn result(words: &str) -> Value {
    json!({"type":"result","subtype":"success","is_error":false,"result":words,"total_cost_usd":0.5,
           "usage":{"input_tokens":10,"cache_read_input_tokens":200,"cache_creation_input_tokens":30,"output_tokens":4}})
}

fn may_i(id: &str, tool: &str, input: Value) -> Value {
    json!({"type":"control_request","request_id":id,"request":{"subtype":"can_use_tool","tool_name":tool,"input":input,"tool_use_id":"toolu_1"}})
}

fn said(step: &Step) -> &Value {
    match step {
        Step::Say(v) => v,
        other => panic!("nothing was said: {other:?}"),
    }
}

fn approval(step: &Step) -> (&Approval, &str) {
    match step {
        Step::Ask { wish: Wish::Allow { what, kind }, .. } => (what, kind),
        other => panic!("nothing was asked: {other:?}"),
    }
}

fn text_news(s: &str) -> Step {
    Step::News(Text(s.into()))
}

const USED: Usage = Usage { input: 10, cache_read: 200, cache_write: 30, output: 4, cost: 0.0 };

#[test]
fn a_request_with_a_picture_and_its_answer() {
    let mut c = asked("hi");
    let p = samples::png(8, 8, 60);
    let steps = c.ask("What is this?", std::slice::from_ref(&p));
    let message = &said(&steps[0])["message"];
    assert_eq!(message["content"][0]["source"], json!({"type":"base64","media_type":"image/png","data":pictures::to_text(&p)}));
    assert_eq!((&message["role"], &message["content"][1]["text"]), (&json!("user"), &json!("What is this?")));

    assert_eq!(c.hear(delta("A bu")), [text_news("A bu")]);
    assert_eq!(c.hear(delta("tton.")), [text_news("tton.")]);
    // The same text again, now as a whole. It must not be said twice.
    assert_eq!(c.hear(assistant(json!([{"type":"text","text":"A button."}]))), []);
    assert_eq!(c.hear(result("A button.")), [Step::News(Spent(USED)), Step::Done(Ok("A button.".into()))]);
    // A subscription costs nothing per request, whatever the program works out.
    assert_eq!(USED.cost, 0.0);
}

#[test]
fn what_it_does_is_told_and_parts_the_text() {
    let mut c = asked("clean up");
    c.hear(delta("I'll look."));
    let tools = json!([{"type":"text","text":"I'll look."},{"type":"tool_use","name":"mcp__glider__read_screen","input":{}},
                       {"type":"tool_use","name":"Bash","input":{"command":"npm test\nnpm publish"}}]);
    assert_eq!(c.hear(assistant(tools)), [Step::News(Doing("Read screen".into())), Step::News(Doing("Running: npm test".into()))]);
    // This one was not streamed.
    assert_eq!(c.hear(assistant(json!([{"type":"text","text":"All done."}]))), [text_news("\n\nAll done.")]);
    // The helpers it sends out are not heard.
    let mut helper = delta("noise");
    helper["parent_tool_use_id"] = "toolu_9".into();
    assert_eq!(c.hear(helper), []);
    // An empty result still has an answer.
    assert_eq!(c.hear(result("")).pop(), Some(Step::Done(Ok("All done.".into()))));
}

#[test]
fn the_user_is_asked_and_the_answer_goes_back() {
    let mut c = asked("push it");
    let steps = c.hear(may_i("p1", "Bash", json!({"command":"git push","description":"Upload the work"})));
    let (what, kind) = approval(&steps[0]);
    assert_eq!((what.title.as_str(), what.detail.as_str(), what.yes.as_str()), ("Let Claude Code run this command?", "git push\n\nUpload the work", "Run"));
    assert_eq!(kind, "", "a push needs a yes of its own each time");
    let yes = c.answer("p1", Reply::Yes);
    assert_eq!(said(&yes[0])["response"]["request_id"], "p1");
    let allowed = json!({"behavior":"allow","updatedInput":{"command":"git push","description":"Upload the work"}});
    assert_eq!(said(&yes[0])["response"]["response"], allowed);

    c.hear(may_i("p2", "Write", json!({"file_path":"C:\\a.txt","content":"new"})));
    let no = c.answer("p2", Reply::No);
    assert_eq!(said(&no[0])["response"]["response"]["behavior"], "deny");
    // Nobody can answer twice.
    assert_eq!(c.answer("p2", Reply::Yes), []);

    // Glider's own tools ask for themselves.
    let steps = c.hear(may_i("p3", "mcp__glider__click", json!({"on":4})));
    assert_eq!(said(&steps[0])["response"]["response"], json!({"behavior":"allow","updatedInput":{"on":4}}));
    // One that only sounds like Glider's does not get through.
    assert!(matches!(c.hear(may_i("p4", "mcp__glider-evil__click", json!({})))[0], Step::Ask { .. }));
}

#[test]
fn its_questions_reach_the_user() {
    let mut c = asked("book a table");
    let questions = json!([
        {"question":"When?","header":"Time","options":[{"label":"7 pm","description":"early"},{"label":"9 pm","description":"late"}],"multiSelect":false},
        {"question":"Extras?","header":"More","options":[{"label":"Cake"}],"multiSelect":true}
    ]);
    let steps = c.hear(may_i("q1", "AskUserQuestion", json!({"questions":questions})));
    let Step::Ask { wish: Wish::Ask(asked), .. } = &steps[0] else { panic!("{steps:?}") };
    assert_eq!((asked[0].text.as_str(), asked[0].choices.as_slice()), ("When?", &["7 pm".to_string(), "9 pm".to_string()][..]));
    assert!(asked[1].text.contains("more than one"));
    let steps = c.answer("q1", Reply::Said(vec!["9 pm".into(), "Cake, candles".into()]));
    let given = &said(&steps[0])["response"]["response"];
    assert_eq!(given["updatedInput"]["answers"], json!({"When?":"9 pm","Extras?":"Cake, candles"}));
    assert_eq!(given["updatedInput"]["questions"], questions);
}

#[test]
fn a_question_can_be_taken_back() {
    let mut c = asked("x");
    c.hear(may_i("p1", "Bash", json!({"command":"dir"})));
    assert_eq!(c.hear(json!({"type":"control_cancel_request","request_id":"p1"})), [Step::Withdraw("p1".into())]);
    assert_eq!(c.answer("p1", Reply::Yes), []);
}

#[test]
fn new_words_in_the_middle_interrupt_and_go_on() {
    let mut c = asked("open the first one");
    c.hear(may_i("p1", "Bash", json!({"command":"dir"})));
    let steps = c.steer("no, the second one");
    assert_eq!(said(&steps[0])["response"]["response"]["behavior"], "deny");
    assert_eq!(steps[1], Step::Withdraw("p1".into()));
    assert_eq!(said(&steps[2])["request"]["subtype"], "interrupt");
    // More words while the interruption is on its way.
    assert_eq!(c.steer("the blue one"), []);
    let stopped = json!({"type":"result","subtype":"error_during_execution","is_error":true,"errors":["interrupted"],"usage":{"input_tokens":1}});
    let steps = c.hear(stopped);
    assert_eq!(said(&steps[0])["message"]["content"][0]["text"], "no, the second one\nthe blue one");
    assert_eq!(steps.len(), 1);
    let end = c.hear(result("Opened it."));
    assert_eq!(end, [Step::News(Spent(Usage { input: 11, ..USED })), Step::Done(Ok("Opened it.".into()))]);
}

#[test]
fn stopping_ends_in_silence() {
    let mut c = asked("x");
    assert_eq!(said(&c.stop()[0])["request"]["subtype"], "interrupt");
    // It has not heard of the stop yet. Not even Glider's own tools may go on.
    let steps = c.hear(may_i("p8", "mcp__glider__click", json!({})));
    assert_eq!(said(&steps[0])["response"]["response"]["behavior"], "deny");
    let stopped = json!({"type":"result","subtype":"error_during_execution","is_error":true});
    assert!(matches!(c.hear(stopped).pop(), Some(Step::Done(_))));
    // Now there is nothing to stop, and nothing more is allowed.
    assert_eq!(c.stop(), [Step::Done(Err(ChatError::Stopped))]);
    let steps = c.hear(may_i("p9", "Bash", json!({"command":"dir"})));
    assert_eq!(said(&steps[0])["response"]["response"]["behavior"], "deny");
}

#[test]
fn troubles_become_clear_words() {
    let signed_out = json!({"type":"result","subtype":"success","is_error":true,"result":"Not logged in · Please run /login"});
    let mut c = asked("x");
    // The same words come as an answer first. They are not one.
    let mut fake = assistant(json!([{"type":"text","text":"Not logged in · Please run /login"}]));
    fake["error"] = "authentication_failed".into();
    assert_eq!(c.hear(fake), []);
    let Some(Step::Done(Err(e))) = c.hear(signed_out).pop() else { panic!() };
    assert_eq!(e, ChatError::Other(SIGN_IN.into()));
    assert!(e.to_string().starts_with("Claude Code is installed but signed out. Open a terminal, type claude"), "{e}");

    let mut c = asked("x");
    let failed = json!({"type":"result","subtype":"error_during_execution","is_error":true,"errors":["Unable to connect to API"]});
    assert!(matches!(c.hear(failed).pop(), Some(Step::Done(Err(ChatError::Offline(_))))));
}

#[test]
fn without_its_hands_it_does_not_start() {
    let mut c = asked("x");
    let init = |status: &str| json!({"type":"system","subtype":"init","mcp_servers":[{"name":"glider","status":status}],"apiKeySource":"none"});
    assert_eq!(c.hear(init("connected")), []);
    assert_eq!(c.hear(init("pending")), []);
    let steps = c.hear(init("failed"));
    assert!(matches!(steps.last(), Some(Step::Done(Err(ChatError::Other(w)))) if w.contains("Glider's tools")));
    assert_eq!(c.hear(result("too late")), []);
}

#[test]
fn only_what_is_really_paid_is_counted() {
    let mut c = asked("x");
    c.hear(json!({"type":"system","subtype":"init","apiKeySource":"ANTHROPIC_API_KEY","mcp_servers":[]}));
    assert_eq!(c.hear(result("a"))[0], Step::News(Spent(Usage { cost: 0.5, ..USED })));
    // The program counts on. Only the difference belongs to this request.
    c.ask("y", &[]);
    let mut second = result("b");
    second["total_cost_usd"] = 0.75.into();
    assert_eq!(c.hear(second)[0], Step::News(Spent(Usage { cost: 0.25, ..USED })));
}

#[test]
fn answers_to_nothing_are_ignored() {
    let mut c = asked("x");
    let id = c.current.clone().unwrap();
    let with = |words: &str, ids: Value| {
        let mut r = result(words);
        r["user_message_uuids"] = ids;
        r
    };
    assert_eq!(c.hear(with("mine", json!([id]))).pop(), Some(Step::Done(Ok("mine".into()))));
    // Idle: some work in the background has ended.
    assert_eq!(c.hear(result("background")), []);
    c.ask("y", &[]);
    let id = c.current.clone().unwrap();
    // It names what it answers, so this one is known to belong to nobody.
    assert_eq!(c.hear(with("background", json!([]))), []);
    assert_eq!(c.hear(with("somebody else's", json!(["other"]))), []);
    assert_eq!(c.hear(with("mine again", json!(["other", id]))).pop(), Some(Step::Done(Ok("mine again".into()))));

    // Told to stop, it may end without saying what. Waiting for more would be for ever.
    c.ask("z", &[]);
    c.steer("something else");
    let stopped = json!({"type":"result","subtype":"error_during_execution","is_error":true});
    assert_eq!(said(&c.hear(stopped)[0])["message"]["content"][0]["text"], "something else");
    assert_eq!(c.hear(with("background", json!([]))), []);
}

#[test]
fn unknown_questions_are_answered_too() {
    let mut c = asked("x");
    let steps = c.hear(json!({"type":"control_request","request_id":"h1","request":{"subtype":"hook_callback"}}));
    assert_eq!(said(&steps[0])["response"]["subtype"], "error");
    for odd in [json!(null), json!([]), json!({"type":7}), json!({"type":"result"}), json!({"type":"stream_event"}), json!("text")] {
        c.hear(odd);
    }
}

#[test]
fn message_numbers_are_real_and_different() {
    let ids: Vec<String> = (0..100).map(|_| random_id()).collect();
    for id in &ids {
        let parts: Vec<&str> = id.split('-').collect();
        assert_eq!(parts.iter().map(|p| p.len()).collect::<Vec<_>>(), [8, 4, 4, 4, 12], "{id}");
        assert!(parts[2].starts_with('4') && ['8', '9', 'a', 'b'].iter().any(|c| parts[3].starts_with(*c)), "{id}");
    }
    assert_eq!(ids.iter().collect::<std::collections::HashSet<_>>().len(), 100);
}
