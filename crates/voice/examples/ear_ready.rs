//! Does Claude's ear start with this language? `ear_ready ENGINE ADDON FOLDER` with `GLIDER_HOME` set to a folder whose
//! `settings.json` has a `language`. It only gets ready: the microphone stays closed and nothing is recorded.

use std::time::{Duration, Instant};

fn main() -> std::io::Result<()> {
    let at: Vec<std::path::PathBuf> = std::env::args_os().skip(1).map(Into::into).collect();
    let [engine, addon, folder] = at.try_into().map_err(|_| std::io::Error::other("ear_ready ENGINE ADDON FOLDER"))?;
    let paper = std::env::temp_dir().join(format!("glider-ear-{}.json", std::process::id()));
    let began = Instant::now();
    let _warm = glider_voice::ByClaude { engine, addon, folder }.warm()?;
    while !paper.exists() && began.elapsed() < Duration::from_secs(25) {
        std::thread::sleep(Duration::from_millis(50));
    }
    println!("{}: {} after {:.1} s", glider_core::settings::spoken().name, if paper.exists() { "ready" } else { "NOT ready" }, began.elapsed().as_secs_f32());
    Ok(())
}
