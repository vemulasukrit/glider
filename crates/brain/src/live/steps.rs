//! Lines on their way to the screen: one after the other, each held, asked about, done and
//! checked. Rules run between them.

use std::sync::Arc;

use glider_core::{Approval, Blocked, CallResult, Decision, Question, Risk, Scene, Status, Stop};
use tokio::time::Duration;

use super::{Back, Card, Entry, From, Job, Live, Msg, Outside, Phase, Request, Rule, Step, Sure, Untold, Waiting, Words};
use crate::consent::{Deed, Verdict, Words as Said, agreed, agreed_for};
use crate::deeds;
use crate::lines::{Cond, Line, On, Reach, Reader};
use crate::look::{Found, SMALL, blocking, read};
use crate::mind::{Claim, Over, Seen, Sign, Tried};
use crate::rules::{Timer, Waited, was_true};
use crate::stakes;
use crate::run::{Before, ERROR, Open, Ready, Report, label, looks_same};
use crate::talk::Letter;
use super::hear::{PASTED, who};
use crate::words::{cut, inner};

/// `until ... do press` may go round so often, and so many seconds, before the model looks at it again.
const ROUNDS: u32 = 3;
const ROUNDS_S: f64 = 12.0;

/// An unanswered question closes after this. Silence never means yes.
const PATIENCE: Duration = Duration::from_secs(45);
const LEFT_OUT: &str = "left out, it failed twice already: ";
/// `until ... do` ends when its step changed nothing so often in a row.
const USELESS: u32 = 5;

impl Live {
    /// Starts the next line if nothing is in the way. Called whenever something ended.
    pub(super) fn pump(&mut self) {
        while self.step.is_none() && !self.is_blocked() {
            // A rule that fires all the time must not keep the user's own wish waiting for ever.
            let is_rule = |j: &Job| matches!(j.from, From::Rule { .. });
            let other = self.jobs.iter().position(|j| !is_rule(j));
            if self.rule_ran && self.waiting.is_none() && self.helping.is_none() && !self.jobs.is_empty() {
                self.rule_ran = false;
                if let Some(job) = other.and_then(|n| self.jobs.remove(n)) {
                    self.start(job);
                } else {
                    self.nothing_left();
                }
                continue;
            }
            // While a line waits for something, only rules and its own repeated step may run.
            let next = match &self.waiting {
                // The same while an agent works, which may use the screen for it.
                _ if self.helping.is_some() => {
                    let may_act = self.waiting.as_ref().is_none_or(|w| w.step.job.from != From::Outside);
                    self.jobs.iter().position(|j| (is_rule(j) && !is_agent(&j.line)) || (j.from == From::Outside && may_act))
                }
                Some(_) => self.jobs.iter().position(|j| matches!(j.from, From::Rule { .. } | From::Loop)),
                None => (!self.jobs.is_empty()).then_some(0),
            };
            let Some(job) = next.and_then(|n| self.jobs.remove(n)) else { break };
            self.rule_ran = is_rule(&job);
            self.start(job);
        }
        if self.step.is_some() || self.is_blocked() {
            return;
        }
        if self.helping.is_some() {
            self.serve_agent();
        } else if self.waiting.is_none() && self.jobs.is_empty() {
            self.nothing_left();
        }
    }

    /// Answers the agent that works for the task, and takes what it wants next.
    fn serve_agent(&mut self) {
        let is_at_work = self.jobs.iter().any(|j| j.from == From::Outside) || self.waiting.as_ref().is_some_and(|w| w.step.job.from == From::Outside);
        if self.outside.is_some() {
            if is_at_work {
                return;
            }
            self.answer_outside();
        }
        if let Some(request) = self.outside_next.pop_front() {
            self.serve_outside(request);
        }
    }

    fn nothing_left(&mut self) {
        if self.task.as_ref().is_some_and(|t| t.waits) {
            return;
        }
        // While the user speaks the model is asked once. The rest of the sentence is worth more than a second guess.
        if self.task.as_ref().is_some_and(|t| t.turns > 0 && t.sure <= Sure::Loose) {
            return;
        }
        if self.turn.is_none() {
            self.tell_mind();
        }
        if self.outside.is_some() {
            return self.answer_outside();
        }
        let Some(task) = &self.task else { return };
        if self.turn.is_some() {
            return;
        }
        if task.known {
            // Known commands need no model, and no word about it.
            if task.sure >= Sure::Local {
                self.start(Job { line: Line::Done { text: "Done".into() }, from: From::Known, it: None });
            }
            return;
        }
        self.begin_turn();
    }

    /// How far a step may reach right now.
    fn allowed(&self, from: &From) -> Reach {
        match from {
            From::Rule { .. } | From::Outside => Reach::Lasting,
            _ => self.task.as_ref().map_or(Reach::Harmless, |t| t.sure.allows()),
        }
    }

    fn may(&self, reach: Reach, from: &From) -> bool {
        reach <= self.allowed(from) && !(reach == Reach::Lasting && self.is_frozen())
    }

    fn start(&mut self, mut job: Job) {
        if !matches!(job.line, Line::Expect { .. }) {
            self.tell_mind();
        }
        let mut careful = false;
        while let Line::Careful(inner) = job.line {
            (careful, job.line) = (true, *inner);
        }
        if job.from == From::Loop && is_agent(&job.line) {
            return self.fail(&job.from, format!("FAILED: {} -> an agent cannot be started again and again", cut(&job.line.to_string(), 80)));
        }
        self.one_by_one(&mut job, careful);
        let step = Step { id: self.next(), job, careful, is_grave: false, ticket: 0, phase: Phase::Preparing, stop: Stop::new() };
        let own = matches!(
            step.job.line,
            Line::Say { .. } | Line::Ask { .. } | Line::Help { .. } | Line::Heard { .. } | Line::Language { .. } | Line::Remember { .. } | Line::When { .. } | Line::Hard { .. } | Line::Skip | Line::Sleep | Line::Done { .. } | Line::Wake { .. }
        );
        // Talking and ending need the whole sentence. Everything else is judged when its control is known.
        let is_quiet = matches!(step.job.line, Line::Help { .. } | Line::Heard { .. } | Line::Hard { .. });
        // An answer that is only shown disturbs nobody who is speaking.
        let is_shown = matches!(step.job.line, Line::Say { .. }) && self.allowed(&step.job.from) == Reach::Lasting && !matches!(step.job.from, From::Rule { .. });
        if own && !is_quiet && !is_shown && !self.may(Reach::Lasting, &step.job.from) {
            self.step = Some(step);
            self.hold();
            return;
        }
        if own { self.do_own(step) } else { self.prepare(step) }
    }

    /// "key enter x3": after the first one the cursor may be on a button that sends. So each press is a
    /// step of its own, which looks where it goes.
    fn one_by_one(&mut self, job: &mut Job, careful: bool) {
        let Line::Key { combo, times } = &mut job.line else { return };
        if *times < 2 || !deeds::is_one_by_one(combo, &self.scene) {
            return;
        }
        let rest = Line::Key { combo: combo.clone(), times: *times - 1 };
        *times = 1;
        // `until ... do` comes round again anyway.
        if job.from != From::Loop {
            self.jobs.push_front(Job { line: if careful { Line::Careful(Box::new(rest)) } else { rest }, from: job.from.clone(), it: None });
        }
    }

