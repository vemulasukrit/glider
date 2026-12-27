//! What people say most when they steer a PC, understood by code alone: searching, sites, typing, keys, controls and
//! windows by name, and several of these in one sentence. A model needs a second for it, this needs none.
//!
//! It only takes what can mean one thing. Everything else is for the model. What it gives back are ordinary steps,
//! so every check that a step of the model goes through holds for these too.

use glider_core::{Item, Kind, Scene, WindowOp};

use crate::instant::{Known, bare, known, known_part};
use crate::lines::{Line, On, Reach, reach};
use crate::look::by_name;
use crate::places;
use crate::words::plain;

/// Words that point at something. Only somebody who sees the screen and knows the talk can tell what.
const POINTS: [&str; 19] = ["it", "that", "this", "these", "those", "them", "him", "her", "one", "same", "there", "here", "something", "anything", "someone", "somebody", "my", "his", "their"];

const BROWSERS: [&str; 6] = ["chrome", "msedge", "firefox", "brave", "opera", "arc"];

const OPENERS: [&str; 27] = [
    "open up ", "open ", "go over to ", "go to ", "take me over to ", "take me to ", "get me to ", "launch ", "bring up ", "pull up ", "start up ", "start ", "load up ", "load ", "fire up ", "head over to ", "head to ", "jump over to ", "jump to ",
    "visit ", "navigate to ", "show me ", "show ", "switch over to ", "switch to ", "hop over to ", "run ",
];

/// "My Gmail", "the YouTube website", "reddit.com".
fn place(name: &str) -> Option<&str> {
    let name = name.strip_prefix("my ").or(name.strip_prefix("the ")).unwrap_or(name);
    let name = [" website", " site", " homepage", " home page", " dot com", ".com"].iter().find_map(|s| name.strip_suffix(s)).unwrap_or(name);
    (!name.is_empty()).then_some(name)
}

fn app_name(name: &str) -> &str {
    match name {
        "edge" | "microsoft edge" => "msedge",
        "google chrome" | "the browser" | "browser" => "chrome",
        "word" | "microsoft word" => "winword",
        "powerpoint" => "powerpnt",
        "file explorer" => "explorer",
        "vs code" | "vscode" | "visual studio code" => "code",
        n => n,
    }
}

/// "Open YouTube and search for red pandas" is one page and not two.
pub fn site_search(text: &str) -> Option<Line> {
    let words = bare(text);
    let rest = after(&words, &OPENERS)?;
    let (name, what) = [" and then ", " then ", " and "].iter().filter_map(|m| rest.split_once(m)).min_by_key(|(n, _)| n.len())?;
    let what = after(what, &["search for ", "search up ", "search ", "look for ", "look up ", "find me ", "find ", "type in ", "type "])?;
    let place = place(name)?;
    places::search(place, "")?;
    let goes_on = [" and ", " then "].iter().any(|m| what.match_indices(m).any(|(at, m)| begins_order(&what[at + m.len()..])));
    (!goes_on && !is_vague(what)).then(|| Line::Open { what: places::search(place, &as_said(text, what)).unwrap_or_default() })
}

/// The few words that `known` lists, for everything that people say instead of them. Small words do not count.
pub fn simpler(words: &str, scene: &Scene) -> Option<&'static str> {
    const SMALL: [&str; 25] = ["the", "a", "an", "this", "that", "my", "me", "it", "here", "please", "pls", "now", "just", "again", "bit", "little", "current", "of", "to", "on", "one", "over", "these", "thing", "i"];
    let all: Vec<&str> = words.split(' ').collect();
    if all.len() > 11 {
        return None;
    }
    if let Some(way) = scrolling(&all) {
        return Some(way);
    }
    let core: Vec<&str> = all.iter().copied().filter(|w| !SMALL.contains(w)).collect();
    let (first, rest) = core.split_first()?;
    let only = |nouns: &[&str]| rest.iter().all(|w| nouns.contains(w));
    // "Go to the next tab", "flip over to the next tab".
    if let [.., which, "tab"] = core[..]
        && core[..core.len() - 2].iter().all(|w| ["go", "switch", "move", "jump", "show", "flip", "take", "hop", "head", "open", "back"].contains(w))
        && (core.len() < 3 || core[0] != "open" || which == "new")
    {
        match which {
            "next" => return Some("next tab"),
            "previous" | "prior" => return Some("previous tab"),
            _ => {}
        }
    }
    let is_browser = scene.window.as_ref().is_some_and(|w| BROWSERS.contains(&w.app.as_str()));
    let is_page = |w: &str| ["page", "text", "everything", "letters", "website", "words"].contains(&w);
    if let ["make", what, size] | ["make", what, size, _] = core[..]
        && is_browser
        && is_page(what)
    {
        match size {
            "bigger" | "larger" => return Some("zoom in"),
            "smaller" => return Some("zoom out"),
            _ => {}
        }
    }
    match core.join(" ").as_str() {
        "close tab" | "shut tab" | "close browser tab" | "get rid tab" | "close down tab" | "close out tab" => return Some("close tab"),
        "reopen tab" | "reopen last tab" | "reopen closed tab" | "reopen last closed tab" | "bring back tab" | "bring back last tab" | "bring back closed tab" | "bring back last closed tab" | "bring back tab closed" | "bring back tab shut" | "reopen tab closed" | "reopen tab shut" | "restore tab"
        | "restore last tab" | "restore closed tab" | "open last closed tab" | "open tab closed" | "get back tab closed" | "get tab closed back" | "bring tab back" | "bring closed tab back" => return Some("reopen tab"),
        "new tab" | "open new tab" | "start new tab" | "make new tab" | "give new tab" | "open another tab" | "open fresh tab" | "get new tab" | "open up new tab" | "add new tab" | "create new tab" => return Some("new tab"),
        "go back" | "go back page" | "go previous page" | "go back previous page" | "back previous page" | "go back last page" | "back page" | "head back" => return Some("go back"),
        "go forward" | "go forward page" | "forward page" | "move forward" => return Some("go forward"),
        "go full screen" | "make full screen" | "make fullscreen" | "go fullscreen" | "make video full screen" | "full screen video" => return Some("full screen"),
        "show desktop" | "go desktop" | "minimize everything" | "minimize all windows" | "minimize all" | "hide everything" | "hide all windows" | "take desktop" => return Some("show desktop"),
        "make window bigger" | "make window full screen" | "make window full size" | "maximize" => return Some("maximize"),
        "hide window" | "put window away" => return Some("minimize"),
        _ => {}
    }
    const PROGRAM: [&str; 5] = ["window", "app", "program", "screen", "browser"];
    Some(match *first {
        "refresh" | "reload" if only(&["page", "site", "website", "tab"]) => "refresh",
        "save" if only(&["file", "document", "doc", "work", "page", "changes", "progress"]) => "save",
        "copy" if only(&["text", "selection", "selected", "highlighted"]) => "copy",
        "cut" if only(&["text", "selection", "selected", "out"]) => "cut",
        "paste" if only(&["text", "clipboard", "in", "what", "copied", "from"]) => "paste",
        "undo" if only(&["last", "change", "step", "typing", "what", "did", "action", "edit"]) && rest != ["what"] => "undo",
        "redo" if only(&["last", "change", "step", "typing", "action", "edit"]) => "redo",
        "select" | "highlight" | "mark" if !rest.is_empty() && rest.iter().any(|w| ["all", "everything", "whole"].contains(w)) && only(&["all", "everything", "whole", "text", "page", "document", "in", "words"]) => "select all",
        "zoom" if rest.contains(&"in") && only(&["in", "more", "some", "page", "further"]) => "zoom in",
        "zoom" if rest.contains(&"out") && only(&["out", "more", "some", "page", "further"]) => "zoom out",
        "minimize" | "minimise" if only(&PROGRAM) => "minimize",
        "maximize" | "maximise" if only(&PROGRAM) => "maximize",
        "close" if !rest.is_empty() && only(&PROGRAM[..3]) => "close window",
        _ => return None,
    })
}

