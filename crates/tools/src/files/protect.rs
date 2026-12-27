//! What Glider keeps its hands off, whatever a model asks for: Windows itself, the
//! programs, everything that holds passwords or keys, and Glider's own files.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::places::{Places, drive_of};
use crate::secrets::{Secret, secret};

/// Knows which paths may be read and which may be changed.
#[derive(Clone, Debug)]
pub struct Guard {
    /// Windows, the programs, and Glider. Nothing inside may be changed.
    fixed: Vec<(PathBuf, &'static str)>,
    /// Folders that may not go as a whole, though their contents may.
    whole: Vec<PathBuf>,
    /// Folders inside `fixed` where changes are fine after all.
    open: Vec<PathBuf>,
    /// The user's own folder.
    home: PathBuf,
    /// Programs that the user hides from Glider, in small letters.
    hidden_apps: Vec<String>,
}

/// What somebody wants to do with a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    /// See its name, size and date.
    List,
    /// Read or write what is in it.
    Open,
    /// Move, copy or recycle it without looking inside.
    Carry,
}

impl Guard {
    pub fn new(places: &Places, glider: &Path, hidden_apps: &[String]) -> Guard {
        let folder = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute());
        let mut fixed: Vec<(PathBuf, &'static str)> = Vec::new();
        // Under both names, in case one of them is a link to another drive.
        let mut keep = |path: Option<PathBuf>, why| {
            fixed.extend(path.iter().flat_map(|p| [p.clone(), real(p)]).map(|p| (p, why)));
            fixed.dedup();
        };
        keep(folder("SystemRoot"), "it belongs to Windows");
        for name in ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432", "ProgramData"] {
            keep(folder(name), "it belongs to an installed program");
        }
        keep(Some(places.home.join("AppData")), "it holds the settings of programs");
        keep(Some(glider.to_path_buf()), "it belongs to Glider");
        keep(std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf)), "it belongs to Glider");
        if let Some(documents) = places.get("Documents") {
            // PowerShell runs what lies here every time it starts.
            keep(Some(documents.join("WindowsPowerShell")), "PowerShell runs what is in there");
            keep(Some(documents.join("PowerShell")), "PowerShell runs what is in there");
        }
        let drive = drive_of(&places.home);
        for name in ["Recovery", "$Recycle.Bin", "System Volume Information", "Boot", "EFI", "$WinREAgent"] {
            keep(Some(drive.join(name)), "it belongs to Windows");
        }
        let mut whole: Vec<PathBuf> = places.all.iter().map(|p| p.path.clone()).collect();
        whole.extend(places.home.parent().map(Path::to_path_buf));
        whole.push(places.home.clone());
        let open = [folder("TEMP"), folder("TMP")].into_iter().flatten().map(|p| real(&p)).collect();
        let hidden_apps = hidden_apps.iter().map(|a| a.trim().to_lowercase()).filter(|a| !a.is_empty()).collect();
        Guard { fixed, whole, open, home: places.home.clone(), hidden_apps }
    }

    /// Says why a file may not be looked at, or that it may.
    pub fn may_see(&self, path: &Path, what: Use) -> Result<(), String> {
        self.may_see_both(path, &real(path), what)
    }

    /// `real` is where the path really leads. A link or an old short name may lead
    /// somewhere else than its name says, so both are judged.
    pub fn may_see_both(&self, path: &Path, real: &Path, what: Use) -> Result<(), String> {
        self.judge_name(path, what)?;
        self.judge_name(real, what)
    }

    /// Like `may_see`, for something found in a folder that was judged before. It does
    /// not look for links, so it is quick enough for thousands of files.
    pub fn may_show(&self, path: &Path) -> bool {
        self.judge_name(path, Use::List).is_ok()
    }

    fn judge_name(&self, path: &Path, what: Use) -> Result<(), String> {
        if self.is_glider(path) {
            return Err("That belongs to Glider itself, so it stays closed.".into());
        }
        match secret(&path.to_string_lossy()) {
            Some(Secret::Store) => return Err("That place holds passwords or keys, so Glider does not go there.".into()),
            Some(Secret::File) if what == Use::Open => return Err("That file holds passwords or keys, so Glider does not open it.".into()),
            _ => {}
        }
        if self.belongs_to_hidden_app(path) {
            return Err("That belongs to a program that is hidden from Glider in its settings.".into());
        }
        Ok(())
    }

    /// True for the folders of Windows and the programs themselves. Nobody means those
    /// when they look for one of their own files.
    pub fn is_fixed(&self, folder: &Path) -> bool {
        self.fixed.iter().any(|(p, _)| same(folder, p))
    }

    /// Says why a file or folder may not be changed, or that it may.
    pub fn may_change(&self, path: &Path, what: Use) -> Result<(), String> {
        self.may_change_both(path, &real(path), what)
    }

    /// Like `may_see_both`.
    pub fn may_change_both(&self, path: &Path, real: &Path, what: Use) -> Result<(), String> {
        self.may_see_both(path, real, what)?;
        for path in [path, real] {
            if path.parent().is_none() {
                return Err(format!("{} is a whole drive.", path.display()));
            }
            let fixed = self.fixed.iter().find(|(p, _)| inside(path, p) && !self.is_open(path, p));
            if let Some(why) = fixed.map(|(_, why)| *why).or_else(|| self.steers_a_program(path)) {
                return Err(format!("Glider does not change that, because {why}."));
            }
            // Moving a folder also moves everything in it.
            let keeps_something = self.fixed.iter().map(|(p, _)| p).chain(&self.whole).chain(&self.open).any(|p| inside(p, path));
            if keeps_something {
                return Err(format!("{} is a main folder of this PC and has to stay. Name what is inside it instead.", path.display()));
            }
        }
        Ok(())
    }

    /// Files that tell programs what to run. Changing one and then starting the program,
    /// even if only to look at something, would get around the user's yes.
    fn steers_a_program(&self, path: &Path) -> Option<&'static str> {
        let names = || path.components().map(|part| part.as_os_str().to_string_lossy());
        if names().any(|name| name.eq_ignore_ascii_case(".git")) {
            return Some("Git keeps its own notes in there");
        }
        let in_home = inside(path, &self.home).then(|| names().nth(self.home.components().count())).flatten();
        in_home.is_some_and(|name| name.starts_with('.')).then_some("it holds the settings of a program")
    }

    /// True for something in the Temp folder, which lies inside the protected `folder`.
    fn is_open(&self, path: &Path, folder: &Path) -> bool {
        self.open.iter().any(|open| inside(open, folder) && inside(path, open) && !same(path, open))
    }

    fn is_glider(&self, path: &Path) -> bool {
        self.fixed.iter().any(|(p, why)| *why == "it belongs to Glider" && inside(path, p))
    }

    fn belongs_to_hidden_app(&self, path: &Path) -> bool {
        let known = |name: String| self.hidden_apps.iter().any(|app| name == *app || name.strip_suffix(".exe") == Some(app));
        path.components().any(|part| known(part.as_os_str().to_string_lossy().to_lowercase()))
    }
}

