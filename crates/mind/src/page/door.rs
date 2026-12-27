//! Long results are cut before they enter the conversation, so nothing has to be changed later (MIND.md 3.2).
//! And whether a noted value really stands in the result it was taken from (3.4).

use std::collections::{BTreeSet, HashSet};

use crate::tuning::Tuning;

/// Shorter lines are never cut in the middle.
const LINE: usize = 600;
/// A marker like `[41 to 910 left out]` and its line break.
const GAP: usize = 30;

/// What the model gets of a long result, and whether something was left out. The whole text goes to `out`.
/// `words` = rare words and numbers of the request and the part: their lines stay. `name` = what `Log::keep`
/// gave, or empty.
pub fn cut(text: &str, words: &[String], name: &str, t: &Tuning) -> (String, bool) {
    let most = t.result as usize * 4;
    let length = text.chars().count();
    if length <= most {
        return (text.to_string(), false);
    }
    let lines: Vec<&str> = text.lines().collect();
    let words: Vec<String> = words.iter().map(|w| w.trim().to_lowercase()).filter(|w| w.chars().count() > 1).collect();
    let mut out = Choice::new(&lines, &words, most.saturating_sub(GAP * 6));
    out.important(&words);
    out.start_and_end();
    let mut end = format!("cut: {length} letters in {} lines, only a part is shown.", lines.len());
    if !name.is_empty() {
        end += &format!(" use recall {{\"open\":\"{name}\",\"find\":\"word\"}}");
    }
    (format!("{}{end}", out.text()), true)
}

struct Choice<'a> {
    lines: &'a [&'a str],
    words: &'a [String],
    /// Letters that are still free.
    room: usize,
    /// A line longer than this is cut in its middle.
    longest: usize,
    chosen: BTreeSet<usize>,
}

impl<'a> Choice<'a> {
    fn new(lines: &'a [&'a str], words: &'a [String], room: usize) -> Choice<'a> {
        // One giant line may use everything, many lines have to share.
        let longest = (room.saturating_sub(GAP + 6) / lines.len().clamp(1, 10)).max(LINE);
        Choice { lines, words, room, longest, chosen: BTreeSet::new() }
    }

    /// Letters of a line with its line break, and room for the marker of a gap beside it.
    fn price(&self, n: usize) -> usize {
        let is_alone = !self.chosen.contains(&(n + 1)) && (n == 0 || !self.chosen.contains(&(n - 1)));
        self.lines[n].chars().count().min(self.longest + 5) + 1 + if is_alone { GAP } else { 0 }
    }

    /// False = it does not fit any more. `keep` = letters that have to stay free.
    fn take(&mut self, n: usize, keep: usize) -> bool {
        if self.chosen.contains(&n) {
            return true;
        }
        let price = self.price(n);
        if price + keep > self.room {
            return false;
        }
        self.room -= price;
        self.chosen.insert(n);
        true
    }

    /// Up to half of the room: errors with two lines around them, then lines with a word of the request.
    fn important(&mut self, words: &[String]) {
        let keep = self.room / 2;
        let errors = different(self.lines, &|line| is_error(line));
        for n in from_both_ends(&errors) {
            self.take(n, keep);
        }
        // What stands around an error explains it, but no error may be lost for it.
        for n in from_both_ends(&errors) {
            for near in n.saturating_sub(2)..=(n + 2).min(self.lines.len() - 1) {
                self.take(near, keep);
            }
        }
        let named = different(self.lines, &|line| words.iter().any(|w| line.contains(w.as_str())));
        for n in from_both_ends(&named) {
            self.take(n, keep);
        }
    }

    /// The rest: six parts from the start, four from the end.
    fn start_and_end(&mut self) {
        let keep = self.room * 4 / 10;
        for n in 0..self.lines.len() {
            if !self.take(n, keep) {
                break;
            }
        }
        for n in (0..self.lines.len()).rev() {
            if !self.take(n, 0) {
                break;
            }
        }
    }

    fn text(&self) -> String {
        let mut out = String::new();
        let mut next = 0;
        for n in &self.chosen {
            if *n > next {
                out += &gap(next + 1, *n);
            }
            out += &self.shown(self.lines[*n]);
            out.push('\n');
            next = n + 1;
        }
        if next < self.lines.len() {
            out += &gap(next + 1, self.lines.len());
        }
        out
    }