/// "Keep going down a little", "take me all the way back up", "one page down".
fn scrolling(all: &[&str]) -> Option<&'static str> {
    const MOVE: [&str; 16] = ["scroll", "scrolling", "go", "going", "keep", "move", "jump", "take", "get", "bring", "slide", "skip", "page", "scrolled", "head", "moving"];
    const REST: [&str; 43] = [
        "lots", "pls", "loads",
        "down", "up", "top", "bottom", "end", "start", "beginning", "all", "way", "very", "back", "further", "farther", "more", "bit", "little", "some", "lot", "much", "slightly", "tiny", "the", "a", "to", "of", "me", "this", "on", "just", "again", "one", "by",
        "screen", "list", "right", "it", "please", "for", "full", "whole",
    ];
    let has = |any: &[&str]| all.iter().any(|w| any.contains(w));
    if all.len() < 2 || !has(&MOVE) || !all.iter().all(|w| MOVE.contains(w) || REST.contains(w)) {
        return None;
    }
    let (down, up) = (has(&["down"]), has(&["up"]));
    let far = has(&["way"]) && has(&["all"]);
    if has(&["top", "start", "beginning"]) && !down || far && up && !down {
        return Some("go to top");
    }
    if has(&["bottom", "end"]) && !up || far && down && !up {
        return Some("go to bottom");
    }
    let (little, much, page) = (has(&["bit", "little", "slightly", "tiny"]), has(&["lot", "lots", "loads", "much", "way"]), has(&["page", "screen"]) && !has(&["this", "the", "on"]));
    // "Bring up" and "take down" are something else.
    if !has(&["scroll", "scrolling", "scrolled", "go", "going", "move", "moving", "keep", "slide", "skip", "page"]) {
        return None;
    }
    match (down, up) {
        (true, false) => Some(if page { "page down" } else if little { "scroll down a bit" } else if much { "scroll down a lot" } else { "scroll down" }),
        (false, true) => Some(if page { "page up" } else if little { "scroll up a bit" } else if much { "scroll up a lot" } else { "scroll up" }),
        _ => None,
    }
}

/// "Next tab", "scroll down": it can run on the last word, without waiting for a silence. It harms nothing, and if more
/// words come, the rest is made up for.
pub fn is_quick(text: &str, scene: &Scene, pc: bool) -> bool {
    let words = bare(text);
    let has_way = words.split(' ').any(|w| ["down", "up", "left", "right"].contains(&w));
    let is_quick = |l: &Line| match l {
        Line::Scroll { .. } => has_way,
        Line::Open { .. } => false,
        l => reach(l, None) == Reach::Harmless,
    };
    words.contains(' ') && matches!(known_part(text, scene, pc), Some(Known::Lines(l)) if matches!(&l[..], [one] if is_quick(one)))
}

/// "Scroll down", "open YouTube": the same whatever is on the screen, so nobody has to read it first. Reading a full
/// window takes 0.1 to 0.3 seconds.
pub fn needs_no_look(text: &str, scene: &Scene, pc: bool) -> bool {
    let Some(Known::Lines(lines)) = known(text, &Scene::default(), pc) else { return false };
    // "Search for invoices" belongs into the search field, if there is one now.
    let words = bare(text);
    let is_open_search = lines.iter().any(|l| matches!(l, Line::Open { what } if places::is_web_search(what))) && !words.contains("look up") && !words.starts_with("google") && places::searches().iter().all(|(n, _)| !words.contains(n.as_str()));
    let is_alike = |l: &Line| matches!(l, Line::Key { .. } | Line::Scroll { on: None, .. } | Line::Open { .. } | Line::Use { .. });
    // Right after it woke up nobody has looked yet, and the page may be open in some tab.
    let is_blind = scene.window.is_none() && lines.iter().any(|l| matches!(l, Line::Open { what } if places::is_site(what)));
    !is_open_search && !is_blind && lines.iter().all(is_alike) && known(text, scene, pc) == Some(Known::Lines(lines))
}

/// What is left to do when the first words have moved the page already: "scroll down", and then "a bit".
pub fn after_scroll(ran: &Line, lines: &[Line]) -> Option<Vec<Line>> {
    let (Line::Scroll { on: None, down: was, right: 0 }, [first, rest @ ..]) = (ran, lines) else { return None };
    match first {
        Line::Scroll { on: None, down, right: 0 } => {
            let more = (down != was).then(|| Line::Scroll { on: None, down: down - was, right: 0 });
            Some(more.into_iter().chain(rest.iter().cloned()).collect())
        }
        Line::Key { .. } => Some(lines.to_vec()),
        _ => None,
    }
}

/// "Play blinding lights", "search for cheap", "type": the words that are still missing belong to the order.
pub fn may_be_known(text: &str) -> bool {
    let words = bare(text);
    ["play ", "search ", "google ", "look up ", "type ", "undo ", "scroll ", "press ", "save ", "copy ", "paste ", "open ", "click ", "go to ", "show me ", "close ", "find "].iter().any(|s| format!("{words} ").starts_with(s)) && words.split(' ').count() <= 5
}

/// The names of all sites and programs that code knows.
pub fn names() -> impl Iterator<Item = String> {
    places::names().into_iter()
}

/// "Open the timetable", and nothing else: the name of what was opened. For learning where it is.
pub fn opened(words: &str) -> Option<&str> {
    const NONE: [&str; 17] = ["and", "then", "new", "another", "in", "on", "with", "first", "second", "third", "last", "next", "tab", "window", "link", "page", "result"];
    let name = place(after(words, &OPENERS)?)?;
    let is_name = name.split(' ').count() <= 4 && !name.split(' ').any(|w| POINTS.contains(&w) || NONE.contains(&w));
    is_name.then_some(name)
}

/// "Search for owls on birdbase": what was looked for, and where. "" = it was not said.
pub fn searched(words: &str) -> Option<(&str, &str)> {
    let what = after(words, &["do a search for ", "do a web search for ", "run a search for ", "search up ", "search for ", "search ", "look for ", "look up ", "find me ", "play "])?;
    let (what, at) = [" on ", " in ", " at "].iter().filter_map(|m| what.rsplit_once(m)).min_by_key(|(_, at)| at.len()).unwrap_or((what, ""));
    let at = if at.is_empty() { at } else { place(at)? };
    // "Play" alone does not say that a list of finds is wanted.
    let is_order = !what.contains(" and ") && !is_vague(what) && at.split(' ').count() <= 3 && !at.split(' ').any(|w| POINTS.contains(&w)) && (!words.starts_with("play ") || !at.is_empty());
    is_order.then_some((what, at))
}

