//! A drawing that is still being written. A line drawing is handed on element by element, so
//! the pen starts to move while the model still thinks about the rest. A painting must be
//! whole, because its light and its haze lie over everything.

use glider_core::DrawWith;

use crate::lines::{Broken, Line, Part, Read};

/// These draw nothing by themselves. Everything after them may need them.
const SHARED: [&str; 11] =
    ["defs", "style", "title", "desc", "linearGradient", "radialGradient", "filter", "clipPath", "mask", "pattern", "metadata"];

pub struct Sketch {
    at: Option<Part>,
    with: DrawWith,
    svg: String,
    /// Up to here the tags were looked at.
    read: usize,
    depth: usize,
    /// Where the inside of the picture begins.
    inside: Option<usize>,
    /// Where the element that is being read begins.
    element: usize,
    shared: String,
    /// The whole picture is there.
    whole: bool,
    handed_on: bool,
}

impl Sketch {
    pub fn new(at: Option<Part>, with: DrawWith) -> Sketch {
        Sketch { at, with, svg: String::new(), read: 0, depth: 0, inside: None, element: 0, shared: String::new(), whole: false, handed_on: false }
    }

    /// After the last tag only the end mark can follow.
    pub fn is_whole(&self) -> bool {
        self.whole
    }

    pub fn add(&mut self, piece: &str) {
        if !self.whole {
            self.svg.push_str(piece);
        }
    }

    /// Whatever comes after the end of the picture belongs to the next line.
    pub fn give_back(&mut self) -> Option<String> {
        // The end mark may arrive as ">" and ">". It must not become part of the picture.
        let tail = self.svg.rfind('\n').map_or(self.svg.len(), |n| n + 1);
        let last = self.svg[tail..].trim();
        (!last.is_empty() && last.chars().all(|c| c == '>')).then(|| self.svg.split_off(tail))
    }

    /// The elements that were finished since the last time.
    pub fn ready(&mut self) -> Option<Line> {
        let mut new = String::new();
        while let Some(element) = self.next_element() {
            let name = element[1..].split(|c: char| c.is_whitespace() || matches!(c, '>' | '/')).next().unwrap_or_default();
            if SHARED.contains(&name) { self.shared.push_str(&element) } else { new.push_str(&element) }
        }
        if new.is_empty() || self.with == DrawWith::Brush {
            return None;
        }
        self.handed_on = true;
        let head = &self.svg[..self.inside?];
        Some(self.line(format!("{head}{}{new}</svg>", self.shared)))
    }

    pub fn finish(mut self) -> Vec<Read> {
        let last = self.ready();
        if self.with != DrawWith::Brush && (self.handed_on || last.is_some()) {
            return last.map(Ok).into_iter().collect();
        }
        let from = self.svg.find("<svg");
        let to = self.svg.rfind("</svg>");
        match from.zip(to).and_then(|(from, to)| self.svg.get(from..to + "</svg>".len())) {
            Some(svg) => vec![Ok(self.line(svg.to_string()))],
            None => vec![Err(Broken { line: "draw".into(), why: "the picture must be one whole <svg viewBox=\"0 0 600 400\">...</svg>".into() })],
        }
    }

    fn line(&self, svg: String) -> Line {
        Line::Draw { svg, at: self.at, with: self.with }
    }

    /// Reads on, tag by tag, until one more element right below the root is complete.
    fn next_element(&mut self) -> Option<String> {
        loop {
            let start = self.read + self.svg[self.read..].find('<')?;
            let end = tag_end(&self.svg[start..])? + start;
            let tag = &self.svg[start..end];
            self.read = end;
            if tag.starts_with("<!") || tag.starts_with("<?") {
                continue;
            }
            if self.inside.is_none() {
                if tag.starts_with("<svg") {
                    (self.inside, self.depth) = (Some(end), 1);
                }
                continue;
            }
            let (closes, alone) = (tag.starts_with("</"), tag.ends_with("/>"));
            if closes {
                self.depth = self.depth.saturating_sub(1);
                if self.depth == 0 {
                    self.whole = true;
                    return None;
                }
            } else {
                if self.depth == 1 {
                    self.element = start;
                }
                if !alone {
                    self.depth += 1;
                }
            }
            if self.depth == 1 && (closes || alone) {
                return Some(self.svg[self.element..end].to_string());
            }
        }
    }
}

/// Where a tag ends. None if it is not all there yet.
fn tag_end(tag: &str) -> Option<usize> {
    if tag.starts_with("<!--") {
        return tag.find("-->").map(|n| n + 3);
    }
    let mut quote = None;
    for (at, c) in tag.char_indices() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (None, '"' | '\'') => quote = Some(c),
            (None, '>') => return Some(at + 1),
            _ => {}
        }
    }
    None
}
