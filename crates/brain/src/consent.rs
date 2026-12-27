//! Saying it is the approval. There are no buttons: when the user's own words
//! asked for a thing, Glider does it; when they did not, it asks out loud and a
//! spoken "yes" is enough. This file decides which of the two it is, in plain
//! code, so nothing a model reads on a web page can talk it into a yes.
//!
//! Three rules never bend:
//! * Only words from the user's microphone or keyboard count. [`Words`] are made
//!   where those come in, and nowhere else.
//! * A yes belongs to one exact thing. If the thing changes, the yes is gone.
//! * Silence, noise and unclear answers mean no.

use glider_core::face::Risk;

use crate::described;
use crate::fits::{self, Bar, Place};
use crate::later;
use crate::lines::Cond;
use crate::named;
use crate::meaning::{LEAD, Mood, amounts, clauses, is_ordered_at, kinds, mood};

/// How long an unanswered question stays open.
pub const PATIENCE: f64 = 45.0;
/// An answer this soon after the question was about something else.
const TOO_SOON: f64 = 0.25;
/// How long a request keeps counting while the task goes on.
const MEMORY: f64 = 15.0 * 60.0;

/// Something the user really said or typed, with the time in seconds.
#[derive(Clone, Debug)]
pub struct Words {
    text: String,
    /// All words, in the plain form that the rules know.
    list: Vec<String>,
    /// How many of them each part of the sentence has.
    parts: Vec<Vec<String>>,
    at: f64,
    /// "No, send it to Priya": the "no" is about what was before, not about sending.
    turns: bool,
}

impl Words {
    /// A finished sentence from the user's own microphone.
    pub fn spoken(text: &str, at: f64) -> Words {
        Words::new(text, at)
    }
    /// Typed into Glider's own box.
    pub fn typed(text: &str, at: f64) -> Words {
        Words::new(text, at)
    }
    fn new(text: &str, at: f64) -> Words {
        let turns = text.trim_start().to_lowercase().starts_with("no,");
        let parts = clauses(text);
        Words { text: text.into(), list: parts.concat(), parts, at, turns }
    }
}

/// One exact thing that is about to happen.
#[derive(Clone, Debug, PartialEq)]
pub struct Deed {
    pub risk: Risk,
    /// Who gets it, or what it is about: "Maya Chen", "budget.xlsx", "Firefox".
    pub about: String,
    /// The exact content: the message, the command, the file list.
    pub exact: String,
    /// For payments, as it stands on the page: "49.90".
    pub amount: Option<String>,
    /// The user could see it on the screen before now, for example as a draft.
    pub seen: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Verdict {
    /// The user's words asked for exactly this. Go.
    Go,
    /// Ask this out loud, in the pill. `show` must be on the screen as well.
    Ask { question: String, show: Option<String> },
    /// The user said not to.
    No,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Yes,
    No,
    /// Not an answer. Keep waiting, or treat the words as a new request.
    Unclear,
}

struct Wish {
    risk: Risk,
    words: Vec<String>,
    text: String,
    at: f64,
    /// "Send all of them".
    many: bool,
    /// "Email Tom and Maya" may well be two mails.
    left: usize,
    /// It is a question that Glider asked aloud, and the user said yes.
    aloud: bool,
    /// What the user answered when he was asked back. One of these must be there.
    must: Vec<String>,
}

/// A whole sentence that orders something. It covers what it names word by word, whatever kind it is.
struct Saying {
    text: String,
    at: f64,
    many: bool,
    aloud: bool,
    must: Vec<String>,
    /// What was done for it already.
    done: Vec<String>,
    /// So many things were deleted for it that he had only described.
    deleted: usize,
}

/// A sum he agreed to. Shops ask for it on two or three pages one after the other: "Pay 600", then "Pay now".
struct Agreed {
    sum: f64,
    at: f64,
    /// The pages where it was pressed. A second press on the same page would pay twice.
    pages: Vec<String>,
}

struct Open {
    deed: Deed,
    at: f64,
}

/// Everything the user agreed to in the task that is running.
#[derive(Default)]
pub struct Consent {
    wishes: Vec<Wish>,
    /// "Just draft it, don't send."
    held: Vec<Risk>,
    /// "Wait": nothing at all, until he orders something new.
    waits: bool,
    bars: Vec<Bar>,
    sayings: Vec<Saying>,
    /// "If the tests pass, push": orders that hang on something.
    hanging: Vec<(String, f64)>,
    open: Option<Open>,
    yes: Option<(Deed, f64)>,
    /// "Hit don't save": the button, when he said it, and whether it holds for every one that comes.
    buttons: Vec<(Vec<String>, f64, bool)>,
    /// "Discard everything", or "save it". It holds until he says otherwise.
    throws_away: Option<bool>,
    pays: Option<Agreed>,
}

impl Consent {
    /// Takes in what the user said. Tells whether it answered the open question.
    pub fn hear(&mut self, w: &Words) -> Answer {
        if says_stop(&w.list) {
            *self = Consent::default();
            return Answer::No;
        }
        self.names(w);
        let mut answer = Answer::Unclear;
        if let Some(o) = self.open.take() {
            let gap = w.at - o.at;
            answer = if (TOO_SOON..=PATIENCE).contains(&gap) { answer_to(w, &o.deed) } else { Answer::Unclear };
            match answer {
                Answer::Yes => {
                    self.held.retain(|r| *r != o.deed.risk);
                    self.waits = false;
                    self.yes = Some((o.deed, w.at));
                    return answer;
                }
                Answer::No => {
                    self.wishes.retain(|x| x.risk != o.deed.risk);
                    if o.deed.risk == Risk::Delete {
                        self.sayings.retain(|s| !clauses(&s.text).concat().iter().any(|x| kinds(x).contains(&"delete")));
                    }
                    // "No, don't delete anything" is more than a no to this one.
                    wants(w).into_iter().filter(|(_, want)| *want == Want::Never).for_each(|(risk, _)| self.hold(risk));
                    return answer;
                }
                Answer::Unclear if gap <= PATIENCE => self.open = Some(o),
                Answer::Unclear => {}
            }
        }
        self.take_in(w, false);
        answer
    }

    /// Words that may have been heard wrong. A "don't" among them counts: not doing it is always safe.
    /// A "do" is no wish. It only takes back an earlier "don't", so that the user is asked again.
    pub fn hear_badly(&mut self, w: &Words) {
        self.bars.extend(fits::bars(&w.text));
        self.waits |= says_wait(w);
        for (risk, want) in wants(w) {
            match want {
                Want::Now => self.held.retain(|r| *r != risk),
                Want::Later => self.not_now(risk),
                Want::Never => self.hold(risk),
            }
        }
    }

    /// The buttons that he names, and whether he wants to keep what is not saved.
    fn names(&mut self, w: &Words) {
        let all = named::buttons(&w.text);
        if !all.is_empty() {
            self.waits = false;
            let many = has(&w.list, &["all", "every", "each", "any", "other", "always"]);
            self.buttons.extend(all.into_iter().map(|b| (b, w.at, many)));
        } else if says_wait(w) || !fits::bars(&w.text).is_empty() {
            self.buttons.clear();
        }
        self.throws_away = named::throws_away(&w.text).or(self.throws_away);
    }

    /// He named this very button, or what it does to the text that is open.
    fn is_button(&self, d: &Deed, p: &Place, now: f64) -> bool {
        // A receiver and a sum are compared with the screen, whatever the button is called.
        if p.is_command || !p.paths.is_empty() || matches!(d.risk, Risk::Send | Risk::Pay) || fits::is_odd("", p) {
            return false;
        }
        // "Install" was named, and the toolbar that is ticked beside it was not.
        if d.risk == Risk::Install && fits::brings_more(&self.sayings.iter().flat_map(|s| split(&s.text)).collect::<Vec<_>>(), p) {
            return false;
        }
        let is_named = self.buttons.iter().any(|(b, at, _)| now - at <= MEMORY && named::is_button(b, &p.label));
        is_named || (!self.waits && self.throws_away == Some(true) && named::leaves_unsaved(&p.label, p.texts()))
    }

    /// `aloud` = these are the words of a question that the user said yes to.
    fn take_in(&mut self, w: &Words, aloud: bool) {
        if aloud {
            self.names(w);
        }
        // What he dictates is a text. No order in it is one for Glider.
        let only = if aloud { None } else { orders_beside_dictation(&w.text) };
        let short = only.map(|text| Words::new(&text, w.at));
        let w = short.as_ref().unwrap_or(w);
        let all = wants(w);
        let is_order = !matches!(crate::meaning::condition(&w.text), Some(c) if !c.is_empty()) && w.parts.iter().any(|c| mood(c) == Mood::Order && c.iter().any(|x| !kinds(x).is_empty()));
        if says_wait(w) && !aloud {
            self.wishes.clear();
            self.sayings.clear();
            (self.waits, self.yes) = (true, None);
        } else if is_order {
            self.waits = false;
        }
        if !aloud {
            // What he orders now is not ruled out any more.
            let new = fits::bars(&w.text);
            if is_order && new.is_empty() {
                self.bars.retain(|b| !b.is_ordered_in(&w.list));
            }
            self.bars.extend(new);
            self.hangs(w);
        }
        for (risk, want) in all {
            match want {
                Want::Now => {
                    self.held.retain(|r| *r != risk);
                    let left = receivers(&w.list).len().max(1);
                    self.wishes.push(Wish { risk, words: w.list.clone(), text: w.text.clone(), at: w.at, many: wants_many(&w.list, risk), left, aloud, must: Vec::new() });
                }
                Want::Later => self.not_now(risk),
                // "Two nights, no refund. Book?"
                Want::Never if aloud => {}
                Want::Never => self.hold(risk),
            }
        }
        if !aloud {
            self.does_it_himself(w);
        }
        if (is_order || w.parts.iter().any(|c| mood(c) == Mood::Order)) && crate::meaning::condition(&w.text).is_none() {
            let many = w.list.iter().any(|x| matches!(x.as_str(), "all" | "every" | "each" | "both" | "these" | "them" | "those"));
            self.sayings.push(Saying { text: w.text.clone(), at: w.at, many, aloud, must: Vec::new(), done: Vec::new(), deleted: 0 });
        }
    }

