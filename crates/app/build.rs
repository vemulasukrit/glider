//! Puts the icon and the Windows information into the program. Windows' own resource compiler
//! does it. Without one the program works all the same and only has no icon.

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap_or_default()).join("glider.res");
    let made = compiler().is_some_and(|rc| {
        // A quiet failure here would only show as a missing icon, so it is said.
        Command::new(rc).current_dir("assets").args(["/nologo", "/fo"]).arg(&out).arg("glider.rc").status().is_ok_and(|s| s.success())
    });
    if made {
        println!("cargo:rustc-link-arg-bins={}", out.display());
    } else {
        println!("cargo:warning=no resource compiler, so glider.exe has no icon");
    }
}

/// The newest `rc.exe` of the Windows kits.
fn compiler() -> Option<PathBuf> {
    let kits = Path::new(&std::env::var_os("ProgramFiles(x86)")?).join("Windows Kits").join("10").join("bin");
    let mut all: Vec<PathBuf> = std::fs::read_dir(kits).ok()?.flatten().map(|e| e.path().join("x64").join("rc.exe")).filter(|p| p.is_file()).collect();
    all.sort();
    all.pop()
}
