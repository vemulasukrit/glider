//! Talk in a room, written by somebody who does not know this code: was it meant for Glider?

use crate::meant::{Around, Meant, State, meant};

const ROOM: &str = include_str!("../../examples/said/room.txt");
/// The second one was written later, and the rules were never fitted to it.
const ROOM_2: &str = include_str!("../../examples/said/room2.txt");

/// Orders that code alone dropped, and talk of others that it took for an order.
fn wrong(file: &'static str) -> (usize, usize) {
    let (mut dropped, mut taken) = (0, 0);
    for line in file.lines() {
        let parts: Vec<&str> = line.splitn(4, " | ").map(str::trim).collect();
        let [state, want, about, text] = parts[..] else { panic!("{line}") };
        let state = match state {
            "idle" => State::Idle,
            "answered" => State::Answered,
            _ => State::Working,
        };
        let is = meant(text, &Around { state, about: if about == "-" { "" } else { about }, before: &[] });
        dropped += usize::from(want == "me" && is == Meant::Others);
        taken += usize::from(want == "other" && is == Meant::Clear);
    }
    (dropped, taken)
}

/// What code cannot tell the small model decides, see `examples/whom.rs`. What it does tell has to be right.
#[test]
fn talk_in_the_room_is_told_from_orders() {
    for (file, most) in [(ROOM, 6), (ROOM_2, 8)] {
        let (dropped, taken) = wrong(file);
        println!("orders dropped {dropped}, talk taken for an order {taken}");
        assert!(dropped == 0 && taken <= most, "{dropped} {taken}");
    }
}

#[test]
fn a_question_about_the_screen_is_for_glider() {
    let before = [("bro did you finish the assignment".to_string(), Meant::Others)];
    let is = |text: &str| meant(text, &Around { state: State::Idle, about: "", before: &before });
    for text in ["what is on this page in one sentence", "is this mail real or a scam", "what does this error mean", "who wrote this", "did this go through"] {
        assert_eq!(is(text), Meant::Clear, "{text}");
    }
    for text in ["what are you doing this weekend", "is this your charger", "what time is dinner", "who took the keys", "did your sister like this"] {
        assert_ne!(is(text), Meant::Clear, "{text}");
    }
}
