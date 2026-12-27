//! Whose program is it? Programs that Windows starts for a script are outside of its job, so
//! Glider has to end them itself, and must never end one of the user.
//!
//! So nothing is ended because of its name or because it is new. The program has to say through
//! its own door which process it is, and that process has to look like one that Windows started
//! for a script just now. In doubt it is left alone: a hidden program too many costs some memory,
//! a closed one costs the user his work.

use std::ffi::c_void;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;

use windows::Win32::Foundation::{FILETIME, HANDLE, HWND, LPARAM, RECT};
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows::Win32::System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, TerminateProcess};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible};
use windows::core::BOOL;

/// One running program, as far as it matters here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Process {
    pub id: u32,
    /// When it began, in the time of Windows. Together with the number this is one process and no
    /// other, because Windows uses numbers again.
    pub started: u64,
    /// Started by the service of Windows that opens programs for scripts, not by a click.
    pub is_for_scripts: bool,
    /// It has a window that the user can see.
    pub has_window: bool,
}

impl Process {
    fn is(&self, other: &Process) -> bool {
        (self.id, self.started) == (other.id, other.started)
    }
}

/// What has to be known from Windows. Tests bring their own lists.
pub trait World: Send + Sync {
    /// Every process with this name, like "excel". Nothing if Windows does not say.
    fn list(&self, name: &str) -> Option<Vec<Process>>;
    fn now(&self) -> u64;
    /// The process that a window belongs to.
    fn behind(&self, window: isize) -> Option<u32>;
    /// Ends exactly this process, if it still has no window that the user can see.
    fn end(&self, process: &Process) -> bool;
}

/// The process with this number, if it is certain that it was started for our script. `before` is
/// the list from right before the script began, at the time `since`.
pub fn ours<'a>(id: u32, before: &[Process], since: u64, now: &'a [Process]) -> Option<&'a Process> {
    let it = now.iter().find(|p| p.id == id)?;
    let is_new = it.started >= since && !before.iter().any(|b| b.is(it));
    (is_new && it.is_for_scripts && !it.has_window).then_some(it)
}

/// Whether a process that is ours may be ended. The user can have taken it over meanwhile: a file
/// that he opens may land in the hidden Excel, which then shows itself.
pub fn may_end(ours: &Process, now: &[Process]) -> bool {
    now.iter().any(|p| p.is(ours) && !p.has_window)
}

/// The real PC.
pub struct Windows;

impl World for Windows {
    fn list(&self, name: &str) -> Option<Vec<Process>> {
        let all = snapshot()?;
        let seen = with_windows()?;
        let is_service = |id: u32| all.iter().any(|e| e.id == id && e.is_called("svchost"));
        let about = |e: &Entry| Some(Process { id: e.id, started: started(&open(e.id, false)?)?, is_for_scripts: is_service(e.parent), has_window: seen.contains(&e.id) });
        // One that ended meanwhile, or that belongs to somebody else, is not in the list and so
        // never counts as ours.
        Some(all.iter().filter(|e| e.is_called(name)).filter_map(about).collect())
    }

    fn now(&self) -> u64 {
        // SAFETY: only reads the clock.
        number(unsafe { GetSystemTimeAsFileTime() })
    }

    fn behind(&self, window: isize) -> Option<u32> {
        let mut id = 0;
        // SAFETY: a number that is no window is answered with zero.
        unsafe { GetWindowThreadProcessId(HWND(window as *mut c_void), Some(&mut id)) };
        (id != 0).then_some(id)
    }

    fn end(&self, process: &Process) -> bool {
        // As long as this is open, Windows does not give the number to anybody else.
        let Some(it) = open(process.id, true) else { return false };
        let is_it = started(&it) == Some(process.started);
        let is_hidden = with_windows().is_some_and(|seen| !seen.contains(&process.id));
        // SAFETY: the handle is open, and was opened with the right to do this.
        is_it && is_hidden && unsafe { TerminateProcess(HANDLE(it.as_raw_handle()), 1) }.is_ok()
    }
}

fn open(id: u32, to_end: bool) -> Option<OwnedHandle> {
    let rights = if to_end { PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE } else { PROCESS_QUERY_LIMITED_INFORMATION };
    // SAFETY: the new handle is ours to close, which `OwnedHandle` does.
    unsafe { OpenProcess(rights, false, id).ok().map(|process| OwnedHandle::from_raw_handle(process.0)) }
}

fn number(time: FILETIME) -> u64 {
    u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime)
}

