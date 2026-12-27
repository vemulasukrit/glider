//! The listening thread. Every 10 ms of sound goes through here: the PC's own sound is taken out, the
//! speech check runs, and only while somebody speaks the recogniser gets anything to do.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::time::Duration;

use anyhow::{Context, Result};
use glider_core::*;

use crate::call::{Calls, Ear, News};
use crate::calm::Calm;
use crate::echo::{BLOCK, Echo};
use crate::gate::{Edge, Gate, STEP};
use crate::own::Own;
use crate::policy::{Do, Event, Policy};
use crate::sound::{Down, Small, loudness, power};
use crate::takes::{SURE, Takes, plain};
use crate::person::Person;
use crate::whose::{Whose, Witness};
use crate::{Better, FORBIDS, Frame, Guess, Lips, Local, OnHeard, Options, OwnWord, PHRASES, STOP_WORDS, Source, hold};

pub(crate) enum Order {
    Listen(bool),
    Wake,
    Hint(Hint),
    Mood(Mood),
    NotForUs(Take),
    ForUs(Take),
    Doze,
    /// Another one is spoken from now on.
    Language,
    /// Glider is about to say this.
    Saying(String),
    Learn(OwnWord, Arc<dyn Fn(u8) + Send + Sync>),
    Over,
}

/// So much sound from before the speech check noticed something is kept (blocks of 16 ms). It holds the
/// first sound of the first word.
const BEFORE: usize = 24;
/// The noise of the room is looked at once in so many blocks.
const NOISE_LOOK: u32 = 6;
/// While asleep, look for the name after so many blocks of speech, not only at the first pause.
const EARLY_LOOK: u32 = 60;
/// Speech that never ends and never calls Glider is a television. It is forgotten after so many seconds. Speech
/// that is for Glider may take as long as it likes.
const LONGEST: f64 = 60.0;
/// Sound of the current take that no call has got yet. All of the longest take fits, with the moment before it,
/// so a sentence that says "Glider" only at its end loses nothing.
pub(crate) const FOR_CALL: usize = 65 * 16_000;
/// Exact words can still come so long after a take was thrown away. They must not begin a new one.
const ECHO_OF_DROPPED: f64 = 2.5;
/// So long after Glider's last sound its words may still be in the room. Not longer: "send it" right after
/// "Shall I send it?" is the user's answer, although Glider has just said the same words.
const OWN_WORDS_S: f64 = 0.5;
/// So long after its last word the PC's sound is still looked at. Wireless speakers can be a second late.
const LATE_S: f64 = 3.0;
const RETRY: Duration = Duration::from_secs(1);
/// Below this power (-65 dB) the PC is silent.
const AUDIBLE: f32 = 3e-7;
/// Somebody spoke while Glider did, and it is not clear who.
const AGAIN: &str = "Was that you? Please say it again.";

/// These words end a talk, so listening goes back to sleep.
const BYE: &[&str] = &["thanks", "thank you", "thats all", "that is all", "bye", "goodbye", "be quiet"];
/// After these it waits for its name.
const DOZE: &[&str] = &["stop listening", "dont listen", "be quiet"];

pub(crate) fn start(o: Options, on: OnHeard, lips: Lips) -> Result<Sender<Order>> {
    let (to, from) = channel();
    let (tell, mut news) = channel();
    let calls = match &o.exact {
        Some(Better::Claude(warm)) => {
            let (line, its_news) = warm.take().context("this ear listens for somebody else already")?;
            news = its_news;
            Some(Ear::Claude(line))
        }
        Some(Better::ChatGpt(e)) => {
            let rt = tokio::runtime::Handle::try_current().context("a voice call needs a tokio runtime")?;
            Some(Ear::ChatGpt(Calls::new(e.clone(), o.hearing.catch_up, rt, tell)))
        }
        None => None,
    };
    std::thread::Builder::new().name("glider-ears".into()).spawn(move || Ears::new(o, on, lips, calls, news).run(&from))?;
    Ok(to)
}

/// Stands in for the recogniser of this PC and hears no words.
#[derive(Default)]
struct Silent {
    piece: u64,
    over: Vec<Guess>,
}

