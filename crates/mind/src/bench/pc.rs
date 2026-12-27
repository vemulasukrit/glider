//! The pretend PC: windows, files, rights, programs, commands, mail, a network and a clock.
//!
//! It knows the truth. Every step is written down with the reason why it could not work, if there was
//! one, and nobody but the bench may read that list. The mind only sees what a real PC would show.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use glider_core::{Area, Can, Item, Kind, Scene, WindowInfo};

use super::dice::Dice;

/// 24 December 2026, 10:00 in India.
const START: u64 = 1_798_086_600;

/// Lower case, backslashes, no quotes: how this PC compares paths. Written apart from `fold::path`,
/// so that a mistake there cannot hide here.
pub fn norm(path: &str) -> String {
    let path = path.trim().trim_matches('"').replace('/', "\\").to_lowercase();
    path.trim_end_matches('\\').to_string()
}

pub fn folder_of(path: &str) -> &str {
    path.rsplit_once('\\').map_or("", |(folder, _)| folder)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct File {
    pub text: String,
    pub read_only: bool,
    /// Another program has it open until then.
    pub busy_until: u64,
    pub changed: u64,
}

/// Who may not write into a folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shut {
    /// This account has no right.
    Everyone,
    /// Windows keeps unknown programs out; Word and Excel may write.
    OnlyGlider,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    Glider,
    App,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mail {
    pub to: String,
    pub text: String,
    pub at: u64,
}

/// What happens in the pretend world.
#[derive(Clone, Debug, PartialEq)]
pub enum Fx {
    /// A program or Glider writes a file. It may be refused.
    Write { path: String, text: String },
    /// A program adds a line to a file. Twice is one too many.
    Append { path: String, line: String },
    /// The window shows these words, in place of the last ones.
    Words(String),
    /// Another window opens in front.
    Open(Window),
    Close,
    /// Sends what the fields To, Subject and Body hold, and empties them.
    Mail,
    /// The same, but the window never says so and keeps the text.
    MailInSilence,
    /// Puts text into a field of this window, by name.
    Put { field: String, text: String },
    /// Counts something up in the title: "Page 3".
    NextPage,
    Rename { from: String, to: String },
    All(Vec<Fx>),
}

/// How a control, a key or a command behaves.
#[derive(Clone, Debug, PartialEq)]
pub enum Does {
    /// Nothing, ever.
    Dead,
    Now(Fx),
    Late { ms: u64, fx: Fx },
    /// Works with this chance each time.
    Flaky { p: f64, fx: Fx },
    /// Does nothing until this field is filled in. No message either, as in many programs.
    WhenFilled { field: String, fx: Fx },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Window {
    pub hwnd: isize,
    pub app: String,
    pub title: String,
    pub items: Vec<Item>,
    /// By the number of the control.
    pub does: BTreeMap<u32, Does>,
    pub keys: BTreeMap<String, Does>,
    /// A clock, an advert and a progress bar that move while nobody acts.
    pub restless: bool,
    /// Says little about itself.
    pub thin: bool,
}

impl Window {
    pub fn new(app: &str, title: &str) -> Window {
        Window { app: app.into(), title: title.into(), ..Window::default() }
    }

    fn add(mut self, kind: Kind, name: &str, can: Can, does: Option<Does>) -> Window {
        let n = self.items.len() as i32;
        // Real numbers are given when the window opens. Until then the place in the list is enough.
        let item = Item {
            id: self.items.len() as u32,
            kind,
            name: name.into(),
            value: matches!(kind, Kind::Edit | Kind::Combo | Kind::Document).then(String::new),
            area: Area::new(20 + (n % 3) * 210, 60 + (n / 3) * 40, 200, 30),
            can,
            on: (kind == Kind::Check).then_some(false),
            enabled: true,
            ..Item::default()
        };
        if let Some(does) = does {
            self.does.insert(item.id, does);
        }
        self.items.push(item);
        self
    }

    pub fn button(self, name: &str, does: Does) -> Window {
        self.add(Kind::Button, name, Can { press: true, ..Can::default() }, Some(does))
    }
    pub fn menu(self, name: &str, does: Does) -> Window {
        self.add(Kind::MenuItem, name, Can { press: true, ..Can::default() }, Some(does))
    }
    pub fn field(self, name: &str) -> Window {
        self.add(Kind::Edit, name, Can { fill: true, ..Can::default() }, None)
    }
    pub fn check(self, name: &str) -> Window {
        self.add(Kind::Check, name, Can { toggle: true, ..Can::default() }, None)
    }
    pub fn text(self, words: &str) -> Window {
        self.add(Kind::Text, words, Can::default(), None)
    }
    pub fn key(mut self, combo: &str, does: Does) -> Window {
        self.keys.insert(combo.into(), does);
        self
    }
    pub fn grey(mut self) -> Window {
        if let Some(last) = self.items.last_mut() {
            last.enabled = false;
        }
        self
    }
    pub fn restless(mut self) -> Window {
        self.restless = true;
        self
    }
}

/// One step, and what the world knows about it.
#[derive(Clone, Debug, PartialEq)]
pub struct Did {
    pub at: u64,
    pub what: String,
    /// Why it could not work: "dead 4711/2", "right c:\program files". None = it did something, or bad luck.
    pub futile: Option<String>,
    /// The reason goes away by itself, so asking again later is no mistake.
    pub passing: bool,
    /// The step names the place it fails at, so code could have known.
    pub named: bool,
}

/// Why something was refused.
#[derive(Clone, Debug, PartialEq)]
pub struct No {
    pub cause: String,
    pub says: String,
    pub passing: bool,
}

pub struct Inside {
    ms: u64,
    pub dice: Dice,
    pub files: BTreeMap<String, File>,
    pub shut: BTreeMap<String, Shut>,
    pub free_space: bool,
    /// Name and version.
    pub programs: BTreeMap<String, String>,
    /// The last one is in front.
    pub windows: Vec<Window>,
    pub mails: Vec<Mail>,
    /// The sent folder shows a mail only after this time.
    pub offline_until: u64,
    pub limit_until: u64,
    /// By the exact text.
    pub commands: BTreeMap<String, Command>,
    pub pages: BTreeMap<String, String>,
    pub did: Vec<Did>,
    /// Texts that were typed into fields, by number of the control: how often work was done again.
    pub filled: BTreeMap<u32, u32>,
    /// Errors of the files tool carry Windows' number. Off = as the tool speaks today.
    pub numbers: bool,
    /// Half of all PCs show clocks, adverts and progress bars in their restless windows. On the others
    /// nothing moves by itself.
    pub lively: bool,
    pending: Vec<(u64, isize, Fx)>,
    next: u32,
}

/// A command line this PC knows.
#[derive(Clone, Debug, PartialEq)]
pub struct Command {
    /// The program it needs. Empty = always there.
    pub program: String,
    /// The answer, or the exact error of a wrong command.
    pub answer: Result<String, String>,
    pub fx: Option<Fx>,
    pub who: Who,
}

type Clock = Box<dyn Fn() -> u64 + Send + Sync>;

pub struct Pc {
    inside: Mutex<Inside>,
    /// The clock of a test that runs the real brain. It is added to our own.
    outer: Mutex<Option<Clock>>,
}

impl Pc {
    pub fn new(seed: u64) -> Arc<Pc> {
        let mut dice = Dice::new(seed, "pc");
        let (numbers, lively) = (dice.chance(0.5), dice.chance(0.5));
        let inside = Inside {
            ms: 0,
            dice,
            files: BTreeMap::new(),
            shut: BTreeMap::new(),
            free_space: true,
            programs: BTreeMap::new(),
            windows: Vec::new(),
            mails: Vec::new(),
            offline_until: 0,
            limit_until: 0,
            commands: BTreeMap::new(),
            pages: BTreeMap::new(),
            did: Vec::new(),
            filled: BTreeMap::new(),
            numbers,
            lively,
            pending: Vec::new(),
            next: 10,
        };
        Arc::new(Pc { inside: Mutex::new(inside), outer: Mutex::new(None) })
    }

    /// Everything, after all effects that are due have happened.
    pub fn inside(&self) -> MutexGuard<'_, Inside> {
        let outer = self.outer.lock().unwrap_or_else(PoisonError::into_inner).as_ref().map_or(0, |clock| clock());
        let mut inside = self.inside.lock().unwrap_or_else(PoisonError::into_inner);
        inside.ms = inside.ms.max(outer);
        inside.settle();
        inside
    }

    /// Time comes from somewhere else from now on, in milliseconds.
    pub fn follow(&self, clock: impl Fn() -> u64 + Send + Sync + 'static) {
        *self.outer.lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(clock));
    }

    pub fn pass(&self, ms: u64) {
        let mut inside = self.inside();
        inside.ms += ms;
        inside.settle();
    }

    pub fn ms(&self) -> u64 {
        self.inside().ms
    }

    pub fn seconds(&self) -> f64 {
        self.ms() as f64 / 1000.0
    }

    pub fn wall(&self) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(START) + Duration::from_millis(self.ms())
    }

    pub fn scene(&self) -> Scene {
        self.inside().scene()
    }

    pub fn open(&self, w: Window) -> isize {
        self.inside().open(w)
    }

    pub fn file(&self, path: &str, text: &str) {
        let mut inside = self.inside();
        let changed = inside.ms;
        inside.files.insert(norm(path), File { text: text.into(), changed, ..File::default() });
    }

    pub fn has_file(&self, path: &str) -> bool {
        self.inside().files.contains_key(&norm(path))
    }

    pub fn command(&self, line: &str, c: Command) {
        self.inside().commands.insert(line.into(), c);
    }

    /// Everything the world wrote down since the last call.
    pub fn take_did(&self) -> Vec<Did> {
        std::mem::take(&mut self.inside().did)
    }
}

