//! Which model works, and how hard it thinks (MIND.md, chapter 5). Pure.

use glider_brain::mind::Lane;
use glider_core::{Effort, Usage};
use serde::{Deserialize, Serialize};

use crate::ledger::{Row, What};
use crate::tuning::Tuning;

/// How much care the user wants, for the whole behaviour and not only for the model.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Dial {
    #[default]
    Automatic,
    Low,
    Medium,
    High,
    Extra,
    Max,
}

impl Dial {
    /// How hard the first model thinks. A level that a model does not have becomes the next lower one in the
    /// request.
    pub const fn effort(self) -> Effort {
        match self {
            Dial::Automatic | Dial::Low => Effort::Low,
            Dial::Medium => Effort::Medium,
            Dial::High => Effort::High,
            Dial::Extra => Effort::Extra,
            Dial::Max => Effort::Max,
        }
    }

    /// Helpers at once (5.4).
    pub const fn helpers(self) -> u8 {
        match self {
            Dial::Low => 0,
            Dial::Automatic | Dial::Medium => 2,
            Dial::High | Dial::Extra => 3,
            Dial::Max => 4,
        }
    }

    /// Whether every request gets a plan, and not only a job.
    pub const fn always_plans(self) -> bool {
        matches!(self, Dial::High | Dial::Extra | Dial::Max)
    }

    /// How often the strong model looks at the finished result (5.4).
    pub const fn looks_at_end(self, stake_high: bool) -> u8 {
        match self {
            Dial::Low => 0,
            Dial::Automatic | Dial::Medium => stake_high as u8,
            Dial::High | Dial::Extra => 1,
            Dial::Max => 2,
        }
    }

    /// "Quick" or "think hard" in the user's words. Counts for this task only. "Open the quick settings" is
    /// no wish, so only whole phrases count.
    pub fn from_words(said: &str) -> Option<Dial> {
        const PHRASES: [(Dial, &[&str]); 5] = [
            (Dial::Max, &["maximum effort", "max effort", "as hard as you can", "maximal effort"]),
            (Dial::Extra, &["as good as you can", "as well as you can", "do your best", "the best you can", "your very best", "extra high effort", "really hard"]),
            (Dial::High, &["think hard", "think harder", "think carefully", "think deeply", "take your time", "be thorough", "very carefully", "high effort"]),
            (Dial::Medium, &["medium effort", "normal effort"]),
            (Dial::Low, &["quickly", "real quick", "be quick", "quick and dirty", "just quick", "roughly", "a rough idea", "a rough draft", "keep it quick", "low effort", "don't think"]),
        ];
        let words: Vec<String> = said
            .to_lowercase()
            .replace('’', "'")
            .split_whitespace()
            .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).to_string())
            .filter(|w| !w.is_empty())
            .collect();
        let says = |phrase: &str| {
            let phrase: Vec<&str> = phrase.split(' ').collect();
            words.windows(phrase.len()).enumerate().any(|(at, w)| {
                // "No need to think hard", "don't take your time"
                let before = &words[at.saturating_sub(3)..at];
                w.iter().zip(&phrase).all(|(a, b)| a == b) && !before.iter().any(|w| matches!(w.as_str(), "not" | "don't" | "no" | "never" | "without"))
            })
        };
        PHRASES.iter().find(|(_, phrases)| phrases.iter().any(|p| says(p))).map(|(dial, _)| *dial)
    }
}

/// What code saw go wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    WayBlocked,
    ResultWrong,
    NoProgress,
    Circle,
}

#[derive(Clone, Debug)]
pub struct Lanes {
    pub quick: String,
    /// Empty = never.
    pub strong: String,
    pub highest: Dial,
}

impl Lanes {
    fn has_strong(&self) -> bool {
        !self.strong.is_empty()
    }
}

/// Steps up in one part before the user is asked.
const MOST_STEPS: u8 = 3;

/// Lane for the first thread of a task.
pub fn first(dial: Dial, l: &Lanes) -> Lane {
    let dial = under(dial, l.highest);
    let strong = dial >= Dial::Extra && l.has_strong();
    Lane { model: if strong { l.strong.clone() } else { l.quick.clone() }, effort: dial.effort(), fast: false }
}

/// "Automatic" is no height, so it is no lid either.
fn under(dial: Dial, highest: Dial) -> Dial {
    if highest == Dial::Automatic { dial } else { dial.min(highest) }
}

