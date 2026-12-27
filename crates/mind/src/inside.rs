//! All that the mind keeps, behind one lock. Here a task begins, is written down, and ends.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use glider_brain::lines::Line;
use glider_core::{Scene, Settings, Stop};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::attempt::{Attempt, Ban, Book, Class, Exact, Need, Prints, Route, Sort, Sure, Try, Verdict};
use crate::check::Check;
use crate::find::{Doc, DocKind, Index};
use crate::goal::{Goal, Items, State, Wake};
use crate::ladder::{Dial, Lanes};
use crate::ledger::Ledger;
use crate::log::{Entry, Kind, Log, Sent, effect};
use crate::memory::{Kept, Memory};
use crate::page::{self, Around, Fill};
use crate::prefs::Prefs;
use crate::recipe::{Recipes, Run};
use crate::state::Restless;
use crate::tasks::Task;
use crate::tuning::{Tuning, cut, tokens};
use crate::world::World;
use crate::{Event, Options, RecipeRow, TaskRow, TimerRow, View, Workbench, timer, when};

/// Ended tasks that stay in memory, for "what did you try?" and "forget that".
const ENDED_KEPT: usize = 10;
/// Within this time the same mail for the same words is the same wish. A guess.
const SAME_WISH: Duration = Duration::from_secs(12 * 3_600);
/// Steps that were let through and not told about yet. A step the user said no to in time is dropped later.
const RUNNING_KEPT: usize = 64;

/// One moment on both clocks.
pub struct Time {
    pub wall: SystemTime,
    /// The clock the brain uses, in seconds.
    pub run: f64,
    /// `when::stamp`
    pub at: String,
}

impl Time {
    pub fn of(wall: SystemTime, run: f64) -> Time {
        Time { wall, run, at: when::stamp(wall, when::offset(wall)) }
    }
}

/// What has to happen after the lock was given back.
#[derive(Default)]
pub struct Out {
    /// For the user, by task.
    pub tells: Vec<(u64, String)>,
    /// Cards of the memory that need a yes.
    pub cards: Vec<(u64, String)>,
    /// The window shows something else now.
    pub is_changed: bool,
    /// The background has something to do.
    pub has_work: bool,
}

/// A step that was let through and is not told about yet.
pub struct Running {
    pub task: u64,
    pub what: Try,
    pub line: Line,
    /// Of the control, to find it again.
    pub name: String,
    pub kind: Option<glider_core::Kind>,
    pub can_undo: bool,
    pub site: String,
    /// The user has said yes to going over his own limit.
    pub over_budget: bool,
}

/// A task of an earlier run, as far as it is needed without reading its log again.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Old {
    pub folder: String,
    pub id: u64,
    /// Of its log, to see whether this is still true.
    pub bytes: u64,
    pub title: String,
    pub state: State,
    pub words: String,
    pub apps: String,
    pub rest: String,
    pub at: String,
    pub done: u32,
    pub all: Option<u32>,
    pub sleeps: bool,
    /// What may have been sent: the effect, when, and the step.
    pub open: Vec<(String, String, String)>,
}

/// A job that goes on when the user says so, or presses "go on".
pub struct Adopt {
    pub task: u64,
    /// The words with which the brain gets it.
    pub said: String,
    /// What is told behind the page.
    pub note: String,
}

/// What the next request of the user has to be, beside what he says.
#[derive(Default)]
pub struct Next {
    pub plan_first: bool,
    /// Keep going until every check holds.
    pub is_goal: bool,
    /// Without anything of the conversation before.
    pub is_fresh: bool,
    pub dial: Option<Dial>,
    /// A recipe that the user has started from the list, with the words it is started with.
    pub recipe: Option<(String, String)>,
    pub adopt: Option<Adopt>,
    /// A plan that came before the request it is for.
    pub plan: Option<Value>,
}

pub struct Everything {
    pub home: PathBuf,
    pub settings: Settings,
    /// Chosen by voice for now. The next change of the settings ends it.
    pub model: Option<String>,
    pub tuning: Tuning,
    pub world: Arc<dyn World>,
    pub prefs: Prefs,
    pub memory: Memory,
    pub index: Index,
    pub recipes: Recipes,
    pub ledger: Ledger,
    pub restless: Restless,
    /// By our own number, which no other task ever had, also not before a restart.
    pub tasks: BTreeMap<u64, Task>,
    /// The number of the brain, which starts again at every start, and ours.
    pub numbers: HashMap<u64, u64>,
    /// The task the user talks to.
    pub current: Option<u64>,
    pub old: Vec<Old>,
    pub highest: u64,
    pub steps: u64,
    pub running: BTreeMap<u64, Running>,
    /// New and changed bans, with the log they come from, until they are written down.
    pub lessons: Vec<(Ban, String)>,
    pub next: Next,
    pub is_private: bool,
    pub told_cards: HashSet<String>,
    /// Programs whose version was compared with the recipes.
    pub versions: HashSet<String>,
    pub work: Option<Arc<Workbench>>,
    /// Since when nobody uses the PC, and what was finished meanwhile.
    pub away: Option<Vec<String>>,
    pub is_offline: bool,
    pub is_closed: bool,
}

