//! What a command printed, made short and clean enough for a model.

use std::collections::VecDeque;

use windows::Win32::Globalization::CP_OEMCP;

use crate::win::from_code_page;

/// How much of a long output is worth reading: a bit of its start, more of its end,
/// where the results and the errors are.
const FIRST: usize = 4_000;
const LAST: usize = 6_000;

/// Collects the output. It keeps only both ends, so a program that prints for minutes
/// takes no more memory than one that prints a page.
#[derive(Default)]
pub struct Output {
    start: Vec<u8>,
    end: VecDeque<u8>,
    left_out: usize,
}

impl Output {
    /// A letter may take several bytes, and colours and blanks fall away later.
    const ROOM: usize = 64 * 1024;

    pub fn add(&mut self, bytes: &[u8]) {
        let (first, rest) = bytes.split_at(bytes.len().min(Output::ROOM - self.start.len()));
        self.start.extend_from_slice(first);
        self.end.extend(rest);
        let too_many = self.end.len().saturating_sub(Output::ROOM);
        self.end.drain(..too_many);
        self.left_out += too_many;
    }

    pub fn text(&self) -> String {
        let end: Vec<u8> = self.end.iter().copied().collect();
        if self.left_out == 0 {
            return shortened(&clean(&letters(&[&self.start[..], &end].concat())));
        }
        // The cut may go through the middle of a line, which would read like a whole one.
        let first = self.start.iter().rposition(|b| *b == b'\n').map_or(&self.start[..], |at| &self.start[..at]);
        let last = end.iter().position(|b| *b == b'\n').map_or(&end[..], |at| &end[at + 1..]);
        let gap = format!("… {} left out …", crate::win::size((self.left_out + self.start.len() - first.len() + end.len() - last.len()) as u64));
        shortened(&format!("{}\n{gap}\n{}", clean(&letters(first)), clean(&letters(last))))
    }
}

/// Most programs print UTF-8 here, because we ask for it. Old ones ignore that and use
/// the alphabet of the command prompt.
fn letters(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_string(),
        Err(_) => {
            let line = |line: &[u8]| std::str::from_utf8(line).map_or_else(|_| from_code_page(line, CP_OEMCP), str::to_string);
            bytes.split_inclusive(|b| *b == b'\n').map(line).collect()
        }
    }
}

/// Takes out what only makes sense on a screen: colours, spinners, blanks at the end of
/// lines, and the two lines of small print under every PowerShell error.
fn clean(text: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    for line in without_colours(text).split('\n') {
        // A progress bar writes over its own line again and again. The last one counts.
        let line = line.trim_end_matches('\r').rsplit('\r').find(|part| !part.trim().is_empty()).unwrap_or_default();
        let line = plain_letters(line);
        let is_small_print = line.starts_with("    + CategoryInfo ") || line.starts_with("    + FullyQualifiedErrorId ");
        let is_second_blank = line.is_empty() && out.last().is_none_or(|last| last.is_empty());
        if !is_small_print && !is_second_blank {
            out.push(line);
        }
    }
    out.join("\n").trim_end().to_string()
}

fn plain_letters(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    for c in line.chars() {
        match c {
            // Backspace, the way spinners turn.
            '\u{8}' => {
                out.pop();
            }
            '\t' => out.push(c),
            c if c.is_control() || c == '\u{FEFF}' => {}
            c => out.push(c),
        }
    }
    out.truncate(out.trim_end().len());
    out
}

/// Removes the codes that change colours, move the cursor or set the window title.
fn without_colours(text: &str) -> String {
    const ESCAPE: char = '\u{1B}';
    let mut out = String::with_capacity(text.len());
    let mut rest = text.chars().peekable();
    while let Some(c) = rest.next() {
        if c != ESCAPE {
            out.push(c);
            continue;
        }
        match rest.next() {
            // ESC [ numbers letter
            Some('[') => while rest.next().is_some_and(|c| !('@'..='~').contains(&c)) {},
            // ESC ] text, up to a bell or ESC \
            Some(']') => {
                while let Some(c) = rest.next() {
                    if c == '\u{7}' || c == ESCAPE && rest.next_if_eq(&'\\').is_some() {
                        break;
                    }
                }
            }
            // ESC ( and one more letter chooses an alphabet.
            Some('(' | ')') => {
                rest.next();
            }
            _ => {}
        }
    }
    out
}

