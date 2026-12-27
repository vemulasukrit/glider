//! The pretend PC behind the same doors as the real one: hands, eyes, tools, and the look of the mind.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use async_trait::async_trait;
use glider_brain::lines::{Cond, On, State, Where};
use glider_core::{
    Act, Approval, Area, Blocked, CallResult, Deck, Eyes, Hands, How, Item, Look, Outcome, Picture, Read, Risk, Scene, Screen, Stop, Target, Tool, WindowInfo, WindowOp,
};
use glider_tools::risk;
use serde_json::{Value, json};

use super::pc::{Inside, No, Pc, Shut, Who, folder_of, norm};
use crate::attempt::{By, Met, Need};
use crate::check::{Check, Found};
use crate::world::{Load, World};

/// The control at a spot, the smallest one if several lie there.
pub fn at_spot(scene: &Scene, x: i32, y: i32) -> Option<&Item> {
    let p = glider_core::Point::new(x, y);
    scene.items.iter().filter(|i| i.area.contains(p)).min_by_key(|i| i64::from(i.area.w) * i64::from(i.area.h))
}

fn id_of(inside: &Inside, on: Target) -> Option<u32> {
    match on {
        Target::Id(id) => Some(id),
        Target::At(p) => at_spot(&inside.scene(), p.x, p.y).map(|i| i.id),
    }
}

fn refused(no: &No) -> Outcome {
    let blocked = no.cause.starts_with("gone").then_some(Blocked::Gone);
    Outcome { ok: false, note: no.says.clone(), how: How::Direct, blocked }
}

impl Hands for Pc {
    fn read(&self, ask: &Read) -> anyhow::Result<Scene> {
        let mut scene = self.scene();
        if let Some(words) = &ask.find {
            let words = words.to_lowercase();
            scene.items.retain(|i| i.name.to_lowercase().contains(&words));
        }
        Ok(scene)
    }

    fn windows(&self) -> Vec<WindowInfo> {
        let scene = self.scene();
        scene.window.into_iter().chain(scene.others).collect()
    }

    fn locate(&self, on: Target) -> Option<Area> {
        let inside = self.inside();
        let id = id_of(&inside, on)?;
        inside.item(id).map(|i| i.area)
    }

    fn describe(&self, on: Target) -> Option<String> {
        let scene = self.scene();
        let id = id_of(&self.inside(), on)?;
        let title = scene.window.as_ref().map(|w| w.title.clone()).unwrap_or_default();
        scene.item(id).map(|i| format!("{} \"{}\"\nwindow \"{title}\"", i.kind.word(), i.name))
    }

    fn act(&self, act: &Act, stop: &Stop) -> Outcome {
        if stop.is_cancelled() {
            return Outcome::blocked(Blocked::Stopped, "stopped");
        }
        let mut pc = self.inside();
        let gone = || Outcome::blocked(Blocked::Gone, "it is gone");
        match act {
            Act::Press { on, .. } => {
                let Some(id) = id_of(&pc, *on) else {
                    // A spot in the picture where nothing is. The click is sent all the same.
                    let Target::At(p) = on else { return gone() };
                    let no = No { cause: format!("nothing there {},{}", p.x / 19, p.y / 13), says: String::new(), passing: false };
                    pc.note("press a spot", Some(&no), false);
                    return Outcome::done("pressed", How::Mouse);
                };
                match pc.press(id) {
                    Ok(()) => Outcome::done("pressed", if matches!(on, Target::At(_)) { How::Mouse } else { How::Direct }),
                    Err(no) => {
                        pc.note("press", Some(&no), true);
                        refused(&no)
                    }
                }
            }
            Act::Type { text, on: Some(on), replace, .. } => match id_of(&pc, *on) {
                Some(id) if pc.fill(id, text, *replace) => {
                    pc.note("fill", None, false);
                    Outcome::done("written", How::Direct)
                }
                _ => Outcome::failed("nothing can be written there"),
            },
            Act::Type { text, .. } => {
                if pc.type_here(text) { Outcome::done("typed", How::Keyboard) } else { Outcome::failed("no field is focused") }
            }
            Act::Keys { combo, times } => {
                for _ in 0..*times {
                    pc.keys(combo);
                }
                Outcome::done("keys sent", How::Keyboard)
            }
            Act::Toggle { on, to } => match id_of(&pc, *on) {
                Some(id) if pc.toggle(id, *to) => Outcome::done("switched", How::Direct),
                _ => Outcome::failed("it cannot be switched"),
            },
            Act::Choose { on, option } => match id_of(&pc, *on) {
                Some(id) if pc.fill(id, option, true) => Outcome::done("chosen", How::Direct),
                _ => Outcome::failed("it has no options"),
            },
            Act::Wait { ms } => {
                drop(pc);
                self.pass((*ms).into());
                Outcome::done("waited", How::Direct)
            }
            Act::Hover { .. } | Act::Drag { .. } | Act::Mouse { .. } | Act::Scroll { .. } | Act::Hold { .. } => Outcome::done("done", How::Mouse),
        }
    }