impl Everything {
    pub fn open(o: &Options, t: &Time) -> anyhow::Result<(Everything, Vec<String>)> {
        let (prefs, bad_prefs) = Prefs::load(&o.home, &o.settings);
        let (mut memory, bad_cards) = Memory::open(&o.home, o.tuning.clone())?;
        memory.switch(prefs.remembers());
        memory.allow_sensitive(prefs.sensitive);
        let (recipes, bad_recipes) = Recipes::open(&o.home);
        let (ledger, bad_usage) = Ledger::open(&o.home, t.wall);
        let old = read_old(&o.home);
        let highest = old.iter().map(|o| o.id).max().unwrap_or(0);
        let mut all = Everything {
            home: o.home.clone(),
            settings: o.settings.clone(),
            model: None,
            tuning: o.tuning.clone(),
            world: o.world.clone(),
            prefs,
            memory,
            index: Index::default(),
            recipes,
            ledger,
            restless: Restless::default(),
            tasks: BTreeMap::new(),
            numbers: HashMap::new(),
            current: None,
            old,
            highest,
            // Steps of different runs must not share a number: a crash is known by it.
            steps: 0,
            running: BTreeMap::new(),
            lessons: Vec::new(),
            next: Next::default(),
            is_private: false,
            told_cards: HashSet::new(),
            versions: HashSet::new(),
            work: None,
            away: None,
            is_offline: false,
            is_closed: false,
        };
        all.fill_index(t);
        let bad_timers = all.wake_timers(t);
        let trouble = bad_prefs.into_iter().chain(bad_cards).chain(bad_recipes).chain(bad_usage).chain(bad_timers).collect();
        Ok((all, trouble))
    }

    // ------------------------------------------------------------ what can be found

    fn fill_index(&mut self, t: &Time) {
        let old: Vec<Doc> = self.old.iter().filter(|o| !o.words.is_empty()).map(|o| o.doc(t.wall)).collect();
        for doc in self.memory.docs().into_iter().chain(self.recipes.docs(t.wall)).chain(old) {
            self.index.put(doc);
        }
    }

    /// After the memory or the recipes have changed.
    pub fn index_again(&mut self, t: &Time) {
        for doc in self.memory.docs().into_iter().chain(self.recipes.docs(t.wall)) {
            self.index.put(doc);
        }
    }

    // ------------------------------------------------------------ settings

    pub fn set_prefs(&mut self, p: Prefs, out: &mut Out) {
        let p = p.in_bounds();
        if let Err(e) = p.save(&self.home) {
            out.tells.push((0, format!("I could not save the settings: {e}")));
        }
        self.memory.switch(p.remembers());
        self.memory.allow_sensitive(p.sensitive);
        self.prefs = p;
        out.is_changed = true;
        out.has_work = true;
    }

    pub fn lanes(&self) -> Lanes {
        let quick = self.model.clone().unwrap_or_else(|| self.settings.model.clone());
        Lanes { quick, strong: self.settings.adviser.clone(), highest: self.prefs.highest }
    }

    /// Whether the user wants to be told about recipes and have new ones made.
    pub fn uses_recipes(&self) -> bool {
        self.prefs.recipes && self.prefs.remembers()
    }

    // ------------------------------------------------------------ tasks

    pub fn task(&mut self, brain: u64) -> Option<&mut Task> {
        let id = self.numbers.get(&brain)?;
        self.tasks.get_mut(id)
    }

    /// The task that a tool call or a command of the user is about.
    pub fn current(&mut self) -> Option<&mut Task> {
        let id = self.current?;
        self.tasks.get_mut(&id).filter(|t| t.is_live())
    }

    /// The newest task that did something, also when it has ended.
    pub fn newest(&self) -> Option<&Task> {
        self.current.and_then(|id| self.tasks.get(&id)).or_else(|| self.tasks.values().rev().find(|t| t.steps > 0))
    }