    /// Lines that need no hands.
    fn do_own(&mut self, step: Step) {
        let (line, from, id) = (step.job.line.clone(), step.job.from.clone(), step.id);
        if matches!(line, Line::Skip) { self.unshown = None } else { self.show_late() }
        match line {
            Line::Say { text } => {
                self.answers();
                let mut whole = text.clone();
                if let Some(task) = &mut self.task {
                    // An answer in several lines is one answer. A remark about the work before it is not part of it.
                    if std::mem::replace(&mut task.goes_on, true) && !task.told.is_empty() {
                        whole = format!("{}\n\n{text}", task.told);
                    }
                    task.told.clone_from(&whole);
                }
                // A reminder is always said aloud: nobody may be looking.
                if matches!(from, From::Rule { .. }) {
                    self.body().talk.say(&text);
                } else if self.by_voice {
                    self.body().talk.say(&text);
                }
                self.body().face.saying(&whole);
                self.talked();
                self.ran("say", "ok");
            }
            Line::Ask { text, choices } => {
                self.answers();
                let (face, talk, q) = (self.runner.body.face.clone(), self.runner.body.talk.clone(), Question { text: text.clone(), choices: choices.clone() });
                if self.by_voice {
                    talk.say(&if choices.is_empty() { text } else { format!("{text} {}?", choices.join(", or ")) });
                }
                let card = self.beside(async move { Msg::Replied { step: id, answer: face.ask(q).await } });
                self.step = Some(Step { phase: Phase::Question { _card: Card(card), since: self.now() }, ..step });
            }
            Line::Help { topic } => {
                let is_known = self.convo.as_ref().is_some_and(|c| c.cards.contains(&topic));
                let card = match self.cards.card(&topic) {
                    Ok(_) if is_known => format!("CARD {topic}: you have it already, further up."),
                    Ok(card) => {
                        if let Some(c) = &mut self.convo {
                            c.cards.insert(topic.clone());
                        }
                        self.talked();
                        format!("CARD {topic}: {card}")
                    }
                    Err(why) => format!("FAILED: help {topic} -> {why}"),
                };
                self.fact(&from, card);
            }
            // The words as they were meant are shown and kept. What the user agreed to is only what was really heard.
            Line::Heard { text } => {
                let Some(task) = &mut self.task else { return };
                let heard = task.said.last().cloned().unwrap_or_default();
                task.meant = Some(text.clone());
                self.body().face.heard(&text, true);
                if let Some((old, new)) = self.learned.learn(&heard, &text) {
                    glider_core::trail::note(&format!("learned: \"{old}\" was \"{new}\""));
                }
            }
            // A text on the screen may ask for this as well. What stays needs the user's own words.
            Line::Remember { what } if !stakes::may_remember(&what, &self.own_words()) => {
                self.fail(&from, format!("REFUSED: remember \"{}\" -> the user did not ask to keep this", cut(&what, 60)));
            }
            Line::When { step, ref cond, .. } if !self.starts_it_himself(cond) && !stakes::may_be_a_rule(&step, &self.own_words()) => {
                self.fail(&from, format!("REFUSED: when ... do {} -> the user did not ask for this", cut(&step.to_string(), 60)));
            }
            Line::Language { name } => match glider_core::settings::language(&name) {
                Some(new) => {
                    // From the file, so that nothing which only counts for now is kept with it.
                    let kept = glider_core::Settings { language: new.name.into(), ..glider_core::Settings::load() };
                    if kept.save().is_ok() {
                        self.settings.language = new.name.into();
                        self.body().talk.language();
                        self.ran("language", &format!("{} is heard from now on", new.name));
                    } else {
                        self.fail(&from, "FAILED: language -> the setting could not be written".into());
                    }
                }
                None => self.fail(&from, format!("FAILED: language \"{}\" -> his voice is not understood in this language yet, typed words are. Tell him so", cut(&name, 30))),
            },
            Line::Remember { what } => {
                self.runner.mind.remember(&what);
                self.ran("remember", "ok");
            }
            Line::When { cond: Cond::Time(words), step: line, always } => self.begin_at_a_time(step, words, *line, always),
            Line::When { cond, step, always } => self.add_rule(cond, *step, always, None),
            Line::Hard { why } => {
                self.sign(Sign::AskedForHelp);
                self.fact(&from, format!("NOTE: the quick model gave up: {why}"));
            }
            Line::Wake { why } => self.wake(&from, &why),
            // Only the words that came in between were for somebody else.
            // If there were none, "skip" means that there is nothing left to do. To ask again would go round for ever.
            Line::Skip if self.task.as_ref().is_some_and(|t| (t.asked_words || !t.letter.words.is_empty()) && (t.said.len() > 1 || t.letter.words.is_empty() && t.overheard)) => {
                if let Some(task) = &mut self.task {
                    task.overheard = false;
                }
                self.fact(&from, "NOTE: go on with the task, those words were not for you".into());
            }
            Line::Skip => {
                let now = self.now();
                // After steps or an answer "skip" only means that there is nothing more to do.
                let is_foreign = self.task.as_ref().is_some_and(|t| t.tried.is_empty() && t.told.is_empty() && t.letter.ran.is_empty());
                if is_foreign {
                    self.not_for_us.push(now);
                    self.passed = self.task.as_ref().and_then(|t| t.take);
                    self.warm_judge();
                }
                if let Some(take) = self.task.as_ref().filter(|_| is_foreign).and_then(|t| t.take) {
                    self.body().talk.not_for_us(take);
                }
                self.end(Over::Done);
                self.status(Status::Idle);
            }
            Line::Sleep => {
                self.end(Over::Done);
                self.go_to_sleep();
            }
            Line::Done { text } => self.done(step, &text),
            _ => {}
        }
    }

    /// "Turn the page when I snap": the user makes the sound on purpose, and is there when the step is judged.
    fn starts_it_himself(&self, cond: &Cond) -> bool {
        let said = self.own_words().to_lowercase();
        matches!(cond, Cond::Sound(_)) && (said.contains("snap") || said.contains("clap"))
    }

    /// What the user said for this task, and the questions that he said yes to.
    fn own_words(&self) -> String {
        self.task.as_ref().map(|t| t.said.iter().chain(&t.agreed).cloned().collect::<Vec<_>>().join("\n")).unwrap_or_default()
    }

