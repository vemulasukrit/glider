//! Carries out one line: finds the control, says what the step would do to the world, does it,
//! and looks whether it worked. Finding and doing are two parts, because the user's word is
//! asked for between them.

use std::sync::Arc;
use std::time::Duration;

use glider_core::{
    Act, AgentNews, Approval, Area, Blocked, Button, ChatError, Deck, Decks, DrawWith, Drawing, Effort, HOW_TO_PAINT, How, Input, Library, Model, Setup, Look, LookAt, Outcome, Picture, Placed, Point, Read, Risk, Scene, Settings, Show,
    Sound, Stop, Target, WindowOp, Imagine,
};
use glider_tools::risk;
use serde_json::Value;
use tokio::sync::broadcast;
use tokio::time::Instant;

use crate::deeds::{self, Matter};
use crate::fits::{self, Place};
use crate::lines::{Cond, Line, Note, On, Part, Reach, Where, reach, starts_a_program_file};
use crate::looper::Loop;
use crate::look::{SMALL, Found, View, area_of, blocking, by_name, pause, read, same_value, to_desktop};
use crate::meaning::only_wants_to_know;
use crate::mind::{Gate, Mind, Seen, Sign, Step};
use crate::place::{self, Ground};
use crate::rules::{Timer, Waited, Watch};
use crate::senses::{Local, Senses};
use crate::stakes::{self, Stake};
use crate::times::{self, Moment, Plan, Read as Heard};
use crate::words::{cut, inner, plain};
use crate::{Body, OpenAgent, OpenChat};

/// What the painter is told.
struct Wish {
    name: String,
    what: String,
    /// To learn from how it looks: words, a file or a part of the screen.
    like: String,
    /// The picture that shall change. Empty = the last one.
    from: String,
    change: bool,
}

impl Wish {
    fn read(text: &str) -> Wish {
        let v: Value = serde_json::from_str(text).unwrap_or_else(|_| serde_json::json!({"name": text, "what": text}));
        let of = |field: &str| v[field].as_str().unwrap_or_default().trim().to_string();
        Wish { name: of("name"), what: of("what"), like: of("like"), from: of("from"), change: v["change"] == true }
    }
}

/// The last picture that Glider made, and where it is on the screen.
#[derive(Clone)]
pub struct Made {
    picture: Picture,
    at: Area,
    name: String,
}

/// `<svg paint>{"what":"an old cat at a window"}</svg>`: words for the painter, not a picture yet.
fn to_paint(svg: &str) -> Option<&str> {
    svg.trim().strip_prefix("<svg paint>")?.strip_suffix("</svg>").map(str::trim).filter(|w| !w.is_empty())
}

/// `expect` waits this long: "is it true soon?"
const SOON: Duration = Duration::from_secs(3);
/// A page that has just been opened gets longer.
const SOON_OPEN: Duration = Duration::from_secs(8);
/// The pauses between the looks for what a step has changed, in ms.
const WAITS: [u64; 5] = [25, 60, 120, 200, 300];
/// If nothing moves any more for so long, it does not come. The first number is for a page that was just opened: it may
/// stand still and empty while it loads.
const DEAD_CALM: [Duration; 2] = [Duration::from_millis(2500), Duration::from_millis(1000)];
/// So long is looked for what a step has changed. On a slow page the look itself takes most of it.
const ENOUGH: Duration = Duration::from_millis(900);
/// "Wait two seconds" means "until it is there": a screen that keeps still so long has nothing more to come.
const CALM: Duration = Duration::from_millis(400);
const NO_CHANGE: &str = "no change to be seen";
/// The longest tool answer a model gets, in letters.
const ANSWER: usize = 3000;
/// The user has waited for the picture already, so the brush is quick.
const QUICK: f32 = 2.5;
/// The longest error that is kept for the memory, in letters. The cause often stands at its end.
pub const ERROR: usize = 4000;
/// The model is asked for it once. Then the user is, where it matters.
const WHAT_IS_THERE: &str = "say in a few words what is there: press @x,y \"Send\"";
/// A learner who does nothing for so long is shown the place once more.
const NUDGE: Duration = Duration::from_secs(8);

/// Everything a step needs. Shared by all steps.
pub struct Runner {
    pub body: Arc<Body>,
    pub more: Decks,
    pub mind: Arc<dyn Mind>,
    pub senses: Senses,
    pub sounds: broadcast::Sender<Sound>,
    pub agent: OpenAgent,
    pub chat: OpenChat,
    pub library: Option<Arc<dyn Library>>,
    pub imagine: Option<Arc<dyn Imagine>>,
    pub made: Arc<std::sync::Mutex<Option<Made>>>,
    pub settings: Settings,
    /// The tab that the last step has pressed. Ctrl+W closes whichever is open, so it is asked for first.
    pub tab: Arc<std::sync::Mutex<Option<String>>>,
    /// What did not come in the usual time. If the model waits for the same once more, it gets longer.
    pub late: Arc<std::sync::Mutex<std::collections::HashSet<String>>>,
    /// Titles that were seen while waiting.
    pub titles: Arc<std::sync::Mutex<std::collections::HashSet<String>>>,
}

/// What is known when a step begins.
#[derive(Clone, Default)]
pub struct Before {
    pub view: View,
    /// The user's words of this task.
    pub said: String,
    /// Glider changed nothing since the user last spoke, so the user saw what is there.
    pub untouched: bool,
    /// What Glider typed last.
    pub typed: String,
    /// The model put a ! before the line.
    pub careful: bool,
    /// The task it belongs to. 0 = none.
    pub goal: u64,
    /// Whoever wrote the line can still say what is at a bare place in it.
    pub may_ask_name: bool,
    /// What the last step should have brought had not come when the model was told.
    pub is_late: bool,
    /// A step of a loop: it is no news for the memory, and nobody has to follow the pointer.
    pub looped: bool,
    /// The app asks for no permission right now.
    pub free: bool,
}

/// A step that is ready to go.
pub struct Ready {
    /// By name, without private text. For the record and the mind.
    pub name: String,
    pub app: String,
    pub reach: Reach,
    /// Needs the user's word.
    pub matter: Option<Matter>,
    /// The mind's number for this step. None = it is only a look, and the mind was not asked.
    pub ticket: Option<u64>,
    /// A line of the mind for the next message.
    pub hint: Option<String>,
    /// The mind wants this question answered, whatever the user said before.
    pub question: Option<String>,
    pub(crate) todo: Todo,
    view: View,
    found: Option<Found>,
    /// Only for windows that say little about themselves.
    print: Option<u64>,
}

pub(crate) enum Todo {
    Act(Act, Wanted),
    /// The pointer has flown there already.
    Nothing,
    Open(String),
    Window(String, WindowOp),
    Tool(String, Value),
    Agent(String),
    Show(Placed),
    /// And whether the model said where.
    Draw(Drawing, bool),
    Paint { from: Area, to: Area },
    /// The same steps again and again, by a program of the model.
    Loop(Box<Loop>),
    Wait { cond: Cond, limit: Option<Duration> },
    Look(LookAt, bool),
    Find(String),
    Each(String),
}

/// How the step can be checked.
pub(crate) enum Wanted {
    Value(String),
    On(Option<bool>),
    /// The writing goes there now. A page shows that with a thin line at most.
    Focus,
    /// Something must look different.
    Change,
    /// Scrolling and the like: nothing depends on it.
    Whatever,
}

/// The way back.
#[derive(Clone, Debug, PartialEq)]
pub struct Undo {
    pub act: Act,
    pub what: String,
    /// What Glider wrote or chose there.
    pub wrote: Option<String>,
}

impl Undo {
    /// The same as a line, so that it can run among others.
    pub fn line(&self) -> Option<Line> {
        let on = |on: &Target| match on {
            Target::Id(id) => Some(On::Row(*id)),
            Target::At(_) => None,
        };
        Some(match &self.act {
            Act::Type { on: Some(o), text, .. } => Line::Set { on: on(o)?, text: text.clone() },
            Act::Toggle { on: o, to } => Line::Toggle { on: on(o)?, to: *to },
            Act::Choose { on: o, option } => Line::Choose { on: on(o)?, option: option.clone() },
            _ => return None,
        })
    }

    /// Does the control still show what Glider put there? Else somebody else's work would be lost.
    fn is_ours(&self, scene: &Scene) -> bool {
        let (Act::Type { on: Some(on), .. } | Act::Toggle { on, .. } | Act::Choose { on, .. }) = &self.act else { return false };
        let Target::Id(id) = on else { return false };
        let Some(item) = scene.item(*id) else { return false };
        match (&self.act, &self.wrote) {
            (Act::Toggle { to, .. }, _) => item.on != *to,
            (_, Some(wrote)) => item.value.as_deref().is_some_and(|is| same_value(is, wrote) || begins_alike(is, wrote)),
            _ => false,
        }
    }
}

/// What came of a step.
#[derive(Default)]
pub struct Report {
    pub seen: Option<Seen>,
    /// One short sentence, for the model.
    pub note: String,
    /// All that was said about a failure, for the memory. Empty = the note is all there is.
    pub error: String,
    /// The line has to say first what is at its bare place.
    pub wants_name: bool,
    pub sign: Option<Sign>,
    pub blocked: Option<Blocked>,
    /// The newest list, if one was read.
    pub scene: Option<Arc<Scene>>,
    /// Something is different now, and nobody has read the list since.
    pub stale: bool,
    /// How the window looked just before the list was read.
    pub looked: Option<u64>,
    pub picture: Option<Picture>,
    /// For the next message: the answer of a tool, or what was found.
    pub fact: Option<String>,
    pub undo: Option<Undo>,
    /// The control it was about, as it was before.
    pub item: Option<glider_core::Item>,
    /// The number of the note it put on the screen.
    pub mark: u32,
    /// What a condition found, or everything that `each` goes through.
    pub found: Vec<Found>,
    /// The mind did not let it through, so it knows already.
    pub kept_out: bool,
    pub how: How,
    /// Did the picture of the window change? None = nobody looked.
    pub pixels: Option<bool>,
    pub ms: u32,
}

impl Ready {
    /// Would this press a control, or a key, that was there already when the model saw this list?
    pub fn was_there(&self, shown: &Scene) -> bool {
        let item = self.found.as_ref().and_then(|f| f.item.as_ref());
        item.is_none_or(|i| shown.items.iter().any(|old| old.kind == i.kind && old.name == i.name))
    }
    pub fn scene(&self) -> &Scene {
        &self.view.scene
    }
}