    /// Makes a task with a folder and a log of its own. The folder has no words in its name: whoever wants
    /// something forgotten must not find it there.
    pub fn new_task(&mut self, words: &str, asked: Option<Dial>, t: &Time) -> u64 {
        // The bans of the task before have to stand in the memory before the next one reads them.
        self.learn(t);
        self.highest += 1;
        let id = self.highest;
        let goal = Goal::new(id, 0, words, t.wall, self.prefs.dial(asked));
        let log = if self.is_private { Ok(Log::private()) } else { Log::open(&self.home.join("tasks").join(folder_name(id, t.wall))) };
        // Without a log the task still works. Only a restart would not know about it.
        let log = log.unwrap_or_else(|_| Log::private());
        let mut book = Book::new(self.tuning.clone(), self.memory.bans());
        book.clock(t.wall, t.run);
        let mut task = Task::new(Goal { private: self.is_private, ..goal }, log, book, t.run, Stop::new());
        self.steps = self.steps.max(task.log.last_step());
        if words.is_empty() {
            task.goal.said.clear();
        } else {
            write(&mut task, Entry::new(Kind::Said, &t.at, words));
        }
        write_plan(&mut task, t);
        self.tasks.insert(id, task);
        self.drop_ended();
        id
    }

    /// Only the newest ended tasks stay in memory.
    fn drop_ended(&mut self) {
        let ended: Vec<u64> = self.tasks.iter().filter(|(_, t)| !t.is_live()).map(|(id, _)| *id).collect();
        for id in ended.iter().take(ended.len().saturating_sub(ENDED_KEPT)) {
            if let Some(mut task) = self.tasks.remove(id) {
                let _ = task.log.flush();
            }
            self.numbers.retain(|_, ours| ours != id);
        }
    }

    pub fn let_go(&mut self, running: Running) -> u64 {
        self.steps += 1;
        self.running.insert(self.steps, running);
        while self.running.len() > RUNNING_KEPT {
            self.running.pop_first();
        }
        self.steps
    }

    /// The end of a task: what it was worth is written down, for the user and for the next time.
    pub fn finish(&mut self, id: u64, how: State, t: &Time, out: &mut Out) {
        let Some(task) = self.tasks.get_mut(&id) else { return };
        if !task.is_live() && task.ended.is_some() {
            return;
        }
        task.end(how, t.run);
        write(task, Entry::state(how, &t.at));
        write_plan(task, t);
        // Nobody goes on with this log, so the next start must not take its end for a crash.
        write(task, Entry::new(Kind::Bye, &t.at, ""));
        let _ = task.log.flush();
        write_view(task);
        let is_private = task.goal.private;
        if is_private {
            // It began before the user wanted it private.
            throw_away(task);
        }
        if how == State::Proven {
            let _ = self.ledger.confirmed(id, t.wall, is_private);
        }
        if task.calls == 0 && matches!(how, State::Proven | State::Finished) {
            let _ = self.ledger.without_model(t.wall, is_private);
        }
        self.learn_way(id, how, t);
        if let Some(old) = self.tasks.get(&id).and_then(summary) {
            self.index.put(old.doc(t.wall));
        }
        self.learn(t);
        out.is_changed = true;
        out.has_work = true;
    }

    /// A run of a recipe moves it up or down, and a proven task may become one.
    fn learn_way(&mut self, id: u64, how: State, t: &Time) {
        let Some(task) = self.tasks.get_mut(&id) else { return };
        let seconds = (t.run - task.since) as f32;
        if let Some((recipe, began)) = task.recipe.take() {
            let won = matches!(how, State::Proven | State::Finished);
            let _ = self.recipes.ended(&recipe, won);
            if won {
                let _ = self.recipes.took(&recipe, (t.run - began) as f32);
            }
            return;
        }
        let steps = task.ways.take().unwrap_or_default();
        let is_wanted = how == State::Proven && !task.goal.private && task.goal.wake.is_empty() && !steps.is_empty();
        if !is_wanted || !(self.prefs.recipes && self.prefs.remembers()) {
            return;
        }
        let app = task.book.attempts().iter().rev().find(|a| !a.what.app.is_empty()).map(|a| full_name(&a.what)).unwrap_or_default();
        let needs = task.goal.needs.iter().map(crate::cause::says).collect();
        let log = log_name(task);
        let said = task.goal.said.first().map(|(_, words)| words.clone()).unwrap_or_default();
        if let Ok(Some(new)) = self.recipes.learn(Run { said, app, needs, steps, seconds, log }, t.wall) {
            let docs = self.recipes.docs(t.wall);
            docs.into_iter().filter(|d| d.id == new).for_each(|doc| self.index.put(doc));
        }
    }

