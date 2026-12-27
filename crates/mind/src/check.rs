//! The small language for "done" (MIND.md 4.3): reading, writing and evaluating a check.

use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

use glider_brain::lines::{Cond, Line, On, State, Where, read_line};
use glider_core::{Item, Kind, Scene};
use glider_experts::judge;
use serde_json::{Value, json};

use crate::attempt::{By, Need};
use crate::cause::{drive_of, folder_of};
use crate::fold;
use crate::state;
use crate::tuning::cut;

#[derive(Clone, Debug, PartialEq)]
pub enum Check {
    FileExists(PathBuf),
    /// Changed, or newer than the start of the task.
    FileChanged(PathBuf),
    FileHas(PathBuf, String),
    /// At least so many bytes.
    FileAtLeast(PathBuf, u64),
    /// At least so many files. More than asked for is not wrong.
    FolderHas { folder: PathBuf, like: String, n: u32 },
    Rows { file: PathBuf, n: u32 },
    RowHas { file: PathBuf, text: String },
    ItemsDone,
    Screen(Cond),
    /// `want` is what `experts::judge` compares with.
    Measure { file: PathBuf, want: Value },
    /// Only commands that `tools::risk` calls harmless.
    Command { line: String, says: String },
    UserSays,
    All(Vec<Check>),
}

// ---------------------------------------------------------------- reading

const FILE: &str = "write: file \"D:\\a.pdf\" exists, changed, has \"text\", or is at least 10 kB";
const FOLDER: &str = "write: folder \"D:\\out\" has 12 files like \"*.pdf\"";
const ROWS: &str = "write: rows in \"D:\\all.csv\" = 389";
const ROW: &str = "write: row \"text\" is in \"D:\\all.csv\"";
const COMMAND: &str = "write: command \"git status\" says \"nothing to commit\"";
const MEASURE: &str = "write: measure \"D:\\part.stl\" [{\"size\":[60,60,6],\"tol\":0.1}]";

impl FromStr for Check {
    type Err = String;

    /// The error says in one line how it should be written.
    fn from_str(text: &str) -> Result<Check, String> {
        let text = text.split(char::is_control).collect::<Vec<_>>().join(" ");
        let text = text.trim().trim_end_matches('.');
        let pieces = pieces(text);
        if pieces.len() > 1 {
            return pieces.iter().map(|p| one(p)).collect::<Result<Vec<_>, _>>().map(Check::All);
        }
        one(text)
    }
}

/// The parts between " and ", but not inside quotes.
fn pieces(text: &str) -> Vec<&str> {
    let (mut out, mut from, mut quoted) = (Vec::new(), 0, false);
    // People write this one as a sentence, and it means a single check.
    let text_low = text.to_ascii_lowercase();
    for (at, c) in text.char_indices() {
        match c {
            '"' => quoted = !quoted || (is_escaped(&text[..at]) && !closes_a_path(&text[at..])),
            ' ' if !quoted && at >= from && text_low[at..].starts_with(" and ") && !text_low[at..].starts_with(" and is newer") => {
                out.push(text[from..at].trim());
                from = at + 5;
            }
            _ => {}
        }
    }
    out.push(text[from.min(text.len())..].trim());
    out
}

/// Two backslashes are one backslash, and leave the quote behind them alone.
fn is_escaped(before: &str) -> bool {
    before.chars().rev().take_while(|c| *c == '\\').count() % 2 == 1
}

/// A quote behind a backslash ends a path like "D:\", if a word of the language or nothing follows.
fn closes_a_path(rest: &str) -> bool {
    let rest = &rest[1..];
    rest.is_empty() || [" exists", " changed", " has ", " is ", " = "].iter().any(|w| rest.starts_with(w))
}

fn one(text: &str) -> Result<Check, String> {
    match text.to_lowercase().as_str() {
        "all items done" => return Ok(Check::ItemsDone),
        "user says yes" => return Ok(Check::UserSays),
        _ => {}
    }
    let (word, rest) = text.split_once(' ').unwrap_or((text, ""));
    let rest = rest.trim();
    match word.to_lowercase().as_str() {
        "file" => file(rest),
        "folder" => folder(rest),
        "rows" => rows(rest),
        "row" => row(rest),
        "measure" => measure(rest),
        "command" => command(rest),
        "screen" => screen(rest),
        _ => Err(format!("this check cannot be read: {}. {FILE}", cut(text, 60))),
    }
}

