//! The record of one task and the rules of the gate (MIND.md 1.7 to 1.10). Pure: it is told the time, the
//! state of the screen and the answers of the PC.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, SystemTime};

use super::{Attempt, Ban, Class, Ending, May, Met, Need, Prints, Route, Scope, Sort, Sure, Try, Verdict};
use crate::cause::{self, Nature, covers, is_met, nature, opens, says, speaks_for};
use crate::find::mentions;
use crate::fold::{self, Lines, Print};
use crate::tuning::Tuning;

/// So many needs are looked up for one step at most, because the gate has 5 ms.
const PROBES: usize = 12;
/// A trouble that passes by itself is worth another try after so many seconds.
const PASSED_S: f64 = 60.0;
/// The same reading again and again without news waits so long in between.
const POLL_MS: u32 = 2_000;
/// So many readings in a row that say nothing new use up their route.
const NO_NEWS: usize = 3;
/// A step that comes closer to a number by the same bit each time may go on, if it gets there with so many more.
const SMALL_STEPS: f64 = 200.0;
/// How far back the record is searched for something that changed meanwhile.
const FAR_BACK: usize = 200;

/// The world is asked so often about a need that only an error text speaks for. A sleeping drive answers late.
const ASKS: u8 = 5;
/// A command that is run after each change, like a build or a test, fails many times on the way. It gets so
/// many times the usual number of new chances.
const RERUNS: u8 = 3;

/// The longest circle has half as many steps.
const TRAIL: usize = 16;

const TABLE: [Route; 11] = [
    Route::Program, Route::Link, Route::File, Route::Shell, Route::Control, Route::Menu, Route::Keys, Route::Mouse, Route::Web, Route::Other, Route::User,
];

/// One failed try, with the state in which it failed.
#[derive(Clone, Debug)]
struct Fail {
    before: Prints,
    text: u64,
    verdict: Verdict,
    need: Need,
    off: Option<f64>,
    at: f64,
    /// Its place in `Book::tried`.
    n: usize,
    /// The pause before the next try has been asked for.
    waited: bool,
    /// The world has said since then that the need is missing. Only after that a "yes" is news.
    missing: bool,
    /// The error without its numbers. Another error means that the change in between did something.
    error: u64,
}

/// "That was wrong": the user is not happy with what a step did.
#[derive(Clone, Debug)]
struct Wrong {
    words: String,
    way: String,
    text: u64,
    tool: bool,
    before: Prints,
    after: Prints,
}

impl Wrong {
    /// The same again. Another text, or the same button on another page, is something else.
    fn is(&self, next: &Try) -> bool {
        let is_there = |p: &Prints| (p.place, p.form) == (next.before.place, next.before.form);
        self.text == next.exact.text && (self.tool || is_there(&self.before) || is_there(&self.after))
    }

    /// Whether the user wants it now after all: he names it or says "again", and there is no "not" in it.
    fn is_wanted_again(&self, words: &str) -> bool {
        let words = words.to_lowercase().replace('\u{2019}', "'");
        let has = |all: &[&str]| all.iter().any(|w| mentions(&words, w));
        let name = self.way.split('"').nth(1).map(str::to_lowercase).filter(|n| !n.trim().is_empty());
        let is_named = has(&["again", "anyway", "after all"]) || name.is_some_and(|n| mentions(&words, &n));
        is_named && !words.contains("n't") && !has(&["not", "no", "never", "wrong", "without", "instead"])
    }

    fn why(&self) -> String {
        format!("the user said: {}", self.words)
    }
}

/// One act on one thing, however it was written.
#[derive(Clone, Debug)]
struct Act {
    route: Route,
    object: String,
    app: String,
    tool: bool,
    aim: String,
    way: String,
    /// Counted before the present run of failures. Otherwise each failure would buy itself another try.
    wins: u32,
    tries: u32,
    run: Vec<Fail>,
    /// How often a changed state has opened it again.
    lifts: u8,
    /// Tries of the last round.
    extra: u8,
    /// The user said no when he was asked.
    refused: Option<String>,
    /// The user did not want what it did. Holds until he wants it.
    wrong: Option<Wrong>,
    /// Nobody knows what came of it. The number says how much had been looked at by then.
    unknown: Option<u64>,
    /// Failures from before the last progress do not count as failed routes.
    counts: bool,
}

/// Something that must not go out twice.
#[derive(Clone, Debug)]
struct Out {
    is_known: bool,
    at: SystemTime,
    looks: u64,
    about: String,
}

/// Steps that never ran, as far as they are remembered.
const TURNED: usize = 12;

/// Why a step is kept out.
struct Closed {
    dead: bool,
    why: String,
    /// What code saw missing.
    need: Option<Need>,
}

fn rests(why: impl Into<String>) -> Closed {
    Closed { dead: false, why: why.into(), need: None }
}

/// A way that is closed or rests, for the page and the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClosedWay {
    pub way: String,
    pub why: String,
    /// "; opens when …", or empty.
    pub opens: String,
    /// Proven by code, not only seen.
    pub dead: bool,
}

/// A step that never ran, because code knew before that something is missing. Nobody has to run into a wall to
/// have it on the page.
#[derive(Clone, Debug)]
struct Turned {
    /// How many steps there were before it.
    n: usize,
    way: String,
    aim: String,
    app: String,
    need: Need,
}

/// Pure. Everything about "was this tried, may it run, what is still open".
#[derive(Clone, Debug)]
pub struct Book {
    tuning: Tuning,
    /// Known from other days, and the new ones of this task.
    bans: Vec<Ban>,
    /// The cards of the bans that were made in this task. Only these hold when nobody can check.
    own: HashSet<String>,
    /// Walls whose need was met the last time somebody asked. They stand again as soon as it is not.
    open_now: HashSet<String>,
    /// New walls that `add` has not handed out yet.
    fresh: Vec<Ban>,
    /// Failures whose need the world has not answered for yet, by their place in `tried`, and how often it
    /// was asked.
    unproven: Vec<(usize, u8)>,
    tried: Vec<Attempt>,
    acts: HashMap<u64, Act>,
    /// What each act was for, as soon as an `expect` told.
    aims: HashMap<u64, String>,
    sent: HashMap<String, Out>,
    lines: Lines,
    /// Whether anything read since the last step was new. None = nothing was read.
    news: Option<bool>,
    looks: u64,
    /// Every state of a screen that was ever seen, to know what is new.
    seen: HashSet<u64>,
    /// Apps in which numbers change while nobody acts.
    ticking: HashSet<String>,
    pairs: HashSet<u64>,
    /// The steps since something new happened. A step that is in here already goes round in a circle.
    stale: Vec<u64>,
    /// The last steps, new or not.
    trail: Vec<u64>,
    turned: Vec<Turned>,
    waits: HashMap<u64, u8>,
    /// Acts that have had their last round.
    rounds: HashSet<u64>,
    nos: u32,
    /// The usual reaction of an app in milliseconds.
    usual: HashMap<String, u32>,
    now: SystemTime,
    running: f64,
    /// Whether anybody has told the time since the last step.
    is_told: bool,
    /// The last step for which the model was told that the screen has changed since.
    warned: Option<u64>,
}

