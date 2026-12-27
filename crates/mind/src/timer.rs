//! Reads "every Monday at nine: open the report" and "in 20 minutes: call Priya" without a model, and says a
//! rhythm in words again (MIND.md 4.8).

use std::time::{Duration, SystemTime};

use glider_brain::lines::clock_time;

use crate::goal::Wake;
use crate::when::{self, Wall, moment, wall};

const DAY: u64 = 86_400;
const DAYS: [&str; 7] = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];

/// What the user wants to happen, and when.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub wake: Wake,
    /// The planned time before the first round, for a rhythm.
    pub last: SystemTime,
    pub what: String,
}

/// None = code cannot read it, so a model has to.
pub fn read(text: &str, now: SystemTime) -> Option<Plan> {
    let words: Vec<&str> = text.split_whitespace().collect();
    // The time stands at the beginning or at the end, so every place is tried.
    (0..words.len()).find_map(|from| {
        let mut time = Time::default();
        let used = time.take(&words[from..]);
        let (wake, last) = time.wake(now).filter(|_| used > 0)?;
        let rest = [&words[..from], &words[from + used..]].concat().join(" ");
        let what = bare(&rest);
        // "Tell me at what time" has a time word and no time. And a time without a wish is nothing.
        (!what.is_empty()).then(|| Plan { wake, last, what })
    })
}