/// A file name in quotes, or up to one of the words that may follow. Gives the rest behind it.
fn path<'a>(text: &'a str, before: &[&str]) -> Option<(PathBuf, &'a str)> {
    let (name, rest) = match text.strip_prefix(['"', '“']) {
        // No file name holds a quote, so the next one is the end, also behind a backslash.
        Some(text) => text.split_once(['"', '”'])?,
        None => {
            let low = text.to_ascii_lowercase();
            let end = before.iter().filter_map(|w| low.rfind(w)).min().unwrap_or(text.len());
            text.split_at(end)
        }
    };
    let name = name.trim();
    // Models often write every backslash twice. A folder in the network really begins with two.
    let mut clean = name.replace("\\\\", "\\");
    if name.starts_with("\\\\") && !clean.starts_with("\\\\") {
        clean.insert(0, '\\');
    }
    // A quote inside a name means that the text was cut at the wrong place.
    (!name.is_empty() && !name.contains(['"', '“', '”'])).then(|| (PathBuf::from(clean), rest.trim()))
}

/// A text in quotes, where `\"` and `\\` mean a quote and a backslash. Gives the rest behind it.
fn quoted(text: &str) -> Option<(String, &str)> {
    let text = text.trim_start().strip_prefix(['"', '“'])?;
    let mut out = String::new();
    let mut letters = text.char_indices().peekable();
    while let Some((at, c)) = letters.next() {
        match c {
            '\\' if letters.peek().is_some_and(|(_, next)| matches!(next, '"' | '\\')) => out.extend(letters.next().map(|(_, c)| c)),
            '"' | '”' => return Some((out, text[at + c.len_utf8()..].trim())),
            c => out.push(c),
        }
    }
    None
}

fn write_quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

fn write_path(path: &std::path::Path) -> String {
    let text = path.to_string_lossy();
    // "D:\" would read like an open quote.
    format!("\"{}\"", text.strip_suffix('\\').map_or_else(|| text.to_string(), |t| format!("{t}/")))
}

fn some_text(text: &str, example: &str) -> Result<String, String> {
    match quoted(text) {
        Some((text, "")) if !text.trim().is_empty() => Ok(text),
        _ => Err(example.into()),
    }
}

fn file(text: &str) -> Result<Check, String> {
    let (file, rest) = path(text, &[" exists", " changed", " has ", " is at least "]).ok_or(FILE)?;
    let low = rest.to_lowercase();
    match low.as_str() {
        "exists" => return Ok(Check::FileExists(file)),
        "changed" | "is changed" | "has changed" => return Ok(Check::FileChanged(file)),
        _ if low.starts_with("exists and is newer") || low.starts_with("is newer than the start") => return Ok(Check::FileChanged(file)),
        _ => {}
    }
    if let Some(size) = low.strip_prefix("is at least ") {
        return bytes(size).map(|n| Check::FileAtLeast(file, n)).ok_or_else(|| FILE.into());
    }
    match low.strip_prefix("has ") {
        Some(_) => some_text(&rest[4..], FILE).map(|text| Check::FileHas(file, text)),
        None => Err(FILE.into()),
    }
}

/// `10 kB`, `2 MB`, `1.5mb`, `300 bytes`
fn bytes(text: &str) -> Option<u64> {
    let text = text.trim();
    let end = text.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(text.len());
    let number: f64 = text[..end].parse().ok()?;
    let unit = match text[end..].trim() {
        "" | "b" | "byte" | "bytes" => 1.0,
        "kb" | "k" => 1024.0,
        "mb" | "m" => 1_048_576.0,
        "gb" | "g" => 1_073_741_824.0,
        _ => return None,
    };
    Some((number * unit).round() as u64)
}

fn folder(text: &str) -> Result<Check, String> {
    let (folder, rest) = path(text, &[" has "]).ok_or(FOLDER)?;
    let rest = rest.strip_prefix("has ").ok_or(FOLDER)?.trim();
    let rest = rest.strip_prefix("at least ").unwrap_or(rest);
    let (n, rest) = rest.split_once(' ').ok_or(FOLDER)?;
    let n = n.parse().map_err(|_| FOLDER)?;
    let rest = rest.trim().strip_prefix("file").ok_or(FOLDER)?.trim_start_matches('s').trim();
    let like = match rest.strip_prefix("like ") {
        Some(like) => quoted(like).map_or_else(|| like.trim().to_string(), |(like, _)| like),
        None if rest.is_empty() => "*".into(),
        None => return Err(FOLDER.into()),
    };
    Ok(Check::FolderHas { folder, like, n })
}

fn rows(text: &str) -> Result<Check, String> {
    let text = text.strip_prefix("in ").ok_or(ROWS)?.trim();
    let (file, rest) = path(text, &[" ="]).ok_or(ROWS)?;
    let n = rest.strip_prefix('=').and_then(|n| n.trim().parse().ok()).ok_or(ROWS)?;
    Ok(Check::Rows { file, n })
}

fn row(text: &str) -> Result<Check, String> {
    let (text, rest) = quoted(text).filter(|(t, _)| !t.trim().is_empty()).ok_or(ROW)?;
    let rest = rest.strip_prefix("is in ").or_else(|| rest.strip_prefix("in ")).ok_or(ROW)?;
    let (file, _) = path(rest.trim(), &[]).ok_or(ROW)?;
    Ok(Check::RowHas { file, text })
}

