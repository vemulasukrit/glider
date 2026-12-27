//! The chats. Everything that is said and done is written down in plain files the user can
//! open and delete, and turned into what the window shows.

use std::path::PathBuf;

use glider_core::{Status, paths};
use glider_screens::window::{ChatRow, How, Item, Light, Step};
use glider_ui::Pic;
use serde::{Deserialize, Serialize};

use crate::time;

/// More turns than this stay folded away, so that a session of many hours opens calmly.
const SHOWN: usize = 12;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Entry {
    User {
        text: String,
        #[serde(default)]
        spoken: bool,
        #[serde(default)]
        files: Vec<String>,
    },
    Answer { text: String },
    Steps { steps: Vec<Did>, seconds: f32, tokens: u32 },
    Note { text: String },
    Trouble { what: String, fix: String },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Went {
    #[default]
    Well,
    Badly,
    /// Refused or stopped. Never shown as done.
    NotRun,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Did {
    text: String,
    seconds: f32,
    #[serde(default)]
    went: Went,
    #[serde(default)]
    more: String,
    #[serde(default)]
    note: String,
    #[serde(default)]
    from: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Chat {
    id: u64,
    title: String,
    touched: i64,
    #[serde(default)]
    pinned: bool,
    /// Where the work happens, for work inside a folder. Empty for talks.
    #[serde(default)]
    place: String,
    entries: Vec<Entry>,
}

/// What the user folded or opened. Kept while Glider runs, never written down.
#[derive(Default)]
struct Folds {
    groups: Vec<(usize, bool)>,
    steps: Vec<(usize, usize)>,
    all: bool,
}

/// The work that is under way in the newest answer.
struct Now {
    /// When the turn and the current step began, in seconds of the caller's clock.
    since: f64,
    step: f64,
    tokens: u32,
}

/// A folder it has worked in.
#[derive(Clone, Debug, PartialEq)]
pub struct Project {
    pub path: String,
    pub chats: usize,
    pub touched: i64,
}

/// The talk with the orb. It lasts only for a while, is never written down and is in no list.
const TALK: u64 = u64::MAX;
/// After so many seconds of rest the next talk begins anew.
const TALK_RESTS: i64 = 600;

pub struct Book {
    folder: PathBuf,
    chats: Vec<Chat>,
    /// The chat in the window; 0 is a new one that is not written down yet.
    open: u64,
    /// The chat that work goes into. It may differ while the user reads another one.
    live: u64,
    now: Option<Now>,
    /// A typed message waits for its work, or has it. All other work belongs to the talk with the orb.
    typed: bool,
    writing: bool,
    folds: Folds,
    /// Done while the user looked elsewhere.
    unread: Vec<u64>,
    needs_you: bool,
}

impl Book {
    /// Opens the chats in Glider's folder. A damaged file is left alone and skipped.
    pub fn open() -> Book {
        Book::at(paths::home().join("chats"))
    }

    pub fn at(folder: PathBuf) -> Book {
        let mut chats: Vec<Chat> = std::fs::read_dir(&folder)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .filter_map(|e| serde_json::from_slice(&std::fs::read(e.path()).ok()?).ok())
            .collect();
        chats.sort_by_key(|c| std::cmp::Reverse(c.touched));
        Book { folder, chats, open: 0, live: 0, now: None, typed: false, writing: false, folds: Folds::default(), unread: Vec::new(), needs_you: false }
    }

    /// What comes now was said to the orb, not typed into a chat. Words for work that goes on stay out of the chat.
    pub fn aside(&mut self, text: &str, spoken: bool, clock: f64) {
        if self.now.is_some() && self.live != TALK {
            return;
        }
        self.talk();
        self.user(text, spoken, Vec::new(), clock);
    }

    /// What comes now belongs to the talk with the orb.
    fn talk(&mut self) {
        let rested = self.chat(TALK).is_none_or(|c| time::now() - c.touched > TALK_RESTS);
        if rested && self.now.is_none() {
            self.chats.retain(|c| c.id != TALK);
            self.chats.push(Chat { id: TALK, title: "Talk".into(), ..Chat::default() });
        }
        self.live = TALK;
    }

    /// Work begins. Often it does so before the spoken sentence is over, so nobody has said yet that it was spoken.
    fn begins(&mut self) {
        if self.now.is_none() && !self.typed {
            self.talk();
        }
    }

    pub fn is_aside(&self) -> bool {
        self.live == TALK
    }

    fn save(&self, id: u64) {
        if id == TALK {
            return;
        }
        let Some(c) = self.chats.iter().find(|c| c.id == id) else { return };
        if let Ok(text) = serde_json::to_vec_pretty(c) {
            // A full disk must not stop the work; the chat is still in memory.
            let _ = paths::save(&self.folder.join(format!("{id}.json")), &text);
        }
    }

    pub fn current(&self) -> u64 {
        self.open
    }
    pub fn is_new(&self) -> bool {
        self.open == 0
    }
    pub fn title(&self) -> String {
        self.chat(self.open).map_or(String::new(), |c| c.title.clone())
    }

    fn chat(&self, id: u64) -> Option<&Chat> {
        self.chats.iter().find(|c| c.id == id)
    }

    /// The chat that work goes into. Made on the first word.
    fn working(&mut self) -> &mut Chat {
        if !self.chats.iter().any(|c| c.id == self.live) || self.live == 0 {
            let mut id = time::now().max(1) as u64;
            while self.chats.iter().any(|c| c.id == id) {
                id += 1;
            }
            if self.open == self.live {
                self.open = id;
                self.folds = Folds::default();
            }
            self.live = id;
            self.chats.insert(0, Chat { id, ..Chat::default() });
        }
        let n = self.chats.iter().position(|c| c.id == self.live).unwrap_or(0);
        self.chats[n].touched = time::now();
        &mut self.chats[n]
    }

    // -------------------------------------------------------------- the user

    /// An empty page. Nothing is written down until something is said.
    pub fn fresh(&mut self) {
        self.finish(0.0, false);
        (self.open, self.live) = (0, 0);
        self.folds = Folds::default();
    }

    /// Shows a chat. True if work goes into another one now, so the engine must be told.
    pub fn show(&mut self, id: u64) -> bool {
        if self.chat(id).is_none() {
            return false;
        }
        self.unread.retain(|u| *u != id);
        if self.open != id {
            self.open = id;
            self.folds = Folds::default();
        }
        if self.now.is_none() && self.live != id {
            self.live = id;
            return true;
        }
        false
    }

    /// What was said in the open chat, newest last: true = by the user. Only words.
    pub fn said(&self) -> Vec<(bool, String)> {
        let Some(c) = self.chat(self.open) else { return Vec::new() };
        c.entries
            .iter()
            .filter_map(|e| match e {
                Entry::User { text, .. } => Some((true, text.clone())),
                Entry::Answer { text } => Some((false, text.clone())),
                _ => None,
            })
            .collect()
    }

    /// The user reads one chat while work goes on in another. New words bring the work here.
    pub fn here(&mut self) -> bool {
        if self.live == self.open {
            return false;
        }
        self.finish(0.0, false);
        self.live = self.open;
        true
    }

    /// The next new chat works in this folder; an old one keeps its own.
    pub fn work_in(&mut self, place: &str) {
        let c = self.working();
        if c.entries.is_empty() {
            c.place = place.to_owned();
        }
    }

    /// Where the open chat works. Empty for a talk.
    pub fn place(&self) -> &str {
        self.chat(self.open).map_or("", |c| &c.place)
    }

    /// Every folder with chats, the newest first.
    pub fn projects(&self) -> Vec<Project> {
        let mut all: Vec<Project> = Vec::new();
        for c in self.chats.iter().filter(|c| !c.place.is_empty()) {
            match all.iter_mut().find(|p| p.path.eq_ignore_ascii_case(&c.place)) {
                Some(p) => (p.chats, p.touched) = (p.chats + 1, p.touched.max(c.touched)),
                None => all.push(Project { path: c.place.clone(), chats: 1, touched: c.touched }),
            }
        }
        all.sort_by_key(|p| std::cmp::Reverse(p.touched));
        all
    }

    pub fn pin(&mut self, id: u64) {
        if let Some(c) = self.chats.iter_mut().find(|c| c.id == id) {
            c.pinned = !c.pinned;
            self.save(id);
        }
    }

    /// Puts the chat into a folder next to the others, so a wrong press can be undone by hand.
    pub fn delete(&mut self, id: u64) {
        if id == self.live && self.now.is_some() {
            return; // Work goes on in it.
        }
        let (from, bin) = (self.folder.join(format!("{id}.json")), self.folder.join("deleted"));
        let _ = std::fs::create_dir_all(&bin);
        let _ = std::fs::rename(&from, bin.join(format!("{id}.json")));
        self.chats.retain(|c| c.id != id);
        if self.live == id {
            self.live = 0;
        }
        if self.open == id {
            self.open = self.live;
        }
    }

    pub fn rename(&mut self, title: &str) {
        let id = self.open;
        if let Some(c) = self.chats.iter_mut().find(|c| c.id == id) {
            c.title = title.trim().to_owned();
            self.save(id);
        }
    }

    pub fn unfold(&mut self) {
        self.folds.all = true;
    }
    /// Opens or closes a group of steps. `n` counts what the window shows.
    pub fn fold_group(&mut self, n: usize) {
        let k = n + self.hidden();
        match self.folds.groups.iter_mut().find(|g| g.0 == k) {
            Some(g) => g.1 = !g.1,
            None => self.folds.groups.push((k, true)),
        }
    }
    pub fn fold_step(&mut self, n: usize, step: usize) {
        let k = (n + self.hidden(), step);
        match self.folds.steps.iter().position(|s| *s == k) {
            Some(at) => drop(self.folds.steps.remove(at)),
            None => self.folds.steps.push(k),
        }
    }
    /// The open chat as plain text that any program can read.
    pub fn export(&self) -> Option<(String, String)> {
        let c = self.chat(self.open)?;
        let mut out = format!("# {}\n", c.title);
        for e in &c.entries {
            match e {
                Entry::User { text, .. } => out += &format!("\n**You:** {text}\n"),
                Entry::Answer { text } => out += &format!("\n{text}\n"),
                Entry::Steps { steps, .. } => steps.iter().for_each(|d| out += &format!("\n- {}{}", d.text, if d.went == Went::Well { "" } else { " (not done)" })),
                Entry::Note { text } => out += &format!("\n_{text}_\n"),
                Entry::Trouble { what, .. } => out += &format!("\n_{what}_\n"),
            }
            out.push('\n');
        }
        Some((c.title.clone(), out))
    }

    /// The words of an answer, to copy.
    pub fn words(&self, n: usize) -> Option<String> {
        let c = self.chat(self.open)?;
        match c.entries.get(n + self.hidden())? {
            Entry::Answer { text } | Entry::User { text, .. } => Some(text.clone()),
            _ => None,
        }
    }

    // -------------------------------------------------------------- the work

    pub fn user(&mut self, text: &str, spoken: bool, files: Vec<String>, clock: f64) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        self.writing = false;
        self.typed = self.live != TALK;
        let c = self.working();
        // Typed words are written down at once, and may come back from the brain as well.
        if matches!(c.entries.last(), Some(Entry::User { text: t, .. }) if t == text) {
            return;
        }
        if c.title.is_empty() {
            c.title = title_of(text);
        }
        c.entries.push(Entry::User { text: text.to_owned(), spoken, files });
        let id = c.id;
        if let Some(n) = &mut self.now {
            // More words for work that goes on. What comes next is a new group of steps.
            n.step = clock;
        }
        self.save(id);
    }

    /// The answer so far.
    pub fn saying(&mut self, words: &str) {
        if words.trim().is_empty() {
            self.writing = false;
            return;
        }
        let writing = std::mem::replace(&mut self.writing, true);
        let c = self.working();
        match c.entries.last_mut() {
            Some(Entry::Answer { text }) if writing => words.clone_into(text),
            _ => c.entries.push(Entry::Answer { text: words.to_owned() }),
        }
    }

    pub fn status(&mut self, s: &Status, clock: f64) {
        match s {
            Status::Thinking => {
                self.begins();
                self.close_step(clock, Went::Well);
                self.now.get_or_insert(Now { since: clock, step: clock, tokens: 0 });
            }
            Status::Working { label } => {
                self.begins();
                let going = self.now.as_ref().is_some_and(|_| self.step_is(label));
                if !going {
                    self.close_step(clock, Went::Well);
                    self.now.get_or_insert(Now { since: clock, step: clock, tokens: 0 }).step = clock;
                    self.writing = false;
                    let did = Did { text: label.clone(), seconds: -1.0, ..Did::default() };
                    let c = self.working();
                    match c.entries.last_mut() {
                        Some(Entry::Steps { steps, .. }) => steps.push(did),
                        _ => c.entries.push(Entry::Steps { steps: vec![did], seconds: 0.0, tokens: 0 }),
                    }
                }
            }
            Status::Done { .. } => self.finish(clock, true),
            Status::Trouble { what, fix } => {
                self.close_step(clock, Went::Badly);
                self.finish(clock, false);
                let e = Entry::Trouble { what: what.clone(), fix: fix.clone() };
                // Trouble before the first word has no chat to stand in; the orb shows it.
                if self.chat(self.live).is_some_and(|c| c.entries.last() != Some(&e)) {
                    self.working().entries.push(e);
                    self.save(self.live);
                }
            }
            Status::Idle | Status::Listening => self.finish(clock, false),
            Status::YourTurn => {}
        }
    }

    fn step_is(&self, label: &str) -> bool {
        let last = self.chat(self.live).and_then(|c| c.entries.last());
        matches!(last, Some(Entry::Steps { steps, .. }) if steps.last().is_some_and(|d| d.seconds < 0.0 && d.text == label))
    }

    /// What came out of the current step, and how it went.
    pub fn result(&mut self, more: &str, ok: bool, clock: f64) {
        if let Some(Entry::Steps { steps, .. }) = self.working().entries.iter_mut().rev().find(|e| matches!(e, Entry::Steps { .. }))
            && let Some(d) = steps.last_mut()
        {
            more.clone_into(&mut d.more);
        }
        self.close_step(clock, if ok { Went::Well } else { Went::Badly });
    }

    /// Why it does this step, and where its facts are from.
    pub fn because(&mut self, note: &str, from: &[String]) {
        if let Some(Entry::Steps { steps, .. }) = self.working().entries.iter_mut().rev().find(|e| matches!(e, Entry::Steps { .. }))
            && let Some(d) = steps.last_mut()
        {
            note.clone_into(&mut d.note);
            d.from = from.to_vec();
        }
    }

    pub fn tokens(&mut self, n: u32) {
        if let Some(now) = &mut self.now {
            now.tokens = n;
        }
    }

    pub fn note(&mut self, text: &str) {
        self.writing = false;
        self.working().entries.push(Entry::Note { text: text.to_owned() });
        self.save(self.live);
    }

    /// The user said stop.
    pub fn stopped(&mut self, clock: f64) {
        self.close_step(clock, Went::NotRun);
        self.finish(clock, false);
    }

    fn close_step(&mut self, clock: f64, went: Went) {
        let Some(now) = &self.now else { return };
        let (took, all, tokens) = ((clock - now.step) as f32, (clock - now.since) as f32, now.tokens);
        let live = self.live;
        let Some(c) = self.chats.iter_mut().find(|c| c.id == live) else { return };
        if let Some(Entry::Steps { steps, seconds, tokens: t }) = c.entries.iter_mut().rev().find(|e| matches!(e, Entry::Steps { .. }))
            && let Some(d) = steps.last_mut().filter(|d| d.seconds < 0.0)
        {
            d.seconds = took.max(0.0);
            d.went = went;
            (*seconds, *t) = (all, tokens);
        }
    }

    /// Ends the turn. `done` = with success.
    fn finish(&mut self, clock: f64, done: bool) {
        self.close_step(clock, if done { Went::Well } else { Went::NotRun });
        self.writing = false;
        if self.now.take().is_some() {
            self.typed = false;
            if done && self.live != self.open && self.live != TALK {
                self.unread.push(self.live);
            }
            self.save(self.live);
        }
    }

    pub fn needs_you(&mut self, yes: bool) {
        self.needs_you = yes;
    }
    pub fn is_busy(&self) -> bool {
        self.now.is_some()
    }

    // ------------------------------------------------------------ the window

    /// How many entries at the start of the open chat are folded away.
    fn hidden(&self) -> usize {
        let Some(c) = self.chat(self.open).filter(|_| !self.folds.all) else { return 0 };
        let turns: Vec<usize> = c.entries.iter().enumerate().filter(|(_, e)| matches!(e, Entry::User { .. })).map(|(n, _)| n).collect();
        match turns.len().checked_sub(SHOWN) {
            // The window counts the line "38 earlier turns" as one item, so one less is hidden.
            Some(k) if k > 1 => turns[k] - 1,
            _ => 0,
        }
    }

    pub fn items(&self, clock: f64) -> Vec<Item> {
        let Some(c) = self.chat(self.open) else { return Vec::new() };
        let hidden = self.hidden();
        let live = self.now.as_ref().filter(|_| self.live == self.open);
        let newest = c.entries.iter().rposition(|e| matches!(e, Entry::Steps { .. }));
        let mut out = Vec::new();
        if hidden > 0 {
            let old: Vec<&str> = c.entries[..=hidden].iter().filter_map(|e| if let Entry::User { text, .. } = e { Some(text.as_str()) } else { None }).collect();
            out.push(Item::Earlier { turns: old.len() as u32, text: old.iter().take(3).map(|t| title_of(t)).collect::<Vec<_>>().join(", ") });
        }
        let first = if hidden > 0 { hidden + 1 } else { 0 };
        for (n, e) in c.entries.iter().enumerate().skip(first) {
            out.push(match e {
                Entry::User { text, spoken, files } => Item::User { text: text.clone(), files: files.clone(), spoken: *spoken },
                Entry::Answer { text } => Item::Answer { text: text.clone(), writing: self.writing && self.live == self.open && n + 1 == c.entries.len() },
                Entry::Steps { steps, seconds, tokens } => {
                    let running = live.filter(|_| newest == Some(n) && steps.last().is_some_and(|d| d.seconds < 0.0) || live.is_some() && n + 1 == c.entries.len());
                    let open = self.folds.groups.iter().any(|g| *g == (n, true));
                    let steps = steps.iter().enumerate().map(|(k, d)| self.step(d, running.map(|r| clock - r.step), self.folds.steps.contains(&(n, k)))).collect();
                    let seconds = running.map_or(*seconds, |r| (clock - r.since) as f32);
                    Item::Steps { steps, seconds, tokens: running.map_or(*tokens, |r| r.tokens), running: running.is_some(), open }
                }
                Entry::Note { text } => Item::Note { pic: Pic::Check, text: text.clone(), undo: false },
                Entry::Trouble { what, fix } => Item::Trouble { what: what.clone(), fix: fix.clone() },
            });
        }
        // It thinks and has not done anything yet.
        if let Some(r) = live
            && !matches!(out.last(), Some(Item::Steps { .. } | Item::Answer { .. }))
        {
            out.push(Item::Steps { steps: Vec::new(), seconds: (clock - r.since) as f32, tokens: r.tokens, running: true, open: false });
        }
        out
    }

    fn step(&self, d: &Did, running: Option<f64>, open: bool) -> Step {
        let how = match (d.seconds < 0.0, running, d.went) {
            (true, Some(_), _) => How::Running,
            // Glider ended in the middle of it.
            (true, None, _) | (_, _, Went::NotRun) => How::NotRun,
            (_, _, Went::Badly) => How::Failed,
            _ => How::Done,
        };
        let seconds = if d.seconds < 0.0 { running.unwrap_or(0.0) as f32 } else { d.seconds };
        Step { pic: Some(pic_for(&d.text)), text: d.text.clone(), how, seconds, more: d.more.clone(), open, note: d.note.clone(), from: d.from.clone() }
    }

    pub fn rows(&self, find: &str) -> Vec<ChatRow> {
        self.rows_of(find, |_| true)
    }

    /// The left side: talks in one tab, work in folders in the other, folder by folder.
    pub fn side(&self, code: bool) -> Vec<ChatRow> {
        let mut rows = self.rows_of("", |c| c.place.is_empty() != code);
        if code {
            for r in rows.iter_mut().filter(|r| !r.pinned) {
                let place = self.chat(r.id).map_or("", |c| c.place.trim_end_matches('\\'));
                r.group = place.rsplit('\\').next().unwrap_or(place).to_owned();
            }
            // Folders in the order of their newest chat, and the chats inside stay sorted by time.
            let order: Vec<String> = rows.iter().fold(Vec::new(), |mut all, r| {
                if !all.contains(&r.group) {
                    all.push(r.group.clone());
                }
                all
            });
            rows.sort_by_key(|r| order.iter().position(|g| *g == r.group));
        }
        rows
    }

    fn rows_of(&self, find: &str, fits: impl Fn(&Chat) -> bool) -> Vec<ChatRow> {
        let (now, ahead) = (time::now(), time::ahead());
        let find = find.trim().to_lowercase();
        let mut list: Vec<&Chat> = self.chats.iter().filter(|c| c.id != TALK && fits(c) && (find.is_empty() || c.has(&find))).collect();
        list.sort_by_key(|c| (!c.pinned, std::cmp::Reverse(c.touched)));
        list.into_iter()
            .map(|c| {
                let busy = self.now.is_some() && c.id == self.live;
                let light = match () {
                    _ if busy && self.needs_you => Light::NeedsYou,
                    _ if busy => Light::Running,
                    _ if self.unread.contains(&c.id) => Light::Ready,
                    _ => Light::Quiet,
                };
                let group = if c.pinned { "Pinned" } else { time::group(c.touched, now, ahead) };
                ChatRow { id: c.id, title: c.title.clone(), age: time::age(c.touched, now), group: group.into(), light, pinned: c.pinned }
            })
            .collect()
    }
}

impl Chat {
    fn has(&self, find: &str) -> bool {
        self.title.to_lowercase().contains(find)
            || self.entries.iter().any(|e| match e {
                Entry::User { text, .. } | Entry::Answer { text } => text.to_lowercase().contains(find),
                _ => false,
            })
    }
}

/// The first words, up to about forty letters, with a capital.
fn title_of(text: &str) -> String {
    let mut out = String::new();
    for w in text.split_whitespace() {
        if !out.is_empty() && out.chars().count() + w.chars().count() > 38 {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(w);
    }
    let out: String = out.chars().take(48).collect();
    let mut out = out.trim_end_matches([',', '.', ';', ':']);
    // "Tell Maya Friday works, and" reads like a mistake.
    while let Some((rest, last)) = out.rsplit_once(' ')
        && matches!(last.to_lowercase().as_str(), "and" | "or" | "but" | "then" | "the" | "a" | "an" | "to" | "of" | "with" | "for" | "in" | "on" | "at" | "my" | "that" | "so")
        && text.len() > out.len()
    {
        out = rest.trim_end_matches([',', '.', ';', ':']);
    }
    let mut c = out.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

/// A fitting sign for a step, from its first word.
fn pic_for(text: &str) -> Pic {
    let first = text.split_whitespace().next().unwrap_or("").to_lowercase();
    match first.as_str() {
        w if w.starts_with("look") || w.starts_with("read") || w.starts_with("check") || w.starts_with("see") => Pic::Eye,
        w if w.starts_with("writ") || w.starts_with("typ") || w.starts_with("draw") || w.starts_with("paint") => Pic::Pen,
        w if w.starts_with("search") || w.starts_with("find") => Pic::Search,
        w if w.starts_with("run") || w.starts_with("command") => Pic::Terminal,
        w if w.starts_with("open") || w.starts_with("switch") => Pic::Window,
        w if w.starts_with("sav") || w.starts_with("mov") || w.starts_with("cop") => Pic::Folder,
        w if w.starts_with("send") || w.starts_with("mail") => Pic::Mail,
        w if w.starts_with("wait") => Pic::Clock,
        _ => Pic::Pointer,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book(name: &str) -> Book {
        let dir = std::env::temp_dir().join(format!("glider-book-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Book::at(dir)
    }
    fn work(label: &str) -> Status {
        Status::Working { label: label.into() }
    }
    fn done() -> Status {
        Status::Done { text: "Done".into(), seconds: 1.0, cost: 0.0 }
    }

    #[test]
    fn a_turn_is_written_down_and_opens_again() {
        let mut b = book("turn");
        b.user("tell maya friday at four works", true, vec![], 0.0);
        b.status(&Status::Thinking, 0.1);
        b.status(&work("Opening Mail"), 0.5);
        b.status(&work("Opening Mail"), 0.9);
        b.status(&work("Writing to Maya"), 1.5);
        let Item::Steps { steps, running, .. } = &b.items(2.0)[1] else { panic!("{:?}", b.items(2.0)) };
        assert!(*running && steps.len() == 2 && steps[0].how == How::Done && steps[1].how == How::Running);
        assert!((steps[0].seconds - 1.0).abs() < 0.01 && (steps[1].seconds - 0.5).abs() < 0.01);
        b.saying("It's");
        b.saying("It's sent.");
        b.status(&done(), 3.0);
        let again = Book::at(b.folder.clone());
        assert_eq!(again.rows("").len(), 1);
        assert_eq!(again.rows("")[0].title, "Tell maya friday at four works");
        let id = again.rows("")[0].id;
        let mut again = again;
        assert!(again.show(id));
        let items = again.items(9.0);
        assert_eq!(items.len(), 3);
        assert_eq!(items[2], Item::Answer { text: "It's sent.".into(), writing: false });
        assert_eq!(again.said(), vec![(true, "tell maya friday at four works".into()), (false, "It's sent.".into())]);
        assert!(again.rows("maya").len() == 1 && again.rows("paris").is_empty());
    }

    #[test]
    fn what_was_stopped_is_never_shown_as_done() {
        let mut b = book("stop");
        b.user("delete the old ones", false, vec![], 0.0);
        b.status(&work("Deleting 4 files"), 0.2);
        b.stopped(0.6);
        let Item::Steps { steps, running, .. } = &b.items(1.0)[1] else { panic!() };
        assert!(!running && steps[0].how == How::NotRun);
        // The same after a crash in the middle of a step.
        b.user("once more", false, vec![], 1.5);
        b.status(&work("Deleting again"), 2.0);
        b.save(b.live);
        let mut again = Book::at(b.folder.clone());
        again.show(again.chats[0].id);
        let Item::Steps { steps, .. } = &again.items(0.0)[3] else { panic!() };
        assert_eq!(steps[0].how, How::NotRun);
    }

    #[test]
    fn long_sessions_fold_and_presses_still_hit_the_right_line() {
        let mut b = book("long");
        for n in 0..40 {
            b.user(&format!("question {n}"), true, vec![], n as f64);
            b.status(&work("Reading"), n as f64 + 0.1);
            b.saying(&format!("answer {n}"));
            b.status(&done(), n as f64 + 0.5);
        }
        let items = b.items(50.0);
        assert!(matches!(&items[0], Item::Earlier { turns: 28, .. }), "{:?}", items[0]);
        assert_eq!(items.len(), 1 + 12 * 3);
        assert_eq!(b.words(3).as_deref(), Some("answer 28"));
        b.fold_group(2);
        assert!(matches!(&b.items(50.0)[2], Item::Steps { open: true, .. }));
        b.unfold();
        assert_eq!(b.items(50.0).len(), 120);
        assert_eq!(b.words(2).as_deref(), Some("answer 0"));
    }

    #[test]
    fn a_talk_with_the_orb_is_in_no_chat() {
        let mut b = book("aside");
        b.user("typed", false, vec![], 0.0);
        b.status(&done(), 0.1);
        let chat = b.current();
        b.aside("spoken", true, 1.0);
        b.status(&work("Reading"), 1.1);
        b.saying("The answer");
        b.status(&done(), 2.0);
        assert!(b.is_aside() && b.current() == chat);
        assert_eq!((b.items(3.0).len(), b.rows("").len()), (1, 1), "the window shows only what was typed");
        assert!(b.here(), "typing goes back to the chat");
        b.user("typed again", false, vec![], 4.0);
        assert_eq!(b.items(4.0).len(), 2);
        // Words for work that was typed do not become a message of the chat.
        b.status(&work("Writing"), 4.1);
        b.aside("faster", true, 4.2);
        assert!(!b.is_aside());
        assert!(!b.items(5.0).iter().any(|i| matches!(i, Item::User { text, .. } if text == "faster")));
    }

    #[test]
    fn work_that_begins_before_the_sentence_is_over_is_in_no_chat_either() {
        let mut b = book("early");
        b.status(&work("Opening gmail"), 0.1);
        b.aside("open gmail and write a mail", true, 0.9);
        b.saying("Who should it go to?");
        b.status(&done(), 2.0);
        assert!(b.is_aside() && b.rows("").is_empty() && b.is_new());
        assert_eq!(std::fs::read_dir(&b.folder).map_or(0, |d| d.count()), 0, "nothing is written down");
        // The same after something was typed.
        assert!(b.here() || b.is_new());
        b.user("typed", false, vec![], 3.0);
        b.status(&work("Reading"), 3.1);
        b.status(&done(), 4.0);
        let before = b.items(5.0).len();
        b.status(&work("Opening gmail"), 6.0);
        b.aside("open gmail", true, 6.5);
        b.status(&done(), 7.0);
        assert!(b.is_aside());
        assert_eq!(b.items(8.0).len(), before);
    }

    #[test]
    fn work_goes_on_while_the_user_reads_another_chat() {
        let mut b = book("two");
        b.user("first", false, vec![], 0.0);
        b.status(&done(), 0.1);
        let first = b.current();
        b.fresh();
        b.user("second", false, vec![], 1.0);
        b.status(&work("Reading"), 1.1);
        assert!(!b.show(first), "the work stays where it is");
        assert_eq!(b.current(), first);
        b.saying("The answer to the second");
        b.status(&done(), 2.0);
        assert_eq!(b.items(3.0).len(), 1, "nothing is written into the chat on screen");
        let second = b.rows("").into_iter().find(|r| r.id != first).unwrap();
        assert_eq!(second.light, Light::Ready);
        assert!(b.here());
    }

    #[test]
    fn deleting_keeps_a_way_back() {
        let mut b = book("bin");
        b.user("hello", false, vec![], 0.0);
        let id = b.current();
        b.delete(id);
        assert!(b.rows("").is_empty() && b.is_new());
        assert!(b.folder.join("deleted").join(format!("{id}.json")).exists());
    }

    #[test]
    fn work_in_folders_has_its_own_list() {
        let mut b = Book::at(std::env::temp_dir().join(format!("glider-places-{}", std::process::id())));
        for (place, text) in [("C:\\work\\shop", "fix the till"), ("", "what is for lunch"), ("C:\\work\\motor", "draw the shaft"), ("c:\\work\\shop", "add a tax line")] {
            b.fresh();
            if !place.is_empty() {
                b.work_in(place);
            }
            b.user(text, false, Vec::new(), 0.0);
        }
        assert_eq!(b.side(false).len(), 1);
        assert_eq!(b.side(true).len(), 3);
        assert_eq!(b.projects().iter().map(|p| p.chats).sum::<usize>(), 3);
        assert_eq!(b.projects().len(), 2, "small and large letters are the same folder");
        b.work_in("D:\\else");
        assert_eq!(b.place(), "c:\\work\\shop", "a chat never moves");
        let _ = std::fs::remove_dir_all(&b.folder);
    }
}
