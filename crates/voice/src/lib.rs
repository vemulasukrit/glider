//! Hearing and speaking. Sound stays in memory and is never written to disk, and nothing leaves this PC
//! while nobody speaks to Glider.
//!
//! Complete without internet and without ChatGPT: the microphone and speakers of Windows, a small check
//! "is somebody speaking", the recognisers that are part of Windows 11, and Windows' own voices.
//! With the user's own Codex program there is a second, exact ear (`Options::exact`). Nothing depends on it.

mod call;
mod calm;
mod claude;
mod codex;
mod device;
mod echo;
mod ears;
mod engine;
mod faster;
mod gate;
mod local;
mod own;
mod peer;
mod person;
mod pipe;
pub mod policy;
pub mod render;
mod sound;
mod takes;
mod whose;

#[cfg(test)]
mod measure;
#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard};

use anyhow::Result;
use glider_core::*;

pub use claude::{ByClaude, Warm};
pub use codex::{bare, codex};
use ears::Order;
pub use peer::{Peer, Peers};

pub type OnHeard = Arc<dyn Fn(Heard) + Send + Sync>;

/// Everything the voice side is made of. `real` gives the real parts, tests bring pretend ones.
#[derive(Clone)]
pub struct Options {
    pub mic: Mic,
    /// The same clock the brain uses.
    pub clock: Clock,
    pub hearing: Hearing,
    pub sound_in: OpenSource,
    /// None: Glider never speaks aloud, it writes. Nothing opens the speakers then.
    pub sound_out: Option<OpenSpeaker>,
    pub local: OpenLocal,
    /// A better ear. None = only this PC listens.
    pub exact: Option<Better>,
}

/// Whose ear it is.
#[derive(Clone)]
pub enum Better {
    Claude(Warm),
    ChatGpt(Exact),
}

/// What a voice call needs.
#[derive(Clone)]
pub struct Exact {
    pub wire: Arc<dyn Wire>,
    pub peers: Arc<dyn Peers>,
}

impl Exact {
    /// Over the real network. Nothing is sent and no program is started before somebody speaks to Glider.
    pub fn real(wire: Arc<dyn Wire>) -> Exact {
        Exact { wire, peers: Arc::new(peer::Network::default()) }
    }
}

/// The numbers that a measurement may change.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hearing {
    /// A call is never closed earlier than this many seconds after it opened.
    pub floor_s: f32,
    /// Quiet before closing. Follows the user's own pauses, but never gets shorter: opening a call again takes
    /// seconds, and what is said meanwhile comes late.
    pub linger_s: f32,
    /// The same after three sentences within a minute, or while a question waits.
    pub lively_s: f32,
    /// For so long after the last exchange near speech is taken as meant for Glider.
    pub awake_s: f32,
    /// How much faster than life saved-up sound is sent.
    pub catch_up: f32,
    /// Above this many percent points of the five-hour allowance per connected minute the call is given up.
    pub burn_limit: f32,
    /// Near speech is taken without the name too, at any time. Whoever thinks decides if it was meant for Glider.
    pub passive: bool,
    /// The recogniser of this PC listens next to the better ear: words come a little sooner, but it costs a processor core.
    pub pc_too: bool,
}

impl Default for Hearing {
    fn default() -> Self {
        Hearing { floor_s: 15.0, linger_s: 120.0, lively_s: 240.0, awake_s: 600.0, catch_up: 1.6, burn_limit: 1.0, passive: true, pc_too: false }
    }
}

/// 10 ms of sound: 48 kHz, one channel.
pub type Frame = [i16; 480];

/// Where sound comes from: the microphone, or a list in a test.
pub trait Source: Send {
    /// Waits for the next 10 ms: the microphone, and what the PC itself was playing (silence if unknown).
    /// None = the device is gone.
    fn next(&mut self) -> Option<(Frame, Frame)>;
    /// Another program is recording right now.
    fn shared(&self) -> bool;
    /// Why no word can come through although the device works, for example because it is muted.
    fn trouble(&self) -> Option<&'static str> {
        None
    }
}
pub type OpenSource = Arc<dyn Fn() -> Result<Box<dyn Source>> + Send + Sync>;