    /// "Done" is only believed if the last step had an effect.
    fn done(&mut self, step: Step, text: &str) {
        let Some(task) = &mut self.task else { return };
        if !task.letter.words.is_empty() && !task.known {
            // The user said more meanwhile, so it is not over.
            return;
        }
        let useless = task.last.as_ref().filter(|(_, seen)| matches!(seen, Seen::Nothing | Seen::Failed | Seen::Partly)).map(|(line, _)| line.clone());
        if let Some(line) = useless
            && !std::mem::replace(&mut task.refused_done, true)
        {
            task.signs.add(Sign::DoneButNot);
            task.letter.facts.push(format!("NOT DONE: {line} had no effect. Look at the screen, or do it another way."));
            return;
        }
        let text = cut(if text.trim().is_empty() { "Done" } else { text }, 60);
        // The mind may know what was asked for, and look whether all of it is there.
        let (goal, id, scene, mind) = (task.goal, step.id, self.scene.clone(), self.runner.mind.clone());
        self.beside(async move {
            let said = text.clone();
            let claim = blocking(move || mind.claims_done(goal, &said, &scene)).await;
            Msg::Claimed { step: id, text, claim: claim.unwrap_or(Claim::CannotProve(String::new())) }
        });
        self.step = Some(Step { phase: Phase::Proving, ..step });
    }

    pub(super) fn claimed(&mut self, id: u64, text: &str, claim: Claim) {
        if self.step.take_if(|s| s.id == id && matches!(s.phase, Phase::Proving)).is_none() {
            return;
        }
        let Some(task) = &mut self.task else { return };
        if task.letter.words.is_empty() || task.known {
            match claim {
                Claim::Proven => self.finish(text),
                Claim::CannotProve(what) => {
                    self.finish(text);
                    if !what.trim().is_empty() {
                        self.speak(&what);
                    }
                }
                Claim::NotYet(what) => {
                    task.known = false;
                    task.signs.add(Sign::DoneButNot);
                    task.letter.facts.push(format!("NOT DONE: {what}"));
                }
                Claim::NotDone(what) => self.trouble(&what, ""),
            }
        }
        self.pump();
    }

    // ---------------------------------------------------------------- finding, holding, asking

    fn prepare(&mut self, step: Step) {
        let from = &step.job.from;
        let task = self.task.as_ref().filter(|_| !matches!(from, From::Rule { .. } | From::Outside));
        let goal = task.map_or(0, |t| t.goal);
        let said = match from {
            From::Rule { said, .. } => said.clone(),
            _ => task.map(|t| t.said.iter().chain(&t.agreed).cloned().collect::<Vec<_>>().join("\n")).unwrap_or_default(),
        };
        let before = Before {
            view: self.view(from, step.job.it.clone()),
            said,
            // A rule works with what is there. The user may have seen it, see `matters`.
            untouched: task.is_none_or(|t| t.untouched) && *from != From::Outside,
            typed: task.map(|t| t.typed.clone()).unwrap_or_default(),
            careful: step.careful,
            goal,
            // Nobody writes the line of a rule again.
            may_ask_name: !matches!(from, From::Rule { .. }) && self.asked_name != Some(goal),
            looped: false,
            is_late: task.is_some_and(|t| t.awaited.is_some()),
            free: self.free.load(std::sync::atomic::Ordering::Relaxed),
        };
        let (runner, line, id) = (self.runner.clone(), step.job.line.clone(), step.id);
        self.beside(async move { Msg::Prepared { step: id, result: runner.prepare(&line, before).await } });
        self.step = Some(step);
    }

    /// Looks at everything again, because time went by. A yes counts only for what is there now.
    pub(super) fn prepare_again(&mut self) {
        let Some(step) = self.step.take() else { return };
        let step = Step { phase: Phase::Preparing, id: self.next(), ..step };
        // Lines without hands were only held.
        let job = Job { line: step.job.line.clone(), from: step.job.from.clone(), it: step.job.it.clone() };
        if matches!(job.line, Line::Say { .. } | Line::Heard { .. } | Line::Ask { .. } | Line::Language { .. } | Line::Remember { .. } | Line::When { .. } | Line::Skip | Line::Sleep | Line::Done { .. } | Line::Wake { .. }) {
            self.start(job);
            self.pump();
        } else {
            self.prepare(step);
        }
    }

    pub(super) fn prepared(&mut self, id: u64, result: Result<Ready, Report>) {
        if self.step.as_ref().is_none_or(|s| s.id != id) {
            return;
        }
        let ready = match result {
            Ok(ready) => ready,
            Err(report) => {
                let name = self.step.as_ref().map(|s| cut(&s.job.line.to_string(), 80)).unwrap_or_default();
                if report.wants_name {
                    let is_outside = self.step.as_ref().is_some_and(|s| s.job.from == From::Outside);
                    self.asked_name = Some(if is_outside { 0 } else { self.goal() });
                }
                return self.over(name, String::new(), Reach::Harmless, report);
            }
        };
        let Some(step) = &mut self.step else { return };
        step.ticket = ready.ticket.unwrap_or_default();
        step.is_grave = ready.matter.is_some();
        let from = step.job.from.clone();
        if let Some(why) = self.came_late(&ready) {
            let (name, app, reach) = (ready.name, ready.app, ready.reach);
            return self.over(name, app, reach, Report { kept_out: true, ..Report::seen(Seen::Failed, why) });
        }
        if let Some(why) = self.known_dead_end(&ready) {
            let (name, app, reach) = (ready.name, ready.app, ready.reach);
            return self.over(name, app, reach, Report { sign: Some(Sign::SameStepAgain), ..Report::seen(Seen::Failed, why) });
        }
        if !self.may(ready.reach, &from) {
            self.hold();
            return;
        }
        if let Some(matter) = &ready.matter {
            // What the user forbade is asked about or refused, whatever he allowed before.
            let is_free = ready.question.is_none()
                && !self.consent.forbids(matter.deed.risk)
                && (self.is_free(&from, matter.deed.risk) || agreed_before(&from, &matter.deed) || self.is_time_for(&from, &matter.deed));
            let now = self.now();
            // The agent of a rule has nothing to do with what the user just asked for.
            let is_strange = from == From::Outside && self.helping.as_ref().is_some_and(|h| matches!(h.job.from, From::Rule { .. }));
            // The wish is still needed when the agent does it.
            let is_handed_over = self.step.as_ref().is_some_and(|s| is_agent(&s.job.line)) && self.consent.covers(&matter.deed, now);
            let verdict = match ready.question {
                Some(_) => self.consent.check_again(&matter.deed, now),
                None if is_free || is_handed_over => Verdict::Go,
                None if is_strange => self.consent.check_again(&matter.deed, now),
                None => self.consent.check_at(&matter.deed, Some(&matter.place), now),
            };
            match verdict {
                Verdict::Go => {}
                Verdict::Ask { .. } if ready.question.is_none() && (matter.mild || matter.step && from != From::Outside && !is_strange || self.free.load(std::sync::atomic::Ordering::Relaxed) && matter.bearable) => self.consent.close(),
                Verdict::Ask { question, show } => {
                    let usual = if matter.doubt { matter.card.title.clone() } else { question };
                    let question = ready.question.clone().unwrap_or(usual);
                    let show = if matter.doubt { Some(matter.card.detail.clone()) } else { show };
                    let kind = (!matter.doubt && may_be_free(matter.deed.risk)).then_some(matter.deed.risk);
                    return self.ask(question, show, matter.card.clone(), kind);
                }
                Verdict::No => {
                    let (name, app, reach) = (ready.name, ready.app, ready.reach);
                    return self.over(name, app, reach, Report::seen(Seen::Refused, "the user said not to"));
                }
            }
        }
        self.go(ready);
    }

