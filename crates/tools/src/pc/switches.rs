//! Dark mode, brightness, Bluetooth and Wi-Fi, without opening Settings. Every answer says how it was before, so
//! that it can be put back.

use std::ffi::c_void;

use windows::Devices::Radios::{Radio, RadioAccessStatus, RadioKind, RadioState};
use windows::Win32::Foundation::{CloseHandle, HANDLE, LPARAM, WPARAM};
use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_DWORD, RRF_RT_REG_DWORD, RegGetValueW, RegSetKeyValueW};
use windows::Win32::UI::WindowsAndMessaging::{HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE};
use windows::core::w;

use super::sound::Level;
use crate::Answer;
use crate::win::{Com, wide};

/// "on", "off", or nothing for the other way round.
fn wish(to: Option<&str>) -> Result<Option<bool>, String> {
    match to.unwrap_or_default().trim().to_lowercase().as_str() {
        "" | "toggle" | "switch" => Ok(None),
        "on" | "true" | "yes" | "dark" | "enable" | "1" => Ok(Some(true)),
        "off" | "false" | "no" | "light" | "disable" | "0" => Ok(Some(false)),
        _ => Err("Say on or off in to.".into()),
    }
}

const fn word(on: bool) -> &'static str {
    if on { "on" } else { "off" }
}

// ------------------------------------------------------------------ dark mode

const COLOURS: windows::core::PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");

/// Windows is light as long as nobody has chosen anything.
fn is_dark() -> bool {
    let (mut value, mut length) = (1u32, 4u32);
    // SAFETY: Windows writes at most `length` bytes into `value`.
    _ = unsafe { RegGetValueW(HKEY_CURRENT_USER, COLOURS, w!("AppsUseLightTheme"), RRF_RT_REG_DWORD, None, Some((&raw mut value).cast()), Some(&mut length)) };
    value == 0
}

/// The same two values that the page Colours of Windows Settings writes, and the same news to all windows.
pub fn dark(to: Option<&str>) -> Answer {
    let before = is_dark();
    let on = wish(to)?.unwrap_or(!before);
    if on == before {
        return Ok(format!("Dark mode is {} already.", word(on)));
    }
    let light = u32::from(!on);
    for name in [w!("AppsUseLightTheme"), w!("SystemUsesLightTheme")] {
        // SAFETY: four bytes of a local number.
        unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, COLOURS, name, REG_DWORD.0, Some((&raw const light).cast()), 4) }.ok().map_err(|e| format!("Windows did not keep that. {}", e.message()))?;
    }
    let what = wide("ImmersiveColorSet");
    // SAFETY: the text lives until every window has answered or 100 ms have gone by for it.
    unsafe { SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(what.as_ptr() as isize), SMTO_ABORTIFHUNG, 100, None) };
    Ok(format!("Dark mode is {} now (it was {}).", word(on), word(before)))
}

// ------------------------------------------------------------------ brightness

/// The screen of a laptop. The numbers are from ntddvdeo.h.
struct Screen(HANDLE);

impl Drop for Screen {
    fn drop(&mut self) {
        // SAFETY: opened by us, closed once.
        _ = unsafe { CloseHandle(self.0) };
    }
}

impl Screen {
    const LEVELS: u32 = 0x0023_0494;
    const READ: u32 = 0x0023_0498;
    const SET: u32 = 0x0023_049C;
    const GENERIC_READ_WRITE: u32 = 0xC000_0000;

    fn open() -> Result<Screen, String> {
        // SAFETY: a plain call with a fixed name.
        let screen = unsafe { CreateFileW(w!(r"\\.\LCD"), Self::GENERIC_READ_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None) };
        screen.map(Screen).map_err(|_| NO_LIGHT.to_string())
    }

    fn ask(&self, what: u32, input: &[u8], out: &mut [u8]) -> Result<usize, String> {
        let mut length = 0;
        let (from, into) = ((!input.is_empty()).then_some(input.as_ptr().cast::<c_void>()), (!out.is_empty()).then_some(out.as_mut_ptr().cast::<c_void>()));
        // SAFETY: both buffers are given with their real length.
        unsafe { DeviceIoControl(self.0, what, from, input.len() as u32, into, out.len() as u32, Some(&mut length), None) }.map_err(|_| NO_LIGHT.to_string())?;
        Ok(length as usize)
    }

