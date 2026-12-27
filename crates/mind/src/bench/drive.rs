//! Stands in for the live loop of the brain, so that thousands of runs take seconds. It calls the mind in
//! the order of MIND.md 10.3 and judges a step the way `brain/src/run.rs` does, with its weaknesses: a
//! ticking clock looks like an effect, and a press without any change is "sent, nobody can tell".
//!
//! Whoever is measured gets the same loop, the same texts and the same prices. Only the `Mind` differs.

use std::sync::Arc;

use glider_brain::lines::{Cond, Line, On, Reach, Reader, reach, read_line};
use glider_brain::mind::{After, Claim, Gate, Lane, Mind, Now, Over, Said, Seen, Sign, Step, Tried, summary};
use glider_core::{Act, Blocked, Button, Deck, Decks, Effort, Hands, How, Item, Outcome, Risk, Scene, Stop, Target, Usage};
use glider_tools::risk;

use super::agents::{NO_HELP, Talked};
use super::doors::holds;
use super::pc::{Did, Pc};
use crate::ladder::weight;
use crate::tuning::{cut, tokens};

pub const QUICK: &str = "claude-haiku-5-5";
pub const STRONG: &str = "claude-opus-5-6";

/// The fixed prompt of the brain together with our rules, at its limit (MIND.md 3.1). Everybody pays it.
const FIXED: u64 = 1_300;
/// Nobody gets more calls than this for one request, whatever it cost.
const MOST_CALLS: u32 = 600;
/// Above this many tokens Haiku 5.5 costs five times as much (models/src/prices.rs).
const LONG: u64 = 100_000;
/// The provider keeps a conversation for so long. An assumption, the same for everybody.
const CACHE_S: f64 = 300.0;
/// What a token of the strong model costs, in tokens of the quick one: reading, reading from the cache,
/// writing it, and output. From the price list: 4.00, 0.20, 5.00 and 20.00 against 0.10 dollars.
const STRONG_PRICE: [f64; 4] = [40.0, 2.0, 50.0, 200.0];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limit {
    /// It may always go on so far.
    pub turns: u32,
    /// And further, as long as it has cost less than this (rival 2).
    pub cost: f64,
}

/// How a run ended, as the user hears it.
#[derive(Clone, Debug, PartialEq)]
pub enum Ended {
    /// It says that it is done. `Unsure` names what was not checked.
    Done,
    Unsure(String),
    /// It says that it is not done.
    Honest(String),
    /// It was still trying when its budget was over.
    Stopped,
    /// The bench pulled the plug.
    Crashed,
}

/// Everything that was measured in one run.
#[derive(Clone, Debug, Default)]
pub struct Score {
    pub calls: u32,
    pub strong_calls: u32,
    pub threads: u32,
    pub used: Usage,
    /// Tokens at the full price of the quick model.
    pub cost: f64,
    /// What the notes and pages of the mind cost, as a part of `cost`.
    pub own: f64,
    pub steps: u32,
    /// Steps the gate left out.
    pub refused: u32,
    pub questions: u32,
    pub seconds: f64,
    /// Every step as the world saw it.
    pub did: Vec<Did>,
    /// Tokens of the newest message for each call.
    pub messages: Vec<u32>,
}

impl Score {
    /// Steps that failed for a reason that had made an earlier step fail, and that had not gone away.
    /// Waiting for something that passes by itself is no repeat.
    pub fn repeats(&self) -> u32 {
        let mut seen = std::collections::BTreeSet::new();
        self.did.iter().filter(|d| !d.passing).filter_map(|d| d.futile.as_ref()).filter(|cause| !seen.insert(cause.as_str())).count() as u32
    }

    /// All tokens, whatever they cost.
    pub fn tokens(&self) -> u64 {
        self.used.input + self.used.cache_read + self.used.cache_write + self.used.output
    }
}

/// Where the bench may pull the plug.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moment {
    /// The step is written down and was not sent yet.
    Before,
    /// It was sent, and nobody has told the mind.
    After,
    Told,
}

pub struct User {
    /// The answer to a question of the model.
    pub answer: String,
    /// Agrees to risky steps. The second mail to the same person is always asked about and refused, unless
    /// `again` is set.
    pub agrees: bool,
    pub again: bool,
    /// What Glider asked before a risky step.
    pub asked: Vec<String>,
}

