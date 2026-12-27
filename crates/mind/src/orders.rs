//! The commands of MIND.md 8.1. Code answers nearly all of them. None of them waits for a model.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use glider_brain::mind::Said;
use glider_core::Usage;

use crate::attempt::Ban;
use crate::check::Check;
use crate::goal::{State, Wake};
use crate::inside::{Adopt, Everything, Old, Out, Time, write, write_plan, write_slot, write_view};
use crate::ladder::Dial;
use crate::log::Entry;
use crate::memory::Kept;
use crate::tasks::{self, Task};
use crate::tuning::cut;
use crate::{Answer, Keeper, Order, timer, words};

/// What the brain gets when a job goes on. The user has pressed or said this.
const GO_ON: &str = "Go on";

pub fn carry_out(keeper: &Keeper, order: Order) -> Answer {
    match order {
        Order::Aside { text } if text.trim().is_empty() => cannot("What do you want to know?"),
        Order::Aside { text } => keeper.ask_aside(&text).map_or_else(Answer::CannotDo, |()| say("One moment.")),
        Order::Export { to } => export(keeper, to),
        Order::Doctor => doctor(keeper),
        other => keeper.with(|all, t, out| all.order(other, t, out)),
    }
}

fn say(text: impl Into<String>) -> Answer {
    Answer::Text(text.into())
}

fn cannot(text: impl Into<String>) -> Answer {
    Answer::CannotDo(text.into())
}

impl Everything {
    fn order(&mut self, order: Order, t: &Time, out: &mut Out) -> Answer {
        out.is_changed = true;
        match order {
            Order::Goal { text } => self.goal_order(text),
            Order::GoalStatus => self.current().map_or_else(|| say("There is no goal right now."), |task| say(where_it_is(task, t.wall))),
            Order::GoalClear => self.goal_clear(t, out),
            Order::PlanFirst => {
                self.next.plan_first = true;
                say("Tell me what, and I plan it first.")
            }
            Order::Timer { text } => self.timer_order(text, t, out),
            Order::Tasks => say(self.what_goes_on(t.wall)),
            Order::Recap => self.newest().map_or_else(|| say("Nothing was done yet."), |task| say(where_it_is(task, t.wall))),
            Order::Resume { task } => self.resume(task, t),
            Order::Stop { all } => self.stop(all, t, out),
            Order::StopTask { task } => self.stop_task(task, t, out),
            Order::Background => self.go_behind(),
            Order::Rewind { to_part } => self.rewind(to_part, t),
            Order::Fresh => self.new_thread("All right, a new start."),
            Order::Fold => self.new_thread("Tidied up. I keep what matters."),
            Order::Context => say(self.context()),
            Order::Usage => say(self.usage()),
            Order::Model { name } => self.choose_model(&name),
            Order::Effort { dial, only_now } => self.choose_effort(dial, only_now, out),
            Order::Memory { about } => say(self.what_is_known(&about)),
            Order::Remember { text } => self.remember_this(&text, t, out),
            Order::Forget { what } => self.forget_this(&what, t),
            Order::Tried => say(self.what_was_tried()),
            Order::Lift { card } => self.lift(&card, t),
            Order::Recipes => say(self.what_goes_alone()),
            Order::Research { text } => self.research(text),
            Order::Private { on } => self.private(on),
            Order::RunRecipe { id } => self.run_recipe(&id),
            Order::DeleteRecipe { id } => self.delete_recipe(&id),
            Order::TimerOn { id, on } => self.timer_on(id, on, t, out),
            Order::Aside { .. } | Order::Export { .. } | Order::Doctor => cannot("That does not work here."),
        }
    }

    // ------------------------------------------------------------ goals and jobs

    fn goal_order(&mut self, text: String) -> Answer {
        if text.trim().is_empty() {
            return cannot("What shall be true at the end?");
        }
        self.next.is_goal = true;
        // The card for the plan comes with the first message, so nothing has to be said here.
        Answer::AskModel { said: text, note: String::new() }
    }

