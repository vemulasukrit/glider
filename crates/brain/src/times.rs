//! What people say about time: "at half past six", "paune nau baje", "every other friday at nine". A model
//! hands over the words of the user as they are, and code works out the moment. If the words do not
//! settle it, code asks. It never guesses.

use crate::consent::split;
use crate::senses::Local;

/// A moment on the clock of the user: the day, counted from the beginning of the calendar, and the minute.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Moment {
    pub day: i64,
    pub minute: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Plan {
    /// Real time that passes, also when the clocks change meanwhile.
    After(f64),
    At(Moment),
    /// Again and again after so many seconds, perhaps only until a moment.
    Each(f64, Option<Moment>),
    /// On these days, at these minutes of the day.
    Days(Days, Vec<i64>),
}

/// Which days belong to a rule.
#[derive(Clone, Debug, PartialEq)]
pub enum Days {
    /// Every so many days from this one on.
    Step(i64, i64),
    /// 0 = Sunday.
    Of(Vec<i64>),
    /// Every so many months from this month on (counted from year 0). 0 = the last day of the month.
    Month { from: i64, step: i64, days: Vec<i64> },
    /// The first (0) to the fourth of this weekday in a month, or the last (4).
    Nth(usize, i64),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Read {
    Plan(Plan),
    /// The words leave something open.
    Ask(String),
    /// It hangs on something that happens. Only somebody who sees the screen can watch for that.
    Watch,
}

// ------------------------------------------------------------------ the calendar

/// Days since 1 March of the year 0.
fn count(year: i64, month: i64, day: i64) -> i64 {
    let (y, m) = if month <= 2 { (year - 1, month + 9) } else { (year, month - 3) };
    365 * y + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + (153 * m + 2) / 5 + day - 1
}

fn date(count: i64) -> (i64, i64, i64) {
    let mut y = (count * 400).div_euclid(146_097);
    while self::count(y + 1, 3, 1) <= count {
        y += 1;
    }
    while self::count(y, 3, 1) > count {
        y -= 1;
    }
    let rest = count - self::count(y, 3, 1);
    let m = (5 * rest + 2) / 153;
    let day = rest - (153 * m + 2) / 5 + 1;
    if m < 10 { (y, m + 3, day) } else { (y + 1, m - 9, day) }
}

/// 0 = Sunday.
fn weekday(count: i64) -> i64 {
    // 24 December 2026 is a Thursday.
    (count - self::count(2026, 12, 24) + 4).rem_euclid(7)
}

fn month_of(count: i64) -> i64 {
    let (y, m, _) = date(count);
    y * 12 + m - 1
}

fn first_of(month: i64) -> i64 {
    count(month.div_euclid(12), month.rem_euclid(12) + 1, 1)
}

fn last_of(month: i64) -> i64 {
    first_of(month + 1) - 1
}

/// "Friday 25 December, 6:30"
pub fn in_words(at: Moment) -> String {
    format!("{}, {}:{:02}", day_in_words(at.day, false), at.minute / 60, at.minute % 60)
}

fn day_in_words(day: i64, year: bool) -> String {
    const NAMES: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    let (y, m, d) = date(day);
    let name = DAYS[weekday(day) as usize].0;
    let name = name[..1].to_uppercase() + &name[1..];
    format!("{name} {d} {}{}", NAMES[(m - 1) as usize], if year { format!(" {y}") } else { String::new() })
}

impl Moment {
    pub fn of(now: &Local) -> Moment {
        Moment { day: count(now.year.into(), now.month.into(), now.day.into()), minute: i64::from(now.hour) * 60 + i64::from(now.minute) }
    }
    /// How a clock shows it.
    pub fn shown(self, second: u16) -> Local {
        let (y, m, d) = date(self.day);
        Local { year: y as u16, month: m as u16, day: d as u16, weekday: weekday(self.day) as u16, hour: (self.minute / 60) as u16, minute: (self.minute % 60) as u16, second }
    }
    pub(crate) fn plus(self, minutes: i64) -> Moment {
        let all = self.day * DAY + self.minute + minutes;
        Moment { day: all.div_euclid(DAY), minute: all.rem_euclid(DAY) }
    }
    fn minutes_to(self, other: Moment) -> i64 {
        (other.day - self.day) * DAY + other.minute - self.minute
    }
    /// Seconds on the clock until then. Below 0 = it is over.
    pub fn seconds_from(self, now: &Local) -> i64 {
        Moment::of(now).minutes_to(self) * 60 - i64::from(now.second)
    }
}

const DAY: i64 = 24 * 60;

/// A clock that is put forward leaves out some times: "half past two" does not come in that night.
/// `home` tells what the clock here shows at a moment of the world's time.
pub fn comes(at: Moment, home: &dyn Fn(&Local) -> Local) -> bool {
    let shift = |utc: Moment| utc.minutes_to(Moment::of(&home(&utc.shown(0))));
    [at.plus(-DAY), at.plus(DAY)].iter().any(|near| Moment::of(&home(&at.plus(-shift(*near)).shown(0))) == at)
}

impl Days {
    fn has(&self, day: i64) -> bool {
        match self {
            Days::Step(step, from) => day >= *from && (day - from) % step == 0,
            Days::Of(days) => days.contains(&weekday(day)),
            Days::Nth(nth, name) => weekday(day) == *name && if *nth == 4 { month_of(day + 7) > month_of(day) } else { (day - first_of(month_of(day))) / 7 == *nth as i64 },
            Days::Month { from, step, days } => {
                let month = month_of(day);
                let is_day = days.iter().any(|want| if *want == 0 { day == last_of(month) } else { day == (first_of(month) + want - 1).min(last_of(month)) });
                month >= *from && (month - from) % step == 0 && is_day
            }
        }
    }
}

/// The next moment of these days after this one.
pub fn next(days: &Days, minutes: &[i64], after: Moment) -> Option<Moment> {
    (after.day..after.day + 1500).filter(|d| days.has(*d)).flat_map(|day| minutes.iter().map(move |m| Moment { day, minute: *m })).filter(|m| *m > after).min()
}

// ------------------------------------------------------------------ the words

const DAYS: [(&str, &[&str]); 7] = [
    ("sunday", &["ravivaar", "ravivar", "itvaar", "itwar", "itvar"]), ("monday", &["somvaar", "somvar", "somwar"]), ("tuesday", &["mangalvaar", "mangalvar", "mangalwar", "mangal"]), ("wednesday", &["budhvaar", "budhvar", "budhwar", "budh"]),
    ("thursday", &["guruvaar", "guruvar", "guruwar", "veervaar"]), ("friday", &["shukravaar", "shukravar", "shukrawar", "shukrvaar"]), ("saturday", &["shanivaar", "shanivar", "shaniwar"]),
];
const MONTHS: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];

fn day_name(x: &str) -> Option<i64> {
    let x = x.trim_end_matches("'s");
    let one = x.strip_suffix('s').unwrap_or(x);
    DAYS.iter().position(|(name, more)| *name == x || *name == one || more.contains(&x)).map(|n| n as i64)
}

fn month_name(x: &str) -> Option<i64> {
    MONTHS.iter().position(|m| *m == x || (x.len() == 3 && m.starts_with(x) && x != "may") || (x == "sept" && *m == "september")).map(|n| n as i64 + 1)
}

