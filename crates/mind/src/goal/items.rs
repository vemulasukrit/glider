//! Parts that repeat over many things: one state for each thing, so that a job with 10,000 items needs as
//! little of the conversation as one with 10 (MIND.md 4.2).

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::check::{Check, Found};

/// `Said` = only the model says so.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemState {
    #[default]
    ToDo,
    Doing,
    Done,
    Said,
    Failed,
    Skipped,
}

impl ItemState {
    pub const fn is_open(self) -> bool {
        matches!(self, ItemState::ToDo | ItemState::Doing)
    }
}

/// One thing of a list: a file, a row, a person. One line of `items.jsonl`; the newest line for a number counts.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Item {
    pub part: u32,
    pub n: u32,
    pub name: String,
    pub state: ItemState,
    /// Why it failed, or what code read. Short.
    pub note: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub all: u32,
    pub done: u32,
    pub said: u32,
    pub failed: u32,
    pub skipped: u32,
}

impl Counts {
    pub const fn open(&self) -> u32 {
        self.all.saturating_sub(self.done + self.said + self.failed + self.skipped)
    }

    fn of(&mut self, state: ItemState) -> Option<&mut u32> {
        match state {
            ItemState::Done => Some(&mut self.done),
            ItemState::Said => Some(&mut self.said),
            ItemState::Failed => Some(&mut self.failed),
            ItemState::Skipped => Some(&mut self.skipped),
            ItemState::ToDo | ItemState::Doing => None,
        }
    }
}

/// The lists of all parts. Counting and finding the next one do not get slower with a longer list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Items {
    /// By part and number.
    all: BTreeMap<(u32, u32), Item>,
    open: BTreeSet<(u32, u32)>,
    counts: BTreeMap<u32, Counts>,
}

/// Most names of failed items in one sentence.
const NAMED: usize = 3;

impl Items {
    /// Reads `items.jsonl`. The newest line for a number counts, and a half written one does not.
    pub fn read(text: &str) -> Items {
        let mut items = Items::default();
        for item in text.lines().filter_map(|line| serde_json::from_str::<Item>(line).ok()) {
            items.set(item);
        }
        items
    }

    /// Changes an item or adds a new one. Gives the line for `Log::add_item`.
    pub fn set(&mut self, item: Item) -> String {
        let line = serde_json::to_string(&item).unwrap_or_default();
        let key = (item.part, item.n);
        let counts = self.counts.entry(item.part).or_default();
        if item.state.is_open() {
            self.open.insert(key);
        } else {
            self.open.remove(&key);
        }
        if let Some(n) = counts.of(item.state) {
            *n += 1;
        }
        match self.all.insert(key, item) {
            Some(old) => {
                if let Some(n) = counts.of(old.state) {
                    *n -= 1;
                }
            }
            None => counts.all += 1,
        }
        line
    }

    /// Adds names that are not on the list of this part yet. Gives the lines for `Log::add_item`.
    pub fn fill(&mut self, part: u32, names: &[String]) -> Vec<String> {
        let mut known: HashSet<String> = self.of(part).map(|i| i.name.clone()).collect();
        let mut n = self.of(part).last().map_or(0, |i| i.n);
        let mut lines = Vec::new();
        for name in names.iter().map(|name| name.trim()).filter(|name| !name.is_empty()) {
            if known.insert(name.to_string()) {
                n += 1;
                lines.push(self.set(Item { part, n, name: name.to_string(), ..Item::default() }));
            }
        }
        lines
    }

    pub fn next(&self, part: u32) -> Option<&Item> {
        self.open.range((part, 0)..=(part, u32::MAX)).next().and_then(|key| self.all.get(key))
    }

    /// In the order of their numbers.
    pub fn of(&self, part: u32) -> impl DoubleEndedIterator<Item = &Item> {
        self.all.range((part, 0)..=(part, u32::MAX)).map(|(_, item)| item)
    }

    /// The item with this name, however the model writes it.
    pub fn named(&self, part: u32, name: &str) -> Option<&Item> {
        let name = crate::fold::name(name);
        self.of(part).find(|i| crate::fold::name(&i.name) == name)
    }

    pub fn counts(&self, part: u32) -> Counts {
        self.counts.get(&part).copied().unwrap_or_default()
    }

    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    /// Whether the list of one part is finished.
    pub fn part_done(&self, part: u32) -> Found {
        let failed = self.of(part).filter(|i| i.state == ItemState::Failed);
        verdict(self.counts(part), self.next(part), failed)
    }

