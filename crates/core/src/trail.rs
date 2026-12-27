//! What happened since Glider was started, with the time of everything: what was heard, thought and done. Only on this
//! PC, as `last-talk.txt`, and begun anew with every start. Without it nobody can tell why something was slow or wrong.

use std::io::Write;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

static OPEN: OnceLock<Mutex<(std::fs::File, Instant, String)>> = OnceLock::new();

/// Begins a new one. Before that, and in tests, nothing is written.
pub fn begin(since: Instant) {
    if let Ok(file) = std::fs::File::create(crate::paths::file("last-talk.txt")) {
        _ = OPEN.set(Mutex::new((file, since, String::new())));
    }
}

/// Does somebody use Glider? In tests nothing may stay behind.
pub fn is_open() -> bool {
    OPEN.get().is_some()
}

/// One line. The same one again is left out.
pub fn note(what: &str) {
    let Some(open) = OPEN.get() else { return };
    let mut o = open.lock().unwrap_or_else(|e| e.into_inner());
    let line: String = what.chars().map(|c| if c == '\n' { ' ' } else { c }).take(400).collect();
    if o.2 != line {
        let at = o.1.elapsed().as_secs_f32();
        _ = writeln!(o.0, "{at:8.2}  {line}");
        o.2 = line;
    }
}
