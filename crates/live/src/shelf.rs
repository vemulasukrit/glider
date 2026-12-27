//! Our own way to pick a file or a folder, so no Windows dialog is ever needed.

use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use glider_screens::window::{ShelfRow, Shelf as Shown};
use glider_ui::Pic;

/// More than this nobody scrolls through; typing the name to Glider is quicker.
const MOST: usize = 400;
const HIDDEN: u32 = 0x2 | 0x4;

#[derive(Default)]
pub struct Shelf {
    /// None = the list of places to start from.
    at: Option<PathBuf>,
    /// A folder is wanted, not a file.
    folder: bool,
    rows: Vec<(PathBuf, bool)>,
}

/// What a press on a row led to.
#[derive(Debug, PartialEq)]
pub enum Picked {
    /// Another folder is shown now.
    Moved,
    File(PathBuf),
}

impl Shelf {
    #[cfg(test)]
    pub fn open(folder: bool) -> Shelf {
        let mut s = Shelf { folder, ..Shelf::default() };
        s.read();
        s
    }

    pub fn press(&mut self, n: usize) -> Option<Picked> {
        let (path, is_folder) = self.rows.get(n)?.clone();
        if !is_folder {
            return Some(Picked::File(path));
        }
        self.at = Some(path);
        self.read();
        Some(Picked::Moved)
    }

    /// One folder up. From the top of a drive back to the places.
    pub fn up(&mut self) {
        self.at = self.at.as_deref().and_then(Path::parent).map(Path::to_owned);
        self.read();
    }

    /// The folder that is open now, if a folder is wanted.
    pub fn here(&self) -> Option<&Path> {
        self.at.as_deref().filter(|_| self.folder)
    }

    fn read(&mut self) {
        self.rows = match &self.at {
            None => places(),
            Some(at) => inside(at, self.folder),
        };
    }

    pub fn shown(&self) -> Shown {
        let title = self.at.as_ref().map_or_else(|| if self.folder { "Where should it work?".into() } else { "Add a file".into() }, |p| p.display().to_string());
        let rows = self
            .rows
            .iter()
            .map(|(p, folder)| {
                let name = p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned());
                ShelfRow { pic: if *folder { Pic::Folder } else { Pic::File }, name, folder: *folder }
            })
            .collect();
        Shown { title, rows, inside: self.at.is_some(), choose: self.here().is_some() }
    }
}

fn places() -> Vec<(PathBuf, bool)> {
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default();
    // With OneDrive these three live in its folder instead.
    let near = ["Desktop", "Documents", "Downloads", "Pictures"].iter().map(|n| [home.join("OneDrive").join(n), home.join(n)].into_iter().find(|p| p.is_dir()));
    let drives = ('C'..='Z').map(|d| PathBuf::from(format!("{d}:\\"))).filter(|p| p.is_dir());
    near.flatten().chain(drives).map(|p| (p, true)).collect()
}

/// Folders by name, then files with the newest first: the wanted one is usually new.
fn inside(at: &Path, only_folders: bool) -> Vec<(PathBuf, bool)> {
    let Ok(all) = std::fs::read_dir(at) else { return Vec::new() };
    let (mut folders, mut files) = (Vec::new(), Vec::new());
    for e in all.flatten() {
        let Ok(m) = e.metadata() else { continue };
        if m.file_attributes() & HIDDEN != 0 || e.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        if m.is_dir() {
            folders.push(e.path());
        } else if !only_folders {
            files.push((m.modified().unwrap_or(SystemTime::UNIX_EPOCH), e.path()));
        }
    }
    folders.sort_by_key(|p| p.to_string_lossy().to_lowercase());
    files.sort_by_key(|f| std::cmp::Reverse(f.0));
    folders.into_iter().map(|p| (p, true)).chain(files.into_iter().map(|f| (f.1, false))).take(MOST).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_open_files_are_picked_and_up_leads_back() {
        let root = std::env::temp_dir().join(format!("glider-shelf-{}", std::process::id()));
        std::fs::create_dir_all(root.join("sums")).unwrap();
        std::fs::write(root.join("sums").join("may.csv"), "1").unwrap();
        std::fs::write(root.join(".secret"), "1").unwrap();
        let mut s = Shelf { at: Some(root.clone()), ..Shelf::default() };
        s.read();
        assert_eq!(s.shown().rows.len(), 1, "hidden files stay hidden");
        assert_eq!(s.press(0), Some(Picked::Moved));
        assert_eq!(s.press(0), Some(Picked::File(root.join("sums").join("may.csv"))));
        assert_eq!(s.press(9), None);
        s.up();
        assert_eq!(s.at, Some(root.clone()));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn there_is_always_a_place_to_start() {
        assert!(!Shelf::open(false).rows.is_empty());
        assert_eq!(Shelf::open(true).here(), None);
    }
}
