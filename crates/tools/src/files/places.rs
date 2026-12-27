//! Finds the folder that people mean by "Downloads" or "my documents", wherever
//! OneDrive or the user has moved it, and reads the many ways to write a path.

use std::path::{Component, Path, PathBuf, Prefix};

use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_Pictures, FOLDERID_Profile, FOLDERID_Screenshots, FOLDERID_SkyDrive,
    FOLDERID_Videos, KF_FLAG_DONT_VERIFY, SHGetKnownFolderPath,
};
use windows::core::GUID;

use crate::win::take_string;

/// The user's folders and the names people use for them. The first name is the one
/// that Glider writes in its answers.
const NAMES: [(&GUID, &str); 9] = [
    (&FOLDERID_Downloads, "Downloads, download, descargas, téléchargements, telechargements, transferências, डाउनलोड, డౌన్‌లోడ్‌లు"),
    (&FOLDERID_Desktop, "Desktop, escritorio, bureau, área de trabalho, ambiente de trabalho, schreibtisch, डेस्कटॉप, డెస్క్‌టాప్"),
    (&FOLDERID_Documents, "Documents, document, docs, documentos, dokumente, दस्तावेज़, పత్రాలు"),
    (&FOLDERID_Pictures, "Pictures, picture, photos, images, imágenes, imagens, bilder, चित्र, చిత్రాలు"),
    (&FOLDERID_Music, "Music, música, musique, musik, संगीत, సంగీతం"),
    (&FOLDERID_Videos, "Videos, video, movies, vídeos, vidéos, वीडियो, వీడియోలు"),
    (&FOLDERID_Screenshots, "Screenshots, screenshot, screen shots"),
    (&FOLDERID_SkyDrive, "OneDrive"),
    (&FOLDERID_Profile, "Home, user folder, home folder, my files, profile"),
];

#[derive(Clone, Debug)]
pub struct Place {
    /// "Downloads"
    pub name: &'static str,
    /// Other names, in small letters.
    also: Vec<String>,
    pub path: PathBuf,
}

#[derive(Clone, Debug)]
pub struct Places {
    pub home: PathBuf,
    pub all: Vec<Place>,
}

