//! The loop that keeps everything alive: what happened comes in, what is new is drawn, and
//! then it sleeps. Nothing here ever waits for a model, a file or another thread.

use std::cell::RefCell;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use glider_core::*;
use glider_eyes::ScreenEyes;
use glider_screens::art::Tool;
use glider_screens::window::{ADDRESS, Ask, FIND, Facts, MESSAGE, Menu, Place, Tab, Tap};
use glider_screens::{bar, orb::Beat};
use glider_shell::{Heard, Pump, Shortcut, What, point_with, set_turn};
use glider_ui::{Event, Fonts, Gpu, Nav, Reply, Pointer};
use tokio::sync::oneshot;

use crate::shelf::{Picked, Shelf};

use crate::book::Book;
use crate::desk::Sheet;
use crate::film::Film;
use crate::escape::Escape;
use crate::follow::{Follow, Found};
use crate::face::{Link, News};
use crate::kit::{Kit, sooner, to_desktop, to_units};
use crate::orb::{Ground, OrbView};
use crate::prefs::{MODES, Prefs, Then};
use crate::seek::{Real, Seek};
use crate::web::{Order, Page};
use crate::win::WinView;
use crate::{Engine, clip, explorer, pixels};

pub struct Options {
    pub eyes: ScreenEyes,
    /// Commands after "/" that the engine understands: name and explanation.
    pub commands: Vec<(String, String)>,
    /// Open the main window at the start.
    pub window: bool,
    /// Only the orb, the pointer and the ink: Glider lives in another app, and that one has the windows.
    pub alone: bool,
    /// Hears in one word what Glider is doing, each time that changes: "resting", "waiting" (for its name), "listening"
    /// or "working".
    pub now: Option<Box<dyn Fn(&'static str)>>,
    /// Bring nothing up on the screen. For tests. Time is pretend then: every turn is one
    /// sixtieth of a second, however long it really takes.
    pub hidden: bool,
    /// Every turn counts as a sixtieth of a second, however long it took. For pictures.
    pub pretend: bool,
    /// Called once with everything when the first pictures are drawn, then after each turn.
    /// For tests that look at the result.
    pub watch: Option<Watcher>,
}

/// Gets the graphics device too, to make pictures with. Returning false ends the loop.
pub type Watcher = Box<dyn FnMut(&Watch, &mut Gpu) -> bool>;

/// What a test may look at.
pub struct Watch<'a> {
    pub orb: (&'a glider_ui::Canvas, Area),
    pub sheets: Vec<(&'a glider_ui::Canvas, Area)>,
    pub window: Option<(&'a glider_ui::Canvas, Area)>,
    pub facts: &'a Facts,
    pub seconds: f64,
    /// Notes that point at something: where that is, and whether they are hidden.
    pub notes: Vec<(u32, Area, bool)>,
}

/// While this file is in Glider's folder the user wants it off the screen, in every session.
pub const CLOSED: &str = "closed";

/// Commands that the screen does alone.
const COMMANDS: &[(&str, &str)] = &[
    ("/new", "Start a new chat"),
    ("/stop", "Stop what it does now"),
    ("/clear", "Wipe everything drawn on the screen"),
    ("/usage", "What this chat used"),
    ("/memory", "See and change what it remembers"),
    ("/tools", "What it can use on this PC"),
    ("/settings", "Everything you can choose"),
    ("/export", "Save this chat as a file"),
    ("/quit", "Close Glider completely"),
];
const CALL: i32 = 1;
/// The orb goes back to sleep after so many quiet seconds.
const QUIET: f64 = 9.0;
/// Half a sentence that is never finished stays this long.
const HALF_SAID: f64 = 4.0;
/// A finished one stays this long, also when the work has begun already.
const SAID: f64 = 0.7;

/// The words beside the control: what it is, for whom or how much, and what to say.
fn asks(a: &glider_core::Approval) -> String {
    let detail: String = a.detail.lines().find(|l| !l.trim().is_empty() && !a.title.contains(l.trim())).unwrap_or_default().chars().take(90).collect();
    let end = "Say yes or no.";
    if detail.is_empty() { format!("{}\n{end}", a.title) } else { format!("{}\n{detail}\n{end}", a.title) }
}

/// A question on a card of its own, with what could be answered.
fn asked(q: &glider_core::Question) -> String {
    let choices: String = q.choices.iter().map(|c| format!("\n- {c}")).collect();
    format!("{}{choices}", q.text)
}

/// The window the user is looking at, unless it is one of ours or the bare desktop.
fn front() -> Option<Area> {
    use crate::seek::{Ask, Real};
    let id = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() }.0 as isize;
    Real.about(id).map(|f| f.area).filter(|a| a.w > 60 && a.h > 60)
}

fn mouse_at() -> Option<Point> {
    let mut p = windows::Win32::Foundation::POINT::default();
    unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut p) }.ok()?;
    Some(Point::new(p.x, p.y))
}

/// Words on the screen that go by themselves: an answer, or how it ended.
struct Card {
    id: u32,
    until: f64,
}
/// An answer stays at least this long, and three times as long as it takes to read.
const ANSWER: f64 = 20.0;
/// "Sent to Maya" needs no more than a glance.
const GLANCE: f64 = 5.0;

/// Seconds that somebody needs to read this, unhurried.
fn reading(text: &str) -> f64 {
    2.5 + text.chars().count() as f64 / 14.0
}

thread_local! {
    static LIVE: RefCell<Option<Live>> = const { RefCell::new(None) };
}

