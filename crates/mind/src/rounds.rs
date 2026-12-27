//! What happens without the user: writing down, waking, rounds of standing goals, helpers (MIND.md 4.5, 4.8, 6).
//! Watching costs no model call. Only a round that has begun asks a model.

use std::sync::{Arc, Weak};
use std::time::{Duration, SystemTime};

use glider_core::{ChatError, Deck, Scene, Setup, Stop, Usage};
use tokio::sync::Notify;

use crate::attempt::Met;
use crate::check::{Check, Found, on_screen};
use crate::goal::{Goal, State, Wake};
use crate::helper::{self, Job, Narrow, Report};
use crate::inside::{Everything, Out, Time, write, write_plan, write_slot, write_view};
use crate::ladder::{self, Dial};
use crate::ledger::{Cache, Row, What};
use crate::log::{Entry, Kind as LogKind, Log};
use crate::tasks::{self, Kind, Task};
use crate::tuning::{cut, tokens};
use crate::{AskUser, Inner, Keeper, Workbench, timer};

/// Changes within this time are written, and told to the window, as one.
const TOGETHER: Duration = Duration::from_millis(100);
/// How often something is looked at that nobody announces: a file, a program, a wall.
const LOOK: Duration = Duration::from_secs(2);
/// The longest sleep until a planned time, because the wall clock can be moved.
const SLEEP: Duration = Duration::from_secs(30);
/// A new helper or round starts only with this much free memory and this little load (6.4). Guesses.
const FREE_MB: u64 = 2_048;
const BUSY: f32 = 0.80;

/// Runs as long as somebody has the keeper. Holds nothing while it waits.
pub async fn watch(mind: Weak<Inner>, bell: Arc<Notify>) {
    let mut wait: Option<Duration> = None;
    loop {
        match wait {
            Some(time) => tokio::select! {
                () = bell.notified() => {}
                () = tokio::time::sleep(time) => {}
            },
            None => bell.notified().await,
        }
        if mind.strong_count() == 0 {
            return;
        }
        tokio::time::sleep(TOGETHER).await;
        let Some(inner) = mind.upgrade() else { return };
        wait = Keeper { inner }.look_around().await;
    }
}

impl Keeper {
    /// Writes down, tells the window, starts what is due. Gives the time until the next look; None = nothing to
    /// wait for.
    async fn look_around(&self) -> Option<Duration> {
        let needs_scene = self.with(|all, t, _| {
            all.flush(t);
            all.sleeping().any(|task| task.goal.wake.iter().any(|w| matches!(w, Wake::Screen(_) | Wake::Opened(_))))
        });
        self.tell_the_window();
        let scene = if needs_scene {
            let world = self.inner.world.clone();
            // A window that hangs must not stop the clock.
            tokio::task::spawn_blocking(move || world.scene()).await.ok().flatten()
        } else {
            None
        };
        let (due, wait) = self.with(|all, t, out| all.wake_up(scene.as_ref(), t, out));
        for id in due {
            self.inner.runtime.spawn(round(self.clone(), id));
        }
        wait
    }

    /// Starts a helper and gives its number at once. Err = why not, in words for the model.
    pub fn start_helper(&self, kind: Kind, order: &str, places: Vec<String>, check: &str) -> Result<u64, String> {
        let (id, bench, setup, job, stop) = self.with(|all, t, out| all.new_helper(kind, order, places, check, t, out))?;
        let deck: Arc<dyn Deck> = Arc::new(Narrow { inner: bench.deck.clone(), kind, task: id, tickets: self.inner.tickets.clone() });
        let keeper = self.clone();
        self.inner.runtime.spawn(async move {
            let report = work(&bench, setup, deck, &job, &stop).await;
            keeper.with(|all, t, out| all.helper_is_back(id, &job, &report, t, out));
        });
        Ok(id)
    }

