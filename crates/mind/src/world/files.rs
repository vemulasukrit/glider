//! Reading files for the checks of a goal (MIND.md 4.3). In doubt the answer is "cannot tell", never "yes".

use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime};

use glider_experts::judge::{self, Want};

use crate::check::{Check, Found, folder_name};
use crate::tuning::cut;

/// Bigger files are not read for a check.
const MOST: u64 = 50 * 1024 * 1024;
/// A command that takes longer is ended.
const COMMAND: Duration = Duration::from_secs(20);
const NO_WINDOW: u32 = 0x0800_0000;

/// Tells whether a file is still the one that was seen: when it was written, and its size.
pub type Stamp = (SystemTime, u64);

pub fn stamp(file: &Path) -> Option<Stamp> {
    let meta = std::fs::metadata(file).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// The file or folder that a check is about.
pub fn file_of(check: &Check) -> Option<&PathBuf> {
    match check {
        Check::FileExists(f) | Check::FileChanged(f) | Check::FileHas(f, _) | Check::FileAtLeast(f, _) => Some(f),
        Check::Rows { file, .. } | Check::RowHas { file, .. } | Check::Measure { file, .. } => Some(file),
        Check::FolderHas { folder, .. } => Some(folder),
        _ => None,
    }
}

/// `path` = the file of the check as a full path.
pub fn look(check: &Check, path: &Path) -> Found {
    let is_there = match path.try_exists() {
        Ok(is) => is,
        Err(e) => return Found::CannotTell(format!("it cannot be looked at: {e}")),
    };
    if !is_there {
        let is_folder = matches!(check, Check::FolderHas { .. });
        return Found::No(if is_folder { "the folder is not there".into() } else { format!("no such file in {}", folder_name(path)) });
    }
    match check {
        Check::FileExists(_) => Found::of(path.is_file(), if path.is_file() { "the file is there" } else { "it is a folder and no file" }),
        Check::FileAtLeast(_, least) => {
            let size = std::fs::metadata(path).map_or(0, |m| m.len());
            Found::of(size >= *least, format!("it has {size} bytes"))
        }
        Check::FileHas(_, text) => with_text(path, |all| {
            let is_in = flat(all).contains(&flat(text));
            Found::of(is_in, if is_in { "the text is in it" } else { "the text is not in it" })
        }),
        Check::FolderHas { like, n, .. } => count_files(path, like, *n),
        Check::Rows { n, .. } => with_text(path, |all| rows(all, *n)),
        Check::RowHas { text, .. } => with_text(path, |all| {
            let is_in = records(all).iter().any(|row| flat(row).contains(&flat(text)));
            Found::of(is_in, if is_in { "there is such a row" } else { "there is no such row" })
        }),
        Check::Measure { want, .. } => measure(path, want),
        _ => Found::CannotTell("nobody can look there".into()),
    }
}

/// How text is compared: line breaks and rows of spaces are one space. Capitals count.
fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Hands over the text of a file. Files that are no text cannot be judged here.
fn with_text(path: &Path, judge: impl FnOnce(&str) -> Found) -> Found {
    if std::fs::metadata(path).map_or(0, |m| m.len()) > MOST {
        return Found::CannotTell("the file is too big to read".into());
    }
    match std::fs::read(path).map(|bytes| text_of(&bytes)) {
        Ok(Some(text)) => judge(&text),
        Ok(None) => Found::CannotTell("it is no plain text file".into()),
        Err(e) => Found::CannotTell(format!("it cannot be read now: {e}")),
    }
}

/// UTF-8, or what older programs of Windows write. None = this is no text.
fn text_of(bytes: &[u8]) -> Option<String> {
    let two = |bytes: &[u8], read: fn([u8; 2]) -> u16| String::from_utf16_lossy(&bytes.chunks_exact(2).map(|b| read([b[0], b[1]])).collect::<Vec<_>>());
    match bytes {
        [0xff, 0xfe, rest @ ..] => return Some(two(rest, u16::from_le_bytes)),
        [0xfe, 0xff, rest @ ..] => return Some(two(rest, u16::from_be_bytes)),
        _ => {}
    }
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
    // Text holds no zeros, and Word, Excel and PDF files say at once what they are.
    if bytes.contains(&0) || bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(b"%PDF") {
        return None;
    }
    Some(String::from_utf8(bytes.to_vec()).unwrap_or_else(|_| bytes.iter().map(|b| char::from(*b)).collect()))
}

/// The rows of a table. A line break inside quotes does not end a row, and empty lines are none.
fn records(text: &str) -> Vec<String> {
    let (mut out, mut row, mut quoted) = (Vec::new(), String::new(), false);
    for line in text.lines() {
        if !row.is_empty() {
            row.push(' ');
        }
        row += line;
        quoted ^= line.matches('"').count() % 2 == 1;
        if !quoted {
            out.push(std::mem::take(&mut row));
        }
    }
    out.push(row);
    out.retain(|row| !row.trim_matches([' ', '\t', ',', ';']).is_empty());
    out
}

/// Nobody says whether the head line counts, so both ways of counting are right if there is one.
fn rows(text: &str, wanted: u32) -> Found {
    let all = records(text);
    let (n, wanted) = (all.len(), wanted as usize);
    if n == wanted + 1 && has_head(&all) {
        return Found::Yes(format!("{wanted} rows and a head line"));
    }
    Found::of(n == wanted, if has_head(&all) { format!("{} rows and a head line", n - 1) } else { format!("{n} rows") })
}

/// A first line without any number above lines that have some is a head line.
fn has_head(rows: &[String]) -> bool {
    let has_number = |row: &String| row.split([',', ';', '\t']).any(|cell| cell.trim().trim_matches('"').starts_with(|c: char| c.is_ascii_digit() || c == '-'));
    rows.len() > 1 && !has_number(&rows[0]) && rows[1..].iter().take(20).all(has_number)
}

fn count_files(folder: &Path, like: &str, wanted: u32) -> Found {
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(e) => return Found::CannotTell(format!("the folder cannot be read: {e}")),
    };
    let fits = |name: &str| is_like(&name.to_lowercase(), &like.to_lowercase());
    let n = entries.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_file()) && fits(&e.file_name().to_string_lossy())).count();
    Found::of(n >= wanted as usize, format!("{n} files like {like}"))
}