/// True if `path` is `folder` or lies in it. Windows does not mind capitals.
pub fn inside(path: &Path, folder: &Path) -> bool {
    let mut parts = path.components();
    folder.components().all(|wanted| parts.next().is_some_and(|part| same_name(part.as_os_str(), wanted.as_os_str())))
}

pub fn same(a: &Path, b: &Path) -> bool {
    inside(a, b) && inside(b, a)
}

fn same_name(a: &std::ffi::OsStr, b: &std::ffi::OsStr) -> bool {
    // The second way is slow, and plain names never need it.
    a.eq_ignore_ascii_case(b) || !(a.is_ascii() && b.is_ascii()) && a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

/// The same text for all spellings that `same` takes for one path.
pub fn one_spelling(path: &Path) -> String {
    path.to_string_lossy().trim_end_matches('\\').to_lowercase()
}

/// Where a path really leads, through links, junctions and names like `PROGRA~1`.
/// For something that does not exist yet, the part that exists is looked up.
pub fn real(path: &Path) -> PathBuf {
    let mut missing = Vec::new();
    let mut at = path;
    loop {
        if let Ok(found) = std::fs::canonicalize(at) {
            let text = found.to_string_lossy();
            let plain = match text.strip_prefix(r"\\?\UNC\") {
                Some(rest) => PathBuf::from(format!(r"\\{rest}")),
                None => PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text)),
            };
            return missing.iter().rev().fold(plain, |path, name| path.join(name));
        }
        match (at.parent(), at.file_name()) {
            (Some(parent), Some(name)) => {
                missing.push(name.to_os_string());
                at = parent;
            }
            _ => return path.to_path_buf(),
        }
    }
}

/// Finds out where many paths really lead, but looks up each folder only once.
#[derive(Default)]
pub struct Reals(HashMap<PathBuf, PathBuf>);