fn command(text: &str) -> Result<Check, String> {
    let (line, rest) = quoted(text).filter(|(l, _)| !l.trim().is_empty()).ok_or(COMMAND)?;
    let says = some_text(rest.strip_prefix("says ").ok_or(COMMAND)?, COMMAND)?;
    // Refused here and not only when it is read, so that the model can write another check at once.
    if glider_tools::risk::command(&line).is_some() {
        return Err("a check may only run a command that changes nothing".into());
    }
    Ok(Check::Command { line, says })
}

fn screen(text: &str) -> Result<Check, String> {
    // The brain reads conditions only as part of a line.
    match read_line(&format!("expect {text}")) {
        Ok(Line::Expect { cond }) if proves_nothing(&cond) => Err("this comes true by itself and proves nothing, write for example: screen text \"Saved\"".into()),
        Ok(Line::Expect { cond }) => Ok(Check::Screen(cond)),
        Ok(_) => Err("write a condition, for example: screen text \"Saved\"".into()),
        Err(e) => Err(e.why),
    }
}

/// `measure F [{"size":[60,60,6]}]`, or in words: `measure F volume 1200 +- 5`.
fn measure(text: &str) -> Result<Check, String> {
    let (file, rest) = match text.strip_prefix('"') {
        Some(_) => path(text, &[]).ok_or(MEASURE)?,
        None => text.split_once(' ').map(|(f, rest)| (PathBuf::from(f), rest.trim())).ok_or(MEASURE)?,
    };
    let want = if rest.starts_with(['[', '{']) { serde_json::from_str(rest).map_err(|_| MEASURE)? } else { in_words(rest).ok_or(MEASURE)? };
    match judge::Want::read(&want) {
        Ok(wants) if !wants.is_empty() => Ok(Check::Measure { file, want }),
        Ok(_) => Err(MEASURE.into()),
        Err(why) => Err(why),
    }
}

/// `size 60x60x6 mm +- 0.1`
fn in_words(text: &str) -> Option<Value> {
    let low = text.to_lowercase().replace("+/-", "±").replace("+-", "±");
    let (wanted, tolerance) = low.split_once('±').unwrap_or((&low, ""));
    let (name, number) = wanted.trim().split_once(' ')?;
    let plain = |t: &str| t.trim().trim_end_matches(|c: char| c.is_alphabetic() || c.is_whitespace() || matches!(c, '²' | '³')).to_string();
    let numbers: Vec<f64> = plain(number).split(['x', '×', '*']).map(|n| n.trim().parse()).collect::<Result<_, _>>().ok()?;
    let mut want = match (name, numbers.as_slice()) {
        ("size", all) => json!({"size": all}),
        ("bodies" | "through_holes" | "outlines", [n]) => json!({name: *n as u64}),
        (name, [n]) => json!({name: n}),
        _ => return None,
    };
    if !tolerance.trim().is_empty() {
        want["tol"] = json!(plain(tolerance).parse::<f64>().ok()?);
    }
    Some(json!([want]))
}

// ---------------------------------------------------------------- writing

impl fmt::Display for Check {
    /// The same text that `from_str` reads.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Check::FileExists(file) => write!(f, "file {} exists", write_path(file)),
            Check::FileChanged(file) => write!(f, "file {} changed", write_path(file)),
            Check::FileHas(file, text) => write!(f, "file {} has {}", write_path(file), write_quoted(text)),
            Check::FileAtLeast(file, n) if n % 1024 == 0 && *n > 0 => write!(f, "file {} is at least {} kB", write_path(file), n / 1024),
            Check::FileAtLeast(file, n) => write!(f, "file {} is at least {n} bytes", write_path(file)),
            Check::FolderHas { folder, like, n } => write!(f, "folder {} has {n} files like {}", write_path(folder), write_quoted(like)),
            Check::Rows { file, n } => write!(f, "rows in {} = {n}", write_path(file)),
            Check::RowHas { file, text } => write!(f, "row {} is in {}", write_quoted(text), write_path(file)),
            Check::ItemsDone => f.write_str("all items done"),
            Check::Screen(cond) => write!(f, "screen {cond}"),
            Check::Measure { file, want } => write!(f, "measure {} {want}", write_path(file)),
            Check::Command { line, says } => write!(f, "command {} says {}", write_quoted(line), write_quoted(says)),
            Check::UserSays => f.write_str("user says yes"),
            Check::All(all) => {
                for (n, one) in all.iter().enumerate() {
                    write!(f, "{}{one}", if n > 0 { " and " } else { "" })?;
                }
                Ok(())
            }
        }
    }
}

// ---------------------------------------------------------------- what code read