struct Live {
    kit: Kit,
    link: Link,
    news: Receiver<News>,
    engine: Box<dyn Engine>,
    prefs: Prefs,
    /// Rows of the settings that come from the engine.
    rows: Vec<glider_screens::window::Setting>,
    commands: Vec<(String, String)>,
    book: Book,
    orb: OrbView,
    /// The microphone is on. The orb shows it only while Glider is awake.
    mic: bool,
    sheets: Vec<Sheet>,
    win: WinView,
    facts: Facts,
    shelf: Shelf,
    /// The facts are older than the book.
    stale: bool,
    filled: f64,
    question: Option<oneshot::Sender<String>>,
    /// The question that is on the screen right now.
    asked: Option<u32>,
    card: Option<Card>,
    /// What was said since the last thing the user wanted, and whether anything was shown.
    said: String,
    showed: bool,
    /// Which note on the screen belongs to which note of the brain.
    keys: Vec<(u32, u32)>,
    /// Keeps notes on their things.
    follow: Follow,
    /// Screens that have words on them.
    floors: Vec<(Area, f32)>,
    /// When the orb may fall asleep.
    rest: Option<f64>,
    /// The window it works in.
    seek: Seek,
    /// When the user's words go.
    heard_until: Option<f64>,
    called: f64,
    raised: f64,
    quit: bool,
    watch: Option<Watcher>,
    now: Option<Box<dyn Fn(&'static str)>>,
    told: &'static str,
    /// The first thing that went wrong while drawing, for the log.
    trouble: Option<String>,
    web: Page,
    film: Option<Film>,
    escape: Escape,
}

/// Runs until Glider is closed. Must be called on the main thread.
pub fn run(o: Options, link: Link, news: Receiver<News>, engine: Box<dyn Engine>) -> Result<()> {
    let mut pump = Pump::new()?;
    let (began, test) = (Instant::now(), o.hidden && !o.pretend);
    let live = Live::new(o, link.clone(), news, engine, &mut pump)?;
    if test {
        eprintln!("{:6.2} s  screen, on its own", began.elapsed().as_secs_f32());
    }
    LIVE.set(Some(live));
    link.wake_with(pump.waker());
    // While a window is dragged, Windows holds the loop and calls this instead.
    set_turn(|| {
        let _ = turn(glider_shell::take());
    });
    let mut turns = 0u32;
    let end = loop {
        let next = LIVE.with_borrow(|l| l.as_ref().and_then(Live::next));
        turns += 1;
        if test && turns.is_multiple_of(500) {
            // Shows a test who keeps an idle Glider awake.
            LIVE.with_borrow(|l| l.iter().for_each(|l| eprintln!("{:6.2} s  turn {turns}, {}", began.elapsed().as_secs_f32(), l.restless())));
        }
        let heard = pump.wait(next);
        match turn(heard) {
            Ok(Some(caret)) => pump.caret(caret),
            Ok(None) => break Ok(()),
            Err(e) => break Err(e),
        }
    };
    // Everything is let go while Windows is still there to clean up.
    glider_core::trail::note("closing");
    if let Some(live) = LIVE.take() {
        live.close(test);
    }
    glider_core::trail::note("the screen is let go");
    end
}

impl Live {
    /// Out of sight first: nobody should see Glider while it clears up.
    fn close(self, test: bool) {
        let mut at = Instant::now();
        let mut did = |what: &str| {
            if test {
                eprintln!("  closed {what}: {:.2} s", at.elapsed().as_secs_f32());
            }
            at = Instant::now();
        };
        let Live { kit, engine, orb, sheets, win, shelf, web, watch, book, .. } = self;
        drop((orb, sheets, win));
        did("windows");
        drop(web);
        did("browser");
        drop(engine);
        did("engine");
        drop((shelf, book, watch));
        did("books");
        // The driver can take seconds to give everything back. Windows does that when the program ends.
        std::mem::forget(kit);
    }
}

/// One turn. None = the end. Does nothing if a turn is running already.
fn turn(heard: Vec<Heard>) -> Result<Option<glider_ui::Rect>> {
    LIVE.with(|l| match l.try_borrow_mut() {
        Ok(mut l) => match l.as_mut() {
            Some(l) => l.turn(heard),
            None => Ok(None),
        },
        Err(_) => Ok(Some(Default::default())),
    })
}

fn main_screen(all: &[Screen]) -> Result<&Screen> {
    all.iter().find(|s| s.main).or(all.first()).context("no screen is on")
}

/// "Ctrl+Shift+Space". Letters, digits, F-keys and Space.
fn shortcut(text: &str) -> Option<Shortcut> {
    let mut s = Shortcut { ctrl: false, alt: false, shift: false, key: 0 };
    for part in text.split('+').map(|p| p.trim().to_ascii_lowercase()) {
        match part.as_str() {
            "ctrl" => s.ctrl = true,
            "alt" => s.alt = true,
            "shift" => s.shift = true,
            "space" => s.key = 0x20,
            p if p.len() == 1 && p.as_bytes()[0].is_ascii_alphanumeric() => s.key = p.as_bytes()[0].to_ascii_uppercase() as u16,
            p => s.key = 0x6F + p.strip_prefix('f')?.parse::<u16>().ok().filter(|n| (1..=24).contains(n))?,
        }
    }
    (s.key != 0 && (s.ctrl || s.alt)).then_some(s)
}

impl Live {
    fn new(o: Options, link: Link, news: Receiver<News>, engine: Box<dyn Engine>, pump: &mut Pump) -> Result<Live> {
        let prefs = Prefs::load();
        let screens = o.eyes.screens();
        let kit = Kit { gpu: Gpu::new()?, fonts: Fonts::new(), eyes: o.eyes, waker: pump.waker(), start: Instant::now(), pretend: o.pretend.then_some(0.0), hidden: o.hidden, recorded: prefs.all.in_recordings };
        let main = main_screen(&screens)?.clone();
        let mut orb = OrbView::new(&kit, &main)?;
        let win = WinView::new(&kit, &prefs.own, &main, &screens, o.alone)?;
        orb.facts.alone = o.alone;
        let sheets = screens.into_iter().enumerate().map(|(n, s)| Sheet::new(s, n)).collect();
        if !o.hidden {
            let keys: Vec<(String, Shortcut)> = prefs.all.shortcuts.iter().filter_map(|t| Some((t.clone(), shortcut(t)?))).collect();
            let list: Vec<Shortcut> = keys.iter().map(|k| k.1).collect();
            // Without a shortcut the orb can still be pressed and called by voice.
            if let Ok(got) = pump.shortcut(CALL, &list) {
                orb.facts.shortcut = keys.into_iter().find(|k| k.1 == got).map_or(String::new(), |k| k.0);
            }
        }
        orb.facts.mic = prefs.all.mic == Mic::Open;
        let facts = Facts { side_closed: prefs.own.side_closed, empty: true, memory_on: prefs.all.memory, folder: prefs.own.folder.clone(), ..Facts::default() };
        let mut commands: Vec<(String, String)> = COMMANDS.iter().map(|(a, b)| ((*a).into(), (*b).into())).collect();
        commands.splice(1..1, o.commands);
        let waker = pump.waker();
        let quit = link.clone();
        let look_again = pump.waker();
        let follow = Follow::new(kit.eyes.clone(), Real, move || look_again.wake());
        let mut l = Live {
            escape: Escape::new(move || quit.tell(News::Escape)),
            kit, link, news, engine, prefs, rows: Vec::new(), commands, book: Book::open(), mic: orb.facts.mic, orb, sheets, win, facts, shelf: Shelf::default(), stale: true, filled: 0.0,
            question: None, asked: None, card: None, said: String::new(), showed: false, keys: Vec::new(), follow, floors: Vec::new(), rest: None, seek: Seek::new(Real, move || waker.wake()), heard_until: None, called: -9.0, raised: 0.0, quit: false, watch: o.watch, now: o.now, told: "", trouble: None, web: Page::default(), film: Film::open(o.hidden),
        };
        l.still();
        if o.window {
            l.win.open(&l.kit);
        }
        Ok(l)
    }

    fn still(&mut self) {
        let still = self.prefs.own.less_motion;
        self.orb.bar.ui.still = still;
        self.win.win.ui.still = still;
        self.sheets.iter_mut().for_each(|s| s.stage.ui.still = still);
    }

    // -------------------------------------------------------------- the turn

    fn next(&self) -> Option<Duration> {
        self.escape.watch(!self.kit.hidden && (self.orb.facts.awake || self.book.is_busy() || self.sheets.iter().any(|s| s.stage.has_notes())));
        if self.kit.pretend.is_some() {
            return Some(Duration::ZERO);
        }
        let now = self.kit.now();
        let mut next = self.orb.due.next(now);
        for s in &self.sheets {
            next = sooner(next, s.due.next(now));
            // The mouse is only watched while something is there that it could point at.
            if !s.stage.is_empty() {
                next = sooner(next, Some(Duration::from_millis(60)));
            } else if s.wants_tidying() {
                next = sooner(next, Some(Duration::from_secs(5)));
            }
        }
        if !self.win.is_away() {
            next = sooner(next, self.win.due.next(now));
            next = sooner(next, self.win.win.ui.wake().map(|s| Duration::from_secs_f32(s.max(0.01))));
        }
        if self.orb.facts.typing {
            next = sooner(next, self.orb.bar.ui.wake().map(|s| Duration::from_secs_f32(s.max(0.01))));
        }
        if let Some(film) = &self.film {
            next = sooner(next, Some(Duration::from_secs_f64(film.wait(now).max(0.01))));
        }
        for t in [self.rest, self.heard_until, self.card.as_ref().map(|c| c.until)].into_iter().flatten() {
            next = sooner(next, Some(Duration::from_secs_f64((t - now).max(0.001))));
        }
        next
    }

    fn restless(&self) -> String {
        let due = |d: &crate::kit::Due| format!("{:?}{}", d.beat, if d.dirty { " dirty" } else { "" });
        let sheets: Vec<String> = self.sheets.iter().map(|s| format!("{} empty {}", due(&s.due), s.stage.is_empty())).collect();
        format!("orb {}, awake {}, typing {}, sheets {sheets:?}, window {} away {}", due(&self.orb.due), self.orb.facts.awake, self.orb.facts.typing, due(&self.win.due), self.win.is_away())
    }