/// A number in digits or words that begins here, and how many words it takes.
fn number(w: &[String], at: usize) -> Option<(f64, usize)> {
    const WORDS: &[(&str, i64)] = &[
        ("zero", 0), ("one", 1), ("two", 2), ("three", 3), ("four", 4), ("five", 5), ("six", 6), ("seven", 7), ("eight", 8), ("nine", 9), ("ten", 10), ("eleven", 11), ("twelve", 12), ("thirteen", 13), ("fourteen", 14), ("fifteen", 15), ("sixteen", 16),
        ("seventeen", 17), ("eighteen", 18), ("nineteen", 19), ("twenty", 20), ("thirty", 30), ("forty", 40), ("fourty", 40), ("fifty", 50), ("sixty", 60), ("seventy", 70), ("eighty", 80), ("ninety", 90), ("ek", 1), ("do", 2), ("teen", 3), ("tin", 3),
        ("chaar", 4), ("char", 4), ("paanch", 5), ("panch", 5), ("chhe", 6), ("che", 6), ("chhah", 6), ("saat", 7), ("sat", 7), ("aath", 8), ("ath", 8), ("nau", 9), ("das", 10), ("dus", 10), ("gyarah", 11), ("gyaarah", 11), ("baarah", 12), ("barah", 12),
        ("pandrah", 15), ("bees", 20), ("pachees", 25), ("tees", 30), ("chalis", 40), ("chaalis", 40), ("paintalis", 45), ("pachaas", 50), ("pachas", 50), ("saath", 60),
    ];
    let word = |n: usize| w.get(n).map_or("", String::as_str);
    let small = |x: &str| WORDS.iter().find(|(name, _)| *name == x).map(|(_, v)| *v);
    let x = word(at);
    if x == "a" && word(at + 1) == "hundred" {
        return Some((100.0, 2));
    }
    if matches!(x, "a" | "an") {
        return Some((1.0, 1));
    }
    if matches!(x, "couple") {
        return Some((2.0, if word(at + 1) == "of" { 2 } else { 1 }));
    }
    if x.chars().all(|c| c.is_ascii_digit() || c == '.') && let Ok(v) = x.parse::<f64>() {
        return Some((v, 1));
    }
    // "Do it" is no two, and "sat" no seven, unless a unit follows.
    let next = word(at + 1);
    if matches!(x, "do" | "sat" | "tin" | "teen" | "che" | "char" | "saath" | "ath") && !(unit(next).is_some() || matches!(next, "baje" | "sau" | "mahine" | "saal")) {
        return None;
    }
    let first = small(x)?;
    if matches!(word(at + 1), "hundred" | "sau") {
        let more = small(word(at + 2)).filter(|_| word(at + 2) != "do");
        return Some(((first * 100 + more.unwrap_or(0)) as f64, 2 + usize::from(more.is_some())));
    }
    if (20..=90).contains(&first) && let Some(one) = small(word(at + 1)).filter(|v| (1..10).contains(v)) && !matches!(word(at + 1), "do" | "ek") {
        return Some(((first + one) as f64, 2));
    }
    Some((first as f64, 1))
}

/// Seconds in a unit. Months and years have no fixed length.
fn unit(x: &str) -> Option<f64> {
    Some(match x {
        "second" | "seconds" | "sec" | "secs" => 1.0,
        "minute" | "minutes" | "min" | "mins" | "minat" => 60.0,
        "hour" | "hours" | "hr" | "hrs" | "ghanta" | "ghante" | "ghanton" => 3600.0,
        "day" | "days" | "din" => 86400.0,
        "week" | "weeks" | "hafte" | "hafta" => 7.0 * 86400.0,
        "fortnight" => 14.0 * 86400.0,
        _ => return None,
    })
}

/// A length that begins here: "an hour and a half", "three quarters of an hour", "sava ghante".
fn length(w: &[String], at: usize) -> Option<(f64, usize)> {
    let word = |n: usize| w.get(at + n).map_or("", String::as_str);
    let is_a = |x: &str| matches!(x, "a" | "an");
    match word(0) {
        "half" if is_a(word(1)) && unit(word(2)).is_some() => return Some((unit(word(2))? / 2.0, 3)),
        "half" if word(1) == "hour" => return Some((1800.0, 2)),
        "aadhe" | "aadha" | "adhe" => return unit(word(1)).map(|u| (u / 2.0, 2)),
        "sava" | "sawa" if unit(word(1)).is_some() => return Some((unit(word(1))? * 1.25, 2)),
        "dedh" | "derh" => return unit(word(1)).map(|u| (u * 1.5, 2)),
        "dhai" | "dhaai" if unit(word(1)).is_some() => return Some((unit(word(1))? * 2.5, 2)),
        "paune" | "pauna" if unit(word(1)).is_some() => return Some((unit(word(1))? * 0.75, 2)),
        "sava" | "sawa" | "saade" | "sadhe" | "paune" if number(w, at + 1).is_some() => {
            let (n, used) = number(w, at + 1)?;
            let part = match word(0) { "saade" | "sadhe" => 0.5, "paune" => -0.25, _ => 0.25 };
            return unit(word(1 + used)).map(|u| ((n + part) * u, 2 + used));
        }
        _ => {}
    }
    // "A quarter of an hour", "three quarters of an hour", "quarter hour".
    let (quarters, start) = if word(0) == "quarter" { (1.0, 1) } else { number(w, at).filter(|(_, u)| word(*u).starts_with("quarter")).map_or((0.0, 0), |(n, u)| (n, u + 1)) };
    if quarters > 0.0 {
        let n = start + usize::from(word(start) == "of");
        let n = n + usize::from(is_a(word(n)));
        return (word(n) == "hour").then_some((quarters * 900.0, n + 1));
    }
    let (n, mut used) = number(w, at)?;
    // "Two and a half hours", "one more minute".
    let mut n = n;
    if word(used) == "and" && is_a(word(used + 1)) && word(used + 2) == "half" {
        (n, used) = (n + 0.5, used + 3);
    }
    used += usize::from(matches!(word(used), "more" | "full" | "whole" | "or"));
    let u = unit(word(used))?;
    let (mut all, mut end) = (n * u, used + 1);
    if word(end) == "and" && is_a(word(end + 1)) && word(end + 2) == "half" {
        (all, end) = (all + u / 2.0, end + 3);
    } else if word(end) == "and" && is_a(word(end + 1)) && word(end + 2) == "quarter" {
        (all, end) = (all + u / 4.0, end + 3);
    } else {
        // "Two hours and ten minutes", "an hour twenty".
        let more = end + usize::from(word(end) == "and");
        if let Some((n, used)) = number(w, at + more) && let Some(small) = unit(word(more + used)).filter(|s| *s < u) {
            (all, end) = (all + n * small, more + used + 1);
        } else if u == 3600.0 && let Some((n, used)) = number(w, at + end).filter(|(n, used)| *n >= 5.0 && at + end + used == w.len()) {
            (all, end) = (all + n * 60.0, end + used);
        }
    }
    Some((all, end))
}

/// The words, with "24/12" as one word, so that nobody takes it for a time.
fn words(text: &str) -> Vec<String> {
    let is_date = |x: &str| x.contains('/') && x.chars().any(|c| c.is_ascii_digit());
    let all = split(&text.split_whitespace().map(|x| if is_date(x) { "thatdate" } else { x }).collect::<Vec<_>>().join(" "));
    // "Once a day" and "every single day" are "every day".
    let mut out: Vec<String> = Vec::new();
    for (n, x) in all.iter().enumerate() {
        let is_once = x == "once" && all.get(n + 1).is_some_and(|y| matches!(y.as_str(), "a" | "an" | "per")) && all.get(n + 2).is_some_and(|y| unit(y).is_some() || matches!(y.as_str(), "month" | "year"));
        let is_rest = matches!(x.as_str(), "a" | "an" | "per") && out.last().is_some_and(|y| y == "every") && all[n - 1] == "once";
        if is_once {
            out.push("every".into());
        } else if !is_rest && !(x == "single" && out.last().is_some_and(|y| y == "every")) {
            out.push(x.clone());
        }
    }
    out
}

/// Which half of the day the words name.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Half {
    Morning,
    Afternoon,
    Evening,
    Night,
    Pm,
}

/// A time as it was said: the hour, the minute, and whether 24 hours were meant.
#[derive(Clone, Copy, Debug)]
struct Said {
    hour: i64,
    minute: i64,
    exact: bool,
    /// Where it stands, and where it ends.
    at: usize,
    end: usize,
}

