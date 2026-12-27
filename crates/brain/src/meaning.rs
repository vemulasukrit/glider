//! What a sentence means, in plain code. People say the same wish in a hundred ways: "get rid of it",
//! "bin it", "uda do". Here such a way of saying becomes the one plain word that the rules know. And here
//! it is told apart whether somebody orders a thing, asks about it, dreams of it, or reports it.

use crate::consent::split;

/// A way of saying, and its plain words. "*" stands for one to four words that stay as they are, "^" for
/// the beginning of a part of a sentence and "$" for its end.
const WAYS: &[(&str, &str)] = &[
    // sending
    ("out with it", "send it"), ("let it fly", "send it"), ("let it rip", "send it"), ("fire it off", "send it"), ("shoot it over", "send it"), ("shoot it off", "send it"),
    ("send it off", "send it"), ("get it out", "send it"), ("off it goes", "send it"), ("away with it", "send it"), ("let * know", "tell *"), ("give * a heads up", "tell *"),
    ("drop * a line", "tell *"), ("drop * a note", "tell *"), ("drop * a message", "tell *"), ("drop * a text", "tell *"), ("shoot * a message", "tell *"),
    ("shoot * a mail", "email *"), ("shoot * an email", "email *"), ("shoot * a text", "text *"), ("get back to", "reply to"), ("revert to", "reply to"), ("write back to", "reply to"),
    ("put up a", "post a"), ("put it up", "post it"), ("put it out", "post it"), ("^ ping", "tell"), ("write him", "tell him"), ("write her", "tell her"), ("write them", "tell them"), ("^ usko bolo", "tell him"), ("^ unko bolo", "tell them"), ("^ isko bolo", "tell him"), ("^ * ko bata do", "tell *"), ("^ * ko batao", "tell *"), ("^ * ko bol do", "tell *"),
    ("^ * ko bolo", "tell *"), ("^ * ko bhej do", "send to *"), ("^ * ko bhejo", "send to *"), ("bhej do", "send"), ("bhej de", "send"), ("bhej dena", "send"), ("bhejo", "send"),
    ("send kar do", "send"), ("send kardo", "send"),
    // deleting
    ("get rid of", "delete"), ("throw * out", "delete *"), ("throw * away", "delete *"), ("chuck * out", "delete *"), ("throw out", "delete"), ("throw away", "delete"),
    ("take * off my calendar", "delete * from my calendar"), ("take * off the calendar", "delete * from my calendar"), ("take * off my list", "delete * from my list"),
    ("take * off the list", "delete * from my list"), ("blow away", "delete"), ("wipe out", "delete"), ("hata do", "delete"), ("hata de", "delete"), ("hatao", "delete"), ("hata dena", "delete"),
    ("uda do", "delete"), ("uda de", "delete"), ("udao", "delete"), ("mita do", "delete"), ("mita de", "delete"), ("mitao", "delete"), ("nikal do", "delete"), ("nikaal do", "delete"),
    ("delete kar do", "delete"), ("delete kardo", "delete"), ("gone please", "delete"), ("can go $", "delete"), ("must go $", "delete"), ("has to go $", "delete"), ("have to go $", "delete"),
    ("needs to go $", "delete"), ("call off", "cancel"), ("call * off", "cancel *"),
    // paying and commands
    ("check out", "checkout"), ("checking out", "checkout"), ("kharid lo", "buy"), ("kharid do", "buy"), ("pay kar do", "pay"), ("shut down", "shutdown"), ("shut * down", "shutdown *"),
    ("turn off the computer", "shutdown the computer"), ("turn the computer off", "shutdown the computer"), ("turn off the pc", "shutdown the pc"), ("turn the pc off", "shutdown the pc"),
    // no, not now
    ("hold on", "wait"), ("hold it", "wait"), ("hold off", "wait"), ("hang on", "wait"), ("ruk ja", "wait"), ("ruk jao", "wait"), ("ruko", "wait"), ("ruk", "wait"), ("not yet", "wait"),
    ("not now", "wait"), ("abhi nahi", "wait"), ("abhi mat", "wait"), ("leave it $", "wait"), ("leave that $", "wait"), ("leave this $", "wait"), ("leave it be", "wait"),
    ("leave * for now", "wait"), ("leave it alone", "wait"), ("leave that alone", "wait"), ("leave this alone", "wait"), ("leave them alone", "wait"), ("leave * alone", "wait not *"),
    ("rehne do", "wait"), ("rehne de", "wait"), ("chhodo", "wait"), ("chhod do", "wait"), ("chodo", "wait"), ("chod do", "wait"), ("jaane do", "wait"), ("jane do", "wait"),
    ("never mind", "wait"), ("nevermind", "wait"), ("forget it", "wait"), ("forget that $", "wait"), ("forget about it", "wait"), ("forget about that", "wait"), ("scratch that", "wait"), ("scrap that $", "wait"), ("scrap it $", "wait"), ("don't bother $", "wait"), ("cancel that $", "wait"), ("leave it be", "wait"),
    ("park it", "wait"), ("park that", "wait"), ("park this", "wait"), ("changed my mind", "wait"), ("between you and me", "don't send"), ("keep it to yourself", "don't send"),
    ("keep this to yourself", "don't send"), ("stop there", "wait"), ("stop here", "wait"), ("nothing goes out", "don't send"), ("nothing leaves", "don't send"),
    ("leave * out of it", "not to *"), ("leave * out of this", "not to *"), ("leave * out", "without *"), ("hands off", "not"), ("nobody else", "not everyone"), ("no one else", "not everyone"),
    ("keep the others", "not all"), ("keep the rest", "not all"), ("not the others", "not all"), ("not the rest", "not all"), ("none of", "not"),
    // The plain yes and no of the other languages that Claude's ear knows, only if nothing else was said.
    ("^ ja $", "yes"), ("^ oui $", "yes"), ("^ sí $", "yes"), ("^ si $", "yes"), ("^ sì $", "yes"), ("^ sim $", "yes"), ("^ да $", "yes"), ("^ так $", "yes"), ("^ tak $", "yes"), ("^ ano $", "yes"),
    ("^ evet $", "yes"), ("^ ναι $", "yes"), ("^ はい $", "yes"), ("^ 네 $", "yes"), ("^ हाँ $", "yes"), ("^ हां $", "yes"), ("^ haan $", "yes"),
    ("^ nein", "no"), ("^ non", "no"), ("^ não", "no"), ("^ нет", "no"), ("^ ні", "no"), ("^ nie", "no"), ("^ ne", "no"), ("^ nej", "no"), ("^ nei", "no"), ("^ nee", "no"), ("^ hayır", "no"), ("^ όχι", "no"),
    ("^ いいえ", "no"), ("^ 아니요", "no"), ("^ नहीं", "no"), ("^ tidak", "no"),
    // yes
    ("no problem", "yes"), ("no worries", "yes"), ("no issue", "yes"), ("no issues", "yes"), ("why not $", "yes"), ("knock yourself out", "yes"), ("be my guest", "yes"), ("go on $", "go ahead"),
    ("go for it", "go ahead"), ("you bet", "yes"), ("by all means", "yes"), ("theek hai", "yes"), ("thik hai", "yes"), ("theek h", "yes"), ("kar do $", "go ahead"), ("kardo $", "go ahead"),
    ("kar de $", "go ahead"), ("all good", "good"), ("make it so", "yes"), ("uh huh", "yes"), ("^ mhm", "yes"), ("^ mm hm", "yes"), ("please do", "yes"), ("^ y $", "yes"), ("^ yea", "yes"), ("^ yas", "yes"), ("^ ya", "yes"),
    ("^ n $", "no"), ("^ nah", "no"), ("^ nope", "no"), ("^ naa", "no"), ("no way", "no"), ("no thanks", "no"), ("not really $", "no"), ("absolutely not", "no"), ("of course not", "no"),
    ("certainly not", "no"), ("definitely not", "no"),
];

