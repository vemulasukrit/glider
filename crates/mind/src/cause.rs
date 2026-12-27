//! The tables of MIND.md 1.3, 1.6 and 1.9: from an error to a missing need, from a step to its route
//! and its needs. Pure.

use std::path::PathBuf;

use glider_brain::lines::{Line, On};
use glider_core::{Blocked, Item, Kind};
use serde_json::Value;

use crate::attempt::{By, Met, Need, Route, Scope, Sure, Try};
use crate::fold::{self, Shape};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nature {
    /// Goes away by itself.
    Passing,
    /// Something can be done about it.
    Fixable,
    NeedsUser,
    Lasting,
    /// The model's own slip. Says nothing against the route.
    Slip,
    Unknown,
}

pub fn nature(need: &Need) -> Nature {
    match need {
        Need::Time | Need::Network(_) | Need::Free(_) | Need::Limit(_) => Nature::Passing,
        Need::There(_) | Need::Enabled(_) | Need::Front(_) | Need::Filled(_) | Need::Space(_) => Nature::Fixable,
        Need::SignedIn(_) => Nature::NeedsUser,
        Need::Right { .. } | Need::Program(_) | Need::Offers { .. } | Need::Yes(_) => Nature::Lasting,
        Need::Wording => Nature::Slip,
        Need::NotKnown => Nature::Unknown,
    }
}

/// Whether a missing need of this kind makes an aim impossible, and not only late.
pub fn nature_is_lasting(need: &Need) -> bool {
    nature(need) == Nature::Lasting
}

/// How long a ban with this need lives (1.9). `never` = the user's "no" came with "never".
pub fn scope(need: &Need, never: bool) -> Scope {
    match need {
        Need::Yes(_) if never => Scope::Always,
        Need::Free(_) | Need::Space(_) => Scope::Thing,
        // HTTP 403 closes an address for this task only, and a missing control comes back by itself.
        Need::Right { what, .. } | Need::There(what) if is_file(what) => Scope::Thing,
        Need::Offers { app, .. } if version_of(app).is_some() => Scope::Version,
        Need::Program(_) => Scope::Pc,
        _ => Scope::Moment,
    }
}

/// A full path. Names of controls and addresses are none.
fn is_file(what: &str) -> bool {
    !what.contains('"') && (what.as_bytes().get(1) == Some(&b':') || what.starts_with("\\\\") || what.starts_with('%'))
}

/// `16.0` in `excel@16.0`.
pub fn version_of(app: &str) -> Option<&str> {
    app.split_once('@').map(|(_, version)| version).filter(|v| !v.is_empty())
}

// ---------------------------------------------------------------- from an error to a need

/// What an error text says, before it is known which thing it is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fault {
    Time,
    Network,
    Free,
    There,
    Enabled,
    Front,
    Filled,
    SignedIn,
    Right,
    Space,
    Program,
    Offers,
    Yes,
    Limit,
    Wording,
}

/// Numbers are the same in every language of Windows, so they come first.
const WINDOWS: &[(u32, Fault)] = &[
    (2, Fault::There), (3, Fault::There), (5, Fault::Right), (19, Fault::Right), (32, Fault::Free), (33, Fault::Free), (39, Fault::Space), (50, Fault::Offers),
    (87, Fault::Wording), (112, Fault::Space), (121, Fault::Time), (123, Fault::Wording), (161, Fault::Wording), (1223, Fault::Yes), (1460, Fault::Time),
    (11001, Fault::Network), (12007, Fault::Network),
];

const HTTP: &[(u32, Fault)] = &[
    (400, Fault::Wording), (401, Fault::SignedIn), (403, Fault::Right), (404, Fault::There), (408, Fault::Time), (410, Fault::There), (422, Fault::Wording),
    (429, Fault::Time), (500, Fault::Time), (502, Fault::Time), (503, Fault::Time), (504, Fault::Time),
];