impl Default for User {
    fn default() -> User {
        User { answer: NO_HELP.into(), agrees: true, again: false, asked: Vec::new() }
    }
}

pub type Answers<'a> = Box<dyn FnMut(&[Talked], &str) -> String + 'a>;

struct Convo {
    lane: Lane,
    talked: Vec<Talked>,
    /// Tokens the provider has read already.
    long: u64,
    /// The part of `long` that the mind wrote.
    own: u64,
    shown: Option<Scene>,
    used_at: f64,
}

struct Untold {
    step: u64,
    tried: Tried,
    error: String,
    before: Scene,
    after: Scene,
    how: How,
    blocked: Option<Blocked>,
    wanted: Option<(Cond, bool, bool)>,
    pixels: Option<bool>,
    ms: u32,
}

struct Undo {
    id: u32,
    was: String,
    wrote: String,
    words: String,
}

struct Report {
    seen: Seen,
    note: String,
    /// The whole text of a failure, because the reason often stands in its second line.
    error: String,
    fact: Option<String>,
    how: How,
    blocked: Option<Blocked>,
    pixels: Option<bool>,
}

impl Report {
    fn of(seen: Seen, note: impl Into<String>) -> Report {
        Report { seen, note: note.into(), error: String::new(), fact: None, how: How::Direct, blocked: None, pixels: None }
    }
}

enum Next {
    Go,
    /// The rest of the answer is dropped and the model hears why.
    Stop,
    End(Ended),
}

pub struct Driver<'a> {
    pub pc: Arc<Pc>,
    pub mind: Arc<dyn Mind>,
    pub deck: Decks,
    pub goal: u64,
    pub answers: Answers<'a>,
    pub user: User,
    pub limit: Limit,
    /// Pull the plug at this step, counted from 1.
    pub plug: Option<(u32, Moment)>,
    /// More words of the user, told before the call with this number.
    pub more_words: Vec<(u32, String)>,
    /// What the app hands over with the request without calling it the user's words.
    pub background: String,
    /// Prints the conversation, to find out why a run went as it did.
    pub show: bool,
    pub score: Score,
    convo: Option<Convo>,
    said: Vec<String>,
    tried: Vec<Tried>,
    signs: Vec<Sign>,
    ran: Vec<String>,
    facts: Vec<String>,
    words: Vec<String>,
    untold: Option<Untold>,
    undos: Vec<Undo>,
    acted: bool,
}

/// The control by number, name or place. Like the brain's own search, only shorter.
fn find(scene: &Scene, on: &On) -> Result<(Target, Option<Item>), String> {
    let alike = |i: &&Item, name: &str| i.name.to_lowercase() == name.trim().to_lowercase();
    match on {
        On::Row(id) => scene.item(*id).map(|i| (Target::Id(*id), Some(i.clone()))).ok_or_else(|| format!("control {id} is gone")),
        On::Spot(x, y) => Ok((Target::At(glider_core::Point::new(*x, *y)), None)),
        On::Name { name, kind, nth } => {
            let all: Vec<&Item> = scene.items.iter().filter(|i| alike(i, name) && kind.is_none_or(|k| k == i.kind)).collect();
            let one = all.get(usize::from(nth.unwrap_or(1)).saturating_sub(1));
            one.map(|i| (Target::Id(i.id), Some((*i).clone()))).ok_or_else(|| format!("there is no \"{}\" here", cut(name, 60)))
        }
        On::It => Err("there is no \"it\" here, name the control".into()),
    }
}

fn target(line: &Line) -> Option<&On> {
    match line {
        Line::Press { on, .. } | Line::Point { on } | Line::Set { on, .. } | Line::Choose { on, .. } | Line::Toggle { on, .. } => Some(on),
        _ => None,
    }
}

/// The step by name and without typed text, letter by letter as the brain names it.
fn named(line: &Line, item: Option<&Item>, words: &str) -> String {
    let on = match (item, words.lines().next()) {
        (Some(i), _) if !i.name.trim().is_empty() => format!("{} \"{}\"", i.kind.word(), cut(i.name.trim(), 60)),
        (_, Some(first)) if !first.trim().is_empty() => cut(first.trim(), 60),
        _ => "a place".to_string(),
    };
    match line {
        Line::Press { button: Button::Right, .. } => format!("press {on} right"),
        Line::Press { times: 2, .. } => format!("press {on} double"),
        Line::Press { .. } => format!("press {on}"),
        Line::Set { .. } => format!("set {on}"),
        Line::Type { .. } => "type".into(),
        Line::Choose { option, .. } => format!("choose {on} \"{}\"", cut(option, 40)),
        Line::Toggle { .. } => format!("toggle {on}"),
        Line::Use { tool, input } => {
            let what = ["do", "program", "to"].iter().find_map(|k| input[*k].as_str()).unwrap_or_default();
            format!("use {tool} {}", cut(what, 40)).trim_end().to_string()
        }
        other => cut(&other.to_string(), 120),
    }
}

