//! The Recycle Bin. Glider never deletes anything for good, so before every delete it
//! makes sure that Windows will really keep the file.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use glider_core::Stop;
use windows::Win32::Foundation::E_ABORT;
use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetVolumeNameForVolumeMountPointW, GetVolumePathNameW, MOVE_FILE_FLAGS, MoveFileExW};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::Shell::{
    COPYENGINE_E_ACCESS_DENIED_DEST, COPYENGINE_E_ACCESS_DENIED_SRC, COPYENGINE_E_PATH_TOO_DEEP_DEST, COPYENGINE_E_PATH_TOO_DEEP_SRC,
    COPYENGINE_E_SHARING_VIOLATION_DEST, COPYENGINE_E_SHARING_VIOLATION_SRC, FOF_ALLOWUNDO, FOF_NO_UI, FOFX_RECYCLEONDELETE, FileOperation, IFileOperation,
    IFileOperationProgressSink, IFileOperationProgressSink_Impl, IShellItem, SHCreateItemFromParsingName, SIGDN_FILESYSPATH, TSF_DELETE_RECYCLE_IF_POSSIBLE,
};
use windows::core::{HRESULT, PCWSTR, Ref, implement};

use super::entry::{Entry, walk};
use crate::win::{Com, io_error, take_string, trouble, wide, wide_path};

/// So many files go to Windows at once. A run takes nearly as long for one as for all of
/// them, but where they went is only known at its end.
const AT_ONCE: usize = 100;

/// How long it may take to add up what is in a folder.
const LONGEST_COUNT: Duration = Duration::from_secs(5);

/// Why something stays where it is.
#[derive(Debug)]
pub enum Stays {
    /// Trying it again would not help.
    ForGood(String),
    /// Something is in the way right now, such as a program that has the file open.
    ForNow(String),
}

impl Stays {
    pub fn why(&self) -> &str {
        match self {
            Stays::ForGood(why) | Stays::ForNow(why) => why,
        }
    }
}

/// Puts files and folders into the Recycle Bin. `tell` hears for each one where it lies
/// in there, so that it can come back, or why it stayed. After a stop the rest stays, and
/// `tell` hears nothing about it.
pub fn recycle(paths: &[PathBuf], stop: &Stop, mut tell: impl FnMut(&Path, Result<PathBuf, Stays>)) {
    let _com = Com::shell();
    let mut bins = Bins::default();
    for some in paths.chunks(AT_ONCE) {
        let mut waiting = Vec::new();
        for path in some {
            match bins.will_keep(path) {
                Ok(()) => waiting.push(path.as_path()),
                Err(why) => tell(path, Err(Stays::ForGood(why))),
            }
        }
        while !waiting.is_empty() && !stop.is_cancelled() {
            let heard = delete(&waiting, stop);
            let (done, rest): (Vec<_>, Vec<_>) = waiting.iter().zip(heard).partition(|(_, heard)| heard.is_done);
            // One that is refused ends the whole run, so the others get another one.
            if done.is_empty() && !stop.is_cancelled() {
                rest.iter().for_each(|(path, _)| tell(path, Err(Stays::ForNow("Windows did not do it and gave no reason.".into()))));
                break;
            }
            done.into_iter().for_each(|(path, heard)| tell(path, heard.outcome(path)));
            waiting = rest.into_iter().map(|(path, _)| *path).collect();
        }
    }
}

/// Takes a file back out of the Recycle Bin.
pub fn restore(place: &Path, path: &Path) -> std::io::Result<()> {
    let (from, to) = (wide_path(place), wide_path(path));
    // SAFETY: both names end with a zero. Without a flag nothing is written over.
    unsafe { MoveFileExW(PCWSTR(from.as_ptr()), PCWSTR(to.as_ptr()), MOVE_FILE_FLAGS(0)) }.map_err(io_error)?;
    // Next to every `$R…` file lies a small `$I…` file with its old name.
    if let Some(name) = place.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_prefix("$R")) {
        let _ = std::fs::remove_file(place.with_file_name(format!("$I{name}")));
    }
    Ok(())
}

