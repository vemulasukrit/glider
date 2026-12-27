//! Something went wrong on the screen, and nobody has said a word yet: a box with an error, an upload that failed.
//! Code sees it in the look that is free anyway, and offers help with one short line. It does nothing by itself.

use std::collections::VecDeque;

use glider_core::{Kind, Scene};

use crate::words::{cut, plain};

/// So long, in seconds, a "yes" is an answer to the offer.
const OPEN: f64 = 40.0;
/// Not more often than this, and after a "no" much later.
const PAUSE: f64 = 240.0;
const AFTER_NO: f64 = 1800.0;

/// Whole phrases that only programs use, and only when something is wrong.
const CLEAR: [&str; 28] = [
    "something went wrong", "went wrong", "has stopped working", "is not responding", "isn't responding", "this site can't be reached", "no internet", "payment failed", "upload failed", "download failed", "message not sent",
    "couldn't send", "could not send", "failed to send", "sending failed", "couldn't upload", "access denied", "disk is full", "not enough space", "build failed", "connection lost", "unable to connect", "can't connect", "couldn't connect",
    "sign in failed", "login failed", "couldn't save", "could not be saved",
];
/// Enough in a box of a program, but a web page may be about any of these.
const IN_A_BOX: [&str; 10] = ["error", "failed", "cannot", "can't", "could not", "couldn't", "unable", "not found", "invalid", "missing"];

#[derive(Default)]
pub struct Notice {
    offered: Option<f64>,
    quiet_until: f64,
    /// What was offered already: the same box is not worth a second word.
    told: VecDeque<String>,
}

/// What an answer means for the offer that is open.
#[derive(Debug, PartialEq)]
pub enum Taken {
    Yes,
    No,
}

impl Notice {
    /// The line to show, if there is new trouble.
    pub fn look(&mut self, before: &Scene, now: &Scene, at: f64) -> Option<String> {
        let what = trouble(before, now)?;
        let key = plain(&what);
        if at < self.quiet_until || self.told.contains(&key) {
            return None;
        }
        self.told.push_back(key);
        if self.told.len() > 30 {
            self.told.pop_front();
        }
        (self.offered, self.quiet_until) = (Some(at), at + PAUSE);
        Some(format!("\"{}\" Shall I look into it?", cut(what.trim(), 90)))
    }

    /// "Yes please", "no, leave it": only a short answer that says nothing else.
    pub fn answer(&self, text: &str, at: f64) -> Option<Taken> {
        const YES: [&str; 13] = ["yes", "yeah", "yep", "sure", "haan", "ok", "okay", "do", "go", "fix", "look", "please", "yup"];
        const NO: [&str; 6] = ["no", "nope", "nahi", "leave", "ignore", "dismiss"];
        const SMALL: [&str; 14] = ["it", "that", "ahead", "into", "thanks", "thank", "you", "at", "glider", "for", "me", "now", "just", "on"];
        self.offered.filter(|t| (0.0..=OPEN).contains(&(at - t)))?;
        let words = plain(text);
        let all: Vec<&str> = words.split(' ').filter(|w| !w.is_empty()).collect();
        if all.is_empty() || all.len() > 6 || !all.iter().all(|w| YES.contains(w) || NO.contains(w) || SMALL.contains(w)) {
            return None;
        }
        if all.iter().any(|w| NO.contains(w)) {
            return Some(Taken::No);
        }
        all.iter().any(|w| YES.contains(w)).then_some(Taken::Yes)
    }

    pub fn close(&mut self, taken: &Taken, at: f64) {
        self.offered = None;
        if *taken == Taken::No {
            self.quiet_until = at + AFTER_NO;
        }
    }
}