/// Where Glider's own speech goes: the speakers, or a list in a test.
pub trait Speaker: Send {
    /// Queues these exact words. Returns at once.
    fn say(&mut self, text: &str) -> Result<()>;
    fn hush(&mut self);
    fn is_speaking(&self) -> bool;
}
pub type OpenSpeaker = Arc<dyn Fn() -> Result<Box<dyn Speaker>> + Send + Sync>;

/// What the recogniser on this PC thinks. A piece is the speech between two pauses.
#[derive(Clone, Debug, PartialEq)]
pub enum Guess {
    /// The whole piece so far.
    Draft { piece: u64, text: String },
    /// The whole piece so far is one sentence of the lists. `sure` is 0 to 1.
    Phrase { piece: u64, text: String, sure: f32 },
    /// The piece is worked through. Empty = no words.
    Done { piece: u64, text: String, sure: f32 },
}

/// The recogniser on this PC. No call may wait.
pub trait Local: Send {
    /// `always` = the fixed list, `hint` = what the next words are probably about.
    fn hint(&mut self, always: &[&str], hint: &Hint);
    fn begin(&mut self, piece: u64);
    /// 16 kHz, one channel. Only called between `begin` and `end`.
    fn feed(&mut self, sound: &[i16]);
    /// Look now whether the piece so far is already a known sentence.
    fn peek(&mut self);
    /// `after_pause` = since the last `peek` there was only quiet.
    fn end(&mut self, after_pause: bool);
    fn news(&mut self) -> Vec<Guess>;
}
pub type OpenLocal = Arc<dyn Fn() -> Result<Box<dyn Local>> + Send + Sync>;

/// A word the user teaches with three samples of their own voice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum OwnWord {
    Glider,
    Stop,
    Wait,
    Yes,
    No,
}

/// Stopping does no harm and must never wait, so these are treated with less doubt than all others.
pub(crate) const STOP_WORDS: &[&str] = &["stop", "stop it", "stop now", "stop that", "stop stop", "cancel", "cancel that", "ruko", "bas"];

/// These only hold something back, so they count even if it is not clear who said them.
pub(crate) const FORBIDS: &[&str] =
    &["no", "nope", "no no", "no thanks", "no dont", "dont", "dont do it", "dont do that", "do not", "not yet", "not now", "wait", "hold on", "pause", "nahi", "mat karo"];

/// Understood on this PC at any time, without a model.
pub(crate) const PHRASES: &[&str] = &[
    "stop", "stop it", "stop now", "stop that", "stop stop", "cancel", "cancel that", "ruko", "bas", "wait", "hold on", "pause", "go on",
    "continue", "resume", "undo", "undo that", "redo", "scroll up", "scroll down", "page up", "page down", "go to the top",
    "go to the bottom", "top", "bottom", "go back", "back", "go forward", "forward", "next tab", "previous tab", "new tab", "close tab",
    "close this", "close the window", "minimize", "maximize", "copy", "copy that", "copy this", "paste", "cut", "select all", "save",
    "save it", "save this", "enter", "press enter", "escape", "yes", "yes please", "yeah", "yep", "do it", "go ahead", "send it", "no",
    "no thanks", "nope", "haan", "nahi", "louder", "quieter", "faster", "slower", "zoom in", "zoom out", "next", "previous", "play", "mute",
    "unmute", "stay with me", "that's all", "thanks", "thank you", "what's on my screen", "what can you do", "help", "show the desktop",
    "take a screenshot", "be quiet", "read it", "read this",
];

type Lips = Arc<Mutex<Option<Box<dyn Speaker>>>>;

