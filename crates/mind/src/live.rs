//! What the brain asks and tells: `Mind` for the keeper. Each answer comes from the record of attempts, the
//! goal, the memory and the ladder; here they are only joined (MIND.md 10.3).

use glider_brain::lines::{Cond, Line, On, Reach};
use glider_brain::mind::{Advice, After, Claim, Gate, Lane, Mind, Now, Over, Said, Sign, Step, Tried};
use glider_core::{Kind as ControlKind, Scene, Usage};

use crate::attempt::{self, Class, Ending, May, Need, Route, Sort, Spot, Verdict};
use crate::check::{Check, Found, on_screen};
use crate::goal::{ItemState, State, Wake, Words, is_job, wants_words};
use crate::inside::{Everything, Out, Running, Time, log_name, noted, write, write_plan};
use crate::ladder::{self, Dial, Stake, Trouble};
use crate::ledger::{Cache, Circumstances, Row, What};
use crate::log::{Entry, Kind};
use crate::memory::{Does, Kept, Propose};
use crate::page::{self, Moment};
use crate::recipe::{self, RecipeState, RecipeStep};
use crate::tasks::{Loose, Stuck, Task};
use crate::tuning::{cut, tokens};
use crate::{Keeper, cause, fold, state, when, words};

/// How long a provider keeps the start of a conversation. The shortest time any of them promises.
const CACHE_S: f64 = 300.0;
/// Every so many calls a job with a list hears how far it is.
const LIST_LINE: u32 = 10;
/// So many steps make a job of something that looked like a small task (4.1).
const STEPS_OF_A_JOB: u32 = 8;

impl Mind for Keeper {
    fn advise(&self, now: &Now) -> Advice {
        self.with(|all, t, out| all.advise(now, t, out))
    }
    fn dead_end(&self, _line: &str, _app: &str) -> Option<String> {
        // `gate` knows more about the step, and the brain asks it instead.
        None
    }
    fn tried(&self, _t: &Tried) {
        // `saw` tells the same with what came of it.
    }
    fn spent(&self, lane: &Lane, usage: &Usage) {
        self.with(|all, t, _| all.spent(lane, usage, t));
    }
    fn talked(&self, _seconds: f32) {
        // The meter of the plan's voice comes through `Keeper::meter`. Seconds are no tokens.
    }
    fn over(&self, goal: u64, how: Over) {
        self.with(|all, t, out| all.over(goal, how, t, out));
    }
    fn remember(&self, what: &str) {
        self.with(|all, t, out| all.remember(what, t, out));
    }
    fn gate(&self, s: &Step) -> Gate {
        self.with(|all, t, _| all.gate(s, t))
    }
    fn sending(&self, step: u64) -> bool {
        self.with(|all, t, _| all.sending(step, t))
    }
    fn saw(&self, a: &After) {
        self.with(|all, t, out| all.saw(a, t, out));
    }
    fn claims_done(&self, goal: u64, text: &str, scene: &Scene) -> Claim {
        self.with(|all, t, out| all.claims_done(goal, text, scene, t, out))
    }
    fn said(&self, goal: u64, w: &Said) {
        self.with(|all, t, out| all.said(goal, w, t, out));
    }
    fn noticed(&self, goal: u64, scene: &Scene) {
        self.with(|all, t, _| all.noticed(goal, scene, t));
    }
}

impl Everything {
    // ------------------------------------------------------------ the user speaks

    pub fn said(&mut self, goal: u64, w: &Said, t: &Time, out: &mut Out) {
        self.hear(w, t, out);
        out.is_changed = true;
        if self.go_on_with(goal, w.text) {
            return;
        }
        let is_running = self.task(goal).is_some_and(|task| task.is_live());
        if !is_running {
            self.begin(goal, w, t);
            return;
        }
        let is_goal = std::mem::take(&mut self.next.is_goal);
        let Some(task) = self.task(goal) else { return };
        let words = shortened(task, w);
        if is_goal {
            (task.wants_plan, task.had_plan_card) = (true, true);
            task.notes_to_model.push(words::plan_card());
        }
        task.book.spoke(&words);
        task.needs_you = None;
        if says_it_was_wrong(&words) {
            task.book.wrong(&words);
        }
        // Whether to stop or to wait is up to the brain. It tells how it ended.
        if matches!(task.goal.say(&words, t.wall), Words::Addition | Words::Change) {
            write(task, Entry::new(Kind::Said, &t.at, &words));
            write_plan(task, t);
        }
    }

    /// Rules and facts in the user's own words are kept without a model, and he hears about it.
    fn hear(&mut self, w: &Said, t: &Time, out: &mut Out) {
        if self.is_private {
            return;
        }
        if let Some(kept) = self.memory.hear(w, t.wall) {
            self.tell_kept(&kept, t, out);
        }
    }

    pub fn tell_kept(&mut self, kept: &Kept, t: &Time, out: &mut Out) {
        let id = self.current.unwrap_or(0);
        if let Kept::AskFirst { card } = kept {
            out.cards.push((id, card.clone()));
            return;
        }
        let Some(text) = noted(kept, &self.memory) else { return };
        // The model often asks for the same thing again that code has just heard itself.
        if self.told_cards.insert(text.clone()) {
            out.tells.push((id, text));
        }
        out.is_changed = true;
        self.index_again(t);
    }

    /// "Go on": the brain's new request belongs to a job that is already known.
    fn go_on_with(&mut self, goal: u64, text: &str) -> bool {
        let is_meant = self.next.adopt.as_ref().is_some_and(|a| a.said.trim() == text.trim() && self.tasks.contains_key(&a.task));
        let Some(adopt) = self.next.adopt.take().filter(|_| is_meant) else { return false };
        self.numbers.insert(goal, adopt.task);
        self.current = Some(adopt.task);
        if let Some(task) = self.tasks.get_mut(&adopt.task) {
            task.goal.state = State::Running;
            task.ended = None;
            task.fresh = Some(adopt.note);
            task.lane = None;
        }
        true
    }

    fn begin(&mut self, goal: u64, w: &Said, t: &Time) {
        let next = std::mem::take(&mut self.next);
        // "That was wrong" is about what was just done, so its record goes on.
        let before = self.newest().filter(|_| says_it_was_wrong(w.text)).map(|task| task.goal.id);
        let book = before.and_then(|id| self.tasks.get_mut(&id)).map(|task| std::mem::replace(&mut task.book, crate::attempt::Book::new(crate::tuning::Tuning::default(), Vec::new())));
        let id = self.new_task("", next.dial.or_else(|| Dial::from_words(w.text)), t);
        self.numbers.insert(goal, id);
        self.current = Some(id);
        let world = self.world.clone();
        let Some(task) = self.tasks.get_mut(&id) else { return };
        let words = shortened(task, w);
        let (dial, private) = (task.goal.dial, task.goal.private);
        task.goal = crate::goal::Goal { private, ..crate::goal::Goal::new(id, 0, &words, t.wall, dial) };
        if let Some(mut book) = book {
            book.wrong(&words);
            task.book = book;
        }
        write(task, Entry::new(Kind::Said, &t.at, &words));
        write_plan(task, t);
        // How the files of the request are now, to see later whether anything has changed.
        for path in files_to_make(&words) {
            world.check(&Check::FileChanged(path.into()), &Scene::default());
        }
        // A goal gets the card for the plan in any case.
        task.wants_plan = next.is_goal;
        task.fresh = next.is_fresh.then(String::new);
        if next.plan_first {
            task.notes_to_model.push("PLAN\nThe user wants to hear the plan first: send it with use task, then ask \"Shall I?\" with the plan in two sentences.".into());
        }
        if let Some((recipe, _)) = next.recipe.filter(|(_, said)| said.trim() == w.text.trim()) {
            task.recipe = Some((recipe, t.run));
        }
        if let Some(plan) = next.plan {
            // Its mistakes were named when it came.
            let _ = self.plan(id, &plan, t);
        }
    }

