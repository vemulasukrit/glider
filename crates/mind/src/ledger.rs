//! What every model call took (MIND.md, chapter 7). One file for each month.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use glider_core::Usage;
use serde::{Deserialize, Serialize};

use crate::ladder::Dial;
use crate::when;

/// Whether the provider still had the start of the conversation, and why not.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cache {
    Kept,
    NewThread,
    NewLane,
    TooLongAgo,
    /// A bug in Glider.
    StartChanged,
    NotTold,
}

/// What is known about a call besides its usage.
#[derive(Clone, Copy, Debug, Default)]
pub struct Circumstances {
    /// The first call of its conversation.
    pub first: bool,
    /// The conversation before it had another model or effort.
    pub new_lane: bool,
    pub idle_s: f64,
    /// How long this provider keeps the cache.
    pub cache_s: f64,
}

impl Cache {
    /// `StartChanged` only if nothing else explains it, because Status shows it as a bug.
    pub fn of(used: &Usage, c: &Circumstances) -> Cache {
        match (c.first, used.cache_read, used.cache_write) {
            // The fixed part can be cached from an earlier conversation, and that is as good as kept.
            (_, 1.., _) => Cache::Kept,
            (true, ..) if c.new_lane => Cache::NewLane,
            (true, ..) => Cache::NewThread,
            // Some doors tell nothing, and very short texts are never cached.
            (false, 0, 0) => Cache::NotTold,
            _ if c.idle_s > c.cache_s => Cache::TooLongAgo,
            _ => Cache::StartChanged,
        }
    }
}

/// What a call was for. All but `Work` and `Helper` count as the mind's own share.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum What {
    Work,
    Plan,
    Note,
    Look,
    Helper,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Row {
    /// `when::stamp`
    pub at: String,
    pub task: u64,
    pub part: u32,
    pub what: What,
    pub thread: u64,
    pub door: String,
    pub model: String,
    pub effort: Dial,
    pub used: Usage,
    pub ms: u32,
    pub cache: Cache,
}

/// What happened without a call, in the same file, so that the numbers of a day survive a restart.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "event")]
enum Event {
    /// A request was answered by code alone.
    WithoutModel { at: String },
    Confirmed { at: String, task: u64 },
    PartOver { at: String, kind: String, calls: u32 },
}

impl Event {
    fn at(&self) -> &str {
        match self {
            Event::WithoutModel { at } | Event::Confirmed { at, .. } | Event::PartOver { at, .. } => at,
        }
    }
}

/// What a service says about its own limits. Nothing in here is estimated.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Meter {
    pub service: String,
    /// Used share, 0 to 1.
    pub window: Option<f32>,
    pub week: Option<f32>,
    pub resets: Option<SystemTime>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seen {
    pub meters: Vec<Meter>,
    pub today: Usage,
    pub calls: u32,
    pub without_model: u32,
    pub confirmed: u32,
    /// The usage of all tries of today, divided by the results that code confirmed.
    pub per_confirmed: Option<Usage>,
    pub helpers: Usage,
}

/// The middle of so many finished parts is a better guess than the table.
const ENOUGH: usize = 5;
/// Only the newest finished parts of a kind count, because Glider and the models change.
const NEWEST: usize = 50;

pub struct Ledger {
    /// `usage` in Glider's folder.
    folder: PathBuf,
    /// `2026-12-24`
    day: String,
    today: Vec<Row>,
    meters: Vec<Meter>,
    without_model: u32,
    confirmed: u32,
    /// Also of earlier days.
    tasks: HashMap<u64, Usage>,
    /// Calls of finished parts, by kind.
    parts: HashMap<String, Vec<u32>>,
}

