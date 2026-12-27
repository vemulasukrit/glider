//! Small safe wrappers around single Windows calls.

use std::ffi::c_void;
use std::sync::OnceLock;

use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND};
use windows::Win32::Security::{
    GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TokenIntegrityLevel,
};
use windows::Win32::System::Com::{
    CO_MTA_USAGE_COOKIE, COINIT, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, COINIT_MULTITHREADED, CoDecrementMTAUsage,
    CoIncrementMTAUsage, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::StationsAndDesktops::{
    CloseDesktop, DESKTOP_CONTROL_FLAGS, DESKTOP_READOBJECTS, GetThreadDesktop, GetUserObjectInformationW, HDESK, OpenInputDesktop,
    UOI_NAME,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThreadId, OpenProcess, OpenProcessToken, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
use windows::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetDesktopWindow, GetWindowTextW, GetWindowThreadProcessId};
use windows_core::PWSTR;

/// A window handle as a plain number, so that it can travel between threads.
pub type Handle = isize;

pub fn hwnd(h: Handle) -> HWND {
    HWND(h as *mut c_void)
}

/// COM for this thread, undone when it goes out of scope.
pub struct Com(bool);

impl Com {
    fn enter(kind: COINIT) -> Com {
        Com(unsafe { CoInitializeEx(None, kind) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

/// The shared apartment without windows, where UI Automation has to be asked from.
pub struct Mta;

impl Mta {
    pub fn enter() -> Com {
        Com::enter(COINIT_MULTITHREADED)
    }
}

/// The apartment the shell wants for opening things.
pub struct Sta;

impl Sta {
    pub fn enter() -> Com {
        Com::enter(COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE)
    }
}

/// Keeps the shared apartment alive for the whole program. Threads that set up nothing
/// themselves then count as part of it, so any thread may let go of a control.
pub struct Apartment(CO_MTA_USAGE_COOKIE);

impl Apartment {
    pub fn keep() -> windows_core::Result<Apartment> {
        Ok(Apartment(unsafe { CoIncrementMTAUsage() }?))
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        let _ = unsafe { CoDecrementMTAUsage(self.0) };
    }
}

// SAFETY: the cookie is only a number that any thread may give back.
unsafe impl Send for Apartment {}
unsafe impl Sync for Apartment {}

/// Real screen pixels for this thread while it is in scope, whatever the program's
/// own scaling setting is. Without it Windows hands out invented positions.
pub struct RealPixels(DPI_AWARENESS_CONTEXT);

impl RealPixels {
    pub fn enter() -> RealPixels {
        RealPixels(unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) })
    }
}

impl Drop for RealPixels {
    fn drop(&mut self) {
        if !self.0.0.is_null() {
            unsafe { SetThreadDpiAwarenessContext(self.0) };
        }
    }
}

/// Closes a kernel handle when it goes out of scope.
pub struct Owned(pub HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// The window behind everything, which holds all others.
pub fn whole_desktop() -> Handle {
    unsafe { GetDesktopWindow() }.0 as Handle
}

pub fn title(h: Handle) -> String {
    let mut text = [0u16; 512];
    let length = unsafe { GetWindowTextW(hwnd(h), &mut text) };
    String::from_utf16_lossy(&text[..length.max(0) as usize])
}

pub fn class(h: Handle) -> String {
    let mut text = [0u16; 256];
    let length = unsafe { GetClassNameW(hwnd(h), &mut text) };
    String::from_utf16_lossy(&text[..length.max(0) as usize])
}

/// The process and the thread a window belongs to, zero if it is gone.
pub fn owner(h: Handle) -> (u32, u32) {
    let mut pid = 0;
    let thread = unsafe { GetWindowThreadProcessId(hwnd(h), Some(&mut pid)) };
    (pid, thread)
}

/// The program behind a process.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Program {
    /// Lower case, without ".exe".
    pub name: String,
    pub path: String,
    /// Runs with more rights than Glider, so Windows ignores what Glider sends to it.
    pub admin: bool,
}

pub fn program(pid: u32) -> Program {
    let process = match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
        Ok(process) => Owned(process),
        // Even its name is a secret: a protected program, or one of another user.
        Err(_) => return Program { admin: pid != 0, ..Program::default() },
    };
    let path = path_of(process.0).unwrap_or_default();
    let file = path.rsplit('\\').next().unwrap_or_default().to_lowercase();
    let name = file.strip_suffix(".exe").unwrap_or(&file).to_owned();
    // A token we may not even look at belongs to somebody above us.
    let admin = integrity(process.0).is_none_or(|level| level > own_integrity());
    Program { name, path, admin }
}

fn path_of(process: HANDLE) -> Option<String> {
    let mut text = [0u16; 1024];
    let mut length = text.len() as u32;
    unsafe { QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(text.as_mut_ptr()), &mut length) }.ok()?;
    Some(String::from_utf16_lossy(&text[..length as usize]))
}

fn own_integrity() -> u32 {
    static OWN: OnceLock<u32> = OnceLock::new();
    const MEDIUM: u32 = 0x2000;
    *OWN.get_or_init(|| integrity(unsafe { GetCurrentProcess() }).unwrap_or(MEDIUM))
}

/// How trusted a process is. Windows drops input and messages sent upwards.
fn integrity(process: HANDLE) -> Option<u32> {
    let mut token = HANDLE::default();
    unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) }.ok()?;
    let token = Owned(token);
    // The label is followed by an id of varying length. Eight-byte pieces keep it aligned.
    let mut room = [0u64; 32];
    let mut used = 0;
    let bytes = std::mem::size_of_val(&room) as u32;
    unsafe { GetTokenInformation(token.0, TokenIntegrityLevel, Some(room.as_mut_ptr().cast()), bytes, &mut used) }.ok()?;
    unsafe {
        let label = &*room.as_ptr().cast::<TOKEN_MANDATORY_LABEL>();
        let count = *GetSidSubAuthorityCount(label.Label.Sid);
        Some(*GetSidSubAuthority(label.Label.Sid, u32::from(count).checked_sub(1)?))
    }
}

