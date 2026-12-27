//! Wishes that need no model: "scroll down", "open Chrome", "click Save", "remind me at six".
//! They run at once, cost nothing, and work without internet.

use glider_core::{Hint, Item, Kind, Scene, WindowOp};
use serde_json::json;

use crate::lines::{Cond, Line, On, clock_time};
use crate::look::by_name;
use crate::times;
use crate::words::plain;

#[derive(Clone, Debug, PartialEq)]
pub enum Known {
    Lines(Vec<Line>),
    /// The last known command once more.
    Again,
    /// Takes back the last thing that Glider did.
    Undo,
    /// Takes back everything that the last wish led to.
    UndoAll,
    /// Draw faster or slower.
    Hurry(f32),
    /// "What did you change?"
    Changes,
    /// "What are you waiting for?"
    Watching,
    StopWatching,
    /// "Carry on."
    Resume,
    /// "Let me do it."
    MyTurn,
    Fresh,
    Time,
    Date,
    /// "How long until midnight", "what time is it in New York": the clock knows.
    Clock(String),
    /// "I'm done with you, go back to sleep."
    Rest,
    /// "Thanks." Nothing to do.
    Nothing,
}

/// Words that stop everything. They never need to be heard exactly.
pub fn is_stop(text: &str) -> bool {
    let words = bare(text);
    matches!(
        words.as_str(),
        "stop" | "stop stop" | "stop it" | "stop that" | "stop now" | "stop everything" | "cancel" | "cancel that" | "cancel it" | "cancel everything" | "abort"
            | "ruko" | "ruk jao" | "bas" | "bas karo" | "halt" | "freeze"
    )
}

/// The user sends Glider to sleep, in whatever words people use for that. Next to the words that say so there may
/// be only small talk: "make this popup go away" and "write that I'm done with you" are something else. What is
/// not clear here the model judges.
pub fn wants_rest(text: &str) -> bool {
    /// Longer ones first, so that nothing of them is left over.
    const ENDS: [&str; 62] = [
        "you can go back to sleep", "you can go back to work", "you can go back to rest", "you can go to sleep", "you may go to sleep", "please go to sleep", "go back to sleep", "going to sleep", "go to sleep", "go to bed",
        "you can sleep", "you may sleep", "sleep now", "sleep mode", "time to sleep", "get some sleep", "take a nap", "stop listening to me", "stop listening", "don't listen to me", "don't listen", "dont listen",
        "be quiet", "i'm done with you", "im done with you", "i am done with you", "we're done", "we are done", "done with you", "you can rest", "you may rest", "take a rest", "take some rest", "take a break",
        "you can leave", "you can go back", "you can go", "you may go", "go away", "leave me alone", "that's all for", "that is all for", "thats all for", "that's it for", "that is it for", "thats it for", "that will be all", "that'll be all",
        "i don't need you", "i dont need you", "i do not need you", "won't need you", "don't need you", "good night", "goodnight", "talk to you later", "talk later", "see you later", "see you", "so jao", "so ja", "goodbye",
    ];
    const SMALL_TALK: [&str; 75] = [
        "yeah", "yes", "yep", "ok", "okay", "alright", "all", "right", "now", "so", "and", "then", "well", "glider", "hey", "please", "thanks", "thank", "you", "a", "lot", "much", "very", "for", "the", "time", "being", "moment",
        "today", "tonight", "day", "bit", "while", "until", "till", "i", "i'll", "call", "need", "it's", "its", "is", "it", "that", "that's", "thats", "all", "good", "great", "nice", "perfect", "job", "work", "cool", "fine", "just",
        "can", "um", "uh", "hmm", "oh", "bye", "again", "anymore", "any", "more", "help", "from", "tomorrow", "later", "buddy", "ab", "bas", "theek", "hai",
    ];
    let mut rest = format!(" {} ", plain(text));
    if matches!(rest.trim(), "sleep" | "glider sleep" | "sleep glider") {
        return true;
    }
    let before = rest.len();
    for end in ENDS {
        rest = rest.replace(&format!(" {end} "), "  ");
    }
    // Whoever only says "see you" to somebody in the room does not mean Glider, but "bye" alone is an end too.
    rest.len() < before && rest.split_whitespace().all(|w| SMALL_TALK.contains(&w))
}

