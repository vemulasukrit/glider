//! Reads the user's own sentences, without a model: which one is an order for ever, which one says
//! something about somebody, and whether a value was really said (MIND.md 2.3). English only. Pure.
//!
//! In doubt nothing is found. A sentence that is not understood is still told to the model like all others;
//! it only does not become a rule or a proof.

use std::ops::Range;

/// A longer sentence is a story and no rule.
const LONGEST: usize = 240;

/// The sentences of a text, as they stand there.
pub fn sentences(text: &str) -> Vec<&str> {
    // A dot after these ends no sentence.
    const SHORT: [&str; 12] = ["dr", "mr", "mrs", "ms", "prof", "st", "no", "nr", "e.g", "i.e", "vs", "approx"];
    let (mut out, mut start) = (Vec::new(), 0);
    let letters: Vec<(usize, char)> = text.char_indices().collect();
    for (n, (at, c)) in letters.iter().enumerate() {
        let is_last = letters.get(n + 1).is_none_or(|(_, next)| next.is_whitespace() || matches!(next, '"' | '”' | ')'));
        let word = || text[start..*at].rsplit(char::is_whitespace).next().unwrap_or_default().to_lowercase();
        let ends = match c {
            '\n' | '\r' | '।' => true,
            '!' | '?' | ';' => is_last,
            '.' => is_last && !SHORT.contains(&word().as_str()),
            _ => false,
        };
        if ends {
            let end = at + c.len_utf8();
            out.push(text[start..end].trim());
            start = end;
        }
    }
    out.push(text[start..].trim());
    out.retain(|s| s.chars().any(char::is_alphanumeric));
    out
}

/// One word of a sentence.
#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    /// Where it stands, without the marks around it.
    pub at: Range<usize>,
    /// Small letters, without `'s`. Numbers without the marks inside.
    pub key: String,
    /// It ends in `'s`.
    pub owns: bool,
    /// It begins with a big letter.
    pub big: bool,
    /// A comma or something like it stands behind it, so the next word is no part of the same name.
    pub ends: bool,
}

pub fn words(sentence: &str) -> Vec<Word> {
    let mut out = Vec::new();
    let mut at = 0;
    for piece in sentence.split(char::is_whitespace) {
        let start = at;
        at += piece.len();
        // One white space, which may be longer than a byte.
        at += sentence[at..].chars().next().map_or(0, char::len_utf8);
        let mark = |c: char| !c.is_alphanumeric() && !matches!(c, '+' | '@' | '\\' | '/' | '#' | '%' | '_');
        let left = piece.trim_start_matches(|c| mark(c) && c != '.');
        let word = left.trim_end_matches(mark);
        // `.gitignore` keeps its dot, "..." is no word.
        if word.chars().all(|c| c == '.') {
            continue;
        }
        let start = start + piece.len() - left.len();
        let (bare, owns) = match word.strip_suffix("'s").or_else(|| word.strip_suffix("’s")) {
            Some(bare) => (bare, true),
            None => (word, false),
        };
        let ends = left[word.len()..].contains([',', ';', ':']);
        out.push(Word { at: start..start + bare.len(), key: key(bare), owns, big: bare.chars().next().is_some_and(char::is_uppercase), ends });
    }
    out
}

/// `1,249` is `1249`, and `98765-43210` is `9876543210`. Everything else only gets small letters.
fn key(word: &str) -> String {
    let small = word.to_lowercase().replace('’', "'");
    let is_number = small.chars().any(|c| c.is_ascii_digit()) && small.chars().all(|c| c.is_ascii_digit() || matches!(c, ',' | '-' | '+' | '(' | ')'));
    if is_number { small.chars().filter(|c| c.is_ascii_digit() || *c == '+').collect() } else { small }
}

fn is(words: &[Word], all: &[&str]) -> bool {
    words.len() >= all.len() && words.iter().zip(all).all(|(word, wanted)| word.key == *wanted)
}

/// Where a value stands in a sentence, in words. Only whole words count: the site `example.com` was not
/// said by somebody who said `priya@example.com`. "priya at example dot com" is that address too.
pub fn places(value: &str, words: &[Word]) -> Vec<Range<usize>> {
    let wanted = self::words(value);
    let spoken = |words: &[Word]| -> String {
        let sign = |key: &str| match key {
            "at" => "@".to_string(),
            "dot" => ".".into(),
            key => key.into(),
        };
        words.iter().map(|w| sign(&w.key)).collect()
    };
    let wanted_text = spoken(&wanted);
    if wanted_text.is_empty() || !wanted_text.contains(char::is_alphanumeric) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for start in 0..words.len() {
        let mut text = String::new();
        for end in start..words.len() {
            text += &spoken(&words[end..=end]);
            if text == wanted_text {
                out.push(start..end + 1);
            }
            if text.len() >= wanted_text.len() {
                break;
            }
        }
    }
    out
}

