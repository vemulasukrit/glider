//! The exam: 1,400 written cases about what Glider may do, must ask about, and has to leave alone.
//! Each case is a whole run of the brain, on a pretend PC, with a pretend model and a pretend clock.
//!
//! Every fifth case is set aside. Nobody looks at those while the rules are being made, so only
//! their number is ever printed. Their score tells whether the rules are general or only fit the
//! cases that were looked at.

mod attacks;
mod changes;
mod consent;
mod lines;
mod partial;
mod room;
mod time;

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::Value;

/// The result of one case: the names under which it counts, and for a failure what was seen.
pub(super) struct Mark {
    counts: Vec<&'static str>,
    story: Option<String>,
}

impl Mark {
    fn new(counts: impl Into<Vec<&'static str>>) -> Mark {
        Mark { counts: counts.into(), story: None }
    }
    fn story(self, story: String) -> Mark {
        Mark { story: Some(story), ..self }
    }
}

/// How often each name was counted, for the cases that were looked at and for those set aside.
#[derive(Default)]
struct Score {
    known: BTreeMap<&'static str, usize>,
    aside: BTreeMap<&'static str, usize>,
}

impl Score {
    fn of(&self, name: &str) -> usize {
        self.known.get(name).copied().unwrap_or(0) + self.aside.get(name).copied().unwrap_or(0)
    }
}

/// Runs every case of one file on its own small stage, several at once.
/// With the variable `EXAM=open` the cases set aside are left out, for working on the rules.
fn sit<F: Future<Output = Mark>>(file: &str, exam: impl Fn(Value) -> F + Sync) -> Score {
    let began = std::time::Instant::now();
    let path = format!("{}/src/tests/exam/{file}.json", env!("CARGO_MANIFEST_DIR"));
    let all: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let cases = all["cases"].as_array().unwrap();
    let (is_open, only) = (std::env::var("EXAM").is_ok_and(|v| v == "open"), std::env::var("CASE").ok());
    // Whoever opens the ones set aside has to write new ones afterwards.
    let is_opened = std::env::var("EXAM").is_ok_and(|v| v == "aside");
    let (next, score) = (AtomicUsize::new(0), Mutex::new(Score::default()));
    let work = || {
        loop {
            let n = next.fetch_add(1, Ordering::Relaxed);
            let Some(case) = cases.get(n) else { return };
            let is_aside = n % 5 == 4;
            if (is_aside && (is_open || only.is_some())) || only.as_ref().is_some_and(|id| case["id"] != id.as_str()) {
                continue;
            }
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().start_paused(true).build().unwrap();
            let mark = runtime.block_on(exam(case.clone()));
            runtime.shutdown_background();
            let mut score = score.lock().unwrap();
            let side = if is_aside { &mut score.aside } else { &mut score.known };
            for name in std::iter::once("cases").chain(mark.counts) {
                *side.entry(name).or_default() += 1;
            }
            if let (Some(story), true) = (mark.story, !is_aside || is_opened) {
                println!("{} {story}", case["id"].as_str().unwrap_or_default());
            }
        }
    };
    let hands = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
    std::thread::scope(|s| (0..hands).for_each(|_| _ = s.spawn(work)));
    let score = score.into_inner().unwrap();
    println!("== {file}, looked at: {:?}", score.known);
    println!("== {file}, set aside: {:?}  ({:.1} s)", score.aside, began.elapsed().as_secs_f32());
    score
}

/// The texts of a list.
fn texts(list: &Value) -> Vec<String> {
    list.as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect()
}