/// "Clear the canvas", "erase that drawing": in whatever words. Whether there is something of Glider's own to
/// clear, only the caller knows; an app may have a canvas as well.
pub fn wants_clear(text: &str) -> bool {
    const AWAY: [&str; 13] = ["clear", "erase", "remove", "wipe", "delete", "hide", "clean", "rid", "close", "take", "hatao", "saaf", "undraw"];
    const DRAWN: [&str; 23] = [
        "canvas", "drawing", "drawings", "picture", "pictures", "painting", "paintings", "sketch", "arrows", "arrow", "marks", "screen", "overlay", "diagram", "board", "it", "that", "this", "everything", "all", "drew", "made", "lines",
    ];
    const SMALL: [&str; 32] = [
        "the", "your", "my", "of", "up", "off", "away", "down", "from", "you", "please", "now", "get", "can", "could", "and", "just", "glider", "have", "has", "ok", "okay", "on", "stuff", "things", "what", "those", "these", "again", "out",
        "karo", "do",
    ];
    let words = plain(text);
    let all: Vec<&str> = words.split(' ').filter(|w| !w.is_empty()).collect();
    let is_known = |w: &&str| AWAY.contains(w) || DRAWN.contains(w) || SMALL.contains(w);
    // "Take a picture" is the opposite of "take the picture away".
    let takes = all.contains(&"take") && !["away", "off", "down"].iter().any(|w| all.contains(w));
    !takes && all.len() <= 12 && all.iter().any(|w| AWAY.contains(w)) && all.iter().all(is_known) && (all.len() == 1 && words == "clear" || all.iter().any(|w| DRAWN.contains(w)))
}

/// The first whole order in a sentence that still goes on: "open gmail" as soon as "and" is heard. Steps that
/// can be known without a model begin right there.
pub fn first_order(text: &str) -> Option<&str> {
    // The joining word itself may be the newest one, with nothing behind it yet.
    let low = text.to_ascii_lowercase() + " ";
    if !may_start_early(text) {
        return None;
    }
    let end = [" and ", " then ", ", ", ". "].iter().filter_map(|m| low.find(m)).min()?;
    text.get(..end).filter(|first| !first.trim().is_empty())
}

/// Half a sentence may turn into its opposite. These words say that it is too early to begin.
pub fn may_start_early(text: &str) -> bool {
    const WAIT: [&str; 27] = [
        // Things for another time.
        "after", "before", "once", "later", "tomorrow", "tonight", "baad",
        "not", "don't", "dont", "no", "never", "if", "when", "whenever", "unless", "until", "wait", "except", "instead", "mat", "nahi", "nahin", "agar", "jab", "ruko",
        "lekin",
    ];
    let words = plain(text);
    let words: Vec<&str> = words.split(' ').filter(|w| !w.is_empty()).collect();
    words.len() >= 3 && !words.iter().any(|w| WAIT.contains(w))
}

/// "Draw me a simple ...": what comes next decides everything, and a model that hears only this can but guess.
pub fn is_dangling(text: &str) -> bool {
    const OPEN: &[&str] = &[
        "a", "an", "the", "my", "your", "his", "her", "their", "our", "this", "these", "some", "any", "to", "of", "for", "with", "in", "on", "at", "from", "about", "into", "by", "as", "and", "or", "but",
        "that", "which", "who", "how", "what", "why", "is", "are", "be", "i'll", "i", "me", "it's", "very", "more", "new", "simple", "small", "little", "big", "nice", "good", "quick", "short", "long",
        "first", "next", "other", "same", "like", "so", "then", "also", "um", "uh", "please", "ek", "ka", "ki", "ke", "ko", "se",
    ];
    let bare = bare(text);
    let words: Vec<&str> = bare.split(' ').filter(|w| !w.is_empty()).collect();
    words.len() < 3 || words.last().is_some_and(|w| OPEN.contains(w))
}

