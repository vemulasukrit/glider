//! When speech is meant for Glider, and when the voice call opens and closes. Pure: time comes in with
//! the events, nothing waits.

use std::collections::VecDeque;

use glider_core::Mood;

use crate::Hearing;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    Began,
    Ended,
    /// Shortcut, orb, typing, the name, or a known phrase.
    Wake,
    Mood(Mood),
    /// A whole sentence is there. `bye` = "thanks", "that's all": the talk is over.
    Sentence { bye: bool },
    /// "Stop". The call can close, but what the user says next is still meant for Glider.
    Stopped,
    /// The words were for somebody else. Twice in a row means: stop listening so eagerly.
    NotForUs,
    /// The last sentence was an order that Glider follows.
    ForUs,
    Opened,
    /// `reset` = the clock time at which the plan's allowance comes back, if known.
    Refused { reset: Option<f64> },
    Lost,
    /// How far the plan's own meter moved during so many connected seconds, in percent points.
    Burn { points: f32, seconds: f32 },
    /// Another program records, so near speech is probably part of a meeting.
    Busy(bool),
    /// The microphone was turned on or off. A call without a microphone only costs money.
    Mic(bool),
    Tick,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    Open,
    Close,
    /// The call is too expensive. Leave it shut and use this PC's own ear. Tell the user once.
    UseLocal,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Call {
    Closed,
    Opening,
    Open { since: f64 },
}

/// The meter counts in whole points, so shorter counts prove nothing.
/// So many sentences in a row for somebody else, and it waits for its name again.
const WRONG: u8 = 6;
const PROOF_SECONDS: f32 = 300.0;
const FIRST_RETRY: f64 = 600.0;
const LATER_RETRY: f64 = 3600.0;

pub struct Policy {
    h: Hearing,
    mood: Mood,
    awake_until: f64,
    call: Call,
    speaking: bool,
    /// When the last speech ended, or the call opened.
    quiet_since: f64,
    /// When the last speech began, to learn how long this user pauses.
    pause: f32,
    /// Times of the last sentences.
    sentences: VecDeque<f64>,
    bye: bool,
    wrong_in_a_row: u8,
    busy: bool,
    mic_off: bool,
    /// The user has said something, and its last words are not here yet.
    words_due: bool,
    not_before: f64,
    refused: u32,
    burnt: (f32, f32),
    given_up: bool,
    /// The user told it to stop listening. Only the name, the shortcut or the orb end that.
    dozing: bool,
}

impl Policy {
    pub fn new(h: Hearing) -> Policy {
        Policy {
            h,
            mood: Mood::default(),
            awake_until: f64::MIN,
            call: Call::Closed,
            speaking: false,
            quiet_since: 0.0,
            pause: h.linger_s,
            sentences: VecDeque::new(),
            bye: false,
            wrong_in_a_row: 0,
            busy: false,
            mic_off: false,
            words_due: false,
            not_before: f64::MIN,
            refused: 0,
            burnt: (0.0, 0.0),
            given_up: false,
            dozing: false,
        }
    }

    /// Speech is worth handing on. While another program records, only the name counts.
    pub fn hears(&self, now: f64) -> bool {
        self.is_awake(now) || (self.h.passive && !self.busy && !self.dozing && !self.mic_off)
    }

    /// "Stop listening".
    pub fn doze(&mut self, now: f64) {
        self.awake_until = now;
        self.bye = true;
        self.dozing = true;
    }

    /// Near speech is meant for Glider now. In a meeting an open question or a running task is not enough:
    /// a "yes" to a colleague must not send a mail.
    pub fn is_awake(&self, now: f64) -> bool {
        ((self.mood.working || self.mood.asking) && !self.busy) || self.mood.live || now < self.awake_until
    }

    /// There is something that a lone "stop" can stop.
    pub fn is_at_work(&self) -> bool {
        self.mood.working || self.mood.asking || self.mood.live
    }

    /// While words are still on their way the call must not be closed, or they are lost.
    pub fn words_due(&mut self, due: bool) {
        self.words_due = due;
    }