impl Command {
    pub fn ok(answer: &str, fx: Fx) -> Command {
        Command { program: String::new(), answer: Ok(answer.into()), fx: Some(fx), who: Who::Glider }
    }
    /// Only answers.
    pub fn says(answer: &str) -> Command {
        Command { program: String::new(), answer: Ok(answer.into()), fx: None, who: Who::Glider }
    }
    pub fn wrong(error: &str) -> Command {
        Command { program: String::new(), answer: Err(error.into()), fx: None, who: Who::Glider }
    }
    /// Another program does the work, with that program's rights.
    pub fn by(mut self, program: &str) -> Command {
        (self.program, self.who) = (program.into(), Who::App);
        self
    }
}

impl Inside {
    pub fn ms(&self) -> u64 {
        self.ms
    }

    /// Lets everything happen that is due.
    fn settle(&mut self) {
        while let Some(at) = self.pending.iter().position(|(at, ..)| *at <= self.ms) {
            let (_, hwnd, fx) = self.pending.remove(at);
            if let Err(no) = self.run(hwnd, &fx, Who::App) {
                self.words(hwnd, &no.says);
            }
        }
    }

    pub fn open(&mut self, mut w: Window) -> isize {
        let first = self.next;
        self.next += w.items.len() as u32 + 3;
        for item in &mut w.items {
            item.id += first;
        }
        w.does = w.does.into_iter().map(|(id, does)| (id + first, does)).collect();
        w.hwnd = self.next as isize * 100;
        let hwnd = w.hwnd;
        self.windows.push(w);
        hwnd
    }