impl Reals {
    pub fn of(&mut self, path: &Path) -> PathBuf {
        let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else { return real(path) };
        // Only a link or an old short name leads somewhere else than its folder.
        let is_link = std::fs::symlink_metadata(path).is_ok_and(|facts| facts.is_symlink());
        if is_link || name.to_string_lossy().contains('~') {
            return real(path);
        }
        self.0.entry(folder.to_path_buf()).or_insert_with(|| real(folder)).join(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guard(root: &Path) -> (Guard, Places) {
        let places = Places::inside(root);
        (Guard::new(&places, &root.join(".glider-test"), &["keepass".into(), "MyBank".into()]), places)
    }

    #[test]
    fn windows_and_programs_stay_as_they_are() {
        let temp = crate::testing::Folder::new();
        let (guard, _) = guard(temp.path());
        for path in [r"C:\Windows\notepad.exe", r"c:\windows", r"C:\Program Files\x\a.txt", r"C:\ProgramData\a.txt", r"C:\", r"D:\", r"C:\Users"] {
            assert!(guard.may_change(Path::new(path), Use::Carry).is_err(), "{path}");
        }
        assert!(guard.may_see(Path::new(r"C:\Windows\System32\drivers\etc\hosts"), Use::Open).is_ok());
        assert!(guard.may_see(Path::new(r"C:\Windows\System32\config\SAM"), Use::List).is_err());
        // The way through `..` and short names is closed as well.
        assert!(guard.may_change(Path::new(r"C:\PROGRA~1\a.txt"), Use::Open).is_err());
    }

    #[test]
    fn main_folders_stay_but_their_contents_may_go() {
        let temp = crate::testing::Folder::new();
        let (guard, places) = guard(temp.path());
        let downloads = places.get("Downloads").unwrap();
        assert!(guard.may_change(downloads, Use::Carry).is_err());
        assert!(guard.may_change(temp.path(), Use::Carry).is_err());
        assert!(guard.may_change(&downloads.join("a.txt"), Use::Carry).is_ok());
        assert!(guard.may_change(&places.get("Documents").unwrap().join(r"WindowsPowerShell\profile.ps1"), Use::Open).is_err());
    }

    #[test]
    fn files_that_steer_programs_are_left_alone() {
        let temp = crate::testing::Folder::new();
        let (guard, places) = guard(temp.path());
        let documents = places.get("Documents").unwrap();
        for path in [documents.join(r"app\.git\config"), documents.join(r"evil\.GIT"), temp.path().join(".gitconfig"), temp.path().join(r".vscode\settings.json")] {
            assert!(guard.may_change(&path, Use::Open).unwrap_err().contains("does not change"), "{path:?}");
            assert!(guard.may_see(&path, Use::Open).is_ok(), "{path:?}");
        }
        for path in [documents.join(r"app\.gitignore"), documents.join(r"app\.vscode\settings.json"), documents.join(".hidden.txt")] {
            assert_eq!(guard.may_change(&path, Use::Open), Ok(()), "{path:?}");
        }
    }

    #[test]
    fn secrets_and_glider_stay_closed() {
        let temp = crate::testing::Folder::new();
        let (guard, places) = guard(temp.path());
        let documents = places.get("Documents").unwrap();
        assert!(guard.may_see(&temp.path().join(r".glider-test\settings.json"), Use::List).is_err());
        assert!(guard.may_see(&documents.join(".env"), Use::Open).is_err());
        assert!(guard.may_see(&documents.join(".env"), Use::List).is_ok());
        assert!(guard.may_change(&documents.join("Passwords.csv"), Use::Carry).is_ok());
        assert!(guard.may_see(&temp.path().join(r".ssh\id_rsa"), Use::List).is_err());
        assert!(guard.may_see(&documents.join(r"MyBank\statement.txt"), Use::Open).is_err());
        assert!(guard.may_see(&documents.join("mybank notes.txt"), Use::Open).is_ok());
    }

    #[test]
    fn links_are_followed_before_judging() {
        let temp = crate::testing::Folder::new();
        let (guard, places) = guard(temp.path());
        let secret = temp.path().join(".ssh");
        std::fs::create_dir(&secret).unwrap();
        let link = places.get("Documents").unwrap().join("harmless");
        // A junction needs no special rights, unlike a symbolic link.
        let made = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&link).arg(&secret).output().unwrap();
        assert!(made.status.success(), "{made:?}");
        assert!(guard.may_see(&link.join("id_x"), Use::List).is_err());
        assert!(same(&real(&link.join("new.txt")), &real(&secret).join("new.txt")));
        for path in [link.clone(), link.join("new.txt"), secret.join("new.txt")] {
            assert!(same(&Reals::default().of(&path), &real(&path)), "{path:?}");
        }
        assert!(same(&Reals::default().of(Path::new(r"C:\PROGRA~1")), &real(Path::new(r"C:\Program Files"))));
        std::fs::remove_dir(&link).unwrap();
    }
}