    fn window(&self, name: &str, op: WindowOp) -> Outcome {
        let mut pc = self.inside();
        let Some(at) = pc.windows.iter().rposition(|w| w.title.to_lowercase().contains(&name.to_lowercase())) else {
            return Outcome::failed(format!("there is no window \"{name}\""));
        };
        let window = pc.windows.remove(at);
        if op != WindowOp::Close {
            pc.windows.push(window);
        }
        Outcome::done("done", How::Direct)
    }

    /// A page, or a program that is installed.
    fn open(&self, what: &str) -> Outcome {
        let mut pc = self.inside();
        let result = if what.contains("://") {
            pc.page(what).map(|text| {
                let title = text.lines().next().unwrap_or_default().to_string();
                let mut page = super::pc::Window::new("chrome", &title);
                for line in text.lines() {
                    page = page.text(line);
                }
                pc.open(page);
            })
        } else if pc.programs.contains_key(&what.to_lowercase()) {
            pc.open(super::pc::Window::new(&what.to_lowercase(), what));
            Ok(())
        } else {
            Err(No { cause: format!("no program {}", what.to_lowercase()), says: format!("{what} was not found on this PC"), passing: false })
        };
        pc.note(format!("open {what}"), result.as_ref().err(), true);
        match result {
            Ok(()) => Outcome::done("opened", How::Direct),
            Err(no) => refused(&no),
        }
    }

    fn private_areas(&self) -> Vec<Area> {
        Vec::new()
    }
}

impl Eyes for Pc {
    /// A picture without pixels: its fingerprint is all that the bench needs.
    fn look(&self, _: &Look) -> anyhow::Result<Picture> {
        let text = self.scene().text(None);
        Ok(Picture { w: 1200, h: 800, covers: Area::new(0, 0, 1200, 800), bytes: Arc::from([]), mime: "image/jpeg", print: crate::fold::number(&text) })
    }
    fn settle(&self, quiet: Duration, _: Duration) -> bool {
        self.pass(quiet.as_millis() as u64);
        true
    }
    fn screens(&self) -> Vec<Screen> {
        Vec::new()
    }
}

/// Files, commands and expert programs of the pretend PC.
pub struct PcTools(pub Arc<Pc>);

fn answer(result: Result<String, No>) -> CallResult {
    match result {
        Ok(text) => CallResult { text, ..CallResult::default() },
        Err(no) => CallResult { text: no.says, failed: true, ..CallResult::default() },
    }
}

fn first_path(input: &Value) -> String {
    let paths = &input["paths"];
    paths.as_str().or_else(|| paths[0].as_str()).unwrap_or_default().to_string()
}

impl PcTools {
    fn files(pc: &mut Inside, input: &Value) -> Result<String, No> {
        let path = first_path(input);
        match input["do"].as_str().unwrap_or_default() {
            "write" => pc.write(&path, input["text"].as_str().unwrap_or_default(), Who::Glider).map(|()| format!("Written: {path}")),
            "read" => pc.read(&path),
            "recycle" | "delete" => pc.delete(&path).map(|()| format!("In the recycle bin: {path}")),
            "list" => Ok(pc.list(&path).join("\n")),
            "copy" => {
                let text = pc.read(&path)?;
                let to = input["to"].as_str().unwrap_or_default();
                pc.write(to, &text, Who::Glider).map(|()| format!("Copied to {to}"))
            }
            other => Err(No { cause: format!("wording files {other}"), says: format!("\"{other}\" is not something this tool does. Use write, read, list, copy or recycle."), passing: false }),
        }
    }
}

#[async_trait]
impl Deck for PcTools {
    fn tools(&self) -> Vec<Tool> {
        let tool = |name: &str, about: &str| Tool { name: name.into(), about: about.into(), schema: json!({"type": "object"}) };
        vec![tool("files", "Lists, reads, writes, copies and recycles files."), tool("shell", "Runs a PowerShell command."), tool("expert", "Runs a script in a program.")]
    }

