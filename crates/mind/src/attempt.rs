//! What was tried, what came of it, and what may be tried next (MIND.md, chapter 1). Pure: time, the
//! screen and the answers of the PC are handed in.

use std::path::PathBuf;
use std::time::SystemTime;

use glider_brain::lines::{Line, On, Reach, starts_a_program_file};
use glider_brain::mind::{After, Seen, Step};
use glider_core::{Blocked, Item, Kind, Risk, Scene, WindowOp};
use glider_tools::risk;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::cause::{self, OWN};
use crate::check::{aim_of, distance, proves_nothing};
use crate::fold::{self, Print};
use crate::state;
use crate::tuning::cut;

mod book;
#[cfg(test)]
mod tests;

pub use book::{Book, ClosedWay};

/// The really different ways to one aim, in the order in which they are offered.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Route {
    Program,
    Link,
    File,
    Shell,
    Control,
    Menu,
    Keys,
    Mouse,
    Web,
    Other,
    User,
}

/// What was missing when a step failed. Each can be checked again by code.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Need {
    Time,
    Network(String),
    Free(PathBuf),
    There(String),
    Enabled(String),
    Front(String),
    Filled(String),
    SignedIn(String),
    Right { what: String, by: By },
    Space(String),
    Program(String),
    Offers { app: String, what: String },
    Yes(String),
    Limit(String),
    Wording,
    NotKnown,
}

/// Whom a missing right shuts out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum By {
    /// This account, whatever the program is.
    Account,
    /// Only Glider itself. Word or Excel may be allowed.
    Glider,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sure {
    /// A check in code says so, now.
    Proven,
    /// Only repetition speaks for it.
    Seen(u32),
    /// The model said it.
    Guess,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Worked,
    Changed,
    AlreadyTrue,
    NoEffect,
    Elsewhere,
    OffBy,
    NothingNew,
    Failed,
    Refused,
    BrokenOff,
    Unknown,
}

impl Verdict {
    /// The word the brain uses for it.
    pub const fn seen(self) -> Seen {
        match self {
            Verdict::Worked | Verdict::AlreadyTrue => Seen::Confirmed,
            Verdict::Changed | Verdict::Elsewhere | Verdict::OffBy => Seen::Partly,
            Verdict::NoEffect | Verdict::NothingNew => Seen::Nothing,
            Verdict::Failed => Seen::Failed,
            Verdict::Refused => Seen::Refused,
            Verdict::BrokenOff | Verdict::Unknown => Seen::CannotTell,
        }
    }
}

/// How long a ban lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    Moment,
    Thing,
    Version,
    Pc,
    Always,
}

/// The fingerprints. Only `place` may be written down, the others never leave the memory of the running program.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Prints {
    pub spot: u64,
    pub form: u64,
    pub place: u64,
    /// Everything that is shown, to tell "nothing happened at all".
    pub all: u64,
    /// The same without numbers and values, so that a counter is not taken for news.
    pub words: u64,
}

/// What a step does, exactly enough to know it again in other words. Never written down.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Exact {
    /// Two steps with the same number are the same act on the same thing.
    pub key: u64,
    /// The typed text or the whole input of a tool. A salted number would still give short secrets away.
    pub text: u64,
    /// What it does, as far as it is known before the `expect` arrives: `save budget #`.
    pub doing: String,
    pub sort: Sort,
    /// A tool call. What the screen shows says nothing about it.
    pub tool: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    /// Speaks, points, scrolls, looks. Never judged and never kept out.
    Quiet,
    /// Only reads: a search, a page, a harmless command.
    Reading,
    #[default]
    Doing,
}

/// How much care a step needs (4.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Class {
    /// Sends or pays. Never a second time by itself.
    Once,
    Lasting,
    Plain,
}