/// Words of Windows, PowerShell, common programs and our own tools. The first line that fits wins, so the
/// sharper ones stand first.
const WORDS: &[(Fault, &[&str])] = &[
    (Fault::Yes, &["cancelled by the user", "canceled by the user", "the user said no"]),
    (Fault::Offers, &[
        "unknown option", "unrecognized option", "unrecognised option", "unrecognized argument", "unknown argument", "invalid option", "unexpected argument", "unknown command",
        "unknown subcommand", "parameter cannot be found", "is not supported", "not implemented", "does not support", "is not a valid subcommand",
    ]),
    (Fault::Program, &[
        "is not recognized as", "command not found", "class not registered", "0x80040154", "is not installed", "there is no program called", "was not found on this pc",
    ]),
    (Fault::Wording, &[
        "parsererror", "unexpected token", "syntaxerror", "syntax error", "missing closing", "missing an argument", "unknown field", "missing field", "invalid type",
        "not valid json", "write it like", "does not read", "say what to", "say which", "say on what", "missing argument", "the string is missing the terminator",
        "is not a name windows accepts", "is missing the",
    ]),
    (Fault::Limit, &["usage limit", "plan limit", "quota exceeded", "out of credits"]),
    (Fault::SignedIn, &["not signed in", "not logged in", "sign in first", "login required", "log in to", "please sign in", "authentication required", "unauthorized (401", "could not read username"]),
    (Fault::Time, &[
        "timed out", "timeout", "not responding", "not answering", "does not react", "does not respond", "too many requests", "temporarily unavailable", "unusually long",
        "was not done after", "try again in a moment", "right now; try again", "service unavailable",
    ]),
    (Fault::Network, &[
        "no route", "could not be resolved", "could not resolve host", "no such host", "network is unreachable", "enotfound", "getaddrinfo", "no internet", "you are offline",
        "unable to connect to the remote server", "connection refused", "connection was reset", "connection reset", "actively refused",
    ]),
    (Fault::Free, &["another program has it open", "being used by another process", "is locked by", "file is in use", "is in use by"]),
    (Fault::Space, &["disk is full", "not enough space", "no space left"]),
    (Fault::Right, &[
        "access is denied", "access denied", "is denied", "permission denied", "does not allow it", "unauthorizedaccess", "forbidden", "write-protected", "read-only file",
        "requires elevation", "runs as administrator",
    ]),
    (Fault::Enabled, &["greyed out", "is disabled"]),
    (Fault::Front, &["is open in front of", "another window covers", "lies over", "came to the front", "come to the front", "keyboard does not go to"]),
    (Fault::Filled, &["is required", "must not be empty", "cannot be empty", "please fill", "please enter"]),
    (Fault::There, &[
        "is not there", "cannot find path", "cannot find the path", "cannot find the file", "does not exist", "no such file", "could not find", "not found", "there is no ", "is gone",
        "is closed", "not on the screen",
    ]),
];

fn fault(error: &str) -> Option<Fault> {
    let text = error.to_lowercase();
    let by_number = |code: u32, table: &[(u32, Fault)]| table.iter().find(|(n, _)| *n == code).map(|(_, f)| *f);
    let windows = || ["os error ", "win32 error ", "system error ", "(error ", "errno "].iter().find_map(|w| number_after(&text, w)).and_then(|n| by_number(n, WINDOWS));
    // Error numbers of Windows inside a COM error: 0x80070005 is 5.
    let com = || text.split("0x8007").nth(1).and_then(|t| u32::from_str_radix(t.get(..4)?, 16).ok()).and_then(|n| by_number(n, WINDOWS));
    let http = || ["http error ", "http/1.1 ", "http/2 ", "http ", "status code ", "status code: ", "status ", "returned error: ", "error: ("].iter().find_map(|w| number_after(&text, w)).and_then(|n| by_number(n, HTTP));
    let words = || WORDS.iter().find(|(_, words)| words.iter().any(|w| text.contains(w))).map(|(f, _)| *f);
    windows().or_else(com).or_else(http).or_else(words)
}

fn number_after(text: &str, word: &str) -> Option<u32> {
    text.match_indices(word).find_map(|(at, _)| {
        let rest = &text[at + word.len()..];
        let end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
        rest[..end].parse().ok()
    })
}

/// The missing need behind an error text or a `Blocked`. A code alone is a strong hint, not a proof.
pub fn need_of(what: &Try, error: &str, blocked: Option<Blocked>) -> (Need, Sure) {
    let need = match blocked {
        Some(Blocked::Admin) => Need::Right { what: what.app.clone(), by: By::Account },
        Some(Blocked::Password) => Need::Yes("typing into a password box".into()),
        Some(Blocked::SecureScreen) => Need::Front("the question of Windows".into()),
        Some(Blocked::Gone) => Need::There(what.object.clone()),
        Some(Blocked::UserTookOver | Blocked::Stopped) => Need::NotKnown,
        None => fault(error).map_or(Need::NotKnown, |f| about(f, what, error)),
    };
    (need, Sure::Seen(1))
}

/// What a dialog says is missing, for the few reasons that code can check afterwards. A dialog often names only
/// the file, so the whole path comes from a field beside it.
pub fn told_by_window(texts: &[&str], fields: &[&str]) -> Option<Need> {
    texts.iter().find_map(|text| {
        let fault = fault(text).filter(|f| matches!(f, Fault::Right | Fault::Free | Fault::Space))?;
        let small = text.to_lowercase();
        let paths = || fields.iter().filter_map(|field| path_in(&format!("\"{field}\"")));
        let is_named = |path: &String| small.contains(&path.rsplit('\\').next().unwrap_or(path).to_lowercase());
        let path = path_in(text).or_else(|| paths().find(is_named)).or_else(|| paths().next())?;
        Some(match fault {
            Fault::Free => Need::Free(path.into()),
            Fault::Space => Need::Space(drive_of(&path)),
            _ => Need::Right { what: path, by: By::Account },
        })
    })
}

