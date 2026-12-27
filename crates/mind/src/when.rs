//! Dates and times as text, both ways. Log lines, cards and usage files all use these.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::System::Time::SystemTimeToTzSpecificLocalTimeEx;

const DAY: i64 = 86_400;
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// A moment on a wall clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wall {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    pub ms: u32,
    /// Monday is 0.
    pub weekday: u32,
}

/// The user's own clock at this moment. `offset` is in minutes east of Greenwich, see [`offset`].
pub fn wall(t: SystemTime, offset: i32) -> Wall {
    let ms = millis(t) + i64::from(offset) * 60_000;
    let (seconds, ms) = (ms.div_euclid(1_000), ms.rem_euclid(1_000) as u32);
    let (days, rest) = (seconds.div_euclid(DAY), seconds.rem_euclid(DAY) as u32);
    let (year, month, day) = date_of(days);
    // 1 January 1970 was a Thursday.
    let weekday = (days + 3).rem_euclid(7) as u32;
    Wall { year, month, day, hour: rest / 3_600, minute: rest / 60 % 60, second: rest % 60, ms, weekday }
}

/// The moment at which a wall clock shows this.
pub fn moment(w: &Wall, offset: i32) -> SystemTime {
    let seconds = days_of(w.year, w.month, w.day) * DAY + i64::from(w.hour * 3_600 + w.minute * 60 + w.second) - i64::from(offset) * 60;
    from_millis(seconds * 1_000 + i64::from(w.ms))
}

/// `2026-12-24T10:14:03.120+05:30`
pub fn stamp(t: SystemTime, offset: i32) -> String {
    let w = wall(t, offset);
    let sign = if offset < 0 { '-' } else { '+' };
    let (hours, minutes) = (offset.abs() / 60, offset.abs() % 60);
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}{sign}{hours:02}:{minutes:02}", w.year, w.month, w.day, w.hour, w.minute, w.second, w.ms)
}

/// Reads what [`stamp`] writes. The seconds may have no fraction, and `Z` is fine.
pub fn read_stamp(text: &str) -> Option<SystemTime> {
    let (date, rest) = text.trim().split_once('T')?;
    let (time, offset) = match rest.find(['+', '-', 'Z']) {
        Some(at) => (&rest[..at], read_offset(&rest[at..])?),
        None => return None,
    };
    let (year, month, day) = three(date, '-')?;
    let (whole, part) = time.split_once('.').unwrap_or((time, "0"));
    let (hour, minute, second) = three(whole, ':')?;
    let ms: u32 = format!("{part:0<3}").get(..3)?.parse().ok()?;
    let fits = (1..=12).contains(&month) && (1..=31).contains(&day) && hour < 24 && minute < 60 && second < 61;
    fits.then(|| moment(&Wall { year: i64::from(year), month, day, hour, minute, second, ms, weekday: 0 }, offset))
}

fn three(text: &str, between: char) -> Option<(u32, u32, u32)> {
    let mut all = text.split(between).map(|n| n.parse::<u32>().ok());
    let found = (all.next()??, all.next()??, all.next()??);
    all.next().is_none().then_some(found)
}

fn read_offset(text: &str) -> Option<i32> {
    if text == "Z" {
        return Some(0);
    }
    let sign = if text.starts_with('-') { -1 } else { 1 };
    let (hours, minutes) = text.get(1..)?.split_once(':')?;
    Some(sign * (hours.parse::<i32>().ok()? * 60 + minutes.parse::<i32>().ok()?))
}

/// `24 Dec 2026`, as on the cards.
pub fn day(t: SystemTime, offset: i32) -> String {
    let w = wall(t, offset);
    format!("{} {} {}", w.day, MONTHS[(w.month - 1) as usize], w.year)
}

/// Reads what [`day`] writes, as the start of that day.
pub fn read_day(text: &str, offset: i32) -> Option<SystemTime> {
    let mut words = text.split_whitespace();
    let day: u32 = words.next()?.parse().ok().filter(|d| (1..=31).contains(d))?;
    let name = words.next()?;
    let month = MONTHS.iter().position(|m| m.eq_ignore_ascii_case(name))? as u32 + 1;
    let year = words.next()?.trim_end_matches(',').parse().ok()?;
    Some(moment(&Wall { year, month, day, hour: 0, minute: 0, second: 0, ms: 0, weekday: 0 }, offset))
}

/// `10:14`
pub fn clock(t: SystemTime, offset: i32) -> String {
    let w = wall(t, offset);
    format!("{}:{:02}", w.hour, w.minute)
}