impl Class {
    /// `risk` is what code found on the screen, never what the model says.
    pub fn of(line: &Line, reach: Reach, risk: Option<Risk>) -> Class {
        if matches!(risk, Some(Risk::Send | Risk::Pay)) {
            return Class::Once;
        }
        let is_lasting = match line {
            Line::Careful(_) => true,
            Line::Use { tool, input } if is_connection(tool) => {
                if !only_reads(tool, input) {
                    return Class::Once;
                }
                false
            }
            Line::Use { tool, input } => !OWN.contains(&tool.as_str()) && !only_reads(tool, input),
            Line::Window { op: WindowOp::Close, .. } => true,
            Line::Open { what } => starts_a_program_file(what) && reach == Reach::Lasting,
            _ => false,
        };
        if is_lasting || risk.is_some() { Class::Lasting } else { Class::Plain }
    }
}

/// Tools that Glider has itself. Every other one belongs to a connection of the user.
fn is_connection(tool: &str) -> bool {
    const BUILT_IN: [&str; 11] = ["files", "clipboard", "shell", "pc", "expert", "measure", "web", "browser", "search", "fetch", "agent"];
    !BUILT_IN.contains(&tool) && !OWN.contains(&tool)
}

/// Whether a tool call changes nothing. In doubt it does.
pub(crate) fn only_reads(tool: &str, input: &Value) -> bool {
    match tool {
        "measure" | "search" | "fetch" | "web" => true,
        "shell" => input["command"].as_str().is_some_and(|line| risk::command(line).is_none()),
        "files" => fold::tool(tool, input).iter().all(|s| s.verb == "find"),
        "clipboard" | "pc" => ["do", "action"].iter().find_map(|f| input[*f].as_str()).is_some_and(|w| matches!(w, "read" | "get" | "list" | "info" | "status" | "find")),
        // An expert without a script only explains how to use the program.
        "expert" => input["script"].as_str().is_none_or(|s| s.trim().is_empty()),
        "browser" | "agent" => false,
        _ => reads_by_name(tool),
    }
}

/// `gmail_search_messages` reads and `gmail_send_message` does not. One changing word is enough to say no.
fn reads_by_name(tool: &str) -> bool {
    const READS: [&str; 12] = ["get", "list", "search", "read", "find", "fetch", "query", "look", "show", "view", "describe", "count"];
    const CHANGES: [&str; 18] = [
        "send", "create", "update", "delete", "remove", "add", "set", "write", "post", "pay", "move", "edit", "reply", "make", "upload", "run", "mark", "insert",
    ];
    let words: Vec<String> = tool.split(|c: char| !c.is_alphanumeric()).map(str::to_lowercase).collect();
    let has = |list: &[&str]| words.iter().any(|w| list.contains(&w.as_str()));
    has(&READS) && !has(&CHANGES)
}

/// A step that wants to happen.
#[derive(Clone, Debug, PartialEq)]
pub struct Try {
    pub goal: u64,
    pub part: u32,
    pub round: u32,
    pub item: Option<u32>,
    pub aim: String,
    pub part_aim: String,
    pub app: String,
    pub version: Option<String>,
    pub site: String,
    pub route: Route,
    pub way: String,
    pub object: String,
    pub class: Class,
    pub risk: Option<Risk>,
    pub about: String,
    pub needs: Vec<Need>,
    pub before: Prints,
    pub exact: Exact,
}

impl Try {
    /// Two steps with the same number are the same act on the same thing. A step that was read from a log
    /// has only its words left.
    pub fn key(&self) -> u64 {
        if self.exact.key != 0 {
            return self.exact.key;
        }
        let mut print = Print::default();
        print.add(&self.app).add(&self.site).add(&self.object).add(&format!("{:?}", self.route)).add(&self.way);
        print.0
    }

    /// Names the outside effect of a step that must not happen twice. None for all other steps.
    pub fn mark(&self) -> Option<String> {
        let risk = self.risk.filter(|r| matches!(r, Risk::Send | Risk::Pay)).unwrap_or(Risk::Send);
        // Without a receiver on the screen the input of the tool, or the control, has to name it.
        let what = match self.about.trim() {
            "" if self.object.is_empty() || self.route == Route::Link => format!("{} {:016x}", first_word(&self.way), self.exact.text),
            "" => format!("{} {}", self.app, self.object),
            about => about.to_string(),
        };
        (self.class == Class::Once).then(|| crate::log::send_mark(self.goal, self.round, self.item, risk, &what))
    }
}