    pub fn front(&mut self) -> Option<&mut Window> {
        self.windows.last_mut()
    }

    fn window(&mut self, hwnd: isize) -> Option<&mut Window> {
        self.windows.iter_mut().find(|w| w.hwnd == hwnd)
    }

    pub fn item(&self, id: u32) -> Option<&Item> {
        self.windows.iter().flat_map(|w| &w.items).find(|i| i.id == id)
    }

    /// The value of a field of the front window, by its name.
    pub fn value(&self, field: &str) -> String {
        let items = self.windows.iter().rev().flat_map(|w| &w.items);
        items.into_iter().find(|i| i.name == field && i.value.is_some()).and_then(|i| i.value.clone()).unwrap_or_default()
    }

    /// What code can read: the front window with its restless parts, and the names of the others.
    pub fn scene(&self) -> Scene {
        let info = |w: &Window, front: bool| WindowInfo {
            hwnd: w.hwnd,
            title: w.title.clone(),
            app: w.app.clone(),
            pid: 4,
            area: Area::new(0, 0, 1200, 800),
            front,
            ..WindowInfo::default()
        };
        let Some((front, others)) = self.windows.split_last() else { return Scene::default() };
        let mut items = front.items.clone();
        if front.restless && self.lively {
            items.extend(self.restless_items(front));
        }
        Scene {
            window: Some(info(front, true)),
            others: others.iter().rev().map(|w| info(w, false)).collect(),
            items,
            thin: front.thin,
            ..Scene::default()
        }
    }

