//! Date and time fields of web pages. Each one is a row of small number fields in the
//! order of the user's country, so a date typed into it as a whole would end up as
//! nonsense. The model sees one field and writes "2026-12-24", and here every number
//! finds its place.

use glider_core::{How, Kind, Outcome, Stop};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_BACK, VK_UP};

use crate::DeskHands;
use crate::act::Tried;
use crate::aim::{Aim, Control, LOOK, control_from};
use crate::messages::{self, page_around};
use crate::node::{Node, inside};
use crate::patterns::Over;
use crate::win::Handle;
use crate::words::plain;

/// What one of the small fields holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Year,
    Month,
    Day,
    /// With the highest hour it takes, which tells how it counts them.
    Hour(u32),
    Minute,
    Second,
    Thousandth,
    /// Before or after noon.
    Half,
}

/// A date, a time of day, or both.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Moment {
    /// Year, month and day. A whole month has no day.
    date: Option<(u32, u32, Option<u32>)>,
    /// Hours from 0 to 23, minutes and seconds.
    time: Option<(u32, u32, u32)>,
}

/// "date", "month", "time" or "date and time". `None` if a field is none of these.
pub fn sort_of(nodes: &[Node], field: usize) -> Option<&'static str> {
    Some(sort(&kinds(&parts_in(nodes, field)?)).0)
}

/// What a date or time field says as a whole, the way it can be typed as well.
/// `None` while it is not filled in.
pub fn written_in(nodes: &[Node], field: usize) -> Option<String> {
    let parts = parts_in(nodes, field)?;
    let amount = |wanted: fn(&Part) -> bool| {
        let (at, _) = parts.iter().find(|(_, part)| wanted(part))?;
        nodes[*at].amount.map(|a| a as u32)
    };
    let (year, month, day) = (amount(|p| *p == Part::Year), amount(|p| *p == Part::Month), amount(|p| *p == Part::Day));
    let has_day = parts.iter().any(|(_, p)| *p == Part::Day);
    let date = match (year, month, day) {
        (Some(y), Some(m), Some(d)) => Some(format!("{y:04}-{m:02}-{d:02}")),
        (Some(y), Some(m), None) if !has_day => Some(format!("{y:04}-{m:02}")),
        _ => None,
    };
    let hour = amount(|p| matches!(p, Part::Hour(_))).map(|h| match amount(|p| *p == Part::Half) {
        Some(half) => h % 12 + if half == 2 { 12 } else { 0 },
        None => h % 24,
    });
    let time = match (hour, amount(|p| *p == Part::Minute)) {
        // Empty fields that start at zero say the same as midnight.
        (Some(0), Some(0)) => None,
        (Some(h), Some(m)) => Some(format!("{h:02}:{m:02}")),
        _ => None,
    };
    let said: Vec<String> = date.into_iter().chain(time).collect();
    (!said.is_empty()).then(|| said.join(" "))
}

fn kinds(parts: &[(usize, Part)]) -> Vec<Part> {
    parts.iter().map(|&(_, part)| part).collect()
}

/// The small fields of a date or time field in their order. `None` if this is something
/// else, or counts in something unknown here, such as weeks.
fn parts_in(nodes: &[Node], field: usize) -> Option<Vec<(usize, Part)>> {
    if !nodes[field].in_parts {
        return None;
    }
    let small = || inside(nodes, field).filter(|&i| nodes[i].kind == Kind::Spinner);
    let has_year = small().any(|i| nodes[i].most.is_some_and(|most| most > 366.0));
    let mut parts: Vec<(usize, Part)> = Vec::new();
    for i in small() {
        let part = part_of(&nodes[i], has_year, &kinds(&parts))?;
        parts.push((i, part));
    }
    let has = |wanted: fn(&Part) -> bool| parts.iter().any(|(_, p)| wanted(p));
    let is_date = has(|p| *p == Part::Year) && has(|p| *p == Part::Month);
    let is_time = has(|p| matches!(p, Part::Hour(_))) && has(|p| *p == Part::Minute);
    (is_date || is_time).then_some(parts)
}

