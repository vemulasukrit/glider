//! Makes the place where the checks run, and starts them there.

use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation, WAIT_OBJECT_0};
use windows::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE};
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::System::Threading::*;
use windows_core::{HSTRING, PCWSTR, PWSTR};

const LONGEST_MS: u32 = 900_000;
const EVERYTHING: u32 = 0x1000_0000; // GENERIC_ALL

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// A desktop nobody ever sees, next to the user's. Windows behave there as always.
    HiddenDesktop,
    /// Where the user works, with the user's mouse and keyboard.
    RealDesktop,
}

/// Runs these checks and returns how many failed.
pub fn run_at(place: Place, checks: &[&str]) -> u32 {
    match place {
        Place::RealDesktop => start_on("WinSta0\\Default", checks),
        Place::HiddenDesktop => {
            let name = format!("glider-hands-checks-{}", std::process::id());
            let desktop = unsafe { CreateDesktopW(&HSTRING::from(&name), PCWSTR::null(), None, DESKTOP_CONTROL_FLAGS(0), EVERYTHING, None) };
            let desktop = desktop.expect("a desktop can be made");
            let failed = start_on(&format!("WinSta0\\{name}"), checks);
            let _ = unsafe { CloseDesktop(desktop) };
            failed
        }
    }
}

/// Runs this program again on the named desktop and waits for it.
fn start_on(desktop: &str, checks: &[&str]) -> u32 {
    let me = std::env::current_exe().expect("this program has a path");
    let line = format!("\"{}\" --inside {}", me.display(), checks.join(" "));
    let all = checks.len() as u32;
    let Some(run) = Tied::start(&line, Some(desktop), Clipboard::Unreadable) else {
        println!("the checks could not be started");
        return all;
    };
    run.wait(LONGEST_MS).unwrap_or_else(|| {
        println!("the checks took too long and were ended");
        all
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Clipboard {
    AsUsual,
    /// What the user has copied is none of these checks' business. Windows would still
    /// let a program empty the clipboard, but Glider never does that with what it could
    /// not read, which has a test of its own.
    Unreadable,
}

/// A program that ends, together with everything it started, when this goes out of scope,
/// however that happens.
pub struct Tied {
    process: HANDLE,
    job: HANDLE,
}

// SAFETY: these handles are numbers that any thread may use.
unsafe impl Send for Tied {}

impl Tied {
    pub fn start(line: &str, desktop: Option<&str>, clipboard: Clipboard) -> Option<Tied> {
        let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let (mut line, mut desktop) = (wide(line), desktop.map(wide));
        let shares_output = clipboard == Clipboard::Unreadable;
        let start = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            lpDesktop: desktop.as_mut().map_or(PWSTR::null(), |d| PWSTR(d.as_mut_ptr())),
            dwFlags: if shares_output { STARTF_USESTDHANDLES } else { STARTUPINFOW_FLAGS(0) },
            hStdOutput: inherited(unsafe { GetStdHandle(STD_OUTPUT_HANDLE) }.unwrap_or_default()),
            hStdError: inherited(unsafe { GetStdHandle(STD_ERROR_HANDLE) }.unwrap_or_default()),
            ..Default::default()
        };
        let how = CREATE_SUSPENDED | CREATE_NO_WINDOW | if shares_output { PROCESS_CREATION_FLAGS(0) } else { CREATE_BREAKAWAY_FROM_JOB };
        let mut child = PROCESS_INFORMATION::default();
        unsafe {
            CreateProcessW(PCWSTR::null(), Some(PWSTR(line.as_mut_ptr())), None, None, shares_output, how, None, PCWSTR::null(), &start, &mut child).ok()?;
            let tied = Tied { process: child.hProcess, job: job_with(clipboard) };
            let is_tied = AssignProcessToJobObject(tied.job, child.hProcess).is_ok();
            if is_tied {
                ResumeThread(child.hThread);
            } else {
                let _ = TerminateProcess(child.hProcess, 1);
            }
            let _ = CloseHandle(child.hThread);
            is_tied.then_some(tied)
        }
    }

    /// Its exit code. `None` if it takes longer.
    pub fn wait(&self, longest_ms: u32) -> Option<u32> {
        let mut code = 0;
        let ended = unsafe { WaitForSingleObject(self.process, longest_ms) } == WAIT_OBJECT_0;
        (ended && unsafe { GetExitCodeProcess(self.process, &mut code) }.is_ok()).then_some(code)
    }
}

impl Drop for Tied {
    fn drop(&mut self) {
        // Closing the job would end them as well, but then nobody could tell when that is done.
        let _ = unsafe { TerminateJobObject(self.job, 1) };
        for _ in 0..200 {
            if still_running(self.job) == 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        for handle in [self.job, self.process] {
            let _ = unsafe { CloseHandle(handle) };
        }
    }
}

pub fn is_running(pid: u32) -> bool {
    const STILL_ACTIVE: u32 = 259;
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return false };
        let mut code = 0;
        let known = GetExitCodeProcess(process, &mut code);
        let _ = CloseHandle(process);
        known.is_ok() && code == STILL_ACTIVE
    }
}

/// How many processes of a job have not ended yet.
fn still_running(job: HANDLE) -> u32 {
    let mut about = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
    let size = size_of_val(&about) as u32;
    let known = unsafe { QueryInformationJobObject(Some(job), JobObjectBasicAccountingInformation, (&raw mut about).cast(), size, None) };
    if known.is_ok() { about.ActiveProcesses } else { 0 }
}

fn inherited(handle: HANDLE) -> HANDLE {
    let _ = unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT) };
    handle
}

/// A job that ends every process in it once nobody holds it any more. The browser needs
/// one of its own, because its own guards do not work in one that closes something off.
unsafe fn job_with(clipboard: Clipboard) -> HANDLE {
    let may_leave = if clipboard == Clipboard::Unreadable { JOB_OBJECT_LIMIT_BREAKAWAY_OK } else { JOB_OBJECT_LIMIT(0) };
    let limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION {
        BasicLimitInformation: JOBOBJECT_BASIC_LIMIT_INFORMATION {
            LimitFlags: JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | may_leave,
            ..Default::default()
        },
        ..Default::default()
    };
    unsafe {
        let job = CreateJobObjectW(None, PCWSTR::null()).expect("a job can be made");
        SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size_of_val(&limits) as u32)
            .expect("the job takes its limits");
        if clipboard == Clipboard::Unreadable {
            let closed = JOBOBJECT_BASIC_UI_RESTRICTIONS { UIRestrictionsClass: JOB_OBJECT_UILIMIT_READCLIPBOARD | JOB_OBJECT_UILIMIT_WRITECLIPBOARD };
            SetInformationJobObject(job, JobObjectBasicUIRestrictions, (&raw const closed).cast(), size_of_val(&closed) as u32)
                .expect("the clipboard can be closed off");
        }
        job
    }
}
