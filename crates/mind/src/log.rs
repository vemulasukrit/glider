//! The log of one task: everything that happened, line by line. It only grows, and it is the truth
//! after a crash (MIND.md 4.4 and 10.2).
//!
//! The rules that matter for "never twice" sit in [`Story`], which never touches a disk, so a test can
//! cut the log at every single byte. [`Log`] adds the files around it.
//!
//! What a caller has to do: `add(planned, true)` right before a `once` or `lasting` step, and no step if
//! that fails; `add(seen)` afterwards. After a restart every step of [`Log::unclear`] is looked up first
//! and settled with one more `Seen` line: `Worked` = it did happen, `Failed` = it clearly did not.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use glider_core::{Risk, paths};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::attempt::{Attempt, Class, Need, Route, Sure, Try, Verdict};
use crate::goal::State;
use crate::memory::Source;

const FILE: &str = "log.jsonl";
/// Where a torn last line goes.
const TORN: &str = "log.cut";
const ITEMS: &str = "items.jsonl";
/// A log file that is longer than this is put aside as `log-1.jsonl`, and a new one begins.
const FULL: u64 = 8 * 1024 * 1024;
/// Lines that stay in memory. The older ones of a very long task are read from the files when needed.
const IN_MEMORY: usize = 20_000;
/// Long results that are kept. In a private task they stay in memory, so there are fewer.
const RESULTS: (u32, usize) = (2_000, 200);
/// So many steps later a new crash has nothing to do with the last one.
const FAR: u32 = 20;
/// Stands where words were deleted.
const FORGOTTEN: &str = "[forgotten]";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Words of the user.
    Said,
    /// The whole goal, as `Goal::saved` gives it.
    Plan,
    /// The step goes out now. Without a `Seen` behind it nobody knows whether it did.
    Planned,
    Seen,
    /// An effect that came later than expected.
    Late,
    /// A check was read.
    Check,
    #[default]
    Note,
    /// A memory was shown, or used.
    Shown,
    /// A thread began.
    Thread,
    /// The state of the goal changed.
    State,
    /// Glider ended without a goodbye. Written at the next start.
    Crash,
    /// Glider was closed in the normal way. Missing = it crashed.
    Bye,
}

/// One line. Only `n`, `at`, `kind` and `sum` are always there. Every text goes through
/// `private::clean` before it is written.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    pub n: u64,
    /// `when::stamp`
    pub at: String,
    pub kind: Kind,
    #[serde(skip_serializing_if = "is_zero")]
    pub part: u32,
    #[serde(skip_serializing_if = "is_zero_long")]
    pub step: u64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub aim: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub route: Option<Route>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub class: Option<Class>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub way: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub app: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verdict: Option<Verdict>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub need: Option<Need>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sure: Option<Sure>,
    /// The `place` print, as hexadecimal numbers. `form` is never written.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub before: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub after: String,
    /// The send mark of a `once` step.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub mark: String,
    /// The user's words, the note, what code read.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// Whatever only one kind needs.
    #[serde(skip_serializing_if = "Value::is_null")]
    pub more: Value,
    #[serde(skip_serializing_if = "is_zero")]
    pub ms: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<Source>,
    /// The words were deleted because the user said "forget that".
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub gone: bool,
    /// Always the last field: it is the check sum of everything before it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub sum: String,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

fn is_zero_long(n: &u64) -> bool {
    *n == 0
}

impl Entry {
    /// `at` is a `when::stamp`.
    pub fn new(kind: Kind, at: &str, text: &str) -> Entry {
        Entry { kind, at: at.into(), text: text.into(), ..Entry::default() }
    }

    /// The step goes out now. `mark` = its send mark, or empty.
    pub fn planned(step: u64, what: &Try, mark: &str, at: &str) -> Entry {
        Entry {
            kind: Kind::Planned,
            at: at.into(),
            part: what.part,
            step,
            aim: what.aim.clone(),
            route: Some(what.route),
            class: Some(what.class),
            way: what.way.clone(),
            app: what.version.as_ref().map_or(what.app.clone(), |version| format!("{} {version}", what.app)),
            before: format!("{:x}", what.before.place),
            mark: mark.into(),
            ..Entry::default()
        }
    }

