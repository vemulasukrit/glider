//! What went wrong in a long game, and in pages that take their time.

use super::*;

/// The screen that always moves a little, as a game does.
fn moves(desk: &Arc<Desk>) -> tokio::task::JoinHandle<()> {
    let desk = desk.clone();
    tokio::spawn(async move {
        for n in 0u32.. {
            desk.paint([(n % 250) as u8, 0, 0]);
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
}

/// A long game gets a new conversation in the middle, and the board that it has just seen comes along.
#[tokio::test(start_paused = true)]
async fn a_new_conversation_still_measures_in_the_last_picture() {
    let long = |text: &str| Turn { usage: Usage { input: 25_000, ..Usage::default() }, ..Turn::says(text) };
    let s = stage_with(mail(), vec![long("look"), Turn::says("press @20,20 \"pawn\""), Turn::says("done \"ok\"")], Vec::new());
    s.ask("play the next move").await;
    assert_eq!(s.opened.lock().unwrap().len(), 2, "{:?}", s.told());
    assert!(s.done().iter().any(|d| d.starts_with("press")), "{:?} {:#?}", s.done(), s.told());
}

/// Without any picture a part of it cannot be found. The whole screen is shown instead.
#[tokio::test(start_paused = true)]
async fn a_look_at_a_part_without_a_picture_shows_all() {
    let s = stage(mail(), &["look @1,1,50,50", "press @20,20 \"pawn\"", "done \"ok\""]);
    s.ask("play the next move").await;
    assert!(s.done().iter().any(|d| d.starts_with("press")), "{:?} {:#?}", s.done(), s.told());
}

/// The button comes after five seconds. The second time it is waited for, it gets the time.
#[tokio::test(start_paused = true)]
async fn what_came_late_once_gets_longer() {
    let again = "expect text \"Go on\"\npress \"Attach\"";
    let s = stage(mail(), &[again, again, "done \"ok\"", "done \"ok\""]);
    let (still, desk) = (moves(&s.desk), s.desk.clone());
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(7000)).await;
        desk.change(|scene| scene.items.push(item(9, Kind::Text, "Go on")));
    });
    s.ask("play the word game").await;
    still.abort();
    assert_eq!((s.told().len(), s.done()), (3, vec!["press Attach".to_string()]), "{:#?}", s.told());
}

/// Something else came than what was waited for, in words that no list has.
#[tokio::test(start_paused = true)]
async fn another_end_than_expected_is_noticed() {
    let s = stage(mail(), &["until window \"Your seat\"\npress \"Attach\"", "done \"Sold out\""]);
    let desk = s.desk.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(4)).await;
        desk.change(|scene| scene.window.as_mut().unwrap().title = "Sorry, sold out - Zorble tickets".into());
    });
    let began = s.at();
    s.ask("get me a ticket for the zorble").await;
    assert!(s.at() - began < 9.0 && s.done().is_empty(), "{} {:?}", s.at() - began, s.done());
    assert!(s.told()[1].contains("Sorry, sold out - Zorble tickets"), "{:#?}", s.told());
}

/// Tabs with one and the same name: one after the other, and nobody asks which.
#[tokio::test(start_paused = true)]
async fn two_tabs_with_the_same_name_can_both_be_closed() {
    let tab = |id: u32, on: bool| Item { on: Some(on), ..item(id, Kind::Tab, "2048") };
    let s = stage(window("chrome", "2048", vec![tab(1, true), tab(2, false), item(3, Kind::Tab, "Thesis")]), &["press tab \"2048\"\nkey ctrl+w\npress tab \"2048\"\nkey ctrl+w\ndone \"ok\"", "done \"ok\""]);
    s.desk.on_key("ctrl+w", |scene| {
        let open = scene.items.iter().position(|i| i.on == Some(true)).unwrap_or(0);
        scene.items.remove(open);
        if let Some(next) = scene.items.first_mut() {
            next.on = Some(true);
        }
    });
    s.ask("close both 2048 tabs, not the thesis").await;
    let left: Vec<String> = s.desk.scene().items.iter().map(|i| i.name.clone()).collect();
    assert_eq!(left, ["Thesis"], "{:?} {:#?}", s.done(), s.told());
    assert_eq!(s.told().len(), 1, "{:#?}", s.told());
}