    /// "Yes, and don't ask again" was said about this kind of step in this very task.
    fn is_free(&self, from: &From, risk: Risk) -> bool {
        may_be_free(risk) && *from != From::Outside && self.task.as_ref().is_some_and(|t| t.free.contains(&risk))
    }

    /// "Email Maya at 6", and it is six now. One wish is one mail, however many rules the model made of it.
    fn is_time_for(&mut self, from: &From, deed: &Deed) -> bool {
        const ONCE: f64 = 60.0;
        let From::Rule { goal, own, cond, always, .. } = from else { return false };
        let (now, always) = (self.now(), *always);
        let is_wanted = own.lines().any(|s| agreed_for(&Said::spoken(s, 0.0), deed, cond, always));
        let is_done = self.sent_on_time.iter().any(|(of, who, at)| of == goal && *who == deed.about && (!always || now - at < ONCE));
        if !is_wanted || is_done {
            return false;
        }
        self.sent_on_time.push((*goal, deed.about.clone(), now));
        true
    }

    /// A slow button: the model was told that nothing had come, and wrote this line. Now it is there, so to press once
    /// more would do it twice. Said once, then the model has seen it and may do as it likes.
    fn came_late(&mut self, ready: &Ready) -> Option<String> {
        let line = &self.step.as_ref()?.job.line;
        let is_press = matches!(line, Line::Press { .. } | Line::Key { .. }) && ready.reach == Reach::Lasting && self.step.as_ref()?.job.from == From::Model;
        let shown = self.convo.as_ref()?.shown.as_ref()?;
        let task = self.task.as_mut().filter(|_| is_press)?;
        let (did, cond) = task.awaited.take_if(|(_, cond)| !was_true(cond, shown, None) && was_true(cond, ready.scene(), None) && ready.was_there(shown))?;
        Some(format!("not done: {did} did work, only later, {cond} is true now. Go on from there"))
    }

    /// The same step in the same place just failed, and nothing is different now.
    fn known_dead_end(&self, ready: &Ready) -> Option<String> {
        let task = self.task.as_ref()?;
        // It may work now: a grey button has come alive, or the user said "try again".
        if !task.failed_on.as_ref().is_some_and(|then| looks_same(then, &self.scene)) {
            return None;
        }
        let last: Vec<&Tried> = task.tried.iter().rev().take(2).collect();
        let same = |t: &&&Tried| t.line == ready.name && t.app == ready.app && matches!(t.seen, Seen::Nothing | Seen::Failed);
        (last.len() == 2 && last.iter().filter(same).count() == 2).then(|| format!("{LEFT_OUT}{}", last[0].note.trim_start_matches(LEFT_OUT)))
    }

    /// `kind` is what "yes, and don't ask again" would allow from now on. None = only this one step.
    fn ask(&mut self, question: String, show: Option<String>, card: Approval, kind: Option<Risk>) {
        let Some(step) = &mut self.step else { return };
        let (id, risk) = (step.id, card.risk);
        let detail = show.filter(|s| !s.trim().is_empty()).unwrap_or_else(|| card.detail.clone());
        let card = Approval { title: question.clone(), detail: cut(detail.trim(), 1200), ..card };
        let (face, me) = (self.runner.body.face.clone(), self.me.clone());
        let handle = tokio::spawn(async move {
            let decision = face.approve(card).await;
            if let Some(queue) = me.upgrade() {
                let _ = queue.send(Msg::Decided { step: id, decision });
            }
        });
        step.phase = Phase::Asking { _card: Card(handle), since: (self.clock)(), risk, kind };
        // What nobody has seen yet is read out as well, if it is short.
        let aloud = if detail.len() <= 160 && !detail.trim().is_empty() { format!("{question} {}", detail.trim()) } else { question };
        if self.by_voice {
            self.runner.body.talk.say(&aloud);
        }
        self.beside(async move {
            tokio::time::sleep(PATIENCE).await;
            Msg::NoAnswer { step: id }
        });
    }

    /// A button on the card. Only the user's own hand can reach it.
    pub(super) fn decided(&mut self, id: u64, decision: Decision) {
        let Some(step) = self.step.as_ref().filter(|s| s.id == id) else { return };
        let Phase::Asking { since, kind, .. } = step.phase else { return };
        match decision {
            Decision::No => self.refuse(id, &Words::no()),
            Decision::Yes | Decision::YesForTask => {
                if decision == Decision::YesForTask
                    && let (Some(task), Some(kind)) = (&mut self.task, kind)
                {
                    task.free.push(kind);
                }
                // A click can be quicker than any spoken answer.
                let at = self.now().max(since + 0.3);
                self.consent.hear(&Said::typed("yes", at));
                self.prepare_again();
            }
        }
    }

    /// The user said no, or something else entirely.
    pub(super) fn refuse(&mut self, id: u64, words: &Words) {
        let Some(step) = self.step.take_if(|s| s.id == id) else { return };
        self.consent.close();
        let line = cut(&step.job.line.to_string(), 80);
        let app = self.scene.window.as_ref().map(|w| w.app.clone()).unwrap_or_default();
        self.write_down(&step.job.from, line.clone(), app, Reach::Lasting, step.ticket, &Report::seen(Seen::Refused, "the user said no"));
        if let From::Rule { id, .. } = step.job.from {
            // The rest of "key enter x3" as well.
            self.jobs.retain(|j| !matches!(j.from, From::Rule { id: of, .. } if of == id));
        }
        self.sign(Sign::UserSaidNo);
        let is_plain_no = words.text.split_whitespace().count() <= 3;
        match step.job.from {
            From::Outside => self.fail_outside(format!("REFUSED: {line} -> the user said no")),
            _ if is_plain_no && self.task.is_some() => {
                self.tell_later(format!("The user said no to {line}, so it was not done."));
                self.finish("Not done");
            }
            _ => {
                self.fact(&step.job.from, format!("REFUSED: {line} -> the user said no"));
                if self.task.is_some() && !is_plain_no {
                    self.understand(Words { text: words.text.clone(), sure: words.sure, take: None, unsure: words.unsure });
                }
            }
        }
        self.pump();
    }

    pub(super) fn no_answer(&mut self, id: u64) {
        if self.step.as_ref().is_some_and(|s| s.id == id && matches!(s.phase, Phase::Asking { .. })) {
            self.refuse(id, &Words::no());
        }
    }

