//! Threads that talk to other programs. A question to a program that hangs never
//! comes back, so it may hang one of these threads, but never Glider.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use glider_core::Stop;

use crate::win::{Mta, RealPixels};

/// How often a waiting call looks whether it was told to stop.
pub const TICK: Duration = Duration::from_millis(20);
const MOST_IDLE: usize = 4;
/// Threads stuck in hung programs count too. Beyond this something is badly wrong
/// with the PC, and more threads would only make it worse.
const MOST_THREADS: usize = 16;

type Job = Box<dyn FnOnce() + Send>;

/// Why there is no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoAnswer {
    /// The program did not answer in time.
    TooSlow,
    /// Glider was told to stop while waiting.
    Stopped,
    /// Something happened that makes waiting pointless, although there is no answer yet.
    Enough,
    /// Too many programs hang already, or Windows gives no more threads.
    NoThread,
}

#[derive(Clone, Default)]
pub struct Crew {
    idle: Arc<Mutex<Vec<Sender<Job>>>>,
    alive: Arc<AtomicUsize>,
}

/// Counts a thread for as long as it lives, even if its job panics.
struct Alive(Arc<AtomicUsize>);

impl Drop for Alive {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

impl Crew {
    /// Runs `job` on one of the threads and waits for its answer, at most `limit`.
    pub fn ask<T: Send + 'static>(
        &self,
        limit: Duration,
        stop: Option<&Stop>,
        job: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, NoAnswer> {
        self.ask_unless(limit, stop, None, job)
    }

    /// The same, but also ends the wait once `enough` is true. A button that opens a
    /// dialog often does not answer before that dialog is closed again.
    pub fn ask_unless<T: Send + 'static>(
        &self,
        limit: Duration,
        stop: Option<&Stop>,
        enough: Option<&dyn Fn() -> bool>,
        job: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, NoAnswer> {
        let started = Instant::now();
        let worker = self.worker().ok_or(NoAnswer::NoThread)?;
        let (answer, waiting) = mpsc::sync_channel(1);
        let job: Job = Box::new(move || {
            // Nobody is listening any more if this took too long. That is fine.
            let _ = answer.send(job());
        });
        worker.send(job).map_err(|_| NoAnswer::NoThread)?;
        loop {
            let left = limit.saturating_sub(started.elapsed());
            let wait = if stop.is_some() || enough.is_some() { left.min(TICK) } else { left };
            match waiting.recv_timeout(wait) {
                Ok(value) => {
                    self.rest(worker);
                    return Ok(value);
                }
                // From here on the worker is given up: once its sender is gone,
                // its thread ends as soon as the hung call lets go of it.
                Err(RecvTimeoutError::Timeout) if stop.is_some_and(Stop::is_cancelled) => return Err(NoAnswer::Stopped),
                Err(RecvTimeoutError::Timeout) if left.is_zero() => return Err(NoAnswer::TooSlow),
                Err(RecvTimeoutError::Timeout) if enough.is_some_and(|f| f()) => return Err(NoAnswer::Enough),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err(NoAnswer::NoThread),
            }
        }
    }

    fn worker(&self) -> Option<Sender<Job>> {
        if let Some(rested) = self.idle.lock().unwrap_or_else(PoisonError::into_inner).pop() {
            return Some(rested);
        }
        let alive = Alive(self.alive.clone());
        if self.alive.fetch_add(1, Ordering::Relaxed) >= MOST_THREADS {
            return None;
        }
        let (sender, jobs) = mpsc::channel::<Job>();
        let work = move || {
            let _alive = alive;
            let _com = Mta::enter();
            let _pixels = RealPixels::enter();
            for job in jobs {
                job();
            }
        };
        std::thread::Builder::new().name("glider-hands".into()).stack_size(4 << 20).spawn(work).ok()?;
        Some(sender)
    }

    fn rest(&self, worker: Sender<Job>) {
        let mut idle = self.idle.lock().unwrap_or_else(PoisonError::into_inner);
        if idle.len() < MOST_IDLE {
            idle.push(worker);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: Duration = Duration::from_secs(60);
    const SHORT: Duration = Duration::from_millis(40);

    /// A program that hangs until this is dropped. No test has to guess how long that is,
    /// so a busy PC changes nothing.
    struct Hung(Vec<Sender<()>>);

    impl Hung {
        fn job(&mut self) -> impl FnOnce() + Send + 'static {
            let (wake, asleep) = mpsc::channel::<()>();
            self.0.push(wake);
            move || {
                let _ = asleep.recv();
            }
        }
    }

    fn becomes_alone(crew: &Crew) -> bool {
        let until = Instant::now() + LONG;
        while crew.alive.load(Ordering::Relaxed) > 1 && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        crew.alive.load(Ordering::Relaxed) <= 1
    }

    #[test]
    fn answers_come_back_and_threads_are_reused() {
        let crew = Crew::default();
        let first = crew.ask(LONG, None, || std::thread::current().id());
        let second = crew.ask(LONG, Some(&Stop::new()), || std::thread::current().id());
        assert!(first.is_ok() && first == second);
    }

    #[test]
    fn a_hung_job_is_given_up_and_replaced() {
        let (crew, mut hung) = (Crew::default(), Hung(Vec::new()));
        assert_eq!(crew.ask(SHORT, None, hung.job()), Err(NoAnswer::TooSlow));
        assert_eq!(crew.ask(LONG, None, || 7), Ok(7), "answered while the first one still hangs");
        assert_eq!(crew.alive.load(Ordering::Relaxed), 2);
        drop(hung);
        assert!(becomes_alone(&crew), "the hung thread ends once its job returns");
    }

    #[test]
    fn stop_ends_the_wait_while_the_job_still_hangs() {
        let (crew, mut hung, stop) = (Crew::default(), Hung(Vec::new()), Stop::new());
        let later = stop.clone();
        std::thread::spawn(move || {
            std::thread::sleep(SHORT);
            later.cancel();
        });
        assert_eq!(crew.ask(LONG, Some(&stop), hung.job()), Err(NoAnswer::Stopped));
    }

    #[test]
    fn waiting_ends_when_there_is_no_point_in_it_any_more() {
        let (crew, mut hung) = (Crew::default(), Hung(Vec::new()));
        let started = Instant::now();
        let enough = || started.elapsed() > SHORT;
        assert_eq!(crew.ask_unless(LONG, None, Some(&enough), hung.job()), Err(NoAnswer::Enough));
    }

    #[test]
    fn a_pc_full_of_hung_programs_does_not_get_more_threads() {
        let (crew, mut hung) = (Crew::default(), Hung(Vec::new()));
        for _ in 0..MOST_THREADS {
            assert_eq!(crew.ask(Duration::ZERO, None, hung.job()), Err(NoAnswer::TooSlow));
        }
        assert_eq!(crew.ask(LONG, None, || 1), Err(NoAnswer::NoThread));
        drop(hung);
        assert!(becomes_alone(&crew));
        assert_eq!(crew.ask(LONG, None, || 1), Ok(1), "it recovers");
    }
}
