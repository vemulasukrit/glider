//! Finds a program on this PC without starting anything: first where Windows has noted
//! it down, then in the usual folders.

use std::cmp::Ordering;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use windows_registry::{CURRENT_USER, Key, LOCAL_MACHINE};

use super::{PROGRAMS, Program, Way};

pub struct Found {
    pub program: &'static Program,
    pub path: PathBuf,
}

/// Every program of the table that is on this PC.
pub fn find() -> Vec<Found> {
    let listed = listed();
    PROGRAMS.iter().filter_map(|program| Some(Found { program, path: newest(program.places, &folders(program, &listed))? })).collect()
}

/// The program that takes the script, which is not always the main one.
pub fn locate(program: &Program, way: &Way) -> Option<PathBuf> {
    let places = if way.through.is_empty() { program.places } else { way.through };
    newest(places, &folders(program, &listed()))
}

struct Listed {
    name: String,
    folder: PathBuf,
}

/// The installed programs, the way the settings of Windows show them.
fn listed() -> Vec<Listed> {
    const LISTS: [&str; 2] = [r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall", r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall"];
    let read = |list: &Key, name: &str| {
        let key = list.open(name).ok()?;
        let folder = key.get_string("InstallLocation").ok().filter(|f| !f.trim().is_empty())?;
        Some(Listed { name: key.get_string("DisplayName").ok()?, folder: folder.trim().trim_matches('"').into() })
    };
    let mut out = Vec::new();
    for root in [LOCAL_MACHINE, CURRENT_USER] {
        for list in LISTS.iter().filter_map(|l| root.open(l).ok()) {
            out.extend(list.keys().into_iter().flatten().filter_map(|name| read(&list, &name)));
        }
    }
    out
}

fn folders(program: &Program, listed: &[Listed]) -> Vec<PathBuf> {
    let is_it = |l: &&Listed| program.listed_as.iter().any(|name| l.name.get(..name.len()).is_some_and(|start| start.eq_ignore_ascii_case(name)));
    listed.iter().filter(is_it).map(|l| l.folder.clone()).collect()
}

/// Of all places that exist, the one with the highest version in its path.
fn newest(places: &[&str], folders: &[PathBuf]) -> Option<PathBuf> {
    let mut seen = HashSet::new();
    let all = places.iter().flat_map(|place| matches(place, folders)).filter(|p| seen.insert(p.to_string_lossy().to_lowercase()));
    all.max_by(|a, b| by_version(&a.to_string_lossy(), &b.to_string_lossy()))
}

/// All files that a place from the table can mean.
fn matches(place: &str, folders: &[PathBuf]) -> Vec<PathBuf> {
    let mut parts = place.split('/');
    let mut here: Vec<PathBuf> = match parts.next().unwrap_or_default() {
        "@" => folders.to_vec(),
        "%PATH%" => std::env::var_os("PATH").map(|p| std::env::split_paths(&p).filter(|p| p.is_absolute()).collect()).unwrap_or_default(),
        start => vec![PathBuf::from(format!("{}\\", filled(start)))],
    };
    for part in parts {
        here = here.iter().flat_map(|folder| if part.contains('*') { inside(folder, part) } else { vec![folder.join(part)] }).collect();
    }
    here.retain(|p| p.is_file());
    here
}

/// Entries of a folder that fit a name with a `*` in it.
fn inside(folder: &Path, pattern: &str) -> Vec<PathBuf> {
    let (start, end) = pattern.split_once('*').unwrap_or((pattern, ""));
    let (start, end) = (start.to_lowercase(), end.to_lowercase());
    let fits = |name: &str| name.len() >= start.len() + end.len() && name.starts_with(&start) && name.ends_with(&end);
    std::fs::read_dir(folder).into_iter().flatten().flatten().filter(|e| fits(&e.file_name().to_string_lossy().to_lowercase())).map(|e| e.path()).collect()
}

/// Replaces `%NAME%` by what Windows knows under that name.
pub fn filled(text: &str) -> String {
    let mut out = String::new();
    for (i, part) in text.split('%').enumerate() {
        if i % 2 == 0 { out.push_str(part) } else { out.push_str(&std::env::var(part).unwrap_or_default()) }
    }
    out
}

/// Compares texts so that 10.0 comes after 9.0.
fn by_version(a: &str, b: &str) -> Ordering {
    let pieces = |s: &str| -> Vec<(u64, String)> {
        s.to_lowercase().split_inclusive(|c: char| !c.is_ascii_digit()).map(|p| (p.trim_end_matches(|c: char| !c.is_ascii_digit()).parse().unwrap_or(0), p.trim_start_matches(|c: char| c.is_ascii_digit()).into())).collect()
    };
    pieces(a).cmp(&pieces(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ten_is_newer_than_nine() {
        let mut names = ["UE_5.10", "UE_5.9", "UE_4.27", "UE_5.9.1"];
        names.sort_by(|a, b| by_version(a, b));
        assert_eq!(names, ["UE_4.27", "UE_5.9", "UE_5.9.1", "UE_5.10"]);
    }

    #[test]
    fn stars_and_names_are_filled_in() {
        assert!(matches("%SystemRoot%/System32/cm*.exe", &[]).iter().any(|p| p.ends_with("cmd.exe")));
        assert!(matches("%PATH%/cmd.exe", &[]).len() == 1);
        assert_eq!(matches("@/System32/cmd.exe", &[PathBuf::from(filled("%SystemRoot%"))]).len(), 1);
        assert!(matches("%NoSuchNameAnywhere%/x*/y.exe", &[]).is_empty());
    }

    #[test]
    fn looking_never_fails() {
        for found in find() {
            assert!(found.path.is_file(), "{}", found.path.display());
        }
    }
}
