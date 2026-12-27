//! Which program has started this one.

use std::path::PathBuf;

use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Threading::{OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
use windows::core::PWSTR;

/// One line of Windows' list of processes. Only for this the library would have to be built with another part.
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

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateToolhelp32Snapshot(flags: u32, process: u32) -> *mut std::ffi::c_void;
    fn Process32FirstW(list: *mut std::ffi::c_void, entry: *mut Entry) -> i32;
    fn Process32NextW(list: *mut std::ffi::c_void, entry: *mut Entry) -> i32;
}

/// The file of the program that has started this one, while that one still runs.
pub fn program() -> Option<PathBuf> {
    file(starter(std::process::id())?)
}

fn starter(of: u32) -> Option<u32> {
    const PROCESSES: u32 = 2;
    // SAFETY: the list is closed by `OwnedHandle`, and the entry says its own size.
    unsafe {
        let list = CreateToolhelp32Snapshot(PROCESSES, 0);
        if list.is_null() || list as isize == -1 {
            return None;
        }
        let list = OwnedHandle::from_raw_handle(list);
        let mut entry = Entry { size: size_of::<Entry>() as u32, usage: 0, id: 0, heap: 0, module: 0, threads: 0, parent: 0, priority: 0, flags: 0, file: [0; 260] };
        let mut more = Process32FirstW(list.as_raw_handle(), &mut entry);
        while more != 0 {
            if entry.id == of {
                return Some(entry.parent);
            }
            more = Process32NextW(list.as_raw_handle(), &mut entry);
        }
    }
    None
}

fn file(process: u32) -> Option<PathBuf> {
    let mut text = [0u16; 1024];
    let mut length = text.len() as u32;
    // SAFETY: the handle is ours alone and closed by `OwnedHandle`.
    unsafe {
        let process = OwnedHandle::from_raw_handle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?.0);
        QueryFullProcessImageNameW(HANDLE(process.as_raw_handle()), PROCESS_NAME_WIN32, PWSTR(text.as_mut_ptr()), &mut length).ok()?;
    }
    Some(String::from_utf16_lossy(&text[..length as usize]).into())
}

#[cfg(test)]
mod tests {
    #[test]
    fn it_finds_who_has_started_it() {
        // Cargo starts the tests. By hand it is a shell.
        assert!(super::program().is_some_and(|p| p.is_file()));
    }
}
