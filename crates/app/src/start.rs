//! "Start with the PC": one entry in the list that Windows shows under Startup apps, where the
//! user can also turn it off.

use anyhow::Result;
use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegDeleteKeyValueW, RegSetKeyValueW};
use windows::core::{HSTRING, w};

const LIST: windows::core::PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
/// Tells the started program to stay out of the way: the orb only, no window.
pub const QUIET: &str = "--quiet";

pub fn set(on: bool) -> Result<()> {
    let name = w!("Glider");
    unsafe {
        if !on {
            let gone = RegDeleteKeyValueW(HKEY_CURRENT_USER, LIST, name);
            return if gone == ERROR_FILE_NOT_FOUND { Ok(()) } else { Ok(gone.ok()?) };
        }
        let line = HSTRING::from(format!("\"{}\" {QUIET}", std::env::current_exe()?.display()));
        let bytes = (line.len() + 1) * 2;
        Ok(RegSetKeyValueW(HKEY_CURRENT_USER, LIST, name, REG_SZ.0, Some(line.as_ptr().cast()), bytes as u32).ok()?)
    }
}
