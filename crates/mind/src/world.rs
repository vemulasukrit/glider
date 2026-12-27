//! The only place that looks at the PC. It never changes anything.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use glider_core::{Hands, Scene};

use crate::attempt::{By, Met, Need};
use crate::cause;
use crate::check::{Check, Found, on_screen};

mod files;
mod pc;

/// Nobody at the gate waits longer than this for one answer.
const PROBE: Duration = Duration::from_millis(3);
/// A check of the goal may take up to 200 ms.
const CHECK: Duration = Duration::from_millis(180);
/// An answer that came too late is good for whoever asks next, but not for long.
const STALE: Duration = Duration::from_secs(10);
/// A program does not change its version while it runs.
const VERSION: Duration = Duration::from_secs(300);
/// More questions than this at once mean that a drive hangs. Then there are no new ones.
const MOST_AT_ONCE: usize = 16;

pub trait World: Send + Sync {
    /// Within 5 ms. What takes longer is looked up in the background and is `NotKnown` until then.
    fn probe(&self, n: &Need) -> Met;
    /// May take up to 200 ms. `ItemsDone` and `UserSays` are answered by the goal, not here.
    fn check(&self, c: &Check, scene: &Scene) -> Found;
    fn version(&self, app: &str) -> Option<String>;
    fn now(&self) -> SystemTime;
    fn load(&self) -> Load;
    /// The front window, for a goal that waits for something on the screen. May take a second. None = cannot be read.
    fn scene(&self) -> Option<Scene> {
        None
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Load {
    pub free_mb: u64,
    /// 0 to 1.
    pub cpu: f32,
    /// Percent. None = no battery.
    pub battery: Option<u8>,
    pub plugged: bool,
}

fn open<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Answers that are looked up on another thread, so that a sleeping drive never holds up a step.
struct Desk<T> {
    inside: Mutex<Inside<T>>,
    bell: Condvar,
}

struct Inside<T> {
    known: HashMap<String, (T, Instant)>,
    /// Since when each question is being looked up.
    busy: HashMap<String, Instant>,
}

/// Takes a question off the list, also when looking it up went wrong.
struct Asking<T: Clone + Send + 'static> {
    desk: Arc<Desk<T>>,
    question: String,
}

impl<T: Clone + Send + 'static> Drop for Asking<T> {
    fn drop(&mut self) {
        open(&self.desk.inside).busy.remove(&self.question);
        self.desk.bell.notify_all();
    }
}

impl<T: Clone + Send + 'static> Desk<T> {
    fn new() -> Arc<Desk<T>> {
        Arc::new(Desk { inside: Mutex::new(Inside { known: HashMap::new(), busy: HashMap::new() }), bell: Condvar::new() })
    }

    /// An answer younger than `young` is taken as it is. Else it is looked up, and whoever asks waits at most
    /// `wait` for it. None = it takes longer.
    fn ask(self: &Arc<Self>, question: &str, wait: Duration, young: Duration, look: impl FnOnce() -> T + Send + 'static) -> Option<T> {
        let asked = Instant::now();
        let mut inside = open(&self.inside);
        if let Some((answer, at)) = inside.known.get(question)
            && at.elapsed() < young
        {
            return Some(answer.clone());
        }
        // Whoever waited for this one before has waited in vain, so a sleeping drive costs each step nothing.
        let hangs = wait <= PROBE && inside.busy.get(question).is_some_and(|since| since.elapsed() > PROBE);
        let wait = if hangs { Duration::ZERO } else { wait };
        if !inside.busy.contains_key(question) {
            if inside.busy.len() >= MOST_AT_ONCE {
                return None;
            }
            inside.busy.insert(question.to_string(), asked);
            inside.known.retain(|_, (_, at)| at.elapsed() < VERSION);
            let asking = Asking { desk: self.clone(), question: question.to_string() };
            let work = move || {
                let answer = look();
                open(&asking.desk.inside).known.insert(asking.question.clone(), (answer, Instant::now()));
            };
            // If there is no thread to be had, `Asking` is dropped and the question is free again.
            drop(inside);
            std::thread::Builder::new().name("glider-look".into()).spawn(work).ok()?;
            inside = open(&self.inside);
        }
        let is_waiting = |inside: &mut Inside<T>| inside.busy.contains_key(question);
        let (inside, _) = self.bell.wait_timeout_while(inside, wait.saturating_sub(asked.elapsed()), is_waiting).unwrap_or_else(PoisonError::into_inner);
        inside.known.get(question).filter(|(_, at)| *at >= asked || at.elapsed() < STALE).map(|(answer, _)| answer.clone())
    }
}

