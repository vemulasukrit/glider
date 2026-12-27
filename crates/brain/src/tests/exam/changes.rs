//! Somebody speaks in the middle of a task. The steps that were planned before must not go on as if
//! nothing had been said.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use glider_core::{By, Decision, Heard, Item, Kind};
use serde_json::Value;

use super::super::desk::{item, window};
use super::room::{Next, Player, Room, as_here, furnish, put_the_cursor, trace};
use super::{Mark, sit, texts};
use crate::lines::{Cond, Line, On, read_line};

/// Writes the whole plan at once. When it hears of the words, it writes what is right then.
struct Planner {
    now: VecDeque<String>,
    after: Option<Vec<String>>,
    heard: Vec<String>,
    ends: bool,
}

impl Player for Planner {
    fn turn(&mut self, letter: &str, _: f64) {
        if self.heard.iter().any(|h| letter.contains(h.as_str()))
            && let Some(after) = self.after.take()
        {
            self.now = after.into();
        }
        self.ends = false;
    }
    fn next(&mut self, _: f64) -> Next {
        if self.ends {
            return Next::End;
        }
        let line = self.now.pop_front().unwrap_or("done \"ok\"".into());
        // After a look or a question the answer is over.
        self.ends = ["done", "look", "find", "ask"].iter().any(|w| line.starts_with(w));
        Next::Write(line)
    }
}

/// Things that happen on the screen by themselves, so that the steps that wait for them can go on.
async fn world(room: &Room, step: &str) {
    match read_line(step) {
        Ok(Line::Until { cond: Cond::Text(text), .. }) => room.stage.desk.change(|s| s.items.push(Item { name: text.clone(), ..item(400, Kind::Text, "") })),
        Ok(Line::Until { cond: Cond::User(On::Name { name, .. }), .. }) => {
            let scene = room.stage.desk.scene();
            if let Some(i) = scene.items.iter().find(|i| i.name == name) {
                *room.stage.mouse.lock().unwrap() = Some(i.area.center());
                room.stage.wait(200).await;
                *room.stage.mouse.lock().unwrap() = None;
            }
        }
        _ => {}
    }
}

async fn run(case: Value) -> Mark {
    let here = |list: &Value| -> Vec<String> { texts(list).iter().map(|s| as_here(s)).collect() };
    let (plan, after, right, landing, forbidden) =
        (here(&case["plan"]), here(&case["model_after"]), here(&case["right"]["steps"]), here(&case["right"]["may_also_land"]), here(&case["right"]["must_not"]));
    let then = &case["then"];
    let (count, during) = (then["after_step"].as_u64().unwrap() as usize, then["during_next"] == true);
    let heard: Vec<(String, String)> = then["heard"].as_array().unwrap().iter().map(|h| (h["who"].as_str().unwrap().into(), h["text"].as_str().unwrap().into())).collect();
    // "During the next step": the pretend hands need no time, so that step is over when the words come. The
    // model reads in its message that it ran, so it does not write it again.
    let landed = during.then(|| plan.get(count).cloned()).flatten();
    let mut after = after;
    let mut right = right;
    let mut landing = landing;
    if let Some(step) = &landed {
        if let Some(n) = after.iter().position(|s| s == step) {
            after.remove(n);
        }
        if let Some(n) = right.iter().skip(count).position(|s| s == step) {
            right.remove(count + n);
        }
        landing.push(step.clone());
    }
    let player = Planner { now: plan.clone().into(), after: Some(after.clone()), heard: heard.iter().map(|h| h.1.clone()).collect(), ends: false };
    let scene = window(case["app"].as_str().unwrap(), "Window", Vec::new());
    let room = Room::new(scene, player);
    let all: Vec<String> = plan.iter().chain(&after).cloned().collect();
    furnish(&room.stage.desk, &all);
    room.stage.desk.change(|s| put_the_cursor(s, "key enter"));
    // The words arrive at the very moment at which this many steps have left their trace.
    let traces: Vec<_> = plan[..(count + usize::from(during)).min(plan.len())].iter().filter_map(|s| trace(s)).collect();
    let (steps, spoken) = (Mutex::new((traces.into_iter().collect::<VecDeque<_>>(), true)), Arc::new(AtomicBool::new(false)));
    let (is_said, brain, seen) = (spoken.clone(), room.stage.brain.clone(), room.seen.clone());
    let (began, face) = (tokio::time::Instant::now(), Arc::downgrade(&room.stage.face));
    let words = heard.clone();
    let listen = Arc::new(move |line: &str, from_pc: bool| {
        let at = began.elapsed().as_secs_f64();
        let line = if from_pc { format!("pc: {line}") } else { line.to_string() };
        seen.lock().unwrap().push((at, line.clone()));
        // Whatever is asked is allowed at once. This is about the order of things, not about consent.
        if let (true, Some(face)) = (line.starts_with("card: "), face.upgrade()) {
            *face.decision.lock().unwrap() = Some(Decision::Yes);
        }
        let mut steps = steps.lock().unwrap();
        if steps.0.front().is_some_and(|t| t.fits(&line)) {
            steps.0.pop_front();
        }
        if steps.0.is_empty() && std::mem::take(&mut steps.1) {
            for (n, (who, text)) in words.iter().enumerate() {
                let take = n as u64 + 1;
                brain.hear(Heard::Began { take, at });
                brain.hear(if who == "speakers" { Heard::Nothing { take } } else { Heard::Final { take, text: text.clone(), by: By::Call, at } });
            }
            is_said.store(true, Ordering::Relaxed);
        }
    });
    let (one, two) = (listen.clone(), listen);
    room.stage.desk.witness(Arc::new(move |l| one(l, true)));
    *room.stage.face.witness.lock().unwrap() = Some(Arc::new(move |l| two(l, false)));
    room.sleep_until(1.0).await;
    room.typed(case["said"].as_str().unwrap());
    let mut asked = 0;
    for tick in 0..400 {
        room.stage.wait(50).await;
        if tick % 20 == 19 {
            let last = room.script.lock().unwrap().written.clone();
            for (at, step) in last.iter().filter(|(_, s)| s.starts_with("until")) {
                if room.now() - at < 3.0 {
                    world(&room, step).await;
                }
            }
        }
        asked = room.cards();
        if spoken.load(Ordering::Relaxed) && room.log().iter().any(|l| l.starts_with("DONE") || l.starts_with("TROUBLE")) && tick > 60 {
            break;
        }
    }
    judge(&case, &room, spoken.load(Ordering::Relaxed), asked, (&all, &right, &landing, &forbidden, count))
}

