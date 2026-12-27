//! The "files" tool: list, find, read, write, edit, move, copy, recycle and undo.

mod bin;
mod busy;
mod carry;
mod change;
mod entry;
mod filter;
mod journal;
mod look;
pub mod names;
mod office;
mod pick;
pub mod places;
mod plan;
pub mod protect;
mod read;
mod sheets;
#[cfg(test)]
mod tests;
mod text;
mod wish;
mod xml;
mod zip;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use glider_core::{Approval, Risk, Stop, Tool};
use serde_json::{Value, json};

use crate::ask::Ask;
use crate::risk::cut_in_the_middle;
use crate::{Answer, NOT_ASKED};
use crate::win::size;
use carry::count;
use journal::Journal;
use names::is_run_when_opened;
use places::Places;
use plan::{Plan, file_name};
use protect::Guard;

pub use look::drives;

/// The names a model may use for what it wants done.
const DO: &[&str] = &["do", "action", "op", "operation", "command", "cmd", "mode", "task", "verb"];
/// The names a model may use for the files it means.
const PLACES: &[&str] =
    &["paths", "path", "files", "file", "folder", "folders", "dir", "directory", "in", "where", "filepath", "filename", "from", "source", "sources", "src"];

pub struct Files {
    places: Places,
    guard: Guard,
    journal: Journal,
    /// False in tests, so that they never look through the whole PC.
    whole_pc: bool,
}

/// What a request is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Job {
    List,
    Find,
    Read,
    Write,
    Edit,
    Move,
    Rename,
    Copy,
    Folder,
    Recycle,
    Undo,
}

/// Exactly what a question to the user is about. Without the lists, a file that arrives
/// in Downloads while the user thinks about it would be deleted as well.
#[derive(Clone, Debug)]
pub enum Covers {
    Carry(Plan),
    Recycle(Vec<PathBuf>),
    /// The request the way it was written: a command, a file to write, or whatever files
    /// fit it.
    AsWritten,
}

pub fn tool() -> Tool {
    Tool {
        name: "files".into(),
        about: "Works with files and folders on this PC, much faster than Explorer. Paths may start with Desktop, Downloads, Documents or Pictures and \
                may use * in the name. Nothing is overwritten and nothing is deleted for good: recycle uses the Recycle Bin, and undo takes back \
                the last change. Example: {\"do\":\"move\",\"paths\":[\"Downloads/*.pdf\"],\"to\":\"Documents/PDFs\"}"
            .into(),
        schema: json!({
            "type": "object",
            "properties": {
                "do": {"type": "string", "enum": ["list", "find", "read", "write", "edit", "move", "rename", "copy", "folder", "recycle", "undo"]},
                "paths": {"type": "array", "items": {"type": "string"}, "description": "The files or folders. For find: where to look. Leave out to look everywhere."},
                "to": {"type": "string", "description": "move, copy, rename: a folder, or the new name. For many files: {n} is a number, {date} the date, {type}/ a folder for each kind, * the old name."},
                "pairs": {
                    "type": "array",
                    "items": {"type": "object", "properties": {"from": {"type": "array", "items": {"type": "string"}}, "to": {"type": "string"}}, "required": ["from", "to"]},
                    "description": "Instead of paths and to: several moves in one call."
                },
                "name": {"type": "string", "description": "find: words of the name"},
                "type": {"type": "string", "description": "find, list: pdf, image, video, document, spreadsheet, folder…"},
                "changed": {"type": "string", "description": "find, list: today, 7 days, 2026-03, 2026-03-01 to 2026-03-31"},
                "size": {"type": "string", "description": "find, list: 5 MB for at least that much, <1 MB"},
                "text": {"type": "string", "description": "write: the text. find: words inside the files"},
                "old": {"type": "string", "description": "edit: the exact text to replace"},
                "new": {"type": "string", "description": "edit: the new text"},
                "lines": {"type": "string", "description": "read: 1-200, or -50 for the end"},
                "sort": {"type": "string", "enum": ["newest", "oldest", "biggest", "name"]},
                "append": {"type": "boolean", "description": "write: add to the end"},
                "replace": {"type": "boolean", "description": "write, move, copy: take the place of a file with the same name"}
            },
            "required": ["do"]
        }),
    }
}

impl Files {
    pub fn new(places: Places, glider: &Path, hidden_apps: &[String]) -> Files {
        let guard = Guard::new(&places, glider, hidden_apps);
        Files { places, guard, journal: Journal::new(glider), whole_pc: true }
    }

    /// The folder in which a command starts. Without words it is the user's own.
    pub fn working_folder(&self, words: Option<&str>) -> Result<PathBuf, String> {
        let Some(words) = words else { return Ok(self.places.home.clone()) };
        let folder = self.one(words)?;
        if folder.is_dir() { Ok(folder) } else { Err(format!("{} is a file. Say in which folder to run it.", self.places.short(&folder))) }
    }