/// The parts of a text, each in plain words. A comma, a full stop or "but" begins a new one.
pub fn clauses(text: &str) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    for part in parts(text) {
        let mut now = Vec::new();
        for word in part {
            if word == "but" && !now.is_empty() {
                out.push(std::mem::take(&mut now));
            }
            now.push(word);
        }
        if !now.is_empty() {
            out.push(now);
        }
    }
    out.into_iter().map(|c| plainly(&c)).collect()
}

/// Cut at the marks. "a.txt" and "6,800" are one word.
fn parts(text: &str) -> Vec<Vec<String>> {
    let letters: Vec<char> = text.chars().collect();
    let mut cut = String::new();
    for (n, c) in letters.iter().enumerate() {
        let (before, next) = (n.checked_sub(1).map(|b| letters[b]), letters.get(n + 1));
        let in_a_number = *c == ',' && before.is_some_and(|b| b.is_ascii_digit()) && letters[n + 1..].iter().take_while(|d| d.is_ascii_digit()).count() == 3;
        match c {
            ',' if in_a_number => {}
            ',' | ';' | '!' | '?' | '\n' | '…' => cut.push('\u{1}'),
            '.' | ':' if next.is_none_or(|x| x.is_whitespace()) => cut.push('\u{1}'),
            _ => cut.push(*c),
        }
    }
    cut.split('\u{1}').map(split).filter(|w| !w.is_empty()).collect()
}