/// A new text that says that something is wrong.
fn trouble(before: &Scene, now: &Scene) -> Option<String> {
    let window = now.window.as_ref()?;
    let is_browser = ["chrome", "msedge", "firefox", "brave", "opera", "arc"].contains(&window.app.trim_end_matches(".exe").to_lowercase().as_str());
    // Whoever opens a page or goes to another window sees what he wants to see. News is what comes by itself, or a small box.
    let is_new_window = before.window.as_ref().is_none_or(|w| w.hwnd != window.hwnd);
    let closes = |name: &str| ["ok", "close", "retry", "try again", "cancel", "dismiss", "close the program", "close program"].contains(&plain(name).as_str());
    let is_box = !is_browser && now.items.len() <= 25 && now.items.iter().any(|i| i.kind == Kind::Button && closes(&i.name));
    if is_new_window && !is_box || before.window.as_ref().is_some_and(|w| w.title != window.title) && !is_new_window && !is_box {
        return None;
    }
    let old: std::collections::HashSet<&str> = before.items.iter().map(|i| i.name.as_str()).collect();
    let says = |text: &str, list: &[&str]| {
        let text = format!(" {} ", plain(&text.replace('’', "'")));
        list.iter().any(|p| text.contains(&format!(" {p} ")))
    };
    let fits = |text: &str| (8..=if is_box { 300 } else { 90 }).contains(&text.chars().count()) && (says(text, &CLEAR) || is_box && says(text, &IN_A_BOX));
    // What the user writes himself is no news, and neither is a row in a list of mails.
    let shown = now.items.iter().filter(|i| matches!(i.kind, Kind::Text | Kind::Heading | Kind::Other)).filter(|i| !old.contains(i.name.as_str()));
    shown.map(|i| i.name.clone()).find(|t| fits(t))
}

#[cfg(test)]
mod tests {
    use glider_core::{Item, WindowInfo};

    use super::*;

    fn scene(hwnd: isize, app: &str, items: &[(Kind, &str)]) -> Scene {
        let items = items.iter().map(|(kind, name)| Item { kind: *kind, name: name.to_string(), enabled: true, ..Item::default() }).collect();
        Scene { window: Some(WindowInfo { hwnd: hwnd as _, app: app.into(), title: app.into(), ..WindowInfo::default() }), items, ..Scene::default() }
    }

    #[test]
    fn it_offers_help_once_and_only_for_trouble() {
        let page = scene(1, "chrome", &[(Kind::Text, "Uploading holiday.zip")]);
        let failed = scene(1, "chrome", &[(Kind::Text, "Upload failed. Check your connection.")]);
        let mut n = Notice::default();
        assert_eq!(n.look(&page, &failed, 100.0).unwrap(), "\"Upload failed. Check your connection.\" Shall I look into it?");
        assert_eq!(n.look(&page, &failed, 900.0), None, "the same thing twice");
        assert_eq!(n.answer("Yes, please.", 110.0), Some(Taken::Yes));
        assert_eq!(n.answer("no leave it", 110.0), Some(Taken::No));
        for (text, at) in [("yes", 200.0), ("yes I had lunch", 110.0), ("open the mail", 110.0)] {
            assert_eq!(n.answer(text, at), None, "{text}");
        }
        let full = scene(2, "winword", &[(Kind::Text, "Word cannot open this file because it is damaged."), (Kind::Button, "OK")]);
        assert!(Notice::default().look(&page, &full, 1.0).is_some());
    }

    #[test]
    fn talk_about_trouble_is_no_trouble() {
        let page = scene(1, "chrome", &[]);
        for (hwnd, app, kind, text) in [
            (1, "chrome", Kind::Row, "GitHub: build failed on main"), (1, "chrome", Kind::Text, "How to fix error 404 in ten easy steps"), (2, "chrome", Kind::Text, "Upload failed"),
            (2, "code", Kind::Text, "error: cannot find value"), (1, "chrome", Kind::Edit, "something went wrong with my order"),
        ] {
            assert_eq!(Notice::default().look(&page, &scene(hwnd, app, &[(kind, text)]), 1.0), None, "{text}");
        }
    }
}
