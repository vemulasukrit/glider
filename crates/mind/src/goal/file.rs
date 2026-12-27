//! The two written forms of a goal: `goal.md` for people, and the saved form in the log, which is the truth
//! (MIND.md 4.2 and 4.5).

use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Done, Goal, Items, List, Part, State, Wake, wishes};
use crate::attempt::Need;
use crate::cards::{Card, Text};
use crate::check::{Check, Found};
use crate::ladder::Dial;
use crate::log::{Entry, Kind, Log};
use crate::memory::{Does, Rule, Source};
use crate::page::Note;
use crate::when;

const TOP: &str = "# This job, as Glider sees it. You may change what you said, the limits and the checks. The rest is only shown.\n";
/// Stands between a check and what code read, so that both can be told apart again.
const GAP: &str = "        ";

fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The small word a value is saved as: `automatic`, `running`.
fn word(value: &impl Serialize) -> String {
    serde_json::to_value(value).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default()
}

impl Goal {
    /// `goal.md`, in the form of `cards`.
    pub fn text(&self, items: &Items) -> String {
        let mut goal = Card::new("goal", flat(&self.title));
        let now = self.current().map_or_else(String::new, |part| format!(", part {} of {}", self.place(part.n).0, self.parts.len()));
        goal = goal.with("state", format!("{}{now}", word(&self.state)));
        for (n, (at, said)) in self.said.iter().enumerate() {
            let offset = when::offset(*at);
            let what = if self.taken_back.contains(&n) { ", taken back" } else { "" };
            goal = goal.with("said", format!("\"{}\" ({}, {}{what})", flat(said), when::day(*at, offset), when::clock(*at, offset)));
        }
        for limit in &self.limits {
            goal = goal.with("limit", flat(&limit.say));
        }
        goal = goal.with("effort", word(&self.dial));
        let mut cards = vec![goal];
        if !self.done.is_empty() || !self.not_checked.is_empty() {
            let mut done = Card::new("done means", "");
            for (n, d) in self.done.iter().enumerate() {
                done = done.with(&(n + 1).to_string(), format!("{}{GAP}{}", d.check, stands(d)));
            }
            for open in &self.not_checked {
                done = done.with("not checked", open.as_str());
            }
            cards.push(done);
        }
        for part in &self.parts {
            let mut card = Card::new(format!("part {}", part.n), flat(&part.what)).with("state", word(&part.state));
            for d in &part.checks {
                card = card.with("check", format!("{}{GAP}{}", d.check, stands(d)));
            }
            if let Some(each) = &part.each {
                card = card.with("each", each.as_str());
            }
            let c = items.counts(part.n);
            if c.all > 0 {
                let mut line = format!("items.jsonl, {} of {} done", c.done, c.all);
                for (n, what) in [(c.said, "only by the word of the model"), (c.failed, "failed"), (c.skipped, "left out")] {
                    if n > 0 {
                        line += &format!(", {n} {what}");
                    }
                }
                card = card.with("items", line);
            }
            cards.push(card);
        }
        crate::cards::write(&Text { top: TOP.into(), cards, broken: Vec::new() })
    }

