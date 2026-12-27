//! The petals and the pill under them. The pill is one line of glass that never grows: one word for what Glider is
//! doing, a way to stop it and a way to close it. Whatever Glider says or asks is written on the screen itself (see
//! `stage`), and nothing of it ever comes here. `seat` decides where both sit.

use glider_core::face::Status;
use glider_ui::theme::*;
use glider_ui::view::*;
use glider_ui::{Canvas, Color, Event, Glass, Laid, Pic, Rect, Reply, Spring, Type, Ui};

use crate::orb::{Beat, Feel, Life, Mood};
use crate::parts::*;
use crate::seat::{Desk, Going, Seat, Spot, Style, TUCK, seat};

/// Size of the layer all of this is drawn in. The layer goes wherever the petals go.
pub const LAYER: (f32, f32) = (480.0, 420.0);
/// Where the middle of the petals always is in that layer.
pub const ANCHOR: Spot = (240.0, 57.0);
/// The pill, always.
pub const WIDE: f32 = 128.0;
pub const TALL: f32 = 25.0;
/// The sheet with the text box is a thing of its own, below the pill.
const FIELD_WIDE: f32 = 316.0;
const FIELD_TALL: f32 = 34.0;
const PANEL_GAP: f32 = 9.0;
/// Names of small buttons open below them if they are this near to the top, and above them
/// otherwise. So everything is told to the buttons as if the petals were here: names under
/// the glass, never over the petals.
const NEAR_TOP: f32 = 2.0;
/// Work can change several times in a blink. A word stays at least this long, so that it can be
/// read and nothing flickers. What the user does is never held up by this.
const CALM: f32 = 0.5;
const TAG: Type = Type { size: 11.0, line: 15.0, weight: 570, track: 0.0, mono: false, even: false };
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
    /// Opens the main window.
    Window,
    Suggestion(usize),
}

/// Something Glider offers before anything is typed.
#[derive(Clone, Debug, PartialEq)]
pub struct Suggestion {
    pub pic: Pic,
    pub title: String,
    pub note: String,
}

/// Everything shown here. The app fills this in; the bar never asks around.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    pub status: Status,
    /// There is no window that could be opened.
    pub alone: bool,
    /// The orb is out. False = asleep at the top edge.
    pub awake: bool,
    /// The microphone is on.
    pub mic: bool,
    /// How loud the user is, 0 to 1.
    pub level: f32,
    /// How loud Glider's own voice is.
    pub voice: f32,
    /// The user is speaking.
    pub hears: bool,
    /// It has asked the user something and waits for the answer. The question is on the screen.
    pub asks: bool,
    /// The text box is out.
    pub typing: bool,
    pub suggestions: Vec<Suggestion>,
    pub shortcut: String,
    /// The glider is out on the screen.
    pub away: bool,
    /// What is around it on the screen.
    pub desk: Desk,
}

/// What the pill shows: one of a handful of words, or the buttons.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Page {
    #[default]
    Asleep,
    Listening,
    Mute,
    /// The mouse is on it: a few buttons come out.
    Reach,
    Typing,
    Thinking,
    Working,
    Yours,
    Done,
    Failed,
}

impl Page {
    fn word(self) -> &'static str {
        match self {
            Page::Asleep | Page::Reach => "",
            Page::Listening => "Listening",
            Page::Mute => "Mic is off",
            Page::Typing => "Typing",
            Page::Thinking => "Thinking",
            Page::Working => "Working",
            Page::Yours => "Your turn",
            Page::Done => "Done",
            Page::Failed => "Failed",
        }
    }
    /// These come and go by themselves, often in a blink.
    fn is_quick(self) -> bool {
        matches!(self, Page::Working | Page::Thinking | Page::Listening | Page::Done)
    }
}

impl Facts {
    pub fn is_busy(&self) -> bool {
        matches!(self.status, Status::Thinking | Status::Working { .. })
    }