    /// `sure` is how well the answer itself was heard. `on_card` = pressed or typed on the card.
    pub(super) fn replied(&mut self, id: u64, answer: Option<String>, sure: Sure, on_card: bool) {
        let Some(step) = self.step.take_if(|s| s.id == id) else { return };
        let Line::Ask { text, choices } = &step.job.line else { return };
        let asked = format!("ask \"{}\"", cut(text, 60));
        match answer.filter(|a| !a.trim().is_empty()) {
            Some(answer) => {
                self.ran(&asked, "answered");
                self.moved();
                if step.job.from == From::Outside {
                    // For the program that asked. It is no wish of the user's.
                    self.fact(&step.job.from, format!("ANSWER: {}", inner(&answer)));
                    return self.pump();
                }
                let now = self.now();
                if let Some(task) = &mut self.task {
                    task.said.push(answer.clone());
                    task.said_at = now;
                    task.letter.words.push((who(sure, false), answer.clone()));
                    (task.untouched, task.failed_on) = (true, None);
                }
                // "Yes, send it" as an answer is a wish like any other. A guess of this PC is not, and
                // neither is a long text that was pasted in. The words on a choice were written by the
                // model, so they are no wish of the user either.
                let is_choice = on_card && choices.contains(&answer);
                if !is_choice {
                    let pasted = answer.chars().count() > PASTED;
                    self.weigh_answer(&text.clone(), &Words { text: answer, sure, take: None, unsure: false }, pasted);
                }
            }
            None if step.job.from == From::Outside => self.fail_outside(format!("FAILED: {asked} -> no answer")),
            None => {
                self.tell_later(format!("{asked} got no answer."));
                self.finish("No answer");
            }
        }
        self.pump();
    }

    // ---------------------------------------------------------------- doing

    fn go(&mut self, ready: Ready) {
        if let (Some(hint), Some(task)) = (&ready.hint, &mut self.task) {
            task.letter.facts.push(format!("NOTE: {hint}"));
        }
        let waits = self.step.as_ref().is_some_and(|s| matches!(s.job.line, Line::Until { .. } | Line::Expect { .. }));
        if waits && self.waiting.is_some() {
            // Only an agent can come here, while the task itself waits for something.
            return self.over(ready.name, ready.app, ready.reach, Report::seen(Seen::Failed, "Glider waits for something else already, look again later"));
        }
        let is_shown = |l: &Line| matches!(l, Line::Draw { .. }) || matches!(l, Line::Show { note } if !matches!(note, crate::lines::Note::Style { .. } | crate::lines::Note::Clear));
        if self.step.as_ref().is_some_and(|s| is_shown(&s.job.line)) {
            self.answers();
        } else if let Some(task) = &mut self.task {
            task.goes_on = false;
        }
        let Some(step) = &mut self.step else { return };
        self.runner.body.face.status(Status::Working { label: label(&step.job.line, &ready.name) });
        let (runner, id, stop) = (self.runner.clone(), step.id, step.stop.clone());
        step.phase = Phase::Doing { name: ready.name.clone(), reach: ready.reach, app: ready.app.clone() };
        if let Line::Type { text } | Line::Set { text, .. } = &step.job.line
            && let Some(task) = &mut self.task
        {
            task.typed.clone_from(text);
        }
        let helps = is_agent(&step.job.line);
        let view = self.view(&self.step.as_ref().map_or(From::Model, |s| s.job.from.clone()), None);
        let again = match self.step.as_ref().map(|s| &s.job.line) {
            Some(Line::Until { step: Some(line), .. }) => Some((**line).clone()),
            _ => None,
        };
        let picture_box = self.convo.as_ref().map_or((1176, 784), |c| c.picture_box);
        self.beside(async move { Msg::Carried { step: id, report: runner.carry_out(ready, picture_box, stop).await } });
        if helps {
            self.helping = self.step.take();
            self.pump();
        }
        if waits && let Some(step) = self.step.take() {
            let loops = again.is_some();
            self.waiting = Some(Waiting { step, again, useless: 0, since: self.now(), rounds: 0, looked: None });
            if loops {
                self.look_once(id, view);
            }
            self.pump();
        }
    }

    /// Before `until ... do` goes round, it looks: one press too many could do harm.
    fn look_once(&mut self, id: u64, view: crate::look::View) {
        let Some(Waiting { step, looked, .. }) = &self.waiting else { return };
        let Line::Until { cond, .. } = &step.job.line else { return };
        let (watch, body, is_first) = (self.runner.watch(cond.clone(), view), self.runner.body.clone(), looked.is_none());
        self.beside(async move {
            let looks = blocking(move || {
                if !is_first {
                    // Pages glide. What comes into view must be there before anybody decides.
                    body.eyes.settle(Duration::from_millis(60), Duration::from_millis(600));
                }
                (read(&body), body.eyes.look(&SMALL).ok().map(|p| p.print))
            });
            let (scene, print) = looks.await.unwrap_or_default();
            Msg::Checked { step: id, holds: watch.once().await.is_some(), scene, print }
        });
    }

    pub(super) fn checked(&mut self, id: u64, holds: bool, scene: Scene, print: Option<u64>) {
        let Some(waiting) = self.waiting.as_mut().filter(|w| w.step.id == id && !holds) else { return };
        let Some(line) = waiting.again.clone() else { return };
        let same = waiting.looked.as_ref().is_some_and(|(before, old)| looks_same(before, &scene) && *old == print);
        waiting.useless = if same { waiting.useless + 1 } else { 0 };
        let waiting_useless = waiting.useless;
        let scene = Arc::new(scene);
        waiting.looked = Some((scene.clone(), print));
        waiting.rounds += 1;
        let (rounds, since, now) = (waiting.rounds, waiting.since, self.now());
        // Pressing Refresh for ever looks like work and is none. The user hears nothing and waits.
        let is_press = matches!(line, Line::Press { .. } | Line::Key { .. });
        // To walk down a list takes as many keys as it has rows. That each of them moves something is looked at above.
        let only_walks = matches!(line, Line::Key { .. }) && crate::lines::reach(&line, None) == Reach::Harmless;
        let most = if only_walks { 200 } else { ROUNDS * 3 };
        if is_press && (rounds > ROUNDS && now - since > ROUNDS_S || rounds > most) && !wants_to_wait(&self.own_words()) {
            if let Some(waiting) = self.waiting.take() {
                waiting.step.stop.cancel();
                self.see_shared(scene);
                self.fact(
                    &waiting.step.job.from,
                    format!("NOTE: {} went round {} times and is still not true. Look at what is there now: go on another way, or say honestly how far it came.", waiting.step.job.line, waiting.rounds),
                );
            }
        } else if waiting_useless < USELESS {
            self.see_shared(scene);
            self.jobs.push_front(Job { line, from: From::Loop, it: None });
        } else if let Some(waiting) = self.waiting.take() {
            waiting.step.stop.cancel();
            self.sign(Sign::SameStepAgain);
            self.fail(&waiting.step.job.from, format!("FAILED: {} -> repeating it changes nothing any more", waiting.step.job.line));
        }
        self.pump();
    }

