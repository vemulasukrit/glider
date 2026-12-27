//! Single questions to Windows. Each one only reads.

use std::ffi::c_void;
use std::net::{ToSocketAddrs, UdpSocket};
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_LOCK_VIOLATION, ERROR_PATH_NOT_FOUND, ERROR_SHARING_VIOLATION, ERROR_SUCCESS, ERROR_WRITE_PROTECT, FILETIME, HANDLE,
};
use windows::Win32::Security::{
    AccessCheck, DACL_SECURITY_INFORMATION, DuplicateToken, GENERIC_MAPPING, GROUP_SECURITY_INFORMATION, GetFileSecurityW, GetTokenInformation, OWNER_SECURITY_INFORMATION, PRIVILEGE_SET,
    PSECURITY_DESCRIPTOR, SecurityImpersonation, TOKEN_DUPLICATE, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, DELETE, FILE_ADD_FILE, FILE_FLAG_BACKUP_SEMANTICS, FILE_GENERIC_EXECUTE, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_ALL_ACCESS, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, GetDiskFreeSpaceExW,
    GetDriveTypeW, GetFileVersionInfoSizeW, GetFileVersionInfoW, OPEN_EXISTING, VS_FIXEDFILEINFO, VerQueryValueW,
};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetSystemTimes, OpenProcess, OpenProcessToken, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::core::{BOOL, HSTRING, PWSTR};

use super::{met, nearest};
use crate::attempt::Met;

/// Less free space than the first number counts as full, more than the second as enough.
const SPACE_MB: (u64, u64) = (10, 50);
const FIXED_DRIVE: u32 = 3;
const RAM_DISK: u32 = 6;

/// A handle that is closed in the end.
struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle came from Windows and belongs only to this value.
        unsafe { CloseHandle(self.0).ok() };
    }
}

fn wide(path: &Path) -> HSTRING {
    HSTRING::from(path.as_os_str())
}

fn is_error(error: &windows::core::Error, codes: &[windows::Win32::Foundation::WIN32_ERROR]) -> bool {
    codes.iter().any(|code| error.code() == code.to_hresult())
}

// ---------------------------------------------------------------- paths

/// A full path with `%TEMP%` and `~` filled in. None = no path, or one that depends on a current folder.
pub fn full_path(text: &str) -> Option<PathBuf> {
    let mut out = String::new();
    for (n, piece) in text.trim().split('%').enumerate() {
        // Every second piece stands between two percent signs.
        match std::env::var(piece) {
            Ok(value) if n % 2 == 1 && !piece.is_empty() => out += &value,
            _ => out += piece,
        }
    }
    if let Some(rest) = out.strip_prefix('~') {
        out = format!("{}{rest}", std::env::var("USERPROFILE").ok()?);
    }
    let letters = out.as_bytes();
    let has_drive = letters.len() > 2 && letters[1] == b':' && letters[0].is_ascii_alphabetic() && matches!(letters[2], b'\\' | b'/');
    (has_drive || out.starts_with("\\\\")).then(|| PathBuf::from(out))
}

/// Whether the drive sits in this PC. Others can sleep or be gone, and then every question takes seconds.
pub fn is_built_in(path: &Path) -> bool {
    let Some(letter) = path.to_str().and_then(|p| p.get(..2)).filter(|d| d.ends_with(':')) else { return false };
    // SAFETY: the text ends with a zero and lives longer than the call.
    let kind = unsafe { GetDriveTypeW(&HSTRING::from(format!("{letter}\\"))) };
    matches!(kind, FIXED_DRIVE | RAM_DISK)
}

pub fn is_there(path: &Path) -> Met {
    path.try_exists().map_or(Met::NotKnown, met)
}

// ---------------------------------------------------------------- rights

/// Whether this account may write there, whatever the program. For a file that is not there yet its folder
/// is asked.
pub fn account_may_write(path: &Path) -> Met {
    let Some(there) = nearest(path) else { return Met::NotKnown };
    let is_file = std::fs::metadata(there).is_ok_and(|m| m.is_file());
    if is_file && std::fs::metadata(there).is_ok_and(|m| m.permissions().readonly()) {
        return Met::No;
    }
    rights_say(there).map_or(Met::NotKnown, met)
}

