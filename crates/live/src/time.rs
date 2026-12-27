//! Dates as people say them.

use std::time::{SystemTime, UNIX_EPOCH};

const DAY: i64 = 86_400;

/// Seconds since 1970.
pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// How many seconds the clock on the wall is ahead of UTC.
pub fn ahead() -> i64 {
    use windows::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
    let mut z = TIME_ZONE_INFORMATION::default();
    // 2 = summer time is on now.
    let extra = match unsafe { GetTimeZoneInformation(&mut z) } {
        2 => z.DaylightBias,
        _ => z.StandardBias,
    };
    -((z.Bias + extra) as i64) * 60
}

/// "now", "5m", "3h", "2d", "6w".
pub fn age(then: i64, now: i64) -> String {
    let s = (now - then).max(0);
    match s {
        0..60 => "now".into(),
        60..3600 => format!("{}m", s / 60),
        3600..DAY => format!("{}h", s / 3600),
        _ if s < 14 * DAY => format!("{}d", s / DAY),
        _ => format!("{}w", s / (7 * DAY)),
    }
}

/// The heading a chat belongs under. Days start at midnight on the wall clock.
pub fn group(then: i64, now: i64, ahead: i64) -> &'static str {
    let day = |t: i64| (t + ahead).div_euclid(DAY);
    match day(now) - day(then) {
        i64::MIN..=0 => "Today",
        1 => "Yesterday",
        2..=7 => "This week",
        8..=31 => "This month",
        _ => "Older",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn midnight_is_on_the_wall_clock() {
        let india = 5 * 3600 + 1800;
        // 00:30 on the 24th in India is still the 23rd in London.
        let now = 1_798_050_600 - (1_798_050_600 + india) % DAY + 1800;
        assert_eq!(group(now - 900, now, india), "Today");
        assert_eq!(group(now - 3600, now, india), "Yesterday");
        assert_eq!(group(now - 3 * DAY, now, india), "This week");
    }

    #[test]
    fn ages_are_short() {
        assert_eq!([age(0, 5), age(0, 300), age(0, 7300), age(0, 3 * DAY), age(0, 21 * DAY)], ["now", "5m", "2h", "3d", "3w"]);
    }
}
