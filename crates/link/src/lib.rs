//! Connects Glider to other programs, both ways.
//!
//! * [`pipe`]: the running app lends its tools to other Glider processes on this PC.
//! * [`mcp`]: Glider's tools for any MCP program, and outside MCP servers as tools for Glider.
//! * [`agents`]: Claude Code, Codex or any ACP agent as the one that thinks.
//! * [`desk`]: the user's own Claude app as the one that thinks.
//! * [`inside`]: the same app, with Glider as its add-on. The fastest way.
//! * [`console`]: a program that needs a console, without anybody seeing it.
//! * [`child`] and [`lines`]: any other hidden program that speaks one JSON value per line. It never
//!   outlives Glider, and nothing it has started does.

mod family;
mod guard;
pub mod pictures;
#[cfg(test)]
mod toy;
mod wording;

pub mod agents;
pub mod child;
pub mod console;
pub mod desk;
pub mod inside;
pub mod lines;
pub mod mcp;
pub mod pipe;

/// When Glider's own program is started with this word it should answer as an MCP
/// server ([`mcp::serve`]) and not open the app. Every program this crate connects
/// is told to start Glider like that.
pub const MCP_WORD: &str = "--mcp";
