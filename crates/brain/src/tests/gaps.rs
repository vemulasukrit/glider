//! Gaps that were found after the reviews. Each test failed before its gap was closed.

use glider_link::agents::CLOSED_BY_ITSELF;

use super::*;

const TAKE: Take = 7;

impl Stage {
    fn card_titles(&self) -> Vec<String> {
        self.face.cards.lock().unwrap().iter().map(|c| c.title.clone()).collect()
    }
    fn count(&self, line: &str) -> usize {
        self.done().iter().filter(|l| *l == line).count()
    }
    /// What the agent does when it gets work.
    fn agent_does<F: Future<Output = Result<String, ChatError>> + Send + 'static>(&self, work: impl Fn(Arc<dyn Deck>, Stop) -> F + Send + Sync + 'static) {
        let deck = self.brain.deck();
        *self.agent.lock().unwrap() = Some(Arc::new(move |_, stop| Box::pin(work(deck.clone(), stop))));
    }
}

fn letter() -> Scene {
    let mut scene = mail();
    for (at, text) in [(0, "maya@example.com"), (1, "Friday"), (2, "At 4?")] {
        scene.items[at].value = Some(text.into());
    }
    scene
}

/// The same mail with these words in it.
fn letter_that_says(body: &str) -> Scene {
    let mut scene = letter();
    scene.items[2].value = Some(body.into());
    scene
}

async fn lines(deck: &Arc<dyn Deck>, lines: &str) -> CallResult {
    deck.call("do", serde_json::json!({"lines": lines}), &Stop::new()).await
}

// ---------------------------------------------------------------- a bare place

/// A mail program that says nothing about its controls.
fn silent(app: &str, title: &str) -> Scene {
    window(app, title, Vec::new())
}

#[tokio::test(start_paused = true)]
async fn a_press_at_an_unknown_place_asks_the_model_once_and_then_the_user() {
    let s = stage(silent("outlook", "New message"), &["look", "press @100,100\ndone \"x\"", "press @100,100\ndone \"Pressed\""]);
    s.say("have a look at this mail");
    s.until("the question", |s| s.card_titles().len() == 1).await;
    assert!(s.done().is_empty() && s.told()[2].contains("say in a few words what is there"), "{:?}", s.told());
    assert_eq!(s.card_titles(), ["Shall I press here?"]);
    s.wait(1000).await;
    s.say("yes");
    s.over().await;
    assert_eq!((s.done().len(), s.told().len()), (1, 3));
}

#[tokio::test(start_paused = true)]
async fn the_name_that_the_model_gives_is_judged_like_a_button() {
    for (said, cards) in [("have a look at this mail", 1), ("send it", 0)] {
        let s = stage(silent("outlook", "New message"), &["look", "press @100,100 \"Send\"\ndone \"Sent\""]);
        s.say(said);
        s.wait(5000).await;
        assert_eq!((s.card_titles().len(), s.done().len()), (cards, 1 - cards), "{said}");
    }
    let s = stage(silent("outlook", "New message"), &["look", "press @100,100 \"Bold\"\ndone \"Bold\""]);
    s.ask("make it bold").await;
    assert_eq!((s.card_titles().len(), s.done().len()), (0, 1), "a harmless name is no reason for a question");
}

/// The list knows the button, although the program says nothing when it is asked about the place.
#[tokio::test(start_paused = true)]
async fn the_list_says_what_is_at_a_place_whatever_the_model_calls_it() {
    for name in ["", " \"Attach\""] {
        let s = stage(letter(), &["look", &format!("press @232,26{name}\ndone \"x\"")]);
        s.desk.mute();
        s.say("have a look at this mail");
        s.until("the question", |s| s.card_titles().len() == 1).await;
        assert!(s.done().is_empty() && s.told().len() == 2, "nobody had to ask the model");
        assert_eq!(s.mind.items.lock().unwrap().last().unwrap(), "Send", "the mind hears which control it is");
    }
}

#[tokio::test(start_paused = true)]
async fn nobody_is_asked_about_a_press_on_a_drawn_surface() {
    // No list has these names. What counts is that there is one large picture.
    for (app, title) in [("plonk", "Untitled - Plonk"), ("chrome", "Zorble with a friend")] {
        let sheet = Item { area: Area::new(0, 0, 1000, 700), ..item(1, Kind::Image, "") };
        let s = stage(window(app, title, vec![sheet]), &["look", "press @100,100\npress @120,100\ndone \"Ready\""]);
        s.ask("go on here").await;
        assert_eq!((s.done().len(), s.card_titles().len(), s.told().len()), (2, 0, 2), "{app}: {:?}", s.face.log());
    }
}

