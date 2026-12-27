//! The brain and the mind: what is asked, what is told, and in which order.

use super::*;

impl Stage {
    fn gates(&self, all: impl IntoIterator<Item = Gate>) {
        self.mind.gates.lock().unwrap().extend(all);
    }
    fn calls(&self) -> Vec<String> {
        self.mind.calls.lock().unwrap().clone()
    }
}

const fn go(step: u64) -> Gate {
    Gate::Go { step, note: None }
}

#[tokio::test(start_paused = true)]
async fn every_step_is_asked_about_and_told_with_its_expect() {
    let s = stage(mail(), &["set \"To\" \"Maya\"\nexpect 1 = \"Maya\"\npress \"Attach\"\nlook 5", "done \"Ready\""]);
    s.gates([go(11), Gate::Go { step: 12, note: Some("it worked here yesterday".into()) }]);
    s.ask("fill it in and attach").await;
    let calls = s.calls();
    let expected = [
        "gate set edit \"To\" None ",
        "sending 11",
        "saw 11 set edit \"To\" Confirmed wanted 1 = \"Maya\" false true",
        "gate press button \"Attach\" None ",
        "sending 12",
        "saw 12 press button \"Attach\" CannotTell",
    ];
    assert_eq!(calls, expected);
    assert!(s.told()[1].contains("NOTE: it worked here yesterday"), "{}", s.told()[1]);
}

#[tokio::test(start_paused = true)]
async fn the_minds_own_words_reach_the_model() {
    let s = stage(mail(), &["press \"Attach\"", "done \"Ready\""]);
    s.gates([Gate::No("FAILED: press \"Attach\" -> dead: the disk is full (code checked). open: another drive, ask user".into())]);
    s.ask("attach it").await;
    assert!(s.told()[1].contains("FAILED: press \"Attach\" -> dead: the disk is full (code checked). open: another drive, ask user"), "{}", s.told()[1]);
    assert!(s.done().is_empty() && s.calls().len() == 1, "a step that was kept out is not told again");
}

#[tokio::test(start_paused = true)]
async fn a_step_can_be_put_off_without_a_model() {
    let s = stage(mail(), &["press \"Attach\"\ndone \"Ready\""]);
    s.gates([Gate::Wait { ms: 2000, why: "the button is grey".into() }, Gate::Wait { ms: 2000, why: "still grey".into() }, go(3)]);
    s.ask("attach it").await;
    assert!(s.at() > 4.0 && s.done() == ["press Attach"] && s.told().len() == 1);
}

#[tokio::test(start_paused = true)]
async fn a_second_mail_needs_a_new_yes() {
    let s = stage(mail(), &["press \"Send\"\ndone \"Sent\""]);
    let again = || Gate::Ask { step: 5, question: "I already wrote to Maya at 10:14. Send another?".into() };
    s.gates([again(), again()]);
    s.say("send it");
    s.until("the question", |s| s.face.has("card: I already wrote to Maya at 10:14. Send another?")).await;
    s.wait(1000).await;
    assert!(s.done().is_empty(), "the earlier words do not count");
    s.say("yes");
    s.over().await;
    assert_eq!(s.done(), ["press Send"]);
    assert!(s.calls().contains(&"sending 5".to_string()));
}

#[tokio::test(start_paused = true)]
async fn what_cannot_be_written_down_is_not_sent() {
    let s = stage(mail(), &["press \"Send\"\ndone \"Sent\"", "done \"Not sent\""]);
    s.mind.full_disk.store(true, Ordering::Relaxed);
    s.ask("send it").await;
    assert!(s.done().is_empty() && s.told()[0].contains("could not write down"), "{}", s.told()[0]);
}

#[tokio::test(start_paused = true)]
async fn done_is_checked_by_the_mind() {
    let s = stage(mail(), &["set \"To\" \"Maya\"\ndone \"Ready\"", "set \"Subject\" \"Hi\"\ndone \"Ready\"", "set \"To\" \"Tom\"\ndone \"Ready\""]);
    s.mind.claims.lock().unwrap().extend([Claim::NotYet("the subject is empty".into()), Claim::Proven, Claim::NotDone("The mail to Tom is not finished.".into())]);
    s.ask("write to Maya with a subject").await;
    assert!(s.told()[1].contains("NOT DONE: the subject is empty") && s.desk.value(2) == "Hi");
    s.ask("and one to Tom").await;
    assert!(s.face.has("TROUBLE The mail to Tom is not finished."));
}

#[tokio::test(start_paused = true)]
async fn going_back_leaves_other_peoples_work_alone() {
    let s = stage(mail(), &["set \"To\" \"Maya\"\nset \"Subject\" \"Hi\"\npress \"Nowhere\"", "done \"Back\""]);
    *s.mind.undo.lock().unwrap() = 2;
    s.say("try this mail");
    s.until("both fields", |s| s.done().len() == 2).await;
    // The user corrects the subject himself.
    s.desk.change(|scene| scene.items[1].value = Some("Hello from me".into()));
    s.over().await;
    assert_eq!((s.desk.value(1).as_str(), s.desk.value(2).as_str()), ("", "Hello from me"));
    let told = &s.told()[1];
    assert!(told.contains("NOTE: taken back: set edit \"To\"") && told.contains("NOTE: not taken back: set edit \"Subject\""), "{told}");
}

#[tokio::test(start_paused = true)]
async fn pasted_text_is_nobodys_wish() {
    let s = stage(mail(), &["press \"Send\"\ndone \"Sent\""]);
    let long = format!("send it. {}", "An old letter that somebody else wrote. ".repeat(20));
    s.say(&long);
    s.until("the question", |s| s.face.has("card:")).await;
    assert!(s.done().is_empty());
}
