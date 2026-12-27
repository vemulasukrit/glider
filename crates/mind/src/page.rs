//! The page a new conversation starts with, when a conversation ends, and how long results are cut
//! (MIND.md, chapter 3). Pure.

use crate::attempt::Book;
use crate::check::Check;
use crate::goal::{Done, Goal, Items, Part, State};
use crate::memory::Source;
use crate::tuning::{Tuning, cut as cut_letters, tokens};

mod door;

pub use door::{cut, stands_in};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndWhy {
    PartDone,
    PriceStep,
    CacheGone,
    GoBack,
    OtherLane,
    UserAsked,
}

/// How full the conversation is, by kind, in tokens.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fill {
    pub fixed: u64,
    pub page: u64,
    pub talk: u64,
    pub results: u64,
    pub pictures: u32,
    /// From here on the model costs more.
    pub step_at: Option<u64>,
}

/// What a picture takes with the dearer service (3.5). An estimate.
const PICTURE: u64 = 1_800;
/// So many pictures make a conversation long, whatever else is in it.
const MANY_PICTURES: u32 = 12;
/// A model without a price step gets one here, or a part without an end would fill the whole conversation.
/// A guess: at this length a new one has paid for itself after two or three calls (3.3).
const LONG: u64 = 100_000;

impl Fill {
    /// Without the pictures, which are counted by number.
    pub const fn tokens(&self) -> u64 {
        self.fixed + self.page + self.talk + self.results
    }

    /// With the pictures, for the price step.
    pub const fn whole(&self) -> u64 {
        self.tokens() + self.pictures as u64 * PICTURE
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Moment {
    /// A part, or an item of a list, is finished and proven.
    pub part_done: bool,
    pub more_parts: bool,
    /// A drag, an open dialog or an unanswered question.
    pub half_done: bool,
    pub idle_s: f64,
    /// How long the provider keeps the cache.
    pub cache_s: f64,
}

/// A value for later, with where it came from.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub name: String,
    pub is: String,
    pub source: String,
    pub from: Source,
    /// On the running clock. After a restart it may lie before zero.
    pub at: f64,
    pub part: u32,
}

/// One name, one value: a new one takes the place of the old one.
pub fn keep_note(notes: &mut Vec<Note>, note: Note) {
    // Compared letter by letter, because a long job holds thousands of names.
    notes.retain(|old| !letters(&old.name).eq(letters(&note.name)));
    notes.push(note);
}

/// The same for all notes of a log at once: the last value of each name, in the order of the log.
pub fn newest_notes(mut notes: Vec<Note>) -> Vec<Note> {
    let mut seen = std::collections::HashSet::new();
    notes.reverse();
    notes.retain(|note| seen.insert(letters(&note.name).collect::<String>()));
    notes.reverse();
    notes
}

/// A name without capitals and without the width of its gaps.
fn letters(name: &str) -> impl Iterator<Item = char> {
    name.split_whitespace().flat_map(|word| std::iter::once(' ').chain(word.chars().flat_map(char::to_lowercase)))
}

/// Values that have to be read again at their source before they are used (4.6).
pub fn is_stale(note: &Note, now: f64, t: &Tuning) -> bool {
    now - note.at > t.stale_s
}

/// Asked after every finished step. `GoBack`, `OtherLane` and `UserAsked` are decided elsewhere and never
/// come from here.
pub fn should_end(f: &Fill, t: &Tuning, m: &Moment) -> Option<EndWhy> {
    let step = f.step_at.unwrap_or(LONG) as f64;
    let whole = f.whole() as f64;
    if whole >= step * f64::from(t.before_step.1) {
        return Some(EndWhy::PriceStep);
    }
    if m.half_done {
        return None;
    }
    if whole >= step * f64::from(t.before_step.0) {
        return Some(EndWhy::PriceStep);
    }
    if m.cache_s > 0.0 && m.idle_s > m.cache_s && f.whole() > t.cold_from {
        return Some(EndWhy::CacheGone);
    }
    let is_long = f.tokens() > t.fold_from || f.pictures > MANY_PICTURES;
    (m.part_done && m.more_parts && is_long).then_some(EndWhy::PartDone)
}

// ---------------------------------------------------------------- the page

/// What the goal itself does not know. Empty fields leave no trace on the page.
#[derive(Clone, Copy, Debug, Default)]
pub struct Around<'a> {
    pub items: Option<&'a Items>,
    /// "excel / all.xlsx"
    pub screen: &'a str,
    /// What was begun and is not finished: "the dialog Save As is open".
    pub half_done: &'a [String],
    /// Made or changed, the newest last.
    pub files: &'a [String],
    /// Steps of which nobody knows whether they happened: `Log::unclear`.
    pub unclear: &'a [String],
    /// The running clock, for the age of the values.
    pub now: Option<f64>,
}

/// Most tokens of the fields that may be cut.
struct Room {
    now: u32,
    next: u32,
    known: u32,
    ruled_out: u32,
    finished: u32,
    files: u32,
}

const ROOM: Room = Room { now: 200, next: 150, known: 400, ruled_out: 300, finished: 150, files: 100 };
/// Most letters of a quote from outside.
const QUOTE: usize = 120;