// ---------------------------------------------------------------- another agent

#[tokio::test(start_paused = true)]
async fn work_for_an_agent_needs_the_same_word_as_the_work_itself() {
    let answer = "use agent {\"task\":\"Email Maya that friday works.\"}\ndone \"Ready\"";
    for (said, cards) in [("sort out the thing on friday", 1), ("email Maya that friday works", 0)] {
        let s = stage(letter(), &[answer, "done \"Ready\""]);
        let begun = Arc::new(AtomicBool::new(false));
        let mark = begun.clone();
        s.agent_does(move |_, _| {
            mark.store(true, Ordering::Relaxed);
            async { Ok("done".into()) }
        });
        s.say(said);
        s.wait(5000).await;
        assert_eq!((s.card_titles().len(), begun.load(Ordering::Relaxed)), (cards, cards == 0), "{said}: {:?}", s.face.log());
        if cards > 0 {
            s.say("yes");
            s.over().await;
            assert!(begun.load(Ordering::Relaxed));
        }
    }
}

#[tokio::test(start_paused = true)]
async fn our_own_agent_may_use_the_screen_and_the_users_wish() {
    let s = stage(letter_that_says("Friday works."), &["use agent {\"task\":\"Email Maya that friday works.\"}\npress \"Urgent\"\ndone \"Sent\""]);
    s.agent_does(|deck, _| async move {
        // Agents ask for several things at once.
        let (a, b) = tokio::join!(lines(&deck, "press \"Attach\""), lines(&deck, "press \"Send\""));
        assert!(!a.failed && !b.failed, "{} {}", a.text, b.text);
        Ok("sent".into())
    });
    s.ask("email Maya that friday works").await;
    assert_eq!(s.done(), ["press Attach", "press Send", "press Urgent"], "the lines behind it wait for the agent");
    assert!(s.card_titles().is_empty(), "{:?}", s.card_titles());
}

#[tokio::test(start_paused = true)]
async fn what_the_user_did_not_ask_for_is_asked_about_for_an_agent_too() {
    let s = stage(letter(), &["use agent {\"task\":\"Find the date of the meeting.\"}", "done \"Ready\""]);
    let heard = Arc::new(Mutex::new(String::new()));
    let note = heard.clone();
    s.agent_does(move |deck, _| {
        let note = note.clone();
        async move {
            *note.lock().unwrap() = lines(&deck, "press \"Send\"").await.text;
            Ok("it is on friday".into())
        }
    });
    s.say("when is the meeting");
    s.until("the question", |s| s.card_titles().len() == 1).await;
    s.wait(1000).await;
    s.say("no");
    s.over().await;
    assert!(s.done().is_empty() && heard.lock().unwrap().contains("the user said no"), "{}", heard.lock().unwrap());
    assert!(s.told()[1].contains("it is on friday"), "the task goes on with the answer");
}

#[tokio::test(start_paused = true)]
async fn a_stop_ends_the_agent_and_its_steps() {
    let s = stage(letter(), &["use agent {\"task\":\"Find the date of the meeting.\"}\ndone \"Ready\""]);
    let ended = Arc::new(Mutex::new(Vec::new()));
    let note = ended.clone();
    s.agent_does(move |deck, stop| {
        let note = note.clone();
        async move {
            let answer = lines(&deck, "until window \"Never\"\npress \"Attach\"").await;
            note.lock().unwrap().push(answer.text);
            stop.cancelled().await;
            note.lock().unwrap().push("stopped".into());
            Err(ChatError::Stopped)
        }
    });
    s.say("when is the meeting");
    s.wait(3000).await;
    s.brain.send(Command::Stop);
    s.wait(3000).await;
    assert_eq!(*ended.lock().unwrap(), ["The user stopped it.", "stopped"]);
    assert!(s.done().is_empty() && !s.face.moods.lock().unwrap().last().unwrap().working);
}

// ---------------------------------------------------------------- every press, and the right time