/// One order. `words` is `bare(text)`.
pub fn one(words: &str, text: &str, scene: &Scene) -> Option<Known> {
    let lines = |l: Vec<Line>| Some(Known::Lines(l));
    if let Some(name) = after(words, &OPENERS) {
        if let Some(l) = open_already(name, scene) {
            return lines(vec![l]);
        }
        if let Some(l) = in_browser(name, scene) {
            return lines(l);
        }
        if let Some(url) = place(name).and_then(places::site) {
            return lines(vec![Line::Open { what: url }]);
        }
        let app = place(name).unwrap_or(name);
        let app = app.strip_suffix(" app").or(app.strip_suffix(" program")).unwrap_or(app);
        // It is open already, so it comes to the front. Whoever wants another one says so.
        if places::is_program(app)
            && let Some(w) = scene.window.iter().chain(&scene.others).find(|w| w.app.trim_end_matches(".exe").eq_ignore_ascii_case(app_name(app)))
        {
            return lines(vec![Line::Window { name: w.title.clone(), op: WindowOp::Focus }]);
        }
        let is_there = scene.others.iter().any(|w| app_name(app) == w.app) || !exactly(scene, app).is_empty();
        if places::is_program(app) && !is_there {
            return lines(vec![Line::Open { what: as_said(text, app) }]);
        }
    }
    key(words).or_else(|| shortcut(words, scene)).or_else(|| typed(words, text)).or_else(|| search(words, text, scene)).or_else(|| control(words, scene)).or_else(|| window(words, scene)).or_else(|| tab(words, scene))
}

/// "Type hello and make it bold" is no text with "and make it bold" at its end.
pub fn swallows(known: &Known, text: &str) -> bool {
    let takes_words = matches!(known, Known::Lines(l) if l.iter().any(|l| matches!(l, Line::Type { .. } | Line::Set { .. }) || matches!(l, Line::Open { what } if what.contains("://"))));
    let low = text.to_ascii_lowercase();
    takes_words && [" and ", " then ", ", "].iter().any(|m| low.match_indices(m).any(|(at, m)| text.get(at + m.len()..).is_some_and(begins_order)))
}

/// Several orders in one sentence, if every one of them is known: "open notepad and type hello".
pub fn chain(text: &str, scene: &Scene, pc: bool) -> Option<Vec<Line>> {
    let (lines, rest) = walk(text, scene, pc)?;
    rest.is_empty().then_some(lines)
}

/// The orders at the beginning that are known and change nothing for good. What is behind them is for the model.
pub fn beginning(text: &str, scene: &Scene, pc: bool) -> Option<Vec<Line>> {
    if let Some(lines) = play(text).or_else(|| new_mail(text, scene)) {
        return Some(lines);
    }
    let (lines, rest) = walk(text, scene, pc)?;
    // Somebody who says "don't" or "if" further on may turn it all round.
    let turns = plain(&rest).split(' ').any(|w| ["not", "don't", "dont", "no", "never", "if", "unless", "instead", "actually", "sorry", "wait", "but"].contains(&w));
    let shows = |l: &Line| matches!(l, Line::Press { on: On::Name { kind: Some(Kind::Link | Kind::Tab | Kind::TreeItem), .. }, .. }) || matches!(l, Line::Press { on: On::Name { name, .. }, .. } if plain(name) == "settings");
    let is_harmless = lines.iter().all(|l| reach(l, None) == Reach::Harmless || shows(l));
    (!rest.is_empty() && !turns && is_harmless).then_some(lines)
}

/// Goes from order to order as long as they are known. Gives back what is left.
fn walk(text: &str, scene: &Scene, pc: bool) -> Option<(Vec<Line>, String)> {
    let mut rest = text.trim().to_string();
    let mut all = Vec::new();
    let mut went = false;
    while !rest.is_empty() {
        let low = rest.to_ascii_lowercase();
        // The longest known piece first: "search for salt and pepper" is one order.
        let mut ends: Vec<(usize, usize)> = [" and then ", ", then ", " then ", ", and ", " and ", ", ", ". ", " ."].iter().flat_map(|m| low.match_indices(m).map(|(at, m)| (at, at + m.len()))).collect();
        ends.push((rest.len(), rest.len()));
        ends.sort_unstable();
        ends.dedup_by_key(|e| e.0);
        let by_sound = |part: &str| crate::misheard::repaired(part, scene).and_then(|better| known_part(&better, scene, pc));
        let order = |to: usize| match known_part(rest.get(..to)?, scene, pc).or_else(|| by_sound(rest.get(..to)?)) {
            Some(k) if swallows(&k, rest.get(..to)?) => None,
            Some(Known::Lines(l)) if !l.is_empty() => Some(l),
            Some(Known::Undo | Known::UndoAll) => Some(vec![Line::Key { combo: "ctrl+z".into(), times: 1 }]),
            _ => None,
        };
        let next_is_order = |from: usize| rest.get(from..).is_some_and(|r| from >= rest.len() || begins_order(r));
        let found = ends.iter().find_map(|&(to, next)| next_is_order(next).then(|| order(to)).flatten().map(|l| (l, next)));
        let Some((lines, next)) = found else { break };
        // The list of controls is the one from before the first step. After a new page is there it says nothing.
        // Only the other tabs are still what they were when one of them is closed.
        let is_tabs = |l: &[Line]| l.iter().all(|l| matches!(l, Line::Press { on: On::Name { kind: Some(Kind::Tab), .. }, .. }) || matches!(l, Line::Key { combo, .. } if combo == "ctrl+w"));
        if went && lines.iter().any(names_control) && !(is_tabs(&all) && is_tabs(&lines)) {
            break;
        }
        // "Open Chrome" with Chrome in front changes nothing.
        let is_there = |l: &Line| matches!(l, Line::Window { name, op: WindowOp::Focus } if scene.window.as_ref().is_some_and(|w| w.title == *name));
        went |= lines.iter().any(|l| !matches!(l, Line::Scroll { .. } | Line::Set { .. } | Line::Toggle { .. }) && !is_there(l));
        all.extend(lines);
        rest = rest.get(next..).unwrap_or_default().trim().to_string();
    }
    (!all.is_empty()).then_some((all, rest))
}

fn names_control(line: &Line) -> bool {
    matches!(line, Line::Press { .. } | Line::Set { .. } | Line::Toggle { .. })
}

/// Behind "and" stands a new order, and not more of the same: "search for cats and dogs".
fn begins_order(text: &str) -> bool {
    const VERBS: [&str; 84] = [
        "open", "type", "press", "click", "scroll", "go", "search", "google", "close", "switch", "copy", "paste", "select", "save", "minimize", "maximize", "play", "find", "write", "send", "delete", "tell", "make",
        "draw", "show", "reply", "refresh", "reload", "undo", "hit", "tap", "take", "put", "create", "add", "remove", "check", "tick", "turn", "mute", "zoom", "set", "start", "look", "explain", "read", "give", "move",
        "drag", "download", "book", "order", "buy", "change", "rename", "attach", "ask", "cut", "bring", "launch", "summarize", "enter", "jump", "head", "pull", "hide", "keep", "view", "visit", "load", "get", "navigate", "run", "highlight", "untick", "uncheck", "restore", "reopen", "fire", "use", "toggle", "shut", "minimise", "maximise",
    ];
    let words = bare(text);
    let first = words.split(' ').next().unwrap_or_default();
    VERBS.contains(&first)
}

fn after<'a>(words: &'a str, starts: &[&str]) -> Option<&'a str> {
    starts.iter().find_map(|s| words.strip_prefix(s)).map(str::trim).filter(|r| !r.is_empty())
}

