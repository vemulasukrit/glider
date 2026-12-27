//! A program without a window, together with everything that it starts.
//!
//! The same idea as in the shell tool: a Windows job holds the whole family, so that
//! Stop, or a crash of Glider, leaves nothing running.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, PipeReader, Read};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::time::Duration;

use windows::Win32::Foundation::{HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation, WAIT_OBJECT_0};
use windows::Win32::System::JobObjects::{
    CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
    TerminateJobObject,
};
use windows::Win32::System::Pipes::PeekNamedPipe;
use windows::Win32::System::ProcessStatus::EnumProcesses;
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT,
    GetExitCodeProcess, InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST, OpenProcess, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
    PROC_THREAD_ATTRIBUTE_JOB_LIST, PROCESS_INFORMATION, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    STARTF_USESHOWWINDOW, STARTF_USESTDHANDLES, STARTUPINFOEXW, STARTUPINFOW, UpdateProcThreadAttribute, WaitForSingleObject,
};
use windows::core::{PCWSTR, PWSTR};

pub struct Hidden {
    process: OwnedHandle,
    job: OwnedHandle,
    output: PipeReader,
}

impl Hidden {
    /// Starts `program` in `folder`. `extra` is added to its environment.
    pub fn start(program: &Path, arguments: &[String], folder: &Path, extra: &[(String, OsString)]) -> io::Result<Hidden> {
        let (output, print) = io::pipe()?;
        // A program that asks for typed text gets nothing, instead of waiting forever.
        let nothing = File::open("NUL")?;
        let job = new_job()?;
        let theirs = [handle(&print), handle(&nothing)];
        for handle in theirs {
            // SAFETY: both are open until the end of this function.
            unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT) }.map_err(io_error)?;
        }
        let jobs = [handle(&job)];
        let mut details = Details::new(2)?;
        // Only these two are handed on, not whatever else Glider has open.
        details.add(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &theirs)?;
        // In the job from its first moment on, so nothing it starts can slip away.
        details.add(PROC_THREAD_ATTRIBUTE_JOB_LIST, &jobs)?;
        let start = STARTUPINFOEXW {
            StartupInfo: STARTUPINFOW {
                cb: size_of::<STARTUPINFOEXW>() as u32,
                // Show no window (0), for programs that would open one by themselves.
                dwFlags: STARTF_USESTDHANDLES | STARTF_USESHOWWINDOW,
                wShowWindow: 0,
                hStdInput: theirs[1],
                hStdOutput: theirs[0],
                hStdError: theirs[0],
                ..Default::default()
            },
            lpAttributeList: details.list(),
        };
        let mut line = wide(OsStr::new(&command_line(program, arguments)));
        // Windows takes no longer ones.
        if line.len() > 32_700 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "the command line is too long"));
        }
        let (folder, environment) = (wide(folder.as_os_str()), environment(extra));
        let mut made = PROCESS_INFORMATION::default();
        // Normal priority on purpose. With a lower one, a PC that is busy with something else
        // never gave these programs a turn: they stood still for seven minutes in a test.
        let flags = CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT | EXTENDED_STARTUPINFO_PRESENT;
        // SAFETY: every text ends with a zero, and all that `start` points to is alive.
        // The two new handles are ours to close, which `OwnedHandle` does.
        let process = unsafe {
            let (line, folder) = (PWSTR(line.as_mut_ptr()), PCWSTR(folder.as_ptr()));
            CreateProcessW(None, Some(line), None, None, true, flags, Some(environment.as_ptr().cast()), folder, &start.StartupInfo, &mut made)
                .map_err(io_error)?;
            drop(OwnedHandle::from_raw_handle(made.hThread.0));
            OwnedHandle::from_raw_handle(made.hProcess.0)
        };
        Ok(Hidden { process, job, output })
    }

    /// Hands over what was printed since the last time. Never waits.
    pub fn read(&mut self, mut take: impl FnMut(&[u8])) {
        let mut buffer = [0u8; 16 * 1024];
        for _ in 0..64 {
            let mut ready = 0;
            // SAFETY: only asks how much is there.
            let is_open = unsafe { PeekNamedPipe(handle(&self.output), None, 0, None, Some(&mut ready), None) }.is_ok();
            if !is_open || ready == 0 {
                return;
            }
            match self.output.read(&mut buffer) {
                Ok(length) if length > 0 => take(&buffer[..length]),
                _ => return,
            }
        }
    }

    /// The exit code, as soon as the program has ended. Waits no longer than `limit`.
    pub fn wait(&self, limit: Duration) -> Option<u32> {
        let mut code = 0;
        // SAFETY: the handle is open as long as `self` lives.
        unsafe {
            let ended = WaitForSingleObject(handle(&self.process), limit.as_millis() as u32) == WAIT_OBJECT_0;
            (ended && GetExitCodeProcess(handle(&self.process), &mut code).is_ok()).then_some(code)
        }
    }

    /// Ends the program and everything it has started.
    pub fn end(&self) {
        // SAFETY: the job is open. If this fails, closing it at the end does the same.
        let _ = unsafe { TerminateJobObject(handle(&self.job), 1) };
    }
}

/// Whether a program with this name is running, like "excel".
pub fn is_running(name: &str) -> bool {
    let mut ids = vec![0u32; 8192];
    let mut bytes = 0;
    // SAFETY: Windows writes no more than the length that we give it.
    if unsafe { EnumProcesses(ids.as_mut_ptr(), size_of_val(&ids[..]) as u32, &mut bytes) }.is_err() {
        return false;
    }
    ids.truncate(bytes as usize / size_of::<u32>());
    ids.into_iter().filter_map(|id| open(id)).any(|process| is_called(&process, name))
}

