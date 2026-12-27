//! Remembers the last changes Glider made to files, so that they can be taken back.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, Read, Seek, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use glider_core::{Stop, paths};
use serde::{Deserialize, Serialize};

use super::bin::{self, Stays};
use super::carry::{in_short, rename};
use super::pick::exists;
use super::plan::free_name;
use super::{Files, busy};
use crate::Answer;
use crate::win::{trouble, when};

/// How many changes can be taken back, one after the other.
const MOST_NOTES: usize = 30;
/// Room for the old contents of rewritten files.
const MOST_ROOM: u64 = 200 << 20;
/// How long one change waits for another one to finish.
const PATIENCE: Duration = Duration::from_secs(10);
/// How often the rest of a change is tried again before it is given up. Until then
/// nobody can get at the changes before it.
const MOST_TRIES: u32 = 3;

/// One thing that happened to one file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "did", rename_all = "snake_case")]
pub enum Change {
    /// Moved or renamed.
    Moved { from: PathBuf, to: PathBuf },
    /// Moved to another drive: `to` is a copy, and the old one lies in the Recycle Bin.
    Carried { from: PathBuf, place: PathBuf, to: PathBuf, seen: Seen },
    /// A file or folder with contents that was not there before.
    Made { path: PathBuf, seen: Seen },
    /// A new folder, empty at first.
    MadeFolder { path: PathBuf },
    /// `old` is a copy of the file as it was.
    Rewritten { path: PathBuf, old: PathBuf, seen: Seen },
    /// Now in the Recycle Bin, at `place`.
    Recycled { path: PathBuf, place: PathBuf },
}

/// Size and date of a file right after Glider touched it. If they differ later, somebody
/// has worked on it since, and that work must not be lost.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seen {
    size: u64,
    /// Nanoseconds since 1970.
    changed: u64,
}

impl Seen {
    pub fn now(path: &Path) -> Seen {
        let Ok(facts) = std::fs::metadata(path) else { return Seen { size: 0, changed: 0 } };
        let since = facts.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok());
        Seen { size: facts.len(), changed: since.map_or(0, |d| d.as_nanos() as u64) }
    }
}

/// Everything that one request did.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Note {
    /// "Moved 4 files to Downloads\PDFs"
    what: String,
    at: SystemTime,
    changes: Vec<Change>,
    /// How often it could not be taken back completely.
    #[serde(default)]
    tries: u32,
}

/// What came of putting new files into the Recycle Bin.
type Removed = HashMap<PathBuf, Result<(), Stays>>;

pub struct Journal {
    folder: PathBuf,
}

impl Journal {
    pub fn new(glider: &Path) -> Journal {
        Journal { folder: glider.join("undo") }
    }

