//! The whole brain against a pretend PC and a pretend model. The clock is pretend too, so hours
//! pass in milliseconds. No window, no sound, no internet.

#[path = "../../examples/desk/mod.rs"]
pub mod desk;
mod exam;
mod games;
mod gaps;
mod listens;
mod loops;
mod memory;
mod rest;
mod review;
mod room;
mod safety;
mod speech;
mod tasks;

use std::collections::VecDeque;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use desk::{Desk, Stagehand, field, item, window};
use glider_core::*;
use glider_models::scripted::{Scripted, Turn};
use tokio::time::Instant;

use crate::mind::{Advice, After, Claim, Gate, Lane, Mind, NoMind, Now, Over, Step, Tried};
use crate::senses::{Local, Senses};
use crate::times::Moment;
use crate::{Body, Brain, Doors};

/// Everything a test needs to play a scene.
struct Stage {
    desk: Arc<Desk>,
    face: Arc<Stagehand>,
    model: Scripted,
    /// Every conversation that was opened, by model.
    opened: Arc<Mutex<Vec<Setup>>>,
    mind: Arc<Notes>,
    /// Where the user holds the mouse button down.
    mouse: Arc<Mutex<Option<Point>>>,
    brain: Brain,
    /// The other agent. None = there is none.
    agent: Arc<Mutex<Option<Work>>>,
    /// The Claude app runs with "bypass permissions".
    free: Arc<AtomicBool>,
    began: Instant,
}

/// What an agent does with its task, until it is stopped.
type Work = Arc<dyn Fn(String, Stop) -> Pin<Box<dyn Future<Output = Result<String, ChatError>> + Send>> + Send + Sync>;

type OpenDoor = Arc<dyn Fn() -> Box<dyn Chat> + Send + Sync>;

struct Helper(Work);

#[async_trait::async_trait]
impl Agent for Helper {
    async fn ask(&mut self, text: String, _: Option<Picture>, _: &mut (dyn FnMut(AgentNews) + Send), stop: &Stop) -> Result<String, ChatError> {
        (self.0)(text, stop.clone()).await
    }
}

/// A mind that writes down what it is told and else follows the fixed rules.
struct Notes {
    rules: NoMind,
    ready: Mutex<Vec<String>>,
    dead_end: Mutex<Option<(String, String)>>,
    tried: Mutex<Vec<Tried>>,
    over: Mutex<Vec<Over>>,
    remembered: Mutex<Vec<String>>,
    /// Answers for the next steps. When they are used up, the usual rules hold.
    gates: Mutex<VecDeque<Gate>>,
    claims: Mutex<VecDeque<Claim>>,
    undo: Mutex<u32>,
    helper: Mutex<Option<Lane>>,
    full_disk: AtomicBool,
    /// Every call about a step, in order.
    calls: Mutex<Vec<String>>,
    /// The names of the controls that the steps were about.
    items: Mutex<Vec<String>>,
    errors: Mutex<Vec<String>>,
}