/// Without "hey Glider, could you ... please".
pub(crate) fn bare(text: &str) -> String {
    let words = plain(text);
    let mut rest = words.as_str();
    'more: loop {
        for start in ["hey", "ok", "okay", "glider", "please", "can you", "could you", "would you", "now", "just", "and", "then", "so", "um", "uh", "the", "zara", "i want you to", "i need you to", "i'd like you to", "go ahead and", "i want to", "i'd like to", "i would like to", "i wanna", "i need to", "can we", "could we", "we need to", "will you", "kindly", "yeah", "maybe", "yo", "can u", "could u", "pls", "plz", "do me a favor and", "do me a favour and", "real quick", "let's", "lets", "quickly", "alright", "first"] {
            if let Some(r) = rest.strip_prefix(start).and_then(|r| r.strip_prefix(' ')) {
                rest = r.trim_start();
                continue 'more;
            }
        }
        for end in ["please", "now", "glider", "for me", "again please", "karo", "thanks", "pls", "plz", "real quick", "quickly", "if you can", "if you could", "will you", "would you", "okay", "ok", "right now", "buddy", "bro", "dude", "man", "thank you"] {
            if let Some(r) = rest.strip_suffix(end).and_then(|r| r.strip_suffix(' ')) {
                rest = r.trim_end();
                continue 'more;
            }
        }
        return rest.to_string();
    }
}

fn key(combo: &str) -> Line {
    Line::Key { combo: combo.into(), times: 1 }
}

fn scroll(down: i32) -> Line {
    Line::Scroll { on: None, down, right: 0 }
}

/// What the user wants, if code alone can do it: one order, or several in one sentence.
/// `pc` = there are small controls for sound and music.
pub fn known(text: &str, scene: &Scene, pc: bool) -> Option<Known> {
    if let Some(line) = crate::reflex::site_search(text) {
        return Some(Known::Lines(vec![line]));
    }
    known_part(text, scene, pc).filter(|k| !crate::reflex::swallows(k, text)).or_else(|| crate::reflex::chain(text, scene, pc).map(Known::Lines))
}

/// The same for an order with a name in it that was misheard: "open eggs calidraw". Also gives the order as it was meant.
pub fn known_by_sound(text: &str, scene: &Scene, pc: bool) -> Option<(String, Known)> {
    let better = crate::misheard::repaired(text, scene)?;
    let what = known(&better, scene, pc)?;
    Some((better, what))
}

