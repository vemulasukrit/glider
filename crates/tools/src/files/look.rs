//! Shows what is in a folder, and finds files anywhere on this PC.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use glider_core::Stop;
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives};
use windows::core::PCWSTR;

use super::entry::{Entry, entries, in_parallel, walk};
use super::names::{ending, fold, has_star};
use super::protect::{Use, same};
use super::wish::{Order, Wish};
use super::{Files, PLACES, read};
use crate::Answer;
use crate::ask::Ask;
use crate::win::{size, trouble, when, wide};

/// How long to look for names, and how long to look into files.
const NAMES_TIME: Duration = Duration::from_secs(6);
const WORDS_TIME: Duration = Duration::from_secs(12);
/// `DRIVE_FIXED`: a disk inside this PC, and `DRIVE_REMOVABLE`: a memory stick.
const FIXED: u32 = 3;
const REMOVABLE: u32 = 2;

impl Files {
    pub(super) fn list(&self, ask: &Ask) -> Answer {
        let places = ask.list(PLACES);
        if places.is_empty() {
            return Ok(self.overview());
        }
        let all = Wish::read(ask)?;
        let order = Order::read(ask).unwrap_or_default();
        let limit = limit(ask, 50 / places.len().clamp(1, 5));
        let mut out = Vec::new();
        for words in places.iter().take(10) {
            let mut wish = all.clone();
            let folder = if has_star(words) {
                let (folder, pattern) = self.split_stars(words)?;
                wish.pattern = Some(pattern);
                folder
            } else {
                self.one(words)?
            };
            self.guard.may_see(&folder, Use::List)?;
            out.push(self.list_one(&folder, &wish, order, limit)?);
        }
        Ok(out.join("\n"))
    }

    fn list_one(&self, folder: &Path, wish: &Wish, order: Order, limit: usize) -> Answer {
        let name = self.places.short(folder);
        if !folder.is_dir() {
            let entry = Entry::of(folder).map_err(|e| format!("{name}: {}", trouble(&e)))?;
            return Ok(format!("{} is a file, not a folder. Use do=read to see what is in it.\n", facts(&name, &entry)));
        }
        let mut all = entries(folder).map_err(|e| format!("{name}: {}", trouble(&e)))?;
        all.retain(|e| self.guard.may_show(&e.path) && wish.fit(e, &e.name()) > 0);
        if all.is_empty() {
            let why = if wish.is_empty() { "is empty" } else { "has nothing like that" };
            return Ok(format!("{name} {why}.\n"));
        }
        let (mut folders, mut files): (Vec<Entry>, Vec<Entry>) = all.into_iter().partition(|e| e.is_folder);
        let mut out = format!("{name}: {}. {}.\n", summary(&folders, &files), order.words());
        order.sort(&mut folders);
        order.sort(&mut files);
        // Folders come first, but never push out all the files.
        let room = limit.saturating_sub(files.len()).max(limit / 2);
        let shown = folders.iter().take(room).chain(&files).take(limit);
        let count = folders.len().min(room) + files.len();
        for entry in shown {
            out.push_str(&facts(&entry.name(), entry));
            out.push('\n');
        }
        let left_out = folders.len() + files.len() - count.min(limit);
        if left_out > 0 {
            out.push_str(&format!("…and {left_out} more. Narrow it down with type, name or changed, or set limit.\n"));
        }
        Ok(out)
    }

    /// What there is to look at when no folder was named.
    fn overview(&self) -> String {
        let count = |folder: &Path| entries(folder).map_or(0, |all| all.len());
        let mut out = String::from("The main folders, with how much is in them:\n");
        for place in self.places.all.iter().filter(|p| p.name != "Home" && p.path.is_dir()) {
            out.push_str(&format!("{}  {} items\n", place.name, count(&place.path)));
        }
        for drive in drives() {
            let kind = if drive.is_inside { "" } else { "  (memory stick or card)" };
            out.push_str(&format!("{}  {} free of {}{kind}\n", drive.path.display(), size(drive.free), size(drive.total)));
        }
        out
    }

    pub(super) fn find(&self, ask: &Ask, stop: &Stop) -> Answer {
        let answer = self.look_for(ask, stop);
        // What was found until then would pass for all there is.
        if stop.is_cancelled() { Err("Stopped.".into()) } else { answer }
    }