/// A clock time that begins here. `alone` = nothing like "at" stands before it, so it must look like one.
fn clock(w: &[String], at: usize, alone: bool) -> Option<Said> {
    let word = |n: usize| w.get(at + n).map_or("", String::as_str);
    let said = |hour: i64, minute: i64, exact: bool, used: usize| (0..=24).contains(&hour).then_some(Said { hour, minute, exact, at, end: at + used });
    let whole = |n: usize| number(w, at + n).filter(|(v, _)| v.fract() == 0.0 && !matches!(w[at + n].as_str(), "a" | "an")).map(|(v, u)| (v as i64, u));
    match word(0) {
        "noon" | "midday" => return said(12, 0, true, 1),
        "midnight" => return said(24, 0, true, 1),
        "half" => {
            let past = usize::from(matches!(word(1), "past" | "after"));
            let (h, used) = whole(1 + past).filter(|(h, _)| *h <= 12)?;
            // "Half eight" is half past eight in English.
            return said(h, 30, false, 1 + past + used);
        }
        "quarter" => {
            let (h, used) = whole(2).filter(|(h, _)| *h <= 12)?;
            return match word(1) {
                "past" | "after" => said(h, 15, false, 2 + used),
                "to" | "before" | "of" => said(if h == 1 { 12 } else { h - 1 }, 45, false, 2 + used),
                _ => None,
            };
        }
        "sava" | "sawa" | "saade" | "sadhe" | "paune" => {
            let (h, used) = whole(1)?;
            let end = 1 + used + usize::from(word(1 + used) == "baje");
            return match word(0) {
                "paune" => said(if h == 1 { 12 } else { h - 1 }, 45, false, end),
                "saade" | "sadhe" => said(h, 30, false, end),
                _ => said(h, 15, false, end),
            };
        }
        "dhai" | "dhaai" if word(1) == "baje" => return said(2, 30, false, 2),
        "dedh" | "derh" if word(1) == "baje" => return said(1, 30, false, 2),
        "a" if word(1) == "quarter" => return clock(w, at + 1, alone),
        _ => {}
    }
    // "6pm", "18.30"
    let (bare, half) = match (word(0).strip_suffix("pm"), word(0).strip_suffix("am")) {
        (Some(b), _) if !b.is_empty() => (b, Some(true)),
        (_, Some(b)) if !b.is_empty() => (b, Some(false)),
        _ => (word(0), None),
    };
    if let Some((h, m)) = bare.split_once('.') && let (Ok(h), Ok(m)) = (h.parse::<i64>(), m.parse::<i64>()) && m < 60 && h < 25 {
        return with_half(said(h, m, h > 12 || h == 0, 1), half);
    }
    if half.is_some() {
        return with_half(said(bare.parse().ok()?, 0, false, 1), half);
    }
    let (h, used) = whole(0)?;
    // "Ten to six", "twenty past nine", "five minutes to six".
    let to = used + usize::from(word(used).starts_with("minute"));
    // "From ten to six" is a stretch of time.
    let is_range = at > 0 && w[at - 1] == "from";
    if matches!(word(to), "to" | "past" | "before" | "after") && let Some((hour, more)) = whole(to + 1).filter(|(x, _)| (1..=12).contains(x)) && h < 60 && (h % 5 == 0 || to > used) && !is_range && unit(word(to + 1 + more)).is_none() {
        let is_past = matches!(word(to), "past" | "after");
        return said(if is_past { hour } else if hour == 1 { 12 } else { hour - 1 }, if is_past { h } else { 60 - h }, false, to + 1 + more);
    }
    if h > 24 || unit(word(used)).is_some() || matches!(word(used), "percent" | "times" | "people" | "songs" | "more" | "of") || month_name(word(used)).is_some() {
        return None;
    }
    let is_part = |x: &str| matches!(x, "morning" | "afternoon" | "evening" | "night");
    let is_marked = matches!(word(used), "o'clock" | "am" | "pm" | "a.m" | "p.m" | "baje" | "sharp") || (word(used) == "in" && is_part(word(used + 2))) || (word(used) == "at" && is_part(word(used + 1)));
    let next = whole(used).filter(|(m, _)| ((10..60).contains(m) || (*m < 10 && word(used).len() == 2 && word(used).starts_with('0'))) && !is_marked).filter(|(_, u)| unit(word(used + u)).is_none());
    let (minute, end) = next.map_or((0, used), |(m, u)| (m, used + u));
    let is_o = matches!(word(end), "o'clock" | "baje");
    if alone && !is_marked && next.is_none() {
        return None;
    }
    said(h, minute, h > 12 || h == 0, end + usize::from(is_o))
}

fn with_half(said: Option<Said>, late: Option<bool>) -> Option<Said> {
    let mut s = said?;
    if let Some(late) = late {
        s.hour = s.hour % 12 + if late { 12 } else { 0 };
        s.exact = true;
    }
    Some(s)
}

fn half(w: &[String]) -> Option<Half> {
    let has = |any: &[&str]| w.iter().any(|x| any.contains(&x.as_str()));
    if has(&["am", "a.m", "morning", "mornings", "subah", "savere"]) {
        Some(Half::Morning)
    } else if has(&["pm", "p.m"]) {
        Some(Half::Pm)
    } else if has(&["afternoon", "afternoons", "dopahar"]) {
        Some(Half::Afternoon)
    } else if has(&["evening", "evenings", "shaam", "sham"]) {
        Some(Half::Evening)
    } else if has(&["tonight", "night", "nights", "raat"]) {
        Some(Half::Night)
    } else {
        None
    }
}

/// The minute of the day, and whether it lies behind midnight: "tonight at half past one".
fn on_the_day(s: &Said, half: Option<Half>) -> (i64, bool) {
    if s.exact {
        return (s.hour % 24 * 60 + s.minute, s.hour == 24);
    }
    let h = s.hour % 12;
    let (hour, next) = match half {
        Some(Half::Morning) => (h, false),
        Some(Half::Pm | Half::Afternoon | Half::Evening) => (h + 12, false),
        Some(Half::Night) if h < 5 => (h, true),
        Some(Half::Night) => (h + 12, false),
        // With a day and nothing else, people mean the time when they are awake.
        None => (if (7..12).contains(&s.hour) { h } else { h + 12 }, false),
    };
    (hour * 60 + s.minute, next)
}

/// What a day is called in the sentence.
enum DayWord {
    None,
    Day(i64),
    Ask(String),
}

const NTH: [&str; 5] = ["first", "second", "third", "fourth", "last"];

/// Days with a name of their own. None = its date is another one every year.
fn feast(w: &[String]) -> Option<Option<(i64, i64)>> {
    const FEASTS: &[(&str, i64, i64)] = &[
        ("new year's eve", 12, 31), ("new years eve", 12, 31), ("christmas eve", 12, 24), ("christmas", 12, 25), ("boxing day", 12, 26), ("new year's day", 1, 1), ("new year", 1, 1), ("new year's", 1, 1),
        ("valentine's day", 2, 14), ("halloween", 10, 31),
    ];
    const MOVING: &[&str] = &["easter", "diwali", "holi", "eid", "thanksgiving", "birthday", "anniversary", "ramadan"];
    let text = format!(" {} ", w.join(" "));
    let fixed = FEASTS.iter().find(|(name, ..)| text.contains(&format!(" {name} "))).map(|(_, m, d)| Some((*m, *d)));
    fixed.or_else(|| MOVING.iter().any(|name| text.contains(&format!(" {name} "))).then_some(None))
}