    fn level(&self) -> Result<u8, String> {
        let mut now = [0u8; 3];
        self.ask(Self::READ, &[], &mut now)?;
        // The second byte is for the plug, the third for the battery.
        Ok(if now[0] == 1 { now[1] } else { now[2] })
    }
}

const NO_LIGHT: &str = "The brightness of this screen can only be changed with its own buttons.";

pub fn brightness(to: Option<Level>) -> Answer {
    let screen = Screen::open()?;
    let before = screen.level()?;
    let Some(to) = to else { return Ok(format!("The brightness is {before}%.")) };
    let mut levels = [0u8; 256];
    let count = screen.ask(Screen::LEVELS, &[], &mut levels)?;
    let wanted = nearest(&levels[..count.min(256)], to.from(before.into()) as u8);
    // 3 = with the plug and on battery alike.
    screen.ask(Screen::SET, &[3, wanted, wanted], &mut [])?;
    Ok(format!("The brightness is {wanted}% now (it was {before}%)."))
}

/// Not every screen can do every level.
fn nearest(levels: &[u8], wanted: u8) -> u8 {
    levels.iter().copied().min_by_key(|l| l.abs_diff(wanted)).unwrap_or(wanted)
}

// ------------------------------------------------------------------ Bluetooth and Wi-Fi

pub fn radio(kind: RadioKind, name: &str, to: Option<&str>) -> Answer {
    let wanted = wish(to)?;
    let _com = Com::free_threaded();
    let trouble = |e: windows::core::Error| format!("Windows did not switch {name}. {}", e.message());
    let all = Radio::GetRadiosAsync().and_then(|all| all.join()).map_err(trouble)?;
    let radio = all.into_iter().find(|r| r.Kind() == Ok(kind)).ok_or_else(|| format!("This PC has no {name}."))?;
    let before = radio.State().map_err(trouble)? == RadioState::On;
    let on = wanted.unwrap_or(!before);
    if on == before {
        return Ok(format!("{name} is {} already.", word(on)));
    }
    let state = if on { RadioState::On } else { RadioState::Off };
    match radio.SetStateAsync(state).and_then(|answer| answer.join()).map_err(trouble)? {
        RadioAccessStatus::Allowed if kind == RadioKind::WiFi && !on => Ok(format!("{name} is off now (it was on). Without internet I hear nothing: turn it on again by hand.")),
        RadioAccessStatus::Allowed => Ok(format!("{name} is {} now (it was {}).", word(on), word(before))),
        _ => Err(format!("Windows does not let programs switch {name}. It is allowed under Settings, Privacy, Radios.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wishes_are_read() {
        assert_eq!((wish(Some("On")), wish(Some("light")), wish(None)), (Ok(Some(true)), Ok(Some(false)), Ok(None)));
        assert!(wish(Some("purple")).is_err());
        assert_eq!((nearest(&[0, 10, 50, 100], 57), nearest(&[], 57)), (50, 57));
    }

    /// Changes nothing: it asks for what is there already.
    #[test]
    #[ignore = "asks the real PC"]
    fn what_is_already_so_stays() {
        println!("{:?}", dark(Some(word(is_dark()))));
        let light = brightness(None);
        println!("{light:?}");
        for (kind, name) in [(RadioKind::Bluetooth, "Bluetooth"), (RadioKind::WiFi, "Wi-Fi")] {
            let _com = Com::free_threaded();
            let all = Radio::GetRadiosAsync().and_then(|a| a.join()).expect("the radios");
            let now = all.into_iter().find(|r| r.Kind() == Ok(kind)).map(|r| r.State() == Ok(RadioState::On));
            println!("{name}: {now:?} {:?}", now.map(|on| radio(kind, name, Some(word(on)))));
            // The same state once more shows whether Windows lets us switch at all.
            let all = Radio::GetRadiosAsync().and_then(|a| a.join()).expect("the radios");
            if let Some(r) = all.into_iter().find(|r| r.Kind() == Ok(kind)) {
                let same = r.State().expect("a state");
                println!("{name} may be switched: {:?}", r.SetStateAsync(same).and_then(|a| a.join()));
            }
        }
    }
}
