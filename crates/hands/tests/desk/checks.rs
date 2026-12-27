//! Picks the checks to run and tells what came of them, the way `cargo test` does.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::process::ExitCode;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use glider_core::{Act, Blocked, Hands, Stop};

use crate::kit::start_hands;
use crate::stage::{self, Place};
use crate::{classic, pages, real, toolkits};

pub struct Check {
    pub name: &'static str,
    pub run: fn(),
    /// Why it only runs when asked for.
    pub ignored: Option<&'static str>,
    pub place: Place,
}

/// A list of checks with the names of their functions.
macro_rules! checks {
    ($place:expr, $ignored:expr, [$($name:ident),* $(,)?]) => {
        vec![$($crate::checks::Check { name: stringify!($name), run: $name, ignored: $ignored, place: $place }),*]
    };
}
pub(crate) use checks;

fn all() -> Vec<Check> {
    [classic::list(), pages::list(), toolkits::list(), real::list()].into_iter().flatten().collect()
}

/// The same words as for other tests: parts of names, `--ignored`, `--exact` and so on.
struct Wanted {
    names: Vec<String>,
    without: Vec<String>,
    exact: bool,
    ignored: bool,
    not_ignored: bool,
}

impl Wanted {
    fn from(args: &[String]) -> Wanted {
        let has = |flag: &str| args.iter().any(|a| a == flag);
        let mut wanted =
            Wanted { names: Vec::new(), without: Vec::new(), exact: has("--exact"), ignored: has("--ignored") || has("--include-ignored"), not_ignored: !has("--ignored") };
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--skip" => wanted.without.extend(args.next().cloned()),
                "--test-threads" | "--color" | "--format" | "--logfile" | "-Z" => {
                    args.next();
                }
                flag if flag.starts_with('-') => {}
                name => wanted.names.push(name.to_owned()),
            }
        }
        wanted
    }

    fn fits(&self, check: &Check) -> bool {
        let hit = |name: &String| if self.exact { check.name == name } else { check.name.contains(name.as_str()) };
        (self.names.is_empty() || self.names.iter().any(hit)) && !self.without.iter().any(hit)
    }

    fn runs(&self, check: &Check) -> bool {
        if check.ignored.is_some() { self.ignored } else { self.not_ignored }
    }
}

pub fn run(args: &[String]) -> ExitCode {
    let wanted = Wanted::from(args);
    let mut chosen = all();
    let everything = chosen.len();
    chosen.retain(|c| wanted.fits(c));
    let left_out = everything - chosen.len();
    if args.iter().any(|a| a == "--list") {
        chosen.iter().filter(|c| wanted.runs(c)).for_each(|c| println!("{}: test", c.name));
        return ExitCode::SUCCESS;
    }
    println!("\nrunning {} checks on windows", chosen.len());
    let started = Instant::now();
    let (now, later): (Vec<Check>, Vec<Check>) = chosen.into_iter().partition(|c| wanted.runs(c));
    let mut failed = 0;
    for place in [Place::HiddenDesktop, Place::RealDesktop] {
        let names: Vec<&str> = now.iter().filter(|c| c.place == place).map(|c| c.name).collect();
        if !names.is_empty() {
            failed += stage::run_at(place, &names) as usize;
        }
    }
    for c in &later {
        println!("check {} ... ignored, {}", c.name, c.ignored.unwrap_or("only the ignored ones were asked for"));
    }
    let passed = now.len().saturating_sub(failed);
    let verdict = if failed == 0 { "ok" } else { "FAILED" };
    let time = started.elapsed().as_secs_f32();
    println!("\ncheck result: {verdict}. {passed} passed; {failed} failed; {} ignored; {left_out} filtered out; finished in {time:.2}s\n", later.len());
    if failed == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

/// Runs these checks one after the other. The exit code is the number that failed.
pub fn run_inside(names: &[String]) -> ExitCode {
    if start_hands(&[]).act(&Act::Wait { ms: 0 }, &Stop::new()).blocked == Some(Blocked::SecureScreen) {
        println!("the PC is locked, and Glider touches nothing then, so none of these checks were made: {}", names.join(", "));
        return ExitCode::from(names.len().min(200) as u8);
    }
    let checks = all();
    let failed = names.iter().filter(|name| !checks.iter().find(|c| c.name == *name).is_some_and(run_one)).count();
    pages::close_browser();
    ExitCode::from(failed.min(200) as u8)
}

fn run_one(check: &Check) -> bool {
    // Only one that hangs takes this long, also on a PC that is busy with other things.
    const LONGEST: Duration = Duration::from_secs(150);
    let started = Instant::now();
    let (tell, result) = channel();
    let (name, run) = (check.name, check.run);
    // On a thread of its own, so that one that hangs does not keep the others waiting.
    let work = move || tell.send(catch_unwind(AssertUnwindSafe(run)).is_ok());
    std::thread::Builder::new().name(name.into()).spawn(work).expect("a thread");
    let outcome = result.recv_timeout(LONGEST);
    let words = match outcome {
        Ok(true) => "ok",
        Ok(false) => "FAILED",
        Err(_) => "FAILED, it hangs",
    };
    println!("check {name} ... {words} ({} ms)", started.elapsed().as_millis());
    outcome == Ok(true)
}