fn which_day(w: &[String], text: &str, now: Moment) -> DayWord {
    let word = |n: usize| w.get(n).map_or("", String::as_str);
    let has = |x: &str| w.iter().any(|y| y == x);
    let phrase = |p: &str| w.windows(p.split(' ').count()).position(|v| v.join(" ") == p);
    if has("weekend") {
        return DayWord::Ask("Saturday or Sunday, and at what time?".into());
    }
    match feast(w) {
        Some(Some((month, day))) => {
            let year = month_of(now.day) / 12;
            let at = [count(year, month, day), count(year + 1, month, day)].into_iter().find(|d| *d >= now.day);
            return at.map_or(DayWord::None, DayWord::Day);
        }
        Some(None) => return DayWord::Ask("On which date is that?".into()),
        None => {}
    }
    if ["this morning", "this afternoon", "this evening"].iter().any(|p| phrase(p).is_some()) {
        return DayWord::Day(now.day);
    }
    if phrase("last working day").is_some() || phrase("last weekday").is_some() {
        let month = if has("year") { month_of(now.day) / 12 * 12 + 11 } else { month_of(now.day) + i64::from(phrase("next month").is_some()) };
        let day = (0..7).map(|n| last_of(month) - n).find(|d| (1..=5).contains(&weekday(*d)));
        return day.map_or(DayWord::None, DayWord::Day);
    }
    // "The last of February", "the end of the month".
    if let Some(n) = ["last day of", "last of", "end of"].iter().find_map(|p| phrase(p).map(|n| n + p.split(' ').count())) {
        let n = n + usize::from(matches!(word(n), "the" | "this" | "next"));
        let this = month_of(now.day);
        let month = if let Some(m) = month_name(word(n)) { (this..).find(|x| x.rem_euclid(12) + 1 == m && last_of(*x) >= now.day) } else if word(n) == "month" { Some(this + i64::from(word(n - 1) == "next")) } else if word(n) == "year" { Some(this / 12 * 12 + 11) } else { None };
        if let Some(month) = month {
            return DayWord::Day(last_of(month));
        }
    }
    // "First Monday of next month".
    if let Some((n, nth)) = w.iter().enumerate().find_map(|(n, x)| NTH.iter().position(|y| y == x).filter(|_| day_name(word(n + 1)).is_some()).map(|p| (n, p))) && (has("month") || w.iter().any(|x| month_name(x).is_some())) {
        let want = day_name(word(n + 1)).unwrap_or(0);
        let this = month_of(now.day);
        let named = w.iter().skip(n + 2).find_map(|x| month_name(x));
        let of = |month: i64| {
            let all: Vec<i64> = (first_of(month)..=last_of(month)).filter(|d| weekday(*d) == want).collect();
            if nth == 4 { all.last().copied() } else { all.get(nth).copied() }
        };
        let month = match named {
            Some(m) => (this..).find(|x| x.rem_euclid(12) + 1 == m && last_of(*x) >= now.day),
            None if has("next") => Some(this + 1),
            None => (this..this + 2).find(|m| of(*m).is_some_and(|d| d > now.day)),
        };
        return month.and_then(of).map_or(DayWord::None, DayWord::Day);
    }
    // "A week from tomorrow", "two days after Monday".
    let base = |w: &[String]| -> Option<i64> {
        w.iter().enumerate().find_map(|(n, x)| match x.as_str() {
            "tomorrow" | "kal" if n >= 3 && w[n - 1] == "after" && w[n - 2] == "day" => Some(now.day + 2),
            "today" | "aaj" | "now" | "tonight" => Some(now.day),
            "tomorrow" | "kal" => Some(now.day + 1),
            "parson" | "parso" | "parsson" => Some(now.day + 2),
            other => day_name(other).map(|d| now.day + (d - weekday(now.day) - 1).rem_euclid(7) + 1),
        })
    };
    if let Some(n) = w.iter().position(|x| matches!(x.as_str(), "from" | "after")) && let Some(b) = base(&w[n + 1..]) {
        let far = (0..n).find_map(|k| length(w, k).filter(|(s, used)| k + used == n && *s >= 86400.0));
        if let Some((seconds, _)) = far {
            return DayWord::Day(b + (seconds / 86400.0) as i64);
        }
    }
    if phrase("day after tomorrow").is_some() {
        return DayWord::Day(now.day + 2);
    }
    // "In two days at nine".
    if let Some((seconds, _)) = (0..w.len()).filter(|n| w[*n] == "in").find_map(|n| length(w, n + 1)).filter(|(s, _)| *s >= 86400.0 && s % 86400.0 == 0.0) {
        return DayWord::Day(now.day + (seconds / 86400.0) as i64);
    }
    if let Some(day) = written_day(w, text, now) {
        return day;
    }
    if let Some((n, name)) = w.iter().enumerate().find_map(|(n, x)| day_name(x).map(|d| (n, d))) {
        let far = (name - weekday(now.day) - 1).rem_euclid(7) + 1;
        let before = n.checked_sub(1).map_or("", |b| w[b].as_str());
        if before == "last" {
            return DayWord::Ask("That is over already. Which day do you mean?".into());
        }
        let next_week = phrase("next week").is_some();
        if next_week {
            // The week begins on Monday.
            let monday = now.day + 8 - if weekday(now.day) == 0 { 7 } else { weekday(now.day) };
            return DayWord::Day(monday + (name + 6) % 7);
        }
        if before == "next" && far < 7 {
            return DayWord::Ask(format!("{} or {}?", day_in_words(now.day + far, false), day_in_words(now.day + far + 7, false)));
        }
        return DayWord::Day(now.day + far);
    }
    match base(&w.iter().filter(|x| *x != "now").cloned().collect::<Vec<_>>()) {
        Some(day) => DayWord::Day(day),
        None => DayWord::None,
    }
}

/// "On the first", "3 April", "on 24/12".
fn written_day(w: &[String], text: &str, now: Moment) -> Option<DayWord> {
    let word = |n: usize| w.get(n).map_or("", String::as_str);
    let this = month_of(now.day);
    let coming = |month: i64, day: i64| (this..this + 14).filter(|x| x.rem_euclid(12) + 1 == month).map(|x| first_of(x) + day - 1).find(|d| *d >= now.day);
    // Two numbers with a stroke between them.
    for part in text.split_whitespace() {
        let n: Vec<i64> = part.split(['/', '-']).filter_map(|x| x.trim_matches(|c: char| !c.is_ascii_digit()).parse().ok()).collect();
        if part.contains('/') && let [a, b, ..] = n[..] && (1..=31).contains(&a) && (1..=31).contains(&b) {
            return Some(match (a <= 12, b <= 12) {
                (true, true) if a != b => DayWord::Ask(format!("The {a} {} or the {b} {}?", MONTHS[(b - 1) as usize], MONTHS[(a - 1) as usize])),
                (_, true) => coming(b, a).map_or(DayWord::None, DayWord::Day),
                (true, _) => coming(a, b).map_or(DayWord::None, DayWord::Day),
                _ => DayWord::None,
            });
        }
    }
    if let Some((n, month)) = w.iter().enumerate().find_map(|(n, x)| month_name(x).filter(|_| x != "may" || day_number(word(n + 1)).is_some() || (n > 0 && day_number(&w[n - 1]).is_some())).map(|m| (n, m))) {
        let before = (1..=2).find_map(|k| n.checked_sub(k).filter(|b| k == 1 || w[b + 1] == "of").and_then(|b| day_number(&w[b])));
        let day = before.or_else(|| day_number(word(n + 1)));
        let is_none = |d: i64| coming(month, d).is_some_and(|at| date(at).1 != month);
        return match day {
            Some(d) if is_none(d) => Some(DayWord::Ask(format!("There is no {d} {} then. Which day do you mean?", MONTHS[(month - 1) as usize]))),
            day => day.and_then(|d| coming(month, d)).map(DayWord::Day),
        };
    }
    // "On the first", "on the 24th".
    let n = w.windows(2).position(|p| p[0] == "the" && day_ordinal(&p[1]).is_some())?;
    if unit(word(n + 2)).is_some() || matches!(word(n + 2), "song" | "one") {
        return None;
    }
    let day = day_ordinal(&w[n + 1])?;
    let next = w.windows(2).any(|p| p[0] == "next" && p[1] == "month");
    let month = if next { this + 1 } else { (this..this + 14).find(|m| first_of(*m) + day - 1 > now.day && first_of(*m) + day - 1 <= last_of(*m))? };
    Some(DayWord::Day(first_of(month) + day - 1))
}

fn day_number(x: &str) -> Option<i64> {
    x.parse().ok().or_else(|| day_ordinal(x)).filter(|d| (1..=31).contains(d))
}

fn day_ordinal(x: &str) -> Option<i64> {
    const NAMES: [&str; 12] = ["first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth", "tenth", "eleventh", "twelfth"];
    let digits = ["st", "nd", "rd", "th"].iter().find_map(|end| x.strip_suffix(end)).and_then(|n| n.parse().ok());
    digits.or_else(|| NAMES.iter().position(|n| *n == x).map(|n| n as i64 + 1)).or(match x { "fifteenth" => Some(15), "twentieth" => Some(20), "thirtieth" => Some(30), _ => None })
}

