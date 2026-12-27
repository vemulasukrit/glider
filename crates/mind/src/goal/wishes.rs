//! What code understands of the user's words without a model: stop and change, limits, whether it is a job,
//! and which wishes no check covers (MIND.md 4.1, 4.3, 4.7). Word lists for English. In doubt the words are
//! kept as they are and nothing else happens.

use crate::check::Check;
use crate::memory::{Does, Rule};
use crate::tuning::cut;

/// What new words of the user do to a running goal (4.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Words {
    Addition,
    Change,
    Stop,
    Pause,
}

/// Small words that say nothing about what a sentence is about.
const FILL: [&str; 64] = [
    "the", "and", "then", "with", "from", "into", "that", "this", "these", "those", "them", "they", "there", "for", "you", "your", "our", "his",
    "her", "its", "are", "was", "were", "has", "have", "had", "will", "can", "could", "would", "should", "please", "now", "just", "also", "all",
    "every", "each", "one", "ones", "any", "some", "not", "but", "out", "put", "get", "make", "use", "take", "what", "when", "where", "which", "who",
    "how", "about", "after", "before", "too", "very", "more", "part", "new",
];

/// Words in front of an order that change nothing.
const POLITE: [&str; 14] = ["please", "ok", "okay", "hey", "glider", "now", "just", "so", "and", "um", "uh", "well", "no", "oh"];

/// Small letters, no marks, without polite words at both ends.
fn bare(text: &str) -> String {
    let mut words = words_of(text);
    while words.first().is_some_and(|w| POLITE.contains(&w.as_str())) {
        words.remove(0);
    }
    while words.last().is_some_and(|w| POLITE.contains(&w.as_str())) {
        words.pop();
    }
    words.join(" ")
}

/// Small words without the marks around them. `don’t` and `dont` become `don't`.
fn words_of(text: &str) -> Vec<String> {
    let text = text.to_lowercase().replace('’', "'");
    let words = text.split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()));
    words.filter(|w| !w.is_empty()).map(|w| if w == "dont" { "don't".into() } else { w.to_string() }).collect()
}

/// The words that carry the meaning.
fn meaningful(text: &str) -> Vec<String> {
    words_of(text).into_iter().filter(|w| w.chars().count() >= 3 && !FILL.contains(&w.as_str())).collect()
}

pub fn share_a_word(a: &str, b: &str) -> bool {
    let b = meaningful(b);
    // "invoice" and "invoices"
    let same = |x: &str, y: &str| x.trim_end_matches('s') == y.trim_end_matches('s');
    meaningful(a).iter().any(|x| b.iter().any(|y| same(x, y)))
}

/// Whether a text names one of these things.
pub fn names(text: &str, things: &str) -> bool {
    share_a_word(text, things)
}

/// Sentences with their marks. A dot inside `all.pdf` or `10.5` ends nothing.
fn sentences(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut from = 0;
    let mut letters = text.char_indices().peekable();
    while let Some((at, c)) = letters.next() {
        let last = letters.peek().is_none_or(|(_, next)| next.is_whitespace());
        if c == '\n' || (matches!(c, '.' | '!' | '?' | ';') && last) {
            out.push(&text[from..at + c.len_utf8()]);
            from = at + c.len_utf8();
        }
    }
    out.push(&text[from..]);
    out.into_iter().map(str::trim).filter(|s| !s.is_empty()).collect()
}

// ---------------------------------------------------------------- stop, wait, change

pub fn meaning(words: &str) -> Words {
    match bare(words).as_str() {
        "stop" | "stop it" | "stop that" | "stop this" | "stop everything" | "cancel" | "cancel it" | "cancel that" | "abort" | "quit" | "never mind"
        | "nevermind" | "forget it" | "leave it" => return Words::Stop,
        "wait" | "wait a second" | "wait a minute" | "wait a moment" | "pause" | "pause it" | "hold on" | "hang on" | "one moment" | "one second"
        | "give me a second" | "give me a minute" => return Words::Pause,
        _ => {}
    }
    let small = format!(" {} ", words_of(words).join(" "));
    let says = |what: &[&str]| what.iter().any(|w| small.contains(w));
    let change = says(&[" instead ", " change it to ", " change that to ", " change this to ", " no longer "]);
    if change || takes_back(words) || replaced(words).is_some() { Words::Change } else { Words::Addition }
}

