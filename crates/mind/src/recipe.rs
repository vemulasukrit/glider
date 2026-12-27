//! Proven ways for jobs that come again, and the guides (MIND.md 2.6). The rules are pure; `Recipes`
//! keeps the files.
//!
//! Two runs of the same job that code has proven make a recipe. What was different between them, and stands
//! in the user's words, becomes a slot. A recipe never does more than its steps, and each step is checked.

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use glider_brain::lines::{Line, On, read_line};

use crate::cards::{Card, Text, read, write};
use crate::find::{Doc, DocKind, mentions, words_of};
use crate::fold;
use crate::private::found;
use crate::when;

/// Wins until a recipe runs without a model, and losses in a row until it rests.
const TRUST: u32 = 3;
const REST: u32 = 2;
/// More slots than this mean that two jobs are not the same.
const SLOTS: usize = 4;
/// Most letters of what the user puts into a slot.
const VALUE: usize = 120;
/// Runs that wait for a second one.
const WAITING: usize = 200;
/// Between a step and its check in the file.
const EXPECT: &str = "   expect ";
const ONCE: &str = "first-runs.md";
/// The folder in `recipes` for what the user deleted.
const DELETED: &str = "deleted";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RecipeState {
    /// Two proven runs. A hint for the model.
    #[default]
    Draft,
    /// Three. Runs without a model, each step checked.
    Trusted,
    /// Failed twice in a row.
    Resting,
}

/// One line of the brain's language and its check. Both may hold `{slots}`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RecipeStep {
    pub line: String,
    pub check: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recipe {
    pub id: String,
    pub title: String,
    /// With version, as `attempt::Try` has it: "excel 16".
    pub app: String,
    /// Ways to ask for it, with `{slots}`.
    pub say: Vec<String>,
    pub needs: Vec<String>,
    pub steps: Vec<RecipeStep>,
    pub state: RecipeState,
    pub wins: u32,
    pub losses: u32,
    /// Losses since the last win.
    pub in_a_row: u32,
    /// The usual time of a run. 0 = nobody measured it.
    pub seconds: f32,
    pub logs: Vec<String>,
}

/// A task that ended proven. Steps without a check make it useless for a recipe.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Run {
    pub said: String,
    pub app: String,
    pub needs: Vec<String>,
    pub steps: Vec<RecipeStep>,
    /// How long it took. 0 = not known.
    pub seconds: f32,
    pub log: String,
}

/// A recipe that fits a request, with its slots filled in.
#[derive(Clone, Debug, PartialEq)]
pub struct Match {
    pub id: String,
    /// False = the words are only alike: a hint, never a run.
    pub exact: bool,
    pub state: RecipeState,
    pub steps: Vec<RecipeStep>,
}

pub struct Recipes {
    folder: PathBuf,
    all: Vec<Recipe>,
    files: HashMap<String, PathBuf>,
    /// Proven runs that have no second one yet.
    once: Vec<Run>,
    highest: u32,
}

