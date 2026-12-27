//! Puts everything that is known about one stretch of speech into the right order for the thinking side.
//! Pure: time comes in with the events, nothing waits, so every rule can be tested exactly.
//!
//! A take begins with the first sound and ends with exactly one `Final` or `Nothing`. A short pause does
//! not end it: people stop to think in the middle of a sentence. How long it waits depends on the words.

use glider_core::{By, Heard, Take};

/// Quiet before a take is over, in seconds after the last sound.
const AFTER_PHRASE: f64 = 0.26;
const AFTER_SENTENCE: f64 = 0.6;
/// The words so far cannot be the end: "open the ...", "... and".
const AFTER_HALF: f64 = 1.3;
/// The recogniser of this PC gets at most so long after that.
const LOCAL_PATIENCE: f64 = 2.0;
/// The exact ear: this long after the last sound was sent, and this long without a new piece of text.
const EXACT_AFTER_SENT: f64 = 1.6;
const EXACT_QUIET: f64 = 0.6;
/// The same when the call itself says that a part is complete.
const EXACT_DONE: f64 = 0.2;
/// The same when the words end with a full stop, which the call only writes behind a whole sentence.
const EXACT_STOP: f64 = 0.2;
/// Quiet before exact words count as calm, and the time without a new piece of text.
const CALM_QUIET: f64 = 0.26;
const CALM_STILL: f64 = 0.25;
/// Nothing exact at all came: use this PC's words.
const EXACT_MISSING: f64 = 3.0;
/// Some words came, but the call never got to the end of the sound.
const EXACT_STUCK: f64 = 8.0;
/// More waiting sound than this, in seconds, means that a long sentence is still being sent.
const LONG_WAY: f64 = 4.0;
/// A call that was given up may still write so long about the same sentence.
const TOO_LATE: f64 = 10.0;
/// Below this a phrase from the list is only a guess.
pub(crate) const SURE: f32 = 0.8;

/// Words that never end a sentence.
const HANGING: &[&str] = &[
    "a", "an", "the", "to", "and", "or", "but", "of", "in", "on", "at", "for", "with", "from", "by", "my", "your", "this",
    "that", "is", "are", "if", "when", "then", "um", "uh", "so", "because", "into", "called", "named", "not", "please",
];

/// Punctuation and capitals do not count when words are compared.
pub(crate) fn plain(text: &str) -> Vec<String> {
    text.split_whitespace()
        .map(|w| w.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>())
        .filter(|w| !w.is_empty())
        .collect()
}

struct Open {
    id: Take,
    /// It is meant for Glider. Until then the reports wait here.
    meant: bool,
    waiting: Vec<Heard>,
    /// Somebody is speaking right now.
    speaking: bool,
    /// When the last sound ended.
    quiet_since: f64,
    /// Finished pieces from the recogniser of this PC, and how many are still to come.
    pieces: Vec<String>,
    coming: u32,
    draft: Vec<String>,
    /// The whole take so far is one sentence from the list.
    phrase: bool,
    exact: Option<Exact>,
    /// What a call had written down before it broke.
    broken: String,
}

struct Exact {
    text: String,
    /// Where in `text` the part begins that the call is still writing.
    part: usize,
    /// The call says that the last part is complete.
    done: bool,
    /// When the last piece of text came.
    last: f64,
    /// When the last sound of the take was handed to the call.
    sent: Option<f64>,
    calm_told: bool,
    /// So many seconds of sound still wait to be sent, when that last became less, and if it was ever much.
    unsent: f64,
    moved: f64,
    long: bool,
}

/// How well the guesses of this PC fitted the exact words lately.
#[derive(Default)]
struct Record {
    right: Vec<f32>,
}

impl Record {
    fn add(&mut self, guess: &str, exact: &str) {
        let (guess, exact) = (plain(guess), plain(exact));
        if exact.is_empty() {
            return;
        }
        let wrong = word_distance(&guess, &exact) as f32 / exact.len() as f32;
        self.right.push((1.0 - wrong).max(0.0));
        if self.right.len() > 20 {
            self.right.remove(0);
        }
    }

