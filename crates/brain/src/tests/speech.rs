//! Words while they are still being spoken.

use super::*;

const TAKE: Take = 7;

impl Stage {
    fn began(&self, take: Take) {
        self.heard(Heard::Began { take, at: self.at() });
    }
    fn words(&self, take: Take, text: &str, calm: bool) {
        self.heard(Heard::Words { take, text: text.into(), calm, at: self.at() });
    }
    fn last(&self, take: Take, text: &str, by: By) {
        self.heard(Heard::Final { take, text: text.into(), by, at: self.at() });
    }
    fn phrase(&self, take: Take, text: &str) {
        self.heard(Heard::Phrase { take, text: text.into(), sure: 0.95, at: self.at() });
    }
}

#[tokio::test(start_paused = true)]
async fn it_starts_before_the_sentence_is_over_but_changes_nothing_lasting() {
    let s = stage(mail(), &["press tab \"Attach\"\nset \"To\" \"Maya\"\npress \"Send\"\ndone \"Sent\""]);
    s.desk.change(|scene| scene.items[4].kind = Kind::Tab);
    s.desk.on_press(5, |scene| scene.items[4].on = Some(true));
    s.began(TAKE);
    s.words(TAKE, "send Maya a mail", true);
    s.until("the harmless and the undoable step", |s| s.done().len() == 2).await;
    s.wait(3000).await;
    assert_eq!(s.done(), ["press Attach", "write To = Maya"], "Send waits for the end of the sentence");
    s.last(TAKE, "Send Maya a mail.", By::Call);
    s.over().await;
    assert_eq!(s.done().last().unwrap(), "press Send");
    assert_eq!(s.told().len(), 1);
    assert!(s.face.cards.lock().unwrap().is_empty(), "saying it was the approval");
}

#[tokio::test(start_paused = true)]
async fn a_please_at_the_end_is_no_second_question() {
    let turn = Turn { word_ms: 300, ..Turn::says("press tab \"Attach\"\nset \"To\" \"Maya\"\ndone \"Ready\"") };
    let s = stage_with(mail(), vec![turn], Vec::new());
    s.began(TAKE);
    s.words(TAKE, "write Maya a mail", true);
    s.wait(400).await;
    s.words(TAKE, "write Maya a mail now please", true);
    s.last(TAKE, "Write Maya a mail now please.", By::Call);
    s.over().await;
    assert_eq!((s.told().len(), s.desk.value(1).as_str()), (1, "Maya"));
}

#[tokio::test(start_paused = true)]
async fn pressing_refresh_for_ever_is_noticed() {
    let s = stage(window("chrome", "Gmail", vec![item(1, Kind::Button, "Refresh"), item(2, Kind::Text, "0")]), &["until text \"No mails\" do press \"Refresh\"", "done \"Half of them are gone\""]);
    s.desk.on_press(1, |scene| scene.items[1].name.push('1'));
    s.ask("delete all promotional mails").await;
    assert!(s.told()[1].contains("times and is still not true"), "{}", s.told()[1]);
    assert!(s.done().len() < 12, "{:?}", s.done());
}

#[tokio::test(start_paused = true)]
async fn a_draft_only_starts_harmless_things() {
    let s = stage(mail(), &["press tab \"Urgent\"\nset \"To\" \"Maya\"\ndone \"x\""]);
    s.desk.change(|scene| scene.items[5].kind = Kind::Tab);
    s.desk.on_press(6, |scene| scene.items[5].on = Some(true));
    s.began(TAKE);
    s.heard(Heard::Draft { take: TAKE, text: "write an urgent mail to Maya".into(), agreed: true, at: s.at() });
    s.until("the harmless step", |s| s.done() == ["press Urgent"]).await;
    s.wait(2000).await;
    assert_eq!(s.done().len(), 1, "a guess of this PC may not write anything");
    s.last(TAKE, "Write an urgent mail to Maya.", By::Call);
    s.over().await;
    assert_eq!((s.done().len(), s.told().len()), (2, 1));
}

