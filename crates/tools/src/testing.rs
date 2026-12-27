//! Helpers for tests.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, PoisonError};

use windows::Win32::System::StationsAndDesktops::{
    CreateDesktopW, CreateWindowStationW, DESKTOP_CONTROL_FLAGS, GetThreadDesktop, HDESK, SetProcessWindowStation, SetThreadDesktop,
};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::core::w;

/// What the tests put into the Recycle Bin of this PC: the old path, and the place in there.
static IN_BIN: Mutex<Vec<(PathBuf, PathBuf)>> = Mutex::new(Vec::new());

/// A new, empty folder under the system's temp folder. Gone at the end of the test,
/// together with everything from it that went into the Recycle Bin.
pub struct Folder(PathBuf);

impl Folder {
    pub fn new() -> Folder {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!("glider-tools-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&path).unwrap();
        // Tests compare paths, and TEMP is often written with short names.
        Folder(super::files::protect::real(&path))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// Writes a file and gives its path. Missing folders are made.
    pub fn file(&self, name: &str, text: impl AsRef<[u8]>) -> PathBuf {
        let path = self.0.join(name.replace('/', r"\"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
        empty_bin_of(&self.0);
    }
}

/// Removes what the tests put into the Recycle Bin from this path, and nothing else.
pub fn empty_bin_of(path: &Path) {
    let mut all = IN_BIN.lock().unwrap_or_else(PoisonError::into_inner);
    for (_, place) in all.extract_if(.., |(old, _)| old.starts_with(path)) {
        // Nothing is there any more if the test took it back.
        let _ = if place.is_dir() { std::fs::remove_dir_all(&place) } else { std::fs::remove_file(&place) };
        if let Some(name) = place.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_prefix("$R")) {
            let _ = std::fs::remove_file(place.with_file_name(format!("$I{name}")));
        }
    }
}

/// Remembers something in the Recycle Bin that has to go at the end of the test.
pub fn note_in_bin(path: &Path, place: Option<&Path>) {
    if let Some(place) = place {
        IN_BIN.lock().unwrap_or_else(PoisonError::into_inner).push((path.to_path_buf(), place.to_path_buf()));
    }
}

/// Runs a test in a process of its own, on a desktop that nobody sees and with a
/// clipboard that nobody uses, so that it cannot touch those of the user. `test` is the
/// full name of the test. What an earlier test copied may still be there.
pub fn in_a_world_of_its_own(test: &str, work: impl FnOnce()) {
    const MARK: &str = "GLIDER_TEST_WORLD";
    if std::env::var_os(MARK).is_some() {
        Station::new().enter();
        return work();
    }
    // Windows gives all of them the same clipboard, so they take turns.
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    const NO_WINDOW: u32 = 0x0800_0000;
    let again = Command::new(std::env::current_exe().unwrap()).args([test, "--exact"]).env(MARK, "1").creation_flags(NO_WINDOW).output().unwrap();
    let said = String::from_utf8_lossy(&again.stdout);
    assert!(again.status.success() && said.contains("1 passed"), "{said}{}", String::from_utf8_lossy(&again.stderr));
}

/// The invisible desktop of such a test.
#[derive(Clone, Copy)]
pub struct Station(HDESK);

// SAFETY: a desktop may be used by all threads of its process.
unsafe impl Send for Station {}

impl Station {
    fn new() -> Station {
        const EVERYTHING: u32 = 0x0200_0000;
        // SAFETY: both live until the process ends. This thread has no windows yet.
        unsafe {
            SetProcessWindowStation(CreateWindowStationW(None, 0, EVERYTHING, None).unwrap()).unwrap();
            Station(CreateDesktopW(w!("glider-test"), None, None, DESKTOP_CONTROL_FLAGS(0), EVERYTHING, None).unwrap())
        }
    }

    pub fn current() -> Station {
        // SAFETY: only asks.
        Station(unsafe { GetThreadDesktop(GetCurrentThreadId()) }.unwrap())
    }

    /// Every thread has to do this before its first call that needs a desktop.
    pub fn enter(self) {
        // SAFETY: the desktop stays open until the process ends.
        unsafe { SetThreadDesktop(self.0) }.unwrap();
    }
}