impl Book {
    pub fn new(t: Tuning, known: Vec<Ban>) -> Book {
        let bans = known.into_iter().map(|b| Ban { need: cause::tidy(b.need), ..b }).collect();
        Book {
            tuning: t,
            bans,
            own: HashSet::new(),
            open_now: HashSet::new(),
            fresh: Vec::new(),
            unproven: Vec::new(),
            tried: Vec::new(),
            acts: HashMap::new(),
            aims: HashMap::new(),
            sent: HashMap::new(),
            lines: Lines::default(),
            news: None,
            looks: 0,
            seen: HashSet::new(),
            ticking: HashSet::new(),
            pairs: HashSet::new(),
            stale: Vec::new(),
            trail: Vec::new(),
            waits: HashMap::new(),
            rounds: HashSet::new(),
            turned: Vec::new(),
            nos: 0,
            usual: HashMap::new(),
            now: SystemTime::UNIX_EPOCH,
            running: 0.0,
            is_told: false,
            warned: None,
        }
    }

    // ------------------------------------------------------------ what the keeper tells

    /// The time, before each `may`. `running` is the clock of `Attempt::at`, in seconds.
    pub fn clock(&mut self, now: SystemTime, running: f64) {
        self.now = now;
        self.running = self.running.max(running);
        self.is_told = true;
    }

    /// Within how many milliseconds an app shows 95 of 100 effects.
    pub fn reacts(&mut self, app: &str, ms: u32) {
        self.usual.insert(app.to_string(), ms);
    }

    /// Text that was read. True if a line in it was never seen before in this task (1.5, "nothing new").
    pub fn read(&mut self, text: &str) -> bool {
        let is_new = self.lines.news(text) > 0;
        self.looks += 1;
        self.news = Some(self.news.unwrap_or(false) || is_new);
        if is_new {
            self.stale.clear();
        }
        is_new
    }

    /// Code counted progress (4.6), or a new picture came. Circles start from zero.
    pub fn moved_on(&mut self) {
        self.looks += 1;
        self.stale.clear();
        self.nos = 0;
        self.acts.values_mut().for_each(|a| a.counts = false);
    }

    /// New words of the user. What he refused before may be asked about again. What he called wrong stays
    /// closed, unless these words want it.
    pub fn spoke(&mut self, words: &str) {
        for act in self.acts.values_mut() {
            act.refused = None;
            act.wrong = act.wrong.take().filter(|w| !w.is_wanted_again(words));
        }
        self.stale.clear();
        self.nos = 0;
    }

    /// "That was wrong": closes the last act in this task, with the user's words as the reason (1.9).
    pub fn wrong(&mut self, words: &str) {
        let Some(last) = self.tried.iter().rev().find(|a| a.what.exact.sort == Sort::Doing) else { return };
        let what = &last.what;
        let wrong = Wrong { words: words.trim().into(), way: what.way.clone(), text: what.exact.text, tool: what.exact.tool, before: what.before, after: last.after };
        if let Some(act) = self.acts.get_mut(&what.key()) {
            act.wrong = Some(wrong);
        }
    }

    /// The user's word: whatever rests by his own words may go again.
    pub fn allow(&mut self) {
        self.acts.values_mut().for_each(|a| (a.refused, a.wrong) = (None, None));
        self.stale.clear();
        self.nos = 0;
    }

    /// A step that must not happen twice was looked up: did it happen? Also for what the log knows from
    /// before a restart. `at` = when it went out.
    pub fn settle(&mut self, mark: &str, happened: Option<bool>, about: &str, at: SystemTime) {
        if happened == Some(false) {
            self.sent.remove(mark);
        } else {
            let out = Out { is_known: happened.is_some(), at, looks: self.looks, about: about.to_string() };
            self.sent.insert(mark.to_string(), out);
        }
    }

    // ------------------------------------------------------------ the gate

    /// `probe` answers whether a need is met now. It must not wait.
    pub fn may(&mut self, next: &Try, probe: &dyn Fn(&Need) -> Met) -> May {
        if next.exact.sort == Sort::Quiet {
            return May::Go { different: None };
        }
        self.prove(probe);
        if let Some(late) = self.late_effect(next) {
            return self.keep_out(next, late, probe);
        }
        if let Some(answer) = self.not_twice(next).or_else(|| self.not_known(next)) {
            return match answer {
                Ok(may) => may,
                Err(closed) => self.keep_out(next, closed, probe),
            };
        }
        let mut good_news = None;
        for rule in [Book::walls, Book::own_need] {
            match rule(self, next, probe) {
                Answer::Pass => {}
                Answer::Open(what) => good_news = Some(what),
                Answer::Wait(ms) => return May::Wait { ms },
                Answer::No(closed) => return self.keep_out(next, closed, probe),
            }
        }
        // A met need is reason enough. What failed for it has been struck out by now.
        match self.by_act(next, good_news.is_some()) {
            Answer::Wait(ms) => return May::Wait { ms },
            Answer::No(closed) => return self.keep_out(next, closed, probe),
            Answer::Open(what) => good_news = good_news.or(Some(what)),
            Answer::Pass => {}
        }
        if let Some(closed) = self.used_up(next).or_else(|| self.circle(next)) {
            return self.keep_out(next, closed, probe);
        }
        May::Go { different: good_news }
    }

    fn keep_out(&mut self, next: &Try, closed: Closed, probe: &dyn Fn(&Need) -> Met) -> May {
        self.nos += 1;
        let aim = self.aim_of(next);
        if let Some(need) = closed.need {
            self.turned.retain(|t| t.way != next.way);
            self.turned.push(Turned { n: self.tried.len(), way: next.way.clone(), aim: aim.clone(), app: next.app.clone(), need });
            self.turned.drain(..self.turned.len().saturating_sub(TURNED));
        }
        let go_back = self.nos >= 2 || self.failed_routes(&aim) >= 2;
        if go_back {
            // Said once. The next one needs new reasons.
            self.nos = 0;
            self.acts.values_mut().filter(|a| a.aim == aim).for_each(|a| a.counts = false);
        }
        let mut open = self.open_routes(&aim, &next.app, probe);
        // This very way is closed, even if the record knows it under another aim.
        open.retain(|r| *r != next.route || *r == Route::User);
        May::No { dead: closed.dead, why: closed.why, open, go_back }
    }

    fn aim_of(&self, next: &Try) -> String {
        self.aims.get(&next.key()).cloned().unwrap_or_else(|| next.aim.clone())
    }

    /// Asks the world about needs that so far only an error text speaks for.
    fn prove(&mut self, probe: &dyn Fn(&Need) -> Met) {
        // Two are enough for one step. The others get their turn at the next one.
        let mut later = Vec::new();
        for (n, asked) in self.unproven.split_off(self.unproven.len().saturating_sub(2)) {
            let Some(a) = self.tried.get_mut(n) else { continue };
            let (mut need, sure) = cause::proven(&a.need, probe);
            if sure != Sure::Proven {
                let answer = probe(&a.need);
                if answer == Met::NotKnown && asked < ASKS {
                    // It is still being looked up. Forgetting it now would leave the wall unknown for good.
                    later.push((n, asked + 1));
                }
                if nature(&a.need) == Nature::Passing || answer != Met::Yes {
                    continue;
                }
                // Nothing is missing there, so the error text has led us to the wrong reason.
                need = Need::NotKnown;
            }
            (a.need, a.sure) = (need.clone(), sure);
            let key = a.what.key();
            if let Some(fail) = self.acts.get_mut(&key).and_then(|act| act.run.iter_mut().find(|f| f.n == n)) {
                fail.need = need.clone();
            }
            if sure == Sure::Proven {
                self.build_wall(&need);
            }
        }
        // To the front, so that the ones that were never asked about come first.
        self.unproven.splice(0..0, later);
    }

