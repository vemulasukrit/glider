//! Who may come in: only this user, only from this PC, and no program that has fewer
//! rights than Glider.

use std::ffi::c_void;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions};
use windows::Win32::Foundation::{GENERIC_ALL, HANDLE};
use windows::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACE_FLAGS, ACL, ACL_REVISION, AddAccessAllowedAce, AddMandatoryAce, EqualSid, GetKernelObjectSecurity, GetLengthSid,
    GetSecurityDescriptorOwner, GetTokenInformation, InitializeAcl, InitializeSecurityDescriptor, OWNER_SECURITY_INFORMATION,
    PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES, SECURITY_DESCRIPTOR, SID_AND_ATTRIBUTES, SetSecurityDescriptorDacl,
    SetSecurityDescriptorOwner, SetSecurityDescriptorSacl, TOKEN_INFORMATION_CLASS, TOKEN_QUERY, TokenIntegrityLevel, TokenUser,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::BOOL;

/// The only version of security descriptors there is.
const DESCRIPTOR_REVISION: u32 = 1;
/// SYSTEM_MANDATORY_LABEL_NO_WRITE_UP and SYSTEM_MANDATORY_LABEL_NO_READ_UP.
const NOBODY_FROM_BELOW: u32 = 1 | 2;
/// Big enough for a control list in one go. Pictures take a few rounds.
const BUFFER: u32 = 64 * 1024;

/// Somebody as Windows knows them: a user, or a level of rights (a "SID").
#[derive(Clone, Debug)]
struct Sid(Box<[u32]>);

impl Sid {
    /// # Safety
    /// `sid` must point to a valid SID.
    unsafe fn copy(sid: PSID) -> io::Result<Sid> {
        // SAFETY: a SID is a row of 32-bit numbers after an 8-byte head, so its
        // length is always a multiple of four.
        let words = unsafe { std::slice::from_raw_parts(sid.0.cast::<u32>(), GetLengthSid(sid) as usize / 4) };
        if words.len() < 2 { Err(io::Error::other("Windows gave no user")) } else { Ok(Sid(words.into())) }
    }

    fn raw(&self) -> PSID {
        PSID(self.0.as_ptr() as *mut c_void)
    }

    /// "S-1-5-21-…", the way Windows writes it.
    fn text(&self) -> String {
        let head = [self.0[0].to_le_bytes(), self.0[1].to_le_bytes()].concat();
        let authority = head[2..].iter().fold(0u64, |sum, b| sum << 8 | u64::from(*b));
        let mut text = format!("S-{}-{authority}", head[0]);
        for part in &self.0[2..] {
            text.push_str(&format!("-{part}"));
        }
        text
    }
}

/// The user a program runs as.
#[derive(Clone, Debug)]
pub struct User {
    sid: Sid,
    /// What the program may do: the usual, or more if it runs as administrator.
    level: Sid,
}

impl User {
    /// The user this program runs as.
    pub fn me() -> io::Result<User> {
        let mut token = HANDLE::default();
        // SAFETY: the token is ours to close, which `_closes` does at the end.
        let _closes = unsafe {
            OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
            OwnedHandle::from_raw_handle(token.0)
        };
        Ok(User { sid: read(token, TokenUser)?, level: read(token, TokenIntegrityLevel)? })
    }

    /// Unlike the name the user goes by, this is the only one of its kind on this PC
    /// and has no odd letters.
    pub fn name(&self) -> String {
        self.sid.text()
    }
}

/// Reads one fact about a program. `what` must be one that is told as a SID.
fn read(token: HANDLE, what: TOKEN_INFORMATION_CLASS) -> io::Result<Sid> {
    let mut size = 0;
    // Asking with no room fails on purpose and says how much room it takes.
    let _ = unsafe { GetTokenInformation(token, what, None, 0, &mut size) };
    let mut room = room(size);
    // SAFETY: `room` is at least `size` bytes, and stays alive while the SID inside it
    // is copied. Every fact that is told as a SID begins with this structure.
    unsafe {
        GetTokenInformation(token, what, Some(room.as_mut_ptr().cast()), size, &mut size)?;
        Sid::copy((*room.as_ptr().cast::<SID_AND_ATTRIBUTES>()).Sid)
    }
}

