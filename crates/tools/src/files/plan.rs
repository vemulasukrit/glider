//! Plans who goes where when files are moved, renamed or copied. Nothing is touched here,
//! so the user can be asked about the whole plan first.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::entry::Entry;
use super::names::{ending, fits, has_star, is_known_ending, kind_name};
use super::pick::exists;
use super::protect::{Reals, Use, inside, one_spelling, real, same};
use super::{Files, PLACES};
use crate::ask::Ask;
use crate::win::local;

/// The names a model may use for the new place.
const TO: &[&str] = &["to", "dest", "destination", "target", "newname", "newpath", "newplace", "into", "output", "as", "renameto"];
const EXAMPLE: &str = "Example: {\"do\":\"move\",\"paths\":[\"Downloads/*.pdf\"],\"to\":\"Downloads/PDFs\"}";

/// One file or folder on its way.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub from: PathBuf,
    pub to: PathBuf,
    /// Something else has this name and goes to the Recycle Bin first.
    pub replaces: bool,
    /// The name that was asked for. `to` differs from it if that name was taken.
    pub wanted: PathBuf,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub steps: Vec<Step>,
    pub is_copy: bool,
}

/// A file to carry. `stars` is what each star in the pattern stood for, or None if the
/// file was named in full.
struct Source {
    path: PathBuf,
    stars: Option<Vec<String>>,
}

impl Files {
    /// `is_rename` means that `to` is a name and never a folder.
    pub(super) fn plan_carry(&self, ask: &Ask, is_copy: bool, is_rename: bool) -> Result<Plan, String> {
        let mut moves: Vec<(PathBuf, PathBuf)> = Vec::new();
        let mut reals = Reals::default();
        for (from, to) in pairs(ask, is_rename)? {
            let mut sources = self.sources(&from)?;
            if to.contains("{type}") {
                // `Downloads/*` also names the folders that the files are sorted into.
                sources.retain(|s| s.stars.is_none() || !s.path.is_dir());
            }
            for (source, to) in sources.iter().zip(self.targets(&sources, &to, is_rename)?) {
                self.check(source, &to, is_copy, &mut reals)?;
                let is_itself = source.stars.is_some() && inside(&to, &source.path) && !same(&to, &source.path);
                if !is_itself && (is_copy || source.path != to) {
                    moves.push((source.path.clone(), to));
                }
            }
        }
        Ok(Plan { steps: steps(moves, is_copy, ask.flag(&["replace", "overwrite", "force"])), is_copy })
    }

    fn sources(&self, words: &[String]) -> Result<Vec<Source>, String> {
        let mut out: Vec<Source> = Vec::new();
        let mut known = HashSet::new();
        for words in words {
            let found = if has_star(words) {
                let (_, pattern) = self.split_stars(words)?;
                self.with_stars(words)?.into_iter().map(|e: Entry| Source { stars: fits(&pattern, &e.name()), path: e.path }).collect()
            } else {
                vec![Source { path: self.one(words)?, stars: None }]
            };
            out.extend(found.into_iter().filter(|source| known.insert(source.path.clone())));
        }
        Ok(out)
    }

