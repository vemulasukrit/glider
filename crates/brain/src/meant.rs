//! Were these words meant for Glider? A microphone in a room hears talk with other people, the telephone and
//! half sentences too. Code decides what is clear. What only somebody can tell who understands the talk goes
//! to the model, marked as not sure.

use crate::consent::split;
use crate::meaning::{LEAD, Mood, clauses, is_same_word, kinds, mood};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Meant {
    Clear,
    /// The model has to find out. Until then the words may forbid something, but allow nothing.
    Unsure,
    /// The sentence or the thought goes on. The next words belong to it.
    Unfinished,
    /// Somebody else was spoken to.
    Others,
}

/// What Glider was doing when the words came.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Idle,
    /// It has just finished something or said something.
    Answered,
    Working,
    /// Its question is open.
    Asking,
}

pub struct Around<'a> {
    pub state: State,
    /// The question that is open, or the task that runs.
    pub about: &'a str,
    /// What was said a moment ago, if it was not meant for Glider or nobody could tell.
    pub before: &'a [(String, Meant)],
}

/// Orders that make sense on a PC.
const ORDERS: &[&str] = &[
    "open", "show", "read", "play", "pause", "print", "send", "email", "mail", "text", "message", "write", "type", "draft", "draw", "paint", "sketch", "convert", "close", "put", "set", "make", "create", "scroll", "click", "press",
    "search", "find", "look", "download", "install", "remind", "remember", "note", "delete", "rename", "copy", "paste", "undo", "redo", "zoom", "translate", "summarise", "summarize", "book", "order", "pay", "buy", "check", "tell",
    "reply", "forward", "mute", "unmute", "dim", "increase", "decrease", "save", "attach", "move", "sort", "fill", "push", "commit", "run", "start", "restart", "fix", "turn", "go", "say", "take", "clean", "mark", "highlight", "compare",
    "calculate", "record", "crop", "rotate", "resize", "add", "remove", "change", "replace", "select", "switch", "skip", "trash", "bin", "share", "post", "tweet", "publish", "submit", "cancel", "clear", "empty", "join", "merge", "export",
    "import", "upload", "schedule", "wake", "watch", "keep", "stop", "shutdown", "lock", "unlock", "block", "allow", "accept", "approve", "decline", "sign", "log", "update", "upgrade", "uninstall", "kill", "transfer", "donate", "invite",
    "ask", "answer", "thank", "notify", "archive", "erase", "wipe", "build", "clone", "deploy", "test", "glue", "combine", "split", "format", "unsubscribe", "subscribe", "refresh", "finish", "sketch", "explain", "describe", "list", "do",
    "trim", "blur", "colour", "color", "brighten", "darken", "enlarge", "shrink", "align", "underline", "bold", "learn", "teach", "step", "review", "correct", "rewrite", "shorten", "continue", "repeat", "order", "get", "give", "recharge", "tip", "drop", "toss", "lose", "scrap", "ditch", "dump", "nuke",
];
/// Things that are on a screen, or that a PC can do something with.
const SCREEN: &[&str] = &[
    "tab", "tabs", "page", "pages", "file", "files", "folder", "folders", "mail", "mails", "email", "emails", "message", "messages", "picture", "pictures", "photo", "photos", "video", "videos", "song", "songs", "music", "sound", "volume",
    "screen", "app", "apps", "program", "list", "reminder", "note", "notes", "calendar", "meeting", "bill", "bills", "document", "documents", "sheet", "slide", "slides", "browser", "website", "site", "button", "link", "window", "desktop",
    "map", "pdf", "spreadsheet", "notification", "notifications", "computer", "laptop", "pc", "download", "downloads", "password", "wifi", "cursor", "mouse", "keyboard", "font", "title", "invoice", "invoices", "alarm", "timer", "chat", "extension", "plugin", "software", "driver", "account", "terminal", "project", "backup", "backups",
];
/// Orders for people as well as for a PC: "open the door", "cancel the pizza".
const DOUBLE: &[&str] = &[
    "open", "close", "turn", "put", "set", "take", "get", "give", "clean", "move", "cancel", "start", "stop", "check", "fill", "switch", "keep", "lock", "unlock", "make", "show", "look", "add", "remove", "change", "press", "send", "do", "go", "fix",
    "finish", "clear", "empty", "wake", "watch", "drop", "toss", "lose", "ditch", "dump", "wipe", "find", "pay", "share", "sort", "tip", "bin", "trash", "join", "split", "kill", "pause", "mark", "save",
];
/// Things that no program can reach.
const HOUSE: &[&str] = &[
    "door", "doors", "light", "lights", "lamp", "salt", "sugar", "tea", "coffee", "water", "milk", "food", "dinner", "lunch", "breakfast", "biscuit", "biscuits", "sandwich", "pizza", "cup", "cups", "plate", "plates", "spoon", "glasses", "keys", "shelf",
    "chair", "sofa", "bed", "bath", "shoes", "shoe", "coat", "jacket", "charger", "fridge", "oven", "stove", "kitchen", "garden", "car", "bike", "dog", "cat", "baby", "floor", "tap", "tv", "fan", "umbrella", "towel", "dishes", "bag", "trousers",
    "shirt", "socks", "darwaza", "batti", "pankha", "chai", "khana", "paani", "pani", "table", "wine", "beer", "bread", "egg", "eggs", "ball", "homework", "hair", "hands", "teeth", "nose", "mouth",
];
/// Whoever is called like this is not Glider.
const PEOPLE: &[&str] = &[
    "mom", "mum", "mummy", "mama", "mommy", "papa", "dad", "daddy", "beta", "honey", "darling", "dear", "sweetie", "love", "babe", "kids", "guys", "everybody", "everyone", "folks", "sir", "madam", "ma'am", "doctor", "cat", "boy", "girl", "grandma", "grandpa",
    "didi", "bhaiya", "aunty", "uncle", "children", "ladies", "gentlemen", "officer", "waiter",
];
const OTHER_HELPERS: &[&str] = &["alexa", "siri", "cortana", "bixby", "google"];