fn first_word(text: &str) -> &str {
    text.split(' ').next().unwrap_or_default()
}

/// The same step afterwards.
#[derive(Clone, Debug, PartialEq)]
pub struct Attempt {
    pub step: u64,
    pub what: Try,
    pub after: Prints,
    pub verdict: Verdict,
    pub need: Need,
    pub sure: Sure,
    /// Distance to the wanted number, if there is one.
    pub off: Option<f64>,
    pub error: String,
    pub at: f64,
    pub ms: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ban {
    pub card: String,
    pub aim: Option<String>,
    pub route: Option<Route>,
    pub object: String,
    pub need: Need,
    pub sure: Sure,
    pub scope: Scope,
    pub lifted: u8,
    pub seen: u32,
    pub wins: u32,
    pub last: SystemTime,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Met {
    Yes,
    No,
    NotKnown,
}

#[derive(Clone, Debug, PartialEq)]
pub enum May {
    Go { different: Option<String> },
    Wait { ms: u32 },
    /// It was sent before. `at` = when, for the question.
    Ask { about: String, at: SystemTime },
    No { dead: bool, why: String, open: Vec<Route>, go_back: bool },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Ending {
    StillOpen(Vec<Route>),
    Blocked(Need),
    Impossible(Need),
    NoWayFound,
}

/// Where in the job a step belongs. The keeper knows this, the brain does not.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Spot {
    pub part: u32,
    pub round: u32,
    pub item: Option<u32>,
    /// The check of the current part, as text. Empty without a plan.
    pub part_aim: String,
    pub version: Option<String>,
    /// The host, if the window is a browser and it is known.
    pub site: String,
}

/// Turns a step of the brain into one of the record: aim, route, object, class and needs.
/// `before` comes from `state::prints`, asked with the control that `target` gives.
pub(crate) fn begin(s: &Step, at: &Spot, before: Prints) -> Try {
    let line = bare(s.line);
    let item = target(s);
    let object = object_of(line, item, s);
    let way = way_of(line, s.words);
    let class = Class::of(s.line, s.reach, s.risk);
    let is_tool = matches!(line, Line::Use { .. });
    let mut out = Try {
        goal: s.goal,
        part: at.part,
        round: at.round,
        item: at.item,
        aim: String::new(),
        part_aim: at.part_aim.clone(),
        // A command is the same command whatever window happens to be in front.
        app: if is_tool { String::new() } else { s.app.to_string() },
        version: at.version.clone().filter(|_| !is_tool),
        site: if is_tool { String::new() } else { at.site.clone() },
        route: cause::route_of(line, item),
        way,
        object,
        class,
        risk: s.risk,
        about: s.about.to_string(),
        needs: Vec::new(),
        before,
        exact: Exact { sort: sort_of(line), text: text_of(line), tool: is_tool, ..Exact::default() },
    };
    out.exact.doing = doing(line, item, s.scene, &out.object);
    out.exact.key = key_of(line, &out);
    out.aim = out.exact.doing.clone();
    let shown = target_shown(s.scene);
    out.needs = cause::needs_of(&out, line, shown.as_deref());
    out
}

/// `!` before a line says something about its risk and nothing about what it does.
fn bare(line: &Line) -> &Line {
    match line {
        Line::Careful(line) => bare(line),
        line => line,
    }
}

/// The control a step is about. For a place in a picture the brain knows only the words of the control
/// there, and a key goes to whatever has the keyboard.
pub(crate) fn target<'a>(s: &Step<'a>) -> Option<&'a Item> {
    if s.item.is_some() {
        return s.item;
    }
    match bare(s.line) {
        Line::Press { on: On::Spot(..), .. } | Line::Set { on: On::Spot(..), .. } | Line::Choose { on: On::Spot(..), .. } | Line::Toggle { on: On::Spot(..), .. } => {
            // `press button "Save"`: the first word is what is done.
            state::named(s.scene, s.words.split_once(' ')?.1)
        }
        Line::Type { .. } => s.scene.items.iter().find(|i| i.focused),
        Line::Key { combo, .. } if !combo.contains("ctrl") && !combo.contains("alt") && !combo.contains("win") => s.scene.items.iter().find(|i| i.focused),
        _ => None,
    }
}