impl Recipes {
    /// Reads `recipes\*.md`. The texts name files that could not be read.
    pub fn open(home: &Path) -> (Recipes, Vec<String>) {
        let mut out = Recipes { folder: home.join("recipes"), all: Vec::new(), files: HashMap::new(), once: Vec::new(), highest: 0 };
        let mut trouble = Vec::new();
        let entries = std::fs::read_dir(&out.folder).into_iter().flatten().flatten().map(|e| e.path());
        let mut paths: Vec<PathBuf> = entries.filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("md"))).collect();
        paths.sort();
        for path in paths {
            let text = std::fs::read(&path).ok().and_then(|bytes| crate::cards::decode(&bytes)).map(|text| read(&text));
            if path.file_name().is_some_and(|n| n == ONCE) {
                out.once = text.unwrap_or_default().cards.iter().filter_map(run_of).collect();
                continue;
            }
            match text.as_ref().and_then(|text| recipe_of(text.cards.first()?)) {
                Some(recipe) => out.take(recipe, path),
                None => trouble.push(format!("recipe {}", path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default())),
            }
        }
        (out, trouble)
    }

    /// A copied file has the number of the other one, so it gets a new number.
    fn take(&mut self, mut recipe: Recipe, path: PathBuf) {
        let number = recipe.id.strip_prefix("c-").and_then(|n| n.parse().ok()).unwrap_or(0);
        self.highest = self.highest.max(number);
        if number == 0 || self.files.contains_key(&recipe.id) {
            recipe.id = self.next_id();
        }
        self.files.insert(recipe.id.clone(), path);
        self.all.push(recipe);
    }

    fn next_id(&mut self) -> String {
        self.highest += 1;
        format!("c-{}", self.highest)
    }

    pub fn fitting(&self, said: &str) -> Option<Match> {
        let request = request(said);
        if request.is_empty() {
            return None;
        }
        let awake = || self.all.iter().filter(|r| r.state != RecipeState::Resting);
        let exact = awake().flat_map(|r| r.say.iter().filter_map(|say| fill(r, say, &request)));
        // The trusted one, then the one whose words leave the least open.
        let best = exact.max_by_key(|(recipe, open, _)| (recipe.state == RecipeState::Trusted, std::cmp::Reverse(*open), recipe.wins));
        if let Some((recipe, _, steps)) = best {
            return Some(Match { id: recipe.id.clone(), exact: true, state: recipe.state, steps });
        }
        let near = awake().filter_map(|r| Some((likeness(r, &request)?, r))).max_by_key(|(shared, r)| (*shared, r.wins));
        near.map(|(_, recipe)| Match { id: recipe.id.clone(), exact: false, state: recipe.state, steps: recipe.steps.clone() })
    }

    /// A proven run. The second one with the same steps makes a draft; gives its id.
    pub fn learn(&mut self, run: Run, now: SystemTime) -> std::io::Result<Option<String>> {
        if !is_usable(&run) {
            return Ok(None);
        }
        let known = self.all.iter().enumerate().find_map(|(n, recipe)| Some((n, slots_of(recipe, &run)?)));
        if let Some((n, slots)) = known {
            let recipe = &mut self.all[n];
            if recipe.logs.contains(&run.log) && !run.log.is_empty() {
                return Ok(None);
            }
            // Another way to ask for the same thing.
            let say = with_slots(&request(&run.said), &slots, Form::Said);
            if !recipe.say.contains(&say) {
                recipe.say.push(say);
            }
            if recipe.state == RecipeState::Resting {
                recipe.state = RecipeState::Draft;
            }
            recipe.app = run.app;
            recipe.seconds = usual(recipe.seconds, run.seconds);
            keep_log(recipe, run.log);
            let id = recipe.id.clone();
            self.ended(&id, true)?;
            return Ok(Some(id));
        }
        if self.once.iter().any(|old| old.log == run.log && !run.log.is_empty()) {
            return Ok(None);
        }
        if let Some((n, mut recipe)) = self.once.iter().enumerate().find_map(|(n, old)| Some((n, join(old, &run)?))) {
            recipe.id = self.next_id();
            self.once.remove(n);
            let path = self.free_file(&recipe);
            let id = recipe.id.clone();
            self.files.insert(id.clone(), path);
            self.all.push(recipe);
            self.save(&id)?;
            self.save_once(now)?;
            return Ok(Some(id));
        }
        self.once.push(run);
        let old = self.once.len().saturating_sub(WAITING);
        self.once.drain(..old);
        self.save_once(now)?;
        Ok(None)
    }

    /// A run of a recipe ended. Moves it between draft, trusted and resting.
    pub fn ended(&mut self, id: &str, won: bool) -> std::io::Result<()> {
        let Some(recipe) = self.all.iter_mut().find(|r| r.id == id) else { return Ok(()) };
        if won {
            recipe.wins += 1;
            recipe.in_a_row = 0;
            recipe.state = if recipe.wins >= TRUST { RecipeState::Trusted } else { RecipeState::Draft };
        } else {
            recipe.losses += 1;
            recipe.in_a_row += 1;
            if recipe.in_a_row >= REST {
                recipe.state = RecipeState::Resting;
            }
        }
        self.save(id)
    }

    /// A run of the recipe took so long.
    pub fn took(&mut self, id: &str, seconds: f32) -> std::io::Result<()> {
        let Some(recipe) = self.all.iter_mut().find(|r| r.id == id) else { return Ok(()) };
        recipe.seconds = usual(recipe.seconds, seconds);
        self.save(id)
    }

    /// The program has another version now: trusted ones become drafts until one run has passed.
    pub fn new_version(&mut self, app: &str) {
        let mut changed = Vec::new();
        for recipe in &mut self.all {
            if program(&recipe.app) == program(app) && !recipe.app.eq_ignore_ascii_case(app.trim()) {
                recipe.app = app.trim().to_string();
                if recipe.state == RecipeState::Trusted {
                    recipe.state = RecipeState::Draft;
                }
                changed.push(recipe.id.clone());
            }
        }
        for id in changed {
            // Not written: after a restart the recipe runs once with its old trust, and each step is checked anyway.
            let _ = self.save(&id);
        }
    }

    /// Deletes recipes that hold one of these words. Gives how many.
    pub fn forget(&mut self, words: &[String]) -> std::io::Result<u32> {
        let holds = |text: &str| words.iter().any(|w| mentions(text, w));
        let gone: Vec<String> = self.all.iter().filter(|r| holds(&card_of(r).whole())).map(|r| r.id.clone()).collect();
        for id in &gone {
            if let Some(path) = self.files.get(id) {
                remove(path)?;
            }
            self.drop_from_list(id);
        }
        for path in self.set_aside() {
            // Bytes that are no text cannot be looked through, so they go as well.
            let text = std::fs::read(&path).ok().and_then(|bytes| crate::cards::decode(&bytes));
            if text.is_none_or(|text| holds(&text)) {
                remove(&path)?;
            }
        }
        let before = self.once.len();
        self.once.retain(|run| !holds(&card_of_run(run, "").whole()));
        if self.once.len() < before {
            self.save_once(SystemTime::now())?;
        }
        Ok(gone.len() as u32)
    }

    /// The user deleted it on the page. Its file goes into `recipes\deleted`, from where he can take it
    /// back. Only `forget` deletes for good.
    pub fn delete(&mut self, id: &str) -> std::io::Result<()> {
        if let Some(path) = self.files.get(id).filter(|p| p.exists()) {
            let folder = self.folder.join(DELETED);
            std::fs::create_dir_all(&folder)?;
            let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let name = |n: u32| folder.join(if n == 1 { format!("{stem}.md") } else { format!("{stem}-{n}.md") });
            let free = (1..=99).map(name).find(|p| !p.exists()).unwrap_or_else(|| name(99));
            std::fs::rename(path, free)?;
        }
        self.drop_from_list(id);
        Ok(())
    }

    fn drop_from_list(&mut self, id: &str) {
        self.files.remove(id);
        self.all.retain(|r| r.id != id);
    }

    fn set_aside(&self) -> Vec<PathBuf> {
        std::fs::read_dir(self.folder.join(DELETED)).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_file()).collect()
    }

    pub fn all(&self) -> &[Recipe] {
        &self.all
    }

    /// One document for each recipe, for the index.
    pub fn docs(&self, now: SystemTime) -> Vec<Doc> {
        let doc = |r: &Recipe| Doc {
            id: r.id.clone(),
            kind: DocKind::Recipe,
            key: String::new(),
            place: r.app.clone(),
            aim: r.say.join("; "),
            rest: r.needs.join("; "),
            at: now,
            checked: r.state == RecipeState::Trusted,
        };
        self.all.iter().filter(|r| r.state != RecipeState::Resting).map(doc).collect()
    }

    fn save(&self, id: &str) -> std::io::Result<()> {
        let (Some(recipe), Some(path)) = (self.all.iter().find(|r| r.id == id), self.files.get(id)) else { return Ok(()) };
        let mut card = card_of(recipe);
        card.lines.push(("sum".into(), sum(&card)));
        let top = "# You may change this. Then Glider tries it once together with the model before it trusts it again.\n";
        glider_core::paths::save(path, write(&Text { top: top.into(), cards: vec![card], broken: Vec::new() }).as_bytes())
    }

    fn save_once(&self, now: SystemTime) -> std::io::Result<()> {
        let day = when::day(now, when::offset(now));
        let cards = self.once.iter().map(|run| card_of_run(run, &day)).collect();
        let top = "# Jobs that were done once. The second time they become a recipe.\n";
        glider_core::paths::save(&self.folder.join(ONCE), write(&Text { top: top.into(), cards, broken: Vec::new() }).as_bytes())
    }

    /// `excel-export-as-pdf.md`
    fn free_file(&self, recipe: &Recipe) -> PathBuf {
        let bare = next_slot(&recipe.title).map_or(recipe.title.clone(), |_| literals(&recipe.title).join(" "));
        let words: Vec<String> = format!("{} {bare}", program(&recipe.app)).to_lowercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect();
        let name: String = words.join("-").chars().take(48).collect();
        let name = if name.is_empty() { "recipe" } else { name.trim_end_matches('-') };
        let path = |n: u32| self.folder.join(if n == 1 { format!("{name}.md") } else { format!("{name}-{n}.md") });
        (1..).map(path).find(|p| !p.exists() && !self.files.values().any(|f| f == p)).unwrap_or_else(|| path(1))
    }
}