/// Cuts out the middle of a long text, at the end of a line if one is near.
fn shortened(text: &str) -> String {
    let length = text.chars().count();
    if length <= FIRST + LAST {
        return text.to_string();
    }
    let place = |n: usize| text.char_indices().nth(n).map_or(text.len(), |(at, _)| at);
    let (mut first, mut last) = (&text[..place(FIRST)], &text[place(length - LAST)..]);
    if let Some(at) = first.rfind('\n').filter(|at| *at > first.len() / 2) {
        first = &first[..at];
    }
    if let Some(at) = last.find('\n').filter(|at| *at < last.len() / 2) {
        last = &last[at + 1..];
    }
    let lines = text[first.len()..text.len() - last.len()].trim_matches('\n').lines().count();
    format!("{first}\n… {lines} {} left out …\n{last}", if lines == 1 { "long line" } else { "lines" })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(bytes: &[u8]) -> String {
        let mut output = Output::default();
        output.add(bytes);
        output.text()
    }

    #[test]
    fn only_words_are_left() {
        assert_eq!(shown("a  \r\n\r\n\r\n\r\nb\r\n\r\n".as_bytes()), "a\n\nb");
        assert_eq!(shown(b"\x1B[31mred\x1B[0m \x1B]0;title\x07x \x1B]8;;http://a\x1B\\link\x1B(B"), "red x link");
        assert_eq!(shown(b"10%\r50%\r100%\r\ndone"), "100%\ndone");
        assert_eq!(shown(b"wait |\x08/\x08-\x08ok"), "wait ok");
        assert_eq!(shown("₹ तेज़ 🙂\0".as_bytes()), "₹ तेज़ 🙂");
        assert_eq!(shown(b"Get-Foo : no such thing\r\n+ Get-Foo\r\n    + CategoryInfo          : x\r\n    + FullyQualifiedErrorId : y\r\n \r\nnext"), "Get-Foo : no such thing\n+ Get-Foo\n\nnext");
        assert_eq!(shown(b""), "");
    }

    #[test]
    fn old_programs_are_read_with_the_old_alphabet() {
        // 0x82 is é in both alphabets of the command prompt in the western world.
        let text = shown(b"caf\x82\r\n\xE2\x82\xB9");
        assert!(text.starts_with("caf") && text.ends_with("\n₹") && !text.contains('\u{FFFD}'), "{text}");
    }

    #[test]
    fn long_output_keeps_both_ends() {
        let lines: String = (1..=5_000).map(|n| format!("line {n}\r\n")).collect();
        let text = shown(lines.as_bytes());
        assert!(text.starts_with("line 1\nline 2\n") && text.ends_with("line 4999\nline 5000"), "{text}");
        assert!(text.contains(" lines left out …\nline "), "{text}");
        assert!(text.chars().count() < FIRST + LAST + 60);
        let one = shown("x".repeat(50_000).as_bytes());
        assert!(one.contains("… 1 long line left out …") && one.chars().count() < FIRST + LAST + 60);
    }

    #[test]
    fn endless_output_takes_little_memory() {
        let mut output = Output::default();
        for n in 0..200_000 {
            output.add(format!("row {n}\n").as_bytes());
        }
        assert!(output.start.len() + output.end.len() <= 2 * Output::ROOM);
        let text = output.text();
        assert!(text.starts_with("row 0\n") && text.ends_with("row 199999"));
        assert!(text.contains("left out …"), "{text}");
    }
}