    /// The model wants something remembered. Only the user's own words can prove it.
    fn remember(&mut self, what: &str, t: &Time, out: &mut Out) {
        if self.is_private {
            return;
        }
        let kept = self.memory.propose(Propose::Sentence(what), false, t.wall);
        self.tell_kept(&kept, t, out);
        if kept == Kept::NotYourWords
            && let Some(task) = self.current()
        {
            task.notes_to_model.push("not stored: the user did not say this".into());
        }
    }

    // ------------------------------------------------------------ before a model is asked

    fn advise(&mut self, now: &Now, t: &Time, out: &mut Out) -> Advice {
        if self.task(now.goal).is_none()
            && let Some(first) = now.said.first()
        {
            // Nobody has told about these words, so nothing is known about how they came.
            self.begin(now.goal, &Said { text: first, exact: false, pasted: false }, t);
        }
        let Some(&id) = self.numbers.get(&now.goal) else {
            let lane = now.lane.is_none().then(|| ladder::first(self.prefs.dial(None), &self.lanes()));
            return Advice { lane, ..Advice::default() };
        };
        out.is_changed = true;
        self.current = Some(id);
        let mut advice = if now.turns == 0 || now.lane.is_none() { self.first_turn(id, now, t) } else { self.next_turn(id, now, t) };
        let Some(task) = self.tasks.get_mut(&id) else { return advice };
        let more = std::mem::take(&mut task.notes_to_model);
        add_notes(&mut advice.note, more);
        if let Some(lane) = &advice.lane {
            task.lane = Some(lane.clone());
        }
        if task.lane.is_none() {
            task.lane = now.lane.cloned();
        }
        task.written += u64::from(tokens(&advice.note));
        advice
    }

    fn first_turn(&mut self, id: u64, now: &Now, t: &Time) -> Advice {
        let (lanes, remembers) = (self.lanes(), self.uses_recipes());
        let Some(task) = self.tasks.get_mut(&id) else { return Advice::default() };
        let dial = task.goal.dial;
        let mut advice = Advice { lane: now.lane.is_none().then(|| ladder::first(dial, &lanes)), ..Advice::default() };
        if let Some(after) = task.fresh.take() {
            advice.fresh = Some(join(&self.new_page(id, now.scene, t), &after));
            return advice;
        }
        let said: Vec<String> = task.goal.words().map(String::from).collect();
        let said = said.join(". ");
        if remembers && self.ready_way(id, &said, t, &mut advice) {
            return advice;
        }
        let mut notes = Vec::new();
        let facts = if self.is_private { Vec::new() } else { self.memory.named_in(&said) };
        if !facts.is_empty() {
            notes.push(facts.join("\n"));
        }
        let Some(task) = self.tasks.get_mut(&id) else { return advice };
        let is_plan_wanted = task.goal.parts.is_empty() && (task.wants_plan || dial.always_plans() || (is_job(&said) && dial != Dial::Low));
        if is_plan_wanted {
            task.had_plan_card = true;
            notes.push(words::plan_card());
            // Only where they are: whole guides would cost 400 tokens each, also when nobody needs them.
            let guides: Vec<String> = recipe::guides_for(&said).into_iter().map(|name| format!("use recall {{\"open\":\"guide {name}\"}}")).collect();
            if !guides.is_empty() {
                notes.push(format!("Exact commands and traps: {}", guides.join(" and ")));
            }
        }
        add_notes(&mut advice.note, notes);
        advice
    }

    /// A trusted recipe that fits the words exactly runs without a model. A new one is only shown.
    fn ready_way(&mut self, id: u64, said: &str, t: &Time, advice: &mut Advice) -> bool {
        let Some(task) = self.tasks.get_mut(&id) else { return false };
        let picked = task.recipe.as_ref().and_then(|(id, _)| self.recipes.all().iter().find(|r| r.id == *id));
        let (recipe, steps, is_trusted) = match (picked, self.recipes.fitting(said)) {
            (Some(r), _) => (r.id.clone(), r.steps.clone(), r.state == RecipeState::Trusted),
            (None, Some(m)) if m.exact => (m.id, m.steps, m.state == RecipeState::Trusted),
            _ => return false,
        };
        let lines = |steps: &[RecipeStep]| -> Vec<String> {
            steps.iter().flat_map(|s| [Some(s.line.clone()), (!s.check.is_empty()).then(|| format!("expect {}", s.check))]).flatten().collect()
        };
        task.recipe = Some((recipe.clone(), t.run));
        self.index.shown(&recipe);
        if is_trusted {
            advice.ready = lines(&steps);
            return true;
        }
        add_notes(&mut advice.note, vec![format!("This worked for the same wish before, check each step:\n{}", cut(&lines(&steps).join("\n"), 560))]);
        false
    }

    fn next_turn(&mut self, id: u64, now: &Now, t: &Time) -> Advice {
        let mut advice = Advice::default();
        let lanes = self.lanes();
        let tuning = self.tuning.clone();
        let Some(task) = self.tasks.get_mut(&id) else { return advice };
        task.progress.turn();
        task.fill.talk = now.context.saturating_sub(task.fill.page);
        let cries = now.signs.iter().filter(|s| **s == Sign::AskedForHelp).count() as u32;
        task.cries += cries;
        // The model's own "I am stuck" counts as one failed way.
        if cries > 0 && task.stuck.is_none() {
            let aim = task.back.as_ref().map(|(aim, _)| aim.clone()).or_else(|| task.book.last_failed().map(|(aim, _)| aim)).unwrap_or_default();
            let failed = task.book.failed_routes(&aim) + task.cries;
            if failed >= 2 || task.book.attempts().is_empty() {
                task.stuck = Some(Stuck { why: Trouble::WayBlocked, aim, app: String::new() });
            }
        }
        // A stronger model that brings nothing within its loan makes room for the next step.
        if task.stuck.is_none() && task.ups > 0 && task.calls_since_up > ladder::loan(task.ups - 1) {
            task.stuck = Some(Stuck { why: Trouble::NoProgress, aim: String::new(), app: String::new() });
        }
        let page_size = task.fill.page;
        if let Some(stuck) = task.stuck.take() {
            self.go_another_way(id, &stuck, now, t, &mut advice);
            return advice;
        }
        if task.lane.is_none() {
            // The user has chosen another model or effort.
            let first = ladder::first(task.goal.dial, &lanes);
            advice.lane = now.lane.is_some_and(|l| *l != first).then_some(first);
        }
        if let Some(after) = task.fresh.take() {
            advice.fresh = Some(join(&self.new_page(id, now.scene, t), &after));
        } else {
            let moment = Moment { part_done: task.part_done, more_parts: task.goal.current().is_some(), half_done: false, idle_s: t.run - task.called_at, cache_s: CACHE_S };
            task.fill.step_at = price_step(now.lane.map_or("", |l| &l.model));
            let first = ladder::first(task.goal.dial, &lanes);
            // A finished part ends the loan of the stronger model.
            let goes_down = task.part_done && task.ups > 0 && now.lane.is_some_and(|l| *l != first);
            if goes_down {
                (task.ups, task.at_the_top) = (0, false);
                advice.lane = Some(first);
            }
            if goes_down || page::should_end(&task.fill, &tuning, &moment).is_some() && now.context > page_size {
                let missing = task.goal.parts.iter().rev().find(|p| p.state.is_over()).map(|p| task.goal.not_given(p.n, &task.notes)).unwrap_or_default();
                if missing.is_empty() || std::mem::replace(&mut task.asked_for_values, true) || goes_down {
                    advice.fresh = Some(self.new_page(id, now.scene, t));
                } else {
                    advice.note = format!("{} Write each as use note {{\"name\":\"\",\"is\":\"\",\"source\":\"\"}}.", words::still_missing(&missing).trim_end());
                }
            }
        }
        self.where_it_stands(id, &mut advice);
        advice
    }