    fn turn(&mut self, heard: Vec<Heard>) -> Result<Option<glider_ui::Rect>> {
        if let Some(t) = &mut self.kit.pretend {
            *t += 1.0 / 60.0;
        }
        for h in heard {
            self.happened(h)?;
        }
        while let Ok(n) = self.news.try_recv() {
            self.learn(n);
        }
        let now = self.kit.now();
        self.words_go(now);
        if self.rest.is_some_and(|t| now >= t) {
            self.sleep();
        }
        self.watch_mouse();
        self.keep_notes(now);
        if let Err(e) = self.draw(now) {
            if !self.kit.gpu.is_lost() {
                return Err(e);
            }
            // A new driver, or the PC woke up. Everything is made again and nothing is lost.
            self.trouble.get_or_insert(format!("{e:#}"));
            self.start_over()?;
        }
        let f = &self.orb.facts;
        let doing = if f.is_busy() { "working" } else if !f.mic { "resting" } else if f.awake { "listening" } else { "waiting" };
        if let Some(now) = self.now.as_ref().filter(|_| self.told != doing) {
            self.told = doing;
            now(doing);
        }
        if let Some(watch) = &mut self.watch {
            let w = Watch {
                orb: (self.orb.canvas(), self.orb.area()),
                sheets: self.sheets.iter().map(|s| (s.canvas(), s.screen.area)).collect(),
                window: self.win.shown.then(|| (self.win.canvas(), self.win.area())),
                facts: &self.facts,
                seconds: now,
                notes: self.sheets.iter().flat_map(|s| {
                    let (a, k) = (s.screen.area, s.screen.scale);
                    s.stage.tied().map(move |(id, r)| (id, to_desktop(r, (a.x, a.y), k), s.stage.is_hidden(id)))
                }).collect(),
            };
            self.quit |= !watch(&w, &mut self.kit.gpu);
        }
        Ok((!self.quit).then(|| self.win.caret(self.prefs.own.zoom())))
    }

    /// Words that were only there for a moment.
    fn words_go(&mut self, now: f64) {
        if self.heard_until.take_if(|t| now >= *t).is_some() {
            self.caption("");
        }
        // Nobody takes words away from under the mouse of somebody who reads them.
        let is_read = self.card.as_ref().is_some_and(|c| self.sheets.iter().any(|s| s.stage.is_near(c.id)));
        if let Some(c) = &mut self.card {
            if is_read {
                c.until = c.until.max(now + 4.0);
            }
            if now >= c.until {
                self.take_card();
            }
        }
    }

    // ------------------------------------------------ words on the screen

    /// The user's own words, under the orb. Nothing = away with them.
    fn caption(&mut self, words: &str) {
        self.orb.facts.hears = !words.is_empty();
        self.orb.due.dirty = true;
        let home = self.home_sheet().screen.area;
        for s in &mut self.sheets {
            s.stage.caption(if s.screen.area == home { words } else { "" });
            s.due.dirty = true;
        }
        if words.is_empty() {
            self.heard_until = None;
        }
    }

    /// The screen here. Its next words wait for a look at what lies there, if nobody has looked yet.
    fn sheet_with_ground(&mut self, at: Point) -> &mut Sheet {
        let area = self.sheet_at(at).screen.area;
        let is_known = self.kit.hidden || self.kit.recorded || self.floors.iter().any(|f| f.0 == area);
        let s = self.sheet_at(at);
        if !is_known {
            s.stage.expects_ground();
        }
        s
    }

    /// The screen the user is looking at, ready for words: it knows the mouse, and it waits for a look at what lies
    /// there if nobody has looked yet.
    fn sheet_for_words(&mut self) -> &mut Sheet {
        let at = front().filter(|_| !self.kit.hidden).map_or(self.orb.screen(), |a| a).center();
        let sees = !self.kit.hidden;
        let s = self.sheet_with_ground(at);
        if let Some(p) = mouse_at().filter(|p| sees && s.screen.area.contains(*p)) {
            s.stage.looks_at(((p.x - s.screen.area.x) as f32 / s.screen.scale, (p.y - s.screen.area.y) as f32 / s.screen.scale));
        }
        s.due.dirty = true;
        s
    }

    /// Writes an answer on the screen. It takes the place of the last one.
    fn write(&mut self, words: &str, seconds: f64) {
        let s = self.sheet_for_words();
        let id = s.stage.answer(words);
        let on = s.screen.area;
        for s in self.sheets.iter_mut().filter(|s| s.screen.area != on) {
            s.stage.take_answer();
            s.due.dirty = true;
        }
        self.card = Some(Card { id, until: self.kit.now() + seconds });
    }
    fn take_card(&mut self) {
        self.card = None;
        for s in &mut self.sheets {
            s.stage.take_answer();
            s.due.dirty = true;
        }
    }

    /// Notes stay with their things, and words stay where there is room.
    fn keep_notes(&mut self, now: f64) {
        if self.kit.hidden {
            return;
        }
        while let Some(n) = self.follow.news() {
            match n {
                Found::At(id, to) => self.note_at(id, to),
                Found::Hidden(id) => self.with_note(id, |s| s.stage.hide(id, true)),
                Found::Closed(id) => self.with_note(id, |s| s.stage.remove(id)),
                Found::Ground(area, g) => {
                    if let Some(s) = self.sheets.iter_mut().find(|s| s.screen.area == area) {
                        s.stage.ground(g);
                        s.due.dirty = true;
                    }
                }
            }
        }
        let mut all = Vec::new();
        for s in &self.sheets {
            let corner = (s.screen.area.x, s.screen.area.y);
            all.extend(s.stage.tied().map(|(id, r)| (id, to_desktop(r, corner, s.screen.scale))));
        }
        self.follow.these(&all);
        self.keys.retain(|(_, id)| self.sheets.iter().any(|s| s.stage.has(*id)));
        if let Some(c) = &self.card
            && !self.sheets.iter().any(|s| s.stage.has(c.id))
        {
            self.card = None; // The user pressed its X.
        }
        // While Glider is in recordings it would see its own words there.
        self.floors = self.sheets.iter().filter(|s| s.stage.has_notes() && !self.kit.recorded).map(|s| (s.screen.area, s.screen.scale)).collect();
        self.follow.floors(self.floors.clone(), false);
        let _ = now;
    }

    fn with_note(&mut self, id: u32, change: impl FnOnce(&mut Sheet)) {
        if let Some(s) = self.sheets.iter_mut().find(|s| s.stage.has(id)) {
            change(s);
            s.due.dirty = true;
        }
    }

    /// The thing is here now, perhaps on another screen than before.
    fn note_at(&mut self, id: u32, to: Area) {
        let c = to.center();
        let Some(old) = self.sheets.iter().position(|s| s.stage.has(id)) else { return };
        let new = self.sheets.iter().position(|s| s.screen.area.contains(c)).unwrap_or(old);
        let units = |s: &Sheet| to_units(to, (s.screen.area.x, s.screen.area.y), s.screen.scale);
        if new == old {
            let r = units(&self.sheets[old]);
            self.sheets[old].stage.moved(id, r);
        } else if let Some(m) = self.sheets[old].stage.take(id) {
            let r = units(&self.sheets[new]);
            self.sheets[new].stage.put(m, r);
        }
        self.sheets[new].stage.hide(id, false);
        (self.sheets[old].due.dirty, self.sheets[new].due.dirty) = (true, true);
    }

    /// All screens, as the petals see them.
    fn grounds(&self) -> Vec<Ground> {
        self.sheets.iter().map(|s| Ground::of(&s.screen)).collect()
    }

    /// Tells the petals what is around them, so that they know where they belong.
    fn look_around(&mut self) {
        if !self.book.is_busy() {
            self.seek.rest();
        }
        let window = self.seek.found().filter(|_| self.orb.facts.away);
        let all = self.grounds();
        self.orb.look_around(&all, window.as_ref(), self.prefs.own.at_top);
    }

    fn watch_mouse(&mut self) {
        if self.kit.hidden || self.sheets.iter().all(|s| s.stage.is_empty()) {
            return;
        }
        if let Some(p) = mouse_at() {
            self.sheets.iter_mut().for_each(|s| s.mouse(p.x, p.y));
        }
    }

