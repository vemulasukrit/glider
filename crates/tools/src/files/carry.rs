//! Carries out a plan: moves, renames and copies. Never writes over anything, and notes
//! every step so that it can be taken back.

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::io;
use std::path::{Path, PathBuf};

use glider_core::Stop;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    COPY_FILE_FAIL_IF_EXISTS, COPYPROGRESSROUTINE_PROGRESS, CopyFileExW, LPPROGRESS_ROUTINE_CALLBACK_REASON, MOVE_FILE_FLAGS, MoveFileExW, PROGRESS_CANCEL,
    PROGRESS_CONTINUE,
};
use windows::core::PCWSTR;

use super::bin::Stays;
use super::journal::{Change, Seen, Turn};
use super::pick::exists;
use super::plan::{Plan, Step, file_name, free_name};
use super::{Files, bin, busy};
use crate::Answer;
use crate::win::{io_error, wide_path};

/// `ERROR_NOT_SAME_DEVICE`: the new place is on another drive.
const OTHER_DRIVE: i32 = 17;

/// What came of a plan so far.
#[derive(Default)]
struct Work {
    done: Vec<Step>,
    new_folders: Vec<PathBuf>,
    /// What went wrong, or what the user should know although it worked.
    remarks: Vec<String>,
    /// What was in the way, and where it lies in the Recycle Bin now, or why it stayed.
    cleared: HashMap<PathBuf, Result<PathBuf, Stays>>,
    /// Copied to another drive. The old ones still have to go.
    copied: Vec<Step>,
}

impl Files {
    pub(super) fn carry(&self, plan: Plan, stop: &Stop) -> Answer {
        if plan.steps.is_empty() {
            return Ok("Nothing to do: everything is there already.".into());
        }
        let verb = if plan.is_copy { "copied" } else { "moved" };
        let mut turn = self.journal.start(stop)?;
        let mut work = Work { cleared: self.clear_the_way(&plan, stop, &mut turn), ..Work::default() };
        for mut step in plan.steps {
            if stop.is_cancelled() {
                work.remarks.push("It was stopped before the rest.".into());
                break;
            }
            match self.do_step(&mut step, plan.is_copy, stop, &mut turn, &mut work) {
                Ok(()) => work.done.push(step),
                Err(why) => work.remarks.push(format!("{} was not {verb}. {why}", self.places.short(&step.from))),
            }
        }
        self.bring_back(&mut turn, &mut work);
        self.send_off(stop, &mut turn, &mut work);
        let remarks = in_short(&work.remarks);
        if work.done.is_empty() {
            // Half a copy may be left over, and that can be taken back.
            turn.forget_folders();
            let hint = turn.finish("Started a copy");
            return Err(format!("{}{hint}", remarks.trim_start()));
        }
        let what = self.told(&work.done, plan.is_copy);
        let mut out = format!("{what}{}.", self.told_folders(&work));
        for step in work.done.iter().filter(|s| s.wanted != s.to).take(5) {
            out.push_str(&format!(" {} was there already, so the new one is {}.", file_name(&step.wanted), file_name(&step.to)));
        }
        out.push_str(&remarks);
        out.push_str(turn.finish(&what));
        Ok(out)
    }

    /// Puts what will be replaced into the Recycle Bin, all at once because that is slow.
    fn clear_the_way(&self, plan: &Plan, stop: &Stop, turn: &mut Turn) -> HashMap<PathBuf, Result<PathBuf, Stays>> {
        let old: Vec<PathBuf> = plan.steps.iter().filter(|s| s.replaces && exists(&s.to)).map(|s| s.to.clone()).collect();
        let mut out = HashMap::new();
        bin::recycle(&old, stop, |path, outcome| {
            if let Ok(place) = &outcome {
                turn.add(Change::Recycled { path: path.to_path_buf(), place: place.clone() });
            }
            out.insert(path.to_path_buf(), outcome);
        });
        out
    }

