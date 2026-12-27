//! A program without a window, together with everything that it starts.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::File;
use std::io::{self, PipeReader, Read};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::time::Duration;

use windows::Win32::Foundation::{HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation, WAIT_OBJECT_0};
use windows::Win32::System::JobObjects::{
    CreateJobObjectW, JOB_OBJECT_LIMIT, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectBasicProcessIdList,
    JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
};
use windows::Win32::System::Pipes::PeekNamedPipe;
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess,
    InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST, OpenProcess, PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST,
    PROCESS_INFORMATION, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW, STARTF_USESTDHANDLES, STARTUPINFOEXW,
    STARTUPINFOW, UpdateProcThreadAttribute, WaitForSingleObject,
};
use windows::core::{PCWSTR, PWSTR};

use crate::win::{io_error, wide};

pub struct Hidden {
    process: OwnedHandle,
    /// Holds the program and all that it starts. Windows ends them together, even if
    /// Glider itself crashes, because then the job closes too.
    job: OwnedHandle,
    output: PipeReader,
}

impl Hidden {
    /// `line` is a complete command line. `extra` is added to the environment.
    pub fn start(line: &str, folder: &Path, extra: &[(&str, &str)]) -> io::Result<Hidden> {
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
                dwFlags: STARTF_USESTDHANDLES,
                hStdInput: theirs[1],
                hStdOutput: theirs[0],
                hStdError: theirs[0],
                ..Default::default()
            },
            lpAttributeList: details.list(),
        };
        let (mut line, folder, environment) = (wide(line), wide(folder), environment(extra));
        let mut made = PROCESS_INFORMATION::default();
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

    /// Hands over what was printed since the last time. Never waits, and gives a program
    /// that prints without end no chance to keep us here.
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

    /// After the program has ended by itself: what it has started may go on. Somebody who
    /// asks to open Word wants to keep it. Returns the names of what is still running.
    pub fn let_go(self) -> Vec<String> {
        let _ = set_limits(&self.job, JOB_OBJECT_LIMIT(0));
        let mut names: Vec<String> = members(&self.job).into_iter().filter_map(|id| Some(format!("{} ({id})", program_name(id)?))).collect();
        // The empty console that every hidden program gets. It ends on its own.
        names.retain(|name| !name.starts_with("conhost.exe"));
        names
    }
}

fn handle(of: &impl AsRawHandle) -> HANDLE {
    HANDLE(of.as_raw_handle())
}

fn new_job() -> io::Result<OwnedHandle> {
    // SAFETY: a new job without a name. The handle is ours to close.
    let job = unsafe { OwnedHandle::from_raw_handle(CreateJobObjectW(None, None).map_err(io_error)?.0) };
    set_limits(&job, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE)?;
    Ok(job)
}

fn set_limits(job: &OwnedHandle, limits: JOB_OBJECT_LIMIT) -> io::Result<()> {
    let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    info.BasicLimitInformation.LimitFlags = limits;
    let length = size_of_val(&info) as u32;
    // SAFETY: `info` has the type and the length that this question asks for.
    unsafe { SetInformationJobObject(handle(job), JobObjectExtendedLimitInformation, (&raw const info).cast(), length) }.map_err(io_error)
}

/// The numbers of the programs in a job.
fn members(job: &OwnedHandle) -> Vec<u32> {
    // Two counts of four bytes, then the list. Longer lists are cut off, which is fine.
    let mut list = [0usize; 65];
    // SAFETY: the buffer is as long as we say, and wide enough for its first two counts.
    let _ = unsafe { QueryInformationJobObject(Some(handle(job)), JobObjectBasicProcessIdList, list.as_mut_ptr().cast(), size_of_val(&list) as u32, None) };
    let count = (list[0] >> 32).min(list.len() - 1);
    list[1..=count].iter().map(|id| *id as u32).collect()
}

