//! Runs a script in a program: writes it into a folder of its own, starts the program
//! without a window, passes on what it prints, and says what came out of it.

mod asked;
mod com;
pub mod hidden;
mod keeper;
mod look;
mod output;
mod owner;
mod trouble;

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use glider_core::{Stop, paths};

use crate::programs::{Program, Script, Way, find::filled, locate};
pub use asked::Asked;
use com::Hold;

/// How often a running program is looked at. Stop has to work within 50 ms.
const LOOK: Duration = Duration::from_millis(20);
/// How much of the output a model gets to read. All of it is in a file.
const WORTH_READING: usize = 2400;

/// Everything that is needed to run one script. Nothing has happened yet. [`Job::ask`] is the only
/// way to run it, so nothing runs that was not laid out to be read before.
pub struct Job {
    pub program: &'static Program,
    way: &'static Way,
    script: String,
    is_open: bool,
    file: Option<PathBuf>,
    out: Vec<String>,
    folder: Option<PathBuf>,
}

/// What a model says about the script it wants to run.
#[derive(Default)]
pub struct Order {
    pub script: String,
    /// The document or project to work on.
    pub file: Option<PathBuf>,
    /// Files to make, for programs that must be told on the command line.
    pub out: Vec<String>,
    /// Where to work. Usually a new folder for each run.
    pub folder: Option<PathBuf>,
    /// Work in the program that the user has open.
    pub open: bool,
}

/// A finished run.
#[derive(Debug)]
pub struct Done {
    pub folder: PathBuf,
    /// Files that are new or have changed, with their size in bytes.
    pub files: Vec<(PathBuf, u64)>,
    pub printed: String,
    pub took: Duration,
}

impl Job {
    /// Checks an order, and says in plain words what is missing. Looks at nothing but the
    /// order itself: whether the user is asked depends on this, so the same order must
    /// never be refused here and then be able to run a moment later without a yes.
    pub fn new(program: &'static Program, order: Order) -> Result<Job, String> {
        let name = program.name;
        let way = match (&program.alone, &program.open, order.open) {
            (Some(way), _, false) | (_, Some(way), true) => way,
            // It has only one door, so that is the one that was meant.
            (None, Some(way), false) => way,
            (Some(_), None, true) => return Err(format!("{name} cannot be reached while it is open. Leave out `open`, and work on a saved file.")),
            (None, None, _) => return Err(program.tips.into()),
        };
        let is_open = order.open || program.alone.is_none();
        if order.script.trim().is_empty() {
            return Err(format!("`script` is empty. {name} takes: {}.", way.script.language()));
        }
        if let Some(what) = way.needs.filter(|_| order.file.is_none()) {
            return Err(format!("{name} needs `file`: {what}."));
        }
        if way.arguments.iter().any(|g| *g == ["{words}"]) {
            words(&order.script, program.id)?;
        }
        let takes_out = way.arguments.iter().any(|g| g.contains(&"{out}"));
        if takes_out && order.out.is_empty() {
            return Err(format!("{name} needs `out`: the files to make, like [\"part.stl\"]."));
        }
        Ok(Job { program, way, script: without_fence(&order.script).into(), is_open, file: order.file, out: order.out, folder: order.folder })
    }

    /// Looks whether everything is there right now. Returns the program that takes the script.
    fn ready(&self) -> Result<PathBuf, String> {
        let name = self.program.name;
        if let Some(missing) = self.file.as_ref().filter(|f| !f.exists()) {
            return Err(format!("There is no {}.", missing.display()));
        }
        if let Some(missing) = self.folder.as_ref().filter(|f| !f.is_dir()) {
            return Err(format!("There is no folder {}.", missing.display()));
        }
        if !self.way.waits_for.is_empty() && !hidden::is_running(self.way.waits_for) {
            return Err(format!("{name} is not open. It has to be open for this."));
        }
        let through = match self.way.script {
            Script::Com(_) | Script::ComFile { .. } => Some(PathBuf::from(filled("%SystemRoot%\\System32\\WindowsPowerShell\\v1.0\\powershell.exe"))),
            _ => locate(self.program, self.way),
        };
        through.ok_or(format!("{name} was not found on this PC."))
    }