fn remove(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// One slow run does not change the usual time much.
fn usual(old: f32, new: f32) -> f32 {
    let is_time = |s: f32| s.is_finite() && s > 0.0;
    match (is_time(old), is_time(new)) {
        (true, true) => (old * 3.0 + new) / 4.0,
        (false, true) => new,
        _ => old,
    }
}

fn with_time(card: Card, seconds: f32) -> Card {
    if seconds > 0.0 { card.with("seconds", format!("{seconds:.1}")) } else { card }
}

fn time_of(card: &Card) -> f32 {
    card.get("seconds").and_then(|s| s.parse().ok()).filter(|s: &f32| s.is_finite() && *s > 0.0).unwrap_or(0.0)
}

fn keep_log(recipe: &mut Recipe, log: String) {
    if !log.is_empty() {
        recipe.logs.push(log);
        let old = recipe.logs.len().saturating_sub(5);
        recipe.logs.drain(..old);
    }
}

// ---------------------------------------------------------------- files

fn card_of(r: &Recipe) -> Card {
    let state = match r.state {
        RecipeState::Draft => "draft",
        RecipeState::Trusted => "trusted",
        RecipeState::Resting => "resting",
    };
    let mut card = Card::new(&r.id, &r.title).with("app", &r.app);
    card = r.say.iter().fold(card, |card, say| card.with("say", say));
    card = r.needs.iter().fold(card, |card, need| card.with("needs", need));
    card = with_steps(card, &r.steps);
    card = card.with("state", format!("{state}, {} wins, {} losses, {} in a row", r.wins, r.losses, r.in_a_row));
    card = with_time(card, r.seconds);
    r.logs.iter().fold(card, |card, log| card.with("log", log))
}

fn with_steps(card: Card, steps: &[RecipeStep]) -> Card {
    steps.iter().enumerate().fold(card, |card, (n, step)| card.with(&(n + 1).to_string(), format!("{}{EXPECT}{}", step.line, step.check)))
}

fn steps_of(card: &Card) -> Option<Vec<RecipeStep>> {
    let numbered = card.lines.iter().filter(|(name, _)| !name.is_empty() && name.chars().all(|c| c.is_ascii_digit()));
    let steps: Option<Vec<RecipeStep>> = numbered
        .map(|(_, text)| {
            let (line, check) = text.rsplit_once(EXPECT)?;
            Some(RecipeStep { line: line.trim().into(), check: check.trim().into() }).filter(|s| !s.line.is_empty() && !s.check.is_empty())
        })
        .collect();
    steps.filter(|s| !s.is_empty())
}

fn recipe_of(card: &Card) -> Option<Recipe> {
    let all = |name: &str| card.all(name).filter(|v| !v.is_empty()).map(str::to_string).collect::<Vec<_>>();
    let counts: Vec<u32> = card.get("state")?.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok()).collect();
    let count = |n: usize| counts.get(n).copied().unwrap_or(0);
    let state = match card.get("state")?.split(',').next()?.trim() {
        "trusted" => RecipeState::Trusted,
        "resting" => RecipeState::Resting,
        _ => RecipeState::Draft,
    };
    // Somebody changed the file. Whoever it was, it does not run by itself before a run has passed.
    let is_ours = card.get("sum").is_some_and(|s| s == sum(card));
    let state = if is_ours || state == RecipeState::Resting { state } else { RecipeState::Draft };
    let (say, steps) = (all("say"), steps_of(card)?);
    let is_complete = !say.is_empty() && steps.iter().all(|s| can_replay(&s.line));
    is_complete.then(|| Recipe {
        id: card.id.clone(),
        title: card.head.clone(),
        app: card.get("app").unwrap_or_default().into(),
        say,
        needs: all("needs"),
        steps,
        state,
        wins: count(0),
        losses: count(1),
        in_a_row: count(2),
        seconds: time_of(card),
        logs: all("log"),
    })
}