    /// Writes new bans into the memory. Not in the gate and not after each step, because it writes a file.
    pub fn learn(&mut self, t: &Time) {
        if self.lessons.is_empty() {
            return;
        }
        let lessons = std::mem::take(&mut self.lessons);
        if !self.prefs.learn {
            return;
        }
        let mut by_log: BTreeMap<String, Vec<Ban>> = BTreeMap::new();
        for (ban, log) in lessons {
            by_log.entry(log).or_default().push(ban);
        }
        for (log, bans) in by_log {
            // A file that somebody holds open is written with the next lesson.
            let _ = self.memory.learn(&bans, &log, t.wall);
        }
    }

    // ------------------------------------------------------------ the page

    /// Everything a new conversation has to know. Counts as its beginning.
    pub fn new_page(&mut self, id: u64, scene: &Scene, t: &Time) -> String {
        let Some(task) = self.tasks.get_mut(&id) else { return String::new() };
        let page = page_of(task, scene, t, &self.tuning);
        task.thread += 1;
        task.part_done = false;
        task.asked_for_values = false;
        task.fill = Fill { page: tokens(&page).into(), ..Fill::default() };
        task.written += u64::from(tokens(&page));
        write(task, Entry::new(Kind::Thread, &t.at, ""));
        page
    }

    // ------------------------------------------------------------ earlier runs

    /// Timers and standing goals go on by themselves after a start. All other jobs wait for the user.
    fn wake_timers(&mut self, t: &Time) -> Vec<String> {
        let sleeping: Vec<Old> = self.old.iter().filter(|o| o.sleeps && !o.state.is_over()).cloned().collect();
        let mut trouble = Vec::new();
        for old in sleeping {
            if let Err(e) = self.take_up(&old, t) {
                trouble.push(format!("\"{}\" cannot go on: {e}", cut(&old.title, 40)));
            }
        }
        trouble
    }

    /// Opens the log of an earlier task and goes on with it.
    pub fn take_up(&mut self, old: &Old, t: &Time) -> std::io::Result<u64> {
        let log = Log::open(&self.home.join("tasks").join(&old.folder))?;
        let nothing = || std::io::Error::new(std::io::ErrorKind::InvalidData, "its log says nothing about what it was for");
        let (goal, notes) = Goal::from_log(&log, t.wall, t.run)?.ok_or_else(nothing)?;
        let mut book = Book::new(self.tuning.clone(), self.memory.bans());
        book.clock(t.wall, t.run);
        remember_steps(&mut book, &log, goal.round);
        let slot = log.entries().iter().rev().find_map(|e| when::read_stamp(e.more["slot"].as_str()?));
        self.steps = self.steps.max(log.last_step());
        let mut task = Task::new(goal, log, book, t.run, Stop::new());
        task.items = task.log.read_items();
        (task.notes, task.slot) = (notes, slot);
        task.goal.id = old.id;
        self.tasks.insert(old.id, task);
        self.old.retain(|o| o.id != old.id);
        Ok(old.id)
    }

    pub fn unfinished(&self) -> Vec<TaskRow> {
        let mut out: Vec<TaskRow> = self.old.iter().filter(|o| !o.state.is_over() && !o.sleeps).map(Old::row).collect();
        out.sort_by_key(|row| std::cmp::Reverse(row.id));
        out
    }

    /// Whether this may have gone out in another task, and nobody knows what came of it (4.4). Gives the time.
    pub fn sent_elsewhere(&self, mark: &str, not_in: u64, now: SystemTime) -> Option<SystemTime> {
        let wanted = effect(mark);
        // A task that came to its end has told the user what is not sure, and the same mail tomorrow morning is a
        // new wish. But the same words a moment later are a second try.
        let counts = |is_over: bool, at: SystemTime| !is_over || now.duration_since(at).is_ok_and(|age| age < SAME_WISH);
        let of_old = self.old.iter().flat_map(|o| o.open.iter().map(|e| (o.state.is_over(), e)));
        let of_old = of_old.filter(|(_, (old, ..))| old == wanted).find_map(|(over, (_, at, _))| when::read_stamp(at).filter(|at| counts(over, *at)));
        of_old.or_else(|| {
            let others = self.tasks.iter().filter(|(id, _)| **id != not_in);
            let mut open = others.flat_map(|(_, t)| t.log.unclear().into_iter().map(|e| (!t.is_live(), e))).filter(|(_, e)| !e.mark.is_empty() && effect(&e.mark) == wanted);
            open.find_map(|(over, e)| when::read_stamp(&e.at).filter(|at| counts(over, *at)))
        })
    }

    // ------------------------------------------------------------ the window