#[tokio::test(start_paused = true)]
async fn every_press_of_enter_is_judged_on_its_own() {
    let mut scene = letter();
    scene.items[1].focused = true;
    let s = stage(scene, &["key enter x3\ndone \"x\""]);
    // The first Enter goes on to the button that sends.
    s.desk.on_key("enter", |scene| scene.items.iter_mut().for_each(|i| i.focused = i.name == "Send"));
    s.say("go through the fields");
    s.until("the question", |s| s.card_titles().len() == 1).await;
    s.wait(1000).await;
    assert_eq!(s.count("key enter"), 1);
    s.say("no");
    s.wait(60_000).await;
    assert_eq!((s.count("key enter"), s.card_titles().len()), (1, 1), "a no is for all that were left");

    let mut scene = window("notepad", "notes", vec![field(1, "Text", "a")]);
    scene.items[0].focused = true;
    let s = stage(scene, &["key enter x3\nkey space x4\ndone \"Ready\""]);
    s.ask("some room please").await;
    assert_eq!((s.count("key enter"), s.count("key space"), s.card_titles().len()), (3, 1, 0));
}

#[tokio::test(start_paused = true)]
async fn a_mail_for_later_is_not_sent_now() {
    for said in ["email Maya tomorrow that friday works", "email Maya at 6:10 pm that friday works"] {
        let s = stage(letter(), &["press \"Send\"\ndone \"Sent\""]);
        s.say(said);
        s.wait(5000).await;
        assert!(s.done().is_empty() && s.card_titles().len() == 1, "{said}");
    }
    let s = stage(letter_that_says("I come tomorrow."), &["press \"Send\"\ndone \"Sent\""]);
    s.ask("email Maya that I come tomorrow").await;
    assert!(s.count("press Send") == 1 && s.card_titles().is_empty(), "here the time is a part of the message");
    // A mail that says something else is not the one that was asked for.
    let s = stage(letter(), &["press \"Send\"\ndone \"Sent\""]);
    s.say("email Maya that I come tomorrow");
    s.wait(5000).await;
    assert!(s.done().is_empty() && s.card_titles().len() == 1);
}

/// It is six when the test begins.
#[tokio::test(start_paused = true)]
async fn a_timed_wish_is_done_at_its_time_without_a_question() {
    let s = stage(letter(), &["when at 18:10 do press \"Send\"\ndone \"Later\""]);
    s.ask("email Maya at 6:10 that friday works").await;
    s.wait(300_000).await;
    assert!(s.done().is_empty());
    s.wait(400_000).await;
    assert_eq!((s.done(), s.card_titles().len()), (vec!["press Send".to_string()], 0));
    // One wish is one mail, even if the model makes two rules of it.
    let s = stage(letter(), &["when at 18:10 do press \"Send\"\nwhen at 18:10 do press \"Send\"\ndone \"Later\""]);
    s.ask("email Maya at 6:10 that friday works").await;
    s.wait(620_000).await;
    assert_eq!((s.done().len(), s.card_titles().len()), (1, 1));
    // Another time than the one that was said is the model's own idea.
    let s = stage(letter(), &["when after 5s do press \"Send\"\ndone \"Later\""]);
    s.ask("email Maya at 6:10 that friday works").await;
    s.wait(20_000).await;
    assert_eq!((s.done().len(), s.card_titles().len()), (0, 1));
}

// ---------------------------------------------------------------- one yes

struct Asks(Mutex<u32>, Risk);

#[async_trait::async_trait]
impl Deck for Asks {
    fn tools(&self) -> Vec<Tool> {
        vec![Tool { name: "risky".into(), about: "Does something.".into(), schema: serde_json::json!({"type": "object"}) }]
    }
    fn risk(&self, _: &str, _: &serde_json::Value) -> Option<Approval> {
        Some(Approval { title: "Do the thing?".into(), detail: "all of it".into(), yes: "Do it".into(), risk: self.1, area: None })
    }
    async fn call(&self, _: &str, _: serde_json::Value, _: &Stop) -> CallResult {
        *self.0.lock().unwrap() += 1;
        CallResult { text: "ok".into(), ..CallResult::default() }
    }
}