    fn draw(&mut self, now: f64) -> Result<()> {
        let away = self.sheets.iter().any(|s| s.stage.glider.is_out());
        if self.orb.facts.away != away {
            self.orb.facts.away = away;
            self.orb.due.dirty = true;
            if !away {
                self.link.went_home();
            }
        }
        self.look_around();
        self.orb.look_behind();
        self.sheets.iter_mut().for_each(Sheet::look_behind);
        if self.orb.due.is_now(now) || self.orb.facts.typing && self.orb.bar.ui.wake().is_some() {
            self.orb.frame(&mut self.kit, now)?;
        }
        let (home, free) = self.orb.home();
        let (sits_on, on) = (self.orb.sits_on(), self.orb.screen());
        for s in &mut self.sheets {
            s.due.dirty |= s.stage.rim(sits_on.filter(|_| s.screen.area == on));
            if s.due.is_now(now) || !s.stage.is_empty() {
                let (corner, k) = ((s.screen.area.x, s.screen.area.y), s.screen.scale);
                let nest = ((home.0 - corner.0 as f32) / k, (home.1 - corner.1 as f32) / k);
                let free: Vec<glider_ui::Rect> = free.iter().map(|a| to_units(*a, corner, k)).collect();
                s.stage.orb_at(nest, &free);
            }
            if s.due.is_now(now) {
                s.frame(&mut self.kit, now)?;
            }
            s.tidy(now);
        }
        if !self.win.is_away() {
            self.fill(now);
            if self.win.due.is_now(now) || self.win.win.ui.wake().is_some_and(|w| w <= 0.012) {
                self.win.frame(&mut self.kit, &self.facts, self.prefs.own.zoom(), now)?;
                self.web_follow();
            }
        }
        // Whatever came up in front of the orb since then goes behind it again.
        if self.orb.facts.awake && now - self.raised > 1.0 && !self.kit.hidden {
            self.raised = now;
            self.sheets.iter().for_each(Sheet::raise);
            self.orb.raise();
        }
        if let Some(film) = &mut self.film {
            let main = &self.sheets[0];
            let mut layers = vec![(self.orb.canvas(), self.orb.area())];
            if !main.is_empty() {
                layers.insert(0, (main.canvas(), main.screen.area));
            }
            film.shoot(&mut self.kit, &main.screen, &layers, now)?;
        }
        Ok(())
    }

    // -------------------------------------------------------- the browser

    fn web_open(&mut self) {
        self.web.open(self.win.id(), &self.link);
        self.web_broken();
    }

    fn web_broken(&mut self) {
        if self.web.is_broken() && self.facts.web.trouble.is_empty() {
            self.facts.web.trouble = "The browser of Windows does not start on this PC.".into();
            self.touch();
        }
    }

    fn web_order(&mut self, o: Order) {
        use glider_web::Seen;
        self.web_open();
        let seen = if let Order::Seen(s) = &o { Some(*s) } else { None };
        if matches!(o, Order::Go(_) | Order::Again) {
            self.facts.web.loading = !self.web.is_broken();
        }
        // Whoever has the window open sees where Glider goes.
        if matches!(o, Order::Go(_)) && self.win.shown && self.facts.place == Place::Chat {
            self.facts.pane = glider_screens::window::Pane::Web;
        }
        self.web.carry_out(o);
        self.web_broken();
        match seen {
            Some(Seen::Changed | Seen::Loaded) => {
                let (at, title) = self.web.place();
                self.facts.web.title = title;
                self.facts.web.loading &= seen != Some(Seen::Loaded);
                // Nobody's typing is overwritten.
                if !self.win.win.ui.is_focused(ADDRESS) || seen == Some(Seen::Loaded) {
                    self.win.win.ui.edit(ADDRESS).set(if at == "about:blank" { "" } else { &at });
                }
                self.touch();
            }
            Some(_) => self.web_follow(),
            None => self.touch(),
        }
    }

    /// The page lies where the drawing left room for it.
    fn web_follow(&mut self) {
        let f = &self.facts;
        let open = f.place == Place::Chat && f.pane == glider_screens::window::Pane::Web && self.win.shown;
        let zoom = self.prefs.own.zoom();
        self.web.follow(f.web.hole.get().filter(|_| open), self.win.pixels(zoom), zoom);
    }

    fn start_over(&mut self) -> Result<()> {
        // The card may need a moment after a driver update.
        let mut gpu = Gpu::new();
        for _ in 0..40 {
            if gpu.is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
            gpu = Gpu::new();
        }
        self.kit.gpu = gpu?;
        self.kit.fonts = Fonts::new();
        self.screens()
    }

    /// The screens or the graphics device are new.
    fn screens(&mut self) -> Result<()> {
        let now = self.kit.eyes.screens();
        if now.is_empty() {
            return Ok(()); // The lid is closed. There will be another message.
        }
        let main = main_screen(&now)?.clone();
        self.orb.remake(&self.kit, &main)?;
        let mut old = std::mem::take(&mut self.sheets);
        for (n, s) in now.into_iter().enumerate() {
            // Drawings stay on a screen that did not change.
            let same = old.iter().position(|o| o.screen.area == s.area && o.screen.scale == s.scale);
            self.sheets.push(match same {
                Some(at) => {
                    let mut o = old.remove(at);
                    o.remake();
                    o
                }
                None => Sheet::new(s, n),
            });
        }
        // The browser goes down with its window. The page opens again when it is wanted.
        self.web = Page::default();
        self.win.remake(&self.kit)?;
        self.still();
        Ok(())
    }

    /// Brings the facts of the window up to date with the book.
    fn fill(&mut self, now: f64) {
        let ticking = self.book.is_busy() && now - self.filled > 0.1;
        if !(self.stale || ticking) {
            return;
        }
        self.filled = now;
        self.win.due.dirty = true;
        let f = &mut self.facts;
        f.items = self.book.items(now);
        if std::mem::take(&mut self.stale) {
            f.chats = self.book.side(f.tab == Tab::Code);
            let now = crate::time::now();
            f.projects = self.book.projects().into_iter().enumerate().map(|(n, p)| {
                let chats = if p.chats == 1 { "1 chat".to_owned() } else { format!("{} chats", p.chats) };
                (n as u64, p.path, format!("{chats}, {}", crate::time::age(p.touched, now)))
            }).collect();
            f.found = self.book.rows(self.win.win.ui.edit(FIND).text());
            (f.now, f.title) = (self.book.current(), self.book.title());
            f.mic = self.orb.facts.mic;
            f.status = self.orb.facts.status.clone();
            (f.models, f.model) = self.prefs.models();
            f.efforts.clear();
            f.modes = MODES.iter().map(|(a, b)| ((*a).to_owned(), (*b).to_owned())).collect();
            f.mode = self.prefs.mode();
            f.settings = self.prefs.rows();
            f.settings.extend(self.rows.iter().cloned());
            f.memory_on = self.prefs.all.memory;
        }
    }

    fn touch(&mut self) {
        self.stale = true;
        self.orb.due.dirty = true;
    }

    // ------------------------------------------------------- what comes in

    /// The question on the screen was answered. Only its own ring and words go.
    fn unask(&mut self) {
        if let Some(id) = self.asked.take() {
            self.with_note(id, |s| s.stage.remove(id));
        }
    }

    fn sheet_at(&mut self, p: Point) -> &mut Sheet {
        let n = self.sheets.iter().position(|s| s.screen.area.contains(p)).or(self.sheets.iter().position(|s| s.screen.main)).unwrap_or(0);
        &mut self.sheets[n]
    }
    /// The screen the orb is on.
    fn home_sheet(&mut self) -> &mut Sheet {
        let a = self.orb.screen();
        self.sheet_at(a.center())
    }