#[tokio::test(start_paused = true)]
async fn early_values_are_taken_back_when_the_sentence_goes_on_differently() {
    let s = stage(mail(), &["set \"To\" \"Tom\"\npress \"Attach\"", "set \"To\" \"Maya\"\ndone \"Ready\""]);
    s.began(TAKE);
    s.words(TAKE, "write a mail to Tom", true);
    s.until("the early value", |s| s.desk.value(1) == "Tom").await;
    s.words(TAKE, "write a mail to Tom's sister Maya, not Tom", true);
    s.last(TAKE, "Write a mail to Tom's sister Maya, not Tom.", By::Call);
    s.over().await;
    assert_eq!(s.desk.value(1), "Maya");
    assert!(!s.done().contains(&"press Attach".to_string()));
    assert!(s.told()[1].contains("CHANGED: ") && s.told()[1].contains("taken back: set edit \"To\""), "{}", s.told()[1]);
}

#[tokio::test(start_paused = true)]
async fn wait_dont_send() {
    // The model is about to press Send when the user begins to speak.
    let turn = Turn { word_ms: 100, ..Turn::says("set \"To\" \"Maya\"\npress \"Send\"\ndone \"Sent\"") };
    let s = stage_with(mail(), vec![turn, Turn::says("done \"Kept as a draft\"")], Vec::new());
    s.say("send Maya the mail");
    s.until("the first step", |s| s.done().len() == 1).await;
    s.began(TAKE);
    s.wait(1500).await;
    assert_eq!(s.done().len(), 1, "held while the user speaks");
    s.last(TAKE, "wait, don't send it", By::Call);
    s.over().await;
    assert!(!s.done().contains(&"press Send".to_string()));
    assert!(s.told()[1].contains("CHANGED: wait, don't send it"), "{}", s.told()[1]);
}

#[tokio::test(start_paused = true)]
async fn after_the_no_even_a_stubborn_model_cannot_send() {
    let s = stage(mail(), &["press \"Attach\"\nask \"Anything else?\"", "press \"Send\"\ndone \"x\"", "done \"Not sent\""]);
    s.say("send Maya the mail");
    s.until("the question", |s| s.face.has("asks: Anything else?")).await;
    s.say("don't send it");
    s.over().await;
    assert!(!s.done().contains(&"press Send".to_string()));
    assert!(s.told()[2].contains("REFUSED: press button \"Send\" -> the user said not to"), "{}", s.told()[2]);
}

#[tokio::test(start_paused = true)]
async fn stop_works_at_once_even_in_the_middle_of_a_step() {
    let s = stage(mail(), &["set \"To\" \"Maya\"\nset \"Subject\" \"x\"\ndone \"x\""]);
    s.desk.slow(Duration::from_secs(5));
    s.say("write to Maya");
    s.soon(|s| s.face.has("[Writing")).await;
    let real = std::time::Instant::now();
    s.phrase(TAKE, "stop");
    s.soon(|s| s.face.log().last().is_some_and(|l| l == "[Idle]")).await;
    assert!(real.elapsed() < Duration::from_millis(50), "{:?}", real.elapsed());
    s.wait(10_000).await;
    assert!(s.done().is_empty(), "{:?}", s.done());
}

#[tokio::test(start_paused = true)]
async fn noise_takes_the_early_start_back() {
    let slow = Turn { wait_ms: 800, ..Turn::says("set \"To\" \"Maya\"\ndone \"x\"") };
    let s = stage_with(mail(), vec![slow], Vec::new());
    s.began(TAKE);
    s.words(TAKE, "something like a mail", true);
    s.wait(300).await;
    s.heard(Heard::Nothing { take: TAKE });
    s.wait(5000).await;
    assert!(s.done().is_empty() && s.face.log().last().unwrap() == "[Idle]");
}

#[tokio::test(start_paused = true)]
async fn the_same_sentence_never_runs_twice() {
    let s = stage(mail(), &[]);
    s.began(TAKE);
    s.phrase(TAKE, "press attach");
    s.words(TAKE, "press attach", false);
    s.words(TAKE, "press attach", true);
    s.last(TAKE, "Press Attach.", By::Call);
    s.wait(5000).await;
    assert_eq!(s.done(), ["press Attach"]);
    assert!(s.told().is_empty());
}

#[tokio::test(start_paused = true)]
async fn words_that_nobody_understood_leave_the_step_undone() {
    let turn = Turn { word_ms: 50, ..Turn::says("press \"Send\"\ndone \"Sent\"") };
    let mut scene = mail();
    for (at, text) in [(0, "maya@example.com"), (1, "Friday"), (2, "At 4?")] {
        scene.items[at].value = Some(text.into());
    }
    let s = stage_with(scene, vec![turn], Vec::new());
    s.say("email this to Maya");
    s.began(TAKE);
    s.wait(500).await;
    s.heard(Heard::Ended { take: TAKE, at: s.at() });
    s.wait(4000).await;
    assert!(s.done().is_empty() && s.face.has("Shall I go on?"), "{:?}", s.face.log());
}