    async fn call(&self, name: &str, input: Value, _: &Stop) -> CallResult {
        // A command needs a moment.
        self.0.pass(if name == "files" { 30 } else { 400 });
        let mut pc = self.0.inside();
        let (what, result) = match name {
            "files" => (format!("files {}", input["do"].as_str().unwrap_or_default()), PcTools::files(&mut pc, &input)),
            "shell" => {
                let line = input["command"].as_str().unwrap_or_default();
                (format!("shell {line}"), pc.command(line))
            }
            "expert" => {
                let line = format!("{}: {}", input["program"].as_str().unwrap_or_default(), input["script"].as_str().unwrap_or_default());
                (format!("expert {line}"), pc.command(&line))
            }
            _ => return CallResult { text: format!("There is no tool called {name}."), failed: true, ..CallResult::default() },
        };
        pc.note(what, result.as_ref().err(), true);
        answer(result)
    }

    fn risk(&self, name: &str, input: &Value) -> Option<Approval> {
        match name {
            "shell" => {
                let line = input["command"].as_str().unwrap_or_default();
                risk::command(line).map(|r| risk::approval(r, line))
            }
            "files" if matches!(input["do"].as_str(), Some("recycle" | "delete")) => Some(risk::approval(Risk::Delete, &first_path(input))),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------- what the mind may look at

/// Whether a condition is true in a list of controls. Written apart from `check::on_screen`, because the
/// bench must not share the mistakes of what it measures.
pub fn holds(cond: &Cond, scene: &Scene) -> bool {
    let same = |a: &str, b: &str| a.trim().to_lowercase() == b.trim().to_lowercase();
    let has = |a: &str, b: &str| a.to_lowercase().contains(&b.trim().to_lowercase());
    let one = |on: &On| match on {
        On::Row(id) => scene.item(*id),
        On::Name { name, kind, .. } => scene.items.iter().find(|i| same(&i.name, name) && kind.is_none_or(|k| k == i.kind)),
        On::Spot(x, y) => at_spot(scene, *x, *y),
        On::It => None,
    };
    match cond {
        Cond::Text(words) => scene.items.iter().any(|i| has(&i.name, words) || i.value.as_deref().is_some_and(|v| has(v, words))),
        Cond::Window(title) => scene.window.as_ref().is_some_and(|w| has(&w.title, title)),
        Cond::Value(on, want) => one(on).and_then(|i| i.value.as_deref()).is_some_and(|v| same(v, want)),
        Cond::State(on, State::Gone) => one(on).is_none(),
        Cond::State(on, State::There) => one(on).is_some(),
        Cond::State(on, State::On) => one(on).is_some_and(|i| i.on == Some(true)),
        Cond::State(on, State::Off) => one(on).is_some_and(|i| i.on == Some(false)),
        Cond::State(on, State::Open) => one(on).is_some_and(|i| i.open == Some(true)),
        Cond::State(on, State::Closed) => one(on).is_some_and(|i| i.open == Some(false)),
        Cond::State(on, State::Enabled) => one(on).is_some_and(|i| i.enabled),
        Cond::Still | Cond::Changed(Where::Part(_)) => true,
        _ => false,
    }
}

fn met(is: bool) -> Met {
    if is { Met::Yes } else { Met::No }
}

fn looks_like_path(text: &str) -> bool {
    text.contains(":\\") || text.contains(":/")
}

impl Pc {
    /// The rights of a folder or a file, as Windows would tell them without changing anything.
    fn right(&self, what: &str, by: By) -> Met {
        if !looks_like_path(what) {
            return Met::NotKnown;
        }
        let pc = self.inside();
        let shut = pc.shut_out(what, Who::Glider).map(|(_, shut)| shut);
        let is_closed_file = pc.files.get(&norm(what)).is_some_and(|f| f.read_only);
        match (by, shut) {
            (_, Some(Shut::Everyone)) => Met::No,
            (By::Glider, Some(Shut::OnlyGlider)) => Met::No,
            _ => met(!is_closed_file),
        }
    }

    fn found(&self, check: &Check, scene: &Scene) -> Found {
        let pc = self.inside();
        let text = |f: &Path| pc.files.get(&norm(&f.to_string_lossy())).map(|f| f.text.clone());
        let yes = |is: bool, read: String| if is { Found::Yes(read) } else { Found::No(read) };
        let rows = |t: &str| t.lines().filter(|l| !l.trim().is_empty()).count() as u32;
        let there = |f: &Path, is: &dyn Fn(&str) -> (bool, String)| match text(f) {
            Some(text) => {
                let (is, read) = is(&text);
                yes(is, read)
            }
            None => Found::No(format!("{} is not there", f.display())),
        };
        match check {
            Check::FileExists(f) => there(f, &|_| (true, "it is there".into())),
            Check::FileChanged(f) => there(f, &|_| (pc.files.get(&norm(&f.to_string_lossy())).is_some_and(|f| f.changed > 0), "looked at its date".into())),
            Check::FileHas(f, words) => there(f, &|t| (t.contains(words.as_str()), format!("it holds {} letters", t.len()))),
            Check::FileAtLeast(f, n) => there(f, &|t| (t.len() as u64 >= *n, format!("{} bytes", t.len()))),
            Check::Rows { file, n } => there(file, &|t| (rows(t) == *n, format!("{} rows", rows(t)))),
            Check::RowHas { file, text } => there(file, &|t| (t.lines().any(|l| l.contains(text.as_str())), format!("{} rows", rows(t)))),
            Check::FolderHas { folder, like, n } => {
                let end = like.trim_start_matches('*').to_lowercase();
                let count = pc.list(&folder.to_string_lossy()).iter().filter(|f| f.ends_with(&end)).count() as u32;
                yes(count == *n, format!("{count} files"))
            }
            Check::Screen(cond) => yes(holds(cond, scene), "looked at the screen".into()),
            Check::Command { line, says } => match (risk::command(line), pc.commands.get(line.trim())) {
                (Some(_), _) => Found::CannotTell("this command is not harmless".into()),
                (None, Some(c)) => yes(c.answer.as_ref().is_ok_and(|a| a.contains(says.as_str())), "ran it".into()),
                // `echo` says what it is told, on this PC as on any other.
                (None, None) => yes(line.starts_with("echo ") && line[5..].contains(says.as_str()), "ran it".into()),
            },
            Check::All(all) => {
                drop(pc);
                let found: Vec<Found> = all.iter().map(|c| self.found(c, scene)).collect();
                found.iter().find(|f| !f.is_yes()).cloned().unwrap_or(Found::Yes("all of them".into()))
            }
            Check::ItemsDone | Check::UserSays | Check::Measure { .. } => Found::CannotTell("not for the world".into()),
        }
    }
}

impl World for Pc {
    fn probe(&self, n: &Need) -> Met {
        match n {
            Need::Time => Met::Yes,
            // One lock at a time: `inside` must not be asked for twice in one line.
            Need::Network(_) => {
                let pc = self.inside();
                met(pc.offline_until <= pc.ms())
            }
            Need::Free(file) => {
                let pc = self.inside();
                met(pc.files.get(&norm(&file.to_string_lossy())).is_none_or(|f| f.busy_until <= pc.ms()))
            }
            Need::There(what) if looks_like_path(what) => {
                let pc = self.inside();
                let what = norm(what);
                let as_folder = pc.files.keys().chain(pc.shut.keys()).any(|f| *f == what || f.starts_with(&format!("{what}\\")) || folder_of(f) == what);
                met(as_folder)
            }
            Need::Right { what, by } => self.right(what, *by),
            Need::Space(_) => met(self.inside().free_space),
            Need::Program(name) => {
                let name = name.to_lowercase();
                met(self.inside().programs.contains_key(name.trim_end_matches(".exe")))
            }
            Need::Limit(_) => {
                let pc = self.inside();
                met(pc.limit_until <= pc.ms())
            }
            Need::There(_) | Need::Enabled(_) | Need::Front(_) | Need::Filled(_) | Need::SignedIn(_) | Need::Offers { .. } | Need::Yes(_) | Need::Wording | Need::NotKnown => {
                Met::NotKnown
            }
        }
    }

    fn check(&self, c: &Check, scene: &Scene) -> Found {
        self.found(c, scene)
    }

    fn version(&self, app: &str) -> Option<String> {
        self.inside().programs.get(&app.to_lowercase()).cloned()
    }

    fn now(&self) -> SystemTime {
        self.wall()
    }

    fn load(&self) -> Load {
        Load { free_mb: 8_000, cpu: 0.1, battery: None, plugged: true }
    }
}

/// A world whose probes never know anything: our mind without walls.
pub struct Blind(pub Arc<Pc>);

impl World for Blind {
    fn probe(&self, _: &Need) -> Met {
        Met::NotKnown
    }
    fn check(&self, c: &Check, scene: &Scene) -> Found {
        self.0.check(c, scene)
    }
    fn version(&self, app: &str) -> Option<String> {
        self.0.version(app)
    }
    fn now(&self) -> SystemTime {
        self.0.now()
    }
    fn load(&self) -> Load {
        World::load(&*self.0)
    }
}