/// The page, from fields and never from a model. `JOB`, `LIMITS` and `DONE MEANS` are never cut.
pub fn write(g: &Goal, b: &Book, notes: &[Note], t: &Tuning) -> String {
    write_with(g, b, notes, &Around::default(), t)
}

pub fn write_with(g: &Goal, b: &Book, notes: &[Note], a: &Around, t: &Tuning) -> String {
    let job: Vec<String> = g.words().map(whole).collect();
    let limits: Vec<String> = g.limits.iter().map(|l| whole(&l.say)).collect();
    let mut head = field("JOB", &job) + &field("LIMITS", &limits) + &field("DONE MEANS", &done_means(g));
    let mut middle = fitted("NOW", &now(g, a), ROOM.now, "");
    middle += &fitted("NEXT", &next(g), ROOM.next, "");
    let ruled_out = fitted("RULED OUT", &ruled_out(b), ROOM.ruled_out, "use recall {\"find\":\"ruled out\"}");
    let known = known(g, notes, a.now, t);
    let finished = finished(g, notes);
    let files: Vec<String> = a.files.iter().rev().map(|f| format!("- {}", one_line(f))).collect();

    // When it gets too long, the least important fields shrink first. The fields that are never cut may push
    // the page over its limit, and then it is simply longer.
    let fixed = tokens(&head) + tokens(&middle) + tokens(&ruled_out);
    let mut left = t.page.saturating_sub(fixed);
    let mut lower = |name: &str, lines: &[String], most: u32, rest: &str| {
        let text = fitted(name, lines, most.min(left), rest);
        left = left.saturating_sub(tokens(&text));
        text
    };
    let known = lower("KNOWN", &known, ROOM.known, "use recall {\"find\":\"name\"}");
    let finished = lower("FINISHED", &finished, ROOM.finished, "");
    let files = lower("FILES", &files, ROOM.files, "");
    head += &middle;
    head + &known + &ruled_out + &finished + &files
}

/// The user's words, letter for letter. Only their line breaks are moved in, so that no line of theirs can
/// look like a field of the page.
fn whole(words: &str) -> String {
    format!("- {}", words.trim().replace('\n', "\n  "))
}

fn one_line(text: &str) -> String {
    text.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

fn field(name: &str, lines: &[String]) -> String {
    if lines.is_empty() { String::new() } else { format!("{name}\n{}\n", lines.join("\n")) }
}

/// As many whole lines as fit, then how many are missing. `rest` says where they are.
fn fitted(name: &str, lines: &[String], most: u32, rest: &str) -> String {
    let all = field(name, lines);
    if tokens(&all) <= most {
        return all;
    }
    // Room for the line that counts the missing ones.
    let room = most.saturating_sub(tokens(rest) + 6);
    let mut out = format!("{name}\n");
    let mut shown = 0;
    for line in lines {
        let line = cut_letters(line, (room as usize * 4).max(80));
        if tokens(&out) + tokens(&line) + 1 > room {
            break;
        }
        out += &line;
        out.push('\n');
        shown += 1;
    }
    if shown == 0 {
        return String::new();
    }
    let missing = lines.len() - shown;
    if missing > 0 {
        out += &format!("- and {missing} more{}{rest}\n", if rest.is_empty() { "" } else { ": " });
    }
    out
}

fn done_means(g: &Goal) -> Vec<String> {
    let open = |d: &&Done| !d.now.is_yes();
    let mut out: Vec<String> = g.done.iter().filter(open).map(|d| format!("- {}", d.check)).collect();
    let is_true = g.done.len() - out.len();
    if is_true > 0 {
        out.push(format!("- {is_true} more {} true already", if is_true == 1 { "is" } else { "are" }));
    }
    out
}

fn now(g: &Goal, a: &Around) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(part) = g.current() {
        let (n, of) = g.place(part.n);
        out.push(format!("- part {n} of {of}{}: {}", number(part, n), one_line(&part.what)));
    }
    // Right behind the part, so that it is never the line that does not fit.
    let unclear = a.unclear.iter().rev().take(3);
    out.extend(unclear.map(|step| format!("- not clear whether it happened, look it up and do not repeat it: {}", cut_letters(&one_line(step), 100))));
    if let Some(part) = g.current() {
        let counts = a.items.map(|items| items.counts(part.n)).unwrap_or_default();
        if counts.all > 0 {
            let mut line = format!("- list: {} of {} done", counts.done, counts.all);
            for (n, what) in [(counts.said, "said"), (counts.failed, "failed"), (counts.skipped, "left out")] {
                if n > 0 {
                    line += &format!(", {n} {what}");
                }
            }
            if let Some(next) = a.items.and_then(|items| items.next(part.n)) {
                line += &format!(". next: {}", crate::words::quoted(&next.name));
            }
            out.push(line);
        }
        let checks: Vec<String> = part.checks.iter().filter(|d| !d.now.is_yes() && d.check != Check::ItemsDone).map(|d| d.check.to_string()).collect();
        if !checks.is_empty() {
            out.push(format!("- true when: {}", checks.join("; ")));
        }
        out.extend(part.each.as_ref().map(|each| format!("- true for each item when: {}", one_line(each))));
        if !part.gives.is_empty() {
            out.push(format!("- has to give: {}", part.gives.join(", ")));
        }
    }
    out.extend(a.half_done.iter().map(|what| format!("- half done: {}", one_line(what))));
    if !a.screen.trim().is_empty() {
        out.push(format!("- on screen: {}", one_line(a.screen)));
    }
    out
}

