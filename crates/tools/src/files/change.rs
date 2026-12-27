//! Writes and edits text files, makes folders, and puts files into the Recycle Bin.

use std::collections::HashSet;
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};

use glider_core::Stop;
use windows::Win32::Storage::FileSystem::{REPLACEFILE_IGNORE_MERGE_ERRORS, ReplaceFileW};
use windows::core::PCWSTR;

use super::carry::{count, in_short, make_folder};
use super::journal::{Change, Seen};
use super::names::{ending, fold};
use super::pick::exists;
use super::plan::{allowed_name, file_name, free_name};
use super::protect::{Reals, Use, one_spelling, real};
use super::text::{Stored, encode, is_whole, understand};
use super::{Files, PLACES, bin, busy};
use crate::Answer;
use crate::ask::Ask;
use crate::secrets::HIDDEN;
use crate::win::{trouble, wide_path};

/// Larger files are not rewritten, because the old text has to be kept for undo.
const LARGEST: u64 = 20 << 20;

impl Files {
    pub(super) fn write(&self, ask: &Ask, stop: &Stop) -> Answer {
        const EXAMPLE: &str = "Example: {\"do\":\"write\",\"paths\":[\"Documents/list.txt\"],\"text\":\"milk\\neggs\"}";
        let words = ask.list(PLACES);
        let [words] = words.as_slice() else {
            return Err(format!("Say in paths where to write, one file at a time. {EXAMPLE}"));
        };
        let text = ask.text(&["text", "content", "contents", "body", "data", "new"]).ok_or_else(|| format!("Say what to write, in text. {EXAMPLE}"))?;
        refuse_hidden_keys(&text)?;
        let path = self.new_place(words)?;
        self.guard.may_change(&path, Use::Open).map_err(|why| format!("{}: {why}", self.places.short(&path)))?;
        if path.is_dir() {
            return Err(format!("{} is a folder. Add the name of the file.", self.places.short(&path)));
        }
        refuse_packed(&path)?;
        if exists(&path) && ask.flag(&["append", "add"]) {
            return self.append(&path, &text, stop);
        }
        if exists(&path) && ask.flag(&["replace", "overwrite", "force"]) {
            return self.rewrite(&path, stop, |_| Ok((text.clone(), "Replaced the text of".into())));
        }
        self.write_new(&path, &text, stop)
    }