    fn learn(&mut self, n: News) {
        let now = self.kit.now();
        match n {
            News::Status(s) => self.status(s, now),
            News::Heard { words, finished } => {
                self.wake_up();
                let busy = self.book.is_busy();
                if finished {
                    self.book.aside(&words, true, now);
                    self.touch();
                }
                self.caption(&words);
                self.heard_until = Some(now + if finished { SAID } else { HALF_SAID });
                // Not everything that is said in a room is meant for Glider.
                if !busy {
                    self.rest = Some(now + QUIET);
                }
            }
            News::Saying(words) => {
                self.book.saying(&words);
                // It is never read out. It stands in the window, or on the screen: never in the pill.
                if !words.trim().is_empty() && (self.win.is_away() || self.book.is_aside()) {
                    self.write(&words, ANSWER + 3.0 * reading(&words));
                    self.said = words;
                } else if words.is_empty() {
                    self.take_card();
                }
                self.touch();
            }
            News::Show(p) => {
                let s = match p.area {
                    Some(a) => self.sheet_with_ground(a.center()),
                    None => self.sheet_for_words(),
                };
                let area = p.area.map(|a| to_units(a, (s.screen.area.x, s.screen.area.y), s.screen.scale));
                if p.show == Show::Clear {
                    self.sheets.iter_mut().for_each(|s| s.stage.clear());
                } else if p.show == Show::Unmark {
                    self.sheets.iter_mut().for_each(|s| s.stage.unmark());
                } else {
                    let id = s.stage.show(&p.show, area);
                    s.due.dirty = true;
                    if let Some(id) = id.filter(|_| p.key != 0) {
                        self.keys.push((p.key, id));
                    }
                    self.showed = true;
                }
                self.sheets.iter_mut().for_each(|s| s.due.dirty = true);
            }
            News::Whereabouts(key, what) => {
                let all: Vec<u32> = self.keys.iter().filter(|k| k.0 == key).map(|k| k.1).collect();
                for id in all {
                    match what {
                        Whereabouts::Gone => self.with_note(id, |s| s.stage.remove(id)),
                        Whereabouts::At(a) if self.kit.hidden => self.note_at(id, a),
                        Whereabouts::Away if self.kit.hidden => self.with_note(id, |s| s.stage.hide(id, true)),
                        _ => self.follow.told(id, what),
                    }
                }
            }
            News::Controls(all) => {
                for s in &mut self.sheets {
                    let a = s.screen.area;
                    let here = all.iter().filter(|c| a.contains(c.center())).map(|c| to_units(*c, (a.x, a.y), s.screen.scale)).collect();
                    s.stage.controls(here);
                    s.due.dirty |= s.stage.has_notes();
                }
            }
            News::Spend(s) => {
                // Within a plan there is no price to show.
                let paid = s.task > 0.0;
                self.facts.spend = if paid { format!("${:.3} for this, ${:.2} today", s.task, s.today) } else { "Included in your plan".into() };
                self.touch();
            }
            News::Fly { to, press } => {
                self.works_at(to);
                let area = self.sheet_at(to).screen.area;
                for s in &mut self.sheets {
                    s.due.dirty = true;
                    if s.screen.area == area {
                        let k = s.screen.scale;
                        s.stage.fly(((to.x - area.x) as f32 / k, (to.y - area.y) as f32 / k), press);
                    } else {
                        s.stage.home();
                    }
                }
            }
            News::Beam(area) => {
                let at = area.map(|a| a.center());
                if let Some(p) = at {
                    self.works_at(p);
                }
                for s in &mut self.sheets {
                    let here = at.is_some_and(|p| s.screen.area.contains(p));
                    let r = area.filter(|_| here).map(|a| to_units(a, (s.screen.area.x, s.screen.area.y), s.screen.scale));
                    s.stage.glider.write_at(r);
                    s.due.dirty = true;
                }
            }
            News::Ask(q, say) => {
                self.wake_up();
                self.facts.ask = Some(Ask { what: q.text.clone(), detail: String::new(), options: q.choices.iter().map(|c| (c.clone(), String::new())).collect() });
                self.unask();
                self.asked = Some(self.sheet_for_words().stage.ask(&asked(&q), None));
                self.orb.facts.asks = true;
                self.question = Some(say);
                self.book.needs_you(true);
                self.touch();
            }
            News::Approve(a) => {
                self.wake_up();
                self.facts.ask = Some(Ask { what: a.title.clone(), detail: a.detail.clone(), options: Vec::new() });
                self.unask();
                // Beside the very thing that it is about. There the user sees what is meant without reading much.
                self.asked = Some(match a.area.filter(|a| a.w > 0 && a.h > 0) {
                    Some(area) => {
                        let s = self.sheet_with_ground(area.center());
                        let r = to_units(area, (s.screen.area.x, s.screen.area.y), s.screen.scale);
                        s.due.dirty = true;
                        s.stage.ask(&asks(&a), Some(r))
                    }
                    None => self.sheet_for_words().stage.ask(&asks(&a), None),
                });
                self.orb.facts.asks = true;
                self.book.needs_you(true);
                self.touch();
            }
            News::Answered => {
                (self.facts.ask, self.question) = (None, None);
                self.unask();
                self.orb.facts.asks = false;
                self.book.needs_you(false);
                self.touch();
            }
            News::Draw(d, say) => self.draw_picture(d, say),
            News::Paint { from, to, seconds } => {
                let s = self.sheet_at(to.center());
                let (w, h) = (to.w.max(8) as u32, to.h.max(8) as u32);
                s.due.dirty = true;
                let _ = seconds.send(glider_screens::paint::seconds(w, h));
                let link = self.link.clone();
                self.beside("glider picture", move || match pixels::open(&from, w, h) {
                    Ok((px, w, h)) => link.tell(News::Canvas(px, w, h, to)),
                    Err(e) => link.tell(News::Result { text: format!("The picture does not open: {e:#}"), ok: false }),
                });
            }
            News::Canvas(px, w, h, to) => {
                let s = self.sheet_at(to.center());
                let r = to_units(Area::new(to.x + (to.w - w as i32) / 2, to.y + (to.h - h as i32) / 2, w as i32, h as i32), (s.screen.area.x, s.screen.area.y), s.screen.scale);
                s.due.dirty = true;
                if let Err(e) = s.stage.paint(&px, w, h, r) {
                    self.book.result(&format!("{e:#}"), false, now);
                }
            }
            News::Dream(Some((wish, to))) => {
                let s = self.sheet_at(to.center());
                let r = to_units(to, (s.screen.area.x, s.screen.area.y), s.screen.scale);
                s.stage.dream(&wish, r);
                s.due.dirty = true;
            }
            News::Dream(None) => {
                for s in &mut self.sheets {
                    s.stage.dream_over();
                    s.due.dirty = true;
                }
            }
            News::Hurry(times) => self.sheets.iter_mut().for_each(|s| s.stage.hurry(times)),
            News::UndoDrawing => {
                for s in &mut self.sheets {
                    s.stage.undo();
                    s.due.dirty = true;
                }
            }
            News::Level(l) => {
                self.orb.due.dirty |= (self.orb.facts.level - l).abs() > 0.01;
                self.orb.facts.level = l;
            }
            News::Voice(l) => {
                self.orb.due.dirty |= (self.orb.facts.voice - l).abs() > 0.01;
                self.orb.facts.voice = l;
            }
            News::Escape => {
                self.stop();
                self.sheets.iter_mut().for_each(|s| {
                    s.stage.clear();
                    s.due.dirty = true;
                });
                self.card = None;
                // With only an answer left on the screen, that is all that was meant.
                if self.orb.facts.awake {
                    self.engine.send(Command::Say("go to sleep".into()));
                    self.rest = Some(now + 0.4);
                }
            }
            News::Dozing(is_it) => {
                // Clear glass: the same as with the microphone off, because it hears only its name.
                self.orb.facts.mic = self.mic && !is_it;
                if is_it {
                    // The last words stay long enough to be read.
                    self.rest = Some(now + 2.5);
                }
                self.touch();
            }
            News::Mic(on) => {
                self.mic = on;
                self.orb.facts.mic = on;
                self.touch();
            }
            News::Result { text, ok } => {
                self.book.result(&text, ok, now);
                self.touch();
            }
            News::Because { note, from } => {
                self.book.because(&note, &from);
                self.touch();
            }
            News::Tokens(n) => self.book.tokens(n),
            News::Note(text) => {
                self.book.note(&text);
                self.touch();
            }
            News::Window(f) => {
                f(&mut self.facts);
                self.touch();
            }
            News::Rows(rows) => {
                self.rows = rows;
                self.touch();
            }
            News::Typed(words) => self.say(&words),
            News::Files { paths, folder: true } => {
                if let Some(p) = paths.into_iter().next() {
                    self.facts.folder = p.clone();
                    self.prefs.own.folder = p;
                    self.prefs.own.save();
                    self.touch();
                }
            }
            News::Files { paths, .. } => self.add_files(paths),
            News::Keep { from, size, to } => {
                let link = self.link.clone();
                self.beside("glider keep", move || {
                    // The painting on the screen gets the whole PC first.
                    std::thread::sleep(Duration::from_secs(12));
                    if let Err(e) = pixels::painted(&from, size, &to) {
                        link.tell(News::Result { text: format!("The painting could not be saved: {e:#}"), ok: false });
                    }
                });
            }
            News::Web(o) => self.web_order(o),
            News::Open => self.win.open(&self.kit),
            News::Shown if !self.orb.facts.awake => self.call(),
            News::Shown => {}
            News::Rest => {
                self.sleep();
                self.touch();
            }
            News::Quit => self.quit = true,
        }
    }

