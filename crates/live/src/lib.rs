//! Glider as the user meets it: the orb, the pointer and its ink, and the main window,
//! alive on the real screen. It knows nothing about models. Everything that thinks sits
//! behind [`Engine`], and everything that wants to be shown comes in through [`Link`].

pub mod book;
mod clip;
mod escape;
mod explorer;
mod desk;
mod face;
mod film;
mod follow;
mod glass;
mod kit;
mod live;
mod orb;
pub mod pixels;
pub mod prefs;
mod seek;
mod shelf;
pub mod time;
mod web;
mod search;
mod win;

use glider_core::{Command, Settings};
use glider_screens::window::{Facts, Tap};

pub use face::{Link, News};
pub use live::{CLOSED, Options, Watch, Watcher, run};
pub use web::WebDeck;

/// What the screen asks of the rest of Glider. Every call returns at once.
pub trait Engine {
    fn send(&self, c: Command);
    /// The microphone, on or off.
    fn listen(&self, on: bool);
    /// The next words are for Glider: the shortcut or the orb was pressed, or typing began.
    fn wake(&self);
    /// The user begins to type. Whatever takes a moment to start can start now.
    fn get_ready(&self) {}
    /// Another chat was opened. `before` is what was said in it, as background and never as
    /// an order.
    fn chat(&self, before: Vec<(bool, String)>);
    fn settings(&self, s: &Settings);
    /// Something was pressed in the window that the screen cannot do alone. `f` is what the
    /// window shows, so a number in the press can be looked up.
    fn tap(&self, t: &Tap, f: &Facts);
}
