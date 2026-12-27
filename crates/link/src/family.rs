//! A program with everything it has started, so that all of it can be ended together.
//!
//! What the user can see is spared. When an agent opens an editor for the user, that
//! editor is the user's from then on, and ending it could cost them their work.

use std::collections::HashSet;
use std::ffi::c_void;
use std::io;
use std::os::windows::io::{AsRawHandle, BorrowedHandle, FromRawHandle, OwnedHandle};

use windows::Win32::Foundation::{ERROR_MORE_DATA, HANDLE, HWND, LPARAM, WAIT_OBJECT_0};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob, JOB_OBJECT_LIMIT, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK, JOBOBJECT_BASIC_PROCESS_ID_LIST, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectBasicProcessIdList,
    JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
};
use windows::Win32::System::Threading::{
    GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, TerminateProcess, WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, IsWindowVisible};
use windows::core::BOOL;

// Not in the list of Windows parts that all of Glider shares. Adding a whole part there
// for one function would make everybody build the Windows crate again.
windows::core::link!("ntdll.dll" "system" fn NtQueryInformationProcess(process: HANDLE, what: i32, into: *mut c_void, size: u32, used: *mut u32) -> i32);

/// A program that keeps starting others while it is being ended is not chased for ever.
const ROUNDS: usize = 5;

pub struct Family {
    program: OwnedHandle,
    /// The program and everything it has started.
    all: OwnedHandle,
    /// Only the program itself. Windows ends it when this closes, so even if Glider
    /// crashes no agent goes on working, and costing money, unseen.
    _head: OwnedHandle,
}

impl Family {
    /// Must be called before the program has started anything.
    pub fn of(program: BorrowedHandle<'_>) -> io::Result<Family> {
        let all = job(JOB_OBJECT_LIMIT::default())?;
        // The second lies inside the first. What the program starts falls out of the
        // second, but never out of the first.
        let head = job(JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK)?;
        for job in [&all, &head] {
            // SAFETY: both handles are open.
            unsafe { AssignProcessToJobObject(raw(job), HANDLE(program.as_raw_handle()))? };
        }
        Ok(Family { program: program.try_clone_to_owned()?, all, _head: head })
    }

    /// Whether the program itself has come to a bad end. What it has started may go on.
    pub fn has_failed(&self) -> bool {
        let mut code = 0;
        // SAFETY: the handle is open, and `code` outlives the call. With no time to wait,
        // the first one only looks.
        let ended = unsafe {
            WaitForSingleObject(raw(&self.program), 0) == WAIT_OBJECT_0 && GetExitCodeProcess(raw(&self.program), &mut code).is_ok()
        };
        ended && code != 0
    }

    /// Whether nobody is left, neither the program nor anything it has started.
    pub fn is_gone(&self) -> bool {
        self.members().is_empty()
    }

    /// Ends all of them now, except for the apps the user can see.
    pub fn end(&self) {
        for _ in 0..ROUNDS {
            let members = self.members();
            let spared = spared(&members);
            if spared.is_empty() {
                // All in one go, so that nobody can slip away.
                // SAFETY: the handle is open.
                let _ = unsafe { TerminateJobObject(raw(&self.all), 1) };
                return;
            }
            let rest: Vec<u32> = members.into_iter().filter(|id| !spared.contains(id)).collect();
            if rest.is_empty() {
                return;
            }
            rest.into_iter().for_each(|id| self.end_one(id));
        }
    }