    /// The new place of every source.
    fn targets(&self, sources: &[Source], to: &str, is_rename: bool) -> Result<Vec<PathBuf>, String> {
        let to = allowed_name(to);
        let (place, is_bare) = self.places.read(&to)?;
        // A bare name means the folder where the file is now.
        let beside = |source: &Source, name: &str| if is_bare { source.path.with_file_name(name) } else { place.with_file_name(name) };
        let put_into = |source: &Source, folder: &Path| folder.join(&*file_name(&source.path));
        let Some(first) = sources.first() else { return Ok(Vec::new()) };
        let is_marked_folder = to.ends_with(['/', '\\']);
        if to.contains(['*', '{']) {
            let one = |(n, source): (usize, &Source)| {
                let name = filled(&file_name(&place), source, n + 1, sources.len());
                match is_marked_folder {
                    true => put_into(source, &beside(source, &name)),
                    false => beside(source, &keep_ending(&name, &source.path)),
                }
            };
            return Ok(sources.iter().enumerate().map(one).collect());
        }
        if sources.len() > 1 && is_rename {
            return Err("Many files cannot all get the same name. Put {n} into it for a number, like \"Goa {n}\", or use pairs.".into());
        }
        let name = file_name(&place);
        let target = if name.is_empty() { place.clone() } else { beside(first, &name) };
        let is_folder = target.is_dir() && !same(&target, &first.path);
        if sources.len() > 1 || is_marked_folder || is_folder && !is_rename {
            return Ok(sources.iter().map(|s| put_into(s, &if name.is_empty() { place.clone() } else { beside(s, &name) })).collect());
        }
        let new = ending(&target);
        let has_ending = is_known_ending(&new) || !new.is_empty() && new == ending(&first.path);
        let is_renamed_folder = first.path.is_dir() && target.parent() == first.path.parent();
        let is_same_name = file_name(&target).eq_ignore_ascii_case(&file_name(&first.path));
        if is_rename || is_bare || has_ending || is_renamed_folder || is_same_name {
            return Ok(vec![target.with_file_name(keep_ending(&name, &first.path))]);
        }
        // "Downloads/PDFs" that is not there yet is a new folder.
        Ok(vec![put_into(first, &target)])
    }

    fn check(&self, source: &Source, to: &Path, is_copy: bool, reals: &mut Reals) -> Result<(), String> {
        let from = &source.path;
        let refuse = |path: &Path, why: String| format!("{}: {why}", self.places.short(path));
        let real_from = reals.of(from);
        let may_go = if is_copy { self.guard.may_see_both(from, &real_from, Use::Carry) } else { self.guard.may_change_both(from, &real_from, Use::Carry) };
        may_go.map_err(|why| refuse(from, why))?;
        self.guard.may_change_both(to, &reals.of(to), Use::Carry).map_err(|why| refuse(to, why))?;
        if source.stars.is_none() && from.is_dir() && inside(&real(to), &real(from)) && !same(from, to) {
            return Err(refuse(from, "A folder cannot go into itself.".into()));
        }
        Ok(())
    }
}

/// Reads who goes where: `paths` and `to`, two lists of the same length, or `pairs`.
fn pairs(ask: &Ask, is_rename: bool) -> Result<Vec<(Vec<String>, String)>, String> {
    let tables = ask.tables(&["pairs", "moves", "renames", "items", "map", "changes"]);
    if !tables.is_empty() {
        let mut out = Vec::new();
        for table in &tables {
            let from = table.list(&["from", "path", "paths", "file", "files", "source", "src", "old", "oldname", "oldpath"]);
            let to = table.word(TO).or_else(|| table.word(&["new", "name", "folder"]));
            match to {
                Some(to) if !from.is_empty() => out.push((from, to)),
                _ => out.extend(table.plain_pairs().into_iter().map(|(from, to)| (vec![from], to))),
            }
        }
        return Ok(out);
    }
    let from = ask.list(PLACES);
    if from.is_empty() {
        return Err(format!("Say which files, in paths. {EXAMPLE}"));
    }
    let mut to = ask.list(TO);
    if to.is_empty() && is_rename {
        to = ask.list(&["name", "new"]);
    }
    match to.as_slice() {
        [] => Err(format!("Say where to, in to. {EXAMPLE}")),
        [to] => Ok(vec![(from, to.clone())]),
        many if many.len() == from.len() => Ok(from.into_iter().map(|f| vec![f]).zip(to).collect()),
        many => Err(format!("There are {} files but {} new places. Use one folder, or one place for each file.", from.len(), many.len())),
    }
}