    /// The pointer goes to work here, so the window that is here is the one it works in.
    fn works_at(&mut self, p: Point) {
        if !self.kit.hidden && !self.prefs.own.at_top {
            self.seek.look_at(p);
        }
    }

    fn status(&mut self, s: Status, now: f64) {
        if matches!(s, Status::Thinking) && !self.book.is_busy() {
            (self.said, self.showed) = (String::new(), false);
        }
        self.book.status(&s, now);
        self.rest = None;
        match &s {
            Status::Thinking | Status::Working { .. } | Status::YourTurn => self.orb.facts.awake = true,
            Status::Done { .. } | Status::Trouble { .. } => {
                self.orb.facts.awake = true;
                self.rest = Some(now + QUIET);
                self.sheets.iter_mut().for_each(|s| {
                    s.stage.home();
                    s.due.dirty = true;
                });
            }
            Status::Listening => self.rest = Some(now + QUIET),
            Status::Idle => self.rest = Some(now + 1.5),
        }
        let alone = self.win.is_away() || self.book.is_aside();
        match &s {
            // How it ended is only worth words if there were none yet.
            Status::Done { text, .. } if alone && self.said.is_empty() && !self.showed && !matches!(text.trim(), "" | "Done" | "Done.") => {
                self.write(text, GLANCE + reading(text));
            }
            Status::Trouble { what, fix } if alone => {
                let said = std::mem::take(&mut self.said);
                let what = if said.contains(what.trim()) { "" } else { what.trim() };
                let all: Vec<&str> = [said.trim(), what, fix.trim()].into_iter().filter(|t| !t.is_empty()).collect();
                let all = all.join("\n\n");
                self.write(&all, ANSWER + 3.0 * reading(&all));
            }
            _ => {}
        }
        self.orb.facts.status = s;
        self.touch();
    }

    fn draw_picture(&mut self, d: Drawing, say: std::sync::mpsc::SyncSender<f32>) {
        let (w, h) = (d.at.w.max(8) as u32, d.at.h.max(8) as u32);
        let tool = match d.with {
            DrawWith::Pen => Tool::Pen,
            DrawWith::Pencil => Tool::Pencil,
            DrawWith::Brush => {
                // A scene: it is cooked first, then painted like a picture it sees.
                let _ = say.send(glider_screens::paint::seconds(w, h));
                let link = self.link.clone();
                self.beside("glider scene", move || match glider_screens::recipe::cook(&d.svg, w as f32, h as f32) {
                    Ok(p) => {
                        let (w, h) = (p.width(), p.height());
                        let px = p.pixels().iter().flat_map(|c| { let c = c.demultiply(); [c.red(), c.green(), c.blue(), c.alpha()] }).collect();
                        link.tell(News::Canvas(px, w, h, d.at));
                    }
                    Err(e) => link.tell(News::Result { text: e, ok: false }),
                });
                return;
            }
        };
        let now = self.kit.now();
        let s = self.sheet_at(d.at.center());
        let r = to_units(d.at, (s.screen.area.x, s.screen.area.y), s.screen.scale);
        s.due.dirty = true;
        match s.stage.draw(&d.svg, r, tool, None) {
            Ok(_) => drop(say.send(s.stage.takes())),
            Err(e) => {
                let _ = say.send(0.0);
                self.book.result(&format!("{e:#}"), false, now);
            }
        }
    }

    fn beside(&self, name: &str, job: impl FnOnce() + Send + 'static) {
        // If Windows gives us no thread, the drawing is missing and everything else goes on.
        let _ = std::thread::Builder::new().name(name.into()).spawn(job);
    }

    fn wake_up(&mut self) {
        self.rest = None;
        self.orb.facts.mic = self.mic;
        if !std::mem::replace(&mut self.orb.facts.awake, true) {
            self.orb.due.dirty = true;
        }
        if matches!(self.orb.facts.status, Status::Done { .. } | Status::Trouble { .. } | Status::Idle) {
            self.orb.facts.status = Status::Listening;
        }
    }

    fn sleep(&mut self) {
        self.rest = None;
        if self.orb.facts.typing || self.orb.facts.asks || self.book.is_busy() {
            return;
        }
        self.orb.facts.awake = false;
        self.orb.facts.status = Status::Idle;
        self.caption("");
        self.sheets.iter_mut().for_each(|s| {
            s.stage.home();
            s.due.dirty = true;
        });
        self.touch();
    }

    // ---------------------------------------------------- the user's doing

    fn happened(&mut self, h: Heard) -> Result<()> {
        let id = h.pane;
        match h.what {
            What::Shortcut(CALL) => self.call(),
            What::Shortcut(_) => {}
            What::Dropped(files) => self.add_files(files),
            What::Screens => self.screens()?,
            What::Leaving => {
                self.remember_place();
                self.quit = true;
            }
            What::Ui(e) if id == self.win.id() => {
                let r = self.win.event(e.clone(), self.prefs.own.zoom());
                self.shape(&e, self.win.win.ui.pointer());
                let (copy, paste, used) = (r.copy, r.wants_paste, r.used);
                for t in r.messages {
                    self.pressed(t);
                }
                if let Some(t) = copy {
                    clip::put(&t);
                }
                // Ctrl+V belongs to the message, wherever the last click was.
                let lost = !used && matches!(e, Event::Press(Nav::Letter('v'), m) if m.ctrl);
                if lost {
                    self.win.win.ui.focus(MESSAGE);
                }
                if paste || lost {
                    self.paste();
                }
                if let Event::Press(n, m) = e
                    && !used
                {
                    self.key(n, m.ctrl);
                }
            }
            What::Ui(e) if self.orb.owns(id) => {
                let r = self.orb.event(id, e.clone());
                self.shape(&e, self.orb.bar.ui.pointer());
                let (copy, paste) = (r.copy, r.wants_paste);
                r.messages.into_iter().for_each(|t| self.tapped(t));
                if let Some(t) = copy {
                    clip::put(&t);
                }
                if paste && let Some(clip::Pasted::Text(t)) = clip::get() {
                    self.orb.event(id, Event::Paste(t));
                }
                if matches!(e, Event::Press(Nav::Escape, _)) {
                    self.orb.stop_typing();
                    self.rest = Some(self.kit.now() + 0.2);
                }
            }
            What::Ui(Event::Down { x, y, .. }) => {
                if let Some(s) = self.sheets.iter_mut().find(|s| s.owns(id))
                    && let Some(a) = s.corner_of(id)
                {
                    let k = s.screen.scale;
                    s.press(a.x as f32 + x * k, a.y as f32 + y * k);
                }
            }
            What::Ui(_) => {}
            What::Moved(a) if id == self.win.id() => self.win.moved(a)?,
            What::Scale(k, a) if id == self.win.id() => self.win.rescaled(k, a)?,
            What::Minimised(yes) if id == self.win.id() => self.win.set_minimised(yes),
            What::Close if id == self.win.id() => self.pressed(Tap::Close),
            // Clicking elsewhere ends typing at the orb, as with any other box.
            What::Focus(false) if self.orb.owns(id) && self.orb.facts.typing => {
                self.orb.facts.typing = false;
                self.orb.due.dirty = true;
                self.rest = Some(self.kit.now() + QUIET);
            }
            // The orb has no close button, so this comes from Windows or from an installer: end cleanly.
            What::Close => self.quit = true,
            What::Moved(_) | What::Scale(..) | What::Minimised(_) | What::Focus(_) => {}
        }
        Ok(())
    }

    fn shape(&self, e: &Event, p: Pointer) {
        if matches!(e, Event::Move { .. }) {
            point_with(p);
        }
    }

    /// The shortcut: once to talk, again to type, once more to put it away.
    fn call(&mut self) {
        let now = self.kit.now();
        let again = now - std::mem::replace(&mut self.called, now) < 6.0;
        match (self.orb.facts.awake, self.orb.facts.typing) {
            (_, true) => {
                self.orb.stop_typing();
                self.sleep();
            }
            (true, _) if again || !self.orb.facts.mic => self.orb.type_here(&self.kit),
            _ => {
                self.wake_up();
                self.engine.wake();
                if self.prefs.all.mic != Mic::Off {
                    self.listen(true);
                }
                self.rest = Some(now + QUIET);
            }
        }
        self.touch();
    }