#[derive(Clone, Debug, PartialEq)]
pub enum Found {
    /// The text says what code read.
    Yes(String),
    No(String),
    CannotTell(String),
}

impl Found {
    pub fn is_yes(&self) -> bool {
        matches!(self, Found::Yes(_))
    }
    pub fn text(&self) -> &str {
        match self {
            Found::Yes(t) | Found::No(t) | Found::CannotTell(t) => t,
        }
    }
    pub(crate) fn of(is: bool, read: impl Into<String>) -> Found {
        if is { Found::Yes(read.into()) } else { Found::No(read.into()) }
    }

    /// Several checks as one: a single "no" decides, then a single "cannot tell".
    pub(crate) fn all(found: Vec<Found>) -> Found {
        let first = |pick: fn(&Found) -> bool| found.iter().find(|f| pick(f)).cloned();
        first(|f| matches!(f, Found::No(_)))
            .or_else(|| first(|f| matches!(f, Found::CannotTell(_))))
            .unwrap_or_else(|| Found::Yes(found.iter().map(Found::text).collect::<Vec<_>>().join("; ")))
    }
}

impl Check {
    /// What must be there before this check can ever become true, for the look before the first step (1.10).
    pub fn needs(&self) -> Vec<Need> {
        let write = |file: &PathBuf| {
            let file = fold::path(&file.to_string_lossy());
            let drive = drive_of(&file);
            let mut out = vec![Need::Right { what: file, by: By::Account }];
            if !drive.is_empty() {
                out.push(Need::Space(drive));
            }
            out
        };
        match self {
            Check::FileExists(f) | Check::FileChanged(f) | Check::FileHas(f, _) | Check::FileAtLeast(f, _) => write(f),
            Check::FolderHas { folder, .. } => write(&folder.join("x")).into_iter().map(|n| into_folder(n, folder)).collect(),
            Check::Rows { file, .. } | Check::RowHas { file, .. } | Check::Measure { file, .. } => write(file),
            Check::Command { line, .. } => fold::commands(line).into_iter().map(|s| Need::Program(s.program)).collect(),
            Check::All(all) => all.iter().flat_map(Check::needs).collect(),
            Check::ItemsDone | Check::Screen(_) | Check::UserSays => Vec::new(),
        }
    }

    /// True if both can never hold together: the goal contradicts itself.
    pub fn contradicts(&self, other: &Check) -> bool {
        let same = |a: &PathBuf, b: &PathBuf| fold::path(&a.to_string_lossy()) == fold::path(&b.to_string_lossy());
        match (self, other) {
            (Check::All(all), one) | (one, Check::All(all)) => all.iter().any(|c| c.contradicts(one)),
            (Check::Rows { file: a, n }, Check::Rows { file: b, n: m }) => n != m && same(a, b),
            (Check::Measure { file: a, want: x }, Check::Measure { file: b, want: y }) => same(a, b) && wants_differ(x, y),
            (Check::Screen(a), Check::Screen(b)) => conds_differ(a, b),
            _ => false,
        }
    }

    /// True if this check, made of several, can never become true.
    pub fn contradicts_itself(&self) -> bool {
        let Check::All(all) = self else { return false };
        all.iter().enumerate().any(|(n, a)| all[n + 1..].iter().any(|b| a.contradicts(b)))
    }
}

fn into_folder(need: Need, folder: &std::path::Path) -> Need {
    match need {
        Need::Right { by, .. } => Need::Right { what: fold::path(&folder.to_string_lossy()), by },
        other => other,
    }
}

/// Two numbers for the same thing of one part. Only things of which a part has exactly one.
fn wants_differ(a: &Value, b: &Value) -> bool {
    const ONLY_ONE: [&str; 7] = ["size", "volume", "area", "watertight", "bodies", "through_holes", "min_wall"];
    fn list(v: &Value) -> Vec<&Value> {
        v.as_array().map_or_else(|| vec![v], |all| all.iter().collect())
    }
    let tolerance = |v: &Value| v["tol"].as_f64().unwrap_or(0.05);
    let differ = |x: &Value, y: &Value, room: f64| match (x, y) {
        (Value::Array(x), Value::Array(y)) => x.iter().zip(y).any(|(x, y)| far(x, y, room)),
        _ => far(x, y, room),
    };
    list(a).iter().any(|x| {
        list(b).iter().any(|y| ONLY_ONE.iter().any(|name| !x[*name].is_null() && !y[*name].is_null() && differ(&x[*name], &y[*name], tolerance(x) + tolerance(y))))
    })
}

fn far(a: &Value, b: &Value, room: f64) -> bool {
    match (a.as_f64(), b.as_f64()) {
        (Some(a), Some(b)) => (a - b).abs() > room,
        _ => a != b,
    }
}