    /// The last line of a message in a job with a plan: which part, and what is missing.
    fn where_it_stands(&mut self, id: u64, advice: &mut Advice) {
        let Some(task) = self.tasks.get_mut(&id) else { return };
        if task.goal.parts.is_empty() {
            // What needs so many steps is a job, whatever it looked like.
            if task.steps >= STEPS_OF_A_JOB && !task.had_plan_card && task.goal.dial != Dial::Low {
                task.had_plan_card = true;
                add_notes(&mut advice.note, vec![words::plan_card()]);
            }
            return;
        }
        let Some(part) = task.goal.current() else { return };
        let (n, all) = task.goal.place(part.n);
        let usual = self.ledger.usual_calls(part.kind());
        let counts = task.items.counts(part.n);
        let what = if counts.all > 0 { format!("{} of {} done, {}", counts.all - counts.open(), counts.all, part.what) } else { part.what.clone() };
        let mut lines = Vec::new();
        if task.progress.is_quiet(&self.tuning)
            && let Some(open) = part.checks.iter().find(|d| !d.now.is_yes())
        {
            lines.push(format!("Still missing: {}", cut(&format!("{}: {}", open.check, open.now.text()), 160)));
            task.progress.moved();
        }
        let calls = if counts.all > 0 { 0 } else { part.calls };
        let is_too_dear = task.progress.is_too_dear(calls, usual, &self.tuning) && advice.fresh.is_none();
        // The line is a help and no must. When our own texts have become too much of the cost, it stops (7.2).
        // With a list it says little new, because each step names its item.
        let is_wanted = counts.all == 0 || part.calls.is_multiple_of(LIST_LINE) || !lines.is_empty();
        if is_wanted && !ladder::over_own_share(&self.ledger.rows_of(id), task.written, &self.tuning) {
            lines.push(words::at(n, all, &what, part.calls, usual));
        }
        if is_too_dear {
            lines.insert(0, "This part has cost three times the usual. Plan it anew: use task {\"parts\":[...]}".into());
            task.progress.used = 0;
            if let Some(n) = task.goal.current().map(|p| p.n)
                && let Some(part) = task.goal.parts.iter_mut().find(|p| p.n == n)
            {
                part.calls = 0;
            }
        }
        add_notes(&mut advice.note, lines);
    }

    /// A way was given up (1.8): first back with the same model, then the stronger one, then one last round.
    fn go_another_way(&mut self, id: u64, stuck: &Stuck, now: &Now, t: &Time, advice: &mut Advice) {
        let (lanes, world) = (self.lanes(), self.world.clone());
        let probe = |n: &Need| world.probe(n);
        let Some(task) = self.tasks.get_mut(&id) else { return };
        let lane = now.lane.cloned().unwrap_or_else(|| ladder::first(task.goal.dial, &lanes));
        let went_back = task.back.as_ref().filter(|(aim, _)| *aim == stuck.aim || stuck.aim.is_empty()).map_or(0, |(_, times)| *times);
        task.back = Some((stuck.aim.clone(), went_back + 1));
        task.refused_done = 0;
        let mut open = task.book.open_routes(&stuck.aim, &stuck.app, &probe);
        let ruled_out: Vec<String> = [task.book.ruled_out(true), task.book.ruled_out(false)].concat().into_iter().take(4).map(|w| cut(&w, 110)).collect();
        let is_first = went_back == 0 && matches!(stuck.why, Trouble::WayBlocked | Trouble::Circle) && !ruled_out.is_empty();
        if is_first {
            advice.undo = task.to_take_back();
        } else if let Some(higher) = ladder::next(&lane, stuck.why, task.ups, task.goal.dial, stake(task).is_high(), &lanes) {
            task.ups += 1;
            task.calls_since_up = 0;
            advice.lane = Some(higher);
        } else {
            task.at_the_top = true;
            // The dead ways never, the resting ones a last time.
            open = task.book.last_round(&stuck.aim);
        }
        let takes_over = advice.lane.is_some();
        let part = task.goal.current();
        let what = part.map(|p| p.what.clone()).unwrap_or_else(|| cut(&task.goal.words().collect::<Vec<_>>().join("; "), 400));
        let check = part.and_then(|p| p.checks.first()).or(task.goal.done.first()).map(|d| d.check.to_string()).unwrap_or_default();
        let note = if takes_over {
            let (dead, resting) = (task.book.ruled_out(true), task.book.ruled_out(false));
            words::takeover(&words::Takeover { part: &what, check: &check, dead: &shortest(dead), no_effect: &shortest(resting), open: &open, guess: "" })
        } else {
            words::ruled_out(&ruled_out, if stuck.aim.is_empty() { &what } else { &stuck.aim }, &open)
        };
        let known = self.known_way_out(id, stuck, t);
        let guide = self.guide_once(id, &stuck.app);
        advice.fresh = Some(join(&self.new_page(id, now.scene, t), &guide));
        add_notes(&mut advice.note, [known, Some(note)].into_iter().flatten().collect());
    }

    /// The guide of a program in which a way has failed, once for each job.
    fn guide_once(&mut self, id: u64, app: &str) -> String {
        let name = recipe::program(app);
        let Some(task) = self.tasks.get_mut(&id).filter(|task| !task.guides.contains(&name)) else { return String::new() };
        task.guides.push(name);
        recipe::guide(&self.home, app).map(|text| format!("GUIDE for {app}:\n{}", text.trim_end())).unwrap_or_default()
    }

    /// The single best record of the same aim from other days (2.5, "stuck").
    fn known_way_out(&mut self, id: u64, stuck: &Stuck, t: &Time) -> Option<String> {
        if self.is_private || !self.prefs.remembers() {
            return None;
        }
        let words = self.tasks.get(&id)?.goal.words().collect::<Vec<_>>().join(" ");
        let hit = self.index.offer(&stuck.app, &format!("{} {words}", stuck.aim), t.wall)?;
        self.index.shown(&hit.id);
        Some(format!("From another day: {}", cut(&hit.line, 300)))
    }

    // ------------------------------------------------------------ before a step