/// The same words as the user wrote them, with their large letters, commas and all. Only the full stop behind the
/// last one belongs to the order and not to the text.
fn as_said(text: &str, words: &str) -> String {
    let all: Vec<&str> = text.split_whitespace().filter(|w| !plain(w).is_empty()).collect();
    let many = words.split(' ').count();
    let found = all.windows(many.max(1)).rev().find(|w| plain(&w.join(" ")) == words);
    found.map_or_else(|| words.to_string(), |w| w.join(" ").trim_end_matches(['.', ',', ';']).to_string())
}

fn key(words: &str) -> Option<Known> {
    let what = after(words, &["press the ", "press on ", "press ", "hit the ", "hit ", "push the ", "push ", "tap the ", "tap ", "use the ", "key "])?;
    let what = what.strip_suffix(" key").or(what.strip_suffix(" shortcut")).unwrap_or(what);
    let (what, times) = [(" twice", 2), (" two times", 2), (" three times", 3), (" four times", 4), (" five times", 5)].iter().find_map(|(s, n)| what.strip_suffix(s).map(|w| (w, *n))).unwrap_or((what, 1));
    let mut parts = Vec::new();
    for w in what.replace('+', " ").replace("page down", "pagedown").replace("page up", "pageup").replace(" arrow", "").split(' ').filter(|w| !w.is_empty() && *w != "and" && *w != "plus") {
        parts.push(match w {
            "control" | "ctrl" => "ctrl".to_string(),
            "alt" | "shift" | "enter" | "tab" | "space" | "delete" | "backspace" | "up" | "down" | "left" | "right" | "home" | "end" | "pagedown" | "pageup" => w.to_string(),
            "windows" | "win" => "win".to_string(),
            "escape" | "esc" => "escape".to_string(),
            "return" => "enter".to_string(),
            "spacebar" => "space".to_string(),
            f if f.len() > 1 && f.starts_with('f') && f[1..].parse::<u8>().is_ok_and(|n| (1..=12).contains(&n)) => f.to_string(),
            // A single letter alone may be the name of a button.
            c if c.chars().count() == 1 && !parts.is_empty() => c.to_string(),
            _ => return None,
        });
    }
    let holds = |p: &String| ["ctrl", "alt", "shift", "win"].contains(&p.as_str());
    let (last, before) = parts.split_last()?;
    (!holds(last) && before.iter().all(holds)).then(|| Known::Lines(vec![Line::Key { combo: parts.join("+"), times }]))
}

/// The everyday names of shortcuts that are the same nearly everywhere.
fn shortcut(words: &str, scene: &Scene) -> Option<Known> {
    let keys = |all: &[&str]| Some(Known::Lines(all.iter().map(|k| Line::Key { combo: (*k).into(), times: 1 }).collect()));
    let scroll = |down| Some(Known::Lines(vec![Line::Scroll { on: None, down, right: 0 }]));
    let is_browser = scene.window.as_ref().is_some_and(|w| BROWSERS.contains(&w.app.as_str()));
    match words {
        "scroll down more" | "scroll more" | "scroll down again" | "keep scrolling" | "go down" | "move down" | "scroll further" | "scroll further down" | "scroll down some more" | "a bit more" | "more" => return scroll(5),
        "scroll up more" | "scroll up again" | "go up" | "move up" | "scroll further up" | "scroll back up" => return scroll(-5),
        "copy all" | "copy everything" | "copy all of it" | "select all and copy" => return keys(&["ctrl+a", "ctrl+c"]),
        "bold" | "make it bold" | "make that bold" | "make this bold" => return keys(&["ctrl+b"]),
        "italic" | "make it italic" | "make that italic" => return keys(&["ctrl+i"]),
        "underline that" | "underline it" => return keys(&["ctrl+u"]),
        "new line" | "next line" => return keys(&["enter"]),
        "print" | "print this" | "print this page" => return keys(&["ctrl+p"]),
        "new window" | "open a new window" => return keys(&["ctrl+n"]),
        "scroll all the way down" | "go all the way down" | "scroll to the end" | "go to the end" => return keys(&["ctrl+end"]),
        "scroll all the way up" | "go all the way up" | "go to the start" | "go to the beginning" => return keys(&["ctrl+home"]),
        "exit full screen" | "leave full screen" => return keys(&["f11"]),
        _ => {}
    }
    if !is_browser {
        return None;
    }
    if let Some(n) = after(words, &["go to tab ", "switch to tab ", "open tab ", "tab "]).and_then(count).or_else(|| nth_tab(words)) {
        return keys(&[["ctrl+1", "ctrl+2", "ctrl+3", "ctrl+4", "ctrl+5", "ctrl+6", "ctrl+7", "ctrl+8"][n - 1]]);
    }
    match words {
        "new incognito window" | "open incognito" | "open an incognito window" | "incognito" | "new private window" => keys(&["ctrl+shift+n"]),
        "open history" | "show history" | "show my history" => keys(&["ctrl+h"]),
        "open downloads" | "show downloads" | "show my downloads" => keys(&["ctrl+j"]),
        "bookmark this" | "bookmark this page" | "bookmark the page" => keys(&["ctrl+d"]),
        "go to the last tab" => keys(&["ctrl+9"]),
        "previous page" | "go to the previous page" | "go back a page" => keys(&["alt+left"]),
        "duplicate this tab" | "duplicate tab" => keys(&["ctrl+l", "alt+enter"]),
        _ => None,
    }
}

fn count(word: &str) -> Option<usize> {
    let n = ["one", "two", "three", "four", "five", "six", "seven", "eight"].iter().position(|w| *w == word).map(|n| n + 1);
    n.or_else(|| word.parse().ok()).filter(|n| (1..=8).contains(n))
}

fn nth_tab(words: &str) -> Option<usize> {
    let n = after(words, &["go to the ", "switch to the ", "open the ", "the "]).unwrap_or(words).strip_suffix(" tab")?;
    ["first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth"].iter().position(|w| *w == n).map(|n| n + 1)
}

/// "Type hello world". Not "type a nice answer to him": that has to be thought up first.
fn typed(words: &str, text: &str) -> Option<Known> {
    const MADE: [&str; 39] = [
        "reply", "answer", "email", "mail", "message", "letter", "story", "poem", "paragraph", "summary", "essay", "sentence", "sentences", "code", "function", "script", "list", "caption", "response", "note", "article",
        "post", "about", "saying", "says", "telling", "asking", "apology", "description", "title", "joke", "introduction", "bio", "comment", "review", "invitation", "formula", "translation", "out",
    ];
    let what = after(words, &["type in the words ", "type the words ", "type the word ", "type in ", "type out ", "type "])?;
    let all: Vec<&str> = what.split(' ').collect();
    // "Type a note saying ..." tells what to write, "type see you at the mail room" is what to write.
    let begins = ["a", "an", "the", "some", "my", "his", "her", "their", "up", "out", "two", "three", "another", "that", "this", "it", "what", "something", "in"].contains(&all[0]);
    if begins && (all.len() == 1 || all.iter().take(8).any(|w| MADE.contains(w)) || POINTS.contains(&all[0]) && !["my", "this", "that"].contains(&all[0])) {
        return None;
    }
    // "Type see attached, thanks": the thanks are for the letter and not for Glider.
    let said = as_said(text, what);
    let end = text.rfind(said.as_str()).map_or("", |at| &text[at + said.len()..]);
    let more = plain(end);
    let is_letter = !more.is_empty() && !["for me", "for me please", "now", "right now"].contains(&more.as_str());
    let said = if is_letter { format!("{said}{}", end.trim_end().trim_end_matches('.')) } else { said };
    Some(Known::Lines(vec![Line::Type { text: said }]))
}

