//! MCP, both ways: Glider's tools for other programs, and other servers' tools for Glider.

mod hints;
mod outside;
mod serve;
mod streams;
mod tidy;

pub use outside::{check, outside};
pub use serve::serve;

use glider_core::CallResult;

fn failed(why: impl Into<String>) -> CallResult {
    CallResult { text: why.into(), failed: true, ..CallResult::default() }
}
