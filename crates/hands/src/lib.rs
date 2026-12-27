//! Glider's hands: they read the controls of any window, and press, fill, scroll, pick
//! and open things. Whatever a program lets us ask for is asked for, so the user's
//! mouse and keyboard stay the user's. Only what cannot be asked for borrows them.
//!
//! How a request travels: `aim` turns a number or a spot into a live control, one of
//! `press`, `typing`, `keyboard`, `scroll`, `choose` and `pointer` acts on it, and
//! `reader` with `flatten` tells what a window looks like afterwards.

mod act;
mod aim;
mod book;
mod choose;
mod clipboard;
mod coords;
mod crew;
mod describe;
mod desktop;
mod flatten;
mod front;
mod input;
mod keyboard;
mod keys;
mod manage;
mod messages;
mod moments;
mod namesakes;
mod node;
mod open;
mod order;
mod patterns;
mod pen;
mod pointer;
mod press;
mod programs;
mod reader;
mod scene;
mod scroll;
mod secrets;
mod typing;
mod uia;
mod win;
mod words;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use anyhow::{Context, anyhow};
use glider_core::{Act, Area, Hands, Outcome, Read, Scene, Stop, Target, WindowInfo, WindowOp};

use crate::aim::Aim;
use crate::book::Book;
use crate::crew::Crew;
use crate::desktop::Desk;
use crate::front::{KeepFront, Workplace};
use crate::reader::Reader;
use crate::uia::{Client, Element};
use crate::win::{Apartment, RealPixels};

/// Put on every mouse and keyboard event Glider makes, so that the app can tell them
/// from the user's own. The one exception is a tap with the pretend pen: Windows offers
/// no place for a tag there.
pub const OUR_TAG: usize = 0x676C_6964;

pub struct HandsOptions {
    /// Programs that are never listed, read, touched or shown, like "keepass".
    pub hidden_apps: Vec<String>,
    /// Glider's own process. Its windows do not count as windows.
    pub ignore_pid: u32,
}

/// Reads and acts for one user on one PC. Can be shared between threads: actions wait
/// for each other, readings do not.
pub struct DeskHands {
    desk: Desk,
    reader: Reader,
    client: Arc<Client>,
    crew: Crew,
    book: Mutex<Book<Element>>,
    secrets: secrets::Secrets,
    apps: programs::Apps,
    /// Held during an action, because there is only one keyboard.
    busy: Mutex<()>,
    workplace: Workplace,
    /// The text field that was used last.
    caret: Mutex<Option<Aim>>,
    front: KeepFront,
    pen: pen::Pen,
    pointer: pointer::Pointer,
    tries: press::Tries,
    /// Last, because everything above may need it until the end.
    _apartment: Apartment,
}

impl DeskHands {
    /// Starts Windows' accessibility service. Takes some 10 to 30 milliseconds, and up to
    /// half a second while the PC is very busy.
    pub fn start(options: HandsOptions) -> anyhow::Result<DeskHands> {
        let apartment = Apartment::keep().context("Windows' component system could not be started")?;
        let crew = Crew::default();
        // It refuses with an "unspecified error" if another part of this program starts it at the same moment.
        let patient = || {
            let mut tries = 0;
            loop {
                match Client::start() {
                    Err(_) if tries < 5 => tries += 1,
                    done => return done,
                }
                std::thread::sleep(Duration::from_millis(40));
            }
        };
        let client = crew
            .ask(Duration::from_secs(10), None, patient)
            .map_err(|_| anyhow!("Windows' accessibility service did not start in time"))?
            .context("Windows' accessibility service could not be started")?;
        let client = Arc::new(client);
        Ok(DeskHands {
            desk: Desk::new(&options.hidden_apps, options.ignore_pid),
            reader: Reader::new(client.clone(), crew.clone()),
            client,
            crew,
            book: Mutex::new(Book::new()),
            secrets: Default::default(),
            apps: Default::default(),
            busy: Mutex::default(),
            workplace: Default::default(),
            caret: Mutex::default(),
            front: Default::default(),
            pen: Default::default(),
            pointer: Default::default(),
            tries: Default::default(),
            _apartment: apartment,
        })
    }

    fn book(&self) -> MutexGuard<'_, Book<Element>> {
        self.book.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn caret(&self) -> MutexGuard<'_, Option<Aim>> {
        self.caret.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Hands for DeskHands {
    fn read(&self, ask: &Read) -> anyhow::Result<Scene> {
        let _pixels = RealPixels::enter();
        self.scene(ask).map_err(|e| anyhow!(e))
    }

    fn windows(&self) -> Vec<WindowInfo> {
        let _pixels = RealPixels::enter();
        self.desk.all()
    }

    fn locate(&self, on: Target) -> Option<Area> {
        let _pixels = RealPixels::enter();
        self.place_of(on)
    }

    fn describe(&self, on: Target) -> Option<String> {
        let _pixels = RealPixels::enter();
        self.words_about(on)
    }

    fn act(&self, act: &Act, stop: &Stop) -> Outcome {
        self.alone(stop, || self.carry_out(act, stop))
    }

    fn window(&self, name: &str, op: WindowOp) -> Outcome {
        let stop = Stop::new();
        self.alone(&stop, || self.manage(name, op, &stop))
    }

    fn open(&self, what: &str) -> Outcome {
        let stop = Stop::new();
        self.alone(&stop, || self.open_thing(what, &stop))
    }

    fn private_areas(&self) -> Vec<Area> {
        let _pixels = RealPixels::enter();
        self.secret_areas()
    }

    fn programs(&self) -> Vec<String> {
        self.apps.names(&Stop::new())
    }
}