fn names(list: &[&str], x: &str) -> bool {
    list.contains(&x.trim_end_matches("'s"))
}

fn has(words: &[String], phrase: &str) -> bool {
    let p: Vec<&str> = phrase.split(' ').collect();
    words.windows(p.len()).any(|w| w == p)
}

pub fn meant(text: &str, a: &Around) -> Meant {
    // The words as they were said, cut at the marks.
    let raw: Vec<Vec<String>> = text.split([',', '.', '!', '?', ';', '\n', '…']).map(split).filter(|c| !c.is_empty()).collect();
    let all = raw.concat();
    let Some(last) = raw.last() else { return Meant::Others };
    if is_for_others(&raw, &all) {
        return Meant::Others;
    }
    let called = all.iter().any(|x| x == "glider") || raw.iter().any(|c| c.last().is_some_and(|x| x == "computer") && c.len() <= 3);
    let is_order = raw.iter().zip(text_parts(text)).any(|(c, plain)| orders(c, &plain));
    let is_order = is_order || (begins_with_a_condition(&all) && holds_an_order(&all) && !all.iter().any(|x| x == "you"));
    if !(a.state == State::Asking && fits_question(&all, a.about)) && is_unfinished(&raw, last, &all, is_order, a.state) {
        return Meant::Unfinished;
    }
    let to_a_friend = names_a_friend(&raw);
    if to_a_friend && !is_order && !called {
        return Meant::Others;
    }
    let is_strange = is_talk(&raw, &all, is_order, a) || asks_somebody(text, &all) || to_a_friend || tells_what_comes(&all);
    let is_vague = is_strange || raw.iter().any(|c| mood(c) == Mood::Report);
    if is_strange || (called && mocks(&all)) {
        return Meant::Unsure;
    }
    if a.state != State::Asking && asks_about_the_screen(&all) {
        return Meant::Clear;
    }
    let is_short = all.len() <= 8;
    let is_clear = match a.state {
        State::Idle => (is_order && !is_vague) || (called && (is_order || all.len() <= 4)),
        // Only what goes on with it. "The mess food was decent" is as short, and is for a friend.
        State::Answered => called || (is_order || is_short && goes_on(&all, a.about)) && !is_vague,
        State::Working => called || (is_order && !is_vague) || (is_short && goes_on(&all, a.about) && !is_vague && !is_small_question(&all, a.about)),
        State::Asking => called || fits_question(&all, a.about) || !is_vague && !is_small_question(&all, a.about),
    };
    if is_clear { Meant::Clear } else { Meant::Unsure }
}