fn hold<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Ends the listening thread when the last handle is gone.
struct Inner {
    orders: Sender<Order>,
    lips: Lips,
    open_lips: Option<OpenSpeaker>,
    on: OnHeard,
    /// The user was already told that speaking does not work.
    told: AtomicBool,
}

impl Drop for Inner {
    fn drop(&mut self) {
        _ = self.orders.send(Order::Over);
    }
}

/// A handle. Clones share one voice side. It ends when the last handle is dropped.
#[derive(Clone)]
pub struct Voice(Arc<Inner>);

impl Voice {
    /// Returns at once; the recogniser is ready about a second later. `on` is called from Glider's own
    /// listening thread and must be quick. With `Options::exact` this must be called inside a tokio runtime.
    pub fn start(o: Options, on: OnHeard) -> Result<Voice> {
        let lips = Lips::default();
        let orders = ears::start(o.clone(), on.clone(), lips.clone())?;
        Ok(Voice(Arc::new(Inner { orders, lips, open_lips: o.sound_out, on, told: AtomicBool::new(false) })))
    }

    fn order(&self, o: Order) {
        _ = self.0.orders.send(o);
    }

    /// False closes the microphone itself. What was said up to now is still finished.
    pub fn listen(&self, on: bool) {
        self.order(Order::Listen(on));
    }

    /// Shortcut, orb, or the user began to type: the next words are for Glider.
    pub fn wake(&self) {
        self.order(Order::Wake);
    }

    /// The next three takes are samples of this word. `done` gets how many were good.
    pub fn learn(&self, w: OwnWord, done: Arc<dyn Fn(u8) + Send + Sync>) {
        self.order(Order::Learn(w, done));
    }

    fn say_now(&self, text: &str) -> Result<()> {
        let Some(open) = &self.0.open_lips else { return Ok(()) };
        let mut lips = hold(&self.0.lips);
        if lips.is_none() {
            *lips = Some(open()?);
        }
        match lips.as_mut() {
            Some(l) => l.say(text),
            None => Ok(()),
        }
    }
}

impl Talk for Voice {
    fn hint(&self, h: Hint) {
        self.order(Order::Hint(h));
    }
    fn mood(&self, m: Mood) {
        self.order(Order::Mood(m));
    }
    fn not_for_us(&self, take: Take) {
        self.order(Order::NotForUs(take));
    }
    fn for_us(&self, take: Take) {
        self.order(Order::ForUs(take));
    }
    fn doze(&self) {
        self.order(Order::Doze);
    }
    fn language(&self) {
        self.order(Order::Language);
    }
    fn say(&self, text: &str) {
        if self.0.open_lips.is_none() {
            return;
        }
        self.order(Order::Saying(text.to_string()));
        match self.say_now(text) {
            Ok(()) => self.0.told.store(false, Ordering::SeqCst),
            Err(_) if self.0.told.swap(true, Ordering::SeqCst) => {}
            Err(e) => (self.0.on)(Heard::Trouble(format!("I cannot speak right now: {e}."))),
        }
    }
    fn hush(&self) {
        if let Some(l) = hold(&self.0.lips).as_mut() {
            l.hush();
        }
    }
    fn is_speaking(&self) -> bool {
        hold(&self.0.lips).as_ref().is_some_and(|l| l.is_speaking())
    }
}

/// The real microphone and the recognisers of Windows. It is silent: answers are written, never read out.
pub fn real(mic: Mic, clock: Clock) -> Options {
    Options {
        mic,
        clock,
        hearing: Hearing::default(),
        sound_in: Arc::new(|| Ok(Box::new(device::Microphone::open()?))),
        sound_out: None,
        local: Arc::new(|| Ok(Box::new(local::Windows::open()?))),
        exact: None,
    }
}

const _: fn() = || {
    fn shared<T: Send + Sync>() {}
    shared::<Voice>();
    shared::<Options>();
};