    fn gate(&mut self, s: &Step, t: &Time) -> Gate {
        if self.is_closed {
            return Gate::No("Glider is closing.".into());
        }
        let id = self.task_for_steps(s.goal, t);
        let world = self.world.clone();
        let version = world.version(s.app);
        if let Some(v) = &version
            && self.versions.insert(format!("{} {v}", s.app))
        {
            self.recipes.new_version(&format!("{} {v}", s.app));
        }
        let day_used = self.day_budget_is_used();
        let Some(task) = self.tasks.get_mut(&id) else { return Gate::Go { step: 0, note: None } };
        if task.stop.is_cancelled() {
            return Gate::No("The user has stopped this job. Write done \"Stopped.\"".into());
        }
        let step = Step { goal: id, ..*s };
        let target = attempt::target(&step);
        let before = state::prints(s.scene, target, version.as_deref(), &self.restless);
        let spot = spot(task, &step, version, s.scene);
        let site = spot.site.clone();
        let what = attempt::begin(&step, &spot, before);
        let mut question = None;
        if what.exact.sort != Sort::Quiet {
            match forbidden(task, self.memory.rules(), &step) {
                Some((Does::Refuse, say)) => return Gate::No(words::failed(s.words, true, &format!("the user said: \"{say}\""), &[Route::User])),
                Some((_, say)) => question = Some(format!("You said: \"{say}\". Shall I do it this time: {}?", s.words)),
                None => {}
            }
        }
        let is_dear = what.exact.sort == Sort::Doing && !task.may_cost && (day_used || is_over(self.prefs.task_budget, &task.used));
        if is_dear && question.is_none() {
            question = Some(over_budget(day_used, &task.used));
        }
        let mark = what.mark();
        let elsewhere = mark.as_deref().and_then(|mark| self.sent_elsewhere(mark, id, t.wall));
        let Some(task) = self.tasks.get_mut(&id) else { return Gate::Go { step: 0, note: None } };
        if let (Some(mark), Some(at)) = (&mark, elsewhere) {
            // Another task may have sent this. Its answer never came, so this one has to look first (4.4).
            if task.log.sent(mark) == crate::log::Sent::Never && !task.looked_up.contains(mark) {
                task.looked_up.push(mark.clone());
                task.book.settle(mark, None, s.about, at);
            }
        }
        // The model has planned this step before the last one showed what it did, so another way to the same
        // thing would do it twice.
        // A control that was not there before is the next step, and no second way.
        let is_next = || target.is_some_and(|i| task.seen.as_ref().is_some_and(|seen| !seen.items.iter().any(|old| old.kind == i.kind && old.name == i.name)));
        let may_repeat = what.class != Class::Plain || s.reach == Reach::Lasting && !is_next();
        if what.exact.sort == Sort::Doing && may_repeat && is_wished(task, s.scene) == Some(true) && came_late(task, s.scene, &self.restless, t) == Some(Verdict::Worked) {
            return Gate::No(worked_late(task));
        }
        task.book.clock(t.wall, t.run);
        let is_unknown = mark.as_deref().is_some_and(|m| matches!(task.log.sent(m), crate::log::Sent::Unknown { .. })) || elsewhere.is_some();
        let running = Running {
            task: id,
            line: s.line.clone(),
            name: target.map(|i| i.name.clone()).unwrap_or_default(),
            kind: target.map(|i| i.kind),
            can_undo: s.reach == Reach::Undoable,
            site,
            over_budget: is_dear,
            what,
        };
        match task.book.may(&running.what, &|n| world.probe(n)) {
            May::Wait { ms } => Gate::Wait { ms, why: "it is not ready yet".into() },
            May::No { dead, why, open, go_back } => {
                if go_back {
                    task.stuck = Some(Stuck { why: Trouble::WayBlocked, aim: running.what.aim.clone(), app: running.what.app.clone() });
                }
                Gate::No(words::failed(s.words, dead, &why, &open))
            }
            May::Ask { about, at } => {
                let time = when::clock(at, when::offset(at));
                let asked = if is_unknown { may_have_sent(&about, &time) } else { words::sent_before(&about, &time) };
                Gate::Ask { step: self.let_go(running), question: asked }
            }
            May::Go { different } => {
                let step = self.let_go(running);
                match question {
                    Some(question) => Gate::Ask { step, question },
                    None => Gate::Go { step, note: different.map(|d| words::changed_here(&d, s.words)) },
                }
            }
        }
    }

    /// Steps of the user's own rules and of other programs come with no goal. They get one record of their own.
    fn task_for_steps(&mut self, goal: u64, t: &Time) -> u64 {
        if let Some(id) = self.numbers.get(&goal).filter(|id| self.tasks.contains_key(id)) {
            return *id;
        }
        let id = self.new_task("", None, t);
        if let Some(task) = self.tasks.get_mut(&id) {
            // Nobody has to go on with it after a restart, but its steps have to stand in a log.
            task.goal.state = State::Stopped;
            write(task, Entry::state(State::Stopped, &t.at));
        }
        self.numbers.insert(goal, id);
        id
    }

    fn day_budget_is_used(&self) -> bool {
        self.prefs.day_budget > 0 && ladder::weight(&self.ledger.seen().today) > self.prefs.day_budget as f64
    }

    fn sending(&mut self, step: u64, t: &Time) -> bool {
        // Number 0 and unknown ones were never judged here, so there is nothing to write.
        let Some(running) = self.running.get(&step) else { return !self.is_closed };
        if running.what.exact.sort == Sort::Quiet {
            return true;
        }
        let Some(task) = self.tasks.get_mut(&running.task) else { return true };
        task.may_cost |= running.over_budget;
        let mark = running.what.mark().unwrap_or_default();
        let entry = Entry::planned(step, &running.what, &mark, &t.at);
        // What cannot be taken back has to be on the disk before it happens, or it does not happen.
        let is_kept = running.what.class != Class::Plain;
        task.log.add(entry, is_kept).is_ok() || !is_kept
    }

    // ------------------------------------------------------------ after a step

    fn saw(&mut self, a: &After, t: &Time, out: &mut Out) {
        let Some(running) = self.running.remove(&a.step) else { return };
        let id = running.task;
        let (world, version) = (self.world.clone(), running.what.version.clone());
        let item = same_control(a.scene, &running);
        let after = state::prints(a.scene, item, version.as_deref(), &self.restless);
        let sort = running.what.exact.sort;
        let Some(task) = self.tasks.get_mut(&id) else { return };
        if running.what.exact.tool && sort == Sort::Reading {
            // What a tool has read is not on the screen, so the screen must not say that it was nothing new.
            task.book.read(&format!("the answer of step {}", a.step));
        }
        let seen = attempt::end(running.what.clone(), a, after, t.run);
        // Windows often say why something did not work. Code checks it, and then nobody runs into it again.
        if sort == Sort::Doing && !seen.what.exact.tool && matches!(seen.verdict, Verdict::NoEffect | Verdict::Elsewhere | Verdict::Changed)
            && let Some(need) = said_by_window(task.seen.as_ref(), a.scene)
            && let Some(why) = task.book.told_by_window(&need, &|n| world.probe(n))
        {
            task.notes_to_model.push(format!("{why} (code checked)"));
        }
        write(task, Entry::seen(&seen, &t.at));
        let log = format!("{}#{}", log_name(task), a.step);
        let app = seen.what.app.clone();
        let bans = task.book.add(seen.clone());
        (task.last_step, task.last_acted) = (Some(a.step), t.run);
        task.last_wanted = a.wanted.map(|(cond, ..)| cond.clone());
        task.seen = Some(a.scene.clone());
        if sort == Sort::Doing {
            task.steps += 1;
            task.progress.step();
            task.note_step(&running, &seen, a);
        }
        self.lessons.extend(bans.into_iter().map(|ban| (ban, log.clone())));
        if sort == Sort::Doing && !seen.what.exact.tool && matches!(seen.verdict, Verdict::Worked | Verdict::Changed) && !self.is_private {
            self.memory.reacted(&app, a.ms);
            if let Some(ms) = self.memory.usual_ms(&app)
                && let Some(task) = self.tasks.get_mut(&id)
            {
                task.book.reacts(&app, ms);
            }
        }
        if sort == Sort::Doing && matches!(seen.verdict, Verdict::Worked | Verdict::Changed | Verdict::AlreadyTrue) {
            self.look_at_part(id, &running, a.scene, t);
        } else if running.what.exact.tool && seen.verdict == Verdict::Failed {
            self.help_with_words(id, &running);
        }
        out.is_changed = true;
        out.has_work = true;
    }

