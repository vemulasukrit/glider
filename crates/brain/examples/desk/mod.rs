//! A pretend PC for tests and for trying Glider out: windows, a mouse, a face and a voice that
//! only write down what happens. Nothing on the real screen is touched and nothing makes a sound.

#![allow(dead_code)] // The tests and the example each use a part of it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use glider_core::*;

/// Is told about every line of a log the moment it is written.
pub type Witness = Arc<dyn Fn(&str) + Send + Sync>;

/// What a press, a key or an opened program does to the pretend screen.
pub type Effect = Arc<dyn Fn(&mut Scene) + Send + Sync>;

#[derive(Default)]
pub struct Desk {
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    scene: Scene,
    presses: HashMap<u32, Effect>,
    keys: HashMap<String, Effect>,
    programs: HashMap<String, Effect>,
    log: Vec<String>,
    /// Every step takes so long, unless it is stopped.
    slow: Duration,
    /// Reading the controls takes so long, as it does with a real window.
    reading: Duration,
    /// The next step is refused because of this.
    blocked: Option<Blocked>,
    colour: [u8; 3],
    /// How the picture changes with the number of scrolls.
    scrolls: Option<(u32, fn(u32, &mut [u8; 3]))>,
    reads: u32,
    looks: u32,
    /// The program says nothing about what is at a place.
    mute: bool,
    /// Print every step as it happens.
    loud: bool,
    /// When each step reached the PC.
    times: Vec<std::time::Instant>,
    witness: Option<Witness>,
}

pub fn item(id: u32, kind: Kind, name: &str) -> Item {
    let can = Can {
        press: matches!(kind, Kind::Button | Kind::Link | Kind::MenuItem | Kind::Tab | Kind::Item),
        fill: matches!(kind, Kind::Edit | Kind::Document),
        toggle: kind == Kind::Check,
        ..Can::default()
    };
    let area = Area::new(20 + (id as i32 % 10) * 100, 40 + (id as i32 / 10) * 30, 90, 24);
    Item { id, kind, name: name.into(), enabled: true, area, can, on: (kind == Kind::Check).then_some(false), ..Item::default() }
}

pub fn field(id: u32, name: &str, value: &str) -> Item {
    Item { value: Some(value.into()), ..item(id, Kind::Edit, name) }
}

pub fn window(app: &str, title: &str, items: Vec<Item>) -> Scene {
    let hwnd = title.bytes().fold(7, |n: isize, b| (n * 31 + isize::from(b)) % 100_003);
    let info = WindowInfo { hwnd, title: title.into(), app: app.into(), area: Area::new(0, 0, 1280, 720), front: true, ..WindowInfo::default() };
    Scene { window: Some(info), items, ..Scene::default() }
}

impl Desk {
    pub fn new(scene: Scene) -> Arc<Desk> {
        let desk = Desk::default();
        desk.lock().scene = scene;
        Arc::new(desk)
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn on_press(&self, id: u32, effect: impl Fn(&mut Scene) + Send + Sync + 'static) {
        self.lock().presses.insert(id, Arc::new(effect));
    }
    pub fn on_key(&self, combo: &str, effect: impl Fn(&mut Scene) + Send + Sync + 'static) {
        self.lock().keys.insert(combo.into(), Arc::new(effect));
    }
    pub fn on_scroll(&self, effect: fn(u32, &mut [u8; 3])) {
        self.lock().scrolls = Some((0, effect));
    }
    pub fn on_open(&self, what: &str, effect: impl Fn(&mut Scene) + Send + Sync + 'static) {
        self.lock().programs.insert(what.to_lowercase(), Arc::new(effect));
    }
    /// Something happens on the screen by itself, or by the user's hand.
    pub fn change(&self, effect: impl Fn(&mut Scene)) {
        effect(&mut self.lock().scene);
    }
    pub fn paint(&self, colour: [u8; 3]) {
        self.lock().colour = colour;
    }
    pub fn slow(&self, by: Duration) {
        self.lock().slow = by;
    }
    pub fn slow_reading(&self, by: Duration) {
        self.lock().reading = by;
    }
    pub fn block(&self, why: Blocked) {
        self.lock().blocked = Some(why);
    }
    pub fn witness(&self, tell: Witness) {
        self.lock().witness = Some(tell);
    }
    /// Something that a tool did, for the same log.
    pub fn write_down(&self, line: &str) {
        self.lock().note(line.into());
    }
    pub fn mute(&self) {
        self.lock().mute = true;
    }
    pub fn print(&self) {
        self.lock().loud = true;
    }
    pub fn times(&self) -> Vec<std::time::Instant> {
        self.lock().times.clone()
    }
    /// Everything that was done, in order.
    pub fn log(&self) -> Vec<String> {
        self.lock().log.clone()
    }
    pub fn scene(&self) -> Scene {
        self.lock().scene.clone()
    }
    /// How often the controls were read, and how often a picture was taken.
    pub fn looked(&self) -> (u32, u32) {
        let s = self.lock();
        (s.reads, s.looks)
    }
    pub fn value(&self, id: u32) -> String {
        self.lock().scene.item(id).and_then(|i| i.value.clone()).unwrap_or_default()
    }
}

impl State {
    fn note(&mut self, line: String) {
        if self.loud {
            println!("    PC: {line}");
        }
        if let Some(tell) = &self.witness {
            tell(&line);
        }
        self.log.push(line);
        self.times.push(std::time::Instant::now());
    }

