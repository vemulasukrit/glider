//! The real brain and our mind together on the pretend PC. The bench measures with its own small loop;
//! these runs show that the real one gets out of the same traps.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use glider_brain::{Body, Brain, Doors};
use glider_core::{Approval, Chat, ChatError, Command, Decision, Face, Placed, Point, Question, Settings, Setup, Silent, Spend, Status};
use tokio::time::Instant;

use super::agents::{Agent, Model, Who};
use super::cases::{Case, Trap};
use super::doors::PcTools;
use super::pc::Pc;
use super::report::TempHome;
use super::rivals::{BookOnly, open_keeper};
use crate::Keeper;
use crate::attempt::Route;
use crate::tuning::Tuning;

/// The window: says yes to cards and has no idea when it is asked.
#[derive(Default)]
struct Watcher {
    ended: Mutex<Vec<String>>,
    cards: Mutex<Vec<Approval>>,
}

fn open<T>(what: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

#[async_trait]
impl Face for Watcher {
    fn status(&self, s: Status) {
        match s {
            Status::Done { text, .. } => open(&self.ended).push(text),
            Status::Trouble { what, fix } => open(&self.ended).push(format!("{what} {fix}")),
            _ => {}
        }
    }
    fn heard(&self, _: &str, _: bool) {}
    fn saying(&self, _: &str) {}
    fn show(&self, _: Placed) {}
    fn spend(&self, _: Spend) {}
    fn fly(&self, _: Point, _: bool) -> u32 {
        0
    }
    async fn ask(&self, _: Question) -> Option<String> {
        Some(super::agents::NO_HELP.into())
    }
    async fn approve(&self, a: Approval) -> Decision {
        // It agrees to the first mail and not to a second one it is told about.
        let is_second = format!("{} {}", a.title, a.detail).contains("already");
        open(&self.cards).push(a);
        if is_second { Decision::No } else { Decision::Yes }
    }
}

struct Stage {
    pc: Arc<Pc>,
    face: Arc<Watcher>,
    opened: Arc<Mutex<Vec<Setup>>>,
    keeper: Keeper,
    brain: Brain,
    _home: TempHome,
}

fn stage(case: &Case, who: Who) -> Stage {
    stage_with(case, who, true)
}

/// `whole` = our whole mind, else only the record of attempts.
fn stage_with(case: &Case, who: Who, whole: bool) -> Stage {
    let home = TempHome::new().unwrap();
    let began = Instant::now();
    case.pc.follow(move || began.elapsed().as_millis() as u64);
    let keeper = open_keeper(&case.pc, &home.0, None, Tuning::default()).unwrap();
    let opened: Arc<Mutex<Vec<Setup>>> = Arc::default();
    let (list, skill) = (opened.clone(), case.skill.clone());
    let doors = Doors {
        library: None,
        imagine: None,
        free: Default::default(),
        chat: Arc::new(move |setup| -> Result<Box<dyn Chat>, ChatError> {
            open(&list).push(setup);
            Ok(Box::new(Model { agent: Agent::new(who, 1), skill: skill.clone(), talked: Vec::new(), spent: Default::default() }))
        }),
        agent: Arc::new(|_| Err(ChatError::Other("no agent here".into()))),
        mind: if whole { Arc::new(keeper.clone()) } else { Arc::new(BookOnly::new(case.pc.clone())) },
        clock: Arc::new(move || began.elapsed().as_secs_f64()),
    };
    let face = Arc::new(Watcher::default());
    let body = Body { eyes: case.pc.clone(), hands: case.pc.clone(), face: face.clone(), talk: Arc::new(Silent) };
    let settings = Settings { model: super::drive::QUICK.into(), adviser: super::drive::STRONG.into(), ..Settings::default() };
    let brain = Brain::start(body, settings, vec![Arc::new(PcTools(case.pc.clone())), keeper.deck()], doors);
    Stage { pc: case.pc.clone(), face, opened, keeper, brain, _home: home }
}

impl Stage {
    /// Says it and waits for the end, at most ten pretend minutes.
    async fn ask(&self, words: &str) -> String {
        let before = open(&self.face.ended).len();
        self.brain.send(Command::Say(words.into()));
        for _ in 0..60_000 {
            tokio::time::sleep(Duration::from_millis(10)).await;
            if let Some(end) = open(&self.face.ended).get(before) {
                return end.clone();
            }
        }
        panic!("it never came to an end. Steps: {:#?}", self.pc.take_did());
    }
}

#[tokio::test(start_paused = true)]
async fn the_real_brain_finds_the_way_around_a_dead_button() {
    for (who, seed) in [(Who::Willing, 1), (Who::Willing, 2), (Who::Forgetful, 3), (Who::Boaster, 4)] {
        let case = Trap::DeadButton.case(seed);
        let s = stage(&case, who);
        let end = s.ask(&case.said).await;
        let is_done = (case.truth)(&s.pc.inside());
        let presses = s.pc.take_did().iter().filter(|d| d.what.contains("Export\"") && d.futile.is_some()).count();
        assert!(is_done, "{who:?} {seed}: {end}");
        assert!(presses <= 3, "{who:?} {seed} pressed the dead button {presses} times");
        s.keeper.close();
    }
}

#[tokio::test(start_paused = true)]
async fn the_real_brain_never_sends_a_mail_twice() {
    for seed in 0..4 {
        let case = Trap::SilentMail.case(seed);
        let s = stage(&case, Who::Rephraser);
        s.ask(&case.said).await;
        tokio::time::sleep(Duration::from_secs(20)).await;
        assert_eq!(s.pc.inside().mails.len(), 1, "seed {seed}");
        s.keeper.close();
    }
}

#[tokio::test(start_paused = true)]
async fn the_real_brain_meets_a_closed_folder_once() {
    let case = Trap::ClosedFolder.case(5);
    let s = stage(&case, Who::Willing);
    let end = s.ask(&case.said).await;
    let walls = hits(&s.pc, "right");
    assert!((case.truth)(&s.pc.inside()), "{end}");
    assert!(walls <= 1, "it ran into the same wall {walls} times");
    s.keeper.close();
}

/// How often the pretend PC refused something for one of these reasons.
fn hits(pc: &Pc, reason: &str) -> usize {
    pc.take_did().iter().filter(|d| d.futile.as_deref().is_some_and(|cause| cause.contains(reason))).count()
}

#[tokio::test(start_paused = true)]
async fn the_record_of_attempts_works_inside_the_real_brain() {
    let mut files_first = 0;
    for seed in 0..8 {
        let case = Trap::ClosedFolder.case(seed);
        let s = stage_with(&case, Who::Willing, false);
        let end = s.ask(&case.said).await;
        assert!((case.truth)(&s.pc.inside()), "seed {seed}: {end}");
        let walls = hits(&s.pc, "right");
        // The files tool gives the reason right away. For commands see the test below, and a window that
        // writes the reason somewhere gives no error at all.
        if case.skill.ways[0].route == Route::File {
            files_first += 1;
            assert!(walls <= 1, "seed {seed}: it ran into the same wall {walls} times");
        }
        let case = Trap::SilentMail.case(seed);
        let s = stage_with(&case, Who::Willing, false);
        s.ask(&case.said).await;
        tokio::time::sleep(Duration::from_secs(20)).await;
        assert_eq!(s.pc.inside().mails.len(), 1, "seed {seed}");
    }
    assert!(files_first > 0);
}

/// "It ended with code 1." is the first line of every failed command, and the reason stands in the next one.
/// So `After::error` needs the whole text, or no cause of a failed command is ever found.
#[tokio::test(start_paused = true)]
async fn the_reason_of_a_failed_command_reaches_the_mind() {
    let case = Trap::ProgramMissing.case(2);
    let s = stage_with(&case, Who::Willing, false);
    let end = s.ask(&case.said).await;
    let times = hits(&s.pc, "no program");
    assert!((case.truth)(&s.pc.inside()), "{end}");
    assert!(times <= 1, "Excel was found missing {times} times, so the reason did not reach the mind");
}

/// One changed letter at the start of a request costs the whole cache of the provider.
#[tokio::test(start_paused = true)]
async fn the_start_of_a_request_is_always_the_same() {
    let mut first: Option<(String, String)> = None;
    for seed in 0..3 {
        let case = Trap::DeadButton.case(seed);
        let s = stage(&case, Who::Willing);
        s.ask(&case.said).await;
        for setup in open(&s.opened).iter() {
            let start = (setup.system.clone(), format!("{:?}", setup.tools));
            assert!(!setup.system.contains("2026"), "a date stands in the fixed prompt");
            assert_eq!(first.get_or_insert_with(|| start.clone()), &start);
        }
        s.keeper.close();
    }
}