    /// Takes over what the user changed in `goal.md`: the words, the limits, the checks under "done means" and
    /// the effort. Never a yes and never a state. The keeper asks first whether it was the user. An error means
    /// that nothing was taken over.
    pub fn read_text(&mut self, text: &str) -> Result<(), String> {
        let read = crate::cards::read(text);
        let goal = read.cards.iter().find(|c| c.id == "goal").ok_or("goal.md has no [goal] any more, so nothing was changed")?;
        let said: Vec<String> = goal.all("said").map(|line| said_in(line).0).filter(|s| !s.is_empty()).collect();
        if said.is_empty() {
            return Err("goal.md does not say what you want any more, so nothing was changed".into());
        }
        let done = match read.cards.iter().find(|c| c.id == "done means") {
            Some(card) => self.done_from(card)?,
            None => self.done.clone(),
        };
        let last = self.said.last().map_or(SystemTime::UNIX_EPOCH, |(at, _)| *at);
        let old = std::mem::take(&mut self.said);
        self.taken_back.clear();
        for (n, line) in goal.all("said").enumerate() {
            let (words, taken) = said_in(line);
            // Words that were not touched keep their time and their line breaks.
            self.said.push(old.iter().find(|(_, o)| flat(o) == words).cloned().unwrap_or((last, words)));
            if taken {
                self.taken_back.push(n);
            }
        }
        let limits = std::mem::take(&mut self.limits);
        for line in goal.all("limit").map(flat).filter(|line| !line.is_empty()) {
            match limits.iter().find(|l| flat(&l.say) == line) {
                Some(limit) => self.limits.push(limit.clone()),
                None => {
                    let fallback = Rule { id: String::new(), say: line.clone(), touches: Vec::new(), does: Does::Advice, quote: line.clone() };
                    let mut limit = wishes::limits(&line).into_iter().find(|l| l.say == line).unwrap_or(fallback);
                    limit.id = format!("l-{}", limits.len() + self.limits.len() + 1);
                    self.limits.push(limit);
                }
            }
        }
        if !goal.head.trim().is_empty() {
            self.title = goal.head.trim().to_string();
        }
        if let Some(dial) = goal.get("effort").and_then(|e| serde_json::from_value(Value::from(e.trim())).ok()) {
            self.dial = dial;
        }
        self.done = done;
        self.count_wishes();
        Ok(())
    }

    /// The checks as they stand in the file. One the user has added counts as the user's.
    fn done_from(&self, card: &Card) -> Result<Vec<Done>, String> {
        let mut out = Vec::new();
        for (name, line) in &card.lines {
            if name.is_empty() || !name.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let text = line.split(GAP).next().unwrap_or(line).trim();
            if let Some(old) = self.done.iter().find(|d| d.check.to_string() == text) {
                out.push(old.clone());
                continue;
            }
            let check = text.parse::<Check>().map_err(|why| format!("a check in goal.md cannot be read, so nothing was changed: {why}"))?;
            let not_yet = Found::CannotTell("nobody has looked yet".into());
            out.push(Done { check, before: not_yet.clone(), now: not_yet, by: Source::User });
        }
        Ok(out)
    }

    // ------------------------------------------------------------ the saved form

    /// Everything about the goal, for a `Kind::Plan` line of the log. To be written at the start, and after
    /// every `say`, every `plan` and every finished part.
    pub fn saved(&self) -> Value {
        let saved = Saved {
            id: self.id,
            chat: self.chat,
            title: self.title.clone(),
            state: self.state,
            round: self.round,
            said: self.said.clone(),
            taken_back: self.taken_back.clone(),
            limits: self.limits.iter().map(SavedRule::from).collect(),
            needs: self.needs.clone(),
            done: self.done.iter().map(SavedDone::from).collect(),
            not_checked: self.not_checked.clone(),
            dropped: self.dropped.clone(),
            parts: self.parts.iter().map(SavedPart::from).collect(),
            numbers: self.numbers,
            lists: self.lists.clone(),
            wake: self.wake.clone(),
            dial: self.dial,
            private: self.private,
            may_drop: self.may_drop,
        };
        serde_json::to_value(saved).unwrap_or_default()
    }

