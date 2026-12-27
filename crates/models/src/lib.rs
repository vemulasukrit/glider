//! One door to every model.
//!
//! [`open`] starts a conversation with whatever the user chose, and from then on they all
//! look the same: hand over what is new, listen to the news, get a reply.
//!
//! | Where | How |
//! |---|---|
//! | Claude | Anthropic's own library, with its computer tool, web search and adviser |
//! | OpenAI | The Responses API over a WebSocket, or over HTTPS where sockets don't work |
//! | Everyone else | OpenAI's older chat format, with a small screen tool of our own |
//! | [`scripted`] | A pretend model for tests, free and without internet |
//!
//! Three promises hold for each of them:
//!
//! - The history only grows and is sent back exactly as it came. The provider then finds
//!   it in its cache, which costs a tenth or less.
//! - A turn that fails, is stopped, or is dropped changes nothing. What was handed over
//!   goes out with the next turn, and every call gets exactly one result.
//! - What a model writes is checked before it is passed on. A click outside the picture or
//!   a missing field becomes [`Want::Broken`](glider_core::Want::Broken), with an
//!   explanation the model can learn from.

mod calls;
mod claude;
mod http;
mod inbox;
mod keynames;
pub mod keys;
mod lessons;
mod listener;
mod meter;
mod openai;
mod patience;
mod pictures;
pub use pictures::FreePictures;
pub mod prices;
mod schema;
mod screen_tool;
pub mod scripted;
mod service;
mod sse;
mod trouble;
mod view;

#[cfg(test)]
mod tests;

use glider_core::{Chat, ChatError, Engine, Service, Setup};

/// Starts a conversation. Nothing is sent yet, so this never waits.
///
/// Without a model in `setup`, the usual one of that provider is taken. `services` is the
/// list from the settings; it is only needed for [`Engine::Service`].
pub fn open(mut setup: Setup, engine: &Engine, services: &[Service]) -> Result<Box<dyn Chat>, ChatError> {
    choose_model(&mut setup, engine)?;
    match engine {
        Engine::Claude => Ok(Box::new(claude::Claude::new(setup, claude::client()?))),
        Engine::OpenAi => Ok(Box::new(openai::OpenAi::new(setup, openai::service()?))),
        Engine::Service(name) => Ok(Box::new(service::Compatible::new(setup, service::place(name, services)?)?)),
        Engine::ClaudeCode | Engine::ClaudeApp | Engine::Codex | Engine::Agent(_) => Err(own_sign_in(engine)),
    }
}

/// Finds out whether the key works, without spending anything. For programs on this PC it
/// also finds out whether they run and have the chosen model.
pub async fn check_key(engine: &Engine, services: &[Service]) -> Result<(), ChatError> {
    match engine {
        Engine::Claude => claude::check(&claude::client()?).await,
        Engine::OpenAi => openai::check(&openai::service()?, "").await,
        Engine::Service(name) => service::place(name, services)?.check().await,
        Engine::ClaudeCode | Engine::ClaudeApp | Engine::Codex | Engine::Agent(_) => Err(own_sign_in(engine)),
    }
}

/// Takes the usual model if none is named. After switching the provider in the settings the
/// old model may still be there, and "not found" would not tell anybody what is wrong.
fn choose_model(setup: &mut Setup, engine: &Engine) -> Result<(), ChatError> {
    if setup.model.trim().is_empty() {
        if let Some(usual) = prices::all().iter().find(|m| m.engine == *engine) {
            setup.model = usual.id.to_owned();
        }
        return Ok(());
    }
    match prices::find(&setup.model) {
        Some(known) if matches!(engine, Engine::Claude | Engine::OpenAi) && known.engine != *engine => {
            Err(ChatError::Other(format!(
                "{} belongs to another provider. Please choose a model again in the settings.",
                known.name
            )))
        }
        _ => Ok(()),
    }
}

/// Whole agents are not models. They are opened by the part that talks to other programs.
fn own_sign_in(engine: &Engine) -> ChatError {
    let who = match engine {
        Engine::ClaudeCode => "Claude Code",
        Engine::ClaudeApp => "The Claude app",
        Engine::Codex => "Codex",
        Engine::Agent(command) => command,
        _ => "This",
    };
    ChatError::Other(format!("{who} is an agent with its own sign-in, so there is no key and no model to choose here."))
}
