//! The recogniser on this PC. No internet, no download, no setting.
//!
//! Two Windows engines work side by side on every piece of speech:
//! - the *quick* one, a small neural model that only knows the sentences it is given: fixed commands,
//!   the names on the screen after a verb, and the brain's own phrases. It is very good at those and
//!   honest about its doubt.
//! - the *free* one, an older engine that writes down any English. It makes many mistakes, so its text is
//!   only ever a guess.

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use glider_core::Hint;

use crate::device::{OnTime, start_com};
use crate::engine::{At, END, Engine, FreeText, List, Make, News};
use crate::takes::{SURE, plain, word_distance};
use crate::{Guess, Local, STOP_WORDS};

/// An engine never needs longer than this for the rest of a sentence, or something is wrong.
const TOO_LONG: Duration = Duration::from_secs(4);
/// Commands are short. Longer speech is not worth a look by the quick engine.
const LONGEST: usize = 16_000 * 6;
const MOST_NAMES: usize = 250;
/// Stopping does no harm, so less certainty is enough.
const SURE_STOP: f32 = 0.6;

/// What may stand in front of a name on the screen.
const VERBS: &[&str] = &[
    "click", "click on", "double click", "right click", "press", "tap", "hit", "open", "open up", "select", "choose", "pick",
    "close", "show", "show me", "go to", "switch to", "find", "check", "uncheck", "turn on", "turn off", "scroll to", "start",
    "point at", "where is",
];
/// What may stand behind it.
const KINDS: &[&str] = &["button", "tab", "menu", "window", "link", "icon", "field", "folder", "file"];
/// Politeness that changes nothing.
const BEFORE: &[&str] = &["please", "can you", "could you", "now", "okay", "and", "then"];
const CALLS: &[&str] = &["glider", "hey glider", "okay glider", "ok glider", "hi glider"];

/// How the quick engine has to read words that are not English.
const SPOKEN: &[(&str, &str)] = &[("ruko", "rooko"), ("bas", "bus"), ("haan", "hahn"), ("nahi", "nuh hee")];

struct Look {
    piece: u64,
    sound: Vec<i16>,
    /// The piece is over. Otherwise somebody only paused, or it is an early look.
    over: bool,
    /// Only quiet was added since the last look, so its answer still holds.
    same: bool,
}

enum Quick {
    Lists { always: Vec<String>, hint: Hint },
    Look(Look),
}

enum Free {
    Hint(Hint),
    Begin(u64),
    Sound(Vec<i16>),
    End,
}

struct Heard {
    piece: u64,
    from: From,
}

enum From {
    /// The best sentence of the lists, with its certainty.
    Quick { text: String, sure: f32, over: bool },
    Draft(String),
    Free { text: String, sure: f32 },
}

pub(crate) struct Windows {
    quick: Sender<Quick>,
    /// None = this PC lacks the free engine.
    free: Option<Sender<Free>>,
    results: Receiver<Heard>,
    /// The piece that is being spoken.
    piece: u64,
    sound: Vec<i16>,
    /// Pieces that wait for one or both engines, oldest first.
    open: VecDeque<Waiting>,
}

struct Waiting {
    piece: u64,
    quick: Option<(String, f32)>,
    free: Option<(String, f32)>,
}

impl Windows {
    /// Takes about a second. Fails only when this PC has neither engine.
    pub fn open() -> Result<Windows> {
        let (tell, results) = channel();
        let quick = open_quick(tell.clone());
        let free = open_free(tell);
        if quick.is_err() && free.is_err() {
            return Err(quick.err().unwrap_or_else(|| anyhow::anyhow!("no recogniser")).context("Windows has no English speech recogniser"));
        }
        // Without the quick engine its sender leads nowhere, and `look` answers for it.
        let quick = quick.unwrap_or_else(|_| channel().0);
        Ok(Windows { quick, free: free.ok(), results, piece: 0, sound: Vec::new(), open: VecDeque::new() })
    }

