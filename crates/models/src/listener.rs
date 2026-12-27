//! Passes news on while an answer arrives, and keeps the words and the timing.

use std::time::Instant;

use glider_core::{Call, End, News, Reply};

/// A line of thinking longer than this is cut. It is a status line, not an essay.
const LONGEST_NOTE: usize = 160;

pub struct Listener<'a> {
    news: &'a mut (dyn FnMut(News) + Send),
    began: Instant,
    first: Option<u32>,
    started: bool,
    /// Everything said this turn, exactly as it was passed on.
    text: String,
    /// The next words belong to a new paragraph, because something came in between.
    new_paragraph: bool,
    /// Thinking that has arrived but does not make a full line yet.
    note: String,
    calls: Vec<Call>,
}

impl<'a> Listener<'a> {
    pub fn new(news: &'a mut (dyn FnMut(News) + Send)) -> Listener<'a> {
        Listener {
            news,
            began: Instant::now(),
            first: None,
            started: false,
            text: String::new(),
            new_paragraph: false,
            note: String::new(),
            calls: Vec::new(),
        }
    }

    /// The first bytes arrived. Said once per turn, even if a turn takes several requests.
    pub fn started(&mut self) {
        if !self.started {
            self.started = true;
            (self.news)(News::Started);
        }
    }

    /// How much was passed on so far. It can't be taken back, so a request that broke may
    /// only be sent again as long as this has not changed.
    pub fn mark(&self) -> (usize, usize) {
        (self.text.len(), self.calls.len())
    }

    pub fn text(&mut self, words: &str) {
        if words.is_empty() {
            return;
        }
        self.finish_note();
        self.useful();
        let gap = self.new_paragraph && !self.text.is_empty() && !self.text.ends_with('\n');
        self.new_paragraph = false;
        let words = if gap { format!("\n\n{words}") } else { words.to_owned() };
        self.text.push_str(&words);
        (self.news)(News::Text(words));
    }

    /// Something other than words came: what follows is a new paragraph.
    pub fn paragraph(&mut self) {
        self.new_paragraph = true;
        self.finish_note();
    }

    /// Thinking comes in small pieces. They are passed on line by line, because half a
    /// word on a status line only flickers.
    pub fn thinking(&mut self, piece: &str) {
        for c in piece.chars() {
            self.note.push(c);
            let sentence_over = c == ' ' && self.note.trim_end().ends_with(['.', '!', '?', ':']);
            if c == '\n' || sentence_over || self.note.chars().count() >= LONGEST_NOTE {
                self.finish_note();
            }
        }
    }

    pub fn finish_note(&mut self) {
        let note = std::mem::take(&mut self.note);
        // Titles and summaries sometimes come as Markdown.
        let note = note.trim().trim_matches(['*', '#', ' ']);
        if !note.is_empty() {
            self.useful();
            (self.news)(News::Thinking(note.to_owned()));
        }
    }

    pub fn call_started(&mut self, name: &str) {
        self.useful();
        (self.news)(News::CallStarted { name: name.to_owned() });
    }

    pub fn call(&mut self, call: Call) {
        self.useful();
        (self.news)(News::Call(call.clone()));
        self.calls.push(call);
    }

    /// Puts words, calls and timing into the reply. A reply that already has words, like the
    /// reason for a refusal, keeps them if the model said nothing itself.
    pub fn finish(mut self, reply: &mut Reply) {
        self.finish_note();
        if !self.text.is_empty() {
            reply.text = self.text;
        }
        if reply.end != End::Refused {
            reply.calls = self.calls;
        }
        reply.total_ms = millis(self.began);
        reply.first_ms = self.first.unwrap_or(reply.total_ms);
    }

    fn useful(&mut self) {
        if self.first.is_none() {
            self.first = Some(millis(self.began));
        }
    }
}

fn millis(since: Instant) -> u32 {
    since.elapsed().as_millis().try_into().unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use glider_core::Want;

    fn heard(tell: impl FnOnce(&mut Listener)) -> (Vec<News>, Reply) {
        let mut news = Vec::new();
        let mut hear = |n| news.push(n);
        let mut listener = Listener::new(&mut hear);
        tell(&mut listener);
        let mut reply = Reply::default();
        listener.finish(&mut reply);
        (news, reply)
    }

    #[test]
    fn the_reply_holds_exactly_what_was_passed_on() {
        let (news, reply) = heard(|l| {
            l.started();
            l.started();
            l.text("I'll look ");
            l.text("it up.");
            l.paragraph();
            l.call(Call { id: "1".into(), what: Want::Where });
            l.text("Found it.");
            l.text("");
        });
        assert_eq!(news.iter().filter(|n| **n == News::Started).count(), 1);
        let said: String =
            news.iter().filter_map(|n| if let News::Text(t) = n { Some(t.as_str()) } else { None }).collect();
        assert_eq!(said, "I'll look it up.\n\nFound it.");
        assert_eq!(reply.text, said);
        assert_eq!(reply.calls.len(), 1);
        assert!(reply.first_ms <= reply.total_ms);
    }

    #[test]
    fn a_refusal_gives_its_reason_and_no_calls() {
        let mut quiet = |_| {};
        let mut listener = Listener::new(&mut quiet);
        listener.call(Call { id: "1".into(), what: Want::Where });
        let mut reply = Reply { end: End::Refused, text: "Not allowed.".into(), ..Reply::default() };
        listener.finish(&mut reply);
        assert_eq!((reply.text.as_str(), reply.calls.len()), ("Not allowed.", 0));
    }

    #[test]
    fn thinking_arrives_line_by_line() {
        let (news, _) = heard(|l| {
            for piece in ["**Look", "ing at the ", "form**\nThe name goes", " first. Then the", " mail"] {
                l.thinking(piece);
            }
            l.thinking("");
        });
        let notes: Vec<_> = news.iter().map(|n| if let News::Thinking(t) = n { t.as_str() } else { "?" }).collect();
        assert_eq!(notes, ["Looking at the form", "The name goes first.", "Then the mail"]);
    }

    #[test]
    fn endless_thinking_is_cut_into_lines() {
        let (news, _) = heard(|l| l.thinking(&"é".repeat(400)));
        assert_eq!(news.len(), 3);
    }
}