#[tokio::test(start_paused = true)]
async fn a_yes_for_the_whole_task_never_covers_what_cannot_be_taken_back() {
    for (risk, times) in [(Risk::Send, 1), (Risk::Pay, 1), (Risk::Delete, 1), (Risk::Command, 1), (Risk::Security, 1), (Risk::Install, 2)] {
        let deck = Arc::new(Asks(Mutex::new(0), risk));
        let s = stage_with(mail(), vec![Turn::says("use risky {\"n\":1}\nuse risky {\"n\":2}\ndone \"x\"")], vec![deck.clone()]);
        *s.face.decision.lock().unwrap() = Some(Decision::YesForTask);
        s.say("take care of the usual thing");
        s.wait(5000).await;
        assert_eq!(*deck.0.lock().unwrap(), times, "{risk:?}");
        assert_eq!(s.card_titles().len(), if times == 1 { 2 } else { 1 }, "{risk:?}");
    }
}

// ---------------------------------------------------------------- stop and undo

#[tokio::test(start_paused = true)]
async fn a_stop_of_one_program_leaves_the_other_one_alone() {
    let s = stage(mail(), &[]);
    let deck = s.brain.deck();
    let first = tokio::spawn(async move { lines(&deck, "until window \"Ready\"\npress \"Attach\"").await });
    s.wait(500).await;
    // Another program asks for something and takes it back at once.
    let stop = Stop::new();
    stop.cancel();
    assert!(s.brain.deck().call("do", serde_json::json!({"lines": "press \"Urgent\""}), &stop).await.failed);
    s.wait(500).await;
    s.desk.change(|scene| scene.window.as_mut().unwrap().title = "Ready".into());
    let answer = first.await.unwrap();
    assert!(!answer.failed, "{}", answer.text);
    assert_eq!(s.done(), ["press Attach"]);
    // Its own stop does end it.
    let (stop, deck) = (Stop::new(), s.brain.deck());
    let its = stop.clone();
    let second = tokio::spawn(async move { deck.call("do", serde_json::json!({"lines": "until window \"Never\"\npress \"Urgent\""}), &its).await });
    s.wait(500).await;
    stop.cancel();
    assert!(second.await.unwrap().failed);
    s.wait(500).await;
    assert!(!lines(&s.brain.deck(), "press \"Attach\"").await.failed, "the screen is free again");
}

#[tokio::test(start_paused = true)]
async fn undo_waits_for_the_step_that_is_running() {
    let s = stage(mail(), &["set \"To\" \"Maya\"\nset \"Subject\" \"Hello\"", "done \"Ready\""]);
    s.desk.slow(Duration::from_millis(400));
    s.say("write to Maya");
    s.soon(|s| s.done().len() == 1 && s.face.log().iter().filter(|l| l.contains("[Writing")).count() == 2).await;
    // The second one is on its way.
    s.say("undo");
    s.soon(|s| s.face.has("Put back")).await;
    s.desk.slow(Duration::ZERO);
    assert_eq!(s.done(), ["write To = Maya", "write Subject = Hello", "write Subject = "], "the newest step, after its end");
    // It may be over already: real time ran on while this looked.
    s.until("the end of the task", |s| s.face.log().iter().any(|l| l.starts_with("DONE"))).await;
    assert_eq!(s.desk.value(1), "Maya");
}

struct Endless(Arc<AtomicBool>);

#[async_trait::async_trait]
impl Deck for Endless {
    fn tools(&self) -> Vec<Tool> {
        vec![Tool { name: "endless".into(), about: "Works for hours.".into(), schema: serde_json::json!({"type": "object"}) }]
    }
    async fn call(&self, _: &str, _: serde_json::Value, stop: &Stop) -> CallResult {
        stop.cancelled().await;
        self.0.store(true, Ordering::Relaxed);
        CallResult { text: "stopped".into(), failed: true, ..CallResult::default() }
    }
}

#[tokio::test(start_paused = true)]
async fn undo_stops_a_tool_that_takes_for_ever() {
    let is_stopped = Arc::new(AtomicBool::new(false));
    let s = stage_with(mail(), vec![Turn::says("set \"To\" \"Maya\"\nuse endless {}\npress \"Attach\""), Turn::says("done \"Ready\"")], vec![Arc::new(Endless(is_stopped.clone()))]);
    s.say("work it out");
    s.wait(5000).await;
    s.say("undo");
    s.over().await;
    assert!(is_stopped.load(Ordering::Relaxed) && s.face.has("I stopped \"use endless\""), "{:?}", s.face.log());
    assert_eq!(s.desk.value(1), "Maya", "the step before it stays until he asks again");
    assert_eq!(s.count("press Attach"), 0, "what was planned behind it is dropped");
}