fn object_of(line: &Line, item: Option<&Item>, s: &Step) -> String {
    if let Some(item) = item {
        return state::identity(s.scene, item);
    }
    match line {
        Line::Press { on: On::Spot(x, y), .. } | Line::Set { on: On::Spot(x, y), .. } | Line::Choose { on: On::Spot(x, y), .. } | Line::Toggle { on: On::Spot(x, y), .. } => {
            state::cell(s.scene, glider_core::Point::new(*x, *y))
        }
        Line::Use { tool, input } => fold::tool(tool, input).iter().map(|shape| shape.object()).find(|o| !o.is_empty()).unwrap_or_default().to_string(),
        Line::Open { what } => fold::address(what).filter(|_| !fold::is_path(what)).unwrap_or_else(|| if fold::is_path(what) { fold::path(what) } else { fold::name(what) }),
        Line::Window { name, .. } => fold::title(name),
        _ => String::new(),
    }
}

/// The exact act in words that may be written down.
fn way_of(line: &Line, words: &str) -> String {
    let Line::Use { tool, input } = line else { return words.to_string() };
    let shapes = fold::tool(tool, input);
    match cause::command_words(&shapes) {
        keys if tool != "shell" || keys.is_empty() => if keys.is_empty() { words.to_string() } else { keys },
        keys => format!("shell {keys}"),
    }
}

/// A number for typed text, or for the whole input of a tool. In memory only.
fn text_of(line: &Line) -> u64 {
    match line {
        Line::Set { text, .. } | Line::Type { text } => fold::number(text),
        Line::Use { input, .. } => fold::content(input),
        _ => 0,
    }
}

fn key_of(line: &Line, t: &Try) -> u64 {
    let mut print = Print::default();
    print.add(&t.app).add(&t.site).add(&t.object);
    match line {
        Line::Press { button, times, hold, .. } => {
            print.add("press").add(&format!("{button:?}")).add_number(u64::from(*times)).add(&hold.join("+"));
        }
        Line::Key { combo, times } => {
            print.add("key").add(&combo.to_lowercase()).add_number(u64::from(*times));
        }
        Line::Choose { option, .. } => {
            print.add("choose").add(&fold::name(option));
        }
        Line::Toggle { to, .. } => {
            print.add("toggle").add(&format!("{to:?}"));
        }
        Line::Set { .. } => {
            print.add("set");
        }
        Line::Type { .. } => {
            print.add("type");
        }
        Line::Use { .. } => {
            print.add(&t.way);
            // A call that names no file, address or command is told apart only by its input.
            if t.object.is_empty() && !t.way.starts_with("shell ") {
                print.add_number(t.exact.text);
            }
        }
        // The rest holds no typed text, so its own words are exact enough.
        other => {
            print.add(&other.to_string());
        }
    }
    // The same button sends to somebody else as soon as the receiver is another one.
    if t.class == Class::Once {
        print.add(&t.about);
    }
    print.0
}

fn sort_of(line: &Line) -> Sort {
    const LOOKS: [&str; 16] =
        ["pagedown", "pageup", "home", "end", "up", "down", "left", "right", "tab", "shift+tab", "escape", "esc", "ctrl+tab", "ctrl+shift+tab", "ctrl+c", "ctrl+f"];
    match line {
        Line::Use { tool, .. } if OWN.contains(&tool.as_str()) => Sort::Quiet,
        Line::Use { tool, input } if only_reads(tool, input) => Sort::Reading,
        Line::Key { combo, .. } if LOOKS.contains(&combo.to_lowercase().as_str()) => Sort::Quiet,
        Line::Press { .. } | Line::Set { .. } | Line::Type { .. } | Line::Key { .. } | Line::Choose { .. } | Line::Toggle { .. } | Line::Drag { .. } => Sort::Doing,
        Line::Open { .. } | Line::Window { .. } | Line::Use { .. } => Sort::Doing,
        _ => Sort::Quiet,
    }
}

