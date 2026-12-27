//! Only one Glider runs at a time. A second start asks the first one to show its window.

use anyhow::Result;
use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, ResetEvent, SetEvent, WaitForSingleObject};
use windows::core::PCWSTR;

/// Held for as long as this Glider runs.
pub struct One(HANDLE);

// Events may be used from every thread.
unsafe impl Send for One {}
unsafe impl Sync for One {}

impl Drop for One {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// None = another Glider of this user runs already, and was asked to come forward.
/// `name` keeps tests away from the real one.
pub fn only(name: &str) -> Result<Option<One>> {
    // "Local" = this sign-in only. Two people on one PC each have their own.
    let wide: Vec<u16> = format!("Local\\{name}").encode_utf16().chain([0]).collect();
    unsafe {
        let event = CreateEventW(None, false, false, PCWSTR(wide.as_ptr()))?;
        let one = One(event);
        if GetLastError() == ERROR_ALREADY_EXISTS {
            SetEvent(one.0)?;
            return Ok(None);
        }
        Ok(Some(one))
    }
}

/// Waits until no other Glider runs, for as long as `go_on` says so. Every open session of the Claude app starts
/// one, and when the first of them is closed another takes over.
pub async fn turn(name: &str, go_on: impl Fn() -> bool) -> Result<Option<One>> {
    let wide: Vec<u16> = format!("Local\\{name}").encode_utf16().chain([0]).collect();
    while go_on() {
        let one = unsafe {
            let one = One(CreateEventW(None, false, false, PCWSTR(wide.as_ptr()))?);
            (GetLastError() != ERROR_ALREADY_EXISTS).then_some(one)
        };
        if one.is_some() {
            return Ok(one);
        }
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    }
    Ok(None)
}

impl One {
    /// Runs `f` each time somebody starts Glider again. The thread sleeps in between and ends
    /// with the program.
    pub fn when_called(self: std::sync::Arc<One>, f: impl Fn() + Send + 'static) {
        let _ = std::thread::Builder::new().name("glider called".into()).spawn(move || {
            while unsafe { WaitForSingleObject(self.0, INFINITE) } == WAIT_OBJECT_0 {
                f();
            }
        });
    }
}

/// Yes or no, seen by the Gliders of all open sessions. The app ends sessions whenever it likes, also the one whose
/// Glider the user is just talking to; the next one sees here how to go on. It is gone with the last of them, so after
/// the app was closed nothing begins by itself.
pub struct Mark(HANDLE);

unsafe impl Send for Mark {}
unsafe impl Sync for Mark {}

impl Drop for Mark {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

impl Mark {
    pub fn new(name: &str) -> Result<Mark> {
        let wide: Vec<u16> = format!("Local\\{name}").encode_utf16().chain([0]).collect();
        Ok(Mark(unsafe { CreateEventW(None, true, false, PCWSTR(wide.as_ptr()))? }))
    }

    pub fn set(&self, yes: bool) {
        let _ = unsafe { if yes { SetEvent(self.0) } else { ResetEvent(self.0) } };
    }

    pub fn is_set(&self) -> bool {
        unsafe { WaitForSingleObject(self.0, 0) == WAIT_OBJECT_0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, mpsc};
    use std::time::Duration;

    #[tokio::test]
    async fn the_next_one_takes_over() {
        let name = format!("glider-turn-{}", std::process::id());
        let first = only(&name).unwrap().expect("nobody else has this name");
        assert!(tokio::time::timeout(Duration::from_secs(2), turn(&name, || true)).await.is_err(), "the first one is still there");
        drop(first);
        assert!(turn(&name, || true).await.unwrap().is_some());
        assert!(turn(&name, || false).await.unwrap().is_none());
    }

    #[test]
    fn a_mark_lives_as_long_as_somebody_sees_it() {
        let name = format!("glider-mark-{}", std::process::id());
        let (a, b) = (Mark::new(&name).unwrap(), Mark::new(&name).unwrap());
        assert!(!b.is_set());
        a.set(true);
        drop(a);
        assert!(b.is_set() && b.is_set(), "looking does not take it away");
        drop(b);
        assert!(!Mark::new(&name).unwrap().is_set());
    }

    #[test]
    fn the_second_start_calls_the_first() {
        let name = format!("glider-test-{}", std::process::id());
        let first = Arc::new(only(&name).unwrap().expect("nobody else has this name"));
        let (to, from) = mpsc::channel();
        first.clone().when_called(move || to.send(()).unwrap_or(()));
        assert!(only(&name).unwrap().is_none());
        from.recv_timeout(Duration::from_secs(5)).expect("the first one was called");
    }
}
