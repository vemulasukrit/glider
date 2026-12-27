//! Keeps what a program prints: all of it in a file, the beginning and the end for the
//! model, and each new line for whoever watches.

use std::fs::File;
use std::io::Write;
use std::path::Path;

/// Lines that are kept from the beginning and from the end.
const FIRST: usize = 40;
const LAST: usize = 400;
/// One line longer than this is data, not words.
const WIDEST: usize = 400;

/// Printed by our own scripts when they need an answer from Glider.
const ASKED: &str = "glider:";

/// What programs say about themselves on every start.
const NOISE: &[&str] = &["TBBmalloc: skip", "Blender 4.", "Blender 5.", "Blender quit", "Timer '", "Read prefs:", "Color management:", "[FreeCAD Console mode", "FreeCAD 1.", "FreeCAD 0."];

#[derive(Default)]
pub struct Output {
    file: Option<File>,
    /// The line that is not finished yet.
    open: Vec<u8>,
    first: Vec<String>,
    last: std::collections::VecDeque<String>,
    left_out: usize,
    /// Questions of our own scripts that nobody has answered yet, like "started process 42".
    pub asked: Vec<String>,
}

impl Output {
    pub fn into_file(path: &Path) -> Output {
        Output { file: File::create(path).ok(), ..Output::default() }
    }

    pub fn add(&mut self, bytes: &[u8], news: &mut dyn FnMut(&str)) {
        if let Some(file) = &mut self.file {
            // The copy for later is a help, not a reason to fail.
            let _ = file.write_all(bytes);
        }
        for byte in bytes {
            if *byte == b'\n' {
                self.finish(news);
                continue;
            }
            // Progress is written over itself after a return, so each state is a line for
            // the one who watches, but only the last one is kept. A return right before a
            // new line is just how Windows ends a line, so it has to wait for what follows.
            if self.open.last() == Some(&b'\r') {
                if *byte == b'\r' {
                    continue;
                }
                if let Some(line) = clean(&self.open) {
                    news(&line);
                }
                self.open.clear();
            }
            if self.open.len() < WIDEST * 4 || *byte == b'\r' {
                self.open.push(*byte);
            }
        }
    }

    pub fn finish(&mut self, news: &mut dyn FnMut(&str)) {
        let line = clean(&std::mem::take(&mut self.open));
        let Some(line) = line else { return };
        if let Some(question) = line.strip_prefix(ASKED) {
            self.asked.push(question.trim().into());
            return;
        }
        news(&line);
        if self.first.len() < FIRST {
            self.first.push(line);
            return;
        }
        self.last.push_back(line);
        if self.last.len() > LAST {
            self.last.pop_front();
            self.left_out += 1;
        }
    }

    pub fn lines(&self) -> Vec<&str> {
        self.first.iter().chain(&self.last).map(String::as_str).collect()
    }

    /// The output in at most about `most` letters. The end says more than the beginning.
    pub fn short(&self, most: usize) -> String {
        let lines = self.lines();
        let whole: usize = lines.iter().map(|l| l.len() + 1).sum();
        if whole <= most && self.left_out == 0 {
            return lines.join("\n");
        }
        let mut start = Vec::new();
        let mut end = std::collections::VecDeque::new();
        let mut room = most;
        for line in lines.iter().take(6).take_while(|l| l.len() < most / 6) {
            room = room.saturating_sub(line.len() + 1);
            start.push(*line);
        }
        for line in lines[start.len()..].iter().rev() {
            if line.len() + 1 > room {
                break;
            }
            room -= line.len() + 1;
            end.push_front(*line);
        }
        let missing = lines.len() + self.left_out - start.len() - end.len();
        start.into_iter().map(str::to_string).chain([format!("… {missing} lines left out …")]).chain(end.into_iter().map(str::to_string)).collect::<Vec<_>>().join("\n")
    }
}

/// A line without control letters, or nothing if it says nothing.
fn clean(bytes: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(bytes);
    let line: String = text.trim_end().chars().filter(|c| !c.is_control() || *c == '\t').take(WIDEST).collect();
    (!line.is_empty() && !NOISE.iter().any(|n| line.starts_with(n))).then_some(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fed(text: &str) -> (Output, Vec<String>) {
        let mut out = Output::default();
        let mut news = Vec::new();
        let mut hear = |line: &str| news.push(line.to_string());
        // Byte by byte, as a slow program might send it.
        text.as_bytes().iter().for_each(|b| out.add(&[*b], &mut hear));
        out.finish(&mut hear);
        (out, news)
    }

    #[test]
    fn progress_is_told_but_only_its_end_is_kept() {
        let (out, news) = fed("start ₹\r\nframe 1\rframe 2\rframe 3\r\nTBBmalloc: skip this\r\n\r\nglider:started process 42\r\nend");
        assert_eq!(out.lines(), ["start ₹", "frame 3", "end"]);
        assert_eq!(news, ["start ₹", "frame 1", "frame 2", "frame 3", "end"]);
        assert_eq!(out.asked, ["started process 42"]);
    }

    #[test]
    fn long_output_keeps_its_start_and_its_end() {
        let text: String = (0..5000).map(|i| format!("line {i}\n")).collect();
        let (out, news) = fed(&text);
        let short = out.short(1000);
        assert!(short.len() < 1100 && short.starts_with("line 0\n") && short.ends_with("line 4999") && short.contains("lines left out"), "{short}");
        assert_eq!(news.len(), 5000);
    }
}
