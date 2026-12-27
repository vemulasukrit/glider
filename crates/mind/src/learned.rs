//! `learned.md`: dead ends of other days and how fast programs react, written only by code from what it
//! measured (MIND.md 1.9 and 2.2). A person may delete anything in it, and then it is gone.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::attempt::{Ban, By, Need, Scope, Sure};
use crate::cards::{Card, CardFile, Text};
use crate::find::{Doc, DocKind, mentions};
use crate::private::clean;
use crate::tuning::cut;
use crate::when;

const TOP: &str = "# What Glider measured itself. You can delete anything here.\n";
/// Most dead ends. The ones that were not met for the longest time go first.
const MOST: usize = 2_000;
/// Reaction times kept for each program, and how many it takes until they mean something.
const TIMES: usize = 40;
const ENOUGH: usize = 5;
/// Most letters of one value. Long enough for every path that Windows allows by default.
const VALUE: usize = 260;

#[derive(Debug)]
pub struct Learned {
    file: CardFile,
    /// The file as it was when we last read or wrote it, to see what a person deleted since then.
    base: Text,
    dirty: bool,
    highest: u32,
}

impl Learned {
    pub fn open(home: &Path) -> std::io::Result<Learned> {
        let file = CardFile::open(&home.join("learned.md"), TOP)?;
        let mut out = Learned { base: file.text.clone(), file, dirty: false, highest: 0 };
        out.highest = out.file.text.cards.iter().filter_map(|c| number(&c.id)).max().unwrap_or(0);
        Ok(out)
    }

    /// Cards that code cannot read. They stay in the file.
    pub fn trouble(&self) -> Vec<String> {
        let unread = self.file.text.cards.iter().filter(|c| c.id.starts_with("d-") && read_ban(c).is_none()).map(|c| format!("[{}] {}", c.id, c.head));
        self.file.text.broken.iter().map(|b| cut(b, 60)).chain(unread).collect()
    }

    pub fn set_aside(&self) -> Vec<PathBuf> {
        self.file.set_aside()
    }

    pub fn bans(&self) -> Vec<Ban> {
        self.file.text.cards.iter().filter_map(read_ban).collect()
    }

    /// Writes new or changed bans down, or takes one out whose `seen` is 0: it was wrong, or a win has
    /// proven that the way is open. Only scopes that live longer than a task are kept.
    pub fn learn(&mut self, bans: &[Ban], log: &str) {
        // Two tasks at once may give the same number to different bans, so the content decides.
        let numbered = self.file.text.cards.iter().filter(|c| number(&c.id).is_some());
        let mut ids: HashMap<String, String> = numbered.map(|c| (content(c), c.id.clone())).collect();
        for ban in bans.iter().filter(|b| b.scope != Scope::Moment) {
            let is = content(&write_ban("", ban, ""));
            let id = ids.get(&is).cloned();
            let id = match (id, ban.seen) {
                (Some(id), 0) => {
                    ids.remove(&is);
                    self.file.text.remove(&id);
                    self.dirty = true;
                    continue;
                }
                (None, 0) => continue,
                (Some(id), _) => id,
                (None, _) => {
                    self.highest += 1;
                    format!("d-{}", self.highest)
                }
            };
            self.file.text.put(write_ban(&id, ban, log));
            ids.insert(is, id);
            self.dirty = true;
        }
        self.keep_to_limit();
    }

    fn keep_to_limit(&mut self) {
        let mut all: Vec<(SystemTime, String)> = self.file.text.cards.iter().filter_map(read_ban).map(|b| (b.last, b.card)).collect();
        if all.len() <= MOST {
            return;
        }
        all.sort();
        let gone = all.len() - MOST;
        let gone: std::collections::HashSet<String> = all.into_iter().take(gone).map(|(_, id)| id).collect();
        self.file.text.cards.retain(|c| !gone.contains(&c.id));
    }

    /// The time within which 95 of 100 effects came. None until there are enough of them.
    pub fn usual_ms(&self, app: &str) -> Option<u32> {
        let mut times = self.times(app);
        times.sort_unstable();
        let at = (times.len() * 95).div_ceil(100).checked_sub(1)?;
        (times.len() >= ENOUGH).then(|| times[at])
    }