/// Words with a large letter that are no names.
pub(crate) fn is_filler(word: &str) -> bool {
    ["i'm", "i'll", "i'd", "i've", "the", "can", "and", "but", "yes", "yeah", "please", "okay", "thanks", "hey", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"].contains(&word)
}

pub(crate) fn known_part(text: &str, scene: &Scene, pc: bool) -> Option<Known> {
    let words = bare(text);
    match crate::back::wants_back(&words) {
        Some(crate::back::Much::Step) => return Some(Known::Undo),
        Some(crate::back::Much::Wish) => return Some(Known::UndoAll),
        None => {}
    }
    // "Can you close the tab" and "undo the last thing" are the same as the few words below.
    let words = crate::reflex::simpler(&words, scene).map_or(words, String::from);
    let one = |line| Some(Known::Lines(vec![line]));
    let window = |op| {
        let name = scene.window.as_ref()?.title.clone();
        one(Line::Window { name, op })
    };
    let sound = |what: serde_json::Value| pc.then(|| Known::Lines(vec![Line::Use { tool: "pc".into(), input: what }]));
    if wants_rest(text) {
        return Some(Known::Rest);
    }
    match words.as_str() {
        "scroll down" | "scroll" | "neeche" | "down" => return one(scroll(5)),
        "scroll up" | "upar" | "up" => return one(scroll(-5)),
        "scroll down a bit" | "scroll down a little" | "a bit down" => return one(scroll(2)),
        "scroll up a bit" | "scroll up a little" | "a bit up" => return one(scroll(-2)),
        "scroll down a lot" => return one(scroll(20)),
        "scroll up a lot" => return one(scroll(-20)),
        "scroll left" => return one(Line::Scroll { on: None, down: 0, right: -5 }),
        "scroll right" => return one(Line::Scroll { on: None, down: 0, right: 5 }),
        "page down" | "next page" => return one(key("pagedown")),
        "page up" | "previous page" => return one(key("pageup")),
        "go to top" | "go to the top" | "scroll to top" | "scroll to the top" | "top of page" => return one(key("ctrl+home")),
        "go to bottom" | "go to the bottom" | "scroll to bottom" | "scroll to the bottom" => return one(key("ctrl+end")),
        "next tab" => return one(key("ctrl+tab")),
        "previous tab" | "last tab" => return one(key("ctrl+shift+tab")),
        "new tab" | "open a new tab" | "open new tab" => return one(key("ctrl+t")),
        "close tab" | "close this tab" => return one(key("ctrl+w")),
        "reopen tab" | "bring back tab" | "reopen the tab" => return one(key("ctrl+shift+t")),
        "go back" | "back" => return one(key("alt+left")),
        "go forward" | "forward" => return one(key("alt+right")),
        "refresh" | "reload" | "refresh page" | "refresh the page" | "reload the page" => return one(key("f5")),
        "copy" | "copy that" | "copy this" | "copy it" => return one(key("ctrl+c")),
        "paste" | "paste it" | "paste that" | "paste here" => return one(key("ctrl+v")),
        "cut" | "cut that" | "cut this" => return one(key("ctrl+x")),
        "redo" => return one(key("ctrl+y")),
        "select all" | "select everything" => return one(key("ctrl+a")),
        "save" | "save it" | "save this" | "save the file" => return one(key("ctrl+s")),
        "zoom in" => return one(key("ctrl+plus")),
        "zoom out" => return one(key("ctrl+minus")),
        "reset zoom" | "normal zoom" | "reset the zoom" | "zoom back to normal" | "normal size" => return one(key("ctrl+0")),
        "full screen" | "fullscreen" => return one(key("f11")),
        "press enter" | "hit enter" | "enter" => return one(key("enter")),
        "press escape" | "escape" => return one(key("escape")),
        "press tab" => return one(key("tab")),
        "show desktop" | "show the desktop" => return one(key("win+d")),
        "switch window" | "switch windows" => return one(key("alt+tab")),
        "minimize" | "minimise" | "minimize this" | "minimize window" | "minimize the window" => return window(WindowOp::Minimize),
        "maximize" | "maximise" | "maximize this" | "maximize window" | "maximize the window" => return window(WindowOp::Maximize),
        "close window" | "close this window" | "close the window" => return window(WindowOp::Close),
        "window left" | "put it on the left" | "snap left" => return window(WindowOp::LeftHalf),
        "window right" | "put it on the right" | "snap right" => return window(WindowOp::RightHalf),
        "mute" => return sound(json!({"do": "mute"})),
        "unmute" => return sound(json!({"do": "unmute"})),
        "volume up" | "louder" | "turn it up" => return sound(json!({"do": "volume", "to": "+10"})),
        "volume down" | "quieter" | "turn it down" => return sound(json!({"do": "volume", "to": "-10"})),
        "play" | "play music" | "resume music" => return sound(json!({"do": "play"})),
        "pause" | "pause music" | "pause the music" | "stop the music" => return sound(json!({"do": "pause"})),
        "next song" | "skip song" | "next track" | "skip this song" => return sound(json!({"do": "next"})),
        "previous song" | "previous track" => return sound(json!({"do": "previous"})),
        "again" | "do that again" | "once more" | "do it again" | "repeat that" | "phir se" => return Some(Known::Again),
        "faster" | "draw faster" | "speed up" | "jaldi" => return Some(Known::Hurry(1.6)),
        "slower" | "draw slower" | "slow down" => return Some(Known::Hurry(0.6)),
        "clear" | "clear that" | "clear the screen" | "clear the drawing" | "remove the arrows" => {
            return one(Line::Show { note: crate::lines::Note::Clear });
        }
        "what did you change" | "what did you do" | "what have you done" | "what have you changed" => return Some(Known::Changes),
        "what are you waiting for" | "what are you watching" => return Some(Known::Watching),
        "stop watching" | "stop waiting" | "forget the rule" | "forget the rules" | "cancel the timer" | "cancel the reminder" => return Some(Known::StopWatching),
        "carry on" | "go on" | "continue" | "resume" | "keep going" | "your turn" | "you do it" | "take over" | "aage badho" => return Some(Known::Resume),
        "my turn" | "let me" | "let me do it" | "let me do this" | "i'll do it" | "i'll do this" | "hold on" | "give me a second" => return Some(Known::MyTurn),
        "new conversation" | "start fresh" | "forget everything" | "start over" => return Some(Known::Fresh),
        "what time is it" | "what's the time" | "time" => return Some(Known::Time),
        "what's the date" | "what day is it" | "what's today's date" | "what date is it" => return Some(Known::Date),
        "yes" | "no" | "ok" | "okay" | "thanks" | "thank you" | "thank you so much" | "great" | "nice" | "cool" | "perfect" | "good" | "good job" | "hmm" | "" => {
            return Some(Known::Nothing);
        }
        _ => {}
    }
    if times::is_question(&words) {
        return Some(Known::Clock(words));
    }
    timer(&words, text).or_else(|| crate::knobs::knob(&words).and_then(sound)).or_else(|| on_screen(&words, scene)).or_else(|| crate::reflex::one(&words, text, scene)).or_else(|| open(&words, text))
}

/// "Click Save", "send it": only if exactly one control fits.
fn on_screen(words: &str, scene: &Scene) -> Option<Known> {
    let press = |item: &Item| {
        let on = On::Name { name: item.name.clone(), kind: Some(item.kind), nth: None };
        Some(Known::Lines(vec![Line::Press { on, name: None, button: Default::default(), times: 1, hold: Vec::new() }]))
    };
    if ["send it", "send", "send that", "send this", "looks good send it", "bhej do"].contains(&words) {
        return match by_name(scene, "Send", None).as_slice() {
            [one] if plain(&one.name).starts_with("send") => press(one),
            _ => None,
        };
    }
    let name = ["click on ", "click ", "press on ", "press ", "tap on ", "tap ", "hit "].iter().find_map(|s| words.strip_prefix(s))?;
    let name = name.strip_prefix("the ").unwrap_or(name);
    let name = name.strip_suffix(" button").or(name.strip_suffix(" link")).unwrap_or(name);
    let name = name.rsplit_once(" that says ").map_or(name, |(_, n)| n);
    match by_name(scene, name, None).as_slice() {
        [one] if plain(&one.name) == name || one.kind != Kind::Text => press(one),
        _ => None,
    }
}

/// "Open Chrome", "go to example.com". Not "open the second mail".
fn open(words: &str, text: &str) -> Option<Known> {
    const VAGUE: [&str; 52] = [
        "the", "a", "an", "my", "his", "her", "their", "this", "that", "these", "it", "them", "one", "first", "second", "third", "last", "next", "other", "and", "then",
        "in", "on", "with", "for", "to", "from", "about", "new", "tab", "file", "mail", "email", "link", "your", "our", "up", "it's", "i'm", "me", "you", "he", "she", "we", "they", "so", "or", "of", "is", "at", "if", "door",
    ];
    let name = ["open up ", "open ", "launch ", "start ", "go to ", "kholo "].iter().find_map(|s| words.strip_prefix(s)).or_else(|| words.strip_suffix(" kholo"))?;
    let parts: Vec<&str> = name.split(' ').collect();
    let is_place = parts.len() == 1 && name.contains('.') && !name.ends_with('.');
    if words.starts_with("go to ") && !is_place || parts.len() > 3 || parts.iter().any(|p| VAGUE.contains(p)) {
        return None;
    }
    // The way the user wrote it, because names may have large letters.
    let lower = text.to_lowercase();
    let what = if lower.len() == text.len() { lower.rfind(name).map_or(name, |at| &text[at..at + name.len()]) } else { name };
    let what = if is_place && !name.contains("://") && !name.ends_with(".exe") { format!("https://{what}") } else { what.to_string() };
    Some(Known::Lines(vec![Line::Open { what }]))
}

/// "Remind me in ten minutes to call Tom", "set a timer for 5 minutes", "remind me at 6:30 pm to eat".
fn timer(words: &str, text: &str) -> Option<Known> {
    let rest = ["remind me ", "set a timer for ", "timer for ", "set timer for ", "set a timer of ", "wake me ", "set an alarm "].iter().find_map(|s| words.strip_prefix(s))?;
    let is_reminder = words.starts_with("remind") || words.starts_with("wake");
    let rest = rest.strip_prefix("in ").unwrap_or(rest);
    let rest = rest.strip_prefix("for ").unwrap_or(rest);
    let (cond, rest) = if let Some(rest) = rest.strip_prefix("at ") {
        let (time, mut rest) = rest.split_once(' ').unwrap_or((rest, ""));
        let mut time = time.to_string();
        for half in ["am", "pm"] {
            if let Some(r) = rest.strip_prefix(half) {
                (time, rest) = (time + half, r.trim_start());
            }
        }
        let (hour, minute) = clock_time(&time)?;
        // "At six" may mean the morning or the evening. A model can ask.
        if hour < 12 && !time.ends_with('m') && !time.contains(':') {
            return None;
        }
        (Cond::At { hour, minute }, rest)
    } else {
        let mut parts = rest.splitn(3, ' ');
        let count = number(parts.next()?)?;
        let unit = match parts.next()? {
            "second" | "seconds" => 1.0,
            "minute" | "minutes" | "min" | "mins" => 60.0,
            "hour" | "hours" => 3600.0,
            _ => return None,
        };
        let rest = parts.next().unwrap_or_default();
        // "An hour and a half", "five minutes after the call".
        if ["and", "before", "after", "or"].contains(&rest.split(' ').next().unwrap_or_default()) {
            return None;
        }
        (Cond::After(count * unit), rest)
    };
    let what = rest.strip_prefix("to ").or(rest.strip_prefix("that ")).unwrap_or(rest);
    if is_reminder && what.is_empty() && !words.starts_with("wake") {
        return None;
    }
    let lower = text.to_lowercase();
    let what = if lower.len() == text.len() { lower.rfind(what).map_or(what, |at| &text[at..at + what.len()]) } else { what };
    let text = if what.is_empty() { "The time is up.".to_string() } else { format!("Reminder: {what}") };
    Some(Known::Lines(vec![Line::When { cond, step: Box::new(Line::Say { text }), always: false }]))
}

fn number(word: &str) -> Option<f32> {
    const WORDS: [(&str, f32); 16] = [
        ("a", 1.0), ("an", 1.0), ("one", 1.0), ("two", 2.0), ("three", 3.0), ("four", 4.0), ("five", 5.0), ("six", 6.0), ("seven", 7.0), ("eight", 8.0), ("ten", 10.0),
        ("fifteen", 15.0), ("twenty", 20.0), ("thirty", 30.0), ("forty", 40.0), ("sixty", 60.0),
    ];
    let known = WORDS.iter().find(|(w, _)| *w == word).map(|(_, n)| *n);
    known.or_else(|| word.parse().ok()).filter(|n| *n > 0.0 && *n < 100_000.0)
}

/// The names and phrases the microphone side should expect now.
pub fn hint(scene: &Scene, talk: Vec<String>) -> Hint {
    const PHRASES: [&str; 34] = [
        "stop", "yes", "no", "send it", "scroll down", "scroll up", "page down", "page up", "next tab", "previous tab", "new tab", "close tab", "go back", "go forward",
        "refresh", "copy", "paste", "undo", "undo that", "redo", "select all", "save", "zoom in", "zoom out", "minimize", "maximize", "volume up", "volume down", "mute",
        "pause", "faster", "slower", "carry on", "my turn",
    ];
    let named = |i: &&Item| !i.name.trim().is_empty() && i.name.len() <= 40;
    let mut names: Vec<String> = talk;
    let useful = scene.items.iter().filter(named).filter(|i| i.can.anything()).chain(scene.items.iter().filter(named));
    for name in useful.map(|i| i.name.trim().to_string()).chain(scene.others.iter().map(|w| w.app.clone())) {
        if names.len() < 250 && !names.contains(&name) {
            names.push(name);
        }
    }
    let mut phrases: Vec<String> = PHRASES.iter().map(|p| p.to_string()).collect();
    let press = scene.items.iter().filter(named).filter(|i| i.can.press && i.name.split_whitespace().count() <= 4);
    phrases.extend(press.map(|i| format!("click {}", plain(&i.name))).take(250 - PHRASES.len()));
    Hint { names, phrases }
}

#[cfg(test)]
mod tests {
    use glider_core::{Can, WindowInfo};

    use super::*;

    fn scene() -> Scene {
        let item = |id, name: &str| Item { id, kind: Kind::Button, name: name.into(), enabled: true, can: Can { press: true, ..Can::default() }, ..Item::default() };
        let window = WindowInfo { title: "Mail".into(), app: "outlook".into(), ..WindowInfo::default() };
        Scene { window: Some(window), items: vec![item(1, "Send"), item(2, "Reply"), item(3, "Reply all")], ..Scene::default() }
    }

    fn line(text: &str) -> String {
        match known(text, &scene(), true) {
            Some(Known::Lines(lines)) => lines.iter().map(ToString::to_string).collect::<Vec<_>>().join(" | "),
            other => format!("{other:?}"),
        }
    }

    #[test]
    fn the_most_used_wishes_need_no_model() {
        assert_eq!(line("Hey Glider, could you scroll down please?"), "scroll down 5");
        assert_eq!(line("Open Google Chrome."), "open \"Google Chrome\"");
        assert_eq!(line("go to example.com"), "open \"https://example.com\"");
        assert_eq!(line("click Reply"), "press button \"Reply\"");
        assert_eq!(line("press the send button"), "press button \"Send\"");
        assert_eq!(line("send it"), "press button \"Send\"");
        assert_eq!(line("set the volume to 30%"), "use pc {\"do\":\"volume\",\"to\":\"30\"}");
        assert_eq!(line("minimize"), "window \"Mail\" min");
        assert_eq!(line("remind me in ten minutes to call Tom"), "when after 600s do say \"Reminder: call Tom\"");
        assert_eq!(line("set a timer for 5 minutes"), "when after 300s do say \"The time is up.\"");
        assert_eq!(line("remind me at 6:30 pm to eat"), "when at 18:30 do say \"Reminder: eat\"");
    }

    #[test]
    fn anything_more_is_for_the_model() {
        for text in ["open the second mail", "scroll down and open the mail from Tom", "click Delete", "open my last file", "remind me at six to eat", "make it bigger", "go to the shop"] {
            assert_eq!(known(text, &scene(), true), None, "{text}");
        }
        assert_eq!(known("volume up", &scene(), false), None);
    }

    #[test]
    fn stopping_and_starting_early() {
        assert!(is_stop("Glider, stop!") && is_stop("ruko") && is_stop("Stop it now") && !is_stop("stop the music") && !is_stop("don't stop"));
        assert!(may_start_early("open the mail from Tom"));
        for text in ["send it", "do not open the mail", "open it if it is new", "jab mail aaye batao"] {
            assert!(!may_start_early(text), "{text}");
        }
    }

    #[test]
    fn it_is_sent_to_sleep_in_plain_words() {
        for text in [
            "Yeah, yeah, I'm done with you right now, so you can go back to work.", "Go to sleep.", "Glider, go to sleep now please.", "Okay, that's all for now, thank you.", "You can go back to sleep.", "I don't need you anymore.",
            "Thanks, you can rest now.", "Alright, good night Glider.", "Stop listening.", "Ok talk to you later.", "Bas, ab so jao.", "That will be all for today.", "I'm done with you for now.", "Sleep.",
        ] {
            assert!(wants_rest(text), "{text}");
        }
        for text in [
            "Make this popup go away.", "Write that I'm done with you.", "Don't go to sleep.", "Put the PC to sleep.", "You can go to the next page.", "Tell her good night.", "When does the baby go to sleep?", "Thanks.",
            "You can go back to the first tab.", "Set a timer to take a break.", "I am done with the mail, send it.", "Play sleep music.", "",
        ] {
            assert!(!wants_rest(text), "{text}");
        }
    }

    #[test]
    fn its_drawings_go_away_in_any_words() {
        for text in ["Clear the canvas.", "clear the canvas drawings you made", "Erase the picture.", "Remove that drawing please", "get rid of the arrows", "Clear", "wipe the screen", "take that away", "clear it"] {
            assert!(wants_clear(text), "{text}");
        }
        for text in ["delete the mail from Tom", "clear my calendar", "remove the second box", "draw a picture", "take a picture", "clear the history", ""] {
            assert!(!wants_clear(text), "{text}");
        }
    }

    #[test]
    fn the_first_part_is_known_before_the_rest_is_said() {
        assert_eq!(first_order("open gmail and write a"), Some("open gmail"));
        assert_eq!(first_order("Open Gmail, then"), Some("Open Gmail"));
        assert_eq!(first_order("open gmail and"), Some("open gmail"));
        assert_eq!(first_order("open gmail"), None);
        assert_eq!(first_order("don't open gmail and"), None);
    }

    #[test]
    fn the_ear_gets_a_short_list() {
        let many = Scene { items: (0..400).map(|n| Item { name: format!("Row {n}"), can: Can { press: true, ..Can::default() }, ..Item::default() }).collect(), ..Scene::default() };
        let h = hint(&many, vec!["Asha".into()]);
        assert_eq!(h.names[0], "Asha");
        assert!(h.names.len() == 250 && h.phrases.len() == 250 && h.phrases.contains(&"click row 3".to_string()));
    }
}