    fn build_wall(&mut self, need: &Need) {
        if nature(need) == Nature::Passing && !matches!(need, Need::Free(_) | Need::Network(_)) {
            return;
        }
        let card = card(None, None, "", need);
        self.own.insert(card.clone());
        self.open_now.remove(&card);
        if let Some(old) = self.bans.iter_mut().find(|b| b.sure == Sure::Proven && b.need == *need) {
            // Known from another day, and now proven again.
            old.seen += 1;
            old.last = self.now;
            self.own.insert(old.card.clone());
            self.open_now.remove(&old.card);
            self.fresh.push(old.clone());
            return;
        }
        let ban = Ban { card, aim: None, route: None, object: String::new(), need: need.clone(), sure: Sure::Proven, scope: cause::scope(need, false), lifted: 0, seen: 1, wins: 0, last: self.now };
        self.bans.push(ban.clone());
        self.fresh.push(ban);
    }

    /// Rule 2: what may have been sent is looked up, what was sent needs a new yes.
    fn not_twice(&mut self, next: &Try) -> Option<Result<May, Closed>> {
        let out = self.sent.get(&next.mark()?)?;
        if !out.is_known && out.looks == self.looks {
            return Some(Err(rests("it may have been sent already, nobody knows. Look it up first, for example in the sent folder")));
        }
        let about = if out.about.is_empty() { next.way.clone() } else { out.about.clone() };
        Some(Ok(May::Ask { about, at: out.at }))
    }

    /// Rule 3: one look at what came of it, then it may go again.
    fn not_known(&mut self, next: &Try) -> Option<Result<May, Closed>> {
        let looks = self.looks;
        let act = self.acts.get_mut(&next.key())?;
        let since = act.unknown?;
        // Asked once is enough, or a game in a window that cannot be read would stand still.
        act.unknown = None;
        if looks > since {
            return None;
        }
        Some(match next.class {
            // The window is read again after a pause, and that is a look.
            Class::Plain => Ok(May::Wait { ms: 300 }),
            _ => Err(rests("nobody knows whether it worked the last time. Look first, then decide")),
        })
    }

    /// Rule 4, for everything that was proven missing, by whatever step.
    fn walls(&mut self, next: &Try, probe: &dyn Fn(&Need) -> Met) -> Answer {
        let (mut probes, mut met, mut found) = (0, Vec::new(), None);
        for (n, ban) in self.bans.iter().enumerate() {
            if ban.sure != Sure::Proven || ban.aim.is_some() || ban.route.is_some_and(|r| r != next.route) {
                continue;
            }
            let Some(mine) = next.needs.iter().find(|need| covers(&ban.need, need)) else { continue };
            // On another day a program may offer more than it did. A wrong option does no harm.
            if matches!(ban.need, Need::Offers { .. }) && self.is_old(ban) {
                continue;
            }
            let mut ask = |need: &Need| {
                probes += 1;
                if probes > PROBES { Met::NotKnown } else { probe(need) }
            };
            let speaks = speaks_for(&ban.need, mine);
            let is_closed = match ask(&ban.need) {
                Met::Yes => {
                    met.push(n);
                    false
                }
                // A folder further down may have rights of its own.
                Met::No => speaks || ask(mine) != Met::Yes,
                Met::NotKnown => speaks && self.own.contains(&ban.card) && !self.open_now.contains(&ban.card),
            };
            if is_closed {
                found = Some(n);
                break;
            }
        }
        let mut news = None;
        for n in met {
            let (card, need) = (self.bans[n].card.clone(), self.bans[n].need.clone());
            // The wall stays on record: what was shut once may be shut again, and then nobody has to run into it.
            if self.open_now.insert(card) {
                news = news.or_else(|| Some(is_met(&need)));
                self.strike_out(&need);
            }
        }
        match found {
            Some(n) => {
                let need = self.bans[n].need.clone();
                self.open_now.remove(&self.bans[n].card);
                self.missing(next, &need)
            }
            None => news.map_or(Answer::Pass, Answer::Open),
        }
    }

    fn is_old(&self, ban: &Ban) -> bool {
        let days = Duration::from_secs(u64::from(self.tuning.retest_days) * 86_400);
        !self.own.contains(&ban.card) && self.now.duration_since(ban.last).is_ok_and(|age| age >= days)
    }

    /// The need is met, so nothing that failed for it counts any more, for no act.
    fn strike_out(&mut self, need: &Need) {
        for act in self.acts.values_mut() {
            act.run.retain(|f| !covers(need, &f.need));
            if act.run.is_empty() {
                act.lifts = 0;
            }
        }
        self.waits.clear();
    }

    /// Something is missing now. What passes by itself is waited for, three times.
    fn missing(&mut self, next: &Try, need: &Need) -> Answer {
        if nature(need) == Nature::Passing {
            let waits = self.waits.entry(next.key()).or_default();
            if let Some(ms) = self.tuning.retry_ms.get(usize::from(*waits)) {
                *waits += 1;
                return Answer::Wait(*ms);
            }
            return Answer::No(rests(format!("{}, also after waiting; opens when {}", says(need), opens(need))));
        }
        Answer::No(Closed { dead: true, why: format!("{} (code checked)", says(need)), need: Some(need.clone()) })
    }

    /// Rule 4, for what this act failed for the last time, also when that was never proven.
    fn own_need(&mut self, next: &Try, probe: &dyn Fn(&Need) -> Met) -> Answer {
        let Some(last) = self.acts.get_mut(&next.key()).and_then(|a| a.run.last_mut()).filter(|f| f.verdict == Verdict::Failed) else { return Answer::Pass };
        let need = last.need.clone();
        if matches!(need, Need::NotKnown | Need::Wording | Need::Time | Need::Offers { .. }) {
            return Answer::Pass;
        }
        match probe(&need) {
            Met::Yes => {
                // "Free" a moment after "in use" may be true for a blink only, so such tries are still counted.
                if last.missing {
                    self.strike_out(&need);
                }
                Answer::Open(is_met(&need))
            }
            Met::No => {
                last.missing = true;
                self.missing(next, &need)
            }
            Met::NotKnown => Answer::Pass,
        }
    }

    /// Rules 5 to 8: what the record of this very act says.
    fn by_act(&mut self, next: &Try, is_met: bool) -> Answer {
        // A copy, because a pause is noted in the act itself. A run of failures is never long.
        let Some(act) = self.acts.get(&next.key()).cloned() else { return Answer::Pass };
        let act = &act;
        if let Some(why) = &act.refused {
            return Answer::No(rests(why.clone()));
        }
        if let Some(wrong) = act.wrong.as_ref().filter(|w| w.is(next)) {
            return Answer::No(rests(wrong.why()));
        }
        let Some(last) = act.run.last() else { return Answer::Pass };
        if act.extra > 0 {
            return Answer::Pass;
        }
        if next.exact.sort == Sort::Reading && last.verdict == Verdict::NothingNew {
            let is_soon = act.run.len() >= NO_NEWS && self.ms_since(last).is_some_and(|ms| ms < POLL_MS) && !last.waited;
            return if is_soon { self.pause(next, POLL_MS) } else { Answer::Pass };
        }
        if let Some(answer) = self.other_text(act, next) {
            return answer;
        }
        if nature(&last.need) == Nature::Passing {
            return self.passing(act, next, is_met);
        }
        let here = self.here(act, next);
        if here == 0 {
            // It did something each time, only not what was wanted. That is no dead button.
            if matches!(last.verdict, Verdict::Elsewhere | Verdict::OffBy) {
                return Answer::Pass;
            }
            if act.lifts >= self.most_lifts(act) {
                return Answer::No(rests(format!("{}, although something changed {} times", self.what_happened(act), act.lifts)));
            }
            return Answer::Open(self.what_changed(act, last, next));
        }
        if here >= self.allowed(act) {
            let unchanged = if act.tool { "nothing changed since" } else { "form unchanged" };
            return Answer::No(rests(format!("{}, {unchanged}", self.what_happened(act))));
        }
        // Slow is not dead: the first press gets its time before there is a second one.
        let patience = self.usual.get(&next.app).map_or(self.tuning.second_press_ms, |ms| self.tuning.settle(Some(*ms)));
        if last.verdict == Verdict::NoEffect && !last.waited && self.ms_since(last).is_some_and(|ms| ms < patience) {
            return self.pause(next, patience);
        }
        Answer::Pass
    }