    pub fn view(&mut self, t: &Time) -> View {
        self.ledger.new_day(t.wall);
        let is_timer = |task: &&Task| task.goal.wake.iter().any(|w| !matches!(w, Wake::Met(_)));
        let mut cards = self.memory.rows();
        for card in &mut cards {
            card.used = self.index.times_used(&card.id);
        }
        let recipe = |r: &crate::recipe::Recipe| RecipeRow {
            id: r.id.clone(),
            name: r.title.clone(),
            say: r.say.first().cloned().unwrap_or_default(),
            steps: r.steps.len() as u32,
            seconds: r.seconds,
        };
        let timer = |task: &Task| TimerRow {
            id: task.goal.id,
            name: task.goal.title.clone(),
            when: task.goal.wake.iter().map(|w| timer::spoken(w, task.slot.unwrap_or(t.wall), t.wall)).collect::<Vec<_>>().join(" and "),
            on: task.goal.state != State::Paused,
        };
        View {
            // The task that only holds the steps of rules has no words and is nobody's job.
            tasks: self.tasks.values().filter(|t| !t.goal.said.is_empty()).map(|task| task.row(t.run)).collect(),
            thread: self.newest().map(|t| t.fill.clone()).unwrap_or_default(),
            usage: self.ledger.seen(),
            cards,
            recipes: self.recipes.all().iter().map(recipe).collect(),
            timers: self.tasks.values().filter(|t| t.is_live()).filter(is_timer).map(timer).collect(),
        }
    }

    // ------------------------------------------------------------ events and the end

    pub fn event(&mut self, e: Event, t: &Time, out: &mut Out) {
        out.has_work = true;
        match e {
            Event::Slept { seconds } => {
                let after = if seconds < 3_600 { "sleep".into() } else { format!("a break of {} hours", seconds.div_ceil(3_600)) };
                self.look_again_after(&after);
            }
            Event::Online => self.is_offline = false,
            Event::Offline => self.is_offline = true,
            // The load of the PC is asked for before anything starts, so there is nothing to keep here.
            Event::Battery { .. } => {}
            Event::Quiet => {
                self.away.get_or_insert_default();
                self.tidy_up(t, out);
            }
            Event::UserBack => {
                if let Some(news) = self.away.take().filter(|n| !n.is_empty()) {
                    out.tells.push((0, format!("While you were away: {}", news.join(" "))));
                }
            }
        }
    }

    /// Finished parts are read again, and the model hears about the break with the next message (4.5).
    fn look_again_after(&mut self, after: &str) {
        let world = self.world.clone();
        for task in self.tasks.values_mut().filter(|t| t.is_live() && t.calls > 0 && t.goal.wake.is_empty()) {
            let look = |c: &Check| world.check(c, &Scene::default());
            let undone = task.goal.look_before_trusting(&task.items, &look);
            let unclear: Vec<String> = task.log.unclear().iter().map(|e| e.way.clone()).collect();
            task.fresh = Some(crate::words::going_on(&crate::words::Break { after, undone: &undone, files: &[], unclear: &unclear }));
        }
    }

    /// Slow work for a moment in which nobody waits.
    fn tidy_up(&mut self, t: &Time, out: &mut Out) {
        self.learn(t);
        if self.memory.save().is_err() {
            out.tells.push((0, "I could not write down what I should remember. Is the disk full?".into()));
        }
        if let Some(question) = self.memory.reread() {
            out.cards.push((0, question));
        }
        self.delete_old(t);
        self.index_again(t);
    }

    /// Finished tasks are deleted after the time the user has chosen.
    fn delete_old(&mut self, t: &Time) {
        if self.prefs.keep_days == 0 {
            return;
        }
        let most = u64::from(self.prefs.keep_days) * 86_400;
        let folder = self.home.join("tasks");
        let is_too_old = |o: &Old| o.state.is_over() && when::read_stamp(&o.at).and_then(|at| t.wall.duration_since(at).ok()).is_some_and(|age| age.as_secs() > most);
        let (gone, kept): (Vec<Old>, Vec<Old>) = std::mem::take(&mut self.old).into_iter().partition(is_too_old);
        self.old = kept;
        for old in gone {
            self.index.remove(&old.folder);
            // If a file is open somewhere, the next quiet moment tries again after a restart.
            let _ = std::fs::remove_dir_all(folder.join(&old.folder));
        }
    }

    /// Writes down what waits in memory. Called every 200 ms while there is something.
    pub fn flush(&mut self, t: &Time) {
        for task in self.tasks.values_mut() {
            let _ = task.log.flush();
        }
        self.learn(t);
    }