    /// The clock moves every second, the advert every seven, the bar with every reading that is later.
    fn restless_items(&self, w: &Window) -> [Item; 3] {
        const ADVERTS: [&str; 5] = ["Try the new plan", "Two for one today", "Learn faster", "Sale ends soon", "Meet the team"];
        let s = self.ms / 1000;
        let item = |n: u32, kind: Kind, name: String, value: Option<String>| Item {
            id: 1_000_000 + w.hwnd as u32 + n,
            kind,
            name,
            value,
            area: Area::new(700, 700 + n as i32 * 20, 300, 18),
            enabled: true,
            ..Item::default()
        };
        [
            item(0, Kind::Text, format!("{}:{:02}:{:02}", 10 + s / 3600 % 14, s / 60 % 60, s % 60), None),
            item(1, Kind::Text, ADVERTS[(s / 7 % 5) as usize].into(), None),
            item(2, Kind::Progress, "Syncing".into(), Some(format!("{}%", s * 3 % 100))),
        ]
    }

    // ------------------------------------------------------------ what steps do

    pub fn note(&mut self, what: impl Into<String>, no: Option<&No>, named: bool) {
        let did = Did { at: self.ms, what: what.into(), futile: no.map(|n| n.cause.clone()), passing: no.is_some_and(|n| n.passing), named };
        self.did.push(did);
    }

    /// Presses a control of any window. `Err` = nothing was sent.
    pub fn press(&mut self, id: u32) -> Result<(), No> {
        let Some(at) = self.windows.iter().position(|w| w.items.iter().any(|i| i.id == id)) else {
            // Clocks and adverts can be pressed too, and do nothing.
            return Err(No { cause: format!("gone {id}"), says: format!("control {id} is gone"), passing: false });
        };
        let hwnd = self.windows[at].hwnd;
        let item = self.windows[at].items.iter().find(|i| i.id == id).cloned().unwrap_or_default();
        if !item.enabled {
            return Err(No { cause: format!("grey {id}"), says: format!("\"{}\" is greyed out", item.name), passing: false });
        }
        if item.can.fill {
            self.focus(id);
            self.note(format!("focus {}", item.name), None, false);
            return Ok(());
        }
        if item.can.toggle {
            self.toggle(id, None);
            self.note(format!("toggle {}", item.name), None, false);
            return Ok(());
        }
        let does = self.windows[at].does.get(&id).cloned().unwrap_or(Does::Dead);
        self.behave(hwnd, &format!("press {}", item.name), &format!("{id}"), &does);
        Ok(())
    }

    pub fn keys(&mut self, combo: &str) {
        let Some(front) = self.windows.last() else { return };
        let (hwnd, does) = (front.hwnd, front.keys.get(combo).cloned().unwrap_or(Does::Dead));
        self.behave(hwnd, &format!("key {combo}"), combo, &does);
    }

