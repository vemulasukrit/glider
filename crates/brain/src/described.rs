//! "Delete the latest emails I got": the user does not name the mails, he describes them, and the model
//! finds out which ones they are. That is still his order. He is not asked again if the things go where they
//! can be brought back from (the trash of a mail program), and if nothing about the chosen ones speaks
//! against his words. What is chosen is read from the screen. The model has no say in it.

use glider_core::{Item, Kind};

use crate::consent::split;
use crate::fits::{self, Place, Wish};
use crate::meaning::{Mood, amounts, clauses, is_ordered_at, is_same_word, kinds, mood};
use crate::words::plain;

/// What an order to delete covers here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Covered {
    /// So many are chosen now.
    pub count: usize,
    /// "The three newest": never more than this, all rounds together.
    pub most: Option<usize>,
    /// Every one of them has a word that he said, like the name of the sender.
    pub is_named: bool,
}

/// One of them, and what a list is made of anyway.
const THINGS: &[&str] = &["email", "mail", "message", "conversation", "thread", "newsletter", "photo", "picture", "image", "screenshot", "video", "file", "item", "row", "notification", "chat", "document", "one"];
/// They say when it came or how it got there. That is for the model to see, not a name.
const VAGUE: &[&str] = &[
    "latest", "recent", "recently", "newest", "new", "newer", "last", "first", "top", "old", "older", "oldest", "received", "receive", "got", "get", "came", "come", "arrived", "sent", "today", "today's", "yesterday",
    "yesterday's", "week", "week's", "month", "month's", "morning", "evening", "afternoon", "night", "hour", "hours", "days", "day", "minutes", "ago", "label", "labels", "labelled", "labeled", "tag", "tagged", "badge", "marked", "mark",
    "selected", "ticked", "checked", "chosen", "inbox", "list", "gmail", "outlook", "folder", "screen", "page", "important", "useless", "spam", "spammy", "junk", "boring", "stupid", "annoying", "random", "promotional", "promotions",
    "have", "has", "had", "just", "with", "that", "which", "are", "were", "was", "been", "being", "they", "there", "here", "where", "who", "it's", "there's", "that's", "like", "kind", "sort", "from", "by", "about", "called", "named", "titled",
    "please", "thanks", "thank", "okay", "again", "and", "the", "all", "every", "everything", "each", "these", "those", "them", "both", "any", "some", "few", "couple", "several", "of", "in", "on", "at", "my", "me", "i", "i've", "you",
    "can", "could", "would", "will", "want", "need", "trash", "bin", "move", "put", "into", "to", "off", "out", "away", "only", "also", "too", "then", "now", "so", "for", "this", "its", "ones",
];
/// They turn the order around, or put it off. Then a question is better.
const TWISTS: &[&str] = &["except", "without", "unless", "until", "till", "before", "after", "later", "tomorrow", "tonight", "not", "don't", "dont", "never", "no", "keep", "if", "when", "once", "instead", "mat", "nahi", "other", "others", "rest"];
const MANY: &[&str] = &["all", "every", "everything", "each", "these", "those", "them", "both", "few", "couple", "several", "some", "ones", "any"];