impl Mind for Notes {
    fn advise(&self, now: &Now) -> Advice {
        let undo = if now.turns > 0 { std::mem::take(&mut *self.undo.lock().unwrap()) } else { 0 };
        Advice { ready: self.ready.lock().unwrap().clone(), undo, helper: self.helper.lock().unwrap().take(), ..self.rules.advise(now) }
    }
    fn dead_end(&self, line: &str, _: &str) -> Option<String> {
        self.dead_end.lock().unwrap().as_ref().filter(|(l, _)| l == line).map(|(_, why)| why.clone())
    }
    fn gate(&self, s: &Step) -> Gate {
        self.calls.lock().unwrap().push(format!("gate {} {:?} {}", s.words, s.risk, s.about));
        self.items.lock().unwrap().extend(s.item.map(|i| i.name.clone()));
        let usual = || self.dead_end(s.words, s.app).map_or(Gate::Go { step: 0, note: None }, Gate::No);
        self.gates.lock().unwrap().pop_front().unwrap_or_else(usual)
    }
    fn sending(&self, step: u64) -> bool {
        self.calls.lock().unwrap().push(format!("sending {step}"));
        !self.full_disk.load(Ordering::Relaxed)
    }
    fn saw(&self, a: &After) {
        let wanted = a.wanted.map(|(c, before, now)| format!(" wanted {c} {before} {now}")).unwrap_or_default();
        self.calls.lock().unwrap().push(format!("saw {} {} {:?}{wanted}", a.step, a.tried.line, a.tried.seen));
        self.errors.lock().unwrap().push(a.error.to_string());
        self.tried(a.tried);
    }
    fn claims_done(&self, _: u64, _: &str, _: &Scene) -> Claim {
        self.claims.lock().unwrap().pop_front().unwrap_or(Claim::CannotProve(String::new()))
    }
    fn tried(&self, t: &Tried) {
        self.tried.lock().unwrap().push(t.clone());
    }
    fn spent(&self, _: &Lane, _: &Usage) {}
    fn talked(&self, _: f32) {}
    fn over(&self, _: u64, how: Over) {
        self.over.lock().unwrap().push(how);
    }
    fn remember(&self, what: &str) {
        self.remembered.lock().unwrap().push(what.into());
    }
}

fn mail() -> Scene {
    window(
        "outlook",
        "New message",
        vec![field(1, "To", ""), field(2, "Subject", ""), field(3, "Body", ""), item(4, Kind::Button, "Send"), item(5, Kind::Button, "Attach"), item(6, Kind::Check, "Urgent")],
    )
}

fn stage(scene: Scene, answers: &[&str]) -> Stage {
    let turns = answers.iter().map(|text| Turn { usage: Usage { input: 100, output: 20, ..Usage::default() }, ..Turn::says(*text) });
    stage_with(scene, turns.collect(), Vec::new())
}

fn stage_with(scene: Scene, turns: Vec<Turn>, more: Vec<Arc<dyn Deck>>) -> Stage {
    let model = Scripted::new(turns);
    let door = model.clone();
    let began = Instant::now();
    // It is six in the evening when a test begins.
    let local = move || {
        let s = 18 * 3600 + began.elapsed().as_secs();
        Local { year: 2026, month: 12, day: 24, weekday: 4, hour: (s / 3600 % 24) as u16, minute: (s / 60 % 60) as u16, second: (s % 60) as u16 }
    };
    stage_on(Desk::new(scene), model, Arc::new(move || Box::new(door.clone())), more, Clocks::of(Arc::new(local)))
}

type Shown = Arc<dyn Fn() -> Local + Send + Sync>;

/// The clocks of a pretend PC.
struct Clocks {
    local: Shown,
    utc: Shown,
    home: Arc<dyn Fn(&Local) -> Local + Send + Sync>,
}

impl Clocks {
    /// A PC in India, where the clocks never change.
    fn of(local: Shown) -> Clocks {
        const AHEAD: i64 = 5 * 60 + 30;
        let move_by = |at: Local, minutes| Moment::of(&at).plus(minutes).shown(at.second);
        let wall = local.clone();
        Clocks { local, utc: Arc::new(move || move_by(wall(), -AHEAD)), home: Arc::new(move |utc| move_by(*utc, AHEAD)) }
    }
}

