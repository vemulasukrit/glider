//! The live loop: words in, actions out.
//!
//! The user's words go to a model, the model answers in short lines ([`lines`]), and each
//! line runs the moment it is complete. Code checks every step, asks for the user's word
//! before anything that cannot be undone ([`consent`]), and does everything it can without
//! a model: known commands, waiting, watching, repeating.

pub mod consent;
pub mod lines;
pub mod mind;
pub mod whom;

mod lessons;
mod back;
mod cards;
mod deck;
mod diary;
mod deeds;
mod described;
mod fits;
mod instant;
mod knobs;
mod later;
mod live;
mod look;
mod looper;
mod meaning;
mod misheard;
mod named;
pub mod meant;
mod notice;
mod ocr;
mod place;
mod places;
mod rules;
mod reflex;
mod run;
mod script;
mod senses;
mod signs;
mod sketch;
mod stakes;
mod talk;
mod times;
mod words;

#[cfg(test)]
mod tests;

use std::sync::Arc;

use glider_core::{Agent, Chat, ChatError, Clock, Command, Deck, Eyes, Face, Hands, Heard, Settings, Setup, Talk};
use tokio::sync::mpsc::UnboundedSender;

use live::Msg;
use senses::Senses;

/// Everything Glider sees, moves and says with.
pub struct Body {
    pub eyes: Arc<dyn Eyes>,
    pub hands: Arc<dyn Hands>,
    pub face: Arc<dyn Face>,
    /// `Arc::new(Silent)` when there is no voice.
    pub talk: Arc<dyn Talk>,
}

pub type OpenChat = Arc<dyn Fn(Setup) -> Result<Box<dyn Chat>, ChatError> + Send + Sync>;
pub type OpenAgent = Arc<dyn Fn(&Settings) -> Result<Box<dyn Agent>, ChatError> + Send + Sync>;

/// Everything the brain asks for help.
pub struct Doors {
    pub chat: OpenChat,
    pub agent: OpenAgent,
    pub mind: Arc<dyn mind::Mind>,
    /// Real pictures to paint from.
    pub library: Option<Arc<dyn glider_core::Library>>,
    /// Makes pictures that never were.
    pub imagine: Option<Arc<dyn glider_core::Imagine>>,
    /// The user has told the app to ask for nothing ("bypass permissions"). Then only what is really dangerous and
    /// was not asked for makes a question. What he forbids stays forbidden.
    pub free: Arc<std::sync::atomic::AtomicBool>,
    /// The same clock the voice side uses.
    pub clock: Clock,
}

/// A handle. Clones share one brain. The brain ends when the last handle is dropped.
#[derive(Clone)]
pub struct Brain {
    queue: UnboundedSender<Msg>,
}

impl Brain {
    /// Must be called inside a tokio runtime. Returns at once. `more` = files, shell, clipboard, pc,
    /// painting, experts, other harnesses: everything that is not a line of its own.
    pub fn start(body: Body, settings: Settings, more: Vec<Arc<dyn Deck>>, doors: Doors) -> Brain {
        Brain::start_with(body, settings, more, doors, Senses::of_this_pc())
    }

    fn start_with(body: Body, settings: Settings, more: Vec<Arc<dyn Deck>>, doors: Doors, senses: Senses) -> Brain {
        Brain { queue: live::start(body, settings, more, doors, senses) }
    }

    /// Typed words and buttons. `Command::Say` counts as typed, so it is exact. Never waits.
    pub fn send(&self, c: Command) {
        // It only fails while the program ends.
        let _ = self.queue.send(Msg::Command(c));
    }

    /// Everything the voice side reports, in order. Never waits.
    pub fn hear(&self, h: Heard) {
        let _ = self.queue.send(Msg::Heard(h));
    }

    /// Opens the conversation early, so the first answer comes sooner. Costs nothing.
    pub fn get_ready(&self) {
        let _ = self.queue.send(Msg::GetReady);
    }

    /// Told to the model with its next message, as information and never as an order: an older chat
    /// that goes on, a remark of the mind. Nothing in it counts as the user's word.
    pub fn note(&self, text: impl Into<String>) {
        let _ = self.queue.send(Msg::Note(text.into()));
    }

    /// Glider's own screen tools, for other harnesses. The same consent rules apply inside.
    pub fn deck(&self) -> Arc<dyn Deck> {
        Arc::new(deck::ScreenDeck::new(self.queue.clone()))
    }
}