    /// What code saw after the step. The send mark is taken from the line that planned it.
    pub fn seen(a: &Attempt, at: &str) -> Entry {
        Entry {
            kind: Kind::Seen,
            verdict: Some(a.verdict),
            need: (a.need != Need::NotKnown).then(|| a.need.clone()),
            sure: matches!(a.verdict, Verdict::Failed | Verdict::NoEffect | Verdict::NothingNew).then_some(a.sure),
            after: format!("{:x}", a.after.place),
            text: a.error.clone(),
            ms: a.ms,
            from: Some(Source::Code),
            ..Entry::planned(a.step, &a.what, "", at)
        }
    }

    /// The goal has another state now.
    pub fn state(state: State, at: &str) -> Entry {
        let name = serde_json::to_value(state).ok().and_then(|v| v.as_str().map(String::from));
        Entry::new(Kind::State, at, &name.unwrap_or_default())
    }

    fn as_state(&self) -> Option<State> {
        (self.kind == Kind::State).then(|| serde_json::from_value(Value::from(self.text.as_str())).ok()).flatten()
    }
}

// ---------------------------------------------------------------- send marks

/// Names one outside effect, so that it never happens twice unseen. The text of a mail is left out on
/// purpose, because the model can change it. `what` = the receiver, or the tool with a salted number of
/// its input, as code read them. It becomes a number, so that the mark can stay in the log when the user
/// wants the name forgotten.
pub fn send_mark(goal: u64, round: u32, item: Option<u32>, risk: Risk, what: &str) -> String {
    let item = item.map_or(String::from("-"), |n| n.to_string());
    let mut print = crate::fold::Print::default();
    // Word by word, because a folded name is cut after 60 letters and a list of receivers is longer.
    for word in what.split_whitespace().map(crate::fold::name).filter(|w| !w.is_empty()) {
        print.add(&word);
    }
    format!("{goal}/{round}/{item}/{risk:?}/{:016x}", print.0).to_lowercase()
}

/// The part of a mark that names the effect itself, whatever goal, round or item it was for. A send
/// whose result is unknown counts for every goal (4.4).
pub fn effect(mark: &str) -> &str {
    mark.splitn(4, '/').nth(3).unwrap_or(mark)
}

/// What is known about a send mark.
#[derive(Clone, Debug, PartialEq)]
pub enum Sent {
    Never,
    /// It may have been sent. Look it up first.
    Unknown { step: u64 },
    Yes { step: u64, at: SystemTime },
}

#[derive(Clone, Debug, Default)]
struct Mark {
    /// Went out, and nobody knows what came of it.
    open: Option<u64>,
    yes: Option<(u64, String)>,
}

// ---------------------------------------------------------------- lines

/// A check sum over the text of the line, so that it does not depend on what this version knows.
fn sum_of(text: &str) -> String {
    let n = crate::fold::number(text);
    format!("{:08x}", (n ^ (n >> 32)) as u32)
}

/// Fills in the sum and gives the whole line without its line break.
fn write_line(e: &mut Entry) -> serde_json::Result<String> {
    e.sum.clear();
    let body = serde_json::to_string(e)?;
    e.sum = sum_of(&body);
    Ok(format!("{},\"sum\":\"{}\"}}", body.strip_suffix('}').unwrap_or(&body), e.sum))
}

/// None = damaged, or half written.
fn read_line(line: &[u8]) -> Option<Entry> {
    const START: &str = ",\"sum\":\"";
    let line = std::str::from_utf8(line).ok()?.trim_end_matches('\r');
    let (body, sum) = line.strip_suffix("\"}")?.rsplit_once(START)?;
    if sum_of(&format!("{body}}}")) != sum {
        return None;
    }
    serde_json::from_str(line).ok()
}