/// "Forget that", "scratch that", also with something behind a comma. "Forget that she moved" is something else.
pub fn takes_back(words: &str) -> bool {
    let first = words.split([',', '.', '!', ';', '\n']).find(|part| !bare(part).is_empty()).unwrap_or_default();
    matches!(bare(first).as_str(), "forget that" | "forget what i said" | "scratch that" | "ignore that" | "take that back" | "strike that" | "i take that back")
}

/// What is no longer wanted: X in "not X but Y", "Y instead of X" and "Y rather than X".
pub fn replaced(words: &str) -> Option<String> {
    let all = words_of(words);
    let after = |first: &str, second: &str| all.windows(2).position(|w| w[0] == first && w[1] == second).map(|at| at + 2);
    if let Some(at) = after("instead", "of").or_else(|| after("rather", "than")) {
        return Some(all[at..].iter().take(4).cloned().collect::<Vec<_>>().join(" ")).filter(|x| !x.is_empty());
    }
    let not = all.iter().position(|w| w == "not")? + 1;
    let but = not + all[not..].iter().position(|w| w == "but")?;
    let fits = (1..=4).contains(&(but - not)) && !matches!(all[not].as_str(), "only" | "sure" | "just" | "bad" | "yet" | "now" | "really" | "so" | "too");
    fits.then(|| all[not..but].join(" "))
}

// ---------------------------------------------------------------- limits

/// The kinds of steps a limit can close, as the record calls them, with the beginnings of their verbs.
const KINDS: [(&str, &[&str]); 4] = [
    ("kind send", &["send", "mail", "email", "e-mail", "post", "publish", "submit", "reply", "share", "forward", "message"]),
    ("kind pay", &["pay", "buy", "order", "purchase", "book"]),
    ("kind delete", &["delete", "remove", "erase", "trash", "recycle"]),
    ("kind install", &["install", "download"]),
];

/// Verbs that only matter together with a place: closing every change would end all work.
const CHANGES: [&str; 6] = ["change", "edit", "modify", "save", "write", "overwrite"];

/// The forms of a verb: send, sends, sending, sent is left out on purpose ("the mail I sent").
fn is_verb(word: &str, verb: &str) -> bool {
    word == verb || word.strip_prefix(verb).is_some_and(|end| matches!(end, "s" | "ing" | "ting")) || (verb.ends_with('e') && word == format!("{}ing", &verb[..verb.len() - 1]))
}

fn changes(words: &[String]) -> bool {
    words.iter().any(|w| CHANGES.iter().any(|v| is_verb(w, v)))
}

fn kinds(words: &[String]) -> Vec<&'static str> {
    KINDS.iter().filter(|(_, verbs)| words.iter().any(|w| verbs.iter().any(|v| is_verb(w, v)))).map(|(kind, _)| *kind).collect()
}

/// Where in the words something is forbidden or narrowed. The text says whether it is a clear "no".
fn forbidden_at(words: &[String]) -> Option<(usize, bool)> {
    const NOT_ORDERS: [&str; 16] = ["i", "we", "they", "you", "it", "that", "this", "he", "she", "who", "why", "which", "if", "people", "these", "those"];
    const NO_LIMIT: [&str; 11] = ["forget", "worry", "mind", "hesitate", "know", "think", "stop", "need", "care", "bother", "have"];
    let next = |at: usize| words.get(at).map_or("", String::as_str);
    (0..words.len()).find_map(|at| {
        let (length, no) = match (next(at), next(at + 1)) {
            ("don't" | "never" | "avoid" | "without", _) => (1, true),
            ("do" | "must" | "may" | "should", "not") => (2, true),
            ("mustn't" | "shouldn't", _) => (1, true),
            ("only" | "except" | "unless", _) => (1, false),
            ("at", "most") | ("no" | "not", "more") => (2, false),
            _ => return None,
        };
        let who = at.checked_sub(1).map_or("", next);
        // "I don't know" is no order. "You must not" is one.
        // "It does not open" tells something, "export it without paying" does not.
        let told = no && next(at) != "without" && NOT_ORDERS.contains(&who) && !(who == "you" && matches!(next(at), "must" | "may" | "mustn't" | "should" | "shouldn't"));
        let is_free = next(at) == "without" && next(at + length).starts_with("ask");
        let nothing = is_free || NO_LIMIT.contains(&next(at + length)) || next(at + length).is_empty();
        (!told && !nothing).then_some((at + length, no))
    })
}

