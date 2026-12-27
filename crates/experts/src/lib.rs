//! Lets Glider work in hard programs with the precision of an expert: exact numbers
//! through the program's own scripting, then measured by separate code.
//!
//! - [`programs`]: which programs there are, how to find them and how to talk to them
//! - [`run`]: writes a script, runs it without a window, and explains what went wrong
//! - [`judge`]: measures the finished file and compares it with the wanted numbers
//! - [`kicad`]: KiCad's own check of a board or a schematic
//! - [`ExpertDeck`]: all of it as two tools for a model

mod deck;
pub mod judge;
pub mod kicad;
pub mod programs;
pub mod run;

pub use deck::ExpertDeck;