/// Which thing is missing: what the error names, else what the step itself was about.
fn about(fault: Fault, what: &Try, error: &str) -> Need {
    let named = path_in(error);
    // The needs of a step stand in the order in which they matter, so the first of a kind is the best guess.
    let own = |pick: &dyn Fn(&Need) -> Option<String>| what.needs.iter().find_map(pick);
    let object = || what.object.clone();
    let host = || own(&|n| if let Need::Network(h) | Need::SignedIn(h) = n { Some(h.clone()) } else { None }).or_else(|| address_in(error)).unwrap_or_else(|| what.site.clone());
    match fault {
        Fault::Time => Need::Time,
        Fault::Network => Need::Network(host()),
        Fault::SignedIn => Need::SignedIn(host()),
        Fault::Limit => Need::Limit(if what.site.is_empty() { first_word(&what.way) } else { what.site.clone() }),
        Fault::Free => Need::Free(named.or_else(|| own(&|n| if let Need::Free(f) = n { Some(f.to_string_lossy().into_owned()) } else { None })).unwrap_or_else(object).into()),
        Fault::There => Need::There(named.or_else(|| own(&|n| if let Need::There(t) = n { Some(t.clone()) } else { None })).unwrap_or_else(object)),
        Fault::Space => {
            let drive = named.as_deref().map(drive_of).or_else(|| own(&|n| if let Need::Space(d) = n { Some(d.clone()) } else { None }));
            Need::Space(drive.unwrap_or_default())
        }
        Fault::Right => {
            let mine = what.needs.iter().find_map(|n| match n {
                Need::Right { what: thing, by } if *thing != what.app => Some((thing.clone(), *by)),
                _ => None,
            });
            let by = mine.as_ref().map_or(By::Account, |(_, by)| *by);
            Need::Right { what: named.or(mine.map(|(thing, _)| thing)).unwrap_or_else(object), by }
        }
        Fault::Program => Need::Program(program_in(error).or_else(|| own(&|n| if let Need::Program(p) = n { Some(p.clone()) } else { None })).unwrap_or_else(object)),
        Fault::Offers => what.needs.iter().find(|n| matches!(n, Need::Offers { .. })).cloned().unwrap_or_else(|| Need::Offers { app: app_of(what), what: what.way.clone() }),
        Fault::Enabled => Need::Enabled(object()),
        Fault::Front => Need::Front(if what.app.is_empty() { object() } else { what.app.clone() }),
        Fault::Filled => Need::Filled(object()),
        Fault::Yes => Need::Yes(what.way.clone()),
        Fault::Wording => Need::Wording,
    }
}

fn first_word(text: &str) -> String {
    text.split(' ').next().unwrap_or_default().to_string()
}

fn app_of(what: &Try) -> String {
    match &what.version {
        Some(version) => format!("{}@{version}", what.app),
        None => what.app.clone(),
    }
}

/// The first full path in a text, in quotes or without spaces.
fn path_in(text: &str) -> Option<String> {
    let quoted = text.split(['\'', '"']).skip(1).step_by(2);
    let words = text.split_whitespace().map(|w| w.trim_matches(['\'', '"', ',', ';', '(', ')', ':', '.']));
    quoted.chain(words).find(|w| w.len() > 3 && w.as_bytes().get(1) == Some(&b':') && w.as_bytes()[0].is_ascii_alphabetic() && !w.contains("://")).map(fold::path)
}

fn address_in(text: &str) -> Option<String> {
    text.split([' ', '\'', '"', '(', ')', ',']).find_map(|w| fold::host(w.trim_end_matches(['.', ':'])))
}

/// `winget` in "winget : The term 'winget' is not recognized as …".
fn program_in(error: &str) -> Option<String> {
    let name = error.split("term '").nth(1).or_else(|| error.split("program called \"").nth(1))?;
    let name = name.split(['\'', '"']).next()?.trim().to_lowercase();
    let name = name.rsplit(['\\', '/']).next()?;
    Some(name.strip_suffix(".exe").unwrap_or(name).to_string()).filter(|n| !n.is_empty())
}

/// `d:` in `d:\a\b.txt`. A folder in the network is its own drive.
pub fn drive_of(path: &str) -> String {
    match path.get(..2) {
        Some(drive) if drive.ends_with(':') => drive.to_lowercase(),
        Some("\\\\") => path.split('\\').take(4).collect::<Vec<_>>().join("\\"),
        _ => String::new(),
    }
}