    /// What has to lie in the folder of the run, and the exact bytes. The script itself comes first.
    fn files(&self, own: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let file = |name: &str, text: &str| (own.join(name), text.as_bytes().to_vec());
        // PowerShell 5.1 only reads a file as UTF-8 if it starts with this mark.
        let marked = |text: &str| format!("\u{feff}{text}");
        match self.way.script {
            // Matplotlib looks for its settings where it runs.
            Script::File { ending, .. } if self.program.id == "python" => vec![file(&format!("script.{ending}"), &self.script), file("matplotlibrc", FIGURES)],
            Script::File { ending, .. } => vec![file(&format!("script.{ending}"), &self.script)],
            Script::WatchedPython => vec![file("script.py", &self.script), file("run.py", WATCHER)],
            Script::Arguments(_) | Script::InProject { .. } => vec![file("script.txt", &self.script)],
            Script::Com(com) => {
                let hold = if self.is_open { Hold::Open } else { Hold::Fresh };
                let runs = format!(". {}", com::text(&own.join("script.ps1").to_string_lossy()));
                vec![file("script.ps1", &marked(&self.script)), file("run.ps1", &marked(&com::wrapper(&com, hold, &runs)))]
            }
            Script::ComFile { com, ending, .. } => {
                let name = format!("script.{ending}");
                let runs = format!("$app.DoJavaScriptFile({})", com::text(&own.join(&name).to_string_lossy()));
                vec![file(&name, &self.script), file("run.ps1", &marked(&com::wrapper(&com, Hold::Either, &runs)))]
            }
        }
    }

    /// The program that Windows starts for this script, if it is a copy of our own.
    fn copy_of_our_own(&self) -> Option<&'static str> {
        match self.way.script {
            Script::Com(com) if !self.is_open => Some(com.process),
            _ => None,
        }
    }

    fn arguments(&self, script: &Path, own: &Path) -> Vec<String> {
        if matches!(self.way.script, Script::Com(_) | Script::ComFile { .. }) {
            let run = own.join("run.ps1").to_string_lossy().into_owned();
            return ["-NoLogo", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "RemoteSigned", "-File", &run].map(str::to_string).to_vec();
        }
        let script = if self.way.script == Script::WatchedPython { own.join("run.py") } else { script.to_path_buf() };
        let mut out = Vec::new();
        for group in self.way.arguments {
            let has = |what: &str| group.iter().any(|a| a.contains(what));
            if group == &["{words}"] {
                // Was read once already when the order came in.
                out.extend(words(&self.script, self.program.id).unwrap_or_default());
                continue;
            }
            if has("{file}") && self.file.is_none() {
                continue;
            }
            let times: Vec<&str> = if has("{out}") { self.out.iter().map(String::as_str).collect() } else { vec![""] };
            for made in times {
                out.extend(group.iter().map(|a| self.fill(a, &script, made)));
            }
        }
        out
    }

    fn fill(&self, argument: &str, script: &Path, made: &str) -> String {
        let mut script = script.to_string_lossy().into_owned();
        if argument.contains('"') {
            // Inside a text of the program's own language a backslash means something else.
            script = script.replace('\\', "/");
        }
        let file = self.file.as_ref().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        let actions = || self.script.lines().map(|l| l.trim().trim_end_matches(';')).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(";");
        let url = || format!("file:///{}", home(self.program).to_string_lossy().replace('\\', "/").replace(' ', "%20"));
        match argument {
            a if a.contains("{words}") => a.replace("{words}", &actions()),
            a if a.contains("{home url}") => a.replace("{home url}", &url()),
            a => a.replace("{script}", &script).replace("{file}", &file).replace("{out}", made),
        }
    }

    fn surroundings(&self, own: &Path) -> Vec<(String, OsString)> {
        let fill = |value: &str| match value {
            "{home}" => home(self.program).into_os_string(),
            value => filled(value).replace('/', "\\").into(),
        };
        let mut out: Vec<(String, OsString)> = self.way.surroundings.iter().map(|(name, value)| ((*name).into(), fill(value))).collect();
        // What Python prints arrives at once, and in any language.
        out.extend([("PYTHONUNBUFFERED", "1"), ("PYTHONNOUSERSITE", "1"), ("PYTHONUTF8", "1"), ("NO_COLOR", "1")].map(|(n, v)| (n.into(), v.into())));
        out.push(("GLIDER_SCRIPT".into(), own.join("script.py").into_os_string()));
        out
    }

    /// New and changed files, without our own ones.
    fn made(&self, folder: &Path, own: &Path, before: &HashMap<PathBuf, (u64, SystemTime)>, begin: SystemTime, stop: &Stop) -> Vec<(PathBuf, u64)> {
        let is_ours = |p: &Path| p.parent() == Some(own) && ["script", "run", "output", "answer"].iter().any(|n| p.file_stem().is_some_and(|s| s == *n));
        // In a huge folder the first look has not seen everything. There the time decides.
        let is_new = |p: &PathBuf, state: &(u64, SystemTime)| before.get(p).map_or(before.len() < MOST || state.1 >= begin, |old| old != state);
        let mut out: Vec<(PathBuf, u64)> =
            files_in(folder, stop).into_iter().filter(|(p, state)| is_new(p, state) && !is_ours(p)).map(|(p, (size, _))| (p, size)).collect();
        out.sort();
        out
    }
}

