//! A program that wants a real console gets one that nobody sees: Glider types into it and reads what it draws.

use std::ffi::{OsStr, c_void};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsHandle, FromRawHandle, OwnedHandle};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use windows::Win32::Foundation::HANDLE;
use windows::core::BOOL;

use crate::family::Family;

/// So much of what it drew last is kept.
const MEMORY: usize = 64 * 1024;
const SIZE: u32 = 110 | (30 << 16);
const SUSPENDED: u32 = 0x4;
const UNICODE_ENVIRONMENT: u32 = 0x400;
const EXTENDED: u32 = 0x8_0000;
const PSEUDO_CONSOLE: usize = 0x20016;
/// Without it the program would inherit Glider's own pipes instead of the console's.
const NO_HANDLES: u32 = 0x100;
/// Somebody waits for every word it writes, also while other programs keep the whole processor busy.
const ABOVE_NORMAL: u32 = 0x8000;

#[repr(C)]
struct Startup {
    size: u32,
    _names: [*mut u16; 3],
    _place: [u32; 7],
    flags: u32,
    _show: [u16; 2],
    _more: *mut u8,
    _handles: [HANDLE; 3],
    list: *mut c_void,
}

#[repr(C)]
struct Process {
    process: HANDLE,
    thread: HANDLE,
    _ids: [u32; 2],
}

// See `family.rs` for why these are not taken from the shared list of Windows parts.
windows::core::link!("kernel32.dll" "system" fn CreatePseudoConsole(size: u32, input: HANDLE, output: HANDLE, flags: u32, made: *mut *mut c_void) -> i32);
windows::core::link!("kernel32.dll" "system" fn ClosePseudoConsole(console: *mut c_void));
windows::core::link!("kernel32.dll" "system" fn CreatePipe(read: *mut HANDLE, write: *mut HANDLE, security: *const c_void, size: u32) -> BOOL);
windows::core::link!("kernel32.dll" "system" fn InitializeProcThreadAttributeList(list: *mut c_void, count: u32, flags: u32, size: *mut usize) -> BOOL);
windows::core::link!("kernel32.dll" "system" fn UpdateProcThreadAttribute(list: *mut c_void, flags: u32, what: usize, value: *const c_void, size: usize, before: *mut c_void, returned: *mut usize) -> BOOL);
windows::core::link!("kernel32.dll" "system" fn DeleteProcThreadAttributeList(list: *mut c_void));
windows::core::link!("kernel32.dll" "system" fn CreateProcessW(program: *const u16, line: *mut u16, process: *const c_void, thread: *const c_void, inherit: BOOL, flags: u32, environment: *const u16, folder: *const u16, startup: *const Startup, made: *mut Process) -> BOOL);
windows::core::link!("kernel32.dll" "system" fn ResumeThread(thread: HANDLE) -> u32);

/// What to start, and with what.
#[derive(Clone, Debug, Default)]
pub struct Hidden {
    pub path: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    /// Names that begin like this are not inherited from us.
    pub without: &'static str,
    pub folder: PathBuf,
}

/// The running program. Dropping it ends it.
pub struct Console {
    family: Family,
    console: *mut c_void,
    keys: File,
    drawn: Arc<Mutex<Vec<u8>>>,
}

// SAFETY: the console is only a number for Windows, which any thread may use.
unsafe impl Send for Console {}