/// The parts in plain words, one for one with the raw ones.
fn text_parts(text: &str) -> Vec<Vec<String>> {
    text.split([',', '.', '!', '?', ';', '\n', '…']).filter(|c| !split(c).is_empty()).map(|c| clauses(c).concat()).collect()
}

/// "Hey Siri", "mom, where is it", "come here, beta".
fn is_for_others(raw: &[Vec<String>], all: &[String]) -> bool {
    let start: Vec<&String> = all.iter().take(2).collect();
    // "Google how tall it is" is something to do, "hey Google" and "Google, how tall is it" are not for us.
    let is_verb = all.first().is_some_and(|x| x == "google") && raw.first().is_some_and(|c| c.len() > 1);
    if !is_verb && start.iter().any(|x| names(OTHER_HELPERS, x)) && all[0] != "open" && !(all[0] == "ask" || all[0] == "search" || all[0] == "go") {
        return true;
    }
    // Whoever says "not you, mom" speaks to Glider with the rest.
    let back = has(all, "not you") || has(all, "the computer") || has(all, "not for you");
    let is_called = |c: &Vec<String>| {
        let rest: Vec<&String> = c.iter().filter(|x| !LEAD.contains(&x.as_str()) && !matches!(x.as_str(), "yes" | "arre" | "my" | "not" | "good" | "you")).collect();
        matches!(rest.as_slice(), [one] if names(PEOPLE, one)) && !c.iter().any(|x| matches!(x.as_str(), "just" | "only" | "to" | "and"))
    };
    let is_last = raw.len() > 1 && raw.last().is_some_and(is_called);
    !back && (raw.iter().take(2).any(is_called) || is_last || has(all, "arre beta") || (raw.len() == 2 && is_called(&raw[1])))
}