    fn look(&mut self, over: bool, same: bool) {
        let useful = self.sound.len() <= LONGEST;
        let look = Look { piece: self.piece, sound: if useful { self.sound.clone() } else { Vec::new() }, over, same };
        if !(useful && self.quick.send(Quick::Look(look)).is_ok())
            && over
            && let Some(w) = self.open.back_mut()
        {
            w.quick = Some((String::new(), 0.0));
        }
    }
}

impl Local for Windows {
    fn hint(&mut self, always: &[&str], hint: &Hint) {
        _ = self.quick.send(Quick::Lists { always: always.iter().map(|s| s.to_string()).collect(), hint: hint.clone() });
        if let Some(free) = &self.free {
            _ = free.send(Free::Hint(hint.clone()));
        }
    }

    fn begin(&mut self, piece: u64) {
        self.piece = piece;
        self.sound.clear();
        let mut waiting = Waiting { piece, quick: None, free: None };
        match &self.free {
            Some(free) => _ = free.send(Free::Begin(piece)),
            None => waiting.free = Some((String::new(), 0.0)),
        }
        self.open.push_back(waiting);
    }

    fn feed(&mut self, sound: &[i16]) {
        self.sound.extend_from_slice(sound);
        if let Some(free) = &self.free {
            _ = free.send(Free::Sound(sound.to_vec()));
        }
    }

    fn peek(&mut self) {
        self.look(false, false);
    }

    fn end(&mut self, after_pause: bool) {
        self.look(true, after_pause);
        if let Some(free) = &self.free {
            _ = free.send(Free::End);
        }
    }

    fn news(&mut self) -> Vec<Guess> {
        let mut out = Vec::new();
        while let Ok(h) = self.results.try_recv() {
            let Some(w) = self.open.iter_mut().find(|w| w.piece == h.piece) else { continue };
            match h.from {
                From::Draft(text) => out.push(Guess::Draft { piece: h.piece, text }),
                From::Free { text, sure } => w.free = Some((text, sure)),
                From::Quick { text, sure, over } => {
                    let stop = STOP_WORDS.contains(&text.as_str());
                    // A pause may be in the middle of a longer sentence. Only "stop" does not wait for that.
                    if over || (stop && sure >= SURE_STOP) || text == "glider" {
                        out.push(Guess::Phrase { piece: h.piece, text: text.clone(), sure });
                    }
                    if over {
                        w.quick = Some((text, sure));
                    }
                }
            }
        }
        let nothing = (String::new(), 0.0);
        while let Some(Waiting { quick: Some(q), free, piece }) = self.open.front() {
            // When the list is sure, nobody has to wait for the slower engine.
            let sure_already = q.1 >= SURE && q.0 != "glider";
            let Some(f) = free.as_ref().or(sure_already.then_some(&nothing)) else { break };
            let (text, sure) = choose(q, f);
            out.push(Guess::Done { piece: *piece, text, sure });
            self.open.pop_front();
        }
        // The list always finds something. What it hardly believes itself is only noise for everybody else.
        out.retain(|g| !matches!(g, Guess::Phrase { text, sure, .. } if text.is_empty() || *sure < WORTH));
        out
    }
}

/// Below this a sentence of the list is not worth a word.
const WORTH: f32 = 0.35;

/// Which of the two is more likely what was said. The numbers come from 751 answers of `measure::words`.
fn choose(quick: &(String, f32), free: &(String, f32)) -> (String, f32) {
    let listed = quick.0 != "glider" && !quick.0.is_empty();
    if listed && quick.1 >= SURE {
        return quick.clone();
    }
    let (q, f) = (plain(&quick.0), plain(&free.0));
    // "copied at" sounds like "copy that": then the list knows better. "Close the door" does not sound like
    // "close the downloads". It stays a guess, and `sure` says so.
    let alike = quick.1 >= WORTH && (f.is_empty() || likeness(&q, &f) >= 0.5);
    if listed && (alike || (quick.1 >= 0.5 && free.1 < 0.5)) {
        return quick.clone();
    }
    // Breath, steps and knocks come out as one or two short words that the engine itself does not believe.
    if f.len() <= 2 && free.1 < 0.15 {
        return if quick.0 == "glider" && quick.1 >= SURE { quick.clone() } else { (String::new(), 0.0) };
    }
    free.clone()
}