    /// Waits for what is left of `ms` since the last try, once.
    fn pause(&mut self, next: &Try, ms: u32) -> Answer {
        let running = self.running;
        let Some(last) = self.acts.get_mut(&next.key()).and_then(|a| a.run.last_mut()) else { return Answer::Pass };
        last.waited = true;
        let gone = ((running - last.at).max(0.0) * 1000.0) as u32;
        Answer::Wait(ms.saturating_sub(gone).max(50))
    }

    /// None = nobody has told the time since then.
    fn ms_since(&self, last: &Fail) -> Option<u32> {
        self.is_told.then(|| ((self.running - last.at).max(0.0) * 1000.0) as u32)
    }

    /// The trouble goes away by itself: three more tries with growing pauses, then only now and then.
    fn passing(&mut self, act: &Act, next: &Try, is_met: bool) -> Answer {
        let (Some(last), tries) = (act.run.last(), act.run.iter().filter(|f| nature(&f.need) == Nature::Passing).count()) else { return Answer::Pass };
        let gone = self.ms_since(last).unwrap_or(0);
        if last.waited || f64::from(gone) >= PASSED_S * 1000.0 {
            return Answer::Pass;
        }
        match self.tuning.retry_ms.get(tries.saturating_sub(1)).copied() {
            Some(ms) if gone >= ms || is_met => Answer::Pass,
            Some(ms) => self.pause(next, ms),
            None => Answer::No(rests(format!("{}, {tries} times; opens when {}", says(&last.need), opens(&last.need)))),
        }
    }

    /// Rules 5 and 8: the same act with another text or number. None = the text says nothing here.
    fn other_text(&self, act: &Act, next: &Try) -> Option<Answer> {
        let last = act.run.last()?;
        let is_slip = |f: &&Fail| f.need == Need::Wording;
        if last.need == Need::Wording {
            if act.run.iter().filter(is_slip).any(|f| f.text == next.exact.text) {
                return Some(Answer::No(rests("exactly the same text was wrong before, write it another way")));
            }
            let wrong = distinct(act.run.iter().filter(is_slip).map(|f| f.text));
            let most = usize::from(self.tuning.wording.1);
            return Some(if wrong >= most { Answer::No(rests(format!("{wrong} different texts were all wrong"))) } else { Answer::Pass });
        }
        if next.exact.text == 0 || act.run.iter().any(|f| f.text == next.exact.text) {
            return None;
        }
        if last.verdict == Verdict::OffBy {
            return Some(match self.stuck(act, next) {
                true => Answer::No(rests("the number stopped coming closer, three times")),
                false => Answer::Pass,
            });
        }
        // Another text is another try, unless the reason has nothing to do with the text.
        let is_about_text = matches!(last.need, Need::NotKnown);
        let texts = distinct(act.run.iter().map(|f| f.text));
        let most = usize::from(if act.tool { self.tuning.wording.1 } else { self.tuning.lifts + 1 });
        is_about_text.then(|| if texts >= most { Answer::No(rests(format!("{}, with {texts} different texts", self.what_happened(act)))) } else { Answer::Pass })
    }

    /// Rule 8. Counts the newest tries that did not come clearly closer to the wanted number.
    fn stuck(&self, act: &Act, next: &Try) -> bool {
        let offs: Vec<f64> = act.run.iter().filter_map(|f| f.off).collect();
        let (mut best, mut without) = (f64::INFINITY, 0);
        for off in offs {
            let gain = best - off;
            // "+" comes closer by one each time. That is slow, but it gets there.
            let gets_there = next.exact.text == 0 && gain > 0.0 && off / gain <= SMALL_STEPS;
            without = if gain.is_infinite() || gain > 0.0 && off <= best * (1.0 - self.tuning.shrink) || gets_there { 0 } else { without + 1 };
            best = best.min(off);
        }
        without >= 3
    }

    /// How often the act failed in the state that is there now (rules 6 and 7).
    fn here(&self, act: &Act, next: &Try) -> usize {
        act.run.iter().filter(|f| self.is_same_state(act, f, next)).count()
    }

    fn is_same_state(&self, act: &Act, f: &Fail, next: &Try) -> bool {
        // Paging with a wish that does not come true is no repeat: the page is another one each time.
        if matches!(f.verdict, Verdict::Elsewhere | Verdict::OffBy) && !act.tool && f.before.all != next.before.all {
            return false;
        }
        if f.text != next.exact.text && !act.tool {
            return false;
        }
        let is_same_screen = act.tool || (f.before.spot, f.before.form) == (next.before.spot, next.before.form);
        // Steps elsewhere can repair what this one needs, and so can steps in the same window if it said an error.
        let any = act.tool || f.verdict == Verdict::Failed;
        is_same_screen && !self.did_something_since(f.n, next, any)
    }

    /// Whether another step has changed something since. `any` = also one in the same window.
    fn did_something_since(&self, n: usize, next: &Try, any: bool) -> bool {
        self.was_changed_since(n, next.key(), &next.app, any)
    }

    fn was_changed_since(&self, n: usize, key: u64, app: &str, any: bool) -> bool {
        let from = (n + 1).max(self.tried.len().saturating_sub(FAR_BACK));
        self.tried.get(from..).unwrap_or_default().iter().any(|a| {
            let is_good = matches!(a.verdict, Verdict::Worked | Verdict::Changed) && a.what.exact.sort == Sort::Doing;
            is_good && a.what.key() != key && (any || a.what.exact.tool || a.what.app != app)
        })
    }

    /// How often a changed state may open an act again.
    fn most_lifts(&self, act: &Act) -> u8 {
        if act.route == Route::Shell { self.tuning.lifts.saturating_mul(RERUNS) } else { self.tuning.lifts }
    }

    /// How often a tool has failed since anything else worked. A build that fails after each edit is not dead.
    fn fails_unchanged(&self, act: &Act) -> usize {
        let all = act.run.len();
        let Some(what) = act.run.first().and_then(|f| self.tried.get(f.n)).map(|a| &a.what) else { return all };
        if act.route != Route::Shell || all < self.allowed(act) {
            return all;
        }
        let key = what.key();
        act.run.iter().rev().take_while(|f| !self.was_changed_since(f.n, key, &what.app, true)).count()
    }

    /// How many tries one state allows.
    fn allowed(&self, act: &Act) -> usize {
        let Some(last) = act.run.last() else { return usize::MAX };
        // An error with a known reason is no matter of luck. It closes the same act on the same thing.
        if last.verdict == Verdict::Failed && !matches!(last.need, Need::NotKnown | Need::Front(_)) {
            return 1;
        }
        // It never worked, and changing something did not help either.
        if act.lifts > 0 && act.wins == 0 {
            return 1;
        }
        usize::from(self.tuning.tries(act.wins, act.tries))
    }