/// `before` are the parts in front of this one.
fn part_of(n: &Node, has_year: bool, before: &[Part]) -> Option<Part> {
    let most = n.most? as u32;
    let name = plain(&n.name);
    Some(match name.split(' ').next().unwrap_or_default() {
        "year" => Part::Year,
        "month" => Part::Month,
        "day" => Part::Day,
        "hours" => Part::Hour(most),
        "minutes" => Part::Minute,
        "seconds" => Part::Second,
        "milliseconds" => Part::Thousandth,
        "am" => Part::Half,
        // Browsers in other languages have other names, but count the same way.
        _ => match most {
            2 => Part::Half,
            // The last month is 12, and so is the last hour before noon. Dates come first.
            12 if has_year && !before.contains(&Part::Month) => Part::Month,
            11 | 12 | 23 | 24 => Part::Hour(most),
            28..=31 => Part::Day,
            59 if before.contains(&Part::Minute) => Part::Second,
            59 => Part::Minute,
            367..=998 | 1000.. => Part::Year,
            999 => Part::Thousandth,
            _ => return None,
        },
    })
}

/// What such a field is called, and how to write what it takes.
fn sort(parts: &[Part]) -> (&'static str, &'static str) {
    let (has_date, has_time) = (parts.contains(&Part::Year), parts.contains(&Part::Minute));
    match (has_date, has_time) {
        (true, true) => ("date and time", "2026-12-24 14:30"),
        (true, false) if !parts.contains(&Part::Day) => ("month", "2026-12"),
        (true, false) => ("date", "2026-12-24"),
        (false, _) => ("time", "14:30"),
    }
}

/// Understands "2026-12-24", "2026-12", "14:30", "2:30 pm", and a date with a time.
fn understand(text: &str) -> Option<Moment> {
    let text = text.trim().to_lowercase();
    let (rest, after_noon) = match (text.strip_suffix("am"), text.strip_suffix("pm")) {
        (Some(rest), _) => (rest, Some(false)),
        (_, Some(rest)) => (rest, Some(true)),
        _ => (&text[..], None),
    };
    let mut moment = Moment::default();
    for word in rest.split([' ', 't']).filter(|w| !w.is_empty()) {
        let numbers: Vec<u32> = word.split(['-', ':']).map(|n| n.parse().ok()).collect::<Option<_>>()?;
        match (&numbers[..], word.contains('-'), word.contains(':')) {
            (&[year, month, day], true, false) => moment.date = Some((year, month, Some(day))),
            (&[year, month], true, false) => moment.date = Some((year, month, None)),
            (&[hour, minute, second], false, true) => moment.time = Some((hour, minute, second)),
            (&[hour, minute], false, true) => moment.time = Some((hour, minute, 0)),
            _ => return None,
        }
    }
    if let Some(after_noon) = after_noon {
        let (hour, minute, second) = moment.time.filter(|t| (1..=12).contains(&t.0))?;
        moment.time = Some((hour % 12 + if after_noon { 12 } else { 0 }, minute, second));
    }
    let date_fits = moment.date.is_none_or(|(y, m, d)| y >= 1000 && (1..=12).contains(&m) && d.is_none_or(|d| (1..=31).contains(&d)));
    let time_fits = moment.time.is_none_or(|(h, m, s)| h < 24 && m < 60 && s < 60);
    (moment != Moment::default() && date_fits && time_fits).then_some(moment)
}

impl Moment {
    /// The number for each part, if it says something about all of them and no more.
    fn split_over(&self, parts: &[Part]) -> Option<Vec<u32>> {
        let has_halves = parts.contains(&Part::Half);
        let (has_date, has_time) = (parts.contains(&Part::Year), parts.contains(&Part::Minute));
        if self.date.is_some() != has_date || self.time.is_some() != has_time {
            return None;
        }
        let number = |part: &Part| match *part {
            Part::Year => self.date.map(|d| d.0),
            Part::Month => self.date.map(|d| d.1),
            Part::Day => self.date.and_then(|d| d.2),
            Part::Hour(most) => self.time.map(|(hour, ..)| match most {
                11 => hour % 12,
                24 if hour == 0 => 24,
                _ if has_halves => (hour + 11) % 12 + 1,
                _ => hour,
            }),
            Part::Minute => self.time.map(|t| t.1),
            Part::Second => self.time.map(|t| t.2),
            Part::Thousandth => Some(0),
            Part::Half => self.time.map(|(hour, ..)| if hour < 12 { 1 } else { 2 }),
        };
        parts.iter().map(number).collect()
    }
}