impl Ledger {
    /// Reads this month and the last one. The text names a damaged file.
    pub fn open(home: &Path, now: SystemTime) -> (Ledger, Option<String>) {
        let mut ledger = Ledger {
            folder: home.join("usage"),
            day: day_of(&stamp(now)).to_string(),
            today: Vec::new(),
            meters: Vec::new(),
            without_model: 0,
            confirmed: 0,
            tasks: HashMap::new(),
            parts: HashMap::new(),
        };
        let wall = when::wall(now, when::offset(now));
        let last_month = stamp(now - Duration::from_secs(u64::from(wall.day) * 86_400));
        let months = [month_of(&last_month).to_string(), month_of(&stamp(now)).to_string()];
        let mut trouble = Vec::new();
        for month in months {
            let path = ledger.file(&month);
            match std::fs::read(&path) {
                Ok(bytes) => {
                    let bad = ledger.read(&String::from_utf8_lossy(&bytes));
                    if bad > 0 {
                        trouble.push(format!("usage\\{month}.jsonl: {bad} lines cannot be read"));
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => trouble.push(format!("usage\\{month}.jsonl cannot be read: {e}")),
            }
        }
        (ledger, (!trouble.is_empty()).then(|| trouble.join("; ")))
    }

    fn file(&self, month: &str) -> PathBuf {
        self.folder.join(format!("{month}.jsonl"))
    }

    /// Gives the number of damaged lines. A half written last line is what a crash leaves, and no damage.
    fn read(&mut self, text: &str) -> usize {
        let mut bad = 0;
        for line in text.split_inclusive('\n') {
            let is_torn = !line.ends_with('\n');
            let line = line.trim_matches(['\0', '\n', '\r', ' ']);
            if line.is_empty() {
                continue;
            }
            if let Ok(event) = serde_json::from_str::<Event>(line) {
                self.count(&event);
            } else if let Ok(row) = serde_json::from_str::<Row>(line) {
                self.take(row);
            } else if !is_torn {
                bad += 1;
            }
        }
        bad
    }

    fn take(&mut self, row: Row) {
        *self.tasks.entry(row.task).or_default() += row.used;
        if day_of(&row.at) == self.day {
            self.today.push(row);
        }
    }

    fn count(&mut self, event: &Event) {
        let is_today = day_of(event.at()) == self.day;
        match event {
            Event::WithoutModel { .. } if is_today => self.without_model += 1,
            Event::Confirmed { .. } if is_today => self.confirmed += 1,
            Event::PartOver { kind, calls, .. } => {
                let all = self.parts.entry(kind.clone()).or_default();
                all.push(*calls);
                if all.len() > NEWEST {
                    all.remove(0);
                }
            }
            _ => {}
        }
    }

    /// To be called now and then, and before the window asks: at midnight the numbers start from zero.
    pub fn new_day(&mut self, now: SystemTime) {
        self.turn_to(&stamp(now));
    }

    /// A row that is older than today never turns the day back.
    fn turn_to(&mut self, at: &str) {
        let day = day_of(at);
        if day > self.day.as_str() {
            self.day = day.to_string();
            self.today.clear();
            (self.without_model, self.confirmed) = (0, 0);
        }
    }

    /// `private` = counted, and never written.
    pub fn add(&mut self, row: Row, private: bool) -> std::io::Result<()> {
        self.turn_to(&row.at);
        let written = if private { Ok(()) } else { self.write(&row.at, &serde_json::to_string(&row)?) };
        self.take(row);
        written
    }

    fn add_event(&mut self, event: &Event, private: bool) -> std::io::Result<()> {
        self.turn_to(event.at());
        self.count(event);
        if private { Ok(()) } else { self.write(event.at(), &serde_json::to_string(event)?) }
    }

    fn write(&self, at: &str, line: &str) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.folder)?;
        let mut file = File::options().read(true).append(true).create(true).open(self.file(month_of(at)))?;
        // After a crash the last line may have no end, and the new one must not be glued to it.
        let mut last = *b"\n";
        if file.seek(SeekFrom::End(0))? > 0 {
            file.seek(SeekFrom::End(-1))?;
            file.read_exact(&mut last)?;
        }
        let start = if last == *b"\n" { "" } else { "\n" };
        file.write_all(format!("{start}{line}\n").as_bytes())
    }

