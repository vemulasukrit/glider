//! What somebody is looking for: a name, a kind, a time, a size. Read from words the way
//! people and small models write them.

use super::entry::Entry;
use super::names::{Kind, fits, fold, has_star};
use crate::ask::Ask;
use crate::win::{date_of, day_number, local, now};

#[derive(Clone, Debug, Default)]
pub struct Wish {
    /// All of these have to be in the name, in small letters without accents.
    words: Vec<String>,
    /// Or the name has to fit this, like `IMG_*.jpg`.
    pub pattern: Option<String>,
    kind: Kind,
    /// First and last day, counted from 1970.
    days: Option<(i64, i64)>,
    /// Smallest and largest size in bytes.
    sizes: Option<(u64, u64)>,
}

impl Wish {
    pub fn read(ask: &Ask) -> Result<Wish, String> {
        let mut wish = Wish { kind: Kind::read(&ask.text(&["type", "kind", "types", "ext", "extension", "filetype"]).unwrap_or_default()), ..Wish::default() };
        if let Some(name) = ask.word(&["name", "names", "query", "pattern", "filename", "file", "files", "glob", "keyword", "keywords"]) {
            wish.look_for(&name);
        }
        let today = day_of(&now());
        if let Some(words) = ask.word(&["changed", "modified", "when", "date", "days", "since", "newer", "after"]) {
            wish.days = Some(days_meant(&words, today).ok_or_else(|| format!("\"{words}\" is not a time. Write it like today, 7 days, 2026-03 or 2026-03-01 to 2026-03-31."))?);
        }
        if let Some(words) = ask.word(&["size", "minsize", "larger", "bigger"]) {
            wish.sizes = Some(sizes_meant(&words).ok_or_else(|| format!("\"{words}\" is not a size. Write it like 5 MB, or <1 MB."))?);
        }
        let megabytes = |names: &[&str]| ask.number(names).map(|n| (n.max(0.0) * 1_048_576.0) as u64);
        if let Some(least) = megabytes(&["minmb"]) {
            wish.sizes = Some((least, u64::MAX));
        }
        if let Some(most) = megabytes(&["maxmb"]) {
            wish.sizes = Some((wish.sizes.map_or(0, |(least, _)| least), most));
        }
        Ok(wish)
    }

    pub fn has_name(&self) -> bool {
        !self.words.is_empty() || self.pattern.is_some()
    }

    pub fn look_for(&mut self, name: &str) {
        if has_star(name) {
            self.pattern = Some(name.to_string());
            return;
        }
        // "report.pdf" and "report pdf" both mean a pdf that is called report.
        let folded = fold(name);
        self.words = folded.split([' ', '-', '.', ',']).filter(|w| !w.is_empty()).map(str::to_string).collect();
    }

    /// True if nothing at all is asked for.
    pub fn is_empty(&self) -> bool {
        self.words.is_empty() && self.pattern.is_none() && self.kind == Kind::Any && self.days.is_none() && self.sizes.is_none()
    }

    pub fn wants_words(&self) -> bool {
        !self.words.is_empty()
    }

    /// How well a file fits: 0 is not at all, more is better. `below` is the part of the
    /// path under the folder that is searched, so that "goa photos" finds `Photos\Goa\1.jpg`.
    pub fn fit(&self, entry: &Entry, below: &str) -> u32 {
        if !self.kind.allows(&entry.path, entry.is_folder) {
            return 0;
        }
        if self.pattern.as_ref().is_some_and(|p| fits(p, &entry.name()).is_none()) {
            return 0;
        }
        if let Some((least, most)) = self.sizes
            && (entry.is_folder || entry.size < least || entry.size > most)
        {
            return 0;
        }
        let score = self.fit_name(entry, below);
        if score > 0
            && let Some((first, last)) = self.days
        {
            let day = local(entry.changed).map(|t| day_of(&t));
            return if day.is_some_and(|day| (first..=last).contains(&day)) { score } else { 0 };
        }
        score
    }

    fn fit_name(&self, entry: &Entry, below: &str) -> u32 {
        if self.words.is_empty() {
            return 1;
        }
        let name = fold(&entry.name());
        let in_name = self.words.iter().filter(|w| name.contains(w.as_str())).count();
        if in_name == 0 {
            return 0;
        }
        if in_name < self.words.len() {
            let path = fold(below);
            return u32::from(self.words.iter().all(|w| path.contains(w.as_str())));
        }
        let parts: Vec<&str> = name.split([' ', '-', '.', ',', '(', ')']).filter(|p| !p.is_empty()).collect();
        let whole = self.words.iter().all(|w| parts.contains(&w.as_str()));
        match (whole, parts.len() <= self.words.len() + 1) {
            // The name holds these words, and at most an ending besides.
            (true, true) => 4,
            (true, false) => 3,
            _ => 2,
        }
    }
}