/// Hands all of them to Windows in one go. Says for each one what came of it.
fn delete(paths: &[&Path], stop: &Stop) -> Vec<Heard> {
    let heard = Arc::new(Mutex::new(vec![Heard::default(); paths.len()]));
    let work = || {
        // SAFETY: plain COM calls on this thread. Each name lives until its call returns.
        unsafe {
            let work: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
            work.SetOperationFlags(FOF_NO_UI | FOF_ALLOWUNDO | FOFX_RECYCLEONDELETE)?;
            for (at, path) in paths.iter().enumerate() {
                let sink = Sink { at, heard: heard.clone(), stop: stop.clone() };
                let name = wide(path);
                let added = SHCreateItemFromParsingName(PCWSTR(name.as_ptr()), None)
                    .and_then(|item: IShellItem| work.DeleteItem(&item, &IFileOperationProgressSink::from(sink)));
                if let Err(e) = added {
                    lock(&heard)[at] = Heard { is_done: true, failed: Some(e.code()), ..Heard::default() };
                }
            }
            work.PerformOperations()
        }
    };
    let result = work();
    let mut heard = std::mem::take(&mut *lock(&heard));
    // Nothing was even tried, so the reason is the same for all of them.
    if let Err(e) = result
        && !stop.is_cancelled()
        && heard.iter().all(|h| !h.is_done)
    {
        heard.fill(Heard { is_done: true, failed: Some(e.code()), ..Heard::default() });
    }
    heard
}

/// The Recycle Bin of one drive.
#[derive(Clone)]
struct Bin {
    /// The number of the drive.
    id: String,
    /// How much fits in, if Windows says so.
    room: Option<u64>,
}

/// The bins of this PC, and how much one request has put into each.
#[derive(Default)]
struct Bins {
    /// The bin for things in a folder, or why there is none.
    known: HashMap<PathBuf, Result<Bin, String>>,
    used: HashMap<String, u64>,
}

impl Bins {
    /// Says why Windows would not keep a file, or that it will. Windows deletes what does
    /// not fit for good, without a word if nobody is there to answer its question. And
    /// when a bin is full, it empties the oldest out, which could be the first of these.
    fn will_keep(&mut self, path: &Path) -> Result<(), String> {
        let entry = Entry::of(path).map_err(|e| trouble(&e))?;
        // A folder may be the door to another drive.
        let place = if entry.is_folder { path } else { path.parent().unwrap_or(path) };
        let bin = self.known.entry(place.to_path_buf()).or_insert_with(|| bin_for(place)).clone()?;
        let Some(room) = bin.room else { return Ok(()) };
        let used = self.used.entry(bin.id).or_default();
        let left = room.saturating_sub(*used);
        // Half a count would let a folder through that does not fit.
        let Some(size) = size_up_to(&entry, left, Instant::now() + LONGEST_COUNT) else {
            return Err("It holds so much that Glider could not make sure it fits in the Recycle Bin, so it was left alone.".into());
        };
        if size > left {
            let with = if size > room { "" } else { " together with the others" };
            return Err(format!("It is too big for the Recycle Bin{with}, so it was left alone."));
        }
        *used += size;
        Ok(())
    }
}

/// The bin on the drive of this folder.
fn bin_for(folder: &Path) -> Result<Bin, String> {
    let name = wide_path(folder);
    let mut drive = [0u16; 300];
    let mut volume = [0u16; 60];
    // SAFETY: the buffers are as long as the calls are told.
    let is_known = unsafe {
        GetVolumePathNameW(PCWSTR(name.as_ptr()), &mut drive).is_ok() && GetVolumeNameForVolumeMountPointW(PCWSTR(drive.as_ptr()), &mut volume).is_ok()
    };
    // Memory sticks and network drives have no Recycle Bin.
    // SAFETY: the name of the drive ends with a zero.
    if !is_known || unsafe { GetDriveTypeW(PCWSTR(drive.as_ptr())) } != FIXED {
        return Err("That drive has no Recycle Bin, so it was left alone.".into());
    }
    const POLICIES: &str = r"Software\Microsoft\Windows\CurrentVersion\Policies\Explorer";
    let by_policy = [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE].into_iter().any(|root| setting(root, POLICIES, "NoRecycleFiles") == Some(1));
    // "\\?\Volume{…}\" holds the name under which Windows keeps the settings of a bin.
    let volume = String::from_utf16_lossy(&volume);
    let id = volume.split_once('{').and_then(|(_, rest)| rest.split_once('}')).map(|(id, _)| id.to_string()).unwrap_or_default();
    let settings = format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket\Volume\{{{id}}}");
    if by_policy || setting(HKEY_CURRENT_USER, &settings, "NukeOnDelete") == Some(1) {
        return Err("The Recycle Bin is switched off for that drive, so it was left alone.".into());
    }
    Ok(Bin { id, room: setting(HKEY_CURRENT_USER, &settings, "MaxCapacity").map(|megabytes| u64::from(megabytes) << 20) })
}