    fn goal_clear(&mut self, t: &Time, out: &mut Out) -> Answer {
        let Some(task) = self.current() else { return say("There is no goal right now.") };
        let id = task.goal.id;
        if task.goal.state == State::Asleep {
            self.finish(id, State::Stopped, t, out);
            return say("The goal is off.");
        }
        // The work that runs right now goes on as a plain request, without checks and without a plan.
        task.goal.parts.clear();
        task.goal.done.clear();
        task.goal.not_checked.clear();
        task.goal.wake.clear();
        write_plan(task, t);
        write_view(task);
        say("The goal is off. I finish only what I am doing right now.")
    }

    fn what_goes_on(&self, now: SystemTime) -> String {
        let live: Vec<String> = self.tasks.values().filter(|task| task.is_live() && !task.goal.said.is_empty()).map(|task| where_it_is(task, now)).collect();
        let waiting = self.unfinished().len();
        let mut parts = if live.is_empty() { vec!["Nothing runs right now.".to_string()] } else { live };
        if waiting > 0 {
            parts.push(format!("{waiting} from before {} not finished.", if waiting == 1 { "is" } else { "are" }));
        }
        parts.join("\n")
    }

    fn resume(&mut self, wanted: Option<u64>, t: &Time) -> Answer {
        let id = match wanted {
            Some(id) => id,
            None => {
                let paused = self.tasks.values().rev().find(|task| task.goal.state == State::Paused).map(|task| task.goal.id);
                let rows = self.unfinished();
                match (paused, rows.as_slice()) {
                    (Some(id), _) => id,
                    (None, []) => return cannot("Nothing waits to go on."),
                    (None, [one]) => one.id,
                    (None, many) => return Answer::Which(many.iter().take(5).map(|row| row.title.clone()).collect()),
                }
            }
        };
        if let Some(old) = self.old.iter().find(|o| o.id == id).cloned() {
            if old.state.is_over() {
                return say(format!("\"{}\" is over. {}", old.title, ended(old.state)));
            }
            if let Err(e) = self.take_up(&old, t) {
                return cannot(format!("I cannot read what I had written down about that: {e}"));
            }
            return self.go_on(id, "a restart", t);
        }
        match self.tasks.get(&id) {
            None => cannot("I don't know that job any more."),
            Some(task) if !matches!(task.goal.state, State::Paused | State::Waiting | State::Stopped) || task.is_working => say(where_it_is(task, t.wall)),
            Some(_) => self.go_on(id, "a pause", t),
        }
    }

    /// Reads finished parts again, and hands the job to the brain with a page of its own.
    fn go_on(&mut self, id: u64, after: &str, t: &Time) -> Answer {
        let world = self.world.clone();
        let Some(task) = self.tasks.get_mut(&id) else { return cannot("I don't know that job any more.") };
        if let Some((step, times)) = task.log.crashed_at().filter(|(_, times)| *times >= 2)
            && self.told_cards.insert(format!("crashed {id} {step}"))
        {
            let way = task.log.entries().iter().rev().find(|e| e.step == step && !e.way.is_empty()).map(|e| e.way.clone()).unwrap_or_default();
            return say(format!("I was cut off {times} times at the same step: {}. Say go on once more if I shall try it again.", cut(&way, 80)));
        }
        let undone = task.goal.look_before_trusting(&task.items, &|c: &Check| world.check(c, &glider_core::Scene::default()));
        let unclear: Vec<String> = task.log.unclear().iter().map(|e| e.way.clone()).collect();
        let note = words::going_on(&words::Break { after, undone: &undone, files: &[], unclear: &unclear });
        // A job that was ended once needs a new switch to stop it.
        if task.stop.is_cancelled() {
            task.stop = glider_core::Stop::new();
        }
        (task.goal.state, task.ended) = (State::Running, None);
        write(task, Entry::state(State::Running, &t.at));
        write_plan(task, t);
        self.next.adopt = Some(Adopt { task: id, said: GO_ON.into(), note });
        Answer::AskModel { said: GO_ON.into(), note: String::new() }
    }