/// The folder a path lies in.
pub fn folder_of(path: &str) -> Option<&str> {
    let (folder, _) = path.rsplit_once('\\')?;
    // `d:` alone would mean the current folder of the drive.
    if folder.ends_with(':') { path.get(..folder.len() + 1).filter(|f| f.len() < path.len()) } else { Some(folder).filter(|f| f.len() > 2) }
}

/// Finds out how big a wall really is (1.6, "How big is a wall?"): exactly as big as a check confirms. The
/// need comes back as it was if no check can tell.
pub fn proven(need: &Need, probe: &dyn Fn(&Need) -> Met) -> (Need, Sure) {
    let is_missing = |n: &Need| probe(n) == Met::No;
    if let Need::Right { what, .. } = need
        && is_file(what)
    {
        let folder = folder_of(what).unwrap_or(what);
        for by in [By::Account, By::Glider] {
            for thing in [folder, what] {
                let one = Need::Right { what: thing.to_string(), by };
                if is_missing(&one) {
                    return (one, Sure::Proven);
                }
            }
        }
        return (need.clone(), Sure::Seen(1));
    }
    // Nothing that passes by itself, or that is only a slip, is ever a proof.
    let can_be_proven = !matches!(need, Need::Time | Need::Wording | Need::NotKnown);
    (need.clone(), if can_be_proven && is_missing(need) { Sure::Proven } else { Sure::Seen(1) })
}

// ---------------------------------------------------------------- from a step to its route and needs

/// Tools of our own that are not a way to anything: they look, plan or remember.
pub const OWN: [&str; 9] = ["see", "do", "task", "note", "recall", "helper", "timer", "report", "paint"];

/// Which of the really different ways a step is. `item` = the control it is about, if one was found.
pub fn route_of(line: &Line, item: Option<&Item>) -> Route {
    match line {
        Line::Careful(line) => route_of(line, item),
        Line::Use { tool, .. } => match tool.as_str() {
            "files" | "clipboard" => Route::File,
            "shell" | "pc" => Route::Shell,
            "expert" | "measure" => Route::Program,
            "web" | "browser" | "search" | "fetch" => Route::Web,
            "agent" => Route::Other,
            _ => Route::Link,
        },
        Line::Key { .. } | Line::Type { .. } => Route::Keys,
        Line::Ask { .. } => Route::User,
        Line::Open { what } if fold::host(what).is_some() && !is_file(&fold::path(what)) => Route::Web,
        Line::Open { .. } => Route::Other,
        Line::Drag { .. } => Route::Mouse,
        _ if item.is_some_and(|i| matches!(i.kind, Kind::Menu | Kind::MenuItem)) => Route::Menu,
        Line::Press { on: On::Spot(..), .. } if item.is_none() => Route::Mouse,
        _ => Route::Control,
    }
}

/// Everything a step needs, the closest things first: from its route, from the paths, hosts and programs
/// written in it, and from its aims. A proven missing need closes every step that has it in this list.
/// `shown` = the folder or file that a dialog shows as its target; it wins over the aims.
pub fn needs_of(what: &Try, line: &Line, shown: Option<&str>) -> Vec<Need> {
    let mut out = Vec::new();
    match line {
        Line::Careful(line) => return needs_of(what, line, shown),
        Line::Use { tool, input } => of_tool(tool, input, what.route, &mut out),
        Line::Open { what: thing } => of_open(thing, &mut out),
        _ => {
            of_window(what, &mut out);
            // Only a step that writes needs the place that is written to. Looking around stays free.
            if ["save", "make", "change", "delete"].iter().any(|v| what.exact.doing.split(' ').next() == Some(*v)) {
                let aims = [what.aim.as_str(), what.part_aim.as_str()];
                let targets = shown.map_or_else(|| aims.iter().flat_map(|a| paths_in(a)).collect(), |s| vec![fold::path(s)]);
                targets.iter().for_each(|t| to_write(t, By::Account, &mut out));
            }
        }
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|n| seen.insert(n.clone()));
    out
}

fn of_window(what: &Try, out: &mut Vec<Need>) {
    if !what.object.is_empty() {
        out.push(Need::There(what.object.clone()));
        out.push(Need::Enabled(what.object.clone()));
    }
    if matches!(what.route, Route::Keys | Route::Menu | Route::Mouse) {
        out.push(Need::Front(what.app.clone()));
    }
    out.push(Need::Right { what: what.app.clone(), by: By::Account });
}

fn to_write(path: &str, by: By, out: &mut Vec<Need>) {
    out.push(Need::Right { what: path.to_string(), by });
    out.push(Need::Free(PathBuf::from(path)));
    out.push(Need::Space(drive_of(path)));
}