#[tokio::test(start_paused = true)]
async fn talk_that_was_not_meant_for_glider_is_left_alone() {
    let s = stage(mail(), &["skip"]);
    s.began(TAKE);
    s.last(TAKE, "did you see the match yesterday", By::Call);
    s.until("the quiet end", |s| s.face.has("not for us")).await;
    s.wait(100).await;
    assert!(!s.face.has("DONE") && !s.face.has("TROUBLE") && s.done().is_empty());
}

#[tokio::test(start_paused = true)]
async fn the_microphone_side_learns_what_may_be_said() {
    let s = stage(mail(), &["ask \"Which one?\" \"The first\" \"The second\"", "done \"Ready\""]);
    s.began(TAKE);
    s.until("a hint", |s| s.face.hints.lock().unwrap().iter().any(|h| h.names.contains(&"Attach".to_string()))).await;
    s.last(TAKE, "choose the usual one", By::Call);
    s.until("the question", |s| s.face.moods.lock().unwrap().iter().any(|m| m.asking && m.working)).await;
    s.last(TAKE + 1, "the second", By::Call);
    s.over().await;
    assert!(s.told()[1].contains("USER: the second"), "{}", s.told()[1]);
    assert!(!s.face.moods.lock().unwrap().last().unwrap().working);
}

#[tokio::test(start_paused = true)]
async fn stop_ends_whatever_is_going_on() {
    for (what, line) in [
        ("a model that thinks", ""),
        ("a wait", "until window \"Never\"\npress \"Attach\"\ndone \"x\""),
        ("a loop", "until window \"Never\" do key down\npress \"Attach\""),
        ("a question", "ask \"Which one?\"\npress \"Attach\""),
        ("a card", "!press \"Attach\"\ndone \"x\""),
        ("a drawing", "draw pen <<\n<svg viewBox=\"0 0 9 9\"><path d=\"M0 0L1 1\"/>"),
    ] {
        let (wait_ms, word_ms) = (if line.is_empty() { 60_000 } else { 0 }, if what == "a drawing" { 400 } else { 0 });
        let turn = Turn { wait_ms, word_ms, ..Turn::says(line) };
        let s = stage_with(mail(), vec![turn], Vec::new());
        // Every key press changes something, so the loop has a reason to go on.
        s.desk.on_key("down", |scene| scene.items[5].name.push('.'));
        s.say("do the long thing");
        s.wait(if what == "a loop" { 200 } else { 1000 }).await;
        s.phrase(TAKE, "stop");
        s.wait(50).await;
        assert_eq!(s.face.log().last().map(String::as_str), Some("[Idle]"), "{what}");
        let done = s.done().len();
        s.wait(120_000).await;
        assert_eq!((s.done().len(), s.told().len()), (done, 1), "{what}");
        assert!(!s.done().contains(&"press Attach".to_string()), "{what}");
    }
}

/// Voice says "ended" at every pause. The user goes on in the same take.
#[tokio::test(start_paused = true)]
async fn a_pause_in_the_middle_of_a_sentence_ends_no_hold() {
    let s = stage(mail(), &["press \"Send\"\ndone \"Sent\"", "done \"Kept\""]);
    s.say("send Maya the mail");
    s.began(TAKE);
    s.wait(400).await;
    s.heard(Heard::Ended { take: TAKE, at: s.at() });
    for part in ["wait a", "wait a moment", "wait a moment I think", "wait a moment I think we"] {
        s.wait(1500).await;
        s.heard(Heard::Draft { take: TAKE, text: part.into(), agreed: false, at: s.at() });
    }
    assert!(s.done().is_empty() && !s.face.has("Shall I go on?"), "{:?}", s.face.log());
    s.last(TAKE, "Wait a moment, I think we should not send it.", By::Call);
    s.wait(5000).await;
    assert!(!s.done().contains(&"press Send".to_string()), "{:?}", s.done());
}

