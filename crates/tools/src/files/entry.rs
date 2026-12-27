//! One file or folder as it lies on the disk, and a quick walk through many of them.

use std::collections::VecDeque;
use std::fs::{DirEntry, Metadata};
use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::{Instant, SystemTime};

use glider_core::Stop;

use crate::win::never_ask_for_a_disk;

#[derive(Clone, Debug)]
pub struct Entry {
    pub path: PathBuf,
    pub is_folder: bool,
    pub size: u64,
    pub changed: SystemTime,
    /// It is kept in the cloud, and opening it would start a download.
    pub is_online_only: bool,
    /// Like `desktop.ini`. Explorer does not show it either.
    pub is_hidden: bool,
}

impl Entry {
    pub fn of(path: &Path) -> io::Result<Entry> {
        Ok(Entry::new(path.to_path_buf(), &std::fs::metadata(path)?))
    }

    fn new(path: PathBuf, facts: &Metadata) -> Entry {
        const HIDDEN: u32 = 0x2;
        /// Offline, or "fetch it when somebody opens or reads it".
        const ONLINE: u32 = 0x1000 | 0x4_0000 | 0x40_0000;
        Entry {
            path,
            is_folder: facts.is_dir(),
            size: facts.len(),
            changed: facts.modified().unwrap_or(SystemTime::UNIX_EPOCH),
            is_online_only: !facts.is_dir() && facts.file_attributes() & ONLINE != 0,
            is_hidden: facts.file_attributes() & HIDDEN != 0,
        }
    }

    /// From the list of a folder, which already holds size and dates. Only a link needs
    /// a second look, to see if there is a folder behind it.
    fn listed(found: &DirEntry) -> Option<(Entry, bool)> {
        let facts = found.metadata().ok()?;
        let is_link = facts.is_symlink();
        let entry = if is_link { Entry::of(&found.path()).ok()? } else { Entry::new(found.path(), &facts) };
        Some((entry, is_link))
    }

    pub fn name(&self) -> String {
        self.path.file_name().unwrap_or_default().to_string_lossy().into_owned()
    }
}

/// What is in a folder, without hidden things.
pub fn entries(folder: &Path) -> io::Result<Vec<Entry>> {
    let all = std::fs::read_dir(folder)?.flatten().filter_map(|found| Entry::listed(&found));
    Ok(all.map(|(entry, _)| entry).filter(|e| !e.is_hidden).collect())
}

/// Goes through folders and everything below them, the nearest first. `enter` says if a
/// folder should be opened. Returns false if time ran out or the user stopped it.
pub fn walk(folders: Vec<PathBuf>, stop: &Stop, until: Instant, enter: &(dyn Fn(&Entry) -> bool + Sync), visit: &(dyn Fn(Entry) + Sync)) -> bool {
    struct Queue {
        waiting: VecDeque<PathBuf>,
        /// How many threads are in a folder and may still add to `waiting`.
        busy: usize,
    }
    let queue = Mutex::new(Queue { waiting: folders.into(), busy: 0 });
    let news = Condvar::new();
    let gave_up = AtomicBool::new(false);
    let next = || {
        let mut queue = queue.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if gave_up.load(Ordering::Relaxed) {
                return None;
            }
            if let Some(folder) = queue.waiting.pop_front() {
                queue.busy += 1;
                return Some(folder);
            }
            if queue.busy == 0 {
                return None;
            }
            queue = news.wait(queue).unwrap_or_else(PoisonError::into_inner);
        }
    };
    let work = || {
        while let Some(folder) = next() {
            let mut deeper = Vec::new();
            for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
                if stop.is_cancelled() || Instant::now() > until {
                    gave_up.store(true, Ordering::Relaxed);
                    break;
                }
                let Some((entry, is_link)) = Entry::listed(&entry) else { continue };
                // A link to another folder could lead in a circle.
                if entry.is_folder && !is_link && enter(&entry) {
                    deeper.push(entry.path.clone());
                }
                visit(entry);
            }
            let mut queue = queue.lock().unwrap_or_else(PoisonError::into_inner);
            queue.waiting.extend(deeper);
            queue.busy -= 1;
            news.notify_all();
        }
    };
    in_parallel(work);
    !gave_up.load(Ordering::Relaxed)
}

/// Runs the same work on a few threads at once, this one included. One core stays
/// free, because the user is working on this PC too.
pub fn in_parallel(work: impl Fn() + Sync) {
    let helpers = std::thread::available_parallelism().map_or(1, |n| n.get().saturating_sub(2)).min(6);
    std::thread::scope(|scope| {
        for _ in 0..helpers {
            let help = || {
                never_ask_for_a_disk();
                work();
            };
            // Without a helper it only takes longer.
            let _ = std::thread::Builder::new().name("glider-files".into()).spawn_scoped(scope, help);
        }
        work();
    });
}