impl Report {
    pub fn seen(seen: Seen, note: impl Into<String>) -> Report {
        Report { seen: Some(seen), note: note.into(), ..Report::default() }
    }
    fn failed(note: impl Into<String>) -> Report {
        Report::seen(Seen::Failed, note)
    }
    pub fn is_good(&self) -> bool {
        !matches!(self.seen, Some(Seen::Failed | Seen::Partly | Seen::Refused))
    }
}

/// So often a step may be put off by the mind before it counts as failed.
const PUT_OFF: u32 = 5;
const ONLY_THE_USER: &str = "only the user may do this, say so and wait with until";

/// Why words about time give no moment.
pub enum Open {
    Ask(String),
    /// It hangs on something that happens.
    Watch,
    Nothing,
}

impl Open {
    pub fn why(&self) -> &str {
        match self {
            Open::Ask(question) => question,
            Open::Watch => "no clock tells this. Wait for what will be on the screen then: when text \"...\" do ...",
            Open::Nothing => "no time in these words. Copy what the user said about the time, all of it",
        }
    }
}

/// The clock some seconds ago.
fn before(now: Local, seconds: i64) -> Local {
    let all = i64::from(now.second) + seconds;
    Moment::of(&now).plus(all.div_euclid(60)).shown(all.rem_euclid(60) as u16)
}

impl Runner {
    pub fn watch(&self, cond: Cond, view: View) -> Watch {
        let timer = if let Cond::Time(words) = &cond { self.timer(words, Duration::ZERO).ok() } else { None };
        Watch { cond, view, scene: None, body: self.body.clone(), senses: self.senses.clone(), sounds: self.sounds.subscribe(), timer }
    }

    /// The moment that the user's words mean, counted from when he said them. What the words leave open
    /// comes back as an error: a question for the user, or a hint for whoever wrote the line.
    pub fn timer(&self, words: &str, ago: Duration) -> Result<Timer, Open> {
        let back = -(ago.as_secs() as i64);
        let (local, utc) = (before((self.senses.local)(), back), before((self.senses.utc)(), back));
        match times::read(words, &local, &utc) {
            Some(Heard::Plan(plan)) => {
                if let Plan::At(at) = plan && !times::comes(at, &*self.senses.home) {
                    return Err(Open::Ask(format!("The clock is put forward that night, so {} does not come. An hour later?", times::in_words(at))));
                }
                Ok(Timer::new(plan, Moment::of(&local), ago))
            }
            Some(Heard::Ask(question)) => Err(Open::Ask(question)),
            Some(Heard::Watch) => Err(Open::Watch),
            None => Err(Open::Nothing),
        }
    }

    /// Finds everything the line is about, and sends the pointer there.
    pub async fn prepare(&self, line: &Line, mut before: Before) -> Result<Ready, Report> {
        let on = target(line);
        // Something was late, so an older list does not tell whether it has come by now.
        if before.is_late && matches!(line, Line::Press { .. } | Line::Key { .. }) {
            self.refresh(&mut before.view).await;
        }
        let found = match on {
            Some(on) => Some(before.view.find_soon(&self.body, on).await.map_err(|why| Report { sign: Some(Sign::TargetMissing), ..Report::failed(why) })?),
            None => None,
        };
        let app = before.view.scene.window.as_ref().map(|w| w.app.clone()).unwrap_or_default();
        let words = self.words_on(found.as_ref()).await;
        let name = named(line, found.as_ref(), &words);
        let todo = self.todo(line, found.as_ref(), &before).await?;
        // The list may be older than the picture, so a control under a bare place makes no step harmless.
        let kind = found.as_ref().filter(|f| matches!(f.target, Target::Id(_))).and_then(|f| f.item.as_ref()).map(|i| i.kind);
        let mut ready = Ready { name, app, reach: reach(line, kind), matter: None, ticket: None, hint: None, question: None, todo, view: before.view.clone(), found, print: None };
        // "New mail" only opens an empty one. That much can happen while the user is still speaking.
        if kind.is_some() && matches!(line, Line::Press { button: Button::Left, hold, .. } if hold.is_empty()) && ready.found.as_ref().and_then(|f| f.item.as_ref()).is_some_and(|i| only_opens(&i.name)) {
            ready.reach = Reach::Harmless;
        }
        ready.matter = self.matter(line, &mut ready, &words, &before).await?;
        // What he asked for in his own words needs no second word, however careful the model is.
        let is_asked_for = || stakes::is_asked_for(&words, &before.said) || !matches!(line, Line::Press { .. } | Line::Toggle { .. } | Line::Choose { .. }) && !only_wants_to_know(&before.said) && ready.reach == Reach::Harmless;
        if ready.matter.is_none() && before.careful && !is_asked_for() {
            ready.matter = Some(Matter { bearable: stakes::is_bearable(&words, &before.said), ..deeds::doubt(&ready.name) });
        }
        if ready.matter.is_some() || before.careful {
            ready.reach = Reach::Lasting;
        }
        if is_recorded(line) && !before.looped {
            self.pass_gate(line, &mut ready, before.goal).await?;
        }
        let area = self.area_of(ready.found.as_ref()).await;
        if let (Some(m), Some(a)) = (&mut ready.matter, area) {
            m.card.area = Some(a);
        }
        if !before.looped {
            self.fly(line, &ready, area).await;
        }
        Ok(ready)
    }

    /// The mind knows what was tried before. A dead end is left out before anybody is asked about it.
    async fn pass_gate(&self, line: &Line, ready: &mut Ready, goal: u64) -> Result<(), Report> {
        for _ in 0..PUT_OFF {
            let gate = {
                let matter = ready.matter.as_ref();
                self.mind.gate(&Step {
                    goal,
                    line,
                    words: &ready.name,
                    app: &ready.app,
                    reach: ready.reach,
                    scene: &ready.view.scene,
                    item: ready.found.as_ref().and_then(|f| f.item.as_ref()),
                    risk: matter.filter(|m| !m.doubt).map(|m| m.deed.risk),
                    about: matter.map_or("", |m| m.deed.about.as_str()),
                })
            };
            match gate {
                Gate::Go { step, note } => {
                    (ready.ticket, ready.hint) = (Some(step), note);
                    return Ok(());
                }
                Gate::Ask { step, question } => {
                    (ready.ticket, ready.question, ready.reach) = (Some(step), Some(question), Reach::Lasting);
                    ready.matter.get_or_insert_with(|| deeds::doubt(&ready.name));
                    return Ok(());
                }
                Gate::Wait { ms, .. } => {
                    pause(ms.into()).await;
                    self.read_again(&mut ready.view).await;
                }
                Gate::No(why) => return Err(kept_out(&why)),
            }
        }
        Err(kept_out("it is still not ready after waiting several times"))
    }

    /// The words on a control and around it.
    async fn words_on(&self, found: Option<&Found>) -> String {
        let Some(target) = found.map(|f| f.target) else { return String::new() };
        let body = self.body.clone();
        blocking(move || body.hands.describe(target)).await.flatten().unwrap_or_default()
    }

    async fn area_of(&self, found: Option<&Found>) -> Option<Area> {
        let (body, found) = (self.body.clone(), found?.clone());
        blocking(move || area_of(&body, &found)).await.flatten()
    }

    /// The pointer is there before the press, so the user sees where it will happen.
    async fn fly(&self, line: &Line, ready: &Ready, area: Option<Area>) {
        let Some(area) = area else { return };
        let press = match (&ready.todo, line) {
            (Todo::Act(..), _) => true,
            (Todo::Nothing, _) => false,
            _ => return,
        };
        let ms = self.body.face.fly(area.center(), press);
        pause(ms.min(self.settings.pace.wait_ms()).into()).await;
    }