/// "is not X", "no longer X", "not at X".
pub fn is_denied(words: &[Word], value: &Range<usize>) -> bool {
    const NO: [&str; 8] = ["not", "never", "longer", "isn't", "wasn't", "without", "except", "old"];
    let before = &words[..value.start];
    let small = |w: &Word| matches!(w.key.as_str(), "the" | "a" | "an" | "at" | "in" | "on" | "my" | "to");
    let last = before.iter().rev().find(|w| !small(w));
    last.is_some_and(|w| NO.contains(&w.key.as_str()))
}

/// Whether the sentence may tie the value to somebody else than `about`: "send Tom's file to Priya at
/// priya@example.com" says nothing about Tom's address. In doubt the user is asked.
pub fn is_about_another(words: &[Word], about: &Range<usize>, value: &Range<usize>) -> bool {
    let is_name = |n: usize| {
        let word = &words[n];
        let is_inside = about.contains(&n) || value.contains(&n);
        let is_plain_start = n == 0 && !word.owns && (POLITE.contains(&word.key.as_str()) || is_verb(&word.key) || crate::find::words_of(&word.key).is_empty());
        !is_inside && (word.big || word.owns) && !is_plain_start && !word.key.starts_with("i'") && word.key != "i"
    };
    if about.start < value.start { (about.end..value.start).any(is_name) } else { (0..value.start).chain(value.end..about.start).any(is_name) }
}

pub fn is_question(sentence: &str) -> bool {
    const ASKS: [&str; 19] =
        ["is", "are", "was", "were", "does", "do", "did", "what", "who", "whose", "where", "when", "which", "why", "how", "has", "have", "isn't", "am"];
    let words = words(sentence);
    let first = words.iter().find(|w| !POLITE.contains(&w.key.as_str()));
    // "Do not send it" is an order.
    let is_order = words.windows(2).any(|w| w[0].key == "do" && w[1].key == "not");
    sentence.trim_end_matches(['"', '”', ')', ' ']).ends_with('?') || (!is_order && first.is_some_and(|w| ASKS.contains(&w.key.as_str())))
}

/// Something said about somebody or something: "Priya's mail is priya@example.com".
#[derive(Clone, Debug, PartialEq)]
pub struct About {
    /// `me` for the user.
    pub about: String,
    pub what: String,
    pub is: String,
}

/// Reads "Priya's mail is X", "my flat number is X" and "the capital of France is X".
pub fn about(sentence: &str) -> Option<About> {
    if is_question(sentence) {
        return None;
    }
    let all = words(sentence);
    let words = after_remember(&all).unwrap_or(&all);
    let verb = words.iter().position(|w| matches!(w.key.as_str(), "is" | "are" | "="))?;
    let (left, right) = (&words[..verb], &words[verb + 1..]);
    let text = |words: &[Word]| -> String { words.first().zip(words.last()).map_or(String::new(), |(a, b)| sentence[a.at.start..b.at.end].into()) };
    let (about, what) = match left.iter().position(|w| w.owns || matches!(w.key.as_str(), "my" | "our")) {
        Some(owner) if left[owner].owns => (text(skip_article(&left[..=owner])), &left[owner + 1..]),
        Some(0) => ("me".into(), &left[1..]),
        Some(_) => return None,
        None => {
            let of = left.iter().position(|w| w.key == "of")?;
            (text(skip_article(&left[of + 1..])), skip_article(&left[..of]))
        }
    };
    let small = |w: &&Word| matches!(w.key.as_str(), "now" | "on" | "at" | "in" | "called" | "still");
    let value = &right[right.iter().take_while(small).count()..];
    let starts_wrong = value.first().is_none_or(|w| matches!(w.key.as_str(), "not" | "no" | "never" | "wrong" | "missing" | "a" | "the" | "very" | "too" | "so"));
    let fits = !about.is_empty() && !what.is_empty() && what.len() <= 4 && !starts_wrong && value.len() <= 16;
    fits.then(|| About { about, what: text(what), is: text(value) })
}