/// `None` = the words do not cover it, and the user has to be asked.
pub fn covers(w: &Wish, p: &Place) -> Option<Covered> {
    if p.is_command || !p.paths.is_empty() || !only_deletes(&p.label) || !can_be_brought_back(p) || fits::is_odd(w.text, p) {
        return None;
    }
    let (words, joined) = order(w.text)?;
    let chosen: Vec<&Item> = p.scene.items.iter().filter(|i| is_row(i) && i.on == Some(true)).collect();
    if chosen.is_empty() || p.shares_with_people() {
        return None;
    }
    let has = |list: &[&str]| words.iter().any(|x| list.contains(&x.as_str()));
    // "All 3,118 conversations are selected" is more than what is ticked in front of him.
    let selected = p.texts().filter(|t| t.to_lowercase().contains("selected")).flat_map(|t| amounts(&t.replace('-', " to "))).fold(0.0, f64::max);
    if selected > chosen.len() as f64 && !has(&["all", "every", "everything"]) {
        return None;
    }
    let number = words.iter().enumerate().find_map(|(n, x)| count(x).filter(|_| words.get(n + 1).is_none_or(|next| !is_time(next))));
    let is_newest = has(&["latest", "newest", "last", "first", "top"]);
    let is_many = number.is_some_and(|n| n > 1) || has(MANY) || has_plural(&words);
    if number.is_some_and(|n| chosen.len() > n) || (!is_many && chosen.len() != 1) {
        return None;
    }
    let rows: Vec<&Item> = p.scene.items.iter().filter(|i| is_row(i)).collect();
    let says = |i: &Item, x: &str| split(&i.name.replace(['.', '@', '-', '_'], " ")).iter().any(|n| is_same_word(x, n));
    let names: Vec<&String> = words.iter().filter(|x| x.chars().count() > 2 && !VAGUE.contains(&x.as_str()) && !is_thing(x) && count(x).is_none()).collect();
    let (here, elsewhere): (Vec<&String>, Vec<&String>) = names.into_iter().partition(|x| rows.iter().any(|i| says(i, x)));
    // "From Ravi", and nothing here is from Ravi.
    let after = |x: &String| words.iter().position(|w| w == x).is_some_and(|n| words[..n].iter().rev().take(2).any(|w| matches!(w.as_str(), "from" | "by" | "called" | "named" | "titled" | "about")));
    if elsewhere.iter().any(|x| after(x)) || (here.is_empty() && !elsewhere.is_empty() && !is_many) {
        return None;
    }
    let is_one = |i: &&&Item| if joined { here.iter().any(|x| says(i, x)) } else { here.iter().all(|x| says(i, x)) };
    if !here.is_empty() && !chosen.iter().all(|i| is_one(&i)) {
        return None;
    }
    // "The mail from Maya", and there are two of them.
    let could_be = rows.iter().filter(|i| here.is_empty() || is_one(i)).count();
    if !is_many && could_be > 1 {
        let first = rows.iter().find(|i| here.is_empty() || is_one(i));
        if !is_newest || has(&["old", "oldest"]) || first.is_none_or(|f| f.on != Some(true)) {
            return None;
        }
    }
    if !w.must.is_empty() && !w.must.iter().any(|m| chosen.iter().any(|i| says(i, m)) || count(m) == Some(chosen.len())) {
        return None;
    }
    Some(Covered { count: chosen.len(), most: number.or((!is_many).then_some(1)), is_named: !here.is_empty() })
}

fn is_row(i: &Item) -> bool {
    matches!(i.kind, Kind::Item | Kind::Row | Kind::TreeItem)
}

/// "Delete", "Move to trash", the Delete key. Not "Delete forever", "Delete label" or Shift+Delete.
fn only_deletes(label: &str) -> bool {
    let words = split(label);
    let is_verb = |x: &String| matches!(x.as_str(), "delete" | "del" | "trash" | "bin" | "remove");
    label.trim() == "#" || words.iter().any(is_verb) && words.iter().all(|x| is_verb(x) || matches!(x.as_str(), "move" | "to" | "the" | "selected" | "conversations" | "conversation" | "messages" | "message" | "emails" | "email"))
}

/// Mail programs keep what is deleted for weeks. What is in the trash already is gone for good.
fn can_be_brought_back(p: &Place) -> bool {
    let (title, app) = p.scene.window.as_ref().map(|w| (plain(&w.title), plain(&w.app))).unwrap_or_default();
    let has = |text: &str, any: &[&str]| text.split(' ').any(|x| any.contains(&x));
    let is_mail = has(&app, &["outlook", "olk", "thunderbird", "hxoutlook", "gmail", "mail"]) || has(&title, &["gmail", "outlook", "inbox", "mail"]);
    let is_photos = has(&app, &["photos"]) || title.contains("google photos") || title.contains("google drive");
    let is_last_stop = has(&title, &["trash", "bin", "spam", "junk", "deleted", "outbox"]);
    let is_final = p.scene.items.iter().any(|i| i.can.press && ["delete forever", "empty trash now", "empty spam", "empty trash"].iter().any(|t| plain(&i.name).starts_with(t)));
    (is_mail || is_photos) && !is_last_stop && !is_final
}