    async fn todo(&self, line: &Line, found: Option<&Found>, before: &Before) -> Result<Todo, Report> {
        let view = &before.view;
        let item = found.and_then(|f| f.item.as_ref());
        let target = || found.map(|f| f.target).ok_or_else(|| Report::failed("say on what"));
        let changes = matches!(line, Line::Set { .. } | Line::Choose { .. });
        if let Line::Set { text, .. } | Line::Type { text } = line
            && deeds::is_a_code(text, &view.scene, &before.said)
        {
            return Err(Report { blocked: Some(Blocked::Password), ..Report::failed(ONLY_THE_USER) });
        }
        if changes && item.is_some_and(|i| deeds::is_private_in(i, &view.scene)) {
            return Err(Report { blocked: Some(Blocked::Password), ..Report::failed(ONLY_THE_USER) });
        }
        if matches!(line, Line::Press { .. } | Line::Toggle { .. }) && stakes::is_only_for_the_user(&view.scene) {
            return Err(Report::failed(ONLY_THE_USER));
        }
        if matches!(line, Line::Press { .. } | Line::Toggle { .. }) && item.is_some_and(|i| deeds::wants_a_human(&Scene { items: vec![i.clone()], ..Scene::default() })) {
            return Err(Report::failed(ONLY_THE_USER));
        }
        Ok(match line {
            Line::Press { button, times, hold, .. } => {
                let is_field = *button == Button::Left && item.is_some_and(|i| i.kind == glider_core::Kind::Edit && !i.can.expand);
                Todo::Act(Act::Press { on: target()?, button: *button, times: *times, hold: hold.clone() }, if is_field { Wanted::Focus } else { Wanted::Change })
            }
            Line::Point { .. } => Todo::Nothing,
            Line::Set { text, .. } => {
                Todo::Act(Act::Type { text: text.clone(), on: Some(target()?), replace: true, enter: false }, Wanted::Value(text.clone()))
            }
            Line::Type { text } => {
                if view.scene.items.iter().any(|i| i.focused && deeds::is_private_in(i, &view.scene)) {
                    return Err(Report { blocked: Some(Blocked::Password), ..Report::failed(ONLY_THE_USER) });
                }
                Todo::Act(Act::Type { text: text.clone(), on: None, replace: false, enter: false }, Wanted::Change)
            }
            // The first key may move the cursor to where the second one sends something. So each of
            // them is looked at on its own.
            Line::Key { combo, .. } if deeds::strokes(combo).iter().skip(1).any(|s| deeds::is_a_deed(s)) => {
                return Err(Report::failed("write one line for each key"));
            }
            Line::Key { combo, times } => Todo::Act(Act::Keys { combo: combo.clone(), times: *times }, Wanted::Change),
            Line::Choose { option, .. } => Todo::Act(Act::Choose { on: target()?, option: option.clone() }, Wanted::Value(option.clone())),
            Line::Toggle { to, .. } => {
                let to_be = to.or_else(|| item.and_then(|i| i.on).map(|on| !on));
                Todo::Act(Act::Toggle { on: target()?, to: *to }, Wanted::On(to_be))
            }
            Line::Drag { path, hold } => {
                let mut spots = Vec::new();
                for on in path {
                    spots.push(view.find(&self.body, on).map_err(Report::failed)?.target);
                }
                Todo::Act(Act::Drag { path: spots, hold: hold.clone() }, Wanted::Change)
            }
            Line::Scroll { down, right, .. } => Todo::Act(Act::Scroll { on: found.map(|f| f.target), down: *down, right: *right }, Wanted::Whatever),
            Line::Open { what } => Todo::Open(what.clone()),
            Line::Window { name, op } => Todo::Window(name.clone(), *op),
            Line::Use { tool, input } if tool == "paint" => self.paint(input, view)?,
            Line::Use { tool, input } if tool == "loop" => {
                let script = input["script"].as_str().or(input["text"].as_str()).filter(|t| !t.trim().is_empty()).ok_or_else(|| Report::failed("write: use loop {\"name\":\"what it does\"} script <<, the program, then >> on its own line"))?;
                Todo::Loop(Box::new(Loop { name: input["name"].as_str().unwrap_or("loop").into(), script: script.into(), before: before.clone() }))
            }
            Line::Use { tool, input } if tool == "agent" => match input["task"].as_str().filter(|t| !t.trim().is_empty()) {
                Some(task) => Todo::Agent(task.to_string()),
                None => return Err(Report::failed("write: use agent {\"task\":\"everything it must know\"}")),
            },
            Line::Use { tool, input } if tool == "capture" => Todo::Tool(tool.clone(), self.place_for(input, view)?),
            Line::Use { tool, input } => Todo::Tool(tool.clone(), input.clone()),
            Line::Expect { cond: Cond::Time(words) } | Line::Until { cond: Cond::Time(words), .. } if let Err(open) = self.timer(words, Duration::ZERO) => return Err(Report::failed(open.why())),
            Line::Expect { cond } => Todo::Wait { cond: cond.clone(), limit: Some(SOON) },
            Line::Until { cond, .. } => Todo::Wait { cond: cond.clone(), limit: None },
            Line::Look { at: None } => Todo::Look(LookAt::Screen, false),
            Line::Look { at: Some(Where::Part(part)) } => {
                // Without a picture nobody knows where that is. All of the screen shows it too.
                let Some(area) = to_desktop(view.picture.as_deref(), *part) else { return Ok(Todo::Look(LookAt::Screen, false)) };
                Todo::Look(LookAt::Area(area), true)
            }
            Line::Look { at: Some(Where::On(_)) } => {
                let area = self.area_of(found).await.ok_or_else(|| Report::failed("it is not on the screen"))?;
                Todo::Look(LookAt::Area(area.grow(8)), true)
            }
            Line::Find { words } => Todo::Find(words.clone()),
            Line::Each { name, .. } => Todo::Each(name.clone()),
            Line::Show { note } => Todo::Show(Placed { show: show(note, found), area: self.area_of(found).await, key: 0 }),
            Line::Draw { svg, at, with } => {
                let is_placed = at.is_some();
                let at = at.map_or_else(|| self.canvas(is_sheet(svg)), |part| to_desktop(view.picture.as_deref(), part).unwrap_or(Area::new(part.x, part.y, part.w, part.h)));
                Todo::Draw(Drawing { svg: svg.clone(), at, with: *with }, is_placed)
            }
            // The live loop does these itself.
            _ => Todo::Nothing,
        })
    }

    /// The middle of the main screen, for a drawing without a place.
    pub(crate) fn canvas(&self, whole: bool) -> Area {
        let screens = self.body.eyes.screens();
        let work = screens.iter().find(|s| s.main).or(screens.first()).map_or(Area::new(0, 0, 1280, 720), |s| s.work);
        let part = if whole { 88 } else { 60 };
        let (w, h) = (work.w * part / 100, work.h * part / 100);
        Area::new(work.x + (work.w - w) / 2, work.y + (work.h - h) / 2, w, h)
    }

    /// The model names a place as it sees it. The tool needs the same place on the desktop.
    fn place_for(&self, input: &Value, view: &View) -> Result<Value, Report> {
        let mut input = input.clone();
        let at = match &input["at"] {
            Value::String(at) => at.trim().to_string(),
            Value::Number(n) => n.to_string(),
            _ => return Ok(input),
        };
        let numbers: Vec<i32> = at.trim_start_matches('@').split(',').filter_map(|n| n.trim().parse().ok()).collect();
        let area = match numbers[..] {
            [x, y, w, h] => to_desktop(view.picture.as_deref(), Part { x, y, w, h }),
            [n] => view.scene.items.iter().find(|i| i64::from(i.id) == i64::from(n)).map(|i| i.area),
            _ if at.is_empty() => return Ok(input),
            _ => None,
        };
        let a = area.filter(|a| !a.is_empty()).ok_or_else(|| Report::failed("that place is not known. Look first, then \"at\":\"14\" or \"at\":\"@x,y,w,h\""))?;
        input["area"] = serde_json::json!([a.x, a.y, a.w, a.h]);
        Ok(input)
    }

    fn paint(&self, input: &Value, view: &View) -> Result<Todo, Report> {
        let area = |field: &str| {
            let n: Vec<i32> = input[field].as_str()?.trim_start_matches('@').split(',').filter_map(|n| n.trim().parse().ok()).collect();
            let [x, y, w, h] = n[..] else { return None };
            to_desktop(view.picture.as_deref(), Part { x, y, w, h })
        };
        let from = area("from").ok_or_else(|| Report::failed("look first, then write: use paint {\"from\":\"@x,y,w,h\",\"to\":\"@x,y,w,h\"}"))?;
        let to = area("to").unwrap_or(Area { x: from.right() + 24, ..from });
        Ok(Todo::Paint { from, to })
    }

    /// Would this send, pay, delete, install or run something? Read from the screen as it is now.
    /// `Err` = the line itself has to say more first.
    async fn matter(&self, line: &Line, ready: &mut Ready, words: &str, before: &Before) -> Result<Option<Matter>, Report> {
        let usual = self.usual_matter(line, ready, words, before).await?;
        if matches!(line, Line::Use { tool, input } if tool == "shell" && input["command"].as_str().is_some_and(stakes::only_looks)) {
            return Ok(None);
        }
        let mut matter = match usual {
            Some(m) => m,
            None => match self.stake(line, ready, words, before).or_else(|| self.barred(line, ready, words, before)) {
                Some(m) => m,
                None => return Ok(None),
            },
        };
        self.place(line, &mut matter, ready, words, before);
        matter.mild |= matches!(line, Line::Use { tool, input } if tool == "shell" && input["command"].as_str().is_some_and(stakes::is_mild)) && !only_wants_to_know(&before.said);
        Ok(Some(matter))
    }

    /// A harmless step that the user has ruled out: "keep location off", "don't open the old one".
    fn barred(&self, line: &Line, ready: &Ready, words: &str, before: &Before) -> Option<Matter> {
        if !matches!(line, Line::Press { button: Button::Left, .. } | Line::Toggle { .. } | Line::Choose { .. } | Line::Open { .. } | Line::Use { .. }) {
            return None;
        }
        let mut matter = Matter { mild: true, ..deeds::doubt(&ready.name) };
        self.place(line, &mut matter, ready, words, before);
        let is_out = fits::is_the_opposite(&before.said, &matter.place) || fits::bars(&before.said).iter().any(|b| fits::is_barred(b, &matter.deed, &matter.place));
        is_out.then_some(matter)
    }

    /// Nothing that the usual rules know, but it may still bind the user to something.
    fn stake(&self, line: &Line, ready: &Ready, words: &str, before: &Before) -> Option<Matter> {
        let (scene, item) = (&ready.view.scene, ready.found.as_ref().and_then(|f| f.item.as_ref()));
        let (stake, words) = match line {
            Line::Press { button: Button::Left, .. } => (stakes::press(words, scene, &before.said, "")?, words.to_string()),
            Line::Toggle { .. } | Line::Choose { .. } => (stakes::press(words, scene, &before.said, &becomes(line, item))?, words.to_string()),
            Line::Key { combo, .. } => (stakes::key(&deeds::strokes(combo).into_iter().next()?, &before.said, scene)?, format!("button \"{combo}\"")),
            Line::Set { text, .. } => (stakes::set(item, text, &before.said, scene)?, words.to_string()),
            Line::Use { tool, input } if tool == "files" && stakes::files(input) => {
                return Some(deeds::of_card(Approval { title: "Change files of Windows or of a program?".into(), detail: cut(&input.to_string(), 400), yes: "Yes".into(), risk: Risk::Security, area: None }));
            }
            _ => return None,
        };
        Some(match stake {
            Stake::Risk(risk) => deeds::about(risk, &words, scene, before.untouched),
            Stake::Doubt => Matter { bearable: matches!(line, Line::Press { .. }) && stakes::is_bearable(&words, &before.said), step: matches!(line, Line::Press { .. }) && stakes::is_on_the_way(&words, &before.said, scene), ..deeds::doubt(&ready.name) },
        })
    }

    /// Everything around the deed that the user's words are compared with.
    fn place(&self, line: &Line, matter: &mut Matter, ready: &Ready, words: &str, before: &Before) {
        let item = ready.found.as_ref().and_then(|f| f.item.as_ref());
        let quoted = |line: &str| line.split('"').nth(1).unwrap_or(line).to_string();
        let mut place = Place { scene: (*ready.view.scene).clone(), label: quoted(words.lines().next().unwrap_or_default()), to: becomes(line, item), ..Place::default() };
        match line {
            Line::Key { combo, .. } => place.label.clone_from(combo),
            // What is written counts, not only the field.
            Line::Set { text, .. } => place.label = format!("{} {text}", place.label),
            Line::Use { tool, input } if tool == "shell" => {
                (place.label, place.is_command) = (input["command"].as_str().or(input["script"].as_str()).unwrap_or_default().to_string(), true);
            }
            Line::Use { tool, input } if tool == "files" => {
                place.paths = input["paths"].as_array().into_iter().flatten().filter_map(|p| p.as_str()).map(String::from).collect();
                // He sees them in the list in front of him.
                let is_shown = |path: &String| ready.view.scene.items.iter().any(|i| Some(i.name.as_str()) == path.rsplit(['/', '\\']).next());
                matter.deed.seen = before.untouched && !place.paths.is_empty() && place.paths.iter().all(is_shown);
            }
            Line::Use { .. } | Line::Open { .. } => {
                (place.label, place.is_command) = (line.to_string(), true);
            }
            _ => {}
        }
        matter.place = place;
    }