    fn is_good(&self) -> bool {
        self.right.len() >= 5 && self.right.iter().sum::<f32>() / self.right.len() as f32 >= 0.7
    }
}

/// How many words (or letters) must be changed, added or left out to turn one text into the other.
pub(crate) fn word_distance<T: PartialEq>(a: &[T], b: &[T]) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut corner = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let change = corner + usize::from(x != y);
            corner = row[j + 1];
            row[j + 1] = change.min(corner + 1).min(row[j] + 1);
        }
    }
    row[b.len()]
}

#[derive(Default)]
pub(crate) struct Takes {
    last: Take,
    open: Option<Open>,
    record: Record,
    /// This PC's words were used because the call was too slow. What it still writes about that sentence
    /// must not be done a second time.
    too_late: Option<TooLate>,
    out: Vec<Heard>,
}

struct TooLate {
    words: Vec<String>,
    until: f64,
}

impl Takes {
    /// The reports that are due, in order.
    pub fn reports(&mut self) -> Vec<Heard> {
        std::mem::take(&mut self.out)
    }

    pub fn current(&self) -> Option<Take> {
        self.open.as_ref().map(|t| t.id)
    }

    /// The current take has already been shown to the thinking side.
    pub fn is_meant(&self) -> bool {
        self.open.as_ref().is_some_and(|t| t.meant)
    }

    fn tell(&mut self, h: Heard) {
        match &mut self.open {
            Some(t) if !t.meant => {
                // Only the newest draft is worth keeping.
                if matches!(h, Heard::Draft { .. }) {
                    t.waiting.retain(|w| !matches!(w, Heard::Draft { .. }));
                }
                t.waiting.push(h);
            }
            _ => self.out.push(h),
        }
    }

    /// Speech began, or went on after a short pause. `exact` = a voice call hears it too.
    pub fn began(&mut self, at: f64, meant: bool, exact: bool) {
        if let Some(t) = &mut self.open {
            t.speaking = true;
            t.phrase = false;
            t.coming += 1;
            if let Some(e) = &mut t.exact {
                e.sent = None;
                e.calm_told = false;
            }
        } else {
            self.last += 1;
            let id = self.last;
            self.open = Some(Open {
                id,
                meant,
                waiting: Vec::new(),
                speaking: true,
                quiet_since: at,
                pieces: Vec::new(),
                coming: 1,
                draft: Vec::new(),
                phrase: false,
                exact: None,
                broken: String::new(),
            });
            self.tell(Heard::Began { take: id, at });
        }
        if exact {
            self.with_exact(at);
        }
    }

    /// A voice call hears this take too, so its words count.
    pub fn with_exact(&mut self, at: f64) {
        if let Some(t) = &mut self.open {
            t.exact.get_or_insert(Exact {
                text: String::new(),
                part: 0,
                done: false,
                last: at,
                sent: None,
                calm_told: false,
                unsent: 0.0,
                moved: at,
                long: false,
            });
        }
    }

    /// The call broke down. Its words may lack the end ("send it to Sam", without "not to Tom"), so they
    /// no longer count as exact. They are only used if this PC understood nothing at all.
    pub fn without_exact(&mut self) {
        if let Some(t) = &mut self.open
            && let Some(e) = t.exact.take()
        {
            t.broken = e.text.trim().to_string();
        }
    }

    pub fn ended(&mut self, at: f64) {
        let Some(t) = &mut self.open else { return };
        t.speaking = false;
        t.quiet_since = at;
        let take = t.id;
        self.tell(Heard::Ended { take, at });
    }

    /// This take is for Glider after all: everything that waited goes out.
    pub fn is_for_us(&mut self) {
        if let Some(t) = &mut self.open
            && !t.meant
        {
            t.meant = true;
            self.out.append(&mut t.waiting);
        }
    }

