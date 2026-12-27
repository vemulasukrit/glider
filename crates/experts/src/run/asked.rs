//! A script that is ready to run and waits for the user's yes.
//!
//! The question is too short for a whole script, so the script lies in a file before anybody is
//! asked, and the question names it. The bytes of that file are what the yes is about: they are
//! compared again at the start, and nobody can change them while the program runs.

use std::fs::{File, OpenOptions};
use std::io::Read;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Instant, SystemTime};

use glider_core::{Approval, Risk, Stop, paths};
use windows::Win32::Storage::FileSystem::FILE_SHARE_READ;

use super::hidden::Hidden;
use super::keeper::Keeper;
use super::output::Output;
use super::owner::{Windows, World};
use super::{Done, Guest, Job, LOOK, WORTH_READING, files_in, look, new_folder, runs, trouble};
use crate::programs::Script;

pub struct Asked {
    job: Job,
    /// The folder of this run.
    own: PathBuf,
    /// Everything of ours that the program will read. The script is the first.
    files: Vec<(PathBuf, Vec<u8>)>,
    has_run: bool,
}

/// How a program ended.
enum End {
    Stopped,
    Code(u32),
    Trouble(String),
}

impl Job {
    /// Lays everything out for the user to read. If it is dropped without a run, the files go.
    pub fn ask(self) -> Result<Asked, String> {
        let trouble = |e: std::io::Error| format!("Could not save the script: {e}.");
        let own = new_folder(self.program.id).map_err(trouble)?;
        let files = self.files(&own);
        // Made first, so that it also tidies up if the next step fails.
        let asked = Asked { job: self, own, files, has_run: false };
        for (path, bytes) in &asked.files {
            std::fs::write(path, bytes).map_err(trouble)?;
        }
        Ok(asked)
    }
}

impl Asked {
    /// The file with the whole script.
    pub fn script(&self) -> &Path {
        &self.files[0].0
    }

    /// True if it can only make new things in a new folder of its own, in a hidden copy of the program. Whoever asked for
    /// the thing has asked for that.
    pub fn is_harmless(&self) -> bool {
        let job = &self.job;
        let plain = |name: &String| Path::new(name).file_name().is_some_and(|n| n.to_string_lossy() == *name) && !name.contains(':');
        let alone = !job.is_open && job.file.is_none() && job.folder.is_none() && job.out.iter().all(plain);
        alone && matches!(job.way.script, Script::WatchedPython | Script::File { ending: "py", .. }) && look::only_builds(&job.script)
    }

    /// What the user has to agree to. Any other script can change files, so there is a
    /// question. Whether the user has already asked for exactly this is decided elsewhere.
    ///
    /// It is read aloud if it is short, so in the usual case it has to stay short.
    pub fn approval(&self) -> Approval {
        let job = &self.job;
        let lines = job.script.lines().count();
        let mut detail = vec![format!("{lines} {}, to read in {}.", if lines == 1 { "line" } else { "lines" }, self.short_name())];
        if let Some(folder) = &job.folder {
            detail.push(format!("It works in {}.", folder.display()));
        }
        if let Some(file) = &job.file {
            detail.push(format!("It opens {}.", file.display()));
        }
        if let Script::InProject { place, .. } = job.way.script {
            detail.push(format!("It puts {place} into the project while it runs."));
        }
        if job.is_open {
            detail.push(job.way.shows.into());
        }
        let signs = look::signs(&job.script);
        if !signs.is_empty() {
            detail.push(format!("As far as Glider can see, it also {}.", signs.join(", ")));
        }
        // The files to make are not part of the script, but it is the user's disk they go to.
        let all = format!("{}\n{}", job.script, job.out.iter().map(|o| format!("\"{o}\"")).collect::<Vec<_>>().join("\n"));
        let folder = job.folder.clone().unwrap_or_else(runs);
        let mut paths = look::paths(&all, &folder.to_string_lossy());
        if !paths.is_empty() {
            let more = paths.len().saturating_sub(5);
            paths.truncate(5);
            detail.push(format!("It names {}{}.", paths.join(", "), if more > 0 { format!(" and {more} more places") } else { String::new() }));
        }
        Approval { title: format!("Run this script in {}?", job.program.name), detail: detail.join(" "), yes: "Run".into(), risk: Risk::Command, area: None }
    }

    /// The file of the script, counted from the folder that Glider's own folder is in.
    fn short_name(&self) -> String {
        let home = paths::home();
        let path = self.script().strip_prefix(home.parent().unwrap_or(&home)).unwrap_or(self.script());
        path.to_string_lossy().replace('\\', "/")
    }