    /// Several texts for one tool that it could not read: its help card once more (1.6, `Wording`).
    fn help_with_words(&mut self, id: u64, running: &Running) {
        let Line::Use { tool, .. } = bare(&running.line) else { return };
        let Some(task) = self.tasks.get_mut(&id) else { return };
        if task.book.wrong_texts(tool) == u32::from(self.tuning.wording.0) {
            task.notes_to_model.push(words::card_again(tool, &format!("write help {tool} before the next call, it shows every field")));
        }
    }

    /// After a step that worked: is an item finished, or the whole part (4.3)?
    fn look_at_part(&mut self, id: u64, running: &Running, scene: &Scene, t: &Time) {
        let world = self.world.clone();
        let look = |c: &Check| world.check(c, scene);
        let Some(task) = self.tasks.get_mut(&id).filter(|task| !task.goal.parts.is_empty()) else { return };
        let Some(part) = task.goal.current() else { return };
        let (n, kind, is_list) = (part.n, part.kind(), part.each.is_some());
        let mut moved = false;
        if is_list {
            let line = running.line.to_string();
            // The item the step names, else the next one of the list.
            let next = task.items.next(n).cloned();
            let item = next.filter(|i| names(&line, &i.name)).or_else(|| task.items.of(n).find(|i| i.state.is_open() && names(&line, &i.name)).cloned()).or_else(|| task.items.next(n).cloned());
            if let Some(new) = item.and_then(|item| task.goal.look_at_item(&item, false, &look)) {
                moved |= new.state == ItemState::Done;
                let line = task.items.set(new);
                let _ = task.log.add_item(&line);
            }
        }
        let open = task.items.counts(n).open();
        // A list of 500 is not looked at as a whole while things on it are open.
        if !is_list || open == 0 {
            let seen = task.goal.look_at_part(&task.items, &look);
            moved |= seen.moved;
            if seen.ended {
                self.part_is_over(id, n, kind, t);
                return;
            }
        }
        if moved {
            task.moved();
        }
    }

    pub fn part_is_over(&mut self, id: u64, n: u32, kind: &str, t: &Time) {
        let Some(task) = self.tasks.get_mut(&id) else { return };
        task.moved();
        task.part_done = true;
        task.back = None;
        task.progress.used = 0;
        let calls = task.goal.parts.iter().find(|p| p.n == n).map_or(0, |p| p.calls);
        let counts = task.items.counts(n);
        let calls = if counts.all > 0 { calls.div_ceil(counts.all) } else { calls };
        let _ = self.ledger.part_over(kind, calls, t.wall, task.goal.private);
        let drift = task.goal.drift(&task.touched, &task.notes);
        task.notes_to_model.extend(drift.into_iter().take(2));
        task.touched.clear();
        write_plan(task, t);
        crate::inside::write_view(task);
    }

    fn noticed(&mut self, goal: u64, scene: &Scene, t: &Time) {
        let Some(&id) = self.numbers.get(&goal) else { return };
        let Some(task) = self.tasks.get_mut(&id) else { return };
        if let Some(before) = &task.seen
            && before.window.as_ref().map(|w| w.hwnd) == scene.window.as_ref().map(|w| w.hwnd)
        {
            self.restless.learn(before, scene, t.run - task.last_acted, &self.tuning);
        }
        if came_late(task, scene, &self.restless, t) == Some(Verdict::Worked) {
            // It was told "not true after 3 s", so it would do it once more.
            task.notes_to_model.push(format!("NOTE: {}", worked_late(task)));
        }
        task.book.read(&readable(scene));
        task.seen = Some(scene.clone());
    }

    // ------------------------------------------------------------ usage

    fn spent(&mut self, lane: &Lane, used: &Usage, t: &Time) {
        let id = self.current.unwrap_or(0);
        let is_private = self.is_private;
        let mut row = Row {
            at: t.at.clone(),
            task: id,
            part: 0,
            what: What::Work,
            thread: 0,
            door: String::new(),
            model: lane.model.clone(),
            effort: dial_of(lane),
            used: *used,
            ms: 0,
            cache: Cache::NotTold,
        };
        if let Some(task) = self.tasks.get_mut(&id) {
            let is_first = task.fill.talk == 0;
            let now = Circumstances { first: is_first, new_lane: false, idle_s: t.run - task.called_at, cache_s: CACHE_S };
            (row.thread, row.cache) = (task.thread, Cache::of(used, &now));
            task.called_at = t.run;
            task.calls += 1;
            task.used += *used;
            let weight = ladder::weight(used) as u64;
            task.progress.used += weight;
            task.calls_since_up += u32::from(task.ups > 0);
            if let Some(n) = task.goal.current().map(|p| p.n)
                && let Some(part) = task.goal.parts.iter_mut().find(|p| p.n == n)
            {
                part.calls += 1;
                row.part = n;
            }
        }
        // A full disk is told at the next quiet moment. The count in memory is right.
        let _ = self.ledger.add(row, is_private);
    }

    // ------------------------------------------------------------ the end

    fn claims_done(&mut self, goal: u64, text: &str, scene: &Scene, t: &Time, out: &mut Out) -> Claim {
        self.noticed(goal, scene, t);
        let Some(&id) = self.numbers.get(&goal) else { return Claim::CannotProve(String::new()) };
        let world = self.world.clone();
        let look = |c: &Check| world.check(c, scene);
        out.is_changed = true;
        let Some(task) = self.tasks.get_mut(&id) else { return Claim::CannotProve(String::new()) };
        if task.stop.is_cancelled() {
            return Claim::NotDone("Stopped.".into());
        }
        let failed: Vec<String> = task.loose.iter().filter(|l| !l.is_unsure).map(|l| l.words.clone()).collect();
        let mut claim = task.goal.claims_done(&task.items, &failed, &look);
        if gives_up(text) {
            return if claim == Claim::Proven { claim } else { self.no_way_left(id, t) };
        }
        let has_checks = !task.goal.done.is_empty() || !task.items.is_empty();
        if !has_checks && matches!(claim, Claim::CannotProve(_)) {
            claim = without_checks(task, &look);
        }
        match claim {
            Claim::NotYet(why) => self.not_yet(id, why, has_checks, t),
            Claim::CannotProve(what) => {
                task.goal.state = State::Finished;
                Claim::CannotProve(what)
            }
            other => other,
        }
    }

