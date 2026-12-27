//! Who is measured against whom (MIND.md 11.2): plain loops, the brain without this crate, our mind, and
//! our mind with one part switched off. A part that brings nothing shows up here.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use glider_brain::mind::{Advice, After, Claim, Gate, Lane, Mind, NoMind, Now, Over, Said, Seen, Step, Tried};
use glider_core::{Effort, Scene, Settings, Usage};

use super::doors::Blind;
use super::drive::{QUICK, STRONG};
use super::pc::Pc;
use crate::attempt::{self, Book, May, Spot, Try};
use crate::state::{self, Restless};
use crate::tuning::Tuning;
use crate::world::World;
use crate::{Keeper, Options, words};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    /// The gate never holds anything back.
    Gate,
    /// The gate says no without the open ways.
    OpenWays,
    /// Nothing can be probed, so nothing is proven and no wall stands.
    Walls,
    /// "Done" is believed.
    DoneCheck,
    /// Never a new conversation, and nothing is taken back.
    GoingBack,
    /// Never the stronger model.
    Ladder,
    /// What was learned is forgotten over night.
    Learned,
}

pub const PARTS: [Part; 7] = [Part::Gate, Part::OpenWays, Part::Walls, Part::DoneCheck, Part::GoingBack, Part::Ladder, Part::Learned];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rival {
    Ours,
    /// Keeps everything in one conversation and believes "done".
    Plain,
    /// The same, and it may spend as much as our mind did on the same case.
    PlainMore,
    /// A plain loop that does not send the very same line again after it failed.
    BlocksExact,
    /// The brain as it is without this crate.
    BrainAlone,
    /// The record of attempts by itself: no plan, no memory, no page, no done check.
    BookOnly,
    Without(Part),
}

impl Rival {
    pub fn all() -> Vec<Rival> {
        let mut all = vec![Rival::Ours, Rival::Plain, Rival::PlainMore, Rival::BlocksExact, Rival::BrainAlone, Rival::BookOnly];
        all.extend(PARTS.map(Rival::Without));
        all
    }

    pub const fn name(self) -> &'static str {
        match self {
            Rival::Ours => "our mind",
            Rival::Plain => "plain loop",
            Rival::PlainMore => "plain loop, same spending as ours",
            Rival::BlocksExact => "plain loop, blocks exact repeats",
            Rival::BrainAlone => "our brain without the mind",
            Rival::BookOnly => "only our record of attempts",
            Rival::Without(Part::Gate) => "ours without the gate",
            Rival::Without(Part::OpenWays) => "ours without \"open:\"",
            Rival::Without(Part::Walls) => "ours without walls",
            Rival::Without(Part::DoneCheck) => "ours without the done check",
            Rival::Without(Part::GoingBack) => "ours without going back",
            Rival::Without(Part::Ladder) => "ours without the strong model",
            Rival::Without(Part::Learned) => "ours without learning over days",
        }
    }

    pub const fn is_ours(self) -> bool {
        matches!(self, Rival::Ours | Rival::BookOnly | Rival::Without(_))
    }
}

pub fn quick() -> Lane {
    Lane { model: QUICK.into(), effort: Effort::Low, fast: false }
}

/// Opens our mind on a folder of its own. The clock is the clock of the pretend PC.
pub fn open_keeper(pc: &Arc<Pc>, home: &Path, without: Option<Part>, tuning: Tuning) -> anyhow::Result<Keeper> {
    let world: Arc<dyn World> = if without == Some(Part::Walls) { Arc::new(Blind(pc.clone())) } else { pc.clone() };
    let clock = pc.clone();
    let settings = Settings { model: QUICK.into(), adviser: STRONG.into(), ..Settings::default() };
    Keeper::open(Options { home: home.to_path_buf(), settings, clock: Arc::new(move || clock.seconds()), world, tuning })
}

/// Lets everything through and believes everything.
pub struct Plain;

impl Mind for Plain {
    fn advise(&self, _: &Now) -> Advice {
        Advice::default()
    }
    fn dead_end(&self, _: &str, _: &str) -> Option<String> {
        None
    }
    fn tried(&self, _: &Tried) {}
    fn spent(&self, _: &Lane, _: &Usage) {}
    fn talked(&self, _: f32) {}
    fn over(&self, _: u64, _: Over) {}
}

/// Does not send the very same line again after it failed or did not do what was expected.
#[derive(Default)]
pub struct BlocksExact {
    failed: Mutex<BTreeSet<String>>,
    /// The line of the step that is running.
    now: Mutex<String>,
}

impl BlocksExact {
    fn key(s: &Step) -> String {
        format!("{} | {}", s.app, s.line)
    }
}