/// `*` stands for any letters and `?` for one.
fn is_like(name: &str, like: &str) -> bool {
    let (name, like): (Vec<char>, Vec<char>) = (name.chars().collect(), like.chars().collect());
    // The last star, and the letter up to which it reaches so far.
    let (mut n, mut l, mut star) = (0, 0, None);
    while n < name.len() {
        match like.get(l) {
            Some('*') => {
                star = Some((l, n));
                l += 1;
            }
            Some(c) if *c == '?' || *c == name[n] => (n, l) = (n + 1, l + 1),
            _ => {
                let Some((at, reach)) = star else { return false };
                star = Some((at, reach + 1));
                (n, l) = (reach + 1, at + 1);
            }
        }
    }
    like[l..].iter().all(|c| *c == '*')
}

fn measure(file: &Path, want: &serde_json::Value) -> Found {
    let wants = match Want::read(want) {
        Ok(wants) if !wants.is_empty() => wants,
        _ => return Found::CannotTell("there is nothing to compare with".into()),
    };
    let part = match judge::measure(file, None) {
        Ok(part) => part,
        Err(why) => return Found::CannotTell(cut(&why, 200)),
    };
    let (checks, _) = judge::compare(&part, &wants);
    let wrong: Vec<&str> = checks.iter().filter(|c| !c.is_right).map(|c| c.text.as_str()).collect();
    if wrong.is_empty() {
        let all: Vec<&str> = checks.iter().map(|c| c.text.as_str()).collect();
        return if all.is_empty() { Found::CannotTell("nothing could be measured".into()) } else { Found::Yes(cut(&all.join("; "), 200)) };
    }
    Found::No(cut(&wrong.join("; "), 300))
}

/// Runs a command that changes nothing, without a window, and looks for a text in what it prints.
pub fn command(line: &str, says: &str) -> Found {
    let line = format!("[Console]::OutputEncoding=[Text.Encoding]::UTF8; {line}");
    let started = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &line])
        .creation_flags(NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let mut child = match started {
        Ok(child) => child,
        Err(e) => return Found::CannotTell(format!("the command did not start: {e}")),
    };
    let out = child.stdout.take();
    // Read on the side: a command that prints a lot would wait for ever for somebody to take it.
    let reader = std::thread::spawn(move || {
        let mut text = Vec::new();
        if let Some(out) = out {
            let _ = out.take(MOST).read_to_end(&mut text);
        }
        String::from_utf8_lossy(&text).into_owned()
    });
    let began = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if began.elapsed() < COMMAND => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Found::CannotTell(format!("the command was not done after {} s", COMMAND.as_secs()));
            }
        }
    }
    let text = reader.join().unwrap_or_default();
    let is_in = flat(&text).contains(&flat(says));
    let shown = cut(&flat(&text), 80);
    Found::of(is_in, if shown.is_empty() { "it printed nothing".into() } else { format!("it printed: {shown}") })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_compared_like_windows_does() {
        for (name, like) in [("a.pdf", "*.pdf"), ("a.pdf", "*"), ("a.pdf", "?.pdf"), ("a.b.pdf", "a*.pdf"), ("invoice 12.pdf", "invoice *.pdf"), ("aab", "*ab"), ("", "*")] {
            assert!(is_like(name, like), "{name} {like}");
        }
        for (name, like) in [("a.pdfx", "*.pdf"), ("ab.pdf", "?.pdf"), ("a", ""), ("", "?"), ("b.pdf", "a*")] {
            assert!(!is_like(name, like), "{name} {like}");
        }
    }

    #[test]
    fn rows_are_counted_like_a_person_counts() {
        let table = "Name,Amount\r\nMaya,12\r\n\"Tom\nJones\",13\r\n\r\n";
        assert!(rows(table, 2).is_yes() && rows(table, 3).is_yes());
        assert_eq!(rows(table, 4), Found::No("2 rows and a head line".into()));
        assert!(rows("a,1\nb,2", 2).is_yes());
        assert!(!rows("a,1\nb,2", 1).is_yes(), "the first line is no head line, so it counts");
        assert!(rows("", 0).is_yes());
        assert_eq!(rows("one\ntwo\nthree", 2), Found::No("3 rows".into()), "without numbers nobody knows whether there is a head line");
    }

    #[test]
    fn text_is_read_in_every_usual_form() {
        let utf16: Vec<u8> = [0xff, 0xfe].into_iter().chain("Zoë 5".encode_utf16().flat_map(u16::to_le_bytes)).collect();
        assert_eq!(text_of(&utf16).as_deref(), Some("Zoë 5"));
        assert_eq!(text_of(b"\xef\xbb\xbfhi").as_deref(), Some("hi"));
        assert_eq!(text_of(b"Zo\xeb").as_deref(), Some("Zoë"));
        assert_eq!(text_of(b"PK\x03\x04rest"), None);
        assert_eq!(text_of(b"a\0b"), None);
    }
}
