//! The only part of the interface that knows Windows: bare windows without any
//! native decoration, the mouse and keyboard turned into our own events, and a loop
//! that sleeps until something happens.

mod input;
mod pane;
mod pump;

pub use input::{Heard, What, files_of, point_with, take};
pub use pane::{Kind, Pane, scale_at};
pub use pump::{Pump, Shortcut, Waker, set_turn};