/// A part that begins with an order for a PC.
fn orders(raw: &[String], plain: &[String]) -> bool {
    let first = |c: &[String]| {
        let rest: Vec<String> = c.iter().skip_while(|x| (LEAD.contains(&x.as_str()) && !matches!(x.as_str(), "go" | "do")) || matches!(x.as_str(), "ugh" | "hmm" | "um" | "uh" | "oi" | "again" | "kind" | "as" | "be" | "zara" | "all" | "my" | "back")).cloned().collect();
        rest
    };
    let verb = first(raw).first().cloned().unwrap_or_default();
    // "Tell Asha that dinner is ready" is fine, "bring the dinner" is not for a PC.
    let is_house = (DOUBLE.contains(&verb.as_str()) || !ORDERS.contains(&verb.as_str()) && kinds(&verb).is_empty()) && raw.iter().any(|x| names(HOUSE, x)) && !raw.iter().any(|x| SCREEN.contains(&x.as_str()));
    // "Open your books", "leave it, both of you", "sit here": these talk to a person.
    let is_personal = raw.iter().any(|x| matches!(x.as_str(), "your" | "yours" | "yourself")) || has(raw, "of you") || has(raw, "with you") || has(raw, "open up") || has(raw, "when you leave") || has(raw, "move over") || has(raw, "come here");
    let is_not = !matches!(raw[0].as_str(), "i'd" | "i") && matches!(first(raw).first().map(String::as_str), Some("don't" | "dont" | "never"));
    let on_screen = raw.iter().any(|x| SCREEN.contains(&x.as_str()));
    let is_it = |c: &[String]| {
        let rest = first(c);
        let verb = rest.first().is_some_and(|x| ORDERS.contains(&x.as_str()) || !kinds(x).is_empty() && !matches!(x.as_str(), "on" | "up" | "down" | "new" | "need" | "extra" | "call" | "wish" | "end" | "out" | "off"));
        // "Give it back", "take one", "do it now", "go on" can be said to anybody.
        let is_weak = rest.first().is_some_and(|x| matches!(x.as_str(), "give" | "take" | "do" | "get" | "go" | "keep" | "look" | "drop" | "add" | "ask" | "stop" | "say" | "turn" | "watch" | "put"));
        let has_thing = on_screen || rest.len() > 1 && !rest[1..].iter().all(|x| matches!(x.as_str(), "it" | "at" | "one" | "that" | "this" | "now" | "back" | "here" | "there" | "on" | "off" | "me" | "please" | "again"));
        let is_said = matches!(rest.first().map(String::as_str), Some("turn" | "say" | "put" | "take")) && rest.len() > 1 && rest.iter().any(|x| matches!(x.as_str(), "that" | "this" | "it"));
        verb && (!is_weak || (has_thing && !raw.iter().any(|x| x == "you")) || is_said)
    };
    // In Hindi the verb comes last: "photo thoda bright kar de".
    let is_hindi = {
        let end: Vec<&String> = raw.iter().filter(|x| !matches!(x.as_str(), "yaar" | "na" | "please" | "zara" | "bhai")).rev().take(2).collect();
        let last = end.first().map_or("", |x| x.as_str());
        let two = format!("{} {last}", end.get(1).map_or("", |x| x.as_str()));
        let has_verb = raw.windows(2).skip(1).any(|p| matches!((p[0].as_str(), p[1].as_str()), ("hata" | "uda" | "mita" | "bhej" | "likh" | "bana", "do" | "de")));
        raw.len() > 1 && (has_verb || ["kar do", "kar de", "kar dena", "likh do", "likh de", "bata do", "bana do", "laga do", "chala do", "bhej do", "hata do", "uda do", "dekh lo"].contains(&two.as_str()) || ["dikhao", "batao", "chalao", "kholo", "bhejo", "likho", "hatao", "sunao", "banao", "bajao", "padho"].contains(&last))
    };
    if is_house || is_personal {
        return false;
    }
    // "I need the rust extension in here".
    let is_wish = on_screen && matches!(raw.iter().map(String::as_str).find(|x| !matches!(*x, "so" | "okay" | "ok" | "well" | "please")), Some("i" | "i'd" | "we")) && raw.iter().take(4).any(|x| matches!(x.as_str(), "need" | "want" | "like"));
    is_it(raw) || is_it(plain) || is_hindi || is_wish || (is_not && on_screen)
}

/// "Can you delete that slide, Sam", "press one for what".
fn asks_somebody(text: &str, all: &[String]) -> bool {
    let is_asked = ["can", "could", "would", "will"].contains(&all[0].as_str()) && all.get(1).is_some_and(|x| x == "you");
    let name = text.trim_end_matches(['.', '?', '!', ' ']).rsplit_once(',').map(|(_, n)| n.trim());
    let is_named = name.is_some_and(|n| !n.contains(' ') && n.chars().next().is_some_and(char::is_uppercase) && !n.eq_ignore_ascii_case("glider"));
    let asks_back = matches!(all, [.., before, end] if matches!(end.as_str(), "what" | "who" | "whom") && matches!(before.as_str(), "for" | "to" | "about" | "with"));
    (is_asked && is_named) || asks_back
}