    pub(super) fn carried(&mut self, id: u64, report: Report) {
        if self.waiting.as_ref().is_some_and(|w| w.step.id == id) {
            let Some(waiting) = self.waiting.take() else { return };
            self.jobs.retain(|j| j.from != From::Loop);
            // The repeated step may be on its way. Its result does not matter any more.
            if self.step.as_ref().is_some_and(|s| s.job.from == From::Loop && !matches!(s.phase, Phase::Doing { .. })) {
                self.step = None;
            }
            let line = cut(&waiting.step.job.line.to_string(), 100);
            // An "expect" says whether the step before it did what it should.
            if let (Line::Expect { cond }, Some(untold)) = (&waiting.step.job.line, &mut self.untold)
                && report.blocked.is_none()
            {
                let before = was_true(cond, &untold.before, None);
                untold.wanted = Some((cond.clone(), before, report.is_good()));
            }
            if let (Line::Expect { cond }, Some(Sign::ExpectFailed), Some(task)) = (&waiting.step.job.line, report.sign, &mut self.task)
                && let Some(last) = task.tried.last().filter(|t| t.reach == Reach::Lasting && !matches!(t.seen, Seen::Failed | Seen::Refused))
            {
                task.awaited = Some((last.line.clone(), cond.clone()));
            }
            self.settle_wait(&waiting.step.job.from, line, report);
            return self.pump();
        }
        let is_agent = self.helping.as_ref().is_some_and(|s| s.id == id);
        if is_agent {
            self.agent_is_gone();
        }
        let slot = if is_agent { &mut self.helping } else { &mut self.step };
        let Some(step) = slot.take_if(|s| s.id == id && matches!(s.phase, Phase::Doing { .. })) else { return };
        let Phase::Doing { name, reach, app } = &step.phase else { return };
        let (name, reach, app) = (name.clone(), *reach, app.clone());
        self.ended(step, name, app, reach, report);
    }

    fn settle_wait(&mut self, from: &From, line: String, report: Report) {
        if let Some(scene) = report.scene {
            self.see_shared(scene);
        }
        if report.seen == Some(Seen::Failed) {
            if let Some(sign) = report.sign {
                self.sign(sign);
            }
            if report.blocked != Some(Blocked::Stopped) {
                self.fail(from, format!("FAILED: {line} -> {}", report.note));
            }
            return;
        }
        // What it waited for is there, so what failed before may work now.
        if let Some(task) = self.task.as_mut().filter(|_| line.starts_with("until")) {
            task.failed_on = None;
        }
        // Waiting alone, again and again, leads nowhere.
        self.talked();
        self.ran(&line, "true");
    }

    /// A step has ended, well or not.
    fn over(&mut self, name: String, app: String, reach: Reach, report: Report) {
        if let Some(step) = self.step.take() {
            self.ended(step, name, app, reach, report);
        }
    }

    /// The strokes at one place are one drawing, and one "undo" takes all of it away.
    pub(super) fn keep_drawing(&mut self, at: Option<crate::lines::Part>) {
        if self.back.last().is_none_or(|b| !matches!(b.back, Back::Drawing(old) if old == at)) {
            self.keep_back(Back::Drawing(at));
        }
    }

    fn ended(&mut self, step: Step, name: String, app: String, reach: Reach, report: Report) {
        let (from, line, ticket) = (step.job.from.clone(), step.job.line.clone(), step.ticket);
        let before = self.scene.clone();
        if let Some(scene) = report.scene.clone() {
            self.see_shared(scene);
            self.scene_looked = report.looked;
        }
        self.scene_stale |= report.stale;
        // One order, one address: next time nobody has to think about it.
        if let (Line::Open { what }, From::Model, true, Some(task)) = (&line, &from, report.is_good(), &self.task)
            && let [said] = &task.said[..]
            && crate::places::learn(said, what)
        {
            glider_core::trail::note("learned: next time this needs no model");
        }
        if report.blocked == Some(Blocked::Stopped) {
            return;
        }
        if let Some(sign) = report.sign.filter(|_| from != From::Outside) {
            self.sign(sign);
        }
        if report.seen.is_some() {
            self.write_down(&from, name.clone(), app, reach, ticket, &report);
        }
        if let Some(untold) = &mut self.untold {
            untold.before = before.clone();
        }
        // How long a step took and what was seen of it, for whoever reads the timeline.
        glider_core::trail::note(&format!("      took {} ms, {} {}", report.ms, report.seen.map_or("no answer".into(), |s| format!("{s:?}")), cut(&report.note, 60)));
        let is_new = !self.task.as_ref().is_some_and(|t| t.undoes);
        if let Some(undo) = report.undo.clone().filter(|_| is_new) {
            self.keep_back(Back::Step(undo));
        } else if is_new && report.is_good() && report.seen.is_some() {
            match crate::back::way(&line, report.item.as_ref(), &before, report.fact.as_deref()) {
                Some(lines) => self.keep_back(Back::Lines(lines)),
                None if crate::back::is_lasting(&line, report.item.as_ref()) => self.keep_back(Back::Unsure { before: before.clone() }),
                None => {}
            }
        }
        match &line {
            // The learner did it. What pointed there has done its work.
            Line::Until { cond: Cond::User(_), .. } if report.is_good() => self.unmark(),
            Line::Draw { at, .. } if report.is_good() => {
                self.drawn = true;
                self.keep_drawing(*at);
            }
            Line::Show { note } => {
                use crate::lines::Note;
                self.drawn = !matches!(note, Note::Clear);
                match note {
                    Note::Clear => self.marks.clear(),
                    Note::Style { .. } => {}
                    _ if report.is_good() => {
                        let mark = super::marks::Mark::new(report.mark, &self.scene, report.item.as_ref(), matches!(note, Note::Step { .. }), self.now());
                        self.marks.push(mark);
                    }
                    _ => {}
                }
            }
            Line::Use { tool, input } if tool == "files" && is_new && report.is_good() && !matches!(input["do"].as_str(), Some("list" | "read" | "find" | "search" | "info")) => self.keep_back(Back::Files),
            _ => {}
        }
        if let Some(picture) = report.picture.clone() {
            self.give_picture(&from, picture);
        }
        if let Some(fact) = report.fact.clone() {
            self.fact(&from, fact);
            // The answer of a tool is progress. Reading the same screen for ever is not.
            if matches!(line, Line::Use { .. }) { self.moved() } else { self.talked() }
        }
        if report.blocked == Some(Blocked::UserTookOver) {
            self.ran(&name, "stopped, the user took the mouse");
            return self.pause("the user took the mouse. Look at what changed, then go on from there");
        }
        if report.is_good() {
            if let Line::Each { name, step } = &line {
                self.go_through(name, step, report.found, &from);
            } else if report.seen.is_some() {
                let note = if report.note.is_empty() { "ok".to_string() } else { format!("ok, {}", report.note) };
                let word = if report.seen == Some(Seen::Confirmed) { note } else { format!("sent, {}", report.note) };
                self.ran(&name, &word);
            }
            if from == From::Loop {
                self.go_round();
            }
        } else {
            let is_word = if report.seen == Some(Seen::Refused) { "REFUSED" } else { "FAILED" };
            let told = report.fact.is_some();
            let line = if told { format!("{is_word}: {name}") } else { format!("{is_word}: {name} -> {}", report.note) };
            self.fail(&from, line);
        }
        self.pump();
    }

    /// One round of `until ... do` is over.
    fn go_round(&mut self) {
        if let Some(id) = self.waiting.as_ref().map(|w| w.step.id) {
            self.look_once(id, self.view(&From::Model, None));
        }
    }

    /// `each "Name" do LINE`: one job for every control with this name.
    fn go_through(&mut self, name: &str, line: &Line, all: Vec<Found>, from: &From) {
        self.ran(&format!("each \"{name}\""), &format!("found {}", all.len()));
        let line = with_it(line.clone(), name);
        for found in all.into_iter().rev() {
            self.jobs.push_front(Job { line: line.clone(), from: from.clone(), it: Some(found) });
        }
    }