fn of_open(thing: &str, out: &mut Vec<Need>) {
    if fold::is_path(thing) && fold::host(thing).is_none() {
        out.push(Need::There(fold::path(thing)));
    } else if let Some(host) = fold::host(thing) {
        of_address(&fold::address(thing).unwrap_or_default(), host, out);
    } else {
        out.push(Need::Program(fold::name(thing)));
    }
}

fn of_address(address: &str, host: String, out: &mut Vec<Need>) {
    out.push(Need::There(address.to_string()));
    out.push(Need::Right { what: address.to_string(), by: By::Account });
    out.push(Need::Network(host.clone()));
    out.push(Need::SignedIn(host));
}

fn of_tool(tool: &str, input: &Value, route: Route, out: &mut Vec<Need>) {
    let shapes = fold::tool(tool, input);
    for shape in &shapes {
        // Glider's own files and commands. A program that it steers may be allowed where Glider is not.
        let by = if matches!(route, Route::File | Route::Shell) { By::Glider } else { By::Account };
        let last = shape.objects.len().saturating_sub(1);
        for (n, object) in shape.objects.iter().enumerate() {
            if let Some(host) = fold::host(object).filter(|_| !is_file(object)) {
                of_address(object, host, out);
                continue;
            }
            if !fold::is_path(object) {
                continue;
            }
            let is_copy = shape.object() != shape.objects[0];
            match shape.verb {
                // The source of a copy is only read. A pair of a move is written on both sides.
                "make" if is_copy && n < last => out.push(Need::There(object.clone())),
                "make" | "save" => to_write(object, by, out),
                "delete" => {
                    out.push(Need::There(object.clone()));
                    out.push(Need::Right { what: object.clone(), by });
                    out.push(Need::Free(PathBuf::from(object)));
                }
                "change" => {
                    if n == 0 {
                        out.push(Need::There(object.clone()));
                    }
                    to_write(object, by, out);
                }
                _ => out.push(Need::There(object.clone())),
            }
        }
        if tool == "shell" {
            out.push(Need::Program(shape.program.clone()));
            out.push(Need::Offers { app: shape.program.clone(), what: shape.key() });
        }
    }
    if tool == "shell" {
        out.extend(steered(input["command"].as_str().unwrap_or_default()).map(Need::Program));
    }
    if tool == "expert"
        && let Some(program) = input["program"].as_str()
    {
        out.push(Need::Program(fold::name(program)));
    }
    if !matches!(route, Route::File | Route::Shell | Route::Program) {
        out.push(Need::SignedIn(tool.to_string()));
        out.push(Need::Network(String::new()));
    }
}

/// The programs that a command line steers from outside: `New-Object -ComObject Excel.Application` needs Excel
/// just like a step in Excel itself.
fn steered(line: &str) -> impl Iterator<Item = String> {
    let line = line.to_lowercase();
    let mut out = Vec::new();
    for (at, _) in line.match_indices(".application") {
        let name: String = line[..at].chars().rev().take_while(char::is_ascii_alphanumeric).collect::<Vec<_>>().into_iter().rev().collect();
        // Shell.Application is Windows itself.
        if line.contains("comobject") && !name.is_empty() && name != "shell" {
            out.push(name);
        }
    }
    out.into_iter()
}

/// The files and folders in the text of a check: `file "D:\a\report.pdf" exists`.
pub fn paths_in(aim: &str) -> Vec<String> {
    let quoted = aim.split('"').skip(1).step_by(2);
    let bare = aim.split(' ').filter(|w| !w.contains('"'));
    let full = |w: &&str| w.as_bytes().get(1) == Some(&b':') && w.as_bytes()[0].is_ascii_alphabetic() || w.starts_with("\\\\") || w.starts_with('~') || w.starts_with('%');
    quoted.chain(bare).filter(full).map(fold::path).collect()
}

/// Whether a ban with one need says anything about a step with another one. Only a right reaches further
/// than its own thing: into the folder, and from everybody to Glider.
pub fn covers(ban: &Need, step: &Need) -> bool {
    match (ban, step) {
        (Need::Right { what: closed, by: whom }, Need::Right { what: wanted, by }) => (*whom == By::Account || *by == By::Glider) && is_inside(wanted, closed),
        (Need::Network(all), Need::Network(_)) if all.is_empty() => true,
        (Need::Offers { app: a, what: x }, Need::Offers { app: b, what: y }) => x == y && a.split('@').next() == b.split('@').next(),
        _ => ban == step,
    }
}

/// Whether the check behind the ban was about exactly this thing. Rights of folders further down may be others.
pub fn speaks_for(ban: &Need, step: &Need) -> bool {
    match (ban, step) {
        (Need::Right { what: closed, .. }, Need::Right { what: wanted, .. }) => closed == wanted || folder_of(wanted) == Some(closed),
        _ => true,
    }
}

