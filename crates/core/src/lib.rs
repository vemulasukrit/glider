//! The words every part of Glider shares.
//!
//! Nothing in here talks to Windows, to a model or to the screen. It only says
//! what those parts look like to each other, so each can be built and tested alone.

pub mod act;
pub mod chat;
pub mod deck;
pub mod ear;
pub mod face;
mod library;
pub mod trail;
pub mod paths;
pub mod scene;
pub mod settings;

pub use act::*;
pub use chat::*;
pub use deck::*;
pub use ear::*;
pub use face::*;
pub use library::*;
pub use scene::*;
pub use settings::*;

pub use tokio_util::sync::CancellationToken as Stop;