/// The number the tools know a part by, if it is not the place in the plan any more.
fn number(part: &Part, place: u32) -> String {
    if part.n == place { String::new() } else { format!(" (number {})", part.n) }
}

fn next(g: &Goal) -> Vec<String> {
    let mut open = g.parts.iter().filter(|p| !p.state.is_over()).skip(1);
    let mut out: Vec<String> = open
        .by_ref()
        .take(3)
        .map(|p| {
            let place = g.place(p.n).0;
            format!("- part {place}{}: {}", number(p, place), cut_letters(&one_line(&p.what), 140))
        })
        .collect();
    let more = open.count();
    if more > 0 {
        out.push(format!("- and {more} more"));
    }
    out
}

/// Values that open parts use come first, then the newest ones.
fn known(g: &Goal, notes: &[Note], now: Option<f64>, t: &Tuning) -> Vec<String> {
    let mut open = String::new();
    for part in g.parts.iter().filter(|p| !p.state.is_over()) {
        open += &part.what;
        part.checks.iter().for_each(|d| open += &format!("\n{}", d.check));
        open += &format!("\n{}\n", part.each.as_deref().unwrap_or_default());
    }
    let open = open.to_lowercase();
    let is_used = |note: &&Note| {
        let (name, value) = (note.name.trim().to_lowercase(), note.is.trim().to_lowercase());
        (name.chars().count() > 2 && open.contains(&name)) || (value.chars().count() > 2 && open.contains(&value))
    };
    let (used, others): (Vec<&Note>, Vec<&Note>) = notes.iter().rev().partition(is_used);
    used.into_iter().chain(others).map(|note| known_line(note, now, t)).collect()
}

fn known_line(note: &Note, now: Option<f64>, t: &Tuning) -> String {
    // Text from outside stands in quotes that it cannot close, so it never looks like a word of ours.
    let value = match note.from {
        Source::Outside => format!("\"{}\"", cut_letters(&one_line(&note.is).replace(['"', '“', '”'], "'"), QUOTE)),
        _ => cut_letters(&one_line(&note.is), 200),
    };
    let mut about: Vec<String> = Vec::new();
    if !note.source.trim().is_empty() {
        about.push(cut_letters(&one_line(&note.source), 80));
    }
    if note.from == Source::Model {
        about.push("not checked".into());
    }
    if let Some(now) = now {
        let old = if is_stale(note, now, t) { ", read it again before use" } else { "" };
        about.push(format!("{}{old}", age(now - note.at)));
    }
    let about = if about.is_empty() { String::new() } else { format!(" ({})", about.join(", ")) };
    format!("- {} = {value}{about}", cut_letters(&one_line(&note.name), 60))
}

fn age(seconds: f64) -> String {
    match seconds.max(0.0) {
        s if s < 90.0 => "just now".into(),
        s if s < 5_400.0 => format!("{:.0} min ago", s / 60.0),
        s if s < 129_600.0 => format!("{:.0} h ago", s / 3_600.0),
        s => format!("{:.0} days ago", s / 86_400.0),
    }
}

fn ruled_out(b: &Book) -> Vec<String> {
    let dead = b.ruled_out(true).into_iter().map(|line| format!("- dead: {}", one_line(&line)));
    dead.chain(b.ruled_out(false).into_iter().map(|line| format!("- resting: {}", one_line(&line)))).collect()
}

/// The kept results (`o7`) a part took its values from, so that a lost value can be read again.
fn results_of(part: u32, notes: &[Note]) -> String {
    let is_kept = |s: &&str| s.strip_prefix('o').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    let mut out: Vec<&str> = Vec::new();
    for name in notes.iter().rev().filter(|n| n.part == part).map(|n| n.source.trim()).filter(is_kept) {
        if out.len() < 4 && !out.contains(&name) {
            out.push(name);
        }
    }
    if out.is_empty() { String::new() } else { format!(", read {}", out.join(" ")) }
}

/// The last five, the newest first, then a count.
fn finished(g: &Goal, notes: &[Note]) -> Vec<String> {
    let mut over = g.parts.iter().rev().filter(|p| p.state.is_over());
    let mut out: Vec<String> = over
        .by_ref()
        .take(5)
        .map(|p| {
            let how = match p.state {
                State::Proven => "checked",
                State::Finished => "not checked",
                _ => "given up",
            };
            format!("- part {}: {}, {how}{}", g.place(p.n).0, cut_letters(&one_line(&p.what), 80), results_of(p.n, notes))
        })
        .collect();
    let more = over.count();
    if more > 0 {
        out.push(format!("- and {more} more"));
    }
    out
}

#[cfg(test)]
mod tests;