fn conds_differ(a: &Cond, b: &Cond) -> bool {
    match (a, b) {
        (Cond::Value(x, a), Cond::Value(y, b)) => x == y && !same_value(a, b),
        (Cond::State(x, a), Cond::State(y, b)) => {
            let never = [(State::On, State::Off), (State::Open, State::Closed), (State::Gone, State::There), (State::Gone, State::On), (State::Gone, State::Enabled), (State::Gone, State::Open)];
            x == y && (never.contains(&(*a, *b)) || never.contains(&(*b, *a)))
        }
        _ => false,
    }
}

// ---------------------------------------------------------------- the screen

/// "3" is the same value as "3.00", and "Priya " the same as "priya".
pub(crate) fn same_value(is: &str, want: &str) -> bool {
    fold::name(is) == fold::name(want) || matches!((number_of(is), number_of(want)), (Some((a, x)), Some((b, y))) if (a - b).abs() < 1e-9 && (x == y || x.is_empty() || y.is_empty()))
}

/// `12.5 mm` as number and unit. Dates and times are no numbers.
pub(crate) fn number_of(text: &str) -> Option<(f64, String)> {
    let text = text.trim().replace(',', "");
    let end = text.char_indices().find(|(at, c)| !(c.is_ascii_digit() || *c == '.' || (*at == 0 && matches!(c, '-' | '+')))).map_or(text.len(), |(at, _)| at);
    let unit = text[end..].trim().to_lowercase();
    if unit.starts_with([':', '/', '-']) {
        return None;
    }
    text[..end].parse().ok().filter(|n: &f64| n.is_finite()).map(|n| (n, unit))
}

/// The control that a condition is about. Several that fit equally well are nobody's.
pub(crate) fn meant<'a>(on: &On, scene: &'a Scene) -> Result<Option<&'a Item>, ()> {
    match on {
        On::Row(id) => Ok(scene.item(*id)),
        On::Name { name, kind, nth } => {
            let want = fold::name(name);
            let mut fits: Vec<&Item> = scene.items.iter().filter(|i| fold::name(&i.name) == want && kind.is_none_or(|k| k == i.kind)).collect();
            if let Some(n) = nth {
                return Ok(fits.get(usize::from(*n).saturating_sub(1)).copied());
            }
            // "Save" is often there twice: as a button and as the words on it.
            if fits.len() > 1 && fits.iter().any(|i| i.can.anything()) {
                fits.retain(|i| i.can.anything());
            }
            match fits.as_slice() {
                [] => Ok(None),
                [one] => Ok(Some(one)),
                _ => Err(()),
            }
        }
        On::Spot(..) | On::It => Err(()),
    }
}

/// Reads a condition of the brain's language from a scene. Conditions about time, sound, colour and the
/// user cannot be told from a scene.
pub fn on_screen(cond: &Cond, scene: &Scene) -> Found {
    let unknown = || Found::CannotTell(format!("{cond} cannot be read from a list of controls"));
    let title = scene.window.as_ref().map_or("", |w| w.title.as_str());
    match cond {
        Cond::Window(name) => {
            let want = fold::name(name);
            let fits = |title: &str, app: &str| fold::name(title).contains(&want) || app == want;
            let is = !want.is_empty() && scene.window.iter().chain(&scene.others).any(|w| fits(&w.title, &w.app));
            Found::of(is, format!("in front is \"{}\"", cut(title, 40)))
        }
        Cond::Text(words) => {
            let want = fold::name(words);
            let has = |i: &&Item| !i.password && (fold::name(&i.name).contains(&want) || i.value.as_deref().is_some_and(|v| long_name(v).contains(&want)));
            match scene.items.iter().find(has) {
                Some(i) if !want.is_empty() => Found::Yes(format!("{} is on the screen", crate::words::quoted(if i.name.is_empty() { words } else { &i.name }))),
                // What is not in a shortened list may still be there.
                _ if scene.thin || scene.more > 0 => Found::CannotTell("the window does not list everything".into()),
                _ => Found::No(format!("{} is not on the screen", crate::words::quoted(words))),
            }
        }
        Cond::Value(on, want) => match meant(on, scene) {
            Ok(Some(i)) if !i.password => match &i.value {
                Some(is) => Found::of(same_value(is, want), format!("it shows {}", crate::words::quoted(is))),
                None => Found::of(want.trim().is_empty(), "it is empty"),
            },
            Ok(None) if scene.more == 0 && !scene.thin => Found::No("it is not there".into()),
            _ => unknown(),
        },
        Cond::State(on, state) => match meant(on, scene) {
            Ok(None) if scene.more > 0 || scene.thin => Found::CannotTell("the window does not list everything".into()),
            Ok(None) => Found::of(*state == State::Gone, "it is not there"),
            Ok(Some(i)) => in_state(i, *state),
            Err(()) if *state == State::There => Found::Yes("there are several".into()),
            Err(()) if matches!(on, On::Name { .. }) && *state == State::Gone => Found::No("there are several".into()),
            Err(()) => unknown(),
        },
        Cond::Changed(_) | Cond::Still | Cond::Color { .. } | Cond::After(_) | Cond::At { .. } | Cond::Time(_) | Cond::Sound(_) | Cond::User(_) => unknown(),
    }
}