/// 1 = the same letters, 0 = nothing alike. Looks only at the part between the words both have in common.
fn likeness(a: &[String], b: &[String]) -> f32 {
    let same = |n: usize, m: usize| a[n] == b[m];
    let short = a.len().min(b.len());
    let front = (0..short).take_while(|i| same(*i, *i)).count();
    let back = (0..short - front).take_while(|i| same(a.len() - 1 - i, b.len() - 1 - i)).count();
    let letters = |w: &[String]| w[front..w.len() - back].concat().chars().collect::<Vec<_>>();
    let (a, b) = (letters(a), letters(b));
    1.0 - word_distance(&a, &b) as f32 / a.len().max(b.len()).max(1) as f32
}

// ---- the quick engine ----

fn open_quick(tell: Sender<Heard>) -> Result<Sender<Quick>> {
    let (to, from) = channel();
    let (ready, is_ready) = channel();
    std::thread::Builder::new().name("glider-ear-quick".into()).spawn(move || {
        start_com();
        // "Stop" must be heard on a busy PC too.
        let _on_time = OnTime::new();
        match Engine::open(Make::Newer).and_then(|mut e| e.start().map(|()| e)) {
            Ok(engine) => {
                _ = ready.send(Ok(()));
                QuickEar { engine, lists: Vec::new(), last: None }.run(&from, &tell);
            }
            Err(e) => _ = ready.send(Err(e)),
        }
    })?;
    is_ready.recv().context("the recogniser ended")??;
    Ok(to)
}

struct QuickEar {
    engine: Engine,
    lists: Vec<List>,
    /// The piece of the last look and its answer. Forgotten when the lists change.
    last: Option<(u64, String, f32)>,
}

impl QuickEar {
    fn run(mut self, from: &Receiver<Quick>, tell: &Sender<Heard>) {
        while let Ok(first) = from.recv() {
            // Only the newest word lists count, and they count for everything that waits.
            let mut waiting = vec![first];
            waiting.extend(from.try_iter());
            let newest = waiting.iter().rposition(|q| matches!(q, Quick::Lists { .. }));
            if let Some(i) = newest
                && let Quick::Lists { always, hint } = waiting.swap_remove(i)
            {
                self.load(&always, &hint);
            }
            let mut looks: Vec<Look> = waiting.into_iter().filter_map(|q| if let Quick::Look(l) = q { Some(l) } else { None }).collect();
            looks.sort_by_key(|l| (l.piece, l.over, l.sound.len()));
            for i in 0..looks.len() {
                // An early look is useless when a later one of the same piece is already here.
                if looks.get(i + 1).is_some_and(|n| n.piece == looks[i].piece) {
                    continue;
                }
                let known = self.last.take().filter(|l| l.0 == looks[i].piece && looks[i].same).map(|l| (l.1, l.2));
                let (text, sure) = known.unwrap_or_else(|| self.look(&looks[i].sound));
                self.last = Some((looks[i].piece, text.clone(), sure));
                if tell.send(Heard { piece: looks[i].piece, from: From::Quick { text, sure, over: looks[i].over } }).is_err() {
                    return;
                }
            }
        }
        // The lists need the engine awake to go away.
        let lists = std::mem::take(&mut self.lists);
        self.engine.change(|| drop(lists));
    }

    fn load(&mut self, always: &[String], hint: &Hint) {
        self.last = None;
        let old = std::mem::take(&mut self.lists);
        let engine = &self.engine;
        self.lists = engine.change(|| {
            drop(old);
            [fixed(engine, always, &hint.phrases), names(engine, &hint.names), calls(engine)].into_iter().flatten().collect()
        });
        while self.engine.next().is_some() {}
    }