/// A number for everything on the card but the sum itself.
fn sum(card: &Card) -> String {
    let mut print = fold::Print::default();
    print.add(&card.head);
    for (name, value) in card.lines.iter().filter(|(name, _)| !name.eq_ignore_ascii_case("sum")) {
        print.add(name).add(value.trim());
    }
    format!("{:016x}", print.0)
}

fn card_of_run(run: &Run, day: &str) -> Card {
    let card = Card::new("run", day).with("app", &run.app).with("say", &run.said);
    let card = run.needs.iter().fold(card, |card, need| card.with("needs", need));
    with_time(with_steps(card, &run.steps), run.seconds).with("log", &run.log)
}

fn run_of(card: &Card) -> Option<Run> {
    let text = |name: &str| card.get(name).unwrap_or_default().to_string();
    Some(Run { said: text("say"), app: text("app"), needs: card.all("needs").map(String::from).collect(), steps: steps_of(card)?, seconds: time_of(card), log: text("log") })
}

// ---------------------------------------------------------------- what can be a recipe

fn is_usable(run: &Run) -> bool {
    let texts = run.steps.iter().flat_map(|s| [&s.line, &s.check]).chain([&run.said]).chain(&run.needs);
    let is_plain = |text: &String| !text.contains(char::is_control) && next_slot(text).is_none() && found(text).is_none();
    let checked = run.steps.iter().all(|s| !s.check.trim().is_empty() && can_replay(&s.line));
    !run.steps.is_empty() && checked && !request(&run.said).is_empty() && texts.into_iter().all(is_plain)
}

/// Only lines that mean the same on another day: by name and never by number or place, and no line that
/// needs a model behind it.
fn can_replay(line: &str) -> bool {
    fn is_named(on: &On) -> bool {
        matches!(on, On::Name { .. } | On::It)
    }
    fn fits(line: &Line) -> bool {
        match line {
            Line::Careful(line) => fits(line),
            Line::Press { on, .. } | Line::Set { on, .. } | Line::Choose { on, .. } | Line::Toggle { on, .. } => is_named(on),
            Line::Drag { path, .. } => path.iter().all(is_named),
            Line::Scroll { on, .. } => on.as_ref().is_none_or(is_named),
            Line::Each { step, .. } => fits(step),
            Line::Until { step, .. } => step.as_ref().is_none_or(|step| fits(step)),
            Line::Type { .. } | Line::Key { .. } | Line::Open { .. } | Line::Window { .. } | Line::Use { .. } => true,
            _ => false,
        }
    }
    read_line(line).is_ok_and(|line| fits(&line))
}

