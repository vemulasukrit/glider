//! The petals and the glass under them. Asleep, they only peek in from the top edge. Called,
//! they open, and a small piece of clear light glass hangs under them, joined by a neck, with
//! what matters right now: the user's words, the last steps, an answer. `seat` decides which
//! of the six styles that is and where it sits; here one melts into the next.

use glider_core::face::{Approval, Question, Risk, Status};
use glider_ui::theme::*;
use glider_ui::view::*;
use glider_ui::{Canvas, Color, Event, Glass, Laid, Pic, Rect, Reply, Spring, Type, Ui};

use crate::orb::{Beat, Feel, Life, Mood};
use crate::parts::*;
use crate::seat::{Desk, Going, Seat, Spot, Style, TUCK, seat};
use unicode_segmentation::UnicodeSegmentation;

/// Size of the layer all of this is drawn in. The layer goes wherever the petals go.
pub const LAYER: (f32, f32) = (640.0, 640.0);
/// Where the middle of the petals always is in that layer.
pub const ANCHOR: Spot = (320.0, 57.0);
const TALL: f32 = 25.0;
const FIELD_TALL: f32 = 32.0;
/// Longest line inside the glass, next to the mouse, and the widest sheet below it.
const LONGEST: f32 = 300.0;
const BESIDE: f32 = 214.0;
const STEP: f32 = 230.0;
const WIDEST: f32 = 440.0;
/// An answer that is taller than this can be scrolled.
const TALLEST: f32 = 360.0;
const PANEL_GAP: f32 = 9.0;
/// Names of small buttons open below them if they are this near to the top, and above them
/// otherwise. So everything is told to the buttons as if the petals were here: names under
/// the glass, never over the petals.
const NEAR_TOP: f32 = 2.0;
/// Longer than this and a sentence is read in the card instead of next to the mouse, and the
/// last words of a task get the card too.
const SHORT: usize = 90;
const ONE_LINE: usize = 46;
/// Work can change several times in a blink. What is shown stays at least this long, so that
/// it can be read and nothing flickers. What the user does is never held up by this.
const CALM: f32 = 0.5;
/// The words in the glass, and the quieter ones.
const TAG: Type = Type { size: 11.0, line: 15.0, weight: 570, track: 0.0, mono: false, even: false };
const SOFT: Type = Type { size: 10.5, line: 14.5, weight: 480, track: 0.0, mono: false, even: false };
/// Name of the text box.
pub const ASK: &str = "ask";

/// What the user did here.
#[derive(Clone, Debug, PartialEq)]
pub enum Tap {
    /// The microphone on or off.
    Mic,
    /// Pressed the orb: wakes Glider, or switches the microphone.
    Orb,
    /// Wants to type instead of talking.
    Type,
    Close,
    /// Closes Glider completely. It stays away until the user calls it.
    Quit,
    Typed,
    Send,
    Stop,
    Choice(usize),
    CarryOn,
    Fix,
    /// Opens the main window.
    Window,
    Suggestion(usize),
    Copy,
}

/// Something Glider offers before anything is typed.
#[derive(Clone, Debug, PartialEq)]
pub struct Suggestion {
    pub pic: Pic,
    pub title: String,
    pub note: String,
}

/// A step that is over.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub label: String,
    pub ok: bool,
}

/// Everything shown here. The app fills this in; the bar never asks around.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    /// Change it with `tell`, which keeps the steps in order too.
    pub status: Status,
    /// There is no window that could be opened.
    pub alone: bool,
    /// The orb is out. False = asleep at the top edge.
    pub awake: bool,
    /// The microphone is on.
    pub mic: bool,
    /// How loud the user is, 0 to 1.
    pub level: f32,
    /// What the user is saying, as far as it was heard.
    pub heard: String,
    /// What Glider says as a caption, for people who turned its voice off, and
    /// how loud its voice is.
    pub say: String,
    pub voice: f32,
    /// What Glider said last, also when it is spoken. Only shown next to the mouse.
    pub saying: String,
    /// A longer answer.
    pub answer: String,
    pub question: Option<Question>,
    pub approval: Option<Approval>,
    /// The steps of this task that are over.
    pub steps: Vec<Step>,
    /// The step it is at did not work.
    pub slipped: bool,
    /// The text box is out.
    pub typing: bool,
    /// A short count next to the work: seconds, or money when a key is used.
    pub meter: String,
    pub suggestions: Vec<Suggestion>,
    pub shortcut: String,
    /// The glider is out on the screen.
    pub away: bool,
    /// The word on the button that repairs a problem.
    pub fix: String,
    /// What is around it on the screen.
    pub desk: Desk,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Page {
    #[default]
    Asleep,
    Listening,
    /// The user is speaking.
    Hearing,
    /// The mouse is on it: a few buttons come out.
    Reach,
    Ask,
    Working,
    Question,
    Approval,
    Yours,
    Done,
    /// Words that have to be read.
    Answer,
    Trouble,
}

impl Facts {
    /// A new status. What was going on until now becomes a finished step.
    pub fn tell(&mut self, s: Status) {
        let busy = |s: &Status| matches!(s, Status::Thinking | Status::Working { .. } | Status::YourTurn);
        if !(busy(&self.status) && busy(&s)) {
            self.steps.clear();
            self.slipped = false;
            // Work often begins while the user is still speaking. Their words stay until the
            // app takes them away.
            if busy(&s) {
                self.saying.clear();
            } else {
                self.heard.clear();
            }
        }
        if let Status::Working { label } = &self.status
            && !matches!(s, Status::YourTurn)
            && s != self.status
            && busy(&s)
        {
            let ok = !std::mem::take(&mut self.slipped);
            self.steps.push(Step { label: label.clone(), ok });
            // Two are shown; one more says that there were others.
            let old = self.steps.len().saturating_sub(3);
            self.steps.drain(..old);
        }
        if let Status::Working { label } = &s
            && s != self.status
            && self.steps.last().is_some_and(|l| l.label == *label)
        {
            self.steps.pop(); // It only thought for a moment and goes on with the same thing.
        }
        if s == Status::YourTurn {
            // The user broke this step off. It is neither done nor failed.
            self.slipped = false;
        }
        self.status = s;
    }

    /// How the current step went, or the last one if it is over already.
    pub fn went(&mut self, ok: bool) {
        match self.status {
            Status::Working { .. } => self.slipped = !ok,
            _ => {
                if let Some(s) = self.steps.last_mut() {
                    s.ok = ok;
                }
            }
        }
    }

    pub fn is_busy(&self) -> bool {
        matches!(self.status, Status::Thinking | Status::Working { .. })
    }

    fn done(&self) -> &str {
        if let Status::Done { text, .. } = &self.status { text.trim() } else { "" }
    }
    /// The user is speaking. Spaces are no words.
    fn speaks(&self) -> bool {
        !self.heard.trim().is_empty()
    }

    /// There are words that need the card.
    pub fn reads(&self) -> bool {
        !self.answer.trim().is_empty() || !self.say.trim().is_empty() || long(self.done()) > ONE_LINE
    }

    /// The short sentence for the place next to the mouse. Empty when it would be too long.
    fn sentence(&self) -> &str {
        if !self.answer.trim().is_empty() || long(&self.say) > SHORT || long(self.done()) > SHORT {
            return "";
        }
        let all = [self.say.as_str(), last_sentence(&self.saying), self.done()].into_iter().map(str::trim);
        all.into_iter().find(|s| !s.is_empty() && long(s) <= SHORT).unwrap_or("")
    }

    fn page(&self, reach: bool) -> Page {
        if self.question.is_some() {
            return Page::Question;
        }
        if self.approval.is_some() {
            return Page::Approval;
        }
        match &self.status {
            Status::YourTurn => return Page::Yours,
            Status::Trouble { .. } => return Page::Trouble,
            _ => {}
        }
        if self.typing {
            return Page::Ask;
        }
        let speaks = self.speaks();
        match &self.status {
            _ if self.is_busy() && self.reads() && !speaks => Page::Answer,
            _ if self.is_busy() => Page::Working,
            _ if !self.awake => Page::Asleep,
            _ if reach => Page::Reach,
            _ if speaks => Page::Hearing,
            _ if self.reads() => Page::Answer,
            Status::Done { .. } if !self.done().is_empty() => Page::Done,
            _ => Page::Listening,
        }
    }

    fn going(&self, page: Page) -> Going {
        Going {
            awake: page != Page::Asleep,
            busy: self.is_busy() || page == Page::Yours,
            steps: if self.is_busy() { self.steps.len() + matches!(self.status, Status::Working { .. }) as usize } else { 0 },
            reading: matches!(page, Page::Question | Page::Approval | Page::Answer),
            sentence: matches!(page, Page::Listening | Page::Done | Page::Answer | Page::Reach) && !self.sentence().is_empty(),
            hearing: self.speaks() && page != Page::Reach,
            top: matches!(page, Page::Ask | Page::Trouble),
        }
    }

