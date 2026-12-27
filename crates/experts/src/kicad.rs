//! KiCad's own check of a board or a schematic, read from its report.
//! https://docs.kicad.org/10.0/en/cli/cli.html (pcb drc, sch erc)

use std::path::{Path, PathBuf};
use std::time::Duration;

use glider_core::Stop;
use serde_json::Value;

use crate::programs::{find, named};
use crate::run::{hidden::Hidden, home};

/// What KiCad found.
#[derive(Debug, Default)]
pub struct Report {
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    /// Connections that are missing on the board.
    pub unconnected: Vec<String>,
}

/// Remarks about library lists. Ours is empty on purpose, so they mean nothing here.
const NOT_MEANT: &[&str] = &["lib_footprint_issues", "lib_footprint_mismatch", "lib_symbol_issues", "lib_symbol_mismatch", "footprint_link_issues"];

impl Report {
    pub fn is_clean(&self) -> bool {
        self.errors.is_empty() && self.unconnected.is_empty()
    }

    pub fn text(&self) -> String {
        let mut out = vec![format!(
            "KiCad's own check: {}. {} errors, {} missing connections, {} warnings.",
            if self.is_clean() { "passed" } else { "FAILED" },
            self.errors.len(),
            self.unconnected.len(),
            self.warnings.len()
        )];
        for (name, list) in [("ERROR", &self.errors), ("NOT CONNECTED", &self.unconnected), ("warning", &self.warnings)] {
            out.extend(list.iter().take(12).map(|l| format!("- {name} {l}")));
            if list.len() > 12 {
                out.push(format!("- … and {} more of this kind", list.len() - 12));
            }
        }
        out.join("\n")
    }
}

/// Checks a .kicad_pcb or .kicad_sch. None if KiCad is not on this PC.
pub fn check(file: &Path, stop: &Stop) -> Option<Result<Report, String>> {
    let kicad = find().into_iter().find(|f| f.program.id == "kicad")?;
    Some(checked(&kicad.path, file, stop))
}

fn checked(cli: &Path, file: &Path, stop: &Stop) -> Result<Report, String> {
    let copy = Copy::of(file).map_err(|e| format!("The board could not be copied for the check: {e}."))?;
    let kind = if file.extension().is_some_and(|e| e.eq_ignore_ascii_case("kicad_sch")) { ["sch", "erc"] } else { ["pcb", "drc"] };
    let report = copy.folder.join("glider-report.json");
    let arguments = [kind[0], kind[1], "--format", "json", "--severity-all", "--units", "mm", "--output", &report.to_string_lossy(), &copy.file.to_string_lossy()].map(str::to_string);
    let settings = named("kicad").map(home).unwrap_or_else(|| copy.folder.clone()).into_os_string();
    let extra = ["KICAD_CONFIG_HOME", "KICAD_DOCUMENTS_HOME"].map(|n| (n.to_string(), settings.clone()));
    let mut program = Hidden::start(cli, &arguments, &copy.folder, &extra).map_err(|e| format!("KiCad did not start: {e}."))?;
    let mut said = Vec::new();
    loop {
        program.read(|bytes| said.extend_from_slice(bytes));
        if stop.is_cancelled() {
            program.end();
            return Err("Stopped.".into());
        }
        if program.wait(Duration::from_millis(20)).is_some() {
            break;
        }
    }
    program.read(|bytes| said.extend_from_slice(bytes));
    let text = std::fs::read_to_string(&report).map_err(|_| format!("KiCad could not check it: {}", String::from_utf8_lossy(&said).trim()))?;
    read(&serde_json::from_str(&text).map_err(|e| format!("KiCad wrote a report that cannot be read: {e}."))?)
}