/// `chat` opens a conversation with whoever plays the model, and `clocks` are the ones on the wall.
fn stage_on(desk: Arc<Desk>, model: Scripted, chat: OpenDoor, more: Vec<Arc<dyn Deck>>, clocks: Clocks) -> Stage {
    let face = Arc::new(Stagehand::default());
    let lane = |model: &str| Lane { model: model.into(), effort: Effort::Low, fast: false };
    let mind = Arc::new(Notes {
        rules: NoMind { quick: lane(&Settings::default().model), strong: lane("claude-opus-5-6") },
        ready: Mutex::default(),
        dead_end: Mutex::default(),
        tried: Mutex::default(),
        over: Mutex::default(),
        remembered: Mutex::default(),
        gates: Mutex::default(),
        claims: Mutex::default(),
        undo: Mutex::default(),
        helper: Mutex::default(),
        full_disk: AtomicBool::new(false),
        calls: Mutex::default(),
        items: Mutex::default(),
        errors: Mutex::default(),
    });
    let (opened, began, mouse) = (Arc::new(Mutex::new(Vec::new())), Instant::now(), Arc::new(Mutex::new(None)));
    let (list, m1, m2) = (opened.clone(), mouse.clone(), mouse.clone());
    let agent: Arc<Mutex<Option<Work>>> = Arc::default();
    let their_work = agent.clone();
    let doors = Doors {
        library: None,
        imagine: None,
        // The exam can be sat with the app's own "bypass permissions" on.
        free: Arc::new(AtomicBool::new(std::env::var_os("EXAM_FREE").is_some())),
        chat: Arc::new(move |setup| {
            list.lock().unwrap().push(setup);
            Ok(chat())
        }),
        agent: Arc::new(move |_| match their_work.lock().unwrap().clone() {
            Some(work) => Ok(Box::new(Helper(work))),
            None => Err(ChatError::Other("no agent here".into())),
        }),
        mind: mind.clone(),
        clock: Arc::new(move || began.elapsed().as_secs_f64()),
    };
    let senses = Senses {
        local: clocks.local,
        utc: clocks.utc,
        home: clocks.home,
        pressed: Arc::new(move || *m1.lock().unwrap()),
        mouse: Arc::new(|| None),
        quiet_ms: Arc::new(move || if m2.lock().unwrap().is_some() { 0 } else { 60_000 }),
    };
    let free = doors.free.clone();
    let body = Body { eyes: desk.clone(), hands: desk.clone(), face: face.clone(), talk: face.clone() };
    let brain = Brain::start_with(body, Settings::default(), more, doors, senses);
    Stage { desk, face, model, opened, mind, mouse, brain, agent, free, began }
}

impl Stage {
    fn say(&self, words: &str) {
        self.brain.send(Command::Say(words.into()));
    }

    fn at(&self) -> f64 {
        self.began.elapsed().as_secs_f64()
    }

    async fn wait(&self, ms: u64) {
        tokio::time::sleep(Duration::from_millis(ms)).await;
    }

    /// Waits until something is true, at most a pretend minute.
    async fn until(&self, what: &str, is: impl Fn(&Stage) -> bool) {
        for _ in 0..6000 {
            if is(self) {
                return;
            }
            self.wait(10).await;
        }
        panic!("never happened: {what}\ndone: {:#?}\nseen: {:#?}\nmodel heard: {}", self.desk.log(), self.face.log(), self.told().join("\n-----\n"));
    }

    /// Like `until`, but while a step runs in real time, which holds the pretend clock.
    async fn soon(&self, is: impl Fn(&Stage) -> bool) {
        let real = std::time::Instant::now();
        while !is(self) && real.elapsed() < Duration::from_secs(20) {
            tokio::task::yield_now().await;
            std::thread::sleep(Duration::from_micros(200));
        }
        assert!(is(self), "{:#?}", self.face.log());
    }

    async fn over(&self) {
        let ends = |s: &Stage| s.face.log().iter().filter(|l| l.starts_with("DONE") || l.starts_with("TROUBLE")).count();
        let before = ends(self);
        self.until("the end of the task", |s| ends(s) > before).await;
    }

    /// Asks for something and waits for the end of it.
    async fn ask(&self, words: &str) {
        let ends = |s: &Stage| s.face.log().iter().filter(|l| l.starts_with("DONE") || l.starts_with("TROUBLE")).count();
        let before = ends(self);
        self.say(words);
        self.until("the end of the task", |s| ends(s) > before).await;
    }

    /// The text of every message the model got.
    fn told(&self) -> Vec<String> {
        let text = |inputs: &Vec<Input>| inputs.iter().filter_map(|i| if let Input::Text(t) = i { Some(t.as_str()) } else { None }).collect::<Vec<_>>().join("\n");
        self.model.heard().iter().map(text).collect()
    }

    fn done(&self) -> Vec<String> {
        self.desk.log()
    }

    fn heard(&self, h: Heard) {
        self.brain.hear(h);
    }
}