    fn do_step(&self, step: &mut Step, is_copy: bool, stop: &Stop, turn: &mut Turn, work: &mut Work) -> Result<(), String> {
        if let Some(Err(stays)) = work.cleared.get(&step.to) {
            return Err(format!("{} is in the way. {}", self.places.short(&step.to), stays.why()));
        }
        // The name may still belong to something that was copied to another drive.
        if !work.copied.is_empty() && exists(&step.to) {
            self.send_off(stop, turn, work);
        }
        if let Some(folder) = step.to.parent() {
            work.new_folders.extend(make_folder(folder, turn).map_err(|e| busy::explain(&e, folder))?);
        }
        let wanted = step.to.clone();
        self.bring(step, is_copy, stop, turn, work)?;
        work.cleared.remove(&wanted);
        Ok(())
    }

    /// Where no new file came, the old one goes back to its place.
    fn bring_back(&self, turn: &mut Turn, work: &mut Work) {
        for (path, outcome) in work.cleared.drain() {
            let Ok(place) = outcome else { continue };
            match self.restore(&path, &place) {
                Ok(remark) => {
                    turn.forget(&Change::Recycled { path, place });
                    work.remarks.extend(remark);
                }
                Err(stays) => work.remarks.push(format!("The old one is in the Recycle Bin now. {}", stays.why())),
            }
        }
    }

    /// Puts what was copied to another drive into the Recycle Bin of the old one. The
    /// copies are complete by now.
    fn send_off(&self, stop: &Stop, turn: &mut Turn, work: &mut Work) {
        let copied = std::mem::take(&mut work.copied);
        let old: Vec<PathBuf> = copied.iter().map(|step| step.from.clone()).collect();
        let mut waiting: HashMap<&Path, &Path> = copied.iter().map(|step| (step.from.as_path(), step.to.as_path())).collect();
        let (mut kept, mut reason) = (Vec::new(), String::new());
        bin::recycle(&old, stop, |from, outcome| {
            let Some(to) = waiting.remove(from) else { return };
            match outcome {
                Ok(place) => turn.add(Change::Carried { from: from.to_path_buf(), place, to: to.to_path_buf(), seen: Seen::now(to) }),
                Err(stays) => {
                    kept.push(from.to_path_buf());
                    reason = stays.why().to_string();
                }
            }
        });
        if !kept.is_empty() {
            work.remarks.push(format!("Still at the old place too: {}. {reason}", self.names(&kept, 3)));
        }
        if !waiting.is_empty() {
            work.remarks.push("It was stopped before the old ones were gone from the other drive.".into());
        }
    }

    fn bring(&self, step: &mut Step, is_copy: bool, stop: &Stop, turn: &mut Turn, work: &mut Work) -> Result<(), String> {
        if !is_copy {
            match unless_taken(step, |step| rename(&step.from, &step.to)) {
                Ok(()) => {
                    turn.add(Change::Moved { from: step.from.clone(), to: step.to.clone() });
                    return Ok(());
                }
                Err(e) if e.raw_os_error() != Some(OTHER_DRIVE) => return Err(busy::explain(&e, &step.from)),
                Err(_) => {}
            }
        }
        self.copy_over(step, stop, turn)?;
        if !is_copy {
            work.copied.push(step.clone());
        }
        Ok(())
    }

    fn copy_over(&self, step: &mut Step, stop: &Stop, turn: &mut Turn) -> Result<(), String> {
        let copied = unless_taken(step, |step| copy(&step.from, &step.to, stop));
        let is_ours = !copied.as_ref().is_err_and(is_taken);
        if is_ours && exists(&step.to) {
            turn.add(Change::Made { path: step.to.clone(), seen: Seen::now(&step.to) });
        }
        copied.map_err(|e| if stop.is_cancelled() { "It was stopped.".into() } else { busy::explain(&e, &step.from) })
    }

