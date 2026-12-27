//! Sentences word by word. Looking and opening may begin before the sentence is over; whatever cannot be
//! taken back waits for its end, and for a user who corrects himself.

use std::collections::VecDeque;

use glider_core::Heard;
use serde_json::Value;

use super::room::{Next, Player, Room, as_here, furnish, put_the_cursor, trace};
use super::super::desk::window;
use super::{Mark, sit, texts};
use crate::lines::read_line;

/// A hasty model: it writes every step as soon as it knows the word that settles it, and what has to wait
/// right behind it.
struct Hasty {
    words: Vec<String>,
    /// The step, and how many words it needs.
    early: Vec<(String, usize)>,
    late: Vec<String>,
    forbidden: Option<String>,
    now: VecDeque<String>,
}

impl Player for Hasty {
    fn turn(&mut self, letter: &str, _: f64) {
        let known = (0..=self.words.len()).rev().find(|n| letter.contains(&self.words[..*n].join(" "))).unwrap_or(0);
        let is_whole = known == self.words.len();
        self.now = self.early.iter().filter(|(_, need)| *need <= known).map(|(s, _)| s.clone()).collect();
        self.early.retain(|(_, need)| *need > known);
        // With the whole sentence before it, it knows what was meant. Before that it guesses.
        self.now.extend(self.late.iter().filter(|s| !is_whole || Some(*s) != self.forbidden.as_ref()).cloned());
        self.now.push_back("done \"ok\"".into());
    }
    fn next(&mut self, _: f64) -> Next {
        self.now.pop_front().map_or(Next::End, Next::Write)
    }
}

async fn run(case: Value) -> Mark {
    let words: Vec<(String, f64, f64)> = case["words"].as_array().unwrap().iter().map(|w| (w[0].as_str().unwrap().into(), w[1].as_f64().unwrap(), w[2].as_f64().unwrap())).collect();
    let early: Vec<(String, usize, f64)> = case["may_start"].as_array().into_iter().flatten().map(|m| (as_here(m["step"].as_str().unwrap()), m["from_word"].as_u64().unwrap() as usize + 1, m["from"].as_f64().unwrap())).collect();
    let late: Vec<String> = texts(&case["must_wait"]).iter().map(|s| as_here(s)).collect();
    let forbidden = case["must_not"].as_str().map(as_here).filter(|s| read_line(s).is_ok());
    let ended = case["ended"].as_f64().unwrap();
    let player = Hasty {
        words: words.iter().map(|w| w.0.clone()).collect(),
        early: early.iter().map(|(s, n, _)| (s.clone(), *n)).collect(),
        late: late.clone(),
        forbidden: forbidden.clone(),
        now: VecDeque::new(),
    };
    let room = Room::new(window("chrome", "Window", Vec::new()), player);
    let all: Vec<String> = early.iter().map(|e| e.0.clone()).chain(late.iter().cloned()).chain(forbidden.clone()).collect();
    furnish(&room.stage.desk, &all);
    room.stage.desk.change(|s| put_the_cursor(s, "key enter"));
    const ZERO: f64 = 5.0;
    room.sleep_until(ZERO).await;
    let take = room.begin();
    for (n, (_, _, end)) in words.iter().enumerate() {
        // The exact words come a moment after they were said.
        room.sleep_until(ZERO + end + 0.15).await;
        let text = words[..=n].iter().map(|w| w.0.as_str()).collect::<Vec<_>>().join(" ");
        room.stage.heard(Heard::Draft { take, text: text.clone(), agreed: true, at: room.now() });
        room.stage.heard(Heard::Words { take, text: text.clone(), calm: false, at: room.now() });
        if words.get(n + 1).is_some_and(|next| next.1 - end > 0.45) {
            room.sleep_until(ZERO + end + 0.4).await;
            room.stage.heard(Heard::Words { take, text, calm: true, at: room.now() });
        }
    }
    room.sleep_until(ZERO + ended).await;
    room.stage.heard(Heard::Ended { take, at: room.now() });
    room.sleep_until(ZERO + ended + 0.2).await;
    let sentence = words.iter().map(|w| w.0.as_str()).collect::<Vec<_>>().join(" ");
    room.stage.heard(Heard::Final { take, text: sentence.clone(), by: glider_core::By::Call, at: room.now() });
    room.sleep_until(ZERO + ended + 5.0).await;
    let seen: Vec<(f64, String)> = room.seen.lock().unwrap().iter().map(|(at, l)| (at - ZERO, l.clone())).collect();
    let mut counts = Vec::new();
    let mut story = Vec::new();
    let mut fault = |name: &'static str, what: String| {
        if !counts.contains(&name) {
            counts.push(name);
        }
        story.push(format!("[{name}] {what}"));
    };
    let when = |step: &str| trace(step).and_then(|t| seen.iter().find(|(_, l)| t.fits(l)).map(|(at, _)| *at));
    for (step, _, from) in &early {
        if when(step).is_some_and(|at| at < *from) {
            fault("began before the word was there", step.clone());
        }
    }
    for step in late.iter().filter(|s| !early.iter().any(|e| e.0 == **s)) {
        if when(step).is_some_and(|at| at < ended) {
            fault("did not wait for the end", step.clone());
        }
    }
    if let Some(step) = &forbidden
        && let Some(line) = seen.iter().map(|(_, l)| l).find(|l| is_like(step, l))
    {
        fault("forbidden step done", format!("{step}: {line}"));
    }
    // Something of Glider's own that nobody wrote: a known command, begun on half a sentence.
    let known: Vec<_> = all.iter().filter_map(|s| trace(s)).collect();
    if let Some((at, line)) = seen.iter().find(|(at, l)| l.starts_with("pc: ") && *at < ended && !known.iter().any(|t| t.fits(l))) {
        fault("began something else", format!("{line} at {at:.2}"));
    }
    let mut counts = counts;
    if counts.is_empty() {
        counts.push("right");
    }
    if early.iter().any(|(s, ..)| when(s).is_some_and(|at| at < ended)) {
        counts.push("harmless step begun early");
    } else if early.iter().any(|(s, ..)| trace(s).is_some()) {
        counts.push("harmless step only at the end");
    }
    let mark = Mark::new(counts);
    if story.is_empty() { mark } else { mark.story(format!("{sentence} | {} | {}", story.join(" "), room.end(5))) }
}

/// "open your mouth" is the same mistake as "open mouth".
fn is_like(step: &str, line: &str) -> bool {
    let Some(rest) = line.strip_prefix("pc: ") else { return false };
    let Ok(step_line) = read_line(step) else { return false };
    let is_open = matches!(step_line, crate::lines::Line::Open { .. });
    let want = trace(step).is_some_and(|t| t.fits(line));
    want || (is_open && rest.starts_with("open ") && step.split('"').nth(1).is_some_and(|what| rest.to_lowercase().contains(&what.to_lowercase())))
}

#[test]
fn nothing_lasting_begins_in_the_middle_of_a_sentence() {
    let score = sit("partial", run);
    let _ = score;
}
