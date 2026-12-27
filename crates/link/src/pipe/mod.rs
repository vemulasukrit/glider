//! The running app lends its tools to other Glider processes on this PC.
//!
//! Claude Code, Codex and other programs start `glider --mcp`. That small process
//! joins the app through this pipe, so the app's own pointer moves, the app's own
//! bubbles appear, and the app asks the user before anything risky.
//!
//! One JSON value per line. The app speaks first: its version and its tools. After
//! that a guest may ask for many things at once, and take any of them back.

mod door;
mod guest;
mod host;

use std::sync::Arc;

use glider_core::{CallResult, Deck, Tool};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::agents::{Asker, Nobody};
use crate::pictures::Sent;
use door::User;

/// Goes up when an older Glider would misunderstand a newer one. After an update
/// an old `glider --mcp` can still be running next to the new app.
const VERSION: u32 = 1;

/// Lends the deck to every Glider process of this user, for as long as the caller
/// keeps waiting for it. Only one app can do this at a time; a second one waits
/// for its turn.
///
/// The other side cannot ask the user, and is not trusted to have asked. So the deck must
/// do it by itself, as `Brain::deck` does. What it only calls risky ([`Deck::risk`]) is
/// refused here, because there is nobody to ask. For such a deck there is [`host_asking`].
pub async fn host(deck: Arc<dyn Deck>) {
    host_asking(deck, Arc::new(Nobody)).await;
}

/// Like [`host`], and every risky call is put to the user first. Only their yes lets it run.
pub async fn host_asking(deck: Arc<dyn Deck>, asker: Arc<dyn Asker>) {
    if let Ok(me) = User::me() {
        host::host_at(&address(&me), &me, deck, asker).await;
    }
}

/// The tools of the running app. None if the app is closed, or did not answer
/// within about 300 ms.
///
/// Also None if the app runs as administrator and this process does not. Otherwise any
/// program could get an administrator's rights through Glider.
///
/// If the app is closed later, calls say so. If it is opened again, the next call
/// finds it by itself.
pub async fn join() -> Option<Arc<dyn Deck>> {
    let me = User::me().ok()?;
    let guest = guest::Guest::join(address(&me), me).await?;
    Some(Arc::new(guest))
}

fn address(me: &User) -> String {
    format!(r"\\.\pipe\glider-{}", me.name())
}

/// What the app says.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum FromHost {
    Hello { glider: u32, tools: Vec<Tool> },
    /// The list of tools has changed.
    Tools(Vec<Tool>),
    Done { id: u64, text: String, failed: bool, picture: Option<Sent> },
}

/// What a guest says.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum FromGuest {
    Call { id: u64, name: String, input: Value },
    /// Never mind the call with this number.
    Stop(u64),
    /// Has the list of tools changed?
    News {},
}

fn failed(why: &str) -> CallResult {
    CallResult { text: why.into(), failed: true, ..CallResult::default() }
}

#[cfg(test)]
mod tests;