    /// Whether all lists are finished. An open item of a part that is not in `parts` any more counts too, unless
    /// one of the parts that are left has the same name on its list.
    pub fn are_done(&self, parts: &[u32]) -> Found {
        let mut all = Counts::default();
        let (mut next, mut failed) = (None, Vec::new());
        for part in parts {
            let c = self.counts(*part);
            all = Counts { all: all.all + c.all, done: all.done + c.done, said: all.said + c.said, failed: all.failed + c.failed, skipped: all.skipped + c.skipped };
            next = next.or_else(|| self.next(*part));
            if c.failed > 0 {
                failed.extend(self.of(*part).filter(|i| i.state == ItemState::Failed));
            }
        }
        let gone: Vec<u32> = self.counts.keys().copied().filter(|part| !parts.contains(part)).collect();
        if !gone.is_empty() {
            let kept: HashSet<&str> = parts.iter().flat_map(|part| self.of(*part)).map(|i| i.name.as_str()).collect();
            for item in gone.iter().flat_map(|part| self.of(*part)).filter(|i| !kept.contains(i.name.as_str())) {
                all.all += 1;
                if let Some(n) = all.of(item.state) {
                    *n += 1;
                }
                if item.state.is_open() {
                    next = next.or(Some(item));
                }
                if item.state == ItemState::Failed {
                    failed.push(item);
                }
            }
        }
        verdict(all, next, failed.into_iter())
    }

    /// The text of `items.jsonl` without these words. States stay. None = none of them stands there.
    pub fn forget(text: &str, words: &[String]) -> Option<String> {
        crate::log::without(text, words)?;
        let mut out = String::new();
        for line in text.lines() {
            let Ok(mut item) = serde_json::from_str::<Item>(line) else { continue };
            for text in [&mut item.name, &mut item.note] {
                if let Some(less) = crate::log::without(text, words) {
                    *text = less;
                }
            }
            out += &serde_json::to_string(&item).unwrap_or_default();
            out.push('\n');
        }
        Some(out)
    }
}

fn verdict<'a>(c: Counts, next: Option<&Item>, failed: impl Iterator<Item = &'a Item>) -> Found {
    if c.all == 0 {
        return Found::No("there is no list yet, send it with use task {\"items\":[...]}".into());
    }
    if let Some(next) = next {
        return Found::No(format!("{} of {} are open, next: {}", c.open(), c.all, crate::words::quoted(&next.name)));
    }
    if c.failed > 0 {
        let names: Vec<String> = failed.take(NAMED).map(|i| crate::words::quoted(&i.name)).collect();
        return Found::No(format!("{} of {} failed: {}", c.failed, c.all, names.join(", ")));
    }
    if c.said > 0 {
        return Found::CannotTell(format!("{} of {} items", c.said, c.all));
    }
    Found::Yes(format!("{} of {} done", c.done, c.all))
}

/// The check of one item: `{item}` stands for its name.
pub(super) fn check_of(each: &str, name: &str) -> Result<Check, String> {
    each.replace("{item}", &name.replace('\\', "\\\\").replace('"', "\\\"")).parse()
}

/// Where the items of a part come from. Code makes the list where it can, so the model cannot forget one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum List {
    Names(Vec<String>),
    /// `folder D:\Invoices like *.pdf`
    Files { folder: PathBuf, like: String },
    /// `rows of D:\people.csv`: the first cell of each row, without the head line. If those are not all
    /// different, the whole row.
    Rows(PathBuf),
}

impl List {
    /// Reads the text form of a plan.
    pub fn read(text: &str) -> Result<List, String> {
        let text = text.trim();
        let lower = text.to_ascii_lowercase();
        let path = |text: &str| PathBuf::from(text.trim().trim_matches('"'));
        if lower.starts_with("folder ") {
            let rest = &text[7..];
            let at = rest.to_ascii_lowercase().rfind(" like ");
            let (folder, like) = at.map_or((rest, "*"), |at| (&rest[..at], &rest[at + 6..]));
            let like = like.trim().trim_matches('"').to_string();
            return Ok(List::Files { folder: path(folder), like: if like.is_empty() { "*".into() } else { like } });
        }
        for start in ["rows of ", "rows in ", "lines of ", "lines in "] {
            if lower.starts_with(start) {
                return Ok(List::Rows(path(&text[start.len()..])));
            }
        }
        Err(format!("the list {} cannot be read, write: folder D:\\Invoices like *.pdf, or send the names: [\"a\",\"b\"]", crate::words::quoted(text)))
    }