/// A log file, taken apart.
#[derive(Debug, Default)]
struct Lines {
    good: Vec<Entry>,
    /// Damaged lines with good ones behind them.
    bad: Vec<Range<usize>>,
    /// The end of the last good line. Everything behind it was being written when the PC went off.
    end: usize,
    /// The last good line has no line break.
    open: bool,
}

fn read_lines(bytes: &[u8]) -> Lines {
    let mut out = Lines::default();
    let mut bad = Vec::new();
    let mut from = 0;
    while from < bytes.len() {
        let end = bytes[from..].iter().position(|b| *b == b'\n').map(|n| from + n);
        let to = end.unwrap_or(bytes.len());
        match read_line(&bytes[from..to]) {
            Some(entry) => {
                out.good.push(entry);
                out.bad.append(&mut bad);
                out.open = end.is_none();
                out.end = end.map_or(to, |end| end + 1);
            }
            None if bytes[from..to].iter().all(u8::is_ascii_whitespace) => {}
            None => bad.push(from..to),
        }
        from = to + 1;
    }
    out
}

// ---------------------------------------------------------------- what the lines mean

/// What follows from all lines so far. It can be told line by line, so the log may be of any length.
#[derive(Clone, Debug, Default)]
struct Story {
    newest: Vec<Entry>,
    /// Older lines were let go.
    trimmed: bool,
    last_n: u64,
    last_step: u64,
    /// The task is over, or Glider said goodbye.
    ended: bool,
    /// Asleep, paused or waiting: a power cut says nothing about a step.
    idle: bool,
    /// Steps of which nobody knows what came of them.
    unclear: BTreeMap<u64, Entry>,
    marks: HashMap<String, Mark>,
    /// The newest step that went out since the program started, and what makes it "the same step".
    last_out: Option<(u64, u64)>,
    since_crash: u32,
    crash: Option<Crash>,
}

#[derive(Clone, Copy, Debug)]
struct Crash {
    step: u64,
    same: u64,
    times: u32,
    /// It ended the last run.
    fresh: bool,
}

impl Story {
    fn take(&mut self, e: Entry) {
        self.last_n = self.last_n.max(e.n);
        self.last_step = self.last_step.max(e.step);
        self.ended = e.kind == Kind::Bye || e.as_state().is_some_and(State::is_over);
        match e.kind {
            Kind::Planned => self.goes_out(&e),
            Kind::Seen | Kind::Late => self.settle(&e),
            Kind::State => self.idle = e.as_state().is_some_and(|s| s != State::Running),
            Kind::Crash => self.crashed(),
            Kind::Bye => {
                self.last_out = None;
                if let Some(crash) = &mut self.crash {
                    crash.fresh = false;
                }
            }
            _ => {}
        }
        self.newest.push(e);
        if self.newest.len() >= IN_MEMORY {
            self.newest.drain(..IN_MEMORY / 2);
            self.trimmed = true;
        }
    }

    fn goes_out(&mut self, e: &Entry) {
        self.since_crash += 1;
        let mut same = crate::fold::Print::default();
        same.add(&e.way).add(&e.app).add_number(u64::from(e.part));
        self.last_out = Some((e.step, same.0));
        if !e.mark.is_empty() {
            self.marks.entry(e.mark.clone()).or_default().open = Some(e.step);
        }
        self.unclear.insert(e.step, e.clone());
    }