    fn write_new(&self, wanted: &Path, text: &str, stop: &Stop) -> Answer {
        let name = |path: &Path| self.places.short(path);
        let mut turn = self.journal.start(stop)?;
        if let Some(folder) = wanted.parent() {
            make_folder(folder, &mut turn).map_err(|e| format!("{}: {}", name(folder), trouble(&e)))?;
        }
        let bytes = stored_as_expected(wanted, text);
        for _ in 0..20 {
            let path = free_name(wanted, &exists);
            match write_all_or_nothing(&path, &bytes) {
                Ok(()) => {}
                // Somebody else took the name in this very moment.
                Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    turn.forget_folders();
                    return Err(format!("{}: {}", name(&path), trouble(&e)));
                }
            }
            turn.add(Change::Made { path: path.clone(), seen: Seen::now(&path) });
            let what = format!("Wrote {}", name(&path));
            let hint = turn.finish(&what);
            let renamed = if path == wanted {
                String::new()
            } else {
                format!(" {} was there already. To change that one, use do=edit, or do=write with replace=true.", file_name(wanted))
            };
            return Ok(format!("{what} ({} lines).{renamed}{hint}", text.lines().count()));
        }
        Err(format!("{}: there are too many files with that name.", name(wanted)))
    }

    fn append(&self, path: &Path, text: &str, stop: &Stop) -> Answer {
        self.rewrite(path, stop, |old| {
            let needs_break = !old.is_empty() && !old.ends_with('\n');
            Ok((format!("{old}{}{text}", if needs_break { "\n" } else { "" }), "Added the text to the end of".into()))
        })
    }

    pub(super) fn edit(&self, ask: &Ask, stop: &Stop) -> Answer {
        const EXAMPLE: &str = "Example: {\"do\":\"edit\",\"paths\":[\"Documents/list.txt\"],\"old\":\"milk\",\"new\":\"bread\"}";
        let words = ask.list(PLACES);
        let [words] = words.as_slice() else {
            return Err(format!("Say in paths which file to edit, one at a time. {EXAMPLE}"));
        };
        let old = ask.text(&["old", "oldtext", "oldstring", "oldstr", "find", "search", "before"]).filter(|t| !t.is_empty());
        let new = ask.text(&["new", "newtext", "newstring", "newstr", "replacement", "with", "after", "text", "replace"]);
        let (Some(old), Some(new)) = (old, new) else {
            return Err(format!("Say what to replace, in old, and by what, in new. {EXAMPLE}"));
        };
        refuse_hidden_keys(&(old.clone() + &new))?;
        let path = self.one(words)?;
        self.guard.may_change(&path, Use::Open).map_err(|why| format!("{}: {why}", self.places.short(&path)))?;
        refuse_packed(&path)?;
        let all = ask.flag(&["all", "replaceall", "everywhere"]);
        self.rewrite(&path, stop, |text| {
            let (text, places) = replaced(text, &old, &new, all)?;
            Ok((text, if places == 1 { "Changed 1 place in".into() } else { format!("Changed {places} places in") }))
        })
    }

    /// Changes the text of a file. `work` gets the old text and returns the new one,
    /// with a few words about what it did.
    fn rewrite(&self, path: &Path, stop: &Stop, work: impl Fn(&str) -> Result<(String, String), String>) -> Answer {
        let name = self.places.short(path);
        let problem = |e: std::io::Error| format!("{name}: {}", busy::explain(&e, path));
        let mut turn = self.journal.start(stop)?;
        if std::fs::metadata(path).map_err(problem)?.len() > LARGEST {
            return Err(format!("{name} is too large to change here."));
        }
        let old_bytes = std::fs::read(path).map_err(problem)?;
        let (old_text, stored) = understand(&old_bytes).ok_or_else(|| format!("{name} is not a text file."))?;
        if !is_whole(&old_bytes, &old_text, stored) {
            return Err(format!("{name} is damaged in one place. Changing it here would lose something, so it was left alone."));
        }
        let (new_text, did) = work(&old_text).map_err(|why| format!("{name}: {why}"))?;
        if new_text == old_text {
            return Ok(format!("{name} already reads like that. Nothing was changed."));
        }
        // Letters that the old alphabet of the file lacks need a newer way to store it.
        let bytes = encode(&new_text, stored).unwrap_or_else(|| encode(&new_text, Stored::Utf8Marked).unwrap_or_default());
        let old = turn.keep(path).map_err(problem)?;
        if let Err(e) = write_in_place(path, &bytes) {
            // The old text is worth more than half of the new one.
            if std::fs::read(path).ok().as_ref() != Some(&old_bytes) {
                let _ = std::fs::write(path, &old_bytes);
            }
            return Err(problem(e));
        }
        turn.add(Change::Rewritten { path: path.to_path_buf(), old, seen: Seen::now(path) });
        let what = format!("{did} {name}");
        let hint = turn.finish(&what);
        Ok(format!("{what}.{}{hint}", first_change(&old_text, &new_text)))
    }

    pub(super) fn folder(&self, ask: &Ask, stop: &Stop) -> Answer {
        let words = [ask.list(PLACES), ask.list(&["to", "name", "names"])].into_iter().find(|list| !list.is_empty());
        let words = words.ok_or("Say in paths which folder to make, like {\"do\":\"folder\",\"paths\":[\"Documents/Taxes 2026\"]}")?;
        let mut turn = self.journal.start(stop)?;
        let (mut made, mut remarks) = (Vec::new(), Vec::new());
        for words in &words {
            let path = match self.new_place(words) {
                Ok(path) => path,
                Err(why) => {
                    remarks.push(why);
                    continue;
                }
            };
            let name = self.places.short(&path);
            if path.is_dir() {
                remarks.push(format!("{name} is there already."));
                continue;
            }
            let result = self.guard.may_change(&path, Use::Carry).and_then(|()| make_folder(&path, &mut turn).map_err(|e| trouble(&e)));
            match result {
                Ok(_) => made.push(name),
                Err(why) => remarks.push(format!("{name}: {why}")),
            }
        }
        let remarks = in_short(&remarks);
        if made.is_empty() {
            let text = remarks.trim_start().to_string();
            return if text.contains("already") { Ok(text) } else { Err(text) };
        }
        let what = format!("Made the folder {}", made.join(", "));
        let hint = turn.finish(&what);
        Ok(format!("{what}.{remarks}{hint}"))
    }

    /// The files somebody wants to get rid of, if all of them may go.
    pub(super) fn plan_recycle(&self, ask: &Ask) -> Result<Vec<PathBuf>, String> {
        let words = ask.list(PLACES);
        if words.is_empty() {
            return Err("Say in paths which files should go to the Recycle Bin.".into());
        }
        let paths = self.many(&words)?;
        let mut reals = Reals::default();
        for path in &paths {
            self.guard.may_change_both(path, &reals.of(path), Use::Carry).map_err(|why| format!("{}: {why}", self.places.short(path)))?;
        }
        // Something inside a folder that goes as well needs no step of its own.
        let folders: HashSet<String> = paths.iter().filter(|p| p.is_dir()).map(|p| one_spelling(p)).collect();
        let is_inside = |path: &Path| path.ancestors().skip(1).any(|above| folders.contains(&one_spelling(above)));
        Ok(paths.iter().filter(|p| !is_inside(p)).cloned().collect())
    }

    pub(super) fn recycle(&self, paths: &[PathBuf], stop: &Stop) -> Answer {
        let mut turn = self.journal.start(stop)?;
        let (mut gone, mut remarks) = (Vec::new(), Vec::new());
        // Counted before, because afterwards nobody can tell a file from a folder.
        let all = count(paths.iter().map(PathBuf::as_path));
        let mut told = 0;
        bin::recycle(paths, stop, |path, outcome| {
            told += 1;
            match outcome {
                Ok(place) => {
                    turn.add(Change::Recycled { path: path.to_path_buf(), place });
                    gone.push(path.to_path_buf());
                }
                Err(stays) => remarks.push(format!("{}: {}", self.places.short(path), stays.why())),
            }
        });
        if told < paths.len() {
            remarks.push("It was stopped before the rest.".into());
        }
        let remarks = in_short(&remarks);
        if gone.is_empty() {
            return Err(remarks.trim_start().to_string());
        }
        let number = if gone.len() == paths.len() { all } else { format!("{} of {all}", gone.len()) };
        let what = if gone.len() == 1 && paths.len() == 1 { self.names(&gone, 1) } else { format!("{number} ({})", self.names(&gone, 3)) };
        let what = format!("Moved {what} to the Recycle Bin");
        let hint = turn.finish(&what);
        Ok(format!("{what}.{remarks}{hint}"))
    }

    /// Where a new file or folder goes. A bare name means Documents.
    pub(super) fn new_place(&self, words: &str) -> Result<PathBuf, String> {
        let words = allowed_name(words);
        if words.contains('*') {
            return Err("The name of a new file cannot have a * in it.".into());
        }
        let (path, is_bare) = self.places.read(&words)?;
        let documents = self.places.get("Documents").filter(|_| is_bare);
        Ok(match (documents, path.strip_prefix(&self.places.home)) {
            (Some(documents), Ok(rest)) => documents.join(rest),
            _ => path,
        })
    }
}

