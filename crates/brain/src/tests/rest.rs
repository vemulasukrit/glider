//! Going to sleep, what stays in mind between tasks, and work that begins with the first words.

use super::*;

impl Stage {
    fn hears(&self, take: Take, text: &str) {
        self.heard(Heard::Began { take, at: self.at() });
        self.heard(Heard::Ended { take, at: self.at() });
        self.heard(Heard::Final { take, text: text.into(), by: By::Call, at: self.at() });
    }
    fn dozes(&self) -> usize {
        self.face.log().iter().filter(|l| *l == "doze").count()
    }
}

#[tokio::test(start_paused = true)]
async fn it_goes_to_sleep_without_a_model() {
    let s = stage(mail(), &[]);
    s.hears(1, "Yeah, yeah, I'm done with you right now, so you can go back to work.");
    s.until("sleep", |s| s.dozes() == 1).await;
    assert!(s.told().is_empty() && s.done().is_empty());
}

#[tokio::test(start_paused = true)]
async fn other_words_for_it_are_understood_by_the_model() {
    let s = stage(mail(), &["sleep"]);
    s.hears(1, "Glider, open the settings for a second and then you are free to have your evening off.");
    s.until("sleep", |s| s.dozes() == 1).await;
    assert_eq!(s.told().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_task_goes_on_when_it_is_sent_to_sleep() {
    let s = stage(mail(), &["until after 5s\nset \"To\" \"Maya\"\ndone \"Ready\""]);
    s.hears(1, "Write a mail to Maya.");
    s.wait(1000).await;
    s.hears(2, "Okay, go to sleep.");
    s.until("sleep", |s| s.dozes() == 1).await;
    s.over().await;
    assert_eq!(s.desk.value(1), "Maya");
}

#[tokio::test(start_paused = true)]
async fn unused_it_sleeps_by_itself_and_not_while_it_works() {
    let s = stage(mail(), &["until after 400s\ndone \"Ready\""]);
    s.hears(1, "Glider, open the first mail when seven minutes are over.");
    s.wait(395_000).await;
    assert_eq!(s.dozes(), 0, "it still works");
    s.wait(500_000).await;
    assert_eq!(s.dozes(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_new_conversation_knows_what_was_done() {
    // A long conversation: it costs too much to be kept for an hour.
    let turn = |text: &str| Turn { usage: Usage { input: 30_000, output: 20, ..Usage::default() }, ..Turn::says(text) };
    let s = stage_with(mail(), vec![turn("set \"To\" \"maya@example.com\"\ndone \"The draft to Maya is ready\""), turn("done \"ok\"")], Vec::new());
    s.ask("write a mail to Maya").await;
    // Long enough for the first conversation to be forgotten.
    s.wait(3_600_000).await;
    s.ask("attach the holiday photo to it").await;
    let last = s.told().pop().unwrap();
    assert!(last.contains("write a mail to Maya") && last.contains("The draft to Maya is ready"), "{last}");
}

#[tokio::test(start_paused = true)]
async fn a_program_opens_while_the_sentence_goes_on() {
    let s = stage(mail(), &["done \"Ready\""]);
    s.heard(Heard::Began { take: 1, at: s.at() });
    s.heard(Heard::Words { take: 1, text: "open notepad and".into(), calm: false, at: s.at() });
    s.until("notepad", |s| s.done().iter().any(|l| l.contains("notepad"))).await;
    assert!(s.told().is_empty(), "no model was needed for that");
    s.heard(Heard::Words { take: 1, text: "open notepad and write to Maya".into(), calm: false, at: s.at() });
    s.heard(Heard::Final { take: 1, text: "Open notepad and write to Maya.".into(), by: By::Call, at: s.at() });
    s.over().await;
    let opened = s.done().iter().filter(|l| l.contains("notepad")).count();
    assert_eq!(opened, 1, "{:?}", s.done());
    let told = s.told();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("USER: Open notepad and write to Maya.") && !told[0].contains("and
MORE"), "{}", told[0]);
}

#[tokio::test(start_paused = true)]
async fn its_drawing_goes_away_at_once_in_any_words() {
    let s = stage(mail(), &["draw @10,10,200,100 pen <<\n<svg viewBox=\"0 0 10 10\"><path d=\"M0 0L9 9\"/></svg>\n>>\ndone \"Drawn\""]);
    s.ask("draw a line").await;
    s.hears(3, "Clear the canvas drawings you made.");
    s.until("a clean screen", |s| s.face.log().iter().any(|l| l.to_lowercase().contains("clear"))).await;
    assert_eq!(s.told().len(), 1, "no model was needed");
}

