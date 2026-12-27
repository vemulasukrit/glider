//! Who was spoken to? Written sentences go through the code, and what it cannot tell to the small model.
//! `cargo run -p glider-brain --example whom -- FILE [--show] [--live]`. `--live` uses a little of the plan.

use std::sync::Arc;
use std::time::Instant;

use glider_brain::meant::{Around, Meant, State, meant};
use glider_brain::mind::Lane;
use glider_brain::whom::{Judge, Moment};
use glider_core::Effort;

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (live, show) = (args.iter().any(|a| a == "--live"), args.iter().any(|a| a == "--show"));
    // People were talking to each other just before. Then an order is the hardest to tell.
    let company = args.iter().any(|a| a == "--company");
    let text = std::fs::read_to_string(&args[0]).expect("a file");
    let lines: Vec<Vec<String>> = text.lines().map(|l| l.splitn(4, " | ").map(|p| p.trim().to_string()).collect()).filter(|p: &Vec<String>| p.len() == 4).collect();
    let door: glider_brain::OpenChat = Arc::new(|setup| glider_link::agents::chat(setup));
    let lane = Lane { model: "claude-sonnet-5-6".into(), effort: Effort::Low, fast: false };
    let mut work = tokio::task::JoinSet::new();
    const HANDS: usize = 4;
    for hand in 0..HANDS {
        let mine: Vec<Vec<String>> = lines.iter().skip(hand).step_by(HANDS).cloned().collect();
        let (door, lane) = (door.clone(), lane.clone());
        work.spawn(async move {
            let mut judge = live.then(|| Judge::open(&door, &lane)).flatten();
            tokio::time::sleep(std::time::Duration::from_secs(if live { 6 } else { 0 })).await;
            let mut out = Vec::new();
            for l in mine {
                let (state, about) = match l[0].as_str() {
                    "idle" => (State::Idle, String::new()),
                    "answered" => (State::Answered, format!("has just done, 5 s ago: {}", l[2])),
                    _ => (State::Working, format!("is working on: {}", l[2])),
                };
                let by_code = meant(&l[3], &Around { state, about: if state == State::Idle { "" } else { &l[2] }, before: &[] });
                let (mut is, mut ms) = (match by_code { Meant::Clear => Some(true), Meant::Others => Some(false), _ => None }, None);
                if is.is_none() && live {
                    if judge.as_ref().is_some_and(Judge::is_long) {
                        judge = Judge::open(&door, &lane);
                    }
                    if let Some(judge) = &judge {
                        let began = Instant::now();
                        let before = if company { vec![("bro did you finish the assignment".to_string(), Some(false), 24.0), ("yeah I will send it tonight".to_string(), Some(false), 15.0)] } else { Vec::new() };
                        is = judge.ask(Moment { glider: about, before, ..Moment::default() }, l[3].clone()).await;
                        ms = Some(began.elapsed().as_millis());
                    }
                }
                out.push((l, by_code, is, ms));
            }
            out
        });
    }
    let all: Vec<_> = work.join_all().await.into_iter().flatten().collect();
    let count = |want: &str, is: Option<bool>| all.iter().filter(|(l, _, i, _)| l[1] == want && *i == is).count();
    for want in ["me", "other", "either"] {
        println!("{want}: for Glider {}, for others {}, open {}", count(want, Some(true)), count(want, Some(false)), count(want, None));
    }
    let code_wrong = |want: &str, m: Meant| all.iter().filter(|(l, c, _, _)| l[1] == want && *c == m).count();
    println!("wrong by code alone: talk taken as an order {}, an order dropped {}", code_wrong("other", Meant::Clear), code_wrong("me", Meant::Others));
    let mut times: Vec<u128> = all.iter().filter_map(|(_, _, _, ms)| *ms).collect();
    times.sort_unstable();
    if !times.is_empty() {
        println!("asked {} times: half within {} ms, nine of ten within {} ms", times.len(), times[times.len() / 2], times[times.len() * 9 / 10]);
    }
    if show {
        for (l, code, is, _) in &all {
            if (l[1] == "me" && *is != Some(true)) || (l[1] == "other" && *is != Some(false)) {
                println!("  {} wanted {}, is {is:?} (code {code:?}): {}  [{}]", l[0], l[1], l[3], l[2]);
            }
        }
    }
}