    /// A line that is too long loses its middle, or what is far from a wanted word or an error.
    fn shown(&self, line: &str) -> String {
        let letters: Vec<char> = line.chars().collect();
        if letters.len() <= self.longest {
            return line.to_string();
        }
        let piece = |from: usize, to: usize| letters[from..to].iter().collect::<String>();
        let small: Vec<char> = letters.iter().map(|c| c.to_lowercase().next().unwrap_or(*c)).collect();
        let place = |word: &str| {
            let word: Vec<char> = word.chars().collect();
            small.windows(word.len().max(1)).position(|w| w == word)
        };
        let found = self.words.iter().find_map(|w| place(w)).or_else(|| ERRORS.iter().find_map(|w| place(w)));
        let (start, end) = (self.longest * 6 / 10, letters.len() - self.longest * 4 / 10);
        match found.filter(|at| (start..end).contains(at)) {
            Some(at) => {
                // A third from the start, the rest around the word.
                let head = self.longest / 3;
                let from = at.saturating_sub(self.longest / 4).max(head);
                let to = (from + self.longest - head).min(letters.len());
                format!("{} … {}{}", piece(0, head), piece(from, to), if to < letters.len() { "…" } else { "" })
            }
            None => format!("{} … {}", piece(0, start), piece(end, letters.len())),
        }
    }
}

/// Lines are counted from 1, as `recall` does.
fn gap(from: usize, to: usize) -> String {
    if from == to { format!("[{from} left out]\n") } else { format!("[{from} to {to} left out]\n") }
}

/// Words that a line with an error holds.
const ERRORS: [&str; 20] = [
    "error", "fail", "exception", "fatal", "denied", "refused", "not found", "cannot", "can't", "could not", "couldn't", "unable to", "traceback", "panic", "invalid",
    "not recognized", "no such", "timed out", "missing", "fehler",
];

fn is_error(line: &str) -> bool {
    // "0 errors" is good news.
    let good = ["0 error", "no error", "0 fail", "no fail", "without error", "errors: 0", "failed: 0", "failures: 0"].iter().any(|w| line.contains(w));
    !good && ERRORS.iter().any(|w| line.contains(w))
}

/// Lines that fit, in their order. The same line with other numbers in it counts once, so that a thousand
/// equal warnings do not push out the one that matters. `fits` gets small letters.
fn different(lines: &[&str], fits: &dyn Fn(&str) -> bool) -> Vec<usize> {
    let mut seen = HashSet::new();
    let fitting = lines.iter().enumerate().filter(|(_, line)| fits(&line.to_lowercase()));
    fitting.filter(|(_, line)| seen.insert(without_numbers(line))).map(|(n, _)| n).collect()
}