fn day_of(time: &windows::Win32::Foundation::SYSTEMTIME) -> i64 {
    day_number(time.wYear.into(), time.wMonth.into(), time.wDay.into())
}

/// Reads "today", "7 days", "last week", "2026-03", "2026-03-01 to 2026-03-31",
/// "before 2025". Gives the first and the last day.
fn days_meant(words: &str, today: i64) -> Option<(i64, i64)> {
    const EVER: (i64, i64) = (i64::MIN, i64::MAX);
    let words = words.trim().to_lowercase();
    if let Some((from, to)) = words.split_once(" to ").or_else(|| words.split_once("..")).or_else(|| words.split_once(" - ")) {
        return Some((days_meant(from, today)?.0, days_meant(to, today)?.1));
    }
    for start in ["since ", "after ", "from ", ">", "newer than "] {
        if let Some(rest) = words.strip_prefix(start) {
            return Some((days_meant(rest, today)?.0, EVER.1));
        }
    }
    for start in ["before ", "<", "older than "] {
        if let Some(rest) = words.strip_prefix(start) {
            return Some((EVER.0, days_meant(rest, today)?.0.checked_sub(1)?));
        }
    }
    for start in ["until ", "up to "] {
        if let Some(rest) = words.strip_prefix(start) {
            return Some((EVER.0, days_meant(rest, today)?.1));
        }
    }
    if let Some(days) = calendar_days(&words, today) {
        return Some(days);
    }
    let words = ["in the last ", "within ", "the last ", "last ", "past ", "this "].iter().find_map(|s| words.strip_prefix(s)).unwrap_or(&words).trim();
    // Before counting days, or 2025 would be two thousand of them.
    let first = words.split(' ').next()?;
    if (first == words || first.contains('-'))
        && let Some(days) = date_meant(first)
    {
        return Some(days);
    }
    let (count, unit) = match words.split_once(' ') {
        Some((count, unit)) => (count.parse::<f64>().ok(), unit),
        None => (words.parse().ok(), words.trim_start_matches(|c: char| c.is_ascii_digit())),
    };
    let glued = words.strip_suffix(unit).and_then(|n| n.parse().ok());
    let count = count.or(glued).unwrap_or(1.0);
    let since = |days: f64| Some((today - (days.ceil() as i64).clamp(1, 400_000) + 1, today));
    match unit.trim_end_matches(" ago").trim_end_matches('s') {
        "today" | "now" | "hour" | "h" | "minute" => since(1.0),
        "yesterday" => Some((today - 1, today - 1)),
        "" | "day" | "d" => since(count),
        "week" | "w" => since(count * 7.0),
        "month" => since(count * 31.0),
        "year" | "y" => since(count * 366.0),
        _ => month_meant(words, today),
    }
}

/// In December, "last month" is November and not the last 31 days.
fn calendar_days(words: &str, today: i64) -> Option<(i64, i64)> {
    let (year, month, _) = date_of(today);
    // 1970 began on a Thursday.
    let monday = today - (today + 3).rem_euclid(7);
    let month_before = if month == 1 { day_number(year - 1, 12, 1) } else { day_number(year, month - 1, 1) };
    Some(match words {
        "this week" => (monday, today),
        // Not everybody's week begins on a Monday, so this takes a little more.
        "last week" => (monday - 7, today),
        "this month" => (day_number(year, month, 1), today),
        "last month" => (month_before, day_number(year, month, 1) - 1),
        "this year" => (day_number(year, 1, 1), today),
        "last year" => (day_number(year - 1, 1, 1), day_number(year, 1, 1) - 1),
        _ => return None,
    })
}

/// "March", "March 2026" or "14 Mar 2026". Without a year it is the latest one.
fn month_meant(words: &str, today: i64) -> Option<(i64, i64)> {
    const MONTHS: [&str; 12] =
        ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];
    let (mut year, mut month, mut day) = (None, None, String::new());
    for part in words.split(|c: char| !c.is_alphanumeric()).filter(|p| !p.is_empty()) {
        // "14th" is a number too.
        match part.trim_end_matches(char::is_alphabetic).parse::<i64>() {
            Ok(number) if number > 31 => year = Some(number),
            Ok(number) if day.is_empty() => day = format!("-{number}"),
            Ok(_) => return None,
            Err(_) => month = Some(MONTHS.iter().position(|name| part.len() >= 3 && name.starts_with(part))? as i64 + 1),
        }
    }
    let (month, (this_year, this_month, _)) = (month?, date_of(today));
    let year = year.unwrap_or(if month <= this_month { this_year } else { this_year - 1 });
    date_meant(&format!("{year}-{month}{day}"))
}