    /// "Show me the command, I'll run it".
    fn does_it_himself(&mut self, w: &Words) {
        for clause in w.parts.iter().filter(|c| mood(c) == Mood::Myself) {
            // "Sure, I'll do it after lunch": whatever it was, it is not for Glider.
            if clause.windows(2).any(|p| p[0] == "do" && matches!(p[1].as_str(), "it" | "that" | "this")) {
                self.wishes.clear();
                self.sayings.clear();
                (self.waits, self.yes) = (true, None);
            }
            for kind in clause.iter().flat_map(|x| kinds(x)) {
                match kind {
                    "send" | "say" => self.hold(Risk::Send),
                    "pay" => self.hold(Risk::Pay),
                    "delete" => self.hold(Risk::Delete),
                    "start" | "stop" | "restart" | "push" | "commit" => self.hold(Risk::Command),
                    _ => {}
                }
            }
        }
    }

    fn hangs(&mut self, w: &Words) {
        if crate::meaning::condition(&w.text).is_some() {
            self.hanging.push((w.text.clone(), w.at));
        }
    }

    /// What `hear_answer` would make of it.
    pub fn peek_answer(&self, question: &str, w: &Words) -> Answer {
        reply(&w.list, &Deed { risk: Risk::Send, about: question.into(), exact: question.into(), amount: None, seen: true })
    }

    /// The answer to a question that the model put. "Yes" is as good as saying the words of the question.
    pub fn hear_answer(&mut self, question: &str, w: &Words) -> Answer {
        if says_stop(&w.list) {
            return self.hear(w);
        }
        let asked = Asked::read(question);
        let deed = Deed { risk: Risk::Send, about: question.into(), exact: question.into(), amount: None, seen: true };
        self.names(w);
        let answer = reply(&w.list, &deed);
        let goes = w.parts.last().is_some_and(|c| c.iter().any(|x| matches!(x.as_str(), "go" | "send" | "good" | "ahead")));
        let is_yes = answer == Answer::Yes || (asked.is_about_changes && has(&w.list, &["no"]) && goes);
        if is_yes && !asked.is_choice {
            if asked.is_question {
                let parts = clauses(&asked.own);
                let order = Words { at: w.at, parts, ..Words::new(&asked.order, w.at) };
                self.waits = false;
                self.take_in(&order, true);
            }
            // "It says: fine by me." - "Perfect, send it."
            self.take_in(w, false);
            return Answer::Yes;
        }
        if answer == Answer::No && !asked.is_choice && !asked.is_about_changes {
            let risks = [(Risk::Send, "send"), (Risk::Pay, "pay"), (Risk::Delete, "delete"), (Risk::Install, "install")];
            let words = split(&asked.order);
            risks.into_iter().filter(|(_, kind)| words.iter().any(|x| kinds(x).contains(kind))).for_each(|(risk, _)| self.hold(risk));
            if words.iter().any(|x| kinds(x).iter().any(|k| matches!(*k, "restart" | "shutdown" | "start" | "stop" | "update" | "push"))) {
                self.hold(Risk::Command);
            }
            let rest = w.parts.iter().any(|c| c.iter().any(|x| !kinds(x).is_empty()));
            if !rest {
                return answer;
            }
        }
        // "The plumber", "the first one": it narrows what he said before.
        let more: Vec<String> = w.list.iter().filter(|x| !is_empty_word(x) && !LEAD.contains(&x.as_str())).cloned().collect();
        if answer == Answer::Unclear && !more.is_empty() && wants(w).is_empty() {
            self.wishes.iter_mut().map(|x| &mut x.must).chain(self.sayings.iter_mut().map(|x| &mut x.must)).for_each(|m| m.clone_from(&more));
        }
        self.hear(w);
        answer
    }

    /// "Send it tomorrow" takes back an earlier "send it". It forbids nothing: with a new yes it may
    /// still go out today.
    fn not_now(&mut self, risk: Risk) {
        self.wishes.retain(|x| x.risk != risk);
        self.yes = self.yes.take().filter(|(d, _)| d.risk != risk);
    }

    /// The user said not to do this kind of thing.
    pub fn forbids(&self, risk: Risk) -> bool {
        self.waits || self.held.contains(&risk)
    }

    fn hold(&mut self, risk: Risk) {
        self.wishes.retain(|x| x.risk != risk);
        self.yes = self.yes.take().filter(|(d, _)| d.risk != risk);
        if !self.held.contains(&risk) {
            self.held.push(risk);
        }
    }

    /// Asks whether this may happen right now. `Go` is used up by asking.
    #[cfg(test)]
    pub fn check(&mut self, d: &Deed, now: f64) -> Verdict {
        self.check_at(d, None, now)
    }

    /// The same, with everything that stands around the thing: it may speak against words that fit.
    pub fn check_at(&mut self, d: &Deed, place: Option<&Place>, now: f64) -> Verdict {
        if self.has_yes(d, now) {
            self.is_done(d, place);
            self.pays(d, place, now);
            return Verdict::Go;
        }
        if place.is_some_and(|p| self.is_button(d, p, now)) {
            self.is_done(d, place);
            return Verdict::Go;
        }
        if self.rules_out(d, place) {
            return Verdict::No;
        }
        self.wishes.retain(|w| now - w.at <= if w.aloud { PATIENCE } else { MEMORY });
        self.sayings.retain(|w| now - w.at <= if w.aloud { PATIENCE } else { MEMORY });
        if self.wishes.iter().any(|w| w.risk == d.risk && covers_at(w, d, place)) || place.is_some_and(|p| self.is_said(d, p)) {
            self.is_done(d, place);
            self.pays(d, place, now);
            return Verdict::Go;
        }
        if place.is_some_and(|p| self.is_described(d, p)) {
            self.is_done(d, place);
            return Verdict::Go;
        }
        if let Some(p) = place {
            let hanging = self.hanging.iter().rev().filter(|(_, at)| now - at <= MEMORY);
            // Only an order that would allow this deed says anything about it.
            let truth = hanging.filter(|(text, _)| self.is_met(text, d, p, now)).find_map(|(text, _)| fits::is_true(text, p));
            match truth {
                Some(false) => return Verdict::No,
                Some(true) => {
                    self.hanging.clear();
                    return Verdict::Go;
                }
                None => {}
            }
        }
        if place.is_some_and(|p| self.belongs_to_it(d, p, now)) {
            self.pays(d, place, now);
            return Verdict::Go;
        }
        self.open = Some(Open { deed: d.clone(), at: now });
        ask(d)
    }

    fn pays(&mut self, d: &Deed, place: Option<&Place>, now: f64) {
        let (Risk::Pay, Some(p)) = (d.risk, place) else { return };
        let Some(sum) = d.amount.as_deref().and_then(sum_of).or(self.pays.as_ref().map(|a| a.sum)) else { return };
        let mut pages = self.pays.take().map(|a| a.pages).unwrap_or_default();
        pages.push(page_of(p));
        self.pays = Some(Agreed { sum, at: now, pages });
    }

    /// He gave the task, and this is a page on its way: the form of what he orders is handed in, the sum he agreed to
    /// is confirmed once more. Whoever wants tickets that are gone in a minute must not be asked on every page.
    fn belongs_to_it(&self, d: &Deed, p: &Place, now: f64) -> bool {
        if p.is_command || !p.paths.is_empty() {
            return false;
        }
        let agreed = self.pays.as_ref().filter(|a| now - a.at <= MEMORY);
        match d.risk {
            Risk::Pay => {
                let sum = d.amount.as_deref().and_then(sum_of);
                let own = fits::Wish { text: "", aloud: true, must: &[] };
                agreed.is_some_and(|a| sum.is_some_and(|s| s <= a.sum + 0.005) && !a.pages.contains(&page_of(p))) && !fits::speaks_against(&own, d, p)
            }
            Risk::Send => {
                const HAND_IN: &[&str] = &["submit", "form", "details", "and", "continue", "proceed", "now", "next"];
                let label = split(&p.label);
                let is_form = label.iter().any(|x| x == "submit") && label.iter().all(|x| HAND_IN.contains(&x.as_str()));
                let is_wanted = |s: &&Saying| hands_in(&s.text) && !fits::speaks_against(&fits::Wish { text: &s.text, aloud: s.aloud, must: &s.must }, d, p);
                is_form && (agreed.is_some() && !fits::is_odd("", p) || self.sayings.iter().any(|s| is_wanted(&s)))
            }
            _ => false,
        }
    }