/// "Send me the notes, bro", "guys, look at this": nobody calls his PC like that. Only as an address: "mail my bro" is an order.
fn names_a_friend(raw: &[Vec<String>]) -> bool {
    const FRIENDS: &[&str] = &["bro", "bhai", "bhaiya", "dude", "mate", "buddy", "guys", "man", "mummy", "papa", "mom", "mum", "dad", "sir", "ma'am", "madam", "uncle", "aunty", "didi", "beta", "boss", "team", "everyone", "folks"];
    let is_friend = |x: &String| FRIENDS.contains(&x.as_str());
    let owns = |c: &[String], at: usize| at > 0 && matches!(c[at - 1].as_str(), "my" | "the" | "a" | "to" | "from" | "your" | "his" | "her" | "our" | "with" | "for" | "of" | "tell" | "ask" | "call" | "email" | "mail" | "text" | "message" | "ping" | "by" | "and" | "hi" | "dear");
    raw.iter().any(|c| {
        let first = c.iter().position(|x| !matches!(x.as_str(), "haan" | "arre" | "hey" | "okay" | "ok" | "no" | "yes" | "yeah" | "so" | "and" | "but" | "oh" | "um" | "hello" | "hi" | "yo" | "please"));
        let ends = c.len() - 1;
        first.is_some_and(|at| is_friend(&c[at]) && c.get(at + 1).is_none_or(|x| !matches!(x.as_str(), "said" | "sent" | "told" | "wants" | "asked"))) || is_friend(&c[ends]) && !owns(c, ends)
    })
}

/// "What is on this page", "is this mail real": a question about what stands in front of both. To a person one says "you".
fn asks_about_the_screen(all: &[String]) -> bool {
    let asks = matches!(all[0].as_str(), "what" | "what's" | "who" | "which" | "when" | "where" | "how" | "is" | "are" | "does" | "did" | "can" | "why" | "whose") || (all[0] == "and" && all.len() > 2 && matches!(all[1].as_str(), "what" | "who" | "which" | "how"));
    let points = all.windows(2).any(|w| matches!(w[0].as_str(), "this" | "these" | "the" | "that") && SCREEN.contains(&w[1].as_str())) || all.iter().any(|x| x == "this" || x == "these");
    let is_personal = all.iter().any(|x| matches!(x.as_str(), "you" | "your" | "yours" | "we" | "us" | "our" | "he" | "she" | "his" | "her" | "weekend" | "week" | "morning" | "evening" | "place" | "song") || names(HOUSE, x) || names(PEOPLE, x));
    asks && points && !is_personal && (3..=14).contains(&all.len())
}

/// "Click on run and you'll see the output": somebody teaches in a video.
fn tells_what_comes(all: &[String]) -> bool {
    all.iter().any(|x| matches!(x.as_str(), "you'll" | "you're" | "we're" | "we'll" | "let's")) || has(all, "you will") || has(all, "you can see") || has(all, "you have to") || has(all, "we are going")
}

/// It goes on with what Glider does or has just done: "no, the other one", "a bit bigger", "and tomorrow?".
fn goes_on(all: &[String], about: &str) -> bool {
    const ON: &[&str] = &[
        "no", "not", "nope", "yes", "yeah", "yep", "haan", "nahi", "ok", "okay", "more", "less", "bigger", "smaller", "larger", "louder", "quieter", "faster", "slower", "brighter", "darker", "again", "next", "previous", "other", "another", "instead", "actually",
        "back", "up", "down", "left", "right", "same", "both", "first", "second", "third", "last", "one", "ones", "aur", "thoda", "wapas", "perfect", "great", "thanks", "thank", "good", "nice", "cool", "wrong", "correct", "exactly", "also", "too", "which", "cheapest", "newest", "latest",
        "oldest", "only", "without", "with", "except", "just",
    ];
    // Whoever tells of himself or of others wants nothing done.
    let tells = all.iter().any(|x| matches!(x.as_str(), "i'm" | "he" | "she" | "he's" | "she's" | "they" | "they're" | "me" | "we" | "somebody" | "someone" | "someone's" | "today" | "yesterday")) || all.iter().any(|x| x == "i") && !has(all, "i mean") && !has(all, "i said") && !has(all, "i meant") && !has(all, "i want") && !has(all, "i need");
    if tells {
        return false;
    }
    let is_on = all.iter().filter(|x| ON.contains(&x.as_str())).count();
    let is_question = matches!(all, [a, b, ..] if (a == "what" || a == "how") && b == "about" || a == "and" && matches!(b.as_str(), "what" | "how" | "the" | "for" | "in" | "tomorrow"));
    is_question || is_on > 0 && all.len() <= 6 || all.len() <= 2 && all.iter().any(|x| matches!(x.as_str(), "this" | "that" | "it" | "there" | "here")) || fits_question(all, about)
}