/// How many minutes this PC's clock is ahead of Greenwich at that moment, summer time included.
pub fn offset(t: SystemTime) -> i32 {
    let w = wall(t, 0);
    let utc = SYSTEMTIME {
        wYear: w.year as u16,
        wMonth: w.month as u16,
        wDay: w.day as u16,
        wHour: w.hour as u16,
        wMinute: w.minute as u16,
        ..SYSTEMTIME::default()
    };
    let mut local = SYSTEMTIME::default();
    // SAFETY: both times are plain values that live until the call returns. None = the time zone of this PC.
    if unsafe { SystemTimeToTzSpecificLocalTimeEx(None, &utc, &mut local) }.is_err() {
        return 0;
    }
    let minutes = |t: &SYSTEMTIME| days_of(i64::from(t.wYear), u32::from(t.wMonth), u32::from(t.wDay)) * 1_440 + i64::from(t.wHour) * 60 + i64::from(t.wMinute);
    (minutes(&local) - minutes(&utc)) as i32
}

fn millis(t: SystemTime) -> i64 {
    match t.duration_since(UNIX_EPOCH) {
        Ok(after) => after.as_millis() as i64,
        Err(before) => -(before.duration().as_millis() as i64),
    }
}

fn from_millis(ms: i64) -> SystemTime {
    let far = Duration::from_millis(ms.unsigned_abs());
    let found = if ms < 0 { UNIX_EPOCH.checked_sub(far) } else { UNIX_EPOCH.checked_add(far) };
    found.unwrap_or(UNIX_EPOCH)
}

/// Days since 1 January 1970. Years are counted from March, so the leap day is the last one.
fn days_of(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let (era, of_era) = (year.div_euclid(400), year.rem_euclid(400));
    let of_year = i64::from((153 * ((month + 9) % 12) + 2) / 5 + day) - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

fn date_of(days: i64) -> (i64, u32, u32) {
    let days = days + 719_468;
    let (era, of_era) = (days.div_euclid(146_097), days.rem_euclid(146_097));
    let year = (of_era - of_era / 1_460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let month = (5 * of_year + 2) / 153;
    let day = (of_year - (153 * month + 2) / 5 + 1) as u32;
    let month = if month < 10 { month + 3 } else { month - 9 } as u32;
    (year + era * 400 + i64::from(month <= 2), month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    const INDIA: i32 = 330;

    #[test]
    fn a_stamp_reads_back_as_the_same_moment() {
        let text = "2026-12-24T10:14:03.120+05:30";
        let t = read_stamp(text).unwrap();
        assert_eq!(stamp(t, INDIA), text);
        assert_eq!(stamp(t, 0), "2026-12-24T04:44:03.120+00:00");
        assert_eq!(read_stamp("2026-12-24T04:44:03.12Z"), Some(t));
        assert_eq!(stamp(t, -210), "2026-12-24T01:14:03.120-03:30");
        assert_eq!(read_stamp(&stamp(t, -210)), Some(t));
        for bad in ["", "T", "2026-12-24", "2026-13-24T10:00:00Z", "2026-12-24T10:00:00", "a-b-cTd:e:fZ", "2026-12-24T25:00:00Z", "2026-12-24T10:00:00+0530"] {
            assert_eq!(read_stamp(bad), None, "{bad}");
        }
    }

    #[test]
    fn every_day_of_four_centuries_is_right() {
        let mut before = date_of(days_of(1899, 12, 31));
        for days in days_of(1900, 1, 1)..days_of(2300, 1, 1) {
            let (year, month, day) = date_of(days);
            assert_eq!(days_of(year, month, day), days);
            assert!((year, month, day) > before);
            before = (year, month, day);
        }
        assert_eq!([date_of(0), date_of(days_of(2024, 2, 29)), date_of(days_of(2024, 2, 29) + 1)], [(1970, 1, 1), (2024, 2, 29), (2024, 3, 1)]);
    }

    #[test]
    fn days_and_clocks_read_well() {
        let t = read_stamp("2026-12-24T09:05:00+05:30").unwrap();
        assert_eq!((day(t, INDIA).as_str(), clock(t, INDIA).as_str()), ("24 Dec 2026", "9:05"));
        assert_eq!(wall(t, INDIA).weekday, 3, "a Thursday");
        assert_eq!(day(read_day("24 Dec 2026", INDIA).unwrap(), INDIA), "24 Dec 2026");
        assert_eq!(read_day("24 Foo 2026", INDIA), None);
        assert_eq!(stamp(UNIX_EPOCH - Duration::from_millis(1), 0), "1969-12-31T23:59:59.999+00:00");
    }

    #[test]
    fn this_pc_has_a_possible_time_zone() {
        let minutes = offset(SystemTime::now());
        assert!((-12 * 60..=14 * 60).contains(&minutes) && minutes % 15 == 0, "{minutes}");
    }
}