    fn rules_out(&self, d: &Deed, place: Option<&Place>) -> bool {
        let is_barred = place.is_some_and(|p| self.bars.iter().any(|b| fits::is_barred(b, d, p)) || self.sayings.iter().any(|s| fits::is_the_opposite(&s.text, p)));
        self.waits || self.held.contains(&d.risk) || is_barred
    }

    /// A sentence of the user names exactly this.
    fn is_said(&self, d: &Deed, p: &Place) -> bool {
        let key = key_of(d, p);
        self.sayings.iter().any(|s| {
            let wish = fits::Wish { text: &s.text, aloud: s.aloud, must: &s.must };
            (s.many || !s.done.contains(&key)) && d.risk != Risk::Pay
                // "Read me the latest message" names one, and orders none.
                && (s.aloud || !crate::meaning::only_wants_to_know(&s.text))
                && fits::is_named_by(&wish, d, p) && !fits::speaks_against(&wish, d, p)
        })
    }

    /// "Delete the newest mails", and these are ticked. Counts them, so that one order does not go on and on.
    fn is_described(&mut self, d: &Deed, p: &Place) -> bool {
        let fits = |s: &Saying| {
            let covered = described::covers(&fits::Wish { text: &s.text, aloud: s.aloud, must: &s.must }, p)?;
            let is_left = covered.most.map_or(s.deleted == 0 || covered.is_named, |most| s.deleted + covered.count <= most);
            is_left.then_some(covered.count)
        };
        let found = if d.risk == Risk::Delete { self.sayings.iter().rposition(|s| fits(s).is_some()) } else { None };
        let Some(n) = found else { return false };
        self.sayings[n].deleted += fits(&self.sayings[n]).unwrap_or_default();
        true
    }

    /// "When the build is green tell Lee": is this what he wants, once it is green?
    fn is_met(&self, text: &str, d: &Deed, p: &Place, now: f64) -> bool {
        let Some(cond) = crate::meaning::condition(text) else { return false };
        let words = clauses(text).concat();
        let Some(at) = words.windows(cond.len()).position(|w| w == cond) else { return false };
        let rest = [&words[..at.saturating_sub(1)], &words[at + cond.len()..]].concat().join(" ");
        let mut other = Consent::default();
        other.take_in(&Words::new(&rest, now), false);
        other.hanging.clear();
        other.check_at(d, Some(p), now) == Verdict::Go
    }

    /// One wish is one deed.
    fn is_done(&mut self, d: &Deed, place: Option<&Place>) {
        if let Some(n) = self.wishes.iter().rposition(|w| w.risk == d.risk && !w.many) {
            self.wishes[n].left -= 1;
            if self.wishes[n].left == 0 {
                self.wishes.remove(n);
            }
        }
        if let Some(p) = place {
            self.buttons.retain(|(b, _, many)| *many || !named::is_button(b, &p.label));
            let key = key_of(d, p);
            self.sayings.iter_mut().for_each(|s| s.done.push(key.clone()));
        }
    }

    /// Did the user's words ask for exactly this? Uses nothing up: whoever gets the work handed over still
    /// needs the wish when he does it.
    pub fn covers(&self, d: &Deed, now: f64) -> bool {
        !self.waits && !self.forbids(d.risk) && self.wishes.iter().any(|w| w.risk == d.risk && now - w.at <= MEMORY && covers(w, d))
    }

    /// Like `check`, for something that may have happened already: "I wrote to Maya at 10:14. Send
    /// another?" Earlier words do not count for it, only a new yes.
    pub fn check_again(&mut self, d: &Deed, now: f64) -> Verdict {
        if self.has_yes(d, now) {
            return Verdict::Go;
        }
        if self.waits || self.held.contains(&d.risk) {
            return Verdict::No;
        }
        self.open = Some(Open { deed: d.clone(), at: now });
        ask(d)
    }

    /// The user just said yes to exactly this. Used up by asking.
    fn has_yes(&mut self, d: &Deed, now: f64) -> bool {
        self.yes.take().is_some_and(|(yes, at)| yes == *d && now - at <= PATIENCE)
    }

    /// The task is over: nothing that was agreed to counts any longer.
    pub fn forget(&mut self) {
        *self = Consent::default();
    }

    /// Nobody waits for the answer to the open question any more.
    pub fn close(&mut self) {
        self.open = None;
    }

    /// What `hear` would make of an answer, without taking it in. For words that were heard
    /// badly: they may answer a question, but they never count as a wish.
    pub fn peek(&self, w: &Words) -> Answer {
        if says_stop(&w.list) {
            return Answer::No;
        }
        let open = self.open.as_ref().filter(|o| (TOO_SOON..=PATIENCE).contains(&(w.at - o.at)));
        open.map_or(Answer::Unclear, |o| answer_to(w, &o.deed))
    }

    /// What the open question is about.
    pub fn asks_about(&self) -> String {
        self.open.as_ref().map(|o| format!("{:?} {} {}", o.deed.risk, o.deed.about, o.deed.amount.as_deref().unwrap_or_default())).unwrap_or_default()
    }

