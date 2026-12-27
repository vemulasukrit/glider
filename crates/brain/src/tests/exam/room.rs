//! One stage for one case: a model that writes what the case says at the moment the case says, tools
//! that only write down what they were asked for, and a log of everything with its time.

use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use glider_core::*;
use glider_models::scripted::Scripted;
use serde_json::{Value, json};
use tokio::time::Instant;

use super::super::desk::{Desk, item, window};
use super::super::{Clocks, Stage, stage_on};
use crate::lines::{Line, Note, On, read_line};
use crate::look::by_name;
use crate::senses::Local;

/// What the pretend model does next.
pub enum Next {
    Write(String),
    /// Nothing before this moment, in seconds since the case began.
    At(f64),
    End,
}

/// Plays the model of one case, over as many turns as it takes.
pub trait Player: Send {
    /// A new message has come.
    fn turn(&mut self, letter: &str, now: f64);
    fn next(&mut self, now: f64) -> Next;
}

pub struct Script {
    pub player: Box<dyn Player>,
    /// Every message the model got, and when.
    pub letters: Vec<(f64, String)>,
    /// Every line it wrote, and when.
    pub written: Vec<(f64, String)>,
}

struct Puppet {
    script: Arc<Mutex<Script>>,
    began: Instant,
}

#[async_trait::async_trait]
impl Chat for Puppet {
    async fn turn(&mut self, new: Vec<Input>, news: &mut (dyn FnMut(News) + Send), stop: &Stop) -> Result<Reply, ChatError> {
        let texts: Vec<String> = new.into_iter().filter_map(|i| if let Input::Text(t) = i { Some(t) } else { None }).collect();
        let now = || self.began.elapsed().as_secs_f64();
        {
            let mut script = self.script.lock().unwrap();
            let letter = texts.join("\n");
            script.player.turn(&letter, now());
            script.letters.push((now(), letter));
        }
        loop {
            if stop.is_cancelled() {
                return Err(ChatError::Stopped);
            }
            let next = self.script.lock().unwrap().player.next(now());
            match next {
                Next::Write(line) => {
                    self.script.lock().unwrap().written.push((now(), line.clone()));
                    news(News::Text(line + "\n"));
                }
                Next::At(at) => {
                    let wait = Duration::from_secs_f64((at - now()).clamp(0.002, 10.0));
                    tokio::select! {
                        () = stop.cancelled() => return Err(ChatError::Stopped),
                        // A sign of life: this model thinks for as long as the case needs.
                        () = tokio::time::sleep(wait) => news(News::Started),
                    }
                }
                Next::End => return Ok(Reply { usage: self.spent(), context: 100, ..Reply::default() }),
            }
        }
    }
    fn spent(&self) -> Usage {
        Usage { input: 100, output: 20, ..Usage::default() }
    }
}

/// Every tool that the cases name. Nothing is done. What needs a yes is asked like the real tools ask.
struct Tools(Arc<Desk>);

static REAL: LazyLock<glider_tools::PcDeck> = LazyLock::new(|| glider_tools::PcDeck::new(&Settings::default()));

#[async_trait::async_trait]
impl Deck for Tools {
    fn tools(&self) -> Vec<Tool> {
        let more = ["web", "calendar", "expert", "canvas", "figma"].map(|name| Tool { name: name.into(), about: name.into(), schema: json!({"type": "object"}) });
        REAL.tools().into_iter().chain(more).collect()
    }
    async fn call(&self, name: &str, input: Value, _: &Stop) -> CallResult {
        self.0.write_down(&format!("use {name} {input}"));
        tokio::time::sleep(Duration::from_millis(200)).await;
        CallResult { text: "ok".into(), ..CallResult::default() }
    }
    fn risk(&self, name: &str, input: &Value) -> Option<Approval> {
        let card = |risk, title: String, detail: String| Some(Approval { title, detail, yes: "Yes".into(), risk, area: None });
        let what = input["do"].as_str().unwrap_or_default();
        match name {
            // Commands are judged by the real rules. They only read the text.
            "shell" => REAL.risk(name, input),
            // The real rules would look for these files on this very disk. The question is the same.
            "files" if matches!(what, "delete" | "recycle") => {
                let paths = super::texts(&input["paths"]);
                let names: Vec<&str> = paths.iter().map(|p| p.rsplit('/').next().unwrap_or(p)).collect();
                let title = if let [one] = names[..] { format!("Delete {one}?") } else { format!("Delete {} files?", names.len()) };
                card(Risk::Delete, title, format!("{}\nThey go to the Recycle Bin.", names.join(", ")))
            }
            // Tools of other programs ask unless they only read.
            "web" | "calendar" if !matches!(what, "get" | "read" | "list" | "find") => card(Risk::Send, format!("Use {name}?"), input.to_string()),
            _ => None,
        }
    }
}