fn is_inside(path: &str, folder: &str) -> bool {
    path == folder || (is_file(folder) && path.strip_prefix(folder).is_some_and(|rest| rest.starts_with('\\') || folder.ends_with('\\')))
}

/// The same spelling for a need that was read from a card.
pub fn tidy(need: Need) -> Need {
    let path = |t: String| if fold::is_path(&t) && !t.contains('"') && fold::host(&t).is_none() { fold::path(&t) } else { t };
    match need {
        Need::Right { what, by } => Need::Right { what: path(what), by },
        Need::There(what) => Need::There(path(what)),
        Need::Free(file) => Need::Free(fold::path(&file.to_string_lossy()).into()),
        Need::Space(drive) => Need::Space(drive.trim_end_matches('\\').to_lowercase()),
        Need::Program(name) => Need::Program(name.to_lowercase()),
        other => other,
    }
}

// ---------------------------------------------------------------- in words

/// Paths are compared in small letters. For people the drive gets its big one back.
fn shown(what: &str) -> String {
    if what.is_empty() {
        return "it".into();
    }
    match what.split_at_checked(1) {
        Some((drive, rest)) if rest.starts_with(':') => format!("{}{rest}", drive.to_uppercase()),
        _ => what.to_string(),
    }
}

/// The need in words: "C:\Program Files cannot be written". Used in `FAILED:`, on cards and in speech.
pub fn says(need: &Need) -> String {
    match need {
        Need::Time => "it did not answer in time".into(),
        Need::Network(host) if host.is_empty() => "there is no network".into(),
        Need::Network(host) => format!("{host} cannot be reached"),
        Need::Free(file) => format!("{} is in use", shown(&file.to_string_lossy())),
        Need::There(what) => format!("{} is not there", shown(what)),
        Need::Enabled(what) => format!("{} is greyed out", shown(what)),
        Need::Front(what) => format!("{} is not in front", shown(what)),
        Need::Filled(what) => format!("{} is empty", shown(what)),
        Need::SignedIn(site) => format!("{} needs a sign-in", shown(site)),
        Need::Right { what, by: By::Account } if is_file(what) => format!("{} cannot be written", shown(what)),
        Need::Right { what, by: By::Account } if what.contains(['.', '/']) => format!("{what} is forbidden"),
        Need::Right { what, by: By::Account } => format!("{} runs as administrator", shown(what)),
        Need::Right { what, by: By::Glider } => format!("Windows does not let Glider write {}", shown(what)),
        Need::Space(drive) => format!("{} is full", shown(drive)),
        Need::Program(name) => format!("{} is not installed", shown(name)),
        Need::Offers { app, what } => format!("{} does not offer {what}", shown(app)),
        Need::Yes(what) => format!("the user said no to {what}"),
        Need::Limit(service) => format!("the limit of {} is reached", shown(service)),
        Need::Wording => "it was written wrong".into(),
        Need::NotKnown => "nothing happened".into(),
    }
}

/// What must change, after "opens when": "the folder can be written".
pub fn opens(need: &Need) -> String {
    match need {
        Need::Time => "it answers again".into(),
        Need::Network(_) => "the network is back".into(),
        Need::Free(_) => "the file is free".into(),
        Need::There(_) => "it is there".into(),
        Need::Enabled(_) => "it can be pressed".into(),
        Need::Front(_) => "it is in front".into(),
        Need::Filled(_) => "it has a value".into(),
        Need::SignedIn(_) => "the user has signed in".into(),
        Need::Right { what, .. } if is_file(what) => "it can be written".into(),
        Need::Right { .. } => "Windows allows it".into(),
        Need::Space(_) => "there is space".into(),
        Need::Program(_) => "it is installed".into(),
        Need::Offers { .. } => "the version changes".into(),
        Need::Yes(_) => "the user says so".into(),
        Need::Limit(_) => "the limit is reset".into(),
        Need::Wording => "it is written right".into(),
        Need::NotKnown => "something changes there".into(),
    }
}

/// The good news, after a check: "C:\Program Files can be written now".
pub fn is_met(need: &Need) -> String {
    match need {
        Need::Free(file) => format!("{} is free now", shown(&file.to_string_lossy())),
        Need::There(what) => format!("{} is there now", shown(what)),
        Need::Right { what, .. } if is_file(what) => format!("{} can be written now", shown(what)),
        Need::Space(drive) => format!("{} has space again", shown(drive)),
        Need::Program(name) => format!("{} is installed now", shown(name)),
        Need::Offers { app, .. } => format!("{} has another version now", shown(app.split('@').next().unwrap_or(app))),
        Need::Network(_) => "the network is back".into(),
        other => format!("now {}", opens(other)),
    }
}