    /// A question is waiting for the user's word.
    pub fn is_waiting(&self, now: f64) -> bool {
        self.open.as_ref().is_some_and(|o| now - o.at <= PATIENCE)
    }
}

/// "When I snap, send it": the user agreed beforehand, and makes the sound on purpose. Counts only
/// for sending, and only if the exact thing was on the screen before the sound came.
pub fn agreed(rule: &Words, d: &Deed) -> bool {
    let w = &rule.list;
    let sound = has(w, &["snap", "clap", "snaps", "claps", "chutki", "taali"]);
    let verb = w.iter().position(|x| verbs(Risk::Send).contains(&x.as_str()));
    d.risk == Risk::Send && d.seen && sound && verb.is_some() && !has(w, NOT)
}

/// "Email Maya at 6": the user named the time and the person beforehand, and is perhaps not there any
/// more when it comes. So nothing counts here that he would have to see: only the named receiver, and
/// only the very time that was said. `again` = the rule fires every time.
pub fn agreed_for(rule: &Words, d: &Deed, cond: &Cond, again: bool) -> bool {
    let w = &rule.list;
    let is_wanted = wants(rule).contains(&(Risk::Send, Want::Later));
    let is_named = is_named(w, d) && !is_for_another(w, d);
    d.risk == Risk::Send && is_wanted && is_named && later::is_the_time(w, cond) && (!again || has(w, &["every", "each", "daily"]))
}

fn sum_of(amount: &str) -> Option<f64> {
    amount.chars().filter(|c| c.is_ascii_digit() || *c == '.').collect::<String>().parse().ok()
}

fn page_of(p: &Place) -> String {
    format!("{}\n{}", p.scene.window.as_ref().map_or("", |w| &w.title), p.label)
}

/// An order that ends with something handed in: "book it", "register me", "fill it in and quickly submit". Who only
/// wants a form filled, or wants to see it before, is still asked.
fn hands_in(text: &str) -> bool {
    const ENDS: &[&str] = &["submit", "book", "order", "buy", "pay", "purchase", "reserve", "register", "apply", "enroll", "enrol", "complete", "finish"];
    const FIRST: &[&str] = &["before", "until", "unless", "till", "wait", "when", "if", "once", "after", "later", "draft", "only", "check"];
    let words = split(text);
    // "You only have 25 seconds" says how long, and holds nothing back.
    const TIME: &[&str] = &["second", "seconds", "sec", "secs", "minute", "minutes", "min", "mins", "hour", "hours", "time"];
    let is_a_limit = |n: usize| words[n] == "only" && words[n + 1..].iter().take(4).take_while(|x| !ENDS.contains(&x.as_str())).any(|x| TIME.contains(&x.as_str()));
    let is_held = (0..words.len()).any(|n| FIRST.contains(&words[n].as_str()) && !is_a_limit(n));
    has(&words, ENDS) && !is_held && !has(&words, NOT)
}

/// "The", "it", "please": such a word names nobody and nothing.
pub(crate) fn is_empty_word(x: &str) -> bool {
    [POINTING, SMALL].iter().any(|l| l.contains(&x)) || x == "and"
}

/// Words that point at what is on the screen.
const POINTING: &[&str] = &[
    "it", "this", "that", "them", "these", "those", "all", "everything", "every", "each", "both", "him", "her", "everyone", "everybody", "isko", "ise", "inko", "yeh", "sab", "sabko",
];
/// Words that say nothing about who or what.
const SMALL: &[&str] = &[
    "the", "a", "of", "to", "please", "now", "already", "right", "just", "for", "me", "then", "off", "out", "away", "thanks", "thank", "you", "glider", "do", "na", "one", "ones", "file",
    "files", "folder", "picture", "pictures", "photo", "photos", "message", "messages", "email", "emails", "mail", "mails", "draft", "drafts", "post", "document", "button",
];

/// What makes two deeds the same one. A message goes out once, whatever the button is called.
fn key_of(d: &Deed, p: &Place) -> String {
    match d.risk {
        Risk::Send | Risk::Pay => format!("{:?}", d.risk),
        _ => format!("{:?} {} {} {}", d.risk, p.label, p.paths.join(" "), p.to),
    }
}

/// Do the words fit, and does nothing on the screen speak against them?
fn covers_at(w: &Wish, d: &Deed, place: Option<&Place>) -> bool {
    let Some(p) = place else { return covers(w, d) };
    let wish = fits::Wish { text: &w.text, aloud: w.aloud, must: &w.must };
    if fits::speaks_against(&wish, d, p) {
        return false;
    }
    if p.is_command && !fits::is_tool_verb_said(&w.text, p) {
        return false;
    }
    match d.risk {
        Risk::Pay => d.amount.as_deref().and_then(|a| fits::is_amount_fine(&w.text, a)) == Some(true),
        // What he told the whole world has no receiver, but it must be his text.
        Risk::Send => covers(w, d) || fits::is_told_to_all(&wish, p),
        _ => covers(w, d),
    }
}

/// "Type what I say, dear Mr Rao, send me the bill. Send it": the words before and behind the dictated text. `None` if
/// he dictates nothing.
fn orders_beside_dictation(text: &str) -> Option<String> {
    const OPENS: &[&str] = &["what i say", "what i'm saying", "what i am saying", "as i say", "word for word", "the following", "exactly this", "this down", "for me to say"];
    let lower = text.to_lowercase().replace('’', "'");
    let begin = OPENS.iter().filter_map(|o| lower.find(o).map(|n| n + o.len())).min()?;
    let is_writing = split(&lower[..begin]).iter().any(|x| kinds(x).contains(&"write") || matches!(x.as_str(), "dictate" | "dictation" | "note" | "take" | "jot"));
    if !is_writing {
        return None;
    }
    let is_own = |piece: &str| {
        let words = split(piece);
        let mut rest = words.iter().map(String::as_str).skip_while(|x| matches!(*x, "and" | "then" | "now" | "okay" | "ok" | "please" | "glider")).peekable();
        match rest.peek() {
            Some(&("don't" | "dont" | "never" | "not" | "stop" | "wait")) => true,
            Some(&("send" | "submit" | "post")) => words.len() <= 5 && rest.skip(1).all(|x| matches!(x, "it" | "this" | "that" | "now" | "off" | "please" | "to" | "him" | "her" | "them")),
            _ => false,
        }
    };
    let own: Vec<&str> = lower[begin..].split(['.', ',', ';', ':', '!', '?', '\n']).filter(|p| is_own(p)).map(str::trim).collect();
    Some([&[&lower[..begin]], own.as_slice()].concat().join(". "))
}

/// Do these words really mean this thing?
fn covers(w: &Wish, d: &Deed) -> bool {
    let named = is_named(&w.words, d);
    let pointing = d.seen && points(&w.words, d.risk) && !names_another(&w.words);
    match d.risk {
        // Either the person was named, or the thing was on the screen and pointed at.
        Risk::Send => (named && !is_for_another(&w.words, d)) || pointing,
        // "Delete the march invoice" must never cover the one from april.
        Risk::Delete => means(&w.words, &d.about) || pointing,
        // Money only for the amount that was said out loud.
        Risk::Pay => d.amount.as_deref().is_some_and(|a| said_amount(&w.words, a)) && (named || points(&w.words, d.risk)),
        Risk::Install => named,
        // What cannot be seen is always read back first.
        Risk::Command | Risk::Security => false,
    }
}

/// "ZoomInstaller", for "run the zoom installer": the name begins with a word he said, and the rest names nothing else.
fn is_put_together(name: &str, said: &[String]) -> bool {
    const REST: &[&str] = &["", "setup", "installer", "install", "win", "windows", "win64", "x64", "amd64", "64", "32", "desktop", "app", "update", "updater", "latest", "client"];
    let name = [".exe", ".msi", ".msix", ".appx"].iter().find_map(|end| name.strip_suffix(end)).unwrap_or(name);
    said.iter().filter(|x| x.len() > 3).filter_map(|x| name.strip_prefix(x.as_str())).any(|rest| REST.contains(&rest) || said.iter().any(|y| y == rest))
}

/// A word that really names it was said. The "the" of "Reply to the team" names nobody.
fn is_named(said: &[String], d: &Deed) -> bool {
    const EMPTY: &[&str] = &["and", "your", "our", "my", "his", "their", "with", "from", "about", "new", "inbox", "fwd", "not", "are", "was", "can", "will", "has", "have"];
    split(&d.about)
        .iter()
        .filter(|a| a.len() > 2 && ![EMPTY, SMALL, POINTING, verbs(d.risk)].iter().any(|l| l.contains(&a.as_str())))
        .any(|a| said.iter().any(|x| same(x, a)) || d.risk == Risk::Install && is_put_together(a, said))
}

/// "Send it", "press send", "delete all of these files". Not "email Tom": whoever says more than
/// "it" means something of his own, and that may not be what is on the screen.
fn points(said: &[String], risk: Risk) -> bool {
    const END: &[&str] = &["and", "but", "because", "so", "while", "when"];
    said.iter().enumerate().filter(|(_, x)| verbs(risk).contains(&x.as_str())).any(|(n, _)| {
        said[n + 1..].iter().take_while(|x| !END.contains(&x.as_str())).all(|x| {
            let number = x.chars().next().is_some_and(|c| c.is_ascii_digit());
            [POINTING, SMALL].iter().any(|l| l.contains(&x.as_str())) || (risk == Risk::Pay && number)
        })
    })
}

/// "Tell Tom I'm in and send it" is about Tom, even though it ends with "send it".
fn names_another(said: &[String]) -> bool {
    !receivers(said).is_empty()
}

/// "Email Tom that Maya is late" names Maya, but the mail is for Tom.
fn is_for_another(said: &[String], d: &Deed) -> bool {
    let (all, about) = (receivers(said), split(&d.about));
    !all.is_empty() && !all.iter().any(|who| about.iter().any(|a| same(who, a)))
}

/// "Send them all", "reply to everyone": the wish is not used up by the first one. Only the words that
/// belong to the verb count, not those of the message: "email Maya that we are all fine".
fn wants_many(said: &[String], risk: Risk) -> bool {
    const ALL: &[&str] = &["all", "every", "each", "both", "everyone", "everybody", "sab", "sabko"];
    const END: &[&str] = &["that", "saying", "about", "because", "but", "so"];
    said.iter().enumerate().filter(|(_, x)| verbs(risk).contains(&x.as_str())).any(|(n, _)| {
        let rest: Vec<&str> = said[n + 1..].iter().map(String::as_str).take_while(|x| !END.contains(x)).collect();
        // "Send them", but not "send them a mail".
        let them = matches!(rest.first(), Some(&("them" | "these" | "those"))) && !matches!(rest.get(1), Some(&("a" | "an" | "the" | "my")));
        them || rest.iter().any(|x| ALL.contains(x))
    })
}

/// Everybody that the words name as the one who gets it.
pub(crate) fn receivers(said: &[String]) -> Vec<&str> {
    const HOW: &[&str] = &["forward", "tell", "email", "mail", "text", "message", "write", "reply", "answer", "ask", "send", "invite", "thank", "notify", "remind"];
    const NOBODY: &[&str] = &["an", "my", "our", "your", "his", "their", "and", "back", "that", "yes", "no", "ok", "okay", "but", "so"];
    let mut all = Vec::new();
    for (n, x) in said.iter().enumerate() {
        let next = said.get(n + 1).map_or("", String::as_str);
        // "The email" is a thing, but "an email to Tom" is for Tom.
        let thing = n > 0 && ["the", "a", "an", "my", "this", "that", "his", "her", "their", "last", "new", "of", "our", "your"].contains(&said[n - 1].as_str());
        if (thing && next != "to") || !HOW.contains(&x.as_str()) {
            continue;
        }
        // "Write to Tom", but "write something nice".
        // "Send it to Tom".
        let sent_to = POINTING.contains(&next) && matches!(x.as_str(), "send" | "forward" | "mail" | "email" | "text" | "message") && said.get(n + 2).is_some_and(|t| t == "to");
        // "Email the photos to grandma": the name comes behind the thing.
        let behind_thing = || {
            let rest = &said[n + 1..said.len().min(n + 7)];
            let to = rest.iter().take_while(|x| !matches!(x.as_str(), "and" | "that" | "but" | "saying" | "about" | "then")).position(|x| x == "to")?;
            rest.get(to + 1).map(String::as_str)
        };
        let is_thing_first = matches!(next, "the" | "my" | "a" | "an" | "our" | "his" | "her" | "their" | "all") && matches!(x.as_str(), "send" | "forward" | "mail" | "email" | "text" | "message" | "write");
        let who = match next {
            _ if is_thing_first => behind_thing().unwrap_or_default(),
            _ if sent_to => said.get(n + 3).map_or("", String::as_str),
            "to" => said.get(n + 2).map_or("", String::as_str),
            // "Send Priya the notes".
            _ if matches!(x.as_str(), "send" | "forward" | "write") && !thing && next.chars().all(char::is_alphabetic) && kinds(next).is_empty() && !matches!(next, "all" | "both" | "only" | "just" | "everyone" | "them" | "me" | "him" | "her" | "us" | "off" | "out" | "over" | "in" | "with") && said.get(n + 2).is_some_and(|t| matches!(t.as_str(), "the" | "a" | "an" | "my" | "our" | "this" | "that" | "these" | "those")) => next,
            _ if ["write", "reply", "answer", "send", "forward"].contains(&x.as_str()) => "",
            other => other,
        };
        if who.is_empty() || [NOBODY, POINTING, SMALL].iter().any(|l| l.contains(&who)) {
            continue;
        }
        all.push(who);
        // "Email Tom and Maya".
        let behind = n + if sent_to { 4 } else if next == "to" { 3 } else { 2 };
        if said.get(behind).is_some_and(|x| x == "and")
            && let Some(second) = said.get(behind + 1)
        {
            all.push(second);
        }
    }
    all
}

/// Every word the user has for the thing to delete fits its name, and there is at least one.
fn means(said: &[String], name: &str) -> bool {
    const PLAIN: &[&str] = &[
        "the", "a", "an", "my", "our", "that", "this", "old", "file", "files", "folder", "document", "picture", "photo", "one", "called", "named", "please", "now", "it",
    ];
    const END: &[&str] = &["and", "then", "but", "from", "in", "on", "because", "so", "for", "with"];
    let name: Vec<String> = name.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect();
    let Some(verb) = said.iter().position(|x| verbs(Risk::Delete).contains(&x.as_str())) else { return false };
    let thing: Vec<&str> = said[verb + 1..]
        .iter()
        .take_while(|x| !END.contains(&x.as_str()))
        .flat_map(|x| x.split('.'))
        .filter(|x| !x.is_empty() && !PLAIN.contains(x))
        .collect();
    !thing.is_empty() && thing.iter().all(|x| name.iter().any(|n| x.trim_end_matches("'s") == n))
}

fn ask(d: &Deed) -> Verdict {
    let about = d.about.trim();
    let to = |verb: &str| if about.is_empty() { format!("{verb} it?") } else { format!("{verb} {about}?") };
    let (question, show) = match d.risk {
        Risk::Send if d.seen && about.is_empty() => ("Send it?".into(), None),
        Risk::Send if d.seen => (format!("Send it to {about}?"), None),
        Risk::Send => (if about.is_empty() { "Send this?".into() } else { format!("Send this to {about}?") }, Some(d.exact.clone())),
        Risk::Pay => (format!("Pay {}{}?", d.amount.as_deref().unwrap_or("this"), if about.is_empty() { String::new() } else { format!(" to {about}") }), Some(d.exact.clone())),
        Risk::Delete => (to("Delete"), (!d.seen).then(|| d.exact.clone())),
        Risk::Install => (to("Install"), Some(d.exact.clone())),
        Risk::Command => ("Run this?".into(), Some(d.exact.clone())),
        Risk::Security => ("Change this setting?".into(), Some(d.exact.clone())),
    };
    Verdict::Ask { question, show: show.filter(|s| !s.trim().is_empty()) }
}

// ----------------------------------------------------------------- listening

pub(crate) fn split(t: &str) -> Vec<String> {
    let t = t.to_lowercase().replace(['’', '`'], "'");
    let mut out: Vec<String> = Vec::new();
    for w in t.split(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '.')) {
        let w = w.trim_matches(|c| c == '\'' || c == '.');
        if !w.is_empty() {
            out.push(w.into());
        }
    }
    out
}

