//! Who was spoken to? What code cannot tell is asked of the smallest model there is, in a conversation of its own: it
//! hears the last sentences, what Glider is doing, and answers with one word. So talk in the room costs next to
//! nothing, and the work that is going on is not disturbed by it.

use std::sync::Arc;

use glider_core::{Effort, Input, Stop};
use tokio::time::Duration;

use crate::OpenChat;
use crate::mind::Lane;
use crate::talk::{Convo, Shared};
use crate::words::cut;

const PROMPT: &str = "\
A microphone in a room hears everything that is said near a PC. In this PC lives Glider, a helper that does what its user says: anything on the \
screen, in files, mails, music, the web, questions, reminders. People speak to it loosely, without its name, also with complaints that want something done (\"this is too \
bright\", \"I can't read that\"), with corrections (\"no, the other one\", \"a bit more\") and with facts it needs for its task. The same microphone hears talk with friends, family and colleagues, \
telephone and video calls, videos that play, and people who think aloud about their life.

For the last sentence say who it was said to. Think of what a helper in a PC could do with it, of what it is busy with, and of whether the talk just before goes on. \
A sentence about people, food, the room, going somewhere, sport or feelings is for others. So is an order that only a person can carry out (\"close the door\", \"send me your notes\"), and \
what a teacher in a video tells the viewers. But a question about something that can be read, seen or looked up on a PC is for Glider, also when it only says \"this\", \"it\" or \"which one\", \
and also right after talk with others: people turn from one to the other without a sign. Only a sign that a person is asked (a name, \"you\" or \"your\" about their life, family and things, the weather or the room, an answer to what was just said) makes it one for others. \
If neither shows, say glider. A sentence that fits what Glider is doing or has just done is for Glider. People speak any language and mix them, and words may be misheard.

Answer with exactly one word: glider or others.";

/// Nobody waits longer than this for one word.
const PATIENCE: Duration = Duration::from_secs(5);
/// Then a new conversation begins, so that each word costs the same.
const LONG: u64 = 6_000;

/// What Glider knows about the moment.
#[derive(Clone, Default)]
pub struct Moment {
    /// "is working on: ...", "has just done: ...". Empty = nothing.
    pub glider: String,
    pub window: String,
    /// Who the last sentences were for, the newest last, and how many seconds ago.
    pub before: Vec<(String, Option<bool>, f64)>,
}

/// The conversation with the small model.
pub struct Judge {
    chat: Shared,
    /// Tokens of the last answer, with all that went before.
    context: Arc<std::sync::atomic::AtomicU64>,
}

impl Judge {
    /// `quick` is the model that does the work: the judge comes through the same door.
    pub fn open(door: &OpenChat, quick: &Lane) -> Option<Judge> {
        let model = if quick.model.starts_with("claude") { "claude-haiku-5-5".to_string() } else { quick.model.clone() };
        let convo = Convo::open(door, &Lane { model, effort: Effort::Quick, fast: false }, PROMPT, 0.0).ok()?;
        convo.warm();
        Some(Judge { chat: convo.chat, context: Arc::default() })
    }

    pub fn is_long(&self) -> bool {
        self.context.load(std::sync::atomic::Ordering::Relaxed) > LONG
    }

    /// True = for Glider. None = there was no answer.
    pub fn ask(&self, moment: Moment, text: String) -> impl Future<Output = Option<bool>> + Send + 'static {
        let (chat, context) = (self.chat.clone(), self.context.clone());
        async move {
            let stop = Stop::new();
            let inputs = vec![Input::Text(question(&moment, &text))];
            let answer = async { chat.lock().await.turn(inputs, &mut |_| {}, &stop).await };
            let reply = tokio::time::timeout(PATIENCE, answer).await.ok()?.ok()?;
            context.store(reply.context, std::sync::atomic::Ordering::Relaxed);
            let word = reply.text.to_lowercase();
            match (word.contains("glider"), word.contains("other")) {
                (true, false) => Some(true),
                (false, true) => Some(false),
                _ => None,
            }
        }
    }
}

fn question(m: &Moment, text: &str) -> String {
    let mut out = String::new();
    if !m.window.is_empty() {
        out += &format!("On the screen: {}\n", cut(&m.window, 80));
    }
    out += &format!("Glider {}\n", if m.glider.is_empty() { "has done nothing lately".to_string() } else { cut(&m.glider, 300) });
    for (said, who, ago) in &m.before {
        let who = match who {
            Some(true) => "to Glider",
            Some(false) => "to others",
            None => "nobody knows to whom",
        };
        out += &format!("{ago:.0} s ago, {who}: {}\n", cut(said, 160));
    }
    out + &format!("NOW: {}", cut(text, 400))
}
