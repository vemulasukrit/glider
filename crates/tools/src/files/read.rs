//! Reads files as text, a part at a time, so that a long file does not cost a fortune.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::time::Duration;

use super::filter::{self, Reader};
use super::names::{ending, kind_name};
use super::protect::Use;
use super::{Files, PLACES, office, text};
use crate::Answer;
use crate::ask::Ask;
use crate::win::{size, trouble};

/// Letters in one answer, about 3,000 tokens.
const ROOM: usize = 12_000;
/// Longer lines are cut. They are never meant for people.
const LONGEST_LINE: usize = 2_000;
/// The most that is read of a plain text file.
const MOST: u64 = if cfg!(test) { 1 << 20 } else { 16 << 20 };
const TIME: Duration = Duration::from_secs(30);

/// Which lines are wanted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lines {
    /// From the first to the last, counted from 1.
    Range(usize, usize),
    /// So many from the end.
    Last(usize),
}

impl Files {
    pub(super) fn read(&self, ask: &Ask) -> Answer {
        let paths = self.many(&ask.list(PLACES))?;
        let wanted = lines_asked(ask)?;
        if paths.is_empty() {
            return Err("Say which file to read, like {\"do\":\"read\",\"paths\":[\"Downloads/letter.docx\"]}".into());
        }
        let room = (ROOM / paths.len()).max(1_500);
        let most = ROOM / 1_500;
        let mut out: Vec<String> = Vec::new();
        for path in paths.iter().take(most) {
            let answer = self.read_one(path, wanted, room);
            // One bad file out of many should not hide the others.
            match answer {
                Err(why) if paths.len() == 1 => return Err(why),
                Ok(text) | Err(text) => out.push(text),
            }
        }
        if paths.len() > most {
            out.push(format!("{} more files were not read. Ask for them in a second call.\n", paths.len() - most));
        }
        Ok(out.join("\n"))
    }

    fn read_one(&self, path: &Path, wanted: Lines, room: usize) -> Answer {
        let name = self.places.short(path);
        self.guard.may_see(path, Use::Open).map_err(|why| format!("{name}: {why}"))?;
        if path.is_dir() {
            return Err(format!("{name} is a folder. Use do=list to see what is in it."));
        }
        let from_end = matches!(wanted, Lines::Last(_));
        let (text, is_part) = part(path, from_end, TIME).map_err(|why| format!("{name}: {why}"))?;
        Ok(show(&name, &text, is_part, wanted, room))
    }
}

/// The whole text of a file, for looking for words in it.
pub fn whole(path: &Path, time: Duration) -> Result<String, String> {
    part(path, false, time).map(|(text, _)| text)
}

/// Quick check by name and size, so that a search does not open films and programs.
pub fn may_hold_words(path: &Path, size: u64) -> bool {
    match ending(path).as_str() {
        "pdf" | "docx" | "docm" | "dotx" | "xlsx" | "xlsm" | "xltx" | "pptx" | "pptm" | "ppsx" | "odt" | "ods" | "odp" | "rtf" | "doc" | "xls" | "ppt" => size < 100 << 20,
        _ => match kind_name(path) {
            Some("image" | "video" | "audio" | "archive" | "program") => false,
            Some(_) => size < MOST,
            None => size < 2 << 20,
        },
    }
}

/// The text, and true if the file is so long that only a part of it was read.
fn part(path: &Path, from_end: bool, time: Duration) -> Result<(String, bool), String> {
    let ending = ending(path);
    let most = office::MOST;
    let measured = |text: String| {
        let is_part = text.len() >= most;
        (text, is_part)
    };
    match ending.as_str() {
        "pdf" => {
            let text = filter::text(path, Reader::Pdf, most, time)?;
            // Page marks are always there, so look for anything else.
            if text.lines().all(|l| l.is_empty() || l.starts_with("[page ")) {
                return Err("This PDF holds only pictures of its pages, no text. Open it and look at it on the screen.".into());
            }
            Ok(measured(text))
        }
        "rtf" => filter::text(path, Reader::Rtf, most, time).map(measured),
        "doc" | "dot" | "xls" | "ppt" | "pps" => filter::text(path, Reader::OldOffice, most, time).map(measured),
        "docx" | "docm" | "dotx" | "xlsx" | "xlsm" | "xltx" | "pptx" | "pptm" | "ppsx" | "odt" | "ods" | "odp" => office::text(path, &ending),
        _ => plain(path, from_end),
    }
}