    /// "Moved 4 files to Downloads\PDFs" or "Renamed Downloads\a.pdf to b.pdf".
    fn told(&self, done: &[Step], is_copy: bool) -> String {
        let folder = |path: &Path| path.parent().map(|p| self.places.short(p)).unwrap_or_default();
        let keeps_name = |s: &Step| file_name(&s.from) == file_name(&s.wanted);
        let is_rename = !is_copy && done.iter().all(|s| s.from.parent() == s.to.parent());
        let verb = if is_copy { "Copied" } else { "Moved" };
        if let [one] = done {
            let from = self.places.short(&one.from);
            return match is_rename {
                true => format!("Renamed {from} to {}", file_name(&one.to)),
                false if one.wanted == one.to && keeps_name(one) => format!("{verb} {from} to {}", folder(&one.to)),
                false => format!("{verb} {from} to {}", self.places.short(&one.to)),
            };
        }
        let mut folders: Vec<(String, usize)> = Vec::new();
        for step in done {
            let folder = folder(&step.to);
            match folders.iter_mut().find(|(known, _)| *known == folder) {
                Some((_, n)) => *n += 1,
                None => folders.push((folder, 1)),
            }
        }
        let count = count(done.iter().map(|s| s.to.as_path()));
        let more = if done.len() > 4 { format!(" and {} more", done.len() - 4) } else { String::new() };
        let names: Vec<String> = done.iter().take(4).map(|s| format!("{} → {}", file_name(&s.from), file_name(&s.to))).collect();
        let names = format!("{}{more}", names.join(", "));
        match folders.as_slice() {
            [(folder, _)] if is_rename => format!("Renamed {count} in {folder}: {names}"),
            [(folder, _)] if done.iter().all(keeps_name) => format!("{verb} {count} to {folder}"),
            [(folder, _)] => format!("{verb} {count} to {folder}: {names}"),
            many => {
                let each: Vec<String> = many.iter().take(12).map(|(folder, n)| format!("{n} to {folder}")).collect();
                format!("{verb} {count}: {}", each.join(", "))
            }
        }
    }

    fn told_folders(&self, work: &Work) -> String {
        // Only those that hold something now, not the ones above them.
        let used: HashSet<&Path> = work.done.iter().filter_map(|s| s.to.parent()).collect();
        match work.new_folders.iter().filter(|f| used.contains(f.as_path())).count() {
            0 => String::new(),
            1 => " (a new folder)".into(),
            n => format!(" ({n} new folders)"),
        }
    }
}

/// Tries again under another name if somebody else took the name in the meantime.
fn unless_taken(step: &mut Step, work: impl Fn(&Step) -> io::Result<()>) -> io::Result<()> {
    for _ in 0..20 {
        match work(step) {
            Err(e) if is_taken(&e) => step.to = free_name(&step.wanted, &exists),
            result => return result,
        }
    }
    work(step)
}

fn is_taken(why: &io::Error) -> bool {
    matches!(why.raw_os_error(), Some(80 | 183))
}

/// Makes a folder and those above it. Returns the ones that are new.
pub fn make_folder(folder: &Path, turn: &mut Turn) -> io::Result<Vec<PathBuf>> {
    let missing: Vec<PathBuf> = folder.ancestors().take_while(|f| !f.is_dir()).map(Path::to_path_buf).collect();
    for folder in missing.iter().rev() {
        std::fs::create_dir(folder)?;
        turn.add(Change::MadeFolder { path: folder.clone() });
    }
    Ok(missing)
}

/// Moves within one drive. Rust's own `rename` would write over an existing file.
pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
    let (from, to) = (wide_path(from), wide_path(to));
    // SAFETY: both names end with a zero.
    unsafe { MoveFileExW(PCWSTR(from.as_ptr()), PCWSTR(to.as_ptr()), MOVE_FILE_FLAGS(0)) }.map_err(io_error)
}

/// Copies a file, or a folder with everything in it.
fn copy(from: &Path, to: &Path, stop: &Stop) -> io::Result<()> {
    if !from.is_dir() {
        return copy_file(from, to, stop);
    }
    std::fs::create_dir(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        // A link would lead out of this folder, maybe in a circle.
        if !entry.file_type()?.is_symlink() {
            copy(&entry.path(), &to.join(entry.file_name()), stop)?;
        }
    }
    Ok(())
}