    /// Reads what [`Goal::saved`] gave. A check that this version cannot read is not lost: the user hears about it.
    pub fn restored(value: &Value) -> Result<Goal, String> {
        let s = Saved::deserialize(value).map_err(|e| format!("the saved goal cannot be read: {e}"))?;
        if s.said.is_empty() {
            return Err("the saved goal has no words of the user".into());
        }
        let mut lost = Vec::new();
        let done = checks(s.done, &mut lost);
        let parts = s.parts.into_iter().map(|p| p.back(&mut Vec::new())).collect();
        let mut dropped = s.dropped;
        dropped.extend(lost.iter().map(|text| format!("this: {text}")));
        let mut not_checked = s.not_checked;
        not_checked.extend(lost.iter().map(|text| format!("this: {text}")));
        Ok(Goal {
            id: s.id,
            chat: s.chat,
            title: s.title,
            state: s.state,
            round: s.round,
            said: s.said,
            taken_back: s.taken_back,
            limits: s.limits.into_iter().map(SavedRule::back).collect(),
            needs: s.needs,
            done,
            not_checked,
            dropped,
            parts,
            numbers: s.numbers,
            lists: s.lists,
            wake: s.wake,
            dial: s.dial,
            private: s.private,
            may_drop: s.may_drop,
        })
    }

    /// The goal and its notes as the log tells them, also when the last saved form is older than the last
    /// words. `now` = the wall clock, `clock` = the running clock at the same moment, for the age of the notes.
    /// None = no goal was ever saved there.
    pub fn from_log(log: &Log, now: SystemTime, clock: f64) -> std::io::Result<Option<(Goal, Vec<Note>)>> {
        let mut goal: Option<Goal> = None;
        let mut notes: Vec<Note> = Vec::new();
        log.each(&mut |e: &Entry| match (e.kind, &mut goal) {
            (Kind::Plan, _) => {
                if let Ok(read) = Goal::restored(&e.more) {
                    goal = Some(read);
                }
            }
            (Kind::Said, Some(goal)) if !e.gone => {
                let at = when::read_stamp(&e.at).unwrap_or(now);
                // The saved form that follows the words normally has them already.
                if goal.said.iter().all(|(_, words)| *words != e.text) {
                    goal.say(&e.text, at);
                }
            }
            (Kind::State, Some(goal)) => {
                if let Ok(state) = serde_json::from_value(Value::from(e.text.as_str())) {
                    goal.state = state;
                }
            }
            (Kind::Note, _) => {
                notes.extend(note_of(e, now, clock));
            }
            _ => {}
        })?;
        Ok(goal.map(|goal| (goal, crate::page::newest_notes(notes))))
    }
}

impl Entry {
    /// The whole goal. The newest of these lines is what a restart begins with.
    pub fn plan(goal: &Goal, at: &str) -> Entry {
        Entry { more: goal.saved(), ..Entry::new(Kind::Plan, at, "") }
    }

    /// A value for later.
    pub fn note(note: &Note, at: &str) -> Entry {
        let more = serde_json::json!({ "name": note.name, "is": note.is, "source": note.source });
        Entry { part: note.part, from: Some(note.from), more, ..Entry::new(Kind::Note, at, "") }
    }
}

/// None = another kind of note, or a forgotten one.
fn note_of(e: &Entry, now: SystemTime, clock: f64) -> Option<Note> {
    let text = |field: &str| e.more[field].as_str().map(String::from);
    let age = when::read_stamp(&e.at).and_then(|at| now.duration_since(at).ok()).map_or(0.0, |age| age.as_secs_f64());
    let source = text("source").unwrap_or_default();
    Some(Note { name: text("name")?, is: text("is")?, source, from: e.from.unwrap_or(Source::Model), at: clock - age, part: e.part })
}

/// What the file says about a check.
fn stands(d: &Done) -> String {
    match &d.now {
        Found::Yes(_) if d.before.is_yes() => "was true before".into(),
        Found::Yes(_) => "yes".into(),
        Found::No(why) if why.trim().is_empty() => "not yet".into(),
        Found::No(why) => format!("not yet, {}", flat(why)),
        Found::CannotTell(_) => "cannot be told".into(),
    }
}

/// The words of a line `"..." (24 Dec 2026, 10:02)`, and whether they were taken back. A line the user wrote
/// without quotes counts whole.
fn said_in(line: &str) -> (String, bool) {
    let line = line.trim();
    let inside = line.strip_prefix('"').and_then(|rest| rest.rsplit_once('"'));
    match inside {
        Some((words, rest)) => (flat(words), rest.contains("taken back")),
        None => (flat(line.trim_matches('"')), false),
    }
}

