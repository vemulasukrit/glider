//! Running tasks, who may use what, sleeping and waking (MIND.md, chapters 4.5, 4.8 and 6).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use glider_brain::lines::Cond;
use glider_brain::mind::Lane;
use glider_core::{Scene, Stop, Usage};

use crate::TaskRow;
use crate::attempt::Book;
use crate::goal::{Goal, Items, Progress, State, Wake};
use crate::ladder::Trouble;
use crate::log::Log;
use crate::page::{Fill, Note};
use crate::recipe::RecipeStep;
use crate::when::{self, wall};

/// The three kinds of helpers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Look,
    Do,
    Check,
}

/// Things there is only one of. Taken in this order, the screen last, so two tasks can never block each other.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Own {
    Account(String),
    File(PathBuf),
    Window(isize),
    /// Mouse, keyboard, clipboard and front window.
    Screen,
}

/// Who holds what: the thing, the task, the number of the ticket, and since when.
type Held = Arc<Mutex<HashMap<Own, Holder>>>;

#[derive(Clone, Copy)]
struct Holder {
    task: u64,
    number: u64,
    since: tokio::time::Instant,
}

/// Mouse, keyboard, clipboard and front window, or another thing of [`Own`]. Dropping it gives it back.
pub struct Ticket {
    what: Own,
    number: u64,
    held: Held,
}

impl Ticket {
    pub fn what(&self) -> &Own {
        &self.what
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        // After the longest time somebody else may have it already.
        if held.get(&self.what).is_some_and(|h| h.number == self.number) {
            held.remove(&self.what);
        }
    }
}

/// The user himself needs no ticket: the brain sends other programs away while he has a task running.
#[derive(Clone)]
pub struct Tickets {
    held: Held,
    longest: Duration,
}

impl Tickets {
    /// `longest` = after this time somebody else may take over what was not given back.
    pub fn new(longest: Duration) -> Tickets {
        Tickets { held: Held::default(), longest }
    }

    /// None = another task has it, or this task already does, or it holds something that comes later in the
    /// order of [`Own`] and has to give that back first. Never waits.
    pub fn take(&self, what: Own, task: u64) -> Option<Ticket> {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        let now = tokio::time::Instant::now();
        let is_taken = held.get(&what).is_some_and(|h| now.duration_since(h.since) < self.longest);
        let breaks_the_order = held.iter().any(|(other, h)| h.task == task && *other >= what);
        if is_taken || breaks_the_order {
            return None;
        }
        let number = held.values().map(|h| h.number).max().unwrap_or(0) + 1;
        held.insert(what.clone(), Holder { task, number, since: now });
        Some(Ticket { what, number, held: self.held.clone() })
    }

    /// Asks again until it is free. None = stopped, or it was not free within twice the longest time.
    pub async fn wait_for(&self, what: Own, task: u64, stop: &Stop) -> Option<Ticket> {
        let until = tokio::time::Instant::now() + self.longest * 2;
        loop {
            if let Some(ticket) = self.take(what.clone(), task) {
                return Some(ticket);
            }
            if tokio::time::Instant::now() >= until {
                return None;
            }
            tokio::select! {
                () = stop.cancelled() => return None,
                () = tokio::time::sleep(Duration::from_millis(50)) => {}
            }
        }
    }

    pub fn holder(&self, what: &Own) -> Option<u64> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner).get(what).map(|h| h.task)
    }
}

/// A step that did not do what it should, and that nothing has made good yet.
#[derive(Clone, Debug)]
pub struct Loose {
    pub step: u64,
    pub key: u64,
    pub aim: String,
    pub app: String,
    pub words: String,
    /// The last file that its script or command names. The words above leave a script out.
    pub file: Option<String>,
    /// It may have worked, but nobody could see it.
    pub is_unsure: bool,
}

/// The work has met a wall and must go on differently (1.8, 5.1).
#[derive(Clone, Debug)]
pub struct Stuck {
    pub why: Trouble,
    pub aim: String,
    pub app: String,
}

/// Everything that belongs to one task while it runs.
pub struct Task {
    pub goal: Goal,
    pub items: Items,
    pub book: Book,
    pub log: Log,
    pub notes: Vec<Note>,
    pub progress: Progress,
    pub parent: Option<u64>,
    pub stop: Stop,
    /// The running clock at its start.
    pub since: f64,
    /// The running clock at its end.
    pub ended: Option<f64>,
    pub used: Usage,
    pub needs_you: Option<String>,