    pub fn reacted(&mut self, app: &str, ms: u32) {
        let mut times = self.times(app);
        times.push(ms);
        let old = times.len().saturating_sub(TIMES);
        let text = times[old..].iter().map(u32::to_string).collect::<Vec<_>>().join(" ");
        self.file.text.put(Card::new(time_id(app), "how fast it reacts").with("ms", text));
        self.dirty = true;
    }

    fn times(&self, app: &str) -> Vec<u32> {
        let line = self.file.text.card(&time_id(app)).and_then(|c| c.get("ms")).unwrap_or_default();
        line.split_whitespace().filter_map(|n| n.parse().ok()).collect()
    }

    pub fn docs(&self) -> Vec<Doc> {
        let texts = |c: &Card, names: &[&str]| names.iter().filter_map(|n| c.get(n)).collect::<Vec<_>>().join(", ");
        let ban = |c: &Card| {
            let ban = read_ban(c)?;
            Some(Doc {
                id: c.id.clone(),
                kind: DocKind::DeadEnd,
                key: ban.object.clone(),
                place: c.head.clone(),
                aim: ban.aim.clone().unwrap_or_default(),
                rest: texts(c, &["way", "because"]),
                at: ban.last,
                checked: ban.sure == Sure::Proven,
            })
        };
        self.file.text.cards.iter().filter_map(ban).collect()
    }

    /// (id, text) of every dead end, for the Memory page.
    pub fn rows(&self) -> Vec<(String, String)> {
        let line = |c: &Card| {
            let because = c.get("because").unwrap_or("nothing happened");
            let what = c.get("aim").or(c.get("on")).unwrap_or(&c.head);
            format!("{what}: {because}")
        };
        self.file.text.cards.iter().filter(|c| c.id.starts_with("d-")).map(|c| (c.id.clone(), line(c))).collect()
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let found = self.file.text.remove(id).is_some();
        self.dirty |= found;
        found
    }

    /// Takes out every card that holds one of these words.
    pub fn forget(&mut self, words: &[String]) {
        let holds = |text: &str| words.iter().any(|w| mentions(text, w));
        let before = self.file.text.cards.len() + self.file.text.broken.len();
        self.file.text.cards.retain(|c| !holds(&c.id) && !holds(&c.whole()));
        self.file.text.broken.retain(|b| !holds(b));
        self.file.text.top = crate::find::without(&self.file.text.top, words);
        self.dirty |= before != self.file.text.cards.len() + self.file.text.broken.len();
    }

    /// Takes over what a person changed in the file. Nothing needs to be asked: a deleted card only opens a
    /// way, and a new one closes nothing before a check in code agrees.
    pub fn reread(&mut self) -> std::io::Result<()> {
        if !self.file.is_changed() {
            return Ok(());
        }
        let disk = self.file.read_disk()?.unwrap_or_default();
        let ours = std::mem::take(&mut self.file.text);
        let mut out = disk.clone();
        // What we took out since then must not come back.
        out.cards.retain(|c| self.base.card(&c.id).is_none() || ours.card(&c.id).is_some());
        for card in ours.cards {
            let (was, is) = (self.base.card(&card.id), disk.card(&card.id));
            let is_new_from_us = was != Some(&card);
            let deleted_there = was.is_some() && is.is_none();
            let changed_there = was != is;
            if is_new_from_us && !deleted_there && !changed_there {
                out.put(card);
            }
        }
        self.dirty |= !out.says_the_same(&disk);
        self.highest = self.highest.max(out.cards.iter().filter_map(|c| number(&c.id)).max().unwrap_or(0));
        self.file.text = out;
        self.base = disk;
        Ok(())
    }

    pub fn save(&mut self) -> std::io::Result<()> {
        self.reread()?;
        if self.dirty {
            self.file.save()?;
            self.base = self.file.text.clone();
            self.dirty = false;
        }
        Ok(())
    }
}

fn number(id: &str) -> Option<u32> {
    id.strip_prefix("d-")?.parse().ok()
}

fn time_id(app: &str) -> String {
    let name: String = crate::fold::name(app).chars().filter(|c| !matches!(c, '[' | ']')).take(40).collect();
    format!("t-{name}")
}

// ---------------------------------------------------------------- a dead end as a card

/// One line, without anything private, not endless.
fn value(text: &str) -> String {
    let flat = text.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    clean(&flat).chars().take(VALUE).collect()
}

