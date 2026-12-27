//! Small helpers around Windows that several tools share.

use std::ffi::OsStr;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::{FILETIME, HWND, SYSTEMTIME};
use windows::Win32::Globalization::{MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar};
use windows::Win32::System::Com::{COINIT, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, COINIT_MULTITHREADED};
use windows::Win32::System::Com::{CoIncrementMTAUsage, CoInitializeEx, CoTaskMemFree, CoUninitialize};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTimeEx};
use windows::Win32::UI::Shell::{SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{PCWSTR, PWSTR};

/// Text the way Windows wants it: UTF-16 with a zero at the end.
pub fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

/// A full path for a Windows call. Paths over 260 characters only work with the
/// `\\?\` prefix, which in turn needs plain backslashes and no `..`.
pub fn wide_path(path: &Path) -> Vec<u16> {
    let text = path.as_os_str();
    if text.len() < 240 || text.to_string_lossy().starts_with(r"\\") {
        return wide(text);
    }
    let mut long = std::ffi::OsString::from(r"\\?\");
    long.push(text);
    wide(long)
}

/// Text in one of the old alphabets that Windows knows by a number.
pub fn from_code_page(bytes: &[u8], page: u32) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    let flags = MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0);
    // SAFETY: the first call only counts, the second writes into a buffer of that size.
    unsafe {
        let length = MultiByteToWideChar(page, flags, bytes, None);
        let mut out = vec![0u16; length.max(0) as usize];
        MultiByteToWideChar(page, flags, bytes, Some(&mut out));
        String::from_utf16_lossy(&out)
    }
}

/// Takes over a string that Windows allocated for us.
///
/// # Safety
/// `text` must come from a Windows call that says to free it with `CoTaskMemFree`.
pub unsafe fn take_string(text: PWSTR) -> PathBuf {
    if text.is_null() {
        return PathBuf::new();
    }
    // SAFETY: Windows hands out a zero-terminated string, and we free it exactly once.
    unsafe {
        let copy = std::ffi::OsString::from_wide(text.as_wide());
        CoTaskMemFree(Some(text.as_ptr().cast()));
        copy.into()
    }
}

/// Turns COM on for the current thread and off again at the end.
pub struct Com {
    ours: bool,
}

impl Com {
    /// For shell work: file operations and opening things need this kind.
    pub fn shell() -> Com {
        Com::start(COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE)
    }

    /// For everything else.
    pub fn free_threaded() -> Com {
        // Windows unloads its parts when the last user of COM leaves, but the windows crate keeps pointers into
        // them for the next call. So COM stays on for as long as Glider runs.
        static STAYS: std::sync::Once = std::sync::Once::new();
        // SAFETY: a plain call. It is never taken back on purpose.
        STAYS.call_once(|| _ = unsafe { CoIncrementMTAUsage() });
        Com::start(COINIT_MULTITHREADED)
    }

    fn start(kind: COINIT) -> Com {
        // SAFETY: paired with `CoUninitialize` in `drop`, on the same thread because
        // `Com` holds no reason to be moved and is always kept in a local.
        let result = unsafe { CoInitializeEx(None, kind) };
        // An error means the thread already runs the other kind. That works too,
        // but it is not ours to switch off.
        Com { ours: result.is_ok() }
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.ours {
            // SAFETY: matches the successful start above.
            unsafe { CoUninitialize() };
        }
    }
}

// The module of `windows` that holds this one call is not used anywhere else in Glider.
windows_core::link!("kernel32.dll" "system" fn SetThreadErrorMode(mode: u32, before: *mut u32) -> windows::core::BOOL);

/// An empty card reader makes Windows open a window that asks for a disk. Not for the
/// thread that calls this.
pub fn never_ask_for_a_disk() {
    const SEM_FAILCRITICALERRORS: u32 = 1;
    // SAFETY: changes nothing but this thread. The old value is not wanted. There is
    // nothing to do about a failure.
    let _ = unsafe { SetThreadErrorMode(SEM_FAILCRITICALERRORS, std::ptr::null_mut()) };
}

/// Starts a thread for work that nobody can end if it hangs.
pub fn start_thread(work: impl FnOnce() + Send + 'static) -> std::io::Result<()> {
    let work = || {
        never_ask_for_a_disk();
        work();
    };
    std::thread::Builder::new().name("glider-tool".into()).spawn(work).map(|_| ())
}

/// Runs something that may hang on its own thread and gives up after `limit`.
/// A thread that hangs is left behind; there is no safe way to end it.
pub fn with_limit<T: Send + 'static>(limit: Duration, work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tell, hear) = mpsc::channel();
    let started = start_thread(move || {
        let _ = tell.send(work());
    });
    started.ok()?;
    hear.recv_timeout(limit).ok()
}