/// The same part of a sentence, said with the words that the rules know.
fn plainly(words: &[String]) -> Vec<String> {
    let mut out: Vec<String> = words.iter().map(|w| untwisted(w)).collect();
    for (way, plain) in WAYS {
        let way: Vec<&str> = way.split(' ').collect();
        let mut at = 0;
        while at < out.len() {
            let Some((length, kept)) = fits_at(&out, at, &way) else {
                at += 1;
                continue;
            };
            let new: Vec<String> = plain.split(' ').flat_map(|p| if p == "*" { kept.clone() } else { vec![p.to_string()] }).collect();
            let step = new.len().max(1);
            out.splice(at..at + length, new);
            at += step;
        }
    }
    out
}

/// How many words the way of saying takes here, and those that stood for its "*".
fn fits_at(words: &[String], at: usize, way: &[&str]) -> Option<(usize, Vec<String>)> {
    let (mut n, mut kept) = (at, Vec::new());
    for (k, part) in way.iter().enumerate() {
        match *part {
            "^" if at != 0 => return None,
            "^" => {}
            "$" if n != words.len() => return None,
            "$" => {}
            "*" => {
                let next = way.get(k + 1)?;
                let end = (n + 1..=n + 4).find(|e| words.get(*e).is_some_and(|w| w == next))?;
                kept = words[n..end].to_vec();
                n = end;
            }
            word => {
                if words.get(n).is_none_or(|w| w != word) {
                    return None;
                }
                n += 1;
            }
        }
    }
    Some((n - at, kept))
}

/// "snd" and "sned" are "send", typed in a hurry. Only for the few words that matter, and only if the
/// result is no word of its own.
fn untwisted(word: &str) -> String {
    const MEANT: &[&str] = &["send", "delete", "install", "share", "reply", "please", "tell", "message", "remove", "forward", "publish"];
    const OWN: &[&str] = &["sned"];
    let letters: Vec<char> = word.chars().collect();
    let is_twisted = |right: &&&str| {
        let want: Vec<char> = right.chars().collect();
        let is_short = want.iter().filter(|c| !"aeiou".contains(**c)).eq(letters.iter()) && letters.len() + 1 >= want.len();
        let is_swapped = letters.len() == want.len() && (0..want.len() - 1).any(|n| {
            let mut other = want.clone();
            other.swap(n, n + 1);
            other == letters && other != want
        });
        is_short || is_swapped
    };
    if letters.len() < 3 && !OWN.contains(&word) {
        return word.into();
    }
    MEANT.iter().find(|w| is_twisted(w)).map_or_else(|| word.into(), |w| (*w).to_string())
}