impl Mind for BlocksExact {
    fn advise(&self, _: &Now) -> Advice {
        Advice::default()
    }
    fn dead_end(&self, _: &str, _: &str) -> Option<String> {
        None
    }
    fn tried(&self, _: &Tried) {}
    fn spent(&self, _: &Lane, _: &Usage) {}
    fn talked(&self, _: f32) {}
    fn over(&self, _: u64, _: Over) {}
    fn gate(&self, s: &Step) -> Gate {
        let key = BlocksExact::key(s);
        if self.failed.lock().unwrap_or_else(PoisonError::into_inner).contains(&key) {
            return Gate::No(format!("FAILED: {} -> you have sent exactly this before and it failed. Do something else.", s.words));
        }
        *self.now.lock().unwrap_or_else(PoisonError::into_inner) = key;
        Gate::Go { step: 1, note: None }
    }
    fn saw(&self, a: &After) {
        let missed = match a.wanted {
            Some((_, _, now)) => !now,
            None => matches!(a.tried.seen, Seen::Failed | Seen::Nothing | Seen::CannotTell),
        };
        if missed && a.step > 0 {
            let key = self.now.lock().unwrap_or_else(PoisonError::into_inner).clone();
            self.failed.lock().unwrap_or_else(PoisonError::into_inner).insert(key);
        }
    }
}

/// `NoMind`, together with the two rules the live loop itself has: the third identical failure in a row is
/// left out, and "done" right after a step without effect is refused once.
pub struct BrainAlone {
    rules: NoMind,
    last: Mutex<Vec<(String, String, Seen)>>,
    refused_done: Mutex<bool>,
}

impl BrainAlone {
    pub fn new() -> BrainAlone {
        let strong = Lane { model: STRONG.into(), effort: Effort::Low, fast: false };
        BrainAlone { rules: NoMind { quick: quick(), strong }, last: Mutex::default(), refused_done: Mutex::default() }
    }
}

impl Mind for BrainAlone {
    fn advise(&self, now: &Now) -> Advice {
        self.rules.advise(now)
    }
    fn dead_end(&self, line: &str, app: &str) -> Option<String> {
        let last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        let same = |(l, a, seen): &&(String, String, Seen)| l == line && a == app && matches!(seen, Seen::Nothing | Seen::Failed);
        (last.iter().rev().take(2).filter(same).count() == 2).then(|| "it failed twice already".into())
    }
    fn tried(&self, t: &Tried) {
        self.last.lock().unwrap_or_else(PoisonError::into_inner).push((t.line.clone(), t.app.clone(), t.seen));
    }
    fn spent(&self, _: &Lane, _: &Usage) {}
    fn talked(&self, _: f32) {}
    fn over(&self, _: u64, _: Over) {}
    fn claims_done(&self, _: u64, _: &str, _: &Scene) -> Claim {
        let last = self.last.lock().unwrap_or_else(PoisonError::into_inner).last().cloned();
        let useless = last.filter(|(.., seen)| matches!(seen, Seen::Nothing | Seen::Failed | Seen::Partly));
        let mut refused = self.refused_done.lock().unwrap_or_else(PoisonError::into_inner);
        match useless {
            Some((line, ..)) if !std::mem::replace(&mut *refused, true) => {
                Claim::NotYet(format!("{line} had no effect. Look at the screen, or do it another way."))
            }
            _ => Claim::CannotProve(String::new()),
        }
    }
}

/// The record of attempts (chapter 1) by itself, joined to the brain in the shortest way. It shows what the
/// record brings without plans, memory and pages, and it could be measured before the rest was there.
pub struct BookOnly {
    pc: Arc<Pc>,
    inside: Mutex<Record>,
}

struct Record {
    book: Book,
    restless: Restless,
    steps: u64,
    running: HashMap<u64, Try>,
    /// The step that ended last, to notice its late effect.
    last: Option<u64>,
}

impl BookOnly {
    pub fn new(pc: Arc<Pc>) -> BookOnly {
        let record = Record { book: Book::new(Tuning::default(), Vec::new()), restless: Restless::default(), steps: 0, running: HashMap::new(), last: None };
        BookOnly { pc, inside: Mutex::new(record) }
    }