    /// "Done" was said and code sees that it is not. The third time in a row with nothing new it is over.
    fn not_yet(&mut self, id: u64, why: String, has_checks: bool, t: &Time) -> Claim {
        let Some(task) = self.tasks.get_mut(&id) else { return Claim::NotYet(why) };
        task.goal.state = State::Running;
        task.refused_done += 1;
        write(task, Entry::new(Kind::Check, &t.at, &cut(&why, 300)));
        if !has_checks && task.refused_done >= 2 {
            // Without a check nobody can say more than this. The user hears what is open.
            task.goal.state = State::Finished;
            let open: Vec<String> = task.loose.iter().map(|l| format!("whether {} did what you wanted", l.words)).take(2).collect();
            return Claim::CannotProve(words::finished(&if open.is_empty() { vec!["whether it is done".into()] } else { open }));
        }
        if task.at_the_top && task.refused_done >= 2 || task.refused_done >= 4 {
            task.goal.state = State::NoWay;
            return Claim::NotDone(words::not_done(&task.missing()));
        }
        if task.refused_done >= 2 {
            let aim = task.book.last_failed().map(|(aim, _)| aim).unwrap_or_default();
            task.stuck = Some(Stuck { why: Trouble::ResultWrong, aim, app: String::new() });
        }
        Claim::NotYet(why)
    }

    /// The model says that it cannot be done. It decides nothing: code looks whether that is so (1.10).
    fn no_way_left(&mut self, id: u64, t: &Time) -> Claim {
        let world = self.world.clone();
        let probe = |n: &Need| world.probe(n);
        let Some(task) = self.tasks.get_mut(&id) else { return Claim::CannotProve(String::new()) };
        task.goal.state = State::Running;
        let checks: Vec<&Check> = task.goal.done.iter().map(|d| &d.check).collect();
        let contradicts = checks.iter().enumerate().any(|(n, a)| a.contradicts_itself() || checks[n + 1..].iter().any(|b| a.contradicts(b)));
        if contradicts {
            task.goal.state = State::Impossible;
            return Claim::NotDone(words::cannot_work("two of the wishes contradict each other"));
        }
        let Some((aim, app)) = task.book.last_failed() else {
            // Nothing was tried that failed, so the model's own words are the best answer there is.
            task.goal.state = State::NoWay;
            return Claim::CannotProve(String::new());
        };
        match task.book.ending(&aim, &probe) {
            Ending::Impossible(need) => {
                task.goal.state = State::Impossible;
                Claim::NotDone(words::cannot_work(&cause::says(&need)))
            }
            Ending::Blocked(need) => {
                task.goal.wake.push(Wake::Met(need.clone()));
                task.goal.state = State::Asleep;
                task.needs_you = matches!(cause::nature(&need), cause::Nature::NeedsUser).then(|| cause::says(&need));
                write_plan(task, t);
                Claim::NotDone(words::waiting_for(&cause::opens(&need)))
            }
            Ending::StillOpen(open) if !task.was_pushed && !task.at_the_top => {
                task.was_pushed = true;
                if task.back.as_ref().is_none_or(|(old, _)| *old != aim) {
                    task.stuck = Some(Stuck { why: Trouble::WayBlocked, aim, app });
                }
                Claim::NotYet(format!("There are ways nobody has tried. open: {}. Take the first one that fits. If none does, say exactly what is missing.", words::ways(&open)))
            }
            _ => {
                task.goal.state = State::NoWay;
                let mut tried: Vec<String> = task.book.closed_ways().into_iter().map(|w| w.way).collect();
                tried.dedup();
                tried.truncate(3);
                Claim::NotDone(words::no_way(&tried))
            }
        }
    }

    fn over(&mut self, goal: u64, how: Over, t: &Time, out: &mut Out) {
        // Glider is closing. What runs now is no finished job, and goes on after the next start.
        if self.is_closed {
            return;
        }
        let Some(&id) = self.numbers.get(&goal) else { return };
        let Some(task) = self.tasks.get_mut(&id) else { return };
        out.is_changed = true;
        out.has_work = true;
        // It sleeps until something is there, or goes on behind the scenes.
        if task.goal.state == State::Asleep || std::mem::take(&mut task.goes_on_behind) && how != Over::Stopped {
            if task.goal.state != State::Asleep {
                task.goal.state = State::Asleep;
                task.goal.wake = vec![Wake::At(t.wall)];
            }
            write(task, Entry::state(State::Asleep, &t.at));
            write_plan(task, t);
            return;
        }
        let state = match (how, task.goal.state) {
            (_, over) if over.is_over() => over,
            (Over::Done, _) => State::Finished,
            (Over::Failed, _) => State::NoWay,
            (Over::Stopped | Over::Replaced, _) => State::Stopped,
        };
        self.finish(id, state, t, out);
    }
}

impl Task {
    /// What a step did for the task: is something open now, was something made good, could it run again?
    fn note_step(&mut self, running: &Running, seen: &attempt::Attempt, a: &After) {
        let what = &seen.what;
        let is_good = matches!(seen.verdict, Verdict::Worked | Verdict::AlreadyTrue | Verdict::Changed);
        if running.can_undo && seen.verdict != Verdict::Failed && seen.verdict != Verdict::Refused {
            self.undoable.push(is_good);
        }
        if is_good {
            self.worked += 1;
            self.refused_done = 0;
            let is_proven = seen.verdict == Verdict::Worked && a.wanted.is_some_and(|(.., now)| now);
            self.loose.retain(|l| l.aim != what.aim && l.key != what.key() && !(is_proven && l.app == what.app) && !makes_good(l, &what.way));
        }
        match seen.verdict {
            Verdict::Failed | Verdict::NoEffect | Verdict::NothingNew | Verdict::Elsewhere | Verdict::OffBy | Verdict::Unknown => {
                let is_unsure = seen.verdict == Verdict::Unknown;
                self.loose.retain(|l| l.key != what.key());
                self.loose.push(Loose { step: seen.step, key: what.key(), aim: what.aim.clone(), app: what.app.clone(), words: what.way.clone(), file: file_of_script(&running.line), is_unsure });
                self.loose.drain(..self.loose.len().saturating_sub(20));
            }
            _ => {}
        }
        let place = [&what.app, &running.site].into_iter().filter(|p| !p.is_empty());
        for place in place {
            if !self.touched.contains(place) {
                self.touched.push(place.clone());
            }
        }
        if what.route == Route::File && is_good && fold::is_path(&what.object) {
            self.files.retain(|f| *f != what.object);
            self.files.push(what.object.clone());
        }
        self.keep_way(running, seen.verdict, a.wanted.map(|(cond, ..)| cond));
    }

    /// Keeps the step for a recipe, by name and with its check. One step that has no lasting name, or that worked
    /// without a check, and the whole way cannot run without a model.
    fn keep_way(&mut self, running: &Running, verdict: Verdict, wanted: Option<&Cond>) {
        if !matches!(verdict, Verdict::Worked | Verdict::Changed) {
            return;
        }
        let Some(ways) = &mut self.ways else { return };
        let step = by_name(&running.line, &running.name, running.kind).filter(|_| ways.len() < 60);
        match step {
            Some(line) => ways.push(RecipeStep { line: line.to_string(), check: wanted.map(Cond::to_string).unwrap_or_default() }),
            None => self.ways = None,
        }
    }