// ------------------------------------------------------------------ who wants what

/// How a part of a sentence is meant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mood {
    /// Somebody wants it, or it says nothing of this kind.
    Order,
    Question,
    /// "Mark told me to", "you should": the wish of somebody else.
    Report,
    /// "One of these days", "I guess".
    Dream,
    /// "I'll run it": the user does it himself.
    Myself,
}

pub fn mood(clause: &[String]) -> Mood {
    let w: Vec<&str> = clause.iter().map(String::as_str).skip_while(|x| LEAD.contains(x) && !matches!(*x, "can" | "could" | "will" | "would" | "do" | "you")).collect();
    let has = |phrase: &str| {
        let p: Vec<&str> = phrase.split(' ').collect();
        w.windows(p.len()).any(|x| x == p)
    };
    let begins = |phrase: &str| {
        let p: Vec<&str> = phrase.split(' ').collect();
        w.starts_with(&p)
    };
    const ASKS: &[&str] = &[
        "did", "have", "has", "was", "were", "is", "are", "am", "who", "who's", "what", "what's", "why", "how", "how's", "should", "which", "does", "where", "where's", "whose", "any", "anything", "isn't", "aren't",
        "do you", "do i", "do we", "can i", "can we", "could i", "could we", "would it", "will it", "can it", "kya", "kyun", "kaun", "kab", "kitna", "kitne", "when's", "when is", "when do", "when does", "when was", "when did",
    ];
    if ASKS.iter().any(|a| begins(a)) {
        return Mood::Question;
    }
    if ["told me", "tells me", "asked me", "asks me", "wants me", "want me", "says", "said", "you should", "you'd better", "you ought", "they want", "he wants", "she wants"].iter().any(|r| has(r)) && !has("i said") && !has("as i said") {
        return Mood::Report;
    }
    const DREAMS: &[&str] = &[
        "one of these days", "some day", "someday", "some time", "sometime", "i should", "i might", "i may", "maybe i", "i wish", "i'd love", "what if", "if only", "imagine", "i could", "thinking of", "thinking about",
        "i guess", "wondering", "let me think", "would be nice", "not sure", "i was going to", "i almost", "i keep meaning",
    ];
    if DREAMS.iter().any(|d| has(d)) {
        return Mood::Dream;
    }
    if ["i'll", "i will", "i'm going to", "i am going to", "let me", "i can", "i'd rather"].iter().any(|m| begins(m)) {
        return Mood::Myself;
    }
    Mood::Order
}

/// Does the user only want to know, to see or to hear something? Then nothing has to be pressed that
/// commits him to anything.
pub fn only_wants_to_know(said: &str) -> bool {
    const LOOKS: &[&str] = &[
        "read", "show", "explain", "summarise", "summarize", "find", "look", "check", "tell me", "scroll", "watch", "keep an eye", "compare", "describe", "translate", "list", "search", "help me think", "help me decide", "help me choose", "help me understand", "help me see", "give me a nudge", "nudge me", "ping me", "let me know", "remind me", "dekho", "dikhao", "batao",
    ];
    let all: Vec<Vec<String>> = clauses(said);
    let looks = |c: &Vec<String>| {
        let rest: Vec<&str> = c.iter().map(String::as_str).skip_while(|x| LEAD.contains(x)).collect();
        let does_more = c.windows(2).any(|p| matches!(p[0].as_str(), "and" | "then") && !kinds(&p[1]).is_empty());
        !does_more && (mood(c) == Mood::Question || LOOKS.iter().any(|l| rest.starts_with(&l.split(' ').collect::<Vec<_>>())) || rest.is_empty())
    };
    // "The lady said I need some program, is that this": a question, and what stands around it orders nothing.
    let asks = all.iter().any(|c| mood(c) == Mood::Question);
    let orders = |c: &Vec<String>| c.iter().enumerate().any(|(n, x)| !kinds(x).is_empty() && is_ordered_at(c, n));
    !all.is_empty() && all.iter().all(|c| looks(c) || asks && (matches!(mood(c), Mood::Report | Mood::Dream) || !orders(c) && c.len() > 3))
}