impl DeskHands {
    /// Fills in a date or time field, or empties it. `None` if this is no such field.
    pub(crate) fn fill_moment(&self, field: &Aim, control: &Control, text: &str, stop: &Stop) -> Tried<Option<Outcome>> {
        let page = page_around(field.top, control.node.area).filter(|_| control.node.in_parts);
        let Some(page) = page else { return Ok(None) };
        let element = control.element.clone();
        let Ok(snapshot) = self.ask_about(LOOK, stop, move |client| client.read_inside(&element))? else { return Ok(None) };
        let words = control.words();
        let Some(parts) = parts_in(&snapshot.nodes, 0) else {
            let is_split = snapshot.nodes.iter().any(|n| n.kind == Kind::Spinner);
            let several = || Outcome::failed(format!("{words} is made of several number fields; type into each of them by its own number"));
            return if is_split { Err(several()) } else { Ok(None) };
        };
        if text.trim().is_empty() {
            for &(at, _) in &parts {
                if !self.focus_in_page(&control_from(&snapshot, at), Over::Caret, stop)? || !messages::strike(page, VK_BACK.0) {
                    return Err(Outcome::failed(format!("{words} could not be emptied")));
                }
            }
            return Ok(Some(Outcome::done(format!("emptied {words}"), How::Message)));
        }
        let kinds = kinds(&parts);
        let numbers = understand(text).and_then(|moment| moment.split_over(&kinds));
        let (sort, example) = sort(&kinds);
        let numbers = numbers.ok_or_else(|| Outcome::failed(format!("{words} takes a {sort} written like {example}")))?;
        for (&(at, _), number) in parts.iter().zip(numbers) {
            let part = control_from(&snapshot, at);
            if !self.set_part(page, &part, number, stop)? {
                return Err(Outcome::failed(format!("{} did not take {number}, so {words} is not complete", part.words())));
            }
        }
        Ok(Some(Outcome::done(format!("set {words} to {}", text.trim()), How::Message)))
    }