    /// The style and about the place. The app asks this to find out which screen it is on.
    /// `was` is where it sits now.
    pub fn seat(&self, was: &Seat) -> Seat {
        // Only next to the mouse the size matters, and there it is the size of the sentence.
        let wide = long(self.sentence()) as f32 * 6.2;
        let size = (wide.min(BESIDE) + 24.0, 10.0 + 15.0 * (wide / BESIDE).ceil().max(1.0));
        seat(&self.going(self.page(false)), &self.desk, was, |_| size)
    }

    fn mood(&self) -> Mood {
        if self.question.is_some() || self.approval.is_some() {
            return Mood::Asking;
        }
        match self.status {
            Status::Thinking => Mood::Thinking,
            Status::Working { .. } => Mood::Working,
            Status::YourTurn => Mood::Yours,
            Status::Done { .. } => Mood::Done,
            Status::Trouble { .. } => Mood::Trouble,
            _ => Mood::Calm,
        }
    }
}

pub struct Bar {
    pub ui: Ui<Tap>,
    orb: Life,
    /// The middle of the petals on the screen, and their size.
    x: Spring,
    y: Spring,
    r: Spring,
    /// The part of the glass that is left of the petals.
    side: Spring,
    w: Spring,
    h: Spring,
    /// How far the glass has come out from behind the petals.
    out: Spring,
    panel_w: Spring,
    panel_h: Spring,
    /// How much of the words is there. New words wait until the glass has room for them.
    ink: Spring,
    /// How much of the stop button is there. It stays while the words change.
    brake: Spring,
    said: (Page, u8, String),
    waits: bool,
    /// The work that is shown, and for how long already.
    told: (Status, Vec<Step>),
    age: f32,
    /// How far the buttons are below the place they think they are at. Whole pixels.
    down: f32,
    page: Page,
    seat: Seat,
    /// The window it sits on.
    on: isize,
    /// The mouse went down on the stop button.
    stopping: bool,
    /// The mouse is on it.
    over: bool,
    /// The buttons are out.
    reach: bool,
    /// The mouse button is down, perhaps to mark words.
    held: bool,
    /// Words came while the mouse lay on the petals. It has to leave them once before the
    /// buttons may hide the words.
    lies_there: bool,
    read: bool,
    /// The buttons keep the width of the words they replace, so the mouse stays on the glass.
    hold: f32,
    /// What the user says, and the part of it that fits: at the top, and on a window.
    tails: [(String, String); 2],
    /// Petals, glass and the dark sheet as they were painted last, in the layer.
    seen: [Rect; 3],
    new: bool,
    /// On its way from one screen to another, so it is not cut off at the edge of either.
    pub roams: bool,
}

impl Default for Bar {
    fn default() -> Self {
        Self::new()
    }
}

impl Bar {
    pub fn new() -> Bar {
        let start = Style::Rest.radius();
        Bar {
            ui: Ui::new(),
            orb: Life::new(start),
            x: Spring::new(0.0, 0.46, 0.80),
            y: Spring::new(0.0, 0.46, 0.66),
            r: Spring::new(start, 0.40, 0.74),
            side: Spring::new(0.5, 0.40, 0.90),
            w: Spring::new(TALL, 0.36, 0.80),
            h: Spring::new(TALL, 0.34, 0.86),
            out: Spring::new(0.0, 0.38, 0.74),
            panel_w: Spring::new(0.0, 0.36, 0.86),
            panel_h: Spring::new(0.0, 0.38, 0.84),
            ink: Spring::new(1.0, 0.16, 1.0),
            brake: Spring::new(0.0, 0.14, 1.0),
            said: Default::default(),
            waits: false,
            told: Default::default(),
            age: 9.0,
            down: ANCHOR.1 - NEAR_TOP,
            page: Page::Asleep,
            seat: Seat::default(),
            on: 0,
            stopping: false,
            over: false,
            reach: false,
            held: false,
            lies_there: false,
            read: false,
            hold: 0.0,
            tails: Default::default(),
            seen: Default::default(),
            new: true,
            roams: false,
        }
    }

    /// Petals, glass and the dark sheet, in the layer: what is seen, and so what catches the
    /// mouse. Empty when it is not there.
    pub fn areas(&self) -> [Rect; 3] {
        self.seen
    }

    /// Where the arrow sits when it is at home, in the layer.
    pub fn nest(&self) -> Spot {
        ANCHOR
    }

    /// The middle of the petals on the screen, in units.
    pub fn at(&self) -> Spot {
        (self.x.x, self.y.x)
    }
    pub fn style(&self) -> Style {
        self.seat.style
    }
    /// The mouse of the user is on it.
    pub fn is_touched(&self) -> bool {
        self.over || self.held
    }
    /// Where it sits, or is on its way to.
    pub fn sits(&self) -> &Seat {
        &self.seat
    }

    /// The windows that caught the mouse are gone, so nobody will say that it left.
    pub fn let_go(&mut self) {
        const FAR: f32 = -9999.0;
        (self.held, self.stopping) = (false, false);
        self.ui.event(Event::Up { x: FAR, y: FAR });
        self.event(Event::Leave);
    }

    /// The same place, told in the numbers of another screen: times `k`, then `by` further.
    pub fn carry(&mut self, k: f32, by: Spot) {
        for (s, by) in [(&mut self.x, by.0), (&mut self.y, by.1)] {
            (s.x, s.to, s.v) = (s.x * k + by, s.to * k + by, s.v * k);
        }
    }

    pub fn event(&mut self, e: Event) -> Reply<Tap> {
        let inside = |y: f32| y - self.down;
        let told = match e.clone() {
            Event::Move { x, y } => Event::Move { x, y: inside(y) },
            Event::Down { x, y, clicks, shift } => Event::Down { x, y: inside(y), clicks, shift },
            Event::Up { x, y } => Event::Up { x, y: inside(y) },
            Event::Alt { x, y } => Event::Alt { x, y: inside(y) },
            Event::Wheel { x, y, dy } => Event::Wheel { x, y: inside(y), dy },
            other => other,
        };
        match e {
            Event::Move { x, y } => {
                self.over = true;
                let petals = self.seen[0].contains(x, y);
                self.lies_there &= petals;
                // On words that are being read, only the petals bring the buttons.
                if !self.held && !self.lies_there && (petals || self.seat.style != Style::Answer) {
                    self.reach = true;
                }
            }
            Event::Leave => (self.over, self.reach, self.lies_there) = (false, false, false),
            Event::Down { x, y, .. } => {
                self.held = true;
                self.stopping = self.stop_area().is_some_and(|a| a.grow(3.0).contains(x, y));
            }
            Event::Up { .. } => self.held = false,
            _ => {}
        }
        let mut r = self.ui.event(told);
        let stops = |t: &Tap| matches!(t, Tap::Stop | Tap::Close | Tap::Quit);
        if matches!(e, Event::Up { .. }) && std::mem::take(&mut self.stopping) && !r.messages.iter().any(stops) {
            // The glass moved away under the finger. Stop still means stop.
            r.messages.push(if self.page == Page::Reach { Tap::Close } else { Tap::Stop });
            r.used = true;
        }
        if r.messages.iter().any(stops) {
            self.age = CALM; // Now it must not wait.
        }
        r
    }

    /// The stop button, in the layer.
    fn stop_area(&self) -> Option<Rect> {
        let s = self.ui.readable().into_iter().find(|r| r.label.starts_with("Stop  Esc"))?;
        Some(Rect { y: s.area.y + self.down, ..s.area })
    }

    /// Work that changes faster than anybody can read is shown a little later. These are the
    /// facts to show instead until then.
    fn steady(&mut self, f: &Facts, dt: f32) -> Option<Facts> {
        self.age += dt;
        let quick = |p: Page| matches!(p, Page::Working | Page::Listening | Page::Done);
        let page = f.page(self.reach);
        if page == self.page && f.status == self.told.0 && f.steps == self.told.1 {
            return None;
        }
        if self.age < CALM && quick(self.page) && quick(page) {
            return Some(Facts { status: self.told.0.clone(), steps: self.told.1.clone(), ..f.clone() });
        }
        self.age = 0.0;
        self.told = (f.status.clone(), f.steps.clone());
        None
    }

    /// Paints one frame into the layer and says how soon the next one is needed.
    pub fn frame(&mut self, f: &Facts, c: &mut Canvas, dt: f32) -> Beat {
        self.run(f, c, dt, false)
    }

    /// The same, on a canvas that covers the whole screen.
    pub fn frame_on_screen(&mut self, f: &Facts, c: &mut Canvas, dt: f32) -> Beat {
        self.run(f, c, dt, true)
    }