/// Reads the list of rights and lets Windows judge it for this account.
fn rights_say(path: &Path) -> Option<bool> {
    let parts = (OWNER_SECURITY_INFORMATION | GROUP_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION).0;
    let name = wide(path);
    let mut size = 0_u32;
    // SAFETY: the first call only asks for the size, the second writes into a buffer of that size.
    let list = unsafe {
        let _ = GetFileSecurityW(&name, parts, None, 0, &mut size);
        // Numbers of 8 bytes, because Windows wants the list to begin at a round address.
        let mut list = vec![0_u64; (size as usize).div_ceil(8)];
        let to = PSECURITY_DESCRIPTOR(list.as_mut_ptr().cast());
        (size > 0 && GetFileSecurityW(&name, parts, Some(to), size, &mut size).as_bool()).then_some(list)?
    };
    let token = own_token()?;
    let kinds = GENERIC_MAPPING { GenericRead: FILE_GENERIC_READ.0, GenericWrite: FILE_GENERIC_WRITE.0, GenericExecute: FILE_GENERIC_EXECUTE.0, GenericAll: FILE_ALL_ACCESS.0 };
    let (mut used, mut size) = (PRIVILEGE_SET::default(), size_of::<PRIVILEGE_SET>() as u32);
    let (mut granted, mut is_allowed) = (0_u32, BOOL(0));
    // SAFETY: all pointers point to living values of the types that Windows expects.
    unsafe {
        let list = PSECURITY_DESCRIPTOR(list.as_ptr().cast_mut().cast());
        // The same bit means "add a file" for a folder and "write" for a file.
        AccessCheck(list, token.0, FILE_ADD_FILE.0, &kinds, Some(&mut used), &mut size, &mut granted, &mut is_allowed).ok()?;
    }
    Some(is_allowed.as_bool())
}

/// A copy of our own token that rights can be checked with.
fn own_token() -> Option<Handle> {
    let (mut own, mut copy) = (HANDLE::default(), HANDLE::default());
    // SAFETY: both places live until the calls are over, and each handle is closed by its `Handle`.
    unsafe {
        OpenProcessToken(GetCurrentProcess(), TOKEN_DUPLICATE | TOKEN_QUERY, &mut own).ok()?;
        let own = Handle(own);
        DuplicateToken(own.0, SecurityImpersonation, &mut copy).ok()?;
    }
    Some(Handle(copy))
}

/// Whether Glider runs as administrator.
pub fn is_admin() -> bool {
    let mut own = HANDLE::default();
    let (mut raised, mut size) = (TOKEN_ELEVATION::default(), 0_u32);
    // SAFETY: the buffer is exactly as big as the size that is named.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut own).is_err() {
            return false;
        }
        let own = Handle(own);
        let to = Some((&raw mut raised).cast::<c_void>());
        GetTokenInformation(own.0, TokenElevation, to, size_of::<TOKEN_ELEVATION>() as u32, &mut size).is_ok() && raised.TokenIsElevated != 0
    }
}

/// Opens something that is there and lets it go at once. Nothing is written.
fn try_open(path: &Path, rights: u32) -> windows::core::Result<Handle> {
    let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
    // SAFETY: the name lives longer than the call. `OPEN_EXISTING` never makes a file.
    unsafe { CreateFileW(&wide(path), rights, share, None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, None) }.map(Handle)
}

/// Whether Windows lets Glider itself write there. It protects some folders from programs it does not know.
pub fn glider_may_write(path: &Path) -> Met {
    let Some(there) = nearest(path) else { return Met::NotKnown };
    match try_open(there, FILE_ADD_FILE.0) {
        Ok(_) => Met::Yes,
        // Somebody has it open, so it is no question of rights.
        Err(e) if is_error(&e, &[ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION]) => Met::Yes,
        Err(e) if is_error(&e, &[ERROR_ACCESS_DENIED, ERROR_WRITE_PROTECT]) => Met::No,
        Err(_) => Met::NotKnown,
    }
}