/// Reads the report. In a schematic the findings are sorted by sheet.
fn read(report: &Value) -> Result<Report, String> {
    let list = |v: &Value, name: &str| v[name].as_array().cloned().unwrap_or_default();
    let sheets = list(report, "sheets").iter().flat_map(|s| list(s, "violations")).collect::<Vec<_>>();
    if report.get("violations").is_none() && report.get("sheets").is_none() {
        return Err("KiCad's report has no list of findings.".into());
    }
    let mut out = Report { unconnected: list(report, "unconnected_items").iter().map(describe).collect(), ..Report::default() };
    for finding in list(report, "violations").iter().chain(&sheets) {
        let is_noise = finding["type"].as_str().is_some_and(|t| NOT_MEANT.contains(&t)) || finding["excluded"] == true;
        match finding["severity"].as_str() {
            _ if is_noise => {}
            Some("warning") => out.warnings.push(describe(finding)),
            Some("exclusion" | "ignore") => {}
            // Anything new counts as an error, so that nothing slips through.
            _ => out.errors.push(describe(finding)),
        }
    }
    Ok(out)
}

/// "Clearance violation (…): Track [VIN] at 10, 20; Pad 1 at 11, 20"
fn describe(finding: &Value) -> String {
    let items = finding["items"].as_array().into_iter().flatten().map(|item| {
        let place = item["pos"]["x"].as_f64().zip(item["pos"]["y"].as_f64()).map_or(String::new(), |(x, y)| format!(" at {x}, {y}"));
        format!("{}{place}", item["description"].as_str().unwrap_or("something"))
    });
    format!("{}: {}", finding["description"].as_str().unwrap_or("unknown"), items.collect::<Vec<_>>().join("; "))
}

/// A copy of the files that belong to a board. KiCad writes a file with its view
/// settings next to every board that it checks, and that has no place at the user's.
struct Copy {
    folder: PathBuf,
    file: PathBuf,
}

impl Copy {
    fn of(file: &Path) -> std::io::Result<Copy> {
        static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let number = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!("glider-check-{}-{number}", std::process::id()));
        let copy = Copy { file: folder.join(file.file_name().unwrap_or_default()), folder };
        copy_project(file.parent().unwrap_or(Path::new(".")), &copy.folder, 0)?;
        std::fs::copy(file, &copy.file)?;
        Ok(copy)
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// Rules, sheets and library lists of the project. Sheets may lie in folders below.
fn copy_project(from: &Path, to: &Path, depth: usize) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)?.flatten() {
        let (path, target) = (entry.path(), to.join(entry.file_name()));
        let ending = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let is_project = ["kicad_pro", "kicad_dru", "kicad_sch", "kicad_wks"].contains(&ending.as_str()) || path.ends_with("fp-lib-table") || path.ends_with("sym-lib-table");
        if path.is_file() && is_project {
            std::fs::copy(&path, target)?;
        } else if path.is_dir() && depth < 2 && has_sheets(&path) {
            copy_project(&path, &target, depth + 1)?;
        }
    }
    Ok(())
}

fn has_sheets(folder: &Path) -> bool {
    std::fs::read_dir(folder).into_iter().flatten().flatten().any(|e| e.path().extension().is_some_and(|x| x == "kicad_sch"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reports_are_sorted_by_weight() {
        let finding = |severity: &str, kind: &str| json!({"description": "Too close", "severity": severity, "type": kind, "items": [{"description": "Track", "pos": {"x": 1.5, "y": 2.0}}]});
        let report = read(&json!({"violations": [finding("error", "clearance"), finding("warning", "silk"), finding("warning", "lib_footprint_issues"), finding("new", "x")], "unconnected_items": [finding("error", "u")]})).unwrap();
        assert_eq!((report.errors.len(), report.warnings.len(), report.unconnected.len()), (2, 1, 1));
        assert!(!report.is_clean() && report.text().contains("- ERROR Too close: Track at 1.5, 2"), "{}", report.text());
        let sheets = read(&json!({"sheets": [{"violations": [finding("error", "pin")]}, {"violations": []}]})).unwrap();
        assert_eq!(sheets.errors.len(), 1);
        assert!(read(&json!({"other": 1})).is_err());
    }
}