// ---------------------------------------------------------------- slots

/// Where a text stands. A value is written differently in each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Form {
    /// Inside quotes, where a backslash and a quote need a backslash before them.
    Line,
    Check,
    Said,
}

type Slots = BTreeMap<String, String>;

/// The next `{slot}` in a text. JSON and scripts are full of braces, but none holds just one small word.
fn next_slot(text: &str) -> Option<(Range<usize>, &str)> {
    text.match_indices('{').find_map(|(at, _)| {
        let name = &text[at + 1..at + text[at..].find('}')?];
        let is_name = name.starts_with(|c: char| c.is_ascii_lowercase()) && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
        (is_name && name.len() <= 24).then(|| (at..at + name.len() + 2, name))
    })
}

/// The texts between the slots.
fn literals(mut text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    while let Some((at, _)) = next_slot(text) {
        out.push(&text[..at.start]);
        text = &text[at.end..];
    }
    out.push(text);
    out
}

fn escape(value: &str, form: Form) -> String {
    if form == Form::Line { value.replace('\\', "\\\\").replace('"', "\\\"") } else { value.to_string() }
}

fn unescape(value: &str, form: Form) -> String {
    if form == Form::Line { value.replace("\\\\", "\\").replace("\\\"", "\"") } else { value.to_string() }
}

/// Reads the values of the slots out of a text. A slot that comes twice must have the same value twice.
fn bind(template: &str, text: &str, form: Form, slots: &mut Slots) -> bool {
    let Some((at, name)) = next_slot(template) else { return template.eq_ignore_ascii_case(text) };
    let Some(start) = text.get(..at.start).filter(|start| start.eq_ignore_ascii_case(&template[..at.start])).map(str::len) else { return false };
    let (rest, after) = (&template[at.end..], &text[start..]);
    let ends = after.char_indices().map(|(n, c)| n + c.len_utf8()).take(VALUE);
    for end in ends {
        let value = unescape(&after[..end], form);
        if value.starts_with(' ') || value.ends_with(' ') || slots.get(name).is_some_and(|known| !known.eq_ignore_ascii_case(&value)) {
            continue;
        }
        let mut tried = slots.clone();
        tried.entry(name.to_string()).or_insert(value);
        if bind(rest, &after[end..], form, &mut tried) {
            *slots = tried;
            return true;
        }
    }
    false
}

/// Puts values into a text.
fn put_in(template: &str, slots: &Slots, form: Form) -> Option<String> {
    let (mut out, mut rest) = (String::new(), template);
    while let Some((at, name)) = next_slot(rest) {
        out += &rest[..at.start];
        out += &escape(slots.get(name)?, form);
        rest = &rest[at.end..];
    }
    Some(out + rest)
}

/// Puts slots in place of their values, the longest value first.
fn with_slots(text: &str, slots: &Slots, form: Form) -> String {
    let mut all: Vec<(&String, String)> = slots.iter().map(|(name, value)| (name, escape(value, form))).collect();
    all.sort_by_key(|(_, value)| std::cmp::Reverse(value.len()));
    let mut out = text.to_string();
    for (name, value) in all {
        let mut from = 0;
        while let Some(at) = place_of(&out[from..], &value).map(|at| at + from) {
            out.replace_range(at..at + value.len(), &format!("{{{name}}}"));
            from = at + name.len() + 2;
        }
    }
    out
}

/// Where a value stands as whole words, whatever the size of its letters.
fn place_of(text: &str, value: &str) -> Option<usize> {
    if value.is_empty() {
        return None;
    }
    let is_free = |c: Option<char>| !c.is_some_and(char::is_alphanumeric);
    text.char_indices().map(|(at, _)| at).find(|at| {
        text.get(*at..at + value.len()).is_some_and(|there| there.eq_ignore_ascii_case(value))
            && is_free(text[..*at].chars().next_back())
            && is_free(text[at + value.len()..].chars().next())
    })
}

/// A request without what people say for politeness, with single spaces.
fn request(said: &str) -> String {
    const POLITE: [&str; 14] = ["please", "hey", "hi", "glider", "okay", "ok", "now", "thanks", "thank", "you", "can", "could", "again", "so"];
    let mark = |c: char| matches!(c, '.' | ',' | '!' | '?' | ';' | '…');
    let words: Vec<&str> = said.split_whitespace().map(|w| w.trim_end_matches(mark)).filter(|w| !w.is_empty()).collect();
    let is_polite = |w: &&&str| POLITE.contains(&w.to_lowercase().as_str());
    let start = words.iter().take_while(is_polite).count();
    let end = words.len() - words[start..].iter().rev().take_while(is_polite).count();
    words[start..end].join(" ")
}

