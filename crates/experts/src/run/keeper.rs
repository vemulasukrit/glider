//! Keeps the hidden program that Windows starts for a script: finds out whether it is really
//! ours, and sees to it that it ends, also if a stop comes while it is still starting.
//!
//! The wrapper in [`super::com`] asks by printing a line, and waits. The answer is an empty file
//! next to it. Until it has an answer it touches nothing in the program.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::LOOK;
use super::hidden::Hidden;
use super::output::Output;
use super::owner::{Process, World, may_end, ours};

/// How long a program that was starting when the stop came may take until it can be closed.
/// SolidWorks needs a minute or more on a slow PC. After that it is left open, hidden.
const STARTING: Duration = Duration::from_secs(300);
/// How long a program may take to close itself, before it is ended.
const CLOSING: Duration = if cfg!(test) { Duration::from_millis(300) } else { Duration::from_secs(15) };

pub struct Keeper {
    world: Arc<dyn World>,
    /// The name of the process, like "excel".
    name: &'static str,
    /// Where the wrapper looks for answers.
    own: PathBuf,
    /// What was running before. Nothing if Windows did not say, and then nothing is ever ours.
    before: Option<Vec<Process>>,
    since: u64,
    /// The wrapper has said which process it is.
    has_heard: bool,
    /// The program, if it is certain that it is ours.
    program: Option<Process>,
}

impl Keeper {
    /// Has to be made before the wrapper starts.
    pub fn new(world: Arc<dyn World>, name: &'static str, own: &Path) -> Keeper {
        let since = world.now();
        Keeper { before: world.list(name), world, name, own: own.into(), since, has_heard: false, program: None }
    }

    /// Answers what the wrapper has asked. An error means that it will never get its answer.
    pub fn hear(&mut self, output: &mut Output) -> Result<(), String> {
        for question in output.asked.drain(..) {
            let answer = if question == "done" {
                if self.may_end() { "quit" } else { "leave" }
            } else if let Some(which) = question.strip_prefix("started").filter(|_| !self.has_heard) {
                self.has_heard = true;
                self.program = self.proven(which);
                if self.program.is_some() { "ours" } else { "theirs" }
            } else {
                continue;
            };
            self.answer(answer)?;
        }
        Ok(())
    }

    fn answer(&self, word: &str) -> Result<(), String> {
        std::fs::write(self.own.join(format!("answer.{word}")), "").map_err(|e| format!("Could not write into {}: {e}.", self.own.display()))
    }

    /// The process that the program says it is, if it can only be ours.
    fn proven(&self, which: &str) -> Option<Process> {
        let (kind, number) = which.trim().split_once(' ')?;
        let id = match kind {
            "process" => number.trim().parse().ok()?,
            "window" => self.world.behind(number.trim().parse().ok()?)?,
            _ => return None,
        };
        ours(id, self.before.as_ref()?, self.since, &self.world.list(self.name)?).cloned()
    }

    fn may_end(&self) -> bool {
        self.program.as_ref().is_some_and(|p| self.world.list(self.name).is_some_and(|now| may_end(p, &now)))
    }

    /// Ends the program, if there is one and it is still nobody else's.
    pub fn end(&self) {
        if let Some(program) = self.program.as_ref().filter(|_| self.may_end()) {
            self.world.end(program);
        }
    }

    /// After a stop. Never waits. If Windows is just starting the program, only the wrapper will
    /// know which one it is, so it may live until then. The script does not run any more.
    pub fn stop(mut self, mut wrapper: Hidden, mut output: Output) {
        if !self.has_heard {
            // Written first: whatever answer the wrapper gets now, it sees the stop as well.
            let is_told = self.answer("stop").is_ok();
            wrapper.read(|bytes| output.add(bytes, &mut |_| {}));
            let is_answered = self.hear(&mut output).is_ok();
            if !self.has_heard && is_told && is_answered {
                // Without a thread the wrapper ends here, and what it started stays open.
                let _ = std::thread::Builder::new().name("glider closing".into()).spawn(move || self.see_off(wrapper, output));
                return;
            }
        }
        wrapper.end();
        self.end();
    }

    /// Waits until the wrapper has closed the program that it was starting.
    fn see_off(mut self, mut wrapper: Hidden, mut output: Output) {
        let end = Instant::now() + STARTING;
        while Instant::now() < end {
            wrapper.read(|bytes| output.add(bytes, &mut |_| {}));
            if self.hear(&mut output).is_err() || wrapper.wait(LOOK).is_some() {
                break;
            }
        }
        wrapper.end();
        self.wait_and_end();
    }

    /// After the wrapper has ended by itself. Normally it has closed the program, but a script can
    /// also end in the middle of everything. Never waits.
    pub fn finish(self) {
        if self.may_end() {
            let _ = std::thread::Builder::new().name("glider closing".into()).spawn(move || self.wait_and_end());
        }
    }

    /// Nobody can use the program any more. It gets some time to close itself.
    fn wait_and_end(&self) {
        let end = Instant::now() + CLOSING;
        while self.may_end() && Instant::now() < end {
            std::thread::sleep(LOOK * 5);
        }
        self.end();
    }
}