    fn run(&mut self, f: &Facts, c: &mut Canvas, dt: f32, whole_screen: bool) -> Beat {
        self.ui.begin(c.scale, dt);
        let read = f.reads();
        if read && !std::mem::replace(&mut self.read, read) {
            (self.reach, self.lies_there) = (false, self.over);
        }
        self.read = read;
        let before = self.steady(f, dt);
        let waits = before.is_some();
        let f = before.as_ref().unwrap_or(f);
        let page = f.page(self.reach);
        if page == Page::Reach && self.page != page {
            self.hold = if self.h.to <= TALL + 1.0 { self.w.to.min(BESIDE + 40.0) } else { 0.0 };
        }
        self.page = page;

        let k = c.scale;
        let (hold, mut laid) = (self.hold, None);
        let (ui, tails) = (&mut self.ui, &mut self.tails);
        let now = seat(&f.going(page), &f.desk, &self.seat, |style| {
            let heard = last_part(tails, style, &f.heard, ui, k);
            laid = glass_for(page, style, f, heard, hold, ALL_THERE).map(|v| ui.lay(v, None, None));
            laid.as_ref().map_or((TALL, TALL), |l| (l.w, l.h.max(TALL)))
        });
        let panel = panel_for(page, f).map(|v| self.ui.lay(v.max_w(WIDEST), None, None));
        let same = self.is_same(page, now.style, f);
        let on = f.desk.window.map_or(0, |w| w.id);
        let mut moving = self.settle(now, on, laid.as_ref(), panel.as_ref(), dt) || waits;
        let feel = Feel {
            mood: f.mood(),
            mic: f.mic && f.awake,
            voice: f.level,
            speaking: f.voice,
            away: f.away,
            radius: self.r.to,
        };
        let mut beat = self.orb.step(&feel, dt, self.ui.still);

        let (glass, below) = self.shape();
        if let Some(l) = &laid {
            // How much of the room that the words need is there.
            let room = (glass.w / l.w).min(glass.h / l.h.max(TALL)).min(self.out.x + 0.1);
            moving |= self.fade_words(same, room, dt);
            self.brake.to = (self.out.x > 0.6 && now.style != Style::Mouse) as u8 as f32;
            if self.ui.still {
                self.brake.snap(self.brake.to);
            }
            moving |= self.brake.step(dt);
            let there = There { words: self.ink.x.clamp(0.0, 1.0), stop: self.brake.x.clamp(0.0, 1.0) };
            if there != ALL_THERE {
                let heard = last_part(&mut self.tails, now.style, &f.heard, &mut self.ui, k);
                laid = glass_for(page, now.style, f, heard, hold, there).map(|v| self.ui.lay(v, None, None));
            }
        } else {
            self.brake.snap(0.0);
        }
        self.down = ((ANCHOR.1 - NEAR_TOP) * k).round() / k;
        let shift = (((self.x.x - ANCHOR.0) * k).round() / k, ((self.y.x - ANCHOR.1) * k).round() / k);
        let screen = Rect::new(-shift.0, -shift.1, f.desk.size.0, f.desk.size.1);
        self.note_areas(glass, below, screen);
        c.save();
        if whole_screen {
            c.translate(shift.0, shift.1);
        }
        if !self.roams {
            c.clip(screen, 0.0);
        }
        let out = self.out.x.clamp(0.0, 1.0);
        if out > 0.02 {
            c.save();
            c.fade((out * 1.6).min(1.0));
            self.paint_glass(glass, page, c);
            c.restore();
        }
        // The petals lie over the neck, and the words over both.
        self.orb.paint(c, ANCHOR.0, ANCHOR.1);
        if out > 0.02 {
            c.save();
            c.fade((out * 1.6).min(1.0));
            self.paint_content(laid.as_ref(), panel.as_ref(), glass, below, c);
            c.restore();
        }
        self.catch_orb(f, c);
        c.translate(0.0, self.down);
        self.ui.end(c);
        c.restore();
        if moving || self.ui.moving() {
            beat = Beat::Full;
        }
        beat
    }

    /// The words are the ones of the last picture, or those with more behind them.
    fn is_same(&mut self, page: Page, style: Style, f: &Facts) -> bool {
        let text = match page {
            Page::Asleep | Page::Reach | Page::Ask | Page::Hearing => "",
            _ if style == Style::Mouse => f.sentence(),
            Page::Listening => if f.mic { "on" } else { "off" },
            Page::Question => f.question.as_ref().map_or("", |q| &q.text),
            Page::Approval => f.approval.as_ref().map_or("", |a| &a.title),
            Page::Answer => [f.answer.trim(), f.say.trim(), f.done()].into_iter().find(|t| !t.is_empty()).unwrap_or(""),
            Page::Working => current(f),
            Page::Yours => "yours",
            Page::Done => f.done(),
            Page::Trouble => if let Status::Trouble { what, .. } = &f.status { what } else { "" },
        };
        // A window or the top of the screen: the same words simply travel along.
        let look = match style {
            Style::Mouse => 1,
            Style::Steps => 2,
            _ => 0,
        };
        let (was, before, old) = &mut self.said;
        let same = (*was, *before) == (page, look) && (text == *old || !old.is_empty() && text.starts_with(old.as_str()));
        if !same || text != *old {
            // The glass keeps up with words that are just being said.
            self.w.response = if same || page == Page::Hearing { 0.18 } else { 0.36 };
            (*was, *before) = (page, look);
            text.clone_into(old);
        }
        same
    }

    /// Old words leave at once and new ones come when they fit, so there are never two.
    fn fade_words(&mut self, same: bool, room: f32, dt: f32) -> bool {
        if !same {
            self.waits = true;
            self.ink.snap(0.0);
        }
        if self.waits && (room > 0.90 || self.ui.still) {
            self.waits = false;
        }
        self.ink.to = if self.waits { 0.0 } else { 1.0 };
        if self.ui.still {
            self.ink.snap(1.0);
        }
        self.ink.step(dt) || self.waits
    }

    fn settle(&mut self, now: Seat, on: isize, words: Option<&Laid<Tap>>, panel: Option<&Laid<Tap>>, dt: f32) -> bool {
        let peeks = now.style == Style::Rest && self.over;
        let at = if peeks { (now.at.0, 12.0) } else { now.at };
        if std::mem::take(&mut self.new) {
            (self.x.x, self.y.x) = at;
        }
        if at != (self.x.to, self.y.to) {
            let far = (at.0 - self.x.x).hypot(at.1 - self.y.x);
            // It sticks to a window that is being moved, flies calmly over a long way, and
            // bounces a little on a short one.
            let sticks = now.style == Style::Window && self.seat.style == now.style && self.on == on;
            let (response, damping) = match far {
                _ if sticks && far < 400.0 => (0.12, 1.0),
                _ if far > 120.0 => (0.50, 0.88),
                _ => (0.46, 0.66),
            };
            for s in [&mut self.x, &mut self.y] {
                (s.response, s.damping) = (response, damping);
            }
            (self.x.to, self.y.to) = at;
        }
        (self.seat, self.on) = (now, on);
        self.r.to = now.style.radius() + if peeks { 5.0 } else { 0.0 };
        self.out.to = words.is_some() as u8 as f32;
        if let Some(l) = words {
            (self.w.to, self.h.to, self.side.to) = (l.w, l.h.max(TALL), now.side);
        }
        let (pw, ph) = panel.map_or((self.w.to * 0.7, 0.0), |p| (p.w, p.h));
        (self.panel_w.to, self.panel_h.to) = (pw, ph);
        if self.panel_h.x < 1.0 {
            // Closed: ready to open narrower than it will be, and at rest.
            self.panel_w.snap(pw * 0.80);
            self.panel_w.to = if ph > 0.0 { pw } else { self.panel_w.x };
        }
        let still = self.ui.still;
        let mut moving = false;
        for s in [
            &mut self.x,
            &mut self.y,
            &mut self.r,
            &mut self.side,
            &mut self.w,
            &mut self.h,
            &mut self.out,
            &mut self.panel_w,
            &mut self.panel_h,
        ] {
            if still {
                s.snap(s.to);
            } else {
                moving |= s.step(dt);
            }
        }
        moving
    }

    /// The glass and the dark sheet right now, in the layer.
    fn shape(&self) -> (Rect, Rect) {
        let out = self.out.x.clamp(0.0, 1.15);
        let (low, open) = (TALL * 0.8, out.min(1.0));
        let (wide, tall) = (TALL + (self.w.x.max(TALL) - TALL) * out, low + (self.h.x.max(low) - low) * open);
        // It slides out from behind the petals.
        let top = ANCHOR.1 + self.r.x * TUCK - (1.0 - out) * (self.r.x + 4.0);
        let glass = Rect::new(ANCHOR.0 - wide * self.side.x, top, wide, tall);
        let below = Rect::new(glass.center().0 - self.panel_w.x * 0.5, glass.bottom() + PANEL_GAP, self.panel_w.x, self.panel_h.x.max(0.0));
        (glass, below)
    }

    fn note_areas(&mut self, glass: Rect, below: Rect, screen: Rect) {
        let r = self.r.x + if self.seat.style == Style::Rest { 4.0 } else { 0.0 };
        let there = |r: Rect, yes: bool| {
            let r = if self.roams { r } else { r.intersect(screen) };
            if yes && r.w > 0.5 && r.h > 0.5 { r } else { Rect::default() }
        };
        self.seen = [
            there(Rect::new(ANCHOR.0 - r, ANCHOR.1 - r, r * 2.0, r * 2.0), true),
            there(glass, self.out.x > 0.5 && self.out.to > 0.5),
            there(below, below.h > 1.0),
        ];
    }