/// What a dead end is about, as it stands on its card.
fn content(card: &Card) -> String {
    ["aim", "way", "on", "missing"].map(|name| card.get(name).unwrap_or_default().trim()).join("\n")
}

/// The word that serde has for a value of a small list, `program` or `moment`.
fn word<T: Serialize>(of: T) -> String {
    serde_json::to_value(of).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default()
}

fn read_word<T: DeserializeOwned>(text: &str) -> Option<T> {
    serde_json::from_value(serde_json::Value::String(text.trim().to_lowercase())).ok()
}

fn write_ban(id: &str, ban: &Ban, log: &str) -> Card {
    let head = match &ban.need {
        Need::Offers { app, .. } => value(app),
        _ => String::new(),
    };
    let sure = match ban.sure {
        Sure::Proven => "code checked it".to_string(),
        Sure::Seen(n) => format!("seen {n}"),
        Sure::Guess => "a guess".into(),
    };
    let offset = when::offset(ban.last);
    let last = format!("{}, {}", when::day(ban.last, offset), when::clock(ban.last, offset));
    let mut card = Card::new(id, head);
    if let Some(aim) = &ban.aim {
        card = card.with("aim", value(aim));
    }
    if let Some(route) = ban.route {
        card = card.with("way", word(route));
    }
    if !ban.object.trim().is_empty() {
        card = card.with("on", value(&ban.object));
    }
    card = card.with("missing", write_need(&ban.need)).with("because", value(&crate::cause::says(&ban.need))).with("sure", sure).with("holds", word(ban.scope));
    card = card.with("seen", format!("{} times, worked {} times, opened {} times", ban.seen, ban.wins, ban.lifted)).with("last", last);
    if log.is_empty() { card } else { card.with("log", value(log)) }
}

/// Lines that are missing or were damaged by hand get careful values: such a ban closes nothing.
fn read_ban(card: &Card) -> Option<Ban> {
    number(&card.id)?;
    let need = card.get("missing").map_or(Need::NotKnown, read_need);
    let numbers = |name: &str| -> Vec<u32> {
        let line = card.get(name).unwrap_or_default();
        line.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok()).collect()
    };
    let sure = match card.get("sure").unwrap_or_default() {
        "code checked it" => Sure::Proven,
        text if text.starts_with("seen") => Sure::Seen(numbers("sure").first().copied().unwrap_or(1)),
        _ => Sure::Guess,
    };
    let counts = numbers("seen");
    let count = |n: usize, other: u32| counts.get(n).copied().unwrap_or(other);
    let (aim, object) = (card.get("aim").map(str::to_string), card.get("on").unwrap_or_default().to_string());
    // Without anything it could be about, it would be about everything.
    if need == Need::NotKnown && aim.is_none() && object.is_empty() {
        return None;
    }
    Some(Ban {
        card: card.id.clone(),
        aim,
        route: card.get("way").and_then(read_word),
        object,
        need,
        sure,
        scope: card.get("holds").and_then(read_word).filter(|s| *s != Scope::Moment).unwrap_or(Scope::Thing),
        lifted: count(2, 0).min(255) as u8,
        seen: count(0, 1),
        wins: count(1, 0),
        last: card.get("last").and_then(read_last).unwrap_or(UNIX_EPOCH),
    })
}

/// `9 Dec 2026, 10:14`
fn read_last(text: &str) -> Option<SystemTime> {
    let (day, clock) = text.split_once(',').unwrap_or((text, "0:00"));
    let day = when::read_day(day, when::offset(SystemTime::now()))?;
    let (hour, minute) = clock.trim().split_once(':')?;
    let seconds = hour.parse::<u64>().ok()? * 3_600 + minute.parse::<u64>().ok()? * 60;
    day.checked_add(Duration::from_secs(seconds.min(86_399)))
}

/// Every need with one value begins with its own words.
type Make = fn(String) -> Need;
const NEEDS: [(&str, Make); 12] = [
    ("network to ", Need::Network),
    ("free file ", |s| Need::Free(PathBuf::from(s))),
    ("there ", Need::There),
    ("enabled ", Need::Enabled),
    ("in front ", Need::Front),
    ("filled ", Need::Filled),
    ("signed in to ", Need::SignedIn),
    ("space on ", Need::Space),
    ("program ", Need::Program),
    ("yes of the user to ", Need::Yes),
    ("limit of ", Need::Limit),
    ("right of Glider to ", |what| Need::Right { what, by: By::Glider }),
];
const RIGHT: &str = "right of this account to ";