/// The steps for a request, and how many letters the slots took. None = it does not fit.
fn fill<'a>(recipe: &'a Recipe, say: &str, request: &str) -> Option<(&'a Recipe, usize, Vec<RecipeStep>)> {
    let mut slots = Slots::new();
    if !bind(say, request, Form::Said, &mut slots) || slots.values().any(|v| v.contains(['{', '}']) || v.contains(char::is_control)) {
        return None;
    }
    let open = slots.values().map(String::len).sum();
    for value in slots.values_mut() {
        let bare = ["the ", "my ", "our "].iter().find(|w| value.get(..w.len()).is_some_and(|v| v.eq_ignore_ascii_case(w))).map_or(0, |w| w.len());
        value.replace_range(..bare, "");
    }
    let step = |s: &RecipeStep| Some(RecipeStep { line: put_in(&s.line, &slots, Form::Line)?, check: put_in(&s.check, &slots, Form::Check)? });
    let steps: Option<Vec<RecipeStep>> = recipe.steps.iter().map(step).collect();
    // The same kind of line must come out, or the user's words have broken it.
    let is_whole = |(made, template): (&RecipeStep, &RecipeStep)| {
        let kind = |line: &str| read_line(line).ok().map(|line| std::mem::discriminant(&line));
        kind(&made.line).is_some() && kind(&made.line) == kind(&template.line)
    };
    steps.filter(|steps| steps.iter().zip(&recipe.steps).all(is_whole)).map(|steps| (recipe, open, steps))
}

/// How many words a request shares with a recipe, if it is most of them.
fn likeness(recipe: &Recipe, request: &str) -> Option<usize> {
    let asked = words_of(request);
    let share = |say: &String| {
        let words = words_of(&literals(say).join(" "));
        let shared = words.iter().filter(|w| asked.contains(w)).count();
        (shared >= 2 && shared * 4 >= words.len() * 3).then_some(shared)
    };
    recipe.say.iter().filter_map(share).max()
}

/// The values of the slots if a run did exactly what a recipe does, and the user said them.
fn slots_of(recipe: &Recipe, run: &Run) -> Option<Slots> {
    if recipe.steps.len() != run.steps.len() || program(&recipe.app) != program(&run.app) {
        return None;
    }
    let mut slots = Slots::new();
    let fits = recipe.steps.iter().zip(&run.steps).all(|(r, s)| bind(&r.line, &s.line, Form::Line, &mut slots) && bind(&r.check, &s.check, Form::Check, &mut slots));
    (fits && slots.values().all(|v| place_of(&run.said, v).is_some())).then_some(slots)
}

// ---------------------------------------------------------------- two runs make a recipe

struct Pair {
    first: String,
    second: String,
    name: String,
}

fn join(a: &Run, b: &Run) -> Option<Recipe> {
    if a.steps.len() != b.steps.len() || program(&a.app) != program(&b.app) {
        return None;
    }
    let saids = (request(&a.said), request(&b.said));
    let mut pairs: Vec<Pair> = Vec::new();
    let mut steps = Vec::new();
    for (x, y) in a.steps.iter().zip(&b.steps) {
        let line = generalise(&x.line, &y.line, Form::Line, &saids, &mut pairs)?;
        let check = generalise(&x.check, &y.check, Form::Check, &saids, &mut pairs)?;
        steps.push(RecipeStep { line, check });
    }
    let slots = |of: fn(&Pair) -> &String| -> Slots { pairs.iter().map(|p| (p.name.clone(), of(p).clone())).collect() };
    let mut say = vec![with_slots(&saids.0, &slots(|p| &p.first), Form::Said), with_slots(&saids.1, &slots(|p| &p.second), Form::Said)];
    say.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    // A request that is nothing but a slot would fit everything.
    let is_open = |say: &String| literals(say).iter().all(|text| !text.contains(char::is_alphanumeric));
    if say.iter().any(is_open) || !say.iter().all(|s| pairs.iter().all(|p| s.contains(&format!("{{{}}}", p.name)))) {
        return None;
    }
    let mut needs: Vec<String> = b.needs.iter().map(|n| with_slots(n, &slots(|p| &p.second), Form::Check)).collect();
    needs.dedup();
    let mut recipe = Recipe { title: say[0].clone(), app: b.app.clone(), say, needs, steps, wins: 2, seconds: usual(a.seconds, b.seconds), ..Recipe::default() };
    keep_log(&mut recipe, a.log.clone());
    keep_log(&mut recipe, b.log.clone());
    Some(recipe)
}