    pub fn on(&mut self, e: Event, now: f64) -> Option<Do> {
        match e {
            Event::Began => {
                self.learn_pause(now);
                self.speaking = true;
                // The strong ear hears everything that is said near it, or "passive" would mean Windows' weak one.
                if self.hears(now) { self.open(now) } else { None }
            }
            Event::Ended => {
                self.speaking = false;
                self.quiet_since = now;
                None
            }
            Event::Wake => {
                self.wake(now);
                self.open(now)
            }
            Event::Mood(m) => {
                let news = (m.asking && !self.mood.asking) || (m.live && !self.mood.live);
                // The end of a task is the moment when the user answers, but not when it was sent to sleep before that.
                if self.is_awake(now) && !self.dozing {
                    self.wake(now);
                }
                self.mood = m;
                if news && self.is_awake(now) { self.open(now) } else { self.close_if_done(now) }
            }
            Event::Sentence { bye } => {
                self.bye = bye;
                self.awake_until = if bye { now } else { now + f64::from(self.h.awake_s) };
                self.sentences.push_back(now);
                if self.sentences.len() > 3 {
                    self.sentences.pop_front();
                }
                self.close_if_done(now)
            }
            // "Stop, not that one": the next words come at once.
            Event::Stopped => {
                self.wake(now);
                self.close_if_done(now)
            }
            Event::ForUs => {
                self.wrong_in_a_row = 0;
                None
            }
            Event::NotForUs => {
                self.wrong_in_a_row += 1;
                // People may talk next to it for a while: it goes on listening, and the brain tells what is for it.
                if self.wrong_in_a_row >= WRONG {
                    self.awake_until = now;
                    self.bye = true;
                }
                self.close_if_done(now)
            }
            Event::Opened => {
                self.call = Call::Open { since: now };
                self.refused = 0;
                self.quiet_since = self.quiet_since.max(now);
                None
            }
            Event::Refused { reset } => {
                self.call = Call::Closed;
                self.refused += 1;
                let usual = now + if self.refused == 1 { FIRST_RETRY } else { LATER_RETRY };
                self.not_before = reset.unwrap_or(usual);
                None
            }
            Event::Lost => {
                self.call = Call::Closed;
                None
            }
            Event::Burn { points, seconds } => self.burn(points, seconds),
            Event::Busy(busy) => {
                if busy && !self.busy {
                    self.awake_until = now;
                }
                self.busy = busy;
                None
            }
            Event::Mic(on) => {
                self.mic_off = !on;
                self.close_if_done(now)
            }
            Event::Tick => self.close_if_done(now),
        }
    }

    /// The clock time at which a refused call is tried again.
    pub fn again(&self) -> Option<f64> {
        (!self.given_up && self.not_before > f64::MIN).then_some(self.not_before)
    }

    fn wake(&mut self, now: f64) {
        self.awake_until = now + f64::from(self.h.awake_s);
        self.bye = false;
        self.dozing = false;
        self.wrong_in_a_row = 0;
    }

    fn open(&mut self, now: f64) -> Option<Do> {
        self.bye = false;
        if self.call != Call::Closed || self.given_up || self.mic_off || now < self.not_before {
            return None;
        }
        self.call = Call::Opening;
        self.quiet_since = now;
        Some(Do::Open)
    }

    fn learn_pause(&mut self, now: f64) {
        let pause = (now - self.quiet_since) as f32;
        // Longer ones are no pause in a talk but the end of one.
        if self.is_awake(now) && pause < self.h.lively_s {
            self.pause += 0.2 * ((pause * 2.0).clamp(self.h.linger_s, self.h.lively_s.max(self.h.linger_s)) - self.pause);
        }
    }

    fn linger(&self, now: f64) -> f64 {
        let lively = self.sentences.len() == 3 && self.sentences.front().is_some_and(|s| now - s < 60.0);
        if self.bye {
            return 0.0;
        }
        f64::from(if lively || self.mood.asking { self.h.lively_s } else { self.pause })
    }

    fn close_if_done(&mut self, now: f64) -> Option<Do> {
        if self.words_due {
            return None;
        }
        if self.mic_off && self.call != Call::Closed {
            self.call = Call::Closed;
            return Some(Do::Close);
        }
        let Call::Open { since } = self.call else { return None };
        let old_enough = now - since >= f64::from(self.h.floor_s);
        // Who watches Glider work talks to it, and a line that has to be opened first hears everything seconds late.
        let at_work = (self.mood.working || self.mood.asking) && !self.bye && now - self.quiet_since < f64::from(self.h.awake_s);
        if self.mood.live || at_work || self.speaking || !old_enough || now - self.quiet_since < self.linger(now) {
            return None;
        }
        self.call = Call::Closed;
        Some(Do::Close)
    }