#[tokio::test(start_paused = true)]
async fn a_stop_names_the_rules_that_stay() {
    let s = stage(mail(), &["when window \"Render finished\" do say \"It is ready.\"", "until window \"Never\""]);
    s.ask("tell me when the render is done").await;
    s.say("wait for the other window");
    s.wait(1000).await;
    s.brain.send(Command::Stop);
    s.wait(1000).await;
    assert!(s.face.has("bubble: I still watch for the window \"Render finished\"; say stop again to end that."), "{:?}", s.face.log());
    s.brain.send(Command::Stop);
    s.wait(1000).await;
    assert_eq!(s.face.log().iter().filter(|l| l.contains("I still watch")).count(), 1);
    s.desk.change(|scene| scene.window.as_mut().unwrap().title = "Render finished".into());
    s.wait(5000).await;
    assert!(!s.face.has("It is ready."), "the second stop ended the rule");
}

/// Its step runs again and again, and that is what the user wants to end.
#[tokio::test(start_paused = true)]
async fn a_stop_during_the_step_of_a_rule_ends_that_rule_and_no_other() {
    let is_stopped = Arc::new(AtomicBool::new(false));
    let answer = "always when after 10s do use endless {}\nwhen window \"Render finished\" do say \"It is ready.\"";
    let s = stage_with(mail(), vec![Turn::says(answer)], vec![Arc::new(Endless(is_stopped.clone()))]);
    s.ask("keep it going and tell me when the render is done").await;
    s.wait(12_000).await;
    s.brain.send(Command::Stop);
    s.wait(1000).await;
    assert!(is_stopped.swap(false, Ordering::Relaxed) && s.face.has("I still watch for the window \"Render finished\""), "{:?}", s.face.log());
    s.wait(60_000).await;
    let works = s.face.log().iter().filter(|l| l.contains("Using endless")).count();
    assert_eq!(works, 1, "the rule that was at work is gone");
    s.desk.change(|scene| scene.window.as_mut().unwrap().title = "Render finished".into());
    s.wait(5000).await;
    assert!(s.face.has("It is ready."), "the other one is still there");
}

// ---------------------------------------------------------------- the memory, and the words of a crash

struct Breaks;

const CAUSE: &str = "OSError: [Errno 28] No space left on device";

#[async_trait::async_trait]
impl Deck for Breaks {
    fn tools(&self) -> Vec<Tool> {
        vec![Tool { name: "breaks".into(), about: "Fails.".into(), schema: serde_json::json!({"type": "object"}) }]
    }
    async fn call(&self, _: &str, _: serde_json::Value, _: &Stop) -> CallResult {
        let trace = "  File \"build.py\", line 12, in run\n".repeat(90);
        CallResult { text: format!("Traceback (most recent call last):\n{trace}{CAUSE}"), failed: true, ..CallResult::default() }
    }
}

#[tokio::test(start_paused = true)]
async fn the_memory_gets_the_whole_error_and_the_model_the_short_one() {
    let s = stage_with(mail(), vec![Turn::says("use breaks {}"), Turn::says("done \"Not done\"")], vec![Arc::new(Breaks)]);
    s.say("build it");
    s.over().await;
    let errors = s.mind.errors.lock().unwrap().clone();
    assert!(errors.iter().any(|e| e.starts_with("Traceback") && e.ends_with(CAUSE) && e.len() > 3000), "{errors:?}");
    let tried = s.mind.tried.lock().unwrap().clone();
    assert!(tried.iter().all(|t| t.note.chars().count() <= 161) && tried.iter().any(|t| t.note.starts_with("Traceback")));
    assert!(s.told()[1].len() < 4000, "{}", s.told()[1].len());
}

#[tokio::test(start_paused = true)]
async fn a_program_that_ended_is_known_by_the_words_of_its_own_crate() {
    let gone = Turn { error: Some(ChatError::Other(format!("Some agent {CLOSED_BY_ITSELF}. exit code 3"))), ..Turn::says("") };
    let s = stage_with(mail(), vec![gone, Turn::says("press \"Attach\"\ndone \"x\"")], Vec::new());
    s.ask("attach the plan").await;
    assert_eq!((s.done().len(), s.opened.lock().unwrap().len()), (1, 2));
}