/// Whether no other program keeps the file from being changed.
pub fn is_free(path: &Path) -> Met {
    match try_open(path, FILE_ADD_FILE.0 | DELETE.0) {
        Ok(_) => Met::Yes,
        Err(e) if is_error(&e, &[ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION]) => Met::No,
        // Nobody can hold a file that is not there.
        Err(e) if is_error(&e, &[ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND]) => Met::Yes,
        Err(_) => Met::NotKnown,
    }
}

pub fn has_space(drive: &Path) -> Met {
    let mut free = 0_u64;
    // SAFETY: the name and the number live longer than the call.
    if unsafe { GetDiskFreeSpaceExW(&wide(drive), Some(&mut free), None, None) }.is_err() {
        return Met::NotKnown;
    }
    match free / 1_048_576 {
        mb if mb < SPACE_MB.0 => Met::No,
        mb if mb < SPACE_MB.1 => Met::NotKnown,
        _ => Met::Yes,
    }
}

// ---------------------------------------------------------------- programs

/// Looks where Windows looks: the search path, the list of apps, the Start menu. "No" only if it is in none.
pub fn has_program(name: &str) -> Met {
    let name = name.trim().to_lowercase();
    // Commands of PowerShell (`get-item`) and names of COM objects are in none of these places.
    if name.is_empty() || name.contains(['-', '\\', '/', '"']) || name.ends_with(".application") {
        return Met::NotKnown;
    }
    let file = if name.contains('.') { name.clone() } else { format!("{name}.exe") };
    let is_app = [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE].iter().any(|root| read_text(*root, &format!("Software\\Microsoft\\Windows\\CurrentVersion\\App Paths\\{file}"), "").is_some());
    if is_app || in_search_path(&name) || in_start_menu(&name) { Met::Yes } else { Met::No }
}

/// Also looks at the path in the registry: a program that was installed a minute ago is only there.
fn in_search_path(name: &str) -> bool {
    let own = std::env::var("PATH").unwrap_or_default();
    let user = read_text(HKEY_CURRENT_USER, "Environment", "Path").unwrap_or_default();
    let all = read_text(HKEY_LOCAL_MACHINE, "SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Environment", "Path").unwrap_or_default();
    let endings: &[&str] = if name.contains('.') { &[""] } else { &[".exe", ".cmd", ".bat", ".com", ".ps1"] };
    let folders: std::collections::HashSet<&str> = [&own, &user, &all].into_iter().flat_map(|p| p.split(';')).map(str::trim).filter(|f| !f.is_empty()).collect();
    // The programs of the Store are links that `exists` cannot follow, so the entry itself is asked for.
    let is_in = |folder: &str| endings.iter().any(|end| Path::new(folder).join(format!("{name}{end}")).symlink_metadata().is_ok());
    folders.into_iter().any(is_in)
}

fn in_start_menu(name: &str) -> bool {
    let roots = ["ProgramData", "APPDATA"].into_iter().filter_map(|v| std::env::var(v).ok());
    let mut folders: Vec<(PathBuf, u8)> = roots.map(|r| (Path::new(&r).join("Microsoft\\Windows\\Start Menu\\Programs"), 0)).collect();
    while let Some((folder, depth)) = folders.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let found = entry.file_name().to_string_lossy().to_lowercase();
            if found.contains(name) {
                return true;
            }
            if depth < 3 && entry.file_type().is_ok_and(|t| t.is_dir()) {
                folders.push((entry.path(), depth + 1));
            }
        }
    }
    false
}

fn read_text(root: HKEY, key: &str, value: &str) -> Option<String> {
    let mut text = vec![0_u16; 16_384];
    let mut size = (text.len() * 2) as u32;
    let kinds = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ;
    // SAFETY: `size` is the size of the buffer in bytes, and Windows writes no more than that.
    let done = unsafe { RegGetValueW(root, &HSTRING::from(key), &HSTRING::from(value), kinds, None, Some(text.as_mut_ptr().cast()), Some(&mut size)) };
    let end = text.iter().position(|c| *c == 0)?;
    (done == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&text[..end]))
}

