//! How long an agent's program has been silent. Long work is fine and nothing here ends it; whoever waits
//! can see whether the program still says something, and decide for themselves.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// The sign of life of one agent. Clones show the same one.
#[derive(Clone, Debug, Default)]
pub struct Pulse(Arc<Mutex<Beat>>);

#[derive(Debug, Default)]
struct Beat {
    /// When it last wrote something, or was given something to do. None = no request is running.
    last: Option<Instant>,
    /// Questions that wait for the user. As long as there are any, the silence is not the program's.
    questions: usize,
}

impl Pulse {
    /// How long ago the program last wrote anything, while a request is running. It counts everything it
    /// writes, also what is no news for the user, and it goes on counting while nobody listens.
    ///
    /// None = there is nothing to wait for: no request is running, or the user has to answer first.
    pub fn silent_for(&self) -> Option<Duration> {
        let beat = self.lock();
        beat.last.filter(|_| beat.questions == 0).map(|last| last.elapsed())
    }

    /// A request begins. It ends when the result is dropped.
    pub(super) fn work(&self) -> Working {
        *self.lock() = Beat { last: Some(Instant::now()), questions: 0 };
        Working(self.clone())
    }

    /// The program has written something.
    pub(super) fn beat(&self) {
        if let Some(last) = &mut self.lock().last {
            *last = Instant::now();
        }
    }

    /// So many questions wait for the user now.
    pub(super) fn questions(&self, open: usize) {
        let mut beat = self.lock();
        // The program can only go on now, so its silence begins now.
        if open < beat.questions && beat.last.is_some() {
            beat.last = Some(Instant::now());
        }
        beat.questions = open;
    }

    fn lock(&self) -> MutexGuard<'_, Beat> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub(super) struct Working(Pulse);

impl Drop for Working {
    fn drop(&mut self) {
        *self.0.lock() = Beat::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_counts_only_while_the_program_has_to_speak() {
        let pulse = Pulse::default();
        let wait = || std::thread::sleep(Duration::from_millis(30));
        let silent = || pulse.silent_for().unwrap();
        pulse.beat();
        assert_eq!(pulse.silent_for(), None, "nobody asked it anything");
        let working = pulse.work();
        wait();
        let before = silent();
        assert!(before >= Duration::from_millis(30));
        pulse.beat();
        assert!(silent() < before);
        pulse.questions(1);
        wait();
        assert_eq!(pulse.silent_for(), None, "the user thinks");
        pulse.questions(0);
        assert!(silent() < before, "that time was not the program's");
        drop(working);
        assert_eq!(pulse.silent_for(), None);
    }
}