    /// The one sentence of the lists that fits the whole sound best.
    fn look(&self, sound: &[i16]) -> (String, f32) {
        let nothing = (String::new(), 0.0);
        if sound.is_empty() {
            return nothing;
        }
        while self.engine.next().is_some() {}
        let pipe = self.engine.pipe();
        pipe.write_quiet(0.15);
        pipe.write(sound);
        let mut found = Vec::new();
        finish(&self.engine, 0, |n| if let News::Piece(f) = n { found.push(f) });
        // Two sentences in one sound: not one command.
        let [one] = found.as_slice() else { return nothing };
        // One doubtful word makes the whole sentence doubtful: "close" and "clone" are not the same.
        let weakest = one.words.iter().map(|w| w.sure).fold(1.0, f32::min);
        let sure = if weakest < 0.3 { one.sure.min(0.6) } else { one.sure };
        if one.list == CALL_LIST {
            return ("glider".into(), sure);
        }
        (without_politeness(&one.text), sure)
    }
}

/// Gives the engine quiet until it has worked through all sound so far, and hands on what it says. How long
/// that takes depends on how busy the PC is, so this asks the engine instead of guessing.
fn finish(engine: &Engine, mut open: i32, mut got: impl FnMut(News)) {
    const QUIET: u64 = 8_000;
    let end = engine.pipe().end() + QUIET;
    engine.pipe().flow(true);
    let start = Instant::now();
    loop {
        engine.wait(3);
        // First the place, then the news: so nothing that was said before that place is missed.
        let passed = engine.place().is_none_or(|p| p >= end);
        while let Some(n) = engine.next() {
            match n {
                News::Began => open += 1,
                News::Piece(_) | News::NoFit(_) => open -= 1,
                News::SoFar(_) => {}
            }
            got(n);
        }
        if (passed && open <= 0) || start.elapsed() > TOO_LONG {
            break;
        }
    }
    engine.pipe().flow(false);
}

const FIXED_LIST: u64 = 1;
const NAME_LIST: u64 = 2;
const CALL_LIST: u64 = 3;

/// `[glider] [please] ... [please]` around a sentence. Gives the places before and after the middle.
fn frame(list: &List) -> windows::core::Result<(At, At)> {
    let start = list.part("all", true)?;
    let (named, before, after) = (list.place(start)?, list.place(start)?, list.place(start)?);
    for call in CALLS {
        list.words(start, named, call, 0.2)?;
    }
    list.words(start, named, "", 1.0)?;
    for word in BEFORE {
        list.words(named, before, word, 0.1)?;
    }
    list.words(named, before, "", 1.0)?;
    list.words(after, END, "please", 0.1)?;
    list.words(after, END, "", 1.0)?;
    Ok((before, after))
}

fn fixed(engine: &Engine, always: &[String], phrases: &[String]) -> Option<List> {
    let list = engine.list(FIXED_LIST).ok()?;
    let (before, after) = frame(&list).ok()?;
    let all = always.iter().chain(phrases.iter().take(MOST_NAMES));
    let count = all.filter(|p| {
        let words = SPOKEN.iter().find(|s| s.0 == p.as_str()).map_or_else(|| plain(p).join(" "), |s| s.1.to_string());
        !words.is_empty() && list.words(before, after, &words, 1.0).is_ok()
    });
    (count.count() > 0 && list.ready().is_ok()).then_some(list)
}

