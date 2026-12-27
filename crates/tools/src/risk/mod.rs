//! What needs the user's yes before it happens.

mod ask;
mod known;
pub(crate) mod plain;
mod press;
mod programs;
mod reader;
mod words;

#[cfg(test)]
mod command_tests;
#[cfg(test)]
mod press_tests;
#[cfg(test)]
mod second_opinion;

use glider_core::Risk;

pub use ask::approval;
pub(crate) use ask::{command_approval, cut_in_the_middle};
pub use press::{enter, press};
pub(crate) use reader::{is_double_quote, is_single_quote};

/// Judges a PowerShell command. None means that it only looks at things.
/// Whatever is not understood counts as risky.
pub fn command(line: &str) -> Option<Risk> {
    reader::harms(line).worst_first().next()
}