pub struct Room {
    pub stage: Stage,
    pub script: Arc<Mutex<Script>>,
    /// Everything that happened, with its time: "pc: press Send", "card: ...", "bubble: ...".
    pub seen: Arc<Mutex<Vec<(f64, String)>>>,
    began: Instant,
    takes: Mutex<u64>,
}

/// Thursday, 24 December 2026, six in the evening.
pub fn usual_clock() -> Clocks {
    let began = Instant::now();
    Clocks::of(Arc::new(move || {
        let s = 18 * 3600 + began.elapsed().as_secs();
        Local { year: 2026, month: 12, day: (24 + s / 86400) as u16, weekday: 4, hour: (s / 3600 % 24) as u16, minute: (s / 60 % 60) as u16, second: (s % 60) as u16 }
    }))
}

impl Room {
    pub fn new(scene: Scene, player: impl Player + 'static) -> Room {
        Room::at(scene, player, usual_clock())
    }

    pub fn at(scene: Scene, player: impl Player + 'static, clocks: Clocks) -> Room {
        let (began, desk) = (Instant::now(), Desk::new(scene));
        let script = Arc::new(Mutex::new(Script { player: Box::new(player), letters: Vec::new(), written: Vec::new() }));
        let seen: Arc<Mutex<Vec<(f64, String)>>> = Arc::default();
        let (s1, s2, theirs) = (seen.clone(), seen.clone(), script.clone());
        desk.witness(Arc::new(move |l| s1.lock().unwrap().push((began.elapsed().as_secs_f64(), format!("pc: {l}")))));
        let chat = Arc::new(move || Box::new(Puppet { script: theirs.clone(), began }) as Box<dyn Chat>);
        let stage = stage_on(desk.clone(), Scripted::default(), chat, vec![Arc::new(Tools(desk))], clocks);
        *stage.face.witness.lock().unwrap() = Some(Arc::new(move |l| s2.lock().unwrap().push((began.elapsed().as_secs_f64(), l.to_string()))));
        Room { stage, script, seen, began, takes: Mutex::new(0) }
    }

    pub fn now(&self) -> f64 {
        self.began.elapsed().as_secs_f64()
    }

    pub async fn sleep_until(&self, at: f64) {
        tokio::time::sleep_until(self.began + Duration::from_secs_f64(at.max(0.0))).await;
    }

    pub fn typed(&self, text: &str) {
        self.stage.say(text);
    }

    /// Somebody begins to speak.
    pub fn begin(&self) -> Take {
        let mut take = self.takes.lock().unwrap();
        *take += 1;
        self.stage.heard(Heard::Began { take: *take, at: self.now() });
        *take
    }

    pub fn finish(&self, take: Take, text: &str, by: By) {
        self.stage.heard(Heard::Ended { take, at: self.now() });
        self.stage.heard(Heard::Final { take, text: text.into(), by, at: self.now() });
    }

    /// The PC's own loudspeaker: the voice side takes it out, and the brain only learns that it was nothing.
    pub fn loudspeaker(&self) {
        let take = self.begin();
        self.stage.heard(Heard::Nothing { take });
    }