    fn stop(&mut self, all: bool, t: &Time, out: &mut Out) -> Answer {
        let own = self.current;
        let ids: Vec<u64> = self.tasks.values().filter(|task| task.is_live() && (all || own == Some(task.goal.id) || own.is_some() && task.parent == own)).map(|task| task.goal.id).collect();
        self.next = crate::inside::Next::default();
        if ids.is_empty() {
            return say("Nothing runs right now.");
        }
        ids.iter().for_each(|id| self.finish(*id, State::Stopped, t, out));
        say("Stopped.")
    }

    fn stop_task(&mut self, id: u64, t: &Time, out: &mut Out) -> Answer {
        if let Some(old) = self.old.iter().find(|o| o.id == id && !o.state.is_over()).cloned() {
            // Its log has to know it too, or the next start would ask again.
            if self.take_up(&old, t).is_err() {
                return cannot("I cannot write that down right now.");
            }
        }
        if !self.tasks.get(&id).is_some_and(Task::is_live) {
            return cannot("That is over already.");
        }
        let helpers: Vec<u64> = self.tasks.values().filter(|task| task.parent == Some(id) && task.is_live()).map(|task| task.goal.id).collect();
        for id in helpers.into_iter().chain([id]) {
            self.finish(id, State::Stopped, t, out);
        }
        say("Stopped.")
    }

    fn go_behind(&mut self) -> Answer {
        if self.work.is_none() {
            return cannot("I can't work behind the scenes yet.");
        }
        match self.current().filter(|task| task.goal.state == State::Running) {
            Some(task) => {
                task.goes_on_behind = true;
                say("All right. When you ask for something else, this goes on behind the scenes.")
            }
            None => cannot("Nothing runs right now."),
        }
    }

    fn rewind(&mut self, to_part: Option<u32>, t: &Time) -> Answer {
        let Some(n) = to_part else {
            let last = self.newest().filter(|task| !task.undoable.is_empty()).and_then(|task| task.book.attempts().last().map(|a| a.what.way.clone()));
            return match last {
                Some(way) => Answer::AskModel { said: "Undo that".into(), note: format!("The last change was: {}. Take back only that, the quickest way, and look whether it worked.", cut(&way, 160)) },
                None => cannot("There is nothing I could take back."),
            };
        };
        let Some(task) = self.current().filter(|task| (1..=task.goal.parts.len()).contains(&(n as usize))) else { return cannot("There is no such part.") };
        for part in task.goal.parts.iter_mut().skip(n as usize - 1) {
            part.state = State::Running;
        }
        task.fresh = Some(format!("The user wants to go back to the start of part {n}. Look first what is there, and take back what belongs to later parts.\n"));
        write_plan(task, t);
        say(format!("I go back to part {n}. Files and mails of later parts stay until I have looked at them."))
    }

    fn new_thread(&mut self, answer: &str) -> Answer {
        match self.current() {
            Some(task) => {
                task.fresh.get_or_insert_default();
            }
            None => self.next.is_fresh = true,
        }
        say(answer)
    }

    // ------------------------------------------------------------ timers

    fn timer_order(&mut self, text: String, t: &Time, out: &mut Out) -> Answer {
        if text.trim().is_empty() {
            let rows: Vec<String> = self.view(t).timers.into_iter().map(|row| format!("{}: {}{}", row.when, row.name, if row.on { "" } else { " (off)" })).collect();
            return say(if rows.is_empty() { "Nothing is planned.".into() } else { rows.join("\n") });
        }
        let Some(plan) = timer::read(&text, t.wall) else {
            return Answer::AskModel { said: text, note: "The user wants this later, or again and again. Set it with use timer {\"every\":\"\",\"at\":\"\",\"when\":\"\",\"do\":\"\"}.".into() };
        };
        let spoken = timer::spoken(&plan.wake, plan.last, t.wall);
        self.new_timer(&plan.what, plan.wake, plan.last, t, out);
        say(format!("All right, {spoken}: {}.", plan.what.trim_end_matches('.')))
    }