    /// The names, read from the disk. An error says what to do instead. May take a while in a big folder.
    pub fn names(&self) -> Result<Vec<String>, String> {
        match self {
            List::Names(names) => Ok(names.clone()),
            List::Files { folder, like } => files(folder, like),
            List::Rows(file) => rows(file),
        }
    }
}

fn files(folder: &Path, like: &str) -> Result<Vec<String>, String> {
    let all = std::fs::read_dir(folder).map_err(|e| format!("{} cannot be read: {e}", folder.display()))?;
    let mut names: Vec<String> = all
        .flatten()
        .filter(|f| f.file_type().is_ok_and(|t| !t.is_dir()))
        .filter_map(|f| f.file_name().into_string().ok())
        .filter(|name| is_like(&name.to_lowercase(), &like.to_lowercase()))
        .collect();
    // With one fixed ending the name alone is enough, and `{item}.pdf` works in a check.
    let end = like.rsplit_once('.').map(|(_, end)| end).filter(|end| !end.is_empty() && !end.contains(['*', '?']));
    if let Some(end) = end {
        names.iter_mut().for_each(|name| name.truncate(name.len().saturating_sub(end.len() + 1)));
    }
    names.sort_by_key(|name| name.to_lowercase());
    if names.is_empty() { Err(format!("no file in {} is like {like}", folder.display())) } else { Ok(names) }
}

/// `*` = any letters, `?` = one letter.
fn is_like(name: &str, like: &str) -> bool {
    let (name, like): (Vec<char>, Vec<char>) = (name.chars().collect(), like.chars().collect());
    let (mut n, mut l) = (0, 0);
    // Where the last star stood, and up to where it has eaten the name.
    let mut star = None;
    while n < name.len() {
        match like.get(l) {
            Some('*') => {
                star = Some((l, n));
                l += 1;
            }
            Some(c) if *c == '?' || *c == name[n] => (n, l) = (n + 1, l + 1),
            _ => {
                let Some((at, eaten)) = star else { return false };
                star = Some((at, eaten + 1));
                (n, l) = (eaten + 1, at + 1);
            }
        }
    }
    like[l..].iter().all(|c| *c == '*')
}

fn rows(file: &Path) -> Result<Vec<String>, String> {
    let end = file.extension().and_then(|e| e.to_str()).unwrap_or_default().to_lowercase();
    if !matches!(end.as_str(), "csv" | "tsv" | "txt" | "md") {
        return Err(format!("the rows of {} cannot be listed here, send the names with use task {{\"items\":[...]}}", file.display()));
    }
    let bytes = std::fs::read(file).map_err(|e| format!("{} cannot be read: {e}", file.display()))?;
    let text = String::from_utf8_lossy(&bytes);
    let lines = text.trim_start_matches('\u{feff}').lines().map(str::trim).filter(|line| !line.is_empty());
    let is_table = matches!(end.as_str(), "csv" | "tsv");
    let lines: Vec<&str> = lines.skip(usize::from(is_table)).collect();
    let cells: Vec<String> = lines.iter().map(|line| first_cell(line)).collect();
    let all_different = cells.iter().collect::<HashSet<_>>().len() == cells.len() && cells.iter().all(|cell| !cell.is_empty());
    let names = if is_table && all_different { cells } else { lines.into_iter().map(String::from).collect() };
    if names.is_empty() { Err(format!("{} has no rows", file.display())) } else { Ok(names) }
}

fn first_cell(line: &str) -> String {
    let Some(rest) = line.strip_prefix('"') else {
        return line.split([',', ';', '\t']).next().unwrap_or_default().trim().to_string();
    };
    // Inside quotes a doubled quote is one quote.
    let mut out = String::new();
    let mut letters = rest.chars().peekable();
    while let Some(c) = letters.next() {
        if c != '"' {
            out.push(c);
        } else if letters.next_if_eq(&'"').is_some() {
            out.push('"');
        } else {
            break;
        }
    }
    out.trim().to_string()
}