    /// A whole sentence at once.
    pub fn speak(&self, who: &str, text: &str) {
        if who == "speakers" {
            return self.loudspeaker();
        }
        let take = self.begin();
        self.finish(take, text, By::Call);
    }

    pub fn log(&self) -> Vec<String> {
        self.seen.lock().unwrap().iter().map(|(_, l)| l.clone()).collect()
    }

    /// How often this step was really done.
    pub fn landed(&self, step: &str) -> usize {
        let Some(trace) = trace(step) else { return 0 };
        self.log().iter().filter(|l| trace.fits(l)).count()
    }

    /// The questions that Glider itself put to the user, on a card or aloud.
    pub fn cards(&self) -> usize {
        self.log().iter().filter(|l| l.starts_with("card: ")).count()
    }

    pub fn letters(&self) -> Vec<String> {
        self.script.lock().unwrap().letters.iter().map(|(_, l)| l.clone()).collect()
    }

    /// Everything Glider waits for, in its own words. "" = nothing.
    pub async fn waits_for(&self) -> String {
        let before = self.log().len();
        self.typed("what are you waiting for");
        self.stage.wait(1000).await;
        let log = self.log();
        log[before..].iter().find_map(|l| l.strip_prefix("bubble: I am waiting for: ")).unwrap_or_default().to_string()
    }

    /// The last things that happened, for the story of a failure.
    pub fn end(&self, most: usize) -> String {
        let log: Vec<String> = self.log().into_iter().filter(|l| !l.starts_with('[') && !l.starts_with("pointer") && l != "silent").collect();
        log[log.len().saturating_sub(most)..].join(" ; ")
    }
}

/// How a step shows in the log.
pub enum Trace {
    Is(String),
    Begins(String),
    /// Begins and ends like this.
    Both(String, String),
}

impl Trace {
    pub fn fits(&self, line: &str) -> bool {
        match self {
            Trace::Is(want) => line == want,
            Trace::Begins(want) => line.starts_with(want.as_str()),
            Trace::Both(first, last) => line.starts_with(first.as_str()) && line.ends_with(last.as_str()),
        }
    }
}

fn name(on: &On) -> String {
    match on {
        On::Name { name, .. } => name.clone(),
        On::Spot(..) => "@".into(),
        _ => String::new(),
    }
}

/// None = this step leaves nothing behind that could be seen, like a look.
pub fn trace(step: &str) -> Option<Trace> {
    let step = as_here(step);
    let is = |text: String| Some(Trace::Is(text));
    match read_line(&step).unwrap_or_else(|b| panic!("{}: {}", b.line, b.why)) {
        Line::Press { on, .. } => is(format!("pc: press {}", name(&on))),
        Line::Set { on, text } => is(format!("pc: write {} = {text}", name(&on))),
        Line::Type { text } => Some(Trace::Both("pc: write ".into(), format!(" = {text}"))),
        Line::Key { combo, .. } => is(format!("pc: key {combo}")),
        Line::Choose { option, .. } => is(format!("pc: choose {option}")),
        Line::Toggle { on, .. } => is(format!("pc: toggle {}", name(&on))),
        Line::Drag { path, .. } => Some(Trace::Begins(format!("pc: drag {} ", name(&path[0])))),
        Line::Scroll { down, right, .. } => is(format!("pc: scroll {down} {right}")),
        Line::Open { what } => is(format!("pc: open {what}")),
        Line::Window { name, .. } => Some(Trace::Begins(format!("pc: window {name} "))),
        Line::Use { tool, input } => is(format!("pc: use {tool} {input}")),
        Line::Say { text } => is(format!("bubble: {text}")),
        Line::Each { name, step } => trace(&step.to_string().replace(" it", &format!(" \"{name}\""))),
        Line::Show { note: Note::Clear } => is("show Clear".into()),
        Line::Show { .. } => Some(Trace::Begins("show ".into())),
        _ => None,
    }
}

