//! Finds out which program keeps a file open, because "close it in Word" helps and
//! "access denied" does not.

use std::io;
use std::path::Path;

use windows::Win32::Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS};
use windows::Win32::System::RestartManager::{CCH_RM_SESSION_KEY, RM_PROCESS_INFO, RmEndSession, RmGetList, RmRegisterResources, RmStartSession};
use windows::core::{PCWSTR, PWSTR};

use crate::win::{trouble, wide};

/// Like `trouble`, and names the program if one is in the way.
pub fn explain(why: &io::Error, path: &Path) -> String {
    // Windows says "access denied" as well as "in use" when a folder holds an open file.
    if !matches!(why.raw_os_error(), Some(5 | 32 | 33)) {
        return trouble(why);
    }
    match programs(path).as_slice() {
        [] if path.is_dir() => "Something inside it is open in a program, or Windows does not allow it.".into(),
        [] => trouble(why),
        names => format!("It is open in {}. Close it there first.", names.join(" and ")),
    }
}

/// The programs that have this file open. Windows only knows this for files.
fn programs(path: &Path) -> Vec<String> {
    let name = wide(path);
    let mut session = 0;
    let mut key = [0u16; CCH_RM_SESSION_KEY as usize + 1];
    let mut out = Vec::new();
    // SAFETY: the key has the size that Windows asks for, and a session that was started
    // is always ended. The list is as long as its length says.
    unsafe {
        if RmStartSession(&mut session, None, PWSTR(key.as_mut_ptr())) != ERROR_SUCCESS {
            return out;
        }
        if RmRegisterResources(session, Some(&[PCWSTR(name.as_ptr())]), None, None) == ERROR_SUCCESS {
            let mut list = [RM_PROCESS_INFO::default(); 8];
            let (mut needed, mut count, mut reasons) = (0, list.len() as u32, 0);
            let result = RmGetList(session, &mut needed, &mut count, Some(list.as_mut_ptr()), &mut reasons);
            if result == ERROR_SUCCESS || result == ERROR_MORE_DATA {
                for program in &list[..(count as usize).min(list.len())] {
                    let name = String::from_utf16_lossy(&program.strAppName);
                    let name = name.split('\0').next().unwrap_or_default().trim().to_string();
                    if !name.is_empty() && !out.contains(&name) {
                        out.push(name);
                    }
                }
            }
        }
        let _ = RmEndSession(session);
    }
    out.truncate(3);
    out
}