    /// A goal that sleeps. Only its log is written now, and nothing runs until its time.
    pub fn new_timer(&mut self, what: &str, wake: Wake, last: SystemTime, t: &Time, out: &mut Out) -> u64 {
        let id = self.new_task(what, None, t);
        if let Some(task) = self.tasks.get_mut(&id) {
            task.goal.wake = vec![wake];
            task.goal.state = State::Asleep;
            task.slot = Some(last);
            write_slot(task, last, t);
            write_plan(task, t);
            write_view(task);
        }
        out.is_changed = true;
        out.has_work = true;
        id
    }

    fn timer_on(&mut self, id: u64, on: bool, t: &Time, out: &mut Out) -> Answer {
        let Some(task) = self.tasks.get_mut(&id).filter(|task| task.is_live() && !task.goal.wake.is_empty()) else { return cannot("I don't know that one any more.") };
        if on {
            // Rounds that were missed while it was off are not made up.
            let last = task.slot.unwrap_or(t.wall);
            let slot = task.goal.wake.first().map_or(t.wall, |wake| tasks::newest_time(wake, last, t.wall));
            task.slot = Some(slot);
            write_slot(task, slot, t);
        }
        task.goal.state = if on { State::Asleep } else { State::Paused };
        write(task, Entry::state(task.goal.state, &t.at));
        write_plan(task, t);
        out.has_work = true;
        let name = cut(&task.goal.title, 60);
        say(if on { format!("\"{name}\" is on again.") } else { format!("\"{name}\" is off.") })
    }

    // ------------------------------------------------------------ model and usage

    fn context(&self) -> String {
        let Some(task) = self.newest() else { return "Nothing is in my head yet.".into() };
        let f = &task.fill;
        format!("About {} of {} are in use in this chat, {} of them for the page with what matters.", count(f.tokens()), "200 thousand", count(f.page))
    }

    fn usage(&self) -> String {
        let seen = self.ledger.seen();
        let mut out = format!("Today: {} calls with {} tokens.", seen.calls, count(all_of(&seen.today)));
        if seen.without_model > 0 {
            out += &format!(" {} requests needed no model at all.", seen.without_model);
        }
        if let Some(each) = &seen.per_confirmed {
            out += &format!(" Each checked result cost {}.", count(all_of(each)));
        }
        for meter in &seen.meters {
            let share = |s: Option<f32>, name: &str| s.map(|s| format!(" {}: {}% of the {name} is used.", meter.service, (s * 100.0).round())).unwrap_or_default();
            out += &share(meter.window, "window");
            out += &share(meter.week, "week");
        }
        out
    }