fn write_need(need: &Need) -> String {
    let (start, text) = match need {
        Need::Time => return "time".into(),
        Need::Wording => return "wording".into(),
        Need::NotKnown => return "not known".into(),
        Need::Network(s) => (0, s.clone()),
        Need::Free(path) => (1, path.to_string_lossy().into_owned()),
        Need::There(s) => (2, s.clone()),
        Need::Enabled(s) => (3, s.clone()),
        Need::Front(s) => (4, s.clone()),
        Need::Filled(s) => (5, s.clone()),
        Need::SignedIn(s) => (6, s.clone()),
        Need::Space(s) => (7, s.clone()),
        Need::Program(s) => (8, s.clone()),
        Need::Yes(s) => (9, s.clone()),
        Need::Limit(s) => (10, s.clone()),
        Need::Right { what, by: By::Glider } => (11, what.clone()),
        Need::Right { what, by: By::Account } => return format!("{RIGHT}{}", value(what)),
        Need::Offers { app, what } => return format!("{} should offer {}", value(app), value(what)),
    };
    format!("{}{}", NEEDS[start].0, value(&text))
}

fn read_need(text: &str) -> Need {
    let text = text.trim();
    match text {
        "time" => return Need::Time,
        "wording" => return Need::Wording,
        _ => {}
    }
    if let Some(what) = text.strip_prefix(RIGHT) {
        return Need::Right { what: what.into(), by: By::Account };
    }
    // An empty value lost its space at the end of the line.
    let named = |start: &str| text.strip_prefix(start).or_else(|| (text == start.trim_end()).then_some(""));
    if let Some(need) = NEEDS.iter().find_map(|(start, make)| named(start).map(|rest| make(rest.to_string()))) {
        return need;
    }
    match text.split_once(" should offer ") {
        Some((app, what)) => Need::Offers { app: app.into(), what: what.into() },
        None => Need::NotKnown,
    }
}

