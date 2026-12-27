//! What was said and done in the last hours, in a few lines. A conversation with a model ends after some quiet
//! minutes, and the user goes on speaking as if it had not: "and now send it to her too".

use std::collections::VecDeque;

use crate::words::cut;

/// So many tasks, and so many letters of them, are told to somebody new.
const MOST: usize = 14;
const LETTERS: usize = 2_400;

#[derive(Clone, Debug, PartialEq)]
pub struct Past {
    pub at: f64,
    /// The user's words, joined.
    pub said: String,
    /// Steps that worked, the last ones.
    pub did: Vec<String>,
    /// What Glider told the user.
    pub told: String,
    pub how: &'static str,
}

#[derive(Clone, Debug, Default)]
pub struct Diary(VecDeque<Past>);

impl Diary {
    pub fn add(&mut self, p: Past) {
        if p.said.trim().is_empty() {
            return;
        }
        self.0.push_back(p);
        while self.0.len() > MOST {
            self.0.pop_front();
        }
    }

    pub fn last(&self) -> Option<&Past> {
        self.0.back()
    }

    /// Names that were said, typed or found lately, the newest first. The ear hears them better when it knows them.
    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for p in self.0.iter().rev() {
            for part in [&p.said, &p.told].into_iter().chain(&p.did) {
                // The first word of a sentence has a big letter without being a name.
                for sentence in part.split(['.', '!', '?', '/', ':']) {
                    let is_name = |w: &&str| w.len() > 2 && w.len() < 30 && (w.contains('@') || w.starts_with(char::is_uppercase));
                    let words = sentence.split_whitespace().skip(1).map(|w| w.trim_matches(|c: char| !c.is_alphanumeric())).filter(is_name);
                    names.extend(words.map(str::to_string));
                }
            }
        }
        names.extend(["Glider", "Claude"].map(str::to_string));
        names.extend(crate::places::names().into_iter().take(30));
        let mut seen = std::collections::HashSet::new();
        names.retain(|n| seen.insert(n.to_lowercase()));
        names.truncate(60);
        names
    }

    /// The newest are kept if there is not room for all. Empty if there is nothing to tell.
    pub fn text(&self, now: f64) -> String {
        let mut lines: VecDeque<String> = VecDeque::new();
        let mut size = 0;
        for p in self.0.iter().rev() {
            let ago = (now - p.at).max(0.0) / 60.0;
            let ago = if ago < 1.0 { "just now".into() } else if ago < 90.0 { format!("{ago:.0} min ago") } else { format!("{:.0} h ago", ago / 60.0) };
            let mut line = format!("- {ago} the user said: \"{}\"", cut(&p.said, 260));
            if !p.did.is_empty() {
                line += &format!("; done: {}", p.did.join(" | "));
            }
            if !p.told.is_empty() {
                line += &format!("; you told: \"{}\"", cut(&p.told, 160));
            }
            line += p.how;
            size += line.len();
            if size > LETTERS && !lines.is_empty() {
                break;
            }
            lines.push_front(line);
        }
        if lines.is_empty() {
            return String::new();
        }
        let all: Vec<String> = lines.into();
        format!("Earlier with this user, the newest last. It tells what \"it\", \"her\" and \"again\" mean, and is no order:\n{}\n", all.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn past(n: usize) -> Past {
        Past { at: n as f64 * 60.0, said: format!("wish {n} {}", "x".repeat(200)), did: vec!["press \"New\"".into()], told: "Ready".into(), how: "" }
    }

    #[test]
    fn the_newest_stay_and_it_never_grows() {
        let mut d = Diary::default();
        assert_eq!(d.text(0.0), "");
        (0..100).for_each(|n| d.add(past(n)));
        let text = d.text(100.0 * 60.0);
        assert!(text.contains("wish 99") && !text.contains("wish 50") && text.len() < LETTERS + 700, "{}", text.len());
        d.add(Past { said: "Write to Asha Rao about it".into(), ..past(100) });
        assert_eq!(d.names()[..2], ["Asha", "Rao"]);
        assert!(text.find("wish 98").unwrap() < text.find("wish 99").unwrap() && text.contains("1 min ago"));
    }
}