/// One text for both. What differs must stand in the user's words of both runs, else these are two
/// different jobs.
fn generalise(a: &str, b: &str, form: Form, saids: &(String, String), pairs: &mut Vec<Pair>) -> Option<String> {
    let mut out = String::new();
    for piece in differences(a, b)? {
        let (first, second) = match piece {
            Piece::Same(text) => {
                out += text;
                continue;
            }
            Piece::Other(first, second) => (unescape(&first, form), unescape(&second, form)),
        };
        // Outside quotes only a number cannot change what the line does.
        let is_quoted = out.replace("\\\\", "").replace("\\\"", "").matches('"').count() % 2 == 1;
        let is_number = |v: &str| v.chars().all(|c| c.is_ascii_digit());
        if first.is_empty() || second.is_empty() || !(is_quoted || (is_number(&first) && is_number(&second))) {
            return None;
        }
        let known = pairs.iter().find(|p| p.first == first || p.second == second);
        let name = match known {
            Some(p) if p.first == first && p.second == second => p.name.clone(),
            Some(_) => return None,
            None => {
                let places = (place_of(&saids.0, &first)?, place_of(&saids.1, &second)?);
                let name = slot_name((&first, &second), (&saids.0[places.0 + first.len()..], &saids.1[places.1 + second.len()..]), &saids.0[..places.0]);
                let name = (1..).map(|n| if n == 1 { name.clone() } else { format!("{name}{n}") }).find(|n| pairs.iter().all(|p| p.name != *n))?;
                pairs.push(Pair { first, second, name: name.clone() });
                name
            }
        };
        if pairs.len() > SLOTS {
            return None;
        }
        out += &format!("{{{name}}}");
    }
    Some(out)
}

/// A name that a person understands: "the budget *sheet*" gives `sheet`.
fn slot_name(values: (&str, &str), after: (&str, &str), before: &str) -> String {
    let both = |f: fn(&str) -> bool| f(values.0) && f(values.1);
    if both(|v| v.contains('@')) {
        return "address".into();
    }
    if both(fold::is_path) {
        return "file".into();
    }
    if both(|v| v.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | ':' | '-' | '/'))) {
        return "number".into();
    }
    let next = |text: &str| text.strip_prefix(' ').and_then(|t| t.split(' ').next()).unwrap_or_default().to_lowercase();
    let word = next(after.0);
    let is_thing = word.len() >= 3 && word.chars().all(|c| c.is_ascii_lowercase()) && !words_of(&word).is_empty() && !matches!(word.as_str(), "into" | "tomorrow" | "today");
    if is_thing && word == next(after.1) {
        return word.chars().take(20).collect();
    }
    if before.trim_end().to_lowercase().ends_with(" to") { "person".into() } else { "thing".into() }
}

enum Piece<'a> {
    Same(&'a str),
    Other(String, String),
}

/// Two texts side by side, word by word. None = they are too long to compare.
fn differences<'a>(a: &'a str, b: &str) -> Option<Vec<Piece<'a>>> {
    if a == b {
        return Some(vec![Piece::Same(a)]);
    }
    let (x, y) = (tokens(a), tokens(b));
    if x.len() * y.len() > 1_000_000 {
        return None;
    }
    // The longest common row of words, from the end, so that it can be walked from the start.
    let mut long = vec![vec![0_u32; y.len() + 1]; x.len() + 1];
    for i in (0..x.len()).rev() {
        for j in (0..y.len()).rev() {
            long[i][j] = if x[i] == y[j] { long[i + 1][j + 1] + 1 } else { long[i + 1][j].max(long[i][j + 1]) };
        }
    }
    let (mut out, mut i, mut j) = (Vec::new(), 0, 0);
    let (mut left, mut right) = (String::new(), String::new());
    while i < x.len() || j < y.len() {
        if i < x.len() && j < y.len() && x[i] == y[j] {
            if !left.is_empty() || !right.is_empty() {
                out.push(Piece::Other(std::mem::take(&mut left), std::mem::take(&mut right)));
            }
            out.push(Piece::Same(x[i]));
            (i, j) = (i + 1, j + 1);
        } else if j == y.len() || (i < x.len() && long[i + 1][j] >= long[i][j + 1]) {
            left += x[i];
            i += 1;
        } else {
            right += y[j];
            j += 1;
        }
    }
    if !left.is_empty() || !right.is_empty() {
        out.push(Piece::Other(left, right));
    }
    Some(out)
}

/// Words and single signs.
fn tokens(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut before = false;
    for (at, c) in text.char_indices() {
        let is_word = c.is_alphanumeric();
        if at > start && !(is_word && before) {
            out.push(&text[start..at]);
            start = at;
        }
        before = is_word;
    }
    out.push(&text[start..]);
    out.retain(|t| !t.is_empty());
    out
}

// ---------------------------------------------------------------- programs and guides