fn copy_file(from: &Path, to: &Path, stop: &Stop) -> io::Result<()> {
    let (from, to) = (wide_path(from), wide_path(to));
    let data: *const Stop = stop;
    // SAFETY: the names end with a zero, and `stop` lives until the call returns.
    let result = unsafe { CopyFileExW(PCWSTR(from.as_ptr()), PCWSTR(to.as_ptr()), Some(go_on), Some(data.cast()), None, COPY_FILE_FAIL_IF_EXISTS) };
    result.map_err(io_error)
}

/// Windows asks this after every piece, so that a large copy can be stopped.
unsafe extern "system" fn go_on(
    _: i64,
    _: i64,
    _: i64,
    _: i64,
    _: u32,
    _: LPPROGRESS_ROUTINE_CALLBACK_REASON,
    _: HANDLE,
    _: HANDLE,
    stop: *const c_void,
) -> COPYPROGRESSROUTINE_PROGRESS {
    // SAFETY: this is the reference handed over in `copy_file`, which outlives the copy.
    let stop = unsafe { &*stop.cast::<Stop>() };
    if stop.is_cancelled() { PROGRESS_CANCEL } else { PROGRESS_CONTINUE }
}

/// "1 file", "3 files and 2 folders"
pub fn count<'a>(paths: impl Iterator<Item = &'a Path>) -> String {
    let (folders, files): (Vec<&Path>, Vec<&Path>) = paths.partition(|p| p.is_dir());
    let say = |n: usize, one: &str| format!("{n} {one}{}", if n == 1 { "" } else { "s" });
    match (files.len(), folders.len()) {
        (files, 0) => say(files, "file"),
        (0, folders) => say(folders, "folder"),
        (files, folders) => format!("{} and {}", say(files, "file"), say(folders, "folder")),
    }
}

/// The first few remarks, each behind a space.
pub fn in_short(remarks: &[String]) -> String {
    let mut out: String = remarks.iter().take(5).map(|r| format!(" {r}")).collect();
    if remarks.len() > 5 {
        out.push_str(&format!(" And {} more like this.", remarks.len() - 5));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ask::Ask;
    use crate::files::places::Places;
    use crate::testing::Folder;
    use serde_json::json;

    /// Moves a file the way that it goes to another drive.
    fn move_far(files: &Files, from: &Path, to: &Path) {
        let stop = Stop::new();
        let mut step = Step { from: from.into(), to: to.into(), replaces: false, wanted: to.into() };
        let mut turn = files.journal.start(&stop).unwrap();
        files.copy_over(&mut step, &stop, &mut turn).unwrap();
        let mut work = Work { copied: vec![step], ..Work::default() };
        files.send_off(&stop, &mut turn, &mut work);
        assert_eq!(work.remarks, [""; 0]);
        turn.finish("Moved it");
    }

    #[test]
    fn a_move_to_another_drive_can_be_taken_back() {
        let temp = Folder::new();
        let files = Files::new(Places::inside(temp.path()), &temp.path().join(".glider-test"), &[]);
        let undo = || files.call(&Ask::read(&json!({"do": "undo"}), "paths"), None, &Stop::new());
        let (from, to) = (temp.file("Downloads/film.mp4", "a film"), temp.path().join(r"Pictures\film.mp4"));
        move_far(&files, &from, &to);
        assert!(!from.exists() && to.exists());
        assert!(undo().unwrap().starts_with("Taken back: Moved it"));
        assert!(from.exists() && !to.exists());

        // Somebody empties the Recycle Bin. Now the copy is all there is, so it stays.
        move_far(&files, &from, &to);
        crate::testing::empty_bin_of(&from);
        let said = undo().unwrap_err();
        assert!(said.contains("no longer in the Recycle Bin") && to.exists(), "{said}");
    }
}