    /// One piece of clear liquid glass, with a small neck that holds the petals.
    fn paint_glass(&self, glass: Rect, page: Page, c: &mut Canvas) {
        let [_, body, glow, _] = self.orb.hues().0;
        let warm = if page == Page::Ask { 0.30 } else { 0.0 };
        c.glass(&Glass {
            bar: glass,
            bar_radius: round_of(glass),
            bead: (ANCHOR.0, ANCHOR.1 + self.r.x * 0.25, self.r.x * 0.62),
            melt_bead: 13.0,
            seep: [glow.a(warm), body.a(warm * 0.7)],
            ..Glass::default()
        });
    }

    fn paint_content(&mut self, words: Option<&Laid<Tap>>, panel: Option<&Laid<Tap>>, glass: Rect, below: Rect, c: &mut Canvas) {
        if let Some(l) = words {
            c.save();
            c.clip(glass, round_of(glass));
            c.translate(0.0, self.down);
            // The stop button is always at the right end, also while the glass is still too
            // small or too large. Without one the words are in the middle.
            let (x, y) = match self.seat.style {
                Style::Mouse => (glass.center().0 - l.w * 0.5, glass.y + (glass.h - l.h).max(0.0) * 0.5),
                _ => (glass.right() - l.w, glass.y),
            };
            self.ui.draw(l, x, y - self.down, c);
            c.restore();
        }
        if below.h > 2.0 {
            let r = (below.h * 0.5).min(18.0);
            let there = (below.h / 24.0).min(1.0);
            // Dark glass: exact words and buttons need a calm ground, but its rim still bends what is behind.
            c.save();
            c.fade(there);
            c.glass(&Glass { bar: below, bar_radius: r, tint: Color::hex(0x0B0D12).a(0.84), ..Glass::default() });
            c.restore();
            if let Some(p) = panel {
                c.save();
                c.clip(below, r);
                c.translate(0.0, self.down);
                self.ui.draw(p, below.center().0 - p.w * 0.5, below.y - self.down, c);
                c.restore();
            }
        }
    }

    /// The petals can be pressed anywhere.
    fn catch_orb(&mut self, f: &Facts, c: &mut Canvas) {
        let r = self.r.x;
        let tip = if f.awake { "Listen" } else { "Wake up" };
        let v = gap(1.0).size(r * 2.0, r * 2.0).name("orb").tip(tip).press(Tap::Orb);
        let v = self.ui.lay(v, None, None);
        self.ui.draw(&v, ANCHOR.0 - r, ANCHOR.1 - r - self.down, c);
    }

}

/// The newest words that fit on one line.
fn last_part<'a>(tails: &'a mut [(String, String); 2], style: Style, text: &str, ui: &mut Ui<Tap>, scale: f32) -> &'a str {
    let (tail, most) = if style == Style::Window { (&mut tails[1], BESIDE) } else { (&mut tails[0], LONGEST - 12.0) };
    if text != tail.0 {
        let mut fits = |t: &str| ui.fonts.shape(t, TAG, scale, None, 1).w / scale <= most;
        let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
        *tail = (text.to_owned(), if fits(&line) { line } else { ending(&line, fits) });
    }
    &tail.1
}

/// How much room a text needs, in letters of ordinary width. Chinese signs and faces are
/// about twice as wide.
fn long(text: &str) -> usize {
    text.chars().map(|c| if c > '\u{2E80}' { 2 } else { 1 }).sum()
}

fn round_of(glass: Rect) -> f32 {
    (glass.h * 0.5).min(14.0)
}

/// As many of the last words as fit, behind three dots.
fn ending(text: &str, mut fits: impl FnMut(&str) -> bool) -> String {
    // Letters as people see them: a family, a flag or a letter with its signs is one.
    let letters: Vec<(usize, &str)> = text.grapheme_indices(true).collect();
    // Some languages have no spaces, so a line may begin at any of their letters.
    let begins = |n: &usize| *n > 0 && letters[*n].1 != " " && (letters[n - 1].1 == " " || letters[*n].1 > "\u{2E80}");
    let mut longest = |starts: &mut dyn Iterator<Item = usize>, dots: &str| {
        starts.map(|n| format!("{dots}{}", &text[letters[n].0..])).take_while(|t| fits(t)).last()
    };
    longest(&mut (0..letters.len()).rev().filter(begins), "\u{2026} ")
        // One endless word: then its last letters.
        .or_else(|| longest(&mut (0..letters.len()).rev(), "\u{2026}"))
        .unwrap_or_default()
}

/// Where the first sentence ends, if more follows.
fn first_end(text: &str) -> Option<usize> {
    let all: Vec<(usize, char)> = text.char_indices().collect();
    (1..all.len()).find_map(|n| {
        let (before, now) = (all[n - 1].1, all[n].1);
        // After these signs there is no space.
        if matches!(before, '\u{3002}' | '\u{FF01}' | '\u{FF1F}') {
            return Some(all[n].0);
        }
        let ends = matches!(before, '.' | '!' | '?' | ':' | '\u{61F}' | '\u{964}') && now.is_whitespace() || now == '\n';
        // "Dr. Rao" and "No. 5" are not the end of anything.
        let whole = all[n].0 >= 8 && text[all[n].0..].trim_start().chars().next().is_some_and(|c| !c.is_lowercase());
        (ends && whole).then_some(all[n].0)
    })
}

fn last_sentence(text: &str) -> &str {
    let mut rest = text.trim();
    while let Some(n) = first_end(rest) {
        rest = rest[n..].trim_start();
    }
    rest
}

/// A short first sentence stands above the rest, a little stronger.
fn title_and_rest(text: &str) -> (&str, &str) {
    let text = text.trim();
    let end = first_end(text).unwrap_or(text.len());
    if long(&text[..end]) <= 64 { (text[..end].trim_end(), text[end..].trim_start()) } else { ("", text) }
}

// ------------------------------------------------------------- the light glass

/// The way to stop, and beside it the way out.
/// It keeps its name on every page, so a press counts even when the words change meanwhile.
fn stop(t: Tap, there: There) -> View<Tap> {
    row([stop_button(t).name("stop"), quit_button(Tap::Quit).name("quit")]).center().gap(5.0).keep_size().fade(there.stop)
}

/// How much is seen of the words and of the stop button while the glass changes.
#[derive(Clone, Copy, PartialEq)]
struct There {
    words: f32,
    stop: f32,
}
const ALL_THERE: There = There { words: 1.0, stop: 1.0 };

fn pill(kids: Vec<View<Tap>>) -> View<Tap> {
    row(kids).center().min_h(TALL).pad4(0.0, 5.0, 0.0, 12.0).gap(6.0).ink(COAL)
}

/// A few words and the stop button.
fn tag(text: &str, busy: bool, most: f32, there: There) -> View<Tap> {
    let mut label = words(text.to_owned(), TAG).max_w(most).pad2(5.0, 0.0).ink(COAL);
    if busy {
        label = label.shimmer().lines(1);
    }
    pill(vec![row([label]).fade(there.words), stop(Tap::Stop, there)])
}

/// What the light glass holds. None = no glass.
fn glass_for(page: Page, style: Style, f: &Facts, heard: &str, hold: f32, there: There) -> Option<View<Tap>> {
    let most = if style == Style::Window { BESIDE } else { LONGEST };
    let hears = || pill(vec![row([words(heard.to_owned(), TAG).ink(COAL)]).fade(there.words), stop(Tap::Stop, there)]);
    Some(match page {
        Page::Asleep => return None,
        Page::Reach => reach(f, hold, there),
        // Next to the mouse there is only the sentence. The buttons come with the mouse.
        _ if style == Style::Mouse => {
            pill(vec![words(f.sentence().to_owned(), TAG).max_w(BESIDE).pad2(5.0, 0.0)]).pad2(0.0, 12.0).fade(there.words)
        }
        Page::Hearing => hears(),
        Page::Listening => tag(if f.mic { "Listening" } else { "Mic is off" }, false, most, there),
        Page::Ask => ask(f).fade(there.words),
        Page::Working if style == Style::Steps => steps(f, there),
        Page::Working if f.speaks() => hears(),
        Page::Working => tag(current(f), true, most, there),
        Page::Question => {
            let q = f.question.as_ref();
            card("question", q.map_or("", |q| &q.text), &q.map_or(String::new(), |q| q.choices.join(", ")), there)
        }
        // Saying yes is enough. There is nothing to press.
        Page::Approval => {
            let a = f.approval.as_ref();
            card("approval", a.map_or("", |a| &a.title), a.filter(|a| !unseen(a.risk)).map_or("", |a| &a.detail), there)
        }
        Page::Answer => {
            let (name, text) = match (f.answer.trim().is_empty(), f.say.trim().is_empty()) {
                (false, _) => ("answer", f.answer.as_str()),
                (_, false) => ("say", f.say.as_str()),
                _ => ("done", f.done()),
            };
            let (title, rest) = title_and_rest(text);
            card(name, title, rest, there)
        }
        Page::Yours => tag("Your turn", false, most, there),
        Page::Done => tag(f.done(), false, most, there),
        Page::Trouble => tag(if let Status::Trouble { what, .. } = &f.status { what } else { "" }, false, most, there),
    })
}