    /// `covers` came with the question to the user, if there was one. Whatever needs a
    /// question is not done without it.
    pub fn call(&self, ask: &Ask, covers: Option<Covers>, stop: &Stop) -> Answer {
        match (self.job(ask)?, covers) {
            (Job::Recycle, Some(Covers::Recycle(paths))) => self.recycle(&paths, stop),
            (Job::Recycle, covers) => {
                let paths = self.plan_recycle(ask)?;
                if covers.is_none() { Err(NOT_ASKED.into()) } else { self.recycle(&paths, stop) }
            }
            (Job::Move | Job::Rename | Job::Copy, Some(Covers::Carry(plan))) => self.carry(plan, stop),
            (job @ (Job::Move | Job::Rename | Job::Copy), covers) => {
                let plan = self.plan_carry(ask, job == Job::Copy, job == Job::Rename)?;
                if covers.is_none() && self.ask_about(&plan).is_some() { Err(NOT_ASKED.into()) } else { self.carry(plan, stop) }
            }
            (Job::Write | Job::Edit, None) if self.question(ask).is_some() => Err(NOT_ASKED.into()),
            (Job::Write, _) => self.write(ask, stop),
            (Job::Edit, _) => self.edit(ask, stop),
            (Job::List, _) => self.list(ask),
            (Job::Find, _) => self.find(ask, stop),
            (Job::Read, _) => self.read(ask),
            (Job::Folder, _) => self.folder(ask, stop),
            (Job::Undo, _) => self.undo(stop),
        }
    }

    /// The question for the user, if this request needs a yes, and what it covers.
    /// Requests that cannot work need none: they fail with a message for the model.
    pub fn question(&self, ask: &Ask) -> Option<(Approval, Covers)> {
        match self.job(ask).ok()? {
            Job::Recycle => {
                let paths = self.plan_recycle(ask).ok().filter(|p| !p.is_empty())?;
                Some((self.ask_to_recycle(&paths), Covers::Recycle(paths)))
            }
            job @ (Job::Move | Job::Rename | Job::Copy) => {
                let plan = self.plan_carry(ask, job == Job::Copy, job == Job::Rename).ok()?;
                Some((self.ask_about(&plan)?, Covers::Carry(plan)))
            }
            Job::Write | Job::Edit => {
                let words = ask.list(PLACES);
                let path = self.new_place(words.first()?).ok().filter(|p| is_run_when_opened(p))?;
                let text = ask.text(&["text", "content", "contents", "body", "data", "new"]).unwrap_or_default();
                Some((program_question("Write", &path, &text), Covers::AsWritten))
            }
            _ => None,
        }
    }

    fn ask_about(&self, plan: &Plan) -> Option<Approval> {
        self.ask_to_replace(plan).or_else(|| ask_about_program(plan))
    }

    fn ask_to_recycle(&self, paths: &[PathBuf]) -> Approval {
        let what = match paths {
            [one] if one.is_dir() => format!("the folder {}", file_name(one)),
            [one] => file_name(one).into_owned(),
            many => count(many.iter().map(PathBuf::as_path)),
        };
        let folders: Vec<PathBuf> = paths.iter().filter(|p| p.is_dir()).cloned().collect();
        let inside = if folders.is_empty() { String::new() } else { what_is_inside(folders) };
        let place = if paths.len() == 1 { "It goes" } else { "They go" };
        approval(Risk::Delete, format!("Delete {what}?"), format!("{}\n{inside}{place} to the Recycle Bin.", self.names(paths, 5)), "Delete")
    }

    /// Replacing one file is easy to take back. Replacing many is worth a question.
    fn ask_to_replace(&self, plan: &Plan) -> Option<Approval> {
        let old: Vec<PathBuf> = plan.steps.iter().filter(|s| s.replaces).map(|s| s.to.clone()).collect();
        let title = format!("Replace {} files?", old.len());
        (old.len() > 1).then(|| approval(Risk::Delete, title, format!("{}\nThe old ones go to the Recycle Bin.", self.names(&old, 5)), "Replace"))
    }

    fn job(&self, ask: &Ask) -> Result<Job, String> {
        const HELP: &str = "Say what to do: list, find, read, write, edit, move, rename, copy, folder, recycle or undo.";
        if let Some(word) = ask.word(DO) {
            return job_named(&word).ok_or_else(|| format!("\"{word}\" is not something this tool does. {HELP}"));
        }
        // Without a word for it, the other fields give it away.
        let places = ask.list(PLACES);
        let is_folder = || places.first().is_some_and(|p| self.one(p).is_ok_and(|p| p.is_dir()));
        Ok(match () {
            () if ask.has(&["to", "pairs", "destination", "dest"]) => Job::Move,
            () if ask.has(&["old", "oldtext", "oldstring"]) => Job::Edit,
            () if ask.has(&["text", "content"]) && places.len() == 1 && !is_folder() => Job::Write,
            () if ask.has(&["name", "type", "text", "content", "changed", "size", "query"]) => Job::Find,
            () if places.is_empty() => return Err(HELP.into()),
            () if is_folder() || names::has_star(&places[0]) => Job::List,
            () => Job::Read,
        })
    }
}