/// What a step does, from the few verbs that say what will be different: "save budget #", "delete d:\a.txt".
fn doing(line: &Line, item: Option<&Item>, scene: &Scene, object: &str) -> String {
    let document = || state::document(scene);
    match line {
        Line::Press { .. } | Line::Toggle { .. } => match item.and_then(|i| fold::verb(&i.name)) {
            Some(verb @ ("save" | "send")) => fold::aim(verb, &document()),
            // What is deleted or changed is what the button belongs to, so its place stays in the aim.
            Some(verb) => fold::aim(verb, object),
            None => fold::aim("press", object),
        },
        Line::Key { combo, .. } => match combo.to_lowercase().as_str() {
            "ctrl+s" | "ctrl+shift+s" | "f12" => fold::aim("save", &document()),
            "ctrl+enter" | "ctrl+return" => fold::aim("send", &document()),
            "delete" | "del" => fold::aim("delete", object),
            other => format!("press {other} {object}").trim().to_string(),
        },
        Line::Set { .. } | Line::Type { .. } => fold::aim("fill", object),
        Line::Choose { option, .. } => fold::aim("choose", &format!("{} in {object}", fold::name(option))),
        Line::Open { .. } => fold::aim("open", object),
        Line::Use { tool, input } => {
            let shapes = fold::tool(tool, input);
            shapes.iter().find(|s| s.verb != "run").or(shapes.first()).map_or_else(|| fold::aim("run", tool), fold::Shape::aim)
        }
        other => fold::name(&other.to_string()),
    }
}

/// The full path that a dialog for files shows as its target: in the field for the name, else in the bar
/// with the folder.
fn target_shown(scene: &Scene) -> Option<String> {
    let is_full = |v: &&str| v.as_bytes().get(1) == Some(&b':') && v.as_bytes().get(2).is_some_and(|c| matches!(c, b'\\' | b'/'));
    let fields = scene.items.iter().filter(|i| !i.password && matches!(i.kind, Kind::Edit | Kind::Combo));
    let field = fields.filter_map(|i| i.value.as_deref()).map(str::trim).find(is_full).map(String::from);
    field.or_else(|| {
        let bar = scene.items.iter().filter_map(|i| i.name.split_once(": ")).find(|(word, _)| word.eq_ignore_ascii_case("address"));
        bar.map(|(_, folder)| folder.trim()).filter(is_full).map(String::from)
    })
}

/// The verdict and the cause (1.5, 1.6). `now` is the running clock. An error that starts a check comes
/// back as `Seen(1)`; `Book::may` raises it to `Proven` when the world confirms the need.
pub(crate) fn end(mut what: Try, a: &After, after: Prints, now: f64) -> Attempt {
    let wanted = a.wanted.filter(|(cond, ..)| !proves_nothing(cond));
    let off = wanted.filter(|(.., is)| !is).and_then(|(cond, ..)| distance(cond, a.scene));
    let verdict = judge(&what, a, wanted.map(|(_, before, now)| (before, now)), off, after);
    if let Some((cond, ..)) = wanted {
        what.aim = aim_of(cond, a.scene);
    }
    let (need, sure) = match verdict {
        Verdict::Failed => cause::need_of(&what, a.error, a.blocked),
        Verdict::Refused => (Need::Yes(what.way.clone()), Sure::Proven),
        _ => (Need::NotKnown, Sure::Seen(1)),
    };
    Attempt { step: a.step, what, after, verdict, need, sure, off, error: cut(a.error, 300), at: now, ms: a.ms }
}