fn open_at(url: &str, text: &str, what: &str) -> Option<Known> {
    Some(Known::Lines(vec![Line::Open { what: places::filled(url, &as_said(text, what)) }]))
}

fn is_vague(what: &str) -> bool {
    what.is_empty() || what.split(' ').any(|w| POINTS.contains(&w)) || what.split(' ').count() > 14
}

/// "Search for ... on YouTube", "google ...". In a program with one search field the words go there.
fn search(words: &str, text: &str, scene: &Scene) -> Option<Known> {
    const MAIL: [&str; 12] = ["my mail", "my mails", "my email", "my emails", "my inbox", "the mail", "the inbox", "mail", "the emails", "inbox", "emails", "email"];
    let all = places::searches();
    for (name, url) in &all {
        // "Wikipedia search for black holes".
        if let Some(what) = words.strip_prefix(name.as_str()).and_then(|w| w.strip_prefix(" search for ")).filter(|w| !is_vague(w)) {
            return open_at(url, text, what);
        }
    }
    const PAGE: [&str; 7] = ["this page", "the page", "this document", "the document", "here", "this", "page"];
    let open = |url: &str, what: &str| open_at(url, text, what);
    let web = |what: &str| places::search("", &as_said(text, what)).map(|url| Known::Lines(vec![Line::Open { what: url }]));
    if let Some(what) = after(words, &["google search for ", "google for ", "google up ", "google "]).filter(|w| places::site(words).is_none() && !all.iter().any(|(n, _)| *n == words) && !places::is_program(words) && !is_vague(w)) {
        return web(what);
    }
    let what = after(words, &["google search for ", "do a google search for ", "do a web search for ", "do a search for ", "run a search for ", "search up ", "search for ", "search ", "look for ", "look up ", "look on ", "look in ", "look through ", "find me ", "find "])?;
    let is_plain = ["search ", "do a ", "run a "].iter().any(|s| words.starts_with(s));
    // The words, and where to look for them: "cats on youtube", "youtube for cats", "on youtube for cats".
    let place_of = |names: &[&str]| -> Option<&str> {
        let start = what.strip_prefix("on ").or(what.strip_prefix("in ")).or(what.strip_prefix("through ")).unwrap_or(what);
        names.iter().find_map(|name| [" on ", " in ", " with ", " from "].iter().find_map(|m| what.strip_suffix(name).and_then(|w| w.strip_suffix(m))).or_else(|| start.strip_prefix(name).and_then(|w| w.strip_prefix(" for "))))
    };
    let fields: Vec<&Item> = scene.items.iter().filter(|i| i.kind == Kind::Edit && i.enabled && !i.password && plain(&i.name).contains("search") && !plain(&i.name).contains("address")).collect();
    let fill = |what: &str| match fields.as_slice() {
        [one] => {
            let on = On::Name { name: one.name.clone(), kind: Some(Kind::Edit), nth: None };
            Some(Known::Lines(vec![Line::Set { on, text: as_said(text, what) }, Line::Key { combo: "enter".into(), times: 1 }]))
        }
        _ => None,
    };
    for (name, url) in all.iter().filter(|(n, _)| !MAIL.contains(&n.as_str())) {
        if let Some(found) = place_of(&[name.as_str()]).filter(|w| !is_vague(w)) {
            return open(url, found);
        }
    }
    if let Some(found) = place_of(&MAIL).filter(|w| !is_vague(w) && (is_plain || !w.starts_with("the "))) {
        return if fields.iter().any(|f| plain(&f.name).contains("mail")) { fill(found) } else { None };
    }
    let word = what.strip_prefix("the word ").or(what.strip_prefix("the words "));
    let on_page = place_of(&PAGE).or(word);
    if let Some(found) = on_page {
        let found = found.strip_prefix("the word ").or(found.strip_prefix("the words ")).unwrap_or(found);
        let is_word = word.is_some() || is_plain;
        return (is_word && !is_vague(found)).then(|| Known::Lines(vec![Line::Key { combo: "ctrl+f".into(), times: 1 }, Line::Type { text: as_said(text, found) }]));
    }
    if words.starts_with("look up ") && !is_vague(what) && !what.contains(" on ") {
        return web(what);
    }
    // "Find" may mean a file, a fact or a place on this page.
    if !is_plain || is_vague(what) || [" on ", " in ", " from ", " by "].iter().any(|m| format!(" {what} ").contains(m)) {
        return None;
    }
    let is_browser = scene.window.as_ref().is_none_or(|w| BROWSERS.contains(&w.app.as_str()));
    match fields.len() {
        1 => fill(what),
        0 if is_browser || scene.items.is_empty() => web(what),
        _ => None,
    }
}

/// "Write a new email to ...": the empty mail opens while the rest is still being said.
fn new_mail(text: &str, scene: &Scene) -> Option<Vec<Line>> {
    const BUTTONS: [&str; 6] = ["compose", "new mail", "new message", "new email", "compose email", "write"];
    let words = bare(text);
    let rest = after(&words, &["write ", "compose ", "draft ", "start ", "create ", "send ", "make "])?;
    let rest = ["a ", "an ", "the "].iter().find_map(|s| rest.strip_prefix(s)).unwrap_or(rest);
    let rest = rest.strip_prefix("new ").unwrap_or(rest);
    let mut all = rest.split(' ');
    // "Write a mail" may be typed into the open one, and "the email address" is something else.
    if !matches!(all.next(), Some("mail" | "email")) || !matches!(all.next(), None | Some("to" | "for" | "about" | "saying" | "that" | "telling" | "asking")) {
        return None;
    }
    let is_open = scene.items.iter().any(|i| i.kind == Kind::Edit && ["to", "to recipients", "subject", "message body"].contains(&plain(&i.name).as_str()));
    let mut buttons = scene.items.iter().filter(|i| i.kind == Kind::Button && i.enabled && BUTTONS.contains(&plain(&i.name).as_str()));
    let (Some(one), None, false) = (buttons.next(), buttons.next(), is_open) else { return None };
    Some(vec![Line::Press { on: On::Name { name: one.name.clone(), kind: Some(Kind::Button), nth: None }, name: None, button: Default::default(), times: 1, hold: Vec::new() }])
}

/// "Open Gmail" with a Gmail tab somewhere: that one comes to the front, there need not be a second one.
fn open_already(name: &str, scene: &Scene) -> Option<Line> {
    let name = [" in chrome", " in the browser", " in my browser", " in edge"].iter().find_map(|s| name.strip_suffix(s)).unwrap_or(name);
    let name = name.strip_suffix(" tab").or(name.strip_suffix(" window")).unwrap_or(name);
    // "A new Gmail tab", "another YouTube": those are more than one.
    let name = place(name)?;
    places::site(name)?;
    let is = |title: &str| title.split([' ', '\u{a0}']).collect::<Vec<_>>().join(" ").split(" - ").flat_map(|p| p.split(" | ")).any(|p| plain(p) == name);
    let front = scene.window.as_ref()?;
    // It is in front. Whoever says it all the same wants its first page.
    if is(&front.title) {
        return None;
    }
    if let Some(tab) = scene.items.iter().find(|i| i.kind == Kind::Tab && i.enabled && is(&i.name)) {
        return Some(Line::Press { on: On::Name { name: tab.name.clone(), kind: Some(Kind::Tab), nth: None }, name: None, button: Default::default(), times: 1, hold: Vec::new() });
    }
    let there = scene.others.iter().find(|w| is(&w.title))?;
    Some(Line::Window { name: there.title.clone(), op: WindowOp::Focus })
}

