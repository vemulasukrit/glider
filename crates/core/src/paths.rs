//! Where Glider keeps its files: one folder the user can open, read and delete.

use std::io::Write;
use std::path::{Path, PathBuf};

/// `C:\Users\you\.glider`, or the folder in `GLIDER_HOME` (tests use that).
pub fn home() -> PathBuf {
    if let Some(p) = std::env::var_os("GLIDER_HOME") {
        return PathBuf::from(p);
    }
    let user = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    user.join(".glider")
}

/// A file inside Glider's folder. Makes the folder if needed.
pub fn file(name: &str) -> PathBuf {
    let p = home().join(name);
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    p
}

/// Writes a whole file so that a crash can never leave half of it.
pub fn save(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".new");
    let tmp = PathBuf::from(tmp);
    let mut f = std::fs::File::create(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, path)
}
