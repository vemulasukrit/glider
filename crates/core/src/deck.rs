//! A set of tools that can be listed and called. Everything that offers tools
//! looks like this: the screen, files and commands, an outside MCP server, or
//! Glider itself seen from another program through a pipe.

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::Value;

use crate::Stop;
use crate::chat::{CallResult, ChatError, Tool, Usage};
use crate::face::Approval;
use crate::scene::Picture;

#[async_trait]
pub trait Deck: Send + Sync {
    fn tools(&self) -> Vec<Tool>;

    /// Runs one tool. Never panics; problems come back as `failed` with a short,
    /// honest reason. `id` in the result may be left empty.
    async fn call(&self, name: &str, input: Value, stop: &Stop) -> CallResult;

    /// Says if this call needs the user's yes first, and how to ask.
    /// It is always asked on this PC. A model or another program cannot answer it.
    fn risk(&self, _name: &str, _input: &Value) -> Option<Approval> {
        None
    }
}

/// Several decks as one. The first deck that has a tool of that name wins.
#[derive(Clone, Default)]
pub struct Decks(pub Vec<Arc<dyn Deck>>);

impl Decks {
    fn owner(&self, name: &str) -> Option<&Arc<dyn Deck>> {
        self.0.iter().find(|d| d.tools().iter().any(|t| t.name == name))
    }
}

#[async_trait]
impl Deck for Decks {
    fn tools(&self) -> Vec<Tool> {
        let mut out: Vec<Tool> = Vec::new();
        for t in self.0.iter().flat_map(|d| d.tools()) {
            if !out.iter().any(|o| o.name == t.name) {
                out.push(t);
            }
        }
        out
    }
    async fn call(&self, name: &str, input: Value, stop: &Stop) -> CallResult {
        match self.owner(name) {
            Some(d) => d.call(name, input, stop).await,
            None => CallResult { text: format!("There is no tool called {name}."), failed: true, ..CallResult::default() },
        }
    }
    fn risk(&self, name: &str, input: &Value) -> Option<Approval> {
        self.owner(name)?.risk(name, input)
    }
}

/// News from a whole agent such as Claude Code or Codex.
#[derive(Clone, Debug, PartialEq)]
pub enum AgentNews {
    Text(String),
    /// What it is busy with, in a few words.
    Doing(String),
    /// Money or plan use so far, when the agent reports it.
    Spent(Usage),
}

/// A program that runs its own loop and reaches the screen through Glider's MCP
/// server: Claude Code, Codex, Gemini CLI, Copilot…
#[async_trait]
pub trait Agent: Send {
    async fn ask(
        &mut self,
        text: String,
        picture: Option<Picture>,
        news: &mut (dyn FnMut(AgentNews) + Send),
        stop: &Stop,
    ) -> Result<String, ChatError>;
}