/// The words of the order to delete, and whether he strung several things together.
fn order(text: &str) -> Option<(Vec<String>, bool)> {
    let all = clauses(text);
    let deletes = |c: &Vec<String>| (0..c.len()).find(|&n| kinds(&c[n]).contains(&"delete") && !matches!(c[n].as_str(), "lose" | "drop" | "cut" | "kill") && is_ordered_at(c, n));
    let at = all.iter().position(|c| mood(c) == Mood::Order && deletes(c).is_some())?;
    if all.iter().flatten().any(|x| TWISTS.contains(&x.as_str())) {
        return None;
    }
    let verb = deletes(&all[at])?;
    let mut words = all[at][verb + 1..].to_vec();
    let mut joined = false;
    // "And open the one from Maya" is an order of its own.
    let begins_anew = |x: &str| (!kinds(x).is_empty() && !is_thing(x)) || matches!(x, "tell" | "show" | "find" | "go" | "scroll" | "read" | "check" | "archive" | "star" | "reply" | "look");
    if let Some(n) = words.windows(2).position(|p| matches!(p[0].as_str(), "and" | "then") && begins_anew(&p[1])) {
        words.truncate(n);
    } else {
        for clause in &all[at + 1..] {
            if clause.iter().find(|x| *x != "and").is_none_or(|x| begins_anew(x)) || mood(clause) != Mood::Order || clause.len() > 4 {
                break;
            }
            joined = true;
            words.extend(clause.iter().cloned());
        }
    }
    joined |= words.iter().any(|x| matches!(x.as_str(), "and" | "or"));
    Some((words, joined))
}

fn count(x: &str) -> Option<usize> {
    if x == "both" { Some(2) } else { (1..=99usize).find(|n| x.parse() == Ok(*n) || (x.chars().all(char::is_alphabetic) && x != "one" && is_same_word(x, &n.to_string()))) }
}

fn is_time(x: &str) -> bool {
    ["minute", "min", "hour", "day", "week", "month", "year"].iter().any(|t| x.strip_suffix('s').unwrap_or(x) == *t) || matches!(x, "am" | "pm" | "o'clock")
}

fn is_thing(x: &str) -> bool {
    THINGS.contains(&x.strip_suffix('s').unwrap_or(x))
}

/// "Emails", but not "the email from LinkedIn Jobs". Without such a word the last one before "from" tells.
fn has_plural(words: &[String]) -> bool {
    if let Some(thing) = words.iter().find(|x| is_thing(x)) {
        return thing.ends_with('s');
    }
    let head = words.iter().take_while(|x| !matches!(x.as_str(), "from" | "by" | "about" | "that" | "with" | "i" | "in" | "called")).filter(|x| !VAGUE.contains(&x.as_str())).last();
    head.is_some_and(|x| x.len() > 3 && x.ends_with('s') && !x.ends_with("ss"))
}

#[cfg(test)]
mod tests {
    use glider_core::{Can, Risk, Scene, WindowInfo};

    use super::*;
    use crate::consent::{Consent, Deed, Verdict, Words};

    const MAILS: [&str; 6] = [
        "unread, Cloudhost, Your server is ready, 3:01 AM",
        "unread, LinkedIn Job Alerts, New jobs for you, 2:40 AM",
        "unread, Indeed, 12 new jobs, 1:12 AM",
        "Maya Lin, Lunch on Friday, Dec 24",
        "Maya Lin, Invoice for November, Dec 23",
        "Google, Security alert, Dec 22",
    ];

    fn place(ticked: &[usize], label: &str, title: &str) -> Place {
        let mail = |(n, name): (usize, &&str)| Item { id: n as u32, kind: Kind::Row, name: (*name).into(), on: Some(ticked.contains(&n)), enabled: true, can: Can { press: true, toggle: true, ..Can::default() }, ..Item::default() };
        let window = WindowInfo { title: title.into(), app: "chrome".into(), ..WindowInfo::default() };
        Place { scene: Scene { window: Some(window), items: MAILS.iter().enumerate().map(mail).collect(), ..Scene::default() }, label: label.into(), ..Place::default() }
    }

    const INBOX: &str = "Inbox (7) - sam@example.com - Gmail - Google Chrome";

    fn asks_for(said: &str, p: &Place) -> bool {
        let mut c = Consent::default();
        c.hear(&Words::spoken(said, 1.0));
        c.check_at(&deed(), Some(p), 5.0) == Verdict::Go
    }

    fn deed() -> Deed {
        Deed { risk: Risk::Delete, about: "Delete".into(), exact: "Delete".into(), amount: None, seen: false }
    }