/// "Stop" by voice is answered by voice.
#[tokio::test(start_paused = true)]
async fn a_spoken_stop_is_answered_aloud() {
    let s = stage(mail(), &["when window \"Render finished\" do say \"It is ready.\"", "until window \"Never\""]);
    s.ask("tell me when the render is done").await;
    s.say("wait for the other window");
    s.wait(1000).await;
    s.heard(Heard::Began { take: TAKE, at: s.at() });
    s.heard(Heard::Phrase { take: TAKE, text: "stop".into(), sure: 0.95, at: s.at() });
    s.heard(Heard::Final { take: TAKE, text: "Stop.".into(), by: By::Call, at: s.at() });
    s.wait(1000).await;
    assert_eq!(s.face.log().iter().filter(|l| l.starts_with("voice: I still watch for")).count(), 1, "{:?}", s.face.log());
}

/// The small controls of a PC that only remembers them.
struct Knobs(Mutex<Vec<String>>, Mutex<bool>);

#[async_trait::async_trait]
impl Deck for Knobs {
    fn tools(&self) -> Vec<Tool> {
        vec![Tool { name: "pc".into(), about: "Small controls.".into(), schema: serde_json::json!({"type": "object"}) }]
    }
    async fn call(&self, _: &str, input: serde_json::Value, _: &Stop) -> CallResult {
        self.0.lock().unwrap().push(format!("{} {}", input["do"].as_str().unwrap(), input["to"].as_str().unwrap_or_default()));
        let mut dark = self.1.lock().unwrap();
        let (is, was) = (input["to"] == "on", std::mem::replace(&mut *dark, input["to"] == "on"));
        let name = |on| if on { "on" } else { "off" };
        CallResult { text: format!("Dark mode is {} now (it was {}).", name(is), name(was)), ..CallResult::default() }
    }
}

/// Remembers which part of the desktop it was sent to.
struct Lens(Mutex<Vec<serde_json::Value>>);

#[async_trait::async_trait]
impl Deck for Lens {
    fn tools(&self) -> Vec<Tool> {
        vec![Tool { name: "capture".into(), about: "Films a part of the screen.".into(), schema: serde_json::json!({"type": "object"}) }]
    }
    async fn call(&self, _: &str, input: serde_json::Value, _: &Stop) -> CallResult {
        self.0.lock().unwrap().push(input["area"].clone());
        CallResult { text: "Saved.".into(), ..CallResult::default() }
    }
}

/// The model says "number 2", the tool needs dots of the desktop. A place that is not there is never guessed.
#[tokio::test(start_paused = true)]
async fn a_picture_is_taken_of_the_thing_that_was_named() {
    let deck = Arc::new(Lens(Mutex::default()));
    let mut item = item(2, Kind::Image, "Chart");
    item.area = Area::new(40, 60, 300, 200);
    let answers = ["use capture {\"do\":\"clip\",\"at\":\"2\"}\nuse capture {\"do\":\"photo\"}\nuse capture {\"do\":\"photo\",\"at\":\"77\"}", "done \"Ready\""];
    let s = stage_with(page(vec![item]), answers.map(Turn::says).into(), vec![deck.clone()]);
    s.ask("film the chart and photograph the screen").await;
    s.wait(3000).await;
    assert_eq!(*deck.0.lock().unwrap(), [serde_json::json!([40, 60, 300, 200]), serde_json::Value::Null], "{:?}", s.told());
}

/// A web page or Windows Settings, where Ctrl+Z does nothing.
fn page(items: Vec<Item>) -> Scene {
    window("chrome", "Inbox (3) - sam@example.com - Gmail", items)
}

#[tokio::test(start_paused = true)]
async fn a_setting_is_changed_and_put_back_without_a_model() {
    let deck = Arc::new(Knobs(Mutex::default(), Mutex::new(false)));
    let s = stage_with(page(vec![item(1, Kind::Button, "Compose")]), Vec::new(), vec![deck.clone()]);
    for wish in ["turn on dark mode", "undo that setting", "dark mode please", "actually, put it back the way it was", "switch to dark mode", "turn it back off"] {
        s.ask(wish).await;
    }
    assert_eq!(*deck.0.lock().unwrap(), ["dark on", "dark off", "dark on", "dark off", "dark on", "dark off"]);
    assert!(s.model.heard().is_empty(), "{:?}", s.told());
}