    /// Starts a change. The next one waits until this one is finished, so two of them
    /// can never pull at the same files, not even when two Gliders run.
    pub fn start(&self, stop: &Stop) -> Result<Turn<'_>, String> {
        const IN_USE: i32 = 32;
        let until = Instant::now() + PATIENCE;
        loop {
            // Also after waiting, because a stop is meant for those in the line too.
            if stop.is_cancelled() {
                return Err("Stopped.".into());
            }
            match self.open_log() {
                Err(e) if e.raw_os_error() == Some(IN_USE) && Instant::now() < until => std::thread::sleep(Duration::from_millis(10)),
                Err(e) if e.raw_os_error() == Some(IN_USE) => return Err("Another change to files is still going on. Try again when it is done.".into()),
                // Without this file the work goes on. It only cannot be taken back.
                log => return Ok(self.begin(log.ok())),
            }
        }
    }

    /// Every step is written into this file at once, in case Glider is ended in the
    /// middle of many. Only one can have it open, which also keeps the others waiting.
    fn open_log(&self) -> io::Result<File> {
        std::fs::create_dir_all(&self.folder)?;
        File::options().read(true).write(true).create(true).truncate(false).share_mode(0).open(self.folder.join("now.jsonl"))
    }

    fn begin(&self, mut log: Option<File>) -> Turn<'_> {
        let mut left = String::new();
        if let Some(log) = &mut log {
            let _ = log.read_to_string(&mut left);
        }
        let changes: Vec<Change> = left.lines().map_while(|line| serde_json::from_str(line).ok()).collect();
        let mut turn = Turn { journal: self, changes, log };
        if !turn.changes.is_empty() {
            turn.save("Something that was cut off in the middle");
        }
        turn.empty_log();
        turn
    }

    fn list(&self) -> PathBuf {
        self.folder.join("journal.json")
    }

    /// A missing or damaged list only means that nothing can be taken back.
    fn load(&self) -> Vec<Note> {
        std::fs::read(self.list()).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
    }

    fn save(&self, mut notes: Vec<Note>) -> std::io::Result<()> {
        notes.drain(..notes.len().saturating_sub(MOST_NOTES));
        // The newest are worth the most, so count the room from the end.
        let mut room = MOST_ROOM;
        let old_enough = notes.iter().rposition(|note| {
            let size: u64 = note.copies().filter_map(|copy| std::fs::metadata(copy).ok()).map(|f| f.len()).sum();
            let is_full = size > room;
            room = room.saturating_sub(size);
            is_full
        });
        notes.drain(..old_enough.map_or(0, |last| last + 1));
        let text = serde_json::to_vec(&notes)?;
        paths::save(&self.list(), &text)?;
        self.sweep(&notes);
        Ok(())
    }

    /// Removes copies that no note needs any more.
    fn sweep(&self, notes: &[Note]) {
        for file in std::fs::read_dir(&self.folder).into_iter().flatten().flatten() {
            let path = file.path();
            let is_copy = path.extension().is_some_and(|e| e == "old");
            if is_copy && !notes.iter().flat_map(Note::copies).any(|kept| *kept == path) {
                let _ = std::fs::remove_file(path);
            }
        }
    }
}

impl Note {
    fn copies(&self) -> impl Iterator<Item = &PathBuf> {
        self.changes.iter().filter_map(|change| match change {
            Change::Rewritten { old, .. } => Some(old),
            _ => None,
        })
    }
}

/// A change that is being made right now.
pub struct Turn<'a> {
    journal: &'a Journal,
    changes: Vec<Change>,
    log: Option<File>,
}

impl Turn<'_> {
    pub fn add(&mut self, change: Change) {
        if let (Some(log), Ok(line)) = (&mut self.log, serde_json::to_string(&change)) {
            let _ = log.write_all(format!("{line}\n").as_bytes());
        }
        self.changes.push(change);
    }

    fn empty_log(&mut self) {
        if let Some(log) = &mut self.log {
            let _ = log.set_len(0).and_then(|()| log.rewind());
        }
    }

    /// Moves what was done from here into the list. True if that worked.
    fn save(&mut self, what: &str) -> bool {
        let mut notes = self.journal.load();
        let changes = without_doubles(std::mem::take(&mut self.changes));
        notes.push(Note { what: what.to_string(), at: SystemTime::now(), changes, tries: 0 });
        self.journal.save(notes).is_ok()
    }

    /// For something that was put right again at once.
    pub fn forget(&mut self, change: &Change) {
        self.changes.retain(|known| known != change);
    }

    /// Removes new folders again after nothing came to be in them.
    pub fn forget_folders(&mut self) {
        self.changes.reverse();
        self.changes.retain(|change| !matches!(change, Change::MadeFolder { path } if std::fs::remove_dir(path).is_ok()));
        self.changes.reverse();
    }

    /// Puts a copy of a file aside before it is rewritten.
    pub fn keep(&self, path: &Path) -> std::io::Result<PathBuf> {
        std::fs::create_dir_all(&self.journal.folder)?;
        let number = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let old = self.journal.folder.join(format!("{number}.old"));
        std::fs::copy(path, &old)?;
        Ok(old)
    }

    /// Writes down what was done. Returns the hint for the model, which is honest about
    /// it if the note could not be saved.
    pub fn finish(mut self, what: &str) -> &'static str {
        if self.changes.is_empty() {
            return "";
        }
        match self.save(what) {
            true => " do=undo takes it back.",
            false => " It cannot be taken back with do=undo, because Glider could not write its notes.",
        }
    }
}