    /// A step was seen. In doubt it stays unclear: a question to the user is cheaper than a second mail.
    fn settle(&mut self, e: &Entry) {
        let Some(verdict) = e.verdict else { return };
        let planned = self.unclear.remove(&e.step);
        let class = e.class.or(planned.as_ref().and_then(|p| p.class));
        let mark = if e.mark.is_empty() { planned.as_ref().map(|p| p.mark.clone()).unwrap_or_default() } else { e.mark.clone() };
        let sends = !mark.is_empty();
        let unclear = match verdict {
            // For a plain step the next look at the screen is enough (1.7, rule 3).
            Verdict::Unknown | Verdict::BrokenOff => sends || matches!(class, Some(Class::Once | Class::Lasting)),
            Verdict::NoEffect | Verdict::NothingNew | Verdict::Elsewhere | Verdict::OffBy | Verdict::AlreadyTrue => sends,
            Verdict::Worked | Verdict::Changed | Verdict::Failed | Verdict::Refused => false,
        };
        if unclear {
            self.unclear.insert(e.step, planned.unwrap_or_else(|| e.clone()));
        }
        if !sends {
            return;
        }
        let known = self.marks.entry(mark).or_default();
        known.open = unclear.then_some(e.step);
        if matches!(verdict, Verdict::Worked | Verdict::Changed) {
            known.yes = Some((e.step, e.at.clone()));
        }
    }

    fn crashed(&mut self) {
        let old = self.crash.take();
        // Asleep, or nothing went out since the start: then it was no step that brought Glider down.
        let Some((step, same)) = self.last_out.take().filter(|_| !self.idle) else {
            self.crash = old.map(|c| Crash { fresh: false, ..c });
            return;
        };
        let again = old.filter(|c| c.same == same && self.since_crash <= FAR);
        self.crash = Some(Crash { step, same, times: again.map_or(1, |c| c.times + 1), fresh: true });
        self.since_crash = 0;
    }

    fn sent(&self, mark: &str) -> Sent {
        let Some(known) = self.marks.get(mark) else { return Sent::Never };
        match (known.open, &known.yes) {
            (Some(step), _) => Sent::Unknown { step },
            (None, Some((step, at))) => Sent::Yes { step: *step, at: crate::when::read_stamp(at).unwrap_or(SystemTime::UNIX_EPOCH) },
            (None, None) => Sent::Never,
        }
    }
}

// ---------------------------------------------------------------- one file that only grows

/// A file of lines. A line that could not be written whole is taken back, so it never spoils the next one.
struct Tail {
    path: PathBuf,
    file: File,
    len: u64,
    dirty: bool,
    /// The file does not end with a line break.
    open: bool,
}

impl Tail {
    fn open(path: PathBuf) -> std::io::Result<Tail> {
        let mut options = File::options();
        options.read(true).write(true).create(true).truncate(false);
        // Others may read. Two writers would destroy each other's lines.
        std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, 0x1 | 0x4);
        let mut file = options.open(&path)?;
        let len = file.seek(SeekFrom::End(0))?;
        let mut open = false;
        if len > 0 {
            let mut last = [0];
            file.seek(SeekFrom::Start(len - 1))?;
            file.read_exact(&mut last)?;
            open = last != *b"\n";
        }
        Ok(Tail { path, file, len, dirty: false, open })
    }

    fn cut_to(&mut self, len: u64) -> std::io::Result<()> {
        self.file.set_len(len)?;
        self.file.seek(SeekFrom::Start(len))?;
        self.len = len;
        Ok(())
    }

    /// `now` = on disk before this returns.
    fn add(&mut self, line: &str, now: bool) -> std::io::Result<()> {
        let text = format!("{}{line}\n", if self.open { "\n" } else { "" });
        let written = self.file.write_all(text.as_bytes()).and_then(|()| if now { self.file.sync_data() } else { Ok(()) });
        if let Err(e) = written {
            // Half a line may stand there. If it cannot be taken back, the next line starts on a new one.
            self.open = self.cut_to(self.len).is_err() || self.open;
            return Err(e);
        }
        self.len += text.len() as u64;
        self.open = false;
        self.dirty = !now;
        Ok(())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        if self.dirty {
            self.file.sync_data()?;
            self.dirty = false;
        }
        Ok(())
    }
}

// ---------------------------------------------------------------- the log

/// The open log of one task.
pub struct Log {
    /// None = a private task: everything stays in memory.
    folder: Option<PathBuf>,
    /// None = private, or opened only to look.
    file: Option<Tail>,
    items: Option<Tail>,
    story: Story,
    /// Lines that cannot be read any more.
    damaged: usize,
    /// The number of the newest kept result.
    results: u32,
    /// The kept results of a private task.
    held: VecDeque<(u32, String)>,
    /// A file longer than this is put aside.
    full: u64,
}