    fn page(&self, reach: bool) -> Page {
        match &self.status {
            _ if self.asks => Page::Yours,
            Status::YourTurn => Page::Yours,
            Status::Thinking => Page::Thinking,
            Status::Working { .. } => Page::Working,
            _ if self.typing => Page::Typing,
            _ if !self.awake => Page::Asleep,
            _ if reach => Page::Reach,
            Status::Trouble { .. } if !self.hears => Page::Failed,
            Status::Done { .. } if !self.hears => Page::Done,
            _ if self.mic || self.hears => Page::Listening,
            _ => Page::Mute,
        }
    }

    fn going(&self) -> Going {
        let busy = self.is_busy() || self.status == Status::YourTurn;
        Going { awake: self.awake || self.asks || self.typing, busy, typing: self.typing }
    }

    /// Where it belongs. The app asks this to find out which screen it is on. `was` is where it
    /// sits now.
    pub fn seat(&self, was: &Seat) -> Seat {
        seat(&self.going(), &self.desk, was)
    }

    fn mood(&self) -> Mood {
        match self.status {
            _ if self.asks => Mood::Asking,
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
    /// How far the glass has come out from behind the petals.
    out: Spring,
    /// The sheet with the text box.
    panel_h: Spring,
    /// How much of the word is there. The old one leaves at once, so there are never two.
    ink: Spring,
    page: Page,
    /// For how long this page is shown already.
    age: f32,
    /// How far the buttons are below the place they think they are at. Whole pixels.
    down: f32,
    seat: Seat,
    /// The window it sits on.
    on: isize,
    /// The mouse went down on the stop button.
    stopping: bool,
    /// The mouse is on it, and its button is down.
    over: bool,
    held: bool,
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
            out: Spring::new(0.0, 0.38, 0.74),
            panel_h: Spring::new(0.0, 0.38, 0.84),
            ink: Spring::new(1.0, 0.16, 1.0),
            page: Page::Asleep,
            age: 9.0,
            down: ANCHOR.1 - NEAR_TOP,
            seat: Seat::default(),
            on: 0,
            stopping: false,
            over: false,
            held: false,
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
            Event::Move { .. } => self.over = true,
            Event::Leave => self.over = false,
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

    /// The page to show. Work that changes faster than anybody can read is shown a little later.
    fn steady(&mut self, now: Page, dt: f32) -> Page {
        self.age += dt;
        if now == self.page {
            return now;
        }
        if self.age < CALM && now.is_quick() && self.page.is_quick() {
            return self.page;
        }
        self.age = 0.0;
        self.ink.snap(if self.ui.still { 1.0 } else { 0.0 });
        self.ink.to = 1.0;
        now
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
        let wanted = f.page(self.over);
        let page = self.steady(wanted, dt);
        self.page = page;

        let k = c.scale;
        let panel = f.typing.then(|| self.ui.lay(sheet(f), None, None));
        let on = f.desk.window.map_or(0, |w| w.id);
        let mut moving = self.settle(f.seat(&self.seat), on, page != Page::Asleep, panel.as_ref(), dt) || page != wanted;
        moving |= self.ink.step(dt);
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
        let word = (page != Page::Asleep).then(|| self.ui.lay(line_of(page, f, self.ink.x.clamp(0.0, 1.0)), None, None));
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
            self.paint_glass(glass, c);
            c.restore();
        }
        // The petals lie over the neck, and the words over both.
        self.orb.paint(c, ANCHOR.0, ANCHOR.1);
        if out > 0.02 {
            c.save();
            c.fade((out * 1.6).min(1.0));
            self.paint_content(word.as_ref(), panel.as_ref(), glass, below, c);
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

    fn settle(&mut self, now: Seat, on: isize, open: bool, panel: Option<&Laid<Tap>>, dt: f32) -> bool {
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
        self.out.to = open as u8 as f32;
        self.panel_h.to = panel.map_or(0.0, |p| p.h);
        let still = self.ui.still;
        let mut moving = false;
        for s in [&mut self.x, &mut self.y, &mut self.r, &mut self.out, &mut self.panel_h] {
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
        // It comes out from behind the petals. Its size never goes beyond the one it always has.
        let out = self.out.x.clamp(0.0, 1.0);
        let wide = TALL + (WIDE - TALL) * out;
        let top = ANCHOR.1 + self.r.x * TUCK - (1.0 - out) * (self.r.x + 4.0);
        let glass = Rect::new(ANCHOR.0 - wide * 0.5, top, wide, TALL);
        let tall = self.panel_h.x.max(0.0);
        let below = Rect::new(ANCHOR.0 - FIELD_WIDE * 0.5, glass.bottom() + PANEL_GAP, FIELD_WIDE, tall);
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

    /// One plain sheet, with a small neck that holds the petals.
    fn paint_glass(&self, glass: Rect, c: &mut Canvas) {
        c.glass(&Glass { bead: (ANCHOR.0, ANCHOR.1 + self.r.x * 0.25, self.r.x * 0.62), melt_bead: 13.0, ..Glass::sheet(glass, round_of(glass)) });
    }

    fn paint_content(&mut self, word: Option<&Laid<Tap>>, panel: Option<&Laid<Tap>>, glass: Rect, below: Rect, c: &mut Canvas) {
        if let Some(l) = word {
            c.save();
            c.clip(glass, round_of(glass));
            c.translate(0.0, self.down);
            // The stop button is always at the right end, also while the glass is still too small.
            self.ui.draw(l, glass.right() - l.w, glass.y - self.down, c);
            c.restore();
        }
        if below.h > 2.0 {
            let r = (below.h * 0.5).min(17.0);
            // Always dark: what is typed needs a calm ground.
            c.save();
            c.fade((below.h / 24.0).min(1.0));
            c.glass(&Glass { tint: Color::hex(0x1A1B1D), ..Glass::sheet(below, r) });
            c.restore();
            if let Some(p) = panel {
                c.save();
                c.clip(below, r);
                c.translate(0.0, self.down);
                self.ui.draw(p, below.x, below.y - self.down, c);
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

fn round_of(glass: Rect) -> f32 {
    (glass.h * 0.5).min(14.0)
}

/// The one line of the pill. Always of the same size, whatever it says.
fn line_of(page: Page, f: &Facts, ink: f32) -> View<Tap> {
    // The way to stop keeps its name on every page, so a press counts even when the word changes meanwhile.
    let end = |t: Tap| row([stop_button(t).name("stop"), quit_button(Tap::Quit).name("quit")]).center().gap(5.0).keep_size();
    let whole = |kids: Vec<View<Tap>>, left: f32| row(kids).center().size(WIDE, TALL).pad4(0.0, 5.0, 0.0, left).ink(COAL);
    if page == Page::Reach {
        let mut buttons = vec![
            coal_button(if f.mic { Pic::Mic } else { Pic::MicOff }, if f.mic { "Stop listening" } else { "Listen" }, Tap::Mic),
            coal_button(Pic::Keys, "Type instead", Tap::Type),
        ];
        if !f.alone {
            buttons.push(coal_button(Pic::Window, "Open the window", Tap::Window));
        }
        return whole(vec![row(buttons).gap(1.0).grow().fade(ink), end(Tap::Close)], 6.0);
    }
    let mut word = line(page.word(), TAG).ink(COAL);
    if matches!(page, Page::Thinking | Page::Working) {
        word = word.shimmer();
    }
    whole(vec![row([word]).grow().fade(ink), end(Tap::Stop)], 12.0)
}

/// The text box, and what Glider offers before anything is typed.
fn sheet(f: &Facts) -> View<Tap> {
    let talk = row([icon(Pic::Mic, 13.0)]).size(24.0, 24.0).center().middle().round(12.0).ink(INK2).hover(LIFT).hover_ink(INK);
    let talk = talk.tip(&format!("Talk instead  {}", f.shortcut)).press(Tap::Orb);
    let ask = row([field(ASK, "Tell me what to do", LEAD).submit(Tap::Send).change(Tap::Typed).grow(), talk]).center().h(FIELD_TALL).gap(6.0).pad4(0.0, 6.0, 0.0, 15.0);
    let mut kids = vec![ask];
    if !f.suggestions.is_empty() {
        kids.push(suggestions(f));
    }
    col(kids).name(("sheet", 0)).enter(Enter::Fade).w(FIELD_WIDE).ink(INK)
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
    col(rows).pad4(0.0, S3, S3, S3)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seat::Room;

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
    fn is(status: Status) -> Facts {
        Facts { status, ..awake() }
    }
    fn work(label: &str) -> Status {
        Status::Working { label: label.into() }
    }
    fn done(text: &str) -> Status {
        Status::Done { text: text.into(), seconds: 1.0, cost: 0.0 }
    }
    fn at_window() -> Facts {
        let mut f = is(work("Checking week 51"));
        f.desk.window = Some(Room { area: Rect::new(200.0, 200.0, 700.0, 400.0), ..Room::default() });
        f
    }
    /// All that can be pressed, in the layer.
    fn readable(bar: &Bar) -> Vec<(String, Rect)> {
        bar.ui.readable().into_iter().map(|r| (r.label, Rect { y: r.area.y + bar.down, ..r.area })).collect()
    }
    fn stop_of(bar: &Bar) -> Option<Rect> {
        readable(bar).into_iter().find(|(l, _)| l.starts_with("Stop  Esc")).map(|(_, a)| a)
    }

    /// Everything that can go on, with words that are far too long for the pill.
    fn all() -> Vec<(&'static str, Facts)> {
        let long = "It costs less there, and there is a second sentence.\nAnd a second line. ".repeat(20);
        vec![
            ("Listening", awake()),
            ("Listening", Facts { hears: true, ..is(done(&long)) }),
            ("Mic is off", Facts { mic: false, ..awake() }),
            ("Thinking", is(Status::Thinking)),
            ("Working", is(work(&long))),
            ("Working", at_window()),
            ("Working", Facts { typing: true, ..is(work("Reading")) }),
            ("Your turn", is(Status::YourTurn)),
            ("Your turn", Facts { asks: true, ..awake() }),
            ("Done", is(done(&long))),
            ("Failed", is(Status::Trouble { what: long.clone(), fix: long })),
            ("Typing", Facts { typing: true, ..awake() }),
        ]
    }

    #[test]
    fn the_pill_is_one_line_of_one_size_with_nothing_but_the_status() {
        for (word, f) in all() {
            assert_eq!(f.page(false).word(), word);
            let mut bar = Bar::new();
            for n in 0..80 {
                play(&mut bar, &f, 0.017);
                let glass = bar.shape().0;
                assert!(glass.w <= WIDE && glass.h == TALL, "{word}, frame {n}: {glass:?}");
            }
            let [orb, glass, _] = bar.areas();
            assert_eq!((glass.w, glass.h), (WIDE, TALL), "{word}");
            assert!((glass.center().0 - orb.center().0).abs() < 0.1);
            // The word has all the room it needs, and the line is not higher than the glass.
            let need = bar.ui.lay(line::<Tap>(word, TAG), None, None);
            let stop = stop_of(&bar).unwrap();
            assert!(glass.x + 12.0 + need.w + 4.0 <= stop.x, "{word} is {} wide", need.w);
            let v = bar.ui.lay(line_of(f.page(false), &f, 1.0), None, None);
            assert_eq!((v.w, v.h), (WIDE, TALL));
            assert!(bar.ink.x > 0.99, "{word} is there");
            // The mouse on it changes nothing about its size.
            bar.event(Event::Move { x: glass.center().0, y: glass.center().1 });
            play(&mut bar, &f, 0.5);
            assert_eq!((bar.areas()[1].w, bar.areas()[1].h), (WIDE, TALL), "{word}, with the mouse on it");
            for (label, r) in readable(&bar).into_iter().filter(|(l, _)| l != "Listen" || !f.mic) {
                let glass = bar.areas()[1].union(bar.areas()[0]).union(bar.areas()[2]);
                assert!(r.intersect(glass).w > r.w - 0.5, "{label}: {r:?} in {glass:?}");
            }
        }
    }

    #[test]
    fn asleep_costs_nothing_and_waking_moves() {
        let mut bar = Bar::new();
        assert_eq!(play(&mut bar, &Facts::default(), 2.0), Beat::Still);
        assert_eq!(play(&mut bar, &awake(), 0.2), Beat::Full);
        // Nobody says anything: after a while even the currents stop.
        assert_eq!(play(&mut bar, &awake(), 10.0), Beat::Slow);
        assert_eq!(play(&mut bar, &awake(), 15.0), Beat::Still);
        let asleep = Facts { awake: false, mic: false, ..awake() };
        assert_eq!(play(&mut bar, &asleep, 3.0), Beat::Still);
        assert_eq!((bar.style(), bar.at(), bar.areas()[1]), (Style::Rest, (600.0, 1.0), Rect::default()));
    }

    /// Whatever the pill shows, there is a way to stop and another way to get rid of it.
    #[test]
    fn it_can_be_stopped_and_closed_from_every_pill() {
        for (word, f) in all() {
            for (label, want) in [("Stop  Esc", &[Tap::Stop, Tap::Close][..]), ("Close Glider", &[Tap::Quit][..])] {
                let mut bar = Bar::new();
                play(&mut bar, &f, 2.0);
                let glass = bar.areas()[1];
                let r = readable(&bar).into_iter().find(|(l, _)| l.starts_with(label)).unwrap_or_else(|| panic!("{word}: no {label}")).1;
                assert!(r.right() <= glass.right() - 2.0 && r.y >= glass.y && r.bottom() <= glass.bottom(), "{word}: {r:?} in {glass:?}");
                let (x, y) = r.center();
                bar.event(Event::Down { x, y, clicks: 1, shift: false });
                let got = bar.event(Event::Up { x, y }).messages;
                assert!(got.len() == 1 && want.contains(&got[0]), "{word}: {got:?}");
            }
        }
    }

    #[test]
    fn stop_counts_when_the_glass_flies_away_under_the_finger() {
        for (from, to) in [(awake(), at_window()), (at_window(), awake()), (at_window(), is(Status::Thinking))] {
            for frames in [1, 4, 9, 20] {
                let mut bar = Bar::new();
                play(&mut bar, &from, 2.0);
                let (x, y) = stop_of(&bar).unwrap().center();
                let on_screen = (x + bar.at().0 - ANCHOR.0, y + bar.at().1 - ANCHOR.1);
                bar.event(Event::Down { x, y, clicks: 1, shift: false });
                play(&mut bar, &to, frames as f32 * 0.0171);
                let (x, y) = (on_screen.0 - bar.at().0 + ANCHOR.0, on_screen.1 - bar.at().1 + ANCHOR.1);
                let got = bar.event(Event::Up { x, y }).messages;
                assert!(matches!(got[..], [Tap::Stop | Tap::Close]), "{frames} frames: {got:?}");
            }
        }
    }

    #[test]
    fn it_changes_without_a_jump_even_half_way() {
        let mut bar = Bar::new();
        let mut c = Canvas::new(1.25);
        let mut pages: Vec<Facts> = all().into_iter().map(|(_, f)| f).collect();
        pages.push(Facts { awake: false, mic: false, ..awake() });
        play(&mut bar, &pages[0], 2.0);
        let mut before: Option<(Spot, Rect)> = None;
        // A new wish every fifth of a second, so hardly any change is ever finished.
        for n in 0..60 {
            let f = &pages[(n * 7 + n / 6) % pages.len()];
            for _ in 0..12 {
                c.clear(1.25);
                bar.frame(f, &mut c, 1.0 / 60.0);
                let (glass, _) = bar.shape();
                let now = (bar.at(), glass);
                if let Some((at, was)) = before.replace(now) {
                    assert!((now.0.0 - at.0).hypot(now.0.1 - at.1) < 90.0 && (glass.w - was.w).abs() < 30.0, "it jumped");
                }
                // What is seen catches the mouse, also on the way.
                let seen = bar.areas()[1];
                assert!(seen.w == 0.0 || (seen.x - glass.x).abs() < 0.01, "{seen:?} {glass:?}");
            }
        }
    }

    #[test]
    fn quick_changes_do_not_flicker() {
        let mut bar = Bar::new();
        play(&mut bar, &awake(), 1.0);
        let (mut readable, mut blinks, mut was) = (0, 0, true);
        for n in 0..40 {
            let f = is([Status::Thinking, work("Opening Mail"), Status::Listening, work("Reading")][n % 4].clone());
            for _ in 0..6 {
                play(&mut bar, &f, 0.017);
                let there = bar.ink.x > 0.6;
                readable += there as u32;
                blinks += (was && !there) as u32;
                was = there;
            }
        }
        // Four seconds of nonsense. The word must still be there most of the time.
        assert!(readable > 120 && blinks <= 16, "readable {readable} of 240, {blinks} blinks");
        play(&mut bar, &is(work("Reading")), 1.0);
        assert!(bar.ink.x > 0.99 && bar.page == Page::Working, "it ends with what is true");
    }

    #[test]
    fn the_same_place_in_the_numbers_of_another_screen() {
        let mut bar = Bar::new();
        play(&mut bar, &at_window(), 3.0);
        let at = bar.at();
        bar.carry(1.25 / 2.0, (-300.0, 10.0));
        assert_eq!(bar.at(), (at.0 * 0.625 - 300.0, at.1 * 0.625 + 10.0));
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
    fn the_text_box_is_a_sheet_of_its_own_and_work_can_be_stopped_meanwhile() {
        for mut f in [at_window(), awake()] {
            let mut bar = Bar::new();
            play(&mut bar, &f, 2.0);
            let was = bar.style();
            f.typing = true;
            bar.ui.focus(ASK);
            play(&mut bar, &f, 2.0);
            assert_eq!((bar.style(), bar.at()), (Style::Talk, (600.0, 33.0)));
            let [_, glass, below] = bar.areas();
            assert!(below.h >= FIELD_TALL && below.y > glass.bottom() + 4.0 && glass.w == WIDE, "{glass:?} {below:?}");
            bar.event(Event::Type("hello".into()));
            assert_eq!(bar.ui.edit(ASK).text(), "hello");
            assert!(stop_of(&bar).is_some());
            f.typing = false;
            play(&mut bar, &f, 2.0);
            assert_eq!((bar.style(), bar.areas()[2]), (was, Rect::default()), "and it goes back to where it was");
        }
    }

    #[test]
    fn with_less_motion_everything_is_there_at_once() {
        let mut bar = Bar::new();
        bar.ui.still = true;
        for (n, (word, f)) in all().into_iter().enumerate() {
            // Long enough after the last change that nothing is held back.
            play(&mut bar, &f, if n == 0 { 0.017 } else { 0.6 });
            assert_eq!((bar.page.word(), bar.at(), bar.ink.x, bar.areas()[1].w), (word, (bar.x.to, bar.y.to), 1.0, WIDE));
        }
    }

    #[test]
    fn sleep_and_wake_in_quick_turns() {
        let mut bar = Bar::new();
        let (up, down) = (awake(), Facts { awake: false, mic: false, ..awake() });
        let mut before: Option<(f32, f32)> = None;
        for n in 0..50 {
            for _ in 0..3 {
                play(&mut bar, if n % 2 == 0 { &up } else { &down }, 0.017);
                let now = (bar.y.x, bar.shape().0.w);
                if let Some((y, w)) = before.replace(now) {
                    assert!((now.0 - y).abs() < 12.0 && (now.1 - w).abs() < 20.0, "a jump");
                }
            }
        }
        play(&mut bar, &down, 3.0);
        assert_eq!((bar.at(), bar.areas()[1]), ((600.0, 1.0), Rect::default()));
    }
}