    fn look_for(&self, ask: &Ask, stop: &Stop) -> Answer {
        let mut wish = Wish::read(ask)?;
        let mut roots = Vec::new();
        for words in ask.list(&["paths", "path", "folders", "folder", "in", "where", "dir", "directory", "from"]) {
            let is_bare = !words.contains(['/', '\\', ':']);
            if has_star(&words) && !is_bare {
                let (folder, pattern) = self.split_stars(&words)?;
                wish.pattern = Some(pattern);
                roots.push(folder);
                continue;
            }
            match self.one(&words) {
                Ok(folder) if !has_star(&words) => roots.push(folder),
                // `{"do": "find", "paths": ["invoice.pdf"]}` means the name.
                _ if is_bare && !wish.has_name() => wish.look_for(&words),
                Err(why) => return Err(why),
                Ok(_) => {}
            }
        }
        for root in &roots {
            self.guard.may_see(root, Use::List)?;
        }
        let words = ask.word(&["text", "content", "contents", "containing", "inside", "words", "phrase"]);
        if wish.is_empty() && words.is_none() && roots.is_empty() {
            return Err("Say what to look for: name, type, text, changed or size. Example: {\"do\":\"find\",\"type\":\"pdf\",\"name\":\"invoice\"}".into());
        }
        let everywhere = roots.is_empty();
        if everywhere {
            roots = self.everywhere();
        }
        let started = Instant::now();
        let mut found = self.search(&roots, &wish, stop, started + NAMES_TIME);
        if let Some(words) = words {
            let limit = limit(ask, 15);
            return self.find_words(&words, found, limit, stop, started + WORDS_TIME);
        }
        match Order::read(ask) {
            Some(order) => order.sort(&mut found.entries),
            // The files that fit best first, and of those the newest.
            None if wish.wants_words() => {}
            None => Order::Newest.sort(&mut found.entries),
        }
        Ok(self.show_found(&found, limit(ask, 30), everywhere))
    }

    /// The user's own folders first, then the rest of the disks in this PC.
    fn everywhere(&self) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = self.places.usual().map(Path::to_path_buf).collect();
        out.push(self.places.home.clone());
        if self.whole_pc {
            out.extend(drives().into_iter().filter(|d| d.is_inside).map(|d| d.path));
        }
        out
    }

    fn search(&self, roots: &[PathBuf], wish: &Wish, stop: &Stop, until: Instant) -> Found {
        let found: Mutex<Vec<(u32, Entry)>> = Mutex::default();
        let seen = AtomicUsize::new(0);
        let enter = |folder: &Entry| {
            let path = &folder.path;
            !folder.is_hidden && !is_clutter(path) && self.guard.may_show(path) && !self.guard.is_fixed(path) && !roots.iter().any(|r| same(r, path))
        };
        let visit = |entry: Entry| {
            if entry.is_hidden {
                return;
            }
            seen.fetch_add(1, Ordering::Relaxed);
            let below = roots.iter().filter_map(|r| entry.path.strip_prefix(r).ok()).min_by_key(|p| p.as_os_str().len());
            let score = wish.fit(&entry, &below.unwrap_or(&entry.path).to_string_lossy());
            if score > 0 && self.guard.may_show(&entry.path) {
                found.lock().unwrap_or_else(PoisonError::into_inner).push((score, entry));
            }
        };
        // One file can be meant as well: "is my name in Documents/letter.docx?"
        let (folders, files): (Vec<PathBuf>, Vec<PathBuf>) = roots.iter().cloned().partition(|r| r.is_dir());
        files.iter().filter_map(|f| Entry::of(f).ok()).for_each(&visit);
        let complete = walk(folders, stop, until, &enter, &visit);
        let mut found = found.into_inner().unwrap_or_else(PoisonError::into_inner);
        found.sort_by_key(|(score, e)| (std::cmp::Reverse(*score), std::cmp::Reverse(e.changed)));
        Found { entries: found.into_iter().map(|(_, e)| e).collect(), seen: seen.into_inner(), complete }
    }

    fn show_found(&self, found: &Found, limit: usize, everywhere: bool) -> String {
        let mut out = match found.entries.len() {
            0 => format!("Nothing like that among {} files and folders.", found.seen),
            1 => "Found 1:".into(),
            n => format!("Found {n}:"),
        };
        out.push('\n');
        for entry in found.entries.iter().take(limit) {
            out.push_str(&facts(&self.places.short(&entry.path), entry));
            out.push('\n');
        }
        if found.entries.len() > limit {
            out.push_str(&format!("…and {} more. Narrow it down with name, type, changed or size, or set limit.\n", found.entries.len() - limit));
        }
        if !found.complete {
            out.push_str("Time ran out before every folder was seen. Name a folder in paths to look deeper.\n");
        } else if found.entries.is_empty() {
            out.push_str(if everywhere { "Try fewer or other words.\n" } else { "Leave paths out to look everywhere, or try fewer words.\n" });
        }
        out
    }

    fn find_words(&self, words: &str, found: Found, limit: usize, stop: &Stop, until: Instant) -> Answer {
        let wanted = one_space(&fold(words));
        let files: Vec<&Entry> = found.entries.iter().filter(|e| is_worth_reading(e) && self.guard.may_see(&e.path, Use::Open).is_ok()).collect();
        let (next, looked_into) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let hits: Mutex<Vec<(usize, String)>> = Mutex::default();
        let lock = || hits.lock().unwrap_or_else(PoisonError::into_inner);
        in_parallel(|| {
            loop {
                let n = next.fetch_add(1, Ordering::Relaxed);
                let Some(entry) = files.get(n) else { return };
                if stop.is_cancelled() || Instant::now() > until || lock().len() >= limit {
                    return;
                }
                let text = read::whole(&entry.path, until.saturating_duration_since(Instant::now()));
                looked_into.fetch_add(1, Ordering::Relaxed);
                let Ok(text) = text else { continue };
                if let Some(lines) = lines_with(&text, &wanted) {
                    lock().push((n, format!("{}\n{lines}", facts(&self.places.short(&entry.path), entry))));
                }
            }
        });
        let looked_into = looked_into.into_inner();
        let mut hits = hits.into_inner().unwrap_or_else(PoisonError::into_inner);
        hits.sort();
        let mut out = match hits.len() {
            0 => format!("No file has \"{}\" in it. Looked into {looked_into} of {} files.\n", words.trim(), files.len()),
            n => format!("\"{}\" is in {n} {}:\n", words.trim(), if n == 1 { "file" } else { "files" }),
        };
        let hits_are_enough = hits.len() >= limit;
        hits.into_iter().for_each(|(_, text)| out.push_str(&text));
        if hits_are_enough {
            out.push_str("There may be more. Narrow it down with paths, type, name or changed, or set limit.\n");
        } else if looked_into < files.len() || !found.complete {
            out.push_str("There are more files than could be opened in time. Narrow it down with paths, type, name or changed.\n");
        } else if out.starts_with("No file") {
            out.push_str("Try fewer words. Scanned pages and pictures hold no words that can be found.\n");
        }
        Ok(out)
    }
}