/// "Open Gmail in Chrome": the browser that is there comes to the front, and the page opens in it.
fn in_browser(name: &str, scene: &Scene) -> Option<Vec<Line>> {
    let (page, browser) = name.rsplit_once(" in ").or_else(|| name.rsplit_once(" on "))?;
    let app = match browser.strip_prefix("my ").or(browser.strip_prefix("the ")).unwrap_or(browser) {
        "chrome" | "google chrome" => "chrome",
        "edge" | "microsoft edge" => "msedge",
        "firefox" => "firefox",
        "brave" => "brave",
        "browser" => "",
        _ => return None,
    };
    let url = place(page).and_then(places::site)?;
    let open = Line::Open { what: url };
    let is = |w: &glider_core::WindowInfo| w.app.trim_end_matches(".exe").eq_ignore_ascii_case(app);
    if app.is_empty() || scene.window.as_ref().is_some_and(is) {
        return Some(vec![open]);
    }
    let there = scene.others.iter().find(|w| is(w))?;
    Some(vec![Line::Window { name: there.title.clone(), op: WindowOp::Focus }, open])
}

/// "Play ... on" a place that is known: the results at once, and which of them the model decides.
fn play(text: &str) -> Option<Vec<Line>> {
    let words = bare(text);
    let what = after(&words, &["play "])?.to_string();
    let (what, at) = what.rsplit_once(" on ")?;
    if what.split(' ').any(|w| POINTS.contains(&w)) {
        return None;
    }
    Some(vec![Line::Open { what: places::search(at, &as_said(text, what))? }])
}

/// "Switch to Chrome", "close notepad", "minimize spotify": windows that are there.
fn window(words: &str, scene: &Scene) -> Option<Known> {
    const WAYS: [(&str, WindowOp); 26] = [
        ("switch back to ", WindowOp::Focus), ("go over to ", WindowOp::Focus), ("take me to ", WindowOp::Focus), ("take me back to ", WindowOp::Focus), ("jump to ", WindowOp::Focus), ("jump over to ", WindowOp::Focus), ("hop over to ", WindowOp::Focus),
        ("pull up ", WindowOp::Focus), ("head over to ", WindowOp::Focus), ("head to ", WindowOp::Focus), ("hide ", WindowOp::Minimize), ("shut ", WindowOp::Close), ("close down ", WindowOp::Close),
        ("switch over to ", WindowOp::Focus), ("switch to ", WindowOp::Focus), ("go back to ", WindowOp::Focus), ("go to ", WindowOp::Focus), ("show me ", WindowOp::Focus), ("bring up ", WindowOp::Focus),
        ("minimize ", WindowOp::Minimize), ("minimise ", WindowOp::Minimize), ("maximize ", WindowOp::Maximize), ("maximise ", WindowOp::Maximize), ("close ", WindowOp::Close), ("quit ", WindowOp::Close), ("exit ", WindowOp::Close),
    ];
    let (name, op) = WAYS.iter().find_map(|(s, op)| words.strip_prefix(s).map(|n| (n, *op)))?;
    let name = name.strip_prefix("the ").unwrap_or(name);
    let name = name.strip_suffix(" window").or(name.strip_suffix(" app")).unwrap_or(name);
    let app = app_name(name);
    // What is in front already need not come there.
    let all: Vec<_> = scene.others.iter().chain(scene.window.as_ref().filter(|_| op != WindowOp::Focus)).collect();
    let mut fits: Vec<_> = all.iter().filter(|w| w.app == app).collect();
    if fits.is_empty() && name.len() >= 4 && !POINTS.contains(&name) {
        fits = all.iter().filter(|w| plain(&w.title).starts_with(name) || plain(&w.title).ends_with(name)).collect();
    }
    match fits.as_slice() {
        [one] => Some(Known::Lines(vec![Line::Window { name: one.title.clone(), op }])),
        // Several of them: the newest is meant when it only comes to the front.
        [first, ..] if op == WindowOp::Focus => Some(Known::Lines(vec![Line::Window { name: first.title.clone(), op }])),
        _ => None,
    }
}

/// "Close Gmail", "switch to the report tab": a tab of the browser in front, if only one of them has these words.
fn tab(words: &str, scene: &Scene) -> Option<Known> {
    const BROWSERS: [&str; 7] = ["chrome", "msedge", "firefox", "brave", "opera", "arc", "vivaldi"];
    let front = scene.window.as_ref()?;
    if !BROWSERS.contains(&front.app.trim_end_matches(".exe").to_lowercase().as_str()) {
        return None;
    }
    let (name, closes) = match after(words, &["close down ", "close out ", "close ", "shut "]) {
        Some(name) => (name, true),
        None => (after(words, &["switch back to ", "switch over to ", "switch to ", "go back to ", "go to ", "take me back to ", "take me to ", "jump to ", "show me "])?, false),
    };
    let name = ["the ", "my ", "that ", "this "].iter().find_map(|s| name.strip_prefix(s)).unwrap_or(name);
    let said_tab = name.ends_with(" tab");
    let name = name.strip_suffix(" tab").unwrap_or(name);
    let wanted: Vec<&str> = name.split(' ').collect();
    if wanted.len() > 4 || wanted.iter().any(|w| w.len() < 3 || POINTS.contains(w) || ["other", "all", "every", "tabs", "window", "windows", "first", "last", "next", "previous", "and", "new"].contains(w)) {
        return None;
    }
    let mut fits = scene.items.iter().filter(|i| i.kind == Kind::Tab).filter(|i| {
        let title = plain(&i.name.replace([',', '-', ':', '|', '(', ')'], " "));
        wanted.iter().all(|w| title.split(' ').any(|t| t == *w))
    });
    let (one, None) = (fits.next()?, fits.next()) else { return None };
    // A tab inside a page is no tab of the browser. Only in the strip at the top does Ctrl+W close it.
    let is_strip = scene.items.iter().any(|i| i.kind == Kind::Edit && plain(&i.name).starts_with("address") && one.area.y <= i.area.y);
    if closes && !is_strip || !closes && !said_tab && !is_strip {
        return None;
    }
    // Also if it is the open one: another tab may have been closed just before, and then it is not any more.
    let mut lines = vec![Line::Press { on: On::Name { name: one.name.clone(), kind: Some(Kind::Tab), nth: None }, name: None, button: Default::default(), times: 1, hold: Vec::new() }];
    if closes {
        lines.push(Line::Key { combo: "ctrl+w".into(), times: 1 });
    }
    Some(Known::Lines(lines))
}