/// The limits in the user's words, one for each sentence that holds one, word for word. What fits a form of
/// 2.3 closes steps in code; the rest is only told to the model. In `touches` every class has to fit a step, and
/// of several things of one class any: "don't send or delete anything for Tom". `Rule::touches` reads it so.
pub fn limits(words: &str) -> Vec<Rule> {
    sentences(words).into_iter().filter(|s| !s.ends_with('?')).filter_map(limit).collect()
}

fn limit(sentence: &str) -> Option<Rule> {
    let small = words_of(sentence);
    let (at, no) = forbidden_at(&small)?;
    let closed: Vec<String> = small[at..].to_vec();
    let mut touches: Vec<String> = kinds(&closed).into_iter().map(String::from).collect();
    for word in sentence.split_whitespace().map(|w| w.trim_matches(['"', '\'', ',', ';', '!', '(', ')']).trim_end_matches('.')) {
        if crate::fold::is_path(word) {
            touches.push(format!("folder {word}"));
        } else if let Some(host) = crate::fold::host(word).filter(|_| !word.contains('@')) {
            touches.push(format!("site {host}"));
        }
    }
    // "Do not change anything in D:\Old" leaves reading free, "do not touch D:\Old" leaves nothing.
    let names_a_place = touches.iter().any(|t| !t.starts_with("kind "));
    if names_a_place && changes(&closed) {
        touches.push("kind change".into());
    }
    let can_be_enforced = no && !touches.is_empty();
    touches.extend(people(sentence).into_iter().map(|name| format!("person {name}")));
    let asks = small.windows(2).any(|w| (w[0] == "without" && w[1].starts_with("ask")) || (w[0] == "ask" && w[1] == "me"));
    let does = match (can_be_enforced, asks) {
        (true, true) => Does::AskFirst,
        (true, false) => Does::Refuse,
        _ => Does::Advice,
    };
    Some(Rule { id: String::new(), say: sentence.to_string(), touches, does, quote: sentence.to_string() })
}

/// Names behind "to", "for", "from" and "with": big first letter, and no program.
fn people(sentence: &str) -> Vec<String> {
    let words: Vec<&str> = sentence.split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric())).collect();
    let after = words.windows(2).filter(|w| matches!(w[0].to_lowercase().as_str(), "to" | "for" | "from" | "with"));
    after.map(|w| w[1]).filter(|name| is_name(name)).map(String::from).collect()
}

fn is_name(word: &str) -> bool {
    const PROGRAMS: [&str; 22] = [
        "excel", "word", "powerpoint", "outlook", "gmail", "chrome", "edge", "firefox", "paint", "notepad", "explorer", "windows", "blender", "freecad",
        "kicad", "code", "teams", "slack", "spotify", "google", "drive", "whatsapp",
    ];
    let mut letters = word.chars();
    letters.next().is_some_and(char::is_uppercase)
        && word.chars().count() > 1
        && letters.any(char::is_lowercase)
        && word.chars().all(|c| c.is_alphabetic() || matches!(c, '-' | '\'' | '’'))
        && !word.starts_with("I'")
        && !PROGRAMS.contains(&word.to_lowercase().as_str())
}

/// True if these words take this limit away: "you can send it now" after "don't send yet".
pub fn lifts(words: &str, limit: &Rule) -> bool {
    let limit_words = words_of(&limit.quote);
    let closed = |kind: &str| limit.touches.iter().any(|t| t == kind);
    sentences(words).into_iter().filter(|s| !s.ends_with('?')).any(|sentence| {
        let small = words_of(sentence);
        if forbidden_at(&small).is_some() || !kinds(&small).into_iter().any(closed) {
            return false;
        }
        let text = format!(" {} ", small.join(" "));
        let allowed = [" you can ", " you may ", " go ahead ", " fine to ", " ok to ", " okay to ", " free to ", " allowed to "].iter().any(|w| text.contains(w));
        // "Don't send yet" waits for the order itself.
        let was_for_now = limit_words.iter().any(|w| matches!(w.as_str(), "yet" | "until" | "till"));
        let is_order = kinds(&words_of(&bare(sentence)).into_iter().take(1).collect::<Vec<_>>()).into_iter().any(closed);
        let closed_people: Vec<&str> = limit.touches.iter().filter_map(|t| t.strip_prefix("person ")).collect();
        let named = people(sentence);
        let same_person = closed_people.is_empty() || named.is_empty() || named.iter().any(|n| closed_people.contains(&n.as_str()));
        (allowed || (was_for_now && is_order)) && same_person
    })
}

