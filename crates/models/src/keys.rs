//! Where the user's keys live: Windows Credential Manager, and nowhere else.
//!
//! Each key is a "generic credential" named `Glider/<name>`, readable only by this
//! Windows user on this PC. It is not copied to other PCs of the same account.

use std::fmt;

use anyhow::{Context, Result, bail};
use glider_core::Engine;
use windows::Win32::Foundation::ERROR_NOT_FOUND;
use windows::Win32::Security::Credentials::{
    CRED_MAX_CREDENTIAL_BLOB_SIZE, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree,
    CredReadW, CredWriteW,
};
use windows::core::{PCWSTR, PWSTR};
use zeroize::{Zeroize, Zeroizing};

/// A secret. It is wiped from memory when it is dropped, and printing it shows nothing.
pub struct Key(Zeroizing<String>);

impl Key {
    /// The secret itself, for the one moment it is needed.
    pub(crate) fn reveal(&self) -> &str {
        &self.0
    }
}

impl From<String> for Key {
    fn from(secret: String) -> Key {
        Key(Zeroizing::new(secret))
    }
}

impl From<&str> for Key {
    fn from(secret: &str) -> Key {
        secret.to_owned().into()
    }
}

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Key(hidden)")
    }
}

/// The name to save an engine's key under. `None` for engines that sign in by themselves.
///
/// A service uses its own name. One that calls itself "claude" or "openai" gets a
/// different name, so that it can never be handed Anthropic's or OpenAI's key.
pub fn name_of(engine: &Engine) -> Option<String> {
    match engine {
        Engine::Claude => Some("claude".into()),
        Engine::OpenAi => Some("openai".into()),
        Engine::Service(name) => {
            let name = name.trim();
            let taken = ["claude", "openai"].iter().any(|n| name.eq_ignore_ascii_case(n));
            Some(if taken { format!("{name} (service)") } else { name.to_owned() })
        }
        Engine::ClaudeCode | Engine::ClaudeApp | Engine::Codex | Engine::Agent(_) => None,
    }
}

/// Saves a key, replacing the one that was there. Spaces and line breaks around it, as
/// they often come along when pasting, are cut off.
pub fn save(name: &str, key: impl Into<Key>) -> Result<()> {
    let key = key.into();
    let mut secret = Zeroizing::new(key.reveal().trim().as_bytes().to_vec());
    if secret.is_empty() {
        bail!("The key is empty.");
    }
    if !secret.iter().all(u8::is_ascii_graphic) {
        bail!("That doesn't look like a key: keys have no spaces and only plain letters, digits and signs.");
    }
    if secret.len() > CRED_MAX_CREDENTIAL_BLOB_SIZE as usize {
        bail!("That is too long to be a key.");
    }
    let mut target = target(name)?;
    let mut user = wide("Glider");
    let entry = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(target.as_mut_ptr()),
        CredentialBlobSize: secret.len() as u32,
        CredentialBlob: secret.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        UserName: PWSTR(user.as_mut_ptr()),
        ..Default::default()
    };
    // SAFETY: every pointer in `entry` is into a buffer that outlives the call, and both
    // strings end with a zero.
    unsafe { CredWriteW(&entry, 0) }.context("Windows could not save the key")
}

/// Reads a saved key. `None` if there is none.
pub fn load(name: &str) -> Option<Key> {
    let found = Found::read(name)?;
    let secret = std::str::from_utf8(found.secret()).ok()?.trim();
    (!secret.is_empty()).then(|| secret.into())
}

/// Forgets a key. Forgetting one that was never saved is fine.
pub fn delete(name: &str) -> Result<()> {
    let target = target(name)?;
    // SAFETY: `target` ends with a zero and outlives the call.
    match unsafe { CredDeleteW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, None) } {
        Err(e) if e.code() != ERROR_NOT_FOUND.to_hresult() => Err(e).context("Windows could not delete the key"),
        _ => Ok(()),
    }
}

/// True if a key is saved under this name.
pub fn exists(name: &str) -> bool {
    load(name).is_some()
}