impl Local for Silent {
    fn hint(&mut self, _: &[&str], _: &Hint) {}
    fn begin(&mut self, piece: u64) {
        self.piece = piece;
    }
    fn feed(&mut self, _: &[i16]) {}
    fn peek(&mut self) {}
    fn end(&mut self, _: bool) {
        self.over.push(Guess::Done { piece: self.piece, text: String::new(), sure: 0.0 });
    }
    fn news(&mut self) -> Vec<Guess> {
        std::mem::take(&mut self.over)
    }
}

struct Ears {
    /// The letters of the language he speaks, where English has none of them.
    letters: &'static [std::ops::RangeInclusive<char>],
    o: Options,
    on: OnHeard,
    lips: Lips,

    listening: bool,
    source: Option<Box<dyn Source>>,
    /// The user was already told that there is no microphone.
    told_no_mic: bool,
    told_no_words: bool,
    /// What is wrong with the microphone, as the user was told.
    trouble: Option<&'static str>,

    /// The time in the room of the sound that is worked on now.
    now: f64,
    mic: Down,
    pc: Down,
    mic_block: Vec<i16>,
    pc_block: Vec<i16>,
    echo: Echo,
    gate: Gate,
    calm: Calm,
    before: VecDeque<[i16; BLOCK]>,
    spoken_blocks: u32,
    quiet_blocks: u32,

    local: Option<Box<dyn Local>>,
    /// The recogniser of this PC works. With a better ear it rests, because it costs a whole processor core.
    on_this_pc: bool,
    hint: Hint,
    piece: u64,
    /// Results for older pieces belong to a take that is over.
    first_piece: u64,

    calls: Option<Ear>,
    call_news: Receiver<(u64, News)>,
    /// The sound of this take, until it is clear that it is for Glider and a call is open.
    for_call: Vec<i16>,
    deaf_until: f64,

    takes: Takes,
    policy: Policy,
    mood: Mood,
    shared: bool,
    level: f32,
    own: Own,
    learning: Option<(OwnWord, Arc<dyn Fn(u8) + Send + Sync>)>,
    /// The sound of the current piece, for the user's own words.
    piece_sound: Vec<i16>,
    /// What Glider said lately, and when.
    said: VecDeque<(f64, Vec<String>)>,
    /// Glider was speaking when this take began.
    over_own_voice: bool,
    /// The takes in which Glider spoke too, and whose voice that was. Their last words may come late.
    own_takes: VecDeque<(Take, Whose)>,
    witness: Witness,
    /// Whose voice this take is, as far as that is known.
    whose: Whose,
    /// Who speaks, and in which take.
    person: Person,
    person_in: Option<Take>,
    /// The user was asked to say it again, and nothing clear has come since.
    asked_again: bool,
    /// When Glider's voice was last heard.
    last_spoke: f64,
    take_began: f64,
}

impl Ears {
    fn new(o: Options, on: OnHeard, lips: Lips, calls: Option<Ear>, call_news: Receiver<(u64, News)>) -> Ears {
        let now = (o.clock)();
        Ears {
            letters: glider_core::settings::spoken().letters,
            listening: o.mic == Mic::Open,
            source: None,
            told_no_mic: false,
            told_no_words: false,
            trouble: None,
            now,
            mic: Down::new(),
            pc: Down::new(),
            mic_block: Vec::with_capacity(BLOCK + 160),
            pc_block: Vec::with_capacity(BLOCK + 160),
            echo: Echo::new(),
            gate: Gate::new(),
            calm: Calm::new(),
            before: VecDeque::with_capacity(BEFORE + 1),
            spoken_blocks: 0,
            quiet_blocks: 0,
            local: None,
            on_this_pc: o.exact.is_none() || o.hearing.pc_too,
            hint: Hint::default(),
            piece: 0,
            first_piece: 0,
            calls,
            call_news,
            for_call: Vec::new(),
            deaf_until: 0.0,
            takes: Takes::default(),
            policy: {
                let mut p = Policy::new(o.hearing);
                p.on(Event::Mic(o.mic == Mic::Open), now);
                p
            },
            mood: Mood::default(),
            shared: false,
            level: 0.0,
            own: Own::load(),
            learning: None,
            piece_sound: Vec::new(),
            said: VecDeque::new(),
            over_own_voice: false,
            own_takes: VecDeque::new(),
            witness: Witness::new(),
            whose: Whose::Unclear,
            person: Person::new(),
            person_in: None,
            asked_again: false,
            last_spoke: f64::NEG_INFINITY,
            take_began: 0.0,
            o,
            on,
            lips,
        }
    }

