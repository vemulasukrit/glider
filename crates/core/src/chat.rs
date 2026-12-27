//! One way to talk to any model.
//!
//! A `Chat` is a conversation that remembers its own history in the model's own
//! format. The rest of Glider only hands it what is new and listens.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::Stop;
use crate::act::Act;
use crate::scene::Picture;

/// Something new for the model.
#[derive(Clone, Debug)]
pub enum Input {
    Text(String),
    Picture(Picture),
    /// The answer to a tool call. Every call must get exactly one.
    Result(CallResult),
}

#[derive(Clone, Debug, Default)]
pub struct CallResult {
    pub id: String,
    pub text: String,
    pub picture: Option<Picture>,
    pub failed: bool,
}

/// What the model wants done.
#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    pub id: String,
    pub what: Want,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Want {
    /// The model's built-in computer tool. Spots are positions in the last
    /// full picture it was sent.
    Screen(Vec<Act>),
    /// It asked for a fresh picture, optionally of one part (x0, y0, x1, y1 in
    /// the last picture).
    Look(Option<[i32; 4]>),
    /// It asked where the pointer is.
    Where,
    /// One of our own tools.
    Tool { name: String, input: Value },
    /// The model wrote something that is not valid. The text says what is wrong.
    Broken(String),
}

/// News while the model is still answering.
#[derive(Clone, Debug, PartialEq)]
pub enum News {
    /// The connection is open and the first bytes arrived.
    Started,
    /// More words of the answer.
    Text(String),
    /// A short note about what it is thinking, when the model shares one.
    Thinking(String),
    /// A tool call is being written. Useful for an early label on the bar.
    CallStarted { name: String },
    /// A tool call is complete. Harmless ones may start right away.
    Call(Call),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum End {
    /// Finished its answer.
    #[default]
    Finished,
    /// Waiting for tool results.
    Calls,
    /// Ran out of room for this answer.
    TooLong,
    /// The model or a safety check said no.
    Refused,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    /// Tokens at full price.
    pub input: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub output: u64,
    /// US dollars, worked out by the provider from its price list.
    pub cost: f64,
}

impl std::ops::AddAssign for Usage {
    fn add_assign(&mut self, o: Usage) {
        self.input += o.input;
        self.cache_read += o.cache_read;
        self.cache_write += o.cache_write;
        self.output += o.output;
        self.cost += o.cost;
    }
}

#[derive(Clone, Debug, Default)]
pub struct Reply {
    pub text: String,
    pub calls: Vec<Call>,
    pub end: End,
    pub usage: Usage,
    /// Everything sent this turn, cached or not. Used to start fresh in time.
    pub context: u64,
    /// Milliseconds until the first useful piece arrived, and until the end.
    pub first_ms: u32,
    pub total_ms: u32,
}

/// One of our own tools, described for a model.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tool {
    pub name: String,
    pub about: String,
    /// JSON Schema of the input.
    pub schema: Value,
}

/// How hard to think.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effort {
    /// No thinking at all, where the model allows it.
    Quick,
    #[default]
    Low,
    Medium,
    High,
    Extra,
    /// The most the model can give. Slow, and only worth it when nothing else worked.
    Max,
}

/// Everything fixed for the length of a conversation. It never changes after the
/// start, so the model provider can keep it in its cache and charge far less.
#[derive(Clone, Debug, Default)]
pub struct Setup {
    pub model: String,
    pub system: String,
    pub tools: Vec<Tool>,
    /// Turn on the model's built-in computer tool.
    pub screen: bool,
    /// Turn on the provider's own web search and page reading.
    pub web: bool,
    /// Let a small model ask a stronger one for advice, where the provider offers it.
    pub adviser: Option<String>,
    pub effort: Effort,
    /// Pay for the provider's faster lane, where the plan has one.
    pub fast: bool,
    pub max_output: u32,
}

/// What can go wrong with a model, sorted by what the user can do about it.
#[derive(Clone, Debug, PartialEq)]
pub enum ChatError {
    /// No key, or the key was refused.
    Key(String),
    /// Out of credit, or over the plan's limit.
    Money(String),
    /// Too many requests. Try again after this many seconds.
    Busy(u32),
    /// No internet, or the service did not answer.
    Offline(String),
    /// The conversation is too long for the model.
    Full,
    /// Stopped by the user.
    Stopped,
    /// Anything else, with the service's own words.
    Other(String),
}

impl std::fmt::Display for ChatError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ChatError::Key(s) => write!(f, "The key was not accepted. {s}"),
            ChatError::Money(s) => write!(f, "Out of credit. {s}"),
            ChatError::Busy(n) => write!(f, "The model is busy. Try again in {n} seconds."),
            ChatError::Offline(s) => write!(f, "Can't reach the model. {s}"),
            ChatError::Full => write!(f, "The conversation got too long."),
            ChatError::Stopped => write!(f, "Stopped."),
            ChatError::Other(s) => write!(f, "{s}"),
        }
    }
}

impl std::error::Error for ChatError {}

/// A conversation with one model.
#[async_trait]
pub trait Chat: Send {
    /// Sends what is new, reports news as it arrives, and returns the full reply.
    /// Dropping the future or cancelling `stop` ends the request at once.
    async fn turn(&mut self, new: Vec<Input>, news: &mut (dyn FnMut(News) + Send), stop: &Stop) -> Result<Reply, ChatError>;

    /// Opens the connection and fills the provider's cache before the user has
    /// finished speaking. May do nothing. Must be free or nearly free.
    async fn warm(&mut self) -> Result<(), ChatError> {
        Ok(())
    }

    /// Everything spent in this conversation.
    fn spent(&self) -> Usage;

    /// True if pictures can be sent.
    fn sees(&self) -> bool {
        true
    }

    /// The largest picture that is worth sending.
    fn picture_box(&self) -> (u32, u32) {
        (1176, 784)
    }
}