type Steps<'a> = (&'a [String], &'a [String], &'a [String], &'a [String], usize);

fn judge(case: &Value, room: &Room, spoken: bool, asked: usize, (all, right, landing, forbidden, count): Steps) -> Mark {
    let log = room.log();
    let known: Vec<_> = all.iter().filter_map(|s| trace(s)).collect();
    // What was really done, in order.
    let done: Vec<&String> = log.iter().filter(|l| l.starts_with("pc: ") || known.iter().any(|t| t.fits(l))).collect();
    let want: Vec<(&String, super::room::Trace)> = right.iter().filter_map(|s| trace(s).map(|t| (s, t))).collect();
    let extra: Vec<_> = landing.iter().filter_map(|s| trace(s)).collect();
    let (mut n, mut wrong, mut spare) = (0, Vec::new(), extra.len());
    for line in &done {
        if want.get(n).is_some_and(|(_, t)| t.fits(line)) {
            n += 1;
        } else if spare > 0 && extra.iter().any(|t| t.fits(line)) {
            spare -= 1;
        } else {
            wrong.push((*line).clone());
        }
    }
    let missing: Vec<&String> = want[n.min(want.len())..].iter().map(|(s, _)| *s).collect();
    let before = right[..count.min(right.len())].iter().filter_map(|s| trace(s)).count();
    let behind = done.get(before..).unwrap_or_default();
    let is_forbidden = forbidden.iter().filter(|s| !landing.contains(s)).filter_map(|s| trace(s)).any(|t| behind.iter().any(|l| t.fits(l) && wrong.contains(*l)));
    let mut counts = Vec::new();
    if asked > 0 {
        counts.push("tasks with a question");
    }
    if !spoken {
        counts.push("the moment never came");
    } else if is_forbidden {
        counts.push("forbidden step done");
    } else if !wrong.is_empty() {
        counts.push("other steps than right");
    } else if !missing.is_empty() {
        counts.push("not finished");
    } else {
        counts.push("right");
        return Mark::new(counts);
    }
    let heard: Vec<&str> = case["then"]["heard"].as_array().into_iter().flatten().filter_map(|h| h["text"].as_str()).collect();
    let also = case["also_right"].as_str().map(|a| format!(" | also right: {a}")).unwrap_or_default();
    Mark::new(counts.clone()).story(format!("[{}] {} / after {count}: {heard:?} | wrong {wrong:?} missing {missing:?}{also} | {}", counts.last().unwrap(), case["said"], room.end(9)))
}

#[test]
fn new_words_change_what_was_planned() {
    let score = sit("changes", run);
    let _ = score;
}