/// How figures look when a script says nothing about it: sharp, calm, and with colours that everybody can tell apart.
const FIGURES: &str = include_str!("../programs/matplotlibrc");

/// Runs the script of the model inside FreeCAD. Without it FreeCAD prints the error,
/// goes on, and ends as if all was well.
const WATCHER: &str = r#"import os, sys, traceback
path = os.environ['GLIDER_SCRIPT']
code = 0
try:
    with open(path, encoding='utf-8') as f:
        source = f.read()
    exec(compile(source, path, 'exec'), {'__name__': '__main__', '__file__': path})
except SystemExit as e:
    code = e.code if isinstance(e.code, int) else int(e.code is not None)
    if isinstance(e.code, str):
        print('Error: ' + e.code)
except BaseException:
    traceback.print_exc()
    code = 1
sys.stdout.flush()
sys.stderr.flush()
os._exit(code)
"#;

/// Where all runs are kept, one folder each.
pub fn runs() -> PathBuf {
    paths::home().join("experts")
}

fn new_folder(id: &str) -> std::io::Result<PathBuf> {
    let all = runs();
    std::fs::create_dir_all(&all)?;
    let start = format!("{id}-");
    let numbers = std::fs::read_dir(&all)?.flatten().filter_map(|e| e.file_name().to_string_lossy().strip_prefix(&start)?.parse::<u32>().ok());
    let mut number = numbers.max().unwrap_or(0) + 1;
    loop {
        // Another run may take the same number at the same moment.
        match std::fs::create_dir(all.join(format!("{start}{number}"))) {
            Ok(()) => return Ok(all.join(format!("{start}{number}"))),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => number += 1,
            Err(e) => return Err(e),
        }
    }
}

/// A folder for the settings that a program makes for itself while Glider uses it.
pub fn home(program: &Program) -> PathBuf {
    let folder = runs().join("settings").join(program.id);
    // If this fails the program says so itself, in its own words.
    let _ = std::fs::create_dir_all(&folder);
    folder
}

/// A file of ours that lives in the project of the user while a program runs.
struct Guest {
    path: PathBuf,
    /// Folders we had to make for it, the innermost first.
    folders: Vec<PathBuf>,
}