impl Log {
    /// Opens or makes `log.jsonl` in the folder of a task. A torn last line moves to `log.cut`. If the last
    /// run ended without a goodbye, that is written down, see [`Log::crashed_at`].
    pub fn open(folder: &Path) -> std::io::Result<Log> {
        std::fs::create_dir_all(folder)?;
        let mut log = Log::look(folder)?;
        log.start_writing(folder)?;
        let last = log.story.newest.last().map(|e| (e.kind, e.at.clone()));
        if let Some((kind, at)) = last
            && !log.story.ended
            && kind != Kind::Crash
        {
            // The time of the last line: that is when Glider was last seen alive.
            log.add(Entry::new(Kind::Crash, &at, ""), false)?;
        }
        Ok(log)
    }

    /// Reads the log of a task without changing or continuing it.
    pub fn look(folder: &Path) -> std::io::Result<Log> {
        let mut log = Log { folder: Some(folder.to_path_buf()), results: newest_result(folder), ..Log::private() };
        for path in log_files(folder) {
            let lines = read_lines(&std::fs::read(path)?);
            log.damaged += lines.bad.len();
            lines.good.into_iter().for_each(|e| log.story.take(e));
        }
        Ok(log)
    }

    /// Keeps everything in memory and writes no file.
    pub fn private() -> Log {
        Log { folder: None, file: None, items: None, story: Story::default(), damaged: 0, results: 0, held: VecDeque::new(), full: FULL }
    }

    fn start_writing(&mut self, folder: &Path) -> std::io::Result<()> {
        let path = folder.join(FILE);
        let bytes = if path.exists() { std::fs::read(&path)? } else { Vec::new() };
        let lines = read_lines(&bytes);
        let mut file = Tail::open(path)?;
        if lines.end < bytes.len() {
            // First the copy, then the cut: a crash between the two loses nothing.
            let mut torn = File::options().append(true).create(true).open(folder.join(TORN))?;
            torn.write_all(&bytes[lines.end..])?;
            torn.write_all(b"\n")?;
            torn.sync_data()?;
            file.cut_to(lines.end as u64)?;
        }
        file.open = lines.open;
        self.file = Some(file);
        self.items = Some(Tail::open(folder.join(ITEMS))?);
        Ok(())
    }

    pub fn folder(&self) -> Option<&Path> {
        self.folder.as_deref()
    }

    /// For the list of troubles the user can see. None = every line could be read.
    pub fn trouble(&self) -> Option<String> {
        let folder = self.folder.as_deref()?;
        (self.damaged > 0).then(|| format!("{}: {} damaged lines were left out", folder.join(FILE).display(), self.damaged))
    }

    /// Adds a line and gives its number. `n` and `sum` are filled in here. `now` = on disk before this returns;
    /// with an error the step must not run.
    pub fn add(&mut self, mut e: Entry, now: bool) -> std::io::Result<u64> {
        clean(&mut e);
        e.n = self.story.last_n + 1;
        let line = write_line(&mut e)?;
        if self.folder.is_some() {
            self.put_aside();
            let file = self.file.as_mut().ok_or_else(|| std::io::Error::other("this log was opened only to be read"))?;
            file.add(&line, now)?;
        }
        let n = e.n;
        self.story.take(e);
        Ok(n)
    }

    /// Starts a new file when this one is full. If that does not work now, the old one goes on.
    fn put_aside(&mut self) {
        let Some(folder) = &self.folder else { return };
        if self.file.as_ref().is_none_or(|f| f.len < self.full) {
            return;
        }
        let Some(mut old) = self.file.take() else { return };
        let path = old.path.clone();
        let safe = old.flush().is_ok();
        drop(old);
        if safe {
            let n = (1..).find(|n| !folder.join(format!("log-{n}.jsonl")).exists()).unwrap_or(1);
            let _ = std::fs::rename(&path, folder.join(format!("log-{n}.jsonl")));
        }
        self.file = Tail::open(path).ok();
    }