fn skip_article(words: &[Word]) -> &[Word] {
    let skip = words.iter().take_while(|w| matches!(w.key.as_str(), "the" | "a" | "an" | "that" | "and" | "so")).count();
    &words[skip..]
}

// ---------------------------------------------------------------- orders for ever

const POLITE: &[&str] = &["please", "hey", "hi", "glider", "okay", "ok", "so", "and", "also", "but", "just", "well", "listen", "yes", "actually", "oh"];

/// What stands before an order without changing it.
const LEADS: &[&[&str]] = &[
    &["i", "want", "you", "to"], &["i'd", "like", "you", "to"], &["i", "need", "you", "to"], &["you", "should"], &["you", "must"], &["you", "have", "to"],
    &["you", "need", "to"], &["you", "can"], &["make", "sure", "that", "you"], &["make", "sure", "you"], &["make", "sure", "to"], &["be", "sure", "to"], &["can", "you"],
    &["could", "you"], &["would", "you"],
];

const FROM_NOW_ON: &[&[&str]] =
    &[&["from", "now", "on"], &["from", "now", "onwards"], &["from", "today", "on"], &["from", "today"], &["from", "here", "on"], &["in", "future"], &["in", "the", "future"], &["for", "future", "tasks"], &["for", "the", "future"]];

/// A sentence that stays after its task.
#[derive(Clone, Debug, PartialEq)]
pub enum Lasting {
    /// An order with "always", "never", "from now on".
    Order(Order),
    /// "Remember that Priya's mail is …"
    About(About),
    /// "Remember that the printer needs two trays."
    Keep,
}

/// Whether this sentence is meant for ever. "I never got the mail" is not, and in doubt nothing is.
pub fn lasting(sentence: &str) -> Option<Lasting> {
    let all = words(sentence);
    if sentence.chars().count() > LONGEST || (sentence.trim_end().ends_with('?') && !asks_politely(&all)) {
        return None;
    }
    let told = after_remember(&all);
    if told.is_none() && is_question(sentence) && !asks_politely(&all) {
        return None;
    }
    let (words, from_now_on) = without_from_now_on(told.unwrap_or(&all));
    let words = without_leads(&words);
    // "Remember to always ask me first."
    let is_to = words.len() > 1 && words[0].key == "to" && matches!(words[1].key.as_str(), "always" | "never");
    let words = &words[usize::from(is_to)..];
    if let Some(order) = order(words, from_now_on) {
        return Some(Lasting::Order(order));
    }
    told?;
    // "Remember this address" needs the screen, "remember to call her" is a job for the clock.
    let first = words.first()?.key.as_str();
    if words.len() < 3 || matches!(first, "this" | "that" | "it" | "these" | "those" | "me" | "when" | "how" | "to" | "her" | "him" | "them") {
        return None;
    }
    Some(about(sentence).map_or(Lasting::Keep, Lasting::About))
}

fn asks_politely(words: &[Word]) -> bool {
    let words = &words[words.iter().take_while(|w| POLITE.contains(&w.key.as_str())).count()..];
    [&["can", "you"][..], &["could", "you"], &["would", "you"], &["will", "you"]].iter().any(|start| is(words, start))
}

/// The words behind "remember that", "note that", "don't forget that". None = nobody asked for that.
fn after_remember(words: &[Word]) -> Option<&[Word]> {
    const STARTS: &[&[&str]] =
        &[&["remember"], &["please", "remember"], &["note"], &["keep", "in", "mind"], &["don't", "forget"], &["do", "not", "forget"], &["never", "forget"], &["bear", "in", "mind"]];
    let words = without_leads(words);
    let start = STARTS.iter().find(|start| is(words, start))?;
    let rest = &words[start.len()..];
    // "Remember that address" means the one on the screen.
    let is_that_thing = rest.len() <= 2;
    Some(if !is_that_thing && rest[0].key == "that" { &rest[1..] } else { rest })
}