#[tokio::test(start_paused = true)]
async fn everything_of_the_last_wish_is_put_back() {
    let s = stage(mail(), &["set \"To\" \"Maya\"\nset \"Subject\" \"Hello\"\ntoggle \"Urgent\" on\ndone \"Ready\""]);
    s.desk.change(|scene| scene.items[5].on = Some(false));
    s.ask("write to Maya").await;
    assert_eq!(s.desk.value(1), "Maya");
    s.ask("undo everything you just did").await;
    s.wait(2000).await;
    assert_eq!((s.desk.value(1), s.desk.value(2), s.desk.scene().items[5].on), (String::new(), String::new(), Some(false)));
    assert_eq!(s.told().len(), 1, "{:?}", s.told());
}

/// The mails of the user came back by the button that Gmail itself shows for some seconds.
#[tokio::test(start_paused = true)]
async fn deleted_mails_come_back_by_the_button_that_the_page_offers() {
    let mails = || page(vec![Item { can: glider_core::Can { press: true, toggle: true, ..Default::default() }, ..item(1, Kind::Row, "Cloudhost, Your server") }, item(2, Kind::Button, "Archive")]);
    let s = stage(mails(), &["press \"Archive\"\ndone \"Archived\""]);
    s.ask("archive the one from cloudhost").await;
    s.desk.change(|scene| scene.items.push(item(9, Kind::Link, "Undo")));
    s.ask("bring it back").await;
    assert_eq!(s.count("press Undo"), 1, "{:?}", s.done());
    assert_eq!(s.told().len(), 1);
}

/// Without such a button the model gets the wish, and is told what was done.
#[tokio::test(start_paused = true)]
async fn what_code_cannot_put_back_is_for_the_model() {
    let s = stage(page(vec![item(2, Kind::Button, "Archive"), item(3, Kind::Link, "All mail")]), &["press \"Archive\"\ndone \"Archived\"", "press \"All mail\"\ndone \"Moved it back\""]);
    s.ask("archive the one from cloudhost").await;
    s.ask("undo that").await;
    let told = s.told();
    assert!(told[1].contains("wants this taken back") && told[1].contains("Archive"), "{told:?}");
    assert_eq!((s.count("press All mail"), s.count("key ctrl+z")), (1, 0));
}

/// A field that is gone: the way back is not given up, the model finds it.
#[tokio::test(start_paused = true)]
async fn a_way_back_that_is_gone_goes_to_the_model() {
    let s = stage(mail(), &["set \"To\" \"Maya\"\ndone \"Ready\"", "done \"Cleared it\""]);
    s.ask("write to Maya").await;
    s.desk.change(|scene| scene.items.retain(|i| i.id != 1));
    s.ask("undo that").await;
    s.wait(3000).await;
    let told = s.told();
    assert!(told.len() == 2 && told[1].contains("should be taken back"), "{told:?} {:?}", s.done());
}

/// A file is changed, and the program does not build yet.
struct Workshop(Mutex<u32>);

#[async_trait::async_trait]
impl Deck for Workshop {
    fn tools(&self) -> Vec<Tool> {
        ["mend", "build"].map(|name| Tool { name: name.into(), about: "Works on a program.".into(), schema: serde_json::json!({"type": "object"}) }).to_vec()
    }
    async fn call(&self, name: &str, _: serde_json::Value, _: &Stop) -> CallResult {
        const ERRORS: [&str; 3] = ["expected `;`", "mismatched types", "cannot borrow `x`"];
        let mut built = self.0.lock().unwrap();
        *built += u32::from(name == "build");
        let failed = name == "build" && *built < 40;
        CallResult { text: if failed { format!("error: {}", ERRORS[*built as usize % 3]) } else { "ok".into() }, failed, ..CallResult::default() }
    }
}

/// The usual way to work on a program: it fails forty times, each time after another change.
#[tokio::test(start_paused = true)]
async fn a_build_that_fails_after_each_change_may_go_on() {
    let shop = Arc::new(Workshop(Mutex::new(0)));
    let turns = (0..40).map(|n| Turn::says(format!("use mend {{\"line\":{n}}}\nuse build {{}}{}", if n == 39 { "\ndone \"It builds\"" } else { "" }))).collect();
    let s = stage_with(mail(), turns, vec![shop.clone()]);
    s.say("make the program build");
    s.wait(600_000).await;
    assert_eq!(*shop.0.lock().unwrap(), 40, "{:?}\n{}", s.face.log(), s.told().last().unwrap());
    assert!(!s.told().iter().any(|t| t.contains("left out")));
}
