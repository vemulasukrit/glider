//! Rules and facts in the user's own words, and what code has learned (MIND.md, chapter 2).
//!
//! Nothing gets in here because a model says so. A model only proposes; code looks for the value in a
//! sentence that the user really said, or reads the card out and waits for a yes. So a text on a web page
//! can fool the model as much as it likes: there is no such sentence, and nothing is stored.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use glider_brain::mind::{Said, Step};
use serde::{Deserialize, Serialize};

use crate::attempt::Ban;
use crate::cards::{Card, CardFile, Text};
use crate::find::{Doc, DocKind, mentions, without, words_of};
use crate::learned::Learned;
use crate::private::{clean, found, is_sensitive};
use crate::sentence::{About, Lasting, Order, about, allows_again, asks_to_keep, is_about_another, is_denied, is_question, lasting, places, sentences, words};
use crate::tuning::{Tuning, cut, tokens};
use crate::{recipe, rules, when, words as texts};

const TOP: &str = "# What you told me. Change or delete anything. A deleted card is forgotten.\n";
const TOP_KNOWN: &str = "# Glider's copy of memory.md, to notice when somebody else changes it. Leave it alone.\n";
/// Sentences of the user that may still prove something. Older ones stand in the log.
const HEARD: usize = 300;
/// "She moved to Pune" is about somebody named in one of so many sentences before it.
const NEAR: usize = 6;
/// Most cards that wait for a yes.
const ASKED: usize = 8;
/// Most letters of a name, a label and a value.
const NAME: usize = 60;
const LABEL: usize = 40;
const VALUE: usize = 200;
const SENSITIVE: &str = "health, belief, politics or something as personal";

/// Where a text came from. Ordered: a mix gets the lowest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Outside,
    Model,
    Code,
    User,
}

/// What a rule makes code do.
#[derive(Clone, Debug, PartialEq)]
pub enum Does {
    Refuse,
    AskFirst,
    Use,
    /// Code cannot enforce it. It is only told to the model.
    Advice,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    pub id: String,
    pub say: String,
    /// `person Tom`, `app excel`, `site example.com`, `folder D:\x`, `kind send`
    pub touches: Vec<String>,
    pub does: Does,
    pub quote: String,
}

