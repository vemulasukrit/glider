//! Escape twice, in whatever program: everything stops and Glider goes to sleep. Only that one key is asked for, and
//! only while Glider is awake. Escape once belongs to the program in front.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{Builder, Thread, park, sleep};
use std::time::{Duration, Instant};

use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE};

/// A finger holds a key for 50 ms or more, so none is missed.
const EVERY: Duration = Duration::from_millis(20);
/// The longest time between the two.
const TWICE: f64 = 0.55;

pub struct Escape {
    on: Arc<AtomicBool>,
    thread: Option<Thread>,
}

impl Escape {
    pub fn new(twice: impl Fn() + Send + 'static) -> Escape {
        let on = Arc::new(AtomicBool::new(false));
        let is_on = on.clone();
        let began = Instant::now();
        let watch = move || {
            let mut keys = Twice::default();
            loop {
                if !is_on.load(Ordering::Relaxed) {
                    keys = Twice::default();
                    park();
                    continue;
                }
                // SAFETY: reads the state of one key. The highest bit says that it is down.
                let down = unsafe { GetAsyncKeyState(VK_ESCAPE.0.into()) } < 0;
                if keys.see(down, began.elapsed().as_secs_f64()) {
                    twice();
                }
                sleep(EVERY);
            }
        };
        // Without the thread there are still the word "stop" and the shortcut.
        let thread = Builder::new().name("glider escape".into()).spawn(watch).ok().map(|t| t.thread().clone());
        Escape { on, thread }
    }

    pub fn watch(&self, on: bool) {
        if self.on.swap(on, Ordering::Relaxed) != on
            && on
            && let Some(t) = &self.thread
        {
            t.unpark();
        }
    }
}

#[derive(Default)]
struct Twice {
    down: bool,
    last: Option<f64>,
}

impl Twice {
    /// True when the key went down for the second time shortly after the first.
    fn see(&mut self, down: bool, now: f64) -> bool {
        let was = std::mem::replace(&mut self.down, down);
        if was || !down {
            return false;
        }
        let is_second = self.last.is_some_and(|t| now - t <= TWICE);
        self.last = (!is_second).then_some(now);
        is_second
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_two_quick_presses_count() {
        let mut keys = Twice::default();
        let mut see = |down, at| keys.see(down, at);
        assert!(!see(true, 0.0));
        // Held down is one press.
        assert!(!see(true, 0.1) && !see(true, 0.3) && !see(false, 0.32));
        assert!(see(true, 0.4) && !see(false, 0.45));
        // The third one begins anew, and a slow second one is a first one.
        assert!(!see(true, 0.6) && !see(false, 0.65) && !see(true, 1.4) && !see(false, 1.45));
        assert!(see(true, 1.6));
    }
}
