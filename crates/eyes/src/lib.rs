//! The part of Glider that sees: live screen capture that costs nothing while nobody looks.
//!
//! ```no_run
//! use glider_core::{Eyes, Look};
//! let eyes = glider_eyes::ScreenEyes::start(Default::default())?;
//! let picture = eyes.look(&Look::screen(1176, 784))?;
//! # anyhow::Ok(())
//! ```
//!
//! How it works: every screen has a thread that sleeps until somebody needs pixels ([`monitor`]).
//! Then it opens a [`port`] to the screen, normally Desktop Duplication, and keeps a [`still`], our
//! own copy of the screen, up to date for a few seconds. A second graphics device, the [`lab`],
//! makes pictures and backdrops from the still. [`motion`] decides what counts as a change.

mod backdrop;
mod card;
mod crew;
mod crop;
mod desk;
#[cfg(test)]
mod fake;
mod front;
mod gdi;
mod grid;
mod hurry;
mod lab;
mod lock;
mod marks;
mod memory;
mod monitor;
mod motion;
mod pack;
mod picture;
mod port;
#[cfg(test)]
mod real;
mod screens;
mod still;
#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::time::Duration;

use glider_core::{Area, Eyes, Look, Picture, Screen, Stop};

pub use backdrop::{Backdrop, Glass};
pub use memory::{Change, Memory};
pub use monitor::Way;

use desk::{Desk, World};
use front::Windows;
use screens::ScreenWatch;

#[derive(Clone, Debug)]
pub struct EyesOptions {
    /// Windows of this program don't count when looking for the front window: the user works in
    /// what lies behind them. Normally Glider itself.
    pub ignore_pid: u32,
    /// How long a screen stays ready after it was needed. Waking it up again takes about 20 ms.
    pub linger: Duration,
    /// Of JPEG pictures, 1 to 100.
    pub quality: u8,
    /// The graphics card the interface draws on, see [`Backdrop::adapter`]. `None` is the card that
    /// a program gets when it does not choose one.
    pub draws_on: Option<i64>,
}

impl Default for EyesOptions {
    fn default() -> EyesOptions {
        EyesOptions { ignore_pid: std::process::id(), linger: Duration::from_secs(4), quality: 80, draws_on: None }
    }
}

/// Where the time of a look went. Several pictures count together.
#[derive(Clone, Copy, Debug, Default)]
pub struct LookTime {
    /// Waking up, asking for the private areas, and freezing the image.
    pub wait: Duration,
    /// Blacking out and shrinking on the graphics card.
    pub draw: Duration,
    /// Copying the result to where the processor can read it.
    pub read: Duration,
    /// Packing it as JPEG or PNG.
    pub pack: Duration,
}

/// A screen, and how its pixels are read right now.
#[derive(Clone, Debug, PartialEq)]
pub struct Sight {
    pub screen: Screen,
    pub way: Way,
}

/// Sees all screens. Clones share everything.
#[derive(Clone)]
pub struct ScreenEyes {
    desk: Arc<Desk>,
    _watch: Arc<ScreenWatch>,
}

impl ScreenEyes {
    pub fn start(options: EyesOptions) -> anyhow::Result<ScreenEyes> {
        ScreenEyes::on(Box::new(Windows { ignore_pid: options.ignore_pid }), options)
    }

    fn on(world: Box<dyn World>, options: EyesOptions) -> anyhow::Result<ScreenEyes> {
        let desk = Desk::start(world, options);
        let weak = Arc::downgrade(&desk);
        let refresh = move || weak.upgrade().is_some_and(|desk| desk.refresh());
        Ok(ScreenEyes { desk, _watch: Arc::new(ScreenWatch::start(Box::new(refresh))?) })
    }

    /// Boxes to paint black before a picture leaves this module. Asked for every picture, on the
    /// thread that wants it, sometimes twice.
    pub fn set_private(&self, f: Arc<dyn Fn() -> Vec<Area> + Send + Sync>) {
        self.desk.set_private(f);
    }

    /// Areas where changes don't matter to `settle`, because the app draws there itself.
    pub fn set_ignore(&self, areas: Vec<Area>) {
        self.desk.set_ignore(areas);
    }

    /// Live copy of one part of the desktop for the glass. Calls `changed` when it has new pixels.
    ///
    /// `changed` runs on a thread of ours that has more to do, so it should only pass the news on.
    pub fn backdrop(&self, area: Area, changed: Arc<dyn Fn() + Send + Sync>) -> anyhow::Result<Backdrop> {
        Ok(Backdrop { pane: self.desk.add_pane(area, changed)?, eyes: self.clone() })
    }

    /// Calls back when screens were added, removed, moved or rescaled. Runs on a thread of ours.
    pub fn on_screens_changed(&self, changed: Arc<dyn Fn() + Send + Sync>) {
        self.desk.on_screens_changed(changed);
    }

    /// Says that a look will follow soon, for example because the user started to speak. Returns at
    /// once. Everything slow about the first look then happens in the meantime.
    pub fn get_ready(&self) {
        self.desk.get_ready();
    }

    /// All screens, and how each one is being read.
    pub fn sights(&self) -> Vec<Sight> {
        self.desk.sights()
    }

    /// Like `look`, but also says where the time went.
    pub fn look_timed(&self, ask: &Look) -> anyhow::Result<(Picture, LookTime)> {
        self.desk.look(ask, None)
    }

    /// Shows only what changed since the last look with the same memory. That is usually a small
    /// part of the screen, so it is ready sooner and costs a model far less than a whole picture.
    ///
    /// It also shows everything if the memory is empty, if `ask` leads to another part of the
    /// desktop than before, or if most of it changed. All pictures together always show everything
    /// that is new, and small ones are as sharp as the screen itself.
    ///
    /// Blinking carets do not count, and neither do changes inside the areas of `set_ignore`.
    /// After an error the memory is as it was.
    pub fn look_again(&self, ask: &Look, memory: &mut Memory) -> anyhow::Result<Change> {
        self.desk.look_again(ask, memory, None)
    }

    /// Like `look`, but gives up soon after `stop` is cancelled, with an error that says "Stopped."
    /// A look normally takes some milliseconds, but up to four seconds if the graphics card or the
    /// screen does not answer.
    pub fn look_or_stop(&self, ask: &Look, stop: &Stop) -> anyhow::Result<Picture> {
        Ok(self.desk.look(ask, Some(stop))?.0)
    }

    /// Like `look_again`, but gives up soon after `stop` is cancelled.
    pub fn look_again_or_stop(&self, ask: &Look, memory: &mut Memory, stop: &Stop) -> anyhow::Result<Change> {
        self.desk.look_again(ask, memory, Some(stop))
    }

    /// Like `settle`, but gives up as soon as `stop` is cancelled.
    pub fn settle_or_stop(&self, quiet: Duration, max: Duration, stop: &Stop) -> bool {
        self.desk.settle(quiet, max, Some(stop))
    }
}

impl Eyes for ScreenEyes {
    fn look(&self, ask: &Look) -> anyhow::Result<Picture> {
        Ok(self.desk.look(ask, None)?.0)
    }

    fn settle(&self, quiet: Duration, max: Duration) -> bool {
        self.desk.settle(quiet, max, None)
    }

    fn screens(&self) -> Vec<Screen> {
        self.desk.screens()
    }
}