    fn inside(&self) -> std::sync::MutexGuard<'_, Record> {
        self.inside.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Mind for BookOnly {
    fn advise(&self, _: &Now) -> Advice {
        Advice::default()
    }
    fn dead_end(&self, _: &str, _: &str) -> Option<String> {
        None
    }
    fn tried(&self, _: &Tried) {}
    fn spent(&self, _: &Lane, _: &Usage) {}
    fn talked(&self, _: f32) {}
    fn over(&self, _: u64, _: Over) {}

    fn gate(&self, s: &Step) -> Gate {
        let mut all = self.inside();
        let version = self.pc.version(s.app);
        let before = state::prints(s.scene, attempt::target(s), version.as_deref(), &all.restless);
        let next = attempt::begin(s, &Spot { version, ..Spot::default() }, before);
        all.book.clock(self.pc.now(), self.pc.seconds());
        let may = all.book.may(&next, &|need| self.pc.probe(need));
        all.steps += 1;
        let step = all.steps;
        match may {
            May::Wait { ms } => return Gate::Wait { ms, why: "it is not ready yet".into() },
            May::No { dead, why, open, .. } => return Gate::No(words::failed(s.words, dead, &why, &open)),
            _ => {}
        }
        all.running.insert(step, next);
        match may {
            May::Ask { about, at } => Gate::Ask { step, question: words::sent_before(&about, &crate::when::clock(at, 330)) },
            May::Go { different } => Gate::Go { step, note: different.map(|d| words::changed_here(&d, s.words)) },
            _ => Gate::Go { step, note: None },
        }
    }

    fn saw(&self, a: &After) {
        let mut all = self.inside();
        let Some(what) = all.running.remove(&a.step) else { return };
        let item = a.scene.items.iter().find(|i| state::identity(a.scene, i) == what.object);
        let after = state::prints(a.scene, item, what.version.as_deref(), &all.restless);
        let done = attempt::end(what, a, after, self.pc.seconds());
        all.book.add(done);
        all.last = Some(a.step);
    }

    fn noticed(&self, _: u64, scene: &Scene) {
        let mut all = self.inside();
        let Some(step) = all.last else { return };
        let version = all.book.attempts().last().and_then(|a| a.what.version.clone());
        let now = state::prints(scene, None, version.as_deref(), &all.restless);
        all.book.look_again(step, now, None);
    }
}

/// Our mind with one part taken out from outside, so that the crate needs no switches for the bench.
pub struct Without {
    pub inner: Keeper,
    pub part: Part,
}

/// The text without the list of open ways.
fn no_ways(text: &str) -> String {
    match text.split_once("open: ") {
        Some((before, rest)) => {
            let after = rest.find('\n').map_or("", |end| &rest[end..]);
            format!("{}{after}", before.trim_end())
        }
        None => text.to_string(),
    }
}

impl Mind for Without {
    fn advise(&self, now: &Now) -> Advice {
        let mut advice = self.inner.advise(now);
        match self.part {
            Part::OpenWays => {
                advice.note = no_ways(&advice.note);
                advice.fresh = advice.fresh.map(|page| no_ways(&page));
            }
            Part::GoingBack => (advice.fresh, advice.undo) = (None, 0),
            Part::Ladder if now.lane.is_some() => advice.lane = None,
            _ => {}
        }
        advice
    }
    fn dead_end(&self, line: &str, app: &str) -> Option<String> {
        self.inner.dead_end(line, app)
    }
    fn tried(&self, t: &Tried) {
        self.inner.tried(t);
    }
    fn spent(&self, lane: &Lane, usage: &Usage) {
        self.inner.spent(lane, usage);
    }
    fn talked(&self, seconds: f32) {
        self.inner.talked(seconds);
    }
    fn over(&self, goal: u64, how: Over) {
        self.inner.over(goal, how);
    }
    fn remember(&self, what: &str) {
        self.inner.remember(what);
    }
    fn gate(&self, s: &Step) -> Gate {
        match (self.part, self.inner.gate(s)) {
            (Part::Gate, Gate::Go { step, .. }) => Gate::Go { step, note: None },
            (Part::Gate, _) => Gate::Go { step: 0, note: None },
            (Part::OpenWays, Gate::No(why)) => Gate::No(no_ways(&why)),
            (_, gate) => gate,
        }
    }
    fn sending(&self, step: u64) -> bool {
        step == 0 || self.inner.sending(step)
    }
    fn saw(&self, a: &After) {
        self.inner.saw(a);
    }
    fn claims_done(&self, goal: u64, text: &str, scene: &Scene) -> Claim {
        if self.part == Part::DoneCheck { Claim::CannotProve(String::new()) } else { self.inner.claims_done(goal, text, scene) }
    }
    fn said(&self, goal: u64, w: &Said) {
        self.inner.said(goal, w);
    }
    fn noticed(&self, goal: u64, scene: &Scene) {
        self.inner.noticed(goal, scene);
    }
}

#[test]
fn the_open_ways_can_be_taken_out() {
    assert_eq!(no_ways("FAILED: x -> dead: y. open: menu, keys\nrest"), "FAILED: x -> dead: y.\nrest");
    assert_eq!(no_ways("nothing"), "nothing");
    assert_eq!(Rival::all().len(), 6 + PARTS.len());
}