    /// Adds a line of `Items::set` to `items.jsonl`.
    pub fn add_item(&mut self, line: &str) -> std::io::Result<()> {
        self.items.as_mut().map_or(Ok(()), |file| file.add(&crate::private::clean(line), false))
    }

    /// The lists as they stand on disk. Empty for a private task: there `Task::items` is all there is.
    pub fn read_items(&self) -> crate::goal::Items {
        let text = self.folder.as_ref().and_then(|f| std::fs::read(f.join(ITEMS)).ok()).unwrap_or_default();
        crate::goal::Items::read(&String::from_utf8_lossy(&text))
    }

    /// Called every 200 ms and at the end.
    pub fn flush(&mut self) -> std::io::Result<()> {
        let log = self.file.as_mut().map_or(Ok(()), Tail::flush);
        self.items.as_mut().map_or(Ok(()), Tail::flush).and(log)
    }

    /// The newest lines, up to 20,000: all of them for any normal task. [`Log::each`] reads the rest too.
    pub fn entries(&self) -> &[Entry] {
        &self.story.newest
    }

    /// Every line from the first one on, also those that are only on disk.
    pub fn each(&self, f: &mut dyn FnMut(&Entry)) -> std::io::Result<()> {
        match &self.folder {
            Some(folder) if self.story.trimmed => {
                for path in log_files(folder) {
                    read_lines(&std::fs::read(path)?).good.iter().for_each(&mut *f);
                }
            }
            _ => self.story.newest.iter().for_each(f),
        }
        Ok(())
    }

    /// The highest number a step ever had. New steps go on from here, also after a restart.
    pub fn last_step(&self) -> u64 {
        self.story.last_step
    }

    /// Steps that were planned and never seen, and sends, commands and other lasting steps whose verdict
    /// leaves open whether they happened. Oldest first.
    pub fn unclear(&self) -> Vec<&Entry> {
        self.story.unclear.values().collect()
    }

    pub fn sent(&self, mark: &str) -> Sent {
        self.story.sent(mark)
    }

    /// Whether this very effect went out for any goal, round or item, and nobody knows what came of it.
    pub fn is_effect_open(&self, mark: &str) -> bool {
        let wanted = effect(mark);
        self.story.marks.iter().any(|(old, known)| known.open.is_some() && effect(old) == wanted)
    }

    /// At which step the last run ended without a goodbye, and how often in a row that happened there (4.5, 6).
    /// Two or more: do not go on by yourself. None = the last run ended well, or no step was the reason.
    pub fn crashed_at(&self) -> Option<(u64, u32)> {
        self.story.crash.filter(|c| c.fresh).map(|c| (c.step, c.times))
    }

    /// The newest lines that hold all these words, newest first.
    pub fn find(&self, words: &str, most: usize) -> Vec<&Entry> {
        let words: Vec<String> = words.to_lowercase().split_whitespace().map(String::from).collect();
        let holds = |e: &&Entry| {
            let text = [&e.text, &e.way, &e.aim, &e.app].map(|t| t.to_lowercase()).join(" ");
            !words.is_empty() && words.iter().all(|w| text.contains(w))
        };
        self.story.newest.iter().rev().filter(holds).take(most).collect()
    }

    /// Takes these words out of every line, also in the older files, the lists, the kept results and
    /// `goal.md`. Number, kind, state and send mark stay. Gives how many lines of the log were changed.
    /// This is the only case in which the log is written again.
    pub fn forget(&mut self, words: &[String]) -> std::io::Result<u32> {
        self.held.retain(|(_, text)| without(text, words).is_none());
        let Some(folder) = self.folder.clone() else {
            let mut changed = 0;
            for e in &mut self.story.newest {
                changed += u32::from(forget_in(e, words));
            }
            self.story.unclear.values_mut().for_each(|e| _ = forget_in(e, words));
            return Ok(changed);
        };
        let writes = self.file.is_some();
        self.flush()?;
        // Windows does not replace a file that is open.
        (self.file, self.items) = (None, None);
        let done = forget_in_folder(&folder, words);
        let fresh = Log::look(&folder)?;
        (self.story, self.damaged) = (fresh.story, fresh.damaged);
        if writes {
            self.start_writing(&folder)?;
        }
        done
    }