// ---------------------------------------------------------------- shapes for the log

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    id: u64,
    chat: u64,
    title: String,
    state: State,
    round: u32,
    said: Vec<(SystemTime, String)>,
    taken_back: Vec<usize>,
    limits: Vec<SavedRule>,
    needs: Vec<Need>,
    done: Vec<SavedDone>,
    not_checked: Vec<String>,
    dropped: Vec<String>,
    parts: Vec<SavedPart>,
    numbers: u32,
    lists: Vec<(u32, List)>,
    wake: Vec<Wake>,
    dial: Dial,
    private: bool,
    may_drop: bool,
}

/// `y`, `n` or `?`, and what code read.
type SavedFound = (char, String);

fn save_found(f: &Found) -> SavedFound {
    let mark = match f {
        Found::Yes(_) => 'y',
        Found::No(_) => 'n',
        Found::CannotTell(_) => '?',
    };
    (mark, f.text().to_string())
}

fn found_back((mark, text): SavedFound) -> Found {
    match mark {
        'y' => Found::Yes(text),
        'n' => Found::No(text),
        _ => Found::CannotTell(text),
    }
}

#[derive(Serialize, Deserialize)]
struct SavedDone {
    check: String,
    before: SavedFound,
    now: SavedFound,
    by: Source,
}

impl From<&Done> for SavedDone {
    fn from(d: &Done) -> SavedDone {
        SavedDone { check: d.check.to_string(), before: save_found(&d.before), now: save_found(&d.now), by: d.by }
    }
}

/// `lost` gets the text of checks that cannot be read any more.
fn checks(all: Vec<SavedDone>, lost: &mut Vec<String>) -> Vec<Done> {
    let mut out = Vec::new();
    for d in all {
        match d.check.parse() {
            Ok(check) => out.push(Done { check, before: found_back(d.before), now: found_back(d.now), by: d.by }),
            Err(_) => lost.push(d.check),
        }
    }
    out
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct SavedPart {
    n: u32,
    what: String,
    checks: Vec<SavedDone>,
    state: State,
    calls: u32,
    each: Option<String>,
    gives: Vec<String>,
}

impl From<&Part> for SavedPart {
    fn from(p: &Part) -> SavedPart {
        let checks = p.checks.iter().map(SavedDone::from).collect();
        SavedPart { n: p.n, what: p.what.clone(), checks, state: p.state, calls: p.calls, each: p.each.clone(), gives: p.gives.clone() }
    }
}

impl SavedPart {
    fn back(self, lost: &mut Vec<String>) -> Part {
        Part { n: self.n, what: self.what, checks: checks(self.checks, lost), state: self.state, calls: self.calls, each: self.each, gives: self.gives }
    }
}

#[derive(Serialize, Deserialize)]
struct SavedRule {
    id: String,
    say: String,
    touches: Vec<String>,
    does: String,
    quote: String,
}

impl From<&Rule> for SavedRule {
    fn from(r: &Rule) -> SavedRule {
        let does = match r.does {
            Does::Refuse => "refuse",
            Does::AskFirst => "ask first",
            Does::Use => "use",
            Does::Advice => "advice",
        };
        SavedRule { id: r.id.clone(), say: r.say.clone(), touches: r.touches.clone(), does: does.into(), quote: r.quote.clone() }
    }
}

impl SavedRule {
    fn back(self) -> Rule {
        let does = match self.does.as_str() {
            "advice" => Does::Advice,
            "use" => Does::Use,
            "ask first" => Does::AskFirst,
            // In doubt the strict one.
            _ => Does::Refuse,
        };
        Rule { id: self.id, say: self.say, touches: self.touches, does, quote: self.quote }
    }
}