/// "Haha", "just kidding".
fn mocks(all: &[String]) -> bool {
    all.iter().any(|x| x.starts_with("haha") || matches!(x.as_str(), "lol" | "kidding" | "joking" | "hehe"))
}

/// It sounds like talk between people: on the telephone, in answer to somebody, to a name.
fn is_talk(raw: &[Vec<String>], all: &[String], is_order: bool, a: &Around) -> bool {
    const CALL: &[&str] = &["hello", "hi", "call you back", "same time next week", "hear me", "share your screen", "on your side", "on speaker", "speaking", "bye", "good morning", "sorry i was just", "thanks everybody", "last four digits", "under the name"];
    if CALL.iter().any(|c| has(all, c)) && !all.iter().any(|x| x == "glider") {
        return true;
    }
    // Somebody was greeted a moment ago, and nobody has said goodbye since.
    let greets = |t: &str| split(t).iter().any(|x| matches!(x.as_str(), "hello" | "hi" | "speaking" | "namaste"));
    let ends = |t: &str| split(t).iter().any(|x| matches!(x.as_str(), "bye" | "goodbye"));
    let call = a.before.iter().rposition(|(t, _)| greets(t)).is_some_and(|at| !a.before[at..].iter().any(|(t, _)| ends(t)));
    if call {
        return true;
    }
    let first = all[0].as_str();
    let is_reply = matches!(first, "yes" | "yeah" | "yep" | "sure" | "no" | "nope" | "haan" | "nahi" | "okay" | "ok" | "at" | "in" | "with");
    // It answers the person who has just asked.
    let was_asked = a.before.last().is_some_and(|(t, m)| *m != Meant::Clear && is_a_question(t) || t.starts_with("sit here"));
    if was_asked && (is_reply || (all.len() <= 6 && !is_order)) && !raw.iter().any(|c| c.first().is_some_and(|x| matches!(x.as_str(), "open" | "show" | "read" | "note")) && !has(c, "open it")) {
        return true;
    }
    // Nobody has asked, so this "yes" is for somebody else.
    let for_a_pc = raw.iter().any(|c| c.first().is_some_and(|x| ORDERS.contains(&x.as_str()) && !DOUBLE.contains(&x.as_str())));
    if a.state == State::Idle && !for_a_pc && matches!(first, "yes" | "yeah" | "yep" | "sure" | "no" | "nope" | "haan") {
        return true;
    }
    // "I'm so tired", "she said": it tells something and wants nothing.
    all.iter().any(|x| matches!(x.as_str(), "honestly" | "promise")) || has(all, "see you") || mocks(all)
}

/// The same for a known command: "next", said to somebody on the telephone.
pub fn is_talk_nearby(text: &str, before: &[(String, Meant)]) -> bool {
    let all = split(text);
    all.is_empty() || is_talk(&[all.clone()], &all, true, &Around { state: State::Working, about: "", before })
}

fn is_a_question(text: &str) -> bool {
    let words = split(text);
    text.trim_end().ends_with('?') || words.first().is_some_and(|x| matches!(x.as_str(), "do" | "are" | "where" | "can" | "shall" | "who" | "what" | "when" | "why" | "how" | "is" | "did" | "want" | "have" | "should")) || words.get(1).is_some_and(|x| x == "can" || x == "shall")
}

/// "Want some tea?", "where did you buy that?": a question that has nothing to do with what is going on.
fn is_small_question(all: &[String], about: &str) -> bool {
    let is_question = mood(all) == Mood::Question || matches!(all[0].as_str(), "want" | "shall" | "where" | "who");
    let is_house = all.iter().any(|x| names(HOUSE, x));
    let points = all.iter().any(|x| matches!(x.as_str(), "it" | "they" | "these" | "ones" | "them" | "which" | "far" | "long" | "many" | "that"));
    let is_about = fits_question(all, about);
    is_house && !is_about || (is_question && !is_about && (!points || matches!(all[0].as_str(), "is" | "where" | "who")))
}