/// The names of the commands that a line runs, for its display. Text inside is left out.
pub fn command_words(shapes: &[Shape]) -> String {
    shapes.iter().map(Shape::key).collect::<Vec<_>>().join(" + ")
}

#[cfg(test)]
mod tests {
    use glider_brain::lines::{Reach, read_line};

    use super::*;
    use crate::attempt::Prints;

    fn a_try(line: &str, app: &str) -> Try {
        let line = read_line(line).unwrap();
        let scene = glider_core::Scene::default();
        let words = line.to_string();
        let step = glider_brain::mind::Step { goal: 1, line: &line, words: &words, app, reach: Reach::Lasting, scene: &scene, item: None, risk: None, about: "" };
        crate::attempt::begin(&step, &crate::attempt::Spot::default(), Prints::default())
    }

    fn need(line: &str, error: &str) -> Need {
        need_of(&a_try(line, "excel"), error, None).0
    }

    fn right(what: &str, by: By) -> Need {
        Need::Right { what: what.into(), by }
    }

    #[test]
    fn a_command_that_steers_a_program_needs_it() {
        let of = |line: &str| steered(line).collect::<Vec<_>>();
        assert_eq!(of("$x = New-Object -ComObject Excel.Application; $x.Quit()"), ["excel"]);
        assert_eq!(of("(New-Object -ComObject 'Word.Application').Documents.Open('D:\\a.docx')"), ["word"]);
        assert!(of("New-Object -ComObject Shell.Application").is_empty() && of("type D:\\my.application").is_empty());
    }

    #[test]
    fn a_dialog_that_names_only_the_file_gets_the_path_from_the_field() {
        let field = ["C:\\Program Files\\Notes\\notes.txt"];
        let need = told_by_window(&["Save as", "notes.txt: Windows does not allow it."], &field);
        assert!(matches!(&need, Some(Need::Right { what, .. }) if what.eq_ignore_ascii_case(field[0])), "{need:?}");
        assert_eq!(told_by_window(&["Access is denied"], &["hello"]), None, "nobody knows to what");
        assert_eq!(told_by_window(&["Saved"], &field), None);
    }

    #[test]
    fn errors_name_the_need_that_is_missing() {
        let write = r#"use files {"do":"write","path":"D:\\out\\a.txt"}"#;
        let copy = r#"use shell {"command":"copy a.txt 'C:\\Program Files\\b.txt'"}"#;
        let run = r#"use shell {"command":"winget install x --quiet"}"#;
        let web = "open \"https://shop.example.com/a\"";
        for (line, error, wanted) in [
            (write, "a.txt: Windows does not allow it.", right("d:\\out\\a.txt", By::Glider)),
            (write, "a.txt: Another program has it open. (error 32)", Need::Free("d:\\out\\a.txt".into())),
            (write, "a.txt: The disk is full.", Need::Space("d:".into())),
            (write, "Das System kann den angegebenen Pfad nicht finden. (os error 3)", Need::There("d:\\out\\a.txt".into())),
            (write, "unknown field `x`", Need::Wording),
            (write, "something nobody has seen before", Need::NotKnown),
            (copy, "It ended with code 1.\nAccess to the path 'C:\\Program Files\\b.txt' is denied.", right("c:\\program files\\b.txt", By::Glider)),
            (run, "winget : The term 'winget' is not recognized as the name of a cmdlet", Need::Program("winget".into())),
            (run, "COM error 0x80070005", right("press", By::Glider)),
            (web, "https://shop.example.com/a answered with HTTP 404 (Not Found)", Need::There("shop.example.com/a".into())),
            (web, "HTTP 403", right("shop.example.com/a", By::Account)),
            (web, "HTTP 401", Need::SignedIn("shop.example.com".into())),
            (web, "HTTP 429", Need::Time),
            (web, "The remote name could not be resolved: 'shop.example.com'", Need::Network("shop.example.com".into())),
            (web, "the operation timed out", Need::Time),
        ] {
            let found = need(line, error);
            if error.contains("0x8007") {
                assert!(matches!(found, Need::Right { .. }), "{found:?}");
            } else {
                assert_eq!(found, wanted, "{error}");
            }
        }
        assert!(matches!(need(run, "Unknown option --quiet"), Need::Offers { app, .. } if app == "winget"));
        let blocked = |b| need_of(&a_try("press \"Save\"", "regedit"), "", Some(b)).0;
        assert_eq!(blocked(Blocked::Admin), right("regedit", By::Account));
        assert_eq!(blocked(Blocked::UserTookOver), Need::NotKnown);
    }