/// The same from the fields of the tool: `every`, `at`, `when`.
pub fn read_fields(every: &str, at: &str, now: SystemTime) -> Option<(Wake, SystemTime)> {
    let every = every.trim().trim_start_matches("every ");
    let at = at.trim().trim_start_matches("at ");
    let mut text = if every.is_empty() { String::new() } else { format!("every {every}") };
    if !at.is_empty() {
        let has_own_word = ["in ", "tomorrow", "today", "on "].iter().any(|w| at.starts_with(w));
        text += &if has_own_word { format!(" {at}") } else { format!(" at {at}") };
    }
    if let Some(t) = when::read_stamp(at) {
        return Some((Wake::At(t), now));
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut time = Time::default();
    // Everything has to be understood, or the wrong time would be set.
    (time.take(&words) == words.len()).then(|| time.wake(now)).flatten()
}

/// Without the small words that join a wish to its time.
fn bare(text: &str) -> String {
    let mut text = text.trim().trim_matches([':', ',', '.', '-', ' ']);
    for start in ["please ", "then ", "to ", "and "] {
        if text.get(..start.len()).is_some_and(|head| head.eq_ignore_ascii_case(start)) {
            text = text[start.len()..].trim_start();
        }
    }
    text.trim_matches([':', ',', ' ']).to_string()
}

/// Whether this is only something to tell the user. Everything else is work.
pub fn reminder(what: &str) -> Option<String> {
    let small = what.to_lowercase();
    for start in ["remind me to ", "remind me that ", "remind me of ", "remind me about ", "remind me: ", "remind me ", "tell me to ", "tell me that ", "say "] {
        if small.starts_with(start) {
            return Some(what.get(start.len()..).unwrap_or(what).trim().trim_matches('"').to_string());
        }
    }
    const WORK: [&str; 34] = [
        "check", "look", "read", "copy", "print", "mail", "email", "close", "play", "summarize", "summarise", "translate", "sort", "clean", "back", "backup", "convert", "compare",
        "collect", "download", "upload", "tell", "show", "watch", "test", "fix", "draw", "set", "turn", "stop", "pause", "get", "put", "take",
    ];
    let first = small.split(|c: char| !c.is_alphanumeric()).next().unwrap_or_default();
    (!WORK.contains(&first) && crate::fold::verb(first).is_none()).then(|| what.to_string())
}

/// The parts of a time that were found so far.
#[derive(Default)]
struct Time {
    /// "in 20 minutes"
    after: Option<u64>,
    /// "every 5 minutes"
    every: Option<u64>,
    days: Option<[bool; 7]>,
    clock: Option<(u8, u8)>,
    /// "tomorrow" = 1
    ahead: Option<u64>,
    /// "on Monday", once
    day: Option<usize>,
}

impl Time {
    /// How many words at the beginning belong to a time.
    fn take(&mut self, words: &[&str]) -> usize {
        let small: Vec<String> = words.iter().map(|w| w.to_lowercase().trim_end_matches([',', ':', '.', ';']).to_string()).collect();
        let small: Vec<&str> = small.iter().map(String::as_str).collect();
        let mut at = 0;
        while at < small.len() {
            let used = self.one(&small[at..]);
            if used == 0 {
                break;
            }
            at += used;
            // Behind a colon the wish begins.
            if words[at - 1].ends_with(':') {
                break;
            }
        }
        at
    }

    fn one(&mut self, w: &[&str]) -> usize {
        let next = |n: usize| w.get(n).copied().unwrap_or_default();
        match next(0) {
            "in" if self.after.is_none() => match amount(&w[1..]) {
                Some((seconds, used)) => {
                    self.after = Some(seconds);
                    used + 1
                }
                None => 0,
            },
            "every" | "each" => self.rhythm(&w[1..]).map_or(0, |used| used + 1),
            "daily" => self.each_day(None),
            "hourly" => {
                self.every = Some(3_600);
                1
            }
            "weekly" => self.each_day(Some([true, false, false, false, false, false, false])),
            "tomorrow" => {
                self.ahead = Some(1);
                1
            }
            "today" => {
                self.ahead = Some(0);
                1
            }
            "at" => clock(&w[1..]).map_or(0, |(clock, used)| {
                self.clock = Some(clock);
                used + 1
            }),
            "on" if weekday(next(1)).is_some() => {
                self.day = weekday(next(1));
                2
            }
            // "Monday at nine" and "8:00" behind a rhythm.
            _ if self.clock.is_none() && (self.every.is_some() || self.ahead.is_some() || self.day.is_some()) => match clock(w) {
                Some((clock, used)) => {
                    self.clock = Some(clock);
                    used
                }
                None => 0,
            },
            _ => 0,
        }
    }

    fn each_day(&mut self, days: Option<[bool; 7]>) -> usize {
        (self.every, self.days) = (Some(DAY), days);
        1
    }

    /// What follows "every".
    fn rhythm(&mut self, w: &[&str]) -> Option<usize> {
        if let Some((seconds, used)) = amount(w).filter(|(seconds, _)| *seconds >= 1) {
            self.every = Some(seconds);
            return Some(used);
        }
        let first = *w.first()?;
        let usual = |hour| Some((hour, 0));
        let (days, hour) = match first {
            "morning" => (None, usual(8)),
            "noon" => (None, usual(12)),
            "evening" => (None, usual(18)),
            "night" => (None, usual(21)),
            "weekday" | "weekdays" | "workday" => (Some([true, true, true, true, true, false, false]), None),
            "weekend" => (Some([false, false, false, false, false, true, true]), None),
            _ => {
                let mut days = [false; 7];
                let mut used = 0;
                while let Some(day) = w.get(used).and_then(|word| weekday(word)) {
                    days[day] = true;
                    used += 1;
                    if w.get(used) == Some(&"and") && w.get(used + 1).is_some_and(|word| weekday(word).is_some()) {
                        used += 1;
                    }
                }
                self.each_day(Some(days));
                if used == 0 {
                    (self.every, self.days) = (None, None);
                    return None;
                }
                return Some(used);
            }
        };
        self.each_day(days);
        self.clock = self.clock.or(hour);
        Some(1)
    }

    /// The rhythm or the time, and the planned time before the first round.
    fn wake(&self, now: SystemTime) -> Option<(Wake, SystemTime)> {
        if let Some(seconds) = self.after {
            return Some((Wake::At(now + Duration::from_secs(seconds)), now));
        }
        let today = |clock: (u8, u8)| on_the_clock(now, clock);
        if let Some(seconds) = self.every {
            let wake = Wake::Every { seconds, days: self.days };
            // Without a time a daily round comes at this time of the day.
            let Some(clock) = self.clock else { return Some((wake, now)) };
            let first = today(clock);
            let before = |t: SystemTime| t - Duration::from_secs(seconds.max(1));
            // One rhythm before the next planned time.
            return Some((wake, if first > now { before(first) } else { first }));
        }
        let clock = self.clock.or_else(|| (self.ahead == Some(1) || self.day.is_some()).then_some((9, 0)))?;
        let mut at = today(clock) + Duration::from_secs(self.ahead.unwrap_or(0) * DAY);
        if let Some(day) = self.day {
            let is_day = |t: SystemTime| wall(t, when::offset(t)).weekday as usize == day;
            at = (0..8).map(|n| at + Duration::from_secs(n * DAY)).find(|t| is_day(*t) && *t > now)?;
        } else if at <= now && self.ahead.is_none() {
            at += Duration::from_secs(DAY);
        }
        (at > now).then_some((Wake::At(at), now))
    }
}

fn on_the_clock(now: SystemTime, (hour, minute): (u8, u8)) -> SystemTime {
    let offset = when::offset(now);
    let wall = Wall { hour: hour.into(), minute: minute.into(), second: 0, ms: 0, ..wall(now, offset) };
    moment(&wall, offset)
}

/// "20 minutes", "an hour", "half an hour", "minute" as seconds, and how many words that were.
fn amount(w: &[&str]) -> Option<(u64, usize)> {
    if w.first() == Some(&"half") && w.get(1) == Some(&"an") && w.get(2) == Some(&"hour") {
        return Some((1_800, 3));
    }
    let first = *w.first()?;
    // "20min" in one word.
    let digits = first.find(|c: char| !c.is_ascii_digit()).unwrap_or(first.len());
    if digits > 0 && digits < first.len() {
        return Some((first[..digits].parse::<u64>().ok()?.checked_mul(unit(&first[digits..])?)?, 1));
    }
    match number(first) {
        Some(n) => Some((n.checked_mul(unit(w.get(1)?)?)?, 2)),
        None => unit(first).map(|seconds| (seconds, 1)),
    }
}

fn unit(word: &str) -> Option<u64> {
    Some(match word.trim_end_matches('s') {
        "second" | "sec" => 1,
        "minute" | "min" => 60,
        "hour" | "hr" | "h" => 3_600,
        "day" => DAY,
        "week" => 7 * DAY,
        _ => return None,
    })
}

fn number(word: &str) -> Option<u64> {
    const WORDS: [&str; 13] = ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve"];
    let word_for = match word {
        "a" | "an" => Some(1),
        "fifteen" => Some(15),
        "twenty" => Some(20),
        "thirty" => Some(30),
        "forty" => Some(40),
        _ => WORDS.iter().position(|w| *w == word).map(|n| n as u64),
    };
    word_for.or_else(|| word.parse().ok())
}

fn weekday(word: &str) -> Option<usize> {
    let word = word.trim_end_matches(',').trim_end_matches('s');
    DAYS.iter().position(|d| *d == word)
}

/// "8:00", "9 pm", "nine", "noon", and how many words that were.
fn clock(w: &[&str]) -> Option<((u8, u8), usize)> {
    let first = *w.first()?;
    match first {
        "noon" => return Some(((12, 0), 1)),
        "midnight" => return Some(((0, 0), 1)),
        _ => {}
    }
    let word = number(first).filter(|n| *n < 24).map_or(first.to_string(), |n| n.to_string());
    if let Some(half) = w.get(1).filter(|h| matches!(**h, "am" | "pm" | "a.m" | "p.m")) {
        return clock_time(&format!("{word}{}", half.replace('.', ""))).map(|t| (t, 2));
    }
    let used = 1 + usize::from(w.get(1).is_some_and(|w| matches!(*w, "o'clock" | "oclock")));
    clock_time(&word).map(|t| (t, used))
}

/// "every day at 8:00", for the window and the ear. `last` = a planned time, which gives the time of the day.
/// `now` = to say "today" and "tomorrow".
pub fn spoken(wake: &Wake, last: SystemTime, now: SystemTime) -> String {
    let clock = |t: SystemTime| {
        let w = wall(t, when::offset(t));
        format!("{}:{:02}", w.hour, w.minute)
    };
    match wake {
        Wake::At(t) => {
            let day = |t: SystemTime| when::day(t, when::offset(t));
            let is_on = |ahead: u64| day(*t) == day(now + Duration::from_secs(ahead * DAY));
            let name = if is_on(0) { "today".into() } else if is_on(1) { "tomorrow".into() } else { day(*t) };
            format!("{name} at {}", clock(*t))
        }
        Wake::Every { seconds, days } if seconds % DAY == 0 => {
            let every = match (days, seconds / DAY) {
                (Some(days), _) => format!("every {}", named_days(days)),
                (None, 1) => "every day".into(),
                (None, 7) => format!("every {}", capital(DAYS[wall(last, when::offset(last)).weekday as usize % 7])),
                (None, n) => format!("every {n} days"),
            };
            format!("{every} at {}", clock(last))
        }
        Wake::Every { seconds, .. } => {
            let (n, unit) = match seconds {
                s if s % 3_600 == 0 => (s / 3_600, "hour"),
                s if s % 60 == 0 => (s / 60, "minute"),
                s => (*s, "second"),
            };
            if n == 1 { format!("every {unit}") } else { format!("every {n} {unit}s") }
        }
        Wake::Changed(path) => format!("when {} changes", path.display()),
        Wake::Screen(what) => format!("when the screen shows {what}"),
        Wake::Opened(app) => format!("when {app} is opened"),
        Wake::After(task) => format!("after job {task}"),
        Wake::Met(need) => format!("when {}", crate::cause::opens(need)),
    }
}

fn named_days(days: &[bool; 7]) -> String {
    match days {
        [true, true, true, true, true, false, false] => return "weekday".into(),
        [false, false, false, false, false, true, true] => return "weekend".into(),
        _ => {}
    }
    let names: Vec<String> = days.iter().zip(DAYS).filter(|(on, _)| **on).map(|(_, name)| capital(name)).collect();
    names.join(" and ")
}

fn capital(word: &str) -> String {
    let mut letters = word.chars();
    letters.next().map(|first| first.to_uppercase().collect::<String>() + letters.as_str()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tasks::next_time;

    /// Thursday, 24 December 2026, 10:00 on this PC's own clock.
    fn now() -> SystemTime {
        let about = SystemTime::UNIX_EPOCH + Duration::from_secs(1_798_086_600);
        moment(&Wall { year: 2026, month: 12, day: 24, hour: 10, minute: 0, second: 0, ms: 0, weekday: 3 }, when::offset(about))
    }

    /// What was understood, and when the first round comes.
    fn first(text: &str) -> Option<(String, String)> {
        let plan = read(text, now())?;
        let at = next_time(&plan.wake, plan.last)?;
        let w = wall(at, when::offset(at));
        Some((format!("{} {}:{:02}", w.day, w.hour, w.minute), plan.what))
    }

    #[test]
    fn times_are_read_without_a_model() {
        let cases = [
            ("in 9 hours: drink water", "24 19:00", "drink water"),
            ("in 20 min call Priya", "24 10:20", "call Priya"),
            ("remind me in half an hour to stretch", "24 10:30", "remind me to stretch"),
            ("every day at 8: check my mail", "25 8:00", "check my mail"),
            ("every 5 minutes look whether the download is ready", "24 10:05", "look whether the download is ready"),
            ("check my mail every morning", "25 8:00", "check my mail"),
            ("every Monday at nine open the report", "28 9:00", "open the report"),
            ("every Tuesday and Friday at 4 pm, clean the folder", "25 16:00", "clean the folder"),
            ("every weekday at 17:30: back up my work", "24 17:30", "back up my work"),
            ("tomorrow at 7am wake me with music", "25 7:00", "wake me with music"),
            ("on Saturday at noon: call home", "26 12:00", "call home"),
            ("at 9 pm turn the music off", "24 21:00", "turn the music off"),
            ("at 9:15 say hello", "25 9:15", "say hello"),
        ];
        for (text, at, what) in cases {
            assert_eq!(first(text), Some((at.into(), what.into())), "{text}");
        }
        for text in ["open the report", "what is the time at home", "when Excel opens, close Word", "in 5 minutes", "put it in the drawer", ""] {
            assert_eq!(first(text), None, "{text}");
        }
    }

    #[test]
    fn a_rhythm_is_said_as_people_say_it() {
        let said = |text: &str| {
            let plan = read(&format!("{text}: work"), now()).unwrap();
            spoken(&plan.wake, plan.last, now())
        };
        assert_eq!(said("every day at 8"), "every day at 8:00");
        assert_eq!(said("every 5 minutes"), "every 5 minutes");
        assert_eq!(said("every hour"), "every hour");
        assert_eq!(said("every weekday at 9:30"), "every weekday at 9:30");
        assert_eq!(said("every Monday and Friday at 9"), "every Monday and Friday at 9:00");
        assert_eq!(said("tomorrow at 7am"), "tomorrow at 7:00");
    }

    #[test]
    fn the_fields_of_the_tool_are_read_whole_or_not_at_all() {
        assert_eq!(read_fields("day", "8:00", now()).unwrap().0, Wake::Every { seconds: DAY, days: None });
        assert_eq!(read_fields("5 minutes", "", now()).unwrap().0, Wake::Every { seconds: 300, days: None });
        assert_eq!(read_fields("", "in 2 hours", now()).unwrap().0, Wake::At(now() + Duration::from_secs(7_200)));
        assert!(matches!(read_fields("", "2026-12-25T08:00:00+05:30", now()), Some((Wake::At(_), _))));
        assert!(read_fields("full moon", "", now()).is_none() && read_fields("day", "tea time", now()).is_none());
    }

    #[test]
    fn reminders_are_told_and_work_is_done() {
        assert_eq!(reminder("remind me to stretch").as_deref(), Some("stretch"));
        assert_eq!(reminder("drink water").as_deref(), Some("drink water"));
        for work in ["check my mail", "open the report", "Back up my work", "tell me how the weather will be"] {
            assert_eq!(reminder(work), None, "{work}");
        }
    }
}