fn plain(path: &Path, from_end: bool) -> Result<(String, bool), String> {
    let read = || -> std::io::Result<(Vec<u8>, u64)> {
        let mut file = File::open(path)?;
        let length = file.metadata()?.len();
        let mut bytes = Vec::new();
        if from_end && length > MOST {
            // The mark at the start of some files says how their letters are stored.
            file.by_ref().take(2).read_to_end(&mut bytes)?;
            if !matches!(bytes[..], [0xFF, 0xFE] | [0xFE, 0xFF]) {
                bytes.clear();
            }
            // An even place, so that letters of two bytes are not torn apart.
            file.seek(SeekFrom::Start((length - MOST) & !1))?;
        }
        // One more, because the even place may be one byte further from the end.
        file.take(MOST + 1).read_to_end(&mut bytes)?;
        Ok((bytes, length))
    };
    let (bytes, length) = read().map_err(|e| trouble(&e))?;
    let what = match kind_name(path) {
        Some("image") => "It is a picture. Open it and look at it on the screen.",
        Some("video") => "It is a video, so there is no text to read.",
        Some("audio") => "It is a sound file, so there is no text to read.",
        Some("archive") => "It is a packed archive. Unpack it first.",
        Some("program") => "It is a program, not a text.",
        _ => "It is not a text file.",
    };
    let is_part = length > MOST;
    let bytes = if is_part { text::without_half_letters(&bytes) } else { &bytes };
    let text = text::decode(bytes).ok_or_else(|| format!("{what} Size: {}.", size(length)))?;
    Ok((text, is_part))
}

fn show(name: &str, text: &str, is_part: bool, wanted: Lines, room: usize) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let total = lines.len();
    if text.trim().is_empty() {
        return format!("{name} is empty.\n");
    }
    let cost = |line: &str| line.len().min(LONGEST_LINE) + 1;
    let (first, last) = match wanted {
        Lines::Range(first, _) if first > total => return format!("{name} has only {total} lines.\n"),
        Lines::Range(first, last) => {
            let last = last.min(total);
            let mut left = room;
            let fitting = lines[first - 1..last].iter().take_while(|line| {
                let fits = cost(line) <= left;
                left = left.saturating_sub(cost(line));
                fits
            });
            (first, (first + fitting.count()).saturating_sub(1).max(first))
        }
        Lines::Last(count) => {
            let mut left = room;
            let fitting = lines.iter().rev().take(count.max(1)).take_while(|line| {
                let fits = cost(line) <= left;
                left = left.saturating_sub(cost(line));
                fits
            });
            (total + 1 - fitting.count().max(1), total)
        }
    };
    let more = if is_part { "+" } else { "" };
    let mut out = match (first, last) {
        (1, last) if last == total && !is_part => format!("{name}, {total} {}:\n", if total == 1 { "line" } else { "lines" }),
        // The real numbers are unknown when only the end of a huge file was read.
        _ if is_part && matches!(wanted, Lines::Last(_)) => format!("{name}, the last {} lines:\n", last + 1 - first),
        _ => format!("{name}, lines {first}-{last} of {total}{more}:\n"),
    };
    for line in &lines[first - 1..last] {
        out.push_str(&short_line(line));
        out.push('\n');
    }
    let wanted_last = match wanted {
        Lines::Range(_, last) => last.min(total),
        Lines::Last(_) => total,
    };
    if last < wanted_last || last < total && wanted == ALL {
        out.push_str(&format!("[It goes on. Read more with lines=\"{}-{}\".]\n", last + 1, (last * 2 + 1 - first).min(total)));
    }
    out
}

const ALL: Lines = Lines::Range(1, usize::MAX);

fn short_line(line: &str) -> String {
    let line = line.trim_end();
    if line.len() <= LONGEST_LINE {
        return line.to_string();
    }
    let end = (0..=LONGEST_LINE).rev().find(|&at| line.is_char_boundary(at)).unwrap_or(0);
    format!("{} …[{} more letters in this line]", &line[..end], line[end..].chars().count())
}

fn lines_asked(ask: &Ask) -> Result<Lines, String> {
    let whole = |names: &[&str]| ask.number(names).map(|n| n.max(0.0) as usize);
    if let Some(words) = ask.word(&["lines", "line", "range", "linerange"]) {
        return lines_meant(&words).ok_or_else(|| format!("\"{words}\" is not a range of lines. Write it like 1-200, or -50 for the last 50."));
    }
    let first = whole(&["start", "startline", "offset", "fromline", "firstline"]).unwrap_or(1).max(1);
    let last = whole(&["end", "endline", "toline", "lastline"]).or(whole(&["limit", "count", "maxlines"]).map(|n| first.saturating_add(n).saturating_sub(1)));
    Ok(Lines::Range(first, last.unwrap_or(usize::MAX).max(first)))
}