fn started(process: &OwnedHandle) -> Option<u64> {
    let [mut start, mut end, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: the handle is open, and the four times are ours.
    unsafe { GetProcessTimes(HANDLE(process.as_raw_handle()), &mut start, &mut end, &mut kernel, &mut user) }.ok()?;
    Some(number(start))
}

/// The numbers of all processes with a window that the user can see. Nothing if Windows does not
/// say, and then nobody may be ended.
fn with_windows() -> Option<Vec<u32>> {
    unsafe extern "system" fn found(window: HWND, out: LPARAM) -> BOOL {
        // SAFETY: `out` is the list below, which lives longer than the search.
        let out = unsafe { &mut *(out.0 as *mut Vec<u32>) };
        let (mut place, mut id) = (RECT::default(), 0);
        // SAFETY: only asks about a window that Windows has just named.
        unsafe {
            // If its size is not known, it counts as one that can be seen.
            let is_empty = GetWindowRect(window, &mut place).is_ok() && (place.right <= place.left || place.bottom <= place.top);
            if IsWindowVisible(window).as_bool() && !is_empty {
                GetWindowThreadProcessId(window, Some(&mut id));
                out.push(id);
            }
        }
        true.into()
    }
    let mut out: Vec<u32> = Vec::new();
    // SAFETY: the list lives until the end of the search.
    unsafe { EnumWindows(Some(found), LPARAM(&raw mut out as isize)) }.ok()?;
    Some(out)
}

/// One line of the list of processes, the way Windows writes it (PROCESSENTRY32W). Written down
/// here because the shared list of Windows features does not have it.
#[repr(C)]
struct Entry {
    size: u32,
    usage: u32,
    id: u32,
    heap: usize,
    module: u32,
    threads: u32,
    parent: u32,
    priority: i32,
    flags: u32,
    file: [u16; 260],
}

impl Entry {
    fn is_called(&self, name: &str) -> bool {
        let end = self.file.iter().position(|c| *c == 0).unwrap_or(self.file.len());
        Path::new(&String::from_utf16_lossy(&self.file[..end])).file_stem().is_some_and(|s| s.eq_ignore_ascii_case(name))
    }
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateToolhelp32Snapshot(flags: u32, process: u32) -> *mut c_void;
    fn Process32FirstW(list: *mut c_void, entry: *mut Entry) -> i32;
    fn Process32NextW(list: *mut c_void, entry: *mut Entry) -> i32;
}

/// All processes of this moment.
fn snapshot() -> Option<Vec<Entry>> {
    const PROCESSES: u32 = 2;
    let empty = || Entry { size: size_of::<Entry>() as u32, usage: 0, id: 0, heap: 0, module: 0, threads: 0, parent: 0, priority: 0, flags: 0, file: [0; 260] };
    // SAFETY: the list is closed by `OwnedHandle`, and every entry says its own size.
    unsafe {
        let list = CreateToolhelp32Snapshot(PROCESSES, 0);
        if list.is_null() || list as isize == -1 {
            return None;
        }
        let list = OwnedHandle::from_raw_handle(list);
        let mut out = Vec::new();
        let mut entry = empty();
        let mut more = Process32FirstW(list.as_raw_handle(), &mut entry);
        while more != 0 {
            out.push(std::mem::replace(&mut entry, empty()));
            more = Process32NextW(list.as_raw_handle(), &mut entry);
        }
        (!out.is_empty()).then_some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn process(id: u32, started: u64) -> Process {
        Process { id, started, is_for_scripts: true, has_window: false }
    }

    #[test]
    fn only_what_was_started_for_the_script_is_ours() {
        let users = Process { is_for_scripts: false, has_window: true, ..process(10, 50) };
        let before = [users.clone(), process(11, 60)];
        let fresh = process(20, 105);
        let now = [users.clone(), process(11, 60), fresh.clone()];
        assert_eq!(ours(20, &before, 100, &now), Some(&fresh));
        // The program handed out the window that the user had open already.
        assert_eq!(ours(10, &before, 100, &now), None);
        // The hidden one of somebody else's script, from before.
        assert_eq!(ours(11, &before, 100, &now), None);
        // It says a number that nobody has.
        assert_eq!(ours(99, &before, 100, &now), None);
        // The number of a program that has ended is used again.
        assert_eq!(ours(11, &before, 100, &[process(11, 130)]), Some(&process(11, 130)));
    }

    #[test]
    fn what_the_user_opens_at_that_moment_is_never_ours() {
        // Ours and his, both new. Only the number that the program itself gave counts.
        let his = Process { is_for_scripts: false, ..process(30, 110) };
        let now = [process(20, 105), his.clone()];
        assert_eq!(ours(20, &[], 100, &now).map(|p| p.id), Some(20));
        // Its window is not there yet, and the program handed it out to us. A click started it.
        assert_eq!(ours(30, &[], 100, &now), None);
        // The same with a window, however it was started.
        assert_eq!(ours(30, &[], 100, &[Process { has_window: true, ..process(30, 110) }]), None);
        // Older than the script, but missing in the first list.
        assert_eq!(ours(30, &[], 100, &[process(30, 99)]), None);
    }

    #[test]
    fn a_program_that_the_user_took_over_is_left_alone() {
        let ours = process(20, 105);
        assert!(may_end(&ours, &[process(20, 105)]));
        assert!(!may_end(&ours, &[Process { has_window: true, ..process(20, 105) }]));
        assert!(!may_end(&ours, &[process(20, 300)]), "another program with the same number");
        assert!(!may_end(&ours, &[]));
    }

    #[test]
    fn the_real_list_tells_who_started_it() {
        let since = Windows.now();
        let mut child = std::process::Command::new(r"C:\Windows\System32\PING.EXE").args(["-n", "60", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        let now = Windows.list("ping").unwrap();
        let it = now.iter().find(|p| p.id == child.id()).unwrap().clone();
        assert!(it.started >= since && !it.has_window && !it.is_for_scripts, "{it:?}");
        assert_eq!(ours(it.id, &[], since, &now), None, "this test started it, not the service for scripts");
        assert!(!Windows.end(&Process { started: it.started + 1, ..it.clone() }), "only this very process");
        assert!(child.try_wait().unwrap().is_none());
        assert!(Windows.end(&it));
        assert_eq!(child.wait().unwrap().code(), Some(1));
        assert_eq!(Windows.behind(0), None);
        // Only looks. On a PC with a user, the desktop and its taskbar can be seen.
        if let Some(desktop) = Windows.list("explorer").unwrap().iter().find(|p| p.has_window) {
            assert_eq!(ours(desktop.id, &[], 0, &Windows.list("explorer").unwrap()), None);
        }
        assert!(Windows.list("RuntimeBroker").unwrap().iter().all(|p| p.is_for_scripts));
    }
}
