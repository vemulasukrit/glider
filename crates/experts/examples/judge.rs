//! Measures one file by hand: `cargo run -p glider-experts --example judge -- part.stl [want]`

use std::path::Path;
use std::time::Instant;

use glider_experts::judge::{Want, measure, verdict};

fn main() {
    let mut words = std::env::args().skip(1);
    let Some(path) = words.next() else { return println!("Which file?") };
    let started = Instant::now();
    let answer = Want::read(&words.next().map_or(serde_json::Value::Null, serde_json::Value::String)).and_then(|want| Ok(verdict(&measure(Path::new(&path), None)?, &want)));
    println!("{}\n({:.0} ms)", answer.unwrap_or_else(|e| e), started.elapsed().as_secs_f64() * 1000.0);
}
