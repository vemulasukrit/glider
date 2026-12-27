//! The white cursor inside Claude's message box, in one row with its own signs for talking and sending. The Claude app
//! has no place for a button there, so this is a tiny window of our own that stands on the spot and goes where the app's
//! window goes. It takes no keys, never comes to the front by itself, and is away as soon as something covers the box.

mod find;
mod paint;
mod window;

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

/// What the sign tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Look {
    /// White. Nobody listens.
    Off,
    /// White, coming and going.
    Starting,
    /// Claude's clay: the microphone is on.
    Listening,
    /// Claude's clay, coming and going.
    Working,
    /// White with a small dot of clay: the microphone is on, but only for Glider's name.
    Waiting,
}

/// Clones are the same sign. It stays until the program ends.
#[derive(Clone)]
pub struct Spot(Arc<AtomicU8>);

impl Spot {
    /// `pressed` runs on the sign's own thread and must not wait. `hidden` = for tests: all of it works, nothing is seen.
    /// Comes back once Windows' help for screen readers is there: two parts that start it at the same moment get an
    /// "unspecified error", each time.
    pub fn start(hidden: bool, pressed: impl Fn() + Send + 'static) -> std::io::Result<Spot> {
        let look = Arc::new(AtomicU8::new(Look::Off as u8));
        let seen = look.clone();
        let (ready, is_ready) = std::sync::mpsc::channel();
        std::thread::Builder::new().name("glider spot".into()).spawn(move || window::run(&seen, hidden, Box::new(pressed), ready))?;
        let _ = is_ready.recv_timeout(std::time::Duration::from_secs(3));
        Ok(Spot(look))
    }

    pub fn show(&self, look: Look) {
        self.0.store(look as u8, Ordering::Relaxed);
    }

    pub fn look(&self) -> Look {
        read(&self.0)
    }
}

fn read(of: &AtomicU8) -> Look {
    match of.load(Ordering::Relaxed) {
        1 => Look::Starting,
        2 => Look::Listening,
        3 => Look::Working,
        4 => Look::Waiting,
        _ => Look::Off,
    }
}