    fn name(&self, on: Target) -> String {
        match on {
            Target::Id(id) => self.scene.item(id).map_or("nothing".into(), |i| i.name.clone()),
            Target::At(p) => format!("@{},{}", p.x, p.y),
        }
    }

    fn under(&self, on: Target) -> Option<u32> {
        match on {
            Target::Id(id) => self.scene.item(id).map(|i| i.id),
            Target::At(p) => self.scene.items.iter().rev().find(|i| i.area.contains(p)).map(|i| i.id),
        }
    }

    fn write(&mut self, id: u32, text: &str, replace: bool) {
        for i in &mut self.scene.items {
            i.focused = i.id == id;
            if i.id == id {
                let old = if replace { String::new() } else { i.value.clone().unwrap_or_default() };
                i.value = Some(old + text);
            }
        }
    }

    fn act(&mut self, act: &Act) -> Outcome {
        let gone = Outcome::blocked(Blocked::Gone, "it is not there any more");
        let line = match act {
            Act::Press { on, times, button, .. } => {
                let Some(id) = self.under(*on).or(matches!(on, Target::At(_)).then_some(0)) else { return gone };
                let name = self.name(*on);
                if let Some(effect) = self.presses.get(&id).cloned() {
                    effect(&mut self.scene);
                }
                let how = if *button == Button::Right { " right" } else if *times == 2 { " double" } else { "" };
                format!("press {name}{how}")
            }
            Act::Type { text, on, replace, .. } => {
                let id = match on {
                    Some(on) => self.under(*on),
                    None => self.scene.items.iter().find(|i| i.focused).map(|i| i.id),
                };
                let Some(id) = id else { return Outcome::failed("there is no cursor in a field") };
                self.write(id, text, *replace);
                format!("write {} = {text}", self.name(Target::Id(id)))
            }
            Act::Choose { on, option } => {
                let Some(id) = self.under(*on) else { return gone };
                self.write(id, option, true);
                format!("choose {option}")
            }
            Act::Toggle { on, to } => {
                let Some(id) = self.under(*on) else { return gone };
                let name = self.name(*on);
                for i in self.scene.items.iter_mut().filter(|i| i.id == id) {
                    i.on = Some(to.unwrap_or(i.on != Some(true)));
                }
                format!("toggle {name}")
            }
            Act::Keys { combo, times } => {
                if let Some(effect) = self.keys.get(combo).cloned() {
                    (0..*times).for_each(|_| effect(&mut self.scene));
                }
                format!("key {combo}")
            }
            Act::Scroll { down, right, .. } => {
                if let Some((n, effect)) = &mut self.scrolls {
                    *n += 1;
                    effect(*n, &mut self.colour);
                }
                format!("scroll {down} {right}")
            }
            Act::Drag { path, .. } => format!("drag {}", path.iter().map(|t| self.name(*t)).collect::<Vec<_>>().join(" ")),
            other => format!("{other:?}"),
        };
        self.note(line);
        Outcome::done("done", How::Direct)
    }
}

impl Hands for Desk {
    fn read(&self, ask: &Read) -> anyhow::Result<Scene> {
        let wait = self.lock().reading;
        if !wait.is_zero() {
            std::thread::sleep(wait);
        }
        let mut s = self.lock();
        s.reads += 1;
        let mut scene = s.scene.clone();
        if let Some(find) = &ask.find {
            let find = find.to_lowercase();
            scene.items.retain(|i| i.name.to_lowercase().contains(&find));
        }
        Ok(scene)
    }
    fn windows(&self) -> Vec<WindowInfo> {
        let s = self.lock();
        s.scene.window.iter().chain(&s.scene.others).cloned().collect()
    }
    fn locate(&self, on: Target) -> Option<Area> {
        match on {
            Target::Id(id) => self.lock().scene.item(id).map(|i| i.area),
            Target::At(p) => Some(Area::new(p.x, p.y, 1, 1)),
        }
    }
    fn describe(&self, on: Target) -> Option<String> {
        let s = self.lock();
        let window = s.scene.window.as_ref().map(|w| w.title.clone()).unwrap_or_default();
        if s.mute && matches!(on, Target::At(_)) {
            return Some(format!("control \"\"\n{window}"));
        }
        let item = s.scene.item(s.under(on)?)?;
        Some(format!("{} \"{}\"\nwindow \"{window}\"", item.kind.word(), item.name))
    }
    fn act(&self, act: &Act, stop: &Stop) -> Outcome {
        let (slow, blocked) = {
            let mut s = self.lock();
            (s.slow, s.blocked.take())
        };
        if let Some(why) = blocked {
            return Outcome::blocked(why, "it was not possible");
        }
        let until = std::time::Instant::now() + slow;
        while std::time::Instant::now() < until {
            if stop.is_cancelled() {
                return Outcome::blocked(Blocked::Stopped, "stopped");
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        if stop.is_cancelled() {
            return Outcome::blocked(Blocked::Stopped, "stopped");
        }
        self.lock().act(act)
    }
    fn window(&self, name: &str, op: WindowOp) -> Outcome {
        self.lock().note(format!("window {name} {op:?}"));
        Outcome::done("done", How::Direct)
    }
    fn open(&self, what: &str) -> Outcome {
        let mut s = self.lock();
        s.note(format!("open {what}"));
        match s.programs.get(&what.to_lowercase()).cloned() {
            Some(effect) => effect(&mut s.scene),
            None if what.contains("missing") => return Outcome::failed(format!("there is no program \"{what}\"")),
            None => s.scene = window(&what.to_lowercase(), what, vec![field(900, "Text", "")]),
        }
        Outcome::done(format!("{what} is open"), How::Direct)
    }
    fn private_areas(&self) -> Vec<Area> {
        Vec::new()
    }
}

impl Eyes for Desk {
    fn look(&self, ask: &Look) -> anyhow::Result<Picture> {
        let mut s = self.lock();
        s.looks += 1;
        let [r, g, b] = s.colour;
        let mut bytes = Vec::new();
        let mut png = png::Encoder::new(&mut bytes, 4, 4);
        png.set_color(png::ColorType::Rgb);
        png.write_header()?.write_image_data(&s.colour.repeat(16))?;
        let covers = if let LookAt::Area(a) = ask.at { a } else { Area::new(0, 0, 1280, 720) };
        let print = s.scene.text(None).bytes().fold(u64::from(r) << 16 | u64::from(g) << 8 | u64::from(b), |n, c| n.wrapping_mul(1_099_511_628_211) ^ u64::from(c));
        Ok(Picture { w: 640, h: 360, covers, bytes: bytes.into(), mime: "image/png", print })
    }
    fn settle(&self, _: Duration, _: Duration) -> bool {
        true
    }
    fn screens(&self) -> Vec<Screen> {
        let area = Area::new(0, 0, 1280, 720);
        vec![Screen { area, work: area, scale: 1.0, main: true, name: "Pretend".into() }]
    }
}

/// Writes down what the user would see and hear.
#[derive(Default)]
pub struct Stagehand {
    log: Mutex<Vec<String>>,
    pub drawings: Mutex<Vec<Drawing>>,
    /// What the user presses on the next card. None = nothing, so only words count.
    pub decision: Mutex<Option<Decision>>,
    /// What the user presses or types on the next question. None = nothing.
    pub reply: Mutex<Option<String>>,
    pub cards: Mutex<Vec<Approval>>,
    /// The user's sentences as they were shown.
    pub words: Mutex<Vec<String>>,
    pub hints: Mutex<Vec<Hint>>,
    pub moods: Mutex<Vec<Mood>>,
    pub witness: Mutex<Option<Witness>>,
    print: bool,
}

impl Stagehand {
    /// Prints everything as it happens.
    pub fn loud() -> Stagehand {
        Stagehand { print: true, ..Stagehand::default() }
    }

    fn note(&self, line: String) {
        if self.print {
            println!("    {line}");
        }
        if let Some(tell) = &*self.witness.lock().unwrap_or_else(PoisonError::into_inner) {
            tell(&line);
        }
        self.log.lock().unwrap_or_else(PoisonError::into_inner).push(line);
    }
    pub fn log(&self) -> Vec<String> {
        self.log.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
    pub fn has(&self, part: &str) -> bool {
        self.log().iter().any(|l| l.contains(part))
    }
}

#[async_trait]
impl Face for Stagehand {
    fn status(&self, s: Status) {
        self.note(match s {
            Status::Done { text, .. } => format!("DONE {text}"),
            Status::Trouble { what, fix } => format!("TROUBLE {what} {fix}"),
            Status::Working { label } => format!("[{label}]"),
            other => format!("[{other:?}]"),
        });
    }
    fn heard(&self, words: &str, finished: bool) {
        if finished {
            self.words.lock().unwrap().push(words.to_string());
        }
    }
    fn saying(&self, words: &str) {
        self.note(format!("bubble: {words}"));
    }
    fn show(&self, what: Placed) {
        self.note(format!("show {:?}", what.show));
    }
    fn whereabouts(&self, _: u32, now: glider_core::face::Whereabouts) {
        self.note(format!("note is {now:?}"));
    }
    fn spend(&self, _: Spend) {}
    fn fly(&self, to: Point, press: bool) -> u32 {
        self.note(format!("pointer to {},{}{}", to.x, to.y, if press { "" } else { " (only points)" }));
        0
    }
    async fn ask(&self, q: Question) -> Option<String> {
        self.note(format!("asks: {}", q.text));
        let reply = self.reply.lock().unwrap_or_else(PoisonError::into_inner).take();
        match reply {
            Some(r) => Some(r),
            None => std::future::pending().await,
        }
    }
    async fn approve(&self, a: Approval) -> Decision {
        self.note(format!("card: {} | {}", a.title, a.detail.replace('\n', " / ")));
        self.cards.lock().unwrap_or_else(PoisonError::into_inner).push(a);
        let decision = self.decision.lock().unwrap_or_else(PoisonError::into_inner).take();
        match decision {
            Some(d) => d,
            None => std::future::pending().await,
        }
    }
    fn draw(&self, d: Drawing) -> f32 {
        self.note(format!("draws {} letters", d.svg.len()));
        self.drawings.lock().unwrap_or_else(PoisonError::into_inner).push(d);
        1.0
    }
    fn copy(&self, _: Picture, to: Area) -> f32 {
        self.note(format!("copies to {to:?}"));
        1.0
    }
    fn hurry(&self, times: f32) {
        self.note(format!("hurry {times}"));
    }
    fn undo_drawing(&self) {
        self.note("undo drawing".into());
    }
}

impl Talk for Stagehand {
    fn hint(&self, h: Hint) {
        self.hints.lock().unwrap_or_else(PoisonError::into_inner).push(h);
    }
    fn mood(&self, m: Mood) {
        self.moods.lock().unwrap_or_else(PoisonError::into_inner).push(m);
    }
    fn not_for_us(&self, _: Take) {
        self.note("not for us".into());
    }
    fn doze(&self) {
        self.note("doze".into());
    }
    fn say(&self, text: &str) {
        self.note(format!("voice: {text}"));
    }
    fn hush(&self) {
        self.note("silent".into());
    }
    fn is_speaking(&self) -> bool {
        false
    }
}