// ------------------------------------------------------------------ all of it

/// "Tomorrow at six, no, quarter to seven": the later words count, and what they leave alone stays.
fn after_corrections(text: &str) -> String {
    let lower = text.to_ascii_lowercase();
    const MARKS: [&str; 10] = [", no,", ", no ", " sorry,", " sorry ", " i mean ", " i meant ", " wait,", " actually ", " make that ", " rather "];
    let is_not = split(text).iter().any(|x| matches!(x.as_str(), "not" | "don't"));
    let marks = MARKS.iter().copied().chain(is_not.then_some(" but "));
    let Some((begin, end)) = marks.filter_map(|m| lower.rfind(m).map(|n| (n, n + m.len()))).max_by_key(|(_, end)| *end) else { return text.into() };
    let (old, new) = (words(&after_corrections(&text[..begin])), words(&text[end..]));
    let clocks = |w: &[String]| {
        let (mut all, mut n) = (Vec::new(), 0);
        while n < w.len() {
            let found = clock(w, n, false).filter(|_| length(w, n).is_none());
            n = found.map_or(n + 1, |c| c.end);
            all.extend(found);
        }
        all
    };
    let now = Moment { day: 0, minute: 0 };
    let has_day = !matches!(which_day(&new, &text[end..], now), DayWord::None);
    if (0..new.len()).any(|n| length(&new, n).is_some()) {
        return text[end..].into();
    }
    match (clocks(&new).first().copied(), clocks(&old).last().copied()) {
        // "In five minutes, actually in ten".
        (Some(c), _) if let Some(unit) = (0..old.len()).find_map(|n| length(&old, n).and_then(|(_, used)| old.get(n + used - 1))) => format!("in {} {unit}", new[c.at..c.end].join(" ")),
        (Some(c), _) if has_day => [&new[..c.at], &["at".into()], &new[c.at..]].concat().join(" "),
        (Some(c), Some(o)) => [&old[..o.at], &new[c.at..], &old[o.end..]].concat().join(" "),
        (Some(c), None) => [&old[..], &["at".into()], &new[c.at..]].concat().join(" "),
        (None, Some(o)) if has_day => format!("{} at {}", new.join(" "), old[o.at..o.end].join(" ")),
        _ if has_day => text[end..].into(),
        _ => text.into(),
    }
}

/// None = these words say nothing about time.
pub fn read(text: &str, local: &Local, utc: &Local) -> Option<Read> {
    let text = &after_corrections(text);
    let w = words(text);
    let now = Moment::of(local);
    let has = |any: &[&str]| w.iter().any(|x| any.contains(&x.as_str()));
    let phrase = |p: &str| w.windows(p.split(' ').count()).any(|v| v.join(" ") == p);
    let ask = |q: &str| Some(Read::Ask(q.to_string()));
    if has(&["ago", "yesterday"]) {
        return ask("That is over already. When do you mean?");
    }
    // "Every time it rings", "whenever Maya writes".
    if phrase("every time") || w.iter().position(|x| x == "whenever").is_some_and(|n| !w.get(n + 1).is_some_and(|x| x == "you" || x == "possible")) {
        return Some(Read::Watch);
    }
    if let Some(again) = repeats(&w, now) {
        return Some(again);
    }
    if phrase("now and then") || phrase("from time to time") || has(&["sometimes", "occasionally", "regularly", "often"]) {
        return ask("How often?");
    }
    let day = which_day(&w, text, now);
    if let DayWord::Ask(question) = day {
        return Some(Read::Ask(question));
    }
    let said = all_clocks(&w);
    // "Five minutes after the download ends": nobody can count that yet.
    let begins = w.iter().position(|x| matches!(x.as_str(), "when" | "once" | "after" | "before" | "until" | "till" | "as"));
    let hangs = begins.is_some_and(|n| {
        let rest = &w[n + 1..];
        let is_time = said.iter().any(|s| s.at > n) || !matches!(which_day(rest, "", now), DayWord::None) || (0..rest.len()).any(|k| length(rest, k).is_some());
        !is_time && !rest.is_empty()
    });
    if hangs {
        let rest = &w[begins.unwrap_or(0) + 1..];
        // Only the user knows when he eats, leaves or comes back.
        let is_his = rest.iter().any(|x| matches!(x.as_str(), "dinner" | "lunch" | "breakfast" | "work" | "school" | "leave" | "class" | "gym" | "sleep" | "bed" | "i" | "i'm" | "church" | "khana" | "khane"));
        return if is_his { ask("At what time is that?") } else { Some(Read::Watch) };
    }
    if phrase("times a day") {
        return ask("At which times?");
    }
    if has(&["songs", "tracks", "pages", "episodes", "times"]) && said.is_empty() {
        return Some(Read::Watch);
    }
    if let Some(plan) = away(&w, &day, &said, now) {
        return Some(plan);
    }
    if phrase("on the hour") || phrase("full hour") {
        return Some(Read::Plan(Plan::At(now.plus(60 - now.minute % 60))));
    }
    if phrase("on the half hour") {
        return Some(Read::Plan(Plan::At(now.plus((90 - now.minute % 60 - 1) % 60 + 1))));
    }
    let Some(first) = said.first() else {
        if matches!(day, DayWord::Day(_)) || half(&w).is_some() {
            return ask("At what time?");
        }
        if has(&["sunset", "sunrise", "dark", "dusk", "dawn"]) {
            return Some(Read::Watch);
        }
        if phrase("next week") || phrase("next month") || phrase("next year") || phrase("this week") || phrase("end of the week") {
            return ask("On which day, and at what time?");
        }
        if phrase("end of the day") || has(&["whenever"]) || phrase("some point") || phrase("some time") {
            return ask("At what time?");
        }
        let few = |x: &str| matches!(x, "few" | "some" | "several" | "many");
        if let Some(n) = (0..w.len()).find(|n| few(&w[*n]) && w.get(n + 1).is_some_and(|x| unit(x).is_some())) {
            return Some(Read::Ask(format!("How many {}?", w[n + 1])));
        }
        // "In ten" means minutes.
        if let Some((n, _)) = (0..w.len()).filter(|n| w[*n] == "in").find_map(|n| number(&w, n + 1).filter(|(_, used)| n + 1 + used == w.len() && !matches!(w[n + 1].as_str(), "a" | "an"))) {
            return Some(Read::Plan(Plan::After(n * 60.0)));
        }
        let is_vague = has(&["soon", "later", "eventually", "sometime"]) || phrase("a bit") || phrase("a while") || phrase("a moment") || phrase("thodi der");
        return if is_vague { ask("In how many minutes?") } else { None };
    };
    let moment = settle(&w, first, &day, now);
    let moment = match moment {
        Ok(at) => at,
        Err(question) => return Some(Read::Ask(question)),
    };
    // "An hour before my three o'clock meeting".
    let shift = (0..first.at).find_map(|n| length(&w, n).filter(|(_, used)| matches!(w.get(n + used).map(String::as_str), Some("before" | "after"))).map(|(s, used)| if w[n + used] == "before" { -s } else { s }));
    let moment = moment.plus((shift.unwrap_or(0.0) / 60.0) as i64);
    Some(Read::Plan(Plan::At(elsewhere(&w, moment, local, utc))))
}

fn all_clocks(w: &[String]) -> Vec<Said> {
    let mut out: Vec<Said> = Vec::new();
    let mut n = 0;
    while n < w.len() {
        let before = n.checked_sub(1).map_or("", |b| w[b].as_str());
        let is_led = matches!(before, "at" | "is" | "till" | "until" | "by" | "between" | "around" | "about" | "to" | "from" | "before" | "after" | "and" | "exactly" | "past" | "subah" | "shaam" | "raat" | "dopahar" | "kal" | "parson" | "aaj");
        // "Before three days", "for two hours": a length is no time.
        match clock(w, n, !is_led).filter(|_| length(w, n).is_none()) {
            // "And", "to": the second one of a pair, or no time at all.
            // "Not at six, at seven".
            Some(s) if (before == "at" && n > 1 && w[n - 2] == "not") || before == "not" => n = s.end,
            Some(s) if !(before == "and" && out.is_empty()) && !(before == "to" && out.is_empty() && !matches!(w[n].as_str(), "noon" | "midnight")) => {
                n = s.end;
                out.push(s);
            }
            _ => n += 1,
        }
    }
    if out.is_empty() {
        out = pair(w);
    }
    out
}