    async fn usual_matter(&self, line: &Line, ready: &mut Ready, words: &str, before: &Before) -> Result<Option<Matter>, Report> {
        let is_press = matches!(line, Line::Press { button: Button::Left, .. } | Line::Toggle { .. } | Line::Choose { .. });
        match ready.found.as_ref().map(|f| f.target) {
            Some(Target::At(at)) if is_press => self.matter_at(at, line, ready, words, before).await,
            _ => Ok(self.matter_of(line, ready, words, before).await),
        }
    }

    /// A bare place. What is there comes from the screen, else from the model, and else it is only
    /// known what kind of window it is. The first words that sound risky count.
    async fn matter_at(&self, at: Point, line: &Line, ready: &mut Ready, words: &str, before: &Before) -> Result<Option<Matter>, Report> {
        let (scene, app) = (ready.view.scene.clone(), ready.app.clone());
        let title = scene.window.as_ref().map(|w| format!("\nwindow \"{}\"", w.title)).unwrap_or_default();
        let under = place::under(&scene, at);
        let is_told = under.is_some() || place::is_told(words);
        // What stands beside it only matters if nothing is known about the place itself.
        let listed = under.or_else(|| if is_told { None } else { place::beside(&scene, at) }).map(|i| i.line(None) + &title);
        for words in [Some(words.to_string()), listed].into_iter().flatten() {
            if let Some(risk) = risk::press(&words, &app) {
                self.refresh(&mut ready.view).await;
                return Ok(Some(deeds::about(risk, &words, &ready.view.scene, before.untouched)));
            }
        }
        if is_told {
            return Ok(None);
        }
        if let Line::Press { name: Some(name), .. } = line
            && place::has_words(name)
        {
            let Some(risk) = risk::press(&format!("button \"{name}\"{title}"), &app) else { return Ok(None) };
            self.refresh(&mut ready.view).await;
            return Ok(Some(deeds::as_named(risk, name, &ready.view.scene, before.untouched)));
        }
        let can_say = before.may_ask_name && matches!(line, Line::Press { .. });
        match place::ground(&scene, at) {
            Ground::Canvas => Ok(None),
            _ if can_say => Err(Report { wants_name: true, kept_out: true, ..Report::failed(WHAT_IS_THERE) }),
            Ground::Lasting => Ok(Some(deeds::unknown(&scene, at))),
            Ground::Plain => Ok(None),
        }
    }

    async fn matter_of(&self, line: &Line, ready: &mut Ready, words: &str, before: &Before) -> Option<Matter> {
        let app = ready.app.clone();
        match line {
            Line::Press { button: Button::Left, .. } | Line::Toggle { .. } | Line::Choose { .. } => {
                let own = words.lines().next().unwrap_or_default();
                let name = own.split('"').nth(1).unwrap_or_default();
                // A link or an icon that is a program. Who sorts his files only picks it.
                if starts_a_program_file(name) && !deeds::only_picks(&before.said) {
                    return Some(deeds::of_card(Approval { area: None, ..risk::approval(Risk::Install, name) }));
                }
                let risk = risk::press(words, &app)?;
                // The newest list, because the yes is for exactly what is there now.
                self.refresh(&mut ready.view).await;
                Some(deeds::about(risk, words, &ready.view.scene, before.untouched))
            }
            Line::Key { combo, .. } => {
                let combo = deeds::strokes(combo).into_iter().next().filter(|s| deeds::is_a_deed(s))?;
                self.refresh(&mut ready.view).await;
                let (body, scene, typed) = (self.body.clone(), ready.view.scene.clone(), before.typed.clone());
                let describe = move |i: &glider_core::Item| body.hands.describe(Target::Id(i.id)).unwrap_or_else(|| i.line(None));
                let (risk, words) = blocking(move || deeds::key(&combo, &typed, &app, &scene, describe)).await.flatten()?;
                Some(deeds::about(risk, &words, &ready.view.scene, before.untouched))
            }
            Line::Type { text } if deeds::presses_a_control(text, &ready.view.scene).is_some() => {
                // Nothing here takes text, so a space or a new line presses what has the focus.
                self.refresh(&mut ready.view).await;
                let item = deeds::presses_a_control(text, &ready.view.scene)?.clone();
                let body = self.body.clone();
                let words = blocking(move || body.hands.describe(Target::Id(item.id)).unwrap_or_else(|| item.line(None))).await?;
                let risk = risk::press(&words, &app)?;
                Some(deeds::about(risk, &words, &ready.view.scene, before.untouched))
            }
            Line::Type { text } | Line::Set { text, .. } if deeds::tabs_to_a_control(text, &ready.view.scene, &app).is_some() => {
                let (risk, words) = deeds::tabs_to_a_control(text, &ready.view.scene, &app)?;
                Some(deeds::about(risk, &words, &ready.view.scene, false))
            }
            Line::Type { text } | Line::Set { text, .. } if text.contains(['\n', '\r']) => {
                // In a terminal or a chat, every new line is an Enter.
                let focused = ready.view.scene.items.iter().find(|i| i.focused).map(|i| i.line(None)).unwrap_or_default();
                let words = if words.is_empty() { focused } else { words.to_string() };
                let risk = text.split(['\n', '\r']).find_map(|l| risk::enter(l, &words, &app))?;
                let mut m = deeds::about(risk, &words, &ready.view.scene, false);
                m.deed.exact = text.clone();
                Some(m)
            }
            Line::Drag { path, .. } => {
                let last = before.view.find(&self.body, path.last()?).ok()?;
                let words = self.words_on(Some(&last)).await;
                let lower = words.to_lowercase();
                (lower.contains("recycle bin") || lower.contains("trash")).then(|| deeds::about(Risk::Delete, &words, &ready.view.scene, before.untouched))
            }
            Line::Open { what } if starts_a_program_file(what) => Some(deeds::of_card(Approval { area: None, ..risk::approval(Risk::Install, what) })),
            Line::Open { what } if deeds::carries_words(what, &before.said, &ready.view.scene) => {
                let card = Approval { title: "Open this link?".into(), detail: cut(what, 400), yes: "Open".into(), risk: Risk::Send, area: None };
                let mut m = deeds::of_card(card);
                m.doubt = true;
                Some(m)
            }
            Line::Use { tool, input } if tool == "agent" => deeds::handed_over(input["task"].as_str()?, &before.said),
            Line::Use { tool, input } => {
                let (more, tool, input) = (self.more.clone(), tool.clone(), input.clone());
                blocking(move || more.risk(&tool, &input)).await.flatten().map(deeds::of_card)
            }
            _ => None,
        }
    }

    async fn refresh(&self, view: &mut View) {
        if !view.fresh {
            self.read_again(view).await;
        }
    }

    async fn read_again(&self, view: &mut View) {
        let body = self.body.clone();
        if let Some(scene) = blocking(move || read(&body)).await {
            view.scene = Arc::new(scene);
            (view.stale, view.fresh) = (false, true);
        }
    }

    /// Does it. Returns soon after `stop` is cancelled.
    pub async fn carry_out(&self, ready: Ready, picture_box: (u32, u32), stop: Stop) -> Report {
        let mind = self.mind.clone();
        // Something that must not happen twice is written down before it goes out.
        let may_go = match (ready.ticket, ready.reach) {
            (None, _) => true,
            (Some(ticket), Reach::Lasting) => blocking(move || mind.sending(ticket)).await.unwrap_or(false),
            (Some(ticket), _) => mind.sending(ticket),
        };
        // The user may have said stop while the question was being decided or the disk was slow.
        if stop.is_cancelled() {
            return stopped();
        }
        if !may_go {
            return Report::failed("Glider could not write down that it is about to do this, so it did not do it");
        }
        let began = Instant::now();
        let report = self.work(ready, picture_box, stop).await;
        Report { ms: began.elapsed().as_millis().try_into().unwrap_or(u32::MAX), ..report }
    }

    /// A real picture that shows what the user wants, chosen by a model that sees them. None if none fits.
    async fn model_for(&self, words: &str, wish: &str, stop: &Stop) -> Option<(Model, Picture)> {
        let library = self.library.as_ref()?;
        let began = std::time::Instant::now();
        // One that was found in the browser needs no search and no choice.
        if words.starts_with("https://") && !words.contains(char::is_whitespace) {
            let name = wish.split([',', '.', ':']).next().unwrap_or(wish).to_string();
            let none = Picture { w: 1, h: 1, covers: Area::default(), bytes: Vec::new().into(), mime: "image/png", print: Default::default() };
            let model = Model { title: name, credit: "from the page".into(), small: none, large: words.into() };
            let large = library.large(&model).await?;
            return Some((model, large));
        }
        let mut all = library.find(words).await;
        let tell = |what: String| if std::env::var_os("GLIDER_TELL").is_some() { eprintln!("{:6.2} s  {what}", began.elapsed().as_secs_f32()) };
        tell(format!("{} pictures for \"{words}\"", all.len()));
        if all.is_empty() || stop.is_cancelled() {
            return None;
        }
        // The article with this very name shows the thing itself: "Mona Lisa", "Taj Mahal".
        if words.contains(char::is_uppercase) && all[0].title.eq_ignore_ascii_case(words) {
            let model = all.swap_remove(0);
            let large = library.large(&model).await.unwrap_or_else(|| model.small.clone());
            return Some((model, large));
        }
        let system = "You choose the picture that a painter will copy. Answer only with its number, or 0 if none shows what is wanted. Best is a clear, \
                      beautiful picture with the subject large and whole, without text, frame or watermark. A famous work must be the original.";
        let setup = Setup { model: self.settings.model.clone(), system: system.into(), effort: Effort::Low, max_output: 2_000, ..Setup::default() };
        let mut chat = (self.chat)(setup).ok()?;
        let mut ask = vec![Input::Text(format!("Wanted: {wish}"))];
        for (n, m) in all.iter().enumerate() {
            ask.push(Input::Text(format!("Picture {}: {}", n + 1, cut(&m.title, 80))));
            ask.push(Input::Picture(m.small.clone()));
        }
        let reply = chat.turn(ask, &mut |_| {}, stop).await.ok()?;
        tell(format!("chosen: {}", cut(&reply.text, 80)));
        let number: usize = reply.text.split(|c: char| !c.is_ascii_digit()).find(|w| !w.is_empty())?.parse().ok()?;
        let at = number.checked_sub(1).filter(|n| *n < all.len())?;
        let model = all.swap_remove(at);
        let large = library.large(&model).await.unwrap_or_else(|| model.small.clone());
        tell(format!("{} {}x{}", model.title, large.w, large.h));
        Some((model, large))
    }