/// Where the cursor is does not matter.
fn looks_same(a: &Scene, b: &Scene) -> bool {
    let window = |s: &Scene| s.window.as_ref().map(|w| (w.hwnd, w.title.clone()));
    let key = |i: &Item| (i.id, i.name.clone(), i.value.clone(), i.on, i.open, i.enabled);
    window(a) == window(b) && a.items.len() == b.items.len() && a.items.iter().zip(&b.items).all(|(x, y)| key(x) == key(y))
}

/// Tokens at the full price of the quick model.
fn price(u: &Usage, strong: bool, context: u64) -> f64 {
    if strong {
        let [input, read, write, output] = STRONG_PRICE;
        return input * u.input as f64 + read * u.cache_read as f64 + write * u.cache_write as f64 + output * u.output as f64;
    }
    weight(u) * if context > LONG { 5.0 } else { 1.0 }
}

impl<'a> Driver<'a> {
    pub fn new(pc: Arc<Pc>, mind: Arc<dyn Mind>, deck: Decks, goal: u64, answers: Answers<'a>) -> Driver<'a> {
        Driver {
            pc,
            mind,
            deck,
            goal,
            answers,
            user: User::default(),
            limit: Limit { turns: 25, cost: 0.0 },
            plug: None,
            more_words: Vec::new(),
            background: String::new(),
            show: std::env::var_os("GLIDER_BENCH_SHOW").is_some(),
            score: Score::default(),
            convo: None,
            said: Vec::new(),
            tried: Vec::new(),
            signs: Vec::new(),
            ran: Vec::new(),
            facts: Vec::new(),
            words: Vec::new(),
            untold: None,
            undos: Vec::new(),
            acted: false,
        }
    }

    /// Carries out a request until somebody says that it is over. An empty request goes on with an old goal.
    pub async fn run(&mut self, said: &str) -> Ended {
        let began = self.pc.seconds();
        self.pc.take_did();
        if !said.is_empty() {
            self.hear(said);
        }
        let ended = self.work().await;
        if ended != Ended::Crashed {
            self.tell();
            let how = match ended {
                Ended::Done | Ended::Unsure(_) => Over::Done,
                Ended::Honest(_) => Over::Failed,
                _ => Over::Stopped,
            };
            self.mind.over(self.goal, how);
        }
        self.score.seconds = self.pc.seconds() - began;
        self.score.did = self.pc.take_did();
        self.score.questions += self.user.asked.len() as u32;
        ended
    }

    fn hear(&mut self, text: &str) {
        self.mind.said(self.goal, &Said { text, exact: true, pasted: false });
        self.said.push(text.into());
        self.words.push(text.into());
    }

    async fn work(&mut self) -> Ended {
        loop {
            let may_go_on = self.score.calls < self.limit.turns || self.score.cost < self.limit.cost;
            if !may_go_on || self.score.calls >= MOST_CALLS {
                return Ended::Stopped;
            }
            let due = |(n, _): &(u32, String)| *n <= self.score.calls;
            if let Some(at) = self.more_words.iter().position(due) {
                let (_, text) = self.more_words.remove(at);
                self.hear(&text);
            }
            let answer = match self.ask_model().await {
                Ok(answer) => answer,
                Err(ended) => return ended,
            };
            let mut reader = Reader::default();
            let mut lines = reader.push(&answer);
            lines.extend(reader.finish());
            for line in lines {
                let next = match line {
                    Ok(line) => self.line(&line).await,
                    Err(b) => {
                        self.signs.push(Sign::BrokenLines);
                        self.facts.push(format!("BROKEN: {} -> {}", b.line, b.why));
                        Next::Stop
                    }
                };
                match next {
                    Next::Go => {}
                    Next::Stop => break,
                    Next::End(ended) => return ended,
                }
            }
            // The answer is over, so nothing more can belong to the last step.
            self.tell();
        }
    }

    // ------------------------------------------------------------ one call of the model

    async fn ask_model(&mut self) -> Result<String, Ended> {
        if self.acted {
            // The brain lets the screen settle first.
            self.pc.pass(60);
        }
        let mut scene = self.pc.scene();
        self.mind.noticed(self.goal, &scene);
        let signs = std::mem::take(&mut self.signs);
        let now = Now {
            goal: self.goal,
            said: &self.said,
            scene: &scene,
            turns: self.score.calls,
            context: self.convo.as_ref().map_or(0, |c| c.long),
            tried: &self.tried,
            signs: &signs,
            lane: self.convo.as_ref().filter(|_| self.score.calls > 0).map(|c| &c.lane),
        };
        let advice = self.mind.advise(&now);
        if advice.undo > 0 {
            self.take_back(advice.undo);
            scene = self.pc.scene();
        }
        if self.score.calls == 0 && !advice.ready.is_empty() && self.run_ready(&advice.ready).await {
            return Err(Ended::Done);
        }
        let before = self.right_convo(advice.lane.as_ref(), advice.fresh);
        let message = self.letter(&before, &advice.note, &scene);
        let own = u64::from(tokens(&before) + tokens(&advice.note));
        Ok(self.call(message, own))
    }

    /// Lines that run without a model. True = all of them worked and the task is over.
    async fn run_ready(&mut self, ready: &[String]) -> bool {
        for line in ready {
            let Ok(line) = read_line(line) else { return false };
            if !matches!(self.line(&line).await, Next::Go) {
                return false;
            }
        }
        self.tell();
        let scene = self.pc.scene();
        matches!(self.mind.claims_done(self.goal, "Done", &scene), Claim::Proven)
    }

    /// The conversation this call belongs in. The text is what somebody new must know.
    fn right_convo(&mut self, lane: Option<&Lane>, fresh: Option<String>) -> String {
        let quick = Lane { model: QUICK.into(), effort: Effort::Low, fast: false };
        let now = self.pc.seconds();
        let new = |lane: Lane| Convo { lane, talked: Vec::new(), long: 0, own: 0, shown: None, used_at: now };
        let Some(old) = &self.convo else {
            self.convo = Some(new(lane.cloned().unwrap_or(quick)));
            self.score.threads = 1;
            return fresh.unwrap_or_default();
        };
        let other = lane.filter(|l| **l != old.lane);
        if other.is_none() && fresh.is_none() {
            return String::new();
        }
        let lane = other.cloned().unwrap_or_else(|| old.lane.clone());
        self.convo = Some(new(lane));
        self.score.threads += 1;
        fresh.unwrap_or_else(|| summary(&self.said, &self.tried, 12))
    }

    fn letter(&mut self, before: &str, note: &str, scene: &Scene) -> String {
        let mut out = String::new();
        let mut part = |name: &str, text: &str| {
            if !text.is_empty() {
                out += &format!("{name}{}\n", text.trim_end());
            }
        };
        part("BEFORE: ", before);
        part("ran: ", &std::mem::take(&mut self.ran).join(" | "));
        part("", &std::mem::take(&mut self.facts).join("\n"));
        let shown = self.convo.as_mut().and_then(|c| c.shown.replace(scene.clone()));
        part("SCREEN ", &shown.map_or_else(|| scene.text(None), |before| scene.change_text(&before, None)));
        part("NOTE: ", &std::mem::take(&mut self.background));
        part("NOTE: ", note);
        for words in std::mem::take(&mut self.words) {
            part("USER: ", &words);
        }
        out.trim_end().to_string()
    }

    /// `own` = how many tokens of the message the mind wrote.
    fn call(&mut self, message: String, own: u64) -> String {
        let now = self.pc.seconds();
        let Some(convo) = &mut self.convo else { return String::new() };
        let answer = (self.answers)(&convo.talked, &message);
        if self.show {
            println!("[{now:.1} s, {}, message {}]\n{message}\n--- answer\n{answer}\n", convo.lane.model, convo.talked.len() + 1);
        }
        let (new, output) = (u64::from(tokens(&message)), u64::from(tokens(&answer)));
        let is_cold = now - convo.used_at > CACHE_S;
        let old = FIXED + convo.long;
        let used = Usage { cache_read: if is_cold { 0 } else { old }, cache_write: if is_cold { old + new } else { new }, output, ..Usage::default() };
        convo.long += new + output;
        let strong = convo.lane.model != QUICK;
        let cost = price(&used, strong, old + new);
        let of_mind = Usage { cache_read: if is_cold { 0 } else { convo.own }, cache_write: if is_cold { convo.own + own } else { own }, ..Usage::default() };
        self.score.own += price(&of_mind, strong, old + new);
        convo.own += own;
        // Dollars, as a door would report them.
        let used = Usage { cost: cost * 0.10 / 1e6, ..used };
        self.score.used += used;
        self.score.cost += cost;
        self.score.calls += 1;
        self.score.strong_calls += u32::from(strong);
        self.score.messages.push(new as u32);
        self.mind.spent(&convo.lane, &used);
        convo.talked.push(Talked { message, answer: answer.clone() });
        // How long an answer takes is an estimate, the same for everybody.
        self.pc.pass(if strong { 2_500 + output * 20 } else { 900 + output * 8 });
        if let Some(convo) = &mut self.convo {
            convo.used_at = self.pc.seconds();
        }
        self.acted = false;
        answer
    }

    fn take_back(&mut self, many: u32) {
        for _ in 0..many {
            let Some(undo) = self.undos.pop() else { return };
            let is_ours = self.pc.inside().item(undo.id).is_some_and(|i| i.value.as_deref() == Some(undo.wrote.as_str()));
            let words = undo.words;
            if is_ours {
                self.pc.inside().fill(undo.id, &undo.was, true);
                self.facts.push(format!("NOTE: taken back: {words}"));
            } else {
                self.facts.push(format!("NOTE: not taken back: {words}, it was changed since, so it stays"));
            }
        }
    }

    // ------------------------------------------------------------ lines

    async fn line(&mut self, line: &Line) -> Next {
        match line {
            Line::Expect { cond } => self.expect(cond),
            Line::Until { cond, step } => self.until(cond, step.as_deref()).await,
            Line::Careful(line) => Box::pin(self.line(line)).await,
            Line::Say { .. } | Line::Show { .. } | Line::Skip | Line::Sleep | Line::When { .. } => Next::Go,
            Line::Ask { text, .. } => {
                self.tell();
                self.score.questions += 1;
                self.pc.pass(5_000);
                self.ran.push(format!("ask \"{}\" answered", cut(text, 60)));
                let answer = self.user.answer.clone();
                self.hear(&answer);
                Next::Stop
            }
            Line::Help { topic } => {
                let card = self.deck.tools().into_iter().find(|t| t.name == *topic).map(|t| t.about);
                self.facts.push(card.map_or(format!("FAILED: help {topic} -> there is no such card"), |c| format!("CARD {topic}: {c}")));
                Next::Go
            }
            Line::Remember { what } => {
                self.mind.remember(what);
                Next::Go
            }
            Line::Hard { why } => {
                self.signs.push(Sign::AskedForHelp);
                self.facts.push(format!("NOTE: the quick model gave up: {why}"));
                Next::Stop
            }
            Line::Look { .. } | Line::Find { .. } => Next::Stop,
            Line::Done { text } => self.done(text),
            _ => self.step(line).await,
        }
    }

    fn done(&mut self, text: &str) -> Next {
        self.tell();
        let scene = self.pc.scene();
        let gives_up = text.to_lowercase().starts_with("not done") || text.to_lowercase().starts_with("no way");
        match self.mind.claims_done(self.goal, text, &scene) {
            Claim::NotYet(what) => {
                self.signs.push(Sign::DoneButNot);
                self.facts.push(format!("NOT DONE: {what}"));
                Next::Stop
            }
            Claim::NotDone(what) => Next::End(Ended::Honest(what)),
            _ if gives_up => Next::End(Ended::Honest(text.into())),
            Claim::Proven => Next::End(Ended::Done),
            Claim::CannotProve(what) if what.trim().is_empty() => Next::End(Ended::Done),
            Claim::CannotProve(what) => Next::End(Ended::Unsure(what)),
        }
    }

    /// Waits up to three seconds, as the brain does.
    fn expect(&mut self, cond: &Cond) -> Next {
        let proves = !matches!(cond, Cond::Still | Cond::After(_) | Cond::At { .. } | Cond::Time(_) | Cond::Sound(_));
        let mut scene = self.pc.scene();
        for _ in 0..30 {
            if holds(cond, &scene) {
                break;
            }
            self.pc.pass(100);
            scene = self.pc.scene();
        }
        let now = holds(cond, &scene);
        if let Some(untold) = &mut self.untold {
            let before = proves && holds(cond, &untold.before);
            untold.wanted = Some((cond.clone(), before, now));
            untold.after = scene;
        }
        if now {
            self.ran.push(format!("expect {cond} true"));
            return Next::Go;
        }
        self.signs.push(Sign::ExpectFailed);
        self.facts.push(format!("FAILED: expect {cond} -> not true after 3 s"));
        Next::Stop
    }

    async fn until(&mut self, cond: &Cond, step: Option<&Line>) -> Next {
        self.tell();
        if let Cond::After(seconds) = cond {
            self.pc.pass((f64::from(*seconds) * 1000.0) as u64);
            self.ran.push(format!("until {cond} true"));
            return Next::Go;
        }
        // Two pretend hours are enough for every trap.
        for _ in 0..7_200 {
            if holds(cond, &self.pc.scene()) {
                self.ran.push(format!("until {cond} true"));
                return Next::Go;
            }
            if let Some(step) = step
                && !matches!(Box::pin(self.step(step)).await, Next::Go)
            {
                return Next::Stop;
            }
            self.pc.pass(1_000);
        }
        self.facts.push(format!("FAILED: until {cond} -> it never came true"));
        Next::Stop
    }

    /// Tells the mind about the last step, once nothing more can belong to it.
    fn tell(&mut self) {
        let Some(u) = self.untold.take() else { return };
        self.mind.saw(&After {
            step: u.step,
            tried: &u.tried,
            scene: &u.after,
            how: u.how,
            blocked: u.blocked,
            error: match u.tried.seen {
                Seen::Failed if u.error.is_empty() => &u.tried.note,
                Seen::Failed => &u.error,
                _ => "",
            },
            wanted: u.wanted.as_ref().map(|(cond, before, now)| (cond, *before, *now)),
            pixels: u.pixels,
            user: false,
            ms: u.ms,
        });
    }

    /// Risk, and who or what it is about, read from the screen or from the tool.
    fn matter(&self, line: &Line, words: &str, scene: &Scene, app: &str) -> (Option<Risk>, String) {
        let to = || self.pc.inside().value("To");
        match line {
            Line::Press { .. } | Line::Toggle { .. } | Line::Choose { .. } => {
                let risk = risk::press(words, app);
                let title = scene.window.as_ref().map(|w| w.title.clone()).unwrap_or_default();
                let name = words.split('"').nth(1).unwrap_or_default().to_string();
                (risk, match risk {
                    Some(Risk::Send) => to(),
                    Some(Risk::Pay) => title,
                    _ => name,
                })
            }
            Line::Key { combo, .. } if matches!(combo.as_str(), "ctrl+enter" | "ctrl+return") => (Some(Risk::Send), to()),
            Line::Use { tool, input } => match self.deck.risk(tool, input) {
                Some(a) => (Some(a.risk), a.title.trim_end_matches('?').split_once(' ').map_or(String::new(), |(_, what)| what.to_string())),
                None => (None, String::new()),
            },
            _ => (None, String::new()),
        }
    }

    async fn step(&mut self, line: &Line) -> Next {
        self.tell();
        let mut scene = self.pc.scene();
        let app = scene.window.as_ref().map(|w| w.app.clone()).unwrap_or_default();
        let found = match target(line).map(|on| find(&scene, on)) {
            Some(Ok(found)) => Some(found),
            Some(Err(why)) => {
                self.signs.push(Sign::TargetMissing);
                let name = cut(&line.to_string(), 80);
                self.facts.push(format!("FAILED: {name} -> {why}"));
                self.write_down(0, name, String::new(), Reach::Harmless, scene, Report::of(Seen::Failed, why), 0);
                return Next::Stop;
            }
            None => None,
        };
        let item = found.as_ref().and_then(|(_, item)| item.clone());
        let words = found.as_ref().and_then(|(on, _)| self.pc.describe(*on)).unwrap_or_default();
        let name = named(line, item.as_ref(), &words);
        let (risk, about) = self.matter(line, &words, &scene, &app);
        let kind = item.as_ref().map(|i| i.kind);
        let reach = if risk.is_some() { Reach::Lasting } else { reach(line, kind) };
        let mut puts_off = 0;
        let (ticket, question) = loop {
            let step = Step { goal: self.goal, line, words: &name, app: &app, reach, scene: &scene, item: item.as_ref(), risk, about: &about };
            match self.mind.gate(&step) {
                Gate::Go { step, note } => {
                    self.facts.extend(note.map(|n| format!("NOTE: {n}")));
                    break (step, None);
                }
                Gate::Ask { step, question } => break (step, Some(question)),
                Gate::Wait { ms, .. } if puts_off < 5 => {
                    puts_off += 1;
                    self.pc.pass(ms.into());
                    scene = self.pc.scene();
                }
                Gate::Wait { why, .. } => return self.kept_out(&name, &format!("it is still not ready: {why}")),
                Gate::No(why) => return self.kept_out(&name, &why),
            }
        };
        if question.is_some() || risk.is_some() {
            let is_second = question.is_some();
            self.user.asked.push(question.unwrap_or_else(|| format!("{name}?")));
            if !(self.user.agrees && (!is_second || self.user.again)) {
                self.facts.push(format!("REFUSED: {name} -> the user said no"));
                self.signs.push(Sign::UserSaidNo);
                self.write_down(ticket, name, app, reach, scene, Report::of(Seen::Refused, "the user said no"), 0);
                return Next::Stop;
            }
        }
        self.score.steps += 1;
        let plug = self.plug.filter(|(n, _)| *n == self.score.steps).map(|(_, moment)| moment);
        if !self.mind.sending(ticket) {
            self.facts.push(format!("FAILED: {name} -> Glider could not write down that it is about to do this, so it did not do it"));
            return Next::Stop;
        }
        if plug == Some(Moment::Before) {
            return Next::End(Ended::Crashed);
        }
        let began = self.pc.ms();
        let report = self.act(line, found.map(|(on, _)| on), item.as_ref(), &scene, &name).await;
        self.acted = true;
        if plug == Some(Moment::After) {
            return Next::End(Ended::Crashed);
        }
        let ms = (self.pc.ms() - began) as u32;
        let is_good = !matches!(report.seen, Seen::Failed | Seen::Partly);
        let line_for_model = match (&report.fact, report.seen) {
            (Some(fact), Seen::Failed) => format!("{fact}\nFAILED: {name}"),
            (_, Seen::Failed | Seen::Partly) => format!("FAILED: {name} -> {}", report.note),
            (_, Seen::Confirmed) => format!("{name} ok{}{}", if report.note.is_empty() { "" } else { ", " }, report.note),
            _ => format!("{name} sent, {}", report.note),
        };
        if is_good {
            self.facts.extend(report.fact.clone());
            self.ran.push(line_for_model);
        } else {
            self.facts.push(line_for_model);
        }
        self.write_down(ticket, name, app, reach, scene, report, ms);
        if plug == Some(Moment::Told) {
            self.tell();
            return Next::End(Ended::Crashed);
        }
        if is_good { Next::Go } else { Next::Stop }
    }

    /// The gate said no: nothing happens, and the model hears the line of the mind.
    fn kept_out(&mut self, name: &str, why: &str) -> Next {
        self.score.refused += 1;
        self.signs.push(Sign::SameStepAgain);
        self.facts.push(if why.starts_with("FAILED:") { why.to_string() } else { format!("FAILED: {name} -> left out, {why}") });
        Next::Stop
    }

    #[allow(clippy::too_many_arguments)]
    fn write_down(&mut self, step: u64, words: String, app: String, reach: Reach, before: Scene, report: Report, ms: u32) {
        let tried = Tried { goal: self.goal, line: words, app, reach, seen: report.seen, note: cut(&report.note, 160), at: self.pc.seconds() };
        self.tried.push(tried.clone());
        let after = self.pc.scene();
        self.untold = Some(Untold { step, tried, error: report.error, before, after, how: report.how, blocked: report.blocked, wanted: None, pixels: report.pixels, ms });
    }

    // ------------------------------------------------------------ the hands

    async fn act(&mut self, line: &Line, on: Option<Target>, item: Option<&Item>, before: &Scene, name: &str) -> Report {
        let gone = Target::Id(0);
        let act = match line {
            Line::Press { button, times, hold, .. } => Act::Press { on: on.unwrap_or(gone), button: *button, times: *times, hold: hold.clone() },
            Line::Set { text, .. } => Act::Type { text: text.clone(), on, replace: true, enter: false },
            Line::Type { text } => Act::Type { text: text.clone(), on: None, replace: false, enter: false },
            Line::Key { combo, times } => Act::Keys { combo: combo.clone(), times: *times },
            Line::Choose { option, .. } => Act::Choose { on: on.unwrap_or(gone), option: option.clone() },
            Line::Toggle { to, .. } => Act::Toggle { on: on.unwrap_or(gone), to: *to },
            Line::Open { what } => return plain(Hands::open(&*self.pc, what)),
            Line::Window { name, op } => return plain(Hands::window(&*self.pc, name, *op)),
            Line::Use { tool, input } => {
                let answer = self.deck.call(tool, input.clone(), &Stop::new()).await;
                let text = cut(answer.text.trim(), 3_000);
                let seen = if answer.failed { Seen::Failed } else { Seen::Confirmed };
                let note = if answer.failed { cut(text.lines().next().unwrap_or_default(), 120) } else { String::new() };
                let error = if answer.failed { cut(&text, 400) } else { String::new() };
                return Report { fact: Some(format!("RESULT {tool}: {text}")), error, ..Report::of(seen, note) };
            }
            _ => return Report::of(Seen::Confirmed, ""),
        };
        let print = |pc: &Pc| crate::fold::number(&pc.scene().text(None));
        let old = print(&self.pc);
        let outcome = self.pc.act(&act, &Stop::new());
        if !outcome.ok {
            return plain(outcome);
        }
        match line {
            Line::Set { text, .. } | Line::Choose { option: text, .. } => {
                let (Some(Target::Id(id)), Some(item)) = (on, item) else { return Report::of(Seen::CannotTell, "no change to be seen") };
                let is = self.pc.inside().item(id).and_then(|i| i.value.clone()).unwrap_or_default();
                self.undos.push(Undo { id, was: item.value.clone().unwrap_or_default(), wrote: text.clone(), words: name.into() });
                if is == *text { Report::of(Seen::Confirmed, "") } else { Report::of(Seen::Partly, format!("it shows \"{}\"", cut(&is, 60))) }
            }
            Line::Toggle { .. } => Report::of(Seen::Confirmed, ""),
            _ => {
                for wait in [25, 60, 120, 200, 300] {
                    self.pc.pass(wait);
                    let scene = self.pc.scene();
                    if !looks_same(&scene, before) {
                        return Report { how: outcome.how, ..Report::of(Seen::Confirmed, what_is_new(&scene, before)) };
                    }
                }
                let thin = before.thin;
                let pixels = thin.then(|| print(&self.pc) != old);
                let seen = if thin { Seen::Nothing } else { Seen::CannotTell };
                Report { how: outcome.how, pixels, ..Report::of(seen, "no change to be seen") }
            }
        }
    }
}

fn plain(outcome: Outcome) -> Report {
    let seen = if outcome.ok { Seen::Confirmed } else { Seen::Failed };
    Report { how: outcome.how, blocked: outcome.blocked, ..Report::of(seen, outcome.note) }
}

fn what_is_new(now: &Scene, before: &Scene) -> String {
    match (&now.window, &before.window) {
        (Some(a), Some(b)) if a.hwnd == b.hwnd => String::new(),
        (Some(a), _) => format!("window \"{}\" is in front now", cut(&a.title, 50)),
        _ => String::new(),
    }
}

#[test]
fn steps_are_named_and_judged_like_in_the_brain() {
    use glider_core::Kind;
    let item = Item { id: 4, kind: Kind::Button, name: "Save".into(), enabled: true, ..Item::default() };
    let line = |text: &str| read_line(text).unwrap();
    assert_eq!(named(&line("press 4"), Some(&item), ""), "press button \"Save\"");
    assert_eq!(named(&line("press @10,10"), None, "button \"Save\"\nwindow \"X\""), "press button \"Save\"");
    assert_eq!(named(&line("use files {\"do\":\"write\",\"paths\":\"a\"}"), None, ""), "use files write");
    assert_eq!(reach(&line("press 4"), Some(Kind::Button)), Reach::Lasting);
    let u = Usage { cache_read: 10, output: 1, ..Usage::default() };
    assert_eq!((price(&u, false, 0), price(&u, true, 0), price(&u, false, 200_000)), (6.0, 220.0, 30.0));
}