/// "Ten and ten", "at six or seven": two bare numbers are two times.
fn pair(w: &[String]) -> Vec<Said> {
    let two = |n: usize| {
        let one = clock(w, n, false)?;
        (w.get(one.end)? == "and").then(|| clock(w, one.end + 1, false)).flatten().map(|other| vec![one, other])
    };
    (0..w.len()).filter(|n| length(w, *n).is_none()).find_map(two).unwrap_or_default()
}

/// "In ten minutes", "for an hour", "three days from now, same time", "in one month".
fn away(w: &[String], day: &DayWord, said: &[Said], now: Moment) -> Option<Read> {
    let word = |n: usize| w.get(n).map_or("", String::as_str);
    if !said.is_empty() {
        return None;
    }
    let months = (0..w.len()).find_map(|n| number(w, n).and_then(|(v, used)| match word(n + used) { "month" | "months" | "mahine" => Some(v as i64), "year" | "years" | "saal" => Some(12 * v as i64), _ => None }));
    if let Some(months) = months.filter(|_| w.iter().any(|x| matches!(x.as_str(), "in" | "from" | "mein" | "baad"))) {
        let (_, _, d) = date(now.day);
        let month = month_of(now.day) + months;
        return Some(Read::Plan(Plan::At(Moment { day: (first_of(month) + d - 1).min(last_of(month)), minute: now.minute })));
    }
    let (seconds, at) = (0..w.len()).find_map(|n| length(w, n).map(|(s, _)| (s, n)))?;
    // "A bit" is no length, "a day" in "one day" may be any.
    if let DayWord::Day(day) = day && seconds >= 86400.0 {
        return Some(Read::Plan(Plan::At(Moment { day: *day, minute: now.minute })));
    }
    if seconds >= 86400.0 && at == 0 && w.len() == 2 && word(0) != "in" && word(0) == "one" {
        return None;
    }
    Some(Read::Plan(Plan::After(seconds)))
}

/// From a time as it was said to the moment that people mean.
fn settle(w: &[String], s: &Said, day: &DayWord, now: Moment) -> Result<Moment, String> {
    let half = half(w);
    let at_midnight = |m: i64| Moment { day: now.day + 1, minute: m };
    if let DayWord::Day(day) = day {
        let is_tonight = w.iter().any(|x| x == "tonight") || (*day == now.day && half == Some(Half::Night));
        let (minute, next) = on_the_day(s, half.filter(|h| *h != Half::Night || is_tonight || w.iter().any(|x| matches!(x.as_str(), "night" | "raat"))));
        // After midnight, "tonight" is the night that goes on.
        let next = next && !(is_tonight && now.minute < 5 * 60);
        let at = Moment { day: day + i64::from(next), minute };
        return if at > now { Ok(at) } else { Err(format!("{} is over already. When do you mean?", in_words(at))) };
    }
    if s.exact || half.is_some() {
        let (minute, next) = on_the_day(s, half);
        if s.exact && s.hour == 24 {
            return Ok(at_midnight(0));
        }
        let at = Moment { day: now.day + i64::from(next && now.minute >= 5 * 60), minute };
        let is_tonight = w.iter().any(|x| x == "tonight");
        return Ok(if at > now || is_tonight { at } else { Moment { day: at.day + 1, ..at } });
    }
    // The next time that the hand of a clock points there.
    let short = s.hour % 12 * 60 + s.minute;
    let ago = (now.minute - short).rem_euclid(12 * 60);
    let at = now.plus(12 * 60 - ago);
    let is_night = (30..6 * 60).contains(&at.minute);
    let is_day = (6 * 60..21 * 60).contains(&now.minute);
    if ago < 150 || (is_night && is_day) {
        return Err(format!("{}:{:02} is over for today. {}, or later?", s.hour, s.minute, in_words(at)));
    }
    Ok(at)
}

// ------------------------------------------------------------------ again and again

fn repeats(w: &[String], now: Moment) -> Option<Read> {
    let word = |n: usize| w.get(n).map_or("", String::as_str);
    let phrase = |p: &str| w.windows(p.split(' ').count()).any(|v| v.join(" ") == p);
    let at = w.iter().position(|x| matches!(x.as_str(), "every" | "each" | "har" | "always" | "daily" | "weekly" | "monthly" | "yearly" | "hourly" | "twice" | "weekdays") || day_name(x).is_some() && x.ends_with('s') && !x.ends_with("'s"))?;
    let times = |def: Option<i64>| -> Option<Vec<i64>> {
        let said = all_clocks(w);
        let half = half(w);
        let mut out: Vec<i64> = said.iter().map(|s| on_the_day(s, half).0).collect();
        // "Twice a day, ten and ten".
        if out.len() == 2 && out[0] == out[1] {
            out[1] = (out[1] + 12 * 60) % DAY;
        }
        if out.is_empty() { def.map(|m| vec![m]) } else { Some(out) }
    };
    let until = w.iter().position(|x| matches!(x.as_str(), "until" | "till")).and_then(|u| all_clocks(w).into_iter().find(|s| s.at > u)).and_then(|s| settle(w, &s, &DayWord::None, now).ok());
    // "Every ten minutes for an hour".
    let long = (0..w.len()).filter(|n| w[*n] == "for").find_map(|n| length(w, n + 1)).map(|(seconds, _)| now.plus((seconds / 60.0) as i64));
    let until = until.or(long);
    let ask = || Some(Read::Ask("At what time of the day?".into()));
    let plan = |days: Days, def: Option<i64>| times(def).map(|t| Read::Plan(Plan::Days(days, t)));
    let other = matches!(word(at + 1), "other" | "second") || word(at + 1) == "doosre";
    let n = at + 1 + usize::from(other);
    if phrase("last day") && (phrase("every month") || phrase("each month") || w[at] == "monthly") || phrase("end of every month") {
        return plan(Days::Month { from: month_of(now.day), step: 1, days: vec![0] }, None).or_else(ask);
    }
    if w[at] == "hourly" || word(n) == "hour" && phrase("on the hour") {
        return Some(Read::Plan(Plan::Days(Days::Step(1, now.day), (0..24).map(|h| h * 60).collect())));
    }
    if word(n) == "half" && word(n + 1) == "hour" {
        return Some(Read::Plan(Plan::Each(1800.0, until)));
    }
    // "Every last Friday of the month", "on the first Monday of every month".
    let is_monthly = w.iter().any(|x| x == "month") || w[at] == "monthly";
    if is_monthly && let Some((nth, name)) = w.windows(2).find_map(|p| Some((NTH.iter().position(|x| *x == p[0])?, day_name(&p[1])?))) {
        return plan(Days::Nth(nth, name), None).or_else(ask);
    }
    // "Every year on 3 April": every twelve months.
    if matches!(word(n), "year" | "saal") || w[at] == "yearly" || feast(w).is_some() {
        let DayWord::Day(day) = which_day(w, "", now) else { return Some(Read::Ask("On which day of the year?".into())) };
        return plan(Days::Month { from: month_of(day), step: 12, days: vec![date(day).2] }, None).or_else(ask);
    }
    if matches!(word(n), "month" | "quarter" | "mahine") || (day_ordinal(word(n)).is_some() && day_name(word(n + 1)).is_none()) || w[at] == "monthly" || (word(n + 1) == "months" && number(w, n).is_some()) {
        let step = if word(n) == "quarter" { 3 } else { number(w, n).map_or(1, |(v, _)| v as i64) } * if other { 2 } else { 1 };
        let mut days: Vec<i64> = w.iter().filter_map(|x| day_ordinal(x).filter(|_| x != "second" || !other)).collect();
        if days.is_empty() && w.iter().any(|x| x == "last") {
            days.push(0);
        }
        if days.is_empty() {
            return Some(Read::Ask("On which day of the month?".into()));
        }
        // The quarters of the year begin in January.
        let from = if word(n) == "quarter" { month_of(now.day) / 3 * 3 } else { month_of(now.day) };
        return plan(Days::Month { from, step, days }, None).or_else(ask);
    }
    if matches!(word(n), "weekday" | "workday") || w[at] == "weekdays" || phrase("working day") {
        return plan(Days::Of((1..=5).collect()), None).or_else(ask);
    }
    if word(n) == "weekend" {
        return plan(Days::Of(vec![0, 6]), None).or_else(ask);
    }
    let named: Vec<i64> = w[at..].iter().filter_map(|x| day_name(x)).collect();
    if !named.is_empty() {
        let weeks = number(w, n).filter(|(_, used)| word(n + used) == "weeks").map(|(v, _)| v as i64);
        if other || weeks.is_some() {
            let first = now.day + (named[0] - weekday(now.day) - 1).rem_euclid(7) + 1;
            return plan(Days::Step(7 * weeks.unwrap_or(2), first), None).or_else(ask);
        }
        return plan(Days::Of(named), None).or_else(ask);
    }
    let is_daily = w[at] == "daily" || w[at] == "always" || w[at] == "twice" || matches!(word(n), "day" | "din" | "roz" | "morning" | "evening" | "night" | "afternoon" | "subah" | "shaam" | "raat");
    if is_daily {
        return plan(Days::Step(if other { 2 } else { 1 }, now.day), None).or_else(|| if word(n) == "day" && w.len() == n + 1 { plan(Days::Step(1, now.day), Some(now.minute)) } else { ask() });
    }
    if word(n) == "week" || w[at] == "weekly" {
        return Some(Read::Ask("On which day, and at what time?".into()));
    }
    // "Every five minutes", "every hour", "har das minute".
    let Some((seconds, _)) = length(w, n).or_else(|| unit(word(n)).map(|u| (u, 1))) else {
        // "Each of them at nine" says nothing about repeating.
        return if matches!(w[at].as_str(), "each") { None } else { Some(Read::Ask("How often, and when?".into())) };
    };
    let seconds = if other { seconds * 2.0 } else { seconds };
    if seconds >= 86400.0 && !all_clocks(w).is_empty() {
        return plan(Days::Step((seconds / 86400.0) as i64, now.day), None);
    }
    Some(Read::Plan(Plan::Each(seconds, until)))
}