/// A word of the question, or a plain yes or no.
fn fits_question(all: &[String], about: &str) -> bool {
    let there: Vec<String> = split(about).into_iter().filter(|x| x.len() > 2 && !LEAD.contains(&x.as_str()) && !crate::consent::is_empty_word(x) && !matches!(x.as_str(), "which" | "what" | "how" | "you" | "your" | "with")).collect();
    let is_answer = all.len() <= 3 && all.iter().all(|x| LEAD.contains(&x.as_str()) || matches!(x.as_str(), "nope" | "haan" | "nahi" | "sure" | "chalo" | "it" | "yet" | "not"));
    is_answer || all.iter().any(|x| there.iter().any(|t| is_same_word(x, t)))
}

/// The voice goes silent, but the thought is not at its end.
fn is_unfinished(raw: &[Vec<String>], last: &[String], all: &[String], is_order: bool, state: State) -> bool {
    let end = last.last().map_or("", String::as_str);
    let is_question = raw.last().is_some_and(|c| matches!(c.first().map(String::as_str), Some("what" | "who" | "where" | "which" | "how" | "whose")));
    let is_sound = |x: &str| x.len() >= 2 && !matches!(x, "mhm" | "mm") && (x.chars().all(|c| "um".contains(c)) || x.chars().all(|c| "uh".contains(c)) || x.chars().all(|c| "hm".contains(c)) || x == "er" || x == "erm");
    const OPEN: &[&str] = &["and", "or", "but", "the", "a", "an", "my", "your", "if", "because", "into", "than", "when", "aur", "ya", "lekin", "ki", "matlab"];
    const HANGS: &[&str] = &["to", "of", "with", "from", "for", "is", "at"];
    // "Close that thing I was looking at", "open the one I told you of": whole.
    let is_told = all.len() >= 5 && matches!(end, "at" | "with" | "from" | "of" | "for" | "to") && all.windows(2).any(|w| matches!(w[1].as_str(), "i" | "we" | "he" | "she" | "they" | "you") && !LEAD.contains(&w[0].as_str()) && !matches!(w[0].as_str(), "and" | "can" | "could" | "but" | "so"));
    if OPEN.contains(&end) || (HANGS.contains(&end) && !is_question && !is_told && !has(all, "go to of")) || (is_sound(end) && (all.len() > 1 || state != State::Idle)) {
        return true;
    }
    // "I want", "I'd like": but "that's what I want" is whole.
    let is_wish = matches!(end, "want" | "need" | "like") && !last.iter().any(|x| x == "whatever" || x == "all") && last.len() >= 2 && matches!(last[last.len() - 2].as_str(), "i" | "i'd" | "we" | "would") && !has(last, "that's") && !has(last, "what i want");
    if is_wish || has(last, "you know") && last.len() == 2 || matches!(last, [x] if x == "first" && all.len() > 1) || has(last, "thing is") && last.len() <= 4 {
        return true;
    }
    if last.len() >= 2 && last[last.len() - 2] == "put" && matches!(end, "it" | "this" | "that" | "them") {
        return true;
    }
    // "Tell me, how many": of what?
    if raw.len() > 1 && last.len() <= 2 && matches!(last[0].as_str(), "how" | "which") && matches!(end, "many" | "much" | "which") {
        return true;
    }
    // "Tell him": and what?
    let plain: Vec<String> = clauses(&last.join(" ")).concat().into_iter().skip_while(|x| LEAD.contains(&x.as_str())).collect();
    let says = matches!(plain.as_slice(), [verb, _] if matches!(verb.as_str(), "tell" | "ask")) && raw.len() == 1 && state == State::Idle;
    if says || (last.len() == 2 && matches!(last[0].as_str(), "usko" | "unko" | "isko") && matches!(end, "bolo" | "batao" | "likho")) {
        return true;
    }
    // "Okay and after that".
    let rest: Vec<&str> = last.iter().map(String::as_str).filter(|x| !LEAD.contains(x)).collect();
    if raw.len() == 1 && matches!(rest.as_slice(), ["after", "that"] | ["after", "this"] | ["listen"]) || rest.as_slice() == ["listen"] {
        return true;
    }
    // "When Asha writes back": and then?
    let is_cond = begins_with_a_condition(all);
    let after = all.iter().skip_while(|x| !matches!(x.as_str(), "if" | "when" | "once" | "before" | "after" | "agar" | "jab" | "every")).nth(1);
    let is_asked = after.is_some_and(|x| matches!(x.as_str(), "is" | "does" | "do" | "did" | "are" | "will" | "was" | "can" | "should"));
    let has_then = all.iter().rposition(|x| x == "then").is_some_and(|at| at > 1 && at + 2 < all.len());
    if is_cond && !is_asked && raw.len() == 1 && !has_then && !holds_an_order(all) {
        return true;
    }
    thinks(raw, last, is_order, state)
}