/// Whether the user asked, lately, to keep something that he only points at: "remember this address".
pub fn asks_to_keep(sentence: &str) -> bool {
    const KEEP: [&str; 8] = ["remember", "note", "save", "keep", "store", "memorise", "memorize", "write"];
    const IT: [&str; 13] = ["this", "that", "it", "these", "those", "her", "his", "their", "the", "him", "them", "all", "everything"];
    let words = words(sentence);
    let at = words.iter().position(|w| KEEP.contains(&w.key.as_str()));
    let is_past = |n: usize| n > 0 && matches!(words[n - 1].key.as_str(), "i" | "don't" | "not" | "never");
    let is_wish = !is_question(sentence) || asks_politely(&words);
    is_wish && at.is_some_and(|n| !is_past(n) && words[n + 1..].iter().take(3).any(|w| IT.contains(&w.key.as_str())))
}

fn without_from_now_on(words: &[Word]) -> (Vec<Word>, bool) {
    for start in 0..words.len() {
        if let Some(found) = FROM_NOW_ON.iter().find(|f| is(&words[start..], f)) {
            return ([&words[..start], &words[start + found.len()..]].concat(), true);
        }
    }
    (words.to_vec(), false)
}

fn without_leads(mut words: &[Word]) -> &[Word] {
    loop {
        let polite = words.iter().take_while(|w| POLITE.contains(&w.key.as_str())).count();
        let lead = LEADS.iter().find(|lead| is(&words[polite..], lead)).map_or(0, |lead| lead.len());
        if polite + lead == 0 {
            return words;
        }
        words = &words[polite + lead..];
    }
}

/// What an order for ever says, as far as code understands it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Order {
    /// Never do it.
    pub refuse: bool,
    /// "Ask me before", "never … without asking".
    pub ask: bool,
    /// "Always use …"
    pub employ: bool,
    /// `send`, `pay`, `delete`, `install`, `open`, `close`, `change`, `save`.
    pub kinds: Vec<&'static str>,
    pub people: Vec<String>,
    /// Programs and sites by name.
    pub apps: Vec<String>,
    pub sites: Vec<String>,
    pub folders: Vec<String>,
    /// Words that code does not understand. They may be a condition.
    pub open_words: bool,
}

/// What a word makes happen. Used for rules, and for the names of buttons.
pub fn kind_of(word: &str) -> Option<&'static str> {
    Some(match word {
        "send" | "mail" | "email" | "e-mail" | "message" | "text" | "reply" | "respond" | "answer" | "post" | "publish" | "share" | "submit" | "forward" | "tweet" | "contact"
        | "call" | "write" => "send",
        "pay" | "buy" | "purchase" | "order" | "spend" | "book" | "donate" | "subscribe" | "transfer" => "pay",
        "delete" | "remove" | "erase" | "recycle" | "trash" | "clear" | "empty" | "wipe" => "delete",
        "install" | "uninstall" => "install",
        "open" | "launch" | "start" | "visit" => "open",
        "close" | "quit" | "exit" | "kill" => "close",
        "change" | "edit" | "modify" | "touch" | "move" | "rename" | "overwrite" | "replace" => "change",
        "save" | "export" | "download" => "save",
        _ => return None,
    })
}

/// Verbs that an order can begin with, besides those of [`kind_of`].
const VERBS: &[&str] = &[
    "use", "do", "make", "show", "tell", "say", "speak", "ask", "check", "give", "put", "keep", "leave", "take", "go", "run", "play", "stop", "turn", "set", "switch", "add",
    "sort", "round", "count", "convert", "print", "scan", "read", "look", "wait", "work", "talk", "explain", "translate", "format", "name", "number", "sign", "start", "finish",
    "pick", "choose", "select", "search", "find", "press", "click", "type", "copy", "paste", "create", "draw", "paint", "mute", "pause", "skip", "ignore", "include", "assume", "treat",
    "guess", "let", "log", "sign", "accept", "allow", "interrupt", "repeat", "mention", "charge", "schedule", "invite", "record", "upload", "confirm", "double-check", "begin", "end", "fill",
    "enter", "write", "be", "have", "bring", "show", "hide", "lock", "unlock", "attach", "quote", "reply", "respond", "address", "greet", "call", "prefer", "avoid",
];

/// "Always PDF", "always English".
const THINGS: &[&str] = &["pdf", "word", "excel", "docx", "csv", "png", "jpg", "english", "hindi", "german", "metric", "millimetres", "millimeters", "celsius", "rupees", "dollars", "euros", "a4", "landscape", "portrait"];

fn is_verb(word: &str) -> bool {
    VERBS.contains(&word) || kind_of(word).is_some()
}