struct Found {
    entries: Vec<Entry>,
    /// How many files and folders were looked at.
    seen: usize,
    complete: bool,
}

fn limit(ask: &Ask, usual: usize) -> usize {
    ask.number(&["limit", "max", "count", "top", "maxresults"]).map_or(usual, |n| (n as usize).clamp(1, 300))
}

/// "invoice.pdf  234 KB  today 14:05"
fn facts(name: &str, entry: &Entry) -> String {
    let changed = when(entry.changed);
    if entry.is_folder {
        return format!("{name}\\  {changed}");
    }
    let cloud = if entry.is_online_only { "  (only online)" } else { "" };
    format!("{name}  {}  {changed}{cloud}", size(entry.size))
}

/// "2 folders, 43 files (30 pdf, 8 jpg, 5 other), 1.3 GB"
fn summary(folders: &[Entry], files: &[Entry]) -> String {
    let count = |n: usize, one: &str| format!("{n} {one}{}", if n == 1 { "" } else { "s" });
    let mut parts = Vec::new();
    if !folders.is_empty() {
        parts.push(count(folders.len(), "folder"));
    }
    if !files.is_empty() {
        let mut kinds: Vec<(String, usize)> = Vec::new();
        for file in files {
            let ending = ending(&file.path);
            match kinds.iter_mut().find(|(known, _)| *known == ending) {
                Some((_, n)) => *n += 1,
                None => kinds.push((ending, 1)),
            }
        }
        kinds.retain(|(ending, _)| !ending.is_empty());
        kinds.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        let named: usize = kinds.iter().take(5).map(|(_, n)| n).sum();
        let mut list: Vec<String> = kinds.iter().take(5).map(|(ending, n)| format!("{n} {ending}")).collect();
        if named < files.len() && !list.is_empty() {
            list.push(format!("{} other", files.len() - named));
        }
        let list = if list.is_empty() || files.len() < 3 { String::new() } else { format!(" ({})", list.join(", ")) };
        parts.push(format!("{}{list}, {}", count(files.len(), "file"), size(files.iter().map(|f| f.size).sum())));
    }
    parts.join(", ")
}