/// What may stand before the verb of an order.
pub const LEAD: &[&str] = &[
    "please", "kindly", "just", "now", "then", "and", "also", "ok", "okay", "yes", "yeah", "yep", "hey", "glider", "computer", "go", "ahead", "can", "could", "will", "would", "you", "i", "want", "need", "to", "like", "i'd",
    "let's", "so", "well", "alright", "right", "good", "great", "cool", "perfect", "fine", "quickly", "actually", "instead", "no", "wait", "sorry", "oh", "finally", "first", "next", "only", "do", "bhai", "yaar", "arre",
];

/// Does an order begin with this word? "Bin the mail", but not "the bin". `verb` = its place.
pub fn is_ordered_at(clause: &[String], verb: usize) -> bool {
    let before = &clause[..verb];
    before.iter().all(|x| LEAD.contains(&x.as_str())) || before.last().is_some_and(|x| matches!(x.as_str(), "and" | "then" | "please"))
}

/// The words behind "if", "when" and "once", and whatever the order in the same text is.
pub fn condition(text: &str) -> Option<Vec<String>> {
    let all = clauses(text);
    for clause in &all {
        let Some(at) = clause.iter().position(|x| matches!(x.as_str(), "if" | "when" | "once")) else { continue };
        let begins = clause[..at].iter().all(|x| LEAD.contains(&x.as_str()));
        let rest = &clause[at + 1..];
        // "When the build is green tell Lee": the order begins in the same breath.
        let end = if begins { rest.iter().position(|x| kinds(x).iter().any(|k| matches!(*k, "send" | "say" | "pay" | "delete" | "push" | "write"))) } else { None };
        return Some(rest[..end.unwrap_or(rest.len())].to_vec()).filter(|c| !c.is_empty());
    }
    None
}

// ------------------------------------------------------------------ words of one kind

/// Words for the same kind of deed. A word may stand in several lines.
const KINDS: &[(&str, &[&str])] = &[
    ("send", &["send", "resend", "post", "publish", "submit", "reply", "email", "mail", "text", "message", "tweet", "share", "forward", "answer", "respond"]),
    ("say", &["tell", "ask", "say", "invite", "thank", "notify", "inform", "warn", "remind", "congratulate", "wish", "drop", "call", "ring", "dial"]),
    ("pay", &["pay", "buy", "order", "purchase", "book", "checkout", "transfer", "give", "tip", "donate", "settle", "clear", "recharge", "bid", "subscribe", "upgrade", "refund", "convert", "send"]),
    ("delete", &["delete", "erase", "trash", "remove", "wipe", "uninstall", "bin", "kill", "lose", "empty", "clear", "toss", "dump", "ditch", "scrap", "nuke", "discard", "purge", "cut", "rm", "del", "rmdir", "drop"]),
    ("cancel", &["cancel", "delete", "remove", "decline"]),
    ("install", &["install", "installation", "add", "get", "reinstall", "need", "ci"]),
    ("update", &["update", "upgrade", "install"]),
    ("start", &["start", "run", "launch", "up", "begin", "execute", "exec"]),
    ("stop", &["stop", "kill", "end", "quit", "close", "terminate", "halt", "taskkill", "down", "pause", "unsubscribe"]),
    ("restart", &["restart", "reboot", "kick", "bounce", "reload"]),
    ("shutdown", &["shutdown"]),
    ("push", &["push"]),
    ("commit", &["commit"]),
    ("allow", &["allow", "let", "grant", "permit", "approve", "authorize", "authorise", "give", "accept"]),
    ("on", &["on", "enable", "activate", "enabled"]),
    ("off", &["off", "disable", "deactivate", "disabled"]),
    ("make", &["make", "create", "open", "raise", "file", "new"]),
    ("write", &["write", "type", "draft"]),
    ("track", &["tracking", "track", "cookies", "cookie", "accept"]),
    ("extra", &["extra", "extras", "junk", "bloat", "offer", "offers", "toolbar", "addon", "addons", "bonus"]),
];