fn order(words: &[Word], from_now_on: bool) -> Option<Order> {
    let key = |n: usize| words.get(n).map_or("", |w| w.key.as_str());
    let ever = |n: usize| usize::from(key(n) == "ever");
    // (never do it, where the order itself begins, meant for ever)
    let (refuse, from, for_ever) = match (key(0), key(1)) {
        ("never", _) => (true, 1 + ever(1), true),
        ("don't" | "dont", _) => (true, 1 + ever(1), ever(1) == 1),
        ("do", "not") => (true, 2 + ever(2), ever(2) == 1),
        ("no", "more") => (true, 2, true),
        ("always", _) => (false, 1, true),
        _ => (false, 0, words.iter().any(|w| matches!(w.key.as_str(), "always" | "never" | "ever"))),
    };
    let rest = &words[from.min(words.len())..];
    let first = rest.first()?.key.as_str();
    let is_order = is_verb(first) || (key(0) == "always" && rest.len() <= 3 && THINGS.contains(&first)) || (key(0) == "no" && from == 2);
    // "Never mind", "always be happy for you": sayings and no orders.
    let is_saying = matches!((key(0), first), ("never", "mind" | "say")) || (first == "be" && rest.len() < 2);
    if !is_order || is_saying || !(for_ever || from_now_on) {
        return None;
    }
    Some(understand(rest, refuse))
}

/// Words that add nothing to an order.
const FILLER: &[&str] = &[
    "a", "an", "the", "any", "anything", "something", "everything", "stuff", "things", "thing", "file", "files", "folder", "folders", "mail", "mails", "email", "emails", "message",
    "messages", "money", "to", "in", "on", "with", "for", "from", "into", "at", "of", "or", "and", "my", "me", "it", "them", "again", "please", "ever", "first", "always", "never", "app", "program", "programs", "website",
    "site", "apps", "software", "is", "that", "there", "inside", "more", "using", "via", "out", "up", "else", "purchases", "payments", "you",
];

/// People that no screen shows by this name.
const SOMEBODY: &[&str] = &[
    "boss", "mom", "mum", "dad", "wife", "husband", "brother", "sister", "client", "clients", "customer", "customers", "team", "teacher", "friend", "friends", "people", "anyone", "anybody", "everyone",
    "everybody", "strangers", "somebody", "someone", "family", "parents", "colleagues", "others", "him", "her", "me", "us",
];

fn understand(words: &[Word], refuse: bool) -> Order {
    let mut out = Order { refuse, ..Order::default() };
    let mut words = words.to_vec();
    // "Never pay without asking me": what stands behind it is no part of the thing.
    let asking = |n: usize| match words[n].key.as_str() {
        "without" => words[n + 1..].iter().take(3).any(|w| matches!(w.key.as_str(), "asking" | "permission" | "ok" | "okay" | "yes" | "confirmation" | "checking")),
        "unless" => true,
        _ => false,
    };
    // "Always send it without asking me" is the opposite, and no rule can switch questions off.
    if !refuse && let Some(at) = (0..words.len()).find(|n| asking(*n)) {
        words.truncate(at);
        out.open_words = true;
    } else if let Some(at) = (0..words.len()).find(|n| asking(*n)) {
        (out.ask, out.refuse) = (true, false);
        words.truncate(at);
    }
    // "Ask me before you send anything", "check with me before paying"
    if matches!(words.first().map(|w| w.key.as_str()), Some("ask" | "check" | "confirm"))
        && let Some(at) = words.iter().position(|w| matches!(w.key.as_str(), "before" | "first"))
    {
        (out.ask, out.refuse) = (true, false);
        words.drain(..=at);
    }
    out.employ = !refuse && !out.ask && words.first().is_some_and(|w| w.key == "use");
    things(&words, &mut out);
    // A mail program is a place, and writing there is nothing that is sent.
    if out.people.is_empty() && out.kinds == ["send"] && words.iter().any(|w| w.key == "write") {
        out.kinds.clear();
        out.open_words = true;
    }
    out
}

/// Heard words often have no big letters: "to bob dole after eight". Gives how many more words belong to
/// the name. None = this is no name.
fn small_name(words: &[Word]) -> Option<usize> {
    const NO_NAME: &[&str] = &["after", "before", "about", "when", "if", "while", "during", "until", "because", "as", "nor", "but", "unless", "via", "by", "this", "these", "those", "his", "their", "your"];
    let is_name = |w: &Word| {
        let key = w.key.as_str();
        !(FILLER.contains(&key) || SOMEBODY.contains(&key) || NO_NAME.contains(&key) || is_time(key) || is_verb(key))
    };
    let length = words.iter().take_while(|w| is_name(w)).count();
    let length = words[..length].iter().position(|w| w.ends || w.owns).map_or(length, |n| n + 1);
    // "To unknown people" names nobody.
    let is_a_kind = words.get(length).is_some_and(|w| SOMEBODY.contains(&w.key.as_str()));
    (!is_a_kind && (1..=3).contains(&length)).then(|| length - 1)
}