/// Opens a page, a program or a file the way a double click would.
pub fn shell_open(what: &str) -> windows::core::Result<()> {
    let _com = Com::shell();
    let what = wide(what);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC,
        hwnd: HWND::default(),
        lpFile: PCWSTR(what.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: `info` and the text it points to live until the call returns.
    unsafe { ShellExecuteExW(&mut info) }
}

/// Says in plain words why a file could not be used.
pub fn trouble(why: &std::io::Error) -> String {
    let plain = match why.raw_os_error() {
        Some(2 | 3) => "It is not there.",
        Some(5) => "Windows does not allow it.",
        Some(32 | 33) => "Another program has it open.",
        Some(80 | 183) => "There is already something with that name.",
        Some(112 | 39) => "The disk is full.",
        Some(19) => "The disk is write-protected.",
        Some(21) => "The drive is not ready.",
        Some(123 | 161) => "That is not a name Windows accepts.",
        Some(145) => "The folder is not empty.",
        Some(206) => "The path is too long.",
        Some(225 | 226) => "Windows Security stopped it, because it looks like a virus.",
        // OneDrive files that are only online, while there is no connection.
        Some(362 | 389 | 395 | 426) => "It is only online in OneDrive and could not be downloaded.",
        _ => "",
    };
    if !plain.is_empty() {
        return plain.into();
    }
    // Rust adds "(os error 5)", which helps nobody.
    let text = why.to_string();
    let text = text.split(" (os error").next().unwrap_or(&text).trim_end_matches(['.', ' ']);
    format!("{text}.")
}

/// A failed Windows call as an ordinary file error, with the plain error number.
pub fn io_error(why: windows::core::Error) -> std::io::Error {
    let code = why.code().0;
    // Codes that start like this carry the number in their lower half.
    let is_plain = (code as u32) >> 16 == 0x8007;
    std::io::Error::from_raw_os_error(if is_plain { code & 0xFFFF } else { code })
}

/// The date and time on the clock of this PC.
pub fn now() -> SYSTEMTIME {
    // SAFETY: no arguments, always succeeds.
    unsafe { GetLocalTime() }
}

/// The moment as the name of a file.
pub fn now_as_name() -> String {
    let t = now();
    format!("{}-{:02}-{:02} {:02}.{:02}.{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

/// A moment in local time, with the summer-time rule that was valid on that day.
pub fn local(moment: SystemTime) -> Option<SYSTEMTIME> {
    // Windows counts in tenths of a microsecond since the year 1601.
    const TO_1970: u64 = 116_444_736_000_000_000;
    let since = moment.duration_since(UNIX_EPOCH).ok()?;
    let ticks = TO_1970.checked_add(u64::try_from(since.as_nanos() / 100).ok()?)?;
    let file = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut utc, mut here) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: all three point to local values of the right type.
    unsafe {
        FileTimeToSystemTime(&file, &mut utc).ok()?;
        SystemTimeToTzSpecificLocalTimeEx(None, &utc, &mut here).ok()?;
    }
    Some(here)
}

/// "today 14:05", "yesterday 09:12" or "2026-12-03". Short, and clear to a model.
pub fn when(moment: SystemTime) -> String {
    let Some(then) = local(moment) else { return "?".into() };
    let days = |t: &SYSTEMTIME| day_number(t.wYear.into(), t.wMonth.into(), t.wDay.into());
    match days(&now()) - days(&then) {
        0 => format!("today {:02}:{:02}", then.wHour, then.wMinute),
        1 => format!("yesterday {:02}:{:02}", then.wHour, then.wMinute),
        _ => format!("{}-{:02}-{:02}", then.wYear, then.wMonth, then.wDay),
    }
}

/// Days since 1 January 1970, so that two dates can be compared.
pub fn day_number(year: i64, month: i64, day: i64) -> i64 {
    // Counting from March puts the leap day at the end of the year.
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let day_of_year = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// The opposite of `day_number`: year, month and day.
pub fn date_of(days: i64) -> (i64, i64, i64) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 { shifted + 3 } else { shifted - 9 };
    (year_of_era + era * 400 + i64::from(month <= 2), month, day)
}

/// "812 B", "4.2 KB", "1.3 GB".
pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 || value >= 100.0 { format!("{value:.0} {}", UNITS[unit]) } else { format!("{value:.1} {}", UNITS[unit]) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_go_both_ways() {
        assert_eq!(day_number(1970, 1, 1), 0);
        assert_eq!(day_number(2000, 3, 1), 11_017);
        for day in [-800_000, -1, 0, 59, 60, 11_016, 11_017, 20_810, 1_000_000] {
            let (y, m, d) = date_of(day);
            assert_eq!(day_number(y, m, d), day, "{y}-{m}-{d}");
        }
        assert_eq!(date_of(day_number(2028, 2, 29)), (2028, 2, 29));
    }

    #[test]
    fn times_read_like_a_person_would_say_them() {
        assert!(when(SystemTime::now()).starts_with("today "));
        assert_eq!(when(SystemTime::now() - Duration::from_secs(400 * 86_400)).len(), "2025-01-01".len());
        assert_eq!(when(UNIX_EPOCH - Duration::from_secs(1)), "?");
    }

    #[test]
    fn sizes_are_short() {
        assert_eq!(size(0), "0 B");
        assert_eq!(size(812), "812 B");
        assert_eq!(size(4300), "4.2 KB");
        assert_eq!(size(1_400_000_000), "1.3 GB");
        assert_eq!(size(300 << 20), "300 MB");
    }

    #[test]
    fn problems_are_told_in_plain_words() {
        let gone = std::fs::read(r"C:\zz_not_there\a.txt").unwrap_err();
        assert_eq!(trouble(&gone), "It is not there.");
        let rare = trouble(&std::io::Error::from_raw_os_error(1450));
        assert!(rare.ends_with('.') && !rare.contains("os error"), "{rare}");
    }

    #[test]
    fn long_paths_get_their_prefix() {
        let long = PathBuf::from(format!(r"C:\{}\a.txt", "x".repeat(250)));
        assert!(String::from_utf16_lossy(&wide_path(&long)).starts_with(r"\\?\C:\"));
        assert!(String::from_utf16_lossy(&wide_path(Path::new(r"C:\a.txt"))).starts_with(r"C:\a"));
    }

    #[test]
    fn hanging_work_is_given_up() {
        assert_eq!(with_limit(Duration::from_secs(5), || 7), Some(7));
        assert_eq!(with_limit(Duration::from_millis(10), || std::thread::sleep(Duration::from_millis(300))), None);
    }
}