    fn choose_model(&mut self, name: &str) -> Answer {
        let small = name.trim().to_lowercase();
        let known = [&self.settings.model, &self.settings.adviser];
        let is_full_name = small.contains('-') && small.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '/' | ':' | '_'));
        let chosen = match small.as_str() {
            "" => None,
            "strong" | "the strong one" | "best" => Some(self.settings.adviser.clone()),
            "quick" | "the quick one" | "fast" => Some(self.settings.model.clone()),
            _ => known.into_iter().find(|m| m.contains(&small)).cloned().or_else(|| is_full_name.then(|| small.clone())),
        };
        let Some(chosen) = chosen.filter(|c| !c.is_empty()) else { return cannot(format!("I can use {} and {}.", self.settings.model, self.settings.adviser)) };
        self.model = Some(chosen.clone());
        self.change_lane();
        say(format!("I use {chosen} from now on."))
    }

    fn choose_effort(&mut self, dial: Dial, only_now: bool, out: &mut Out) -> Answer {
        let wanted = self.prefs.dial(Some(dial));
        if only_now {
            match self.current() {
                Some(task) => task.goal.dial = wanted,
                None => self.next.dial = Some(dial),
            }
        } else {
            self.set_prefs(crate::prefs::Prefs { effort: dial, ..self.prefs.clone() }, out);
            if let Some(task) = self.current() {
                task.goal.dial = wanted;
            }
        }
        self.change_lane();
        let name = format!("{wanted:?}").to_lowercase();
        say(if wanted == dial { format!("Effort: {name}.") } else { format!("Effort: {name}, because you have set that as the highest.") })
    }

    /// The running job begins a new conversation with the first lane of what counts now.
    fn change_lane(&mut self) {
        if let Some(task) = self.current().filter(|task| task.lane.is_some()) {
            (task.lane, task.ups) = (None, 0);
            task.fresh.get_or_insert_default();
        }
    }

    // ------------------------------------------------------------ memory

    fn what_is_known(&self, about: &str) -> String {
        let about = about.trim();
        let rows = self.memory.rows().into_iter().filter(|row| about.is_empty() || crate::find::mentions(&row.text, about) || row.id == about);
        let rows: Vec<String> = rows.map(|row| row.text).collect();
        match rows.len() {
            0 if about.is_empty() => "Nothing yet. Tell me what I should remember.".into(),
            0 => format!("Nothing about {about}."),
            n if n > 12 => format!("{}\nand {} more, on the page Memory.", rows[..12].join("\n"), n - 12),
            _ => rows.join("\n"),
        }
    }

    fn remember_this(&mut self, text: &str, t: &Time, out: &mut Out) -> Answer {
        if text.trim().is_empty() {
            return cannot("What should I remember?");
        }
        if !self.prefs.remembers() || self.is_private {
            return cannot("The memory is off right now.");
        }
        let hear = |all: &mut Everything, text: &str| all.memory.hear(&Said { text, exact: true, pasted: false }, t.wall);
        // The user pressed or typed the command, so these are his words, also without "remember".
        let kept = hear(self, text).or_else(|| hear(self, &format!("Remember that {}", text.trim())));
        self.index_again(t);
        match kept {
            Some(Kept::AskFirst { card }) => {
                out.cards.push((self.current.unwrap_or(0), card));
                say("I ask you once more before I keep it.")
            }
            Some(kept) => match crate::inside::noted(&kept, &self.memory) {
                Some(text) => {
                    self.told_cards.insert(text.clone());
                    say(text)
                }
                None => cannot("I could not keep that. Say it in one plain sentence."),
            },
            None => cannot("I could not keep that. Say it in one plain sentence."),
        }
    }

    fn forget_this(&mut self, what: &str, t: &Time) -> Answer {
        let words = self.memory.forget(what);
        if words.is_empty() {
            return say(if what.trim().is_empty() { "There is nothing to forget.".into() } else { format!("I know nothing about {}.", what.trim()) });
        }
        let is_all_gone = self.forget(&words, t);
        self.index_again(t);
        // Whoever wants something gone has to know when a file still holds it.
        if !is_all_gone || self.memory.save().is_err() {
            return cannot("I don't use it any more, but a file could not be changed and may still hold it. Ask me once more in a moment.");
        }
        say("Forgotten, everywhere.")
    }

    fn private(&mut self, on: bool) -> Answer {
        self.is_private = on;
        if !on {
            return say("I keep things again.");
        }
        if let Some(task) = self.current() {
            // Its log goes away when the job is over. Until then it saves from sending something twice.
            task.goal.private = true;
        }
        say("Nothing of this chat is kept.")
    }

    // ------------------------------------------------------------ what failed

    fn what_was_tried(&self) -> String {
        let here = self.newest().map(|task| [task.book.ruled_out(true), task.book.ruled_out(false)].concat()).unwrap_or_default();
        let mut lines: Vec<String> = here.into_iter().take(8).collect();
        let older = self.memory.bans();
        if lines.is_empty() {
            lines.extend(older.iter().rev().take(5).map(in_words));
        }
        match (lines.is_empty(), older.len()) {
            (true, _) => "Nothing has failed that I would not try again.".into(),
            (false, n) if n > 5 => format!("{}\nIn all I know {n} ways that do not work.", lines.join("\n")),
            _ => lines.join("\n"),
        }
    }

    /// "Try that again anyway": the user's word opens a way, whatever code has seen.
    fn lift(&mut self, card: &str, t: &Time) -> Answer {
        let card = card.trim();
        let mut known: Vec<Ban> = self.newest().map(|task| task.book.bans().to_vec()).unwrap_or_default();
        known.extend(self.memory.bans());
        let is_it = |ban: &&Ban| ban.card == card || !card.is_empty() && crate::find::mentions(&in_words(ban), card);
        let found = if card.is_empty() || card == "that" { known.first() } else { known.iter().find(is_it) };
        let Some(ban) = found.cloned() else {
            // Without a card the newest ways of this job may still rest.
            let Some(task) = self.current() else { return cannot("I know no such way.") };
            task.book.allow();
            return say("All right, I may try it again.");
        };
        for task in self.tasks.values_mut() {
            task.book.lift(&ban.card);
        }
        let way = in_words(&ban);
        self.lessons.push((Ban { seen: 0, ..ban }, String::new()));
        self.learn(t);
        say(format!("All right, I may try it again: {way}"))
    }

    // ------------------------------------------------------------ recipes and research

    fn what_goes_alone(&self) -> String {
        let rows: Vec<String> = self.recipes.all().iter().map(|r| format!("{}: say \"{}\"", r.title, r.say.first().map_or("", String::as_str))).collect();
        if rows.is_empty() { "Nothing yet. What worked twice the same way, I learn to do by myself.".into() } else { rows.join("\n") }
    }

    fn run_recipe(&mut self, id: &str) -> Answer {
        let Some(recipe) = self.recipes.all().iter().find(|r| r.id == id) else { return cannot("I don't know that one any more.") };
        let said = recipe.say.first().cloned().unwrap_or_else(|| recipe.title.clone());
        if said.contains('{') {
            return say(format!("Say it with your own words in the brackets: \"{said}\""));
        }
        self.next.recipe = Some((recipe.id.clone(), said.clone()));
        Answer::AskModel { said, note: String::new() }
    }

    fn delete_recipe(&mut self, id: &str) -> Answer {
        match self.recipes.delete(id) {
            Ok(()) => {
                self.index.remove(id);
                say("Deleted. Its file lies in the folder recipes\\deleted.")
            }
            Err(e) => cannot(format!("I could not delete it: {e}")),
        }
    }

    fn research(&mut self, text: String) -> Answer {
        if text.trim().is_empty() {
            return cannot("What shall I look into?");
        }
        let helpers = self.prefs.dial(None).helpers().clamp(1, self.prefs.helpers.max(1));
        let note = format!(
            "Look into this properly. First tell the user in one sentence that up to {helpers} helpers will read for some minutes and what you want to find out. \
             Split it into at most {helpers} questions that do not overlap, start one helper for each with use helper {{\"kind\":\"look\",\"order\":\"...\",\"places\":[]}}, \
             wait for the reports, and name the source of every statement. What two sources say differently, say so."
        );
        Answer::AskModel { said: text, note }
    }
}