    fn what_happened(&self, act: &Act) -> String {
        let Some(last) = act.run.last() else { return "it did not work".into() };
        let error = self.tried.get(last.n).map_or("", |a| a.error.lines().next().unwrap_or_default());
        let times = match act.run.len() {
            1 => String::new(),
            2 => " twice".into(),
            n => format!(" {n} times"),
        };
        match (last.verdict, &last.need) {
            (Verdict::NoEffect, _) => format!("nothing happened{times}"),
            (Verdict::Elsewhere, _) => format!("something else happened{times}"),
            (Verdict::OffBy, _) => format!("the number was wrong{times}"),
            (_, Need::NotKnown) if !error.is_empty() => format!("it failed{times}: {}", crate::tuning::cut(error, 60)),
            (_, Need::NotKnown) => format!("it failed{times}"),
            (_, need) => says(need),
        }
    }

    /// One line for the model: what is different from the last time (rule 7).
    fn what_changed(&self, act: &Act, last: &Fail, next: &Try) -> String {
        let (was, is) = (last.before, next.before);
        let what = if !act.tool && was.spot != is.spot {
            "the control itself is in another state"
        } else if !act.tool && was.form != is.form {
            "a field or a tick in this window is different"
        } else if !act.tool && was.all != is.all && last.verdict != Verdict::NoEffect {
            "the window shows something else"
        } else {
            "another step has worked since"
        };
        what.into()
    }

    /// Rule 9: two spent acts of one route on the same thing for the same aim use the route up.
    fn used_up(&self, next: &Try) -> Option<Closed> {
        let own = self.acts.get(&next.key());
        if next.object.is_empty() || own.is_some_and(|a| a.extra > 0 || (a.wins > 0 && a.run.is_empty())) {
            return None;
        }
        let aim = self.aim_of(next);
        let is_spent = |(key, act): &(&u64, &Act)| {
            let same = **key != next.key() && act.route == next.route && act.object == next.object && act.app == next.app && act.aim == aim;
            same && act.extra == 0 && self.is_spent(act) && act.run.last().is_some_and(|f| self.is_still_so(act, f, next))
        };
        let spent = self.acts.iter().filter(is_spent).count();
        (spent >= 2).then(|| rests(format!("{spent} other tries on it with the same kind of step failed too")))
    }

    /// Like `is_same_state`, but for another act on the same thing.
    fn is_still_so(&self, act: &Act, f: &Fail, next: &Try) -> bool {
        (act.tool || (f.before.spot, f.before.form) == (next.before.spot, next.before.form)) && !self.did_something_since(f.n, next, act.tool || f.verdict == Verdict::Failed)
    }

    /// Whether an act has had all its tries. A slip or a passing trouble says nothing against a way.
    fn is_spent(&self, act: &Act) -> bool {
        let Some(last) = act.run.last() else { return false };
        match (last.verdict, nature(&last.need)) {
            (Verdict::NothingNew, _) => act.run.len() >= NO_NEWS,
            (Verdict::OffBy, _) => self.stuck_or_done(act),
            (_, Nature::Slip) => distinct(act.run.iter().filter(|f| f.need == Need::Wording).map(|f| f.text)) >= usize::from(self.tuning.wording.1),
            (_, Nature::Passing) => act.run.len() > self.tuning.retry_ms.len(),
            _ => {
                let is_alive = matches!(last.verdict, Verdict::Elsewhere | Verdict::OffBy);
                let state = |f: &Fail| (f.before.spot, f.before.form, f.text, if is_alive { f.before.all } else { 0 });
                let same = if act.tool { self.fails_unchanged(act) } else { act.run.iter().filter(|f| state(f) == state(last)).count() };
                same >= self.allowed(act) || act.lifts >= self.most_lifts(act)
            }
        }
    }

    fn stuck_or_done(&self, act: &Act) -> bool {
        let offs: Vec<f64> = act.run.iter().filter_map(|f| f.off).collect();
        let first = offs.first().copied().unwrap_or_default();
        offs.len() > 3 && offs[offs.len() - 3..].iter().all(|off| *off >= first * (1.0 - self.tuning.shrink))
    }

    /// Rule 10: A-B-A-B, and nothing new since. One step alone, again and again, is no circle.
    fn circle(&self, next: &Try) -> Option<Closed> {
        if next.exact.sort != Sort::Doing {
            return None;
        }
        let pair = pair(next);
        let goes_round = if next.exact.tool { self.is_rhythm(pair) } else { self.stale.contains(&pair) && self.stale.iter().any(|old| *old != pair) };
        goes_round.then(|| rests("these steps go round in a circle and nothing new comes of it"))
    }

    /// Whether a step would end the same row of steps for the second time. The state of a tool's world is
    /// not seen, so only an exact repetition counts there.
    fn is_rhythm(&self, pair: u64) -> bool {
        let row: Vec<u64> = self.trail.iter().copied().chain([pair]).collect();
        let is_twice = |n: usize| row.len() >= 2 * n && self.stale.len() >= n && row[row.len() - n..] == row[row.len() - 2 * n..row.len() - n];
        (2..=TRAIL / 2).any(|n| is_twice(n) && row[row.len() - n..].iter().any(|p| *p != pair))
    }

    // ------------------------------------------------------------ after a step

    /// Returns bans that are new or changed, to be written down.
    pub fn add(&mut self, mut a: Attempt) -> Vec<Ban> {
        if a.what.exact.sort == Sort::Quiet {
            return Vec::new();
        }
        self.running = self.running.max(a.at);
        self.is_told = false;
        self.look_closer(&mut a);
        self.remember_sent(&a);
        self.follow_circle(&a);
        self.news = None;
        let key = a.what.key();
        if is_told(&a.what) {
            self.aims.insert(key, a.what.aim.clone());
        }
        let n = self.tried.len();
        if a.verdict == Verdict::Failed && a.sure != Sure::Proven && !matches!(a.need, Need::NotKnown | Need::Wording | Need::Time) {
            self.unproven.push((n, 0));
        }
        if a.verdict == Verdict::Failed && a.sure == Sure::Proven {
            self.build_wall(&a.need);
        }
        let out = self.count(&a, n);
        self.tried.push(a);
        self.fresh.drain(..).chain(out).collect()
    }

    /// What only the record can tell: a reading without news, and a clock that ticks beside a dead button.
    fn look_closer(&mut self, a: &mut Attempt) {
        let is_plain = a.verdict == Verdict::Changed;
        if is_plain && a.what.exact.sort == Sort::Reading && self.news == Some(false) {
            a.verdict = Verdict::NothingNew;
        }
        let (was, is) = (a.what.before, a.after);
        let only_numbers = was.all != is.all && (was.words, was.form, was.place) == (is.words, is.form, is.place);
        if is_plain && !a.what.exact.tool && only_numbers && self.ticking.contains(&a.what.app) {
            a.verdict = Verdict::NoEffect;
        }
    }

    fn remember_sent(&mut self, a: &Attempt) {
        let Some(mark) = a.what.mark() else { return };
        let is_known = match a.verdict {
            Verdict::Failed | Verdict::Refused | Verdict::AlreadyTrue => return,
            Verdict::Unknown | Verdict::BrokenOff => false,
            _ => true,
        };
        self.sent.insert(mark, Out { is_known, at: self.now, looks: self.looks, about: a.what.about.clone() });
    }

