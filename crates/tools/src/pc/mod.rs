//! The "pc" tool: volume, brightness, dark mode, Bluetooth, Wi-Fi, music, time, battery, and the pages of Windows Settings.

mod media;
mod settings;
mod sound;
mod switches;

use std::time::Duration;

use glider_core::Tool;
use serde_json::json;
use windows::Devices::Radios::RadioKind;
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Time::{DYNAMIC_TIME_ZONE_INFORMATION, GetDynamicTimeZoneInformation};

use crate::Answer;
use crate::ask::Ask;
use crate::files::drives;
use crate::win::{now, size, with_limit};
use media::Press;

/// Sound and music come from other programs, which may hang.
const LIMIT: Duration = Duration::from_secs(4);

pub fn tool() -> Tool {
    Tool {
        name: "pc".into(),
        about: "Small controls of this PC, without touching the screen. status tells date and time, battery, volume, what is playing, and free disk \
                space. volume and brightness take to: 30, +10 or -10. dark, bluetooth and wifi take to: on or off. settings opens a page of Windows Settings, such as bluetooth or display. \
                Example: {\"do\":\"volume\",\"to\":\"30\"}"
            .into(),
        schema: json!({
            "type": "object",
            "properties": {
                "do": {"type": "string", "enum": ["status", "volume", "mute", "unmute", "brightness", "dark", "bluetooth", "wifi", "play", "pause", "next", "previous", "settings"]},
                "to": {"type": "string", "description": "the new level, on or off, or the page"}
            },
            "required": ["do"]
        }),
    }
}

pub fn call(ask: &Ask) -> Answer {
    let to = ask.word(&["to", "level", "value", "volume", "percent", "page", "name", "by", "amount"]);
    let word = ask.word(&["do", "action", "op", "operation", "command", "control"]).unwrap_or_default().to_lowercase();
    let word: String = word.chars().filter(|c| c.is_alphanumeric()).collect();
    match word.as_str() {
        "status" | "time" | "date" | "battery" | "disk" | "info" | "nowplaying" => Ok(status()),
        "volume" | "setvolume" | "getvolume" | "sound" | "level" => volume(to),
        "volumeup" | "louder" => volume(Some(more(to, '+'))),
        "volumedown" | "quieter" => volume(Some(more(to, '-'))),
        "mute" | "unmute" => within_limit(move || sound::mute(word == "mute")),
        "brightness" | "setbrightness" | "light" => {
            let level = to.as_deref().map(sound::Level::read).transpose()?;
            within_limit(move || switches::brightness(level))
        }
        "brighter" => within_limit(|| switches::brightness(Some(sound::Level::By(20.0)))),
        "darker" | "dimmer" | "dim" => within_limit(|| switches::brightness(Some(sound::Level::By(-20.0)))),
        "dark" | "darkmode" | "theme" => within_limit(move || switches::dark(to.as_deref())),
        "lightmode" => within_limit(|| switches::dark(Some("off"))),
        "bluetooth" => within_limit(move || switches::radio(RadioKind::Bluetooth, "Bluetooth", to.as_deref())),
        "wifi" | "wlan" => within_limit(move || switches::radio(RadioKind::WiFi, "Wi-Fi", to.as_deref())),
        "play" | "resume" => within_limit(|| media::press(Press::Play)),
        "pause" | "stop" => within_limit(|| media::press(Press::Pause)),
        "playpause" | "toggle" => within_limit(|| media::press(Press::Toggle)),
        "next" | "skip" | "nexttrack" => within_limit(|| media::press(Press::Next)),
        "previous" | "prev" | "back" | "previoustrack" => within_limit(|| media::press(Press::Previous)),
        "settings" | "setting" | "opensettings" | "open" => settings::open(&to.unwrap_or_default()),
        "" if to.is_none() => Ok(status()),
        _ => Err("Say what to do: status, volume, mute, unmute, brightness, dark, bluetooth, wifi, play, pause, next, previous or settings.".into()),
    }
}

fn volume(to: Option<String>) -> Answer {
    let level = to.as_deref().map(sound::Level::read).transpose()?;
    within_limit(move || match level {
        Some(level) => sound::set(level),
        None => sound::read().map(|volume| format!("The volume is {volume}.")),
    })
}

/// "Louder" may come with how much, or without.
fn more(by: Option<String>, sign: char) -> String {
    let digits: String = by.unwrap_or_default().chars().filter(char::is_ascii_digit).collect();
    format!("{sign}{}", if digits.is_empty() { "10" } else { &digits })
}

fn within_limit(work: impl FnOnce() -> Answer + Send + 'static) -> Answer {
    with_limit(LIMIT, work).unwrap_or_else(|| Err("Windows did not answer in time. Try again.".into()))
}

/// All that is worth knowing about the PC, in one short answer.
fn status() -> String {
    let mut out = vec![format!("It is {}.", moment(&now(), &zone())), battery()];
    if let Some(Ok(volume)) = with_limit(LIMIT, sound::read) {
        out.push(format!("Volume: {volume}."));
    }
    if let Some(Some(track)) = with_limit(LIMIT, media::playing) {
        out.push(format!("{track}."));
    }
    for drive in drives() {
        let kind = if drive.is_inside { "Disk" } else { "Memory stick" };
        let letter = drive.path.display().to_string();
        out.push(format!("{kind} {} {} free of {}.", letter.trim_end_matches('\\'), size(drive.free), size(drive.total)));
    }
    out.join("\n")
}