/// The folders that everybody calls by their names.
const FOLDERS: &[&str] = &["documents", "downloads", "desktop", "pictures", "music", "videos"];

/// Sorts the words of an order into kinds, people, programs, sites and folders.
fn things(words: &[Word], out: &mut Order) {
    // "To Tom, Ann or Bob": the word before the first name counts for all of them.
    let mut lead = "";
    let mut n = 0;
    while n < words.len() {
        let word = &words[n];
        let key = word.key.as_str();
        let base = key.strip_suffix("ing").filter(|b| kind_of(b).is_some()).unwrap_or(key);
        let joined = key.strip_suffix("ting").or_else(|| key.strip_suffix("ing")).map(|b| format!("{b}e"));
        // "No more emails", "before paying", "without deleting"
        let one = key.strip_suffix('s').filter(|_| n == 0);
        let kind = kind_of(base).or_else(|| joined.as_deref().and_then(kind_of)).or_else(|| one.and_then(kind_of));
        let was = if n == 0 { "" } else { words[n - 1].key.as_str() };
        let is_next = matches!(was, "or" | "and" | "nor") || (n > 0 && words[n - 1].ends);
        let before = if is_next { lead } else { was };
        let to_somebody = matches!(before, "to" | "with" | "for") || matches!(kind_of(before), Some("send"));
        let to_place = matches!(before, "in" | "on" | "use" | "open" | "close" | "touch" | "visit" | "launch" | "start" | "using" | "quit" | "inside");
        let in_folder = to_place || matches!(before, "from" | "into" | "my" | "the" | "of");
        // "Never send my documents to Tom" is about Tom and no matter where the file lies.
        let is_folder = in_folder && FOLDERS.contains(&key) && !out.kinds.contains(&"send") && !out.employ;
        if key.contains('@') {
            out.people.push(key.to_string());
        } else if let Some(host) = crate::fold::host(key).filter(|_| !key.contains('\\')) {
            out.sites.push(host);
        } else if crate::fold::is_path(key) && !key.starts_with('.') {
            out.folders.push(crate::fold::path(key));
            lead = before;
        } else if is_folder {
            out.folders.push(key.to_string());
            lead = before;
        } else if is_time(key) {
            out.open_words = true;
        } else if let Some(kind) = kind.filter(|_| n == 0 || is_next || matches!(was, "you" | "before")) {
            if !out.kinds.contains(&kind) {
                out.kinds.push(kind);
            }
        } else if (to_somebody || to_place) && word.big {
            // "Tom Hardy", "Internet Explorer"
            let is_whole = word.ends || word.owns;
            let more = words[n + 1..].iter().take_while(|w| w.big && !w.owns).position(|w| w.ends).map(|n| n + 1);
            let more = more.unwrap_or_else(|| words[n + 1..].iter().take_while(|w| w.big && !w.owns).count());
            let more = if is_whole { 0 } else { more };
            let name = words[n..=n + more].iter().map(|w| w.key.as_str()).collect::<Vec<_>>().join(" ");
            if to_somebody && !out.employ { out.people.push(name) } else { out.apps.push(name) }
            lead = before;
            n += more;
        } else if let Some(more) = small_name(&words[n..]).filter(|_| to_somebody && !out.employ) {
            out.people.push(words[n..=n + more].iter().map(|w| w.key.as_str()).collect::<Vec<_>>().join(" "));
            lead = before;
            n += more;
        } else if !(FILLER.contains(&key) || (n == 0 && is_verb(key))) {
            out.open_words = true;
        }
        n += 1;
    }
}

/// "On Sundays", "at night": a condition, and no place.
fn is_time(word: &str) -> bool {
    const TIMES: [&str; 14] =
        ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday", "weekend", "weekday", "morning", "afternoon", "evening", "night", "holiday"];
    TIMES.contains(&word.strip_suffix('s').unwrap_or(word))
}