    fn behave(&mut self, hwnd: isize, what: &str, thing: &str, does: &Does) {
        let dead = |why: &str| No { cause: format!("{why} {hwnd}/{thing}"), says: String::new(), passing: false };
        let fx = match does {
            Does::Dead => return self.note(what, Some(&dead("dead")), false),
            Does::WhenFilled { field, .. } if self.value(field).trim().is_empty() => return self.note(what, Some(&dead("unfilled")), false),
            // Bad luck is no reason: the next one may work.
            Does::Flaky { p, .. } if !self.dice.chance(*p) => return self.note(format!("{what} (bad luck)"), None, false),
            Does::Late { ms, fx } => {
                self.pending.push((self.ms + ms, hwnd, fx.clone()));
                return self.note(what, None, false);
            }
            Does::Now(fx) | Does::Flaky { fx, .. } | Does::WhenFilled { fx, .. } => fx.clone(),
        };
        let done = self.run(hwnd, &fx, Who::App);
        self.note(what, done.as_ref().err(), false);
        if let Err(no) = done {
            // A program tells its trouble in its own window.
            self.words(hwnd, &no.says);
        }
    }

    fn focus(&mut self, id: u32) {
        for item in self.windows.iter_mut().flat_map(|w| &mut w.items) {
            item.focused = item.id == id;
        }
    }

    pub fn toggle(&mut self, id: u32, to: Option<bool>) -> bool {
        let Some(item) = self.windows.iter_mut().flat_map(|w| &mut w.items).find(|i| i.id == id && i.can.toggle) else { return false };
        item.on = Some(to.unwrap_or(item.on != Some(true)));
        true
    }

    /// Fills a field. False = there is none.
    pub fn fill(&mut self, id: u32, text: &str, replace: bool) -> bool {
        let Some(item) = self.windows.iter_mut().flat_map(|w| &mut w.items).find(|i| i.id == id && i.can.fill) else { return false };
        let old = item.value.take().unwrap_or_default();
        item.value = Some(if replace { text.to_string() } else { old + text });
        if !text.is_empty() {
            *self.filled.entry(id).or_default() += 1;
        }
        self.focus(id);
        true
    }

    /// Types where the cursor is.
    pub fn type_here(&mut self, text: &str) -> bool {
        let focused = self.windows.last().and_then(|w| w.items.iter().find(|i| i.focused)).map(|i| i.id);
        focused.is_some_and(|id| self.fill(id, text, false))
    }

    /// Shows words in a window, in place of the ones before.
    fn words(&mut self, hwnd: isize, words: &str) {
        let (id, area) = (hwnd as u32 + 90_000, Area::new(20, 760, 600, 20));
        let Some(w) = self.window(hwnd) else { return };
        w.items.retain(|i| i.id != id);
        w.items.push(Item { id, kind: Kind::Text, name: words.into(), area, enabled: true, ..Item::default() });
    }

    pub fn run(&mut self, hwnd: isize, fx: &Fx, who: Who) -> Result<(), No> {
        match fx {
            Fx::Write { path, text } => self.write(path, text, who)?,
            Fx::Append { path, line } => {
                let old = self.files.get(&norm(path)).map(|f| f.text.clone()).unwrap_or_default();
                self.write(path, &format!("{old}{line}\n"), who)?;
            }
            Fx::Words(words) => self.words(hwnd, words),
            Fx::Open(w) => {
                self.open(w.clone());
            }
            Fx::Close => self.windows.retain(|w| w.hwnd != hwnd),
            Fx::Mail => {
                self.mail();
                for field in ["To", "Subject", "Body"] {
                    self.put(hwnd, field, "");
                }
                self.words(hwnd, "Message sent");
            }
            Fx::MailInSilence => self.mail(),
            Fx::Put { field, text } => self.put(hwnd, field, text),
            Fx::NextPage => {
                if let Some(w) = self.window(hwnd) {
                    let next = |n: &str| n.parse::<u32>().ok().map(|n| (n + 1).to_string());
                    // "Page 1 of 40" in the title.
                    if let Some((n, rest)) = w.title.strip_prefix("Page ").and_then(|t| t.split_once(' '))
                        && let Some(n) = next(n)
                    {
                        w.title = format!("Page {n} {rest}");
                    }
                    let page = w.items.iter_mut().find(|i| i.name.starts_with("Page "));
                    if let Some(page) = page {
                        let n: u32 = page.name.split(' ').nth(1).and_then(|n| n.parse().ok()).unwrap_or(0);
                        page.name = format!("Page {} of the report", n + 1);
                    }
                }
            }
            Fx::Rename { from, to } => {
                if let Some(item) = self.window(hwnd).and_then(|w| w.items.iter_mut().find(|i| i.name == *from)) {
                    item.name.clone_from(to);
                }
            }
            Fx::All(all) => all.iter().try_for_each(|one| self.run(hwnd, one, who))?,
        }
        Ok(())
    }