/// The saved key, or else the first of these environment variables that is set.
pub(crate) fn saved_or_env(name: &str, variables: &[&str]) -> Option<Key> {
    load(name).or_else(|| {
        let mut set = variables.iter().filter_map(|v| std::env::var(v).ok());
        set.find(|v| !v.trim().is_empty()).map(|v| Key::from(v.trim()))
    })
}

/// An entry that Windows handed out. It holds the secret, so it is wiped before it is freed.
struct Found(*mut CREDENTIALW);

impl Found {
    fn read(name: &str) -> Option<Found> {
        let target = target(name).ok()?;
        let mut entry = std::ptr::null_mut();
        // SAFETY: `target` ends with a zero, and `entry` receives a pointer that `Drop` frees.
        unsafe { CredReadW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, None, &mut entry) }.ok()?;
        (!entry.is_null()).then_some(Found(entry))
    }

    fn secret(&self) -> &[u8] {
        // SAFETY: the entry stays valid until `Drop`, and Windows gives the size with the pointer.
        unsafe {
            let entry = &*self.0;
            if entry.CredentialBlob.is_null() {
                return &[];
            }
            std::slice::from_raw_parts(entry.CredentialBlob, entry.CredentialBlobSize as usize)
        }
    }
}

impl Drop for Found {
    fn drop(&mut self) {
        // SAFETY: this is the only owner of the entry, and nothing uses it afterwards.
        unsafe {
            let entry = &*self.0;
            if !entry.CredentialBlob.is_null() {
                std::slice::from_raw_parts_mut(entry.CredentialBlob, entry.CredentialBlobSize as usize).zeroize();
            }
            CredFree(self.0.cast());
        }
    }
}

fn target(name: &str) -> Result<Vec<u16>> {
    let name = name.trim();
    if name.is_empty() || name.contains('\0') {
        bail!("A key needs a name.");
    }
    Ok(wide(&format!("Glider/{name}")))
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Removes the throw-away entry even if the test fails halfway.
    struct Throwaway(String);

    impl Throwaway {
        fn new(what: &str) -> Throwaway {
            Throwaway(format!("test {what} {}", std::process::id()))
        }
    }

    impl Drop for Throwaway {
        fn drop(&mut self) {
            let _ = delete(&self.0);
        }
    }

    #[test]
    fn a_key_can_be_saved_read_replaced_and_deleted() {
        let name = Throwaway::new("round trip");
        assert!(!exists(&name.0));
        save(&name.0, "  sk-first\r\n").unwrap();
        assert!(exists(&name.0));
        assert_eq!(load(&name.0).unwrap().reveal(), "sk-first");
        save(&name.0, String::from("sk-second")).unwrap();
        assert_eq!(load(&name.0).unwrap().reveal(), "sk-second");
        delete(&name.0).unwrap();
        assert!(load(&name.0).is_none());
        delete(&name.0).unwrap();
    }

    #[test]
    fn nonsense_is_refused() {
        let name = Throwaway::new("nonsense");
        assert!(save(&name.0, "   ").is_err());
        assert!(save(&name.0, "two words").is_err());
        assert!(save(&name.0, "schlüssel").is_err());
        assert!(save(&name.0, "x".repeat(3_000)).is_err());
        assert!(save("  ", "sk-key").is_err());
        assert!(save("a\0b", "sk-key").is_err());
        assert!(!exists(&name.0));
    }

    #[test]
    fn printing_a_key_shows_nothing() {
        assert_eq!(format!("{:?}", Key::from("sk-secret")), "Key(hidden)");
    }

    #[test]
    fn a_service_cannot_take_another_engines_key() {
        assert_eq!(name_of(&Engine::Claude).as_deref(), Some("claude"));
        assert_eq!(name_of(&Engine::Service(" Groq ".into())).as_deref(), Some("Groq"));
        assert_eq!(name_of(&Engine::Service("OpenAI".into())).as_deref(), Some("OpenAI (service)"));
        assert_eq!(name_of(&Engine::Codex), None);
    }
}