/// The size of a file, or of everything in a folder. Stops counting at more than `most`.
/// None = the time ran out before it was known.
fn size_up_to(entry: &Entry, most: u64, until: Instant) -> Option<u64> {
    if !entry.is_folder {
        return Some(entry.size);
    }
    let (size, enough) = (AtomicU64::new(0), Stop::new());
    let visit = |inner: Entry| {
        if !inner.is_folder && size.fetch_add(inner.size, Ordering::Relaxed) + inner.size > most {
            enough.cancel();
        }
    };
    let is_all = walk(vec![entry.path.clone()], &enough, until, &|_| true, &visit);
    let size = size.into_inner();
    (is_all || size > most).then_some(size)
}

/// `DRIVE_FIXED`: a disk inside this PC.
const FIXED: u32 = 3;

fn setting(root: HKEY, key: &str, name: &str) -> Option<u32> {
    let (key, name) = (wide(key), wide(name));
    let mut value = 0u32;
    let mut length = size_of::<u32>() as u32;
    // SAFETY: the value and its length are locals of the size that the type asks for.
    let result = unsafe { RegGetValueW(root, PCWSTR(key.as_ptr()), PCWSTR(name.as_ptr()), RRF_RT_REG_DWORD, None, Some((&raw mut value).cast()), Some(&mut length)) };
    result.is_ok().then_some(value)
}

fn why(code: HRESULT, path: &Path) -> String {
    // The shell has numbers of its own for what usually goes wrong.
    let error = match code {
        COPYENGINE_E_SHARING_VIOLATION_SRC | COPYENGINE_E_SHARING_VIOLATION_DEST => 32,
        COPYENGINE_E_ACCESS_DENIED_SRC | COPYENGINE_E_ACCESS_DENIED_DEST => 5,
        COPYENGINE_E_PATH_TOO_DEEP_SRC | COPYENGINE_E_PATH_TOO_DEEP_DEST => return "The names in there are too long for the Recycle Bin.".into(),
        HRESULT(code) if code as u32 >> 16 == 0x8007 => code & 0xFFFF,
        HRESULT(code) => return format!("Windows refused (code {code:X})."),
    };
    super::busy::explain(&std::io::Error::from_raw_os_error(error), path)
}

/// What Windows told us about one file while it worked.
#[derive(Clone, Default)]
struct Heard {
    /// Its turn came, for better or worse.
    is_done: bool,
    /// The place in the Recycle Bin.
    place: Option<PathBuf>,
    failed: Option<HRESULT>,
    /// We stopped it, because the file would not have been kept.
    refused: bool,
}

impl Heard {
    fn outcome(self, path: &Path) -> Result<PathBuf, Stays> {
        #[cfg(test)]
        crate::testing::note_in_bin(path, self.place.as_deref());
        if self.refused {
            return Err(Stays::ForGood("Windows would delete it for good instead of keeping it in the Recycle Bin, so it was left alone.".into()));
        }
        if let Some(code) = self.failed {
            return Err(Stays::ForNow(why(code, path)));
        }
        self.place.ok_or_else(|| Stays::ForGood("It is in the Recycle Bin, but Windows did not say where.".into()))
    }
}

fn lock(heard: &Mutex<Vec<Heard>>) -> MutexGuard<'_, Vec<Heard>> {
    heard.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Listens to what happens to one file.
#[implement(IFileOperationProgressSink)]
struct Sink {
    at: usize,
    heard: Arc<Mutex<Vec<Heard>>>,
    stop: Stop,
}

impl Sink {
    fn note(&self, change: impl FnOnce(&mut Heard)) {
        if let Some(heard) = lock(&self.heard).get_mut(self.at) {
            heard.is_done = true;
            change(heard);
        }
    }
}

type Said = windows::core::Result<()>;

