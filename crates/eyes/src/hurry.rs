//! Staying quick while the PC is busy with something else.

use windows::Win32::System::Threading::*;

/// While this exists, Windows prefers this thread to ordinary ones.
///
/// Making a picture takes some milliseconds of work. On a PC that is busy with something else,
/// Windows cuts these into slices with long waits in between, and the user waits as well.
pub(crate) struct Hurry {
    before: Option<THREAD_PRIORITY>,
}

impl Hurry {
    pub fn up() -> Hurry {
        /// What Windows answers if it does not know.
        const UNKNOWN: i32 = i32::MAX;
        unsafe {
            let before = GetThreadPriority(GetCurrentThread());
            let wins = before != UNKNOWN
                && before < THREAD_PRIORITY_HIGHEST.0
                && SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST).is_ok();
            Hurry { before: wins.then_some(THREAD_PRIORITY(before)) }
        }
    }
}

impl Drop for Hurry {
    fn drop(&mut self) {
        if let Some(before) = self.before {
            // Fails only for priorities that do not exist, and this one did.
            let _ = unsafe { SetThreadPriority(GetCurrentThread(), before) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gives_the_priority_back() {
        let now = || unsafe { GetThreadPriority(GetCurrentThread()) };
        let before = now();
        {
            let _outer = Hurry::up();
            assert_eq!(now(), THREAD_PRIORITY_HIGHEST.0);
            drop(Hurry::up());
            assert_eq!(now(), THREAD_PRIORITY_HIGHEST.0, "somebody further out still needs it");
        }
        assert_eq!(now(), before);
    }
}