/// Only for the tests of the whole memory: every need once.
#[cfg(test)]
pub fn every_need() -> std::collections::BTreeMap<&'static str, Need> {
    let s = |text: &str| text.to_string();
    std::collections::BTreeMap::from([
        ("time", Need::Time),
        ("network", Need::Network(s("example.com"))),
        ("no network", Need::Network(s(""))),
        ("free", Need::Free(PathBuf::from("D:\\a b\\c.xlsx"))),
        ("there", Need::There(s("button \"Save\""))),
        ("enabled", Need::Enabled(s("button \"OK\""))),
        ("front", Need::Front(s("Save As"))),
        ("filled", Need::Filled(s("edit \"date\""))),
        ("signed in", Need::SignedIn(s("example.com"))),
        ("right", Need::Right { what: s("C:\\Program Files"), by: By::Account }),
        ("right of Glider", Need::Right { what: s("D:\\Safe"), by: By::Glider }),
        ("space", Need::Space(s("d:"))),
        ("program", Need::Program(s("FreeCAD"))),
        ("offers", Need::Offers { app: s("excel 16.0"), what: s("export --to-pdf") }),
        ("yes", Need::Yes(s("sending"))),
        ("limit", Need::Limit(s("claude"))),
        ("wording", Need::Wording),
        ("not known", Need::NotKnown),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attempt::Route;
    use crate::cards::test_folder;

    fn ban(object: &str, need: Need) -> Ban {
        // Whole minutes, as on the card.
        let last = UNIX_EPOCH + Duration::from_secs(1_798_086_600);
        Ban { card: String::new(), aim: Some("file \"D:\\a.pdf\" exists".into()), route: Some(Route::Control), object: object.into(), need, sure: Sure::Proven, scope: Scope::Thing, lifted: 1, seen: 2, wins: 0, last }
    }

    #[test]
    fn every_dead_end_comes_back_the_same_on_another_day() {
        let home = test_folder("learned-round");
        let mut learned = Learned::open(&home).unwrap();
        let mut all: Vec<Ban> = every_need().into_values().map(|need| ban("button \"save\"", need)).collect();
        all.push(Ban { aim: None, route: None, sure: Sure::Seen(3), scope: Scope::Always, wins: 4, ..ban("x", Need::Program("KiCad".into())) });
        learned.learn(&all, "tasks/a/log.jsonl#5");
        learned.save().unwrap();
        let back = Learned::open(&home).unwrap();
        assert_eq!(back.trouble(), [""; 0]);
        for (n, mut wanted) in all.into_iter().enumerate() {
            wanted.card = format!("d-{}", n + 1);
            assert_eq!(back.bans()[n], wanted);
        }
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn the_same_dead_end_has_one_card_and_a_win_takes_it_away() {
        let home = test_folder("learned-same");
        let mut learned = Learned::open(&home).unwrap();
        let wall = ban("report.pdf", Need::Right { what: "C:\\Program Files".into(), by: By::Account });
        learned.learn(std::slice::from_ref(&wall), "");
        learned.learn(&[Ban { card: "d-77".into(), seen: 5, ..wall.clone() }, Ban { scope: Scope::Moment, ..ban("y", Need::Time) }], "");
        assert_eq!(learned.bans().iter().map(|b| (b.card.as_str(), b.seen)).collect::<Vec<_>>(), [("d-1", 5)]);
        learned.learn(&[Ban { seen: 0, ..wall }], "");
        assert!(learned.bans().is_empty());
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn a_person_can_delete_and_break_things() {
        let home = test_folder("learned-hand");
        let path = home.join("learned.md");
        let mut learned = Learned::open(&home).unwrap();
        learned.learn(&[ban("a", Need::Time), ban("b", Need::Time), ban("c", Need::Time)], "");
        learned.save().unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let without_b = text.replace("[d-2]", "[x").replace("missing: time", "missing: my patience").replace("sure: code checked it", "sure: very");
        std::fs::write(&path, without_b + "\n\n[d-9]\naim: mine\nmissing: program Word\n").unwrap();
        // Meanwhile code learns something new.
        learned.learn(&[ban("d", Need::Time)], "");
        learned.save().unwrap();
        let back = Learned::open(&home).unwrap();
        let seen: Vec<(String, Need, Sure)> = back.bans().into_iter().map(|b| (b.object, b.need, b.sure)).collect();
        let word = Need::Program("Word".into());
        assert_eq!(seen, [("a".into(), Need::NotKnown, Sure::Guess), ("c".into(), Need::NotKnown, Sure::Guess), (String::new(), word, Sure::Guess), ("d".into(), Need::Time, Sure::Proven)]);
        assert_eq!(back.trouble().len(), 1, "the broken card is shown and kept");
        learned.learn(&[ban("e", Need::Time)], "");
        assert_eq!(learned.bans().last().map(|b| b.card.clone()).as_deref(), Some("d-10"), "a number of a card is not given twice");
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn programs_get_their_own_patience() {
        let home = test_folder("learned-times");
        let mut learned = Learned::open(&home).unwrap();
        for ms in [100, 200, 300, 400] {
            learned.reacted("Excel", ms);
        }
        assert_eq!(learned.usual_ms("excel"), None, "four are no rule");
        for ms in 1..=100 {
            learned.reacted("Excel", ms * 10);
        }
        learned.save().unwrap();
        let back = Learned::open(&home).unwrap();
        assert_eq!((back.usual_ms("excel"), back.usual_ms("word")), (Some(980), None), "38 of the last 40");
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn old_dead_ends_go_when_there_are_too_many() {
        let home = test_folder("learned-many");
        let mut learned = Learned::open(&home).unwrap();
        let many: Vec<Ban> = (0..30).map(|n| Ban { last: UNIX_EPOCH + Duration::from_secs(1_798_086_600 - 60 * n), ..ban(&format!("o{n}"), Need::Time) }).collect();
        learned.learn(&many, "");
        // The limit itself, without writing two thousand cards in a slow build.
        assert_eq!(learned.bans().len(), 30);
        for n in 0..MOST {
            learned.file.text.cards.push(write_ban(&format!("d-{}", n + 100), &Ban { last: UNIX_EPOCH + Duration::from_secs(1_798_086_600 + 60), ..ban("new", Need::Time) }, ""));
        }
        learned.keep_to_limit();
        assert_eq!(learned.bans().len(), MOST);
        assert!(learned.bans().iter().all(|b| b.object == "new"), "the oldest go first");
        std::fs::remove_dir_all(&home).unwrap();
    }
}