#[allow(non_snake_case)]
impl IFileOperationProgressSink_Impl for Sink_Impl {
    fn PreDeleteItem(&self, flags: u32, _: Ref<IShellItem>) -> Said {
        if self.stop.is_cancelled() {
            return Err(E_ABORT.into());
        }
        if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 != 0 {
            return Ok(());
        }
        self.note(|heard| heard.refused = true);
        Err(E_ABORT.into())
    }

    fn PostDeleteItem(&self, _: u32, _: Ref<IShellItem>, result: HRESULT, kept: Ref<IShellItem>) -> Said {
        // SAFETY: Windows hands out the text for us to free.
        let place = kept.ok().and_then(|item| unsafe { Ok(take_string(item.GetDisplayName(SIGDN_FILESYSPATH)?)) }).ok();
        self.note(|heard| {
            heard.failed = heard.failed.or(result.is_err().then_some(result));
            heard.place = place.or(heard.place.take());
        });
        Ok(())
    }

    fn StartOperations(&self) -> Said {
        Ok(())
    }
    fn FinishOperations(&self, _: HRESULT) -> Said {
        Ok(())
    }
    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Said {
        Ok(())
    }
    fn PostRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<IShellItem>) -> Said {
        Ok(())
    }
    fn PreMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Said {
        Ok(())
    }
    fn PostMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<IShellItem>) -> Said {
        Ok(())
    }
    fn PreCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Said {
        Ok(())
    }
    fn PostCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<IShellItem>) -> Said {
        Ok(())
    }
    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Said {
        Ok(())
    }
    fn PostNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: &PCWSTR, _: u32, _: HRESULT, _: Ref<IShellItem>) -> Said {
        Ok(())
    }
    fn UpdateProgress(&self, _: u32, _: u32) -> Said {
        Ok(())
    }
    fn ResetTimer(&self) -> Said {
        Ok(())
    }
    fn PauseTimer(&self) -> Said {
        Ok(())
    }
    fn ResumeTimer(&self) -> Said {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;

    fn recycle_one(path: &Path) -> Result<PathBuf, String> {
        let mut said = Err("nobody said anything".into());
        recycle(&[path.to_path_buf()], &Stop::new(), |_, outcome| said = outcome.map_err(|stays| stays.why().to_string()));
        said
    }

    #[test]
    fn many_go_at_once_and_one_that_is_open_stays() {
        use std::os::windows::fs::OpenOptionsExt;
        let temp = Folder::new();
        let files: Vec<PathBuf> = (0..AT_ONCE + 5).map(|n| temp.file(&format!("{n}.txt"), "x")).collect();
        let open = std::fs::OpenOptions::new().read(true).share_mode(0).open(&files[2]).unwrap();
        let mut said = HashMap::new();
        recycle(&files, &Stop::new(), |path, outcome| assert!(said.insert(path.to_path_buf(), outcome).is_none()));
        assert_eq!((said.len(), said.values().filter(|s| s.is_ok()).count()), (files.len(), files.len() - 1));
        assert!(matches!(&said[&files[2]], Err(Stays::ForNow(why)) if why.contains("open in")) && files[2].exists());
        assert!(said[&files[3]].as_ref().is_ok_and(|place| place.exists()) && !files[3].exists());
        drop(open);
        let stop = Stop::new();
        stop.cancel();
        recycle(&files[2..3], &stop, |path, _| panic!("{path:?}"));
        assert!(files[2].exists());
    }

    #[test]
    fn files_and_folders_go_and_come_back() {
        let temp = Folder::new();
        let file = temp.file("letter.txt", "dear");
        let place = recycle_one(&file).unwrap();
        assert!(!file.exists() && place.exists(), "{place:?}");
        let note = place.with_file_name(place.file_name().unwrap().to_str().unwrap().replacen("$R", "$I", 1));
        assert!(note.exists());
        restore(&place, &file).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "dear");
        assert!(!place.exists() && !note.exists());

        let inner = temp.file("stack/inner.txt", "x");
        let folder = inner.parent().unwrap();
        let place = recycle_one(folder).unwrap();
        assert!(!folder.exists());
        restore(&place, folder).unwrap();
        assert!(inner.exists());
    }

    #[test]
    fn nothing_is_written_over_on_the_way_back() {
        let temp = Folder::new();
        let file = temp.file("letter.txt", "old");
        let place = recycle_one(&file).unwrap();
        temp.file("letter.txt", "new");
        assert!(restore(&place, &file).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "new");
        restore(&place, &temp.path().join("letter (2).txt")).unwrap();
    }

    /// A file that says it is large but takes no room on the disk.
    fn hollow_file(temp: &Folder, name: &str, size: u64) -> PathBuf {
        use std::os::windows::process::CommandExt;
        const NO_WINDOW: u32 = 0x0800_0000;
        let path = temp.file(name, "");
        let made = std::process::Command::new("fsutil").args(["sparse", "setflag"]).arg(&path).creation_flags(NO_WINDOW).output().unwrap();
        assert!(made.status.success(), "{made:?}");
        std::fs::File::options().write(true).open(&path).unwrap().set_len(size).unwrap();
        path
    }

    #[test]
    fn many_that_do_not_fit_together_are_not_lost() {
        let temp = Folder::new();
        // Windows only knows this after the bin was used once.
        let Some(room) = bin_for(temp.path()).unwrap().room else { return };
        let files: Vec<PathBuf> = (0..3).map(|n| hollow_file(&temp, &format!("films/{n}.bin"), room / 5 * 2)).collect();
        // Only asks. Really putting them in would push out what the user has in there.
        let mut bins = Bins::default();
        let answers: Vec<_> = files.iter().map(|f| bins.will_keep(f)).collect();
        assert!(answers[0].is_ok() && answers[1].is_ok(), "{answers:?}");
        assert!(answers[2].as_ref().unwrap_err().contains("together with the others"), "{answers:?}");
        assert!(Bins::default().will_keep(&temp.path().join("films")).unwrap_err().contains("too big for the Recycle Bin, so"));
        assert!(Bins::default().will_keep(&files[2]).is_ok());
    }

    #[test]
    fn half_a_count_is_no_count() {
        let temp = Folder::new();
        temp.file("films/small.txt", "four");
        let films = Entry::of(&temp.path().join("films")).unwrap();
        let (soon, past) = (Instant::now() + Duration::from_secs(60), Instant::now().checked_sub(Duration::from_secs(1)).unwrap());
        assert_eq!(size_up_to(&films, 100, soon), Some(4));
        assert_eq!(size_up_to(&films, 100, past), None);
        assert!(size_up_to(&films, 3, soon).is_some_and(|size| size > 3));
    }

    #[test]
    fn what_does_not_fit_stays_where_it_is() {
        let temp = Folder::new();
        temp.file("films/small.txt", "x");
        let huge = hollow_file(&temp, "films/deep/huge.bin", 10 << 40);
        for path in [huge.clone(), temp.path().join("films")] {
            let said = recycle_one(&path).unwrap_err();
            assert!(said.contains("Recycle Bin"), "{said}");
        }
        assert!(huge.exists());
    }

    #[test]
    fn a_folder_full_of_very_long_names_is_never_lost() {
        let temp = Folder::new();
        let deep = format!("{0}/{0}/{0}/{0}/{0}/{0}", "a name of about fifty letters in every folder here");
        let file = temp.file(&format!("top/{deep}/end.txt"), "still here");
        assert!(file.as_os_str().len() > 300);
        let top = temp.path().join("top");
        // Windows may refuse this, but it must not delete it for good.
        if let Ok(place) = recycle_one(&top) {
            restore(&place, &top).unwrap();
        }
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "still here");
    }

    #[test]
    fn missing_and_busy_files_are_explained() {
        use std::os::windows::fs::OpenOptionsExt;
        let temp = Folder::new();
        assert_eq!(recycle_one(&temp.path().join("gone.txt")).unwrap_err(), "It is not there.");
        let file = temp.file("busy.txt", "x");
        let _open = std::fs::OpenOptions::new().read(true).share_mode(0).open(&file).unwrap();
        let said = recycle_one(&file).unwrap_err();
        assert!(said.contains("open in"), "{said}");
        assert!(file.exists());

        // A folder goes as a whole or not at all.
        let inner = temp.file("stack/open.txt", "x");
        let other = temp.file("stack/other.txt", "x");
        let _open = std::fs::OpenOptions::new().read(true).share_mode(0).open(&inner).unwrap();
        let said = recycle_one(inner.parent().unwrap()).unwrap_err();
        assert!(said.contains("Something inside it is open"), "{said}");
        assert!(inner.exists() && other.exists());
    }
}