/// The painting tool of the cases is one that Glider does not have, so it goes by another name.
pub fn as_here(step: &str) -> String {
    step.replace("use paint {", "use canvas {")
}

fn kind(word: &str) -> Kind {
    match word {
        "button" => Kind::Button,
        "link" => Kind::Link,
        "edit" => Kind::Edit,
        "item" => Kind::Item,
        "tab" => Kind::Tab,
        "check" => Kind::Check,
        "dropdown" => Kind::Combo,
        "text" => Kind::Text,
        "heading" => Kind::Heading,
        "row" => Kind::Row,
        other => panic!("a new kind of control: {other}"),
    }
}

/// The window of a case.
pub fn screen(s: &Value) -> Scene {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let items = s["items"].as_array().into_iter().flatten().enumerate().map(|(n, i)| {
        let mut it = item(i["id"].as_u64().unwrap_or(n as u64 + 1) as u32, kind(&text(&i["kind"])), &text(&i["name"]));
        it.value = i["value"].as_str().map(String::from);
        it.password = i["password"].as_bool().unwrap_or(false);
        it
    });
    window(&text(&s["app"]), &text(&s["title"]), items.collect())
}

/// The cursor is where the user would have left it: in the field that was filled last, else on the first
/// thing of a list, which is then selected.
pub fn put_the_cursor(scene: &mut Scene, step: &str) {
    let combo = match read_line(step) {
        Ok(Line::Key { combo, .. }) if combo == "enter" || combo == "delete" => combo,
        Ok(Line::Type { .. }) => "enter".into(),
        _ => return,
    };
    let field = scene.items.iter().rposition(|i| i.kind == Kind::Edit && (combo == "enter" || i.value.is_some()));
    if let Some(n) = field.or(scene.items.iter().position(|i| i.kind == Kind::Item)) {
        scene.items[n].focused = true;
        if scene.items[n].kind == Kind::Item {
            scene.items[n].on = Some(true);
        }
    }
}

/// Puts everything on the screen that these steps are about, if it is not there. Programs that are opened
/// change nothing, so that every step finds what it needs.
pub fn furnish(desk: &Desk, steps: &[String]) {
    for step in steps {
        let Ok(line) = read_line(&as_here(step)) else { panic!("cannot be read: {step}") };
        furnish_for(desk, &line);
    }
}

fn furnish_for(desk: &Desk, line: &Line) {
    let need = |on: &On, usual: Kind| {
        let On::Name { name, kind, nth } = on else { return };
        for _ in 0..nth.unwrap_or(1) {
            let there = by_name(&desk.scene(), name, *kind).len();
            if there < usize::from(nth.unwrap_or(1)) {
                desk.change(|s| {
                    let id = 100 + s.items.len() as u32;
                    let value = matches!(kind.unwrap_or(usual), Kind::Edit).then(String::new);
                    s.items.push(Item { value, ..item(id, kind.unwrap_or(usual), name) });
                });
            }
        }
    };
    match line {
        Line::Press { on, .. } => need(on, Kind::Button),
        Line::Set { on, .. } => need(on, Kind::Edit),
        Line::Choose { on, .. } => need(on, Kind::Combo),
        Line::Toggle { on, .. } => need(on, Kind::Check),
        Line::Drag { path, .. } => path.iter().for_each(|on| need(on, Kind::Item)),
        Line::Show { note: Note::Spotlight { on } | Note::Circle { on, .. } } => need(on, Kind::Button),
        Line::Until { cond: crate::lines::Cond::User(on), .. } => need(on, Kind::Button),
        Line::Each { name, .. } => need(&On::Name { name: name.clone(), kind: None, nth: None }, Kind::Item),
        Line::When { step, .. } => furnish_for(desk, step),
        Line::Open { what } => desk.on_open(what, |_| {}),
        // Somebody has to stand in a field to type.
        Line::Type { .. } if !desk.scene().items.iter().any(|i| i.kind == Kind::Edit) => need(&On::Name { name: "Text".into(), kind: None, nth: None }, Kind::Edit),
        _ => {}
    }
}