/// A model never saw the real keys in a file, so it cannot write them back.
fn refuse_hidden_keys(text: &str) -> Result<(), String> {
    if text.contains(HIDDEN) {
        return Err(format!("\"{HIDDEN}\" stands for a real key that must not get lost. Use do=edit, and leave that part out of old and new."));
    }
    Ok(())
}

/// Word files and the like are not plain text, and would be damaged by it.
fn refuse_packed(path: &Path) -> Result<(), String> {
    let program = match ending(path).as_str() {
        "docx" | "doc" | "docm" | "dotx" | "rtf" | "odt" => "Word",
        "xlsx" | "xls" | "xlsm" | "ods" => "Excel",
        "pptx" | "ppt" | "pptm" | "odp" => "PowerPoint",
        "pdf" => return Err("A PDF cannot be written as text. Write a .txt, .md or .html file instead.".into()),
        _ => return Ok(()),
    };
    Err(format!("{program} files hold more than plain text. Change it in {program} itself, or write a .txt, .csv or .html file, which {program} can open."))
}

/// The way programs on Windows expect such a file.
fn stored_as_expected(path: &Path, text: &str) -> Vec<u8> {
    match ending(path).as_str() {
        // Excel and Windows PowerShell take a file without a mark for the old alphabet.
        "csv" | "ps1" if !text.is_ascii() => [b"\xEF\xBB\xBF", text.as_bytes()].concat(),
        // The command prompt loses its place in files with short line ends.
        "bat" | "cmd" => text.replace("\r\n", "\n").replace('\n', "\r\n").into_bytes(),
        _ => text.as_bytes().to_vec(),
    }
}

/// Makes a new file, and leaves nothing behind if the disk is full.
fn write_all_or_nothing(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = std::fs::File::create_new(path)?;
    file.write_all(bytes).inspect_err(|_| {
        drop(file);
        let _ = std::fs::remove_file(path);
    })
}

/// Writes the new contents next to the file and swaps them in one step, so that a crash
/// or a full disk cannot leave half a file. The swap keeps the rights, the date of birth
/// and the hidden extras of the old file.
fn write_in_place(path: &Path, bytes: &[u8]) -> io::Result<()> {
    // Behind a link lies the file that is meant.
    let path = real(path);
    let mut beside = path.as_os_str().to_owned();
    beside.push(".glider-new");
    let beside = PathBuf::from(beside);
    let (old, new) = (wide_path(&path), wide_path(&beside));
    let written = std::fs::write(&beside, bytes);
    // SAFETY: both names end with a zero.
    let swap = || unsafe { ReplaceFileW(PCWSTR(old.as_ptr()), PCWSTR(new.as_ptr()), None, REPLACEFILE_IGNORE_MERGE_ERRORS, None, None) };
    if written.is_ok() && swap().is_ok() {
        return Ok(());
    }
    let _ = std::fs::remove_file(&beside);
    match written {
        Err(e) if e.kind() == ErrorKind::StorageFull => Err(e),
        // Some folders allow changing a file but not adding one.
        _ => std::fs::write(&path, bytes),
    }
}