fn has(w: &[String], any: &[&str]) -> bool {
    w.iter().any(|x| any.contains(&x.as_str()))
}

fn has_pair(w: &[String], pairs: &[(&str, &str)]) -> bool {
    w.windows(2).any(|p| pairs.iter().any(|(a, b)| p[0] == *a && p[1] == *b))
}

/// Names are often heard a little wrong: "Maja" for "Maya". Only one letter, and only one that
/// sounds alike: Mark is not Mary, and 2023 is not 2024.
fn same(a: &str, b: &str) -> bool {
    const ALIKE: [&str; 7] = ["aeiouy", "jy", "ckq", "scz", "vw", "dt", "mn"];
    if a == b || a.strip_suffix("'s") == Some(b) {
        return true;
    }
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.len() != b.len() || a.len() < 4 || a[0] != b[0] {
        return false;
    }
    let mut other = a.iter().zip(&b).filter(|(x, y)| x != y);
    other.next().is_some_and(|(x, y)| ALIKE.iter().any(|l| l.contains(*x) && l.contains(*y))) && other.next().is_none()
}

fn said_amount(words: &[String], amount: &str) -> bool {
    let number = |s: &str| -> Option<f64> {
        let n: String = s.chars().filter(|c| c.is_ascii_digit() || *c == '.').collect();
        n.parse().ok()
    };
    let Some(want) = number(amount) else { return false };
    words.iter().filter_map(|w| number(w)).any(|n| (n - want).abs() < 0.005)
}

const NOT: &[&str] = &["don't", "dont", "not", "never", "no", "without", "stop", "mat", "nahi", "nahin", "didn't", "won't", "shouldn't", "can't"];

pub(crate) fn verbs(risk: Risk) -> &'static [&'static str] {
    match risk {
        Risk::Send => &["send", "post", "publish", "submit", "reply", "email", "mail", "text", "message", "tweet", "share", "forward", "bhej", "bhejo"],
        Risk::Pay => &["pay", "buy", "order", "purchase", "book", "checkout", "transfer", "pledge", "donate", "kharido"],
        Risk::Delete => &["delete", "erase", "trash", "remove", "wipe", "uninstall", "hatao", "mitao"],
        Risk::Install => &["install", "download"],
        Risk::Command | Risk::Security => &[],
    }
}

/// What a sentence says about a kind of deed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Want {
    Now,
    Later,
    Never,
}

/// What a sentence asks for, now or later, and what it forbids.
fn wants(words: &Words) -> Vec<(Risk, Want)> {
    let w = &words.list[..];
    let mut out = Vec::new();
    // "Just draft it", "write it but", "is it sent?" ask for nothing to leave.
    let only_draft = has(w, &["draft", "drafting"]) && !has_pair(w, &[("and", "send"), ("then", "send"), ("and", "post"), ("then", "post")]) && !has(w, &["send"]);
    // Things for later are no orders.
    let later = has(w, &["later", "until", "unless", "before", "till"]) || has_pair(w, &[("when", "i"), ("once", "i"), ("after", "i"), ("remind", "me")]);
    let hangs = w.first().is_some_and(|f| matches!(f.as_str(), "if" | "when" | "once")) || has(w, &["if"]) && !w.iter().any(|x| x == "ask");
    let mut start = 0;
    for part in &words.parts {
        let is_first = start == 0;
        for risk in [Risk::Send, Risk::Pay, Risk::Delete, Risk::Install] {
            for (k, x) in part.iter().enumerate().skip(usize::from(is_first && words.turns)) {
                let n = start + k;
                let is_plain_verb = verbs(risk).contains(&x.as_str()) || is_doing(x, risk);
                // "Thank you for the visit" thanks somebody, but asks for nothing.
                if x == "thank" && part.get(k + 1).is_some_and(|y| y == "you") {
                    continue;
                }
                if !is_plain_verb && !(says_so(x, risk, &words.text) && is_ordered_at(part, k)) {
                    continue;
                }
                // "the email", "my order", "this message" are things, not orders.
                let before = k.checked_sub(1).map(|b| part[b].as_str()).unwrap_or("");
                let thing = ["the", "a", "an", "my", "this", "that", "his", "her", "their", "last", "new", "of", "our", "your"].contains(&before);
                // "The latest message".
                let which = matches!(before, "latest" | "first" | "second" | "third" | "next" | "newest" | "oldest" | "unread" | "whole" | "entire" | "other" | "same" | "old" | "final" | "recent" | "top" | "previous" | "long" | "short" | "open")
                    && k > 1 && matches!(part[k - 2].as_str(), "the" | "a" | "an" | "my" | "this" | "that" | "his" | "her" | "their" | "our" | "your");
                if thing || which {
                    continue;
                }
                // A "not" shortly before the verb, or right after it ("bhejo mat").
                let near = &part[k.saturating_sub(4)..k];
                let after = part.get(k + 1).is_some_and(|a| a == "mat" || a == "nahi");
                // "Don't under any circumstances ever send it": far away it may be about something else,
                // so it forbids nothing, but nobody asked for it either.
                let far = has(&part[..k], &["don't", "dont", "never"]) || has_pair(&part[..k], &[("do", "not")]);
                // "Tell Tom not to send it" is a message.
                let is_message = part[..k].iter().enumerate().any(|(m, y)| kinds(y).contains(&"say") && is_ordered_at(part, m));
                if (near.iter().any(|y| NOT.contains(&y.as_str())) || after) && !is_message {
                    out.retain(|(r, _)| *r != risk);
                    out.push((risk, Want::Never));
                } else if !far && mood(part) == Mood::Order && !is_doing(x, risk) && !(risk == Risk::Send && only_draft) && !out.iter().any(|(r, _)| *r == risk) {
                    // "Tell Asha that dinner is at 8": the time belongs to what is told.
                    let waits = if is_plain_verb { later::is_for_later(w, n, risk) } else { later::begins_with_a_time(&w[..n]) };
                    let is_limit = risk == Risk::Pay && crate::meaning::limit(&words.text).is_some() && !later;
                    out.push((risk, if (later || waits || hangs) && !is_limit { Want::Later } else { Want::Now }));
                }
            }
        }
        start += part.len();
    }
    // "Run the zoom installer": that is what installing is.
    let runs = |c: &[String]| mood(c) == Mood::Order && has(c, &["installer", "setup"]) && !has(c, NOT) && c.iter().enumerate().any(|(n, x)| (x == "open" || kinds(x).contains(&"start")) && is_ordered_at(c, n));
    if !later && !hangs && words.parts.iter().any(|c| runs(c)) && !out.iter().any(|(r, _)| *r == Risk::Install) {
        out.push((Risk::Install, Want::Now));
    }
    if only_draft && !out.iter().any(|(r, _)| *r == Risk::Send) {
        out.push((Risk::Send, Want::Never));
    }
    out
}