/// The mind takes long to write down that something is about to be sent. The user says stop.
#[tokio::test(start_paused = true)]
async fn nothing_is_put_back_or_thought_about_after_a_stop() {
    // The helper thinks for half a minute. It is asked first.
    let slow = Turn { wait_ms: 30_000, ..Turn::says("1. attach") };
    let s = stage_with(mail(), vec![slow, Turn::says("press \"Attach\"\nask \"Which one?\"")], Vec::new());
    *s.mind.helper.lock().unwrap() = Some(Lane { model: "claude-opus-5-6".into(), effort: Effort::High, fast: false });
    s.say("do the long thing");
    s.until("the question", |s| s.face.has("asks: Which one?")).await;
    let asked = s.told().len();
    s.phrase(TAKE, "stop");
    s.wait(60_000).await;
    assert_eq!(s.told().len(), asked);
    assert_eq!(s.face.log().last().map(String::as_str), Some("[Idle]"));
}

/// Whatever is going on: 50 ms after "stop" nothing new begins.
#[tokio::test(start_paused = true)]
async fn a_stop_at_any_of_a_thousand_moments_is_the_end() {
    const TASKS: [&str; 4] = [
        "set \"To\" \"Maya\"\nset \"Subject\" \"Hello\"\npress \"Attach\"\ntoggle \"Urgent\" on\nkey down\nscroll down 3\ndone \"x\"",
        "until window \"Never\" do key down\npress \"Attach\"",
        "when after 1s do press \"Attach\"\nexpect text \"Never\"\npress \"Attach\"\ndone \"x\"",
        "say \"One moment.\"\npress \"Attach\"\n!press \"Attach\"\ndone \"x\"",
    ];
    let mut dice = 88_172_645_463_325_252u64;
    for round in 0..1000 {
        dice ^= dice << 13;
        dice ^= dice >> 7;
        dice ^= dice << 17;
        let turn = Turn { wait_ms: dice % 200, word_ms: dice / 200 % 40, ..Turn::says(TASKS[round % TASKS.len()]) };
        let s = stage_with(mail(), vec![turn, Turn::says("press \"Attach\"\ndone \"x\"")], Vec::new());
        s.desk.on_key("down", |scene| scene.items[5].name.push('.'));
        s.say("do the long thing");
        s.wait(dice / 8000 % 2500).await;
        s.phrase(TAKE, "stop");
        s.phrase(TAKE + 1, "stop");
        s.wait(50).await;
        let (done, told) = (s.done().len(), s.told().len());
        s.wait(5_000).await;
        assert_eq!((s.done().len(), s.told().len()), (done, told), "round {round}: {:?}", s.done());
    }
}

#[tokio::test(start_paused = true)]
async fn a_new_order_is_heard_while_a_question_waits() {
    for said in ["scroll down a little and then tell me who wrote about lunch", "scroll down a little"] {
        let s = stage(mail(), &["ask \"Which one?\"", "done \"Ready\""]);
        s.began(TAKE);
        s.last(TAKE, "Open the big mail there.", By::Call);
        s.until("the question", |s| s.face.log().iter().any(|l| l.starts_with("asks:"))).await;
        s.wait(3000).await;
        s.began(TAKE + 1);
        s.words(TAKE + 1, said, true);
        s.last(TAKE + 1, said, By::Call);
        s.over().await;
        assert!(s.told().last().unwrap().contains("scroll down a little"), "{said}: {:?}", s.told());
    }
}

/// A tab that swallows the first press gets a real click, once. A button that sends gets none: it may have been heard.
#[tokio::test(start_paused = true)]
async fn a_lost_press_is_done_once_more_but_never_what_sends() {
    let s = stage(mail(), &["press tab \"Attach\"\npress \"Send\"\ndone \"Sent\""]);
    s.desk.change(|scene| {
        scene.items[4].kind = Kind::Tab;
        scene.items[0].value = Some("maya@k.io".into());
    });
    s.ask("Send it to maya@k.io.").await;
    let done = s.done();
    assert_eq!(done.iter().filter(|d| d.starts_with("press @")).count(), 1, "{done:?}");
    assert_eq!(done.iter().filter(|d| *d == "press Send").count(), 1, "{done:?}");
}

/// A browser with three tabs that behaves like one: Ctrl+W closes the open tab, whichever that is.
fn browser(tabs: &[(&str, bool)]) -> Scene {
    let mut all: Vec<Item> = tabs.iter().enumerate().map(|(n, (name, on))| Item { on: Some(*on), ..item(n as u32 + 1, Kind::Tab, name) }).collect();
    all.push(field(50, "Address and search bar", ""));
    let open = tabs.iter().find(|t| t.1).map_or("New Tab", |t| t.0);
    window("chrome", &format!("{open} - Google Chrome"), all)
}