/// The program file of a running process.
pub fn program_of(pid: u32) -> Option<PathBuf> {
    let mut name = vec![0_u16; 1_024];
    let mut size = name.len() as u32;
    // SAFETY: `size` is the size of the buffer in letters.
    unsafe {
        let process = Handle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?);
        QueryFullProcessImageNameW(process.0, PROCESS_NAME_WIN32, PWSTR(name.as_mut_ptr()), &mut size).ok()?;
    }
    Some(PathBuf::from(String::from_utf16_lossy(name.get(..size as usize)?)))
}

/// The version that is written in a program file: `16.0.17328`.
pub fn version_of(program: &Path) -> Option<String> {
    let name = wide(program);
    // SAFETY: the buffer has the size Windows asked for, and what it points to lies inside the buffer, which
    // lives until the numbers are read.
    let (high, low) = unsafe {
        let size = GetFileVersionInfoSizeW(&name, None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0_u64; (size as usize).div_ceil(8)];
        GetFileVersionInfoW(&name, None, size, data.as_mut_ptr().cast()).ok()?;
        let (mut found, mut length) = (std::ptr::null_mut::<c_void>(), 0_u32);
        let is_found = VerQueryValueW(data.as_ptr().cast(), &HSTRING::from("\\"), &mut found, &mut length).as_bool();
        if !is_found || found.is_null() || (length as usize) < size_of::<VS_FIXEDFILEINFO>() {
            return None;
        }
        let info = found.cast::<VS_FIXEDFILEINFO>().read_unaligned();
        (info.dwFileVersionMS, info.dwFileVersionLS)
    };
    Some(format!("{}.{}.{}", high >> 16, high & 0xffff, low >> 16))
}

// ---------------------------------------------------------------- network

/// Whether the PC has any way out. Nothing is sent: only Windows is asked which network it would take.
pub fn has_route() -> bool {
    UdpSocket::bind("0.0.0.0:0").and_then(|s| s.connect("1.1.1.1:53")).is_ok() || UdpSocket::bind("[::]:0").and_then(|s| s.connect("[2606:4700:4700::1111]:53")).is_ok()
}

/// Whether the name can be found now. An empty name asks only for a network, and there is one.
pub fn is_known_host(host: &str) -> Met {
    let host = host.split(':').next().unwrap_or_default();
    if host.is_empty() {
        return Met::Yes;
    }
    // Tools are named in the same place as hosts. They have no address.
    if !host.contains('.') && host != "localhost" {
        return Met::NotKnown;
    }
    met((host, 443).to_socket_addrs().is_ok_and(|mut all| all.next().is_some()))
}

// ---------------------------------------------------------------- how busy the PC is

pub fn free_mb() -> u64 {
    let mut memory = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..MEMORYSTATUSEX::default() };
    // SAFETY: the length is filled in, as Windows demands.
    unsafe { GlobalMemoryStatusEx(&mut memory) }.map_or(0, |()| memory.ullAvailPhys / 1_048_576)
}

/// Percent of the battery, and whether the PC is plugged in.
pub fn power() -> (Option<u8>, bool) {
    let mut power = SYSTEM_POWER_STATUS::default();
    // SAFETY: the place lives longer than the call.
    if unsafe { GetSystemPowerStatus(&mut power) }.is_err() {
        return (None, true);
    }
    // 255 = not known, which is what a PC without a battery says.
    (Some(power.BatteryLifePercent).filter(|p| *p <= 100 && power.BatteryFlag & 128 == 0), power.ACLineStatus != 0)
}

/// Time that all processors together have spent, since the start of the PC.
#[derive(Clone, Copy, Debug, Default)]
pub struct Times {
    idle: u64,
    /// Work and idling.
    all: u64,
}

impl Times {
    /// 0 to 1, since an earlier look.
    pub fn busy_since(self, before: Times) -> f32 {
        let (idle, all) = (self.idle.saturating_sub(before.idle), self.all.saturating_sub(before.all));
        if all == 0 { 0.0 } else { (1.0 - idle as f32 / all as f32).clamp(0.0, 1.0) }
    }
}

pub fn times() -> Times {
    let (mut idle, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
    // SAFETY: all three places live longer than the call.
    if unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.is_err() {
        return Times::default();
    }
    let number = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    // The time of the kernel holds the idle time too.
    Times { idle: number(idle), all: number(kernel) + number(user) }
}
