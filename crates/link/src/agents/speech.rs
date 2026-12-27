//! What the three kinds of agents have in common in how they speak.

use glider_core::{AgentNews, ChatError, Usage};
use serde_json::Value;

use super::driver::Step;
use crate::wording::{cut, plain};

/// Puts an answer together from its pieces, and passes the pieces on.
#[derive(Default)]
pub struct Speech {
    all: String,
    /// Where the part after the last thing it did begins.
    last: usize,
    paused: bool,
}

impl Speech {
    pub fn add(&mut self, piece: &str) -> Option<Step> {
        if piece.is_empty() {
            return None;
        }
        // What was said before and after doing something are two paragraphs.
        let gap = if std::mem::take(&mut self.paused) && !self.all.is_empty() { "\n\n" } else { "" };
        if !gap.is_empty() {
            self.all.push_str(gap);
            self.last = self.all.len();
        }
        self.all.push_str(piece);
        Some(Step::News(AgentNews::Text(format!("{gap}{piece}"))))
    }

    /// It does something now. What it says next is a new paragraph.
    pub fn pause(&mut self) {
        self.paused = true;
    }

    /// The part that counts as the answer: what it said last.
    pub fn answer(&self) -> String {
        let last = self.all[self.last..].trim();
        if last.is_empty() { self.all.trim().to_string() } else { last.to_string() }
    }
}

pub fn doing(what: String) -> Step {
    Step::News(AgentNews::Doing(what))
}

pub fn spent(usage: Usage) -> Step {
    Step::News(AgentNews::Spent(usage))
}

/// "Running: npm test"
pub fn doing_with(verb: &str, what: &str) -> Step {
    let what = plain(what.lines().next().unwrap_or_default());
    doing(if what.is_empty() { verb.to_string() } else { format!("{verb}: {}", cut(&what, 60)) })
}

/// The text of a field, or "".
pub fn text<'a>(v: &'a Value, field: &str) -> &'a str {
    v[field].as_str().unwrap_or_default()
}

/// The last part of a path: "C:\work\a.txt" and "a.txt" are both "a.txt".
pub fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).find(|p| !p.is_empty()).unwrap_or(path)
}

/// The website of an address, without what may be private in it.
pub fn website(url: &str) -> &str {
    let after = url.split_once("://").map_or(url, |(_, rest)| rest);
    after.split(['/', '?', '#']).next().unwrap_or(after)
}

/// Sorts a program's own words about a problem by what the user can do about it.
/// `sign_in` is said when it is signed out.
pub fn trouble(words: &str, sign_in: &str) -> ChatError {
    let small = words.to_lowercase();
    // A number must stand alone: "port 14015" does not mean "401".
    let number = |n: &str| small.split(|c: char| !c.is_ascii_alphanumeric()).any(|word| word == n);
    let has = |list: &[&str]| list.iter().any(|w| if w.starts_with(char::is_numeric) { number(w) } else { small.contains(w) });
    let shown = || cut(&plain(words), 400);
    if has(&["/login", "not logged in", "login expired", "sign in", "signed out", "authenticate", "authentication", "oauth", "unauthorized",
             "invalid api key", "401"]) {
        return ChatError::Other(sign_in.to_string());
    }
    if has(&["credit balance", "usage limit", "session limit", "weekly limit", "hit your", "spend limit", "quota", "billing", "insufficient_quota"]) {
        return ChatError::Money(shown());
    }
    if has(&["prompt is too long", "input is too long", "context window", "context length", "context_length"]) {
        return ChatError::Full;
    }
    if has(&["429", "529", "overloaded", "rate limit", "rate_limit", "temporarily limiting", "at capacity"]) {
        return ChatError::Busy(60);
    }
    if has(&["unable to connect", "connection refused", "can't reach", "no internet", "enotfound", "econnrefused", "etimedout", "network error",
             "stream disconnected", "dns error", "failed to connect"]) {
        return ChatError::Offline(shown());
    }
    ChatError::Other(if words.trim().is_empty() { "It failed without saying why.".into() } else { shown() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answer_is_what_was_said_last() {
        let mut s = Speech::default();
        assert_eq!(s.answer(), "");
        let said = |step: Option<Step>| match step {
            Some(Step::News(AgentNews::Text(t))) => t,
            other => format!("{other:?}"),
        };
        s.pause();
        assert_eq!(said(s.add("I'll look")), "I'll look");
        assert_eq!(said(s.add(".")), ".");
        s.pause();
        s.pause();
        assert_eq!(s.answer(), "I'll look.");
        assert_eq!(said(s.add("Done")), "\n\nDone");
        assert_eq!(said(s.add("!")), "!");
        assert_eq!(s.answer(), "Done!");
        assert_eq!(s.add(""), None);
    }

    #[test]
    fn troubles_are_sorted_by_what_helps() {
        let sort = |w: &str| trouble(w, "Please sign in.");
        assert_eq!(sort("Not logged in · Please run /login"), ChatError::Other("Please sign in.".into()));
        assert_eq!(sort("Invalid API key · Fix external API key"), ChatError::Other("Please sign in.".into()));
        assert!(matches!(sort("You've hit your session limit · resets 3pm"), ChatError::Money(w) if w.contains("3pm")));
        assert!(matches!(sort("Credit balance is too low"), ChatError::Money(_)));
        assert_eq!(sort("Repeated 529 Overloaded errors"), ChatError::Busy(60));
        assert!(matches!(sort("Unable to connect to API (ECONNREFUSED)"), ChatError::Offline(_)));
        assert_eq!(sort("Prompt is too long"), ChatError::Full);
        assert_eq!(sort("The disk is full"), ChatError::Other("The disk is full".into()));
        assert_eq!(sort("Error 401: no"), ChatError::Other("Please sign in.".into()));
        assert_eq!(sort("Port 14015 is taken"), ChatError::Other("Port 14015 is taken".into()));
        assert_eq!(sort(" "), ChatError::Other("It failed without saying why.".into()));
    }

    #[test]
    fn small_helpers() {
        assert_eq!(file_name(r"C:\work\a.txt"), "a.txt");
        assert_eq!(file_name("/home/x/"), "x");
        assert_eq!(website("https://example.com/a?token=1"), "example.com");
        assert_eq!(website("example.com?q=1"), "example.com");
        assert_eq!(doing_with("Running", "npm test\nrm x"), doing("Running: npm test".into()));
        assert_eq!(doing_with("Reading", " "), doing("Reading".into()));
    }
}