/// Replaces an exact text. Returns the new text and in how many places it changed.
fn replaced(text: &str, old: &str, new: &str, all: bool) -> Result<(String, usize), String> {
    // Models write \n, while many files on Windows end their lines with \r\n.
    let is_windows = text.contains("\r\n");
    let fit = |t: &str| if is_windows { t.replace("\r\n", "\n").replace('\n', "\r\n") } else { t.replace("\r\n", "\n") };
    let (old, new) = if text.contains(old) { (old.to_string(), new.to_string()) } else { (fit(old), fit(new)) };
    let line_of = |at: usize| text[..at].matches('\n').count() + 1;
    let places: Vec<usize> = text.match_indices(&old).map(|(at, _)| at).collect();
    match places.len() {
        0 => Err(format!("The text in old is not there.{}", closest(text, &old))),
        1 => Ok((text.replacen(&old, &new, 1), 1)),
        n if all => Ok((text.replace(&old, &new), n)),
        n => {
            let lines: Vec<String> = places.iter().take(6).map(|at| line_of(*at).to_string()).collect();
            Err(format!("The text in old is there {n} times (lines {}). Add more of the text around it, or set all=true.", lines.join(", ")))
        }
    }
}

/// Points at the line that looks most like the one that was not found.
fn closest(text: &str, old: &str) -> String {
    let wanted = fold(old.lines().find(|l| !l.trim().is_empty()).unwrap_or(old));
    let words: Vec<&str> = wanted.split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() > 1).collect();
    let score = |line: &str| {
        let line = fold(line);
        words.iter().filter(|w| line.contains(**w)).count()
    };
    let best = text.lines().enumerate().map(|(n, line)| (score(line), n, line)).max_by_key(|(score, n, _)| (*score, std::cmp::Reverse(*n)));
    match best {
        Some((score, n, line)) if score * 2 >= words.len().max(1) => format!(" Closest is line {}: {}", n + 1, line.trim().chars().take(200).collect::<String>()),
        _ => " Read the file first with do=read and copy the text exactly.".into(),
    }
}

/// Shows the first line that is different now, so that a model can check its work.
fn first_change(old: &str, new: &str) -> String {
    let (mut before, mut after) = (old.lines(), new.lines());
    let mut n = 1;
    loop {
        match (before.next(), after.next()) {
            (a, Some(b)) if a != Some(b) => return format!(" Line {n} is now: {}", b.trim().chars().take(200).collect::<String>()),
            (_, None) => return String::new(),
            _ => n += 1,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_text_is_replaced() {
        assert_eq!(replaced("a b a", "b", "c", false), Ok(("a c a".into(), 1)));
        assert_eq!(replaced("a b a", "a", "c", true), Ok(("c b c".into(), 2)));
        assert_eq!(replaced("one\r\ntwo\r\nthree", "one\ntwo", "1\n2", false), Ok(("1\r\n2\r\nthree".into(), 1)));
        assert_eq!(replaced("one\ntwo", "one\r\ntwo", "1", false), Ok(("1".into(), 1)));
        let twice = replaced("a\nb\na", "a", "c", false).unwrap_err();
        assert!(twice.contains("2 times (lines 1, 3)"), "{twice}");
        let missing = replaced("x\nThe total is 5\ny", "the total was 5", "z", false).unwrap_err();
        assert!(missing.contains("Closest is line 2: The total is 5"), "{missing}");
        assert!(replaced("x", "something else", "z", false).unwrap_err().contains("do=read"));
    }

    #[test]
    fn the_first_change_is_shown() {
        assert_eq!(first_change("a\nb\nc", "a\nX\nc"), " Line 2 is now: X");
        assert_eq!(first_change("a", "a\nb"), " Line 2 is now: b");
        assert_eq!(first_change("a\nb", "a"), "");
    }

    #[test]
    fn files_are_stored_the_way_windows_expects() {
        assert_eq!(stored_as_expected(Path::new("a.csv"), "₹"), "\u{FEFF}₹".as_bytes());
        assert_eq!(stored_as_expected(Path::new("a.csv"), "x"), b"x");
        assert_eq!(stored_as_expected(Path::new("a.bat"), "a\nb\r\nc"), b"a\r\nb\r\nc");
        assert!(refuse_packed(Path::new("a.docx")).unwrap_err().contains("Word"));
        assert!(refuse_packed(Path::new("a.txt")).is_ok());
    }
}
