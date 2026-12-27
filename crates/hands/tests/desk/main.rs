//! End to end checks on a hidden desktop, where nobody can see or disturb them and they
//! cannot disturb anybody: windows there never show and never take the keyboard, Windows
//! delivers no mouse or keyboard input to them, and the clipboard is closed off.
//!
//! The file starts itself three times. The first copy makes the desktop, the second runs
//! the checks on it, and the third owns the windows that are read and pressed, because
//! Glider never touches windows of its own process.
//!
//! `cargo test -p glider-hands --test desk -- --ignored page` also runs the checks that
//! need Microsoft Edge. The ones called `real_…` use the real mouse and keyboard.

mod browser;
mod checks;
mod classic;
mod game;
mod kit;
mod pages;
mod real;
mod stage;
mod steps;
mod toolkits;
mod window;

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--inside") => checks::run_inside(&args[1..]),
        Some("--window") => window::run(),
        _ => checks::run(&args),
    }
}