    /// Types a number into one of the small fields. Those that show words, like "PM" or
    /// the name of a month, take no digits but go up one by one.
    fn set_part(&self, page: Handle, part: &Control, number: u32, stop: &Stop) -> Tried<bool> {
        const MOST_WORDS: u32 = 12;
        let wanted = f64::from(number);
        if !self.focus_in_page(part, Over::Caret, stop)? {
            return Ok(false);
        }
        let highest = part.node.most.unwrap_or_default() as u32;
        if highest > 2 {
            let digits: Vec<u16> = number.to_string().encode_utf16().collect();
            if messages::write(page, &digits) && self.becomes(part, stop, move |e| Ok(e.amount()? == wanted))? {
                return Ok(true);
            }
        }
        for _ in 0..highest.min(MOST_WORDS) {
            let element = part.element.clone();
            let before = self.ask_about(LOOK, stop, move |_| element.amount())?.unwrap_or_default();
            if before == wanted {
                return Ok(true);
            }
            if !messages::strike(page, VK_UP.0) || !self.becomes(part, stop, move |e| Ok(e.amount()? != before))? {
                return Ok(false);
            }
        }
        let element = part.element.clone();
        Ok(self.ask_about(LOOK, stop, move |_| element.amount())?.is_ok_and(|now| now == wanted))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A field with small ones in it, each with its name, highest number and content.
    fn field(parts: &[(&str, f64, Option<f64>)]) -> Vec<Node> {
        let whole = Node { kind: Kind::Edit, in_parts: true, end: parts.len() + 1, ..Node::default() };
        let small = parts.iter().enumerate().map(|(n, &(name, most, amount))| Node {
            kind: Kind::Spinner,
            name: name.into(),
            most: Some(most),
            amount,
            parent: Some(0),
            end: n + 2,
            ..Node::default()
        });
        std::iter::once(whole).chain(small).collect()
    }

    fn numbers(text: &str, nodes: &[Node]) -> Option<Vec<u32>> {
        understand(text)?.split_over(&kinds(&parts_in(nodes, 0)?))
    }

    #[test]
    fn every_number_finds_its_place_in_any_order() {
        let us = field(&[("Month Delivery", 12.0, None), ("Day Delivery", 31.0, None), ("Year Delivery", 275_760.0, None)]);
        assert_eq!(numbers("2026-12-24", &us), Some(vec![12, 24, 2026]));
        assert_eq!(sort_of(&us, 0), Some("date"));
        let german = field(&[("Tag", 31.0, None), ("Monat", 12.0, None), ("Jahr", 275_760.0, None), ("Stunden", 23.0, None), ("Minuten", 59.0, None)]);
        assert_eq!(numbers("2026-12-24T09:05", &german), Some(vec![24, 12, 2026, 9, 5]));
        assert_eq!(sort_of(&german, 0), Some("date and time"));
        assert_eq!(numbers("2026-12-24", &german), None, "the time is missing");
        let booking = field(&[("Hours", 6.0, None), ("Minutes", 59.0, None), ("AM/PM", 2.0, None)]);
        assert_eq!(sort_of(&booking, 0), Some("time"), "a page may allow only some of the hours");
    }

    #[test]
    fn hours_are_counted_the_way_the_field_counts_them() {
        let clock = field(&[("Hours", 12.0, None), ("Minutes", 59.0, None), ("AM/PM", 2.0, None)]);
        assert_eq!(numbers("19:05", &clock), Some(vec![7, 5, 2]));
        assert_eq!(numbers("0:30", &clock), Some(vec![12, 30, 1]));
        assert_eq!(numbers("12:30 pm", &clock), Some(vec![12, 30, 2]));
        assert_eq!(numbers("7:05PM", &clock), numbers("19:05", &clock));
        assert_eq!(numbers("12:00 am", &clock), Some(vec![12, 0, 1]));
        let long = field(&[("Hours", 23.0, None), ("Minutes", 59.0, None), ("Seconds", 59.0, None)]);
        assert_eq!(numbers("19:05", &long), Some(vec![19, 5, 0]));
    }

    #[test]
    fn a_filled_field_reads_the_way_it_can_be_typed() {
        let date = |d| field(&[("Day", 31.0, d), ("Month", 12.0, Some(3.0)), ("Year", 9999.0, Some(2026.0))]);
        assert_eq!(written_in(&date(Some(9.0)), 0).as_deref(), Some("2026-03-09"));
        assert_eq!(written_in(&date(None), 0), None, "the day is still missing");
        let evening = field(&[("Hours", 12.0, Some(7.0)), ("Minutes", 59.0, Some(5.0)), ("AM/PM", 2.0, Some(2.0))]);
        assert_eq!(written_in(&evening, 0).as_deref(), Some("19:05"));
        let month = field(&[("Month", 12.0, Some(3.0)), ("Year", 9999.0, Some(2026.0))]);
        assert_eq!((written_in(&month, 0).as_deref(), sort_of(&month, 0)), (Some("2026-03"), Some("month")));
    }

    #[test]
    fn only_what_is_clear_is_understood() {
        for wrong in ["24-12-2026", "2026-13-01", "12/24/2026", "tomorrow", "2026-12-24-1", "25:00", "14:30 pm", "2026-12-24 pm", "", "5"] {
            assert_eq!(understand(wrong), None, "{wrong}");
        }
        let week = field(&[("Week", 53.0, None), ("Year", 9999.0, None)]);
        assert_eq!(sort_of(&week, 0), None);
        assert_eq!(sort_of(&[Node::default()], 0), None, "any other field");
    }
}