    /// "By the way, what is …?": one call beside the running work. The answer goes to the user, not into the thread.
    pub fn ask_aside(&self, question: &str) -> Result<(), String> {
        let question = question.to_string();
        let (bench, setup, about) = self.with(|all, _, _| {
            let bench = all.work.clone().ok_or("I can't ask anybody yet.")?;
            let mut setup = all.setup(Dial::Low, String::new());
            setup.system = "You answer a short question on the side, while other work goes on. At most three spoken sentences, no lists. If you do not know, say so.".into();
            let about = all.current().map(|t| format!("(Meanwhile the user's job is: {})\n", t.goal.title)).unwrap_or_default();
            Ok::<_, String>((bench, setup, about))
        })?;
        let keeper = self.clone();
        self.inner.runtime.spawn(async move {
            let model = setup.model.clone();
            let mut quiet = |_| {};
            let answer = match (bench.chat)(setup) {
                Ok(mut chat) => chat.turn(vec![glider_core::Input::Text(format!("{about}{question}"))], &mut quiet, &Stop::new()).await,
                Err(e) => Err(e),
            };
            let (text, used) = match answer {
                Ok(reply) => (reply.text.trim().to_string(), reply.usage),
                Err(e) => (trouble_in_words(&e), Usage::default()),
            };
            keeper.with(|all, t, out| {
                all.count(all.current.unwrap_or(0), &model, What::Helper, used, t);
                out.tells.push((all.current.unwrap_or(0), text));
                out.is_changed = true;
            });
        });
        Ok(())
    }
}

/// Reads a card to the user. Only a yes keeps it.
pub async fn ask_about_card(keeper: Keeper, ask: Arc<dyn AskUser>, task: u64, card: String) {
    let choices = ["Yes".to_string(), "No".to_string()];
    let answer = ask.ask(task, &card, &choices, &Stop::new()).await;
    keeper.with(|all, t, out| {
        match answer.as_deref().map(|a| a.trim().to_lowercase()) {
            Some(yes) if yes.starts_with("yes") => {
                let kept = all.memory.confirm(&card, t.wall);
                all.tell_kept(&kept, t, out);
            }
            Some(_) => all.memory.refuse(&card),
            // Nobody answered: it is not kept, and nobody is asked again.
            None => return,
        }
        out.is_changed = true;
    });
}

async fn work(bench: &Workbench, setup: Setup, deck: Arc<dyn Deck>, job: &Job, stop: &Stop) -> Report {
    let setup = Setup { system: helper::system(&*deck), ..setup };
    match (bench.chat)(setup) {
        Ok(mut chat) => helper::run(&mut *chat, deck, job, stop).await,
        Err(e) => Report { open: vec![trouble_in_words(&e)], trouble: Some(e), ..Report::default() },
    }
}

/// One round of a standing goal, or a job that goes on behind the scenes.
async fn round(keeper: Keeper, id: u64) {
    let Some(start) = keeper.with(|all, t, _| all.begin_round(id, t)) else { return };
    let report = match start {
        Start::Tell(text) => Report { notes: vec![text], in_form: true, ..Report::default() },
        Start::Work { bench, setup, job, stop } => {
            let deck: Arc<dyn Deck> = Arc::new(Narrow { inner: bench.deck.clone(), kind: Kind::Do, task: id, tickets: keeper.inner.tickets.clone() });
            work(&bench, setup, deck, &job, &stop).await
        }
    };
    keeper.with(|all, t, out| all.round_is_over(id, &report, t, out));
}

pub enum Start {
    /// Only a sentence for the user. No model.
    Tell(String),
    Work { bench: Arc<Workbench>, setup: Setup, job: Job, stop: Stop },
}

fn trouble_in_words(e: &ChatError) -> String {
    match e {
        ChatError::Key(_) => "The service does not accept the key.".into(),
        ChatError::Money(_) => "The plan's limit is reached.".into(),
        ChatError::Busy(_) => "The service is busy.".into(),
        ChatError::Offline(_) => "There is no internet.".into(),
        ChatError::Full => "It was too much for the model.".into(),
        ChatError::Stopped => "It was stopped.".into(),
        ChatError::Other(what) => cut(what, 160),
    }
}

impl Everything {
    fn sleeping(&self) -> impl Iterator<Item = &Task> {
        self.tasks.values().filter(|t| t.goal.state == State::Asleep && !t.is_working)
    }

    /// Which sleeping goals have to work now, and when to look again.
    fn wake_up(&mut self, scene: Option<&Scene>, t: &Time, out: &mut Out) -> (Vec<u64>, Option<Duration>) {
        let ids: Vec<u64> = self.sleeping().map(|task| task.goal.id).collect();
        let (mut due, mut wait) = (Vec::new(), None::<Duration>);
        for id in ids {
            let (is_due, next) = self.look_at_wakes(id, scene, t);
            let next = if is_due && !self.may_start(id) {
                Some(LOOK * 3)
            } else if is_due {
                due.push(id);
                self.mark_begun(id, t);
                out.is_changed = true;
                None
            } else {
                next
            };
            wait = [wait, next].into_iter().flatten().min();
        }
        (due, wait)
    }