/// A move to another drive is noted twice: first the copy, and then the whole move.
fn without_doubles(mut changes: Vec<Change>) -> Vec<Change> {
    let carried = |change: &Change| if let Change::Carried { to, .. } = change { Some(to.clone()) } else { None };
    let moved: HashSet<PathBuf> = changes.iter().filter_map(carried).collect();
    changes.retain(|change| !matches!(change, Change::Made { path, .. } if moved.contains(path)));
    changes
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        self.empty_log();
    }
}

impl Files {
    /// Takes back the last change that Glider made to files.
    pub(super) fn undo(&self, stop: &Stop) -> Answer {
        let turn = self.journal.start(stop)?;
        let mut notes = self.journal.load();
        let Some(mut note) = notes.pop() else {
            return Ok("Glider has not changed any files that it could take back.".into());
        };
        let mut remarks = Vec::new();
        let mut done = 0;
        // What could not be taken back, the latest first.
        let mut left = Vec::new();
        let removed = self.remove_new(&note.changes, stop);
        while !stop.is_cancelled()
            && let Some(change) = note.changes.pop()
        {
            match self.take_back(&change, &removed) {
                Err(Stays::ForNow(why)) => {
                    remarks.push(why);
                    left.push(change);
                }
                Err(Stays::ForGood(why)) => remarks.push(why),
                // The folder of something that has to stay for now is still needed.
                Ok(Some(_)) if !left.is_empty() && matches!(change, Change::MadeFolder { .. }) => left.push(change),
                Ok(remark) => {
                    done += 1;
                    remarks.extend(remark);
                }
            }
        }
        let was_stopped = !note.changes.is_empty();
        note.changes.extend(left.into_iter().rev());
        note.tries += u32::from(!was_stopped);
        let what = format!("{} ({})", note.what, when(note.at));
        let before = notes.last().map(|n| format!(" Before that: {} ({}). do=undo again takes that back too.", n.what, when(n.at)));
        let has_rest = !note.changes.is_empty() && note.tries < MOST_TRIES;
        if has_rest {
            notes.push(note);
        }
        let _ = self.journal.save(notes);
        drop(turn);
        let remarks = in_short(&remarks);
        match (was_stopped, has_rest, done) {
            (true, ..) => Err(format!("It was stopped halfway. do=undo again takes back the rest of: {what}.")),
            (_, true, 0) => Err(format!("This could not be taken back yet: {what}.{remarks} After that, do=undo tries it again.")),
            (_, true, _) => Ok(format!("Taken back, but not all of it: {what}.{remarks} After that, do=undo again takes back the rest.")),
            (_, _, 0) => Err(format!("This could not be taken back: {what}.{remarks}")),
            _ => Ok(format!("Taken back: {what}.{remarks}{}", before.unwrap_or_default())),
        }
    }

    /// Puts all new files into the Recycle Bin, if nobody has worked on them since. All
    /// at once, because that is slow. Says for each one if it went.
    fn remove_new(&self, changes: &[Change], stop: &Stop) -> Removed {
        let mut new = Vec::new();
        for change in changes {
            match change {
                // The date of a folder says little about the files in it. They are safe
                // in the Recycle Bin anyway.
                Change::Made { path, seen } if path.is_dir() || Seen::now(path) == *seen => new.push(path.clone()),
                // Without the old one, the copy is all there is.
                Change::Carried { place, to, seen, .. } if exists(place) && (to.is_dir() || Seen::now(to) == *seen) => new.push(to.clone()),
                _ => {}
            }
        }
        new.retain(|path| exists(path));
        let mut out = HashMap::new();
        bin::recycle(&new, stop, |path, outcome| {
            out.insert(path.to_path_buf(), outcome.map(|_| ()));
        });
        out
    }

    /// Says why a new file is still there after `remove_new`, or that it is gone.
    fn is_gone(&self, path: &Path, removed: &Removed) -> Result<(), Stays> {
        if !exists(path) {
            return Ok(());
        }
        let name = self.places.short(path);
        Err(match removed.get(path) {
            Some(Err(Stays::ForNow(why))) => Stays::ForNow(format!("{name}: {why}")),
            Some(Err(Stays::ForGood(why))) => Stays::ForGood(format!("{name}: {why}")),
            _ => Stays::ForGood(format!("{name} was changed since, so it stays.")),
        })
    }