    /// What is not there yet, in words for the ear.
    fn missing(&self) -> Vec<String> {
        let open = self.goal.done.iter().filter(|d| !d.now.is_yes());
        let mut out: Vec<String> = open.map(|d| thing(&d.check)).take(3).collect();
        let left: u32 = self.goal.parts.iter().map(|p| self.items.counts(p.n).open()).sum();
        if left > 0 {
            out.push(format!("{left} of the list"));
        }
        out
    }
}

// ---------------------------------------------------------------- small helpers

/// Whether a later step made the same thing in another way: "press Save" did not work, "files write" did.
fn makes_good(failed: &Loose, worked: &str) -> bool {
    const MAKES: [&str; 14] = ["save", "export", "write", "copy", "create", "make", "print", "convert", "download", "copy-item", "set-content", "new-item", "out-file", "saveas"];
    let makes = |text: &str| text.to_lowercase().split(|c: char| !(c.is_alphanumeric() || c == '-')).any(|w| MAKES.contains(&w));
    let wanted = failed.file.clone().or_else(|| last_file(&failed.words));
    (failed.file.is_some() || makes(&failed.words)) && makes(worked) && wanted.is_none_or(|name| last_file(worked) == Some(name))
}

/// The name of the last file in a text, without its folder.
fn last_file(text: &str) -> Option<String> {
    cause::paths_in(text).last().map(|p| p.rsplit('\\').next().unwrap_or(p).to_lowercase())
}

/// What a script in a program or a command line was about: usually the last file in it is the one it makes.
fn file_of_script(line: &Line) -> Option<String> {
    let Line::Use { tool, input } = line else { return None };
    let field = match tool.as_str() {
        "expert" => "script",
        "shell" => "command",
        _ => return None,
    };
    last_file(&input[field].as_str()?.replace('\'', "\""))
}

fn add_notes(note: &mut String, more: Vec<String>) {
    for text in more.into_iter().filter(|m| !m.trim().is_empty()) {
        if !note.is_empty() {
            note.push('\n');
        }
        note.push_str(text.trim_end());
    }
}

fn join(page: &str, after: &str) -> String {
    if after.trim().is_empty() { page.to_string() } else { format!("{}\n{}", page.trim_end(), after.trim_end()) }
}

fn shortest(lines: Vec<String>) -> Vec<String> {
    lines.into_iter().take(4).map(|l| cut(&l, 100)).collect()
}

/// Pasted blocks go into a file of their own, and only their beginning stays in the goal.
fn shortened(task: &mut Task, w: &Said) -> String {
    const LONG: usize = 1_200;
    if !w.pasted || w.text.chars().count() <= LONG {
        return w.text.to_string();
    }
    match task.log.keep(w.text) {
        Ok(name) => crate::goal::Goal::pasted(w.text, &name),
        Err(_) => w.text.to_string(),
    }
}

fn says_it_was_wrong(words: &str) -> bool {
    let small = fold::name(words);
    ["that was wrong", "that's wrong", "that is wrong", "this is wrong", "that was not right", "not like that", "wrong,"].iter().any(|s| small.starts_with(s) || small.starts_with(&format!("no, {s}")))
}

/// The model says itself that it did not work.
fn gives_up(text: &str) -> bool {
    let small = fold::name(text);
    const STARTS: [&str; 10] = ["not done", "no way", "i can't", "i cannot", "i could not", "i couldn't", "it can't be", "it cannot be", "this can't be", "this cannot be"];
    STARTS.iter().any(|s| small.starts_with(s))
}

/// What new texts in a window say is missing.
fn said_by_window(before: Option<&Scene>, now: &Scene) -> Option<Need> {
    let is_new = |i: &&glider_core::Item| before.is_none_or(|b| b.items.iter().all(|old| old.name != i.name));
    let texts: Vec<&str> = now.items.iter().filter(is_new).map(|i| i.name.as_str()).filter(|n| n.len() > 6).collect();
    let fields: Vec<&str> = now.items.iter().filter(|i| !i.password).filter_map(|i| i.value.as_deref()).collect();
    cause::told_by_window(&texts, &fields)
}

fn stake(task: &Task) -> Stake {
    Stake { unseen_content: false, files: task.files.len() as u32, unchecked_wish: !task.goal.dropped.is_empty() }
}

/// From how many tokens on a call costs more, by the price lists of today.
fn price_step(model: &str) -> Option<u64> {
    if model.contains("haiku") {
        Some(100_000)
    } else if model.contains("luna") {
        Some(272_000)
    } else {
        None
    }
}

fn dial_of(lane: &Lane) -> Dial {
    use glider_core::Effort;
    match lane.effort {
        Effort::Quick | Effort::Low => Dial::Low,
        Effort::Medium => Dial::Medium,
        Effort::High => Dial::High,
        Effort::Extra => Dial::Extra,
        Effort::Max => Dial::Max,
    }
}

fn is_over(budget: u64, used: &Usage) -> bool {
    budget > 0 && ladder::weight(used) > budget as f64
}

fn over_budget(is_day: bool, used: &Usage) -> String {
    if is_day {
        return "Today has used more than the limit you have set. Go on?".into();
    }
    format!("This job has used {} tokens, more than the limit you have set. Go on?", used.input + used.cache_read + used.cache_write + used.output)
}

fn may_have_sent(about: &str, time: &str) -> String {
    let to = if about.trim().is_empty() { "this".into() } else { format!("to {}", words::quoted(about)) };
    format!("I may have already sent {to} at {time}, and I cannot see whether it went out. Send it again?")
}

/// Where in the job a step belongs.
fn spot(task: &Task, s: &Step, version: Option<String>, scene: &Scene) -> Spot {
    let part = task.goal.current();
    let n = part.map_or(0, |p| p.n);
    // Only what is sent needs to know which thing of the list it is for: two people are two mails.
    let is_once = Class::of(s.line, s.reach, s.risk) == Class::Once;
    let item = if is_once && !task.items.is_empty() {
        let text = format!("{} {}", s.about, s.line);
        task.items.of(n).find(|i| names(&text, &i.name)).or_else(|| task.items.next(n)).map(|i| i.n)
    } else {
        None
    };
    let part_aim = part.and_then(|p| p.checks.first()).map(|d| d.check.to_string()).unwrap_or_default();
    Spot { part: n, round: task.goal.round, item, part_aim, version, site: site_of(scene) }
}

/// The host in the address bar of a browser.
fn site_of(scene: &Scene) -> String {
    const BROWSERS: [&str; 6] = ["chrome", "msedge", "firefox", "brave", "opera", "vivaldi"];
    if !scene.window.as_ref().is_some_and(|w| BROWSERS.contains(&w.app.as_str())) {
        return String::new();
    }
    let bar = scene.items.iter().find(|i| matches!(i.kind, ControlKind::Edit | ControlKind::Combo) && i.name.to_lowercase().contains("address"));
    let address = bar.and_then(|i| i.value.as_deref()).unwrap_or_default();
    let host = address.split("://").last().unwrap_or_default().split(['/', '?', '#', ' ']).next().unwrap_or_default();
    if host.contains('.') { host.trim_start_matches("www.").to_lowercase() } else { String::new() }
}

