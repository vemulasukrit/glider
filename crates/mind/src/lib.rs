//! What outlives one answer: attempts, memory, goals, the page, lanes, usage, tasks, helpers.
//!
//! Code keeps the truth, and the model gets a short, fresh view of it. The brain talks to this crate only
//! through `glider_brain::mind::Mind`, which [`Keeper`] implements. The whole design is in `MIND.md`.

pub mod attempt;
pub mod check;
pub mod goal;
pub mod ladder;
pub mod ledger;
pub mod memory;
pub mod page;
pub mod prefs;
pub mod tasks;
pub mod tuning;
pub mod words;
pub mod world;

mod cards;
mod cause;
mod deck;
mod find;
mod fold;
mod helper;
mod inside;
mod learned;
mod live;
mod log;
mod orders;
mod private;
mod recipe;
mod rounds;
mod rules;
mod sentence;
mod state;
mod timer;
mod when;

#[cfg(any(test, feature = "bench"))]
#[doc(hidden)]
pub mod bench;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use glider_brain::OpenChat;
use glider_core::{Approval, Clock, Deck, Decision, Service, Settings, Stop, Usage};
use tokio::runtime::Handle;
use tokio::sync::Notify;

use crate::inside::{Everything, Out, Time};
use crate::prefs::Prefs;

pub struct Options {
    /// Normally `core::paths::home()`.
    pub home: PathBuf,
    pub settings: Settings,
    /// The clock the brain uses. Wall time comes from `World::now`.
    pub clock: Clock,
    pub world: Arc<dyn world::World>,
    pub tuning: tuning::Tuning,
}

/// What tasks in the background need. `deck` begins with `Brain::deck()`, so consent is already inside. The
/// tools of the app may stand behind it: `Decks(vec![brain.deck(), tools])`. Then helpers can read files and
/// pages while the user has the screen; whatever changes something still goes through the brain.
pub struct Workbench {
    pub chat: OpenChat,
    pub deck: Arc<dyn Deck>,
    pub services: Vec<Service>,
    pub ask: Arc<dyn AskUser>,
}

#[async_trait::async_trait]
pub trait AskUser: Send + Sync {
    /// Spoken or shown. None = nobody answered. Never counts as a yes.
    async fn ask(&self, task: u64, question: &str, choices: &[String], stop: &Stop) -> Option<String>;
    async fn approve(&self, task: u64, a: Approval) -> Decision;
    /// One line in the main chat, spoken if the settings say so.
    fn tell(&self, task: u64, text: &str);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Slept { seconds: u64 },
    Online,
    Offline,
    Battery { percent: u8, plugged: bool },
    /// Nobody uses the PC right now: time for slow work.
    Quiet,
    UserBack,
}

/// The commands of MIND.md 8.1, typed or spoken.
#[derive(Clone, Debug, PartialEq)]
pub enum Order {
    Goal { text: String },
    GoalStatus,
    GoalClear,
    PlanFirst,
    Timer { text: String },
    Tasks,
    Recap,
    Resume { task: Option<u64> },
    Stop { all: bool },
    Background,
    Aside { text: String },
    Rewind { to_part: Option<u32> },
    Fresh,
    Fold,
    Context,
    Usage,
    Model { name: String },
    Effort { dial: ladder::Dial, only_now: bool },
    Memory { about: String },
    Remember { text: String },
    Forget { what: String },
    Tried,
    Lift { card: String },
    Recipes,
    Research { text: String },
    Private { on: bool },
    Doctor,
    Export { to: PathBuf },
    RunRecipe { id: String },
    DeleteRecipe { id: String },
    TimerOn { id: u64, on: bool },
    StopTask { task: u64 },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    /// Say or show this. Done.
    Text(String),
    /// Hand this to the brain as a request, with this text for the model at its end.
    AskModel { said: String, note: String },
    /// More than one thing fits; which one?
    Which(Vec<String>),
    CannotDo(String),
}