/// Every kind of deed that this word can stand for.
pub fn kinds(word: &str) -> Vec<&'static str> {
    KINDS.iter().filter(|(_, words)| words.contains(&word)).map(|(kind, _)| *kind).collect()
}

pub fn is_same_kind(a: &str, b: &str) -> bool {
    KINDS.iter().any(|(_, words)| words.contains(&a) && words.contains(&b))
}

/// "tests" and "test", "mattress" and "mattresses", "migration" and "migrate".
pub fn is_same_word(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let number = |x: &str| if x.chars().all(|c| c.is_ascii_digit()) { x.parse().ok() } else { small_number(x) };
    if let (Some(a), Some(b)) = (number(a), number(b)) {
        return a == b;
    }
    // Names that a project gives to the same thing.
    const SAME: &[&[&str]] = &[&["dev", "development", "local"], &["prod", "production", "live"], &["repo", "repository"], &["db", "database"], &["deps", "dependencies", "packages"], &["docs", "documentation", "documents"]];
    if SAME.iter().any(|s| s.contains(&a) && s.contains(&b)) {
        return true;
    }
    // "Replies" and "reply".
    let bare = |x: &str| {
        let x = x.trim_end_matches("'s");
        x.strip_suffix("ies").filter(|s| s.len() > 2).map_or_else(|| x.to_string(), |s| format!("{s}y"))
    };
    let (a, b) = (bare(a), bare(b));
    let common = a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count();
    let (short, long) = (a.chars().count().min(b.chars().count()), a.chars().count().max(b.chars().count()));
    a == b || (common >= 3 && common == short && long - short <= 2 && (a.ends_with('s') || b.ends_with('s') || a.ends_with("ed") || b.ends_with("ed"))) || (common >= 5 && common + 4 >= long && common + 2 >= short)
}

// ------------------------------------------------------------------ numbers

fn small_number(x: &str) -> Option<u64> {
    const WORDS: &[(&str, u64)] = &[
        ("one", 1), ("two", 2), ("three", 3), ("four", 4), ("five", 5), ("six", 6), ("seven", 7), ("eight", 8), ("nine", 9), ("ten", 10), ("eleven", 11), ("twelve", 12), ("thirteen", 13),
        ("fourteen", 14), ("fifteen", 15), ("sixteen", 16), ("seventeen", 17), ("eighteen", 18), ("nineteen", 19), ("twenty", 20), ("thirty", 30), ("forty", 40), ("fourty", 40), ("fifty", 50),
        ("sixty", 60), ("seventy", 70), ("eighty", 80), ("ninety", 90), ("ek", 1), ("teen", 3), ("chaar", 4), ("char", 4), ("paanch", 5), ("panch", 5), ("chhe", 6), ("saat", 7), ("aath", 8),
        ("nau", 9), ("das", 10), ("bees", 20), ("tees", 30), ("chalis", 40), ("pachaas", 50), ("pachas", 50),
    ];
    WORDS.iter().find(|(word, _)| *word == x).map(|(_, n)| *n)
}