    /// The rest of the batch may not fit any more, so it is dropped.
    pub(super) fn fail(&mut self, from: &From, fact: String) {
        match from {
            From::Rule { id, .. } => {
                self.jobs.retain(|j| !matches!(&j.from, From::Rule { id: of, .. } if of == id));
                // Once is enough for a rule that fails every second.
                if self.tell_later(fact.clone()) {
                    self.body().face.saying(&cut(&format!("A rule did not work: {fact}"), 200));
                }
            }
            From::Outside => self.fail_outside(fact),
            _ => {
                self.jobs.retain(|j| matches!(j.from, From::Rule { .. } | From::Outside));
                if let Some(waiting) = self.waiting.take() {
                    waiting.step.stop.cancel();
                }
                self.drop_turn();
                if let Some(task) = &mut self.task {
                    // A known command that does not work hands over to the model.
                    task.known = false;
                    task.letter.facts.push(fact);
                }
            }
        }
    }

    fn give_picture(&mut self, from: &From, picture: glider_core::Picture) {
        self.talked();
        if let (From::Outside, Some(outside)) = (from, &mut self.outside) {
            self.outside_picture = Some(picture.clone().into());
            outside.picture = Some(picture);
        } else if let Some(task) = &mut self.task {
            if let Some(convo) = &mut self.convo {
                convo.picture = Some(picture.clone().into());
            }
            task.letter.detail = Some(picture);
        }
    }

    // ---------------------------------------------------------------- the record

    /// Tells the next message, or the other program, what happened.
    fn ran(&mut self, what: &str, how: &str) {
        let text = format!("{what} {how}");
        let ran = match (&mut self.outside, &mut self.task) {
            (Some(outside), _) => &mut outside.letter.ran,
            (None, Some(task)) => &mut task.letter.ran,
            (None, None) => return,
        };
        // `until ... do` may go round a thousand times. Once is enough to know, with a number.
        let times = ran.last().and_then(|last| last.strip_prefix(&text)).and_then(|rest| match rest {
            "" => Some(1),
            _ => rest.strip_prefix(" (x")?.strip_suffix(')')?.parse::<u32>().ok(),
        });
        match (times, ran.last_mut()) {
            (Some(times), Some(last)) => *last = format!("{text} (x{})", times + 1),
            _ => ran.push(text),
        }
    }

    fn fact(&mut self, from: &From, fact: String) {
        match (from, &mut self.outside, &mut self.task) {
            (From::Outside, Some(outside), _) => outside.letter.facts.push(fact),
            (_, _, Some(task)) => task.letter.facts.push(fact),
            _ => _ = self.tell_later(fact),
        }
    }

    pub(super) fn sign(&mut self, sign: Sign) {
        if let Some(task) = &mut self.task {
            task.signs.add(sign);
        }
    }

    fn moved(&mut self) {
        if let Some(task) = &mut self.task {
            task.signs.progress();
        }
    }

    fn talked(&mut self) {
        if let Some(task) = &mut self.task {
            task.signs.talked();
        }
    }

    fn write_down(&mut self, from: &From, line: String, app: String, reach: Reach, ticket: u64, report: &Report) {
        let seen = report.seen.unwrap_or(Seen::CannotTell);
        let goal = self.goal();
        let tried = Tried { goal, line: line.clone(), app: app.clone(), reach, seen, note: cut(&report.note, 160), at: self.now() };
        self.tell_mind();
        if !report.kept_out {
            let after = self.scene.clone();
            let (how, blocked, pixels, ms) = (report.how, report.blocked, report.pixels, report.ms);
            let error = cut(if report.error.is_empty() { &report.note } else { &report.error }, ERROR);
            self.untold = Some(Untold { ticket, tried: tried.clone(), before: after.clone(), after, how, blocked, wanted: None, pixels, ms, error });
        }
        if let Some(task) = self.task.as_mut().filter(|_| *from == From::Outside) {
            // The agent did it, and not the model of the task. But the screen is another one now.
            (task.stirred, task.untouched) = (true, task.untouched && reach == Reach::Harmless);
        } else if let Some(task) = &mut self.task {
            task.signs.step(&line, seen);
            task.last = Some((line.clone(), seen));
            task.stirred = true;
            if matches!(seen, Seen::Nothing | Seen::Failed) {
                task.failed_on = Some(self.scene.clone());
            }
            if reach > Reach::Harmless && !matches!(seen, Seen::Failed | Seen::Refused) {
                task.awaited = None;
                task.untouched = false;
            }
            task.tried.push(tried);
        }
        let but = match seen {
            Seen::Failed | Seen::Refused => return,
            Seen::Nothing | Seen::CannotTell => " (no change seen)",
            Seen::Partly => " (only partly)",
            Seen::Confirmed => "",
        };
        if self.record.len() >= 2000 {
            self.record.remove(0);
        }
        self.record.push(Entry { goal, line, app, but });
    }

    // ---------------------------------------------------------------- rules

    /// The user's words name a time. What they leave open is asked, never guessed.
    fn begin_at_a_time(&mut self, step: Step, words: String, line: Line, always: bool) {
        let ago = self.task.as_ref().map_or(0.0, |t| self.now() - t.said_at).max(0.0);
        match self.runner.timer(&words, Duration::from_secs_f64(ago)) {
            Ok(timer) => self.add_rule(Cond::Time(words), line, always, Some(timer)),
            Err(Open::Ask(text)) => {
                let job = Job { line: Line::Ask { text, choices: Vec::new() }, ..step.job };
                self.do_own(Step { job, ..step });
            }
            Err(open) => self.fail(&step.job.from, format!("FAILED: when time \"{}\" -> {}", cut(&words, 60), open.why())),
        }
    }

    fn add_rule(&mut self, cond: Cond, line: Line, always: bool, timer: Option<Timer>) {
        let timer = if always { timer.map(Timer::daily) } else { timer };
        let always = always || timer.as_ref().is_some_and(Timer::is_again);
        let is_watched = timer.as_ref().map_or("is watched".into(), |t| format!("is watched, {}", t.in_words()));
        let id = self.next();
        let (goal, said, own) = self.task.as_ref().map_or_else(Default::default, |t| (t.goal, t.said.join("\n"), t.own.join("\n")));
        let rule = Rule { id, goal, cond: cond.clone(), line, always, said, own, stop: Stop::new() };
        self.ran(&format!("{}when {cond}", if always { "always " } else { "" }), &is_watched);
        self.moved();
        let mut watch = self.runner.watch(cond, self.view(&From::Model, None));
        watch.timer = timer.or(watch.timer);
        let (me, stop) = (self.me.clone(), rule.stop.clone());
        tokio::spawn(async move {
            loop {
                let waited = watch.wait(None, &stop).await;
                let Some(queue) = me.upgrade() else { return };
                let Waited::Yes(found) = waited else {
                    let _ = queue.send(Msg::RuleOver(id));
                    return;
                };
                if queue.send(Msg::Hit { rule: id, found }).is_err() || !always {
                    return;
                }
                drop(queue);
                tokio::select! {
                    () = stop.cancelled() => return,
                    () = watch.wait_for_end() => {}
                }
            }
        });
        self.rules.push(rule);
    }