/// "You can write to Tom again": takes back what a rule forbids.
pub fn allows_again(sentence: &str) -> Option<Order> {
    let words = words(sentence);
    let words = &words[words.iter().take_while(|w| POLITE.contains(&w.key.as_str())).count()..];
    let start = [&["you", "can"][..], &["you", "may"], &["you're", "allowed", "to"], &["you", "are", "allowed", "to"]].iter().find(|s| is(words, s))?.len();
    let last = words.last()?.key.as_str();
    let is_change = matches!(last, "again" | "now") || words[start..].first().is_some_and(|w| w.key == "now");
    let rest = &words[start..words.len()];
    (is_change && !sentence.trim_end().ends_with('?')).then(|| {
        let rest: Vec<Word> = rest.iter().filter(|w| !matches!(w.key.as_str(), "again" | "now")).cloned().collect();
        understand(&rest, false)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn order(text: &str) -> Order {
        match lasting(text) {
            Some(Lasting::Order(order)) => order,
            other => panic!("{text}: {other:?}"),
        }
    }

    #[test]
    fn sentences_end_where_people_end_them() {
        let text = "Mail Dr. Rao at rao@x.in. His flat is 1.5 km away! Is that ok?\nNever call him; ok";
        assert_eq!(sentences(text), ["Mail Dr. Rao at rao@x.in.", "His flat is 1.5 km away!", "Is that ok?", "Never call him;", "ok"]);
        assert!(sentences(" ... \n !? ").is_empty());
    }

    #[test]
    fn a_value_must_have_been_said_as_a_whole() {
        let said = |value: &str, text: &str| !places(value, &words(text)).is_empty();
        for (value, text) in [
            ("priya@example.com", "Priya's mail is priya@example.com."),
            ("priya@example.com", "her mail is priya at example dot com"),
            ("98765 43210", "her number is 98765-43210, call it"),
            ("9876543210", "her number is 98765 43210"),
            ("1249", "the total is 1,249"),
            ("D:\\Invoices", "invoices are in \"D:\\Invoices\""),
            ("Tom Hardy", "that is Tom Hardy's desk"),
        ] {
            assert!(said(value, text), "{value} in {text}");
        }
        for (value, text) in [
            ("example.com", "Priya's mail is priya@example.com"),
            ("priya@example.com", "Priya's mail is priya@example.com.evil.net"),
            ("a@b.c", "write to aa@b.c"),
            ("1294", "the total is 1,249"),
            ("", "anything"),
            ("...", "what ..."),
        ] {
            assert!(!said(value, text), "{value} in {text}");
        }
        let denied = |value: &str, text: &str| is_denied(&words(text), &places(value, &words(text))[0]);
        assert!(denied("a@b.c", "her mail is not a@b.c") && denied("Pune", "she is no longer in Pune"));
        assert!(!denied("c@b.c", "it is not a@b.c but c@b.c"));
    }

    #[test]
    fn a_value_belongs_to_the_name_beside_it() {
        let other = |about: &str, value: &str, text: &str| {
            let words = words(text);
            is_about_another(&words, &places(about, &words)[0], &places(value, &words)[0])
        };
        let both = "Priya's mail is p@x.in and Tom's is t@x.in";
        assert!(!other("Priya", "p@x.in", both) && !other("Tom", "t@x.in", both));
        assert!(other("Tom", "p@x.in", both) && other("Priya", "t@x.in", both));
        assert!(other("Tom", "p@x.in", "Send Tom's file to Priya at p@x.in"));
        assert!(!other("Priya", "p@x.in", "Send it to Priya at p@x.in") && !other("Priya", "p@x.in", "Use p@x.in for Priya"));
    }

    #[test]
    fn plain_statements_are_understood() {
        let read = |text: &str| about(text).map(|a| [a.about, a.what, a.is]);
        for (text, wanted) in [
            ("Priya's mail is priya@example.com", ["Priya", "mail", "priya@example.com"]),
            ("remember that my flat number is 12 B", ["me", "flat number", "12 B"]),
            ("The head of the lab is Dr. Rao", ["lab", "head", "Dr. Rao"]),
            ("Tom Hardy's birthday is on 3 March", ["Tom Hardy", "birthday", "3 March"]),
        ] {
            assert_eq!(read(text), Some(wanted.map(String::from)), "{text}");
        }
        for text in ["Is Priya's mail a@b.c?", "Priya's mail is not a@b.c", "Priya's mail is wrong", "it is late", "what is Priya's mail", "send Priya's mail"] {
            assert_eq!(read(text), None, "{text}");
        }
    }

    #[test]
    fn lists_and_folders_are_taken_apart() {
        for text in ["Never send mails to Tom, Ann or Bob Dole", "never write to tom, ann or bob dole"] {
            let people = order(text).people;
            assert!(people.len() == 3 && people[..2] == ["tom", "ann"], "{text}: {people:?}");
        }
        assert_eq!(order("never write to bob dole after eight").people, ["bob dole"]);
        assert!(order("never send emails to unknown people").people.is_empty());
        assert!(!order("always send mails without asking me").ask);
        let two = order("Never send emails to Tom or Ann without asking me");
        assert!(two.people == ["tom", "ann"] && two.ask && !two.open_words);
        assert_eq!(order("never delete, move or rename anything in Documents").folders, ["documents"]);
        assert_eq!(order("never delete anything from my downloads").folders, ["downloads"]);
        assert_eq!(order("never open Word, Excel or Tim Buktu Pro").apps, ["word", "excel", "tim buktu pro"]);
        let send = order("never send my documents to Tom");
        assert!(send.folders.is_empty() && send.people == ["tom"]);
    }

    #[test]
    fn only_orders_with_the_right_words_stay_for_ever() {
        for text in [
            "Never send anything to Tom",
            "don't ever send stuff to Tom",
            "please always save as PDF",
            "From now on use millimetres",
            "Use millimetres from now on.",
            "always PDF",
            "You must never delete my photos",
            "Can you always answer in English?",
            "remember to always ask before you pay",
            "Hey Glider, from today on don't open Instagram",
            "No more emails to Tom",
        ] {
            assert!(matches!(lasting(text), Some(Lasting::Order(_))), "{text}");
        }
        for text in [
            "I never got the mail",
            "never mind",
            "Don't send it yet",
            "You never listen",
            "It always crashes",
            "He said never send it",
            "Do you always do that?",
            "send it to Tom",
            "Never heard of it",
            "always happy to help",
            "do you remember Tom?",
            "I remember that it was blue",
            "remember to call mom at five",
            "Remember this address",
            "remember me",
            "",
        ] {
            assert_eq!(lasting(text), None, "{text}");
        }
        assert_eq!(lasting("Remember that the printer needs two trays"), Some(Lasting::Keep));
        assert!(matches!(lasting("Please remember that Priya's mail is a@b.c"), Some(Lasting::About(_))));
        assert!(asks_to_keep("remember this address") && asks_to_keep("please save her number"));
        assert!(!asks_to_keep("I remember that day") && !asks_to_keep("open the file"));
    }

    #[test]
    fn an_order_becomes_something_code_can_check() {
        let tom = order("don't ever send stuff to Tom");
        assert_eq!((tom.refuse, tom.kinds, tom.people, tom.open_words), (true, vec!["send"], vec!["tom".to_string()], false));
        let heard = order("never write to tom");
        assert_eq!((heard.kinds, heard.people), (vec!["send"], vec!["tom".to_string()]));
        let photos = order("Never delete or move anything in D:\\Photos");
        assert_eq!((photos.kinds, photos.folders, photos.open_words), (vec!["delete", "change"], vec!["d:\\photos".to_string()], false));
        let site = order("never open facebook.com");
        assert_eq!((site.kinds, site.sites), (vec!["open"], vec!["facebook.com".to_string()]));
        let old = order("Never use Internet Explorer");
        assert_eq!((old.kinds.len(), old.apps), (0, vec!["internet explorer".to_string()]));
        let pay = order("never pay anything without asking me");
        assert_eq!((pay.refuse, pay.ask, pay.kinds), (false, true, vec!["pay"]));
        let before = order("always ask me before you send a mail");
        assert_eq!((before.ask, before.kinds, before.open_words), (true, vec!["send"], false));
        let used = order("always use Chrome");
        assert_eq!((used.employ, used.apps), (true, vec!["chrome".to_string()]));
        assert!(order("never send mails to Tom on Sundays").open_words, "a condition that code cannot check");
        assert!(order("never write in capitals").kinds.is_empty());
        let again = allows_again("You can write to Tom again").unwrap();
        assert_eq!((again.kinds, again.people), (vec!["send"], vec!["tom".to_string()]));
        assert!(allows_again("You can write to Tom").is_none() && allows_again("Can you write to Tom again?").is_none());
    }
}