    /// The recogniser of this PC: the piece that is being spoken now, so far.
    pub fn draft(&mut self, text: &str, trusted: bool, at: f64) {
        let good = trusted || self.record.is_good();
        let Some(t) = &mut self.open else { return };
        let whole = join(&t.pieces, text);
        let words = plain(&whole);
        if words.is_empty() || words == t.draft {
            return;
        }
        let same_start = !t.draft.is_empty() && words.starts_with(&t.draft);
        t.draft = words;
        let take = t.id;
        self.tell(Heard::Draft { take, text: whole, agreed: good && same_start, at });
    }

    /// The recogniser of this PC heard one whole sentence of its list.
    pub fn phrase(&mut self, text: &str, sure: f32, at: f64) {
        let Some(t) = &mut self.open else { return };
        t.phrase = sure >= SURE && t.pieces.iter().all(|p| p.is_empty());
        let take = t.id;
        self.tell(Heard::Phrase { take, text: text.to_string(), sure, at });
    }

    /// The recogniser of this PC is finished with one piece between two pauses.
    pub fn piece(&mut self, text: &str, at: f64) {
        let Some(t) = &mut self.open else { return };
        t.coming = t.coming.saturating_sub(1);
        t.pieces.push(text.trim().to_string());
        self.draft("", false, at);
    }

    /// The call wrote down some more. Words that come after a take is over begin a new one.
    pub fn exact_piece(&mut self, piece: &str, at: f64) {
        if self.too_late.as_ref().is_some_and(|l| at < l.until) {
            // Nothing is lost for a newer sentence: `exact_done` gives its whole text again.
            return;
        }
        if self.open.is_none() {
            if piece.trim().is_empty() {
                return;
            }
            self.began(at, true, true);
            self.ended(at);
            if let Some(t) = &mut self.open {
                t.coming = 0;
                if let Some(e) = &mut t.exact {
                    e.sent = Some(at);
                }
            }
        }
        self.with_exact(at);
        let Some(t) = &mut self.open else { return };
        let Some(e) = &mut t.exact else { return };
        e.text.push_str(piece);
        e.last = at;
        e.done = false;
        e.calm_told = false;
        let (take, text) = (t.id, e.text.trim().to_string());
        self.is_for_us();
        self.tell(Heard::Words { take, text, calm: false, at });
    }

    /// The call gives the whole text of the part it was writing. A sentence may have several parts, so this
    /// only shortens the waiting.
    pub fn exact_done(&mut self, text: &str, at: f64) {
        if let Some(late) = self.too_late.take()
            && at < late.until
        {
            let words = plain(text);
            let is_old = word_distance(&words, &late.words) * 2 <= words.len().max(late.words.len());
            // No newer sentence has gone out completely, so it can only be about the old one.
            let is_new = self.open.as_ref().and_then(|t| t.exact.as_ref()).is_some_and(|e| e.sent.is_some());
            if is_old || !is_new {
                return;
            }
            self.exact_piece(text, at);
        }
        let Some(e) = self.open.as_mut().and_then(|t| t.exact.as_mut()) else { return };
        let text = text.trim();
        if !text.is_empty() {
            e.text.truncate(e.part);
            e.text.push_str(text);
            e.text.push(' ');
        }
        e.part = e.text.len();
        e.done = true;
        e.last = at;
    }

    /// The last sound of the current take is on its way to the call.
    pub fn sent(&mut self, at: f64) {
        if let Some(e) = self.open.as_mut().and_then(|t| t.exact.as_mut()) {
            e.sent = Some(at);
        }
    }

    /// So many seconds of the sound have not been sent yet. A long sentence that began before the call was open
    /// needs a while. Its first words must not be taken for the whole of it.
    pub fn unsent(&mut self, seconds: f64, at: f64) {
        if let Some(e) = self.open.as_mut().and_then(|t| t.exact.as_mut()) {
            if seconds < e.unsent {
                e.moved = at;
            }
            e.long |= seconds > LONG_WAY;
            e.unsent = seconds;
        }
    }