/// "2026", "2026-03" or "2026-03-14", as the first and last day of it.
fn date_meant(words: &str) -> Option<(i64, i64)> {
    let day = words.split('t').next()?;
    let mut parts = day.split(['-', '/', '.']).map(|p| p.parse::<i64>().ok());
    let year = parts.next()?.filter(|y| (1900..=2200).contains(y))?;
    let month = parts.next().map_or(Some(None), |m| m.filter(|m| (1..=12).contains(m)).map(Some))?;
    let day = parts.next().map_or(Some(None), |d| d.filter(|d| (1..=31).contains(d)).map(Some))?;
    match (month, day) {
        (None, _) => Some((day_number(year, 1, 1), day_number(year, 12, 31))),
        (Some(month), None) => {
            let next = if month == 12 { day_number(year + 1, 1, 1) } else { day_number(year, month + 1, 1) };
            Some((day_number(year, month, 1), next - 1))
        }
        (Some(month), Some(day)) => {
            let number = day_number(year, month, day);
            (date_of(number) == (year, month, day)).then_some((number, number))
        }
    }
}

/// Reads "5 MB" as at least that much, "<1 GB" as at most, "1 MB to 5 MB" as both.
fn sizes_meant(words: &str) -> Option<(u64, u64)> {
    let words = words.trim().to_lowercase().replace(',', "");
    if let Some((from, to)) = words.split_once(" to ").or_else(|| words.split_once('-')) {
        return Some((bytes_meant(from)?, bytes_meant(to)?));
    }
    for start in ["<", "under ", "below ", "less than ", "smaller than ", "at most "] {
        if let Some(rest) = words.strip_prefix(start) {
            return Some((0, bytes_meant(rest.trim_start_matches('='))?));
        }
    }
    let rest = [">", "over ", "above ", "more than ", "bigger than ", "larger than ", "at least "].iter().find_map(|s| words.strip_prefix(s));
    Some((bytes_meant(rest.unwrap_or(&words).trim_start_matches('='))?, u64::MAX))
}

fn bytes_meant(words: &str) -> Option<u64> {
    let words = words.trim();
    let unit_at = words.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(words.len());
    let number: f64 = words[..unit_at].trim().parse().ok()?;
    let unit: f64 = match words[unit_at..].trim() {
        "b" | "byte" | "bytes" => 1.0,
        "k" | "kb" | "kib" => 1024.0,
        // A plain number is most likely meant in megabytes.
        "" | "m" | "mb" | "mib" => 1_048_576.0,
        "g" | "gb" | "gib" => 1_073_741_824.0,
        "t" | "tb" | "tib" => 1_099_511_627_776.0,
        _ => return None,
    };
    (number >= 0.0).then_some((number * unit) as u64)
}

/// The order in which files are shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Order {
    #[default]
    Newest,
    Oldest,
    Biggest,
    Name,
}

impl Order {
    pub fn read(ask: &Ask) -> Option<Order> {
        let words = ask.word(&["sort", "order", "sortby", "orderby"])?.to_lowercase();
        let has = |list: &[&str]| list.iter().any(|w| words.contains(w));
        Some(if has(&["old", "asc"]) && !has(&["name"]) {
            Order::Oldest
        } else if has(&["size", "big", "large"]) {
            Order::Biggest
        } else if has(&["name", "alpha", "abc", "a-z"]) {
            Order::Name
        } else {
            Order::Newest
        })
    }

    pub fn words(self) -> &'static str {
        match self {
            Order::Newest => "Newest first",
            Order::Oldest => "Oldest first",
            Order::Biggest => "Biggest first",
            Order::Name => "In the order of the names",
        }
    }

    pub fn sort(self, entries: &mut [Entry]) {
        match self {
            Order::Newest => entries.sort_by_key(|e| std::cmp::Reverse(e.changed)),
            Order::Oldest => entries.sort_by_key(|e| e.changed),
            Order::Biggest => entries.sort_by_key(|e| std::cmp::Reverse(e.size)),
            Order::Name => entries.sort_by_cached_key(|e| natural(&fold(&e.name()))),
        }
    }
}