// ------------------------------------------------------------------ other places

/// The city, minutes from the world's time in winter, and when its clocks change.
const CITIES: &[(&str, i64, Summer)] = &[
    ("london", 0, Summer::Europe), ("uk", 0, Summer::Europe), ("dublin", 0, Summer::Europe), ("lisbon", 0, Summer::Europe), ("berlin", 60, Summer::Europe), ("paris", 60, Summer::Europe), ("madrid", 60, Summer::Europe), ("rome", 60, Summer::Europe),
    ("amsterdam", 60, Summer::Europe), ("vienna", 60, Summer::Europe), ("zurich", 60, Summer::Europe), ("stockholm", 60, Summer::Europe), ("warsaw", 60, Summer::Europe), ("athens", 120, Summer::Europe), ("helsinki", 120, Summer::Europe),
    ("kyiv", 120, Summer::Europe), ("new york", -300, Summer::America), ("boston", -300, Summer::America), ("washington", -300, Summer::America), ("miami", -300, Summer::America), ("toronto", -300, Summer::America), ("eastern", -300, Summer::America),
    ("chicago", -360, Summer::America), ("dallas", -360, Summer::America), ("houston", -360, Summer::America), ("denver", -420, Summer::America), ("los angeles", -480, Summer::America), ("san francisco", -480, Summer::America),
    ("seattle", -480, Summer::America), ("california", -480, Summer::America), ("pacific", -480, Summer::America), ("phoenix", -420, Summer::Never), ("sao paulo", -180, Summer::Never), ("moscow", 180, Summer::Never), ("istanbul", 180, Summer::Never),
    ("dubai", 240, Summer::Never), ("abu dhabi", 240, Summer::Never), ("riyadh", 180, Summer::Never), ("karachi", 300, Summer::Never), ("delhi", 330, Summer::Never), ("mumbai", 330, Summer::Never), ("india", 330, Summer::Never), ("indian", 330, Summer::Never),
    ("bangalore", 330, Summer::Never), ("kolkata", 330, Summer::Never), ("kathmandu", 345, Summer::Never), ("dhaka", 360, Summer::Never), ("bangkok", 420, Summer::Never), ("jakarta", 420, Summer::Never), ("singapore", 480, Summer::Never),
    ("hong kong", 480, Summer::Never), ("beijing", 480, Summer::Never), ("shanghai", 480, Summer::Never), ("perth", 480, Summer::Never), ("tokyo", 540, Summer::Never), ("japan", 540, Summer::Never), ("seoul", 540, Summer::Never),
    ("brisbane", 600, Summer::Never), ("sydney", 600, Summer::Australia), ("melbourne", 600, Summer::Australia), ("utc", 0, Summer::Never), ("gmt", 0, Summer::Never),
];

#[derive(Clone, Copy, PartialEq)]
enum Summer {
    Never,
    Europe,
    America,
    Australia,
}

fn sunday(month: i64, nth: usize) -> i64 {
    let all: Vec<i64> = (first_of(month)..=last_of(month)).filter(|d| weekday(*d) == 0).collect();
    all.get(nth).or(all.last()).copied().unwrap_or_default()
}

/// Minutes from the world's time in this city, at this moment of the world's time.
fn offset((_, winter, summer): &(&str, i64, Summer), utc: Moment) -> i64 {
    let year = month_of(utc.day) / 12 * 12;
    let at = |day: i64, minute: i64| Moment { day, minute: 0 }.plus(minute);
    let is_summer = match summer {
        Summer::Never => false,
        Summer::Europe => (at(sunday(year + 2, 9), 60)..at(sunday(year + 9, 9), 60)).contains(&utc),
        Summer::America => (at(sunday(year + 2, 1), 120 - winter)..at(sunday(year + 10, 0), 60 - winter)).contains(&utc),
        Summer::Australia => !(at(sunday(year + 3, 0), 120 - winter)..at(sunday(year + 9, 0), 120 - winter)).contains(&utc),
    };
    winter + if is_summer { 60 } else { 0 }
}

fn city(w: &[String]) -> Option<&'static (&'static str, i64, Summer)> {
    let text = format!(" {} ", w.join(" "));
    CITIES.iter().find(|(name, ..)| text.contains(&format!(" {name} ")))
}

/// "At five in the evening London time": the same moment on the clock here.
fn elsewhere(w: &[String], at: Moment, local: &Local, utc: &Local) -> Moment {
    let Some(city) = city(w).filter(|_| w.iter().any(|x| x == "time")) else { return at };
    let (here, world) = (Moment::of(local), Moment::of(utc));
    let own = world.minutes_to(here);
    let there = offset(city, world);
    let mut out = at.plus(own - there);
    // The day was counted on the clock here. The next such time there is meant.
    while out <= here {
        out = out.plus(DAY);
    }
    while out.plus(-DAY) > here && !w.iter().any(|x| matches!(x.as_str(), "tomorrow" | "kal") || day_name(x).is_some()) {
        out = out.plus(-DAY);
    }
    out
}

/// Some clock, for questions about words alone.
fn noon() -> Local {
    Moment { day: count(2026, 12, 24), minute: DAY / 2 }.shown(0)
}

/// Does this part of what the user said mean the same time as all of it? "At nine" out of "tomorrow at
/// nine" is another time, and whoever wrote the rule may not choose one.
pub fn is_whole(part: &str, said: &str) -> bool {
    let noon = noon();
    let (p, s) = (split(part), split(said));
    let is_said = !p.is_empty() && s.windows(p.len()).any(|w| w == p);
    let time = read(part, &noon, &noon);
    is_said && time.is_some() && time == read(said, &noon, &noon)
}

// ------------------------------------------------------------------ questions

/// Can the clock alone answer this?
pub fn is_question(text: &str) -> bool {
    let noon = noon();
    (text.starts_with("what") || text.starts_with("how") || text.starts_with("which")) && answer(text, &noon, &noon).is_some()
}