    fn burn(&mut self, points: f32, seconds: f32) -> Option<Do> {
        self.burnt.0 += points.max(0.0);
        self.burnt.1 += seconds;
        let a_minute = self.burnt.0 / (self.burnt.1 / 60.0).max(0.01);
        if self.given_up || self.burnt.1 < PROOF_SECONDS || a_minute <= self.h.burn_limit {
            return None;
        }
        self.given_up = true;
        self.call = Call::Closed;
        Some(Do::UseLocal)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn awake() -> Policy {
        let mut p = Policy::new(Hearing::default());
        assert_eq!(p.on(Event::Wake, 0.0), Some(Do::Open));
        p.on(Event::Opened, 1.0);
        p
    }

    /// The first second at which it wants to close.
    fn closes(p: &mut Policy, from: u32) -> Option<u32> {
        (from..from + 200).find(|t| p.on(Event::Tick, f64::from(*t)) == Some(Do::Close))
    }

    #[test]
    fn asleep_it_never_opens() {
        let mut p = Policy::new(Hearing::default());
        p.doze(0.0);
        for t in 0..1000 {
            assert_eq!(p.on(Event::Began, f64::from(t) * 4.0), None);
            assert_eq!(p.on(Event::Ended, f64::from(t) * 4.0 + 2.0), None);
        }
    }

    #[test]
    fn never_closed_before_the_floor() {
        let mut p = awake();
        p.on(Event::Sentence { bye: true }, 3.0);
        assert_eq!(closes(&mut p, 3), Some(16));
    }

    #[test]
    fn it_sleeps_when_told_also_while_a_task_ends() {
        let mut p = awake();
        p.on(Event::Mood(Mood { working: true, ..Mood::default() }), 20.0);
        p.doze(21.0);
        p.on(Event::Mood(Mood::default()), 25.0);
        assert!(!p.hears(26.0), "the end of the task does not wake it");
        assert_eq!(p.on(Event::Began, 30.0), None);
        p.on(Event::Wake, 40.0);
        assert!(p.hears(41.0));
    }

    #[test]
    fn it_stays_open_through_a_talk_and_longer_with_a_question() {
        let mut p = awake();
        p.on(Event::Began, 20.0);
        assert_eq!(p.on(Event::Tick, 40.0), None, "somebody is speaking");
        p.on(Event::Ended, 41.0);
        let quiet = closes(&mut p, 41).unwrap() - 41;
        assert!((120..=125).contains(&quiet), "{quiet}");

        let mut p = awake();
        p.on(Event::Ended, 20.0);
        p.on(Event::Mood(Mood { asking: true, ..Mood::default() }), 20.0);
        assert_eq!(closes(&mut p, 20), None, "a question waits, so does the line");
    }

    #[test]
    fn work_does_not_close_it_and_live_stays() {
        let mut p = awake();
        p.on(Event::Ended, 20.0);
        assert_eq!(p.on(Event::Mood(Mood { working: true, ..Mood::default() }), 20.5), None);
        assert_eq!(closes(&mut p, 21), None, "whoever watches it work talks to it");
        assert_eq!(p.on(Event::Mood(Mood::default()), 221.0), Some(Do::Close), "the work is over, and nobody has spoken for long");
        let mut p = awake();
        p.on(Event::Mood(Mood { live: true, ..Mood::default() }), 2.0);
        assert_eq!(closes(&mut p, 2), None);
    }

    #[test]
    fn falls_asleep_and_wakes_by_a_question() {
        let mut p = Policy::new(Hearing { awake_s: 75.0, passive: false, ..Hearing::default() });
        p.on(Event::Wake, 0.0);
        p.on(Event::Opened, 1.0);
        p.on(Event::Sentence { bye: false }, 5.0);
        assert!(p.is_awake(79.0) && !p.is_awake(81.0));
        assert_eq!(closes(&mut p, 5), Some(121));
        assert_eq!(p.on(Event::Began, 130.0), None);
        assert_eq!(p.on(Event::Mood(Mood { asking: true, ..Mood::default() }), 131.0), Some(Do::Open));
    }

    #[test]
    fn many_wrong_ones_in_a_row_and_a_meeting_put_it_to_sleep() {
        let mut p = awake();
        for _ in 1..WRONG {
            p.on(Event::NotForUs, 5.0);
        }
        assert!(p.is_awake(6.0));
        p.on(Event::NotForUs, 9.0);
        assert!(!p.is_awake(10.0));
        let mut p = awake();
        p.on(Event::Busy(true), 5.0);
        assert!(!p.is_awake(6.0));
        p.on(Event::Wake, 7.0);
        p.on(Event::Busy(true), 8.0);
        assert!(p.is_awake(9.0), "the name counts in a meeting too");
    }

    #[test]
    fn in_a_meeting_a_question_does_not_listen_to_everybody() {
        let mut p = Policy::new(Hearing::default());
        p.on(Event::Busy(true), 0.0);
        assert_eq!(p.on(Event::Mood(Mood { asking: true, ..Mood::default() }), 1.0), None);
        assert!(!p.is_awake(2.0) && p.is_at_work());
        assert_eq!(p.on(Event::Began, 2.0), None);
        assert_eq!(p.on(Event::Wake, 3.0), Some(Do::Open), "the name and the shortcut still do");
        p.on(Event::Busy(false), 200.0);
        assert!(p.is_awake(200.0));
    }

    #[test]
    fn without_a_microphone_there_is_no_call() {
        let mut p = awake();
        p.on(Event::Mood(Mood { live: true, ..Mood::default() }), 2.0);
        // The last words of the user are still written down.
        p.words_due(true);
        assert_eq!(p.on(Event::Mic(false), 3.0), None);
        p.words_due(false);
        assert_eq!(p.on(Event::Tick, 4.0), Some(Do::Close));
        assert_eq!(p.on(Event::Wake, 5.0), None);
        assert_eq!(p.on(Event::Mic(true), 6.0), None);
        assert_eq!(p.on(Event::Wake, 7.0), Some(Do::Open));
    }

    #[test]
    fn a_call_is_not_closed_before_the_last_words_are_here() {
        let mut p = awake();
        p.on(Event::Mood(Mood { working: true, ..Mood::default() }), 2.0);
        p.on(Event::Began, 20.0);
        p.on(Event::Ended, 22.0);
        p.words_due(true);
        assert_eq!(p.on(Event::Tick, 22.1), None);
        p.words_due(false);
        assert_eq!(p.on(Event::Tick, 60.0), None, "more words may come while it works");
        assert_eq!(p.on(Event::Tick, 200.0), None, "it still works");
        p.words_due(true);
        assert_eq!(p.on(Event::Mood(Mood::default()), 300.0), None, "the last words are not here yet");
        p.words_due(false);
        assert_eq!(p.on(Event::Tick, 301.0), Some(Do::Close));
    }

    #[test]
    fn after_a_stop_the_next_words_are_heard_at_once() {
        let mut p = awake();
        p.on(Event::Ended, 20.0);
        assert_eq!(p.on(Event::Stopped, 20.3), None);
        assert!(p.is_awake(60.0));
        assert_eq!(p.on(Event::Tick, 40.0), None);
    }

    #[test]
    fn refused_calls_wait_longer_and_longer() {
        let mut p = Policy::new(Hearing::default());
        assert_eq!(p.on(Event::Wake, 0.0), Some(Do::Open));
        p.on(Event::Refused { reset: None }, 1.0);
        assert_eq!(p.on(Event::Wake, 500.0), None);
        assert_eq!(p.on(Event::Wake, 602.0), Some(Do::Open));
        p.on(Event::Refused { reset: Some(700.0) }, 603.0);
        assert_eq!(p.again(), Some(700.0));
        assert_eq!(p.on(Event::Wake, 701.0), Some(Do::Open));
    }

    #[test]
    fn too_expensive_is_only_believed_after_five_minutes() {
        let mut p = awake();
        assert_eq!(p.on(Event::Burn { points: 20.0, seconds: 180.0 }, 200.0), None);
        assert_eq!(p.on(Event::Burn { points: 5.0, seconds: 150.0 }, 400.0), Some(Do::UseLocal));
        assert_eq!(p.on(Event::Wake, 9_999.0), None);
        let mut p = awake();
        assert_eq!(p.on(Event::Burn { points: 3.0, seconds: 600.0 }, 700.0), None);
    }
}