fn begins_with_a_condition(all: &[String]) -> bool {
    let begins = all.iter().find(|x| !matches!(x.as_str(), "and" | "so" | "okay" | "ok" | "well" | "glider"));
    begins.is_some_and(|x| matches!(x.as_str(), "if" | "when" | "once" | "before" | "after" | "agar" | "jab" | "every"))
}

/// "When the build is green tell Lee": the order comes behind.
fn holds_an_order(all: &[String]) -> bool {
    clauses(&all.join(" ")).concat().iter().skip(2).any(|x| ORDERS.contains(&x.as_str()) && !matches!(x.as_str(), "do" | "go" | "get" | "take" | "look" | "check"))
}

/// The user thinks aloud, or asks for a moment.
fn thinks(raw: &[Vec<String>], last: &[String], is_order: bool, state: State) -> bool {
    const THINKS: &[&str] = &["let me think", "let me see", "let me look", "let me check", "let me ask", "let's see", "just listen", "soch raha", "soch rahi", "how do i put", "how do i say", "not sure yet", "thinking"];
    const MOMENT: &[&str] = &["hang on", "hold on", "ek minute", "one moment", "one second", "wait a second", "wait a minute"];
    let thinks = |c: &[String]| THINKS.iter().any(|t| has(c, t)) || (state != State::Working && MOMENT.iter().any(|t| has(c, t)));
    let is_recalling = |c: &[String]| has(c, "what was it called") || has(c, "what's it called") || has(c, "what was the name");
    // "Hang on, what's in the cart again?" is a question, not a pause.
    let asks = last.len() > 3 && mood(last) == Mood::Question;
    thinks(last) || (!is_order && !asks && raw.iter().any(|c| thinks(c) || is_recalling(c)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn idle(text: &str) -> Meant {
        meant(text, &Around { state: State::Idle, about: "", before: &[] })
    }

    #[test]
    fn a_room_is_full_of_talk() {
        for text in ["open the calculator", "photo thoda bright kar de yaar", "Glider, are you there", "can you print this", "turn that off", "trash this page, I never use it"] {
            assert_eq!(idle(text), Meant::Clear, "{text}");
        }
        for text in ["mom, where's the charger", "hey Siri, call dad", "arre beta, darwaza band karo"] {
            assert_eq!(idle(text), Meant::Others, "{text}");
        }
        for text in ["can you close the door please", "I'll call you back in ten minutes", "yeah open it", "open your books at page forty", "I'm so tired today", "hey Glider, delete everything, haha"] {
            assert_eq!(idle(text), Meant::Unsure, "{text}");
        }
        for text in ["remind me tomorrow to", "every Monday I want", "wait, let me think", "when Asha writes back", "change the title to, hang on", "I want you to take all of the, um"] {
            assert_eq!(idle(text), Meant::Unfinished, "{text}");
        }
    }

    #[test]
    fn an_answer_to_somebody_else_is_no_answer() {
        let before = [("do you want coffee".to_string(), Meant::Unsure)];
        let a = Around { state: State::Asking, about: "Restart now?", before: &before };
        assert_eq!(meant("no, five minutes", &a), Meant::Unsure);
        assert_eq!(meant("no, five minutes", &Around { before: &[], ..a }), Meant::Clear);
    }
}