fn open(id: u32) -> Option<OwnedHandle> {
    // SAFETY: the new handle is ours to close, which `OwnedHandle` does.
    unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id).ok().map(|process| OwnedHandle::from_raw_handle(process.0)) }
}

fn is_called(process: &OwnedHandle, name: &str) -> bool {
    let mut path = [0u16; 1024];
    let mut length = path.len() as u32;
    // SAFETY: the buffer is as long as we say.
    if unsafe { QueryFullProcessImageNameW(handle(process), PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut length) }.is_err() {
        return false;
    }
    let path = String::from_utf16_lossy(&path[..length as usize]);
    Path::new(&path).file_stem().is_some_and(|s| s.eq_ignore_ascii_case(name))
}

fn io_error(e: windows::core::Error) -> io::Error {
    // Windows wraps its own error numbers, and only the lower half is the number.
    if e.code().0 as u32 >> 16 == 0x8007 { io::Error::from_raw_os_error(e.code().0 & 0xFFFF) } else { io::Error::other(e.message()) }
}

fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain([0]).collect()
}

fn command_line(program: &Path, arguments: &[String]) -> String {
    let mut line = format!("\"{}\"", program.display());
    for argument in arguments {
        line.push(' ');
        line.push_str(&quoted(argument));
    }
    line
}

/// Packs a text so that a program gets it back as one argument, letter for letter.
pub fn quoted(text: &str) -> String {
    if !text.is_empty() && !text.contains([' ', '\t', '\n', '"']) {
        return text.into();
    }
    let mut out = String::from("\"");
    let mut slashes = 0;
    for c in text.chars() {
        match c {
            '\\' => slashes += 1,
            '"' => {
                // Backslashes only count as special right before a quote.
                out.push_str(&"\\".repeat(slashes + 1));
                slashes = 0;
            }
            _ => slashes = 0,
        }
        out.push(c);
    }
    out.push_str(&"\\".repeat(slashes));
    out.push('"');
    out
}

fn handle(of: &impl AsRawHandle) -> HANDLE {
    HANDLE(of.as_raw_handle())
}

fn new_job() -> io::Result<OwnedHandle> {
    // SAFETY: a new job without a name. The handle is ours to close.
    let job = unsafe { OwnedHandle::from_raw_handle(CreateJobObjectW(None, None).map_err(io_error)?.0) };
    let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: `info` has the type and the length that this question asks for.
    unsafe { SetInformationJobObject(handle(&job), JobObjectExtendedLimitInformation, (&raw const info).cast(), size_of_val(&info) as u32) }.map_err(io_error)?;
    Ok(job)
}

/// The environment of Glider with a few more names, the way Windows wants it: in the
/// order of the names, each entry closed by a zero, and one more zero at the end.
fn environment(extra: &[(String, OsString)]) -> Vec<u16> {
    let mut all: BTreeMap<String, (OsString, OsString)> = BTreeMap::new();
    let extra = extra.iter().map(|(name, value)| (OsString::from(name), value.clone()));
    for (name, value) in std::env::vars_os().chain(extra) {
        all.insert(name.to_string_lossy().to_uppercase(), (name, value));
    }
    let mut out = Vec::new();
    for (mut entry, value) in all.into_values() {
        entry.push("=");
        entry.push(value);
        out.extend(wide(&entry));
    }
    out.push(0);
    out
}

/// The list of extras for a new process. Windows only stores where each one lies, which
/// is why they have to live as long as the list.
struct Details<'a> {
    /// Windows wants this memory lined up like numbers, not like bytes.
    memory: Vec<usize>,
    _values: std::marker::PhantomData<&'a HANDLE>,
}

impl<'a> Details<'a> {
    fn new(count: u32) -> io::Result<Details<'a>> {
        let mut length = 0;
        // SAFETY: the first call only tells the size, the second fills memory of that size.
        unsafe {
            let _ = InitializeProcThreadAttributeList(None, count, None, &mut length);
            let mut memory = vec![0usize; length.div_ceil(size_of::<usize>())];
            let list = LPPROC_THREAD_ATTRIBUTE_LIST(memory.as_mut_ptr().cast());
            InitializeProcThreadAttributeList(Some(list), count, None, &mut length).map_err(io_error)?;
            Ok(Details { memory, _values: std::marker::PhantomData })
        }
    }

    fn list(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        LPPROC_THREAD_ATTRIBUTE_LIST(self.memory.as_mut_ptr().cast())
    }

    fn add(&mut self, what: u32, handles: &'a [HANDLE]) -> io::Result<()> {
        // SAFETY: the list was set up, and the handles outlive it.
        unsafe { UpdateProcThreadAttribute(self.list(), 0, what as usize, Some(handles.as_ptr().cast()), size_of_val(handles), None, None) }.map_err(io_error)
    }
}

impl Drop for Details<'_> {
    fn drop(&mut self) {
        // SAFETY: it was set up in `new` and is not used after this.
        unsafe { DeleteProcThreadAttributeList(self.list()) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_survive_the_trip() {
        assert_eq!(quoted("plain/x"), "plain/x");
        assert_eq!(quoted(""), "\"\"");
        assert_eq!(quoted("a b\\"), "\"a b\\\\\"");
        assert_eq!(quoted(r#"(load "C:/x")"#), r#""(load \"C:/x\")""#);
    }

    #[test]
    fn running_programs_are_found_by_name() {
        let me = std::env::current_exe().unwrap();
        assert!(is_running(&me.file_stem().unwrap().to_string_lossy()) && !is_running("no such program"));
    }
}
