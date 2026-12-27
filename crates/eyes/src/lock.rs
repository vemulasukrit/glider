//! Locks that keep the app alive when something else goes wrong.

use std::mem::ManuallyDrop;
use std::ops::{Deref, DerefMut};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use glider_core::Stop;

/// Whoever may be stopped looks up this often. Windows can add 16 ms, and all of it has to stay
/// under 50.
pub(crate) const GLANCE: Duration = Duration::from_millis(15);

/// How long somebody is ready to wait, and what makes him give up earlier.
#[derive(Clone, Copy)]
pub(crate) struct Patience<'a> {
    pub limit: Duration,
    pub stop: Option<&'a Stop>,
}

impl From<Duration> for Patience<'_> {
    fn from(limit: Duration) -> Self {
        Patience { limit, stop: None }
    }
}

impl Patience<'_> {
    pub fn is_over(&self) -> bool {
        self.stop.is_some_and(Stop::is_cancelled)
    }

    /// Waits with something that can only wait for a fixed time, and notices a stop meanwhile.
    /// `wait` is asked at least once, so what is there already is never missed, except after a stop.
    pub fn wait_with<T, E>(&self, mut wait: impl FnMut(Duration) -> Result<Option<T>, E>) -> Result<Option<T>, E> {
        if self.stop.is_none() {
            return wait(self.limit);
        }
        let end = Instant::now() + self.limit;
        while !self.is_over() {
            let left = end.saturating_duration_since(Instant::now());
            let got = wait(left.min(GLANCE))?;
            if got.is_some() || left.is_zero() {
                return Ok(got);
            }
        }
        Ok(None)
    }

    /// The same for something that only says whether it happened.
    pub fn wait_until(&self, mut done: impl FnMut(Duration) -> bool) -> bool {
        self.wait_with(|limit| Ok::<_, std::convert::Infallible>(done(limit).then_some(()))).is_ok_and(|done| done.is_some())
    }
}

/// Locks a mutex even if a thread crashed while it held it. What we keep in them stays
/// meaningful at every step, so there is no reason to crash as well.
pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Waits on a bell for at most `limit` and gives the lock back.
pub(crate) fn wait<'a, T>(bell: &Condvar, guard: MutexGuard<'a, T>, limit: Duration) -> MutexGuard<'a, T> {
    bell.wait_timeout(guard, limit).unwrap_or_else(PoisonError::into_inner).0
}

/// A lock that gives up after a while. A graphics driver can hang while it is held, and
/// that must never freeze the interface.
pub(crate) struct Lock<T> {
    inside: Mutex<Option<Box<T>>>,
    free: Condvar,
}

impl<T> Lock<T> {
    pub fn new(value: T) -> Lock<T> {
        Lock { inside: Mutex::new(Some(Box::new(value))), free: Condvar::new() }
    }

    /// Waits for the value, at most `limit`, or until a stop.
    pub fn get<'p>(&self, patience: impl Into<Patience<'p>>) -> Option<Held<'_, T>> {
        patience.into().wait_with(|limit| Ok::<_, std::convert::Infallible>(self.get_within(limit))).ok().flatten()
    }

    fn get_within(&self, limit: Duration) -> Option<Held<'_, T>> {
        let inside = lock(&self.inside);
        let (mut inside, _) =
            self.free.wait_timeout_while(inside, limit, |v| v.is_none()).unwrap_or_else(PoisonError::into_inner);
        let value = inside.take()?;
        Some(Held { lock: self, value: ManuallyDrop::new(value) })
    }
}

/// The value of a [`Lock`], until dropped.
pub(crate) struct Held<'a, T> {
    lock: &'a Lock<T>,
    value: ManuallyDrop<Box<T>>,
}

impl<T> Deref for Held<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.value
    }
}

impl<T> DerefMut for Held<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.value
    }
}

impl<T> Drop for Held<'_, T> {
    fn drop(&mut self) {
        // Safety: the value is taken out only here, and nobody can look at it afterwards.
        let value = unsafe { ManuallyDrop::take(&mut self.value) };
        *lock(&self.lock.inside) = Some(value);
        self.lock.free.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gives_up_when_someone_else_is_stuck() {
        let l = Lock::new(1);
        let held = l.get(Duration::ZERO).unwrap();
        let start = Instant::now();
        assert!(l.get(Duration::from_millis(30)).is_none());
        assert!(start.elapsed() < Duration::from_secs(2));
        drop(held);
        assert_eq!(*l.get(Duration::ZERO).unwrap(), 1);
    }

    #[test]
    fn a_stop_ends_the_wait_for_something_that_is_stuck() {
        let l = Lock::new(1);
        let _held = l.get(Duration::ZERO).unwrap();
        let stop = Stop::new();
        let patience = Patience { limit: Duration::from_secs(20), stop: Some(&stop) };
        std::thread::scope(|s| {
            let waiting = s.spawn(|| (l.get(patience).is_none(), Instant::now()));
            std::thread::sleep(Duration::from_millis(60));
            let stopped = Instant::now();
            stop.cancel();
            let (gave_up, end) = waiting.join().unwrap();
            // The goal is 50 ms. A PC that is busy with other things gets some more here.
            assert!(gave_up && end - stopped < Duration::from_millis(500), "{:?}", end - stopped);
        });
        let mut asked = 0;
        assert!(!patience.wait_until(|_| { asked += 1; true }) && asked == 0, "nothing starts after a stop");
        let calm = Patience { limit: Duration::from_millis(40), stop: Some(&Stop::new()) }.wait_until(|limit| {
            std::thread::sleep(limit);
            false
        });
        assert!(!calm, "the limit counts as well");
    }

    #[test]
    fn hands_over_as_soon_as_it_is_free() {
        let l = Lock::new(vec![0u32]);
        std::thread::scope(|s| {
            for n in 0..8 {
                let l = &l;
                s.spawn(move || {
                    for _ in 0..200 {
                        l.get(Duration::from_secs(10)).unwrap()[0] += n;
                    }
                });
            }
        });
        assert_eq!(l.get(Duration::ZERO).unwrap()[0], 200 * (0..8).sum::<u32>());
    }

    #[test]
    fn survives_a_crash_while_held() {
        let l = Lock::new(7);
        let crash = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _held = l.get(Duration::ZERO).unwrap();
            std::panic::resume_unwind(Box::new("on purpose"));
        }));
        assert!(crash.is_err());
        assert_eq!(*l.get(Duration::ZERO).unwrap(), 7);
    }
}