/// The first wish of the user that speaks against this step, the strict ones first.
fn forbidden(task: &Task, rules: &[crate::memory::Rule], s: &Step) -> Option<(Does, String)> {
    let all = || task.goal.limits.iter().chain(rules);
    [Does::Refuse, Does::AskFirst].into_iter().find_map(|does| all().find(|r| r.does == does && r.touches(s)).map(|r| (does, r.say.clone())))
}

/// The control of a step in a newer list.
fn same_control<'a>(scene: &'a Scene, running: &Running) -> Option<&'a glider_core::Item> {
    if running.kind.is_none() || running.what.object.is_empty() {
        return None;
    }
    let is_it = |i: &&glider_core::Item| Some(i.kind) == running.kind && state::identity(scene, i) == running.what.object;
    // Its name nearly always stays the same, and comparing names is quick.
    scene.items.iter().filter(|i| i.name == running.name).find(is_it).or_else(|| scene.items.iter().filter(|i| i.name != running.name).find(is_it))
}

/// What a person could read in the window, without numbers of controls and places.
fn readable(scene: &Scene) -> String {
    let title = scene.window.iter().map(|w| w.title.as_str());
    let items = scene.items.iter().filter(|i| !i.password).flat_map(|i| [Some(i.name.as_str()), i.value.as_deref()]).flatten();
    title.chain(items).filter(|t| !t.trim().is_empty()).collect::<Vec<_>>().join("\n")
}

fn bare(line: &Line) -> &Line {
    match line {
        Line::Careful(line) => bare(line),
        line => line,
    }
}

/// Whether a line names this item: "INV-1" does not stand in "INV-10".
fn names(line: &str, item: &str) -> bool {
    let (line, item) = (line.to_lowercase(), item.to_lowercase());
    if item.trim().is_empty() {
        return false;
    }
    let is_edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
    line.match_indices(&item).any(|(at, _)| is_edge(line[..at].chars().next_back()) && is_edge(line[at + item.len()..].chars().next()))
}

/// The same line with the name of its control. None = it has none that lasts.
fn by_name(line: &Line, name: &str, kind: Option<ControlKind>) -> Option<Line> {
    let on = |old: &On| match old {
        On::Name { .. } => Some(old.clone()),
        On::Row(_) | On::Spot(..) if !name.trim().is_empty() => Some(On::Name { name: name.to_string(), kind, nth: None }),
        _ => None,
    };
    Some(match line {
        Line::Press { on: old, button, times, hold, .. } => Line::Press { on: on(old)?, name: None, button: *button, times: *times, hold: hold.clone() },
        Line::Set { on: old, text } => Line::Set { on: on(old)?, text: text.clone() },
        Line::Choose { on: old, option } => Line::Choose { on: on(old)?, option: option.clone() },
        Line::Toggle { on: old, to } => Line::Toggle { on: on(old)?, to: *to },
        Line::Careful(line) => Line::Careful(Box::new(by_name(line, name, kind)?)),
        Line::Key { .. } | Line::Type { .. } | Line::Open { .. } | Line::Window { .. } | Line::Use { .. } => line.clone(),
        _ => return None,
    })
}

/// Files the user wants to have, from his own words: "save it as D:\out\a.pdf". Only whole paths with an ending,
/// because a name with a space in it cannot be told from the words behind it.
fn files_to_make(said: &str) -> Vec<String> {
    const MAKES: [&str; 12] = ["save", "export", "write", "make", "create", "copy", "download", "put", "convert", "print", "build", "store"];
    let small = said.to_lowercase();
    let makes = small.split(|c: char| !c.is_alphanumeric()).any(|w| MAKES.contains(&w));
    if !makes || wants_words(said) {
        return Vec::new();
    }
    let is_file = |w: &&str| w.as_bytes().get(1) == Some(&b':') && w.as_bytes().get(2) == Some(&b'\\') && w.rsplit('\\').next().is_some_and(|name| name.trim_end_matches('.').contains('.'));
    let paths: Vec<String> = said.split_whitespace().map(|w| w.trim_matches(|c: char| matches!(c, '"' | '\'' | ',' | ';' | ')' | '(' | '.' | '!'))).filter(is_file).map(String::from).collect();
    // "Copy A to B": only the last one is new.
    paths.into_iter().last().into_iter().collect()
}

/// A finished task without any check: what can code still say about it?
fn without_checks(task: &Task, look: &dyn Fn(&Check) -> Found) -> Claim {
    let said = task.goal.words().last().unwrap_or_default().to_string();
    let first = task.goal.words().next().unwrap_or_default().to_string();
    for path in files_to_make(&first) {
        let changed = look(&Check::FileChanged(path.clone().into()));
        let there = look(&Check::FileExists(path.clone().into()));
        if let (Found::No(_), _) | (_, Found::No(_)) = (&there, &changed) {
            return Claim::NotYet(format!("{path} is not there, or it is still the old one."));
        }
    }
    if let Some(open) = task.loose.iter().rev().find(|l| l.is_unsure) {
        return Claim::CannotProve(words::finished(&[format!("whether {} worked", open.words)]));
    }
    let is_order = said.split_whitespace().take(3).any(|w| fold::verb(w).is_some()) && !wants_words(&said);
    if is_order && task.worked == 0 && task.recipe.is_none() && task.calls > 0 {
        return Claim::NotYet("No step was carried out yet.".into());
    }
    // The last step changed something, but nobody has said what should have changed.
    let last = task.book.attempts().iter().rev().find(|a| a.what.exact.sort == Sort::Doing);
    match last {
        Some(a) if a.verdict == Verdict::Changed && !a.what.exact.tool && a.what.route != Route::Link => Claim::CannotProve(words::finished(&[format!("whether {} did all you wanted", a.what.way)])),
        _ => Claim::CannotProve(String::new()),
    }
}

/// Whether the wish of the last step is true on the screen now. None = nobody can tell.
fn is_wished(task: &Task, scene: &Scene) -> Option<bool> {
    match on_screen(task.last_wanted.as_ref()?, scene) {
        Found::Yes(_) => Some(true),
        Found::No(_) => Some(false),
        Found::CannotTell(_) => None,
    }
}

/// The scene was read again without a step. Gives the new verdict of the last step if it shows an effect now.
fn came_late(task: &mut Task, scene: &Scene, restless: &state::Restless, t: &Time) -> Option<Verdict> {
    let step = task.last_step?;
    // The version is part of the place, so without it nothing would ever look the same as after the step.
    let version = task.book.attempts().last().and_then(|a| a.what.version.clone());
    let now = state::prints(scene, None, version.as_deref(), restless);
    let verdict = task.book.look_again(step, now, is_wished(task, scene))?;
    write(task, Entry { step, verdict: Some(verdict), ..Entry::new(Kind::Late, &t.at, "") });
    if verdict == Verdict::Worked {
        task.loose.retain(|l| l.step != step);
        task.moved();
    }
    Some(verdict)
}

fn worked_late(task: &Task) -> String {
    let way = task.book.attempts().last().map_or("the last step", |a| a.what.way.as_str());
    let sign = task.last_wanted.as_ref().map(Cond::to_string).unwrap_or_default();
    format!("{way} did work, only later: {sign} is true now. Do not do it a second time.")
}

/// What a check is about, for a sentence that is spoken.
fn thing(check: &Check) -> String {
    match check {
        Check::FileExists(path) | Check::FileChanged(path) | Check::FileHas(path, _) | Check::FileAtLeast(path, _) => path.display().to_string(),
        other => other.to_string(),
    }
}