    fn look_at_wakes(&mut self, id: u64, scene: Option<&Scene>, t: &Time) -> (bool, Option<Duration>) {
        let is_over: Vec<u64> = self.tasks.values().filter(|t| !t.is_live()).map(|t| t.goal.id).collect();
        let (world, makes_up) = (self.world.clone(), self.prefs.make_up_missed);
        let known = |id: &u64| self.tasks.contains_key(id);
        let ended = |task: &u64| is_over.contains(task) || !known(task);
        let Some(task) = self.tasks.get(&id) else { return (false, None) };
        let last = task.slot.unwrap_or(t.wall);
        let look = |wake: &Wake| match wake {
            Wake::Changed(path) => std::fs::metadata(path).and_then(|m| m.modified()).is_ok_and(|at| at > last),
            Wake::Screen(what) => is_on_screen(what, scene),
            Wake::Opened(app) => scene.is_some_and(|s| s.window.iter().chain(&s.others).any(|w| crate::recipe::program(&w.app) == crate::recipe::program(app))),
            Wake::After(other) => ended(other),
            Wake::Met(need) => world.probe(need) == Met::Yes,
            Wake::At(_) | Wake::Every { .. } => false,
        };
        let (mut is_due, mut wait, mut now) = (false, None::<Duration>, Vec::new());
        for (n, wake) in task.goal.wake.iter().enumerate() {
            let is_true = tasks::is_due(wake, last, t.wall, &look);
            // A condition counts when it becomes true, or the same open window would start round after round.
            let was_true = matches!(wake, Wake::Screen(_) | Wake::Opened(_)) && task.was_true.get(n).copied().unwrap_or(false);
            is_due |= is_true && !was_true;
            now.push(is_true);
            let next = match tasks::next_time(wake, last) {
                Some(at) => at.duration_since(t.wall).unwrap_or_default().clamp(Duration::from_millis(200), SLEEP),
                None => LOOK,
            };
            wait = [wait, Some(next)].into_iter().flatten().min();
        }
        // A round missed while the PC slept is made up only if the user wants that.
        let is_late = task.goal.wake.iter().any(|w| tasks::next_time(w, last).is_some_and(|at| t.wall.duration_since(at).is_ok_and(|late| late > Duration::from_secs(600))));
        let skips = is_due && is_late && !makes_up;
        if let Some(task) = self.tasks.get_mut(&id) {
            task.was_true = now;
            if skips {
                task.slot = task.goal.wake.first().map(|w| tasks::newest_time(w, last, t.wall));
                return (false, Some(LOOK));
            }
        }
        (is_due, wait)
    }

    /// Whether there is room for one more: a reminder always, work only with a door to a model and a calm PC.
    fn may_start(&self, id: u64) -> bool {
        let is_reminder = self.tasks.get(&id).is_some_and(|t| t.goal.done.is_empty() && timer::reminder(&t.goal.title).is_some());
        is_reminder && self.work.is_some() || self.room_for_a_helper().is_ok()
    }

    fn room_for_a_helper(&self) -> Result<Arc<Workbench>, String> {
        let bench = self.work.clone().ok_or("no helper can be started yet")?;
        let running = self.tasks.values().filter(|t| t.is_working).count();
        let most = self.prefs.helpers.min(self.tuning.helpers.1);
        if running >= usize::from(most) {
            return Err(format!("{running} helpers are at work already, and that is the limit"));
        }
        if self.is_offline {
            return Err("there is no internet".into());
        }
        let load = self.world.load();
        if !self.prefs.background_on(load.battery, load.plugged) {
            return Err("the battery is low, so only the main work goes on".into());
        }
        if load.free_mb < FREE_MB {
            return Err(format!("only {} MB of memory are free", load.free_mb));
        }
        if load.cpu >= BUSY {
            return Err("the PC is busy".into());
        }
        Ok(bench)
    }

