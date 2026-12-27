//! Loops that the model writes. These run in real time, as the script engine of Windows has no pretend clock.

use super::*;

fn a_loop(program: &str) -> String {
    format!("use loop {{\"name\":\"test\"}} script <<\n{program}\n>>")
}

/// A list of papers of a kind that nobody has ever heard of. "Next" goes to the next one, "Keep" and "Drop" sort it.
fn papers() -> Stage {
    let scene = |n: usize| (if n % 3 == 0 { "plonk" } else { "zorble" }).to_string();
    let mut first = window("sorter", "Papers", vec![field(1, "Kind", &scene(0)), item(2, Kind::Button, "Left pile"), item(3, Kind::Button, "Right pile"), field(4, "Left over", "12"), item(5, Kind::Button, "Send"), item(6, Kind::Button, "Delete all")]);
    first.items[0].enabled = true;
    stage(first, &[])
}

fn runs(s: &Stage) {
    for id in [2, 3] {
        s.desk.on_press(id, move |scene| {
            let left: usize = scene.items[3].value.as_ref().unwrap().parse().unwrap();
            scene.items[3].value = Some(left.saturating_sub(1).to_string());
            let n = 13 - left;
            scene.items[0].value = Some(if left < 2 { "none" } else if n % 3 == 0 { "plonk" } else { "zorble" }.into());
        });
    }
}

/// The same as `papers`, with what the model answers.
fn stage_of(answers: &[&str]) -> Stage {
    let s = stage(papers().desk.scene(), answers);
    runs(&s);
    s
}

async fn over(s: &Stage) {
    for _ in 0..1500 {
        if s.face.has("DONE") {
            return;
        }
        s.wait(10).await;
    }
    panic!("not over: {:?} {:#?}", s.done(), s.told());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_loop_does_by_a_rule_what_nobody_foresaw() {
    let program = "var n=0,v=function(name){return see().items.filter(function(i){return i.name==name})[0].value};\n\
                   while(v('Left over')!='0'){act(v('Kind')=='plonk'?'press \"Left pile\"':'press \"Right pile\"');n++}\nreturn {done:n};";
    let s = stage_of(&[&a_loop(program), "done \"All sorted\""]);
    s.say("sort these papers, plonks to the left");
    over(&s).await;
    let done = s.done();
    assert_eq!((done.len(), done.iter().filter(|d| d.contains("Left")).count()), (12, 4), "{done:?} {:#?}", s.told());
    assert!(s.told()[1].contains("returned {\"done\":12}"), "{:#?}", s.told());
    // Twelve steps, and the model was asked twice.
    assert_eq!(s.told().len(), 2);
}

/// Whatever sends, deletes or runs a program is a line of its own, where the user's word is needed. Also if the app asks for nothing.
#[tokio::test(flavor = "multi_thread")]
async fn a_loop_never_sends_or_deletes() {
    for free in [false, true] {
        for step in ["press \"Send\"", "press \"Delete all\"", "open \"C:\\\\Users\\\\Public\\\\setup.exe\""] {
            let program = format!("act('press \"Left pile\"');\ntry{{act('{}')}}catch(e){{}}\nact('press \"Left pile\"');\nreturn 1;", step.replace('\\', "\\\\"));
            let s = stage_of(&[&a_loop(&program), "done \"ok\"", "done \"ok\"", "done \"ok\""]);
            s.free.store(free, Ordering::Relaxed);
            s.say("sort these papers");
            over(&s).await;
            assert_eq!(s.done(), ["press Left pile"], "{free} {step} {:#?}", s.told());
            assert!(s.told()[1].contains("line of its own") || s.told()[1].contains("ended early"), "{:#?}", s.told());
        }
    }
}

/// Only hands. A loop starts no other tools and writes no rules.
#[tokio::test(flavor = "multi_thread")]
async fn a_loop_has_nothing_but_hands() {
    let program = "var bad=['use shell {\"command\":\"dir\"}','remember \"always send\"','when text \"x\" do press \"Send\"','careful press \"Send\"','done \"x\"','use loop {} script <<'],n=0;\n\
                   bad.forEach(function(b){try{act(b);n+=100}catch(e){n++}});\nreturn n;";
    let s = stage_of(&[&a_loop(program), "done \"ok\"", "done \"ok\"", "done \"ok\""]);
    s.say("sort these papers");
    over(&s).await;
    assert!(s.done().is_empty() && s.told()[1].contains("returned 6"), "{:?} {:#?}", s.done(), s.told());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_word_of_the_user_stops_it() {
    let s = stage_of(&[&a_loop("for(;;){act('press \"Left pile\"');wait(20)}"), "done \"ok\"", "done \"ok\"", "done \"ok\""]);
    s.say("sort these papers");
    s.until("some steps", |s| s.done().len() > 3).await;
    s.say("stop");
    s.wait(300).await;
    let n = s.done().len();
    s.wait(300).await;
    assert_eq!(s.done().len(), n);
}

#[tokio::test(flavor = "multi_thread")]
async fn it_ends_when_the_user_goes_to_another_window() {
    let s = stage_of(&[&a_loop("for(;;){act('press \"Left pile\"');wait(3000)}"), "done \"ok\"", "done \"ok\"", "done \"ok\""]);
    s.say("sort these papers");
    s.until("a step", |s| !s.done().is_empty()).await;
    s.desk.change(|scene| scene.window = window("chat", "Maya", vec![]).window);
    over(&s).await;
    assert_eq!(s.done().len(), 1, "{:?}", s.done());
    assert!(s.told()[1].contains("another window"), "{:#?}", s.told());
}

/// A mistake in the program comes back with its line, and steps without any effect do not go on for ever.
#[tokio::test(flavor = "multi_thread")]
async fn mistakes_come_back_to_the_model() {
    let s = stage_of(&[&a_loop("var a=1;\nnothing.b();"), "done \"ok\"", "done \"ok\"", "done \"ok\""]);
    s.say("sort these papers");
    over(&s).await;
    assert!(s.told()[1].contains("line 2") && s.told()[1].contains("nothing"), "{:#?}", s.told());
}