/// "Thursday 2026-12-24, 14:05 (UTC+05:30, India Standard Time)"
fn moment(now: &SYSTEMTIME, zone: &str) -> String {
    const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    let day = DAYS.get(usize::from(now.wDayOfWeek)).copied().unwrap_or_default();
    format!("{day} {}-{:02}-{:02}, {:02}:{:02} ({zone})", now.wYear, now.wMonth, now.wDay, now.wHour, now.wMinute)
}

fn zone() -> String {
    /// `TIME_ZONE_ID_DAYLIGHT`: summer time.
    const SUMMER: u32 = 2;
    let mut info = DYNAMIC_TIME_ZONE_INFORMATION::default();
    // SAFETY: fills in a local value.
    let is_summer = unsafe { GetDynamicTimeZoneInformation(&mut info) } == SUMMER;
    let (more, name) = if is_summer { (info.DaylightBias, &info.DaylightName) } else { (info.StandardBias, &info.StandardName) };
    let name = String::from_utf16_lossy(name);
    format!("{}, {}", offset(-(info.Bias + more)), name.trim_end_matches('\0'))
}

fn offset(minutes: i32) -> String {
    let sign = if minutes < 0 { '-' } else { '+' };
    format!("UTC{sign}{:02}:{:02}", minutes.abs() / 60, minutes.abs() % 60)
}

fn battery() -> String {
    let mut power = SYSTEM_POWER_STATUS::default();
    // SAFETY: fills in a local value.
    match unsafe { GetSystemPowerStatus(&mut power) } {
        Ok(()) => battery_in_words(&power),
        Err(_) => "The battery does not tell its state.".into(),
    }
}

fn battery_in_words(power: &SYSTEM_POWER_STATUS) -> String {
    /// Bits and values of `SYSTEM_POWER_STATUS`.
    const NO_BATTERY: u8 = 128;
    const CHARGING: u8 = 8;
    const UNKNOWN: u8 = 255;
    if power.BatteryFlag & NO_BATTERY != 0 && power.BatteryFlag != UNKNOWN || power.BatteryLifePercent > 100 {
        return "It runs on mains power, without a battery.".into();
    }
    let state = match power.ACLineStatus {
        1 if power.BatteryFlag & CHARGING != 0 => ", charging".to_string(),
        1 => ", plugged in".to_string(),
        _ if power.BatteryLifeTime != u32::MAX => format!(", about {} h {} min left", power.BatteryLifeTime / 3600, power.BatteryLifeTime % 3600 / 60),
        _ => ", not plugged in".to_string(),
    };
    format!("Battery: {}%{state}.", power.BatteryLifePercent)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_status_is_complete() {
        let said = status();
        assert!(said.starts_with("It is ") && said.contains("day 20") && said.contains("(UTC"), "{said}");
        assert!(said.contains("attery") && said.contains("\nDisk C: "), "{said}");
    }

    #[test]
    fn times_and_batteries_read_well() {
        let day = SYSTEMTIME { wYear: 2026, wMonth: 12, wDay: 4, wDayOfWeek: 5, wHour: 9, wMinute: 5, ..Default::default() };
        assert_eq!(moment(&day, "UTC+05:30, India"), "Friday 2026-12-04, 09:05 (UTC+05:30, India)");
        assert_eq!((offset(330), offset(-210), offset(0)), ("UTC+05:30".into(), "UTC-03:30".into(), "UTC+00:00".into()));
        let power = |line, flag, percent, left| {
            battery_in_words(&SYSTEM_POWER_STATUS { ACLineStatus: line, BatteryFlag: flag, BatteryLifePercent: percent, BatteryLifeTime: left, ..Default::default() })
        };
        assert_eq!(power(1, 8, 67, u32::MAX), "Battery: 67%, charging.");
        assert_eq!(power(1, 1, 100, u32::MAX), "Battery: 100%, plugged in.");
        assert_eq!(power(0, 1, 80, 7800), "Battery: 80%, about 2 h 10 min left.");
        assert_eq!(power(0, 4, 5, u32::MAX), "Battery: 5%, not plugged in.");
        assert_eq!(power(1, 128, 255, u32::MAX), "It runs on mains power, without a battery.");
    }

    #[test]
    fn small_models_are_understood() {
        let ask = |input| call(&Ask::read(&input, "do"));
        assert!(ask(json!("status")).unwrap().starts_with("It is "));
        assert!(ask(json!({})).unwrap().starts_with("It is "));
        assert!(ask(json!({"do": "volume", "to": "loud as hell"})).unwrap_err().contains("30, +10 or -10"));
        assert!(ask(json!({"do": "settings", "to": "zzz"})).unwrap_err().contains("bluetooth"));
        assert!(ask(json!({"do": "explode"})).unwrap_err().contains("Say what to do"));
        assert_eq!((more(None, '+'), more(Some("5%".into()), '-')), ("+10".into(), "-5".into()));
    }
}