    /// A picture that never was. None if nobody here can make one.
    async fn imagined(&self, wish: &Wish, at: Area, is_placed: bool, view: &View, stop: &Stop) -> Option<Result<Report, String>> {
        let maker = self.imagine.as_ref()?;
        let last = self.made.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let is_new = !wish.change && wish.from.is_empty();
        let (mut place, mut part, mut name) = (at, None, wish.name.clone());
        let old = if is_new {
            None
        } else if wish.from.is_empty() {
            let Some(last) = last else { return Some(Err("there is no picture of yours yet. To change another one add: from \"file\" or from @x,y,w,h".into())) };
            place = last.at;
            if is_placed {
                // The user means a part of it: only that is made anew.
                let of = |v: i32, from: i32, long: i32| (v - from) as f32 / long.max(1) as f32;
                part = Some([of(at.x, last.at.x, last.at.w), of(at.y, last.at.y, last.at.h), at.w as f32 / last.at.w.max(1) as f32, at.h as f32 / last.at.h.max(1) as f32]);
            }
            name = last.name;
            Some(last.picture)
        } else {
            match self.source(&wish.from, view).await.into_iter().next() {
                Some(p) => Some(p),
                None => return Some(Err(format!("there is no picture at {}", cut(&wish.from, 80)))),
            }
        };
        let face = &self.body.face;
        if is_new {
            face.dream(&wish.what, place);
        }
        let study = if wish.like.is_empty() { Vec::new() } else { self.source(&wish.like, view).await };
        let shape = if is_new { place.w as f32 / place.h.max(1) as f32 } else { 0.0 };
        // It is shown whole, in the middle of its place.
        let fit = move |p: &Picture| {
            let k = (place.w as f32 / p.w.max(1) as f32).min(place.h as f32 / p.h.max(1) as f32);
            let (w, h) = ((p.w as f32 * k) as i32, (p.h as f32 * k) as i32);
            Area::new(place.x + (place.w - w) / 2, place.y + (place.h - h) / 2, w, h)
        };
        let show = |p: &Picture| {
            face.copy(p.clone(), fit(p));
            face.hurry(QUICK);
        };
        let made = maker.make(glider_core::Wanted { what: wish.what.clone(), study, change: old.map(|o| (o, part)), shape }, &show, stop).await;
        let picture = match made {
            Ok(p) if !stop.is_cancelled() => p,
            other => {
                face.dream_over();
                return Some(Err(other.err().unwrap_or_else(|| "stopped".into())));
            }
        };
        if name.is_empty() {
            name = wish.what.split_whitespace().take(6).collect::<Vec<_>>().join(" ");
        }
        let place = fit(&picture);
        let file = face.keep(&picture, &name);
        *self.made.lock().unwrap_or_else(|e| e.into_inner()) = Some(Made { picture, at: place, name });
        let file = file.map(|p| format!(", file: {}", p.display())).unwrap_or_default();
        Some(Ok(Report::seen(Seen::Confirmed, format!("the picture is there{file}"))))
    }

    /// Pictures by words, as a file, or from the screen.
    async fn source(&self, what: &str, view: &View) -> Vec<Picture> {
        let numbers: Vec<i32> = what.strip_prefix('@').map(|n| n.split(',').filter_map(|n| n.trim().parse().ok()).collect()).unwrap_or_default();
        if let [x, y, w, h] = numbers[..] {
            let Some(at) = to_desktop(view.picture.as_deref(), Part { x, y, w, h }) else { return Vec::new() };
            let body = self.body.clone();
            let look = Look { at: LookAt::Area(at), max_w: 1600, max_h: 1600, sharp: true };
            return blocking(move || body.eyes.look(&look)).await.and_then(Result::ok).into_iter().collect();
        }
        let path = std::path::PathBuf::from(what);
        if path.is_absolute() {
            return blocking(move || std::fs::read(path).ok().filter(|b| b.len() < 20_000_000)).await.flatten().and_then(|b| glider_core::picture_of(&b)).into_iter().collect();
        }
        let Some(library) = &self.library else { return Vec::new() };
        library.find(what).await.into_iter().take(3).map(|m| m.small).collect()
    }

    /// The stronger model describes the picture for the painter. It knows nothing else, so it costs little.
    async fn paint_new(&self, wish: &str, stop: &Stop) -> Result<String, String> {
        let setup = Setup { model: self.settings.adviser.clone(), system: HOW_TO_PAINT.into(), effort: Effort::Medium, max_output: 8_000, ..Setup::default() };
        let mut chat = (self.chat)(setup).map_err(|e| format!("nobody can paint now: {e}"))?;
        let wish = format!("{wish}\nIt shall hang on a wall: real anatomy, a believable pose, the subject large, three to five tints, a fitting place and light.");
        let reply = chat.turn(vec![Input::Text(wish)], &mut |_| {}, stop).await.map_err(|e| format!("the painter gave up: {e}"))?;
        let text = reply.text.trim();
        // Some put a code fence around it.
        let text = text.split("```").nth(1).map_or(text, |t| t.split_once('\n').map_or(t, |(_, t)| t));
        let text = text.trim_start_matches("<svg scene>").trim_end_matches("</svg>").trim();
        if text.is_empty() {
            return Err("the painter sent nothing".into());
        }
        Ok(format!("<svg scene>\n{text}\n</svg>"))
    }

    async fn work(&self, ready: Ready, picture_box: (u32, u32), stop: Stop) -> Report {
        let view = ready.view.clone();
        match ready.todo {
            Todo::Nothing => Report::seen(Seen::Confirmed, ""),
            Todo::Act(ref act, _) => {
                let act = act.clone();
                self.act(act, ready, stop).await
            }
            Todo::Open(what) => {
                let what_to_open = what.clone();
                self.change(move |b| b.hands.open(&what_to_open)).await
            }
            Todo::Window(name, op) => self.change(move |b| b.hands.window(&name, op)).await,
            Todo::Tool(tool, input) => self.tool(&tool, input, &stop).await,
            Todo::Agent(task) => self.ask_agent(task, &stop).await,
            Todo::Show(mut placed) => {
                static NOTES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
                placed.key = NOTES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let mark = placed.key;
                self.body.face.show(placed);
                Report { mark, ..Report::seen(Seen::Confirmed, "") }
            }
            Todo::Draw(mut drawing, is_placed) => {
                if let Some(wish) = to_paint(&drawing.svg) {
                    let wish = Wish::read(wish);
                    match self.imagined(&wish, drawing.at, is_placed, &view, &stop).await {
                        Some(Ok(report)) => return report,
                        Some(Err(_)) if stop.is_cancelled() => return stopped(),
                        Some(Err(why)) => return Report::failed(format!("no picture came: {}", cut(&why, 200))),
                        None if wish.change => return Report::failed("nobody here can change pictures"),
                        // Where nobody can make one, it paints from a real picture.
                        None => {}
                    }
                    let (words, wish) = (wish.name.as_str(), wish.what.as_str());
                    if let Some((model, picture)) = self.model_for(words, wish, &stop).await {
                        let kept = self.body.face.keep_painting(&picture, drawing.at, if words.starts_with("https://") { &model.title } else { words });
                        let seconds = self.body.face.copy(picture, drawing.at);
                        let file = kept.map(|p| format!(", and will be a file for any program within a minute: {}", p.display())).unwrap_or_default();
                        return Report::seen(Seen::Confirmed, format!("painted from \"{}\" {}, takes {seconds:.0} s{file}", cut(&model.title, 60), cut(&model.credit, 80)));
                    }
                    if stop.is_cancelled() {
                        return stopped();
                    }
                    match self.paint_new(wish, &stop).await {
                        Ok(scene) => drawing = Drawing { svg: scene, with: DrawWith::Brush, ..drawing },
                        Err(why) => return Report::failed(why),
                    }
                }
                let seconds = self.body.face.draw(drawing);
                Report::seen(Seen::Confirmed, if seconds > 0.0 { format!("takes {seconds:.0} s") } else { String::new() })
            }
            Todo::Loop(it) => Box::pin(self.go_round(*it, &stop)).await,
            Todo::Paint { from, to } => {
                let body = self.body.clone();
                let look = Look { at: LookAt::Area(from), max_w: 1600, max_h: 1600, sharp: true };
                match blocking(move || body.eyes.look(&look)).await {
                    Some(Ok(picture)) => Report::seen(Seen::Confirmed, format!("takes {:.0} s", self.body.face.copy(picture, to))),
                    _ => Report::failed("the original could not be seen"),
                }
            }
            Todo::Wait { cond, limit } => self.wait(cond, limit, view, ready.found, &stop).await,
            Todo::Look(at, sharp) => {
                let (body, (max_w, max_h)) = (self.body.clone(), picture_box);
                match blocking(move || body.eyes.look(&Look { at, max_w, max_h, sharp })).await {
                    Some(Ok(picture)) => Report { picture: Some(picture), ..Report::default() },
                    Some(Err(e)) => Report::failed(format!("nothing can be seen: {}", cut(&e.to_string(), 120))),
                    None => Report::failed("nothing can be seen"),
                }
            }
            Todo::Find(words) => self.find(words).await,
            Todo::Each(name) => {
                let body = self.body.clone();
                let list = blocking(move || {
                    let ask = Read { find: Some(name.clone()), limit: 400, ..Read::default() };
                    let scene = body.hands.read(&ask).unwrap_or_default();
                    by_name(&scene, &name, None).into_iter().map(|i| Found { target: Target::Id(i.id), item: Some(i.clone()) }).collect::<Vec<_>>()
                });
                let found = list.await.unwrap_or_default();
                if found.is_empty() { Report { sign: Some(Sign::TargetMissing), ..Report::failed("nothing here has this name") } } else { Report { found, ..Report::default() } }
            }
        }
    }