    /// The round belongs to a planned time. That is written down first, so a crash does not run it twice.
    fn mark_begun(&mut self, id: u64, t: &Time) {
        let Some(task) = self.tasks.get_mut(&id) else { return };
        task.is_working = true;
        task.goal.round += 1;
        let last = task.slot.unwrap_or(t.wall);
        let slot = task.goal.wake.iter().find(|w| matches!(w, Wake::Every { .. })).map_or(t.wall, |w| tasks::newest_time(w, last, t.wall));
        task.slot = Some(slot);
        task.goal.wake.retain(|w| !matches!(w, Wake::At(at) if *at <= t.wall) && !matches!(w, Wake::After(_) | Wake::Met(_)));
        task.goal.state = if task.goal.wake.is_empty() { State::Running } else { State::Asleep };
        write_slot(task, slot, t);
        write_plan(task, t);
    }

    fn begin_round(&mut self, id: u64, t: &Time) -> Option<Start> {
        let scene = Scene::default();
        let task = self.tasks.get(&id)?;
        if let Some(text) = timer::reminder(&task.goal.title).filter(|_| task.goal.done.is_empty() && task.steps == 0) {
            return Some(Start::Tell(text));
        }
        let bench = self.work.clone()?;
        let task = self.tasks.get_mut(&id)?;
        // A round is a small job with the page, and nothing of the rounds before.
        let page = crate::inside::page_of(task, &scene, t, &self.tuning);
        let part = task.goal.current().map(|p| p.what.clone()).unwrap_or_else(|| task.goal.words().last().unwrap_or_default().to_string());
        let checks: Vec<String> = task.goal.done.iter().map(|d| d.check.to_string()).collect();
        let job = Job {
            kind: Kind::Do,
            goal: if task.goal.parts.is_empty() { part } else { format!("{part}. The whole job:\n{page}") },
            limits: task.goal.limits.iter().map(|l| l.say.clone()).collect(),
            check: checks.join(" and "),
            places: Vec::new(),
            ruled_out: task.book.ruled_out(true).into_iter().take(5).collect(),
            lines: 10,
        };
        let (dial, stop) = (task.goal.dial, task.stop.clone());
        let setup = self.setup(dial, String::new());
        Some(Start::Work { bench, setup, job, stop })
    }

    pub fn setup(&self, dial: Dial, system: String) -> Setup {
        let lane = ladder::first(dial, &self.lanes());
        Setup { model: lane.model, system, tools: Vec::new(), screen: false, web: false, adviser: None, effort: lane.effort, fast: false, max_output: 4_000 }
    }

    /// A strong, fresh pair of eyes for `check`, the quick model for the rest (6.2).
    fn setup_for(&self, kind: Kind) -> Setup {
        let lanes = self.lanes();
        let mut setup = self.setup(Dial::Low, String::new());
        if kind == Kind::Check && !lanes.strong.is_empty() {
            (setup.model, setup.effort) = (lanes.strong, glider_core::Effort::Medium);
        }
        setup
    }

    pub fn count(&mut self, id: u64, model: &str, what: What, used: Usage, t: &Time) {
        let row = Row {
            at: t.at.clone(),
            task: id,
            part: 0,
            what,
            thread: 0,
            door: String::new(),
            model: model.into(),
            effort: Dial::Low,
            used,
            ms: 0,
            cache: Cache::NotTold,
        };
        let is_private = self.tasks.get(&id).map_or(self.is_private, |t| t.goal.private);
        let _ = self.ledger.add(row, is_private);
    }