/// Like a name, but long texts are searched to their end.
fn long_name(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

fn in_state(i: &Item, state: State) -> Found {
    let told = |is: Option<bool>, want: bool, name: [&str; 2]| match is {
        Some(is) => Found::of(is == want, format!("it is {}", name[usize::from(is)])),
        None => Found::CannotTell("it does not say so".into()),
    };
    match state {
        State::There => Found::Yes("it is there".into()),
        State::Gone => Found::No("it is still there".into()),
        State::Enabled => told(Some(i.enabled), true, ["greyed out", "enabled"]),
        State::On => told(i.on, true, ["off", "on"]),
        State::Off => told(i.on, false, ["off", "on"]),
        State::Open => told(i.open, true, ["closed", "open"]),
        State::Closed => told(i.open, false, ["closed", "open"]),
    }
}

/// How far the shown number is from the wanted one. None = one of them is no number.
pub(crate) fn distance(cond: &Cond, scene: &Scene) -> Option<f64> {
    let Cond::Value(on, want) = cond else { return None };
    let is = meant(on, scene).ok()??.value.as_deref().and_then(number_of)?;
    let want = number_of(want)?;
    (is.1 == want.1 || is.1.is_empty() || want.1.is_empty()).then_some((is.0 - want.0).abs())
}

/// A condition as an aim: controls by their lasting names, and no typed text.
pub(crate) fn aim_of(cond: &Cond, scene: &Scene) -> String {
    let name = |on: &On| match (on, meant(on, scene)) {
        (_, Ok(Some(i))) => state::identity(scene, i),
        (On::Name { name, kind, .. }, _) => format!("{} \"{}\"", kind.map_or("control", Kind::word), fold::name(name)),
        (other, _) => other.to_string(),
    };
    match cond {
        Cond::Value(on, _) => format!("{} has the wanted value", name(on)),
        Cond::State(on, state) => {
            let end = Cond::State(On::It, *state).to_string();
            format!("{}{}", name(on), end.strip_prefix("it").unwrap_or(&end))
        }
        Cond::Changed(Where::On(on)) => format!("{} changed", name(on)),
        Cond::Window(title) => format!("window \"{}\"", fold::title(title)),
        Cond::Text(words) => format!("text \"{}\"", fold::name(words)),
        other => other.to_string(),
    }
}

/// True for a condition that nearly always becomes true, so it proves nothing (1.5): `still`, `after`,
/// `at`, a sound, `changed` of an area.
pub fn proves_nothing(cond: &Cond) -> bool {
    matches!(cond, Cond::Still | Cond::After(_) | Cond::At { .. } | Cond::Time(_) | Cond::Sound(_) | Cond::Changed(Where::Part(_)))
}

/// The folder in which a file would lie, for the text of a check that failed.
pub(crate) fn folder_name(path: &std::path::Path) -> String {
    let path = fold::path(&path.to_string_lossy());
    folder_of(&path).unwrap_or(&path).to_string()
}

#[cfg(test)]
mod tests {
    use glider_core::{Can, WindowInfo};

    use super::*;

    fn read(text: &str) -> Check {
        text.parse().unwrap_or_else(|e| panic!("{text}: {e}"))
    }

    #[test]
    fn every_form_of_the_design_is_read_and_written_back() {
        for text in [
            r#"file "D:\Invoices\all.pdf" exists"#,
            r#"file D:\My files\all.pdf exists"#,
            r#"file "D:\a.txt" changed"#,
            r#"file "D:\a.txt" has "Total \"net\" 5 \\ 6""#,
            r#"file "D:\a.txt" is at least 20 kB"#,
            r#"file "D:\a.txt" is at least 1.5 MB"#,
            r#"file "D:\a.txt" is at least 7 bytes"#,
            r#"file "D:\a.txt" exists and is newer than the start"#,
            r#"folder "D:\out" has 12 files like "*.pdf""#,
            r#"folder D:\out has 1 file"#,
            r#"file "\\server\share\a.txt" exists"#,
            r#"folder "D:\" has 3 files"#,
            r#"rows in "D:\Invoices\all.csv" = 389"#,
            r#"row "INV-7" is in "D:\all.csv""#,
            "all items done",
            "user says yes",
            r#"screen text "Saved""#,
            r#"screen 14 = "3 mm""#,
            r#"screen button "Save" gone"#,
            r#"measure "D:\p.stl" [{"size":[60,60,6],"tol":0.1}]"#,
            "measure D:\\p.stl volume 1200 mm³ +- 5",
            r#"command "git status" says "nothing to commit""#,
            r#"file "D:\this and that.txt" exists and row "a and b" is in "D:\x.csv" and user says yes"#,
        ] {
            let check = read(text);
            assert_eq!(read(&check.to_string()), check, "{text} became {check}");
            assert_eq!(read(&check.to_string()).to_string(), check.to_string());
        }
        assert_eq!(read(r#"file "D:\a.txt" is at least 1.5 MB"#), Check::FileAtLeast("D:\\a.txt".into(), 1_572_864));
        assert_eq!(read(r#"file D:\My files\all.pdf exists"#), Check::FileExists("D:\\My files\\all.pdf".into()));
        assert_eq!(read(r#"file "a" exists and is newer than the start"#), Check::FileChanged("a".into()));
        assert!(matches!(read(r#"file "D:\this and that.txt" exists and user says yes"#), Check::All(all) if all.len() == 2));
        assert_eq!(read("measure p.stl size 60x60x6 mm +- 0.1"), Check::Measure { file: "p.stl".into(), want: json!([{"size": [60.0, 60.0, 6.0], "tol": 0.1}]) });
        assert_eq!(read("folder \"D:\\\\out\" has 2 files like *.pdf"), Check::FolderHas { folder: "D:\\out".into(), like: "*.pdf".into(), n: 2 });
    }

    #[test]
    fn wrong_checks_are_answered_with_a_right_one() {
        for (text, hint) in [
            ("", "cannot be read"),
            ("it looks good", "cannot be read"),
            ("file D:\\a.pdf", "exists, changed"),
            ("file \"D:\\a.pdf\" is nice", "exists, changed"),
            ("file \"a\" has \"\"", "exists, changed"),
            ("folder D:\\out has many files", "has 12 files"),
            ("rows in D:\\a.csv = many", "= 389"),
            ("row is in D:\\a.csv", "row \"text\""),
            ("screen still", "proves nothing"),
            ("screen press 14", "write a condition"),
            ("command \"del a.txt\" says \"ok\"", "changes nothing"),
            ("command \"git status\"", "nothing to commit"),
            ("measure p.stl width 40 mm +- 0.1", "width"),
            ("file \"a\" exists and nonsense", "cannot be read"),
        ] {
            let why = text.parse::<Check>().expect_err(text);
            assert!(why.contains(hint), "{text}: {why}");
        }
    }

    #[test]
    fn random_text_never_breaks_the_reader() {
        let words = ["file", "folder", "rows", "row", "in", "=", "\"", "\\", "\\\"", "D:\\", "has", "is", "at", "least", "and", "12", "kB", "like", "*.pdf", "screen", "text", "command", "says", "measure", "[{", "पाँच", "exists", "”", "\n"];
        let mut dice = 7_u64;
        for _ in 0..20_000 {
            let mut text = String::new();
            for _ in 0..dice % 9 {
                dice = dice.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                text += words[(dice >> 33) as usize % words.len()];
                text += if dice >> 60 & 1 == 0 { " " } else { "" };
            }
            dice = dice.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            if let Ok(check) = text.parse::<Check>() {
                assert_eq!(check.to_string().parse::<Check>().as_ref(), Ok(&check), "{text}");
            }
        }
    }

    fn item(id: u32, kind: Kind, name: &str) -> Item {
        Item { id, kind, name: name.into(), enabled: true, can: Can { press: kind == Kind::Button, ..Can::default() }, ..Item::default() }
    }

    fn scene() -> Scene {
        let width = Item { value: Some("40.0 mm".into()), ..item(2, Kind::Edit, "Width:") };
        let tick = Item { on: Some(true), ..item(3, Kind::Check, "Round") };
        let grey = Item { enabled: false, ..item(5, Kind::Button, "Send") };
        let secret = Item { password: true, ..item(6, Kind::Edit, "Password") };
        let window = WindowInfo { title: "Part 7 - FreeCAD".into(), app: "freecad".into(), ..WindowInfo::default() };
        Scene { window: Some(window), items: vec![item(1, Kind::Button, "&Save…"), width, tick, item(4, Kind::Text, "Save"), grey, secret, item(7, Kind::Row, "a"), item(8, Kind::Row, "a")], ..Scene::default() }
    }

    fn look(text: &str, scene: &Scene) -> Found {
        let Check::Screen(cond) = read(&format!("screen {text}")) else { panic!("{text}") };
        on_screen(&cond, scene)
    }

    #[test]
    fn the_screen_is_read_like_a_person_would() {
        let s = scene();
        for yes in ["text \"save\"", "window \"part 7\"", "window \"freecad\"", "2 = \"40\"", "\"width\" = \"40.00 mm\"", "\"round\" on", "\"save\" enabled", "\"open\" gone", "\"save\" there", "\"a\" there", "\"a\"#2 there"] {
            assert!(look(yes, &s).is_yes(), "{yes}: {:?}", look(yes, &s));
        }
        for no in ["text \"saved\"", "window \"excel\"", "2 = \"41\"", "\"width\" = \"40 cm\"", "\"round\" off", "\"send\" enabled", "\"save\" gone", "\"open\" there", "99 on", "\"a\"#3 there"] {
            assert!(matches!(look(no, &s), Found::No(_)), "{no}: {:?}", look(no, &s));
        }
        for unknown in ["\"save\" open", "\"a\" on", "@4,5 on", "changed 2", "user 1", "color #ff0000 in @1,2,3,4", "\"password\" = \"x\""] {
            assert!(matches!(look(unknown, &s), Found::CannotTell(_)), "{unknown}: {:?}", look(unknown, &s));
        }
        let long = Scene { more: 40, ..s };
        assert!(matches!(look("text \"saved\"", &long), Found::CannotTell(_)), "a shortened list cannot say no");
        assert!(matches!(look("\"open\" gone", &long), Found::CannotTell(_)));
    }

    #[test]
    fn distances_and_aims_come_from_the_screen() {
        let s = scene();
        let cond = |text: &str| match read(&format!("screen {text}")) {
            Check::Screen(cond) => cond,
            other => panic!("{other}"),
        };
        assert_eq!(distance(&cond("2 = \"43 mm\""), &s), Some(3.0));
        assert_eq!(distance(&cond("2 = \"wide\""), &s), None);
        assert_eq!(distance(&cond("2 = \"43 in\""), &s), None, "other units are not compared");
        assert_eq!(number_of("1,249.50 USD"), Some((1249.5, "usd".into())));
        for no in ["10:30", "24/12/2026", "2026-12-24", "", "-", "a1", "."] {
            assert_eq!(number_of(no), None, "{no}");
        }
        assert_eq!(aim_of(&cond("2 = \"my secret\""), &s), "edit \"width\" has the wanted value");
        assert_eq!(aim_of(&cond("1 gone"), &s), "button \"save\" gone");
        assert_eq!(aim_of(&cond("text \"Saved…\""), &s), "text \"saved\"");
        assert!(proves_nothing(&Cond::Time("tomorrow at nine".into())), "a clock always gets there");
        assert!(proves_nothing(&Cond::Still) && !proves_nothing(&cond("changed 2")));
    }

    #[test]
    fn a_goal_that_contradicts_itself_is_noticed() {
        let differ = |a: &str, b: &str| read(a).contradicts(&read(b)) && read(b).contradicts(&read(a));
        assert!(differ("rows in D:\\a.csv = 3", "rows in d:/A.csv = 4"));
        assert!(differ("measure p.stl size 60x60x6", "measure p.stl [{\"size\":[60,60,8]}]"));
        assert!(differ("screen \"Round\" on", "screen \"Round\" off"));
        assert!(differ("screen 2 = \"3\"", "screen 2 = \"4\""));
        assert!(differ("rows in a.csv = 3", "user says yes and rows in a.csv = 5"));
        assert!(!differ("screen 2 = \"3\"", "screen 2 = \"3.00\""));
        assert!(!differ("rows in a.csv = 3", "rows in b.csv = 4"));
        assert!(!differ("folder a has 3 files", "folder a has 4 files"), "4 files are also 3");
        assert!(!differ("measure p.stl size 60x60x6 +- 1", "measure p.stl size 60x60x6.5 +- 1"));
        assert!(!differ("measure p.stl [{\"hole\":3}]", "measure p.stl [{\"hole\":4}]"), "a part may have two holes");
        assert!(read("rows in a.csv = 3 and rows in a.csv = 5").contradicts_itself());
    }

    #[test]
    fn a_check_knows_what_it_needs() {
        let right = |what: &str| Need::Right { what: what.into(), by: By::Account };
        assert_eq!(read(r#"file "C:\Program Files\x.txt" exists"#).needs(), [right("c:\\program files\\x.txt"), Need::Space("c:".into())]);
        assert_eq!(read("folder D:\\Out has 3 files").needs(), [right("d:\\out"), Need::Space("d:".into())]);
        assert_eq!(read("command \"git status\" says \"clean\"").needs(), [Need::Program("git".into())]);
        assert!(read("user says yes").needs().is_empty());
        assert_eq!(folder_name("D:\\a\\b.txt".as_ref()), "d:\\a");
    }

    #[test]
    fn several_results_make_one() {
        let [yes, no, maybe] = [Found::Yes("a".into()), Found::No("b".into()), Found::CannotTell("c".into())];
        assert_eq!(Found::all(vec![yes.clone(), maybe.clone(), no.clone()]), no);
        assert_eq!(Found::all(vec![yes.clone(), maybe.clone()]), maybe);
        assert_eq!(Found::all(vec![yes.clone(), yes]), Found::Yes("a; a".into()));
    }
}