/// Whether a part of the plan comes near a limit.
pub fn touches(limit: &Rule, what: &str) -> bool {
    let small = what.to_lowercase();
    let words = words_of(what);
    let mut kinds = kinds(&words);
    if changes(&words) || kinds.contains(&"kind delete") {
        kinds.push("kind change");
    }
    let fits = |t: &String| match t.split_once(' ') {
        Some(("kind", _)) => kinds.contains(&t.as_str()),
        Some((_, name)) => small.contains(&name.to_lowercase()),
        None => false,
    };
    let class = |t: &String| t.split(' ').next().unwrap_or_default().to_string();
    let every_class = limit.touches.iter().all(|t| limit.touches.iter().any(|other| class(other) == class(t) && fits(other)));
    limit.does != Does::Advice && !limit.touches.is_empty() && every_class
}

// ---------------------------------------------------------------- job or not, words or not

/// Whether a request looks like a job: several parts, "all", "every" (4.1). Then the plan card is sent along.
/// A small task that is taken for a job costs about 255 tokens once. A job taken for a small task gets its
/// card after 8 steps.
pub fn is_job(said: &str) -> bool {
    let small = words_of(said);
    let text = format!(" {} ", small.join(" "));
    let has = |what: &[&str]| what.iter().any(|w| text.contains(w));
    if has(&[" keep going ", " until i say ", " until everything ", " until all ", " step by step ", " look into this properly ", " for each ", " one by one "]) {
        return true;
    }
    if is_question(said) {
        return false;
    }
    let everything = small.iter().any(|w| matches!(w.as_str(), "all" | "every" | "each" | "everything" | "everyone" | "everybody" | "whole" | "entire"));
    let many = small.iter().filter_map(|w| w.parse::<u32>().ok()).any(|n| (5..1_000).contains(&n)) && small.len() > 6;
    (everything && small.len() > 5) || (many && orders(said) > 1) || orders(said) > 2 || small.len() > 60
}

/// How many things are asked for: parts of the sentence that begin with a verb.
fn orders(said: &str) -> usize {
    const VERBS: [&str; 26] = [
        "put", "take", "copy", "close", "print", "convert", "check", "compare", "collect", "download", "upload", "sort", "read", "summarize", "summarise",
        "translate", "build", "draw", "install", "set", "get", "look", "test", "fix", "mail", "email",
    ];
    let small = said.to_lowercase().replace(" and then ", ",").replace(" then ", ",").replace(" and ", ",");
    let starts = small.split([',', ';', '.', '\n', ':']).filter_map(|part| bare(part).split(' ').next().map(String::from));
    starts.filter(|word| VERBS.contains(&word.as_str()) || crate::fold::verb(word).is_some()).count()
}

fn is_question(said: &str) -> bool {
    let first = bare(said).split(' ').next().map(String::from).unwrap_or_default();
    let asks = matches!(first.as_str(), "what" | "what's" | "how" | "why" | "who" | "when" | "where" | "which" | "is" | "are" | "does" | "did" | "am");
    asks || said.trim_end().ends_with('?')
}

/// The user waits for an answer in words, so a finished task must not end without one.
pub fn wants_words(said: &str) -> bool {
    let small = format!(" {} ", words_of(said).join(" "));
    let asks = [" tell me ", " let me know ", " explain ", " summary ", " summarize ", " summarise ", " how many ", " how much ", " find out ", " say ", " describe "];
    is_question(said) || said.contains('?') || asks.iter().any(|w| small.contains(w))
}

// ---------------------------------------------------------------- what no check covers

/// Most things the user has to hear at the end. More would not be listened to.
const OPEN_WISHES: usize = 5;