    fn follow_circle(&mut self, a: &Attempt) {
        if a.what.exact.sort != Sort::Doing || a.verdict == Verdict::BrokenOff {
            return;
        }
        let pair = pair(&a.what);
        // Where numbers run by themselves they are no news.
        let state = if self.ticking.contains(&a.what.app) { a.after.words } else { a.after.all };
        self.seen.insert(if self.ticking.contains(&a.what.app) { a.what.before.words } else { a.what.before.all });
        let is_new_state = !a.what.exact.tool && self.seen.insert(state);
        let is_new_pair = self.pairs.insert(pair);
        // Something changed that no fingerprint holds: only a picture can have told it.
        let is_new_picture = a.verdict == Verdict::Changed && !a.what.exact.tool && a.after.all == a.what.before.all;
        if is_new_state || is_new_pair || is_new_picture || self.news == Some(true) {
            self.stale.clear();
        } else {
            self.stale.push(pair);
        }
        self.trail.push(pair);
        let old = self.trail.len().saturating_sub(TRAIL);
        self.trail.drain(..old);
    }

    /// Wins and failures of the act. Gives the bans that this changes.
    fn count(&mut self, a: &Attempt, n: usize) -> Vec<Ban> {
        let looks = self.looks;
        let aim = a.what.aim.clone();
        let key = a.what.key();
        let act = self.acts.entry(key).or_insert_with(|| Act {
            route: a.what.route,
            object: a.what.object.clone(),
            app: a.what.app.clone(),
            tool: a.what.exact.tool,
            aim: aim.clone(),
            way: a.what.way.clone(),
            wins: 0,
            tries: 0,
            run: Vec::new(),
            lifts: 0,
            extra: 0,
            refused: None,
            wrong: None,
            unknown: None,
            counts: true,
        });
        act.unknown = None;
        if is_told(&a.what) {
            act.aim = aim;
        }
        match a.verdict {
            Verdict::Worked | Verdict::Changed => return self.win(a, key),
            Verdict::AlreadyTrue | Verdict::BrokenOff => return Vec::new(),
            Verdict::Unknown => act.unknown = Some(looks),
            Verdict::Refused => act.refused = Some("the user said no to it".into()),
            _ => return self.fail(a, n, key),
        }
        Vec::new()
    }

    fn win(&mut self, a: &Attempt, key: u64) -> Vec<Ban> {
        self.waits.remove(&key);
        if a.verdict == Verdict::Worked {
            self.nos = 0;
        }
        let Some(act) = self.acts.get_mut(&key) else { return Vec::new() };
        act.tries += act.run.len() as u32 + 1;
        act.wins += 1;
        act.run.clear();
        (act.lifts, act.extra, act.counts) = (0, 0, true);
        let aim = act.aim.clone();
        if a.verdict == Verdict::Worked {
            self.acts.values_mut().filter(|other| other.aim == aim).for_each(|other| other.counts = false);
        }
        // An old ban on this way was wrong, or is not true any more.
        let object = thing(&a.what);
        let now = self.now;
        let hit = |b: &Ban| b.route == Some(a.what.route) && b.object == object && b.aim.as_deref() == Some(fold::title(&aim).as_str());
        let (gone, kept): (Vec<Ban>, Vec<Ban>) = std::mem::take(&mut self.bans).into_iter().partition(hit);
        self.bans = kept;
        gone.into_iter().map(|b| Ban { wins: b.wins + 1, last: now, ..b }).collect()
    }

    fn fail(&mut self, a: &Attempt, n: usize, key: u64) -> Vec<Ban> {
        let Some(act) = self.acts.get(&key) else { return Vec::new() };
        let was_spent = self.is_spent(act);
        // It failed again although something was different: that is one lift used.
        let is_lift = !act.run.is_empty() && self.here(act, &a.what) == 0 && !act.run.iter().any(|f| f.need == Need::Wording) && nature(&a.need) != Nature::Passing && matches!(a.verdict, Verdict::NoEffect | Verdict::Failed);
        let error = error_print(&a.error);
        // The state of a tool's world is not seen, so another error is the only sign that something is different.
        // Errors come back while a program is being mended, so only the one just before counts.
        let is_other_error = act.route == Route::Shell && act.run.last().is_some_and(|f| f.error != error);
        let is_other_text = a.what.exact.text != 0 && act.run.iter().all(|f| f.text != a.what.exact.text);
        let fail = Fail { before: a.what.before, text: a.what.exact.text, verdict: a.verdict, need: a.need.clone(), off: a.off, at: a.at, n, waited: false, missing: false, error };
        let Some(act) = self.acts.get_mut(&key) else { return Vec::new() };
        act.lifts += u8::from(is_lift && !is_other_text && !is_other_error && act.lifts < u8::MAX);
        act.extra = act.extra.saturating_sub(1);
        act.counts = true;
        act.run.push(fail);
        let Some(act) = self.acts.get(&key) else { return Vec::new() };
        // A need with a name is asked about at the next step, and becomes a wall or nothing.
        if was_spent || !self.is_spent(act) || a.need != Need::NotKnown || act.route == Route::User {
            return Vec::new();
        }
        let ban = self.resting_ban(act, a);
        self.own.insert(ban.card.clone());
        self.bans.retain(|b| b.card != ban.card);
        self.bans.push(ban.clone());
        vec![ban]
    }

    /// The card of a way that rests. On another day it only moves its route to the end of the list.
    fn resting_ban(&self, act: &Act, a: &Attempt) -> Ban {
        let object = thing(&a.what);
        let aim = fold::title(&act.aim);
        let scope = match cause::scope(&a.need, false) {
            // Nothing happened, in a version that is known: true for longer, until it works once.
            Scope::Moment if a.verdict == Verdict::NoEffect && a.what.version.is_some() && act.wins == 0 => Scope::Version,
            scope => scope,
        };
        Ban {
            card: card(Some(&aim), Some(act.route), &object, &a.need),
            aim: Some(aim),
            route: Some(act.route),
            object,
            need: a.need.clone(),
            sure: Sure::Seen(act.run.len() as u32),
            scope,
            lifted: act.lifts,
            seen: 1,
            wins: act.wins,
            last: self.now,
        }
    }

    // ------------------------------------------------------------ late effects

    /// The scene was read again without a step: a late effect turns `NoEffect` into `Worked`.
    pub fn look_again(&mut self, step: u64, now: Prints, wanted: Option<bool>) -> Option<Verdict> {
        self.looks += 1;
        let last = self.tried.last()?;
        // After another step nobody can say whose effect it is.
        if last.step != step || !matches!(last.verdict, Verdict::NoEffect | Verdict::Unknown | Verdict::Elsewhere) || last.what.exact.tool {
            return None;
        }
        self.watch_numbers(now);
        let last = self.tried.last()?;
        let only_numbers = last.after.words == now.words && last.after.form == now.form;
        let changed = last.after.all != now.all && !(only_numbers && self.ticking.contains(&last.what.app));
        let verdict = match wanted {
            Some(true) => Verdict::Worked,
            Some(false) => return None,
            None if changed && last.verdict != Verdict::Elsewhere => Verdict::Changed,
            None => return None,
        };
        self.now_it_worked(verdict, now);
        Some(verdict)
    }

    fn now_it_worked(&mut self, verdict: Verdict, now: Prints) {
        let Some(last) = self.tried.last_mut() else { return };
        (last.verdict, last.after) = (verdict, now);
        let last = last.clone();
        if let Some(act) = self.acts.get_mut(&last.what.key()) {
            // The late step was no failure.
            act.run.retain(|f| f.n + 1 != self.tried.len());
            act.unknown = None;
        }
        self.remember_sent(&last);
        self.win(&last, last.what.key());
        self.stale.clear();
        self.seen.insert(now.all);
    }