/// Everything the window shows.
#[derive(Clone, Debug, Default)]
pub struct View {
    pub tasks: Vec<TaskRow>,
    pub thread: page::Fill,
    pub usage: ledger::Seen,
    pub cards: Vec<memory::CardRow>,
    pub recipes: Vec<RecipeRow>,
    pub timers: Vec<TimerRow>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TaskRow {
    pub id: u64,
    pub parent: Option<u64>,
    pub title: String,
    pub state: goal::State,
    /// "part 3 of 5: copy the sums"
    pub now: String,
    pub done: u32,
    pub all: Option<u32>,
    pub seconds: f64,
    pub usage: Usage,
    pub needs_you: Option<String>,
    /// Way and reason, short, the newest first, at most 3.
    pub ruled_out: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RecipeRow {
    pub id: String,
    pub name: String,
    /// What to say to run it.
    pub say: String,
    pub steps: u32,
    pub seconds: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TimerRow {
    pub id: u64,
    pub name: String,
    /// "every day at 8:00"
    pub when: String,
    pub on: bool,
}

type OnChange = Arc<dyn Fn() + Send + Sync>;

/// A handle. Clones share one mind. Implements `glider_brain::mind::Mind`.
#[derive(Clone)]
pub struct Keeper {
    inner: Arc<Inner>,
}

struct Inner {
    clock: Clock,
    world: Arc<dyn world::World>,
    trouble: Vec<String>,
    /// Never held while something waits, while a model works, or while the app is called.
    all: Mutex<Everything>,
    /// The last snapshot. It has a lock of its own, so the window never waits for a check that is being read.
    view: Mutex<Arc<View>>,
    /// Something has changed since that snapshot, or since the window was told.
    is_stale: AtomicBool,
    is_untold: AtomicBool,
    on_change: Mutex<Vec<OnChange>>,
    /// Wakes the work in the background.
    bell: Arc<Notify>,
    runtime: Handle,
    tickets: tasks::Tickets,
}

impl Drop for Inner {
    fn drop(&mut self) {
        // The work in the background sees that nobody is there any more, and ends.
        self.bell.notify_one();
    }
}

/// A panic in another thread must not take the memory away from the user.
fn open<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Keeper {
    /// Reads the files. A damaged file is set aside, never deleted, and named in `trouble`.
    /// Must be called inside a tokio runtime.
    pub fn open(o: Options) -> anyhow::Result<Keeper> {
        let runtime = Handle::try_current()?;
        let time = Time::of(o.world.now(), (o.clock)());
        let (all, trouble) = Everything::open(&o, &time)?;
        let inner = Inner {
            clock: o.clock,
            world: o.world,
            trouble,
            all: Mutex::new(all),
            view: Mutex::default(),
            is_stale: AtomicBool::new(true),
            is_untold: AtomicBool::new(false),
            on_change: Mutex::default(),
            bell: Arc::new(Notify::new()),
            tickets: tasks::Tickets::new(Duration::from_secs_f64(o.tuning.ticket_s.max(1.0))),
            runtime,
        };
        let keeper = Keeper { inner: Arc::new(inner) };
        keeper.inner.runtime.spawn(rounds::watch(Arc::downgrade(&keeper.inner), keeper.inner.bell.clone()));
        Ok(keeper)
    }

    fn time(&self) -> Time {
        Time::of(self.inner.world.now(), (self.inner.clock)())
    }

    /// Does something with all that is kept. What has to be told or asked goes out after the lock is given back.
    fn with<R>(&self, work: impl FnOnce(&mut Everything, &Time, &mut Out) -> R) -> R {
        let (time, mut out) = (self.time(), Out::default());
        let (result, bench) = {
            let mut all = open(&self.inner.all);
            let result = work(&mut all, &time, &mut out);
            (result, all.work.clone())
        };
        self.send(out, bench);
        result
    }

    fn send(&self, out: Out, bench: Option<Arc<Workbench>>) {
        if out.is_changed {
            self.inner.is_stale.store(true, Ordering::Release);
            self.inner.is_untold.store(true, Ordering::Release);
        }
        if out.is_changed || out.has_work {
            self.inner.bell.notify_one();
        }
        let Some(bench) = bench else { return };
        out.tells.iter().for_each(|(task, text)| bench.ask.tell(*task, text));
        for (task, card) in out.cards {
            self.inner.runtime.spawn(rounds::ask_about_card(self.clone(), bench.ask.clone(), task, card));
        }
    }

    /// After the brain has started: what background tasks and helpers work with.
    pub fn attach(&self, work: Workbench) {
        let question = self.with(|all, _, out| {
            all.work = Some(Arc::new(work));
            out.has_work = true;
            all.memory.reread()
        });
        // Somebody changed the memory file by hand while Glider was closed: was that the user?
        if let Some(question) = question {
            self.with(|_, _, out| out.cards.push((0, question)));
        }
    }

    /// `task`, `note`, `recall`, `helper`, `timer`. Goes to `Brain::start` in `more`.
    pub fn deck(&self) -> Arc<dyn Deck> {
        Arc::new(deck::MindDeck { keeper: self.clone() })
    }

    /// Commands of 8.1. Never waits for a model.
    pub fn order(&self, o: Order) -> Answer {
        let answer = orders::carry_out(self, o);
        self.tell_the_window();
        answer
    }

    /// Everything the window shows. Cheap: a finished snapshot, made again only after a change.
    pub fn view(&self) -> Arc<View> {
        // While a check is being read the old snapshot has to do, because the window must not wait.
        if self.inner.is_stale.load(Ordering::Acquire)
            && let Ok(mut all) = self.inner.all.try_lock()
        {
            self.inner.is_stale.store(false, Ordering::Release);
            let view = Arc::new(all.view(&self.time()));
            drop(all);
            *open(&self.inner.view) = view;
        }
        open(&self.inner.view).clone()
    }

    /// Called after a change, at most every 100 ms, and never while one of our locks is held.
    pub fn on_change(&self, f: Arc<dyn Fn() + Send + Sync>) {
        open(&self.inner.on_change).push(f);
    }

    fn tell_the_window(&self) {
        if self.inner.is_untold.swap(false, Ordering::AcqRel) {
            let listeners = open(&self.inner.on_change).clone();
            listeners.iter().for_each(|f| f());
        }
    }

    pub fn prefs(&self) -> Prefs {
        open(&self.inner.all).prefs.clone()
    }

    pub fn set_prefs(&self, p: Prefs) {
        self.with(|all, _, out| all.set_prefs(p, out));
        self.tell_the_window();
    }

    /// The app's own settings, whenever the user has changed them. They count from the next request on.
    pub fn settings(&self, s: &Settings) {
        self.with(|all, _, _| {
            all.settings = s.clone();
            all.model = None;
        });
    }

    /// What a service says about its own limits.
    pub fn meter(&self, m: ledger::Meter) {
        self.with(|all, _, out| {
            all.ledger.meter(m);
            out.is_changed = true;
        });
    }

    /// Unfinished tasks of last time. The app decides by `Prefs::after_restart`.
    pub fn unfinished(&self) -> Vec<TaskRow> {
        open(&self.inner.all).unfinished()
    }

    pub fn trouble(&self) -> Vec<String> {
        self.inner.trouble.clone()
    }

    /// Woken from sleep, network back, power changed.
    pub fn event(&self, e: Event) {
        self.with(|all, time, out| all.event(e, time, out));
    }

    /// Writes everything down. Waits at most a second.
    pub fn close(&self) {
        self.with(|all, time, _| all.close(time));
    }
}

#[cfg(test)]
mod keeper_tests;

#[cfg(test)]
mod tests {
    use glider_brain::mind::{Mind, Now};
    use glider_core::Scene;

    use super::*;

    #[tokio::test]
    async fn a_mind_opens_in_an_empty_folder_and_starts_cheap() {
        let home = std::env::temp_dir().join(format!("glider-mind-open-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let world = Arc::new(bench::StillWorld::default());
        let options = Options { home: home.clone(), settings: Settings::default(), clock: Arc::new(|| 0.0), world, tuning: tuning::Tuning::default() };
        let keeper = Keeper::open(options).unwrap();
        assert!(keeper.trouble().is_empty() && keeper.unfinished().is_empty());
        let (scene, mut now_lane) = (Scene::default(), None);
        for wanted in [Some(Settings::default().model.as_str()), None] {
            let now = Now { goal: 1, said: &[], scene: &scene, turns: 0, context: 0, tried: &[], signs: &[], lane: now_lane.as_ref() };
            let lane = keeper.advise(&now).lane;
            assert_eq!(lane.as_ref().map(|l| l.model.as_str()), wanted);
            now_lane = lane;
        }
        let told = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let count = told.clone();
        // The window reads the snapshot inside the call, so no lock may be held then.
        let window = keeper.clone();
        keeper.on_change(Arc::new(move || {
            let _ = window.view();
            count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }));
        keeper.set_prefs(Prefs { helpers: 9, ..Prefs::default() });
        assert_eq!((keeper.prefs().helpers, told.load(std::sync::atomic::Ordering::Relaxed)), (4, 1));
        keeper.close();
        let _ = std::fs::remove_dir_all(&home);
    }
}