    // ------------------------------------------------ the conversation
    pub fill: Fill,
    pub thread: u64,
    pub lane: Option<Lane>,
    pub calls: u32,
    pub called_at: f64,
    /// The user or a break wants a new conversation, with this text behind the page.
    pub fresh: Option<String>,
    /// For the next message to the model.
    pub notes_to_model: Vec<String>,
    pub wants_plan: bool,
    pub had_plan_card: bool,
    pub asked_for_values: bool,
    /// Tokens of pages and notes, for the share the mind may use.
    pub written: u64,

    // ------------------------------------------------ steps
    pub steps: u32,
    pub worked: u32,
    pub last_step: Option<u64>,
    pub last_wanted: Option<Cond>,
    pub last_acted: f64,
    pub seen: Option<Scene>,
    pub loose: Vec<Loose>,
    /// Newest last: whether a step that can be taken back did what it should.
    pub undoable: Vec<bool>,
    /// Apps, folders and sites of the steps since the last finished part.
    pub touched: Vec<String>,
    pub files: Vec<String>,
    /// Send marks of other tasks that this one has heard about.
    pub looked_up: Vec<String>,
    /// Programs whose guide was given.
    pub guides: Vec<String>,
    /// The steps that did something, as lines that can run again. None = one of them cannot.
    pub ways: Option<Vec<RecipeStep>>,
    pub recipe: Option<(String, f64)>,

    // ------------------------------------------------ trouble
    pub stuck: Option<Stuck>,
    /// The aim that was given up last, and how often the work went back for it.
    pub back: Option<(String, u32)>,
    pub ups: u8,
    pub calls_since_up: u32,
    pub at_the_top: bool,
    pub cries: u32,
    /// How often "done" was refused with nothing new since.
    pub refused_done: u32,
    pub was_pushed: bool,
    pub part_done: bool,
    /// The user has said that it may cost more than the limit.
    pub may_cost: bool,

    // ------------------------------------------------ sleeping
    /// The last planned time of a standing goal.
    pub slot: Option<SystemTime>,
    /// What each `wake` said at the last look, because a condition counts only when it becomes true.
    pub was_true: Vec<bool>,
    pub quiet_rounds: u32,
    pub last_report: String,
    pub is_working: bool,
    pub goes_on_behind: bool,
}

impl Task {
    pub fn new(goal: Goal, log: Log, book: Book, since: f64, stop: Stop) -> Task {
        Task {
            goal,
            items: Items::default(),
            book,
            log,
            notes: Vec::new(),
            progress: Progress::default(),
            parent: None,
            stop,
            since,
            ended: None,
            used: Usage::default(),
            needs_you: None,
            fill: Fill::default(),
            thread: 1,
            lane: None,
            calls: 0,
            called_at: since,
            fresh: None,
            notes_to_model: Vec::new(),
            wants_plan: false,
            had_plan_card: false,
            asked_for_values: false,
            written: 0,
            steps: 0,
            worked: 0,
            last_step: None,
            last_wanted: None,
            last_acted: since,
            seen: None,
            loose: Vec::new(),
            undoable: Vec::new(),
            touched: Vec::new(),
            files: Vec::new(),
            looked_up: Vec::new(),
            guides: Vec::new(),
            ways: Some(Vec::new()),
            recipe: None,
            stuck: None,
            back: None,
            ups: 0,
            calls_since_up: 0,
            at_the_top: false,
            cries: 0,
            refused_done: 0,
            was_pushed: false,
            part_done: false,
            may_cost: false,
            slot: None,
            was_true: Vec::new(),
            quiet_rounds: 0,
            last_report: String::new(),
            is_working: false,
            goes_on_behind: false,
        }
    }

    pub fn is_live(&self) -> bool {
        !self.goal.state.is_over()
    }