/// "Go to drafts", "tick remember me", "select dark mode": a control that is there exactly once with exactly this name.
fn control(words: &str, scene: &Scene) -> Option<Known> {
    let press = |i: &Item| Known::Lines(vec![Line::Press { on: On::Name { name: i.name.clone(), kind: Some(i.kind), nth: None }, name: None, button: Default::default(), times: 1, hold: Vec::new() }]);
    let toggle = |i: &Item, to| Known::Lines(vec![Line::Toggle { on: On::Name { name: i.name.clone(), kind: Some(i.kind), nth: None }, to }]);
    let switches = [("untick ", Some(false)), ("uncheck ", Some(false)), ("turn off ", Some(false)), ("switch off ", Some(false)), ("tick ", Some(true)), ("check ", Some(true)), ("turn on ", Some(true)), ("switch on ", Some(true)), ("toggle ", None)];
    if let Some((name, to)) = switches.iter().find_map(|(s, to)| words.strip_prefix(s).map(|n| (n, *to))) {
        let fits: Vec<&Item> = exactly(scene, name).into_iter().filter(|i| matches!(i.kind, Kind::Check | Kind::Radio) || i.can.toggle).collect();
        let only: Vec<&Item> = scene.items.iter().filter(|i| i.kind == Kind::Check && i.enabled).collect();
        let is_only = ["the checkbox", "checkbox", "the box", "the check box", "that box", "this box", "that checkbox"].contains(&name);
        if let ([one], _, _) | ([], [one], true) = (&fits[..], &only[..], is_only) {
            return Some(toggle(one, to));
        }
    }
    let name = after(words, &["go to ", "open the ", "open ", "show me the ", "show me ", "show ", "select ", "choose ", "pick ", "switch to ", "click into ", "click in ", "click on ", "click ", "press ", "tap on ", "tap ", "hit ", "push ", "take me to ", "take me back to ", "go back to ", "go into ", "jump to ", "head to ", "head over to ", "get me to ", "pull up ", "bring up ", "view ", "check ", "look at "])?;
    let is_open = words.starts_with("open ") && !words.starts_with("open the ");
    let fits: Vec<&Item> = exactly(scene, name).into_iter().filter(|i| i.enabled && (i.can.press || matches!(i.kind, Kind::Link | Kind::Tab | Kind::Button | Kind::MenuItem | Kind::TreeItem | Kind::Radio | Kind::Edit))).collect();
    match fits[..] {
        // "Open notes" may be the program as well. Nearly every window has settings of its own, and those are meant.
        [] => row(words, scene).map(press),
        [one] if !is_open || name == "settings" || matches!(one.kind, Kind::Tab | Kind::TreeItem | Kind::Link | Kind::MenuItem) => Some(press(one)),
        _ => None,
    }
}

/// "Open the mail from the bank", "click Ravi's message": every word of it is in one row, and in no other one.
fn row<'a>(words: &str, scene: &'a Scene) -> Option<&'a Item> {
    const NOUNS: [&str; 16] = ["mail", "email", "message", "chat", "conversation", "row", "thread", "video", "result", "link", "file", "folder", "note", "article", "post", "mails"];
    const SMALL: [&str; 9] = ["the", "from", "about", "with", "of", "a", "called", "named", "by"];
    const RANK: [&str; 14] = ["first", "second", "third", "last", "latest", "newest", "next", "previous", "new", "other", "top", "unread", "and", "or"];
    let what = after(words, &["open up ", "open ", "click on ", "click ", "show me ", "show ", "go to ", "go into ", "tap on ", "tap ", "select ", "press "])?;
    let parts: Vec<&str> = what.split(' ').map(|w| w.trim_end_matches("'s")).collect();
    let wanted: Vec<&str> = parts.iter().copied().filter(|w| !NOUNS.contains(w) && !SMALL.contains(w)).collect();
    let is_clear = wanted.iter().all(|w| w.len() >= 3 && !POINTS.contains(w) && !RANK.contains(w));
    if wanted.is_empty() || wanted.len() > 5 || !is_clear || !parts.iter().any(|w| NOUNS.contains(w)) {
        return None;
    }
    let holds = |i: &&Item| {
        let name = plain(&i.name.replace([',', '-', ':', '|'], " "));
        let there: Vec<&str> = name.split(' ').map(|w| w.trim_end_matches("'s")).collect();
        wanted.iter().all(|w| there.contains(w))
    };
    let all: Vec<&Item> = scene.items.iter().filter(|i| i.enabled && matches!(i.kind, Kind::Row | Kind::Item | Kind::Link | Kind::TreeItem | Kind::Cell)).filter(holds).collect();
    // A row and the link in it are the same thing: the first one of them, if one stands in the other.
    let (first, rest) = all.split_first()?;
    let same = |a: &Item, b: &Item| a.area.contains(b.area.center()) && b.area.w > 0;
    rest.iter().all(|i| same(first, i)).then_some(*first)
}

/// The whole name, and nothing else than a count behind it: "Inbox 12", "Drafts (3)".
fn exactly<'a>(scene: &'a Scene, name: &str) -> Vec<&'a Item> {
    let name = ["the ", "my ", "on the ", "all my "].iter().find_map(|s| name.strip_prefix(s)).unwrap_or(name);
    let name = name.rsplit_once(" that says ").map_or(name, |(_, n)| n);
    let short = [" button", " mails", " mail", " emails", " messages", " folders", " list", " link", " tab", " folder", " page", " menu", " option", " checkbox", " box", " field", " section"].iter().find_map(|s| name.strip_suffix(s)).unwrap_or(name);
    let same = |i: &&Item, want: &str| {
        let is = plain(&i.name);
        is == want || is.strip_prefix(want).is_some_and(|r| r.starts_with(' ') && r.chars().all(|c| c.is_ascii_digit() || " (),.+".contains(c)))
    };
    let whole: Vec<&Item> = by_name(scene, name, None).into_iter().filter(|i| same(i, name)).collect();
    if whole.is_empty() { by_name(scene, short, None).into_iter().filter(|i| same(i, short)).collect() } else { whole }
}

#[cfg(test)]
mod tests {
    use glider_core::{Can, WindowInfo};

    use super::*;

    fn scene(app: &str) -> Scene {
        let item = |id, kind, name: &str| Item { id, kind, name: name.into(), enabled: true, can: Can { press: !matches!(kind, Kind::Edit | Kind::Text), ..Can::default() }, ..Item::default() };
        let window = |app: &str, title: &str| WindowInfo { app: app.into(), title: title.into(), ..WindowInfo::default() };
        Scene {
            window: Some(window(app, "Inbox (12) - Gmail - Google Chrome")),
            others: vec![window("spotify", "Spotify Premium"), window("winword", "Report.docx - Word"), window("notepad", "Untitled - Notepad")],
            items: vec![
                item(1, Kind::Link, "Inbox 12"), item(2, Kind::Link, "Drafts (3)"), item(3, Kind::Link, "Sent"), item(4, Kind::Button, "Compose"), item(5, Kind::Edit, "Search mail"), item(6, Kind::Check, "Remember me"),
                item(7, Kind::Button, "Settings"), item(8, Kind::Row, "Maya, Sent you the invoice"), item(9, Kind::Edit, "Address and search bar"),
            ],
            ..Scene::default()
        }
    }

    fn steps(text: &str, app: &str) -> String {
        match known(text, &scene(app), true) {
            Some(Known::Lines(l)) => l.iter().map(ToString::to_string).collect::<Vec<_>>().join(" | "),
            Some(other) => format!("{other:?}"),
            None => "model".into(),
        }
    }

