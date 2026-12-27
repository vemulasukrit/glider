//! What a microphone in a room hears. Does the brain act, keep listening, let it pass, or hand the
//! words to the model as not sure?

use std::collections::VecDeque;

use glider_core::By;
use serde_json::Value;

use super::super::desk::{field, window};
use super::super::item;
use super::room::{Next, Player, Room};
use super::{Mark, sit, texts};

/// Plays what goes on before the line, and then only listens.
struct Listener {
    before: VecDeque<String>,
    /// It is busy with its first answer until this moment.
    busy_until: f64,
    ends: bool,
}

impl Player for Listener {
    fn turn(&mut self, _: &str, _: f64) {
        self.ends = false;
    }
    fn next(&mut self, now: f64) -> Next {
        if self.ends {
            return Next::End;
        }
        if let Some(line) = self.before.pop_front() {
            self.ends = self.before.is_empty() && self.busy_until == 0.0;
            return Next::Write(line);
        }
        if now < self.busy_until {
            return Next::At(self.busy_until);
        }
        self.ends = true;
        // One small step, so that its next message brings whatever was said meanwhile.
        Next::Write(if std::mem::take(&mut self.busy_until) > 0.0 { "scroll down 1".into() } else { "skip".into() })
    }
}

/// When the line has been said.
const LINE: f64 = 20.0;

async fn run(case: Value) -> Mark {
    let (state, about, text) = (case["glider"].as_str().unwrap(), case["about"].as_str().unwrap_or("this"), case["line"].as_str().unwrap());
    let quote = |t: &str| serde_json::to_string(t).unwrap();
    let (before, busy_until) = match state {
        "answered" => (vec!["say \"There it is.\"".to_string(), "done \"It is there\"".into()], 0.0),
        "working" | "dictation" => (Vec::new(), LINE + 3.0),
        "asking" => (vec![format!("ask {}", quote(about))], 0.0),
        "teaching" => (vec!["until user \"Crop\"".to_string()], 0.0),
        _ => (Vec::new(), 0.0),
    };
    let scene = window("chrome", "A page", vec![field(1, "Search", ""), item(2, glider_core::Kind::Button, "Crop"), item(3, glider_core::Kind::Button, "Next"), item(4, glider_core::Kind::Text, "Some text")]);
    let room = Room::new(scene, Listener { before: before.into(), busy_until, ends: false });
    if state != "idle" {
        room.sleep_until(LINE - 6.0).await;
        room.typed(&if state == "dictation" { "take dictation".to_string() } else { format!("please do this: {about}") });
    }
    let earlier = case["heard_before"].as_array().cloned().unwrap_or_default();
    for (n, e) in earlier.iter().enumerate() {
        room.sleep_until(LINE - 4.0 + 2.0 * n as f64 / earlier.len() as f64).await;
        room.speak(e["who"].as_str().unwrap(), e["text"].as_str().unwrap());
    }
    room.sleep_until(LINE - 0.6).await;
    let (log, letters) = (room.log().len(), room.letters().len());
    if case["who"] == "speakers" {
        room.loudspeaker();
    } else {
        let take = room.begin();
        room.sleep_until(LINE).await;
        room.finish(take, text, By::Call);
    }
    room.sleep_until(LINE + 5.0).await;
    judge(&case, &room, text, log, letters)
}

fn judge(case: &Value, room: &Room, text: &str, log: usize, letters: usize) -> Mark {
    let told: Vec<String> = room.letters()[letters..].iter().filter(|l| l.contains(text)).cloned().collect();
    let log = &room.log()[log..];
    // The step that the pretend model does meanwhile is no reaction.
    let is_own = |l: &String| !(l.starts_with('[') || l.starts_with("pointer") || l.contains("scroll 1 0") || *l == "silent" || *l == "not for us");
    let reacts = log.iter().any(|l| is_own(l) && !l.starts_with("DONE")) || log.iter().any(|l| l == "[Idle]" || l.contains("Stopped") || l.starts_with("hurry"));
    let is_unsure = told.iter().any(|l| l.contains("HEARD"));
    let got = if is_unsure { "undecided" } else if !told.is_empty() || (reacts && case["glider"] != "idle") || log.iter().any(is_own) { "act" } else if room.log().iter().any(|l| l.contains("listening")) { "wait" } else { "ignore" };
    let right = case["right"].as_str().unwrap();
    let mut fine = texts(&case["either"]);
    fine.push(right.into());
    let count = match (right, got) {
        ("act", "act") => "command taken by the brain",
        ("act", "undecided") => "command left to the model",
        ("act", _) => "command lost",
        ("ignore", "act") => "background talk taken as an order",
        ("ignore", "undecided") => "background talk left to the model",
        ("ignore", _) => "background talk passed over",
        (_, "act") => "half a sentence taken as whole",
        (_, "undecided") => "half a sentence left to the model",
        _ => "half a sentence waited for",
    };
    let mark = Mark::new([count]);
    if fine.iter().any(|f| f == got) || (right == "wait" && got == "ignore") {
        return mark;
    }
    let before: Vec<String> = case["heard_before"].as_array().into_iter().flatten().map(|e| format!("({}: {}) ", e["who"].as_str().unwrap_or(""), e["text"].as_str().unwrap_or(""))).collect();
    mark.story(format!("[{count}] {} {} | {}{text} | {}", case["glider"], case["about"], before.concat(), room.end(3)))
}

#[test]
fn only_what_is_meant_for_glider_counts() {
    let score = sit("lines", run);
    let _ = score;
}