    /// The job as the user knows it, without a count of steps nobody asked for.
    pub fn row(&self, now: f64) -> TaskRow {
        let part = self.goal.current();
        let counts = self.goal.parts.iter().map(|p| self.items.counts(p.n)).fold((0, 0, 0), |sum, c| (sum.0 + c.done + c.said, sum.1 + c.all, sum.2 + c.failed));
        let parts_done = self.goal.parts.iter().filter(|p| matches!(p.state, State::Proven | State::Finished)).count() as u32;
        // Without a list the parts of the plan are what is counted.
        let (done, all) = if counts.1 > 0 { (counts.0, counts.1) } else { (parts_done, self.goal.parts.len() as u32) };
        let closed = self.book.closed_ways().into_iter().take(3).map(|w| (w.way, w.why)).collect();
        TaskRow {
            id: self.goal.id,
            parent: self.parent,
            title: self.goal.title.clone(),
            state: self.goal.state,
            now: part.map(|p| self.at(p.n, &p.what)).unwrap_or_default(),
            done,
            all: (all > 0).then_some(all),
            seconds: (self.ended.unwrap_or(now) - self.since).max(0.0),
            usage: self.used,
            needs_you: self.needs_you.clone(),
            ruled_out: closed,
        }
    }

    fn at(&self, part: u32, what: &str) -> String {
        let (n, all) = self.goal.place(part);
        format!("part {n} of {all}: {what}")
    }

    /// Ends the task and its helpers. What was done is kept.
    pub fn end(&mut self, how: State, now: f64) {
        self.goal.state = how;
        self.ended = Some(now);
        self.stop.cancel();
        self.is_working = false;
    }

    /// Something was reached. What was refused or tried in vain before no longer counts against it.
    pub fn moved(&mut self) {
        self.progress.moved();
        self.book.moved_on();
        self.refused_done = 0;
        self.cries = 0;
        self.calls_since_up = 0;
    }

    /// How many of the newest steps to take back when a way is given up (1.8): only those that can be put back
    /// and did not do what they should. A field that was filled well stays filled.
    pub fn to_take_back(&mut self) -> u32 {
        let many = self.undoable.iter().rev().take_while(|good| !**good).count();
        self.undoable.truncate(self.undoable.len() - many);
        many as u32
    }
}

// ---------------------------------------------------------------- sleeping and waking

/// Missed rounds are made up at most so far back.
const MAKE_UP: Duration = Duration::from_secs(7 * 24 * 3_600);

/// When a sleeping goal has to look again, and whether it may start now. No model is asked. `last` = the planned
/// time of its last round; exactly one missed round is made up, at most 7 days back. `look` answers for everything
/// that is not about time: whether it is so now.
pub fn is_due(wake: &Wake, last: SystemTime, now: SystemTime, look: &dyn Fn(&Wake) -> bool) -> bool {
    match wake {
        Wake::At(t) => *t <= now && now.duration_since(*t).unwrap_or_default() <= MAKE_UP,
        Wake::Every { .. } => next_time(wake, last).is_some_and(|t| t <= now),
        other => look(other),
    }
}

/// The first planned time after `last`. None = not about time.
pub fn next_time(wake: &Wake, last: SystemTime) -> Option<SystemTime> {
    match wake {
        Wake::At(t) => Some(*t),
        Wake::Every { seconds, days } => {
            let mut next = last;
            // Eight steps of a day always reach the wanted weekday. A short rhythm has to get over the free days.
            for _ in 0..12_000 {
                next = later(next, (*seconds).max(1));
                let weekday = wall(next, when::offset(next)).weekday as usize;
                if days.is_none_or(|days| days.get(weekday).copied().unwrap_or(true)) {
                    return Some(next);
                }
            }
            None
        }
        _ => None,
    }
}

/// The newest planned time that is not after `now`: all others in between were missed, and one is made up.
pub fn newest_time(wake: &Wake, last: SystemTime, now: SystemTime) -> SystemTime {
    let Wake::Every { seconds, .. } = wake else { return now };
    let gone = now.duration_since(last).unwrap_or_default().as_secs();
    let step = (*seconds).max(1);
    // Jumps over most of a long pause, so that a rhythm of seconds does not count for minutes.
    let mut slot = if gone > step * 20 { later(last, (gone / step - 10) * step) } else { last };
    while let Some(next) = next_time(wake, slot).filter(|t| *t <= now) {
        slot = next;
    }
    slot
}

/// So many seconds later. Whole days keep the time on the clock, also when summer time begins.
fn later(t: SystemTime, seconds: u64) -> SystemTime {
    let next = t + Duration::from_secs(seconds);
    if seconds % 86_400 != 0 {
        return next;
    }
    let moved = i64::from(when::offset(t) - when::offset(next)) * 60;
    match u64::try_from(moved) {
        Ok(more) => next + Duration::from_secs(more),
        Err(_) => next - Duration::from_secs(moved.unsigned_abs()),
    }
}