impl Hidden {
    pub fn start(&self) -> io::Result<Console> {
        let (in_read, keys) = pipe()?;
        let (screen, out_write) = pipe()?;
        let mut console = std::ptr::null_mut();
        // SAFETY: the handles are open, and `console` outlives the call.
        let made = unsafe { CreatePseudoConsole(SIZE, raw(&in_read), raw(&out_write), 0, &mut console) };
        if made < 0 {
            return Err(io::Error::other("Windows gave no hidden console"));
        }
        // From here on the console is closed on every way out.
        let started = self.start_in(console);
        // Its ends belong to the console now. While we held them we would never hear that it is over.
        drop((in_read, out_write));
        let family = match started {
            Ok(family) => family,
            Err(e) => {
                // SAFETY: it was just made.
                unsafe { ClosePseudoConsole(console) };
                return Err(e);
            }
        };
        let drawn = Arc::<Mutex<Vec<u8>>>::default();
        let (mut screen, into) = (File::from(screen), drawn.clone());
        std::thread::Builder::new().name("glider console".into()).spawn(move || {
            let mut some = [0; 8192];
            while let Ok(n @ 1..) = screen.read(&mut some) {
                let mut all = into.lock().unwrap_or_else(PoisonError::into_inner);
                all.extend_from_slice(&some[..n]);
                let old = all.len().saturating_sub(MEMORY);
                all.drain(..old);
            }
        })?;
        Ok(Console { family, console, keys: File::from(keys), drawn })
    }

    fn start_in(&self, console: *mut c_void) -> io::Result<Family> {
        let mut size = 0;
        // SAFETY: the first call only asks for the size. The list has it, starts at a whole number of eight bytes, and
        // like all other things here outlives the calls. The new handles are ours to close.
        unsafe {
            let _ = InitializeProcThreadAttributeList(std::ptr::null_mut(), 1, 0, &mut size);
            let mut room = vec![0u64; size.div_ceil(8)];
            let list = room.as_mut_ptr().cast::<c_void>();
            done(InitializeProcThreadAttributeList(list, 1, 0, &mut size))?;
            let mut startup: Startup = std::mem::zeroed();
            startup.size = size_of::<Startup>() as u32;
            startup.flags = NO_HANDLES;
            startup.list = list;
            let mut made: Process = std::mem::zeroed();
            let (path, mut line, folder) = (wide(self.path.as_os_str()), wide(OsStr::new(&self.line())), wide(self.folder.as_os_str()));
            let environment = self.environment();
            let started = done(UpdateProcThreadAttribute(list, 0, PSEUDO_CONSOLE, console, size_of::<*mut c_void>(), std::ptr::null_mut(), std::ptr::null_mut())).and_then(|()| {
                let flags = EXTENDED | UNICODE_ENVIRONMENT | SUSPENDED | ABOVE_NORMAL;
                done(CreateProcessW(path.as_ptr(), line.as_mut_ptr(), std::ptr::null(), std::ptr::null(), false.into(), flags, environment.as_ptr(), folder.as_ptr(), &startup, &mut made))
            });
            DeleteProcThreadAttributeList(list);
            started?;
            let (process, thread) = (OwnedHandle::from_raw_handle(made.process.0), OwnedHandle::from_raw_handle(made.thread.0));
            // It sleeps until it is in its family, so it can never be left behind.
            let family = Family::of(process.as_handle())?;
            ResumeThread(raw(&thread));
            Ok(family)
        }
    }

    fn line(&self) -> String {
        let all = std::iter::once(self.path.to_string_lossy().into_owned()).chain(self.args.iter().cloned());
        all.map(|a| quoted(&a)).collect::<Vec<_>>().join(" ")
    }

    fn environment(&self) -> Vec<u16> {
        let ours = std::env::vars_os().filter(|(name, _)| {
            let name = name.to_string_lossy().to_ascii_uppercase();
            (self.without.is_empty() || !name.starts_with(self.without)) && !self.env.iter().any(|(n, _)| n.eq_ignore_ascii_case(&name))
        });
        let mut all: Vec<_> = ours.chain(self.env.iter().map(|(n, v)| (n.into(), v.into()))).collect();
        // Windows wants them in order.
        all.sort_by_key(|(name, _)| name.to_string_lossy().to_ascii_uppercase());
        let mut out = Vec::new();
        for (name, value) in all {
            out.extend(name.encode_wide().chain([u16::from(b'=')]).chain(value.encode_wide()).chain([0]));
        }
        out.push(0);
        out
    }
}

impl Console {
    pub fn press(&mut self, keys: &str) -> io::Result<()> {
        self.keys.write_all(keys.as_bytes())
    }