    fn round_is_over(&mut self, id: u64, report: &Report, t: &Time, out: &mut Out) {
        out.is_changed = true;
        out.has_work = true;
        let model = self.lanes().quick;
        if report.calls > 0 {
            self.count(id, &model, What::Work, report.used, t);
        }
        let world = self.world.clone();
        let look = |c: &Check| world.check(c, &Scene::default());
        let is_reset = self.ledger.seen().meters.iter().filter_map(|m| m.resets).find(|at| *at > t.wall);
        let Some(task) = self.tasks.get_mut(&id) else { return };
        task.is_working = false;
        task.used += report.used;
        task.calls += report.calls;
        if !task.is_live() {
            return;
        }
        if let Some(later) = report.trouble.as_ref().and_then(|e| again_at(e, t.wall, is_reset, self.prefs.go_on_at_reset)) {
            // The door was shut. The same round comes again, and nobody has to be told about a short pause.
            task.goal.wake.push(Wake::At(later));
            task.goal.state = State::Asleep;
            write_plan(task, t);
            return;
        }
        let claim = task.goal.claims_done(&task.items, &[], &look);
        let text = report_in_words(report);
        let is_news = text != task.last_report;
        task.quiet_rounds = if is_news { 0 } else { task.quiet_rounds + 1 };
        task.last_report.clone_from(&text);
        if task.quiet_rounds >= 3
            && let Some(slower) = task.goal.wake.iter().find_map(tasks::slower)
        {
            task.goal.wake.retain(|w| !matches!(w, Wake::Every { .. }));
            task.goal.wake.push(slower.clone());
            task.quiet_rounds = 0;
            out.tells.push((id, format!("Nothing new three times, so I look less often: {}.", timer::spoken(&slower, t.wall, t.wall))));
        }
        write(task, Entry::new(LogKind::Check, &t.at, &cut(&text, 600)));
        let sleeps_on = !task.goal.wake.is_empty();
        let is_reminder = report.calls == 0;
        if is_news || is_reminder {
            let said = if is_reminder { text.clone() } else { format!("{}: {text}", cut(&task.goal.title, 40)) };
            out.tells.push((id, said));
            if let Some(news) = &mut self.away {
                news.push(text);
            }
        }
        if sleeps_on {
            task.goal.state = State::Asleep;
            write_plan(task, t);
            write_view(task);
            return;
        }
        let state = match claim {
            glider_brain::mind::Claim::Proven => State::Proven,
            glider_brain::mind::Claim::CannotProve(_) if report.open.is_empty() => State::Finished,
            _ => State::NoWay,
        };
        self.finish(id, state, t, out);
    }

    // ------------------------------------------------------------ helpers

    #[allow(clippy::type_complexity)]
    fn new_helper(&mut self, kind: Kind, order: &str, places: Vec<String>, check: &str, t: &Time, out: &mut Out) -> Result<(u64, Arc<Workbench>, Setup, Job, Stop), String> {
        let bench = self.room_for_a_helper()?;
        let own = self.current.and_then(|id| self.tasks.get(&id)).filter(|t| t.is_live());
        let most = own.map_or(self.tuning.helpers.0, |task| task.goal.dial.helpers());
        let working = self.tasks.values().filter(|t| t.is_working && t.parent == self.current).count();
        if own.is_some() && working >= usize::from(most) {
            return Err(if most == 0 { "the user wants this done with little effort, so do it yourself".into() } else { format!("{working} helpers are at work already") });
        }
        let limits: Vec<String> = own.iter().flat_map(|t| &t.goal.limits).map(|l| l.say.clone()).collect();
        let ruled_out = own.map(|t| t.book.ruled_out(true)).unwrap_or_default();
        let stop = own.map_or_else(Stop::new, |t| t.stop.child_token());
        let (parent, is_private) = (own.map(|t| t.goal.id), own.map_or(self.is_private, |t| t.goal.private));
        let folder = own.and_then(|t| t.log.folder()).map(|f| f.join("helpers"));
        self.highest += 1;
        let id = self.highest;
        let log = match folder.filter(|_| !is_private) {
            Some(folder) => Log::open(&folder.join(id.to_string())).unwrap_or_else(|_| Log::private()),
            None => Log::private(),
        };
        let mut goal = Goal::new(id, 0, order, t.wall, Dial::Low);
        goal.private = is_private;
        let mut task = Task::new(goal, log, crate::attempt::Book::new(self.tuning.clone(), Vec::new()), t.run, stop.clone());
        (task.parent, task.is_working) = (parent, true);
        write_plan(&mut task, t);
        self.tasks.insert(id, task);
        out.is_changed = true;
        let job = Job { kind, goal: order.into(), limits, check: check.into(), places, ruled_out: ruled_out.into_iter().take(5).collect(), lines: 8 };
        Ok((id, bench, self.setup_for(kind), job, stop))
    }

