//! What the microphone side and the thinking side say to each other. Neither knows the other's code.

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::Value;

use crate::chat::ChatError;

/// Seconds since Glider started. One clock for hearing, thinking and consent; tests bring a pretend one.
pub type Clock = Arc<dyn Fn() -> f64 + Send + Sync>;

/// One stretch of speech. Everything heard about it carries the same number. Numbers only grow.
pub type Take = u64;

/// Where a finished sentence came from. It decides how far the words may be trusted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum By {
    /// The voice call of the user's plan.
    Call,
    /// A sound clip, written down by a model of the user's plan.
    Clip,
    /// Only the recogniser on this PC. May never approve anything on its own.
    Local,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sound {
    Clap,
    Snap,
}

/// The state of the plan's voice.
#[derive(Clone, Debug, PartialEq)]
pub enum Door {
    Closed,
    Opening,
    Open,
    /// Refused or used up. `again` is the clock time of the next try. Hearing goes on by clip or on this PC.
    Limited { again: Option<f64> },
}

/// What the microphone side reports. `at` is always the time in the room, not the time of the report.
#[derive(Clone, Debug, PartialEq)]
pub enum Heard {
    /// Loudness from 0 to 1 for the orb, at most 60 a second.
    Level(f32),
    /// Somebody began to speak. Comes before any word.
    Began { take: Take, at: f64 },
    /// It is quiet again. Words of this take may still arrive.
    Ended { take: Take, at: f64 },
    /// The whole sentence so far as this PC guesses it. Often wrong. `agreed` = two guesses in a row
    /// start with these same words, and this user's guesses have been good lately.
    Draft { take: Take, text: String, agreed: bool, at: f64 },
    /// One whole phrase of the fixed list or of `Hint::phrases`, heard on this PC. `sure` is 0 to 1.
    Phrase { take: Take, text: String, sure: f32, at: f64 },
    /// The whole sentence so far in exact words. `calm` = quiet and no new word for a moment, but
    /// late words are still possible.
    Words { take: Take, text: String, calm: bool, at: f64 },
    /// The whole sentence. Nothing more comes for this take. Always the last report of a take.
    Final { take: Take, text: String, by: By, at: f64 },
    /// Noise, the PC's own sound, or no words. Always the last report of a take.
    Nothing { take: Take },
    Sound { what: Sound, at: f64 },
    Door(Door),
    /// A voice call ended after so many connected seconds.
    Used { seconds: f32 },
    /// Something the user must know, in one plain sentence.
    Trouble(String),
}

/// What the next words are probably about. Helps with spelling and makes local phrases possible.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hint {
    /// Names on the screen and names from the task, most important first. At most 250 are used.
    pub names: Vec<String>,
    /// Whole sentences that may be recognised on this PC: "click save", "open chrome". At most 250.
    pub phrases: Vec<String>,
}

/// What the microphone side must know to open and close the call at the right time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mood {
    /// A task is running, so near speech is probably meant for Glider.
    pub working: bool,
    /// A question waits for the user's answer.
    pub asking: bool,
    /// "Stay with me", teaching, captions: the call stays open until this is false again.
    pub live: bool,
}

/// The voice side as the brain sees it. No call may wait: everything returns at once.
pub trait Talk: Send + Sync {
    fn hint(&self, h: Hint);
    fn mood(&self, m: Mood);
    /// This take was meant for somebody else.
    fn not_for_us(&self, take: Take);
    /// This take was an order that Glider follows, so this is the voice of its user.
    fn for_us(&self, _: Take) {}
    /// The user is done with Glider for now. Until its name, the shortcut or the orb, nothing is listened to.
    fn doze(&self) {}
    /// The user speaks another language from now on. It stands in the settings.
    fn language(&self) {}
    /// Says exactly these words, after what is already being said.
    fn say(&self, text: &str);
    /// Silent within 150 ms, and forgets what was still to be said.
    fn hush(&self);
    fn is_speaking(&self) -> bool;
}

/// Says nothing and hears nothing. For tests, and when the microphone is off.
#[derive(Clone, Copy, Debug, Default)]
pub struct Silent;

impl Talk for Silent {
    fn hint(&self, _: Hint) {}
    fn mood(&self, _: Mood) {}
    fn not_for_us(&self, _: Take) {}
    fn say(&self, _: &str) {}
    fn hush(&self) {}
    fn is_speaking(&self) -> bool {
        false
    }
}

/// The line to the user's own Codex program, shared by the voice call and the brain's conversations.
#[async_trait]
pub trait Wire: Send + Sync {
    /// Sends a request and waits for its answer.
    async fn ask(&self, method: &str, params: Value) -> Result<Value, ChatError>;
    /// Gets every message that is not an answer (method, params), in order, until the result is dropped.
    fn listen(&self, to: Arc<dyn Fn(&str, &Value) + Send + Sync>) -> Box<dyn Send + Sync>;
}