/// One short name for all names of a program: "word" for `winword` and "Microsoft Word 16.0".
pub fn program(name: &str) -> String {
    const NAMES: &[(&str, &[&str])] = &[
        ("word", &["winword", "microsoft word", "ms word"]),
        ("excel", &["microsoft excel", "ms excel"]),
        ("powerpoint", &["powerpnt", "microsoft powerpoint"]),
        ("outlook", &["olk", "microsoft outlook", "outlook new"]),
        ("gmail", &["mail.google.com", "google mail"]),
        ("explorer", &["file explorer", "windows explorer"]),
        ("settings", &["systemsettings", "windows settings"]),
        ("edge", &["msedge", "microsoft edge"]),
        ("chrome", &["google chrome"]),
        ("paint", &["mspaint", "ms paint"]),
        ("vscode", &["code", "vs code", "visual studio code"]),
        ("freecad", &["freecadcmd"]),
        ("kicad", &["pcbnew", "eeschema", "kicad-cli"]),
        ("blender", &[]),
        ("internet explorer", &["iexplore"]),
    ];
    let small = name.trim().to_lowercase();
    let small = small.strip_suffix(".exe").unwrap_or(&small);
    let bare = small.trim_end_matches(|c: char| c.is_ascii_digit() || matches!(c, '.' | ' '));
    let bare = if bare.is_empty() { small } else { bare };
    let known = NAMES.iter().find(|(short, others)| *short == bare || others.contains(&bare));
    known.map_or_else(|| bare.to_string(), |(short, _)| (*short).to_string())
}

const GUIDES: [(&str, &str); 14] = [
    ("explorer", include_str!("../guides/explorer.md")),
    ("settings", include_str!("../guides/settings.md")),
    ("edge", include_str!("../guides/browser.md")),
    ("chrome", include_str!("../guides/browser.md")),
    ("excel", include_str!("../guides/excel.md")),
    ("word", include_str!("../guides/word.md")),
    ("powerpoint", include_str!("../guides/powerpoint.md")),
    ("outlook", include_str!("../guides/outlook.md")),
    ("gmail", include_str!("../guides/gmail.md")),
    ("paint", include_str!("../guides/paint.md")),
    ("vscode", include_str!("../guides/vscode.md")),
    ("freecad", include_str!("../guides/freecad.md")),
    ("kicad", include_str!("../guides/kicad.md")),
    ("blender", include_str!("../guides/blender.md")),
];

/// The guide for a program or a site: the user's own one first, else ours. `app` as the scene names it.
/// An own guide counts only after the user has said that it is his: a fooled model could have written it.
pub fn guide(home: &Path, app: &str) -> Option<String> {
    let name = program(app);
    let own = own_guide(home, &name).filter(|text| known_guides(home).get(&name) == Some(&fold::number(text)));
    own.or_else(|| GUIDES.iter().find(|(program, _)| *program == name).map(|(_, text)| text.replace("\r\n", "\n")))
}

/// Programs with a guide that the user names in these words, at most two. Names that are also everyday words
/// count only with a capital letter: "write a word" is not about Word.
pub fn guides_for(said: &str) -> Vec<&'static str> {
    const EVERYDAY: [&str; 6] = ["word", "paint", "settings", "edge", "explorer", "excel"];
    let words: Vec<&str> = said.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let is_named = |name: &str| words.iter().any(|w| program(w) == name && (!EVERYDAY.contains(&name) || w.starts_with(char::is_uppercase)));
    GUIDES.iter().map(|(name, _)| *name).filter(|name| is_named(name)).take(2).collect()
}

fn own_guide(home: &Path, name: &str) -> Option<String> {
    let is_name = !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.')) && !name.starts_with('.');
    let bytes = is_name.then(|| std::fs::read(home.join("guides").join(format!("{}.md", name.replace(' ', "-")))).ok())??;
    crate::cards::decode(&bytes).filter(|text| !text.trim().is_empty())
}

fn known_file(home: &Path) -> PathBuf {
    home.join("known").join("guides.md")
}

fn known_guides(home: &Path) -> BTreeMap<String, u64> {
    let text = std::fs::read(known_file(home)).ok().and_then(|bytes| crate::cards::decode(&bytes)).unwrap_or_default();
    let number = |card: &Card| Some((card.id.clone(), u64::from_str_radix(card.get("number")?, 16).ok()?));
    read(&text).cards.iter().filter_map(number).collect()
}

/// Own guides that are new or were changed since the user last said that they are his, with their numbers.
pub fn unknown_guides(home: &Path) -> Vec<(String, u64)> {
    let known = known_guides(home);
    let files = std::fs::read_dir(home.join("guides")).into_iter().flatten().flatten().map(|e| e.path());
    let names = files.filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("md"))).filter_map(|p| Some(p.file_stem()?.to_str()?.replace('-', " ")));
    let mut out: Vec<(String, u64)> = names.filter_map(|name| Some((name.clone(), fold::number(&own_guide(home, &name)?)))).filter(|(name, number)| known.get(name) != Some(number)).collect();
    out.sort();
    out
}

/// The user said that these are his.
pub fn accept_guides(home: &Path, guides: &[(String, u64)]) -> std::io::Result<()> {
    let mut known = known_guides(home);
    known.extend(guides.iter().cloned());
    let cards = known.into_iter().map(|(name, number)| Card::new(name, "").with("number", format!("{number:016x}"))).collect();
    let top = "# The guides in the folder beside this one that the user has confirmed.\n";
    glider_core::paths::save(&known_file(home), write(&Text { top: top.into(), cards, broken: Vec::new() }).as_bytes())
}

#[cfg(test)]
#[path = "recipe_tests.rs"]
mod tests;