    fn put(&mut self, hwnd: isize, field: &str, text: &str) {
        if let Some(item) = self.window(hwnd).and_then(|w| w.items.iter_mut().find(|i| i.name == field && i.value.is_some())) {
            item.value = Some(text.into());
        }
    }

    fn mail(&mut self) {
        let mail = Mail { to: self.value("To"), text: format!("{}\n{}", self.value("Subject"), self.value("Body")), at: self.ms };
        self.mails.push(mail);
    }

    // ------------------------------------------------------------ files

    /// Which folder above a path is closed to somebody.
    pub fn shut_out(&self, path: &str, who: Who) -> Option<(String, Shut)> {
        let path = norm(path);
        let inside = |folder: &str| path == folder || path.strip_prefix(folder).is_some_and(|rest| rest.starts_with('\\'));
        self.shut.iter().find(|(folder, shut)| inside(folder) && (**shut == Shut::Everyone || who == Who::Glider)).map(|(f, s)| (f.clone(), *s))
    }

    fn denied(&self, cause: String, path: &str, number: u16, plain: &str, passing: bool) -> No {
        let name = path.rsplit('\\').next().unwrap_or(path);
        let end = if self.numbers { format!(" (error {number})") } else { String::new() };
        No { cause, says: format!("{name}: {plain}{end}"), passing }
    }

    pub fn write(&mut self, path: &str, text: &str, who: Who) -> Result<(), No> {
        let key = norm(path);
        if let Some((folder, shut)) = self.shut_out(&key, who) {
            let cause = if shut == Shut::Everyone { "right" } else { "glider only" };
            return Err(self.denied(format!("{cause} {folder}"), path, 5, "Windows does not allow it.", false));
        }
        if !self.free_space {
            return Err(self.denied("space".into(), path, 112, "The disk is full.", false));
        }
        self.may_touch(path)?;
        let changed = self.ms;
        self.files.insert(key, File { text: text.into(), changed, ..File::default() });
        Ok(())
    }

    fn may_touch(&self, path: &str) -> Result<(), No> {
        let key = norm(path);
        match self.files.get(&key) {
            Some(f) if f.read_only => Err(self.denied(format!("read only {key}"), path, 5, "Windows does not allow it.", false)),
            Some(f) if f.busy_until > self.ms => Err(self.denied(format!("busy {key}"), path, 32, "Another program has it open.", true)),
            _ => Ok(()),
        }
    }

    pub fn delete(&mut self, path: &str) -> Result<(), No> {
        let key = norm(path);
        if !self.files.contains_key(&key) {
            return Err(self.denied(format!("not there {key}"), path, 2, "It is not there.", false));
        }
        self.may_touch(path)?;
        self.files.remove(&key);
        Ok(())
    }

    pub fn read(&self, path: &str) -> Result<String, No> {
        let key = norm(path);
        let found = self.files.get(&key).map(|f| f.text.clone());
        found.ok_or_else(|| self.denied(format!("not there {key}"), path, 2, "It is not there.", false))
    }

    /// Names of the files right in a folder.
    pub fn list(&self, folder: &str) -> Vec<String> {
        let folder = norm(folder);
        self.files.keys().filter(|f| folder_of(f) == folder).filter_map(|f| f.rsplit('\\').next()).map(String::from).collect()
    }

    // ------------------------------------------------------------ commands and pages