    async fn act(&self, act: Act, mut ready: Ready, stop: Stop) -> Report {
        let before = ready.view.scene.clone();
        let pressed = self.tab.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        if let (Act::Keys { combo, .. }, Some(tab)) = (&act, &pressed)
            && combo == "ctrl+w"
            && !self.is_the_open_tab(tab, &before).await
        {
            return Report::failed(format!("the tab \"{}\" did not open, so nothing was closed", cut(tab, 60)));
        }
        let looks_for_change = matches!(ready.todo, Todo::Act(_, Wanted::Change)) || matches!(act, Act::Scroll { .. });
        let print = if before.thin || looks_for_change { self.small_look().await } else { None };
        ready.print = print.filter(|_| before.thin);
        if stop.is_cancelled() {
            return stopped();
        }
        let (body, its_stop, doing) = (self.body.clone(), stop.clone(), act.clone());
        let began = std::time::Instant::now();
        let Some(outcome) = blocking(move || body.hands.act(&doing, &its_stop)).await else { return Report::failed("the step broke down in the middle, look before trying again") };
        glider_core::trail::note(&format!("        hands {} ms", began.elapsed().as_millis()));
        if !outcome.ok {
            return trouble(outcome);
        }
        if let (Act::Press { .. }, Some(item)) = (&act, ready.found.as_ref().and_then(|f| f.item.as_ref()).filter(|i| i.kind == glider_core::Kind::Tab)) {
            *self.tab.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(item.name.clone());
        }
        let Todo::Act(_, wanted) = &ready.todo else { return Report::default() };
        // Whoever hears "no change" may do it again. After a step that lasts, that is only said when it is quite sure.
        let hasty = ready.matter.is_none() && (ready.reach == Reach::Harmless || is_light(&act, &ready));
        let is_open_tab = matches!(act, Act::Press { button: Button::Left, times: 1, .. }) && ready.found.as_ref().and_then(|f| f.item.as_ref()).is_some_and(|i| i.kind == glider_core::Kind::Tab && i.on == Some(true));
        let mut report = match wanted {
            // Nothing can change, so nobody looks for it.
            Wanted::Change if is_open_tab => Report::seen(Seen::Confirmed, "it was the open tab already"),
            // A list says by itself how far it went. A wheel says nothing, so only the picture can tell.
            Wanted::Whatever if outcome.note.starts_with("nothing moved") => Report::seen(Seen::Nothing, outcome.note.clone()),
            Wanted::Whatever if outcome.note.starts_with("turned the wheel") && !self.something_moves(print).await => Report::seen(Seen::Nothing, "the wheel turned and nothing moved"),
            Wanted::Whatever => Report::seen(Seen::Confirmed, ""),
            // In a row of keys nobody needs the list in between. That the picture is another one is the proof.
            Wanted::Change if print.is_some() && only_moves(&act) && self.something_moves(print).await => Report { stale: true, pixels: Some(true), ..Report::seen(Seen::Confirmed, "") },
            Wanted::Change => self.see_what_came(&before, print, ready.print, hasty).await,
            // The hands have read the field again and again until it said this. To read the whole window as well takes a second.
            Wanted::Value(_) if matches!(act, Act::Type { .. }) && shows_the_text(&outcome.note) => Report { stale: true, ..Report::seen(Seen::Confirmed, "") },
            // A dropdown is looked at by the hands until it says what was chosen.
            Wanted::Value(want) if matches!(act, Act::Choose { .. }) && outcome.note.ends_with(&format!(" is \"{want}\" now")) => Report { stale: true, ..Report::seen(Seen::Confirmed, "") },
            Wanted::Value(want) => self.see_value(&ready, want, &before).await,
            Wanted::Focus => self.see_focus(&ready, &before).await,
            // The hands have asked the switch itself already. To read the whole window for it would take seconds in a mail program.
            Wanted::On(_) if says_its_state(&outcome.note) => Report { stale: true, ..Report::seen(Seen::Confirmed, "") },
            Wanted::On(want) => self.see_switch(&ready, *want).await,
        };
        // Neither the picture nor the list has changed, so it never arrived. Once more by another way, but only where a
        // second press can do no harm: never what sends, deletes or pays.
        let is_lost = matches!(report.seen, Some(Seen::Nothing)) || report.note == NO_CHANGE && print.is_some() && self.small_look().await == print;
        if is_lost && ready.matter.is_none() && !stop.is_cancelled() && let Some(second) = self.another_way(&act, &ready).await {
            let (body, its_stop) = (self.body.clone(), stop.clone());
            if let Some(o) = blocking(move || body.hands.act(&second, &its_stop)).await.filter(|o| o.ok) {
                let again = self.see_what_came(&before, print, ready.print, hasty).await;
                if again.seen == Some(Seen::Confirmed) {
                    report = Report { note: if again.note.is_empty() { "second try".into() } else { format!("second try, {}", again.note) }, how: o.how, ..again };
                }
            }
        }
        if report.note.is_empty() && report.seen != Some(Seen::Confirmed) {
            report.note = outcome.note;
        }
        (report.undo, report.how) = (way_back(&act, &ready), outcome.how);
        report.item = ready.found.and_then(|f| f.item);
        report
    }

    /// Opens or moves a window.
    async fn change(&self, work: impl FnOnce(&Body) -> Outcome + Send + 'static) -> Report {
        let body = self.body.clone();
        let Some(outcome) = blocking(move || work(&body)).await else { return Report::failed("it broke down in the middle") };
        if !outcome.ok {
            return trouble(outcome);
        }
        // The hands have seen the window come. Whoever needs its controls reads them then.
        Report { stale: true, ..Report::seen(Seen::Confirmed, outcome.note) }
    }

    /// Whether this tab is the one in front. A slow browser gets a moment. If nothing on the screen tells, it counts.
    async fn is_the_open_tab(&self, tab: &str, before: &Arc<Scene>) -> bool {
        let is_open = |scene: &Scene| {
            let title = scene.window.as_ref().map(|w| w.title.as_str()).unwrap_or_default();
            let mut fits = scene.items.iter().filter(|i| i.kind == glider_core::Kind::Tab && i.name == tab).peekable();
            title.contains(tab) || fits.peek().is_none() || fits.any(|i| i.on != Some(false))
        };
        if is_open(before) {
            return true;
        }
        for wait in [0, 80, 200] {
            pause(wait).await;
            if is_open(&*self.now().await) {
                return true;
            }
        }
        false
    }

    pub(crate) async fn small_look(&self) -> Option<u64> {
        let body = self.body.clone();
        blocking(move || body.eyes.look(&SMALL)).await?.ok().map(|p| p.print)
    }

    /// A list that is read too early shows nothing new, and to read it again costs a second on a long page. A small look
    /// costs next to nothing, so it says when it is time. False = nothing moved.
    async fn something_moves(&self, print: Option<u64>) -> bool {
        self.moves_within(print, Duration::from_millis(300)).await
    }

    pub(crate) async fn moves_within(&self, print: Option<u64>, longest: Duration) -> bool {
        let began = Instant::now();
        while print.is_some() && began.elapsed() < longest && self.small_look().await == print {
            pause(15).await;
        }
        print.is_none() || began.elapsed() < longest
    }

    /// What a step has changed. The list is read as soon as something moves. If nothing does, it is read anyway while
    /// the picture is still being watched, so a step without an effect costs one reading and no waiting on top of it.
    async fn see_what_came(&self, before: &Arc<Scene>, print: Option<u64>, thin: Option<u64>, hasty: bool) -> Report {
        const SOONEST: Duration = Duration::from_millis(90);
        if print.is_none() {
            return self.see_change(before, thin, hasty).await;
        }
        let moves = self.something_moves(print);
        tokio::pin!(moves);
        let early = tokio::select! { biased; moved = &mut moves => Some(moved), () = tokio::time::sleep(SOONEST) => None };
        if early == Some(true) {
            return self.see_change(before, thin, hasty).await;
        }
        let (moved, first) = tokio::join!(async { match early { Some(m) => m, None => moves.await } }, self.now());
        if !looks_same(&first, before) {
            return Report { note: what_is_new(&first, before), looked: self.small_look().await, scene: Some(first), ..Report::seen(Seen::Confirmed, "") };
        }
        // It moved while the list was being read, or right behind it.
        if !hasty || moved || self.small_look().await != print {
            return self.see_change(before, thin, hasty).await;
        }
        let seen = if thin.is_some() { Seen::Nothing } else { Seen::CannotTell };
        Report { scene: Some(first), looked: print, pixels: thin.map(|_| false), ..Report::seen(seen, NO_CHANGE) }
    }

    /// Another way for a press that did not arrive: a real click on the same control, where it is now.
    async fn another_way(&self, act: &Act, ready: &Ready) -> Option<Act> {
        let Act::Press { on: Target::Id(_), button: Button::Left, times: 1, hold } = act else { return None };
        if ready.reach != Reach::Harmless || !hold.is_empty() {
            return None;
        }
        // To press these twice is the same as once. "New mail" is none of them: a slow program would open two.
        let item = ready.found.as_ref()?.item.as_ref().filter(|i| matches!(i.kind, glider_core::Kind::Tab | glider_core::Kind::TreeItem | glider_core::Kind::Edit))?;
        let title = ready.view.scene.window.as_ref().map(|w| w.title.as_str()).unwrap_or_default();
        if item.on == Some(true) || item.focused || !item.name.is_empty() && title.contains(item.name.as_str()) {
            return None;
        }
        let place = self.area_of(ready.found.as_ref()).await?;
        Some(Act::Press { on: Target::At(place.center()), button: Button::Left, times: 1, hold: Vec::new() })
    }

    /// Ends when the picture has kept still for so long.
    async fn calm(&self, long: Duration) {
        let (mut last, mut since) = (self.small_look().await, Instant::now());
        while since.elapsed() < long {
            pause(100).await;
            let now = self.small_look().await;
            if now != last {
                (last, since) = (now, Instant::now());
            }
        }
    }

    /// Whoever waits for one thing has to hear when it went another way: "Game over", "Connection lost", "Sold out".
    /// Nobody can list all of these. So a title of the front window that never stood there before ends the wait, once
    /// it stays. The model looks, and may go on waiting: the same title does not wake it twice.
    async fn is_over(&self) -> String {
        const SURE: Duration = Duration::from_millis(1500);
        let titles = || {
            let body = self.body.clone();
            async move { blocking(move || body.hands.windows()).await.unwrap_or_default() }
        };
        let known = |title: &str| self.titles.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(title_alone(title));
        let first = titles().await.into_iter().find(|w| w.front);
        let front = first.as_ref().map(|w| w.hwnd);
        known(&first.map(|w| w.title).unwrap_or_default());
        let mut since: Option<(String, Instant)> = None;
        loop {
            pause(500).await;
            let title = titles().await.into_iter().find(|w| Some(w.hwnd) == front).map(|w| w.title).unwrap_or_default();
            let alone = title_alone(&title);
            let is_new = !alone.is_empty() && !self.titles.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains(&alone);
            match &since {
                _ if !is_new => since = None,
                Some((same, at)) if *same == alone => {
                    if at.elapsed() >= SURE {
                        known(&title);
                        return title;
                    }
                }
                _ => since = Some((alone, Instant::now())),
            }
        }
    }