    pub fn close(&mut self, t: &Time) {
        self.is_closed = true;
        self.learn(t);
        let _ = self.memory.save();
        for task in self.tasks.values_mut() {
            // An ended task has said goodbye already.
            if task.is_live() {
                write_plan(task, t);
                write(task, Entry::new(Kind::Bye, &t.at, ""));
                write_view(task);
            }
            let _ = task.log.flush();
        }
        let now: Vec<Old> = self.tasks.values().filter_map(summary).collect();
        // Nothing more is written, and the next start may open the same logs.
        self.tasks.clear();
        self.running.clear();
        let mut old = self.old.clone();
        old.retain(|o| now.iter().all(|n| n.folder != o.folder));
        old.extend(now);
        save_old(&self.home, &old);
    }

    /// The same words out of everything that was ever written, and out of what is in memory. False = a file
    /// could not be changed, for example because another program holds it open.
    pub fn forget(&mut self, words: &[String], t: &Time) -> bool {
        if words.is_empty() {
            return true;
        }
        self.index.forget(words);
        let mut is_all_gone = self.recipes.forget(words).is_ok();
        // It may hold the words, and it is only there to save time.
        let _ = std::fs::remove_file(self.home.join(OLD_TASKS));
        for task in self.tasks.values_mut() {
            is_all_gone &= forget_in(task, words, t);
        }
        let open: HashSet<PathBuf> = self.tasks.values().filter_map(|t| t.log.folder().map(Path::to_path_buf)).collect();
        let folder = self.home.join("tasks");
        for old in &mut self.old {
            let path = folder.join(&old.folder);
            if !open.contains(&path) {
                is_all_gone &= Log::look(&path).and_then(|mut log| log.forget(words)).is_ok();
            }
            if let Some(new) = read_one(&folder, &old.folder) {
                *old = new;
            }
        }
        self.next = Next::default();
        is_all_gone
    }
}

fn forget_in(task: &mut Task, words: &[String], t: &Time) -> bool {
    let _ = task.log.flush();
    let is_gone = task.log.forget(words).is_ok();
    if let Ok(Some((goal, notes))) = Goal::from_log(&task.log, t.wall, t.run) {
        let (id, state) = (task.goal.id, task.goal.state);
        task.goal = goal;
        (task.goal.id, task.goal.state, task.notes) = (id, state, notes);
    } else {
        task.goal.title = crate::find::without(&task.goal.title, words);
        task.goal.said.retain(|(_, said)| !words.iter().any(|w| crate::find::mentions(said, w)));
        task.notes.retain(|n| !words.iter().any(|w| crate::find::mentions(&format!("{} {}", n.name, n.is), w)));
    }
    if task.log.folder().is_some() {
        task.items = task.log.read_items();
    }
    if !task.is_live() {
        // Its record holds the way of each step, and nobody needs it any more.
        task.book = Book::new(Tuning::default(), Vec::new());
    }
    let holds = |text: &String| words.iter().any(|w| crate::find::mentions(text, w));
    task.files.retain(|f| !holds(f));
    task.touched.retain(|f| !holds(f));
    task.notes_to_model.retain(|n| !holds(n));
    task.seen = None;
    is_gone
}

// ---------------------------------------------------------------- writing

/// A line that nobody has to wait for. If the disk refuses, the work goes on, and only `sending` says no.
pub fn write(task: &mut Task, entry: Entry) {
    let _ = task.log.add(entry, false);
}

/// The planned time of the last round, so that a restart does not run it again. On the disk before it begins.
pub fn write_slot(task: &mut Task, slot: SystemTime, t: &Time) {
    let more = serde_json::json!({ "slot": when::stamp(slot, when::offset(slot)) });
    let _ = task.log.add(Entry { more, ..Entry::new(Kind::Thread, &t.at, "") }, true);
}

pub fn write_plan(task: &mut Task, t: &Time) {
    let entry = Entry::plan(&task.goal, &t.at);
    write(task, entry);
}

/// A task that became private in the middle: its folder goes, and nothing more is written.
fn throw_away(task: &mut Task) {
    if let Some(folder) = task.log.folder().map(Path::to_path_buf) {
        task.log = Log::private();
        let _ = std::fs::remove_dir_all(folder);
    }
}

/// `goal.md`, for people. Small tasks have no plan, so there is nothing to read.
pub fn write_view(task: &Task) {
    if let Some(folder) = task.log.folder()
        && !(task.goal.parts.is_empty() && task.goal.wake.is_empty())
    {
        let _ = glider_core::paths::save(&folder.join("goal.md"), task.goal.text(&task.items).as_bytes());
    }
}

/// `tasks/2026-12-24-001/log.jsonl`, as the source of a ban or a recipe.
pub fn log_name(task: &Task) -> String {
    let folder = task.log.folder().and_then(|f| f.file_name()).map(|n| n.to_string_lossy().into_owned());
    folder.map(|f| format!("tasks/{f}/log.jsonl")).unwrap_or_default()
}

