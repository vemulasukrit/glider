//! The brain of a text box: the words, the caret, the selection and undo.
//! It knows nothing about drawing. Emoji, accents and Indian scripts move and
//! delete as whole letters, the way a person sees them.

use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Debug, Default, PartialEq)]
struct Past {
    text: String,
    caret: usize,
}

#[derive(Clone, Debug, Default)]
pub struct Edit {
    text: String,
    caret: usize,
    anchor: usize,
    undo: Vec<Past>,
    redo: Vec<Past>,
    /// Letters typed in a row are undone together.
    typing: bool,
    /// The part a language keyboard is still working on.
    composing: Option<(usize, usize)>,
    /// Where the caret wants to be when moving up and down past short lines.
    pub(crate) goal: Option<f32>,
}

/// How far a movement goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Letter,
    Word,
    /// To the end of the line.
    Line,
    /// To the end of the text.
    All,
}

impl Edit {
    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn caret(&self) -> usize {
        self.caret
    }
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }
    pub fn composing(&self) -> Option<(usize, usize)> {
        self.composing
    }
    /// Start and end of the selection, in order.
    pub fn range(&self) -> (usize, usize) {
        (self.caret.min(self.anchor), self.caret.max(self.anchor))
    }
    pub fn selected(&self) -> &str {
        let (a, b) = self.range();
        &self.text[a..b]
    }

    /// Replaces everything, for example when a chat is opened. Forgets undo.
    pub fn set(&mut self, text: &str) {
        *self = Edit { text: text.to_owned(), caret: text.len(), anchor: text.len(), ..Edit::default() };
    }

    /// Empties the box and returns what was in it.
    pub fn take(&mut self) -> String {
        std::mem::take(self).text
    }

    fn remember(&mut self, typing: bool) {
        if !(typing && self.typing) {
            self.undo.push(Past { text: self.text.clone(), caret: self.caret });
            if self.undo.len() > 200 {
                self.undo.remove(0);
            }
        }
        self.typing = typing;
        self.redo.clear();
        self.goal = None;
    }

    pub fn insert(&mut self, s: &str) {
        self.stop_composing();
        let (a, b) = self.range();
        let letter = a == b && s.graphemes(true).count() == 1 && !s.starts_with(char::is_whitespace);
        self.remember(letter);
        let clean: String = s.chars().filter(|c| *c == '\n' || *c == '\t' || !c.is_control()).collect();
        self.text.replace_range(a..b, &clean);
        self.caret = a + clean.len();
        self.anchor = self.caret;
    }

    pub fn delete(&mut self, back: bool, step: Step) {
        self.stop_composing();
        if self.caret == self.anchor {
            let to = if back && step == Step::Letter { self.one_back() } else { self.find(back, step) };
            if to == self.caret {
                return;
            }
            self.anchor = to;
        }
        let (a, b) = self.range();
        self.remember(false);
        self.text.replace_range(a..b, "");
        self.caret = a;
        self.anchor = a;
    }

    pub fn go(&mut self, back: bool, step: Step, extend: bool) {
        self.typing = false;
        self.goal = None;
        let (a, b) = self.range();
        self.caret = if a != b && !extend && step == Step::Letter {
            if back { a } else { b }
        } else {
            self.find(back, step)
        };
        if !extend {
            self.anchor = self.caret;
        }
    }

    /// Puts the caret at a byte position found by a click.
    pub fn place(&mut self, at: usize, extend: bool) {
        self.typing = false;
        self.caret = self.snap(at);
        if !extend {
            self.anchor = self.caret;
        }
    }

    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.caret = self.text.len();
    }

    pub fn select_word(&mut self, at: usize) {
        let at = self.snap(at);
        let hit = self.text.split_word_bound_indices().find(|(i, w)| at >= *i && at < i + w.len());
        let (i, len) = hit.map_or((at, 0), |(i, w)| (i, w.len()));
        self.anchor = i;
        self.caret = i + len;
    }

    pub fn select_line(&mut self, at: usize) {
        let at = self.snap(at);
        self.anchor = self.text[..at].rfind('\n').map_or(0, |p| p + 1);
        self.caret = self.text[at..].find('\n').map_or(self.text.len(), |p| at + p + 1);
    }

    pub fn undo(&mut self) -> bool {
        Self::swap(&mut self.undo, &mut self.redo, &mut self.text, &mut self.caret).inspect(|c| self.anchor = *c).is_some()
    }
    pub fn redo(&mut self) -> bool {
        Self::swap(&mut self.redo, &mut self.undo, &mut self.text, &mut self.caret).inspect(|c| self.anchor = *c).is_some()
    }
    fn swap(from: &mut Vec<Past>, to: &mut Vec<Past>, text: &mut String, caret: &mut usize) -> Option<usize> {
        let p = from.pop()?;
        to.push(Past { text: std::mem::replace(text, p.text), caret: std::mem::replace(caret, p.caret) });
        Some(*caret)
    }

    // -------------------------------------------------- language keyboards

    /// Shows letters a language keyboard has not settled yet.
    pub fn compose(&mut self, s: &str, caret: usize) {
        let (a, b) = match self.composing {
            Some(r) => r,
            None => {
                self.remember(false);
                self.range()
            }
        };
        self.text.replace_range(a..b, s);
        self.composing = Some((a, a + s.len()));
        self.caret = self.snap(a + caret.min(s.len()));
        self.anchor = self.caret;
    }

    /// Takes the unsettled letters out again. The final ones arrive as an insert.
    pub fn stop_composing(&mut self) {
        if let Some((a, b)) = self.composing.take() {
            self.text.replace_range(a..b, "");
            self.caret = a;
            self.anchor = a;
        }
    }

    // ------------------------------------------------------------ finding

    fn snap(&self, at: usize) -> usize {
        let mut at = at.min(self.text.len());
        while !self.text.is_char_boundary(at) {
            at -= 1;
        }
        at
    }

    /// Where Backspace deletes to. Indian scripts build one letter from several
    /// typed signs, and people expect Backspace to take back the last sign only.
    fn one_back(&self) -> usize {
        let last = self.text[..self.caret].char_indices().next_back();
        match last {
            Some((i, c)) if ('\u{0900}'..='\u{0DFF}').contains(&c) => i,
            _ => self.find(true, Step::Letter),
        }
    }

    fn find(&self, back: bool, step: Step) -> usize {
        let (t, c) = (&self.text, self.caret);
        match (step, back) {
            (Step::Letter, true) => t[..c].grapheme_indices(true).next_back().map_or(0, |(i, _)| i),
            (Step::Letter, false) => t[c..].graphemes(true).next().map_or(c, |g| c + g.len()),
            (Step::Word, true) => t[..c]
                .split_word_bound_indices()
                .rfind(|(_, w)| !w.trim().is_empty())
                .map_or(0, |(i, _)| i),
            (Step::Word, false) => {
                let mut seen = false;
                for (i, w) in t[c..].split_word_bound_indices() {
                    if seen && !w.trim().is_empty() {
                        return c + i;
                    }
                    seen = true;
                }
                t.len()
            }
            (Step::Line, true) => t[..c].rfind('\n').map_or(0, |p| p + 1),
            (Step::Line, false) => t[c..].find('\n').map_or(t.len(), |p| c + p),
            (Step::All, true) => 0,
            (Step::All, false) => t.len(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(s: &str) -> Edit {
        let mut e = Edit::default();
        for g in s.graphemes(true) {
            e.insert(g);
        }
        e
    }

    #[test]
    fn whole_letters_are_deleted_together() {
        for (text, left) in [("a👨‍👩‍👧", "a"), ("नमस्ते", "नमस्त"), ("cafe\u{301}", "caf"), ("🇮🇳🇮🇳", "🇮🇳")] {
            let mut e = typed(text);
            e.delete(true, Step::Letter);
            assert_eq!(e.text(), left, "after deleting from {text}");
        }
        let mut e = typed("नमस्ते");
        e.go(true, Step::Letter, false);
        assert_eq!(&e.text()[e.caret()..], "स्ते", "the caret still moves by whole letters");
    }

    #[test]
    fn words_and_selection() {
        let mut e = typed("open the  budget sheet");
        e.go(true, Step::Word, false);
        assert_eq!(e.caret(), 17);
        e.go(true, Step::Word, true);
        assert_eq!(e.selected(), "budget ");
        e.insert("food ");
        assert_eq!(e.text(), "open the  food sheet");
        e.delete(true, Step::Word);
        assert_eq!(e.text(), "open the  sheet");
    }

    #[test]
    fn undo_takes_back_a_run_of_letters() {
        let mut e = typed("hello");
        e.insert(" ");
        e.insert("x");
        assert!(e.undo());
        assert_eq!(e.text(), "hello ");
        assert!(e.undo());
        assert_eq!(e.text(), "hello");
        assert!(e.undo());
        assert_eq!(e.text(), "");
        assert!(!e.undo());
        e.redo();
        assert_eq!(e.text(), "hello");
    }

    #[test]
    fn language_keyboard_letters_are_replaced_by_the_final_ones() {
        let mut e = typed("ab");
        e.compose("k", 1);
        e.compose("か", 3);
        assert_eq!(e.text(), "abか");
        e.insert("下");
        assert_eq!(e.text(), "ab下");
        assert_eq!(e.composing(), None);
        e.compose("x", 1);
        e.stop_composing();
        assert_eq!(e.text(), "ab下");
    }

    #[test]
    fn hidden_control_letters_never_get_in() {
        let mut e = Edit::default();
        e.insert("a\u{8}b\r\nc");
        assert_eq!(e.text(), "ab\nc");
    }

    #[test]
    fn double_and_triple_click() {
        let mut e = Edit::default();
        e.insert("first line\nsecond line");
        e.select_word(13);
        assert_eq!(e.selected(), "second");
        e.select_line(2);
        assert_eq!(e.selected(), "first line\n");
    }
}