    /// Keeps the whole text of a long result as `out\o7.txt` and gives its name, `o7`.
    pub fn keep(&mut self, text: &str) -> std::io::Result<String> {
        let n = self.results + 1;
        match &self.folder {
            Some(folder) => {
                paths::save(&result_path(folder, n), crate::private::clean(text).as_bytes())?;
                if n > RESULTS.0 {
                    let _ = std::fs::remove_file(result_path(folder, n - RESULTS.0));
                }
            }
            None => {
                self.held.push_back((n, text.to_string()));
                if self.held.len() > RESULTS.1 {
                    self.held.pop_front();
                }
            }
        }
        self.results = n;
        Ok(format!("o{n}"))
    }

    /// The whole text of a kept result. None = never kept, forgotten, or too long ago. The name comes from
    /// a model, so nothing but `o` and a number is ever looked up.
    pub fn kept(&self, name: &str) -> Option<String> {
        let n: u32 = name.trim().strip_prefix('o')?.parse().ok()?;
        match &self.folder {
            Some(folder) => std::fs::read_to_string(result_path(folder, n)).ok(),
            None => self.held.iter().find(|(held, _)| *held == n).map(|(_, text)| text.clone()),
        }
    }
}

fn result_path(folder: &Path, n: u32) -> PathBuf {
    folder.join("out").join(format!("o{n}.txt"))
}

fn newest_result(folder: &Path) -> u32 {
    let files = std::fs::read_dir(folder.join("out")).into_iter().flatten().flatten();
    files.filter_map(|f| f.file_name().to_str()?.strip_prefix('o')?.strip_suffix(".txt")?.parse().ok()).max().unwrap_or(0)
}

/// The files of a log, the oldest first.
fn log_files(folder: &Path) -> Vec<PathBuf> {
    let old = (1..).map(|n| folder.join(format!("log-{n}.jsonl"))).take_while(|path| path.exists());
    old.chain(Some(folder.join(FILE)).filter(|path| path.exists())).collect()
}

// ---------------------------------------------------------------- private things and forgetting

/// Nothing private reaches a file (2.7).
fn clean(e: &mut Entry) {
    for text in [&mut e.aim, &mut e.way, &mut e.app, &mut e.text] {
        *text = crate::private::clean(text);
    }
    each_text(&mut e.more, &mut |text| *text = crate::private::clean(text));
    let Some(mut need) = e.need.as_ref().and_then(|need| serde_json::to_value(need).ok()) else { return };
    each_text(&mut need, &mut |text| *text = crate::private::clean(text));
    if let Ok(need) = serde_json::from_value(need) {
        e.need = Some(need);
    }
}

fn each_text(value: &mut Value, f: &mut dyn FnMut(&mut String)) {
    match value {
        Value::String(text) => f(text),
        Value::Array(all) => all.iter_mut().for_each(|v| each_text(v, f)),
        Value::Object(all) => all.values_mut().for_each(|v| each_text(v, f)),
        _ => {}
    }
}

/// The text without these words, or None if none of them stands in it. A word of one to three letters must
/// stand alone: whoever wants "Al" forgotten does not want to lose "also".
pub fn without(text: &str, words: &[String]) -> Option<String> {
    let mut out: Option<String> = None;
    for word in words {
        let word: Vec<char> = word.trim().chars().map(small).collect();
        if let Some(less) = without_one(out.as_deref().unwrap_or(text), &word) {
            out = Some(less);
        }
    }
    out
}