/// `excel 16.0`
pub fn full_name(what: &Try) -> String {
    what.version.as_ref().map_or_else(|| what.app.clone(), |v| format!("{} {v}", what.app))
}

pub fn page_of(task: &mut Task, scene: &Scene, t: &Time, tuning: &Tuning) -> String {
    let screen = scene.window.as_ref().map(|w| format!("{} / {}", w.app, cut(&w.title, 60))).unwrap_or_default();
    let unclear: Vec<String> = task.log.unclear().iter().filter(|e| e.class != Some(Class::Plain)).map(|e| e.way.clone()).collect();
    let around = Around { items: Some(&task.items), screen: &screen, half_done: &[], files: &task.files, unclear: &unclear, now: Some(t.run) };
    page::write_with(&task.goal, &task.book, &task.notes, &around, tuning)
}

fn folder_name(id: u64, at: SystemTime) -> String {
    let w = when::wall(at, when::offset(at));
    format!("{:04}-{:02}-{:02}-{id:03}", w.year, w.month, w.day)
}

/// The steps of a log, as far as they matter for what comes next: what failed, and what was sent.
fn remember_steps(book: &mut Book, log: &Log, round: u32) {
    let entries = log.entries();
    let marks: HashSet<&str> = entries.iter().map(|e| e.mark.as_str()).filter(|m| !m.is_empty()).collect();
    for mark in marks {
        let sent = |happened, step: u64, at: Option<SystemTime>| {
            let entry = entries.iter().rev().find(|e| e.step == step && e.kind == Kind::Planned)?;
            Some((happened, entry.way.clone(), at.or_else(|| when::read_stamp(&entry.at))?))
        };
        let known = match log.sent(mark) {
            Sent::Never => None,
            Sent::Unknown { step } => sent(None, step, None),
            Sent::Yes { step, at } => sent(Some(true), step, Some(at)),
        };
        if let Some((happened, about, at)) = known {
            book.settle(mark, happened, &about, at);
        }
    }
    let seen = entries.iter().rev().filter(|e| e.kind == Kind::Seen).take(200).collect::<Vec<_>>();
    for attempt in seen.into_iter().rev().filter_map(|e| attempt_of(e, round)) {
        book.add(attempt);
    }
}

/// A step as its log tells it. Of what it was about only the words are left.
fn attempt_of(e: &Entry, round: u32) -> Option<Attempt> {
    let (verdict, route, class) = (e.verdict?, e.route?, e.class?);
    if class == Class::Once || !matches!(verdict, Verdict::Failed | Verdict::NoEffect | Verdict::Elsewhere | Verdict::Worked) {
        return None;
    }
    let need = e.need.clone().unwrap_or(Need::NotKnown);
    let place = u64::from_str_radix(&e.before, 16).unwrap_or(0);
    let before = Prints { place, ..Prints::default() };
    let what = Try {
        goal: 0,
        part: e.part,
        round,
        item: None,
        aim: e.aim.clone(),
        part_aim: String::new(),
        app: e.app.split(' ').next().unwrap_or_default().into(),
        version: None,
        site: String::new(),
        route,
        way: e.way.clone(),
        object: String::new(),
        class,
        risk: None,
        about: String::new(),
        needs: if need == Need::NotKnown { Vec::new() } else { vec![need.clone()] },
        before,
        exact: Exact { doing: e.aim.clone(), sort: Sort::Doing, tool: matches!(route, Route::File | Route::Shell | Route::Program | Route::Web), ..Exact::default() },
    };
    let after = if verdict == Verdict::Worked { Prints { place: place.wrapping_add(1), ..before } } else { before };
    Some(Attempt { step: e.step, what, after, verdict, need, sure: e.sure.unwrap_or(Sure::Seen(1)), off: None, error: e.text.clone(), at: 0.0, ms: e.ms })
}

// ---------------------------------------------------------------- the list of earlier tasks

/// Saves reading every log at every start. May be deleted.
const OLD_TASKS: &str = "index/tasks.json";

impl Old {
    fn doc(&self, now: SystemTime) -> Doc {
        Doc {
            id: self.folder.clone(),
            kind: DocKind::Task,
            key: String::new(),
            place: self.apps.clone(),
            aim: self.words.clone(),
            rest: self.rest.clone(),
            at: when::read_stamp(&self.at).unwrap_or(now),
            checked: self.state == State::Proven,
        }
    }

    fn row(&self) -> TaskRow {
        TaskRow { id: self.id, title: self.title.clone(), state: self.state, done: self.done, all: self.all, ..TaskRow::default() }
    }
}

