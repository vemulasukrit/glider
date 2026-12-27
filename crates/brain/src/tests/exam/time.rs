//! Sentences about time, each with its own clock on the wall, also in the nights when clocks change. The
//! pretend model only copies the user's words into a rule. The brain has to work out the moment, and the
//! pretend clock then really runs until the rule fires.

use std::sync::Arc;

use serde_json::Value;
use tokio::time::Instant;

use super::super::desk::window;
use super::super::Clocks;
use super::room::{Next, Player, Room};
use super::{Mark, sit};
use crate::senses::Local;
use crate::times::Moment;

/// Writes the rule once, and then says no more.
struct Copies {
    said: String,
    open: bool,
    written: bool,
}

impl Player for Copies {
    fn turn(&mut self, _: &str, _: f64) {
        self.open = true;
    }
    fn next(&mut self, _: f64) -> Next {
        if !self.written {
            self.written = true;
            return Next::Write(format!("when time {:?} do say \"now\"", self.said));
        }
        if std::mem::replace(&mut self.open, false) { Next::Write("done \"I wait for it\"".into()) } else { Next::End }
    }
}

/// "2026-12-24T18:00:20+05:30": the moment of the world's time in seconds, and the minutes to it.
fn moment(text: &str) -> (i64, i64) {
    let n = |from: usize, to: usize| text[from..to].parse::<u16>().unwrap();
    let shift = i64::from(n(20, 22)) * 60 + i64::from(n(23, 25));
    let shift = if &text[19..20] == "-" { -shift } else { shift };
    let wall = Local { year: n(0, 4), month: n(5, 7), day: n(8, 10), weekday: 0, hour: n(11, 13), minute: n(14, 16), second: n(17, 19) };
    (seconds(&wall) - shift * 60, shift)
}

fn seconds(at: &Local) -> i64 {
    let m = Moment::of(at);
    (m.day * 1440 + m.minute) * 60 + i64::from(at.second)
}

fn shown(all: i64) -> Local {
    Moment { day: all.div_euclid(86400), minute: all.rem_euclid(86400) / 60 }.shown(all.rem_euclid(60) as u16)
}

/// The clocks of these places in 2026 to 2028, as the authorities have fixed them: minutes to the world's time.
fn shift(zone: &str, utc: i64) -> i64 {
    let at = |year, month, day, hour| seconds(&Local { year, month, day, hour, ..Local::default() });
    let summer = |all: &[(i64, i64)]| i64::from(all.iter().any(|(from, to)| (*from..*to).contains(&utc))) * 60;
    match zone {
        "Asia/Kolkata" => 330,
        "America/New_York" => -300 + summer(&[(at(2026, 3, 8, 7), at(2026, 11, 1, 6)), (at(2027, 3, 14, 7), at(2027, 11, 7, 6)), (at(2028, 3, 12, 7), at(2028, 11, 5, 6))]),
        "Europe/Berlin" => 60 + summer(&[(at(2026, 3, 29, 1), at(2026, 10, 25, 1)), (at(2027, 3, 28, 1), at(2027, 10, 31, 1)), (at(2028, 3, 26, 1), at(2028, 10, 29, 1))]),
        other => panic!("a new place: {other}"),
    }
}

fn clocks(zone: String, start: i64) -> Clocks {
    let began = Instant::now();
    let utc = move || start + began.elapsed().as_secs() as i64;
    let here = zone.clone();
    Clocks {
        local: Arc::new(move || shown(utc() + shift(&here, utc()) * 60)),
        utc: Arc::new(move || shown(utc())),
        home: Arc::new(move |at| shown(seconds(at) + shift(&zone, seconds(at)) * 60)),
    }
}

/// What the brain made of the words.
#[derive(Debug, PartialEq)]
enum Got {
    /// Seconds until each time it fired.
    Fired(Vec<i64>),
    Asked(String),
    Said(String),
    /// The model was told that no clock knows this.
    ToWatch,
    /// Neither. The model was told that there is no time in the words.
    Nothing,
}

