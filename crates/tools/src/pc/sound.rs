//! The main volume, the one behind the speaker in the taskbar.

use std::fmt;

use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, eMultimedia, eRender};
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToStringAlloc};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, STGM_READ};
use windows::core::GUID;

use crate::Answer;
use crate::win::{Com, take_string};

/// What somebody wants the volume to be.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Level {
    /// In percent.
    Exactly(f32),
    /// Louder or quieter by so many percent.
    By(f32),
}

impl Level {
    /// Reads "30", "30%", "+10", "-10", "max" or "half".
    pub fn read(words: &str) -> Result<Level, String> {
        let words = words.trim().trim_end_matches('%').trim().to_lowercase();
        let named = match words.as_str() {
            "max" | "maximum" | "full" | "loudest" => Some(Level::Exactly(100.0)),
            "half" | "medium" => Some(Level::Exactly(50.0)),
            "min" | "minimum" | "zero" | "off" => Some(Level::Exactly(0.0)),
            "up" | "louder" | "higher" => Some(Level::By(10.0)),
            "down" | "quieter" | "lower" => Some(Level::By(-10.0)),
            _ => None,
        };
        let number = words.parse::<f32>().ok().filter(|n| n.is_finite());
        let is_change = words.starts_with(['+', '-']);
        named
            .or(number.map(|n| match n {
                n if is_change => Level::By(n),
                // Some models write 0.3 and mean 30 percent.
                n if n > 0.0 && n < 1.0 => Level::Exactly(n * 100.0),
                n => Level::Exactly(n),
            }))
            .ok_or_else(|| "Say the volume in to: a number from 0 to 100 like 30, +10 or -10.".into())
    }

    pub fn from(self, now: f32) -> f32 {
        let wanted = match self {
            Level::Exactly(percent) => percent,
            Level::By(percent) => now + percent,
        };
        wanted.round().clamp(0.0, 100.0)
    }
}

pub struct Volume {
    percent: f32,
    is_muted: bool,
    device: String,
}

impl fmt::Display for Volume {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let muted = if self.is_muted { ", but muted" } else { "" };
        write!(f, "{:.0}%{muted} on {}", self.percent, self.device)
    }
}

pub fn read() -> Result<Volume, String> {
    let _com = Com::free_threaded();
    Speaker::now()?.volume()
}

/// Sets the level. Whoever turns the volume up wants to hear something, so that also
/// ends the silence of a muted speaker, the same as the slider in Windows does.
pub fn set(level: Level) -> Answer {
    let _com = Com::free_threaded();
    let speaker = Speaker::now()?;
    let before = speaker.volume()?;
    let wanted = level.from(before.percent);
    // SAFETY: plain calls on a live object.
    unsafe {
        speaker.volume.SetMasterVolumeLevelScalar(wanted / 100.0, NOBODY).map_err(trouble)?;
        if before.is_muted && wanted > 0.0 {
            speaker.volume.SetMute(false, NOBODY).map_err(trouble)?;
        }
    }
    Ok(format!("The volume is now {} (it was {:.0}%).", speaker.volume()?, before.percent))
}

pub fn mute(on: bool) -> Answer {
    let _com = Com::free_threaded();
    let speaker = Speaker::now()?;
    // SAFETY: a plain call on a live object.
    unsafe { speaker.volume.SetMute(on, NOBODY) }.map_err(trouble)?;
    let volume = speaker.volume()?;
    Ok(if on { format!("{} is muted now.", volume.device) } else { format!("Sound is on again. The volume is {volume}.") })
}

/// Programs can put their name on a change. Nobody asks for ours.
const NOBODY: *const GUID = std::ptr::null();

/// Where sound comes out right now.
struct Speaker {
    device: IMMDevice,
    volume: IAudioEndpointVolume,
}

impl Speaker {
    fn now() -> Result<Speaker, String> {
        // SAFETY: plain COM calls. COM was started by the caller on this thread.
        let found = unsafe {
            let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(trouble)?;
            all.GetDefaultAudioEndpoint(eRender, eMultimedia).and_then(|device| Ok(Speaker { volume: device.Activate(CLSCTX_ALL, None)?, device }))
        };
        found.map_err(|_| "This PC has no speaker or headphones right now.".into())
    }

    fn volume(&self) -> Result<Volume, String> {
        // SAFETY: plain calls on a live object.
        let (level, muted) = unsafe { (self.volume.GetMasterVolumeLevelScalar().map_err(trouble)?, self.volume.GetMute().map_err(trouble)?) };
        Ok(Volume { percent: level * 100.0, is_muted: muted.as_bool(), device: self.name().unwrap_or_else(|| "the speakers".into()) })
    }

    /// "Headphones (AirPods Pro)"
    fn name(&self) -> Option<String> {
        /// `PKEY_Device_FriendlyName`
        const NAME: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 14 };
        // SAFETY: the value and the copied text are both given back to Windows.
        let name = unsafe {
            let mut value = self.device.OpenPropertyStore(STGM_READ).ok()?.GetValue(&NAME).ok()?;
            let text = PropVariantToStringAlloc(&value);
            let _ = PropVariantClear(&mut value);
            take_string(text.ok()?)
        };
        Some(name.display().to_string()).filter(|name| !name.is_empty())
    }
}

fn trouble(why: windows::core::Error) -> String {
    format!("Windows would not do that. {}", why.message())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_are_read_the_way_people_say_them() {
        for (words, wanted) in [
            ("30", Level::Exactly(30.0)),
            (" 30 % ", Level::Exactly(30.0)),
            ("+10", Level::By(10.0)),
            ("-5%", Level::By(-5.0)),
            ("0.4", Level::Exactly(40.0)),
            ("0", Level::Exactly(0.0)),
            ("Max", Level::Exactly(100.0)),
            ("down", Level::By(-10.0)),
        ] {
            assert_eq!(Level::read(words), Ok(wanted), "{words}");
        }
        assert!(Level::read("a lot").is_err() && Level::read("nan").is_err());
    }

    #[test]
    fn levels_stay_between_silence_and_full() {
        assert_eq!(Level::By(30.0).from(90.0), 100.0);
        assert_eq!(Level::By(-30.0).from(20.0), 0.0);
        assert_eq!(Level::Exactly(250.0).from(20.0), 100.0);
        assert_eq!(Level::By(10.0).from(33.4), 43.0);
    }

    #[test]
    #[ignore = "changes the volume of this PC for a moment"]
    fn the_volume_changes_and_comes_back() {
        let before = read().unwrap();
        println!("{before}");
        println!("{}", set(Level::Exactly(before.percent.round() - 1.0)).unwrap());
        println!("{}", set(Level::Exactly(before.percent)).unwrap());
        assert_eq!(read().unwrap().percent.round(), before.percent.round());
        println!("{}", mute(before.is_muted).unwrap());
    }
}