    /// Numbers that differ although nobody has acted since the last step belong to a clock or a counter.
    fn watch_numbers(&mut self, now: Prints) {
        let Some(last) = self.tried.last().filter(|a| !a.what.exact.tool) else { return };
        let (was, app) = (last.after, last.what.app.clone());
        if was.all != now.all && (was.words, was.form, was.place) == (now.words, now.form, now.place) {
            self.ticking.insert(app);
        }
    }

    /// A slow button: the effect is there now, so a second press would do it twice. Told once.
    fn late_effect(&mut self, next: &Try) -> Option<Closed> {
        let last = self.tried.last()?;
        if next.exact.tool || last.what.exact.tool || last.what.app != next.app {
            return None;
        }
        let (step, is_same, verdict) = (last.step, last.what.key() == next.key(), last.verdict);
        let (is_told, was_words) = (is_told(&last.what), last.after.words);
        self.watch_numbers(next.before);
        if verdict != Verdict::NoEffect {
            return None;
        }
        if is_told {
            // It is known what it was meant to do, and that is not there: an advert that changes is no win.
            // But the wish may have been worded wrongly, so what lasts is looked at before it is done twice.
            let is_doubt = is_same && next.class != Class::Plain && was_words != next.before.words && self.warned != Some(step);
            return is_doubt.then(|| {
                self.warned = Some(step);
                rests("the window has changed since, but not as expected. It may have worked late: look before you do it again")
            });
        }
        self.looks = self.looks.saturating_sub(1);
        self.look_again(step, next.before, None)?;
        self.looks += 1;
        is_same.then(|| rests("it did work, only later. Look at the screen before you do it again"))
    }

    // ------------------------------------------------------------ what is left

    /// The routes that are still open for an aim, in the order in which they should be tried.
    pub fn open_routes(&self, aim: &str, app: &str, probe: &dyn Fn(&Need) -> Met) -> Vec<Route> {
        if self.wall_in_aim(aim, cause::nature_is_lasting, probe).is_some() {
            return vec![Route::User];
        }
        let ours = || self.acts.values().filter(|a| a.aim == aim);
        let spent = |r: Route| ours().any(|a| a.route == r && (self.is_spent(a) || a.refused.is_some() || a.wrong.is_some()) && a.extra == 0);
        let worked = |r: Route| self.acts.values().any(|a| a.route == r && a.app == app && a.wins > 0);
        let folded = fold::title(aim);
        let demoted = |r: Route| self.bans.iter().any(|b| b.route == Some(r) && b.aim.as_deref() == Some(folded.as_str()));
        let closed_to_glider = self.closed_to_glider(aim, probe);
        let is_open = |r: &Route| {
            let is_walled = closed_to_glider && matches!(r, Route::File | Route::Shell);
            *r == Route::User || (self.is_plausible(*r, aim, app) && !spent(*r) && !is_walled)
        };
        let mut open: Vec<Route> = TABLE.into_iter().filter(is_open).collect();
        // The sort is stable, so the order of the table stays within each group.
        open.sort_by_key(|r| (*r == Route::User, demoted(*r), !worked(*r)));
        open
    }

    fn is_plausible(&self, route: Route, aim: &str, app: &str) -> bool {
        const STEERED: [&str; 16] = [
            "excel", "winword", "word", "powerpnt", "outlook", "blender", "freecad", "openscad", "kicad", "acad", "sldworks", "photoshop", "illustrator", "inkscape", "gimp", "resolve",
        ];
        const BROWSERS: [&str; 6] = ["chrome", "msedge", "firefox", "brave", "opera", "vivaldi"];
        let is_about_file = !cause::paths_in(aim).is_empty() || aim.starts_with("save ") || aim.split(' ').skip(1).any(fold::is_path);
        let was_used = || self.acts.values().any(|a| a.route == route);
        match route {
            Route::Program => STEERED.contains(&app) || was_used(),
            Route::Link => was_used(),
            Route::File | Route::Shell => is_about_file || app.is_empty(),
            Route::Control | Route::Menu | Route::Keys | Route::Mouse => !app.is_empty(),
            Route::Web => BROWSERS.contains(&app) || aim.split(' ').any(|w| fold::host(w).is_some()),
            Route::Other => !app.is_empty() || is_about_file,
            Route::User => true,
        }
    }

    /// Something proven missing that the aim itself needs, whatever the route.
    fn wall_in_aim(&self, aim: &str, counts: fn(&Need) -> bool, probe: &dyn Fn(&Need) -> Met) -> Option<Need> {
        let targets = cause::paths_in(aim);
        let needs: Vec<Need> = targets
            .iter()
            .flat_map(|t| [Need::Right { what: t.clone(), by: super::By::Account }, Need::Space(cause::drive_of(t)), Need::Free(t.into())])
            .collect();
        self.proven_missing(&needs, counts, probe)
    }

    fn closed_to_glider(&self, aim: &str, probe: &dyn Fn(&Need) -> Met) -> bool {
        let needs: Vec<Need> = cause::paths_in(aim).into_iter().map(|what| Need::Right { what, by: super::By::Glider }).collect();
        self.proven_missing(&needs, |_| true, probe).is_some()
    }

    fn proven_missing(&self, needs: &[Need], counts: fn(&Need) -> bool, probe: &dyn Fn(&Need) -> Met) -> Option<Need> {
        let walls = self.bans.iter().filter(|b| b.sure == Sure::Proven && b.aim.is_none() && counts(&b.need));
        // What failed a moment ago may not have been asked about yet.
        let new = self.unproven.iter().filter_map(|(n, _)| self.tried.get(*n)).map(|a| cause::proven(&a.need, probe)).find(|(need, sure)| {
            *sure == Sure::Proven && counts(need) && needs.iter().any(|n| covers(need, n))
        });
        if let Some((need, _)) = new {
            return Some(need);
        }
        let hit = walls.filter(|b| needs.iter().any(|n| covers(&b.need, n))).take(PROBES);
        let is_there = |b: &&Ban| match probe(&b.need) {
            Met::No => true,
            Met::Yes => false,
            Met::NotKnown => self.own.contains(&b.card) && !self.open_now.contains(&b.card),
        };
        hit.filter(is_there).map(|b| b.need.clone()).next()
    }

    /// Whether this need was proven missing and not seen met since.
    fn stands(&self, need: &Need) -> bool {
        self.bans.iter().any(|b| b.sure == Sure::Proven && b.aim.is_none() && covers(&b.need, need) && !self.open_now.contains(&b.card))
    }

    /// How it stands with an aim (1.10).
    pub fn ending(&self, aim: &str, probe: &dyn Fn(&Need) -> Met) -> Ending {
        if let Some(need) = self.wall_in_aim(aim, cause::nature_is_lasting, probe) {
            return Ending::Impossible(need);
        }
        if let Some(need) = self.wall_in_aim(aim, |_| true, probe) {
            return Ending::Blocked(need);
        }
        let app = self.tried.iter().rev().find(|a| a.what.aim == aim).map_or("", |a| a.what.app.as_str());
        let open = self.open_routes(aim, app, probe);
        if open.iter().any(|r| *r != Route::User) {
            return Ending::StillOpen(open);
        }
        let ours: Vec<&Act> = self.acts.values().filter(|a| a.aim == aim && !a.run.is_empty()).collect();
        let changeable = |a: &&Act| a.run.last().map(|f| &f.need).filter(|n| !matches!(nature(n), Nature::Lasting | Nature::Slip | Nature::Unknown)).cloned();
        let needs: Vec<Need> = ours.iter().filter_map(changeable).filter(|n| probe(n) != Met::Yes).collect();
        match needs.first() {
            Some(need) if needs.len() == ours.len() => Ending::Blocked(need.clone()),
            _ => Ending::NoWayFound,
        }
    }