/// Pure: lane for the next thread, or None = ask the user. `tries` = steps up already taken for this part.
///
/// A wrong result is a thinking mistake: the quick model thinks harder once. A blocked way needs another head:
/// the strong model. Both end at the strong model with high effort. What the user has set is never undercut,
/// and never exceeded.
pub fn next(now: &Lane, t: Trouble, tries: u8, dial: Dial, stake_high: bool, l: &Lanes) -> Option<Lane> {
    let dial = under(dial, l.highest);
    let most = if dial == Dial::Low { 1 } else { MOST_STEPS };
    if tries >= most {
        return None;
    }
    let steps: &[(bool, Effort)] = match (t, l.has_strong()) {
        (Trouble::ResultWrong, true) if !stake_high => &[(false, Effort::High), (true, Effort::High)],
        (_, true) => &[(true, Effort::Medium), (true, Effort::High)],
        (_, false) => &[(false, Effort::High)],
    };
    let lid = if l.highest == Dial::Automatic { Effort::Max } else { l.highest.effort() };
    let lane = |(strong, effort): (bool, Effort)| {
        let effort = [effort, dial.effort()].into_iter().max_by_key(|e| height(*e)).unwrap_or(effort);
        let effort = [effort, lid].into_iter().min_by_key(|e| height(*e)).unwrap_or(effort);
        Lane { model: if strong { l.strong.clone() } else { l.quick.clone() }, effort, fast: false }
    };
    let rank = |lane: &Lane| (l.has_strong() && lane.model == l.strong && l.strong != l.quick, height(lane.effort));
    let higher = steps.iter().map(|step| lane(*step)).find(|lane| rank(lane) > rank(now));
    // Already at the top: a fresh start with what was found out is worth one more try, but only one.
    higher.or_else(|| (tries == 0).then(|| Lane { fast: false, ..now.clone() }))
}

/// `core::Effort` has no order of its own.
const fn height(effort: Effort) -> u8 {
    match effort {
        Effort::Quick => 0,
        Effort::Low => 1,
        Effort::Medium => 2,
        Effort::High => 3,
        Effort::Extra => 4,
        Effort::Max => 5,
    }
}

/// How many calls a higher lane may stay before it must have brought progress. Doubles with every step up,
/// because growing loans beat fixed ones (5.1). The ten are a guess.
pub fn loan(tries: u8) -> u32 {
    10 << tries.min(4)
}

/// Whether the strong model has to look before the step and at the end (5.2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stake {
    /// A `once` step whose exact content the user has neither said nor seen.
    pub unseen_content: bool,
    pub files: u32,
    /// An important wish without a check.
    pub unchecked_wish: bool,
}

impl Stake {
    pub const fn is_high(self) -> bool {
        self.unseen_content || self.unchecked_wish || self.files > 20
    }
}

/// True if the mind has used more than its share of this task, so that everything that can be left out stops (7.2).
/// `written` = tokens of pages and notes, which are part of the calls that did the work.
pub fn over_own_share(rows: &[Row], written: u64, t: &Tuning) -> bool {
    let own: f64 = rows.iter().filter(|r| !matches!(r.what, What::Work | What::Helper)).map(|r| weight(&r.used)).sum();
    let all: f64 = rows.iter().map(|r| weight(&r.used)).sum();
    all > 0.0 && (own + weight_of_written(rows, written)) / all > f64::from(t.own_share)
}

/// What pages and notes cost inside the working calls: written into the cache once, then read again with every
/// later call of their conversation. An estimate, because no service tells the parts of a call.
fn weight_of_written(rows: &[Row], written: u64) -> f64 {
    let work: Vec<u64> = rows.iter().filter(|r| r.what == What::Work).map(|r| r.thread).collect();
    let mut threads = work.clone();
    threads.sort_unstable();
    threads.dedup();
    let calls = work.len() as f64 / threads.len().max(1) as f64;
    written as f64 * (1.25 + 0.1 * (calls - 1.0).max(0.0) / 2.0)
}

/// Tokens at full price. Cached reading counts a tenth, writing the cache a quarter more, output five times:
/// the price list of Haiku and Luna. Only for comparing, the real cost comes from the door.
pub fn weight(u: &Usage) -> f64 {
    u.input as f64 + 0.1 * u.cache_read as f64 + 1.25 * u.cache_write as f64 + 5.0 * u.output as f64
}

#[cfg(test)]
mod tests;