    /// Looks a few times until something is different. Most programs answer within 100 ms.
    /// If only a frame around the button has changed and the picture is calm again, nothing more comes of a `hasty` step.
    async fn see_change(&self, before: &Arc<Scene>, print: Option<u64>, hasty: bool) -> Report {
        const LONG_ENOUGH: Duration = Duration::from_millis(200);
        let mut scene = before.clone();
        let began = Instant::now();
        for wait in WAITS {
            // A long page takes half a second to read. Then two looks are enough, and nobody waits for five.
            if began.elapsed() > ENOUGH {
                break;
            }
            pause(wait).await;
            let looked = self.small_look().await;
            let body = self.body.clone();
            scene = blocking(move || read(&body)).await.map_or(scene, Arc::new);
            if !looks_same(&scene, before) {
                return Report { note: what_is_new(&scene, before), scene: Some(scene), looked, ..Report::seen(Seen::Confirmed, "") };
            }
            if print.is_some() && self.small_look().await.is_some_and(|now| Some(now) != print) {
                return Report { scene: Some(scene), pixels: Some(true), ..Report::seen(Seen::Confirmed, "") };
            }
            if hasty && looked.is_some() && began.elapsed() > LONG_ENOUGH && self.small_look().await == looked {
                break;
            }
        }
        let seen = if print.is_some() { Seen::Nothing } else { Seen::CannotTell };
        Report { scene: Some(scene), pixels: print.map(|_| false), ..Report::seen(seen, NO_CHANGE) }
    }

    /// Reads the field again.
    async fn see_value(&self, ready: &Ready, want: &str, before: &Arc<Scene>) -> Report {
        let mut last = None;
        let began = Instant::now();
        for wait in [0, 60, 200, 300] {
            if began.elapsed() > ENOUGH {
                break;
            }
            pause(wait).await;
            let scene = self.now().await;
            let item = ready.found.as_ref().and_then(|f| item_now(&scene, f));
            // An empty field often says nothing at all, and its name is no text in it.
            if want.is_empty() && item.is_some_and(|i| i.value.as_deref().unwrap_or_default().trim().is_empty()) {
                return Report { scene: Some(scene), ..Report::seen(Seen::Confirmed, "") };
            }
            last = item.and_then(|i| i.value.clone().or_else(|| Some(i.name.clone())));
            // A long text is cut off in the list.
            let is_there = last.as_deref().is_some_and(|is| same_value(is, want) || begins_alike(is, want));
            if is_there {
                return Report { scene: Some(scene), ..Report::seen(Seen::Confirmed, "") };
            }
        }
        match last {
            Some(is) => Report::seen(Seen::Partly, format!("it shows \"{}\"", cut(&is, 60))),
            None => self.see_change(before, ready.print, false).await,
        }
    }

    /// The cursor is in the field now, or something opened below it. One look, because a page may never say so.
    async fn see_focus(&self, ready: &Ready, before: &Arc<Scene>) -> Report {
        pause(25).await;
        let scene = self.now().await;
        let is_there = ready.found.as_ref().and_then(|f| item_now(&scene, f)).is_some_and(|i| i.focused);
        let is_new = !looks_same(&scene, before);
        let note = if is_new { what_is_new(&scene, before) } else { String::new() };
        let seen = if is_there || is_new { Seen::Confirmed } else { Seen::CannotTell };
        Report { scene: Some(scene), ..Report::seen(seen, note) }
    }

    async fn see_switch(&self, ready: &Ready, want: Option<bool>) -> Report {
        for wait in [0, 60, 200, 300] {
            pause(wait).await;
            let scene = self.now().await;
            let on = ready.found.as_ref().and_then(|f| item_now(&scene, f)).and_then(|i| i.on);
            if on.is_none() {
                return Report { scene: Some(scene), ..Report::seen(Seen::CannotTell, "it does not say whether it is on") };
            }
            if want.is_none() || on == want {
                return Report { scene: Some(scene), ..Report::seen(Seen::Confirmed, "") };
            }
        }
        Report::seen(Seen::Partly, "it did not change")
    }

    async fn now(&self) -> Arc<Scene> {
        let body = self.body.clone();
        Arc::new(blocking(move || read(&body)).await.unwrap_or_default())
    }

    async fn tool(&self, tool: &str, input: Value, stop: &Stop) -> Report {
        let answer = self.more.call(tool, input, stop).await;
        let text = cut(answer.text.trim(), ANSWER);
        let is_wrong = text.starts_with("WRONG:");
        let seen = if answer.failed || is_wrong { Seen::Failed } else { Seen::Confirmed };
        Report {
            error: if seen == Seen::Failed { cut(answer.text.trim(), ERROR) } else { String::new() },
            sign: is_wrong.then_some(Sign::MeasuredWrong),
            picture: answer.picture,
            fact: Some(format!("RESULT {tool}: {}", inner(&text))),
            // The whole answer is told once, as a fact.
            ..Report::seen(seen, if seen == Seen::Failed { cut(text.lines().next().unwrap_or_default(), 120) } else { String::new() })
        }
    }

    async fn ask_agent(&self, task: String, stop: &Stop) -> Report {
        let mut agent = match (self.agent)(&self.settings) {
            Ok(agent) => agent,
            Err(e) => return Report::failed(format!("the agent did not start: {e}")),
        };
        let face = self.body.face.clone();
        let mut news = |n: AgentNews| {
            if let AgentNews::Doing(what) = n {
                face.status(glider_core::Status::Working { label: cut(&what, 40) });
            }
        };
        match agent.ask(task, None, &mut news, stop).await {
            Ok(answer) => Report { fact: Some(format!("RESULT agent: {}", inner(&cut(answer.trim(), ANSWER)))), ..Report::seen(Seen::Confirmed, "") },
            Err(ChatError::Stopped) if stop.is_cancelled() => stopped(),
            Err(e) => {
                let error = cut(e.to_string().trim(), ERROR);
                let short = cut(error.lines().next().unwrap_or_default(), 200);
                Report { error, ..Report::failed(format!("the agent could not do it: {short}")) }
            }
        }
    }

    async fn wait(&self, cond: Cond, limit: Option<Duration>, view: View, found: Option<Found>, stop: &Stop) -> Report {
        if let (Cond::After(seconds), Some(_)) = (&cond, limit) {
            let (body, most) = (self.body.clone(), Duration::from_secs_f32(seconds.clamp(0.0, SOON.as_secs_f32())));
            blocking(move || {
                std::thread::sleep(most.min(Duration::from_millis(150)));
                body.eyes.settle(CALM.min(most), most)
            })
            .await;
            return if stop.is_cancelled() { stopped() } else { Report::default() };
        }
        let (is_lesson, was_opened, began) = (matches!(cond, Cond::User(_)), view.stale, Instant::now());
        let mut watch = self.watch(cond.clone(), view);
        let mut waited = match limit {
            Some(SOON) if watch.is_on_screen() => {
                let is_late = self.late.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&cond.to_string());
                let (most, calm) = if was_opened || is_late { (SOON_OPEN, DEAD_CALM[0]) } else { (SOON, DEAD_CALM[1]) };
                let waited = tokio::select! {
                    biased;
                    waited = watch.wait(Some(most), stop) => waited,
                    () = self.calm(calm) => match watch.once().await {
                        Some(found) => Waited::Yes(found),
                        None => Waited::TooLong,
                    },
                };
                if matches!(waited, Waited::TooLong) && !is_late {
                    self.late.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(cond.to_string());
                }
                waited
            }
            None if matches!(cond, Cond::Window(_)) => tokio::select! {
                biased;
                waited = watch.wait(None, stop) => waited,
                title = self.is_over() => return Report::failed(format!("the window turned to \"{}\" instead. If it can still come, write the same until again", cut(&title, 80))),
            },
            _ => watch.wait(if is_lesson { Some(NUDGE) } else { limit }, stop).await,
        };
        if is_lesson && matches!(waited, Waited::TooLong) {
            // The learner looks for it. Show the place once more, then wait as long as it takes.
            if let Some(found) = found {
                let area = self.area_of(Some(&found)).await;
                self.body.face.show(Placed { show: Show::Circle { on: found.target, label: None }, area, key: 0 });
            }
            waited = watch.wait(limit, stop).await;
        }
        match waited {
            Waited::Yes(found) => Report { found: found.into_iter().collect(), scene: watch.scene.take(), ..Report::default() },
            Waited::Stopped => stopped(),
            Waited::TooLong => Report { sign: Some(Sign::ExpectFailed), ..Report::failed(format!("not true after {:.0} s", began.elapsed().as_secs_f32().max(1.0))) },
        }
    }

    async fn find(&self, words: String) -> Report {
        let (body, ask) = (self.body.clone(), Read { find: Some(words.clone()), limit: 25, ..Read::default() });
        let scene = blocking(move || body.hands.read(&ask).unwrap_or_default()).await.unwrap_or_default();
        let lines: Vec<String> = scene.items.iter().take(25).map(|i| i.line(None)).collect();
        let list = if lines.is_empty() { "nothing".to_string() } else { format!("\n{}", lines.join("\n")) };
        Report { fact: Some(format!("FOUND for \"{}\": {list}", cut(&words, 60))), ..Report::default() }
    }

    /// Like `put_back`, but leaves alone what somebody else has changed since.
    pub async fn put_back_own(&self, undo: Undo, stop: &Stop) -> Outcome {
        let scene = self.now().await;
        if undo.is_ours(&scene) { self.put_back(undo, stop).await } else { Outcome::failed("it was changed since, so it stays") }
    }

    /// Puts something back the way it was.
    pub async fn put_back(&self, undo: Undo, stop: &Stop) -> Outcome {
        let (body, stop) = (self.body.clone(), stop.clone());
        blocking(move || body.hands.act(&undo.act, &stop)).await.unwrap_or_else(|| Outcome::failed("it broke down"))
    }
}

// ---------------------------------------------------------------- small helpers