/// Folders full of files that programs made for themselves.
fn is_clutter(folder: &Path) -> bool {
    let name = folder.file_name().unwrap_or_default().to_string_lossy();
    name.starts_with('.') || matches!(name.as_ref(), "node_modules" | "__pycache__" | "site-packages" | "$RECYCLE.BIN" | "$WINDOWS.~BT")
}

fn is_worth_reading(entry: &Entry) -> bool {
    // Opening a file that is only online would download it.
    !entry.is_folder && !entry.is_online_only && entry.size > 0 && read::may_hold_words(&entry.path, entry.size)
}

/// Up to three lines that hold the words. Words that are spread over a file count only
/// if there are several, and all of them are there.
fn lines_with(text: &str, wanted: &str) -> Option<String> {
    let mut needle = wanted;
    let mut hits = lines_holding(text, needle, 3);
    if hits.is_empty() {
        let words: Vec<&str> = wanted.split(' ').collect();
        let all = fold(text);
        if words.len() < 2 || !words.iter().all(|w| all.contains(w)) {
            return None;
        }
        needle = words.into_iter().max_by_key(|w| w.len())?;
        hits = lines_holding(text, needle, 1);
    }
    Some(hits.iter().map(|(n, line)| format!("   line {}: {}\n", n + 1, around(line, needle))).collect())
}

fn lines_holding<'a>(text: &'a str, words: &str, most: usize) -> Vec<(usize, &'a str)> {
    text.lines().enumerate().filter(|(_, line)| one_space(&fold(line)).contains(words)).take(most).collect()
}

