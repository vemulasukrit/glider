//! Our mind against its rivals on a pretend PC. No model is called and nothing real is touched.
//!
//!     cargo run -p glider-mind --example bench --features bench -- out.json [seeds] [threads]

use std::path::PathBuf;

use glider_mind::bench::report::compare;
use glider_mind::bench::rivals::Rival;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let number = |n: usize, usual: u64| args.get(n).and_then(|a| a.parse().ok()).unwrap_or(usual);
    let (seeds, threads) = (number(1, 200), number(2, 2));
    let tick = |done: usize| {
        if done % 10 == 0 {
            eprintln!("{done} of {seeds} seeds");
        }
    };
    let table = compare(&Rival::all(), seeds, threads as usize, &tick)?;
    println!("{}", table.text());
    if let Some(path) = args.first().map(PathBuf::from) {
        std::fs::write(&path, serde_json::to_string_pretty(&table.json())?)?;
        println!("Written to {}", path.display());
    }
    Ok(())
}
