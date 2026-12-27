//! A few threads that sleep until there is work which can be cut into pieces.
//!
//! They exist all the time because on a busy PC a new thread first has to wait in line behind all
//! others. These are preferred by Windows already, and asleep they cost nothing.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::thread;

use anyhow::{Result, anyhow};

use crate::hurry::Hurry;
use crate::lock::lock;

/// More than this gain nothing for pictures of the size of a screen.
const MOST: usize = 8;

type Piece = Box<dyn Fn(usize) -> Result<Vec<u8>> + Send + Sync>;

/// Starts the threads before somebody waits for them.
pub(crate) fn get_ready() {
    Crew::get();
}

/// How many threads work at the same time, the one that asks included.
pub(crate) fn size() -> usize {
    thread::available_parallelism().map_or(1, usize::from).min(MOST)
}

/// Does `count` pieces of work, some of them on other threads, and returns the results in order.
pub(crate) fn share_out(count: usize, piece: impl Fn(usize) -> Result<Vec<u8>> + Send + Sync + 'static) -> Result<Vec<Vec<u8>>> {
    let job = Arc::new(Job {
        piece: Box::new(piece),
        count,
        next: AtomicUsize::new(0),
        done: Mutex::new(Vec::with_capacity(count)),
        finished: Condvar::new(),
    });
    let helpers = size().min(count).saturating_sub(1);
    if helpers > 0 {
        Crew::get().call(&job, helpers);
    }
    job.help();
    job.results()
}

struct Job {
    piece: Piece,
    count: usize,
    /// The first piece that nobody has started yet.
    next: AtomicUsize,
    done: Mutex<Vec<(usize, Result<Vec<u8>>)>>,
    finished: Condvar,
}

impl Job {
    fn help(&self) {
        loop {
            let n = self.next.fetch_add(1, Ordering::Relaxed);
            if n >= self.count {
                return;
            }
            // Whatever happens, somebody waits for an answer.
            let result = catch_unwind(AssertUnwindSafe(|| (self.piece)(n)));
            let result = result.unwrap_or_else(|_| Err(anyhow!("a part of the picture could not be packed")));
            lock(&self.done).push((n, result));
            self.finished.notify_all();
        }
    }

    /// Waits for the pieces that others are still working on. Those who come too late to help
    /// don't matter.
    fn results(&self) -> Result<Vec<Vec<u8>>> {
        let done = self.finished.wait_while(lock(&self.done), |done| done.len() < self.count);
        let mut done = std::mem::take(&mut *done.unwrap_or_else(PoisonError::into_inner));
        done.sort_by_key(|(n, _)| *n);
        done.into_iter().map(|(_, result)| result).collect()
    }
}

struct Crew {
    calls: Mutex<Vec<Arc<Job>>>,
    bell: Condvar,
}

impl Crew {
    fn get() -> &'static Crew {
        static CREW: OnceLock<Crew> = OnceLock::new();
        static STARTED: OnceLock<()> = OnceLock::new();
        let crew = CREW.get_or_init(|| Crew { calls: Mutex::default(), bell: Condvar::new() });
        STARTED.get_or_init(|| {
            for _ in 1..size() {
                // With fewer helpers it only takes longer, because whoever asks works as well.
                let _ = thread::Builder::new().name("glider packing".into()).stack_size(1 << 19).spawn(|| crew.work());
            }
        });
        crew
    }

    fn call(&self, job: &Arc<Job>, helpers: usize) {
        lock(&self.calls).extend((0..helpers).map(|_| job.clone()));
        self.bell.notify_all();
    }

    fn work(&self) {
        let _hurry = Hurry::up();
        loop {
            let calls = self.bell.wait_while(lock(&self.calls), |calls| calls.is_empty());
            let job = calls.unwrap_or_else(PoisonError::into_inner).pop();
            if let Some(job) = job {
                job.help();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_come_in_order_even_from_many_at_once() {
        thread::scope(|s| {
            for who in 0..6u8 {
                s.spawn(move || {
                    for count in [0, 1, 2, 30] {
                        let pieces = share_out(count, move |n| Ok(vec![who, n as u8])).unwrap();
                        assert_eq!(pieces, (0..count).map(|n| vec![who, n as u8]).collect::<Vec<_>>());
                    }
                });
            }
        });
    }

    #[test]
    fn a_piece_that_fails_or_crashes_is_an_error() {
        assert!(share_out(9, |n| if n == 5 { Err(anyhow!("no")) } else { Ok(Vec::new()) }).is_err());
        let crash = |n| if n == 3 { std::panic::resume_unwind(Box::new("on purpose")) } else { Ok(Vec::new()) };
        assert!(share_out(9, crash).is_err());
        assert_eq!(share_out(3, |_| Ok(vec![1])).unwrap().len(), 3, "the crew is still there");
    }
}
