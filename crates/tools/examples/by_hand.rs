//! Calls one tool the way the brain does, and shows what comes back.
//!
//! `cargo run -p glider-tools --example by_hand -- files '{"do":"list","paths":["Downloads"]}'`
//!
//! Something risky only shows its question, unless there is a "yes" at the end.

use std::time::Instant;

use glider_core::{Deck, Settings, Stop};
use glider_tools::PcDeck;
use serde_json::Value;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [tool, input, more @ ..] = args.as_slice() else {
        return eprintln!("Say which tool, and its input as JSON. Tools: files, shell, clipboard, pc.");
    };
    let input = serde_json::from_str(input).unwrap_or_else(|_| Value::String(input.clone()));
    let deck = PcDeck::new(&Settings::default());
    let started = Instant::now();
    let question = deck.risk(tool, &input);
    println!("Looked at it for {} ms", started.elapsed().as_millis());
    if let Some(question) = question {
        println!("Asks first: {} [{}]\n{}\n", question.title, question.yes, question.detail);
        if more != ["yes"] {
            return;
        }
    }
    let started = Instant::now();
    let result = deck.call(tool, input, &Stop::new()).await;
    println!("{}\n\n{} after {} ms", result.text.trim_end(), if result.failed { "Failed" } else { "Done" }, started.elapsed().as_millis());
}
