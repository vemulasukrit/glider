//! Some open models write their thoughts into the answer itself, between `<think>` and
//! `</think>`. This sorts the two apart while the words are still arriving.

const OPEN: &str = "<think>";
const CLOSE: &str = "</think>";

/// A piece of the answer.
#[derive(Debug, PartialEq)]
pub enum Piece {
    Words(String),
    Thought(String),
}

#[derive(Debug, Default)]
pub struct Splitter {
    place: Place,
    /// Letters that could be the beginning of a tag.
    held: String,
}

#[derive(Debug, Default, PartialEq)]
enum Place {
    /// Nothing but spaces has come yet. Thoughts only ever stand at the very beginning, so
    /// a `<think>` later on is something the model is talking about.
    #[default]
    Start,
    Thought,
    /// The thoughts are over, and the spaces after them are left out.
    AfterThought,
    Words,
}

impl Splitter {
    pub fn feed(&mut self, text: &str) -> Vec<Piece> {
        self.held.push_str(text);
        let mut out = Vec::new();
        loop {
            match self.place {
                Place::Start => {
                    let begun = self.held.trim_start();
                    if let Some(rest) = begun.strip_prefix(OPEN) {
                        self.held = rest.to_owned();
                        self.place = Place::Thought;
                    } else if OPEN.starts_with(begun) {
                        return out;
                    } else {
                        self.place = Place::Words;
                    }
                }
                Place::Thought => {
                    if let Some(end) = self.held.find(CLOSE) {
                        let rest = self.held.split_off(end + CLOSE.len());
                        self.held.truncate(end);
                        self.give(&mut out, Piece::Thought);
                        self.held = rest;
                        self.place = Place::AfterThought;
                    } else {
                        let keep = self.held.len() - half_tag(&self.held);
                        let rest = self.held.split_off(keep);
                        self.give(&mut out, Piece::Thought);
                        self.held = rest;
                        return out;
                    }
                }
                Place::AfterThought => {
                    self.held = self.held.trim_start().to_owned();
                    if self.held.is_empty() {
                        return out;
                    }
                    self.place = Place::Words;
                }
                Place::Words => {
                    self.give(&mut out, Piece::Words);
                    return out;
                }
            }
        }
    }

    /// The answer is over: whatever looked like half a tag was none.
    pub fn finish(&mut self) -> Vec<Piece> {
        let mut out = Vec::new();
        let kind = if self.place == Place::Thought { Piece::Thought } else { Piece::Words };
        if !self.held.trim().is_empty() {
            self.give(&mut out, kind);
        }
        self.held.clear();
        out
    }

    fn give(&mut self, out: &mut Vec<Piece>, kind: fn(String) -> Piece) {
        let text = std::mem::take(&mut self.held);
        if !text.is_empty() {
            out.push(kind(text));
        }
    }
}

/// How many letters at the end could be the beginning of `</think>`.
fn half_tag(text: &str) -> usize {
    (1..CLOSE.len()).rev().find(|n| text.ends_with(&CLOSE[..*n])).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Feeds the text in pieces of `size` letters and joins what comes out.
    fn split(text: &str, size: usize) -> (String, String) {
        let mut splitter = Splitter::default();
        let letters: Vec<char> = text.chars().collect();
        let mut pieces: Vec<Piece> =
            letters.chunks(size).flat_map(|c| splitter.feed(&c.iter().collect::<String>())).collect();
        pieces.extend(splitter.finish());
        let (mut words, mut thoughts) = (String::new(), String::new());
        for piece in pieces {
            match piece {
                Piece::Words(w) => words.push_str(&w),
                Piece::Thought(t) => thoughts.push_str(&t),
            }
        }
        (words, thoughts)
    }

    #[test]
    fn thoughts_are_told_apart_however_the_text_was_cut() {
        for (text, words, thoughts) in [
            ("Hello there", "Hello there", ""),
            ("\n<think>\nHm < 3</think>\n\nHello", "Hello", "\nHm < 3"),
            ("Use <think> like this</think>", "Use <think> like this</think>", ""),
            ("<think>never ends</thi", "", "never ends</thi"),
            ("<thin air", "<thin air", ""),
            ("<think></think>Ünïcode", "Ünïcode", ""),
        ] {
            for size in 1..=text.chars().count() {
                assert_eq!(split(text, size), (words.into(), thoughts.into()), "{text:?} in pieces of {size}");
            }
        }
    }
}