/// "How long until midnight", "what day is it in a hundred days", "what time is it in New York".
pub fn answer(text: &str, local: &Local, utc: &Local) -> Option<String> {
    let w = words(text);
    let now = Moment::of(local);
    let begins = |p: &str| w.join(" ").contains(p);
    if begins("what time is it in ") || begins("what's the time in ") || begins("time is it in ") || begins("what is the time in ") {
        let city = city(&w)?;
        let there = Moment::of(utc).plus(offset(city, Moment::of(utc)));
        let part = match there.minute / 60 { 0..=11 => "in the morning", 12..=16 => "in the afternoon", 17..=20 => "in the evening", _ => "at night" };
        let hour = (there.minute / 60 + 11) % 12 + 1;
        let day = match there.day - now.day { 0 => "", d if d > 0 => ", tomorrow", _ => ", yesterday" };
        return Some(format!("It is {hour}:{:02} {part}{day}.", there.minute % 60));
    }
    if begins("how many days until ") || begins("how many days till ") || begins("how many days to ") {
        let DayWord::Day(day) = which_day(&w, text, now) else { return None };
        return Some(match day - now.day { 0 => "It is today.".into(), 1 => "1 day.".into(), n => format!("{n} days.") });
    }
    let until = begins("how long until ") || begins("how long till ") || begins("how many hours until ") || begins("how much time until ") || begins("how long is it until ");
    if until {
        let at = match (read(text, local, utc)?, which_day(&w, text, now)) {
            (Read::Plan(Plan::At(at)), _) => at,
            (_, DayWord::Day(day)) if all_clocks(&w).is_empty() => Moment { day, minute: 0 },
            _ => return None,
        };
        let minutes = now.minutes_to(at);
        let (days, hours, rest) = (minutes / DAY, minutes % DAY / 60, minutes % 60);
        let part = |n: i64, name: &str| (n > 0).then(|| format!("{n} {name}{}", if n == 1 { "" } else { "s" }));
        let parts: Vec<String> = [part(days, "day"), part(hours, "hour"), part(rest, "minute")].into_iter().flatten().collect();
        return (minutes > 0).then(|| format!("{}.", parts.join(" and ")));
    }
    let day = ["what day is it ", "what day is ", "what day will it be ", "which day is ", "what date is ", "what's the date ", "what is the date ", "what day was it "].iter().any(|p| begins(p));
    if day {
        let far = (0..w.len()).filter(|n| w[*n] == "in").find_map(|n| length(&w, n + 1)).map(|(seconds, _)| now.day + (seconds / 86400.0) as i64);
        let day = far.filter(|d| *d > now.day).or_else(|| if let DayWord::Day(d) = which_day(&w, text, now) { Some(d) } else { None })?;
        return Some(format!("{}.", day_in_words(day, true).replacen(' ', ", ", 1)));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clock_at(month: u16, day: u16, hour: u16, minute: u16) -> Local {
        Local { year: 2026, month, day, weekday: 0, hour, minute, second: 0 }
    }
    fn at(text: &str, now: Local) -> String {
        let utc = Moment::of(&now).plus(-330);
        let (y, m, d) = date(utc.day);
        let world = Local { year: y as u16, month: m as u16, day: d as u16, weekday: 0, hour: (utc.minute / 60) as u16, minute: (utc.minute % 60) as u16, second: 0 };
        match read(text, &now, &world) {
            Some(Read::Plan(Plan::At(at))) => in_words(at),
            Some(Read::Plan(Plan::Days(days, minutes))) => next(&days, &minutes, Moment::of(&now)).map(in_words).unwrap_or_default(),
            other => format!("{other:?}"),
        }
    }

    #[test]
    fn the_calendar_counts_right() {
        for day in [(2024, 2, 29), (2026, 12, 31), (2000, 3, 1), (2100, 2, 28), (2027, 1, 1)] {
            assert_eq!(date(count(day.0, day.1, day.2)), day);
        }
        assert_eq!((weekday(count(2027, 1, 1)), weekday(count(2024, 2, 29))), (5, 4));
    }

    #[test]
    fn times_are_read_as_people_mean_them() {
        let six = clock_at(12, 24, 18, 0);
        for (text, want) in [
            ("at half past six", "Thursday 24 December, 18:30"), ("tomorrow at nine", "Friday 25 December, 9:00"), ("paune nau baje", "Thursday 24 December, 20:45"), ("on Monday at ten", "Monday 28 December, 10:00"),
            ("tonight at half past one", "Friday 25 December, 1:30"), ("on the last day of the month at noon", "Thursday 31 December, 12:00"), ("at 6:45 pm", "Thursday 24 December, 18:45"), ("ten to seven", "Thursday 24 December, 18:50"),
            ("every weekday at eight in the morning", "Friday 25 December, 8:00"), ("at midnight", "Friday 25 December, 0:00"), ("on 3 April at four", "Saturday 3 April, 16:00"), ("Friday 7pm", "Friday 25 December, 19:00"),
            ("on 24/12 at nine pm", "Thursday 24 December, 21:00"), ("on new year's eve at eleven pm", "Thursday 31 December, 23:00"), ("every first of the month at ten", "Friday 1 January, 10:00"),
            ("every last Friday of the month at four", "Friday 25 December, 16:00"), ("not at six, at seven", "Thursday 24 December, 19:00"), ("don't do it at six but at seven", "Thursday 24 December, 19:00"),
            ("tomorrow at six, no, on Friday", "Friday 25 December, 18:00"), ("tomorrow at six, no, seven", "Friday 25 December, 7:00"), ("at six, wait, make that half past six", "Thursday 24 December, 18:30"),
            ("from nine to ten", "Thursday 24 December, 21:00"), ("at five to seven", "Thursday 24 December, 18:55"), ("two weeks from Monday at eight", "Monday 11 January, 8:00"), ("at 9 am New York time", "Thursday 24 December, 19:30"),
        ] {
            assert_eq!(at(text, six), want, "{text}");
        }
        for open in ["at five", "next Friday at ten", "tomorrow morning", "on 03/04 at nine", "yesterday at five", "after dinner", "in a bit", "last Monday at ten", "two hours ago", "this morning at nine", "three times a day", "every month", "on February 29th at noon", "in a few minutes", "at easter", "next week"] {
            assert!(at(open, six).contains("Ask"), "{open}: {}", at(open, six));
        }
        assert_eq!(read("when the render is done", &six, &six), Some(Read::Watch));
        assert_eq!(read("whenever Maya writes", &six, &six), Some(Read::Watch));
        assert_eq!(read("make it bigger", &six, &six), None);
        assert!(is_question("how long until midnight") && !is_question("what does it say at the top") && !is_question("how do I print this"));
    }

    #[test]
    fn a_time_that_the_clock_jumps_over_never_comes() {
        // Forward at two in the night of 14 March: five hours behind the world, then four.
        let home = |utc: &Local| {
            let at = Moment::of(utc);
            at.plus(if at < (Moment { day: count(2027, 3, 14), minute: 7 * 60 }) { -300 } else { -240 }).shown(utc.second)
        };
        let night = |hour: i64, minute| Moment { day: count(2027, 3, 14), minute: hour * 60 + minute };
        assert!(comes(night(1, 59), &home) && !comes(night(2, 0), &home) && !comes(night(2, 30), &home) && comes(night(3, 0), &home));
    }

    #[test]
    fn lengths_are_real_time() {
        let six = clock_at(12, 24, 18, 0);
        for (text, seconds) in [
            ("in ten minutes", 600.0), ("in an hour and a half", 5400.0), ("three quarters of an hour", 2700.0), ("sava ghante mein", 4500.0), ("aadhe ghante baad", 1800.0), ("in ninety seconds", 90.0), ("in two and a half hours", 9000.0),
            ("in 2 hours and 10 minutes", 7800.0), ("in ten, no, twenty minutes", 1200.0), ("in five minutes, actually in ten", 600.0), ("in an hour twenty", 4800.0), ("saade teen ghante baad", 12600.0), ("for thirty seconds", 30.0),
        ] {
            assert_eq!(read(text, &six, &six), Some(Read::Plan(Plan::After(seconds))), "{text}");
        }
    }
}