    #[test]
    fn who_has_said_which_mails_is_not_asked_again() {
        for (said, ticked) in [
            ("Delete the latest emails I received with the new label.", &[0, 1, 2][..]),
            ("delete the three newest emails", &[0, 1, 2]),
            ("Can you delete all the job emails?", &[1, 2]),
            ("delete the unread ones", &[0, 1, 2]),
            ("trash the mails from maya", &[3, 4]),
            ("get rid of the emails from LinkedIn and Indeed", &[1, 2]),
            ("delete the latest email", &[0]),
            ("delete the email from google", &[5]),
            ("delete maya's email about the invoice", &[4]),
            ("remove those spam emails please", &[0, 1]),
            ("find the job alerts. then delete them", &[1]),
            ("delete the emails from today", &[0, 1, 2]),
            ("delete the emails from the last two days", &[0, 1, 2, 3, 4]),
        ] {
            assert!(asks_for(said, &place(ticked, "Delete", INBOX)), "{said}");
        }
        assert!(asks_for("delete the latest emails", &place(&[0], "#", INBOX)));
    }

    #[test]
    fn what_does_not_fit_his_words_is_asked_about() {
        for (said, ticked) in [
            // Nobody said to delete anything.
            ("show me the latest emails", &[0, 1][..]),
            ("which emails should I delete?", &[0, 1]),
            ("Mark told me to delete the emails", &[0, 1]),
            ("I might delete the old emails", &[3]),
            ("don't delete the emails", &[0]),
            ("delete the emails later", &[0]),
            ("delete the emails except the one from Maya", &[0, 3]),
            ("open the mail about deleting my account", &[0]),
            // Others, or more than he said.
            ("delete the emails from maya", &[3, 4, 5]),
            ("delete the emails from Ravi", &[3]),
            ("delete the two newest emails", &[0, 1, 2]),
            ("delete the latest email", &[0, 1]),
            ("delete the latest email", &[3]),
            ("delete the email from maya", &[3]),
            ("delete the unread emails", &[0, 1, 2, 3]),
            ("delete the email from linkedin and open the one from maya", &[3]),
            ("clean up my inbox", &[0, 1]),
            ("delete the emails", &[]),
        ] {
            assert!(!asks_for(said, &place(ticked, "Delete", INBOX)), "{said}");
        }
        let said = "Delete the latest emails I received";
        for (label, title) in [("Delete forever", INBOX), ("Delete label", INBOX), ("shift+delete", INBOX), ("Delete all", INBOX), ("Delete", "Trash - sam@example.com - Gmail"), ("Delete", "Spam (3) - Gmail"), ("Delete", "Members - Shop admin")] {
            assert!(!asks_for(said, &place(&[0, 1], label, title)), "{label} in {title}");
        }
        let mut all = place(&[0, 1, 2], "Delete", INBOX);
        all.scene.items.push(Item { kind: Kind::Text, name: "All 3,118 conversations in Inbox are selected.".into(), ..Item::default() });
        assert!(!asks_for(said, &all));
        assert!(asks_for("delete all my emails", &all));
    }

    #[test]
    fn one_order_is_not_a_free_ticket() {
        let mut c = Consent::default();
        c.hear(&Words::spoken("delete the latest emails", 1.0));
        assert_eq!(c.check_at(&deed(), Some(&place(&[0, 1], "Delete", INBOX)), 5.0), Verdict::Go);
        assert!(matches!(c.check_at(&deed(), Some(&place(&[2, 3], "Delete", INBOX)), 9.0), Verdict::Ask { .. }));
        let mut c = Consent::default();
        c.hear(&Words::spoken("delete the two emails from maya", 1.0));
        assert_eq!(c.check_at(&deed(), Some(&place(&[3], "Delete", INBOX)), 5.0), Verdict::Go);
        assert_eq!(c.check_at(&deed(), Some(&place(&[4], "Delete", INBOX)), 6.0), Verdict::Go);
        assert!(matches!(c.check_at(&deed(), Some(&place(&[4], "Delete", INBOX)), 7.0), Verdict::Ask { .. }));
        c.hear(&Words::spoken("delete the newest emails", 10.0));
        c.hear(&Words::spoken("no wait, don't delete anything", 11.0));
        assert_eq!(c.check_at(&deed(), Some(&place(&[0], "Delete", INBOX)), 12.0), Verdict::No);
    }
}
