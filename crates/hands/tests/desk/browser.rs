//! A copy of Microsoft Edge of our own, with an empty profile, on the hidden desktop.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::stage::{Clipboard, Tied, is_running};

/// Browsers keep their settings in a folder. Ours is empty, and has the number of the
/// process that made it in its name.
const PROFILE: &str = "glider-hands-edge-";

pub struct Browser {
    process: Option<Tied>,
    profile: PathBuf,
}

impl Browser {
    /// `None` if Edge is not installed where Windows puts it.
    pub fn start(query: &str) -> Option<Browser> {
        Browser::open("page.html", query)
    }

    /// One of the pages next to this file.
    pub fn open(file: &str, query: &str) -> Option<Browser> {
        const PROGRAM: &str = r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe";
        const PLAIN: &str = "--no-first-run --no-default-browser-check --disable-background-networking --disable-component-update --disable-sync \
                             --disable-extensions --mute-audio --disable-default-apps --no-service-autorun --disable-backgrounding-occluded-windows --disable-renderer-backgrounding --disable-background-timer-throttling --disable-features=CalculateNativeWinOcclusion --window-size=1100,900 --window-position=40,20";
        if !Path::new(PROGRAM).exists() {
            return None;
        }
        delete_old_profiles();
        let name = format!("{PROFILE}{}-{}{}", std::process::id(), file.len(), query.len());
        let profile = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        let page = format!("{}/tests/desk/{file}", env!("CARGO_MANIFEST_DIR")).replace('\\', "/");
        let line = format!("\"{PROGRAM}\" --user-data-dir=\"{}\" {PLAIN} \"file:///{page}{query}\"", profile.display());
        let process = Tied::start(&line, None, Clipboard::AsUsual)?;
        Some(Browser { process: Some(process), profile })
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        self.process.take();
        // On a busy PC, ended programs hold on to their files for a while.
        let until = Instant::now() + Duration::from_secs(20);
        while std::fs::remove_dir_all(&self.profile).is_err() {
            if Instant::now() > until {
                return println!("  the browser still holds on to its empty profile, so the next run will delete it");
            }
            std::thread::sleep(Duration::from_millis(300));
        }
    }
}

/// What earlier runs could not delete, unless they are still going on.
fn delete_old_profiles() {
    let folders = std::fs::read_dir(env!("CARGO_TARGET_TMPDIR")).into_iter().flatten().flatten();
    for folder in folders {
        let name = folder.file_name().to_string_lossy().into_owned();
        let maker = name.strip_prefix(PROFILE).and_then(|rest| rest.split('-').next()?.parse().ok());
        if maker.is_some_and(|pid| !is_running(pid)) {
            let _ = std::fs::remove_dir_all(folder.path());
        }
    }
}