/// "click Save", "open the Settings menu", "Priya".
fn names(engine: &Engine, names: &[String]) -> Option<List> {
    let list = engine.list(NAME_LIST).ok()?;
    let (before, after) = frame(&list).ok()?;
    let (verb, name, end) = (list.place(before).ok()?, list.place(before).ok()?, list.place(before).ok()?);
    for v in VERBS {
        list.words(before, verb, v, 1.0).ok()?;
    }
    list.words(verb, name, "the", 0.3).ok()?;
    list.words(verb, name, "", 1.0).ok()?;
    let mut any = false;
    for n in names.iter().filter_map(|n| sayable(n)).take(MOST_NAMES) {
        any |= list.words(name, end, &n, 1.0).is_ok();
    }
    for k in KINDS {
        list.words(end, after, k, 0.1).ok()?;
    }
    list.words(end, after, "", 1.0).ok()?;
    (any && list.ready().is_ok()).then_some(list)
}

/// "Hey Glider", alone or in front of anything.
fn calls(engine: &Engine) -> Option<List> {
    let list = engine.list(CALL_LIST).ok()?;
    let start = list.part("all", true).ok()?;
    let rest = list.place(start).ok()?;
    for call in CALLS {
        list.words(start, rest, call, 1.0).ok()?;
    }
    list.words(rest, END, "", 1.0).ok()?;
    list.anything(rest, END, 0.5).ok()?;
    list.ready().ok()?;
    Some(list)
}

/// How a person would say a name on the screen: without shortcuts, dots and other signs.
fn sayable(name: &str) -> Option<String> {
    let name = name.split(['(', '\t', '[']).next().unwrap_or_default();
    // "Save&As", "file_name.txt" and "Ctrl+S" are several words.
    let spaced: String = name.chars().map(|c| if c.is_alphanumeric() || c == '\'' { c } else { ' ' }).collect();
    let words: Vec<&str> = spaced.split_whitespace().collect();
    let good = (1..=6).contains(&words.len()) && spaced.is_ascii() && spaced.chars().any(|c| c.is_ascii_alphabetic());
    good.then(|| words.join(" ").to_lowercase())
}

fn without_politeness(text: &str) -> String {
    let mut words = plain(text);
    let mut cut = |list: &[&str]| {
        if let Some(p) = list.iter().map(|p| plain(p)).filter(|p| words.starts_with(p) && words.len() > p.len()).max_by_key(Vec::len) {
            words.drain(..p.len());
        }
    };
    cut(CALLS);
    cut(BEFORE);
    if words.len() > 1 && words.last().is_some_and(|w| w == "please") {
        words.pop();
    }
    let text = words.join(" ");
    SPOKEN.iter().find(|s| s.1 == text).map_or(text, |s| s.0.to_string())
}

// ---- the free engine ----

fn open_free(tell: Sender<Heard>) -> Result<Sender<Free>> {
    let (to, from) = channel();
    let (ready, is_ready) = channel();
    std::thread::Builder::new().name("glider-ear-free".into()).spawn(move || {
        start_com();
        let open = || -> windows::core::Result<FreeEar> {
            let mut engine = Engine::open(Make::Older)?;
            let text = engine.free_text()?;
            text.on(true)?;
            engine.start()?;
            Ok(FreeEar { engine, text: Some(text), names: None, next_names: None })
        };
        match open() {
            Ok(ear) => {
                _ = ready.send(Ok(()));
                ear.run(&from, &tell);
            }
            Err(e) => _ = ready.send(Err(e)),
        }
    })?;
    is_ready.recv().context("the recogniser ended")??;
    Ok(to)
}

struct FreeEar {
    engine: Engine,
    text: Option<FreeText>,
    /// Names inside free text: "write to Priya about KiCad".
    names: Option<List>,
    next_names: Option<Vec<String>>,
}

impl FreeEar {
    fn run(mut self, from: &Receiver<Free>, tell: &Sender<Heard>) {
        while let Ok(order) = from.recv() {
            match order {
                Free::Hint(h) => self.next_names = Some(h.names),
                Free::Begin(piece) => {
                    if !self.piece(piece, from, tell) {
                        break;
                    }
                }
                Free::Sound(_) | Free::End => {}
            }
            // Never between `begin` and `end`: changing the words needs quiet.
            if let Some(n) = self.next_names.take() {
                self.load(&n);
            }
        }
        let (text, names) = (self.text.take(), self.names.take());
        self.engine.change(|| drop((text, names)));
    }