/// All tasks of earlier runs, from the list where it is still right, else from the logs.
fn read_old(home: &Path) -> Vec<Old> {
    let known = std::fs::read(home.join(OLD_TASKS)).ok().and_then(|bytes| serde_json::from_slice::<Vec<Old>>(&bytes).ok()).unwrap_or_default();
    let known: HashMap<String, Old> = known.into_iter().map(|o| (o.folder.clone(), o)).collect();
    let folder = home.join("tasks");
    let names = std::fs::read_dir(&folder).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned());
    let one = |name: String| match known.get(&name) {
        Some(old) if old.bytes == size_of_log(&folder.join(&name)) => Some(old.clone()),
        _ => read_one(&folder, &name),
    };
    let mut all: Vec<Old> = names.filter_map(one).collect();
    all.sort_by_key(|o| o.id);
    all
}

fn save_old(home: &Path, all: &[Old]) {
    if let Ok(text) = serde_json::to_vec(all) {
        // Without the list the next start reads the logs.
        let _ = glider_core::paths::save(&home.join(OLD_TASKS), &text);
    }
}

fn size_of_log(folder: &Path) -> u64 {
    std::fs::metadata(folder.join("log.jsonl")).map_or(0, |m| m.len())
}

fn number_of(folder: &str) -> Option<u64> {
    folder.rsplit('-').next()?.parse().ok()
}

fn read_one(folder: &Path, name: &str) -> Option<Old> {
    let id = number_of(name)?;
    let path = folder.join(name);
    let unread = Old { folder: name.into(), id, bytes: size_of_log(&path), state: State::Stopped, ..Old::default() };
    let Ok(log) = Log::look(&path) else { return Some(unread) };
    let Ok(Some((goal, _))) = Goal::from_log(&log, SystemTime::now(), 0.0) else { return Some(Old { open: open_sends(&log), ..unread }) };
    let items = log.read_items();
    Some(Old { bytes: unread.bytes, ..old_of(name, id, &goal, &items, &log) })
}

/// The same about a task of this run. None = private, or nobody's job.
fn summary(task: &Task) -> Option<Old> {
    let folder = task.log.folder()?;
    let name = folder.file_name()?.to_string_lossy().into_owned();
    let old = old_of(&name, task.goal.id, &task.goal, &task.items, &task.log);
    Some(Old { bytes: size_of_log(folder), ..old })
}

fn old_of(name: &str, id: u64, goal: &Goal, items: &Items, log: &Log) -> Old {
    let counts = goal.parts.iter().map(|p| items.counts(p.n)).fold((0, 0), |sum, c| (sum.0 + c.done + c.said, sum.1 + c.all));
    let seen = || log.entries().iter().filter(|e| e.kind == Kind::Seen);
    let mut apps: Vec<&str> = seen().map(|e| e.app.as_str()).filter(|a| !a.is_empty()).collect();
    apps.sort_unstable();
    apps.dedup();
    let failed = seen().rev().filter(|e| matches!(e.verdict, Some(Verdict::Failed | Verdict::NoEffect))).take(5);
    let rest: Vec<String> = failed.map(|e| format!("{} did not work{}", e.way, e.need.as_ref().map(|n| format!(": {}", crate::cause::says(n))).unwrap_or_default())).collect();
    Old {
        folder: name.into(),
        id,
        bytes: 0,
        title: goal.title.clone(),
        state: goal.state,
        // Answers to questions in the middle say nothing about what it was for.
        words: goal.words().next().unwrap_or_default().to_string(),
        apps: apps.join(" "),
        rest: rest.join("; "),
        at: log.entries().last().map(|e| e.at.clone()).unwrap_or_default(),
        done: counts.0,
        all: (counts.1 > 0).then_some(counts.1),
        sleeps: !goal.wake.is_empty(),
        open: open_sends(log),
    }
}

fn open_sends(log: &Log) -> Vec<(String, String, String)> {
    log.unclear().into_iter().filter(|e| !e.mark.is_empty()).map(|e| (effect(&e.mark).to_string(), e.at.clone(), e.way.clone())).collect()
}

/// What to tell the user about words he wants to be remembered. None = nothing worth a word.
pub fn noted(kept: &Kept, memory: &Memory) -> Option<String> {
    match kept {
        Kept::Stored(id) => memory.line(id).map(|line| format!("Noted: {line}")),
        Kept::Replaced { old, new } => Some(format!("Noted: {new} (before: {old})")),
        Kept::Private(what) => Some(format!("I don't write that down: it holds a {what}.")),
        Kept::AskFirst { .. } | Kept::NotYourWords | Kept::Off => None,
    }
}