    /// The report goes to the model that asked for it, or to the user if that job is over.
    fn helper_is_back(&mut self, id: u64, job: &Job, report: &Report, t: &Time, out: &mut Out) {
        let model = self.setup_for(job.kind).model;
        let Some(task) = self.tasks.get_mut(&id) else { return };
        let (parent, was_stopped) = (task.parent, !task.is_live() || task.stop.is_cancelled());
        (task.used, task.calls) = (report.used, report.calls);
        // Its usage belongs to the job that wanted it.
        self.count(parent.unwrap_or(id), &model, What::Helper, report.used, t);
        let state = match () {
            () if was_stopped => State::Stopped,
            () if report.in_form && report.open.is_empty() => State::Finished,
            () => State::NoWay,
        };
        let text = report_for_model(id, report);
        if let Some(task) = self.tasks.get_mut(&id) {
            write(task, Entry::new(LogKind::Check, &t.at, &text));
        }
        self.finish(id, state, t, out);
        if was_stopped {
            return;
        }
        match parent.and_then(|p| self.tasks.get_mut(&p)) {
            Some(boss) if boss.is_live() => {
                boss.used += report.used;
                boss.written += u64::from(tokens(&text));
                boss.notes_to_model.push(text);
            }
            _ => out.tells.push((id, cut(&report_in_words(report), 600))),
        }
    }
}

/// When a round comes again after the door to the model was shut. None = it makes no sense to wait.
fn again_at(e: &ChatError, now: SystemTime, reset: Option<SystemTime>, waits_for_plan: bool) -> Option<SystemTime> {
    let after = |seconds: u64| Some(now + Duration::from_secs(seconds));
    match e {
        ChatError::Busy(seconds) => after(u64::from(*seconds).clamp(5, 3_600)),
        ChatError::Offline(_) => after(300),
        ChatError::Money(_) if waits_for_plan => reset.or_else(|| after(3_600)),
        _ => None,
    }
}

fn is_on_screen(what: &str, scene: Option<&Scene>) -> bool {
    let cond = glider_brain::lines::read_line(&format!("expect {what}"));
    match (cond, scene) {
        (Ok(glider_brain::lines::Line::Expect { cond }), Some(scene)) => matches!(on_screen(&cond, scene), Found::Yes(_)),
        _ => false,
    }
}

/// For the ear: what was made, and what is open.
fn report_in_words(r: &Report) -> String {
    let mut parts = Vec::new();
    if !r.made.is_empty() {
        parts.push(format!("Made: {}.", r.made.join(", ")));
    }
    if !r.notes.is_empty() {
        parts.push(r.notes.join(" "));
    }
    if !r.open.is_empty() {
        parts.push(format!("Still open: {}.", r.open.join(", ")));
    }
    if parts.is_empty() { "Done.".into() } else { parts.join(" ") }
}

/// For the model: at most about 500 tokens. What a helper says is the word of a model, not a proof.
fn report_for_model(id: u64, r: &Report) -> String {
    let form = if r.in_form { "" } else { " gave no report in the asked form" };
    let list = |name: &str, all: &[String]| if all.is_empty() { String::new() } else { format!("\n{name}: {}", all.join("\n  ")) };
    cut(&format!("helper {id}{form}:{}{}{}", list("made", &r.made), list("found", &r.notes), list("open", &r.open)), 2_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shut_door_is_tried_again_at_the_right_time() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        let after = |e: ChatError, waits| again_at(&e, now, None, waits).map(|at| at.duration_since(now).unwrap().as_secs());
        assert_eq!(after(ChatError::Busy(20), true), Some(20));
        assert_eq!(after(ChatError::Offline(String::new()), true), Some(300));
        assert_eq!(after(ChatError::Money(String::new()), true), Some(3_600));
        assert_eq!(after(ChatError::Money(String::new()), false), None, "the user does not want to wait for the plan");
        assert_eq!(after(ChatError::Key(String::new()), true), None);
        let reset = now + Duration::from_secs(77);
        assert_eq!(again_at(&ChatError::Money(String::new()), now, Some(reset), true), Some(reset));
    }

    #[test]
    fn reports_are_short_and_honest() {
        let r = Report { made: vec!["a.pdf".into()], open: vec!["the last page".into()], notes: vec!["x".repeat(3_000)], ..Report::default() };
        let text = report_for_model(4, &r);
        assert!(text.starts_with("helper 4 gave no report in the asked form:\nmade: a.pdf") && text.chars().count() <= 2_001);
        assert_eq!(report_in_words(&Report::default()), "Done.");
        assert_eq!(report_in_words(&Report { made: vec!["a.pdf".into()], open: vec!["page 3".into()], ..Report::default() }), "Made: a.pdf. Still open: page 3.");
    }
}