    #[test]
    fn the_route_is_what_is_really_used() {
        for (line, route) in [
            (r#"use files {"do":"list"}"#, Route::File),
            (r#"use shell {"command":"dir"}"#, Route::Shell),
            (r#"use expert {"program":"blender"}"#, Route::Program),
            (r#"use notion_search {"query":"x"}"#, Route::Link),
            ("key ctrl+s", Route::Keys),
            ("type \"x\"", Route::Keys),
            ("open \"https://example.com\"", Route::Web),
            ("open \"notepad\"", Route::Other),
            ("press \"Save\"", Route::Control),
            ("press @10,10", Route::Mouse),
            ("! press \"Save\"", Route::Control),
        ] {
            assert_eq!(route_of(&read_line(line).unwrap(), None), route, "{line}");
        }
        let menu = Item { kind: Kind::MenuItem, ..Item::default() };
        assert_eq!(route_of(&read_line("press 4").unwrap(), Some(&menu)), Route::Menu);
    }

    #[test]
    fn a_step_knows_what_it_needs() {
        let copy = a_try(r#"use shell {"command":"Copy-Item D:\\a.txt E:\\out\\b.txt"}"#, "");
        for wanted in [Need::There("d:\\a.txt".into()), right("e:\\out\\b.txt", By::Glider), Need::Space("e:".into()), Need::Program("copy-item".into())] {
            assert!(copy.needs.contains(&wanted), "{wanted:?} is not in {:?}", copy.needs);
        }
        assert!(!copy.needs.iter().any(|n| matches!(n, Need::Right { what, .. } if what.starts_with("d:"))), "the source is only read");
        let read = a_try(r#"use files {"do":"read","path":"D:\\a.txt"}"#, "");
        assert!(read.needs.iter().all(|n| !matches!(n, Need::Right { .. } | Need::Free(_))), "{:?}", read.needs);
        let expert = a_try(r#"use expert {"program":"Excel","script":"x"}"#, "");
        assert!(expert.needs.contains(&Need::Program("excel".into())));
    }

    #[test]
    fn a_wall_covers_what_lies_inside_and_nothing_else() {
        let account = |what| right(what, By::Account);
        let glider = |what| right(what, By::Glider);
        assert!(covers(&account("c:\\program files"), &account("c:\\program files\\a\\b.txt")));
        assert!(covers(&account("c:\\program files"), &glider("c:\\program files\\a.txt")), "closed to everybody is closed to Glider");
        assert!(!covers(&glider("d:\\docs"), &account("d:\\docs\\a.txt")), "Word may be allowed");
        assert!(!covers(&account("c:\\program files"), &account("c:\\program files (x86)\\a.txt")));
        assert!(!covers(&account("c:\\a\\b.txt"), &account("c:\\a")));
        assert!(covers(&Need::Network(String::new()), &Need::Network("example.com".into())));
        assert!(speaks_for(&account("d:\\a"), &account("d:\\a\\b.txt")) && !speaks_for(&account("d:\\a"), &account("d:\\a\\b\\c.txt")));
    }

    #[test]
    fn folders_and_drives_are_read_from_a_path() {
        assert_eq!([folder_of("d:\\a\\b.txt"), folder_of("d:\\a"), folder_of("d:\\"), folder_of("a.txt")], [Some("d:\\a"), Some("d:\\"), None, None]);
        assert_eq!([drive_of("d:\\a"), drive_of("\\\\pc\\share\\a\\b"), drive_of("a")], ["d:".to_string(), "\\\\pc\\share".into(), String::new()]);
        assert_eq!(paths_in("file \"D:\\my files\\A.pdf\" exists"), ["d:\\my files\\a.pdf"]);
        assert_eq!(paths_in("save d:\\a.txt"), ["d:\\a.txt"]);
        assert!(paths_in("text \"saved\"").is_empty());
    }

    #[test]
    fn every_need_can_be_said() {
        let all = [
            Need::Time, Need::Network(String::new()), Need::Network("a.com".into()), Need::Free("d:\\a".into()), Need::There("x".into()), Need::Enabled("x".into()), Need::Front("x".into()),
            Need::Filled("x".into()), Need::SignedIn("a.com".into()), right("d:\\a", By::Account), right("d:\\a", By::Glider), right("a.com/x", By::Account), right("regedit", By::Account),
            Need::Space("d:".into()), Need::Program("git".into()), Need::Offers { app: "git@2".into(), what: "x".into() }, Need::Yes("x".into()), Need::Limit("x".into()), Need::Wording, Need::NotKnown,
        ];
        for need in all {
            for text in [says(&need), opens(&need), is_met(&need)] {
                assert!(!text.is_empty() && text.len() < 80 && !text.contains("  "), "{need:?}: {text}");
            }
        }
        assert_eq!(says(&right("c:\\program files", By::Account)), "C:\\program files cannot be written");
        assert_eq!(tidy(right("C:/Program Files/", By::Account)), right("c:\\program files", By::Account));
    }
}