/// Gives every file a free place, and puts the steps into an order that works.
fn steps(moves: Vec<(PathBuf, PathBuf)>, is_copy: bool, replace: bool) -> Vec<Step> {
    // The places that become free, because what is there now goes somewhere else.
    let leaving: HashSet<String> = match is_copy {
        true => HashSet::new(),
        false => moves.iter().filter(|(from, to)| !same(from, to)).map(|(from, _)| one_spelling(from)).collect(),
    };
    let mut promised = HashSet::new();
    let mut steps = Vec::with_capacity(moves.len());
    for (from, wanted) in moves {
        // Who only changes the capitals of a name meets their own file.
        let is_own = |path: &Path| !is_copy && same(path, &from);
        let is_there = |path: &Path| exists(path) && !is_own(path) && !leaving.contains(&one_spelling(path));
        let is_promised = |path: &Path| promised.contains(&one_spelling(path));
        let replaces = replace && !same(&wanted, &from) && !is_promised(&wanted) && is_there(&wanted);
        let to = if replaces { wanted.clone() } else { free_name(&wanted, &|path| is_promised(path) || is_there(path)) };
        promised.insert(one_spelling(&to));
        steps.push(Step { from, to, replaces, wanted });
    }
    in_order(steps)
}

/// Puts a step behind the one that frees its place: a → b waits for b → c.
fn in_order(steps: Vec<Step>) -> Vec<Step> {
    let starts: HashMap<String, usize> = steps.iter().enumerate().map(|(at, step)| (one_spelling(&step.from), at)).collect();
    let mut waiting: Vec<Option<Step>> = steps.into_iter().map(Some).collect();
    let mut out = Vec::with_capacity(waiting.len());
    for first in 0..waiting.len() {
        // Everybody who has to go before, the most urgent one at the end.
        let mut line = Vec::new();
        let mut at = Some(first);
        while let Some(step) = at.and_then(|at| waiting[at].take()) {
            // In a circle nobody can go first. Then somebody finds the place taken, and
            // gets another name.
            at = starts.get(&one_spelling(&step.to)).copied();
            line.push(step);
        }
        out.extend(line.into_iter().rev());
    }
    out
}