fn one_space(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The part of a long line that holds the words.
fn around(line: &str, needle: &str) -> String {
    const LONGEST: usize = 160;
    let line = one_space(line);
    let length = line.chars().count();
    if length <= LONGEST {
        return line;
    }
    // Folding may change the length a little, which does not matter here.
    let folded = fold(&line);
    let at = folded.find(needle).map_or(0, |at| folded[..at].chars().count());
    let start = at.saturating_sub(LONGEST / 3).min(length - LONGEST);
    let part: String = line.chars().skip(start).take(LONGEST).collect();
    format!("{}{}{}", if start > 0 { "…" } else { "" }, part.trim(), if start + LONGEST < length { "…" } else { "" })
}

/// A disk or a memory stick with a letter of its own.
pub struct Drive {
    pub path: PathBuf,
    /// False for what is only plugged in for a while.
    pub is_inside: bool,
    pub free: u64,
    pub total: u64,
}

/// Network drives are left out, because they may take long to answer.
pub fn drives() -> Vec<Drive> {
    // SAFETY: takes nothing. The answer has one bit for each letter.
    let letters = unsafe { GetLogicalDrives() };
    (0..26u8).filter(|n| letters & (1 << n) != 0).filter_map(drive).collect()
}

fn drive(letter: u8) -> Option<Drive> {
    let path = PathBuf::from(format!("{}:\\", char::from(b'A' + letter)));
    let name = wide(&path);
    let (mut free, mut total) = (0, 0);
    // SAFETY: the name ends with a zero.
    let kind = unsafe { GetDriveTypeW(PCWSTR(name.as_ptr())) };
    if !matches!(kind, FIXED | REMOVABLE) {
        return None;
    }
    // SAFETY: as above, and both numbers are locals. Fails for an empty card reader.
    unsafe { GetDiskFreeSpaceExW(PCWSTR(name.as_ptr()), Some(&mut free), Some(&mut total), None) }.ok()?;
    Some(Drive { path, is_inside: kind == FIXED, free, total })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::places::Places;
    use crate::testing::Folder;
    use serde_json::json;

    fn files(temp: &Folder) -> Files {
        let mut files = Files::new(Places::inside(temp.path()), &temp.path().join(".glider-test"), &[]);
        files.whole_pc = false;
        files
    }

    fn ask(input: serde_json::Value) -> Ask {
        Ask::read(&input, "paths")
    }

    #[test]
    fn a_folder_is_listed_with_kinds_and_sizes() {
        let temp = Folder::new();
        temp.file("Downloads/a.pdf", "x".repeat(2048));
        temp.file("Downloads/b.pdf", "x");
        temp.file("Downloads/c.jpg", "x");
        temp.file("Downloads/PDFs/d.pdf", "x");
        let files = files(&temp);
        let list = files.list(&ask(json!({"paths": ["Downloads"]}))).unwrap();
        assert!(list.starts_with("Downloads: 1 folder, 3 files (2 pdf, 1 jpg), 2.0 KB. Newest first.\nPDFs\\  today "), "{list}");
        assert!(list.contains("a.pdf  2.0 KB  today "), "{list}");
        let only = files.list(&ask(json!({"path": "downloads/*.jpg"}))).unwrap();
        assert!(only.contains("c.jpg") && !only.contains("a.pdf"), "{only}");
        let biggest = files.list(&ask(json!({"path": "Downloads", "type": "pdf", "sort": "biggest", "limit": 1}))).unwrap();
        assert!(biggest.contains("a.pdf") && biggest.contains("…and 1 more"), "{biggest}");
        assert_eq!(files.list(&ask(json!({"path": "Music"}))).unwrap(), "Music is empty.\n");
        let both = files.list(&ask(json!({"paths": ["Downloads/*.jpg", "Downloads"]}))).unwrap();
        assert_eq!((both.matches("c.jpg").count(), both.matches("a.pdf").count()), (2, 1), "{both}");
        assert!(files.list(&ask(json!({}))).unwrap().contains("Downloads  4 items"));
    }

    #[test]
    fn files_are_found_by_name_kind_and_words() {
        let temp = Folder::new();
        temp.file("Documents/Taxes/2025/Résumé final.docx", "x");
        temp.file("Documents/Taxes/invoice_acme.txt", "Dear Sam,\nthe Total Due is 499 rupees.\nBye");
        temp.file("Documents/Taxes/notes.txt", "total\nand due");
        temp.file("Documents/node_modules/invoice.txt", "total due");
        temp.file("Pictures/Goa/IMG_1.jpg", "x");
        temp.file("Documents/.env", "TOTAL_DUE=1");
        let (files, stop) = (files(&temp), Stop::new());
        let find = |input| files.find(&ask(input), &stop).unwrap();
        assert!(find(json!({"name": "resume"})).starts_with("Found 1:\nDocuments\\Taxes\\2025\\Résumé final.docx  1 B"));
        assert!(find(json!({"name": "goa img", "type": "photos"})).contains(r"Pictures\Goa\IMG_1.jpg"));
        let invoices = find(json!({"name": "invoice"}));
        assert!(invoices.starts_with("Found 1:") && invoices.contains("invoice_acme.txt"), "{invoices}");
        assert!(find(json!({"name": "*.jpg", "paths": ["Documents"]})).starts_with("Nothing like that"));
        let words = find(json!({"text": "total due"}));
        assert!(words.starts_with("\"total due\" is in 2 files:"), "{words}");
        assert!(words.contains("line 2: the Total Due is 499 rupees."), "{words}");
        assert!(!words.contains(".env"), "{words}");
        let one = find(json!({"text": "total due", "limit": 1}));
        assert!(one.contains("is in 1 file:") && one.contains("There may be more."), "{one}");
        assert!(find(json!({"text": "zebra"})).starts_with("No file has \"zebra\" in it."));
        assert!(files.find(&ask(json!({})), &stop).is_err());
    }

    #[test]
    fn a_missing_file_gets_a_helpful_answer() {
        let temp = Folder::new();
        temp.file("Downloads/Holiday photo.png", "x");
        temp.file("Documents/plan.docx", "x");
        temp.file("Desktop/plan.docx", "x");
        temp.file("Desktop/Screen at 1.30\u{202F}PM.png", "x");
        let files = files(&temp);
        assert_eq!(files.one("Downloads/holiday_photo").unwrap(), temp.path().join("Downloads/Holiday photo.png"));
        assert_eq!(files.one("Screen at 1.30 PM.png").unwrap(), temp.path().join("Desktop/Screen at 1.30\u{202F}PM.png"));
        assert!(files.one("plan.docx").unwrap_err().starts_with("Several files fit. Say which one: Desktop\\plan.docx, Documents\\plan.docx"));
        assert_eq!(files.one("Downloads/photo.jpg").unwrap_err(), "There is no photo.jpg in Downloads. Close to it: Holiday photo.png.");
        assert_eq!(files.one("Downloads/x/y.jpg").unwrap_err(), "There is no folder Downloads\\x.");
        assert!(files.one("zebra.txt").unwrap_err().contains("do=find"));
    }

    #[test]
    fn a_search_stops_at_once() {
        let temp = Folder::new();
        temp.file("Documents/a.txt", "x");
        let stop = Stop::new();
        stop.cancel();
        for input in [json!({"name": "a"}), json!({"text": "x"})] {
            assert_eq!(files(&temp).find(&ask(input), &stop), Err("Stopped.".into()));
        }
    }
}