    fn members(&self) -> Vec<u32> {
        let mut room = 2048;
        loop {
            // Whole numbers of eight bytes, so that Windows' structure may start in it.
            let mut list = vec![0u64; room];
            // SAFETY: the size is that of the list, which outlives everything read from it.
            // Windows fills in no more numbers than it says it did.
            let got = unsafe {
                let size = size_of_val(&list[..]) as u32;
                QueryInformationJobObject(Some(raw(&self.all)), JobObjectBasicProcessIdList, list.as_mut_ptr().cast(), size, None).map(|()| {
                    let list = list.as_ptr().cast::<JOBOBJECT_BASIC_PROCESS_ID_LIST>();
                    let first = (&raw const (*list).ProcessIdList).cast::<usize>();
                    std::slice::from_raw_parts(first, (*list).NumberOfProcessIdsInList as usize).iter().map(|id| *id as u32).collect()
                })
            };
            match got {
                Ok(members) => return members,
                Err(e) if e.code() == ERROR_MORE_DATA.to_hresult() && room < 1_000_000 => room *= 8,
                Err(_) => return Vec::new(),
            }
        }
    }

    fn end_one(&self, id: u32) {
        let Some(process) = open(id) else { return };
        let mut member = BOOL(0);
        // SAFETY: the handles are open, and `member` outlives the call.
        unsafe {
            // It may have ended, and its number may belong to somebody else by now.
            if IsProcessInJob(raw(&process), Some(raw(&self.all)), &mut member).is_ok() && member.as_bool() {
                let _ = TerminateProcess(raw(&process), 1);
            }
        }
    }
}

fn job(limits: JOB_OBJECT_LIMIT) -> io::Result<OwnedHandle> {
    let mut about = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    about.BasicLimitInformation.LimitFlags = limits;
    // SAFETY: the handle is new and ours to close, and `about` outlives the call.
    unsafe {
        let job = OwnedHandle::from_raw_handle(CreateJobObjectW(None, None)?.0);
        SetInformationJobObject(raw(&job), JobObjectExtendedLimitInformation, (&raw const about).cast(), size_of_val(&about) as u32)?;
        Ok(job)
    }
}

/// The members the user can see, and everything those have started: the pages of a
/// browser have no window of their own.
fn spared(members: &[u32]) -> HashSet<u32> {
    let mut spared = on_screen();
    spared.retain(|id| members.contains(id));
    if spared.is_empty() {
        return spared;
    }
    let started_by: Vec<(u32, u32)> = members.iter().filter_map(|id| Some((*id, parent(*id)?))).collect();
    loop {
        let more: Vec<u32> = started_by.iter().filter(|(id, by)| spared.contains(by) && !spared.contains(id)).map(|(id, _)| *id).collect();
        if more.is_empty() {
            return spared;
        }
        spared.extend(more);
    }
}

/// Every process that has a window which is not hidden.
fn on_screen() -> HashSet<u32> {
    unsafe extern "system" fn note(window: HWND, found: LPARAM) -> BOOL {
        // SAFETY: `found` is the set below, which lives until EnumWindows has returned.
        unsafe {
            if IsWindowVisible(window).as_bool() {
                let mut id = 0;
                GetWindowThreadProcessId(window, Some(&mut id));
                (*(found.0 as *mut HashSet<u32>)).insert(id);
            }
        }
        true.into()
    }
    let mut found = HashSet::new();
    // It fails only where there is no desktop, and then nobody sees anything.
    // SAFETY: see above.
    let _ = unsafe { EnumWindows(Some(note), LPARAM(&raw mut found as isize)) };
    found
}

fn parent(id: u32) -> Option<u32> {
    let process = open(id)?;
    // Six numbers, each in the space of a pointer. The last one is what we look for.
    let mut about = [0usize; 6];
    // SAFETY: `about` is as long as we say and outlives the call.
    let status = unsafe { NtQueryInformationProcess(raw(&process), 0, about.as_mut_ptr().cast(), size_of_val(&about) as u32, std::ptr::null_mut()) };
    (status >= 0).then_some(about[5] as u32)
}

fn open(id: u32) -> Option<OwnedHandle> {
    // SAFETY: the handle is new and ours to close.
    unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE, false, id).ok().map(|h| OwnedHandle::from_raw_handle(h.0)) }
}

fn raw(handle: &OwnedHandle) -> HANDLE {
    HANDLE(handle.as_raw_handle())
}