/// Fills in `*`, `{n}`, `{name}`, `{date}` and `{type}`.
fn filled(pattern: &str, source: &Source, n: usize, count: usize) -> String {
    let stem = source.path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let width = count.to_string().len();
    let changed = std::fs::metadata(&source.path).and_then(|f| f.modified()).ok().and_then(local);
    let date = changed.map(|t| format!("{}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay)).unwrap_or_default();
    let mut stars = source.stars.iter().flatten();
    let mut out = String::new();
    for part in pattern.split_inclusive('*') {
        out.push_str(part.trim_end_matches('*'));
        if part.ends_with('*') {
            // Without a pattern on the other side, the star is the whole old name.
            out.push_str(stars.next().unwrap_or(&stem));
        }
    }
    out.replace("{n}", &format!("{n:0width$}")).replace("{name}", &stem).replace("{date}", &date).replace("{type}", folder_for(&source.path))
}

/// A good name for a folder that holds files of this kind.
fn folder_for(path: &Path) -> &'static str {
    match kind_name(path) {
        Some("image") => "Images",
        Some("video") => "Videos",
        Some("audio") => "Audio",
        Some("document") => "Documents",
        Some("spreadsheet") => "Spreadsheets",
        Some("presentation") => "Presentations",
        Some("archive") => "Archives",
        Some("program") => "Programs",
        Some("code") => "Code",
        _ => "Other",
    }
}

/// People leave the ending out when they say a new name, because Windows hides it.
fn keep_ending(name: &str, from: &Path) -> String {
    let old = from.extension().unwrap_or_default().to_string_lossy();
    let new = ending(Path::new(name));
    let has_ending = !new.is_empty() && (is_known_ending(&new) || new.eq_ignore_ascii_case(&old));
    if from.is_dir() || old.is_empty() || has_ending { name.to_string() } else { format!("{name}.{old}") }
}

/// Replaces letters that Windows does not allow in a name, such as the colon in
/// "Report: March". Only in the last part, where the new name stands.
pub fn allowed_name(path: &str) -> String {
    let path = path.trim();
    let at = path.trim_end_matches(['/', '\\']).rfind(['/', '\\']).map_or(0, |at| at + 1);
    let (folder, name) = path.split_at(at);
    if folder.is_empty() && name.as_bytes().get(1) == Some(&b':') {
        return path.to_string();
    }
    let name = name.replace(": ", " - ").replace([':', '|'], "-").replace('"', "'").replace('<', "(").replace('>', ")");
    format!("{folder}{}", name.replace('?', ""))
}

/// `a (2).pdf` if there already is an `a.pdf`, and so on.
pub fn free_name(path: &Path, is_taken: &dyn Fn(&Path) -> bool) -> PathBuf {
    if !is_taken(path) {
        return path.to_path_buf();
    }
    let name = file_name(path);
    let (stem, ending) = match name.rsplit_once('.') {
        Some((stem, ending)) if !stem.is_empty() && !path.is_dir() => (stem, format!(".{ending}")),
        _ => (&*name, String::new()),
    };
    // After "a (2)" comes "a (3)", not "a (2) (2)".
    let numbered = stem.strip_suffix(')').and_then(|s| s.rsplit_once(" (")).and_then(|(stem, n)| Some((stem, n.parse::<u32>().ok()?)));
    let (stem, first) = numbered.filter(|(_, n)| *n < 1000).map_or((stem, 2), |(stem, n)| (stem, n + 1));
    let mut names = (first..).map(|n| path.with_file_name(format!("{stem} ({n}){ending}")));
    names.find(|p| !is_taken(p)).unwrap_or_else(|| path.to_path_buf())
}

pub fn file_name(path: &Path) -> Cow<'_, str> {
    path.file_name().unwrap_or_default().to_string_lossy()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::places::Places;
    use crate::testing::Folder;
    use serde_json::{Value, json};

    /// The steps as "from > to", seen from the folder of the test.
    fn plan(temp: &Folder, input: Value, is_copy: bool, is_rename: bool) -> Result<Vec<String>, String> {
        let files = Files::new(Places::inside(temp.path()), &temp.path().join(".glider-test"), &[]);
        let plan = files.plan_carry(&Ask::read(&input, "paths"), is_copy, is_rename)?;
        let short = |path: &Path| path.strip_prefix(temp.path()).unwrap().display().to_string().replace('\\', "/");
        Ok(plan.steps.iter().map(|s| format!("{} {} {}", short(&s.from), if s.replaces { "!" } else { ">" }, short(&s.to))).collect())
    }

    #[test]
    fn the_new_place_is_read_the_way_people_mean_it() {
        let temp = Folder::new();
        for name in ["Downloads/a.pdf", "Downloads/b.pdf", "Downloads/IMG_1.jpg", "Downloads/Sub/x.txt", "Downloads/Trip/y.txt", "Documents/c.pdf"] {
            temp.file(name, "x");
        }
        for (from, to, wanted) in [
            ("Downloads/a.pdf", "Documents", "Downloads/a.pdf > Documents/a.pdf"),
            ("Downloads/a.pdf", "Downloads/PDFs", "Downloads/a.pdf > Downloads/PDFs/a.pdf"),
            ("Downloads/a.pdf", "Downloads/New/", "Downloads/a.pdf > Downloads/New/a.pdf"),
            ("Downloads/a.pdf", "Sub", "Downloads/a.pdf > Downloads/Sub/a.pdf"),
            ("Downloads/a.pdf", "invoice", "Downloads/a.pdf > Downloads/invoice.pdf"),
            ("Downloads/a.pdf", "invoice.pdf", "Downloads/a.pdf > Downloads/invoice.pdf"),
            ("Downloads/a.pdf", "Report v1.2", "Downloads/a.pdf > Downloads/Report v1.2.pdf"),
            ("Downloads/a.pdf", "Report: March?", "Downloads/a.pdf > Downloads/Report - March.pdf"),
            ("Downloads/a.pdf", "Documents/z.pdf", "Downloads/a.pdf > Documents/z.pdf"),
            ("Downloads/a.pdf", "c.pdf", "Downloads/a.pdf > Downloads/c.pdf"),
            ("Downloads/a.pdf", "Documents/c.pdf", "Downloads/a.pdf > Documents/c (2).pdf"),
            ("Downloads/a.pdf", "b.pdf", "Downloads/a.pdf > Downloads/b (2).pdf"),
            ("Downloads/a.pdf", "A.PDF", "Downloads/a.pdf > Downloads/A.PDF"),
            ("Downloads/Trip", "Goa", "Downloads/Trip > Downloads/Goa"),
            ("Downloads/Trip", "Downloads/Goa", "Downloads/Trip > Downloads/Goa"),
            ("Downloads/Trip", "Pictures", "Downloads/Trip > Pictures/Trip"),
            ("Downloads/Trip", "Pictures/Trip", "Downloads/Trip > Pictures/Trip"),
            ("Downloads/Trip", "Pictures/Old trips", "Downloads/Trip > Pictures/Old trips/Trip"),
            ("Downloads/*.jpg", "Downloads/Goa *.jpg", "Downloads/IMG_1.jpg > Downloads/Goa IMG_1.jpg"),
            ("Downloads/IMG_*.jpg", "Goa *", "Downloads/IMG_1.jpg > Downloads/Goa 1.jpg"),
        ] {
            assert_eq!(plan(&temp, json!({"path": from, "to": to}), false, false).unwrap(), [wanted], "{from} to {to}");
        }
    }

    #[test]
    fn many_files_at_once() {
        let temp = Folder::new();
        for name in ["Downloads/a.pdf", "Downloads/b.pdf", "Downloads/c.png", "Downloads/d.zzz", "Documents/a.pdf", "Downloads/Images/old.png"] {
            temp.file(name, "x");
        }
        let plan = |input, copy, rename| plan(&temp, input, copy, rename);
        assert_eq!(
            plan(json!({"paths": ["Downloads/*.pdf"], "to": "Documents"}), false, false).unwrap(),
            ["Downloads/a.pdf > Documents/a (2).pdf", "Downloads/b.pdf > Documents/b.pdf"]
        );
        assert_eq!(
            plan(json!({"paths": ["Downloads/*.pdf"], "to": "Documents", "replace": true}), false, false).unwrap(),
            ["Downloads/a.pdf ! Documents/a.pdf", "Downloads/b.pdf > Documents/b.pdf"]
        );
        assert_eq!(
            plan(json!({"paths": ["Downloads/*"], "to": "Downloads/{type}/"}), false, false).unwrap(),
            [
                "Downloads/a.pdf > Downloads/Documents/a.pdf",
                "Downloads/b.pdf > Downloads/Documents/b.pdf",
                "Downloads/c.png > Downloads/Images/c.png",
                "Downloads/d.zzz > Downloads/Other/d.zzz"
            ]
        );
        assert_eq!(
            plan(json!({"paths": ["Downloads/*.pdf"], "to": "Bill {n}"}), false, true).unwrap(),
            ["Downloads/a.pdf > Downloads/Bill 1.pdf", "Downloads/b.pdf > Downloads/Bill 2.pdf"]
        );
        assert_eq!(
            plan(json!({"pairs": [{"from": ["Downloads/a.pdf", "Downloads/b.pdf"], "to": "Documents/Bills/"}, {"from": "Downloads/c.png", "to": "Pictures"}]}), true, false).unwrap(),
            ["Downloads/a.pdf > Documents/Bills/a.pdf", "Downloads/b.pdf > Documents/Bills/b.pdf", "Downloads/c.png > Pictures/c.png"]
        );
        assert_eq!(
            plan(json!({"pairs": {"Downloads/a.pdf": "x.pdf", "Downloads/b.pdf": "x.pdf"}}), false, false).unwrap(),
            ["Downloads/a.pdf > Downloads/x.pdf", "Downloads/b.pdf > Downloads/x (2).pdf"]
        );
        // A folder is not moved into itself because a star happens to name it too.
        assert!(!plan(json!({"paths": ["Downloads/*"], "to": "Downloads/Images"}), false, false).unwrap().iter().any(|s| s.starts_with("Downloads/Images >")));
        assert!(plan(json!({"paths": ["Downloads/*.pdf"], "to": "same.pdf"}), false, true).is_err());
        assert!(plan(json!({"paths": ["Downloads"], "to": "Documents"}), false, false).is_err());
        assert!(plan(json!({"paths": ["Downloads/Images"], "to": "Downloads/Images/deeper/"}), false, false).unwrap_err().contains("into itself"));
        assert!(plan(json!({"paths": ["Downloads/a.pdf"]}), false, false).unwrap_err().contains("Say where to"));
        assert!(plan(json!({"to": "Documents"}), false, false).unwrap_err().contains("Say which files"));
    }

    #[test]
    fn names_that_wait_for_each_other_go_in_order() {
        let temp = Folder::new();
        for name in ["1.txt", "2.txt", "3.txt"] {
            temp.file(&format!("Documents/{name}"), name);
        }
        let input = json!({"pairs": [{"from": "Documents/1.txt", "to": "2.txt"}, {"from": "Documents/2.txt", "to": "3.txt"}, {"from": "Documents/3.txt", "to": "4.txt"}]});
        assert_eq!(
            plan(&temp, input, false, false).unwrap(),
            ["Documents/3.txt > Documents/4.txt", "Documents/2.txt > Documents/3.txt", "Documents/1.txt > Documents/2.txt"]
        );
    }

    #[test]
    fn thousands_of_files_are_planned_quickly() {
        let moves = |n: usize| (0..n).map(|n| (PathBuf::from(format!(r"C:\zz\{n}.txt")), PathBuf::from(format!(r"C:\zz\{}.txt", n + 1)))).collect();
        let started = std::time::Instant::now();
        let steps = steps(moves(20_000), false, false);
        assert_eq!((steps[0].from.as_path(), steps.len()), (Path::new(r"C:\zz\19999.txt"), 20_000));
        assert!(steps.iter().all(|s| s.to == s.wanted));
        // Comparing everybody with everybody would take minutes.
        assert!(started.elapsed().as_secs() < 20, "{:?}", started.elapsed());
    }

    #[test]
    fn two_that_swap_names_both_get_through() {
        let step = |from: &str, to: &str| Step { from: from.into(), to: to.into(), replaces: false, wanted: to.into() };
        let order = in_order(vec![step("a", "b"), step("B", "a"), step("c", "d")]);
        assert_eq!(order.iter().map(|s| s.from.to_str().unwrap()).collect::<Vec<_>>(), ["B", "a", "c"]);
    }

    #[test]
    fn free_names_count_on() {
        let taken = ["a.txt", "a (2).txt", "b (7).txt", "Makefile", ".env"];
        let free = |name: &str| free_name(Path::new(name), &|p| taken.contains(&p.to_str().unwrap())).display().to_string();
        assert_eq!(free("a.txt"), "a (3).txt");
        assert_eq!(free("b (7).txt"), "b (8).txt");
        assert_eq!(free("c.txt"), "c.txt");
        assert_eq!(free("Makefile"), "Makefile (2)");
        assert_eq!(free(".env"), ".env (2)");
    }
}