/// The table of 1.5: the first row that fits wins.
fn judge(what: &Try, a: &After, wanted: Option<(bool, bool)>, off: Option<f64>, after: Prints) -> Verdict {
    let seen = a.tried.seen;
    if seen == Seen::Refused {
        return Verdict::Refused;
    }
    if a.user || matches!(a.blocked, Some(Blocked::Stopped | Blocked::UserTookOver)) {
        return Verdict::BrokenOff;
    }
    match wanted {
        Some((true, true)) => return Verdict::AlreadyTrue,
        Some((_, true)) => return Verdict::Worked,
        _ => {}
    }
    if seen == Seen::Failed {
        // Something that lasts and ran out of time may still have happened.
        let may_have_happened = what.class != Class::Plain && was_cut_short(a.error, what.class == Class::Once);
        return if may_have_happened { Verdict::Unknown } else { Verdict::Failed };
    }
    if off.is_some() {
        return Verdict::OffBy;
    }
    let changed = has_changed(what, a, after);
    match (changed, wanted) {
        (Some(true), Some(_)) => Verdict::Elsewhere,
        (Some(true), None) if seen == Seen::Partly => Verdict::Elsewhere,
        (Some(true), None) if is_read_back(what) && seen == Seen::Confirmed => Verdict::Worked,
        (Some(true), None) => Verdict::Changed,
        // Whether a mail went out cannot be told from a window that stays as it was.
        (Some(false), _) if what.class == Class::Once => Verdict::Unknown,
        (Some(false), _) => Verdict::NoEffect,
        (None, _) => Verdict::Unknown,
    }
}

/// `is_once` = a mail or a payment, where every doubt counts. Elsewhere the same words are often only the
/// output of a build.
fn was_cut_short(error: &str, is_once: bool) -> bool {
    const CUT: [&str; 6] = ["was not done after", "timed out", "timeout", "broke down in the middle", "connection was reset", "connection reset"];
    const BROKEN: [&str; 17] = [
        "connection was closed", "connection closed",
        "connection was aborted", "connection aborted", "connection was lost", "connection lost", "broken pipe", "unexpected eof", "unexpected end of file", "network error",
        "no response", "did not answer", "did not respond", "bad gateway", "gateway time", "internal server error", "disconnected",
    ];
    let error = error.to_lowercase();
    if CUT.iter().any(|w| error.contains(w)) {
        return true;
    }
    // The number of an answer that may have come after the work was done. 429 and 503 came before it.
    let numbers = ["500", "502", "504"];
    let named = |n: &&str| ["http ", "http/1.1 ", "http/2 ", "status ", "status: ", "status code ", "status code: ", "code ", "code: ", "error ", "error: ", "("].iter().any(|w| error.contains(&format!("{w}{n}")));
    is_once && (BROKEN.iter().any(|w| error.contains(w)) || numbers.iter().any(named))
}

/// Steps whose result the brain reads back itself.
fn is_read_back(what: &Try) -> bool {
    ["set ", "choose ", "toggle ", "open ", "window "].iter().any(|w| what.way.starts_with(w))
}

/// None = nothing can tell.
fn has_changed(what: &Try, a: &After, after: Prints) -> Option<bool> {
    let seen = a.tried.seen;
    let is_done = matches!(seen, Seen::Confirmed | Seen::Partly);
    if what.exact.tool || what.exact.sort != Sort::Doing {
        return is_done.then_some(true);
    }
    if is_done && is_read_back(what) || after.all != what.before.all {
        return Some(true);
    }
    // The picture is the second witness where a window does not list its controls.
    if a.pixels == Some(true) {
        return Some(true);
    }
    if a.scene.window.is_none() || (a.scene.thin && a.pixels.is_none()) || (a.scene.items.is_empty() && a.pixels.is_none()) {
        return None;
    }
    // A bar that shows progress is in no fingerprint, but it is a sign of work.
    let works = is_done && a.scene.items.iter().any(|i| i.kind == Kind::Progress);
    Some(works)
}