/// Reads "1-200", "200-", "-50", "last 50", "50" and "[1, 200]".
fn lines_meant(words: &str) -> Option<Lines> {
    let words = words.trim().trim_matches(['[', ']']).to_lowercase();
    if let Some(count) = words.strip_prefix("last ").or_else(|| words.strip_prefix('-')) {
        return count.trim().parse().ok().filter(|n| *n > 0).map(Lines::Last);
    }
    if let Some(count) = words.strip_prefix("first ") {
        return count.trim().parse().ok().filter(|n| *n > 0).map(|n| Lines::Range(1, n));
    }
    let split = ["-", "–", ":", "..", ",", " to ", "\n", " "].iter().find_map(|mark| words.split_once(mark));
    let Some((first, last)) = split else {
        return words.parse().ok().filter(|n| *n > 0).map(|n| Lines::Range(1, n));
    };
    // Editors write L10-L20.
    let first = first.trim().trim_start_matches('l').parse::<usize>().ok()?.max(1);
    let last = match last.trim().trim_start_matches('l') {
        "" | "end" => usize::MAX,
        last => last.parse().ok()?,
    };
    (last >= first).then_some(Lines::Range(first, last))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_are_understood() {
        for (words, wanted) in [
            ("1-200", Some(Lines::Range(1, 200))),
            ("10:20", Some(Lines::Range(10, 20))),
            ("10..20", Some(Lines::Range(10, 20))),
            ("[10, 20]", Some(Lines::Range(10, 20))),
            ("10 to 20", Some(Lines::Range(10, 20))),
            ("L10-L20", Some(Lines::Range(10, 20))),
            ("50-", Some(Lines::Range(50, usize::MAX))),
            ("0-5", Some(Lines::Range(1, 5))),
            ("-50", Some(Lines::Last(50))),
            ("last 50", Some(Lines::Last(50))),
            ("100", Some(Lines::Range(1, 100))),
            ("20-10", None),
            ("some", None),
        ] {
            assert_eq!(lines_meant(words), wanted, "{words}");
        }
    }

    #[test]
    fn long_texts_come_in_parts() {
        let text: String = (1..=1000).map(|n| format!("line {n}\n")).collect();
        let shown = show("a.txt", &text, false, ALL, 1000);
        assert!(shown.starts_with("a.txt, lines 1-"), "{shown}");
        let next = shown.lines().last().unwrap();
        assert!(next.starts_with("[It goes on. Read more with lines=\"1"), "{next}");
        // Every line appears exactly once when the hints are followed.
        let mut from = 1;
        let mut seen = Vec::new();
        while from <= 1000 {
            let part = show("a.txt", &text, false, Lines::Range(from, usize::MAX), 1000);
            let lines: Vec<String> = part.lines().filter(|l| l.starts_with("line ")).map(str::to_string).collect();
            from += lines.len();
            seen.extend(lines);
        }
        assert_eq!(seen.join("\n") + "\n", text);
    }

    #[test]
    fn the_end_can_be_read() {
        let text = "one\ntwo\nthree\n";
        assert_eq!(show("a", text, false, Lines::Last(2), 1000), "a, lines 2-3 of 3:\ntwo\nthree\n");
        assert_eq!(show("a", text, true, Lines::Last(1), 1000), "a, the last 1 lines:\nthree\n");
        assert_eq!(show("a", text, false, ALL, 1000), "a, 3 lines:\none\ntwo\nthree\n");
        assert_eq!(show("a", text, false, Lines::Range(2, 2), 1000), "a, lines 2-2 of 3:\ntwo\n");
        assert_eq!(show("a", text, false, Lines::Range(9, 12), 1000), "a has only 3 lines.\n");
        assert_eq!(show("a", " \n", false, ALL, 1000), "a is empty.\n");
    }

    #[test]
    fn both_ends_of_a_huge_file_can_be_read() {
        let temp = crate::testing::Folder::new();
        let long = format!("erste Zeile\n{}\nletzte Zeile ₹", "é".repeat(MOST as usize));
        let marked: Vec<u8> = [0xFEFF].into_iter().chain(long.encode_utf16()).flat_map(u16::to_be_bytes).collect();
        for file in [temp.file("a.txt", &long), temp.file("b.txt", marked)] {
            let (start, is_part) = plain(&file, false).unwrap();
            assert!(is_part && start.starts_with("erste Zeile\né") && start.ends_with('é'), "{file:?}");
            let (end, is_part) = plain(&file, true).unwrap();
            assert!(is_part && end.starts_with('é') && end.ends_with("é\nletzte Zeile ₹"), "{file:?}");
        }
    }

    #[test]
    fn endless_lines_are_cut() {
        let text = "é".repeat(5000);
        let shown = show("a", &text, false, ALL, 3000);
        assert!(shown.contains("…[4000 more letters in this line]"), "{}", &shown[shown.len() - 80..]);
    }
}