    /// A remark means that it worked, but not quite as somebody would expect.
    fn take_back(&self, change: &Change, removed: &Removed) -> Result<Option<String>, Stays> {
        let name = |path: &Path| self.places.short(path);
        match change {
            Change::Moved { from, to } => {
                if !exists(to) {
                    return Err(Stays::ForGood(format!("{} is not there any more.", name(to))));
                }
                self.come_back(from, |free| rename(to, free).map_err(|e| format!("{}: {}", name(to), busy::explain(&e, to))))
            }
            Change::Carried { from, place, to, .. } if !exists(place) => {
                Err(Stays::ForGood(format!("The old {} is no longer in the Recycle Bin, so {} stays.", name(from), name(to))))
            }
            Change::Carried { from, place, to, .. } => match removed.get(to) {
                // A memory stick has no Recycle Bin, so the copy on it stays.
                Some(Err(Stays::ForGood(why))) => {
                    self.restore(from, place).map(|remark| Some(remark.unwrap_or_else(|| format!("{} is still there too. {why}", name(to)))))
                }
                _ => self.is_gone(to, removed).and_then(|()| self.restore(from, place)),
            },
            Change::Recycled { path, place } => self.restore(path, place),
            Change::Made { path, .. } => self.is_gone(path, removed).map(|()| None),
            // This only works if the folder is empty again.
            Change::MadeFolder { path } => match std::fs::remove_dir(path) {
                Err(_) if exists(path) => Ok(Some(format!("{} stays, because something else is in it.", name(path)))),
                _ => Ok(None),
            },
            Change::Rewritten { path, old, seen } => {
                if Seen::now(path) != *seen {
                    return Err(Stays::ForGood(format!("{} was changed since, so it stays as it is.", name(path))));
                }
                std::fs::copy(old, path).map(|_| None).map_err(|e| Stays::ForNow(format!("{}: {}", name(path), busy::explain(&e, path))))
            }
        }
    }

    /// Brings something back from its place in the Recycle Bin.
    pub(super) fn restore(&self, path: &Path, place: &Path) -> Result<Option<String>, Stays> {
        let name = self.places.short(path);
        if !exists(place) {
            return Err(Stays::ForGood(format!("{name} is no longer in the Recycle Bin.")));
        }
        self.come_back(path, |free| bin::restore(place, free).map_err(|e| format!("{name}: {}", trouble(&e))))
    }

    /// Brings a file back to its old place, or next to it if that is taken by now.
    fn come_back(&self, path: &Path, bring: impl Fn(&Path) -> Result<(), String>) -> Result<Option<String>, Stays> {
        if let Some(folder) = path.parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        let free = free_name(path, &exists);
        bring(&free).map_err(Stays::ForNow)?;
        Ok((free != path).then(|| format!("{} came back as {}, because the old name is taken.", self.places.short(path), self.places.short(&free))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::places::Places;
    use crate::testing::Folder;

    #[test]
    fn what_went_to_a_memory_stick_comes_back_although_the_copy_stays() {
        let temp = Folder::new();
        let files = Files::new(Places::inside(temp.path()), &temp.path().join(".glider-test"), &[]);
        // The place in the Recycle Bin, and the copy on the stick.
        let (place, to) = (temp.file("bin/$R1.jpg", "sea"), temp.file("stick/sea.jpg", "sea"));
        let from = temp.path().join(r"Pictures\sea.jpg");
        let change = Change::Carried { from: from.clone(), place: place.clone(), to: to.clone(), seen: Seen::now(&to) };
        let removed = Removed::from([(to.clone(), Err(Stays::ForGood("That drive has no Recycle Bin, so it was left alone.".into())))]);
        let remark = files.take_back(&change, &removed).unwrap().unwrap();
        assert!(remark.contains("sea.jpg is still there too. That drive has no"), "{remark}");
        assert!(from.exists() && to.exists() && !place.exists());

        // One that was changed since is newer than the old one, so nothing moves.
        std::fs::rename(&from, &place).unwrap();
        assert!(matches!(files.take_back(&change, &Removed::new()), Err(Stays::ForGood(why)) if why.contains("changed since")));
        assert!(!from.exists() && place.exists());
    }
}