fn small(c: char) -> char {
    let mut lower = c.to_lowercase();
    // The few letters that become two when small are left as they are.
    if lower.len() == 1 { lower.next().unwrap_or(c) } else { c }
}

fn without_one(text: &str, word: &[char]) -> Option<String> {
    let first = *word.first()?;
    let letters: Vec<char> = text.chars().collect();
    let (mut out, mut at, mut found) = (String::new(), 0, false);
    while at < letters.len() {
        let end = at + word.len();
        let fits = small(letters[at]) == first && end <= letters.len() && letters[at..end].iter().zip(word).all(|(a, b)| small(*a) == *b);
        let alone = || !(at > 0 && letters[at - 1].is_alphanumeric()) && !letters.get(end).is_some_and(|c| c.is_alphanumeric());
        if fits && (word.len() > 3 || alone()) {
            out += FORGOTTEN;
            at = end;
            found = true;
        } else {
            out.push(letters[at]);
            at += 1;
        }
    }
    found.then_some(out)
}

/// True if the line held one of the words. Its own words are then gone, all of them, because the rest of a
/// sentence often says as much as the name. Only a saved goal keeps the rest, or the task would be lost.
fn forget_in(e: &mut Entry, words: &[String]) -> bool {
    let mut found = false;
    each_text(&mut e.more, &mut |text| {
        if let Some(less) = without(text, words) {
            *text = less;
            found = true;
        }
    });
    let need = e.need.as_ref().and_then(|n| serde_json::to_string(n).ok()).unwrap_or_default();
    found |= [&e.aim, &e.way, &e.app, &e.text, &need].iter().any(|text| without(text, words).is_some());
    if !found {
        return false;
    }
    if e.kind != Kind::Plan {
        e.more = Value::Null;
    }
    for text in [&mut e.aim, &mut e.way, &mut e.app, &mut e.text] {
        text.clear();
    }
    (e.need, e.gone) = (None, true);
    true
}

/// Goes through every file of a task. If the PC goes off in the middle, the rest still holds the words, and
/// doing it again finishes it.
fn forget_in_folder(folder: &Path, words: &[String]) -> std::io::Result<u32> {
    let mut changed = 0;
    for path in log_files(folder) {
        changed += forget_in_log(&path, words)?;
    }
    let items = folder.join(ITEMS);
    if let Ok(text) = std::fs::read_to_string(&items)
        && let Some(less) = crate::goal::Items::forget(&text, words)
    {
        paths::save(&items, less.as_bytes())?;
    }
    let goal = folder.join("goal.md");
    if let Some(less) = std::fs::read_to_string(&goal).ok().and_then(|text| without(&text, words)) {
        paths::save(&goal, less.as_bytes())?;
    }
    let results = std::fs::read_dir(folder.join("out")).into_iter().flatten().flatten().map(|f| f.path());
    for path in results.chain([folder.join(TORN)]) {
        let holds = std::fs::read(&path).is_ok_and(|bytes| without(&String::from_utf8_lossy(&bytes), words).is_some());
        if holds {
            std::fs::remove_file(&path)?;
        }
    }
    Ok(changed)
}

fn forget_in_log(path: &Path, words: &[String]) -> std::io::Result<u32> {
    let bytes = std::fs::read(path)?;
    let (mut out, mut changed) = (Vec::new(), 0);
    for line in bytes.split_inclusive(|b| *b == b'\n') {
        match read_line(line.strip_suffix(b"\n").unwrap_or(line)) {
            Some(mut e) => {
                if forget_in(&mut e, words) {
                    changed += 1;
                    out.extend(write_line(&mut e)?.into_bytes());
                    out.push(b'\n');
                } else {
                    out.extend(line);
                }
            }
            // Nobody can read this line, but a person could still find the name in it.
            None if without(&String::from_utf8_lossy(line), words).is_some() => changed += 1,
            None => out.extend(line),
        }
    }
    if changed > 0 {
        paths::save(path, &out)?;
    }
    Ok(changed)
}

#[cfg(test)]
mod tests;