/// True while the lock screen or a Windows permission prompt has the screen.
pub fn secure_screen() -> bool {
    desktop_with_input().is_none_or(|name| name.eq_ignore_ascii_case("winlogon"))
}

/// True if mouse and keyboard currently go to the desktop Glider lives on.
/// On any other desktop Glider would be typing blindly.
pub fn input_is_ours() -> bool {
    let own = unsafe { GetThreadDesktop(GetCurrentThreadId()) }.ok().and_then(desktop_name);
    own.is_some() && own == desktop_with_input()
}

/// `None` when Windows does not let us look, which it does on its secure desktop.
fn desktop_with_input() -> Option<String> {
    let desktop = unsafe { OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS) }.ok()?;
    let name = desktop_name(desktop);
    let _ = unsafe { CloseDesktop(desktop) };
    name
}

fn desktop_name(desktop: HDESK) -> Option<String> {
    let mut text = [0u16; 128];
    let bytes = std::mem::size_of_val(&text) as u32;
    unsafe { GetUserObjectInformationW(HANDLE(desktop.0), UOI_NAME, Some(text.as_mut_ptr().cast()), bytes, None) }.ok()?;
    let length = text.iter().position(|c| *c == 0).unwrap_or(text.len());
    Some(String::from_utf16_lossy(&text[..length]))
}

/// Text for Windows: 16-bit letters with a zero at the end.
pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_test_knows_its_own_program() {
        let me = program(std::process::id());
        assert!(me.name.starts_with("glider_hands"), "{me:?}");
        assert!(!me.admin && me.path.contains('\\'));
    }

    #[test]
    fn a_process_that_does_not_exist_is_not_mistaken_for_ours() {
        assert_eq!(program(0), Program::default());
        assert!(program(u32::MAX - 3).name.is_empty());
    }

    #[test]
    fn pixels_go_back_to_what_they_were() {
        use windows::Win32::UI::HiDpi::{AreDpiAwarenessContextsEqual, GetThreadDpiAwarenessContext};
        let before = unsafe { GetThreadDpiAwarenessContext() };
        {
            let _real = RealPixels::enter();
            let inside = unsafe { GetThreadDpiAwarenessContext() };
            assert!(unsafe { AreDpiAwarenessContextsEqual(inside, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) }.as_bool());
        }
        assert!(unsafe { AreDpiAwarenessContextsEqual(before, GetThreadDpiAwarenessContext()) }.as_bool());
    }
}
