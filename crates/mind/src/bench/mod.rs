//! A pretend PC with every trap of MIND.md chapter 11, pretend models and the rivals. No model is called,
//! no real window is touched, and the clock is pretend too.

mod still;
pub use still::StillWorld;

pub mod agents;
pub mod cases;
pub mod dice;
pub mod doors;
pub mod drive;
pub mod pc;
pub mod report;
pub mod rivals;

#[cfg(test)]
mod holds;
#[cfg(test)]
mod real_brain;