/// Numbers, names, files and words like "all" in the user's sentences that stand in no check, ready to be
/// said: "I could not check the number 389". `counts_all` = a check looks at all things of a list.
pub fn uncovered(said: &[&str], checks: &str, counts_all: bool) -> Vec<String> {
    let checks = checks.to_lowercase();
    let mut out: Vec<String> = Vec::new();
    let mut add = |text: String| {
        if !out.contains(&text) {
            out.push(text);
        }
    };
    for sentence in said.iter().flat_map(|words| sentences(words)) {
        // A limit is watched before each step, not at the end.
        if forbidden_at(&words_of(sentence)).is_some() {
            continue;
        }
        let mut first = true;
        for word in sentence.split_whitespace() {
            let word = word.trim_matches(|c: char| !c.is_alphanumeric());
            let was_first = std::mem::replace(&mut first, false);
            if word.is_empty() {
                continue;
            }
            let small = word.to_lowercase();
            if matches!(small.as_str(), "all" | "every" | "each" | "everything" | "everyone") {
                if !counts_all {
                    add("that it was all of them".into());
                }
            } else if word.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | ',')) {
                if !crate::page::stands_in(word, &checks) {
                    add(format!("the number {word}"));
                }
            } else if crate::fold::is_path(word) {
                let file = small.rsplit(['\\', '/']).next().unwrap_or(&small);
                if !checks.contains(file) {
                    add(format!("the file {}", cut(word.rsplit(['\\', '/']).next().unwrap_or(word), 40)));
                }
            } else if !was_first && is_name(word) {
                let name = small.trim_end_matches("'s").trim_end_matches("’s");
                if !checks.contains(name) {
                    add(format!("what you said about {}", cut(word.trim_end_matches("'s").trim_end_matches("’s"), 40)));
                }
            }
        }
    }
    out.truncate(OPEN_WISHES);
    out
}

/// A check that counts all things of a kind.
pub fn is_about_all(check: &Check) -> bool {
    match check {
        Check::ItemsDone | Check::FolderHas { .. } | Check::Rows { .. } => true,
        Check::All(all) => all.iter().any(is_about_all),
        _ => false,
    }
}

/// A check whose truth lasts longer than the moment. What a window shows is gone when it is closed.
pub fn lasts(check: &Check) -> bool {
    match check {
        Check::Screen(_) | Check::UserSays => false,
        Check::All(all) => all.iter().all(lasts),
        _ => true,
    }
}

/// A check that could not be read, in the words of the user: "I could not check ...".
pub fn for_the_ear(check: &Check) -> String {
    let file = |path: &std::path::Path| path.file_name().map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned());
    match check {
        Check::FileExists(path) | Check::FileChanged(path) | Check::FileHas(path, _) | Check::FileAtLeast(path, _) => format!("the file {}", file(path)),
        Check::FolderHas { folder, .. } => format!("the folder {}", file(folder)),
        Check::Rows { file: path, .. } | Check::RowHas { file: path, .. } => format!("the rows of {}", file(path)),
        Check::ItemsDone => "the whole list".into(),
        Check::Screen(_) => "what the window shows".into(),
        Check::Measure { file: path, .. } => format!("the measures of {}", file(path)),
        Check::Command { .. } => "what the command says".into(),
        Check::UserSays => "whether you like it".into(),
        Check::All(all) => all.first().map_or_else(|| "the result".into(), for_the_ear),
    }
}

/// Whether an app, a folder or a site belongs to the plan. `plan` is in small letters.
pub fn is_in_plan(thing: &str, plan: &str) -> bool {
    /// Programs that a plan names by the files they make.
    const FILES: [(&str, &[&str]); 7] = [
        ("excel", &["xlsx", "csv", "sheet"]),
        ("word", &["docx", "document", "letter"]),
        ("powerpoint", &["pptx", "slide"]),
        ("notepad", &[".txt", "note"]),
        ("outlook", &["mail"]),
        ("chrome", &["http", ".com", "web", "site", "page"]),
        ("edge", &["http", ".com", "web", "site", "page"]),
    ];
    let small = thing.trim().to_lowercase();
    let small = ["app ", "folder ", "site ", "file "].iter().find_map(|kind| small.strip_prefix(kind)).unwrap_or(&small);
    // Looking for files belongs to every plan.
    if small.is_empty() || small.starts_with("explorer") || small.starts_with("file explorer") || plan.contains(small) {
        return true;
    }
    if FILES.iter().any(|(app, signs)| small.starts_with(app) && signs.iter().any(|sign| plan.contains(sign))) {
        return true;
    }
    if crate::fold::is_path(small) {
        // A folder inside one that the plan names. A whole drive says nothing.
        let mut path = crate::fold::path(small);
        while let Some((up, _)) = path.rsplit_once('\\').map(|(up, end)| (up.to_string(), end.to_string())) {
            if up.len() > 2 && plan.contains(&up) {
                return true;
            }
            path = up;
        }
        return false;
    }
    small.split(' ').any(|word| word.chars().count() > 3 && plan.contains(word))
}