    fn run(mut self, from: &Receiver<Order>) {
        loop {
            if !self.take_orders(from) {
                return;
            }
            if self.listening && self.local.is_none() {
                self.open_local();
            }
            match self.source.as_mut().map(|s| s.next()) {
                Some(Some((mic, pc))) => {
                    self.keep_time();
                    self.look_for_trouble();
                    self.frame(&mic, &pc);
                }
                Some(None) => self.source = None,
                None if self.listening => self.open_source(),
                None => self.now = (self.o.clock)(),
            }
            if hold(&self.lips).as_ref().is_some_and(|l| l.is_speaking()) {
                self.last_spoke = self.now;
            }
            self.words_of_this_pc();
            self.news_of_the_call();
            if let Some(c) = &self.calls {
                self.takes.unsent(c.unsent(), self.now);
            }
            self.takes.tick(self.now);
            self.policy.words_due(self.takes.is_meant());
            let due = self.policy.on(Event::Tick, self.now);
            self.call(due);
            self.report();
        }
    }

    /// Without a microphone this waits for the next order, so it costs nothing.
    fn take_orders(&mut self, from: &Receiver<Order>) -> bool {
        if self.source.is_none() {
            // An open call has to be closed by this loop, so it must not fall asleep before.
            let busy = self.takes.current().is_some() || self.calls.as_ref().is_some_and(|c| c.is_on());
            let first = match (busy, self.listening) {
                (true, _) => from.recv_timeout(Duration::from_millis(10)),
                // The first try is at once. Later ones wait, unless there is an order.
                (_, true) if !self.told_no_mic => from.recv_timeout(Duration::ZERO),
                (_, true) => from.recv_timeout(RETRY),
                _ => from.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match first {
                Ok(o) => {
                    if !self.order(o) {
                        return false;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return false,
            }
        }
        loop {
            match from.try_recv() {
                Ok(o) => {
                    if !self.order(o) {
                        return false;
                    }
                }
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Disconnected) => return false,
            }
        }
    }

    fn order(&mut self, o: Order) -> bool {
        match o {
            Order::Over => return false,
            Order::Listen(on) => self.listen(on),
            Order::Wake => self.wake(),
            Order::Hint(h) => {
                if h != self.hint {
                    self.hint = h;
                    self.give_hint();
                }
            }
            Order::Mood(m) => {
                self.mood = m;
                let what = self.policy.on(Event::Mood(m), self.now);
                self.call(what);
            }
            Order::Doze => {
                self.policy.doze(self.now);
                let what = self.policy.on(Event::Tick, self.now);
                self.call(what);
            }
            Order::Language => {
                self.letters = glider_core::settings::spoken().letters;
                if let Some(Ear::Claude(line)) = &self.calls {
                    line.renew();
                }
            }
            Order::NotForUs(take) => {
                // Said while the take was still open: then nothing more about it is wanted.
                if self.takes.current() == Some(take) {
                    self.drop_take();
                }
                let what = self.policy.on(Event::NotForUs, self.now);
                self.call(what);
            }
            Order::ForUs(take) => {
                if self.person_in == Some(take) {
                    self.person.obeyed();
                }
                let what = self.policy.on(Event::ForUs, self.now);
                self.call(what);
            }
            Order::Saying(text) => {
                self.said.push_back((self.now, plain(&text)));
                if self.said.len() > 20 {
                    self.said.pop_front();
                }
            }
            Order::Learn(word, done) => {
                self.own.forget(word);
                self.learning = Some((word, done));
            }
        }
        true
    }

    fn listen(&mut self, on: bool) {
        self.listening = on;
        if on {
            self.told_no_mic = false;
            self.policy.on(Event::Mic(true), self.now);
            // In this way of working the user has just asked for it with a key or the orb.
            if self.o.mic != Mic::Open {
                self.wake();
            }
            return;
        }
        if self.gate.is_speaking() {
            self.end_of_speech(self.now, false);
        }
        self.gate = Gate::new();
        self.before.clear();
        self.source = None;
        self.set_level(0.0);
        self.policy.words_due(self.takes.is_meant());
        let what = self.policy.on(Event::Mic(false), self.now);
        self.call(what);
    }

    fn wake(&mut self) {
        let what = self.policy.on(Event::Wake, self.now);
        self.takes.is_for_us();
        self.call(what);
    }

    /// Opening and closing the exact ear. Without one there is nothing to do.
    fn call(&mut self, what: Option<Do>) {
        let Some(calls) = &mut self.calls else { return };
        match what {
            Some(Do::Open) => {
                calls.open(&self.hint.names);
                self.tell(Heard::Door(Door::Opening));
            }
            Some(Do::Close) => {
                calls.close();
                self.takes.without_exact();
                self.tell(Heard::Door(Door::Closed));
            }
            Some(Do::UseLocal) => {
                calls.close();
                self.takes.without_exact();
                self.hear_on_this_pc(true);
                self.tell(Heard::Door(Door::Limited { again: None }));
                self.tell(Heard::Trouble("The ChatGPT voice used too much of your plan, so from now on I listen on this PC.".into()));
            }
            None => {}
        }
        self.share();
    }

    /// Hands the sound of this take to the call, once it is clear that both exist and belong together.
    fn share(&mut self) {
        let Some(calls) = self.calls.as_ref().filter(|c| c.is_on()) else { return };
        if self.for_call.is_empty() || !self.takes.is_meant() {
            return;
        }
        calls.feed(&self.for_call);
        self.for_call.clear();
        self.takes.with_exact(self.now);
        if !self.gate.is_speaking() {
            calls.mark();
        }
    }

    fn news_of_the_call(&mut self) {
        while let Ok((number, news)) = self.call_news.try_recv() {
            let mine = self.calls.as_ref().is_some_and(|c| c.is_on() && c.number() == number);
            match news {
                // The bill of an older call still counts.
                News::Used { seconds } => self.tell(Heard::Used { seconds }),
                News::Burn { points, seconds } => {
                    let what = self.policy.on(Event::Burn { points, seconds }, self.now);
                    self.call(what);
                }
                _ if !mine => {}
                News::Opened => {
                    self.policy.on(Event::Opened, self.now);
                    self.hear_on_this_pc(false);
                    self.tell(Heard::Door(Door::Open));
                }
                News::Piece(text) => self.exact_words(&text),
                News::Done(text) => self.takes.exact_done(&text, self.now),
                News::Sent => self.takes.sent(self.now),
                News::Refused { reset } => {
                    self.policy.on(Event::Refused { reset: reset.map(|s| self.now + s) }, self.now);
                    self.no_call(Door::Limited { again: self.policy.again() });
                }
                News::Trouble(why) => self.tell(Heard::Trouble(why)),
                News::Lost => {
                    self.policy.on(Event::Lost, self.now);
                    self.no_call(Door::Closed);
                }
            }
        }
    }

    /// The call is gone. This PC's own words have to do.
    fn no_call(&mut self, door: Door) {
        self.hear_on_this_pc(true);
        if let Some(c) = &mut self.calls {
            c.close();
        }
        self.takes.without_exact();
        self.tell(Heard::Door(door));
    }

    fn exact_words(&mut self, text: &str) {
        // Late words of something that was thrown away, or Glider's own.
        if self.takes.current().is_none() && (self.now < self.deaf_until || self.is_own_voice(text)) {
            return;
        }
        self.takes.exact_piece(text, self.now);
    }

    fn drop_take(&mut self) {
        self.takes.drop_it();
        self.first_piece = self.piece + 1;
        self.deaf_until = self.now + ECHO_OF_DROPPED;
        self.for_call.clear();
    }

    // ---- opening things ----

    /// A muted microphone works, but nothing comes. The user must not have to guess that.
    fn look_for_trouble(&mut self) {
        let now = self.source.as_ref().and_then(|s| s.trouble());
        if now != self.trouble {
            self.trouble = now;
            if let Some(what) = now {
                self.tell(Heard::Trouble(what.into()));
            }
        }
    }

    fn open_source(&mut self) {
        match (self.o.sound_in)() {
            Ok(s) => {
                self.source = Some(s);
                // Another microphone or loudspeaker has another way through the room.
                self.witness = Witness::new();
                self.told_no_mic = false;
                self.now = (self.o.clock)();
            }
            Err(e) => {
                if !self.told_no_mic {
                    self.told_no_mic = true;
                    self.tell(Heard::Trouble(format!("I cannot hear you: {e}.")));
                }
            }
        }
    }

    /// Which ear works from now on. The loop opens it.
    fn hear_on_this_pc(&mut self, yes: bool) {
        // Whoever uses Claude's ear is told when it fails, and is not left with the weak one of Windows.
        let yes = (yes && !self.calls.as_ref().is_some_and(Ear::is_claude)) || self.o.hearing.pc_too;
        if self.on_this_pc != yes {
            (self.on_this_pc, self.local) = (yes, None);
        }
    }

    fn open_local(&mut self) {
        if self.told_no_words {
            return;
        }
        let open: Result<Box<dyn Local>> = if self.on_this_pc { (self.o.local)() } else { Ok(Box::new(Silent::default())) };
        match open {
            Ok(mut l) => {
                if self.gate.is_speaking() {
                    l.begin(self.piece);
                }
                self.local = Some(l);
                self.give_hint();
            }
            Err(e) => {
                self.told_no_words = true;
                self.tell(Heard::Trouble(format!("I can hear sound but no words on this PC: {e}.")));
            }
        }
    }

    fn give_hint(&mut self) {
        if let Some(l) = &mut self.local {
            l.hint(PHRASES, &self.hint);
        }
    }

    // ---- sound ----

    /// Sound that waited while this thread was busy is older than "now". Its own length tells how old.
    fn keep_time(&mut self) {
        let clock = (self.o.clock)();
        let next = self.now + 0.01;
        self.now = if next > clock || clock - next > 2.0 { clock } else { next + (clock - next).min(0.002) };
    }

    fn frame(&mut self, mic: &Frame, pc: &Frame) {
        let (mic, pc): (Small, Small) = (self.mic.run(mic), self.pc.run(pc));
        self.mic_block.extend_from_slice(&mic);
        self.pc_block.extend_from_slice(&pc);
        if self.mic_block.len() < BLOCK {
            return;
        }
        let mut now = ([0; BLOCK], [0; BLOCK]);
        now.0.copy_from_slice(&self.mic_block[..BLOCK]);
        now.1.copy_from_slice(&self.pc_block[..BLOCK]);
        self.mic_block.drain(..BLOCK);
        self.pc_block.drain(..BLOCK);
        if let Some(c) = &self.calls
            && power(&now.1) > AUDIBLE
        {
            c.played();
        }
        if let Some(c) = &mut self.calls
            && self.policy.hears(self.now)
        {
            c.prepare();
        }
        let clean = self.echo.run(&now.0, &now.1, self.gate.is_speaking());
        // Glider speaks, or has just stopped, or somebody spoke over it and is not done yet.
        if self.now - self.last_spoke < LATE_S || (self.over_own_voice && self.takes.current().is_some()) {
            self.witness.note(&now.0, &now.1, &clean.sound, self.gate.is_speaking());
        } else {
            self.witness.rest();
        }
        self.block(&clean.sound, clean.person);
    }

    fn block(&mut self, sound: &[i16; BLOCK], person: bool) {
        let was_speaking = self.gate.is_speaking();
        let edge = self.gate.step(sound, person);
        if self.gate.is_speaking() && was_speaking {
            self.spoken_blocks += 1;
            self.hear(sound);
            if self.spoken_blocks == EARLY_LOOK
                && !self.takes.is_meant()
                && let Some(l) = &mut self.local
            {
                l.peek();
            }
        }
        if !self.gate.is_speaking() {
            self.quiet_blocks += 1;
            if self.quiet_blocks >= NOISE_LOOK
                && person
                && let Some(last) = self.before.back()
            {
                self.calm.learn(last, sound);
                self.quiet_blocks = 0;
            }
        }
        if self.before.len() == BEFORE {
            self.before.pop_front();
        }
        self.before.push_back(*sound);
        self.set_level(if person { loudness(power(sound)) } else { 0.0 });

        match edge {
            Some(Edge::Began { ago }) => {
                trail::note("  somebody speaks");
                self.start_of_speech(ago);
            }
            Some(Edge::Pause) => {
                if let Some(l) = &mut self.local {
                    l.peek();
                }
            }
            Some(Edge::Ended { ago }) => {
                self.hear(sound);
                self.end_of_speech(self.now - f64::from(ago) * STEP, true);
            }
            Some(Edge::Sound(what)) => self.tell(Heard::Sound { what, at: self.now }),
            None => {}
        }
        let is_long = self.takes.current().is_some() && self.now - self.take_began > LONGEST;
        if is_long && self.gate.is_speaking() && !self.takes.is_meant() {
            self.end_of_speech(self.now, false);
            self.drop_take();
            self.gate = Gate::new();
        }
    }

    fn hear(&mut self, sound: &[i16; BLOCK]) {
        // The call gets the sound as it is; its model copes better with noise than with repairs.
        if self.calls.is_some() {
            // Only a very long talk without a call comes here. The newest sound counts. One second at once,
            // because all the rest has to move.
            if self.for_call.len() + BLOCK > FOR_CALL {
                self.for_call.drain(..16_000);
            }
            self.for_call.extend_from_slice(sound);
            self.share();
            self.person.hear(sound);
        }
        let sound = self.calm.run(sound);
        if let Some(l) = &mut self.local {
            l.feed(&sound);
        }
        // Only short words are looked up in it, and a talk may go on for hours.
        if self.piece_sound.len() < FOR_CALL {
            self.piece_sound.extend_from_slice(&sound);
        }
    }

    fn start_of_speech(&mut self, ago: u32) {
        let at = self.now - f64::from(ago) * STEP;
        let was_over = self.over_own_voice;
        let speaking = self.be_quiet();
        if self.source.as_ref().is_some_and(|s| s.shared()) != self.shared {
            self.shared = !self.shared;
            self.policy.on(Event::Busy(self.shared), self.now);
        }
        let new = self.takes.current().is_none();
        // Windows alone hears too much nonsense to listen without the name.
        let meant = self.policy.is_awake(self.now) || (self.calls.is_some() && self.policy.hears(self.now)) || self.learning.is_some();
        self.piece += 1;
        if new {
            self.first_piece = self.piece;
            self.take_began = at;
            self.for_call.clear();
        }
        self.takes.began(at, meant, false);
        if new {
            self.person.begin();
            self.person_in = self.takes.current();
        }
        if self.over_own_voice
            && (new || !was_over)
            && let Some(take) = self.takes.current()
        {
            self.whose = Whose::Unclear;
            // The first soft sound comes a little before the speech check is sure.
            self.witness.begin(ago as usize + 3, speaking);
            self.own_takes.push_back((take, self.whose));
            if self.own_takes.len() > 8 {
                self.own_takes.pop_front();
            }
        }
        let what = self.policy.on(Event::Began, self.now);
        self.call(what);

        self.spoken_blocks = 0;
        self.quiet_blocks = 0;
        self.calm.restart();
        self.piece_sound.clear();
        if let Some(l) = &mut self.local {
            l.begin(self.piece);
        }
        let before = std::mem::take(&mut self.before);
        // The block of this moment is already in it.
        for b in &before {
            self.hear(b);
        }
        self.before = before;
        if self.local.is_none() {
            self.takes.piece("", self.now);
        }
    }

    fn end_of_speech(&mut self, at: f64, after_pause: bool) {
        self.takes.ended(at);
        self.policy.on(Event::Ended, at);
        if let Some(c) = &self.calls {
            c.mark();
        }
        if let Some(l) = &mut self.local {
            l.end(after_pause);
        }
        self.judge();
        self.own_word();
    }

    /// The user speaks, so Glider does not. True = it did until now.
    fn be_quiet(&mut self) -> bool {
        let mut lips = hold(&self.lips);
        let speaking = lips.as_ref().is_some_and(|l| l.is_speaking());
        if self.takes.current().is_none() {
            let since = self.now - self.last_spoke;
            self.over_own_voice = speaking || since < OWN_WORDS_S || (since < LATE_S && self.witness.may_sound());
        } else {
            // The user paused, Glider began to answer, and now there is a voice again.
            self.over_own_voice |= speaking;
        }
        if speaking && let Some(l) = lips.as_mut() {
            l.hush();
        }
        speaking
    }

    // ---- words ----

    fn own_word(&mut self) {
        let sound = std::mem::take(&mut self.piece_sound);
        if let Some((word, done)) = &self.learning {
            if let Some(good) = self.own.learn(*word, &sound) {
                done(good);
                self.learning = None;
            }
            self.drop_take();
            return;
        }
        if let Some((word, sure)) = self.own.find(&sound) {
            self.phrase(word, sure);
        }
    }

    fn words_of_this_pc(&mut self) {
        let news = self.local.as_mut().map(|l| l.news()).unwrap_or_default();
        for n in news {
            match n {
                Guess::Draft { piece, text } if piece >= self.first_piece => self.takes.draft(&text, false, self.now),
                Guess::Phrase { piece, text, sure } if piece >= self.first_piece => self.phrase(&text, sure),
                Guess::Done { piece, text, .. } if piece >= self.first_piece => {
                    // Better one stop too many than one that is not heard.
                    if !is_stop(&text) && self.is_own_voice(&text) {
                        self.not_clearly_the_user(&text);
                    } else {
                        self.takes.piece(&text, self.now);
                    }
                }
                _ => {}
            }
        }
    }

    fn phrase(&mut self, text: &str, sure: f32) {
        if text == "glider" {
            if sure >= SURE {
                self.wake();
            }
            return;
        }
        if is_stop(text) {
            let mut lips = hold(&self.lips);
            if let Some(l) = lips.as_mut() {
                l.hush();
            }
            drop(lips);
            // This one word counts in a meeting too, as long as there is something to stop.
            if sure >= SURE && self.policy.is_at_work() {
                self.takes.is_for_us();
            }
        } else if self.is_own_voice(text) {
            return;
        }
        // One lone word like "back" or "yes" in somebody else's talk must not wake it. "Scroll down" may.
        if sure >= SURE && text.contains(' ') && self.gate_is_near() {
            self.wake();
        }
        self.takes.phrase(text, sure, self.now);
    }

    /// While another program records, only the name and the shortcut count.
    fn gate_is_near(&self) -> bool {
        !self.shared
    }

    /// The second wall against hearing itself, after the echo filter: these are the very words that Glider
    /// said a moment ago, and it is not sure that the user repeats them.
    fn is_own_voice(&mut self, text: &str) -> bool {
        if !self.over_own_voice || !self.has_said(text) {
            return false;
        }
        if self.gate.is_speaking() {
            self.judge();
        }
        may_be_own(self.whose, text)
    }

    /// Looks at everything that was heard of this take.
    fn judge(&mut self) {
        if !self.over_own_voice {
            return;
        }
        self.whose = self.witness.whose();
        if let Some(own) = self.takes.current().and_then(|take| self.own_takes.iter_mut().find(|t| t.0 == take)) {
            own.1 = self.whose;
        }
    }

    /// Words that nobody may act on. If they may have been the user's, they are asked for again.
    fn not_clearly_the_user(&mut self, text: &str) {
        let ask = self.whose == Whose::Unclear && self.takes.is_meant();
        self.takes.drop_echo(text, self.now);
        self.drop_take();
        if ask {
            self.ask_again();
        }
    }

    fn ask_again(&mut self) {
        // This question may come back as unclear as the words before it. Glider must not talk to itself.
        if std::mem::replace(&mut self.asked_again, true) {
            return;
        }
        self.order(Order::Saying(AGAIN.into()));
        if let Some(l) = hold(&self.lips).as_mut() {
            // Without a voice the question on the screen still stands.
            _ = l.say(AGAIN);
        }
    }

    /// Nearly all of these words are in what Glider said lately.
    fn has_said(&self, text: &str) -> bool {
        let words = plain(text);
        if words.is_empty() {
            return false;
        }
        let known = |w: &String| self.said.iter().any(|s| self.take_began - s.0 < 30.0 && s.1.contains(w));
        let same = words.iter().filter(|w| known(w)).count();
        same * 10 >= words.len() * 8
    }

    /// Another voice than the one that called Glider, and it does not call it either.
    fn is_stranger(&self, take: Take, text: &str) -> bool {
        if self.person_in != Some(take) || is_stop(text) {
            return false;
        }
        !says_the_name(text) && self.person.is_somebody_else()
    }

    /// A whole sentence for Glider is over, so its voice is worth remembering.
    fn remember_person(&mut self, take: Take, text: &str) {
        if self.person_in != Some(take) {
        } else if says_the_name(text) {
            self.person.called();
        } else {
            self.person.heeded();
        }
    }

    /// Whose voice it was, if Glider spoke during this take.
    fn own_take(&self, take: Take) -> Option<Whose> {
        self.own_takes.iter().find(|t| t.0 == take).map(|t| t.1)
    }

    // ---- reports ----

    fn tell(&self, h: Heard) {
        (self.on)(h);
    }

    fn set_level(&mut self, level: f32) {
        // Up at once, down softly. Small changes are not worth a report.
        let next = if level > self.level { level } else { self.level * 0.8 + level * 0.2 };
        let next = if next < 0.02 { 0.0 } else { next };
        if (next - self.level).abs() > 0.01 || (next == 0.0 && self.level != 0.0) {
            self.level = next;
            self.tell(Heard::Level(next));
        }
    }

    fn report(&mut self) {
        for h in self.takes.reports() {
            // Only the name was said: that was a call, not an order.
            let h = match h {
                Heard::Final { take, text, .. } if is_only_the_name(&text) => {
                    self.remember_person(take, &text);
                    self.wake();
                    Heard::Nothing { take }
                }
                // The call may have heard Glider itself. "Yes" in a text that it reads aloud is no yes.
                Heard::Final { take, text, .. } if !is_stop(&text) && self.own_take(take).is_some_and(|w| may_be_own(w, &text)) && self.has_said(&text) => {
                    if self.own_take(take) == Some(Whose::Unclear) {
                        self.ask_again();
                    }
                    Heard::Nothing { take }
                }
                // Out of noise and far voices the model of the call makes words that nobody said.
                Heard::Words { text, .. } if is_made_up(&text, self.letters) => continue,
                Heard::Final { take, text, .. } if is_made_up(&text, self.letters) => Heard::Nothing { take },
                // People nearby talk to each other. Whoever wants Glider can call it, and "stop" is heard from anybody.
                Heard::Words { take, text, .. } if self.is_stranger(take, &text) => continue,
                Heard::Final { take, text, .. } if self.is_stranger(take, &text) => Heard::Nothing { take },
                h => h,
            };
            if let &Heard::Final { take, ref text, .. } = &h {
                self.asked_again = false;
                let words = plain(text).join(" ");
                self.remember_person(take, &words);
                let event = if is_stop(&words) {
                    Event::Stopped
                } else {
                    Event::Sentence { bye: BYE.contains(&words.as_str()) }
                };
                let what = self.policy.on(event, self.now);
                self.call(what);
                if DOZE.contains(&words.as_str()) {
                    self.policy.doze(self.now);
                }
            }
            self.tell(h);
        }
    }
}

/// Whether these words, which Glider has just said too, must not be taken for the user's.
fn may_be_own(whose: Whose, text: &str) -> bool {
    match whose {
        Whose::User => false,
        Whose::Glider => true,
        // Badly heard words may hold something back, but never allow it.
        Whose::Unclear => !FORBIDS.contains(&plain(text).join(" ").as_str()),
    }
}

fn is_stop(text: &str) -> bool {
    STOP_WORDS.contains(&plain(text).join(" ").as_str())
}

/// What such models write when there was nothing to hear: other scripts than his own, and the
/// last words of films they learned from.
fn is_made_up(text: &str, own: &[std::ops::RangeInclusive<char>]) -> bool {
    const FILMS: [&str; 6] = ["thank you for watching", "thanks for watching", "please subscribe", "subscribe to", "subtitles by", "amara org"];
    let letters = text.chars().filter(|c| c.is_alphabetic());
    let (mut all, mut odd) = (0, 0);
    for c in letters {
        all += 1;
        odd += usize::from(!matches!(c, '\0'..='\u{24f}' | '\u{900}'..='\u{97f}' | '\u{1e00}'..='\u{1eff}') && !own.iter().any(|o| o.contains(&c)));
    }
    let words = plain(text).join(" ");
    odd * 2 > all || all < 45 && FILMS.iter().any(|f| words.contains(f))
}

fn says_the_name(text: &str) -> bool {
    plain(text).iter().any(|w| w == "glider")
}

fn is_only_the_name(text: &str) -> bool {
    let words = plain(text);
    !words.is_empty() && words.iter().all(|w| ["glider", "hey", "hi", "ok", "okay"].contains(&w.as_str())) && words.contains(&"glider".into())
}

#[cfg(test)]
mod tests {
    use super::is_made_up;

    #[test]
    fn words_that_nobody_said_are_known() {
        for odd in ["\u{c2dc}\u{ccad}\u{d574} \u{c8fc}\u{c154}\u{c11c}", "\u{54}hank you for watching!", "\u{3042}\u{308a}\u{304c}\u{3068}\u{3046}"] {
            assert!(is_made_up(odd, &[]), "{odd}");
        }
        for real in ["open the mail", "\u{92e}\u{947}\u{932} \u{916}\u{94b}\u{932}\u{94b}", "send it to Zo\u{eb}", "5", "write a comment under the video that says thanks for watching and see you all next week"] {
            assert!(!is_made_up(real, &[]), "{real}");
        }
    }
}
