//! Works out which files somebody means, also when the name is not quite right.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use super::Files;
use super::entry::{Entry, entries};
use super::names::{fits, fold, has_star};
use super::protect::Use;

impl Files {
    /// The one file or folder that is meant. It has to exist.
    pub(super) fn one(&self, words: &str) -> Result<PathBuf, String> {
        let (path, is_bare) = self.places.read(words)?;
        self.guard.may_see(&path, Use::List)?;
        if exists(&path) {
            return Ok(path);
        }
        // Only a name was given, so it may lie in any of the usual places.
        let mut spots = vec![path.clone()];
        if is_bare && let Ok(rest) = path.strip_prefix(&self.places.home) {
            spots.extend(self.places.usual().map(|folder| folder.join(rest)));
        }
        let exact: Vec<PathBuf> = spots.iter().filter(|p| exists(p)).cloned().collect();
        if let Some(found) = self.only_one(exact)? {
            return Ok(found);
        }
        let mut near: Vec<PathBuf> = spots.iter().flat_map(|p| alike(p)).collect();
        near.dedup();
        match self.only_one(near)? {
            Some(found) => Ok(found),
            None => Err(self.not_there(&path, is_bare)),
        }
    }

    fn only_one(&self, mut found: Vec<PathBuf>) -> Result<Option<PathBuf>, String> {
        found.retain(|p| self.guard.may_see(p, Use::List).is_ok());
        match found.len() {
            0 | 1 => Ok(found.pop()),
            _ => Err(format!("Several files fit. Say which one: {}.", self.names(&found, 6))),
        }
    }

    fn not_there(&self, path: &Path, is_bare: bool) -> String {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let Some(folder) = path.parent().filter(|f| f.is_dir()) else {
            return format!("There is no folder {}.", self.places.short(path.parent().unwrap_or(path)));
        };
        if is_bare {
            return format!("There is no {name} in the usual folders. Look for it with do=find and name.");
        }
        let hints: Vec<String> = similar(folder, &name).into_iter().take(5).collect();
        let hints = if hints.is_empty() { "See what is there with do=list.".into() } else { format!("Close to it: {}.", hints.join(", ")) };
        format!("There is no {name} in {}. {hints}", self.places.short(folder))
    }

    /// Everything that is meant, each once. `Downloads/*.pdf` may be many files.
    pub(super) fn many(&self, words: &[String]) -> Result<Vec<PathBuf>, String> {
        let mut out: Vec<PathBuf> = Vec::new();
        let mut known = HashSet::new();
        for words in words {
            let found = if has_star(words) { self.with_stars(words)?.into_iter().map(|e| e.path).collect() } else { vec![self.one(words)?] };
            out.extend(found.into_iter().filter(|path| known.insert(path.clone())));
        }
        Ok(out)
    }

    /// Files and folders that fit `Downloads/*.pdf`, in the order of their names.
    pub(super) fn with_stars(&self, words: &str) -> Result<Vec<Entry>, String> {
        let (folder, pattern) = self.split_stars(words)?;
        let all = entries(&folder).map_err(|e| format!("{}: {}", self.places.short(&folder), crate::win::trouble(&e)))?;
        let mut found: Vec<Entry> = all.into_iter().filter(|e| fits(&pattern, &e.name()).is_some() && self.guard.may_show(&e.path)).collect();
        if found.is_empty() {
            return Err(format!("Nothing in {} fits {pattern}. See what is there with do=list.", self.places.short(&folder)));
        }
        found.sort_by_cached_key(|e| fold(&e.name()));
        Ok(found)
    }

    /// `Downloads/*.pdf` as a folder and `*.pdf`.
    pub(super) fn split_stars(&self, words: &str) -> Result<(PathBuf, String), String> {
        let text = words.trim().trim_matches(['"', '\'']).replace('/', r"\");
        let (folder, pattern) = text.rsplit_once('\\').unwrap_or(("", &text));
        if has_star(folder) {
            return Err("Only the last part of a path may have a *. Use do=find to look in many folders.".into());
        }
        if folder.is_empty() {
            return Err(format!("Say in which folder, like Downloads/{pattern}."));
        }
        Ok((self.one(folder)?, pattern.to_string()))
    }

    /// "a.pdf, b.pdf and 3 more"
    pub(super) fn names(&self, paths: &[PathBuf], most: usize) -> String {
        let shown: Vec<String> = paths.iter().take(most).map(|p| self.places.short(p)).collect();
        let more = paths.len().saturating_sub(most);
        if more > 0 { format!("{} and {more} more", shown.join(", ")) } else { shown.join(", ") }
    }
}

/// Also true for a link that leads nowhere, and for files we may not open.
pub fn exists(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

/// Files whose name differs only in capitals, accents or kinds of space, or that were
/// named without their ending, which Windows hides from people.
fn alike(path: &Path) -> Vec<PathBuf> {
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else { return Vec::new() };
    let wanted = fold(&name.to_string_lossy());
    let all = entries(folder).unwrap_or_default();
    let exact: Vec<PathBuf> = all.iter().filter(|e| fold(&e.name()) == wanted).map(|e| e.path.clone()).collect();
    if !exact.is_empty() {
        return exact;
    }
    let stem = |e: &Entry| fold(&e.path.file_stem().unwrap_or_default().to_string_lossy());
    all.iter().filter(|e| !e.is_folder && stem(e) == wanted).map(|e| e.path.clone()).collect()
}

/// Names that share a longer word with the one that is missing.
fn similar(folder: &Path, name: &str) -> Vec<String> {
    let folded = fold(name);
    let words: Vec<&str> = folded.split([' ', '-', '.', '(', ')']).filter(|w| w.chars().count() >= 3).collect();
    let all = entries(folder).unwrap_or_default();
    let mut scored: Vec<(usize, String)> = all
        .iter()
        .map(|e| {
            let other = fold(&e.name());
            (words.iter().filter(|w| other.contains(**w)).count(), e.name())
        })
        .filter(|(score, _)| *score > 0)
        .collect();
    scored.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    scored.into_iter().map(|(_, name)| name).collect()
}