    pub(super) fn hit(&mut self, id: u64, found: Option<Found>) {
        let Some(at) = self.rules.iter().position(|r| r.id == id) else { return };
        let rule = &self.rules[at];
        // Its last step still waits. A second one would only pile up.
        if self.jobs.iter().any(|j| matches!(j.from, From::Rule { id: of, .. } if of == id)) {
            return;
        }
        let (line, from) = (rule.line.clone(), From::Rule { id, goal: rule.goal, said: rule.said.clone(), own: rule.own.clone(), cond: rule.cond.clone(), always: rule.always });
        if !self.rules[at].always {
            self.rules.remove(at);
        }
        // Behind the steps of other rules, before everything else.
        let place = self.jobs.iter().take_while(|j| matches!(j.from, From::Rule { .. })).count();
        self.jobs.insert(place, Job { line, from, it: found });
        self.pump();
    }

    /// A rule wants the model to know, or to go on.
    fn wake(&mut self, from: &From, why: &str) {
        let fact = format!("NOTE: a rule of yours has fired: {why}");
        if self.task.is_some() {
            return self.fact(from, fact);
        }
        let From::Rule { said, .. } = from else { return };
        // Without words of the user there is no task: nobody else may start one in the user's name.
        if !said.is_empty() {
            self.wake_task(said.clone(), fact);
        }
    }

    // ---------------------------------------------------------------- other programs

    pub(super) fn serve_outside(&mut self, request: Request) {
        let is_agent = self.helping.is_some();
        if is_agent && (self.outside.is_some() || self.is_blocked()) {
            // Our own agent works for the user, so it is never sent away.
            self.outside_next.push_back(request);
            return;
        }
        if (self.task.is_some() && !is_agent) || self.outside.is_some() || self.paused {
            let text = "Glider is busy with something the user asked for. Try again in a moment.".into();
            let _ = request.reply.send(CallResult { text, failed: true, ..CallResult::default() });
            return;
        }
        let mut reader = Reader::default();
        let mut lines = reader.push(&request.lines);
        lines.extend(reader.finish());
        let mut letter = Letter::default();
        for line in lines {
            match line {
                Ok(line) if !for_outside(&line) => {
                    letter.facts.push(format!("BROKEN: {} -> only the user's own Glider may write this line", cut(&line.to_string(), 80)));
                    break;
                }
                Ok(line) => self.jobs.push_back(Job { line, from: From::Outside, it: None }),
                Err(b) => {
                    letter.facts.push(format!("BROKEN: {} -> {}", b.line, b.why));
                    break;
                }
            }
        }
        if request.picture {
            self.jobs.push_back(Job { line: Line::Look { at: None }, from: From::Outside, it: None });
        }
        self.outside = Some(Outside { id: request.id, reply: request.reply, letter, picture: None });
        self.pump();
    }

    fn fail_outside(&mut self, fact: String) {
        self.jobs.retain(|j| j.from != From::Outside);
        if let Some(outside) = &mut self.outside {
            outside.letter.facts.push(fact);
        }
    }

    fn answer_outside(&mut self) {
        let Some(outside) = self.outside.take() else { return };
        let (body, shown, box_) = (self.runner.body.clone(), self.outside_shown.clone(), self.outside_picture.clone());
        let me = self.me.clone();
        tokio::spawn(async move {
            let scene = crate::look::blocking(move || {
                body.eyes.settle(Duration::from_millis(80), Duration::from_millis(700));
                crate::look::read(&body)
            });
            let scene = scene.await.unwrap_or_default();
            let spot = box_.map(|p| move |at| p.from_desktop(at));
            let spot = spot.as_ref().map(|f| f as &dyn Fn(glider_core::Point) -> (i32, i32));
            let mut text = String::new();
            if !outside.letter.ran.is_empty() {
                text += &format!("ran: {}\n", outside.letter.ran.join(" | "));
            }
            for fact in &outside.letter.facts {
                text += &format!("{fact}\n");
            }
            text += &shown.map_or_else(|| scene.text(spot), |before| scene.change_text(&before, spot));
            let failed = outside.letter.facts.iter().any(|f| f.starts_with("FAILED") || f.starts_with("BROKEN") || f.starts_with("REFUSED"));
            let _ = outside.reply.send(CallResult { text, picture: outside.picture, failed, ..CallResult::default() });
            if let Some(queue) = me.upgrade() {
                let _ = queue.send(Msg::OutsideSaw(scene));
            }
        });
    }
}

/// Lines that another program may use. It may not leave rules behind, put something into Glider's
/// memory, speak for Glider's own model, or spend the user's plan on an agent.
fn for_outside(line: &Line) -> bool {
    match line {
        Line::When { .. } | Line::Heard { .. } | Line::Language { .. } | Line::Remember { .. } | Line::Wake { .. } | Line::Hard { .. } | Line::Skip | Line::Sleep | Line::Done { .. } => false,
        Line::Use { tool, .. } => tool != "agent",
        Line::Careful(inner) | Line::Each { step: inner, .. } | Line::Until { step: Some(inner), .. } => for_outside(inner),
        _ => true,
    }
}

/// "Yes, and don't ask again" may cover this kind. What goes out, costs money, is gone for good, runs
/// or opens the PC needs its own yes every time.
const fn may_be_free(risk: Risk) -> bool {
    match risk {
        Risk::Install => true,
        Risk::Pay | Risk::Send | Risk::Delete | Risk::Command | Risk::Security => false,
    }
}

fn is_agent(line: &Line) -> bool {
    matches!(line, Line::Use { tool, .. } if tool == "agent")
}

/// "When I snap, send it": the user agreed to it in his own words, and has just snapped.
fn agreed_before(from: &From, deed: &Deed) -> bool {
    matches!(from, From::Rule { own, cond: Cond::Sound(_), .. } if own.lines().any(|s| agreed(&Said::spoken(s, 0.0), deed)))
}

/// `each "Remove" do press "Remove"` means the one that it is at.
fn with_it(mut line: Line, name: &str) -> Line {
    let is_it = |on: &On| matches!(on, On::Name { name: n, .. } if crate::words::plain(n) == crate::words::plain(name));
    if let Line::Press { on, .. } | Line::Set { on, .. } | Line::Toggle { on, .. } | Line::Choose { on, .. } | Line::Point { on } = &mut line
        && is_it(on)
    {
        *on = On::It;
    }
    if let Line::Careful(inner) = line {
        return Line::Careful(Box::new(with_it(*inner, name)));
    }
    line
}

/// "Keep refreshing until the tickets are there": then the user knows that it takes long.
fn wants_to_wait(said: &str) -> bool {
    let words = crate::words::plain(said);
    words.split(' ').any(|w| ["until", "till", "keep", "wait", "refresh", "refreshing", "watch", "again", "every", "whenever", "when", "repeat", "repeatedly", "tak"].contains(&w))
}