    /// What it drew since the last call, without colours and movements.
    pub fn drawn(&self) -> String {
        let new = std::mem::take(&mut *self.drawn.lock().unwrap_or_else(PoisonError::into_inner));
        without_codes(&String::from_utf8_lossy(&new))
    }

    pub fn is_gone(&self) -> bool {
        self.family.is_gone()
    }
}

impl Drop for Console {
    fn drop(&mut self) {
        self.family.end();
        // SAFETY: it is closed only here. The reading thread takes what is left, so this does not wait for it.
        unsafe { ClosePseudoConsole(self.console) };
    }
}

/// Escape codes begin with ESC. "Move right" stands for spaces.
fn without_codes(text: &str) -> String {
    let (mut out, mut rest) = (String::new(), text.chars().peekable());
    while let Some(c) = rest.next() {
        if c != '\x1b' {
            out.push(c);
            continue;
        }
        match rest.next() {
            Some('[') => {
                if rest.find(|c| ('@'..='~').contains(c)).is_some_and(|end| "CHfGd".contains(end)) {
                    out.push(' ');
                }
            }
            Some(']') => {
                while let Some(c) = rest.next() {
                    if c == '\x07' || (c == '\x1b' && rest.next_if_eq(&'\\').is_some()) {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// One word of a command line, as programs take it apart again.
fn quoted(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
        return arg.into();
    }
    let (mut out, mut slashes) = (String::from("\""), 0);
    for c in arg.chars() {
        match c {
            '\\' => slashes += 1,
            '"' => {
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

fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain([0]).collect()
}

fn pipe() -> io::Result<(OwnedHandle, OwnedHandle)> {
    let (mut read, mut write) = (HANDLE::default(), HANDLE::default());
    // SAFETY: both outlive the call, and the new handles are ours to close.
    unsafe {
        done(CreatePipe(&mut read, &mut write, std::ptr::null(), 0))?;
        Ok((OwnedHandle::from_raw_handle(read.0), OwnedHandle::from_raw_handle(write.0)))
    }
}

fn done(ok: BOOL) -> io::Result<()> {
    if ok.as_bool() { Ok(()) } else { Err(io::Error::last_os_error()) }
}

fn raw(handle: &OwnedHandle) -> HANDLE {
    use std::os::windows::io::AsRawHandle;
    HANDLE(handle.as_raw_handle())
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    fn it_types_and_reads_out_of_sight() {
        let shell = PathBuf::from(std::env::var("ComSpec").unwrap());
        let env = vec![("GLIDER_WORD".into(), "seen é".into())];
        let hidden = Hidden { path: shell, args: vec!["/q".into()], env, without: "PROCESSOR_", folder: std::env::temp_dir() };
        let mut console = hidden.start().unwrap();
        console.press("echo [%GLIDER_WORD%][%PROCESSOR_LEVEL%]\r").unwrap();
        let (began, mut all) = (Instant::now(), String::new());
        while !all.contains("[seen") && began.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(20));
            all += &console.drawn();
        }
        assert!(all.contains("[seen"), "{all}");
        assert!(all.contains("[%PROCESSOR_LEVEL%]"), "{all}");
        console.press("exit\r").unwrap();
        while !console.is_gone() && began.elapsed() < Duration::from_secs(15) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(console.is_gone());
    }

    #[test]
    fn words_survive_the_command_line() {
        assert_eq!(quoted("plain"), "plain");
        assert_eq!(quoted(""), "\"\"");
        assert_eq!(quoted(r#"{"a":"b c"}"#), r#""{\"a\":\"b c\"}""#);
        assert_eq!(quoted(r"C:\my folder\"), r#""C:\my folder\\""#);
    }

    #[test]
    fn colours_go_and_words_stay() {
        assert_eq!(without_codes("\x1b[31m\u{25cf}\x1b[1CREC\x1b]0;title\x07 on\x1b[0m"), "\u{25cf} REC on");
    }
}