fn lives(s: &Stage, tabs: u32) {
    let title = |scene: &mut Scene| {
        let name = scene.items.iter().find(|i| i.on == Some(true)).map(|i| i.name.clone()).unwrap_or_default();
        if let Some(w) = &mut scene.window {
            w.title = format!("{name} - Google Chrome");
        }
    };
    for id in 1..=tabs {
        s.desk.on_press(id, move |scene| {
            scene.items.iter_mut().filter(|i| i.kind == Kind::Tab).for_each(|i| i.on = Some(i.id == id));
            title(scene);
        });
    }
    s.desk.on_key("ctrl+w", move |scene| {
        scene.items.retain(|i| i.on != Some(true));
        if let Some(i) = scene.items.iter_mut().find(|i| i.kind == Kind::Tab) {
            i.on = Some(true);
        }
        title(scene);
    });
}

#[tokio::test(start_paused = true)]
async fn three_tabs_are_closed_and_no_other() {
    let s = stage(browser(&[("Inbox (1,204) - me@gmail.com - Gmail", true), ("Mail - Me - Outlook", false), ("Feed | LinkedIn", false), ("My thesis", false)]), &["done \"Closed\""]);
    lives(&s, 4);
    s.desk.slow(Duration::from_millis(60));
    s.began(TAKE);
    for text in ["Close", "Close Gmail", "Close Gmail tab,", "Close Gmail tab, close", "Close Gmail tab, close Outlook", "Close Gmail tab, close Outlook tab,", "Close Gmail tab, close Outlook tab, close"] {
        s.words(TAKE, text, false);
        s.wait(200).await;
    }
    s.words(TAKE, "Close Gmail tab, close Outlook tab, close", true);
    s.wait(260).await;
    s.words(TAKE, "Close Gmail tab, close Outlook tab, close LinkedIn", false);
    s.wait(250).await;
    s.words(TAKE, "Close Gmail tab, close Outlook tab, close LinkedIn", true);
    s.wait(150).await;
    s.words(TAKE, "Close Gmail tab, close Outlook tab, close LinkedIn tab.", false);
    s.wait(200).await;
    s.last(TAKE, "Close Gmail tab, close Outlook tab, close LinkedIn tab.", By::Call);
    s.over().await;
    let left: Vec<String> = s.desk.scene().items.iter().filter(|i| i.kind == Kind::Tab).map(|i| i.name.clone()).collect();
    assert_eq!(left, ["My thesis"], "{:#?}\n{:#?}\n{:#?}", s.done(), s.told(), s.face.log());
}

/// "No change" is said soon after a plain button, and only after a long look behind one that commits to something.
#[test]
fn what_binds_is_looked_at_for_longer() {
    let is_light = |name: &str| crate::stakes::is_light(name, &mail());
    for name in ["Bold", "Settings", "Details", "More", "Save"] {
        assert!(is_light(name), "{name}");
    }
    for name in ["Submit", "Place order", "Pay $20", "Publish", "Confirm booking", "Accept control", "New mail", "Add to cart", "Send", "Delete", "OK", "Next", ""] {
        assert!(!is_light(name), "{name}");
    }
}

/// The press on the tab gets lost, twice. Ctrl+W would now close the page the user is reading.
#[tokio::test(start_paused = true)]
async fn a_tab_that_did_not_open_closes_no_other() {
    let s = stage(browser(&[("My thesis", true), ("Mail - Me - Outlook", false)]), &["done \"ok\""]);
    lives(&s, 0);
    s.ask("Close the Outlook tab.").await;
    assert_eq!(s.desk.scene().items.iter().filter(|i| i.kind == Kind::Tab).count(), 2, "{:?} {:?}", s.done(), s.told());
    assert!(!s.done().iter().any(|d| d.contains("ctrl+w")), "{:?}", s.done());
}

#[test]
fn a_row_of_tabs_is_known_to_code() {
    let scene = browser(&[("Inbox (1,204) - me@gmail.com - Gmail", true), ("Mail - Me - Outlook", false), ("Feed | LinkedIn", false), ("My thesis", false)]);
    for text in ["Close Gmail tab, close Outlook tab, close", "Close Gmail tab, close Outlook tab, close LinkedIn", "Close Gmail tab, close Outlook tab, close LinkedIn tab."] {
        println!("{text}\n  known {:?}\n  begins {:?}", crate::reflex::chain(text, &scene, true), crate::reflex::beginning(text, &scene, true));
    }
}
