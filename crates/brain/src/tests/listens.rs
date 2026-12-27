//! Misheard names, talk with other people, and help that nobody asked for.

use super::*;

const TAKE: Take = 7;

fn say(s: &Stage, take: Take, text: &str) {
    s.heard(Heard::Began { take, at: s.at() });
    s.heard(Heard::Final { take, text: text.into(), by: By::Call, at: s.at() });
}

fn browser() -> Scene {
    window("chrome", "Cricket news - ESPNcricinfo - Google Chrome", vec![item(1, Kind::Tab, "Cricket news - ESPNcricinfo"), item(2, Kind::Tab, "Inbox (3) - me@example.com - Gmail"), item(3, Kind::Button, "Delete")])
}

#[tokio::test(start_paused = true)]
async fn what_is_open_already_is_not_opened_twice() {
    for said in ["open Gmail", "Open the Gmail tab.", "Open the Gemini tab.", "open G-Gemini tab", "go to my Gmail", "open Gmail in Chrome"] {
        let s = stage(browser(), &[]);
        s.desk.on_press(2, |scene| scene.items[1].on = Some(true));
        say(&s, TAKE, said);
        s.over().await;
        assert_eq!(s.done(), ["press Inbox (3) - me@example.com - Gmail"], "{said}");
        assert!(s.told().is_empty(), "no model is needed for {said}");
    }
}

#[tokio::test(start_paused = true)]
async fn the_owners_own_sentence_needs_no_model() {
    let s = stage(browser(), &[]);
    s.desk.on_press(2, |scene| scene.items[1].on = Some(true));
    say(&s, TAKE, "Open Chrome and open G-Gemini tab.");
    s.over().await;
    assert_eq!(s.done().last().unwrap(), "press Inbox (3) - me@example.com - Gmail", "{:?}", s.done());
    assert!(s.told().is_empty());
}

#[tokio::test(start_paused = true)]
async fn the_model_hears_what_sounds_alike_and_shows_what_it_understood() {
    let s = stage(browser(), &["press 2\nheard \"Show me what is new in Gmail\"\ndone \"Gmail is open\""]);
    say(&s, TAKE, "Show me what is new in Gemini.");
    s.over().await;
    assert!(s.told()[0].contains("EAR: \"gemini\" sounds like \"gmail\""), "{}", s.told()[0]);
    assert!(s.done()[0].contains("Gmail") && s.face.words.lock().unwrap().iter().any(|w| w == "Show me what is new in Gmail"), "{:?}", s.face.log());
}

#[tokio::test(start_paused = true)]
async fn words_that_the_model_repaired_agree_to_nothing() {
    let s = stage(browser(), &["heard \"Delete the mail\"\n!press \"Delete\"\ndone \"Deleted\""]);
    say(&s, TAKE, "Open the mail.");
    s.until("the question", |s| !s.face.cards.lock().unwrap().is_empty()).await;
    assert!(s.done().is_empty(), "{:?}", s.done());
}

#[tokio::test(start_paused = true)]
async fn talk_with_others_does_not_disturb_the_work() {
    // The small model comes through the same door, so its word stands between the lines of the big one.
    let s = stage(mail(), &["until window \"Never\"", "others"]);
    say(&s, TAKE, "tell me when the window is there");
    s.until("the wait", |s| s.told().len() == 1).await;
    s.wait(300).await;
    say(&s, TAKE + 1, "Did you hear what she said about the wedding yesterday at the office?");
    s.until("the small model", |s| s.face.has("not for us")).await;
    s.wait(1000).await;
    assert_eq!(s.told().len(), 2, "{:?}", s.told());
    assert!(s.told()[1].contains("NOW: Did you hear") && s.told()[1].contains("is working on: tell me when"), "{}", s.told()[1]);
}

#[tokio::test(start_paused = true)]
async fn the_rest_of_a_sentence_waits_for_no_small_model() {
    let s = stage(mail(), &["until window \"Never\"", "done \"Skipped\""]);
    say(&s, TAKE, "Skip");
    s.until("the wait", |s| s.told().len() == 1).await;
    s.wait(300).await;
    say(&s, TAKE + 1, "the long ad for me that is in the video");
    s.over().await;
    assert_eq!(s.told().len(), 2, "{:?}", s.told());
    assert!(s.told()[1].contains("the long ad for me") && !s.told()[1].contains("is working on"), "{}", s.told()[1]);
}

/// The owner's own test: the text was typed, he said no more, and the model was asked eight times for nothing.
#[tokio::test(start_paused = true)]
async fn a_skip_with_nothing_left_to_do_ends_it() {
    let s = stage(mail(), &["until window \"Never\"", "set \"Subject\" \"Lunch on Friday\"\nsay \"Typed. Go on.\"", "skip", "skip", "skip", "skip"]);
    say(&s, TAKE, "Write a subject about lunch");
    s.until("the wait", |s| s.told().len() == 1).await;
    s.wait(300).await;
    say(&s, TAKE + 1, "on Friday please in the subject field");
    s.until("the text", |s| s.told().len() == 3).await;
    s.wait(5000).await;
    assert_eq!(s.told().len(), 3, "{:?}", s.told());
    assert!(!s.face.has("TROUBLE"), "{:#?}", s.face.log());
}

#[tokio::test(start_paused = true)]
async fn half_a_sentence_after_an_answer_begins_nothing() {
    let s = stage(mail(), &["say \"It is on Friday.\"", "skip"]);
    say(&s, TAKE, "when is the lunch with Maya");
    s.over().await;
    s.wait(3000).await;
    s.heard(Heard::Began { take: TAKE + 1, at: s.at() });
    s.heard(Heard::Words { take: TAKE + 1, text: "hmm okay so anyway".into(), calm: true, at: s.at() });
    s.wait(1500).await;
    assert_eq!(s.told().len(), 1, "{:?}", s.told());
    s.heard(Heard::Final { take: TAKE + 1, text: "Hmm okay so anyway, what were you saying about Neha?".into(), by: By::Call, at: s.at() });
    s.until("the quiet end", |s| s.face.has("not for us")).await;
    assert!(s.told()[1].contains("HEARD: Hmm okay"), "{}", s.told()[1]);
}