/// The real PC.
pub struct PcWorld {
    hands: Arc<dyn Hands>,
    needs: Arc<Desk<Met>>,
    checks: Arc<Desk<Found>>,
    versions: Arc<Desk<Option<String>>>,
    /// How each file was when a check asked about it for the first time.
    first: Mutex<HashMap<PathBuf, Option<files::Stamp>>>,
    cpu: Mutex<pc::Times>,
}

impl PcWorld {
    pub fn new(hands: Arc<dyn Hands>) -> PcWorld {
        PcWorld { hands, needs: Desk::new(), checks: Desk::new(), versions: Desk::new(), first: Mutex::default(), cpu: Mutex::new(pc::times()) }
    }

    /// Asks at once on a drive in this PC, else in the background.
    fn look_at(&self, path: PathBuf, need: &Need, look: fn(&Path) -> Met) -> Met {
        if pc::is_built_in(&path) {
            return look(&path);
        }
        self.needs.ask(&format!("{need:?}"), PROBE, Duration::ZERO, move || look(&path)).unwrap_or(Met::NotKnown)
    }

    fn right(&self, what: &str, by: By, need: &Need) -> Met {
        if let Some(path) = pc::full_path(what) {
            let look = match by {
                By::Account => pc::account_may_write,
                By::Glider => pc::glider_may_write,
            };
            return self.look_at(path, need, look);
        }
        if what.is_empty() || what.contains(['.', '/', '"']) {
            // Nobody can ask a website for its reasons.
            return Met::NotKnown;
        }
        let (hands, app) = (self.hands.clone(), what.to_string());
        let look = move || {
            let windows = hands.windows();
            let mut its = windows.iter().filter(|w| w.app == app).peekable();
            match its.peek() {
                None => Met::NotKnown,
                Some(_) => met(pc::is_admin() || !its.any(|w| w.admin)),
            }
        };
        self.needs.ask(&format!("{need:?}"), PROBE, Duration::from_secs(1), look).unwrap_or(Met::NotKnown)
    }

    fn offers(&self, app: &str) -> Met {
        let Some((name, version)) = app.split_once('@') else { return Met::NotKnown };
        // The version is all that can be seen. What the program really can do shows only when it is asked.
        self.version(name).map_or(Met::NotKnown, |now| met(now != version))
    }

    fn file_changed(&self, file: &Path) -> Found {
        let now = files::stamp(file);
        let first = *open(&self.first).entry(file.to_path_buf()).or_insert(now);
        match (first, now) {
            (_, None) => Found::No("the file is not there".into()),
            (first, Some(_)) if first == now => Found::No("it is as it was at the first look".into()),
            _ => Found::Yes("it has changed".into()),
        }
    }

    /// Slow looks go on in the background, and the next one who asks gets the answer.
    fn look_up(&self, question: String, young: Duration, look: impl FnOnce() -> Found + Send + 'static) -> Found {
        self.checks.ask(&question, CHECK, young, look).unwrap_or_else(|| Found::CannotTell("it is still being read, ask again in a moment".into()))
    }
}

fn met(is: bool) -> Met {
    if is { Met::Yes } else { Met::No }
}