/// The same rhythm half as often, at most once a day. For a standing goal that finds nothing new.
pub fn slower(wake: &Wake) -> Option<Wake> {
    match wake {
        Wake::Every { seconds, days } if *seconds < 86_400 => Some(Wake::Every { seconds: (*seconds * 2).min(86_400), days: *days }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> SystemTime {
        when::read_stamp(text).unwrap()
    }

    #[test]
    fn a_ticket_is_given_back_and_keeps_the_order() {
        let desk = Tickets::new(Duration::from_secs(20));
        let screen = desk.take(Own::Screen, 1).unwrap();
        assert_eq!(screen.what(), &Own::Screen);
        assert!(desk.take(Own::Screen, 2).is_none() && desk.take(Own::Screen, 1).is_none());
        assert!(desk.take(Own::File("a".into()), 1).is_none(), "whoever holds the screen waits for nothing else");
        let file = desk.take(Own::File("a".into()), 2).unwrap();
        drop(screen);
        let both = desk.take(Own::Screen, 2);
        assert!(both.is_some(), "file first, then the screen");
        drop(file);
        assert_eq!((desk.holder(&Own::Screen), desk.holder(&Own::File("a".into()))), (Some(2), None));
    }

    #[tokio::test(start_paused = true)]
    async fn nobody_keeps_the_screen_for_ever() {
        let desk = Tickets::new(Duration::from_secs(20));
        let old = desk.take(Own::Screen, 1).unwrap();
        let began = tokio::time::Instant::now();
        let new = desk.wait_for(Own::Screen, 2, &Stop::new()).await.unwrap();
        assert!((20..22).contains(&began.elapsed().as_secs()));
        drop(old);
        assert_eq!(desk.holder(&Own::Screen), Some(2), "the late one must not give back what is not his any more");
        drop(new);
        let _held = desk.take(Own::Screen, 1).unwrap();
        let stop = Stop::new();
        stop.cancel();
        assert!(desk.wait_for(Own::Screen, 2, &stop).await.is_none());
    }

    #[test]
    fn one_missed_round_is_made_up_and_not_three() {
        let daily = Wake::Every { seconds: 86_400, days: None };
        let (last, now) = (at("2026-12-20T08:00:00+05:30"), at("2026-12-24T09:30:00+05:30"));
        let never = |_: &Wake| false;
        assert!(is_due(&daily, last, now, &never));
        let slot = newest_time(&daily, last, now);
        assert_eq!(slot, at("2026-12-24T08:00:00+05:30"));
        assert!(!is_due(&daily, slot, now, &never), "the other three days are gone");
        assert!(is_due(&daily, slot, at("2026-12-25T08:00:00+05:30"), &never));
    }

    #[test]
    fn times_and_weekdays() {
        let never = |_: &Wake| false;
        let once = Wake::At(at("2026-12-24T10:00:00Z"));
        let last = at("2026-12-24T09:00:00Z");
        assert!(!is_due(&once, last, at("2026-12-24T09:59:59Z"), &never) && is_due(&once, last, at("2026-12-24T10:00:00Z"), &never));
        assert!(!is_due(&once, last, at("2027-01-02T10:00:00Z"), &never), "more than a week late is not made up");
        // The next Monday after Thursday the 24th.
        let mondays = Wake::Every { seconds: 86_400, days: Some([true, false, false, false, false, false, false]) };
        let next = next_time(&mondays, last).unwrap();
        assert_eq!(wall(next, when::offset(next)).weekday, 0);
        assert!(next > last && next < last + Duration::from_secs(8 * 86_400));
        // A rhythm of seconds over a long sleep must not count every single one.
        let fast = Wake::Every { seconds: 5, days: None };
        let now = last + Duration::from_secs(90 * 86_400 + 3);
        let slot = newest_time(&fast, last, now);
        assert!(slot <= now && now.duration_since(slot).unwrap().as_secs() < 5);
        assert!(is_due(&Wake::Opened("excel".into()), last, now, &|_| true));
        assert_eq!(slower(&fast), Some(Wake::Every { seconds: 10, days: None }));
        assert_eq!(slower(&mondays), None);
    }
}