/// Opens one more seat at the pipe. With `first`, fails if the pipe exists already.
pub fn seat(pipe: &str, first: bool, me: &User) -> io::Result<NamedPipeServer> {
    // Both lists hold one entry, and both kinds of entry have the same shape.
    let long = |sid: &Sid| (size_of::<ACL>() + size_of::<ACCESS_ALLOWED_ACE>() + sid.0.len() * 4) as u32;
    let (mut guests, mut level) = (room(long(&me.sid)), room(long(&me.level)));
    let (guests, level): (*mut ACL, *mut ACL) = (guests.as_mut_ptr().cast(), level.as_mut_ptr().cast());
    let mut about = SECURITY_DESCRIPTOR::default();
    let about = PSECURITY_DESCRIPTOR((&raw mut about).cast());
    // SAFETY: the lists, the descriptor and the user all live until the end of this
    // function, and Windows makes its own copy when it creates the pipe.
    unsafe {
        InitializeAcl(guests, long(&me.sid), ACL_REVISION)?;
        AddAccessAllowedAce(guests, ACL_REVISION, GENERIC_ALL.0, me.sid.raw())?;
        // If Glider runs as administrator, an ordinary program of the same user must not
        // get those rights by way of Glider.
        InitializeAcl(level, long(&me.level), ACL_REVISION)?;
        AddMandatoryAce(level, ACL_REVISION, ACE_FLAGS(0), NOBODY_FROM_BELOW, me.level.raw())?;
        InitializeSecurityDescriptor(about, DESCRIPTOR_REVISION)?;
        // Said outright, because for administrators Windows would name the group.
        SetSecurityDescriptorOwner(about, Some(me.sid.raw()), false)?;
        SetSecurityDescriptorDacl(about, true, Some(guests), false)?;
        SetSecurityDescriptorSacl(about, true, Some(level), false)?;
        let mut lock = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: about.0,
            bInheritHandle: BOOL(0),
        };
        ServerOptions::new()
            .first_pipe_instance(first)
            .reject_remote_clients(true)
            .in_buffer_size(BUFFER)
            .out_buffer_size(BUFFER)
            .create_with_security_attributes_raw(pipe, (&raw mut lock).cast())
    }
}

/// Knocks once. The error says if nobody is there or if all seats are taken.
pub fn knock(pipe: &str, me: &User) -> io::Result<NamedPipeClient> {
    let open = ClientOptions::new().open(pipe)?;
    // Anybody on this PC can make a pipe with our name while Glider is closed.
    // Never talk to one that is not the user's own.
    if belongs_to(&open, &me.sid)? { Ok(open) } else { Err(io::Error::from(io::ErrorKind::PermissionDenied)) }
}

fn belongs_to(pipe: &NamedPipeClient, user: &Sid) -> io::Result<bool> {
    let pipe = HANDLE(pipe.as_raw_handle());
    let mut size = 0;
    // SAFETY: as in `read`: ask for the size, then read into a buffer of that size,
    // which outlives the owner that points into it.
    unsafe {
        let _ = GetKernelObjectSecurity(pipe, OWNER_SECURITY_INFORMATION.0, None, 0, &mut size);
        let mut room = room(size);
        let about = PSECURITY_DESCRIPTOR(room.as_mut_ptr().cast());
        GetKernelObjectSecurity(pipe, OWNER_SECURITY_INFORMATION.0, Some(about), size, &mut size)?;
        let (mut owner, mut assumed) = (PSID::default(), BOOL(0));
        GetSecurityDescriptorOwner(about, &mut owner, &mut assumed)?;
        Ok(!owner.is_invalid() && EqualSid(owner, user.raw()).is_ok())
    }
}