    fn listen(&mut self, on: bool) {
        self.mic = on;
        self.orb.facts.mic = on;
        self.engine.listen(on);
        self.touch();
    }

    fn key(&mut self, n: Nav, ctrl: bool) {
        match (n, ctrl) {
            (Nav::Escape, _) if self.facts.menu != Menu::None => self.facts.menu = Menu::None,
            (Nav::Escape, _) if self.book.is_busy() => self.stop(),
            (Nav::Letter('n'), true) => self.pressed(Tap::New),
            (Nav::Letter('k'), true) => self.pressed(Tap::Go(Place::Search)),
            (Nav::Letter('b'), true) => self.pressed(Tap::Side),
            (Nav::Letter('w'), true) => self.pressed(Tap::Close),
            _ => {}
        }
    }

    fn stop(&mut self) {
        self.engine.send(Command::Stop);
        self.book.stopped(self.kit.now());
        self.sheets.iter_mut().for_each(|s| {
            s.stage.home();
            s.due.dirty = true;
        });
        self.orb.facts.status = Status::Idle;
        self.rest = Some(self.kit.now() + 1.0);
        self.touch();
    }

    /// Typed words, from the window or the orb.
    fn paste(&mut self) {
        match clip::get() {
            Some(clip::Pasted::Text(t)) => {
                let r: Reply<Tap> = self.win.event(Event::Paste(t), 1.0);
                r.messages.into_iter().for_each(|t| self.pressed(t));
            }
            Some(clip::Pasted::Files(files)) => self.add_files(files),
            Some(clip::Pasted::Picture(bytes)) => {
                let link = self.link.clone();
                self.beside("glider paste", move || match pixels::keep(&bytes) {
                    Ok(p) => link.tell(News::Files { paths: vec![p.display().to_string()], folder: false }),
                    Err(e) => link.tell(News::Result { text: format!("The picture does not open: {e:#}"), ok: false }),
                });
            }
            None => {}
        }
    }

    /// They go with the next message.
    fn add_files(&mut self, paths: Vec<String>) {
        for p in paths {
            if !self.facts.files.contains(&p) {
                self.facts.files.push(p);
            }
        }
        self.win.win.ui.focus(MESSAGE);
        self.touch();
    }

    /// Typed under the orb: it belongs to the talk with the orb, not to a chat.
    fn say_aside(&mut self, text: &str) {
        let text = text.trim();
        if text.is_empty() || (text.starts_with('/') && self.command(text)) {
            return;
        }
        if self.question.is_some() {
            return self.say(text);
        }
        self.book.aside(text, false, self.kit.now());
        self.wake_up();
        self.engine.send(Command::Say(text.to_owned()));
        self.touch();
    }

    fn say(&mut self, text: &str) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        if text.starts_with('/') && self.command(text) {
            return;
        }
        let now = self.kit.now();
        if let Some(q) = self.question.take() {
            self.book.user(text, false, Vec::new(), now);
            let _ = q.send(text.to_owned());
            self.touch();
            return;
        }
        if self.book.here() {
            self.engine.send(Command::Stop);
            self.engine.chat(self.book.said());
        }
        let files = std::mem::take(&mut self.facts.files);
        let mut order = text.to_owned();
        for f in &files {
            order += &format!("\n[file: {f}]");
            if let Some(p) = pixels::for_model(std::path::Path::new(f)) {
                order += &format!("\n[picture: {}]", p.display());
            }
        }
        if self.facts.tab == Tab::Code && !self.facts.folder.is_empty() {
            self.book.work_in(&self.facts.folder);
            order += &format!("\n[work in this folder: {}]", self.facts.folder);
        }
        self.book.user(text, false, files, now);
        self.wake_up();
        self.engine.send(Command::Say(order));
        self.win.win.ui.scroll_end("talk");
        self.touch();
    }

    /// True if this command belongs to the screen.
    fn command(&mut self, text: &str) -> bool {
        match text.split_whitespace().next().unwrap_or("") {
            "/new" => self.pressed(Tap::New),
            "/stop" => self.stop(),
            "/clear" => self.learn(News::Show(Placed { show: Show::Clear, area: None, key: 0 })),
            "/usage" => self.facts.pane = glider_screens::window::Pane::Overview,
            "/memory" => self.facts.place = Place::Memory,
            "/tools" => self.facts.place = Place::Tools,
            "/settings" => self.facts.place = Place::Settings,
            "/quit" => {
                self.remember_place();
                self.engine.send(Command::Stop);
                self.quit = true;
            }
            "/export" => {
                if let Some((title, words)) = self.book.export() {
                    let name: String = title.chars().map(|c| if c.is_alphanumeric() || c == ' ' { c } else { '-' }).collect();
                    let path = paths::file(&format!("exports/{}.md", name.trim()));
                    let note = if paths::save(&path, words.as_bytes()).is_ok() { format!("Saved as {}", path.display()) } else { "The file could not be saved".into() };
                    self.book.note(&note);
                }
            }
            _ => return false,
        }
        self.touch();
        true
    }

    fn remember_place(&mut self) {
        let a = self.win.area();
        self.prefs.own.window = Some([a.x, a.y, a.w, a.h]);
        self.prefs.own.save();
    }

    fn tapped(&mut self, t: bar::Tap) {
        match t {
            bar::Tap::Orb => {
                self.orb.stop_typing();
                // A click means "listen to me". It must never switch the microphone off by accident.
                self.wake_up();
                self.engine.wake();
                self.listen(self.prefs.all.mic != Mic::Off);
                self.rest = Some(self.kit.now() + QUIET);
            }
            bar::Tap::Mic => {
                self.wake_up();
                self.listen(!self.orb.facts.mic);
                if self.orb.facts.mic {
                    self.engine.wake();
                }
                self.rest = Some(self.kit.now() + QUIET);
            }
            bar::Tap::Type => self.orb.type_here(&self.kit),
            bar::Tap::Close => {
                self.orb.stop_typing();
                self.sleep();
            }
            bar::Tap::Quit => {
                self.engine.send(Command::Stop);
                // Without this the next open session of the Claude app would bring it straight back.
                if self.orb.facts.alone && let Err(e) = paths::save(&paths::file(CLOSED), b"") {
                    trail::note(&format!("it cannot be remembered that Glider is closed: {e}"));
                }
                self.quit = true;
            }
            bar::Tap::Typed => {}
            bar::Tap::Send => {
                let text = self.orb.bar.ui.edit(bar::ASK).take();
                self.orb.stop_typing();
                self.say_aside(&text);
            }
            bar::Tap::Stop if self.book.is_busy() => self.stop(),
            bar::Tap::Stop => {
                self.engine.send(Command::Stop);
                self.listen(self.prefs.all.mic == Mic::Open);
                self.sleep();
            }
            bar::Tap::Window => {
                self.stale = true;
                self.win.open(&self.kit);
            }
            bar::Tap::Suggestion(n) => {
                if let Some(s) = self.orb.facts.suggestions.get(n) {
                    let text = s.title.clone();
                    self.orb.stop_typing();
                    self.say(&text);
                }
            }
        }
        self.touch();
    }

    fn answer(&mut self, n: usize) {
        let choice = self.facts.ask.as_ref().and_then(|a| a.options.get(n)).map(|o| o.0.clone());
        if let (Some(c), Some(q)) = (choice, self.question.take()) {
            let _ = q.send(c);
        }
    }

    fn apply(&mut self, then: Then) {
        match then {
            Then::Nothing => {}
            Then::Tell => self.engine.settings(&self.prefs.all),
            Then::Recorded => {
                self.kit.recorded = self.prefs.all.in_recordings;
                self.orb.set_recorded(&self.kit);
                self.win.set_recorded(self.kit.recorded);
                self.sheets.iter_mut().for_each(Sheet::remake);
            }
            Then::StartWithPc => self.engine.tap(&Tap::Setting(0), &self.facts),
        }
        self.still();
    }