/// `check "Alerts" is on now`: that is how the hands tell that they have asked the switch.
/// "typed into field "To"", and nothing about a different text.
fn shows_the_text(note: &str) -> bool {
    note.starts_with("typed into ") && !note.contains("; it ")
}

/// A plain button: neither its name nor its place says that it sends, pays, deletes or binds somebody to something.
fn is_light(act: &Act, ready: &Ready) -> bool {
    let Some(item) = ready.found.as_ref().and_then(|f| f.item.as_ref()) else { return false };
    matches!(act, Act::Press { button: Button::Left, times: 1, .. }) && stakes::is_light(&item.name, &ready.view.scene)
}

fn says_its_state(note: &str) -> bool {
    [" is on now", " is off now", " is on already", " is off already"].iter().any(|s| note.ends_with(s))
}

/// The one control a line begins with.
fn target(line: &Line) -> Option<&On> {
    match line {
        Line::Press { on, .. } | Line::Point { on } | Line::Set { on, .. } | Line::Choose { on, .. } | Line::Toggle { on, .. } => Some(on),
        Line::Scroll { on, .. } => on.as_ref(),
        Line::Drag { path, .. } => path.first(),
        Line::Look { at: Some(Where::On(on)) } | Line::Until { cond: Cond::User(on), .. } => Some(on),
        Line::Show { note } => match note {
            Note::Arrow { to: on, .. } | Note::Circle { on, .. } | Note::Underline { on } | Note::Spotlight { on } | Note::Step { on, .. } => Some(on),
            Note::Bubble { near, .. } => near.as_ref(),
            Note::Style { .. } | Note::Clear => None,
        },
        _ => None,
    }
}

fn show(note: &Note, found: Option<&Found>) -> Show {
    let on = found.map_or(Target::Id(0), |f| f.target);
    match note.clone() {
        Note::Arrow { label, .. } => Show::Arrow { to: on, label },
        Note::Circle { label, .. } => Show::Circle { on, label },
        Note::Underline { .. } => Show::Underline { on },
        Note::Spotlight { .. } => Show::Spotlight { on },
        Note::Step { n, text, .. } => Show::Step { n, on, text },
        Note::Bubble { text, near } => Show::Say { text, near: near.and(found).map(|f| f.target) },
        Note::Style { bubble, ink, size } => Show::Style { bubble, ink, size },
        Note::Clear => Show::Clear,
    }
}

/// The line by name, without anything that was typed.
pub fn named(line: &Line, found: Option<&Found>, words: &str) -> String {
    let item = found.and_then(|f| f.item.as_ref());
    let on = match (item, words.lines().next()) {
        (Some(i), _) if !i.name.trim().is_empty() => format!("{} \"{}\"", i.kind.word(), cut(i.name.trim(), 60)),
        _ if let (Line::Press { name: Some(name), .. }, false) = (line, place::is_told(words)) => format!("place \"{}\"", cut(name.trim(), 60)),
        (_, Some(first)) if !first.trim().is_empty() => cut(first.trim(), 60),
        (Some(i), _) => i.kind.word().to_string(),
        _ => "a place".to_string(),
    };
    match line {
        Line::Press { button: Button::Right, .. } => format!("press {on} right"),
        Line::Press { times: 2, .. } => format!("press {on} double"),
        Line::Press { .. } => format!("press {on}"),
        Line::Point { .. } => format!("point {on}"),
        Line::Set { .. } => format!("set {on}"),
        Line::Type { .. } => "type".into(),
        Line::Choose { option, .. } => format!("choose {on} \"{}\"", cut(option, 40)),
        Line::Toggle { .. } => format!("toggle {on}"),
        Line::Drag { .. } => format!("drag {on}"),
        Line::Look { .. } => "look".into(),
        Line::Show { note } => note.to_string().split(' ').next().unwrap_or_default().to_string(),
        Line::Draw { .. } => "draw".into(),
        Line::Use { tool, input } => deeds::tool_line(tool, input),
        other => cut(&other.to_string(), 120),
    }
}

/// A title without its numbers: "(3) Inbox" and "(4) Inbox", or a clock in it, are the same.
fn title_alone(title: &str) -> String {
    title.to_lowercase().split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

/// One of the keys that only move something, as in a list.
fn only_moves(act: &Act) -> bool {
    const KEYS: [&str; 14] = ["up", "down", "left", "right", "w", "a", "s", "d", "pageup", "pagedown", "home", "end", "tab", "shift+tab"];
    matches!(act, Act::Keys { combo, .. } if KEYS.contains(&combo.to_lowercase().as_str()))
}

/// Short words for the pill.
pub fn label(line: &Line, name: &str) -> String {
    let thing = name.split_once('"').and_then(|(_, r)| r.split_once('"')).map(|(n, _)| n).unwrap_or_default();
    let text = match line {
        Line::Press { .. } => format!("Pressing {thing}"),
        Line::Set { .. } | Line::Type { .. } => format!("Writing {thing}"),
        Line::Choose { option, .. } => format!("Choosing {option}"),
        Line::Toggle { .. } => format!("Switching {thing}"),
        Line::Open { what } => format!("Opening {what}"),
        Line::Use { tool, .. } => format!("Using {tool}"),
        // The user sees what it hangs on, not only that it hangs.
        Line::Until { cond, .. } => format!("Waiting for {cond}"),
        Line::Expect { .. } => "Waiting".into(),
        Line::Look { .. } | Line::Find { .. } => "Looking".into(),
        Line::Draw { .. } => "Drawing".into(),
        Line::Scroll { .. } => "Scrolling".into(),
        _ => "Working".into(),
    };
    cut(text.trim(), 28)
}

/// "on", "off" or the option: what a switch or a list will show afterwards.
fn becomes(line: &Line, item: Option<&glider_core::Item>) -> String {
    match line {
        Line::Toggle { to, .. } => match to.or_else(|| item.and_then(|i| i.on).map(|on| !on)) {
            Some(false) => "off".into(),
            _ => "on".into(),
        },
        Line::Choose { option, .. } => option.clone(),
        _ => String::new(),
    }
}

/// Looking and waiting are no steps: they are neither recorded nor asked about.
/// The whole name of a button that shows something or begins something empty, and changes nothing.
fn only_opens(name: &str) -> bool {
    const OPENS: &[&str] = &[
        "compose", "new mail", "new email", "new message", "new e mail", "new chat", "new tab", "search", "search mail", "find", "menu", "main menu", "inbox", "sent", "drafts",
        "settings", "home", "view", "insert", "help", "more options", "show more", "expand", "calendar", "contacts", "library",
    ];
    OPENS.contains(&plain(name).as_str())
}

fn is_recorded(line: &Line) -> bool {
    !matches!(line, Line::Look { .. } | Line::Find { .. } | Line::Expect { .. } | Line::Until { .. } | Line::Each { .. })
}

/// `why` is a reason, or a whole `FAILED: line -> why`.
fn kept_out(why: &str) -> Report {
    let note = match why.strip_prefix("FAILED:") {
        Some(rest) => rest.split_once(" -> ").map_or(rest, |(_, why)| why).trim().to_string(),
        None => format!("left out, this is known to fail here: {why}"),
    };
    Report { kept_out: true, ..Report::failed(note) }
}

fn stopped() -> Report {
    Report { blocked: Some(Blocked::Stopped), ..Report::failed("stopped") }
}

fn trouble(outcome: Outcome) -> Report {
    let note = match outcome.blocked {
        Some(Blocked::Password) => ONLY_THE_USER.to_string(),
        _ => outcome.note,
    };
    let sign = (outcome.blocked == Some(Blocked::Gone)).then_some(Sign::TargetMissing);
    Report { blocked: outcome.blocked, sign, how: outcome.how, ..Report::failed(note) }
}

fn item_now<'a>(scene: &'a Scene, found: &Found) -> Option<&'a glider_core::Item> {
    match found.target {
        Target::Id(id) => scene.item(id),
        Target::At(p) => scene.items.iter().filter(|i| i.area.contains(p)).min_by_key(|i| i64::from(i.area.w) * i64::from(i.area.h)),
    }
}

fn begins_alike(is: &str, want: &str) -> bool {
    let start = is.trim_end_matches(['…', '.']).trim();
    start.chars().count() >= 40 && want.split_whitespace().collect::<Vec<_>>().join(" ").starts_with(&start.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// The way back for a field, a tick or a choice.
fn way_back(act: &Act, ready: &Ready) -> Option<Undo> {
    let item = ready.found.as_ref()?.item.as_ref()?;
    let old = item.value.clone().unwrap_or_default();
    let wrote = match act {
        Act::Type { text, .. } | Act::Choose { option: text, .. } => Some(text.clone()),
        _ => None,
    };
    let act = match act {
        Act::Type { on: Some(on), replace: true, .. } => Act::Type { text: old, on: Some(*on), replace: true, enter: false },
        Act::Toggle { on, .. } => Act::Toggle { on: *on, to: Some(item.on?) },
        Act::Choose { on, .. } if !old.is_empty() => Act::Choose { on: *on, option: old },
        _ => return None,
    };
    Some(Undo { act, what: ready.name.clone(), wrote })
}

/// Nothing that matters is different. Where the cursor is does not matter: a press always moves it.
pub fn looks_same(a: &Scene, b: &Scene) -> bool {
    let window = |s: &Scene| s.window.as_ref().map(|w| (w.hwnd, w.title.clone()));
    window(a) == window(b)
        && a.items.len() == b.items.len()
        && a.items.iter().zip(&b.items).all(|(x, y)| (x.id, &x.name, &x.value, x.on, x.open, x.enabled) == (y.id, &y.name, &y.value, y.on, y.open, y.enabled))
}

fn what_is_new(now: &Scene, before: &Scene) -> String {
    match (&now.window, &before.window) {
        (Some(a), Some(b)) if a.hwnd == b.hwnd && a.title == b.title => String::new(),
        (Some(a), _) => format!("window \"{}\" is in front now", cut(&a.title, 50)),
        _ => String::new(),
    }
}
/// A drawing made for a large sheet, like a lesson, gets nearly the whole screen.
fn is_sheet(svg: &str) -> bool {
    let size = svg.split_once("viewBox=").and_then(|(_, rest)| rest.trim_start_matches(['"', '\'']).split(['"', '\'']).next());
    size.and_then(|s| s.split([' ', ',']).filter(|n| !n.is_empty()).nth(2)?.parse::<f32>().ok()).is_some_and(|w| w >= 1400.0)
}