/// Room for `bytes` bytes, placed so that Windows' structures may start in it.
fn room(bytes: u32) -> Vec<u64> {
    vec![0; (bytes as usize).div_ceil(8).max(1)]
}

#[cfg(test)]
mod tests {
    use windows::Win32::Security::{
        DuplicateTokenEx, ImpersonateLoggedOnUser, RevertToSelf, SecurityImpersonation, SetTokenInformation, TOKEN_ADJUST_DEFAULT,
        TOKEN_DUPLICATE, TOKEN_IMPERSONATE, TokenImpersonation,
    };

    use super::*;

    /// The SID that Windows writes as "S-1-<authority>-<parts>".
    fn sid(authority: u8, parts: &[u32]) -> Sid {
        let head = [u32::from_le_bytes([1, parts.len() as u8, 0, 0]), u32::from_le_bytes([0, 0, 0, authority])];
        Sid([&head, parts].concat().into())
    }

    fn address(test: &str) -> String {
        format!(r"\\.\pipe\glider-door-{test}-{}", std::process::id())
    }

    #[test]
    fn names_look_like_windows_writes_them() {
        // The group of administrators, the same on every PC.
        assert_eq!(sid(5, &[32, 544]).text(), "S-1-5-32-544");
        let me = User::me().unwrap();
        assert!(me.name().starts_with("S-1-") && me.level.text().starts_with("S-1-16-"), "{me:?}");
    }

    #[tokio::test]
    async fn only_the_first_may_take_the_name_and_only_we_get_in() {
        let me = User::me().unwrap();
        let pipe = address("first");
        assert_eq!(knock(&pipe, &me).unwrap_err().kind(), io::ErrorKind::NotFound);
        let first = seat(&pipe, true, &me).unwrap();
        assert!(seat(&pipe, true, &me).is_err());
        let _second = seat(&pipe, false, &me).unwrap();
        let guest = knock(&pipe, &me).unwrap();
        assert!(belongs_to(&guest, &me.sid).unwrap());
        let somebody = User { sid: sid(1, &[0]), ..me };
        assert!(!belongs_to(&guest, &somebody.sid).unwrap());
        assert_eq!(knock(&pipe, &somebody).unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        drop(first);
    }

    #[tokio::test]
    async fn programs_with_fewer_rights_do_not_get_in() {
        let me = User::me().unwrap();
        let pipe = address("rights");
        let _seat = seat(&pipe, true, &me).unwrap();
        // Only to listen. Windows by itself forbids no more than writing.
        let listen = || ClientOptions::new().write(false).open(&pipe);
        assert_eq!(in_a_sandbox(listen).unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        listen().unwrap();
    }

    /// Does something with the few rights that the pages in a browser have.
    fn in_a_sandbox<T>(what: impl FnOnce() -> T) -> T {
        let few = sid(16, &[4096]);
        // 32 says that this is a level of rights.
        let level = SID_AND_ATTRIBUTES { Sid: few.raw(), Attributes: 32 };
        let (mut own, mut less) = (HANDLE::default(), HANDLE::default());
        // SAFETY: both tokens are ours to close, and `level` outlives the call that reads it.
        let _close = unsafe {
            OpenProcessToken(GetCurrentProcess(), TOKEN_DUPLICATE, &mut own).unwrap();
            let own = OwnedHandle::from_raw_handle(own.0);
            let rights = TOKEN_ADJUST_DEFAULT | TOKEN_IMPERSONATE | TOKEN_QUERY;
            DuplicateTokenEx(HANDLE(own.as_raw_handle()), rights, None, SecurityImpersonation, TokenImpersonation, &mut less).unwrap();
            SetTokenInformation(less, TokenIntegrityLevel, (&raw const level).cast(), size_of_val(&level) as u32).unwrap();
            ImpersonateLoggedOnUser(less).unwrap();
            (own, OwnedHandle::from_raw_handle(less.0))
        };
        let done = what();
        // SAFETY: only this thread was changed, and it goes back to what it was.
        unsafe { RevertToSelf().unwrap() };
        done
    }
}