// ---------------------------------------------------------------- words

/// "invoices: part 3 of 5, copy the sums. 12 of 40 done."
fn where_it_is(task: &Task, now: SystemTime) -> String {
    let row = task.row(0.0);
    let mut out = row.title.trim_end_matches('.').to_string();
    if !row.now.is_empty() {
        out += &format!(": {}", row.now);
    }
    if let Some(all) = row.all {
        out += &format!(", {} of {all} done", row.done);
    }
    out += &match row.state {
        State::Running => String::new(),
        State::Asleep if !task.goal.wake.is_empty() => format!(", {}", task.goal.wake.iter().map(|w| timer::spoken(w, task.slot.unwrap_or(now), now)).collect::<Vec<_>>().join(" and ")),
        State::Waiting | State::Asleep => ", waits".into(),
        State::Paused => ", paused".into(),
        over => format!(". {}", ended(over)),
    };
    if let Some(needs) = &row.needs_you {
        out += &format!(". It needs you: {needs}");
    }
    let missing: Vec<String> = task.goal.done.iter().filter(|d| !d.now.is_yes()).map(|d| d.check.to_string()).take(3).collect();
    if task.is_live() && !missing.is_empty() {
        out += &format!(". Not there yet: {}", missing.join(", "));
    }
    out.trim_end_matches('.').to_string() + "."
}