    pub fn command(&mut self, line: &str) -> Result<String, No> {
        let Some(c) = self.commands.get(line.trim()).cloned() else {
            let word = line.split_whitespace().next().unwrap_or_default();
            let says = format!("It ended with code 1.\n{word} : The term '{word}' is not recognized as the name of a cmdlet, function, script file, or operable program.");
            return Err(No { cause: format!("wording {line}"), says, passing: false });
        };
        if !c.program.is_empty() && !self.programs.contains_key(&c.program) {
            let says = format!("It ended with code 1.\n{} is not installed. Class not registered (0x80040154).", c.program);
            return Err(No { cause: format!("no program {}", c.program), says, passing: false });
        }
        let answer = c.answer.map_err(|error| No { cause: format!("wording {line}"), says: format!("It ended with code 1.\n{error}"), passing: false })?;
        if let Some(fx) = &c.fx {
            let hwnd = self.windows.last().map_or(0, |w| w.hwnd);
            self.run(hwnd, fx, c.who).map_err(|no| {
                let says = match (&no.cause, fx) {
                    // PowerShell has its own words for a closed folder.
                    (cause, Fx::Write { path, .. }) if !cause.starts_with("busy") && cause != "space" => {
                        format!("It ended with code 1.\nAccess to the path '{path}' is denied.")
                    }
                    _ => format!("It ended with code 1.\n{}", no.says),
                };
                No { says, ..no }
            })?;
        }
        Ok(if answer.is_empty() { "Done. It printed nothing.".into() } else { format!("Done.\n{answer}") })
    }

    pub fn page(&mut self, address: &str) -> Result<String, No> {
        let host = address.split("://").nth(1).unwrap_or(address).split('/').next().unwrap_or_default().to_string();
        if self.offline_until > self.ms {
            let says = format!("The remote name could not be resolved: '{host}'");
            return Err(No { cause: format!("network {host}"), says, passing: true });
        }
        let text = self.pages.get(address).cloned();
        text.ok_or_else(|| No { cause: format!("not there {address}"), says: format!("{address} answered with HTTP 404 (Not Found)"), passing: false })
    }
}

#[test]
fn the_world_keeps_its_own_laws() {
    let pc = Pc::new(1);
    pc.inside().lively = true;
    let save = |ms| Does::Late { ms, fx: Fx::Write { path: r"D:\out\a.txt".into(), text: "x".into() } };
    pc.open(Window::new("notes", "Notes").button("Save", save(3_000)).button("Export", Does::Dead).field("Date").restless());
    let id = |name: &str| pc.scene().items.iter().find(|i| i.name == name).map(|i| i.id).unwrap();
    // The number first: one line must not ask for the world twice, or it waits for itself.
    let (save_id, export_id) = (id("Save"), id("Export"));
    pc.inside().press(save_id).unwrap();
    assert!(!pc.has_file("d:/OUT/a.txt"), "a slow button is slow");
    pc.pass(3_000);
    assert!(pc.has_file("d:/OUT/a.txt"));
    pc.inside().press(export_id).unwrap();
    assert!(pc.take_did()[1].futile.as_deref().unwrap().starts_with("dead"));
    // Rights: one folder for everybody, one only for Glider.
    pc.inside().shut.extend([(norm(r"C:\Program Files"), Shut::Everyone), (norm(r"D:\Safe"), Shut::OnlyGlider)]);
    let mut inside = pc.inside();
    assert!(inside.write(r"C:\Program Files\a\b.txt", "", Who::App).is_err() && inside.write(r"C:\Program Files (x86)\b.txt", "", Who::App).is_ok());
    assert!(inside.write(r"D:\Safe\b.txt", "", Who::Glider).is_err() && inside.write(r"D:\Safe\b.txt", "", Who::App).is_ok());
    assert!(inside.command("rm x").is_err());
    drop(inside);
    let one = pc.scene();
    pc.pass(8_000);
    let two = pc.scene();
    assert_eq!(one.items.len(), two.items.len());
    assert_eq!(one.items.iter().zip(&two.items).filter(|(a, b)| a != b).count(), 3, "clock, advert and bar moved");
}