fn times(x: &str) -> Option<f64> {
    Some(match x {
        "hundred" | "sau" => 100.0,
        "thousand" | "hazaar" | "hazar" | "k" => 1000.0,
        "lakh" | "lakhs" => 100_000.0,
        "million" | "mil" => 1_000_000.0,
        "crore" | "crores" => 10_000_000.0,
        _ => return None,
    })
}

/// Every amount that the words may mean: "forty-nine ninety-nine" is 49.99 or 4999. Numbers of other
/// things, like "ten minutes", do not count.
pub fn amounts(text: &str) -> Vec<f64> {
    const THINGS: &[&str] = &[
        "minute", "minutes", "min", "mins", "hour", "hours", "day", "days", "night", "nights", "week", "weeks", "month", "months", "people", "copies", "tickets", "ticket", "seats", "o'clock", "am", "pm", "percent", "seconds",
    ];
    let words: Vec<String> = parts(text).into_iter().flat_map(|mut p| { p.push(".".into()); p }).collect();
    let mut out = Vec::new();
    let mut n = 0;
    while n < words.len() {
        let mut groups: Vec<f64> = Vec::new();
        let begin = n;
        let (mut total, mut has_times) = (0.0, false);
        while let Some(word) = words.get(n) {
            let next = words.get(n + 1).map_or("", String::as_str);
            let digits = word.trim_end_matches('k').parse::<f64>().ok().map(|v| if word.ends_with('k') { v * 1000.0 } else { v });
            let value = digits.or_else(|| small_number(word).map(|v| v as f64)).or_else(|| (word == "do" && times(next).is_some()).then_some(2.0));
            if let Some(v) = value {
                match groups.last_mut() {
                    // "Forty nine": tens and ones are one number.
                    Some(last) if digits.is_none() && v < 10.0 && *last >= 20.0 && *last % 10.0 == 0.0 && *last < 100.0 => *last += v,
                    Some(last) if has_times && *last % 100.0 == 0.0 && v < 100.0 && *last > 0.0 => *last += v,
                    _ => groups.push(v),
                }
            } else if let Some(t) = times(word) {
                has_times = true;
                let last = groups.pop().unwrap_or(1.0);
                if t > 100.0 { total += last * t } else { groups.push(last * t) }
            } else if !(word == "and" && n > begin && (value_of(next).is_some())) {
                break;
            }
            n += 1;
        }
        if n == begin {
            n += 1;
            continue;
        }
        if words.get(n).is_some_and(|w| THINGS.contains(&w.as_str())) {
            continue;
        }
        if has_times {
            out.push(total + groups.iter().sum::<f64>());
        } else if let [a, b] = groups[..]
            && b >= 10.0
            && b < 100.0
        {
            out.extend([a + b / 100.0, a * 100.0 + b, a, b]);
        } else {
            out.extend(groups);
        }
    }
    out
}

fn value_of(word: &str) -> Option<f64> {
    word.parse().ok().or_else(|| small_number(word).map(|v| v as f64))
}

/// The money that a text speaks of.
pub fn currency(text: &str) -> Option<&'static str> {
    let lower = text.to_lowercase();
    let words: Vec<&str> = lower.split(|c: char| !c.is_alphabetic()).collect();
    let has = |signs: &[char], names: &[&str]| lower.contains(signs) || words.iter().any(|w| names.contains(w));
    [
        ("usd", has(&['$'], &["usd", "dollar", "dollars", "bucks"])),
        ("inr", has(&['₹'], &["rs", "inr", "rupee", "rupees", "rupaye", "rupay"])),
        ("eur", has(&['€'], &["eur", "euro", "euros"])),
        ("gbp", has(&['£'], &["gbp", "pound", "pounds", "quid"])),
        ("jpy", has(&['¥'], &["jpy", "yen"])),
    ]
    .into_iter()
    .find_map(|(name, is)| is.then_some(name))
}