    /// Runs it. There is no time limit: some things take long. `news` hears every line.
    pub fn run(self, news: &mut dyn FnMut(&str), stop: &Stop) -> Result<Done, String> {
        self.run_in(Arc::new(Windows), news, stop)
    }

    pub(super) fn run_in(mut self, world: Arc<dyn World>, news: &mut dyn FnMut(&str), stop: &Stop) -> Result<Done, String> {
        let started = Instant::now();
        let through = self.job.ready()?;
        self.has_run = true;
        let (job, own) = (&self.job, &self.own);
        // From here until the program has ended, these files cannot change any more.
        let _held = self.files.iter().map(|(path, bytes)| held(path, bytes)).collect::<Result<Vec<_>, _>>()?;
        let guest = match (job.way.script, &job.file) {
            (Script::InProject { place, .. }, Some(project)) => Some(Guest::new(&project.join(place), &job.script)?),
            _ => None,
        };
        let _held_guest = guest.as_ref().map(|g| held(&g.path, job.script.as_bytes())).transpose()?;
        let script = guest.as_ref().map_or(self.script(), |g| &g.path);
        let folder = job.folder.clone().unwrap_or_else(|| own.clone());
        let before = files_in(&folder, stop);
        let begin = SystemTime::now();
        let mut keeper = job.copy_of_our_own().map(|name| Keeper::new(world, name, own));
        // A stop may have come while all this was made ready. Then nothing starts any more.
        if stop.is_cancelled() {
            return Err("Stopped.".into());
        }
        let program = Hidden::start(&through, &job.arguments(script, own), &folder, &job.surroundings(own));
        let mut program = program.map_err(|e| format!("{} did not start: {e}.", job.program.name))?;
        let mut output = Output::into_file(&own.join("output.txt"));
        let end = watch(&mut program, &mut output, &mut keeper, news, stop);
        let took = started.elapsed();
        if matches!(end, End::Code(_)) {
            keeper.take().into_iter().for_each(Keeper::finish);
        }
        match end {
            End::Stopped => {
                match keeper {
                    Some(keeper) => keeper.stop(program, output),
                    None => program.end(),
                }
                Err("Stopped.".into())
            }
            End::Trouble(why) => {
                program.end();
                keeper.iter().for_each(Keeper::end);
                Err(why)
            }
            End::Code(0) if !trouble::has_traceback(&output.lines()) => {
                let made = job.made(&folder, own, &before, begin, stop);
                Ok(Done { folder, files: made, printed: output.short(WORTH_READING), took })
            }
            End::Code(code) => {
                let mut said = trouble::explain(&output.lines(), &script.to_string_lossy(), &job.script, code);
                if said.is_empty() {
                    said = "It printed nothing.".into();
                }
                Err(format!("The script failed in {} (code {}).\n{said}\nEverything it printed: {}", job.program.name, code as i32, own.join("output.txt").display()))
            }
        }
    }
}

impl Drop for Asked {
    fn drop(&mut self) {
        if self.has_run {
            return;
        }
        // Nobody said yes. Only what we made goes, and the folder only if nothing else is in it.
        self.files.iter().for_each(|(path, _)| {
            let _ = std::fs::remove_file(path);
        });
        let _ = std::fs::remove_dir(&self.own);
    }
}

/// Collects the output until the program ends.
fn watch(program: &mut Hidden, output: &mut Output, keeper: &mut Option<Keeper>, news: &mut dyn FnMut(&str), stop: &Stop) -> End {
    loop {
        program.read(|bytes| output.add(bytes, news));
        if stop.is_cancelled() {
            return End::Stopped;
        }
        if let Some(Err(why)) = keeper.as_mut().map(|k| k.hear(output)) {
            return End::Trouble(why);
        }
        if let Some(code) = program.wait(LOOK) {
            program.read(|bytes| output.add(bytes, news));
            output.finish(news);
            return End::Code(code);
        }
    }
}

/// Opens a file so that nobody can write, replace, rename or delete it, and compares it with what
/// the user could read. In this order, so nothing can change in between.
fn held(path: &Path, wanted: &[u8]) -> Result<File, String> {
    let refused = |why: &str| format!("Nothing ran: {} {why} after the question. Ask again.", path.display());
    let mut file = OpenOptions::new().read(true).share_mode(FILE_SHARE_READ.0).open(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => refused("was deleted"),
        _ => refused("was opened by another program"),
    })?;
    let mut bytes = Vec::with_capacity(wanted.len());
    let is_same = file.read_to_end(&mut bytes).is_ok() && bytes == wanted;
    if is_same { Ok(file) } else { Err(refused("was changed")) }
}