impl Places {
    pub fn of_this_pc() -> Places {
        let home = known_folder(&FOLDERID_Profile).or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from)).unwrap_or_default();
        let all = NAMES.iter().filter_map(|(id, names)| Some(Place::new(names, known_folder(id)?))).collect();
        Places { home, all }
    }

    /// The same folders inside another one, so that tests never touch the real ones.
    #[cfg(test)]
    pub fn inside(root: &Path) -> Places {
        let place = |names: &'static str| Place::new(names, root.join(names.split(',').next().unwrap_or_default()));
        let mut all: Vec<Place> = NAMES[..6].iter().map(|(_, names)| place(names)).collect();
        for place in &all {
            std::fs::create_dir_all(&place.path).unwrap();
        }
        all.push(Place::new(NAMES[8].1, root.to_path_buf()));
        Places { home: root.to_path_buf(), all }
    }

    pub fn get(&self, name: &str) -> Option<&Path> {
        self.all.iter().find(|p| p.name == name).map(|p| p.path.as_path())
    }

    /// The folder that is meant by a name such as "my downloads folder".
    fn by_name(&self, words: &str) -> Option<&Path> {
        let small = words.trim().to_lowercase();
        let small = small.strip_prefix("the ").unwrap_or(&small);
        let small = small.strip_prefix("my ").unwrap_or(small);
        let small = small.strip_suffix(" folder").or_else(|| small.strip_suffix(" directory")).unwrap_or(small);
        self.all.iter().find(|p| p.also.iter().any(|name| name == small)).map(|p| p.path.as_path())
    }

    /// Turns what a model wrote into a full path. The file need not exist. Also says if
    /// only a bare name was given, so that the caller may look for it or choose a folder.
    pub fn read(&self, words: &str) -> Result<(PathBuf, bool), String> {
        let text = clean(words);
        if text.is_empty() {
            return Err("No path was given.".into());
        }
        if let Some(rest) = text.strip_prefix(r"\\") {
            let path = PathBuf::from(&text);
            // Some offices keep Documents on a server. Any other network place could
            // belong to a stranger who collects sign-ins.
            return match self.all.iter().any(|p| path.starts_with(&p.path)) {
                true => tidy(&path).map(|p| (p, false)),
                false => Err(format!("{words} is on another computer ({}). Glider only works with files on this PC.", rest.split('\\').next().unwrap_or_default())),
            };
        }
        if text.as_bytes().get(1) == Some(&b':') {
            let full = if text.len() == 2 { format!(r"{text}\") } else { text.clone() };
            if full.as_bytes().get(2) != Some(&b'\\') {
                return Err(format!("{words} is not a full path. Write it like C:\\Folder\\file.txt."));
            }
            return Ok((self.correct(tidy(Path::new(&full))?), false));
        }
        let relative = text.trim_start_matches('\\');
        // `/Users/me/…`, as other systems write it.
        if relative.get(..6).is_some_and(|start| start.eq_ignore_ascii_case(r"users\")) {
            return Ok((self.correct(tidy(&drive_of(&self.home).join(relative))?), false));
        }
        let (first, rest) = relative.split_once('\\').unwrap_or((relative, ""));
        if let Some(place) = self.by_name(first) {
            return Ok((tidy(&place.join(rest))?, false));
        }
        Ok((tidy(&self.home.join(relative))?, true))
    }

    /// Models often guess the user's name, or do not know that OneDrive moved a folder.
    /// Both are put right when the written path does not exist.
    fn correct(&self, path: PathBuf) -> PathBuf {
        let path = self.correct_user(path);
        if path.exists() {
            return path;
        }
        for place in &self.all {
            let usual = self.home.join(place.name);
            if place.path != usual
                && let Ok(rest) = path.strip_prefix(&usual)
            {
                return if rest.as_os_str().is_empty() { place.path.clone() } else { place.path.join(rest) };
            }
        }
        path
    }

    fn correct_user(&self, path: PathBuf) -> PathBuf {
        let Some(users) = self.home.parent() else { return path };
        let Ok(inside) = path.strip_prefix(users) else { return path };
        let mut parts = inside.components();
        let Some(user) = parts.next() else { return path };
        if users.join(user).exists() || parts.as_path().as_os_str().is_empty() {
            return path;
        }
        self.home.join(parts.as_path())
    }

    /// The folders where a file is looked for when only its name is known.
    pub fn usual(&self) -> impl Iterator<Item = &Path> {
        ["Desktop", "Downloads", "Documents", "Pictures", "Videos", "Music"].into_iter().filter_map(|name| self.get(name))
    }

    /// A path as people would say it: `Downloads\a.txt`.
    pub fn short(&self, path: &Path) -> String {
        let best = self.all.iter().filter(|p| p.name != "Home" && path.starts_with(&p.path)).max_by_key(|p| p.path.as_os_str().len());
        match best.and_then(|p| Some((p.name, path.strip_prefix(&p.path).ok()?))) {
            Some((name, rest)) if rest.as_os_str().is_empty() => name.to_string(),
            Some((name, rest)) => format!(r"{name}\{}", rest.display()),
            None => path.display().to_string(),
        }
    }
}

impl Place {
    fn new(names: &'static str, path: PathBuf) -> Place {
        let mut parts = names.split(',').map(str::trim);
        let name = parts.next().unwrap_or_default();
        let also = std::iter::once(name).chain(parts).map(str::to_lowercase).collect();
        Place { name, also, path }
    }
}

/// Where pictures are kept, also when OneDrive has moved them.
pub fn pictures() -> Option<PathBuf> {
    known_folder(&FOLDERID_Pictures)
}

fn known_folder(id: &GUID) -> Option<PathBuf> {
    // SAFETY: Windows allocates the text, and `take_string` frees it.
    let path = unsafe { take_string(SHGetKnownFolderPath(id, KF_FLAG_DONT_VERIFY, None).ok()?) };
    (!path.as_os_str().is_empty()).then_some(path)
}

/// Takes off quotes and web signs, fills in `~` and `%NAMES%`, turns slashes around.
fn clean(words: &str) -> String {
    let mut text = words.trim().trim_matches(['"', '\'', '`', '“', '”']).trim().to_string();
    if let Some(rest) = text.get(..8).filter(|p| p.eq_ignore_ascii_case("file:///")).and(text.get(8..)) {
        text = without_percent_signs(rest);
    }
    text = text.replace('/', r"\");
    for prefix in [r"\\?\UNC\", r"\\?\", r"\\.\"] {
        if let Some(rest) = text.strip_prefix(prefix) {
            text = if prefix.ends_with(r"UNC\") { format!(r"\\{rest}") } else { rest.to_string() };
        }
    }
    text = fill_in_variables(&text);
    // `/c/Users/…` and `/mnt/c/Users/…` from other command lines.
    let unix = text.strip_prefix(r"\mnt\").or_else(|| text.strip_prefix('\\')).unwrap_or_default().to_string();
    let mut letters = unix.chars();
    if let (Some(drive), Some('\\')) = (letters.next(), letters.next())
        && drive.is_ascii_alphabetic()
    {
        text = format!(r"{drive}:\{}", letters.as_str());
    }
    text
}

fn fill_in_variables(text: &str) -> String {
    const PLACES: &[&str] = &["USERPROFILE", "HOME", "TEMP", "TMP", "APPDATA", "LOCALAPPDATA", "ONEDRIVE", "PUBLIC", "SYSTEMDRIVE", "SYSTEMROOT", "WINDIR", "PROGRAMFILES", "PROGRAMDATA"];
    let value = |name: &str| std::env::var(if name == "HOME" { "USERPROFILE" } else { name }).ok();
    if let Some(rest) = text.strip_prefix('~').filter(|r| r.is_empty() || r.starts_with('\\')) {
        return value("HOME").map_or_else(|| text.to_string(), |home| home + rest);
    }
    for name in PLACES {
        for written in [format!("%{name}%"), format!("$env:{name}"), format!("${{env:{name}}}"), format!("${name}")] {
            let starts = text.get(..written.len()).is_some_and(|start| start.eq_ignore_ascii_case(&written));
            let rest = text.get(written.len()..).unwrap_or_default();
            if starts
                && (rest.is_empty() || rest.starts_with('\\'))
                && let Some(value) = value(name)
            {
                return value + rest;
            }
        }
    }
    text.to_string()
}

/// "%20" back into a space, as web addresses write it.
fn without_percent_signs(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let code = (bytes[at] == b'%').then(|| text.get(at + 1..at + 3)).flatten().and_then(|hex| u8::from_str_radix(hex, 16).ok());
        out.push(code.unwrap_or(bytes[at]));
        at += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Works out `.` and `..`, and refuses names that Windows reads in a special way.
fn tidy(path: &Path) -> Result<PathBuf, String> {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            Component::Normal(name) => {
                let name = name.to_string_lossy();
                // Windows drops these at the end of a name, so `secret. ` is `secret`.
                let name = name.trim_end_matches(['.', ' ']);
                if name.contains(':') || name.chars().any(|c| c.is_control() || matches!(c, '<' | '>' | '|' | '"')) {
                    return Err(format!("\"{name}\" cannot be part of a file name."));
                }
                if is_device(name) {
                    return Err(format!("\"{name}\" is a name that Windows keeps for itself."));
                }
                if !name.is_empty() {
                    out.push(name);
                }
            }
            other => out.push(other),
        }
    }
    Ok(out)
}

/// CON, NUL, COM1 and the like, with or without an ending.
pub fn is_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim().to_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.chars().count() == 4 && stem.ends_with(|c: char| c.is_ascii_digit() || "¹²³".contains(c))
}

/// `C:\` of a path.
pub fn drive_of(path: &Path) -> PathBuf {
    match path.components().next() {
        Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_)) => PathBuf::from(format!(r"{}\", p.as_os_str().to_string_lossy())),
        Some(Component::Prefix(p)) => PathBuf::from(p.as_os_str()),
        _ => PathBuf::from(r"C:\"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn places() -> Places {
        let place = |names: &'static str, path: &str| Place::new(names, PathBuf::from(path));
        Places {
            home: PathBuf::from(r"C:\Users\zz_test"),
            all: vec![
                place(NAMES[0].1, r"C:\Users\zz_test\Downloads"),
                place(NAMES[1].1, r"C:\Users\zz_test\OneDrive\Desktop"),
                place(NAMES[2].1, r"C:\Users\zz_test\OneDrive\Documents"),
                place(NAMES[7].1, r"C:\Users\zz_test\OneDrive"),
                place(NAMES[8].1, r"C:\Users\zz_test"),
            ],
        }
    }

    fn understand(words: &str) -> Result<PathBuf, String> {
        places().read(words).map(|(path, _)| path)
    }

    #[test]
    fn people_and_models_write_paths_in_many_ways() {
        for (words, wanted) in [
            ("Downloads", r"C:\Users\zz_test\Downloads"),
            ("downloads/a.txt", r"C:\Users\zz_test\Downloads\a.txt"),
            ("\"Downloads\\a b.txt\"", r"C:\Users\zz_test\Downloads\a b.txt"),
            ("my downloads folder", r"C:\Users\zz_test\Downloads"),
            ("the Desktop", r"C:\Users\zz_test\OneDrive\Desktop"),
            ("Escritorio\\a.txt", r"C:\Users\zz_test\OneDrive\Desktop\a.txt"),
            ("/Downloads/a.txt", r"C:\Users\zz_test\Downloads\a.txt"),
            (r"D:\music\..\a.txt", r"D:\a.txt"),
            (r"D:", r"D:\"),
            (r"d:/x/./y", r"d:\x\y"),
            ("/c/x/y.txt", r"c:\x\y.txt"),
            ("/mnt/d/x", r"d:\x"),
            ("file:///C:/a%20b.txt", r"C:\a b.txt"),
            (r"\\?\C:\a.txt", r"C:\a.txt"),
            (r"C:\Users\zz_test\Desktop\a.txt", r"C:\Users\zz_test\OneDrive\Desktop\a.txt"),
            (r"C:\Users\zz_nobody\Downloads\a.txt", r"C:\Users\zz_test\Downloads\a.txt"),
            ("/Users/zz_nobody/Documents/a.txt", r"C:\Users\zz_test\OneDrive\Documents\a.txt"),
            (r"C:\x\secret. ", r"C:\x\secret"),
            ("notes.txt", r"C:\Users\zz_test\notes.txt"),
            ("home", r"C:\Users\zz_test"),
        ] {
            assert_eq!(understand(words), Ok(PathBuf::from(wanted)), "{words}");
        }
        assert!(places().read("notes.txt").unwrap().1);
        assert!(!places().read("Downloads/notes.txt").unwrap().1);
    }

    #[test]
    fn some_paths_are_refused() {
        for words in ["", "  ", r"\\server\share\a.txt", r"C:a.txt", r"C:\a.txt:hidden", r"C:\con", r"C:\x\NUL.txt", "a<b.txt", r"C:\COM1", "Downloads/a\u{7}.txt"] {
            assert!(understand(words).is_err(), "{words}");
        }
        assert!(understand(r"C:\console.txt").is_ok());
    }

    #[test]
    fn names_are_shown_short() {
        assert_eq!(places().short(Path::new(r"C:\Users\zz_test\OneDrive\Desktop\a\b.txt")), r"Desktop\a\b.txt");
        assert_eq!(places().short(Path::new(r"C:\Users\zz_test\OneDrive\x.txt")), r"OneDrive\x.txt");
        assert_eq!(places().short(Path::new(r"C:\Users\zz_test\Downloads")), "Downloads");
        assert_eq!(places().short(Path::new(r"D:\x.txt")), r"D:\x.txt");
    }

    #[test]
    fn this_pc_has_the_usual_folders() {
        let places = Places::of_this_pc();
        assert!(places.home.is_absolute());
        assert!(["Downloads", "Desktop", "Documents", "Pictures"].iter().all(|n| places.get(n).is_some_and(Path::is_absolute)));
    }
}