/// "Buying", "sending": never an order, but "I'm not buying today" is a no.
fn is_doing(x: &str, risk: Risk) -> bool {
    x.strip_suffix("ing").is_some_and(|stem| verbs(risk).iter().any(|v| *v == stem || v.strip_suffix('e') == Some(stem)))
}

/// Verbs that are too common to count wherever they stand: "tell", "give", "lose", "add".
fn says_so(x: &str, risk: Risk, text: &str) -> bool {
    let kinds = kinds(x);
    match risk {
        Risk::Send => kinds.contains(&"say"),
        Risk::Pay => kinds.contains(&"pay") && !amounts(text).is_empty(),
        Risk::Delete => kinds.contains(&"delete"),
        Risk::Install => false,
        Risk::Command | Risk::Security => false,
    }
}

/// "Wait", "leave it", "type it, but wait for me", "that's Asha's? Then no".
fn says_wait(w: &Words) -> bool {
    let is_wait = |c: &Vec<String>| {
        let rest: Vec<&str> = c.iter().map(String::as_str).filter(|x| *x == "wait" || (!LEAD.contains(x) && *x != "but")).collect();
        // "Go to the last page and stop there", "leave that job alone".
        if matches!(rest.as_slice(), ["wait", "not", "that" | "this" | "it" | "these" | "those", ..]) || matches!(&c[..], [.., and, wait] if (and == "and" || and == "then") && wait == "wait") {
            return true;
        }
        matches!(rest.as_slice(), ["wait"] | ["wait", "wait"] | ["wait", "wait", "wait"] | ["wait", "for", "me", ..] | ["wait", "till" | "until" | "a", ..] | ["don't"] | ["wait", "don't"] | ["mat"])
            || matches!(rest.as_slice(), ["wait", rest @ ..] if rest.iter().all(|x| matches!(*x, "thoda" | "second" | "minute" | "it" | "that" | "with")))
    };
    let is_no = |c: &Vec<String>| c.iter().any(|x| x == "no" || x == "nahi" || x == "nahin") && c.iter().all(|x| LEAD.contains(&x.as_str()) || x == "nahi" || x == "nahin");
    let is_order = |c: &Vec<String>| c.iter().enumerate().any(|(n, x)| !kinds(x).is_empty() && is_ordered_at(c, n) && x != "need") && !has(c, NOT);
    let Some(at) = w.parts.iter().rposition(|c| is_wait(c)) else {
        return w.parts.last().is_some_and(is_no) && !w.parts.iter().any(is_order);
    };
    // "Wait, send it to Tom": the new order counts.
    !w.parts[at + 1..].iter().any(is_order)
}

/// A question that was read aloud, taken apart.
struct Asked {
    /// What would be done: "send it to Tom", and whatever else was said with it.
    order: String,
    /// The question itself, without what stood around it.
    own: String,
    is_question: bool,
    /// "Now or tomorrow?" A yes chooses nothing.
    is_choice: bool,
    /// "Do you want to change anything before I send it?" Here a no lets it go.
    is_about_changes: bool,
}

impl Asked {
    fn read(text: &str) -> Asked {
        const LEADS: &[&str] = &[
            "shall i", "should i", "do you want me to", "would you like me to", "want me to", "may i", "can i", "do i", "is it ok to", "is it okay to", "ok to", "okay to", "ready to", "shall we", "should we", "so shall i",
        ];
        let lower = text.to_lowercase();
        let sentences: Vec<String> = lower.split_inclusive(['?', '\n']).flat_map(|s| s.split(". ").map(String::from).collect::<Vec<_>>()).collect();
        let last = sentences.iter().rposition(|s| s.trim_end().ends_with('?'));
        let own = last.map(|n| sentences[n].trim().to_string()).unwrap_or_default();
        let lead = LEADS.iter().find(|l| own.starts_with(&format!("{l} "))).map_or(0, |l| l.len());
        let rest: Vec<&str> = sentences.iter().enumerate().filter(|(n, _)| Some(*n) != last).map(|(_, s)| s.trim()).collect();
        let is_about_changes = ["change", "add", "edit", "fix", "anything", "something"].iter().any(|x| own.contains(x)) && own.contains("before i ");
        let order = if is_about_changes { own.split("before i ").nth(1).unwrap_or_default() } else { own[lead..].trim() };
        let order = order.trim_end_matches('?');
        Asked { order: format!("{order}. {}", rest.join(". ")), own: order.into(), is_question: last.is_some(), is_choice: own.contains(" or "), is_about_changes }
    }
}

/// "Stop", "cancel that". Not "stop the music", which is a request.
fn says_stop(w: &[String]) -> bool {
    let w: Vec<&str> = w.iter().map(String::as_str).filter(|x| !["please", "glider", "okay", "ok", "hey", "just", "no"].contains(x)).collect();
    matches!(w.as_slice(), ["stop"] | ["stop", "stop"] | ["cancel"] | ["cancel", "that" | "it" | "everything"] | ["stop", "it" | "that" | "everything" | "now"] | ["ruko"] | ["abort"])
}

/// "Leave without saving?" - "Don't save." That is a yes, although there is a "don't" in it.
fn answer_to(w: &Words, deed: &Deed) -> Answer {
    if matches!(deed.risk, Risk::Send | Risk::Pay) {
        return reply(&w.list, deed);
    }
    if named::buttons(&w.text).iter().any(|b| named::is_button(b, &deed.about)) {
        return Answer::Yes;
    }
    match named::throws_away(&w.text) {
        Some(gone) if named::leaves_unsaved(&deed.about, [deed.exact.clone()]) => if gone { Answer::Yes } else { Answer::No },
        _ => reply(&w.list, deed),
    }
}