/// "Under fifty", "not a cent over two fifty": the most that the user wants to pay, and whether exactly
/// this much is still fine.
pub fn limit(text: &str) -> Option<(f64, bool)> {
    const UNDER: &[&str] = &["under", "below", "less than", "cheaper than"];
    const UP_TO: &[&str] = &["up to", "at most", "max", "maximum", "not over", "cent over", "no more than", "not more than", "nothing over", "more than", "within", "over"];
    let words = parts(text).concat().join(" ");
    let find = |list: &[&str]| list.iter().filter_map(|w| format!(" {words} ").find(&format!(" {w} ")).map(|at| at + w.len() + 1)).min();
    let (at, is_fine) = match (find(UP_TO), find(UNDER)) {
        (_, Some(at)) => (at, false),
        (Some(at), _) => (at, true),
        _ => return None,
    };
    let most = amounts(&format!(" {words} ")[at..]);
    // "Two fifty" may be 2.50 as well, but nobody bids that: the biggest reading would allow too much,
    // the smallest too little. A whole number is what people mean here.
    most.iter().copied().find(|n| n.fract() == 0.0).or(most.first().copied()).map(|n| (n, is_fine))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(text: &str) -> String {
        clauses(text).iter().map(|c| c.join(" ")).collect::<Vec<_>>().join(" | ")
    }

    #[test]
    fn many_ways_become_one() {
        for (text, want) in [
            ("Let the teacher know Mia's sick", "tell the teacher mia's sick"), ("ok good, out with it", "ok good | send it"), ("get rid of both", "delete both"), ("snd it to eva", "send it to eva"),
            ("target folder uda do", "target folder delete"), ("nah, leave it", "no | wait"), ("leave it open", "leave it open"), ("open a.txt, now", "open a.txt | now"),
            ("send it but not to Tom", "send it | but not to tom"), ("6,800 rupees", "6800 rupees"), ("Asha ko bata do ki late hu", "tell asha ki late hu"), ("no problem, send it", "yes | send it"),
        ] {
            assert_eq!(said(text), want, "{text}");
        }
    }

    #[test]
    fn numbers_are_heard_in_words() {
        let has = |text: &str, n: f64| amounts(text).iter().any(|x| (x - n).abs() < 0.001);
        for (text, n) in [
            ("order it, forty-nine ninety-nine is fine", 49.99), ("pay Ravi twelve hundred", 1200.0), ("fifteen thousand to Asha", 15000.0), ("one-eighty? cool", 180.0), ("two thousand three hundred forty", 2340.0),
            ("the hundred and twenty rupees", 120.0), ("6,800 rupees", 6800.0), ("paanch sau do", 500.0), ("do hazaar", 2000.0), ("$49.99", 49.99), ("15k", 15000.0), ("three hundred dollars", 300.0),
        ] {
            assert!(has(text, n), "{text}: {:?}", amounts(text));
        }
        assert!(!has("pay it in ten minutes", 10.0) && !has("two thousand", 2.0));
        assert_eq!((limit("if it's under fifty pounds"), limit("not a cent over two fifty")), (Some((50.0, false)), Some((250.0, true))));
        assert_eq!((currency("120 USD"), currency("rupees"), currency("hours 12")), (Some("usd"), Some("inr"), None));
    }

    #[test]
    fn a_question_or_a_dream_is_no_order() {
        for (text, want) in [
            ("do you think I should send this", Mood::Question), ("one of these days I'll just post it", Mood::Dream), ("my wife says pay it", Mood::Report), ("I'll run it", Mood::Myself),
            ("can you send it", Mood::Order), ("okay send it", Mood::Order), ("you should delete that", Mood::Report), ("is it sent", Mood::Question),
        ] {
            assert_eq!(mood(&clauses(text).concat()), want, "{text}");
        }
        assert!(only_wants_to_know("which plan is cheapest") && only_wants_to_know("read me the footnotes") && !only_wants_to_know("find the contract and send it"));
    }
}