fn current(f: &Facts) -> &str {
    if let Status::Working { label } = &f.status { label } else { "Thinking" }
}

fn reach(f: &Facts, hold: f32, there: There) -> View<Tap> {
    let mut buttons = vec![
        coal_button(if f.mic { Pic::Mic } else { Pic::MicOff }, if f.mic { "Stop listening" } else { "Listen" }, Tap::Mic),
        coal_button(Pic::Keys, "Type instead", Tap::Type),
    ];
    if !f.alone {
        buttons.push(coal_button(Pic::Window, "Open the window", Tap::Window));
    }
    buttons.push(stop(Tap::Close, ALL_THERE));
    pill(buttons)
    .fade(there.words)
    .pad4(0.0, 5.0, 0.0, 5.0)
    .gap(2.0)
    .middle()
    .min_w(hold)
}

fn ask(f: &Facts) -> View<Tap> {
    let box_ = field(ASK, "Tell me what to do", LEAD).submit(Tap::Send).change(Tap::Typed);
    // Work goes on while somebody types, so it can be stopped here too.
    let last = if f.is_busy() { stop(Tap::Stop, ALL_THERE) } else { coal_button(Pic::Mic, &format!("Talk instead  {}", f.shortcut), Tap::Orb) };
    pill(vec![row([box_.grow()]).w(252.0).ink(COAL), last])
        .min_h(FIELD_TALL)
        .pad4(0.0, 7.0, 0.0, 15.0)
}

/// The last two steps that are over, and the one it is at.
fn steps(f: &Facts, there: There) -> View<Tap> {
    let one = |pic: Pic, label: View<Tap>| row([icon(pic, 9.5).ink(COAL.a(0.74)), label.max_w(STEP)]).center().gap(7.0).h(19.0);
    let from = f.steps.len().saturating_sub(2);
    let mut rows: Vec<View<Tap>> = f.steps[from..]
        .iter()
        .map(|s| one(if s.ok { Pic::Check } else { Pic::Close }, line(s.label.clone(), SOFT).ink(COAL.a(0.74))))
        .collect();
    rows.push(one(Pic::Right, line(current(f).to_owned(), TAG).ink(COAL).shimmer()));
    row([col(rows).fade(there.words), stop(Tap::Stop, there).margin(2.0, 0.0, 0.0, 0.0)]).top().gap(16.0).pad4(8.0, 8.0, 8.0, 13.0)
}

/// Something to read: a stronger line, and the rest under it.
fn card(name: &str, title: &str, rest: &str, there: There) -> View<Tap> {
    if rest.is_empty() && long(title) <= ONE_LINE {
        return tag(title, false, LONGEST, there);
    }
    let most = long(title).max(long(rest));
    let wide = if most <= 130 { 236.0 } else if most <= 420 { 300.0 } else { 390.0 };
    let mut kids = Vec::new();
    if !title.is_empty() {
        kids.push(words(title.to_owned(), TAG).name((name, "title")).max_w(wide).select(1));
    }
    if !rest.is_empty() {
        kids.push(words(rest.to_owned(), SOFT).name((name, "rest")).ink(COAL.a(0.74)).max_w(wide).select(2));
    }
    let text = scroll((name, "text"), col(kids).gap(3.0)).max_h(TALLEST).fade(there.words);
    row([text, stop(Tap::Stop, there)]).top().gap(12.0).pad4(10.0, 9.0, 11.0, 15.0).ink(COAL)
}

// ----------------------------------------------------- the black sheet below

fn sheet(name: &str, kids: Vec<View<Tap>>) -> View<Tap> {
    col(kids).name(("sheet", key(name))).enter(Enter::Fade).pad2(9.0, 14.0).ink(INK)
}

/// Exact commands, repairs and suggestions. Everything else fits in the light glass.
fn panel_for(page: Page, f: &Facts) -> Option<View<Tap>> {
    match page {
        Page::Trouble => match &f.status {
            Status::Trouble { fix, .. } if !fix.is_empty() || !f.fix.is_empty() => Some(trouble(fix, &f.fix)),
            _ => None,
        },
        Page::Approval => f.approval.as_ref().filter(|a| unseen(a.risk) && !a.detail.is_empty()).map(|a| {
            let text = words(a.detail.clone(), CODE).max_w(WIDEST - 28.0).select(3);
            sheet("detail", vec![scroll("detail text", text).max_h(TALLEST)])
        }),
        Page::Ask if !f.suggestions.is_empty() => Some(suggestions(f)),
        _ => None,
    }
}

/// Things that happen out of sight: the user has to be able to read what exactly.
fn unseen(r: Risk) -> bool {
    matches!(r, Risk::Command | Risk::Install | Risk::Security)
}

fn trouble(fix: &str, button: &str) -> View<Tap> {
    let mut kids = vec![words(fix.to_owned(), BODY).ink(INK2).max_w(320.0)];
    if !button.is_empty() {
        kids.push(row([main_button(button, Tap::Fix)]).margin(S5, 0.0, 3.0, 0.0));
    }
    sheet("trouble", kids)
}