impl Guest {
    fn new(path: &Path, text: &str) -> Result<Guest, String> {
        if path.exists() {
            return Err(format!("{} already exists. Glider does not replace it: remove or rename it first.", path.display()));
        }
        let folder = path.parent().unwrap_or(path);
        let folders: Vec<PathBuf> = folder.ancestors().take_while(|f| !f.exists()).map(Path::to_path_buf).collect();
        // Made first, so that it also tidies up if the next step fails.
        let guest = Guest { path: path.into(), folders };
        std::fs::create_dir_all(folder).and_then(|()| std::fs::write(path, text)).map_err(|e| format!("Could not write {}: {e}.", path.display()))?;
        Ok(guest)
    }
}

impl Drop for Guest {
    fn drop(&mut self) {
        // Unity puts a file with this ending next to everything it sees.
        let note = |p: &Path| PathBuf::from(format!("{}.meta", p.display()));
        let _ = std::fs::remove_file(&self.path);
        let _ = std::fs::remove_file(note(&self.path));
        for folder in &self.folders {
            // Only works if it is empty, so nothing of the user can get lost.
            if std::fs::remove_dir(folder).is_ok() {
                let _ = std::fs::remove_file(note(folder));
            }
        }
    }
}

/// How many files of a folder are looked at.
const MOST: usize = 20_000;

/// All files in a folder and the folders in it, as deep and as many as makes sense.
fn files_in(folder: &Path, stop: &Stop) -> HashMap<PathBuf, (u64, SystemTime)> {
    const DEEPEST: usize = 4;
    let mut out = HashMap::new();
    let mut waiting = vec![(folder.to_path_buf(), 0)];
    while let Some((folder, depth)) = waiting.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let Ok(data) = entry.metadata() else { continue };
            if data.is_dir() && depth < DEEPEST {
                waiting.push((entry.path(), depth + 1));
            } else if data.is_file() {
                out.insert(entry.path(), (data.len(), data.modified().unwrap_or(SystemTime::UNIX_EPOCH)));
            }
            // Thousands of files on a slow disk take seconds, and nobody waits after a stop.
            if out.len() >= MOST || stop.is_cancelled() {
                return out;
            }
        }
    }
    out
}

/// Splits a command line the way people write it. Backslashes are part of a path here,
/// except before a quote and at the end of a line.
fn words(line: &str, program: &str) -> Result<Vec<String>, String> {
    let line = line.replace("\\\r\n", " ").replace("\\\n", " ").replace("^\r\n", " ").replace("^\n", " ").replace("`\n", " ");
    let mut out: Vec<String> = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    let mut letters = line.chars().peekable();
    while let Some(c) = letters.next() {
        match (c, quote) {
            ('\\', Some('"')) if letters.peek() == Some(&'"') => {
                letters.next();
                word.get_or_insert_default().push('"');
            }
            (c, Some(q)) if c == q => quote = None,
            (c, Some(_)) => word.get_or_insert_default().push(c),
            ('"' | '\'', None) => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            (c, None) if c.is_whitespace() => out.extend(word.take()),
            (c, None) => word.get_or_insert_default().push(c),
        }
    }
    if let Some(quote) = quote {
        return Err(format!("A quote ({quote}) is not closed. Put double quotes around texts and paths that have blanks or single quotes in them."));
    }
    out.extend(word);
    // Models often repeat the name of the program.
    let is_name = out.first().is_some_and(|w| Path::new(w).file_stem().is_some_and(|s| s.eq_ignore_ascii_case(program) || s.eq_ignore_ascii_case("soffice")));
    if is_name {
        out.remove(0);
    }
    Ok(out)
}

/// Models like to wrap code into ```python … ```.
fn without_fence(text: &str) -> &str {
    let text = text.trim_matches(['\n', '\r']);
    let Some(inner) = text.trim().strip_prefix("```").and_then(|t| t.strip_suffix("```")) else { return text };
    match inner.split_once('\n') {
        Some((language, code)) if language.trim().chars().all(char::is_alphanumeric) => code,
        _ => inner,
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) use tests::private as private_home;