/// Knows many words for the same thing: "delete_files" and "remove" are both recycle.
fn job_named(word: &str) -> Option<Job> {
    let word: String = word.chars().filter(|c| c.is_alphabetic()).flat_map(char::to_lowercase).collect();
    let short = ["files", "file", "folders", "directory", "dir"].iter().find_map(|end| word.strip_suffix(end)).filter(|w| w.len() > 2).unwrap_or(&word);
    if matches!(word.as_str(), "newfolder" | "createfolder" | "makefolder" | "addfolder" | "createdirectory" | "makedirectory" | "createdir" | "makedir" | "newdir") {
        return Some(Job::Folder);
    }
    Some(match short {
        "list" | "ls" | "dir" | "show" | "browse" | "tree" => Job::List,
        "find" | "search" | "locate" | "look" | "grep" | "query" => Job::Find,
        "read" | "cat" | "view" | "open" | "get" | "head" | "tail" | "type" | "summarize" => Job::Read,
        "write" | "create" | "save" | "new" | "make" | "append" | "add" | "overwrite" => Job::Write,
        "edit" | "replace" | "change" | "modify" | "update" | "patch" | "strreplace" | "substitute" => Job::Edit,
        "move" | "mv" | "organize" | "organise" | "sort" | "put" => Job::Move,
        "rename" | "ren" | "name" => Job::Rename,
        "copy" | "cp" | "duplicate" | "backup" => Job::Copy,
        "folder" | "mkdir" | "md" | "directory" => Job::Folder,
        "recycle" | "delete" | "del" | "remove" | "rm" | "rmdir" | "trash" | "erase" | "bin" | "discard" => Job::Recycle,
        "undo" | "revert" | "restore" | "rollback" | "takeback" => Job::Undo,
        _ => return None,
    })
}

/// True if the words alone say that no question is needed, which is true for most requests.
pub fn is_free(input: &Value) -> bool {
    let job = Ask::read(input, "paths").word(DO).and_then(|word| job_named(&word));
    matches!(job, Some(Job::List | Job::Find | Job::Read | Job::Folder | Job::Undo))
}

/// The question if a drive does not tell in time which files are meant. It shows the
/// request itself.
pub fn question_as_written(input: &Value) -> Approval {
    let ask = Ask::read(input, "paths");
    let short = |text: &str| cut_in_the_middle(text, 300);
    if ask.word(DO).and_then(|word| job_named(&word)) == Some(Job::Recycle) {
        let detail = format!("{}\nThey go to the Recycle Bin.", short(&ask.list(PLACES).join(", ")));
        return approval(Risk::Delete, "Delete these files?".into(), detail, "Delete");
    }
    approval(Risk::Command, "Do this with your files?".into(), short(&input.to_string()), "Yes")
}

fn approval(risk: Risk, title: String, detail: String, yes: &str) -> Approval {
    Approval { title: cut_in_the_middle(&title, 80), detail, yes: yes.into(), risk, area: None }
}

/// A text that becomes `start.bat` can do anything as soon as somebody opens it.
fn ask_about_program(plan: &Plan) -> Option<Approval> {
    let step = plan.steps.iter().find(|s| is_run_when_opened(&s.to) && !is_run_when_opened(&s.from))?;
    Some(program_question("Make", &step.to, ""))
}

fn program_question(verb: &str, path: &Path, text: &str) -> Approval {
    let detail = format!("Windows runs this kind of file when it is opened.\n{}", cut_in_the_middle(text.trim(), 300));
    approval(Risk::Command, format!("{verb} {}?", file_name(path)), detail.trim_end().to_string(), verb)
}

/// "120 files inside, 1.2 GB. " Only as exact as a moment allows, because somebody is
/// waiting for the question.
fn what_is_inside(folders: Vec<PathBuf>) -> String {
    let (files, bytes) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let visit = |entry: entry::Entry| {
        if !entry.is_folder && !entry.is_hidden {
            files.fetch_add(1, Ordering::Relaxed);
            bytes.fetch_add(entry.size as usize, Ordering::Relaxed);
        }
    };
    let complete = entry::walk(folders, &Stop::new(), Instant::now() + Duration::from_millis(200), &|folder| !folder.is_hidden, &visit);
    let (files, bytes) = (files.into_inner(), bytes.into_inner());
    let more = if complete { "" } else { "More than " };
    match files {
        0 if complete => "Nothing is inside. ".into(),
        n => format!("{more}{n} {} inside, {}. ", if n == 1 { "file" } else { "files" }, size(bytes as u64)),
    }
}
