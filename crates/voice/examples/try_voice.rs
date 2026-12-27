//! Try Glider's ear and voice with your own microphone and speakers:
//!
//! `cargo run -p glider-voice --example try_voice`
//!
//! Say something, for example "scroll down", "open the mail" or "stop". It prints what it heard and how sure
//! it is. Nothing you say leaves this PC and nothing is written to disk. It ends after two minutes.
//!
//! * `-- say "Hello there"`: only speaks these words with the voice Glider uses.
//! * `-- voices`: only lists the voices Windows has.
//! * `-- quiet`: listens, but never makes a sound itself.
//! * `-- names "Priya, KiCad, Save as"`: words that are likely, as if they stood on the screen.

use std::sync::Arc;
use std::time::{Duration, Instant};

use glider_core::{Clock, Heard, Hint, Mic, Talk};
use glider_voice::{Voice, real, render};

const LONG: Duration = Duration::from_secs(120);

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let after = |word: &str| args.iter().position(|a| a == word).and_then(|i| args.get(i + 1)).cloned();
    if args.iter().any(|a| a == "voices") {
        // The first one is the one that Glider takes.
        render::voices().iter().for_each(|v| println!("{v}"));
        return Ok(());
    }

    let start = Instant::now();
    let clock: Clock = Arc::new(move || start.elapsed().as_secs_f64());
    let only = after("say");
    let mic = if only.is_some() { Mic::Off } else { Mic::Open };
    let voice = Voice::start(real(mic, clock), Arc::new(move |h| show(start.elapsed().as_secs_f64(), &h)))?;
    if let Some(text) = only {
        voice.say(&text);
        while voice.is_speaking() {
            std::thread::sleep(Duration::from_millis(50));
        }
        return Ok(());
    }

    let names = after("names").unwrap_or_default().split(',').map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).collect();
    voice.hint(Hint { names, phrases: Vec::new() });
    voice.wake();
    if !args.iter().any(|a| a == "quiet") {
        voice.say("I am listening. Say something, or talk over me to see that I stop at once.");
    }
    while start.elapsed() < LONG {
        std::thread::sleep(Duration::from_millis(200));
        // Without this it would only listen to its name after a while.
        voice.mood(glider_core::Mood { live: true, ..Default::default() });
    }
    println!("Two minutes are over.");
    Ok(())
}

fn show(now: f64, h: &Heard) {
    match h {
        Heard::Began { at, .. } => println!("\n{now:7.2}  you speak (noticed after {:.0} ms)", (now - at) * 1000.0),
        Heard::Draft { text, .. } => println!("{now:7.2}  so far:   {text}"),
        Heard::Phrase { text, sure, .. } => println!("{now:7.2}  known:    \"{text}\", {:.0}% sure", sure * 100.0),
        Heard::Final { text, .. } => println!("{now:7.2}  heard:    {text}   (this PC's best guess)"),
        Heard::Nothing { .. } => println!("{now:7.2}  no words"),
        Heard::Sound { what, .. } => println!("{now:7.2}  a {what:?}"),
        Heard::Trouble(t) => println!("{now:7.2}  {t}"),
        _ => {}
    }
}