    /// Replaces the last meter of the same service.
    pub fn meter(&mut self, m: Meter) {
        self.meters.retain(|old| old.service != m.service);
        self.meters.push(m);
    }

    /// A request was answered by code alone.
    pub fn without_model(&mut self, now: SystemTime, private: bool) -> std::io::Result<()> {
        self.add_event(&Event::WithoutModel { at: stamp(now) }, private)
    }

    /// A task ended and code confirmed the result.
    pub fn confirmed(&mut self, task: u64, now: SystemTime, private: bool) -> std::io::Result<()> {
        self.add_event(&Event::Confirmed { at: stamp(now), task }, private)
    }

    /// A part ended well after so many calls. `kind` = `Part::kind`; of a part with a list give the calls for
    /// one item, rounded up.
    pub fn part_over(&mut self, kind: &str, calls: u32, now: SystemTime, private: bool) -> std::io::Result<()> {
        self.add_event(&Event::PartOver { at: stamp(now), kind: kind.into(), calls }, private)
    }

    /// Everything a task has used, back to the start of last month.
    pub fn of_task(&self, task: u64) -> Usage {
        self.tasks.get(&task).copied().unwrap_or_default()
    }

    /// The calls of a task today, for `ladder::over_own_share`.
    pub fn rows_of(&self, task: u64) -> Vec<Row> {
        self.today.iter().filter(|r| r.task == task).cloned().collect()
    }

    /// The middle number of calls of finished parts of the same kind, or a value from a table by hand.
    /// None = no record and no table entry.
    pub fn usual_calls(&self, kind: &str) -> Option<u32> {
        /// Guesses, until there are enough records.
        const TABLE: [(&str, u32); 12] = [
            ("open", 3), ("save", 4), ("send", 6), ("fill", 6), ("choose", 3), ("go", 3), ("make", 10), ("delete", 4), ("find", 8), ("change", 8), ("list", 2),
            ("other", 9),
        ];
        match self.parts.get(kind).filter(|all| all.len() >= ENOUGH) {
            Some(all) => {
                let mut all = all.clone();
                all.sort_unstable();
                Some(all[all.len() / 2].max(1))
            }
            None => TABLE.iter().find(|(name, _)| *name == kind).map(|(_, calls)| *calls),
        }
    }

    pub fn seen(&self) -> Seen {
        let today = sum(self.today.iter());
        Seen {
            meters: self.meters.clone(),
            today,
            calls: u32::try_from(self.today.len()).unwrap_or(u32::MAX),
            without_model: self.without_model,
            confirmed: self.confirmed,
            per_confirmed: shared(&today, self.confirmed),
            helpers: sum(self.today.iter().filter(|r| r.what == What::Helper)),
        }
    }
}

fn stamp(now: SystemTime) -> String {
    when::stamp(now, when::offset(now))
}

/// `2026-12-24` of a stamp.
fn day_of(stamp: &str) -> &str {
    stamp.get(..10).unwrap_or(stamp)
}

/// `2026-12` of a stamp.
fn month_of(stamp: &str) -> &str {
    stamp.get(..7).filter(|m| m.bytes().all(|b| b.is_ascii_digit() || b == b'-')).unwrap_or("unknown")
}

fn sum<'a>(rows: impl Iterator<Item = &'a Row>) -> Usage {
    rows.fold(Usage::default(), |mut all, row| {
        all += row.used;
        all
    })
}

fn shared(all: &Usage, by: u32) -> Option<Usage> {
    let n = u64::from(by);
    (n > 0).then(|| Usage {
        input: all.input / n,
        cache_read: all.cache_read / n,
        cache_write: all.cache_write / n,
        output: all.output / n,
        cost: all.cost / f64::from(by),
    })
}

#[cfg(test)]
mod tests;