    /// Like `drop_it`, for words that were probably Glider's own. What the call still writes about them must not
    /// be taken for a part of the user's next sentence.
    pub fn drop_echo(&mut self, words: &str, at: f64) {
        // If the call has already written everything down, nothing late can come. The same words are then new ones:
        // the user was asked to say them again.
        if self.open.as_ref().and_then(|t| t.exact.as_ref()).is_some_and(|e| !e.done) {
            self.too_late = Some(TooLate { words: plain(words), until: at + TOO_LATE });
        }
        self.drop_it();
    }

    /// Glider heard itself, or it was for somebody else.
    pub fn drop_it(&mut self) {
        if let Some(t) = &self.open {
            let take = t.id;
            self.tell(Heard::Nothing { take });
            self.open = None;
        }
    }

    fn finish(&mut self, text: String, by: By, at: f64) {
        let Some(t) = &self.open else { return };
        let take = t.id;
        if by == By::Call {
            self.record.add(&t.pieces.join(" "), &text);
        }
        if by == By::Local && t.exact.is_some() && !text.is_empty() {
            self.too_late = Some(TooLate { words: plain(&text), until: at + TOO_LATE });
        }
        self.tell(if text.is_empty() { Heard::Nothing { take } } else { Heard::Final { take, text, by, at } });
        self.open = None;
    }

    /// Call this often. Ends the take when it is time.
    pub fn tick(&mut self, now: f64) {
        let Some(t) = &mut self.open else { return };
        if t.speaking {
            return;
        }
        let quiet = now - t.quiet_since;
        let local = join(&t.pieces, "");
        let local_ready = t.coming == 0;

        if let Some(e) = &mut t.exact {
            let words = e.text.trim().to_string();
            let still = now - e.last;
            if words.is_empty() {
                // The call says nothing. After a while this PC's own words have to do.
                // Words need a moment after the last sound went out, so a late call gets that too.
                let stuck = !e.long || now - e.moved >= EXACT_MISSING;
                if quiet >= EXACT_MISSING && stuck && e.sent.is_none_or(|s| now - s >= EXACT_AFTER_SENT) {
                    self.finish(local, By::Local, now);
                }
                return;
            }
            // Without a word that all sound was sent the call has probably lost it.
            let all_sent = e.sent.map_or(now - t.quiet_since.max(e.moved) >= EXACT_STUCK, |s| now - s >= EXACT_AFTER_SENT);
            let same_end = local_ready && plain(&words).last().is_some() && plain(&words).last() == plain(&local).last();
            let settled = still >= CALM_STILL && quiet >= patience(&words, false);
            // "Write a": whoever stops there is only looking for the next word.
            let complete = e.done && e.sent.is_some() && still >= EXACT_DONE && (!hangs(&words) || quiet >= AFTER_HALF);
            let stop = words.ends_with(['.', '!', '?', '।']) && e.sent.is_some() && still >= EXACT_STOP && quiet >= patience(&words, false);
            if complete || stop || (e.sent.is_some() && same_end && settled) || (all_sent && still >= EXACT_QUIET) {
                self.finish(words, By::Call, now);
            } else if !e.calm_told && quiet >= CALM_QUIET && still >= CALM_STILL {
                e.calm_told = true;
                let take = t.id;
                self.tell(Heard::Words { take, text: words, calm: true, at: now });
            }
            return;
        }

        let due = patience(&local, t.phrase);
        if (local_ready && quiet >= due) || quiet >= due + LOCAL_PATIENCE {
            let words = [local, t.broken.clone(), t.draft.join(" ")].into_iter().find(|w| !w.is_empty()).unwrap_or_default();
            self.finish(words, By::Local, now);
        }
    }
}

fn join(pieces: &[String], last: &str) -> String {
    pieces.iter().map(String::as_str).chain([last.trim()]).filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" ")
}