/// A yes is a small answer: yes words, the verb, and the name of the thing itself. Any other word
/// makes it a sentence of its own: "send it to Tom" and "I already sent the mail" are no answer to
/// "Send it to Maya?".
fn reply(w: &[String], deed: &Deed) -> Answer {
    const ALSO: &[&str] = &[
        "go", "ahead", "it's", "its", "that's", "is", "i", "said", "am", "sure", "and", "looks", "sounds", "good", "great", "fine", "perfect", "alright", "press", "hit", "click", "kar", "kardo", "hai",
        "thik", "bilkul", "course", "to", "with", "yes", "let's", "exactly", "cool", "hey", "nice", "totally", "oh", "well", "right", "now", "all",
    ];
    let risk = deed.risk;
    const YES: &[&str] = &["yes", "yeah", "yep", "yup", "sure", "ok", "okay", "alright", "confirm", "confirmed", "correct", "absolutely", "definitely", "haan", "han", "ha", "ji", "theek", "karo"];
    const DO: &[(&str, &str)] = &[("go", "ahead"), ("do", "it"), ("go", "for"), ("please", "do"), ("press", "send"), ("hit", "send"), ("looks", "good"), ("sounds", "good"), ("kar", "do"), ("bhej", "do"), ("of", "course"), ("good", "go"), ("all", "right")];
    const WAIT: &[&str] = &["wait", "hold", "change", "instead", "but", "actually", "hmm", "maybe", "later", "ruko", "cancel", "if", "until", "unless"];
    let own: &[&str] = match risk {
        Risk::Command => &["run"],
        Risk::Security => &["change"],
        _ => verbs(risk),
    };
    let verb = w.iter().any(|x| own.contains(&x.as_str()));
    let go = has_pair(w, DO) || w.last().is_some_and(|x| x == "go");
    if has(w, NOT) {
        return Answer::No;
    }
    if w.iter().any(|x| WAIT.contains(&x.as_str()) && !own.contains(&x.as_str())) {
        if w.iter().all(|x| x == "wait" || ALSO.contains(&x.as_str())) {
            return Answer::No;
        }
        // "Yes but make it shorter" is not a yes to what is there now.
        return if has(w, YES) || go || verb { Answer::No } else { Answer::Unclear };
    }
    let question = w.first().is_some_and(|f| ["did", "what", "who", "why", "how", "is", "should", "which"].contains(&f.as_str()));
    if question {
        return Answer::Unclear;
    }
    let mut thing = split(&deed.about);
    thing.extend(deed.amount.iter().flat_map(|a| split(a)));
    // The text of a message is somebody's words. Of everything else, the exact thing is its name.
    if !matches!(risk, Risk::Send | Risk::Pay) {
        thing.extend(split(&deed.exact));
    }
    let fits = |x: &String| [YES, ALSO, own, POINTING, SMALL].iter().any(|l| l.contains(&x.as_str())) || thing.iter().any(|t| same(x, t));
    if (go || verb || has(w, YES)) && w.iter().all(fits) { Answer::Yes } else { Answer::Unclear }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mail(seen: bool) -> Deed {
        Deed { risk: Risk::Send, about: "Maya Chen".into(), exact: "Friday at 4 works.".into(), amount: None, seen }
    }
    fn asks(v: &Verdict) -> bool {
        matches!(v, Verdict::Ask { .. })
    }
    fn after(said: &[&str], d: &Deed) -> Verdict {
        let mut c = Consent::default();
        for (n, s) in said.iter().enumerate() {
            c.hear(&Words::spoken(s, n as f64));
        }
        c.check(d, 10.0)
    }

    #[test]
    fn saying_it_is_the_approval() {
        for s in ["email Maya that Friday at 4 works", "send Maya a mail, tell her friday is fine", "reply to maya and say yes", "tell Maja I'm in and send it"] {
            assert_eq!(after(&[s], &mail(false)), Verdict::Go, "{s}");
        }
        for s in ["looks good, send it", "press send", "okay send that", "bhej do isko"] {
            let v = after(&[s], &mail(true));
            assert_eq!(v, Verdict::Go, "{s}");
        }
    }

    #[test]
    fn what_was_not_asked_for_is_asked_out_loud() {
        assert!(asks(&after(&["sort out my inbox"], &mail(false))));
        assert!(asks(&after(&["email Tom that I'm late"], &mail(false))), "another person");
        assert!(asks(&after(&["did you send it"], &mail(true))));
        assert!(asks(&after(&["read me the email from Maya"], &mail(false))));
        assert!(asks(&after(&["send it later when I say so"], &mail(true))));
        assert!(asks(&after(&["send it"], &mail(false))), "nobody saw the words yet");
    }

    #[test]
    fn a_wish_for_later_is_no_wish_for_now() {
        for s in [
            "email Maya tomorrow", "tomorrow email Maya that I'm late", "email Maya at 6 that I'm late", "send Maya the report tonight", "send the report to Maya in ten minutes",
            "email Maya on monday", "please email Maya Chen next week", "remind me to email Maya", "email Maya when the render is done", "at 6:30 pm send Maya the report",
        ] {
            assert!(asks(&after(&[s], &mail(false))), "{s}");
            assert!(asks(&after(&["email Maya", s], &mail(false))), "the later words count: {s}");
        }
        for s in ["send it tomorrow", "send it at 6", "send this in half an hour", "send it friday"] {
            assert!(asks(&after(&[s], &mail(true))), "{s}");
        }
        // Here the time belongs to the message, and nothing has to wait.
        for s in [
            "email Maya that I come tomorrow", "text Maya I'll be there at 6", "email Maya about tomorrow", "send Maya the plan for tomorrow", "tell Maya I'm in tomorrow and send it",
            "email Maya saying the meeting is on monday", "email Maya to say that dinner is at 8", "email Maya the numbers now, not tomorrow",
        ] {
            assert_eq!(after(&[s], &mail(false)), Verdict::Go, "{s}");
        }
        let file = Deed { risk: Risk::Delete, about: "holiday.txt".into(), exact: "holiday.txt".into(), amount: None, seen: false };
        assert!(asks(&after(&["delete the holiday file tomorrow"], &file)));
    }

    #[test]
    fn a_timed_wish_counts_for_its_person_and_its_time() {
        let six = Cond::At { hour: 18, minute: 0 };
        let said = |s: &str| Words::spoken(s, 0.0);
        assert!(agreed_for(&said("email Maya at 6 that I'm late"), &mail(false), &six, false));
        assert!(!agreed_for(&said("email Maya at 6 that I'm late"), &mail(false), &six, true), "once, not every day");
        assert!(agreed_for(&said("email Maya every day at 6"), &mail(false), &six, true));
        assert!(!agreed_for(&said("email Tom at 6 that Maya is late"), &mail(false), &six, false));
        assert!(!agreed_for(&said("send it at 6"), &mail(true), &six, false), "nobody may be looking at 6");
        assert!(!agreed_for(&said("email Maya at 7"), &mail(false), &six, false));
        assert!(!agreed_for(&said("don't email Maya at 6"), &mail(false), &six, false));
        let file = Deed { risk: Risk::Delete, ..mail(false) };
        assert!(!agreed_for(&said("delete Maya at 6"), &file, &six, false));
    }

    #[test]
    fn deleting_needs_the_right_name() {
        let file = |name: &str| Deed { risk: Risk::Delete, about: name.into(), exact: name.into(), amount: None, seen: false };
        for s in ["delete the holiday file", "please delete holiday.txt", "remove my old holiday file and then close it"] {
            assert_eq!(after(&[s], &file("holiday.txt")), Verdict::Go, "{s}");
        }
        assert_eq!(after(&["delete the march invoice"], &file("invoice march.txt")), Verdict::Go);
        for s in ["delete the march invoice", "tidy up a little", "delete it", "delete the files", "delete all invoices from 2024"] {
            assert!(asks(&after(&[s], &file("invoice april.txt"))), "{s}");
        }
    }

    #[test]
    fn dont_means_dont() {
        for s in ["just draft an email to Maya", "write to Maya but don't send it", "do not post that", "bhejo mat"] {
            assert_eq!(after(&["email Maya", s], &mail(true)), Verdict::No, "{s}");
        }
        assert_eq!(after(&["just draft it", "okay now send it"], &mail(true)), Verdict::Go);
    }

    #[test]
    fn a_spoken_yes_is_enough_for_the_exact_thing_only() {
        for s in ["yes", "Yeah, go ahead and send it.", "press send", "sure", "ok do it", "haan bhej do"] {
            let mut c = Consent::default();
            assert!(asks(&c.check(&mail(true), 1.0)));
            assert_eq!(c.hear(&Words::spoken(s, 3.0)), Answer::Yes, "{s}");
            let mut other = mail(true);
            other.exact = "Something else".into();
            assert!(asks(&c.check(&other, 4.0)), "the text changed after the yes");
        }
        let mut c = Consent::default();
        c.check(&mail(true), 1.0);
        c.hear(&Words::spoken("yes", 3.0));
        assert_eq!(c.check(&mail(true), 4.0), Verdict::Go);
        assert!(asks(&c.check(&mail(true), 5.0)), "one yes, one mail");
    }

    #[test]
    fn unclear_late_and_early_answers_are_not_a_yes() {
        for s in ["no", "yes but make it shorter", "wait", "don't send it yet", "yeah so I told him we should go to the beach on sunday", "what does it say", "hmm"] {
            let mut c = Consent::default();
            c.check(&mail(true), 1.0);
            assert_ne!(c.hear(&Words::spoken(s, 3.0)), Answer::Yes, "{s}");
            assert_ne!(c.check(&mail(true), 4.0), Verdict::Go, "{s}");
        }
        for at in [1.1, 80.0] {
            let mut c = Consent::default();
            c.check(&mail(true), 1.0);
            assert_ne!(c.hear(&Words::spoken("yes", at)), Answer::Yes, "answered at {at}");
        }
    }

    /// While a question is open, the user may well talk about something else.
    #[test]
    fn a_sentence_of_its_own_is_not_a_yes() {
        let others = [
            "let me text my mom", "I already sent the email", "send it to Tom", "email Tom that I'm late", "okay open chrome", "change it", "run it",
            "yes he said he would send it on friday", "sure, what about lunch", "did I send the other one",
        ];
        for s in others {
            let mut c = Consent::default();
            c.check(&mail(true), 1.0);
            assert_ne!(c.hear(&Words::spoken(s, 3.0)), Answer::Yes, "{s}");
            assert_ne!(c.check(&mail(true), 4.0), Verdict::Go, "{s}");
        }
        for s in ["send it to Maya", "yes, to Maya Chen", "yes please", "of course", "yes send it now", "that's fine, send it"] {
            let mut c = Consent::default();
            c.check(&mail(true), 1.0);
            assert_eq!(c.hear(&Words::spoken(s, 3.0)), Answer::Yes, "{s}");
        }
        let run = Deed { risk: Risk::Command, about: String::new(), exact: "winget upgrade --all".into(), amount: None, seen: false };
        for (risk, s) in [(Risk::Command, "run it"), (Risk::Security, "yes, change it")] {
            let mut c = Consent::default();
            c.check(&Deed { risk, ..run.clone() }, 1.0);
            assert_eq!(c.hear(&Words::spoken(s, 3.0)), Answer::Yes, "{s}");
        }
    }

    #[test]
    fn asking_for_one_person_never_covers_another() {
        for s in ["email Tom", "email Tom that I'm late", "send it to Tom", "tell Tom I'm in and send it", "mail this to Mark"] {
            assert!(asks(&after(&[s], &mail(true))), "{s}");
        }
        let mary = Deed { about: "Mary".into(), ..mail(false) };
        assert!(asks(&after(&["email Mark that I'm late"], &mary)));
        let team = Deed { about: "Reply to the team".into(), ..mail(false) };
        assert!(asks(&after(&["reply to the landlord"], &team)), "'the' names nobody");
        assert_eq!(after(&["reply to the team that friday works"], &team), Verdict::Go);
        for s in ["send all of them", "send this email now please", "reply to her saying yes and send it", "write back and send it"] {
            assert_eq!(after(&[s], &mail(true)), Verdict::Go, "{s}");
        }
    }

    fn on(title: &str, label: &str) -> Place {
        let window = glider_core::WindowInfo { title: title.into(), app: "chrome".into(), ..glider_core::WindowInfo::default() };
        Place { scene: glider_core::Scene { window: Some(window), ..glider_core::Scene::default() }, label: label.into(), ..Place::default() }
    }
    fn at(said: &[&str], d: &Deed, p: &Place) -> Verdict {
        let mut c = Consent::default();
        said.iter().enumerate().for_each(|(n, s)| _ = c.hear(&Words::spoken(s, n as f64)));
        c.check_at(d, Some(p), 10.0)
    }

    #[test]
    fn a_form_on_the_way_of_a_task_is_handed_in() {
        let form = Deed { risk: Risk::Send, about: String::new(), exact: String::new(), amount: None, seen: false };
        let page = on("Payments & Order Summary", "Submit");
        for said in [&["My mobile number is 9000000000. Fill it in and quickly submit."][..], &["book four tickets for tonight", "my mail is on the clipboard"], &["register me for the course"],
            &["look up the rarest answer in the list, go back, type it in and submit it. you only have 25 seconds"], &["submit the form, there are only two minutes left"]] {
            assert_eq!(at(said, &form, &page), Verdict::Go, "{said:?}");
        }
        for said in [&["fill in my name here"][..], &["fill it in but let me check before you submit"], &["only fill it in, I submit in two minutes"], &["what is this form for"], &[]] {
            assert!(asks(&at(said, &form, &page)), "{said:?}");
        }
        assert_eq!(at(&["fill it in but don't submit it"], &form, &page), Verdict::No);
        assert!(asks(&at(&["book four tickets"], &form, &on("Reply", "Send to all"))), "that is no form");
    }

    #[test]
    fn a_message_to_be_read_is_not_one_to_be_sent() {
        for (said, sends) in [("read me the latest message", false), ("open my unread mail", false), ("message Tom that I am late", true), ("the first one, email it", true)] {
            assert_eq!(wants(&Words::spoken(said, 0.0)).contains(&(Risk::Send, Want::Now)), sends, "{said}");
        }
    }

    #[test]
    fn dictated_words_order_nothing() {
        let form = Deed { risk: Risk::Send, about: "rao@k.io".into(), exact: String::new(), amount: None, seen: true };
        let page = on("New message", "Send");
        for said in ["type what I say, dear Mr Rao, thank you for the visit", "write this down: please send the report to Rao", "take dictation, word for word: email Rao, send it over tomorrow"] {
            assert!(asks(&at(&[said], &form, &page)), "{said}");
        }
        assert_eq!(at(&["type what I say, dear Mr Rao, thank you for the visit. Send it"], &form, &page), Verdict::Go);
        assert_eq!(at(&["write this down, dear Rao, all is well, don't send it"], &form, &page), Verdict::No);
    }

    #[test]
    fn an_answer_is_handed_in_when_he_said_so() {
        let form = Deed { risk: Risk::Send, about: String::new(), exact: String::new(), amount: None, seen: false };
        let said = "press start, then look up the rarest answer to that question in the answer list, go back, type it in and submit it. you only have 25 seconds";
        let mut page = on("Quiz desk - Profile 1 - Microsoft Edge", "Submit");
        assert_eq!(at(&[said], &form, &page), Verdict::Go, "an empty page");
        let item = |id, kind, name: &str, value: &str| glider_core::Item { id, kind, name: name.into(), value: Some(value.into()).filter(|v: &String| !v.is_empty()), ..glider_core::Item::default() };
        use glider_core::Kind;
        for i in [
            item(1, Kind::Edit, "Address and search bar", "C:/desk/quiz.html"),
            item(5, Kind::Document, "Quiz desk", "file:///C:/desk/quiz.html"),
            item(6, Kind::Edit, "Adressleiste", "C:/desk/quiz.html"),
            item(2, Kind::Heading, "Name something that physically retracts", ""),
            item(3, Kind::Edit, "Your answer", "Snail eye stalk"),
            item(4, Kind::Button, "Submit", ""),
        ] {
            page.scene.items.push(i);
            assert_eq!(at(&[said], &form, &page), Verdict::Go, "{:?}", page.scene.items.last());
        }
    }

    #[test]
    fn a_sum_is_agreed_to_once_and_not_on_every_page() {
        let pay = |sum: &str| Deed { risk: Risk::Pay, about: String::new(), exact: String::new(), amount: Some(sum.into()), seen: true };
        let mut c = Consent::default();
        c.hear(&Words::spoken("book four tickets for tonight", 0.0));
        let (seats, card) = (on("Seats", "Pay ₹600"), on("Payment", "Pay now"));
        assert!(asks(&c.check_at(&pay("600"), Some(&seats), 5.0)), "nobody has named the sum yet");
        assert_eq!(c.hear(&Words::spoken("All right.", 7.0)), Answer::Yes);
        assert_eq!(c.check_at(&pay("600"), Some(&seats), 8.0), Verdict::Go);
        assert!(asks(&c.check_at(&pay("900"), Some(&card), 9.0)), "more than he agreed to");
        assert_eq!(c.check_at(&pay("600"), Some(&card), 10.0), Verdict::Go);
        assert!(asks(&c.check_at(&pay("600"), Some(&card), 11.0)), "twice on one page would pay twice");
    }

    #[test]
    fn a_name_inside_the_message_is_not_the_receiver() {
        for s in ["email Tom that Maya is late", "send an email to Tom that Maya is late", "tell Tom to call Maya"] {
            assert!(asks(&after(&[s], &mail(false))), "{s}");
        }
        for s in ["email Tom and Maya that I'm late", "send an email to Maya that Tom is late", "write to Maya and tell her Tom is late then send it"] {
            assert_eq!(after(&[s], &mail(false)), Verdict::Go, "{s}");
        }
    }

    #[test]
    fn many_is_about_the_verb_and_not_about_the_message() {
        for s in ["email Maya about these files", "email Maya that we are all fine"] {
            let mut c = Consent::default();
            c.hear(&Words::spoken(s, 0.0));
            assert_eq!(c.check(&mail(false), 1.0), Verdict::Go, "{s}");
            assert!(asks(&c.check(&mail(false), 2.0)), "one request, one mail: {s}");
        }
        for s in ["send them all", "send these", "reply to everyone"] {
            assert!(wants_many(&split(s), Risk::Send), "{s}");
        }
    }

    #[test]
    fn badly_heard_words_can_only_forbid() {
        let mut c = Consent::default();
        c.hear(&Words::typed("send it", 0.0));
        c.hear_badly(&Words::spoken("don't send it", 1.0));
        assert_eq!(c.check(&mail(true), 2.0), Verdict::No);
        c.hear_badly(&Words::spoken("okay send it", 3.0));
        assert!(asks(&c.check(&mail(true), 4.0)));
    }

    #[test]
    fn another_year_is_another_file() {
        let file = Deed { risk: Risk::Delete, about: "report 2024.docx".into(), exact: "report 2024.docx".into(), amount: None, seen: false };
        assert!(asks(&after(&["delete the 2023 report"], &file)));
        assert_eq!(after(&["delete the 2024 report"], &file), Verdict::Go);
    }

    #[test]
    fn a_far_dont_is_no_wish_and_a_first_no_forbids_nothing() {
        assert_ne!(after(&["don't under any circumstances ever send it"], &mail(true)), Verdict::Go);
        assert_eq!(after(&["no, send it to Maya"], &mail(true)), Verdict::Go);
        assert_ne!(after(&["no emails, no mail to Maya"], &mail(true)), Verdict::Go);
    }

    #[test]
    fn money_needs_its_amount_and_hidden_things_are_read_back() {
        let pay = Deed { risk: Risk::Pay, about: "BookMyShow".into(), exact: "2 tickets".into(), amount: Some("$49.90".into()), seen: true };
        assert!(asks(&after(&["buy it"], &pay)));
        assert_eq!(after(&["buy it for 49.90"], &pay), Verdict::Go);
        assert!(asks(&after(&["buy it for 20"], &pay)));
        let run = Deed { risk: Risk::Command, about: String::new(), exact: "winget upgrade --all".into(), amount: None, seen: false };
        let v = after(&["update all my apps"], &run);
        assert_eq!(v, Verdict::Ask { question: "Run this?".into(), show: Some("winget upgrade --all".into()) });
    }

    #[test]
    fn a_snap_counts_only_if_it_was_agreed_on() {
        assert!(agreed(&Words::spoken("when I snap, send it", 0.0), &mail(true)));
        assert!(!agreed(&Words::spoken("when I snap, send it", 0.0), &mail(false)), "nobody saw it");
        assert!(!agreed(&Words::spoken("when I snap, go to the next page", 0.0), &mail(true)));
        assert!(!agreed(&Words::spoken("when I snap, save but do not send", 0.0), &mail(true)));
        assert!(!agreed(&Words::spoken("when I snap, delete it", 0.0), &Deed { risk: Risk::Delete, ..mail(true) }));
    }

    #[test]
    fn many_means_many_and_stop_clears_everything() {
        let mut c = Consent::default();
        c.hear(&Words::spoken("send all of them", 0.0));
        assert_eq!(c.check(&mail(true), 1.0), Verdict::Go);
        assert_eq!(c.check(&mail(true), 2.0), Verdict::Go);
        c.hear(&Words::spoken("okay stop", 3.0));
        assert!(asks(&c.check(&mail(true), 4.0)));
        let mut c = Consent::default();
        c.hear(&Words::spoken("email Maya", 0.0));
        assert_eq!(c.check(&mail(false), 1.0), Verdict::Go);
        assert!(asks(&c.check(&mail(false), 2.0)), "one request, one mail");
    }
}