fn ended(state: State) -> &'static str {
    match state {
        State::Proven => "Done and checked.",
        State::Finished => "Done.",
        State::NoWay => "I found no way.",
        State::Impossible => "It cannot work.",
        _ => "Stopped.",
    }
}

fn in_words(ban: &Ban) -> String {
    let what = ban.aim.clone().unwrap_or_else(|| ban.object.clone());
    let how = ban.route.map(words::route).unwrap_or_default();
    let what = if what.is_empty() { how.to_string() } else { format!("{what}, {how}") };
    format!("{}: {}", cut(what.trim_end_matches([',', ' ']), 100), crate::cause::says(&ban.need))
}

fn all_of(used: &Usage) -> u64 {
    used.input + used.cache_read + used.cache_write + used.output
}

/// "12 thousand"
fn count(n: u64) -> String {
    match n {
        0..1_000 => n.to_string(),
        1_000..1_000_000 => format!("{} thousand", (n + 500) / 1_000),
        _ => format!("{:.1} million", n as f64 / 1e6),
    }
}

// ---------------------------------------------------------------- the two that look at the disk

/// Everything the mind has written, and nothing else: no key and no setting of the app is in these.
const DATA: [&str; 6] = ["memory.md", "learned.md", "mind.json", "recipes", "tasks", "usage"];

/// Copying may take a while, so it happens beside, and the user hears when it is there.
fn export(keeper: &Keeper, to: PathBuf) -> Answer {
    let home = keeper.with(|all, t, _| {
        all.flush(t);
        let _ = all.memory.save();
        all.home.clone()
    });
    if to.as_os_str().is_empty() || to.starts_with(&home) {
        return cannot("Give me another folder for that.");
    }
    if let Err(e) = std::fs::create_dir_all(&to) {
        return cannot(format!("I cannot write there: {e}"));
    }
    let (keeper, runtime) = (keeper.clone(), keeper.inner.runtime.clone());
    let answer = format!("I copy everything to {}.", to.display());
    runtime.spawn_blocking(move || {
        let failed = DATA.iter().filter(|name| copy(&home.join(name), &to.join(name)).is_err()).copied().collect::<Vec<_>>();
        let text = if failed.is_empty() { format!("Your data is in {}.", to.display()) } else { format!("Not everything could be copied: {}.", failed.join(", ")) };
        keeper.with(|_, _, out| out.tells.push((0, text)));
    });
    say(answer)
}

fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    if from.is_file() {
        return std::fs::copy(from, to).map(|_| ());
    }
    if !from.is_dir() {
        // What was never written cannot be missing.
        return Ok(());
    }
    std::fs::create_dir_all(to)?;
    std::fs::read_dir(from)?.flatten().try_for_each(|e| copy(&e.path(), &to.join(e.file_name())))
}

fn doctor(keeper: &Keeper) -> Answer {
    let mut found = keeper.trouble();
    let good = keeper.with(|all, t, _| {
        let probe = all.home.join("mind-probe.tmp");
        if let Err(e) = std::fs::write(&probe, b"ok").and_then(|()| std::fs::remove_file(&probe)) {
            found.push(format!("I cannot write in my folder {}: {e}", all.home.display()));
        }
        if let Err(e) = all.memory.save() {
            found.push(format!("The memory cannot be written: {e}"));
        }
        all.flush(t);
        for task in all.tasks.values() {
            found.extend(task.log.trouble().map(|why| format!("The log of \"{}\": {why}", cut(&task.goal.title, 40))));
        }
        if all.is_offline {
            found.push("There is no internet.".into());
        }
        if all.work.is_none() {
            found.push("Work behind the scenes is not ready yet.".into());
        }
        let load = all.world.load();
        if !all.prefs.background_on(load.battery, load.plugged) {
            found.push("The battery is low, so nothing runs behind the scenes.".into());
        }
        let old: &[Old] = &all.old;
        format!("Memory, {} cards, {} recipes and {} earlier jobs are fine.", all.memory.rows().len(), all.recipes.all().len(), old.len())
    });
    say(if found.is_empty() { format!("Everything is all right. {good}") } else { found.join("\n") })
}