fn hangs(words: &str) -> bool {
    !words.ends_with(['.', '!', '?', '।']) && plain(words).last().is_some_and(|w| HANGING.contains(&w.as_str()))
}

fn patience(words: &str, phrase: bool) -> f64 {
    match (phrase, hangs(words)) {
        (true, _) => AFTER_PHRASE,
        (_, true) => AFTER_HALF,
        _ => AFTER_SENTENCE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Small random numbers, the same every time.
    struct Dice(u64);
    impl Dice {
        fn below(&mut self, n: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0 % n
        }
    }

    fn step(t: &mut Takes, d: &mut Dice, now: f64, open_pieces: &mut u32) {
        match d.below(14) {
            0 | 1 => {
                t.began(now, d.below(2) == 0, d.below(3) == 0);
                *open_pieces += 1;
            }
            2 | 3 => t.ended(now),
            4 => t.draft(["open", "open the", "open the mail"][d.below(3) as usize], d.below(2) == 0, now),
            5 => t.phrase("scroll down", d.below(100) as f32 / 100.0, now),
            6 | 7 if *open_pieces > 0 => {
                t.piece(["", "open the mail", "and"][d.below(3) as usize], now);
                *open_pieces -= 1;
            }
            8 => t.exact_piece([" open", " the", "", " mail"][d.below(4) as usize], now),
            9 => t.exact_done("open the mail", now),
            10 => t.sent(now),
            11 => t.without_exact(),
            12 => t.is_for_us(),
            13 if d.below(5) == 0 => t.drop_it(),
            _ => t.with_exact(now),
        }
    }

    /// Whatever happens in whatever order: numbers only grow, a take starts with `Began`, it ends with
    /// exactly one `Final` or `Nothing`, and nothing comes after that.
    #[test]
    fn a_thousand_wild_orders_all_end_well() {
        for seed in 1..=1000 {
            let mut d = Dice(seed * 7919);
            let (mut t, mut now, mut pieces, mut out) = (Takes::default(), 0.0, 0, Vec::new());
            for _ in 0..60 {
                now += d.below(40) as f64 / 100.0;
                step(&mut t, &mut d, now, &mut pieces);
                t.tick(now);
                out.extend(t.reports());
            }
            // Then silence. Whatever is open must close by itself, also when answers never came.
            t.is_for_us();
            t.ended(now);
            for _ in 0..200 {
                now += 0.1;
                t.tick(now);
            }
            out.extend(t.reports());
            assert_eq!(t.current(), None, "seed {seed}: still open");
            check(&out, seed);
        }
    }

    fn check(out: &[Heard], seed: u64) {
        let (mut open, mut last) = (None, 0);
        for h in out {
            match h {
                Heard::Began { take, .. } => {
                    assert!(open.is_none() && *take > last, "seed {seed}: {h:?}");
                    (open, last) = (Some(*take), *take);
                }
                Heard::Final { take, text, .. } => {
                    assert_eq!(open.take(), Some(*take), "seed {seed}: {h:?}");
                    assert!(!text.trim().is_empty(), "seed {seed}");
                }
                Heard::Nothing { take } => assert_eq!(open.take(), Some(*take), "seed {seed}: {h:?}"),
                Heard::Ended { take, .. } | Heard::Draft { take, .. } | Heard::Phrase { take, .. } | Heard::Words { take, .. } => {
                    assert_eq!(open, Some(*take), "seed {seed}: {h:?}");
                }
                _ => {}
            }
        }
        assert_eq!(open, None, "seed {seed}: no last report");
    }

    /// Runs the clock and gives the last report and its time.
    fn end(t: &mut Takes, from: f64) -> (Heard, f64) {
        for i in 0..1000 {
            let now = from + f64::from(i) * 0.01;
            t.tick(now);
            if let Some(h) = t.reports().into_iter().find(|h| matches!(h, Heard::Final { .. } | Heard::Nothing { .. })) {
                return (h, now);
            }
        }
        panic!("it never ended");
    }

    #[test]
    fn late_exact_words_are_not_lost() {
        let mut t = Takes::default();
        t.began(0.0, true, true);
        t.exact_piece(" Send it to Sam", 1.0);
        t.ended(1.5);
        t.piece("send it to sam", 1.5);
        t.sent(1.5);
        // "not Tom" comes 0.9 s after the last sound.
        t.tick(2.0);
        t.exact_piece(" and not Tom.", 2.05);
        let (h, _) = end(&mut t, 2.06);
        assert!(matches!(h, Heard::Final { text, by: By::Call, .. } if text == "Send it to Sam and not Tom."));
    }

    #[test]
    fn a_sentence_in_two_parts_stays_whole() {
        let mut t = Takes::default();
        t.began(0.0, true, true);
        t.exact_piece("Send it", 0.8);
        t.exact_done("Send it to Sam,", 1.0);
        t.ended(1.5);
        t.sent(1.5);
        t.exact_piece("not to", 1.6);
        t.exact_done("not to Tom.", 1.8);
        let (h, _) = end(&mut t, 1.8);
        assert!(matches!(&h, Heard::Final { text, .. } if text == "Send it to Sam, not to Tom."), "{h:?}");
    }

    #[test]
    fn who_stops_behind_a_is_looking_for_a_word() {
        let mut t = Takes::default();
        t.began(0.0, true, true);
        t.exact_piece("Write a", 0.8);
        t.ended(1.0);
        t.sent(1.0);
        t.exact_done("Write a", 1.3);
        t.tick(2.0);
        assert!(!t.reports().iter().any(|h| matches!(h, Heard::Final { .. })));
        t.began(2.1, true, true);
        t.exact_piece("prompt", 2.6);
        t.ended(2.7);
        t.sent(2.7);
        t.exact_done("prompt", 2.9);
        let (h, _) = end(&mut t, 2.9);
        assert!(matches!(&h, Heard::Final { text, .. } if text == "Write a prompt"), "{h:?}");
    }

    #[test]
    fn a_silent_call_leaves_the_words_of_this_pc() {
        let mut t = Takes::default();
        t.began(0.0, true, true);
        t.ended(1.0);
        t.piece("open the mail", 1.1);
        let (h, at) = end(&mut t, 1.1);
        assert!(matches!(h, Heard::Final { text, by: By::Local, .. } if text == "open the mail"));
        assert!((3.9..4.1).contains(&at), "{at}");
    }

    #[test]
    fn a_slow_call_does_not_say_a_sentence_twice() {
        let mut t = Takes::default();
        t.began(0.0, true, true);
        t.ended(1.0);
        t.sent(1.0);
        t.piece("next song", 1.1);
        let (h, at) = end(&mut t, 1.1);
        assert!(matches!(h, Heard::Final { by: By::Local, .. }));
        t.exact_piece("Next", at + 0.5);
        t.exact_piece(" song.", at + 0.6);
        t.exact_done("Next song.", at + 0.7);
        t.tick(at + 5.0);
        assert_eq!(t.reports(), [], "the same words must not be an order again");
        // The next sentence is exact again.
        t.began(at + 6.0, true, true);
        t.exact_piece("Louder.", at + 6.5);
        t.ended(at + 6.6);
        t.sent(at + 6.6);
        t.piece("louder", at + 6.7);
        assert!(matches!(end(&mut t, at + 6.7).0, Heard::Final { text, by: By::Call, .. } if text == "Louder."));
    }

    #[test]
    fn a_new_sentence_after_a_lost_one_keeps_its_exact_words() {
        let mut t = Takes::default();
        t.began(0.0, true, true);
        t.ended(1.0);
        t.sent(1.0);
        t.piece("next song", 1.1);
        let (_, at) = end(&mut t, 1.1);
        // The call never writes anything about the first one.
        t.began(at + 0.5, true, true);
        t.ended(at + 1.5);
        t.sent(at + 1.5);
        t.piece("send it to sam", at + 1.6);
        t.exact_piece("Send it to Sam", at + 1.7);
        t.exact_done("Send it to Sam.", at + 1.8);
        assert!(matches!(end(&mut t, at + 1.8).0, Heard::Final { text, by: By::Call, .. } if text == "Send it to Sam."));
    }

    /// Twenty seconds were said before the call opened. The first half is written down long before the rest is
    /// even sent.
    #[test]
    fn the_first_half_of_a_long_sentence_is_not_the_whole() {
        for writes_early in [true, false] {
            let mut t = Takes::default();
            t.began(0.0, true, true);
            t.ended(20.0);
            t.piece("half of it was not understood", 20.1);
            // It is sent a quarter faster than life.
            for i in 0..1600 {
                let at = 20.1 + f64::from(i) * 0.01;
                t.unsent(20.0 - f64::from(i) * 0.0125, at);
                if i == 500 && writes_early {
                    t.exact_piece("Send it to Sam", at);
                }
                t.tick(at);
            }
            assert!(!t.reports().iter().any(|h| matches!(h, Heard::Final { .. })), "too early");
            t.unsent(0.0, 36.1);
            t.sent(36.1);
            t.exact_piece(if writes_early { " but not to Tom." } else { "Send it to Sam but not to Tom." }, 36.4);
            let (h, _) = end(&mut t, 36.4);
            assert!(matches!(&h, Heard::Final { text, by: By::Call, .. } if text == "Send it to Sam but not to Tom."), "{h:?}");
        }
    }

    /// Glider heard its own "send it". The call writes that down a moment later, when the user already says
    /// something else.
    #[test]
    fn late_words_of_an_echo_are_no_part_of_the_next_sentence() {
        let mut t = Takes::default();
        t.began(0.0, true, true);
        t.ended(1.0);
        t.sent(1.0);
        t.drop_echo("send it", 1.1);
        assert!(matches!(t.reports().last(), Some(Heard::Nothing { .. })));
        t.began(1.4, true, true);
        t.exact_piece("Send it", 1.5);
        t.exact_done("Send it.", 1.6);
        t.ended(1.9);
        t.sent(1.9);
        t.exact_piece("Better not", 2.2);
        t.exact_done("Better not.", 2.4);
        t.piece("better not", 2.4);
        let (h, _) = end(&mut t, 2.4);
        assert!(matches!(&h, Heard::Final { text, by: By::Call, .. } if text == "Better not."), "{h:?}");
    }

    #[test]
    fn half_a_sentence_from_a_broken_call_is_not_exact() {
        let mut t = Takes::default();
        t.began(0.0, true, true);
        t.exact_piece("Send it to Sam", 0.8);
        t.ended(1.5);
        t.without_exact();
        t.piece("send it to sam not to tom", 1.6);
        let (h, _) = end(&mut t, 1.6);
        assert!(matches!(h, Heard::Final { text, by: By::Local, .. } if text == "send it to sam not to tom"));
    }

    #[test]
    fn drafts_are_only_trusted_after_good_ones() {
        let mut t = Takes::default();
        for i in 0..6 {
            let at = f64::from(i) * 10.0;
            t.began(at, true, true);
            t.draft("open the", false, at + 0.3);
            t.draft("open the mail", false, at + 0.5);
            let trusted = t.reports().iter().any(|h| matches!(h, Heard::Draft { agreed: true, .. }));
            assert_eq!(trusted, i >= 5, "sentence {i}");
            t.exact_piece("Open the mail.", at + 0.9);
            t.ended(at + 1.0);
            t.piece("open the mail", at + 1.0);
            t.sent(at + 1.1);
            t.exact_done("Open the mail.", at + 1.2);
            assert!(matches!(end(&mut t, at + 1.2).0, Heard::Final { by: By::Call, .. }));
        }
    }
}