impl World for PcWorld {
    fn probe(&self, n: &Need) -> Met {
        let path = |what: &str| pc::full_path(what);
        match n {
            Need::Right { what, by } => self.right(what, *by, n),
            Need::There(what) => path(what).map_or(Met::NotKnown, |p| self.look_at(p, n, pc::is_there)),
            Need::Free(file) => path(&file.to_string_lossy()).map_or(Met::NotKnown, |p| self.look_at(p, n, pc::is_free)),
            Need::Space(drive) => path(&format!("{drive}\\")).map_or(Met::NotKnown, |p| self.look_at(p, n, pc::has_space)),
            Need::Program(name) => {
                let name = name.clone();
                self.needs.ask(&format!("{n:?}"), PROBE, Duration::from_secs(2), move || pc::has_program(&name)).unwrap_or(Met::NotKnown)
            }
            Need::Network(host) => {
                if !pc::has_route() {
                    return Met::No;
                }
                let host = host.clone();
                self.needs.ask(&format!("{n:?}"), PROBE, Duration::from_secs(2), move || pc::is_known_host(&host)).unwrap_or(Met::NotKnown)
            }
            Need::Offers { app, .. } => self.offers(app),
            // The screen, the user or time answer these.
            Need::Time | Need::Enabled(_) | Need::Front(_) | Need::Filled(_) | Need::SignedIn(_) | Need::Yes(_) | Need::Limit(_) | Need::Wording | Need::NotKnown => Met::NotKnown,
        }
    }

    fn check(&self, c: &Check, scene: &Scene) -> Found {
        match c {
            Check::Screen(cond) => return on_screen(cond, scene),
            Check::All(all) => return Found::all(all.iter().map(|one| self.check(one, scene)).collect()),
            Check::ItemsDone | Check::UserSays => return Found::CannotTell("this is not on the PC".into()),
            _ => {}
        }
        if let Check::Command { line, says } = c {
            // Read from a file or a card it may be older than the rule in `check.rs`, so it is judged again.
            if glider_tools::risk::command(line).is_some() {
                return Found::CannotTell("this command could change something, so it is not run as a check".into());
            }
            let (line, says) = (line.clone(), says.clone());
            return self.look_up(c.to_string(), Duration::ZERO, move || files::command(&line, &says));
        }
        let Some(file) = files::file_of(c) else { return Found::CannotTell("nobody can look there".into()) };
        let Some(path) = pc::full_path(&file.to_string_lossy()) else { return Found::CannotTell("the check needs the full path, like D:\\folder\\file".into()) };
        if matches!(c, Check::FileChanged(_)) && pc::is_built_in(&path) {
            return self.file_changed(&path);
        }
        // A file that is still the same has the same answer.
        let is_same = pc::is_built_in(&path) && matches!(c, Check::Measure { .. } | Check::Rows { .. });
        let (question, young) = if is_same { (format!("{c} {:?}", files::stamp(&path)), VERSION) } else { (c.to_string(), Duration::ZERO) };
        let check = c.clone();
        self.look_up(question, young, move || files::look(&check, &path))
    }

    fn version(&self, app: &str) -> Option<String> {
        if app.is_empty() {
            return None;
        }
        let (hands, name) = (self.hands.clone(), app.to_string());
        let look = move || {
            let pid = hands.windows().into_iter().find(|w| w.app == name)?.pid;
            pc::version_of(&pc::program_of(pid)?)
        };
        self.versions.ask(app, PROBE, VERSION, look).flatten()
    }

    fn scene(&self) -> Option<Scene> {
        self.hands.read(&glider_core::Read { window: None, find: None, limit: 0 }).ok()
    }

    fn now(&self) -> SystemTime {
        SystemTime::now()
    }

    fn load(&self) -> Load {
        let (battery, plugged) = pc::power();
        let (mut last, now) = (open(&self.cpu), pc::times());
        let cpu = now.busy_since(*last);
        *last = now;
        Load { free_mb: pc::free_mb(), cpu, battery, plugged }
    }
}

/// The folder that has to be asked about a file that is not there yet.
fn nearest(path: &Path) -> Option<&Path> {
    path.ancestors().find(|p| p.exists())
}

/// Used by the tests of the parts too: a need for a real path.
#[cfg(test)]
fn right(path: &Path, by: By) -> Need {
    Need::Right { what: crate::fold::path(&path.to_string_lossy()), by }
}

/// What a proven wall would be for a need, asked of the real PC. For tools that show it to people.
pub fn wall(world: &dyn World, need: &Need) -> Option<Need> {
    let (need, sure) = cause::proven(need, &|n| world.probe(n));
    (sure == crate::attempt::Sure::Proven).then_some(need)
}

#[cfg(test)]
mod tests;