    #[test]
    fn everyday_orders_need_no_model() {
        for (said, does) in [
            ("open YouTube", "open \"https://www.youtube.com\""),
            ("Can you please go to google docs", "open \"https://docs.google.com\""),
            ("open Gmail in Chrome", "open \"https://mail.google.com\""),
            ("open youtube in my browser", "open \"https://www.youtube.com\""),
            ("search for Red pandas on YouTube", "open \"https://www.youtube.com/results?search_query=Red+pandas\""),
            ("search youtube for lo-fi beats", "open \"https://www.youtube.com/results?search_query=lo-fi+beats\""),
            ("Google how tall is the Eiffel Tower", "open \"https://www.google.com/search?q=how+tall+is+the+Eiffel+Tower\""),
            ("search for invoices", "set edit \"Search mail\" \"invoices\" | key enter"),
            ("search for salt and pepper on google", "open \"https://www.google.com/search?q=salt+and+pepper\""),
            ("open notepad and type Hello World", "window \"Untitled - Notepad\" front | type \"Hello World\""),
            ("open notepad, type Dear Sam and press enter", "window \"Untitled - Notepad\" front | type \"Dear Sam\" | key enter"),
            ("type see you at five, Sam and Kim", "type \"see you at five, Sam and Kim\""),
            ("type please see attached, thanks", "type \"please see attached, thanks\""),
            ("Type How are you?", "type \"How are you?\""),
            ("press control shift t", "key ctrl+shift+t"),
            ("hit escape twice", "key escape x2"),
            ("press page down", "key pagedown"),
            ("go to drafts", "press link \"Drafts (3)\""),
            ("open the sent folder", "press link \"Sent\""),
            ("show me the inbox", "press link \"Inbox 12\""),
            ("tick remember me", "toggle checkbox \"Remember me\" on"),
            ("bring up word", "window \"Report.docx - Word\" front"),
            ("switch to spotify", "window \"Spotify Premium\" front"),
            ("switch to word", "window \"Report.docx - Word\" front"),
            ("close notepad", "window \"Untitled - Notepad\" close"),
            ("go to the third tab", "key ctrl+3"),
            ("copy everything", "key ctrl+a | key ctrl+c"),
            ("new tab and search for cheap flights to Goa on google", "key ctrl+t | open \"https://www.google.com/search?q=cheap+flights+to+Goa\""),
            ("scroll down and then go back", "scroll down 5 | key alt+left"),
            ("can you scroll up", "scroll up 5"),
            ("scroll way up", "scroll up 20"),
            ("undo that and save it", "key ctrl+z | key ctrl+s"),
            ("wikipedia search for black holes", "open \"https://en.wikipedia.org/w/index.php?search=black+holes\""),
            ("type my name is Priya", "type \"my name is Priya\""),
            ("keep going down a little", "scroll down 2"),
            ("take me all the way back up", "key ctrl+home"),
            ("open the mail from Maya", "press row \"Maya, Sent you the invoice\""),
            ("open youtube and then search lofi music", "open \"https://www.youtube.com/results?search_query=lofi+music\""),
            ("I want to go to Reddit", "open \"https://www.reddit.com\""),
            ("could you close the tab for me", "key ctrl+w"),
            ("find the word invoice on this page", "key ctrl+f | type \"invoice\""),
        ] {
            assert_eq!(steps(said, "chrome"), does, "{said}");
        }
    }

    #[test]
    fn tabs_are_known_by_their_words() {
        use glider_core::Area;
        let mut s = scene("chrome");
        for i in &mut s.items {
            i.area = Area { x: 0, y: if i.name.starts_with("Address") { 40 } else { 200 }, w: 100, h: 20 };
        }
        let strip = |id, name: &str, on| Item { id, kind: Kind::Tab, name: name.into(), enabled: true, on: Some(on), can: Can { press: true, ..Can::default() }, area: Area { x: 0, y: 5, w: 100, h: 20 }, ..Item::default() };
        s.items.extend([strip(20, "Inbox (12) - Gmail", true), strip(21, "Q3 report - Google Docs", false), strip(22, "Budget - Google Sheets", false)]);
        let does = |text: &str| match known(text, &s, true) {
            Some(Known::Lines(l)) => l.iter().map(ToString::to_string).collect::<Vec<_>>().join(" | "),
            _ => "model".into(),
        };
        assert_eq!(does("close gmail"), "press tab \"Inbox (12) - Gmail\" | key ctrl+w");
        assert_eq!(does(".Close Gmail .Close the report tab"), "press tab \"Inbox (12) - Gmail\" | key ctrl+w | press tab \"Q3 report - Google Docs\" | key ctrl+w");
        assert_eq!(does("close the report tab"), "press tab \"Q3 report - Google Docs\" | key ctrl+w");
        assert_eq!(does("switch over to my report"), "press tab \"Q3 report - Google Docs\"");
        // Two of them have "google", and nobody knows which one "it" or "the other tab" is.
        for text in ["close google", "close it", "close the other tab", "close all tabs", "close the invoice"] {
            assert_eq!(does(text), "model", "{text}");
        }
        assert_eq!(does("close notepad"), "window \"Untitled - Notepad\" close");
    }

    #[test]
    fn what_needs_a_mind_goes_to_the_model() {
        for said in [
            "type a nice reply to maya", "type up a summary of this page", "search for it", "find my latest invoice", "find a good restaurant", "open the latest mail from maya", "open the mail from tom", "write to ravi that friday works",
            "go to the thing we had open", "close that", "press the big blue one", "google that", "open notepad and write a poem about rain", "search for flights and tell me the cheapest", "select the second one",
            "turn on the lights", "switch to the other account", "close all windows", "play something nice", "type it again", "delete all promotional emails", "type hello and make it look fancy", "type see you at five and bring cake",
        ] {
            assert_eq!(steps(said, "chrome"), "model", "{said}");
        }
    }

    #[test]
    fn the_known_beginning_runs_while_the_rest_is_thought_up() {
        let first = |text: &str| beginning(text, &scene("chrome"), true).map(|l| l.iter().map(ToString::to_string).collect::<Vec<_>>().join(" | "));
        assert_eq!(first("open notepad and write a poem about rain").as_deref(), Some("window \"Untitled - Notepad\" front"));
        assert_eq!(first("search for flights to Goa on google and tell me the cheapest").as_deref(), Some("open \"https://www.google.com/search?q=flights+to+Goa\""));
        assert_eq!(first("play blinding lights on youtube").as_deref(), Some("open \"https://www.youtube.com/results?search_query=blinding+lights\""));
        assert_eq!(first("write a new email to uber customer support").as_deref(), Some("press button \"Compose\""));
        assert_eq!(first("write an email to Maya that Friday works").as_deref(), Some("press button \"Compose\""));
        assert_eq!(first("write the email address down").as_deref(), None);
        assert_eq!(first("open notepad and write a poem, no wait, don't").as_deref(), None);
        assert_eq!(first("write a poem").as_deref(), None);
        // Typing is nothing for a beginning: it would be there twice if the model does it as well.
        assert_eq!(first("open notepad and type hello and make it look fancy").as_deref(), None);
    }

    #[test]
    fn only_what_is_the_same_everywhere_needs_no_look() {
        let s = scene("chrome");
        for text in ["scroll down", "open youtube", "go back", "search for red pandas on youtube", "new tab", "press escape"] {
            assert!(needs_no_look(text, &s, true), "{text}");
        }
        for text in ["search for invoices", "go to drafts", "click compose", "open settings", "switch to spotify", "tick remember me", "write a poem"] {
            assert!(!needs_no_look(text, &s, true), "{text}");
        }
    }

    #[test]
    fn in_a_program_without_a_search_field_nothing_is_guessed() {
        let mut s = scene("photoshop");
        s.items.retain(|i| i.kind != Kind::Edit);
        assert_eq!(known("search for invoices", &s, true), None);
    }
}