    fn pressed(&mut self, t: Tap) {
        let f = &mut self.facts;
        match &t {
            Tap::Tab(tab) => f.tab = *tab,
            Tap::Side => {
                f.side_closed = !f.side_closed;
                self.prefs.own.side_closed = f.side_closed;
                self.prefs.own.save();
            }
            Tap::New => {
                self.book.fresh();
                self.engine.send(Command::Fresh);
                (f.place, f.pane, f.menu) = (Place::Chat, glider_screens::window::Pane::None, Menu::None);
                f.files.clear();
                self.win.win.ui.focus(MESSAGE);
            }
            Tap::Go(p) => {
                f.place = if f.place == *p { Place::Chat } else { *p };
                if *p == Place::Search {
                    self.win.win.ui.focus(FIND);
                }
            }
            Tap::Chat(id) => {
                f.place = Place::Chat;
                let show = self.book.show(*id);
                if !self.book.place().is_empty() {
                    (f.tab, f.folder) = (Tab::Code, self.book.place().to_owned());
                }
                if show {
                    self.engine.chat(self.book.said());
                }
                self.win.win.ui.scroll_end("talk");
            }
            Tap::Project(n) => {
                if let Some((_, path, _)) = f.projects.get(*n as usize) {
                    f.folder = path.clone();
                    self.prefs.own.folder = path.clone();
                    self.prefs.own.save();
                    (f.tab, f.place) = (Tab::Code, Place::Chat);
                    self.book.fresh();
                    self.engine.send(Command::Fresh);
                    self.win.win.ui.focus(MESSAGE);
                }
            }
            Tap::EditMemory(id) => {
                // The new words replace the old ones when they are about the same thing.
                if let Some(m) = f.memory.iter().find(|m| m.id == *id) {
                    self.win.win.ui.edit(MESSAGE).set(&format!("/remember {}", m.text));
                    (f.place, f.empty) = (Place::Chat, false);
                    self.win.win.ui.focus(MESSAGE);
                }
            }
            Tap::PinChat(id) => self.book.pin(*id),
            Tap::DeleteChat(id) => self.book.delete(*id),
            Tap::Section(n) => f.section = *n,
            Tap::Minimise => self.win.minimise(),
            Tap::Maximise => self.win.maximise(),
            Tap::Close => {
                self.win.close(&self.kit);
                self.remember_place();
            }
            Tap::Pane(p) => {
                f.pane = *p;
                if *p == glider_screens::window::Pane::Web {
                    self.web_open();
                    self.win.win.ui.focus(ADDRESS);
                }
            }
            Tap::WebGo => {
                let typed = self.win.win.ui.edit(ADDRESS).text().to_owned();
                if let Some(to) = crate::web::address(&typed) {
                    self.web_order(Order::Go(to));
                }
            }
            Tap::WebBack => self.web_order(Order::Back),
            Tap::WebForward => self.web_order(Order::Forward),
            Tap::WebAgain => self.web_order(Order::Again),
            Tap::Earlier => self.book.unfold(),
            Tap::Steps(n) => self.book.fold_group(*n),
            Tap::Step(n, k) => self.book.fold_step(*n, *k),
            Tap::Copy(n) => drop(self.book.words(*n).map(|w| clip::put(&w))),
            Tap::CopyCode(w) => drop(clip::put(w)),
            Tap::Typed => {
                let text = self.win.win.ui.edit(MESSAGE).text().to_owned();
                if std::mem::replace(&mut f.empty, text.trim().is_empty()) && !f.empty {
                    self.engine.get_ready();
                }
                let part = text.trim_start();
                let list: Vec<(String, String)> = match part.starts_with('/') && !part.contains(' ') {
                    true => self.commands.iter().filter(|c| c.0.starts_with(part)).cloned().collect(),
                    false => Vec::new(),
                };
                f.menu = if list.is_empty() { Menu::None } else { Menu::Commands };
                f.commands = list;
            }
            Tap::Send => {
                // Enter in the list of commands takes the first one, unless it is spelled out.
                let typed = self.win.win.ui.edit(MESSAGE).text().trim().to_owned();
                if f.menu == Menu::Commands && !self.commands.iter().any(|c| c.0 == typed) {
                    return self.pressed(Tap::Command(0));
                }
                let text = self.win.win.ui.edit(MESSAGE).take();
                (f.empty, f.menu) = (true, Menu::None);
                self.say(&text);
            }
            Tap::Command(n) => {
                let Some((name, _)) = f.commands.get(*n).cloned() else { return };
                f.menu = Menu::None;
                let mine = COMMANDS.iter().any(|c| c.0 == name);
                self.win.win.ui.edit(MESSAGE).set(if mine { "" } else { &name });
                if mine {
                    self.command(&name);
                } else {
                    // It needs more words: "/goal every test passes".
                    self.win.win.ui.edit(MESSAGE).insert(" ");
                    self.win.win.ui.focus(MESSAGE);
                }
            }
            Tap::Stop => self.stop(),
            Tap::Talk => {
                self.wake_up();
                self.listen(!self.orb.facts.mic);
                if self.orb.facts.mic {
                    self.engine.wake();
                }
            }
            Tap::Attach | Tap::Folder => {
                f.menu = Menu::None;
                let (link, folder) = (self.link.clone(), t == Tap::Folder);
                self.beside("glider files", move || link.tell(News::Files { paths: explorer::pick(folder), folder }));
            }
            Tap::Shelf(n) => match self.shelf.press(*n) {
                Some(Picked::File(p)) => {
                    f.menu = Menu::None;
                    let p = p.display().to_string();
                    if !f.files.contains(&p) {
                        f.files.push(p);
                    }
                    self.win.win.ui.focus(MESSAGE);
                }
                _ => f.shelf = self.shelf.shown(),
            },
            Tap::ShelfUp => {
                self.shelf.up();
                f.shelf = self.shelf.shown();
            }
            Tap::ShelfHere => {
                if let Some(p) = self.shelf.here() {
                    f.folder = p.display().to_string();
                    self.prefs.own.folder = f.folder.clone();
                    self.prefs.own.save();
                }
                f.menu = Menu::None;
            }
            Tap::DropFile(n) if *n < f.files.len() => drop(f.files.remove(*n)),
            Tap::Open(m) => f.menu = if f.menu == *m { Menu::None } else { *m },
            Tap::Model(n) => {
                self.prefs.pick_model(*n);
                f.menu = Menu::None;
                self.engine.settings(&self.prefs.all);
                // The same model picked again can mean "try to reach it again".
                self.engine.tap(&t, f);
            }
            // How hard it thinks is decided step by step, not by the user.
            Tap::Effort(_) => {}
            Tap::Mode(n) => {
                self.prefs.pick_mode(*n);
                f.menu = Menu::None;
                self.engine.settings(&self.prefs.all);
            }
            Tap::Reply(n) => self.answer(*n),
            Tap::Idea(n) => {
                if let Some(text) = f.ideas.get(*n).map(|i| i.1.clone()) {
                    self.say(&text);
                }
            }
            Tap::File(n) => {
                if let Some(c) = f.changes.get_mut(*n) {
                    c.open = !c.open;
                }
            }
            Tap::Fill => f.fill.open = !f.fill.open,
            Tap::Find => {}
            Tap::PauseMemory => {
                self.prefs.all.memory = !self.prefs.all.memory;
                self.prefs.save();
                self.engine.settings(&self.prefs.all);
            }
            Tap::Setting(n) | Tap::Choose(n, _) if *n < self.prefs.rows().len() => {
                let choice = if let Tap::Choose(_, k) = t { k } else { 0 };
                let then = self.prefs.set(*n, choice);
                self.apply(then);
            }
            _ => self.engine.tap(&t, &self.facts),
        }
        self.touch();
        self.win.due.dirty = true;
        self.win.due.beat = Beat::Full;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_read_as_written() {
        assert_eq!(shortcut("Ctrl+Shift+Space"), Some(Shortcut { ctrl: true, alt: false, shift: true, key: 0x20 }));
        assert_eq!(shortcut("ctrl + alt + g"), Some(Shortcut { ctrl: true, alt: true, shift: false, key: b'G' as u16 }));
        assert_eq!(shortcut("Ctrl+F5").map(|s| s.key), Some(0x74));
        // A key alone would be taken away from every other program.
        assert_eq!(shortcut("g"), None);
        assert_eq!(shortcut("Ctrl+Banana"), None);
    }

    #[test]
    fn commands_have_different_names() {
        for (n, c) in COMMANDS.iter().enumerate() {
            assert!(c.0.starts_with('/') && !COMMANDS[..n].iter().any(|o| o.0 == c.0));
        }
    }
}
