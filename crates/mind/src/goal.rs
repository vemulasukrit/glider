//! A goal: the user's words, the checks, the parts and their items, progress and drift (MIND.md,
//! chapter 4). Pure: the world and the time are handed in.
//!
//! What cannot move: the user's words, the limits and the checks under "done means". The model may add
//! checks and change parts as often as it likes; only words of the user take something away.

use std::path::PathBuf;
use std::time::SystemTime;

use glider_brain::mind::Claim;
use serde::{Deserialize, Serialize};

use crate::attempt::Need;
use crate::check::{Check, Found};
use crate::ladder::Dial;
use crate::memory::{Rule, Source};
use crate::page::Note;

mod file;
mod items;
mod plan;
pub(crate) mod wishes;

pub use items::{Counts, Item, ItemState, Items, List};
pub use plan::named_as_finished;
pub use wishes::{Words, is_job, wants_words};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    #[default]
    Running,
    /// For the user, or for a need that can come back.
    Waiting,
    /// A standing goal between two rounds, or a used-up plan.
    Asleep,
    Paused,
    /// Every check is true.
    Proven,
    /// Ended, and not everything could be checked.
    Finished,
    NoWay,
    Impossible,
    Stopped,
}

impl State {
    pub const fn is_over(self) -> bool {
        matches!(self, State::Proven | State::Finished | State::NoWay | State::Impossible | State::Stopped)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Done {
    pub check: Check,
    /// Read before the work started. Already true = it proves nothing.
    pub before: Found,
    pub now: Found,
    pub by: Source,
}

impl Done {
    /// It became true during the work.
    pub fn is_proof(&self) -> bool {
        self.now.is_yes() && !self.before.is_yes()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    /// Never used twice in one goal, because items and log lines point to it. What the user hears is
    /// [`Goal::place`].
    pub n: u32,
    pub what: String,
    pub checks: Vec<Done>,
    pub state: State,
    pub calls: u32,
    /// The check for one item, with `{item}`. None = a part without a list.
    pub each: Option<String>,
    /// Names of values that later parts need.
    pub gives: Vec<String>,
}

impl Part {
    /// "part 3 (copy the sums)", for sentences.
    fn name(&self) -> String {
        format!("part {} ({})", self.n, crate::tuning::cut(&self.what, 50))
    }

    /// What `Ledger::usual_calls` sorts finished parts by: the verb, or `list`. Of a part with a list count
    /// the calls for one item.
    pub fn kind(&self) -> &'static str {
        if self.each.is_some() { "list" } else { crate::fold::verb(&self.what).unwrap_or("other") }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Wake {
    At(SystemTime),
    /// `days` starts with Monday.
    Every { seconds: u64, days: Option<[bool; 7]> },
    Changed(PathBuf),
    /// A condition of the brain's language.
    Screen(String),
    Opened(String),
    /// Another task has ended.
    After(u64),
    Met(Need),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Goal {
    pub id: u64,
    pub chat: u64,
    pub title: String,
    pub state: State,
    /// Counts the runs of a standing goal. Part of the send mark (4.4).
    pub round: u32,
    pub said: Vec<(SystemTime, String)>,
    /// Places in `said` that the user has taken back. They stay in the file and leave the page.
    pub taken_back: Vec<usize>,
    pub limits: Vec<Rule>,
    pub needs: Vec<Need>,
    pub done: Vec<Done>,
    /// What the user will hear at the end: "I could not check ...".
    pub not_checked: Vec<String>,
    /// Checks that went after the user had changed the wish. Part of `not_checked`.
    pub dropped: Vec<String>,
    pub parts: Vec<Part>,
    /// The highest number a part ever had.
    pub numbers: u32,
    /// Lists that code still has to make. The keeper takes them after every `plan` with [`Goal::take_lists`].
    pub lists: Vec<(u32, List)>,
    pub wake: Vec<Wake>,
    pub dial: Dial,
    pub private: bool,
    /// The user has changed the wish since the last plan, so the next plan may drop checks.
    pub may_drop: bool,
}

/// What a look at the current part has brought.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    /// A check became true: progress.
    pub moved: bool,
    /// The part is over, and the next one begins.
    pub ended: bool,
}

/// Most lines in one answer to "done".
const MISSING: usize = 3;

impl Goal {
    /// A pasted block goes through [`Goal::pasted`] first.
    pub fn new(id: u64, chat: u64, said: &str, at: SystemTime, dial: Dial) -> Goal {
        let mut goal = Goal {
            id,
            chat,
            title: crate::tuning::cut(said.trim().lines().next().unwrap_or_default().trim(), 60),
            state: State::Running,
            round: 0,
            said: vec![(at, said.to_string())],
            taken_back: Vec::new(),
            limits: Vec::new(),
            needs: Vec::new(),
            done: Vec::new(),
            not_checked: Vec::new(),
            dropped: Vec::new(),
            parts: Vec::new(),
            numbers: 0,
            lists: Vec::new(),
            wake: Vec::new(),
            dial,
            private: false,
            may_drop: false,
        };
        goal.add_limits(said);
        goal
    }

    /// Stands in for a pasted block: its beginning, and where the rest is. `name` = what `Log::keep` gave.
    /// Everything else the user says stays whole, however long it is.
    pub fn pasted(block: &str, name: &str) -> String {
        format!("[pasted, {} letters, use recall {{\"open\":\"{name}\"}}] {}", block.chars().count(), crate::tuning::cut(block.trim(), 200))
    }

    /// New words of the user. Everything but a bare "stop" or "wait" becomes part of the goal, whole.
    /// The words of a pasted block go through [`Goal::pasted`] first.
    pub fn say(&mut self, words: &str, at: SystemTime) -> Words {
        let what = wishes::meaning(words);
        if matches!(what, Words::Stop | Words::Pause) {
            return what;
        }
        let last = self.said.len().checked_sub(1);
        self.said.push((at, words.to_string()));
        if wishes::takes_back(words) {
            // "Forget that": the last sentence that still counts.
            let gone = last.and_then(|last| (1..=last).rev().find(|n| !self.taken_back.contains(n)));
            if let Some(n) = gone {
                self.taken_back.push(n);
                let sentence = self.said[n].1.clone();
                self.limits.retain(|l| !sentence.contains(&l.quote));
            }
        }
        let freed = self.lift_limits(words);
        self.add_limits(words);
        if what == Words::Change {
            self.may_drop = true;
            self.open_changed_parts(words);
        }
        self.count_wishes();
        if freed { Words::Change } else { what }
    }

    fn add_limits(&mut self, words: &str) {
        for mut limit in wishes::limits(words) {
            if self.limits.iter().all(|old| old.say != limit.say) {
                let highest = self.limits.iter().filter_map(|l| l.id.strip_prefix("l-")?.parse::<u32>().ok()).max();
                limit.id = format!("l-{}", highest.unwrap_or(0) + 1);
                self.limits.push(limit);
            }
        }
    }

    /// "You can send it now" ends "don't send yet".
    fn lift_limits(&mut self, words: &str) -> bool {
        let before = self.limits.len();
        self.limits.retain(|limit| !wishes::lifts(words, limit));
        self.limits.len() < before
    }

    /// "Not Priya but Tom": finished parts that name Priya have to be done again.
    fn open_changed_parts(&mut self, words: &str) {
        let Some(gone) = wishes::replaced(words) else { return };
        for part in self.parts.iter_mut().filter(|p| matches!(p.state, State::Proven | State::Finished)) {
            let checks = part.checks.iter().map(|d| d.check.to_string());
            let text = checks.chain([part.what.clone()]).collect::<Vec<_>>().join(" ");
            if wishes::names(&text, &gone) {
                part.state = State::Running;
            }
        }
    }

    /// The user's words that still count, oldest first.
    pub fn words(&self) -> impl Iterator<Item = &str> {
        self.said.iter().enumerate().filter(|(n, _)| !self.taken_back.contains(n)).map(|(_, (_, words))| words.as_str())
    }

    /// The part that is worked on now.
    pub fn current(&self) -> Option<&Part> {
        self.parts.iter().find(|p| !p.state.is_over())
    }

    /// "Part 3 of 7" for the user and the model: the place of a part, and how many there are.
    pub fn place(&self, n: u32) -> (u32, u32) {
        let at = self.parts.iter().position(|p| p.n == n).map_or(0, |at| at + 1);
        (at as u32, self.parts.len() as u32)
    }

    /// The first fifth of a plan. Mistakes made here show much later, so drift is looked for after every step.
    pub fn is_early(&self) -> bool {
        let over = self.parts.iter().filter(|p| p.state.is_over()).count();
        over * 5 < self.parts.len()
    }

    pub fn take_lists(&mut self) -> Vec<(u32, List)> {
        std::mem::take(&mut self.lists)
    }

    // ------------------------------------------------------------ reading the checks

    /// `ItemsDone` is answered from the lists, everything else by the world.
    fn read(check: &Check, lists: &Found, look: &dyn Fn(&Check) -> Found) -> Found {
        match check {
            Check::ItemsDone => lists.clone(),
            Check::All(all) => {
                let read: Vec<Found> = all.iter().map(|c| Goal::read(c, lists, look)).collect();
                let worst = read.iter().find(|f| matches!(f, Found::No(_))).or_else(|| read.iter().find(|f| !f.is_yes()));
                worst.cloned().unwrap_or_else(|| Found::Yes("all of it".into()))
            }
            other => look(other),
        }
    }

    /// Whether the lists of all parts are finished. A list of a part that was thrown out of the plan still
    /// counts, unless the same things are on a list that is left: dropping a part is no way to get done.
    pub fn lists_done(&self, items: &Items) -> Found {
        let parts: Vec<u32> = self.parts.iter().map(|p| p.n).collect();
        items.are_done(&parts)
    }

    /// Reads the checks of the current part. To be called when a step has worked, and when the model says
    /// that a part is finished. A part whose checks were all true before is finished, but nothing is proven.
    pub fn look_at_part(&mut self, items: &Items, look: &dyn Fn(&Check) -> Found) -> Look {
        let Some(part) = self.parts.iter_mut().find(|p| !p.state.is_over()) else { return Look::default() };
        let counts = items.counts(part.n);
        let list = items.part_done(part.n);
        let mut out = Look::default();
        for done in &mut part.checks {
            let now = Goal::read(&done.check, &list, look);
            out.moved |= now.is_yes() && !done.now.is_yes();
            done.now = now;
        }
        let has_list = part.each.is_some() || counts.all > 0;
        // Failed items do not hold up the other parts. The end of the goal will still ask for them.
        let list_over = !has_list || (counts.all > 0 && counts.open() == 0);
        let checks_true = part.checks.iter().filter(|d| d.check != Check::ItemsDone).all(|d| d.now.is_yes());
        if checks_true && list_over && (has_list || !part.checks.is_empty()) {
            let proven = part.checks.iter().any(Done::is_proof) || (has_list && counts.done > 0);
            let whole = counts.failed + counts.said == 0;
            part.state = if proven && whole { State::Proven } else { State::Finished };
            out.ended = true;
        }
        out
    }

    /// Only the model says that the current part is finished. Enough for a part without any check.
    pub fn say_part_is_finished(&mut self) -> bool {
        let part = self.parts.iter_mut().find(|p| !p.state.is_over() && p.checks.is_empty() && p.each.is_none());
        part.map(|part| part.state = State::Finished).is_some()
    }

    /// Looks whether one item is done. Without a check for it, or when nothing can tell, the word of the
    /// model makes it `Said` and never `Done`. None = nothing new.
    pub fn look_at_item(&self, item: &Item, model_says: bool, look: &dyn Fn(&Check) -> Found) -> Option<Item> {
        let each = self.parts.iter().find(|p| p.n == item.part)?.each.as_deref();
        let found = match each.map(|each| items::check_of(each, &item.name)) {
            Some(Ok(check)) => look(&check),
            Some(Err(why)) => Found::CannotTell(why),
            None => Found::CannotTell("there is no check for one item".into()),
        };
        let state = match found {
            Found::Yes(_) => ItemState::Done,
            Found::No(_) if item.state == ItemState::Done => ItemState::ToDo,
            Found::CannotTell(_) if model_says => ItemState::Said,
            _ => item.state,
        };
        let note = if state == ItemState::Done { String::new() } else { crate::tuning::cut(found.text(), 80) };
        (state != item.state).then(|| Item { state, note, ..item.clone() })
    }

    fn read_done(&mut self, items: &Items, look: &dyn Fn(&Check) -> Found) {
        let lists = self.lists_done(items);
        for done in &mut self.done {
            done.now = Goal::read(&done.check, &lists, look);
        }
    }

    /// The model says done, or the last step ran (4.3). Reads every check with `look`. `loose` = lasting steps
    /// that failed or are unknown and were not made good; without a plan they are the evidence.
    /// Not proven twice with nothing changed is the keeper's business: it goes up the ladder.
    pub fn claims_done(&mut self, items: &Items, loose: &[String], look: &dyn Fn(&Check) -> Found) -> Claim {
        self.read_done(items, look);
        let missing = self.missing(items, loose);
        if !missing.is_empty() {
            return Claim::NotYet(plan::short_list("Not done yet.", &missing, MISSING));
        }
        let open = self.cannot_prove(items);
        self.state = match (open.is_empty() && !self.done.is_empty(), self.wake.is_empty()) {
            (_, false) => State::Asleep,
            (true, true) => State::Proven,
            (false, true) => State::Finished,
        };
        match (open.is_empty(), self.done.is_empty()) {
            (true, false) => Claim::Proven,
            (true, true) => Claim::CannotProve(String::new()),
            (false, _) => Claim::CannotProve(crate::words::finished(&open)),
        }
    }

    /// What code can see is not there yet.
    fn missing(&self, items: &Items, loose: &[String]) -> Vec<String> {
        let mut out: Vec<String> =
            self.done.iter().filter(|d| matches!(d.now, Found::No(_))).map(|d| format!("{}: {}", d.check, d.now.text())).collect();
        // Lists always count, also when no check under "done" names them.
        if let Found::No(why) = self.lists_done(items)
            && self.done.iter().all(|d| d.check != Check::ItemsDone)
            && !items.is_empty()
        {
            out.push(format!("the list: {why}"));
        }
        if self.done.is_empty() {
            out.extend(loose.iter().map(|step| format!("this did not work and was not made good: {step}")));
        }
        out
    }

    /// What the user has to hear, because no code could see it.
    fn cannot_prove(&self, items: &Items) -> Vec<String> {
        let mut out: Vec<String> = self.done.iter().filter(|d| matches!(d.now, Found::CannotTell(_))).map(|d| wishes::for_the_ear(&d.check)).collect();
        if let Found::CannotTell(why) = self.lists_done(items)
            && !items.is_empty()
            && self.done.iter().all(|d| d.check != Check::ItemsDone)
        {
            out.push(why);
        }
        out.extend(self.not_checked.iter().cloned());
        if out.is_empty() && !self.done.is_empty() && !self.done.iter().any(Done::is_proof) {
            out.push("whether anything changed, it was all like that before".into());
        }
        out
    }

    /// True if code may end the task without asking the model again, once this was so twice in a row with no
    /// step between ([`Progress::all_true`]): everything is proven, and nobody waits for an answer in words.
    pub fn may_end_quietly(&mut self, items: &Items, look: &dyn Fn(&Check) -> Found) -> bool {
        if self.done.is_empty() || !self.wake.is_empty() || self.words().any(wants_words) {
            return false;
        }
        self.read_done(items, look);
        self.missing(items, &[]).is_empty() && self.cannot_prove(items).is_empty()
    }

    /// Reads the checks of finished parts again (4.5). Gives the parts that are open again, with what code read.
    pub fn look_before_trusting(&mut self, items: &Items, look: &dyn Fn(&Check) -> Found) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for part in self.parts.iter_mut().filter(|p| matches!(p.state, State::Proven | State::Finished)) {
            let list = items.part_done(part.n);
            let name = part.name();
            for done in part.checks.iter_mut().filter(|d| wishes::lasts(&d.check)) {
                let was = done.now.is_yes();
                done.now = Goal::read(&done.check, &list, look);
                if let (true, Found::No(why)) = (was, &done.now) {
                    out.push((name, format!("{}: {why}", done.check)));
                    part.state = State::Running;
                    break;
                }
            }
        }
        out
    }

    /// Values a part promised and nobody noted (3.4): the closing question of a conversation asks for them.
    pub fn not_given(&self, n: u32, notes: &[Note]) -> Vec<String> {
        let part = self.parts.iter().filter(|p| p.n == n);
        let noted = |name: &String| notes.iter().any(|note| crate::fold::name(&note.name) == crate::fold::name(name));
        part.flat_map(|p| &p.gives).filter(|name| !noted(name)).cloned().collect()
    }

    /// One line for each sign that the work has left the plan (4.6). `touched` = apps, folders and sites of
    /// the last steps.
    pub fn drift(&self, touched: &[String], notes: &[Note]) -> Vec<String> {
        if self.parts.is_empty() {
            return Vec::new();
        }
        let plan = self.whole_text().to_lowercase();
        let mut out = Vec::new();
        for thing in touched {
            if !wishes::is_in_plan(thing, &plan) {
                out.push(format!("{} is in no part of the plan", crate::words::quoted(thing)));
            }
        }
        let last_over = self.parts.iter().rposition(|p| p.state.is_over()).unwrap_or(0);
        for part in self.parts[..last_over].iter().filter(|p| !p.state.is_over() && p.calls == 0) {
            out.push(format!("nobody has worked on {}, and later parts are finished", part.name()));
        }
        for part in self.parts.iter().filter(|p| matches!(p.state, State::Proven | State::Finished)) {
            for name in self.not_given(part.n, notes) {
                out.push(format!("{} should give {}, and it was not noted", part.name(), crate::words::quoted(&name)));
            }
        }
        for part in self.parts.iter().filter(|p| !p.state.is_over()) {
            if let Some(limit) = self.limits.iter().find(|l| wishes::touches(l, &part.what)) {
                out.push(format!("{} comes near the limit: {}", part.name(), limit.say));
            }
            if part.checks.is_empty() && part.each.is_none() && !self.words().any(|said| wishes::share_a_word(said, &part.what)) {
                out.push(format!("{} belongs to no wish of the user and has no check", part.name()));
            }
        }
        out.truncate(4);
        out
    }

    /// Words, needs, parts and checks as one text.
    fn whole_text(&self) -> String {
        let mut out: Vec<String> = self.words().map(String::from).collect();
        out.extend(self.needs.iter().map(crate::cause::says));
        out.extend(self.done.iter().map(|d| d.check.to_string()));
        for part in &self.parts {
            out.push(part.what.clone());
            out.extend(part.checks.iter().map(|d| d.check.to_string()));
            out.extend(part.each.clone());
        }
        out.join("\n")
    }

    /// Finds again what no check mentions.
    fn count_wishes(&mut self) {
        if self.done.is_empty() && self.parts.is_empty() {
            // Without a plan the steps themselves are the evidence.
            return;
        }
        let said: Vec<&str> = self.words().collect();
        let checks = self.done.iter().chain(self.parts.iter().flat_map(|p| &p.checks)).map(|d| &d.check);
        let mut text: Vec<String> = checks.clone().map(Check::to_string).collect();
        text.extend(self.parts.iter().filter_map(|p| p.each.clone()));
        let counts_all = checks.clone().any(wishes::is_about_all) || self.parts.iter().any(|p| p.each.is_some());
        self.not_checked = wishes::uncovered(&said, &text.join("\n"), counts_all);
        self.not_checked.extend(self.dropped.iter().cloned());
    }
}

/// Numbers, file names, names and words like "all" of the user's sentences that no check mentions.
pub fn coverage(said: &[(SystemTime, String)], done: &[Done]) -> Vec<String> {
    let said: Vec<&str> = said.iter().map(|(_, words)| words.as_str()).collect();
    let text: Vec<String> = done.iter().map(|d| d.check.to_string()).collect();
    wishes::uncovered(&said, &text.join("\n"), done.iter().any(|d| wishes::is_about_all(&d.check)))
}

/// Counts what code calls progress, and how long there was none (4.6).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Progress {
    pub steps_quiet: u32,
    pub turns_quiet: u32,
    /// Usage of the current part in tokens at full price.
    pub used: u64,
    /// How often in a row all checks were true, with no step between.
    pub all_true: u32,
}

impl Progress {
    /// A check became true, an item was finished, a distance shrank, or a needed value was found.
    pub fn moved(&mut self) {
        self.steps_quiet = 0;
        self.turns_quiet = 0;
    }
    pub fn step(&mut self) {
        self.steps_quiet += 1;
        self.all_true = 0;
    }
    pub fn turn(&mut self) {
        self.turns_quiet += 1;
    }
    /// Time to say in `AT:` what is missing.
    pub fn is_quiet(&self, t: &crate::tuning::Tuning) -> bool {
        self.steps_quiet >= u32::from(t.steps_quiet) || self.turns_quiet >= u32::from(t.turns_quiet)
    }
    /// What `Goal::may_end_quietly` said now. True = the second time in a row: end the task.
    pub fn all_true(&mut self, now: bool) -> bool {
        self.all_true = if now { self.all_true + 1 } else { 0 };
        self.all_true >= 2
    }
    /// The part has used far more than parts of its kind do: the plan for it is not good.
    pub fn is_too_dear(&self, calls: u32, usual: Option<u32>, t: &crate::tuning::Tuning) -> bool {
        usual.is_some_and(|usual| calls as f32 > usual.max(1) as f32 * t.usual_times)
    }
}

#[cfg(test)]
mod tests;