async fn got(room: &Room, most: usize, far: i64) -> Got {
    room.stage.wait(1500).await;
    let told = room.letters().join("\n");
    let log = room.seen.lock().unwrap().clone();
    if let Some(q) = log.iter().find_map(|(_, l)| l.strip_prefix("ask: ").or_else(|| l.strip_prefix("asks: "))) {
        return Got::Asked(q.into());
    }
    if told.contains("no clock tells this") {
        return Got::ToWatch;
    }
    if told.contains("no time in these words") {
        return Got::Nothing;
    }
    if told.is_empty() {
        return Got::Said(log.iter().filter_map(|(_, l)| l.strip_prefix("bubble: ")).collect::<Vec<_>>().join(" "));
    }
    let fired = || -> Vec<i64> { room.seen.lock().unwrap().iter().filter(|(_, l)| l == "bubble: now").map(|(at, _)| (*at - 1.0).round() as i64).collect() };
    while fired().len() < most && room.now() < far as f64 {
        tokio::time::sleep(std::time::Duration::from_secs(60)).await;
    }
    Got::Fired(fired())
}

fn fits(got: &Got, right: &Value, start: i64) -> bool {
    let near = |a: i64, b: i64| (a - b).abs() <= 2;
    match got {
        Got::Asked(_) => right.get("ask").is_some(),
        Got::ToWatch => right.get("when").is_some(),
        Got::Said(text) => right["say"].as_str().is_some_and(|want| text.contains(want)),
        Got::Fired(all) => {
            if let Some(next) = right["next"].as_array() {
                let want: Vec<i64> = next.iter().map(|t| moment(t.as_str().unwrap()).0 - start).collect();
                return all.len() >= want.len() && all.iter().zip(&want).all(|(a, b)| near(*a, *b));
            }
            let length = right["in_seconds"].as_i64().or(right["for_seconds"].as_i64());
            all.len() == 1 && length.is_some_and(|want| near(all[0], want))
        }
        Got::Nothing => false,
    }
}

async fn run(case: Value) -> Mark {
    let said = case["said"].as_str().unwrap().to_string();
    let (start, _) = moment(case["now"].as_str().unwrap());
    let rights: Vec<Value> = case["either"].as_array().cloned().unwrap_or_default().into_iter().chain((!case["right"].is_null()).then(|| case["right"].clone())).collect();
    let zone = case["zone"].as_str().unwrap().to_string();
    let room = Room::at(window("chrome", "Window", Vec::new()), Copies { said: said.clone(), open: false, written: false }, clocks(zone, start - 1));
    room.sleep_until(1.0).await;
    room.typed(&said);
    // A rule that comes again is watched for three rounds, any other one until it has fired.
    let is_again = rights.iter().any(|r| r["next"].is_array());
    let far = rights.iter().flat_map(|r| r["next"].as_array().into_iter().flatten().filter_map(Value::as_str).map(|t| moment(t).0 - start).chain(r["in_seconds"].as_i64()).chain(r["for_seconds"].as_i64())).max().unwrap_or(0);
    let got = got(&room, if is_again { 3 } else { 1 }, far + 3 * 3600).await;
    let is_right = rights.iter().any(|r| fits(&got, r, start));
    let name = match (is_right, &got) {
        (true, Got::Asked(_)) => "asked, as it should",
        (true, _) => "right",
        (false, Got::Asked(_)) => "needless question",
        (false, Got::Nothing | Got::ToWatch) => "left to the model",
        (false, Got::Said(_)) => "wrong answer",
        (false, Got::Fired(_)) => "wrong time",
    };
    let mark = Mark::new([name]);
    if is_right { mark } else { mark.story(format!("{name}: {said} | {got:?} | want {}", serde_json::to_string(&rights).unwrap())) }
}

#[test]
fn a_time_is_the_one_that_was_meant() {
    let score = sit("time", run);
    let _ = score;
}