/// Puts "page 2" before "page 10", as Explorer does.
fn natural(name: &str) -> String {
    let mut out = String::new();
    let mut digits = String::new();
    for c in name.chars().chain(['\0']) {
        if c.is_ascii_digit() {
            digits.push(c);
            continue;
        }
        if !digits.is_empty() {
            out.push_str(&format!("{digits:0>12}"));
            digits.clear();
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_understood() {
        let today = day_number(2026, 12, 24);
        let day = |y, m, d| day_number(y, m, d);
        for (words, wanted) in [
            ("today", Some((today, today))),
            ("1", Some((today, today))),
            ("7", Some((today - 6, today))),
            ("7 days", Some((today - 6, today))),
            ("7d", Some((today - 6, today))),
            ("last 7 days", Some((today - 6, today))),
            ("yesterday", Some((today - 1, today - 1))),
            ("past week", Some((today - 6, today))),
            ("this week", Some((day(2026, 12, 21), today))),
            ("Last week", Some((day(2026, 12, 14), today))),
            ("this month", Some((day(2026, 12, 1), today))),
            ("last month", Some((day(2026, 11, 1), day(2026, 11, 30)))),
            ("last year", Some((day(2025, 1, 1), day(2025, 12, 31)))),
            ("last 2 months", Some((today - 61, today))),
            ("March", Some((day(2026, 3, 1), day(2026, 3, 31)))),
            ("sept 2025", Some((day(2025, 9, 1), day(2025, 9, 30)))),
            ("14 March 2026", Some((day(2026, 3, 14), day(2026, 3, 14)))),
            ("Mar 14th, 2026", Some((day(2026, 3, 14), day(2026, 3, 14)))),
            ("since March", Some((day(2026, 3, 1), i64::MAX))),
            ("Feb 30", None),
            ("1-5 March", None),
            ("last decade", None),
            ("14/03/2026", None),
            ("2 weeks", Some((today - 13, today))),
            ("month", Some((today - 30, today))),
            ("2026", Some((day(2026, 1, 1), day(2026, 12, 31)))),
            ("2026-03", Some((day(2026, 3, 1), day(2026, 3, 31)))),
            ("2026-12", Some((day(2026, 12, 1), day(2026, 12, 31)))),
            ("2026-03-14", Some((day(2026, 3, 14), day(2026, 3, 14)))),
            ("2026-03-01 to 2026-03-31", Some((day(2026, 3, 1), day(2026, 3, 31)))),
            ("2026-03-01..2026-04", Some((day(2026, 3, 1), day(2026, 4, 30)))),
            ("since 2026-03-01", Some((day(2026, 3, 1), i64::MAX))),
            ("before 2025", Some((i64::MIN, day(2024, 12, 31)))),
            ("until 2025", Some((i64::MIN, day(2025, 12, 31)))),
            ("older than 30 days", Some((i64::MIN, today - 30))),
            ("2026-13", None),
            ("2026-02-30", None),
            ("sometime", None),
        ] {
            assert_eq!(days_meant(words, today), wanted, "{words}");
        }
    }

    #[test]
    fn the_calendar_turns_over() {
        let today = day_number(2027, 1, 3);
        assert_eq!(days_meant("last month", today), Some((day_number(2026, 12, 1), day_number(2026, 12, 31))));
        assert_eq!(days_meant("december", today), Some((day_number(2026, 12, 1), day_number(2026, 12, 31))));
        assert_eq!(days_meant("this week", today), Some((day_number(2026, 12, 28), today)));
    }

    #[test]
    fn sizes_are_understood() {
        const MB: u64 = 1 << 20;
        for (words, wanted) in [
            ("5 MB", Some((5 * MB, u64::MAX))),
            ("5mb", Some((5 * MB, u64::MAX))),
            (">5", Some((5 * MB, u64::MAX))),
            ("<1 GB", Some((0, 1024 * MB))),
            ("at least 1.5 gb", Some((1536 * MB, u64::MAX))),
            ("1 MB to 5 MB", Some((MB, 5 * MB))),
            ("big", None),
        ] {
            assert_eq!(sizes_meant(words), wanted, "{words}");
        }
    }

    #[test]
    fn numbers_in_names_are_counted() {
        let mut names = ["page 10", "page 2", "page 1"];
        names.sort_by_key(|n| natural(n));
        assert_eq!(names, ["page 1", "page 2", "page 10"]);
    }
}