    /// Nothing else is left: the ways that rest get a few more tries, the dead ones never (1.8). The routes
    /// that this opens. Empty the second time.
    pub fn last_round(&mut self, aim: &str) -> Vec<Route> {
        let tries = self.tuning.last_round;
        let spent: Vec<u64> = self.acts.iter().filter(|(_, a)| a.aim == aim && a.refused.is_none() && a.wrong.is_none() && self.is_spent(a)).map(|(key, _)| *key).collect();
        let dead = |act: &Act| act.run.last().is_some_and(|f| self.stands(&f.need));
        let mut open: Vec<u64> = spent.into_iter().filter(|k| !dead(&self.acts[k])).collect();
        open.retain(|k| self.rounds.insert(*k));
        let mut routes = Vec::new();
        for key in open {
            if let Some(act) = self.acts.get_mut(&key) {
                act.extra = tries;
                routes.push(act.route);
            }
        }
        routes.sort_by_key(|r| TABLE.iter().position(|t| t == r));
        routes.dedup();
        self.stale.clear();
        routes
    }

    /// The user's word: "try that again anyway". False = no such ban.
    pub fn lift(&mut self, card: &str) -> bool {
        let Some(at) = self.bans.iter().position(|b| b.card == card) else { return false };
        let ban = self.bans.remove(at);
        for act in self.acts.values_mut() {
            let is_its = ban.aim.as_deref() == Some(fold::title(&act.aim).as_str()) && ban.route == Some(act.route);
            let is_behind = ban.aim.is_none() && act.run.last().is_some_and(|f| covers(&ban.need, &f.need));
            if is_its || is_behind {
                act.run.clear();
                (act.lifts, act.refused, act.wrong) = (0, None, None);
            }
        }
        true
    }

    /// A window has said why something did not work. Counts only if code sees the same. Gives it in words if it
    /// was not known.
    pub fn told_by_window(&mut self, need: &Need, probe: &dyn Fn(&Need) -> Met) -> Option<String> {
        let (need, sure) = cause::proven(need, probe);
        if sure != Sure::Proven || self.stands(&need) {
            return None;
        }
        self.build_wall(&need);
        Some(says(&need))
    }

    /// Aim and app of the newest step that failed, or that was kept out because something is missing.
    pub fn last_failed(&self) -> Option<(String, String)> {
        let is_bad = |v: Verdict| matches!(v, Verdict::Failed | Verdict::NoEffect | Verdict::NothingNew | Verdict::Elsewhere | Verdict::OffBy);
        let tried = self.tried.iter().enumerate().rev().find(|(_, a)| is_bad(a.verdict)).map(|(n, a)| (n + 1, &a.what.aim, &a.what.app));
        let turned = self.turned.last().map(|t| (t.n, &t.aim, &t.app));
        tried.into_iter().chain(turned).max_by_key(|(n, ..)| *n).map(|(_, aim, app)| (aim.clone(), app.clone()))
    }

    /// One line for each way that is closed or rests, newest first: "way: reason; opens when".
    /// `dead` = only what code has proven; false = only what rests.
    pub fn ruled_out(&self, dead: bool) -> Vec<String> {
        self.closed_ways().into_iter().filter(|w| w.dead == dead).map(|w| format!("{}: {}{}", w.way, w.why, w.opens)).collect()
    }

    /// Every way that is closed or rests now, the newest first.
    pub fn closed_ways(&self) -> Vec<ClosedWay> {
        let mut out: Vec<(usize, ClosedWay)> = Vec::new();
        for act in self.acts.values() {
            if let Some(why) = &act.refused {
                out.push((usize::MAX, ClosedWay { way: act.way.clone(), why: why.clone(), opens: String::new(), dead: false }));
                continue;
            }
            if let Some(wrong) = &act.wrong {
                let opens = "; opens when the user wants it".to_string();
                out.push((usize::MAX, ClosedWay { way: wrong.way.clone(), why: wrong.why(), opens, dead: false }));
                continue;
            }
            let Some(last) = act.run.last() else { continue };
            let dead = self.stands(&last.need);
            if dead || self.is_spent(act) {
                let opens = format!("; opens when {}", opens(&last.need));
                out.push((last.n, ClosedWay { way: act.way.clone(), why: self.what_happened(act), opens, dead }));
            }
        }
        for t in self.turned.iter().filter(|t| self.stands(&t.need)) {
            if out.iter().all(|(_, way)| way.way != t.way) {
                let opens = format!("; opens when {}", opens(&t.need));
                out.push((t.n, ClosedWay { way: t.way.clone(), why: says(&t.need), opens, dead: true }));
            }
        }
        // Ways that failed at the same moment stand in the order of their names, so a page stays the same.
        out.sort_by(|(a, x), (b, y)| b.cmp(a).then_with(|| x.way.cmp(&y.way)));
        out.into_iter().map(|(_, way)| way).collect()
    }

    /// Failed routes for the step's aim since the last progress. Two mean: go back (1.8).
    pub fn failed_routes(&self, aim: &str) -> u32 {
        let failed: HashSet<Route> = self.acts.values().filter(|a| a.counts && a.aim == aim && self.is_spent(a)).map(|a| a.route).collect();
        failed.len() as u32
    }

    /// How many different texts were wrong for one tool since it last worked. At the first number of
    /// `Tuning::wording` its help card is sent again.
    pub fn wrong_texts(&self, tool: &str) -> u32 {
        let is_its = |a: &&Attempt| a.what.exact.tool && a.what.way.split(' ').next() == Some(tool);
        let since = self.tried.iter().rev().filter(is_its).take_while(|a| a.verdict == Verdict::Failed);
        distinct(since.filter(|a| a.need == Need::Wording).map(|a| a.what.exact.text)) as u32
    }

    pub fn attempts(&self) -> &[Attempt] {
        &self.tried
    }

    pub fn bans(&self) -> &[Ban] {
        &self.bans
    }
}

enum Answer {
    Pass,
    /// Go, and say what is different now.
    Open(String),
    Wait(u32),
    No(Closed),
}

fn pair(what: &Try) -> u64 {
    let mut print = Print::default();
    print.add_number(what.before.place).add_number(what.before.form).add_number(what.key()).add_number(what.exact.text);
    print.0
}

/// Whether the aim comes from an `expect`, and not only from the verb of the step.
fn is_told(what: &Try) -> bool {
    !what.exact.doing.is_empty() && what.aim != what.exact.doing
}

fn error_print(error: &str) -> u64 {
    let mut print = Print::default();
    print.add(&error.chars().filter(|c| !c.is_ascii_digit()).collect::<String>());
    print.0
}

fn distinct(texts: impl Iterator<Item = u64>) -> usize {
    texts.collect::<HashSet<_>>().len()
}

/// The thing on a card, without the numbers that change from day to day.
fn thing(what: &Try) -> String {
    let object = fold::title(&what.object);
    if what.app.is_empty() { object } else { format!("{} | {object}", what.app) }
}

/// The same ban has the same card, in every task.
fn card(aim: Option<&str>, route: Option<Route>, object: &str, need: &Need) -> String {
    let mut print = Print::default();
    print.add(aim.unwrap_or_default()).add(&format!("{route:?}")).add(object).add(&format!("{need:?}"));
    format!("ban-{:016x}", print.0)
}