    fn load(&mut self, new: &[String]) {
        let old = self.names.take();
        let engine = &self.engine;
        self.names = engine.change(|| {
            drop(old);
            names_in_text(engine, new)
        });
        while self.engine.next().is_some() {}
    }

    /// Works through one piece of speech. False = nobody listens to us any more.
    fn piece(&mut self, piece: u64, from: &Receiver<Free>, tell: &Sender<Heard>) -> bool {
        let mut done: Vec<(String, f32)> = Vec::new();
        let mut tell_news = |n: News| {
            let draft = match n {
                News::SoFar(f) => f.text,
                News::Piece(f) => {
                    done.push((f.text, f.sure));
                    String::new()
                }
                News::NoFit(Some(f)) if !f.text.is_empty() => {
                    done.push((f.text, f.sure * 0.5));
                    String::new()
                }
                News::NoFit(_) | News::Began => return true,
            };
            let so_far: Vec<&str> = done.iter().map(|d| d.0.as_str()).chain([draft.as_str()]).filter(|t| !t.is_empty()).collect();
            tell.send(Heard { piece, from: From::Draft(so_far.join(" ")) }).is_ok()
        };
        let mut open = 0;
        loop {
            while let Some(n) = self.engine.next() {
                open += match n {
                    News::Began => 1,
                    News::Piece(_) | News::NoFit(_) => -1,
                    News::SoFar(_) => 0,
                };
                if !tell_news(n) {
                    return false;
                }
            }
            match from.recv_timeout(Duration::from_millis(10)) {
                Ok(Free::Sound(s)) => self.engine.pipe().write(&s),
                Ok(Free::Hint(h)) => self.next_names = Some(h.names),
                Ok(Free::End) => break,
                Ok(Free::Begin(_)) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return false,
            }
        }
        finish(&self.engine, open, |n| _ = tell_news(n));
        let count = done.len().max(1) as f32;
        let sure = done.iter().map(|d| d.1).sum::<f32>() / count;
        let text = done.iter().map(|d| d.0.as_str()).collect::<Vec<_>>().join(" ");
        tell.send(Heard { piece, from: From::Free { text, sure } }).is_ok()
    }
}

/// Free text with the names of the screen in it, once or twice.
fn names_in_text(engine: &Engine, names: &[String]) -> Option<List> {
    let list = engine.list(NAME_LIST).ok()?;
    let name = list.part("name", false).ok()?;
    let mut any = false;
    for n in names.iter().filter_map(|n| sayable(n)).filter(|n| n.len() > 3).take(MOST_NAMES) {
        any |= list.words(name, END, &n, 1.0).is_ok();
    }
    let start = list.part("all", true).ok()?;
    let (a, b, c) = (list.place(start).ok()?, list.place(start).ok()?, list.place(start).ok()?);
    list.any_text(start, a, 1.0).ok()?;
    list.via(a, b, name, 1.0).ok()?;
    list.words(b, END, "", 1.0).ok()?;
    list.any_text(b, c, 1.0).ok()?;
    list.words(c, END, "", 1.0).ok()?;
    list.via(c, END, name, 0.5).ok()?;
    (any && list.ready().is_ok()).then_some(list)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_only_wins_when_it_sounds_alike() {
        let pick = |q: &str, qs: f32, f: &str, fs: f32| choose(&(q.into(), qs), &(f.into(), fs)).0;
        assert_eq!(pick("copy that", 0.63, "copied at", 0.6), "copy that");
        assert_eq!(pick("close the downloads", 0.6, "close the door", 0.8), "close the door");
        assert_eq!(pick("scroll down", 0.95, "school town", 0.9), "scroll down");
        assert_eq!(pick("stop", 0.02, "it", 0.05), "", "a knock is no word");
        assert_eq!(pick("glider", 0.9, "glider open the mail", 0.7), "glider open the mail");
    }
}