/// "notepad.exe", if the program is still there.
fn program_name(id: u32) -> Option<String> {
    let mut name = [0u16; 1024];
    let mut length = name.len() as u32;
    // SAFETY: the buffer is as long as we say, and the handle is closed at the end.
    unsafe {
        let process = OwnedHandle::from_raw_handle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id).ok()?.0);
        let has_ended = WaitForSingleObject(handle(&process), 0) == WAIT_OBJECT_0;
        if has_ended || QueryFullProcessImageNameW(handle(&process), PROCESS_NAME_WIN32, PWSTR(name.as_mut_ptr()), &mut length).is_err() {
            return None;
        }
    }
    String::from_utf16_lossy(&name[..length as usize]).rsplit('\\').next().map(str::to_string)
}

/// The environment of Glider with a few more names, the way Windows wants it: in the
/// order of the names, each entry closed by a zero, and one more zero at the end.
fn environment(extra: &[(&str, &str)]) -> Vec<u16> {
    let mut all: BTreeMap<String, (OsString, OsString)> = BTreeMap::new();
    let extra = extra.iter().map(|(name, value)| (OsString::from(name), OsString::from(value)));
    for (name, value) in std::env::vars_os().chain(extra) {
        all.insert(name.to_string_lossy().to_uppercase(), (name, value));
    }
    let mut out = Vec::new();
    for (mut entry, value) in all.into_values() {
        entry.push("=");
        entry.push(value);
        out.extend(wide(entry));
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
    use std::time::Instant;

    fn all(program: &mut Hidden) -> String {
        let mut out = Vec::new();
        while program.wait(Duration::from_millis(5)).is_none() {
            program.read(|bytes| out.extend_from_slice(bytes));
        }
        program.read(|bytes| out.extend_from_slice(bytes));
        String::from_utf8_lossy(&out).into_owned()
    }

    #[test]
    fn output_folder_and_environment_arrive() {
        let temp = crate::testing::Folder::new();
        let mut program = Hidden::start("cmd /d /c echo %GLIDER_WORD%& cd& echo wrong 1>&2& exit 7", temp.path(), &[("GLIDER_WORD", "hello")]).unwrap();
        let text = all(&mut program);
        assert_eq!(text, format!("hello\r\n{}\r\nwrong \r\n", temp.path().display()));
        assert_eq!(program.wait(Duration::ZERO), Some(7));
        assert_eq!(program.let_go(), Vec::<String>::new());
    }

    #[test]
    fn nobody_waits_for_typed_text() {
        let started = Instant::now();
        let mut program = Hidden::start("cmd /d /c pause", &std::env::temp_dir(), &[]).unwrap();
        all(&mut program);
        assert!(started.elapsed() < Duration::from_secs(20));
    }

    #[test]
    fn the_whole_family_ends() {
        let mut program = Hidden::start("cmd /d /c echo up& ping -n 60 127.0.0.1", &std::env::temp_dir(), &[]).unwrap();
        // Waits until the second program is there too.
        let started = Instant::now();
        let family = loop {
            let family: Vec<u32> = members(&program.job).into_iter().filter(|id| program_name(*id).is_some_and(|n| n.eq_ignore_ascii_case("ping.exe"))).collect();
            if !family.is_empty() || started.elapsed() > Duration::from_secs(30) {
                break family;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(family.len(), 1);
        program.end();
        assert_eq!(program.wait(Duration::from_secs(10)), Some(1));
        let gone = (0..1000).any(|_| {
            std::thread::sleep(Duration::from_millis(5));
            program_name(family[0]).is_none()
        });
        assert!(gone);
        program.read(|_| {});
    }

    #[test]
    fn a_missing_program_or_folder_is_an_error() {
        assert!(Hidden::start("glider-no-such-program.exe", &std::env::temp_dir(), &[]).is_err());
        assert!(Hidden::start("cmd /d /c exit", Path::new(r"C:\zz_not_there"), &[]).is_err());
    }
}