fn suggestions(f: &Facts) -> View<Tap> {
    let rows = f.suggestions.iter().enumerate().map(|(n, s)| {
        row([icon(s.pic, 16.0).ink(INK2), line(s.title.clone(), BODY).grow(), line(s.note.clone(), SMALL).ink(INK3).keep_size()])
            .h(30.0)
            .center()
            .gap(S5)
            .pad2(0.0, S5)
            .round(10.0)
            .hover(LIFT)
            .press(Tap::Suggestion(n))
    });
    col(rows).name(("sheet", "suggestions")).enter(Enter::Fade).pad(S3).min_w(340.0).ink(INK)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seat::Room;

    fn part_of(bar: &mut Bar, text: &str) -> String {
        bar.ui.begin(1.25, 0.0);
        last_part(&mut bar.tails, Style::Talk, text, &mut bar.ui, 1.25).to_owned()
    }
    fn play(bar: &mut Bar, f: &Facts, seconds: f32) -> Beat {
        let mut c = Canvas::new(1.25);
        let mut beat = Beat::Full;
        for _ in 0..(seconds * 60.0) as usize {
            c.clear(1.25);
            beat = bar.frame(f, &mut c, 1.0 / 60.0);
        }
        beat
    }

    fn awake() -> Facts {
        Facts { awake: true, mic: true, desk: Desk { size: (1200.0, 760.0), ..Desk::default() }, ..Facts::default() }
    }
    fn working(labels: &[&str]) -> Facts {
        let mut f = awake();
        for l in labels {
            f.tell(Status::Working { label: (*l).into() });
        }
        f
    }
    fn at_window() -> Facts {
        let mut f = working(&["Checking week 51"]);
        f.desk.window = Some(Room { area: Rect::new(200.0, 200.0, 700.0, 400.0), ..Room::default() });
        f
    }
    fn by_mouse() -> Facts {
        let mut f = awake();
        f.saying = "Fruit is dearer now. This one went up a third".into();
        (f.desk.mouse, f.desk.pointing) = (Some((500.0, 300.0)), true);
        f.desk.marks = vec![Rect::new(400.0, 280.0, 60.0, 20.0)];
        f
    }
    fn answer(text: &str) -> Facts {
        Facts { answer: text.into(), ..awake() }
    }
    fn approval(risk: Risk) -> Facts {
        let approval = Approval { title: "Send it?".into(), detail: "this".into(), yes: "Send".into(), risk, area: None };
        Facts { approval: Some(approval), ..awake() }
    }
    /// All that can be pressed, in the layer.
    fn readable(bar: &Bar) -> Vec<(String, Rect)> {
        bar.ui.readable().into_iter().map(|r| (r.label, Rect { y: r.area.y + bar.down, ..r.area })).collect()
    }
    fn stop_of(bar: &Bar) -> Option<Rect> {
        readable(bar).into_iter().find(|(l, _)| l.starts_with("Stop  Esc")).map(|(_, a)| a)
    }
    fn labels(bar: &Bar) -> Vec<String> {
        bar.ui.readable().into_iter().map(|r| r.label).collect()
    }
    /// All styles but rest, each with a little name.
    fn all() -> Vec<(Style, Facts)> {
        vec![
            (Style::Talk, Facts { heard: "tell Maya it went up".into(), ..awake() }),
            (Style::Steps, working(&["Read Maya's email", "Found week 51", "Writing the answer"])),
            (Style::Answer, answer("Rice is down 33%. You spent 412.00 on food this week, 4% more than last week.")),
            (Style::Mouse, by_mouse()),
            (Style::Window, at_window()),
        ]
    }

    #[test]
    fn asleep_costs_nothing_and_waking_moves() {
        let mut bar = Bar::new();
        assert_eq!(play(&mut bar, &Facts::default(), 2.0), Beat::Still);
        let awake = Facts { awake: true, mic: true, ..Facts::default() };
        assert_eq!(play(&mut bar, &awake, 0.2), Beat::Full);
        // Nobody says anything: after a while even the currents stop.
        assert_eq!(play(&mut bar, &awake, 10.0), Beat::Slow);
        assert_eq!(play(&mut bar, &awake, 15.0), Beat::Still);
    }

    #[test]
    fn every_style_comes_to_rest_and_the_way_back_too() {
        for (style, f) in all() {
            let mut bar = Bar::new();
            play(&mut bar, &f, 3.0);
            assert_eq!(bar.style(), style);
            // Work shimmers and breathes. Everything else has to become quiet.
            if !f.is_busy() {
                assert_eq!(play(&mut bar, &f, 25.0), Beat::Still, "{style:?}");
            }
            let asleep = Facts { awake: false, mic: false, desk: f.desk.clone(), ..Facts::default() };
            assert_eq!(play(&mut bar, &asleep, 3.0), Beat::Still, "asleep after {style:?}");
            assert_eq!((bar.style(), bar.at()), (Style::Rest, (600.0, 1.0)));
        }
    }

    #[test]
    fn the_pill_stays_tiny_and_centred_under_the_orb() {
        let mut bar = Bar::new();
        for label in ["Writing back", "Building the Swiss clock"] {
            let f = Facts { awake: true, mic: true, status: Status::Working { label: label.into() }, ..Facts::default() };
            play(&mut bar, &f, 2.0);
            let [orb, words, below] = bar.areas();
            let both = orb.union(words);
            assert!(both.w < 220.0 && both.h < 85.0 && below == Rect::default(), "{both:?}");
            assert!((words.center().0 - bar.nest().0).abs() < 0.5);
        }
    }

    #[test]
    fn nothing_to_press_but_stop_and_close_when_it_asks() {
        for risk in [Risk::Send, Risk::Pay, Risk::Delete] {
            let mut bar = Bar::new();
            play(&mut bar, &approval(risk), 1.0);
            let labels = labels(&bar);
            assert_eq!(labels.len(), 3, "the orb, stop and close, nothing else: {labels:?}");
        }
    }

    #[test]
    fn stop_can_always_be_reached() {
        let mut every = all();
        every.extend([
            (Style::Answer, approval(Risk::Send)),
            (Style::Answer, approval(Risk::Command)),
            (Style::Answer, Facts { question: Some(Question { text: "Which one?".into(), choices: vec!["Red".into()] }), ..awake() }),
            (Style::Answer, answer(&"A very long answer that nobody can read at once. ".repeat(80))),
            (Style::Talk, awake()),
            (Style::Talk, Facts { status: Status::YourTurn, ..awake() }),
            (Style::Talk, Facts { status: Status::Trouble { what: "No internet".into(), fix: "Wait".into() }, ..awake() }),
        ]);
        for (style, f) in every {
            let mut bar = Bar::new();
            play(&mut bar, &f, 2.0);
            assert_eq!(bar.style(), style);
            if style == Style::Mouse {
                // There the buttons come out under the user's own mouse.
                let (x, y) = bar.areas()[1].center();
                bar.event(Event::Move { x, y });
                play(&mut bar, &f, 1.0);
                assert_eq!(bar.style(), style, "it stays where it is");
            }
            let s = stop_of(&bar).unwrap_or_else(|| panic!("no stop: {style:?}"));
            let ((x, y), glass) = (s.center(), bar.areas()[1]);
            assert!(glass.contains(s.x, s.y) && glass.contains(s.right() - 0.1, s.bottom() - 0.1), "{style:?}: {:?} in {glass:?}", s);
            bar.event(Event::Down { x, y, clicks: 1, shift: false });
            let got = bar.event(Event::Up { x, y }).messages;
            assert!(matches!(got[..], [Tap::Stop | Tap::Close]), "{got:?}");
        }
    }

    /// Whatever the pill shows, there is a way to get rid of it, and it is not the way to stop.
    #[test]
    fn it_can_be_closed_from_every_pill() {
        for (style, f) in all().into_iter().filter(|(s, _)| *s != Style::Mouse).chain([(Style::Talk, awake())]) {
            let mut bar = Bar::new();
            play(&mut bar, &f, 2.0);
            let (s, glass) = (stop_of(&bar).unwrap(), bar.areas()[1]);
            let q = readable(&bar).into_iter().find(|(l, _)| l == "Close Glider").unwrap_or_else(|| panic!("no way out: {style:?}")).1;
            assert!(q.x - s.right() > 3.5 && q.right() <= glass.right() - 2.0, "{style:?}: {q:?} beside {s:?} in {glass:?}");
            let (x, y) = q.center();
            bar.event(Event::Down { x, y, clicks: 1, shift: false });
            assert_eq!(bar.event(Event::Up { x, y }).messages, [Tap::Quit], "{style:?}");
        }
    }

    #[test]
    fn a_press_on_stop_counts_when_the_step_changes_under_it() {
        let mut bar = Bar::new();
        let mut f = working(&["One", "Two", "Three"]);
        play(&mut bar, &f, 2.0);
        let s = stop_of(&bar).unwrap();
        let (x, y) = s.center();
        bar.event(Event::Down { x, y, clicks: 1, shift: false });
        f.tell(Status::Working { label: "Four".into() });
        play(&mut bar, &f, 0.05);
        assert_eq!(bar.event(Event::Up { x, y }).messages, [Tap::Stop]);
    }

    #[test]
    fn it_changes_without_a_jump_even_half_way() {
        let mut bar = Bar::new();
        let mut c = Canvas::new(1.25);
        let mut styles = all();
        styles.push((Style::Rest, Facts { awake: false, mic: false, ..awake() }));
        play(&mut bar, &styles[0].1, 2.0);
        let mut before: Option<(Spot, [Rect; 3])> = None;
        // A new wish every fifth of a second, so hardly any change is ever finished.
        for n in 0..60 {
            let f = &styles[(n * 7 + n / 6) % styles.len()].1;
            for _ in 0..12 {
                c.clear(1.25);
                bar.frame(f, &mut c, 1.0 / 60.0);
                let now = (bar.at(), bar.shape());
                if let Some((at, [glass, ..])) = before {
                    let far = (now.0.0 - at.0).hypot(now.0.1 - at.1);
                    assert!(far < 90.0, "jumped {far}");
                    let grown = (now.1.0.w - glass.w).abs().max((now.1.0.h - glass.h).abs());
                    assert!(grown < 60.0, "the glass jumped {grown}");
                }
                before = Some((now.0, [now.1.0, now.1.1, Rect::default()]));
            }
        }
    }

    #[test]
    fn what_is_seen_catches_the_mouse_while_it_moves() {
        let mut bar = Bar::new();
        play(&mut bar, &awake(), 2.0);
        let mut c = Canvas::new(1.25);
        for _ in 0..40 {
            c.clear(1.25);
            bar.frame(&at_window(), &mut c, 1.0 / 60.0);
            let (glass, _) = bar.shape();
            let [orb, seen, _] = bar.areas();
            assert!((seen.x - glass.x).abs() < 0.01 && (seen.w - glass.w).abs() < 0.01, "{seen:?} {glass:?}");
            assert!((orb.center().0 - bar.nest().0).abs() < 0.01);
        }
    }

    #[test]
    fn steps_are_counted_from_what_it_is_told() {
        let mut f = awake();
        let label = |s: &str| Status::Working { label: s.into() };
        f.tell(Status::Thinking);
        f.tell(label("One"));
        f.tell(label("One"));
        assert!(f.steps.is_empty(), "the same step again is no new one");
        f.tell(Status::Thinking);
        assert_eq!((f.steps.len(), f.seat(&Seat::default()).style), (1, Style::Talk), "one step and a thought are not a list");
        f.tell(label("Two"));
        assert_eq!(f.seat(&Seat::default()).style, Style::Steps);
        f.went(false);
        f.tell(Status::YourTurn);
        f.tell(label("Three"));
        f.tell(label("Four"));
        let last: Vec<(&str, bool)> = f.steps.iter().map(|s| (s.label.as_str(), s.ok)).collect();
        assert!(last.ends_with(&[("Three", true)]), "{last:?}");
        f.tell(Status::Done { text: "Sent".into(), seconds: 1.0, cost: 0.0 });
        assert!(f.steps.is_empty() && f.seat(&Seat::default()).style == Style::Talk);
    }

    #[test]
    fn a_step_that_failed_gets_no_tick() {
        let mut f = working(&["One"]);
        f.went(false);
        f.tell(Status::Thinking);
        assert_eq!(f.steps, [Step { label: "One".into(), ok: false }]);
        f.tell(Status::Working { label: "Two".into() });
        f.tell(Status::Thinking);
        assert!(f.steps[1].ok);
        f.went(false);
        assert!(!f.steps[1].ok, "the news may come a little late");
    }

    #[test]
    fn long_speech_shows_its_end() {
        let mut bar = Bar::new();
        let text = "please write to Maya that the price of the fruit went up a third since last week and ask her for another shop";
        let part = part_of(&mut bar, text);
        assert!(part.starts_with('\u{2026}') && part.ends_with("ask her for another shop"), "{part}");
        assert_eq!(part_of(&mut bar, "stop"), "stop");
        let part = part_of(&mut bar, &"\u{4F60}\u{597D}".repeat(60));
        assert!(part.chars().count() > 10 && part.chars().count() < 40, "{part}");
        let part = part_of(&mut bar, &"a".repeat(300));
        assert!(bar.ui.fonts.shape(&part, TAG, 1.25, None, 1).w / 1.25 <= LONGEST && part.starts_with('\u{2026}'), "{part}");
    }

    #[test]
    fn sentences_are_split_where_they_end() {
        assert_eq!(last_sentence("Fruit is dearer now. This one went up a third"), "This one went up a third");
        assert_eq!(last_sentence("It costs 4.50 now"), "It costs 4.50 now");
        assert_eq!(title_and_rest("Sent."), ("Sent.", ""));
        assert_eq!(title_and_rest("Rice is down 33%. You spent 412.00"), ("Rice is down 33%.", "You spent 412.00"));
        let long = "word ".repeat(30);
        assert_eq!(title_and_rest(&long).0, "");
    }

    #[test]
    fn a_long_answer_scrolls_and_its_words_can_be_marked() {
        let mut bar = Bar::new();
        let f = answer(&"A very long answer that nobody can read at once. ".repeat(80));
        play(&mut bar, &f, 2.0);
        let glass = bar.areas()[1];
        assert!(glass.h > 300.0 && glass.bottom() < LAYER.1 - 40.0, "{glass:?}");
        let (x, y) = (glass.x + 40.0, glass.y + 60.0);
        assert!(bar.event(Event::Wheel { x, y, dy: 120.0 }).used, "it scrolls");
        play(&mut bar, &f, 0.5);
        // The mouse on the words does not bring the buttons, or the words would be gone.
        bar.event(Event::Move { x, y });
        play(&mut bar, &f, 0.3);
        assert_eq!(bar.style(), Style::Answer);
        bar.event(Event::Down { x, y, clicks: 1, shift: false });
        bar.event(Event::Move { x: x + 120.0, y: y + 30.0 });
        bar.event(Event::Up { x: x + 120.0, y: y + 30.0 });
        play(&mut bar, &f, 0.1);
        let ctrl = glider_ui::Mods { ctrl: true, ..Default::default() };
        let got = bar.event(Event::Press(glider_ui::Nav::Letter('c'), ctrl)).copy.unwrap_or_default();
        assert!(got.len() > 20, "{got:?}");
    }

    #[test]
    fn an_answer_is_not_hidden_by_a_mouse_that_lies_there() {
        let mut bar = Bar::new();
        play(&mut bar, &awake(), 1.0);
        let (x, y) = bar.areas()[0].center();
        bar.event(Event::Move { x, y });
        play(&mut bar, &awake(), 1.0);
        assert!(labels(&bar).iter().any(|l| l == "Type instead"));
        let f = answer("Rice is down 33%. You spent 412.00 on food this week.");
        play(&mut bar, &f, 1.0);
        bar.event(Event::Move { x: x + 1.0, y });
        play(&mut bar, &f, 1.0);
        assert_eq!(bar.style(), Style::Answer, "a small push is no wish for buttons");
        bar.event(Event::Leave);
        bar.event(Event::Move { x, y });
        play(&mut bar, &f, 0.5);
        assert!(labels(&bar).iter().any(|l| l == "Type instead"));
    }

    #[test]
    fn new_words_wait_for_room_and_never_overlap_the_old() {
        for (from, f) in all() {
            for (to, g) in all() {
                if from == to {
                    continue;
                }
                let mut bar = Bar::new();
                play(&mut bar, &f, 2.0);
                play(&mut bar, &g, 0.017);
                assert!(bar.ink.x < 0.3, "{from:?} to {to:?}: {}", bar.ink.x);
                let mut frames = 1;
                while bar.ink.x < 0.95 {
                    play(&mut bar, &g, 0.017);
                    frames += 1;
                    assert!(frames < 45, "{from:?} to {to:?}: the words took too long");
                }
            }
        }
    }

    #[test]
    fn names_of_buttons_never_lie_on_the_petals() {
        let mut bar = Bar::new();
        let (x, y) = { play(&mut bar, &awake(), 1.0); bar.areas()[1].center() };
        bar.event(Event::Move { x, y });
        play(&mut bar, &awake(), 1.0);
        // Names open below when a button is less than 32 from the top.
        for r in bar.ui.readable() {
            assert!(r.area.y <= 32.0, "{} at {}", r.label, r.area.y);
        }
    }

    #[test]
    fn the_same_place_in_the_numbers_of_another_screen() {
        let mut bar = Bar::new();
        play(&mut bar, &at_window(), 3.0);
        let at = bar.at();
        bar.carry(1.25 / 2.0, (-300.0, 10.0));
        assert_eq!(bar.at(), (at.0 * 0.625 - 300.0, at.1 * 0.625 + 10.0));
    }

    // ------------------------------------------------------- trying to break it

    fn think() -> Status {
        Status::Thinking
    }
    fn work(label: &str) -> Status {
        Status::Working { label: label.into() }
    }

    #[test]
    fn quick_changes_do_not_flicker() {
        let mut bar = Bar::new();
        let mut f = awake();
        play(&mut bar, &f, 1.0);
        let (mut readable, mut blinks, mut was) = (0, 0, true);
        for n in 0..40 {
            f.tell([think(), work("Opening Mail"), Status::Listening, work("Reading")][n % 4].clone());
            for _ in 0..6 {
                play(&mut bar, &f, 0.017);
                let there = bar.ink.x > 0.6;
                readable += there as u32;
                blinks += (was && !there) as u32;
                was = there;
            }
        }
        // Four seconds of nonsense. The words must still be there most of the time.
        assert!(readable > 120 && blinks <= 16, "readable {readable} of 240, {blinks} blinks");
        play(&mut bar, &f, 1.0);
        assert!(bar.ink.x > 0.99 && labels(&bar).iter().any(|l| l.starts_with("Stop")), "it ends with what is true");
    }

    #[test]
    fn words_that_grow_do_not_blink() {
        let all = "Rice is down a third. Fruit went up a lot this week because of the cold. I can look for another shop if you like";
        for by_the_mouse in [true, false] {
            let mut f = if by_the_mouse { by_mouse() } else { awake() };
            let mut bar = Bar::new();
            let words: Vec<&str> = all.split(' ').collect();
            let mut worst = 1.0f32;
            for n in 2..words.len() {
                let part = words[..n].join(" ");
                if by_the_mouse { f.saying = part } else { f.say = part }
                for k in 0..6 {
                    play(&mut bar, &f, 0.017);
                    // A new sentence next to the mouse may fade in, but no single word.
                    if n > 6 && !(by_the_mouse && [15, 16, 17, 18].contains(&n)) && k > 0 {
                        worst = worst.min(bar.ink.x);
                    }
                }
            }
            assert!(worst > 0.6, "next to the mouse {by_the_mouse}: {worst}");
        }
    }

    #[test]
    fn the_words_of_the_user_stay_when_the_work_begins() {
        let mut f = Facts { heard: "tell Maya it went up".into(), ..awake() };
        f.tell(think());
        assert_eq!(f.heard, "tell Maya it went up");
        f.tell(Status::Idle);
        assert_eq!(f.heard, "");
    }

    #[test]
    fn a_thought_in_the_middle_does_not_double_a_step() {
        let mut f = working(&["Reading"]);
        f.tell(think());
        f.tell(work("Reading"));
        f.tell(work("Writing"));
        let all: Vec<&str> = f.steps.iter().map(|s| s.label.as_str()).collect();
        assert_eq!(all, ["Reading"]);
    }

    #[test]
    fn faces_and_flags_are_not_cut_in_half() {
        let mut bar = Bar::new();
        for one in ["\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}", "\u{1F44D}\u{1F3FD}", "\u{2764}\u{FE0F}", "\u{1F1EE}\u{1F1F3}"] {
            let part = part_of(&mut bar, &one.repeat(60));
            let rest = part.trim_start_matches('\u{2026}').trim_start();
            assert!(!rest.is_empty() && rest.chars().count() % one.chars().count() == 0 && rest.starts_with(one), "{part:?}");
        }
        // The widest letters still fit, and Hindi does not begin with a loose sign.
        for text in ["W".repeat(300), "\u{FDFD}".repeat(80), "\u{0915}\u{093F}".repeat(200)] {
            let part = part_of(&mut bar, &text);
            let wide = bar.ui.fonts.shape(&part, TAG, 1.25, None, 1).w / 1.25;
            assert!(wide <= LONGEST && !part.contains("\u{2026}\u{093F}"), "{wide} {part:?}");
        }
    }

    #[test]
    fn there_is_never_an_empty_piece_of_glass() {
        for f in [
            Facts { status: Status::Done { text: " ".into(), seconds: 1.0, cost: 0.0 }, ..awake() },
            Facts { heard: " \n".into(), ..awake() },
            Facts { say: " ".into(), ..awake() },
        ] {
            let mut bar = Bar::new();
            play(&mut bar, &f, 1.0);
            assert!((bar.areas()[1].w - { let mut b = Bar::new(); play(&mut b, &awake(), 1.0); b.areas()[1].w }).abs() < 0.5, "{f:?}");
        }
    }

    #[test]
    fn next_to_the_mouse_only_short_sentences() {
        let mut f = by_mouse();
        for text in ["one two three four ".repeat(30), "\u{4F60}\u{597D}\u{55CE}".repeat(30)] {
            f.saying = text;
            let mut bar = Bar::new();
            play(&mut bar, &f, 1.0);
            assert_ne!(bar.style(), Style::Mouse);
        }
        f.saying = "\u{4F60}\u{597D}\u{55CE}\u{4F60}\u{597D}\u{3002}\u{6C34}\u{679C}\u{3002}".into();
        assert_eq!(f.sentence(), "\u{6C34}\u{679C}\u{3002}");
    }

    /// Where a point of the screen is in the layer.
    fn in_layer(bar: &Bar, (x, y): Spot) -> Spot {
        (x - bar.at().0 + ANCHOR.0, y - bar.at().1 + ANCHOR.1)
    }

    #[test]
    fn stop_counts_when_the_glass_flies_away_under_the_finger() {
        for (from, f) in all() {
            for (to, g) in all() {
                if from == to || from == Style::Mouse {
                    continue;
                }
                for frames in [1, 4, 9, 20] {
                    let mut bar = Bar::new();
                    play(&mut bar, &f, 2.0);
                    let (x, y) = stop_of(&bar).unwrap().center();
                    let on_screen = (x + bar.at().0 - ANCHOR.0, y + bar.at().1 - ANCHOR.1);
                    bar.event(Event::Down { x, y, clicks: 1, shift: false });
                    play(&mut bar, &g, frames as f32 * 0.0171);
                    let (x, y) = in_layer(&bar, on_screen);
                    let got = bar.event(Event::Up { x, y }).messages;
                    assert!(matches!(got[..], [Tap::Stop | Tap::Close]), "{from:?} to {to:?}, {frames} frames: {got:?}");
                }
            }
        }
    }

    #[test]
    fn stop_stays_in_sight_at_the_right_end_while_the_style_changes() {
        for (from, f) in all() {
            for (to, g) in all() {
                if from == to || from == Style::Mouse || to == Style::Mouse {
                    continue;
                }
                let mut bar = Bar::new();
                play(&mut bar, &f, 2.0);
                for n in 0..40 {
                    play(&mut bar, &g, 0.017);
                    let (s, glass) = (stop_of(&bar).unwrap(), bar.areas()[1]);
                    assert!(bar.brake.x > 0.95 && s.intersect(glass).w > s.w - 0.5 && glass.right() - s.right() < 32.0, "{from:?} to {to:?}, {n}: {s:?} in {glass:?}");
                }
            }
        }
    }

    #[test]
    fn on_a_narrow_window_the_label_does_not_decide_the_place() {
        for wide in [230.0, 260.0, 300.0, 340.0, 380.0, 420.0, 460.0] {
            let style = |label: &str| {
                let mut f = working(&[label]);
                f.desk.window = Some(Room { area: Rect::new(200.0, 200.0, wide, 400.0), ..Room::default() });
                let mut bar = Bar::new();
                play(&mut bar, &f, 0.5);
                bar.style()
            };
            assert_eq!(style("Go"), style("Comparing every price with the one from last month"), "{wide}");
        }
    }

    #[test]
    fn a_window_at_the_edge_of_what_is_possible_does_not_make_it_jump() {
        let mut f = at_window();
        let mut bar = Bar::new();
        play(&mut bar, &f, 1.0);
        let (mut changes, mut was) = (0, bar.style());
        for y in [40.0, 58.0, 54.0, 55.0, 53.5, 54.5, 54.0, 55.5, 53.0, 56.0] {
            f.desk.window = Some(Room { area: Rect::new(200.0, y, 700.0, 400.0), ..Room::default() });
            play(&mut bar, &f, 0.1);
            changes += (bar.style() != was) as u32;
            was = bar.style();
        }
        assert!(changes <= 2, "{changes} changes");
    }

    #[test]
    fn it_keeps_up_with_a_window_that_is_thrown_about() {
        let mut f = at_window();
        let mut bar = Bar::new();
        play(&mut bar, &f, 2.0);
        f.desk.size = (4000.0, 2000.0);
        let mut worst = 0.0f32;
        for n in 0..60 {
            // The news comes with every fourth picture only: the PC is busy.
            let x = 200.0 + (n / 4) as f32 * 160.0;
            f.desk.window = Some(Room { area: Rect::new(x, 200.0, 700.0, 400.0), ..Room::default() });
            play(&mut bar, &f, 0.017);
            worst = worst.max(bar.x.to - bar.x.x);
        }
        assert!(worst < 260.0, "{worst} behind");
        play(&mut bar, &f, 0.5);
        assert!((bar.x.to - bar.x.x).abs() < 0.5);
    }

    #[test]
    fn typing_can_begin_next_to_the_mouse_and_on_a_window() {
        for mut f in [by_mouse(), at_window(), answer("Rice is down a third. You spent 412.00 on food this week")] {
            let mut bar = Bar::new();
            play(&mut bar, &f, 2.0);
            f.typing = true;
            bar.ui.focus(ASK);
            play(&mut bar, &f, 2.0);
            assert_eq!((bar.style(), bar.at()), (Style::Talk, (600.0, 33.0)));
            bar.event(Event::Type("hello".into()));
            assert_eq!(bar.ui.edit(ASK).text(), "hello");
            assert_eq!(stop_of(&bar).is_some(), f.is_busy(), "work can be stopped while typing");
            f.typing = false;
            play(&mut bar, &f, 2.0);
            assert_ne!(bar.style(), Style::Talk, "and it goes back to where it was");
        }
    }

    #[test]
    fn no_label_is_wider_than_the_room_kept_for_it() {
        for mut f in [working(&["Comparing every price with the one from last month"]), working(&["WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW"])] {
            f.desk.window = Some(Room { area: Rect::new(200.0, 200.0, 700.0, 400.0), ..Room::default() });
            for heard in ["", "please write to Maya that the price of the fruit went up a third since last week"] {
                f.heard = heard.into();
                let mut bar = Bar::new();
                play(&mut bar, &f, 2.0);
                assert_eq!(bar.style(), Style::Window);
                assert!(bar.areas()[1].w <= crate::seat::LABEL, "{:?}", bar.areas()[1]);
            }
        }
    }

    #[test]
    fn with_less_motion_everything_is_there_at_once() {
        let mut bar = Bar::new();
        bar.ui.still = true;
        for (n, (style, f)) in all().into_iter().chain(all().into_iter().rev()).enumerate() {
            let mut c = Canvas::new(1.25);
            // Long enough after the last change that nothing is held back.
            play(&mut bar, &f, if n == 0 { 0.017 } else { 0.5 });
            c.clear(1.25);
            bar.frame(&f, &mut c, 0.016);
            let to = (bar.x.to, bar.y.to);
            assert_eq!((bar.style(), bar.at(), bar.ink.x), (style, to, 1.0));
            assert!((bar.areas()[1].w - bar.w.to).abs() < 0.5);
        }
    }

    #[test]
    fn sleep_and_wake_in_quick_turns() {
        let mut bar = Bar::new();
        let (up, down) = (awake(), Facts { awake: false, mic: false, ..awake() });
        let mut before = None;
        for n in 0..50 {
            for _ in 0..3 {
                play(&mut bar, if n % 2 == 0 { &up } else { &down }, 0.017);
                let (glass, _) = bar.shape();
                assert!(glass.w > 0.0 && glass.w < 200.0 && glass.h > 0.0 && glass.h < 60.0, "{glass:?}");
                let now = (bar.y.x, glass.w);
                if let Some((y, w)) = before.replace(now) {
                    let (y, w): (f32, f32) = (y, w);
                    assert!((now.0 - y).abs() < 12.0 && (now.1 - w).abs() < 20.0, "a jump");
                }
            }
        }
        play(&mut bar, &down, 3.0);
        assert_eq!((bar.at(), bar.areas()[1]), ((600.0, 1.0), Rect::default()));
    }
}