impl Rule {
    /// Whether this step is about something the rule names. For the first rule of the gate (1.7).
    pub fn touches(&self, s: &Step) -> bool {
        rules::touches(self, s)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fact {
    pub id: String,
    pub about: String,
    pub what: String,
    pub is: String,
    pub quote: String,
    pub at: SystemTime,
}

impl Fact {
    fn line(&self) -> String {
        format!("{}, {}: {}", self.about, self.what, self.is)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kept {
    /// The id of the card. `Memory::line` has its words.
    Stored(String),
    Replaced { old: String, new: String },
    /// Read this card out first. Only a yes stores it: `confirm`.
    AskFirst { card: String },
    NotYourWords,
    /// It holds something that is never stored.
    Private(&'static str),
    /// Memory is off or paused.
    Off,
}

/// A row of the Memory page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CardRow {
    pub id: String,
    pub kind: String,
    pub text: String,
    pub from: String,
    pub used: u32,
}

/// A proposal of the model, or a sentence of the user that asks to be remembered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Propose<'a> {
    /// `{"about","what","is"}` of the tool `note`.
    Fact { about: &'a str, what: &'a str, is: &'a str },
    /// The model's line `remember "..."`, or `Order::Remember`.
    Sentence(&'a str),
}

/// A sentence the user said.
#[derive(Clone, Debug)]
struct Heard {
    text: String,
    /// False = only this PC heard it, and it may have heard wrong.
    exact: bool,
}

/// A card that waits for a yes, by the words that were read out.
#[derive(Clone, Debug)]
struct Asked {
    card: String,
    wish: Wish,
}

#[derive(Clone, Debug)]
enum Wish {
    Fact { fact: About, from: &'static str, quote: String },
    Rule { say: String },
}

/// `memory.md` as somebody else left it. It counts only after the user has said that it was him.
#[derive(Clone, Debug)]
struct Pending {
    text: Text,
    question: String,
    asked: bool,
}

/// A change of ours that is not on the disk yet. It is made again if the file has changed meanwhile.
#[derive(Clone, Debug)]
enum Change {
    Put(Card),
    Remove(String),
    Forget(Vec<String>),
}

pub struct Memory {
    home: PathBuf,
    tuning: Tuning,
    /// The user's words. Only the user or a yes of the user changes it.
    own: CardFile,
    /// The cards that count, once more, to notice changes that were made while Glider was closed.
    known: CardFile,
    pending: Option<Pending>,
    changes: Vec<Change>,
    /// What code measured.
    learned: Learned,
    rules: Vec<Rule>,
    facts: Vec<Fact>,
    /// What the user really said lately, for the proof by quotation.
    said: Vec<Heard>,
    asked: Vec<Asked>,
    guides: Vec<(String, u64)>,
    guide_question: String,
    /// The card that "forget that" means.
    newest: Option<String>,
    highest: u32,
    on: bool,
    sensitive: bool,
}

impl Memory {
    /// Reads `memory.md` and `learned.md`. The texts name cards that could not be read.
    pub fn open(home: &Path, t: Tuning) -> std::io::Result<(Memory, Vec<String>)> {
        let mut own = CardFile::open(&home.join("memory.md"), TOP)?;
        let known = CardFile::open(&home.join("known").join("memory.md"), TOP_KNOWN)?;
        let disk = own.text.clone();
        let pending = (!disk.says_the_same(&known.text)).then(|| pending(&known.text, disk.clone()));
        own.text = Text { top: disk.top, ..known.text.clone() };
        let learned = Learned::open(home)?;
        let mut out = Memory {
            home: home.to_path_buf(),
            tuning: t,
            own,
            known,
            pending,
            changes: Vec::new(),
            learned,
            rules: Vec::new(),
            facts: Vec::new(),
            said: Vec::new(),
            asked: Vec::new(),
            guides: Vec::new(),
            guide_question: String::new(),
            newest: None,
            highest: 0,
            on: true,
            sensitive: false,
        };
        out.rebuild();
        let trouble = out.trouble();
        Ok((out, trouble))
    }

    fn trouble(&self) -> Vec<String> {
        let shown = self.pending.as_ref().map_or(&self.own.text, |p| &p.text);
        let unread = shown.cards.iter().filter(|c| read_card(c).is_none()).map(|c| format!("[{}] {}", c.id, c.head));
        let own = shown.broken.iter().map(|b| cut(b, 60)).chain(unread).map(|what| format!("memory.md: {what}"));
        let learned = self.learned.trouble().into_iter().map(|what| format!("learned.md: {what}"));
        let aside = self.own.set_aside().into_iter().chain(self.learned.set_aside()).map(|p| format!("set aside: {}", p.display()));
        own.chain(learned).chain(aside).collect()
    }

    /// Off = nothing is read or written until it is on again. Rules stay in force: they only make Glider
    /// more careful.
    pub fn switch(&mut self, on: bool) {
        self.on = on;
        if !on {
            self.said.clear();
            self.asked.clear();
        }
    }

    /// Whether health, belief and the like may be kept as facts. Off at first.
    pub fn allow_sensitive(&mut self, yes: bool) {
        self.sensitive = yes;
    }

    // ------------------------------------------------------------ hearing

    /// Words of the user. Exact and not pasted ones may later prove a fact. Sentences that are orders with
    /// "always", "never", "from now on" or "remember" become rules here, without a model.
    pub fn hear(&mut self, w: &Said, now: SystemTime) -> Option<Kept> {
        if !self.on || w.pasted || w.text.chars().count() > self.tuning.pasted {
            return None;
        }
        let mut out: Option<Kept> = None;
        for sentence in sentences(w.text) {
            self.said.push(Heard { text: sentence.to_string(), exact: w.exact });
            let kept = self.hear_sentence(sentence, w.exact, now);
            // A question must reach the user, whatever comes after it.
            if !matches!(out, Some(Kept::AskFirst { .. })) {
                out = kept.or(out);
            }
        }
        let old = self.said.len().saturating_sub(HEARD);
        self.said.drain(..old);
        out
    }

    fn hear_sentence(&mut self, sentence: &str, exact: bool, now: SystemTime) -> Option<Kept> {
        if exact && let Some(order) = allows_again(sentence) {
            return self.allow(&order, sentence);
        }
        match lasting(sentence)? {
            Lasting::Order(_) | Lasting::Keep if exact => Some(self.keep_rule(sentence, now)),
            Lasting::Order(_) | Lasting::Keep => Some(self.ask(Wish::Rule { say: sentence.into() })),
            Lasting::About(fact) if exact => Some(self.keep_fact(&fact, "you said it", sentence, now)),
            Lasting::About(fact) => Some(self.ask(Wish::Fact { fact, from: "this PC heard it and you said yes", quote: sentence.into() })),
        }
    }

    /// "You can write to Tom again."
    fn allow(&mut self, order: &Order, sentence: &str) -> Option<Kept> {
        let named = rules::places(order);
        let fits = |rule: &&Rule| {
            let (kinds, things): (Vec<&String>, Vec<&String>) = rule.touches.iter().partition(|t| t.starts_with("kind "));
            let same_kind = kinds.is_empty() || kinds.iter().any(|k| order.kinds.iter().any(|o| k[5..] == **o));
            let same_things = things.len() == named.len() && things.iter().all(|t| named.iter().any(|n| n.eq_ignore_ascii_case(t)));
            matches!(rule.does, Does::Refuse | Does::AskFirst) && same_kind && same_things
        };
        // The rules on the cards, without what the facts add to them.
        let rule = self.own.text.cards.iter().filter_map(rule_of).find(|r| fits(&r))?;
        self.change(Change::Remove(rule.id));
        Some(Kept::Replaced { old: rule.say, new: sentence.into() })
    }

    // ------------------------------------------------------------ proposing

    /// Proof by quotation (2.3): stored only if one sentence the user said holds the value and what it is about.
    /// `on_screen` = the user asked for it and the value comes from the screen: gives `AskFirst`.
    pub fn propose(&mut self, p: Propose, on_screen: bool, now: SystemTime) -> Kept {
        if !self.on {
            return Kept::Off;
        }
        match p {
            Propose::Fact { about, what, is } => {
                let fact = About { about: person(&flat(about)), what: label(&flat(what)), is: flat(is) };
                self.propose_fact(fact, on_screen, now)
            }
            Propose::Sentence(text) => self.propose_sentence(&flat(text), on_screen, now),
        }
    }

    fn propose_fact(&mut self, fact: About, on_screen: bool, now: SystemTime) -> Kept {
        let length = |text: &str| text.chars().count();
        let is_empty = words(&fact.about).is_empty() || words(&fact.what).is_empty() || words(&fact.is).is_empty();
        if is_empty || length(&fact.about) > NAME || length(&fact.what) > LABEL || length(&fact.is) > VALUE {
            return Kept::NotYourWords;
        }
        if let Some(what) = self.is_private(&fact) {
            return Kept::Private(what);
        }
        // The newest words count, so they are looked at first.
        let proofs = self.said.iter().enumerate().rev().filter_map(|(n, heard)| Some((n, self.proof(&fact, n, heard)?)));
        let best = proofs.min_by_key(|(n, proof)| (*proof, std::cmp::Reverse(*n)));
        if let Some((n, proof)) = best {
            if self.has_newer(&fact, n) {
                return Kept::NotYourWords;
            }
            let quote = self.said[n].text.clone();
            return match proof {
                Proof::Said => self.keep_fact(&fact, "you said it", &quote, now),
                Proof::Unsure => self.ask(Wish::Fact { fact, from: "you said it and then yes", quote }),
            };
        }
        // A flag alone is not enough: it may come from a fooled model. The user must have asked for it.
        if on_screen && self.asked_to_keep() {
            return self.ask(Wish::Fact { fact, from: "on the screen and you said yes", quote: String::new() });
        }
        Kept::NotYourWords
    }

    /// Whether this sentence of the user says it. None = it does not.
    fn proof(&self, fact: &About, n: usize, heard: &Heard) -> Option<Proof> {
        let said = words(&heard.text);
        let asks = is_question(&heard.text) && !matches!(lasting(&heard.text), Some(Lasting::About(_)));
        let values: Vec<_> = places(&fact.is, &said).into_iter().filter(|at| !is_denied(&said, at)).collect();
        if asks || values.is_empty() || words_of(&fact.is).is_empty() {
            return None;
        }
        let abouts = if fact.about == "me" {
            let me = |w: &crate::sentence::Word| matches!(w.key.as_str(), "i" | "my" | "me" | "mine" | "our" | "we" | "i'm" | "i've");
            said.iter().enumerate().filter(|(_, w)| me(w)).map(|(n, _)| n..n + 1).collect()
        } else {
            places(&fact.about, &said)
        };
        if abouts.is_empty() {
            return self.is_meant(&fact.about, n, &said).then_some(Proof::Unsure);
        }
        let is_clear = abouts.iter().any(|a| values.iter().any(|v| (a.end <= v.start || v.end <= a.start) && !is_about_another(&said, a, v)));
        let is_label = is_known_label(&fact.what) || words_of(&fact.what).iter().all(|w| words_of(&heard.text).contains(w));
        Some(if is_clear && is_label && heard.exact { Proof::Said } else { Proof::Unsure })
    }

    /// "She moved to Pune", shortly after a sentence about Priya. Or only the first name was said.
    fn is_meant(&self, about: &str, n: usize, said: &[crate::sentence::Word]) -> bool {
        const PRONOUNS: [&str; 13] = ["she", "he", "her", "his", "him", "they", "their", "them", "it", "its", "she's", "he's", "they're"];
        let named = |heard: &Heard| !places(about, &words(&heard.text)).is_empty();
        let by_pronoun = said.iter().any(|w| PRONOUNS.contains(&w.key.as_str())) && self.said[n.saturating_sub(NEAR)..n].iter().any(named);
        let first = words(about).first().map(|w| w.key.clone()).unwrap_or_default();
        let by_first_name = words(about).len() > 1 && said.iter().any(|w| w.key == first);
        by_pronoun || by_first_name
    }

    /// The user has said something newer about the same thing, so an old sentence proves nothing any more.
    fn has_newer(&self, fact: &About, n: usize) -> bool {
        let known = self.facts.iter().find(|f| same_key(f, fact) && !f.is.eq_ignore_ascii_case(&fact.is));
        known.is_some_and(|known| self.said.iter().rposition(|h| h.text == known.quote).is_some_and(|newer| newer > n))
    }

    fn asked_to_keep(&self) -> bool {
        self.said.iter().rev().take(3).any(|h| asks_to_keep(&h.text))
    }

    /// The model's version of what the user said. Only the user's own sentence is stored.
    fn propose_sentence(&mut self, text: &str, on_screen: bool, now: SystemTime) -> Kept {
        if let Some(what) = found(text) {
            return Kept::Private(what);
        }
        let Some(n) = self.said.iter().rposition(|heard| says_the_same(text, &heard.text)) else {
            return match about(text).filter(|_| on_screen && self.asked_to_keep()) {
                Some(fact) => self.propose_fact(About { what: label(&fact.what), ..fact }, true, now),
                None => Kept::NotYourWords,
            };
        };
        let Heard { text: said, exact } = self.said[n].clone();
        if let Some(kept) = self.hear_sentence(&said, exact, now) {
            return kept;
        }
        if is_question(&said) {
            return Kept::NotYourWords;
        }
        match about(&said) {
            Some(fact) => self.propose_fact(About { what: label(&fact.what), ..fact }, false, now),
            // The user did not say that it is meant for ever.
            None => self.ask(Wish::Rule { say: said }),
        }
    }

    // ------------------------------------------------------------ asking

    fn ask(&mut self, wish: Wish) -> Kept {
        let (private, card) = match &wish {
            Wish::Fact { fact, .. } => (self.is_private(fact), texts::may_i_keep(&fact.about, &fact.what, &fact.is)),
            Wish::Rule { say } => (found(say), texts::may_i_keep("", "", say.trim_end_matches(['.', '!']))),
        };
        if let Some(what) = private {
            return Kept::Private(what);
        }
        self.asked.retain(|a| a.card != card);
        self.asked.push(Asked { card: card.clone(), wish });
        let old = self.asked.len().saturating_sub(ASKED);
        self.asked.drain(..old);
        Kept::AskFirst { card }
    }

    /// The user heard the card of `AskFirst` and said yes, or answered "was that you?" with yes.
    pub fn confirm(&mut self, card: &str, now: SystemTime) -> Kept {
        if let Some(pending) = self.pending.take_if(|p| p.asked && p.question == card) {
            return self.accept(pending.text, now);
        }
        if !self.guide_question.is_empty() && self.guide_question == card {
            let guides = std::mem::take(&mut self.guides);
            self.guide_question.clear();
            return match recipe::accept_guides(&self.home, &guides) {
                Ok(()) => Kept::Stored("guides".into()),
                Err(_) => Kept::NotYourWords,
            };
        }
        if !self.on {
            return Kept::Off;
        }
        let Some(at) = self.asked.iter().position(|a| a.card == card) else { return Kept::NotYourWords };
        match self.asked.remove(at).wish {
            Wish::Fact { fact, from, quote } => self.keep_fact(&fact, from, &quote, now),
            Wish::Rule { say } => self.keep_rule(&say, now),
        }
    }

    /// The user said no. A changed `memory.md` gets its old cards back.
    pub fn refuse(&mut self, card: &str) {
        self.asked.retain(|a| a.card != card);
        if self.pending.take_if(|p| p.asked && p.question == card).is_some() {
            // Makes `save` write the cards that count.
            self.changes.push(Change::Forget(Vec::new()));
        }
        if self.guide_question == card {
            self.guide_question.clear();
        }
    }

    // ------------------------------------------------------------ keeping

    fn is_private(&self, fact: &About) -> Option<&'static str> {
        let sensitive = || (!self.sensitive && is_sensitive(&format!("{} {}", fact.what, fact.is))).then_some(SENSITIVE);
        // "Tiger" alone says nothing. "password is Tiger" does, and so does a card with the label "PIN".
        const SECRETS: [&str; 12] = ["password", "passwort", "passphrase", "passcode", "pin", "pwd", "cvv", "cvc", "otp", "secret", "token", "key"];
        let is_secret = words(&fact.what).iter().any(|w| SECRETS.contains(&w.key.as_str()));
        let whole = format!("{} is {}", fact.what, fact.is);
        let private = [&fact.is, &fact.about, &fact.what, &whole].into_iter().find_map(|text| found(text));
        private.or(is_secret.then_some("password")).or_else(sensitive)
    }

    fn keep_fact(&mut self, fact: &About, from: &str, quote: &str, now: SystemTime) -> Kept {
        if let Some(what) = self.is_private(fact) {
            return Kept::Private(what);
        }
        let fact = About { about: person(&fact.about), what: label(&fact.what), is: flat(&fact.is) };
        // One key, one value: the new one takes the place of the old one at once.
        let old = self.facts.iter().find(|f| same_key(f, &fact)).cloned();
        if let Some(old) = old.as_ref().filter(|old| old.is == fact.is) {
            self.newest = Some(old.id.clone());
            return Kept::Stored(old.id.clone());
        }
        let id = old.as_ref().map_or_else(|| self.next_id("f"), |old| old.id.clone());
        let card = Card::new(&id, &fact.about).with("what", &fact.what).with("is", &fact.is).with("from", from_line(from, quote, now));
        self.newest = Some(id.clone());
        self.change(Change::Put(card));
        match old {
            Some(old) => Kept::Replaced { old: old.is, new: fact.is },
            None => Kept::Stored(id),
        }
    }

    fn keep_rule(&mut self, say: &str, now: SystemTime) -> Kept {
        if let Some(what) = found(say) {
            return Kept::Private(what);
        }
        let new = rules::from_sentence("", say);
        let same = |old: &Rule| crate::fold::name(&old.say) == crate::fold::name(say) || (!new.touches.is_empty() && same_things(&old.touches, &new.touches));
        let old = self.own.text.cards.iter().filter_map(rule_of).find(same);
        if let Some(old) = old.as_ref().filter(|old| old.say == say) {
            self.newest = Some(old.id.clone());
            return Kept::Stored(old.id.clone());
        }
        let id = old.as_ref().map_or_else(|| self.next_id("r"), |old| old.id.clone());
        let card = rules::to_card(&Rule { id: id.clone(), ..new }).with("from", from_line("you said it", say, now));
        self.newest = Some(id.clone());
        self.change(Change::Put(card));
        match old {
            Some(old) => Kept::Replaced { old: old.say, new: say.into() },
            None => Kept::Stored(id),
        }
    }

    /// The user changed a card in Glider's own window, or made a new one there (`id` empty). `text` = its
    /// lines as in the file. Only the window may call this: it counts as the user's words at once.
    pub fn edit(&mut self, id: &str, text: &str, now: SystemTime) -> Kept {
        let read = crate::cards::read(&if text.trim_start().starts_with('[') { text.to_string() } else { format!("[{id}]\n{text}") });
        let Some(card) = read.cards.into_iter().next().filter(|c| read_card(c).is_some()) else { return Kept::NotYourWords };
        if let Some(what) = found(&card.whole()) {
            return Kept::Private(what);
        }
        let prefix = if card.get("say").is_some() { "r" } else { "f" };
        let id = if id.is_empty() { self.next_id(prefix) } else { id.to_string() };
        let card = by_hand(Card { id: id.clone(), ..card }, self.own.text.card(&id), now);
        self.newest = Some(id.clone());
        self.change(Change::Put(card));
        Kept::Stored(id)
    }

    fn next_id(&mut self, prefix: &str) -> String {
        self.highest += 1;
        format!("{prefix}-{}", self.highest)
    }

    fn change(&mut self, change: Change) {
        make(&change, &mut self.own.text);
        if let Some(pending) = &mut self.pending {
            make(&change, &mut pending.text);
        }
        self.changes.push(change);
        self.rebuild();
    }

    /// Reads the cards that count into rules and facts.
    fn rebuild(&mut self) {
        let cards = &self.own.text.cards;
        self.facts = cards.iter().filter_map(fact_of).collect();
        let mut rules: Vec<Rule> = cards.iter().filter_map(rule_of).collect();
        // A rule about Tom is also about Tom's address.
        for rule in &mut rules {
            let people: Vec<&str> = rule.touches.iter().filter_map(|t| t.strip_prefix("person ")).collect();
            let known = self.facts.iter().filter(|f| people.iter().any(|p| p.eq_ignore_ascii_case(&f.about)) && matches!(f.what.as_str(), "email" | "phone"));
            let more: Vec<String> = known.map(|f| format!("person {}", f.is)).collect();
            rule.touches.extend(more);
        }
        self.rules = rules;
        let pending = self.pending.iter().flat_map(|p| &p.text.cards);
        let highest = cards.iter().chain(pending).filter_map(|c| c.id.split_once('-')?.1.parse().ok()).max();
        self.highest = self.highest.max(highest.unwrap_or(0));
    }

    // ------------------------------------------------------------ files that somebody else changed

    /// Looks whether somebody else changed the files. Gives the question for the user, once: until the yes the
    /// old cards count.
    pub fn reread(&mut self) -> Option<String> {
        // A file that cannot be read right now, because an editor holds it, is read the next time.
        let _ = self.learned.reread();
        if self.own.is_changed() {
            self.look_at_disk().ok()?;
        }
        if let Some(pending) = self.pending.as_mut().filter(|p| !p.asked) {
            pending.asked = true;
            return Some(pending.question.clone());
        }
        let guides = recipe::unknown_guides(&self.home);
        if guides.is_empty() || guides == self.guides {
            return None;
        }
        let names: Vec<&str> = guides.iter().map(|(name, _)| name.as_str()).collect();
        self.guide_question = format!("Your own guide for {} was changed. Was that you?", names.join(" and "));
        self.guides = guides;
        Some(self.guide_question.clone())
    }

    fn look_at_disk(&mut self) -> std::io::Result<()> {
        let mut disk = self.own.read_disk()?.unwrap_or_default();
        // What was changed here meanwhile is not in that file yet.
        self.changes.iter().for_each(|change| make(change, &mut disk));
        self.pending = (!disk.says_the_same(&self.own.text)).then(|| pending(&self.own.text, disk));
        self.rebuild();
        Ok(())
    }

    /// The user said that the changes in the file are his own.
    fn accept(&mut self, text: Text, now: SystemTime) -> Kept {
        let old = std::mem::take(&mut self.own.text);
        let mut ids = HashSet::new();
        let mut cards = Vec::new();
        for card in text.cards {
            if old.cards.contains(&card) && ids.insert(card.id.clone()) {
                cards.push(card);
                continue;
            }
            let is_free = !card.id.is_empty() && card.id.contains('-') && ids.insert(card.id.clone());
            let id = if is_free { card.id.clone() } else { self.next_id(if card.get("say").is_some() { "r" } else { "f" }) };
            ids.insert(id.clone());
            let before = old.card(&id).cloned();
            cards.push(if read_card(&card).is_some() { by_hand(Card { id, ..card }, before.as_ref(), now) } else { card });
        }
        self.own.text = Text { top: text.top, cards, broken: text.broken.iter().map(|b| clean(b)).collect() };
        self.changes.push(Change::Forget(Vec::new()));
        self.rebuild();
        Kept::Stored("memory.md".into())
    }

    // ------------------------------------------------------------ forgetting

    /// Takes a card, or everything about a name, out of both files. Gives the words that also have to go out
    /// of the logs, the index, the kept results and the recipes.
    pub fn forget(&mut self, what: &str) -> Vec<String> {
        let what = flat(what);
        let small = what.to_lowercase();
        let all_about = ["everything about ", "all about ", "everything you know about ", "about "].iter().find_map(|start| small.starts_with(start).then(|| what[start.len()..].to_string()));
        let gone = match (&all_about, small.as_str()) {
            (Some(name), _) => self.forget_words(vec![without_article(name).to_string()]),
            (None, "" | "that" | "this" | "it" | "the last one") => self.newest.take().map_or(Vec::new(), |id| self.forget_card(&id)),
            (None, _) => match self.cards_for(&what) {
                Some(ids) => ids.iter().flat_map(|id| self.forget_card(id)).collect(),
                // Nothing stands on a card, but the logs may hold the name.
                None if words(&what).len() <= 3 && words(&what).iter().any(|w| w.big || w.key.contains('@')) => self.forget_words(vec![what]),
                None => Vec::new(),
            },
        };
        // Somebody who wants something gone does not want to wait for a quiet moment. If the disk refuses, the
        // change is still waiting, and the next `save` tells about it.
        let _ = self.save();
        gone
    }

    /// The cards that "forget Priya's email" or "forget the rule about Tom" means. A whole name on its own
    /// means everything about it, and is no single card.
    fn cards_for(&self, what: &str) -> Option<Vec<String>> {
        let has_id = |id: &str| id.eq_ignore_ascii_case(what);
        if self.own.text.card(what).is_some() || self.learned.rows().iter().any(|(id, _)| has_id(id)) {
            return Some(vec![what.to_string()]);
        }
        let wanted = words_of(what);
        let is_name = self.facts.iter().any(|f| f.about.eq_ignore_ascii_case(what)) || words(what).iter().all(|w| w.big);
        if wanted.is_empty() || is_name {
            return None;
        }
        let key = |f: &Fact| words_of(&format!("{} {} {}", f.about, f.what, spoken_label(&f.what)));
        let holds = |all: Vec<String>| wanted.iter().all(|w| all.contains(w));
        let facts = self.facts.iter().filter(|f| holds(key(f))).map(|f| f.id.clone());
        let rules = self.rules.iter().filter(|r| holds(words_of(&format!("rule {}", r.say)))).map(|r| r.id.clone());
        Some(facts.chain(rules).collect::<Vec<_>>()).filter(|ids| !ids.is_empty())
    }

    /// Takes one card out. Its sentence and, if nothing else can be meant by it, its value go everywhere.
    fn forget_card(&mut self, id: &str) -> Vec<String> {
        if self.learned.remove(id) {
            return Vec::new();
        }
        let Some(card) = self.own.text.card(id).cloned() else { return Vec::new() };
        let quote = fact_of(&card).map(|f| f.quote).or_else(|| rule_of(&card).map(|r| r.quote)).unwrap_or_default();
        let is_special = |value: &&str| value.chars().count() >= 5 && value.contains(|c: char| c.is_ascii_digit() || matches!(c, '@' | '\\' | '/'));
        let value = card.get("is").filter(is_special).map(str::to_string);
        self.change(Change::Remove(id.into()));
        let words: Vec<String> = value.into_iter().chain([quote]).filter(|w| !w.trim().is_empty()).collect();
        self.forget_heard(&words);
        words
    }

    fn forget_words(&mut self, mut names: Vec<String>) -> Vec<String> {
        names.retain(|n| !words_of(n).is_empty());
        if names.is_empty() {
            return names;
        }
        // Her number does not hold her name, but it is hers.
        let is_special = |value: &str| value.chars().count() >= 5 && value.contains(|c: char| c.is_ascii_digit() || c == '@');
        let hers = self.facts.iter().filter(|f| names.iter().any(|n| mentions(&f.about, n)) && is_special(&f.is)).map(|f| f.is.clone());
        let all: Vec<String> = names.iter().cloned().chain(hers).collect();
        self.change(Change::Forget(all.clone()));
        self.learned.forget(&all);
        self.forget_heard(&all);
        self.forget_ruins(&all);
        all
    }

    fn forget_heard(&mut self, gone: &[String]) {
        let holds = |text: &str| gone.iter().any(|w| mentions(text, w));
        self.said.retain(|h| !holds(&h.text));
        self.asked.retain(|a| !holds(&a.card));
    }

    /// Files that were set aside because they were damaged are forgotten as well.
    fn forget_ruins(&self, gone: &[String]) {
        for path in self.own.set_aside().into_iter().chain(self.known.set_aside()).chain(self.learned.set_aside()) {
            let text = std::fs::read(&path).map(|bytes| String::from_utf8_lossy(&bytes).into_owned()).unwrap_or_default();
            if gone.iter().any(|w| mentions(&text, w)) {
                // If it cannot be deleted now, the next "forget" tries again.
                let _ = std::fs::remove_file(path);
            }
        }
    }

    // ------------------------------------------------------------ reading

    /// The rules in force, also while memory is paused.
    pub fn rules(&self) -> &[Rule] {
        &self.rules
    }

    pub fn facts(&self) -> &[Fact] {
        if self.on { &self.facts } else { &[] }
    }

    /// The words of one card, for "Noted: …".
    pub fn line(&self, id: &str) -> Option<String> {
        let fact = self.facts.iter().find(|f| f.id == id).map(Fact::line);
        fact.or_else(|| self.rules.iter().find(|r| r.id == id).map(|r| r.say.clone()))
    }

    /// Facts whose key the user named in these words (2.5), as short lines.
    pub fn named_in(&self, words: &str) -> Vec<String> {
        let named = |f: &&Fact| f.about == "me" || mentions(words, &f.about);
        let named: Vec<&Fact> = self.facts().iter().filter(named).collect();
        // "Mail Priya" needs her address and not her birthday.
        let wanted = labels_in(words);
        let is_wanted = |f: &&&Fact| wanted.contains(&f.what.as_str()) || words_of(&f.what).iter().all(|w| words_of(words).contains(w));
        let exact: Vec<&Fact> = named.iter().filter(is_wanted).copied().collect();
        // Without a hint what is needed: everything about a name, if that is little.
        let others: Vec<&Fact> = named.into_iter().filter(|f| f.about != "me").collect();
        let shown = if exact.is_empty() && others.len() <= 3 { others } else { exact };
        let mut left = self.tuning.notes.0;
        let line = |f: &Fact| format!("{} (you said it on {})", f.line(), when::day(f.at, when::offset(f.at)));
        let fits = |line: &String| {
            let size = tokens(line);
            let fits = size <= left;
            left = left.saturating_sub(size);
            fits
        };
        shown.into_iter().map(line).take_while(fits).collect()
    }

    /// The bans of other days, for `Book::new`.
    pub fn bans(&self) -> Vec<Ban> {
        if self.on { self.learned.bans() } else { Vec::new() }
    }

    /// Writes new or changed bans down. `log` = `tasks/<name>/log.jsonl#58`. Only scopes that live longer
    /// than a task are written, and at most 2,000 cards. A ban with `seen` 0 is taken out: a win, or the
    /// user, has proven it wrong.
    pub fn learn(&mut self, bans: &[Ban], log: &str, _now: SystemTime) -> std::io::Result<()> {
        if !self.on || bans.is_empty() {
            return Ok(());
        }
        self.learned.learn(bans, log);
        self.learned.save()
    }

    /// The usual reaction time of an app: the time within which 95 of 100 effects came.
    pub fn usual_ms(&self, app: &str) -> Option<u32> {
        if self.on { self.learned.usual_ms(app) } else { None }
    }

    /// An effect came after so many milliseconds.
    pub fn reacted(&mut self, app: &str, ms: u32) {
        if self.on && !app.trim().is_empty() {
            self.learned.reacted(app, ms);
        }
    }

    /// One document for each card, for the index.
    pub fn docs(&self) -> Vec<Doc> {
        if !self.on {
            return Vec::new();
        }
        let facts = self.facts.iter().map(|f| {
            let key = format!("{} {}", f.about, f.what);
            Doc { id: f.id.clone(), kind: DocKind::Fact, key, place: String::new(), aim: String::new(), rest: f.is.clone(), at: f.at, checked: true }
        });
        let rules = self.own.text.cards.iter().filter_map(|c| Some((rule_of(c)?, read_from(c.get("from").unwrap_or_default()).at))).map(|(r, at)| {
            let named = |class: &str| r.touches.iter().filter_map(|t| t.strip_prefix(class)).collect::<Vec<_>>().join("; ");
            Doc { id: r.id, kind: DocKind::Rule, key: named("person "), place: named("app "), aim: r.say, rest: String::new(), at, checked: true }
        });
        facts.chain(rules).chain(self.learned.docs()).collect()
    }

    pub fn rows(&self) -> Vec<CardRow> {
        let row = |id: &str, kind: &str, text: String, from: &str| CardRow { id: id.into(), kind: kind.into(), text, from: from.into(), used: 0 };
        let own = self.own.text.cards.iter().map(|c| {
            let from = c.get("from").unwrap_or_default();
            match (rule_of(c), fact_of(c)) {
                (Some(r), _) => row(&c.id, if r.does == Does::Advice { "advice" } else { "rule" }, r.say, from),
                (_, Some(f)) => row(&c.id, "fact", f.line(), from),
                _ => row(&c.id, "damaged", cut(&c.whole(), 120), "memory.md"),
            }
        });
        let broken = self.own.text.broken.iter().map(|b| row("", "damaged", cut(b, 120), "memory.md"));
        let learned = self.learned.rows().into_iter().map(|(id, text)| row(&id, "learned", text, "measured"));
        own.chain(broken).chain(learned).collect()
    }

    /// Writes both files if something changed.
    pub fn save(&mut self) -> std::io::Result<()> {
        self.learned.save()?;
        if self.changes.is_empty() {
            return Ok(());
        }
        if self.own.is_changed() {
            self.look_at_disk()?;
        }
        // The copy first: a crash between the two only leads to a question.
        self.known.text = Text { top: TOP_KNOWN.into(), ..self.own.text.clone() };
        self.known.save()?;
        match &self.pending {
            // The user's own changes stay in the file until he has answered.
            Some(pending) => self.own.save_other(&pending.text)?,
            None => self.own.save()?,
        }
        self.changes.clear();
        Ok(())
    }
}

/// How well a sentence proves a fact. The better one is smaller.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Proof {
    Said,
    /// The value was said, but not clearly about this, or it was only heard by this PC.
    Unsure,
}

fn pending(old: &Text, new: Text) -> Pending {
    let changed = new.cards.iter().filter(|c| !old.cards.contains(c)).count();
    let deleted = old.cards.iter().filter(|c| new.card(&c.id).is_none()).count();
    let broken = new.broken.iter().filter(|b| !old.broken.contains(b)).count();
    let n = (changed + deleted + broken).max(1);
    let question = format!("Your memory file was changed: {n} {}. Was that you?", if n == 1 { "card" } else { "cards" });
    Pending { text: new, question, asked: false }
}

fn make(change: &Change, text: &mut Text) {
    match change {
        Change::Put(card) => text.put(card.clone()),
        Change::Remove(id) => {
            text.remove(id);
        }
        Change::Forget(gone) => {
            let holds = |text: &str| gone.iter().any(|w| mentions(text, w));
            text.cards.retain(|c| !holds(&c.whole()));
            text.broken.retain(|b| !holds(b));
            text.top = without(&text.top, gone);
        }
    }
}

// ---------------------------------------------------------------- cards

/// A card that code understands.
enum Known {
    Rule,
    Fact,
}

fn read_card(card: &Card) -> Option<Known> {
    rule_of(card).map(|_| Known::Rule).or_else(|| fact_of(card).map(|_| Known::Fact))
}

fn rule_of(card: &Card) -> Option<Rule> {
    rules::from_card(card)
}

fn fact_of(card: &Card) -> Option<Fact> {
    let line = |name: &str| card.get(name).map(str::trim).filter(|v| !v.is_empty());
    let (about, what, is) = (card.head.trim(), line("what")?, line("is")?);
    if about.is_empty() || card.get("say").is_some() {
        return None;
    }
    let from = read_from(card.get("from").unwrap_or_default());
    Some(Fact { id: card.id.clone(), about: about.into(), what: what.into(), is: is.into(), quote: from.quote, at: from.at })
}

/// `you said it, 20 Dec 2026, "Priya's mail is priya@example.com"`
fn from_line(from: &str, quote: &str, now: SystemTime) -> String {
    let day = when::day(now, when::offset(now));
    let quote = clean(&flat(quote)).replace('"', "'");
    if quote.is_empty() { format!("{from}, {day}") } else { format!("{from}, {day}, \"{quote}\"") }
}

struct From {
    quote: String,
    at: SystemTime,
}

fn read_from(text: &str) -> From {
    let quote = text.find('"').zip(text.rfind('"')).filter(|(a, b)| a < b).map(|(a, b)| text[a + 1..b].to_string());
    let before = &text[..text.find('"').unwrap_or(text.len())];
    let at = before.split(',').find_map(|part| when::read_day(part.trim(), when::offset(SystemTime::now())));
    From { quote: quote.unwrap_or_default(), at: at.unwrap_or(UNIX_EPOCH) }
}

/// A card that the user wrote or changed himself. Private things in it are taken out before it is saved.
fn by_hand(card: Card, before: Option<&Card>, now: SystemTime) -> Card {
    let mut card = Card { head: clean(&card.head), lines: card.lines.into_iter().map(|(name, value)| (name, clean(&value))).collect(), ..card };
    let is_new = |name: &str| before.is_none_or(|b| b.get(name) != card.get(name));
    let is_rule = card.get("say").is_some();
    // Only the sentence was changed, so what code made of the old one is wrong now.
    if is_rule && before.is_some() && is_new("say") && !is_new("does") && !is_new("touches") {
        card.lines.retain(|(name, _)| !name.eq_ignore_ascii_case("does") && !name.eq_ignore_ascii_case("touches"));
    }
    card.lines.retain(|(name, _)| !name.eq_ignore_ascii_case("from"));
    if is_rule && card.get("does").is_none() {
        let id = card.id.clone();
        if let Some(rule) = rule_of(&card) {
            let others = card.lines.iter().filter(|(name, _)| !["say", "touches", "does"].iter().any(|n| name.eq_ignore_ascii_case(n))).cloned();
            let mut made = rules::to_card(&Rule { id, ..rule });
            made.lines.extend(others);
            card = made;
        }
    }
    card.with("from", from_line("you wrote it", "", now))
}

fn same_things(a: &[String], b: &[String]) -> bool {
    a.len() == b.len() && a.iter().all(|x| b.iter().any(|y| x.eq_ignore_ascii_case(y)))
}

// ---------------------------------------------------------------- names and labels

/// One line with single spaces.
fn flat(text: &str) -> String {
    text.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

fn without_article(text: &str) -> &str {
    let text = text.trim().trim_end_matches(['.', '!', '?']);
    ["the ", "The "].iter().find_map(|a| text.strip_prefix(a)).unwrap_or(text)
}

fn person(about: &str) -> String {
    let bare = without_article(about);
    let bare = bare.strip_suffix("'s").or_else(|| bare.strip_suffix("’s")).unwrap_or(bare);
    if matches!(bare.to_lowercase().as_str(), "me" | "user" | "i" | "my" | "myself" | "owner") { "me".into() } else { bare.into() }
}

/// What people call the same thing. The first name stands on the card.
const LABELS: &[&[&str]] = &[
    &["email", "mail", "e-mail", "email address", "mail address", "e-mail address", "mail id", "email id"],
    &["phone", "phone number", "mobile", "mobile number", "cell", "telephone", "whatsapp", "contact number", "number"],
    &["address", "home address", "postal address"],
    &["birthday", "birth date", "date of birth", "bday"],
    &["city", "town", "lives in", "home town"],
    &["employer", "company", "works at", "workplace"],
    &["job", "profession", "role", "title"],
    &["folder", "directory", "place", "location", "path"],
    &["website", "site", "web page", "homepage", "url"],
    &["name", "full name"],
];
/// Labels that a model may use although the user said it in another way.
const PLAIN_LABELS: [&str; 24] = [
    "file", "language", "currency", "unit", "units", "colour", "color", "size", "time", "date", "nickname", "country", "school", "sister", "brother", "mother", "father", "wife", "husband", "boss", "friend",
    "team", "app", "format",
];

fn label(what: &str) -> String {
    let small = without_article(what).to_lowercase();
    LABELS.iter().find(|names| names.contains(&small.as_str())).map_or(small, |names| names[0].to_string())
}

fn is_known_label(what: &str) -> bool {
    LABELS.iter().any(|names| names[0] == what) || PLAIN_LABELS.contains(&what)
}

/// Every name of a label, so that "forget Priya's mail" finds the card `email`.
fn spoken_label(what: &str) -> String {
    LABELS.iter().find(|names| names[0] == what).map_or(String::new(), |names| names.join(" "))
}

/// Which labels a request needs: "call Priya" needs her number.
fn labels_in(words: &str) -> Vec<&'static str> {
    const NEEDED: [(&str, &[&str]); 4] = [
        ("email", &["mail", "email", "e-mail", "send", "write", "reply", "forward", "invite", "cc"]),
        ("phone", &["call", "phone", "ring", "text", "message", "whatsapp", "sms", "number"]),
        ("address", &["visit", "deliver", "address", "directions", "drive", "ship"]),
        ("birthday", &["birthday", "born"]),
    ];
    let said = self::words(words);
    NEEDED.iter().filter(|(_, by)| said.iter().any(|w| by.contains(&w.key.as_str()))).map(|(label, _)| *label).collect()
}

fn same_key(old: &Fact, new: &About) -> bool {
    label(&old.what) == label(&new.what) && crate::fold::name(&person(&old.about)) == crate::fold::name(&person(&new.about))
}

/// Whether the model's version rests on this sentence of the user: most of its words, and every number,
/// name with a sign in it, and address. What is stored is the user's sentence, so a wrong guess here can
/// never store something the user did not say.
fn says_the_same(version: &str, said: &str) -> bool {
    let is_own = |w: &&String| !matches!(w.as_str(), "user" | "want" | "prefer" | "like" | "lik" | "wish");
    let wanted: Vec<String> = words_of(version).iter().filter(is_own).cloned().collect();
    let there = words_of(said);
    let shared = wanted.iter().filter(|w| there.contains(w)).count();
    let said = words(said);
    let hard = words(version).into_iter().filter(|w| w.key.contains(|c: char| c.is_ascii_digit() || matches!(c, '@' | '\\' | '/')));
    let is_hard_there = hard.into_iter().all(|w| said.iter().any(|s| s.key == w.key));
    is_hard_there && shared * 5 >= wanted.len() * 3 && shared >= wanted.len().min(2) && shared > 0
}

#[cfg(test)]
#[path = "memory_tests.rs"]
mod tests;
