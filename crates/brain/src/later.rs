//! "Email Maya tomorrow" is a wish, but not for now. Finds the words of time in a sentence, tells
//! whether they belong to the order or to the message, and whether a rule waits for that very time.

use glider_core::face::Risk;

use crate::lines::Cond;
use crate::times;

const DAYS: &[&str] = &["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];
const PARTS: &[&str] = &["morning", "evening", "afternoon", "night", "weekend", "week", "month", "noon", "midnight", "day", "hour", "minute"];
/// Here the message begins: "email Maya that I come tomorrow", "text Maya I'll be there at 6".
const CONTENT: &[&str] = &[
    "that", "saying", "say", "tell", "ask", "asking", "about", "because", "if", "whether", "for", "i", "i'm", "i'll", "i've", "i'd", "we", "we're", "we'll", "he", "he's", "she", "she's",
    "they", "they're", "it's", "is", "are", "will", "let", "let's",
];
/// "The plan for tomorrow", "not tomorrow", "by tomorrow": no time to wait for.
const OTHERWISE: &[&str] = &["for", "about", "from", "of", "not", "by", "since"];
/// What may stand before the time when a sentence begins with it: "please, tomorrow at nine, email ...".
const FILLERS: &[&str] = &[
    "please", "can", "could", "would", "you", "glider", "hey", "ok", "okay", "and", "then", "i", "want", "need", "like", "to", "also", "at", "in", "on", "the", "this", "next", "am", "pm",
    "a.m", "p.m", "o'clock", "a", "an",
];

/// How sure it is that these words are about time.
#[derive(Clone, Copy, PartialEq)]
enum Time {
    /// "tomorrow", "in ten minutes"
    Clear,
    /// "at 6", "on monday", "when the render is done": may as well describe the thing.
    Vague,
}

/// Does the order that begins with the verb at `verb` wait for another time?
pub fn is_for_later(w: &[String], verb: usize, risk: Risk) -> bool {
    begins_with_a_time(&w[..verb]) || is_followed_by_a_time(w, verb, risk)
}

pub fn begins_with_a_time(before: &[String]) -> bool {
    let has_time = (0..before.len()).any(|n| time_at(before, n).is_some());
    has_time && before.iter().all(|x| [FILLERS, PARTS, DAYS, &["tomorrow", "tonight", "when"]].iter().any(|l| l.contains(&x.as_str())) || number(x).is_some() || clock(x).is_some() || is_unit(x))
}

fn is_followed_by_a_time(w: &[String], verb: usize, risk: Risk) -> bool {
    // "Text Maya dinner at 8": behind the receiver comes the message. "Send Maya the report at 8": the thing.
    let has_message = matches!(w[verb].as_str(), "email" | "mail" | "text" | "message" | "reply" | "tweet");
    let mut names = 0;
    for n in verb + 1..w.len() {
        let word = w[n].as_str();
        if let Some(time) = time_at(w, n) {
            if OTHERWISE.contains(&w[n - 1].as_str()) {
                return false;
            }
            let is_short = if risk == Risk::Send { !has_message || names <= 2 } else { names == 0 };
            if time == Time::Clear || is_short {
                return true;
            }
        }
        let is_message = CONTENT.contains(&word) && !(word == "for" && w.get(n + 1).is_some_and(|x| x == "me"));
        if is_message || (word == "to" && has_message && n > verb + 1) {
            return false;
        }
        names += usize::from(!crate::consent::is_empty_word(word));
    }
    false
}

/// The words of time that begin here.
fn time_at(w: &[String], n: usize) -> Option<Time> {
    let at = |k: usize| w.get(n + k).map_or("", String::as_str);
    let is_day = |x: &str| DAYS.contains(&x) || PARTS.contains(&x);
    match at(0) {
        "tomorrow" | "tonight" => Some(Time::Clear),
        "in" => after(w, n).map(|_| Time::Clear),
        "next" => is_day(at(1)).then_some(Time::Clear),
        "at" => (clock(at(1)).is_some() || matches!(at(1), "noon" | "midnight" | "night")).then_some(Time::Vague),
        "on" | "this" | "every" | "each" => is_day(at(1)).then_some(Time::Vague),
        "after" => (clock(at(1)).is_some() || matches!(at(1), "lunch" | "dinner" | "breakfast" | "work" | "school" | "the")).then_some(Time::Vague),
        "when" | "once" => (!at(1).is_empty()).then_some(Time::Vague),
        "as" => (at(1) == "soon").then_some(Time::Vague),
        day => (DAYS.contains(&day) && n + 1 == w.len()).then_some(Time::Vague),
    }
}

/// "Ten", "10".
fn number(x: &str) -> Option<u32> {
    const WORDS: [(&str, u32); 17] = [
        ("one", 1), ("two", 2), ("three", 3), ("four", 4), ("five", 5), ("six", 6), ("seven", 7), ("eight", 8), ("nine", 9), ("ten", 10), ("eleven", 11), ("twelve", 12),
        ("fifteen", 15), ("twenty", 20), ("thirty", 30), ("forty", 40), ("fifty", 50),
    ];
    WORDS.iter().find(|(word, _)| *word == x).map(|(_, n)| *n).or_else(|| x.parse().ok())
}

/// "6", "six", "18.30", "6pm": hour, minute, and whether it says which half of the day.
fn clock(x: &str) -> Option<(u32, u32, Option<bool>)> {
    let (bare, half) = match (x.strip_suffix("pm"), x.strip_suffix("am")) {
        (Some(bare), _) => (bare, Some(true)),
        (_, Some(bare)) => (bare, Some(false)),
        _ => (x, None),
    };
    let (hour, minute) = match bare.split_once('.') {
        Some((h, m)) => (h.parse().ok()?, m.parse().ok()?),
        None => (number(bare)?, 0),
    };
    (hour <= 24 && minute < 60).then_some((hour, minute, half))
}

fn is_unit(x: &str) -> bool {
    unit(x).is_some()
}

fn unit(x: &str) -> Option<u32> {
    Some(match x.trim_end_matches('s') {
        "second" | "sec" => 1,
        "minute" | "min" => 60,
        "hour" => 3600,
        "day" => 24 * 3600,
        "week" => 7 * 24 * 3600,
        _ => return None,
    })
}

/// "in ten minutes", "in half an hour", "in a few hours". `Some(None)` = no exact time.
fn after(w: &[String], n: usize) -> Option<Option<f32>> {
    let at = |k: usize| w.get(n + k).map_or("", String::as_str);
    let far = (2..=4).find(|k| unit(at(*k)).is_some())?;
    let length = unit(at(far))? as f32;
    match (at(1), far) {
        ("a" | "an", 2) => Some(Some(length)),
        ("half", 3) if matches!(at(2), "a" | "an") => Some(Some(length / 2.0)),
        (x, 2) if number(x).is_some() => Some(number(x).map(|x| x as f32 * length)),
        ("a" | "the" | "few" | "some" | "about", _) => Some(None),
        _ => None,
    }
}

/// Is this the time that the user has said? Whoever wrote the rule may not choose another one. A day
/// cannot be compared, because a rule knows only the clock.
pub fn is_the_time(w: &[String], cond: &Cond) -> bool {
    // "At 6, that friday works": the friday belongs to the message.
    let order = w.iter().position(|x| ["that", "saying", "about"].contains(&x.as_str())).map_or(w, |end| &w[..end]);
    if let Cond::Time(words) = cond {
        return times::is_whole(words, &order.join(" "));
    }
    // Where "tomorrow" stands is too easily misread, so it always leads to a question.
    if w.iter().any(|x| x == "tomorrow") || order.iter().any(|x| x == "next" || DAYS.contains(&x.as_str())) {
        return false;
    }
    let w = order;
    let has = |any: &[&str]| w.iter().any(|x| any.contains(&x.as_str()));
    match *cond {
        Cond::After(seconds) => (0..w.len()).filter(|n| w[*n] == "in").any(|n| after(w, n).flatten().is_some_and(|said| (seconds - said).abs() < 1.0)),
        Cond::At { hour, minute } => (0..w.len()).filter(|n| w[*n] == "at").any(|n| {
            let at = |k: usize| w.get(n + k).map_or("", String::as_str);
            let Some((h, mut m, mut late)) = clock(at(1)) else { return false };
            let mut next = 2;
            if m == 0 && at(2).len() == 2 && at(2).parse::<u32>().is_ok_and(|m| m < 60) {
                (m, next) = (at(2).parse().unwrap_or(0), 3);
            }
            late = match at(next) {
                "pm" | "p.m" => Some(true),
                "am" | "a.m" => Some(false),
                _ => late,
            };
            let hour = u32::from(hour);
            let same_hour = match late {
                Some(late) => h % 12 + if late { 12 } else { 0 } == hour,
                None => h % 24 == hour || (h <= 12 && h % 12 == hour % 12),
            };
            same_hour && m == u32::from(minute) && !(has(&["tonight"]) && hour < 17)
        }),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> Vec<String> {
        crate::consent::split(text)
    }

    #[test]
    fn the_time_of_a_rule_must_be_the_one_that_was_said() {
        let at = |hour, minute| Cond::At { hour, minute };
        for (said, cond) in [
            ("email Maya at 6", at(18, 0)), ("email Maya at 6", at(6, 0)), ("send it to Maya at 6:30 pm", at(18, 30)), ("at 18.30 email Maya", at(18, 30)), ("text Maya at 9pm", at(21, 0)),
            ("email Maya in ten minutes", Cond::After(600.0)), ("email Maya in half an hour", Cond::After(1800.0)), ("email Maya in an hour", Cond::After(3600.0)),
            ("email Maya at 6 that friday works", at(18, 0)),
        ] {
            assert!(is_the_time(&words(said), &cond), "{said}");
        }
        for (said, cond) in [
            ("email Maya at 6", at(17, 0)), ("email Maya at 6 am", at(18, 0)), ("email Maya tomorrow at 6", at(18, 0)), ("email Maya in ten minutes", Cond::After(5.0)),
            ("email Maya on monday at 6", at(18, 0)), ("email Maya in a few hours", Cond::After(7200.0)), ("email Maya at 6:30", at(18, 0)), ("email Maya", Cond::After(5.0)),
            ("email Maya that dinner is at 6", at(18, 0)),
        ] {
            assert!(!is_the_time(&words(said), &cond), "{said}");
        }
        let time = |said: &str| Cond::Time(said.into());
        assert!(is_the_time(&words("email Maya tomorrow at nine"), &time("tomorrow at nine")) && is_the_time(&words("email Maya on monday at 6"), &time("on monday at 6")));
        for part in ["at nine", "tomorrow at eight", "tomorrow"] {
            assert!(!is_the_time(&words("email Maya tomorrow at nine"), &time(part)), "{part}");
        }
    }
}