fn without_numbers(line: &str) -> String {
    line.chars().filter(|c| !c.is_ascii_digit()).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// First, last, second, last but one: the first error is often the reason, and the last one the result.
fn from_both_ends(all: &[usize]) -> Vec<usize> {
    let half = all.len().div_ceil(2);
    let mut out = Vec::with_capacity(all.len());
    for n in 0..half {
        out.push(all[n]);
        let back = all.len() - 1 - n;
        if back != n {
            out.push(all[back]);
        }
    }
    out
}

// ---------------------------------------------------------------- is the value really there?

/// Whether a noted value really stands in the result it was taken from (3.4). `1249` stands in `1,249.00`,
/// and `24 Dec 2026` in `2026-12-24`, but `1249` does not stand in `11249`.
pub fn stands_in(value: &str, result: &str) -> bool {
    let (value, result) = (smooth(value), smooth(result));
    if value.is_empty() {
        return false;
    }
    if stands_alone(&value, &result) {
        return true;
    }
    let wanted_dates = dates(&value);
    if !wanted_dates.is_empty() {
        let there = dates(&result);
        return wanted_dates.iter().any(|date| there.contains(date));
    }
    let wanted = numbers(&value);
    if wanted.is_empty() {
        return false;
    }
    let there: HashSet<String> = numbers(&result).into_iter().flatten().collect();
    // Every number, and every word that is no unit and no money.
    let words = value.split(|c: char| !c.is_alphabetic()).filter(|w| w.chars().count() > 3 && !matches!(*w, "euro" | "euros" | "rupees" | "dollars" | "pounds"));
    wanted.iter().all(|forms| forms.iter().any(|form| there.contains(form))) && words.into_iter().all(|word| result.contains(word))
}

/// Small letters, single spaces, plain marks.
fn smooth(text: &str) -> String {
    let plain = |c: char| match c {
        '“' | '”' => '"',
        '’' => '\'',
        '−' | '–' => '-',
        '\u{a0}' | '\u{202f}' | '\u{2009}' => ' ',
        c => c,
    };
    text.chars().map(plain).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// Not in the middle of a longer word or number.
fn stands_alone(value: &str, result: &str) -> bool {
    let first = value.chars().next().is_some_and(char::is_alphanumeric);
    let last = value.chars().next_back().is_some_and(char::is_alphanumeric);
    let digit_first = value.chars().next().is_some_and(|c| c.is_ascii_digit());
    let digit_last = value.chars().next_back().is_some_and(|c| c.is_ascii_digit());
    result.match_indices(value).any(|(at, _)| {
        let mut before = result[..at].chars().rev();
        let mut after = result[at + value.len()..].chars();
        let (b, a) = (before.next(), after.next());
        // "249" does not stand in "1,249", and "12" not in "12.5".
        let joined = |mark: Option<char>, next: Option<char>| matches!(mark, Some('.' | ',')) && next.is_some_and(|c| c.is_ascii_digit());
        let free_before = !(first && b.is_some_and(char::is_alphanumeric)) && !(digit_first && joined(b, before.next()));
        let free_after = !(last && a.is_some_and(char::is_alphanumeric)) && !(digit_last && joined(a, after.next()));
        free_before && free_after
    })
}

/// Every number of a text, each in the forms it may mean: `1.249` is one and a quarter, or 1249 in Germany.
fn numbers(text: &str) -> Vec<Vec<String>> {
    let letters: Vec<char> = text.chars().collect();
    let digit = |n: usize| letters.get(n).is_some_and(char::is_ascii_digit);
    let mut out = Vec::new();
    let mut at = 0;
    while at < letters.len() {
        if !digit(at) {
            at += 1;
            continue;
        }
        let start = at;
        // A mark or a space may stand between digits: 1,249.50 and 1 249,50.
        while digit(at) || (letters.get(at).is_some_and(|c| matches!(c, '.' | ',' | '\'')) && digit(at + 1)) || is_group_space(&letters, at) {
            at += 1;
        }
        out.push(forms(&letters[start..at]));
    }
    out
}

/// A space in front of exactly three digits, behind one to three digits.
fn is_group_space(letters: &[char], at: usize) -> bool {
    let digit = |n: usize| letters.get(n).is_some_and(char::is_ascii_digit);
    let before = letters[..at].iter().rev().take_while(|c| c.is_ascii_digit()).count();
    letters.get(at) == Some(&' ') && (1..=3).contains(&before) && digit(at + 1) && digit(at + 2) && digit(at + 3) && !digit(at + 4)
}

fn forms(number: &[char]) -> Vec<String> {
    let marks: Vec<usize> = number.iter().enumerate().filter(|(_, c)| !c.is_ascii_digit()).map(|(n, _)| n).collect();
    let digits = |part: &[char]| part.iter().filter(|c| c.is_ascii_digit()).collect::<String>();
    let whole = |text: String| {
        let short = text.trim_start_matches('0').to_string();
        if short.is_empty() { "0".to_string() } else { short }
    };
    let Some(last) = marks.last() else { return vec![whole(digits(number))] };
    let behind = number.len() - last - 1;
    let same_mark_twice = marks.len() > 1 && number[marks[0]] == number[*last];
    let mut out = Vec::new();
    // Three digits behind the mark can be thousands.
    if behind == 3 || same_mark_twice {
        out.push(whole(digits(number)));
    }
    if !same_mark_twice && matches!(number[*last], '.' | ',') {
        let end = digits(&number[last + 1..]);
        let end = end.trim_end_matches('0');
        let start = whole(digits(&number[..*last]));
        out.push(if end.is_empty() { start } else { format!("{start}.{end}") });
    }
    out
}

const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];

/// Dates as (year, month, day). `3/4/2026` gives both readings.
fn dates(text: &str) -> HashSet<(u32, u32, u32)> {
    let words: Vec<&str> = text.split(|c: char| c.is_whitespace() || c == ',' || c == '(' || c == ')').filter(|w| !w.is_empty()).collect();
    let mut out = HashSet::new();
    let mut add = |y: u32, m: u32, d: u32| {
        if (1..=12).contains(&m) && (1..=31).contains(&d) && (1900..2200).contains(&y) {
            out.insert((y, m, d));
        }
    };
    let day = |w: &str| w.trim_end_matches(['.', 't', 'h', 's', 'n', 'd', 'r']).parse::<u32>().ok();
    let month = |w: &str| MONTHS.iter().position(|m| w.chars().all(|c| c.is_alphabetic() || c == '.') && w.starts_with(m)).map(|n| n as u32 + 1);
    for word in &words {
        // The time of a stamp stands behind a T.
        let word = word.split('t').next().unwrap_or(word).trim_end_matches('.');
        let parts: Vec<Option<u32>> = word.split(['-', '/', '.']).map(|p| p.parse().ok()).collect();
        if let [Some(a), Some(b), Some(c)] = parts[..] {
            add(a, b, c);
            add(c, b, a);
            add(c, a, b);
        }
    }
    for w in words.windows(3) {
        let year = w[2].trim_end_matches(['.', ';', ':']).parse::<u32>().ok();
        if let (Some(d), Some(m), Some(y)) = (day(w[0]), month(w[1]), year) {
            add(y, m, d);
        }
        if let (Some(m), Some(d), Some(y)) = (month(w[0]), day(w[1]), year) {
            add(y, m, d);
        }
    }
    out
}
