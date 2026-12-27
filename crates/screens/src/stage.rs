//! What Glider puts on the screen itself: its pointer, lines around and under things, arrows, numbered steps, and all
//! its words. Words about a thing stand beside it and go wherever it goes; other words stand where the screen is free.
//! Nothing here catches the mouse but the small X that takes a thing away.

use std::collections::HashMap;

use glider_core::face::Show;
use glider_ui::spring::ease_out;
use glider_ui::theme::*;
use glider_ui::view::*;
use glider_ui::{Canvas, Color, Event, Glass, Gpu, Laid, Pic, Rect, Spring, Type, Ui};

use crate::art::{Art, Tool, Work};
use crate::fly::{Glider, Landing, News};
use crate::ink::{self, Pen, Stroke};
use crate::orb::Beat;
use crate::paint::Painting;
use crate::prose;
use crate::room::{BAD, Ground, Room};

type Spot = (f32, f32);

/// Words beside a thing. Large enough to read while leaning back.
const TALK: Type = Type { size: 13.0, line: 18.0, weight: 530, track: -0.006, mono: false, even: false };
const WIDEST: f32 = 280.0;
/// What the user says, as far as it was heard.
const HEARD: Type = Type { size: 11.5, line: 15.5, weight: 500, track: 0.0, mono: false, even: false };
const CAPTION: f32 = 420.0;
const LINE: f32 = 2.0;
/// How far a note keeps away from what it talks about: beside its ring, and at the other end of its arrow.
const APART: f32 = 14.0;
const ARROW: f32 = 40.0;
/// Between the columns of a long answer, and around it.
const GUTTER: f32 = 22.0;
/// Longer words than this do not write themselves: nobody wants to wait for them.
const WRITTEN: usize = 170;
/// So long a new card waits for the picture of the screen that tells where there is room.
const PATIENCE: f32 = 0.30;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tap {
    Remove(u32),
    /// Nothing in an answer can be pressed: clicks go through it.
    Nothing,
}

/// Colours and size the user asked for.
#[derive(Clone, Copy, Debug)]
struct Taste {
    ink: Color,
    bubble: Option<Color>,
    size: f32,
}

/// What kind of words these are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sort {
    /// About a thing on the screen.
    Note,
    /// The answer. There is one, and a new one takes its place.
    Answer,
    /// Something the user has to decide.
    Question,
    /// What the user says.
    Caption,
}

/// How words are laid out: columns, the width of one, and the size of the letters.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shape {
    columns: usize,
    wide: f32,
    size: f32,
}

struct Bubble {
    text: String,
    sort: Sort,
    shape: Shape,
    /// x, y, w, h.
    at: [Spring; 4],
    /// Where it grows out of.
    root: Rect,
    grown: Spring,
    placed: bool,
    /// The words are others now, so it needs another size.
    fresh: bool,
}

impl Bubble {
    fn rect(&self) -> Rect {
        Rect::new(self.at[0].to, self.at[1].to, self.at[2].to, self.at[3].to)
    }
}

/// Which line belongs to the thing, so that it can be drawn again when the thing has another size.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Shapes {
    None,
    Around,
    Under,
    Over,
    /// From here to the thing.
    Arrow(Spot),
    /// From the note to the thing.
    Leader,
    /// Under the number of a step. It is not seen.
    Dot,
}

struct Mark {
    id: u32,
    art: Option<Picture>,
    /// What it is about. Empty when it is about nothing on the screen.
    about: Option<Rect>,
    line: Shapes,
    strokes: Vec<Stroke>,
    pen: Pen,
    see_through: bool,
    drawn: f32,
    /// The glider was called away, so the ink finishes by itself.
    alone: bool,
    /// Seconds since it was taken away.
    gone: Option<f32>,
    /// What it is about cannot be seen now.
    hidden: bool,
    seen: Spring,
    /// How far the picture is behind the place where it belongs. So it glides and never jumps.
    slide: [Spring; 2],
    /// A whole painting: a newer one at the same place replaces it.
    covers_all: bool,
    /// The rest of the screen is dimmed around it.
    light: bool,
    number: Option<u8>,
    pop: Spring,
    bubble: Option<Bubble>,
    /// The bubble waits until the line is nearly finished.
    after_line: bool,
    near: Spring,
}

/// A mark on its way to another screen.
pub struct Moving(Mark);

/// A drawing on the screen, or one that is being made.
struct Picture {
    art: Box<dyn Work>,
    at: Rect,
}

impl Mark {
    /// The whole thing, for hovering and for keeping others away.
    fn covers(&self) -> Rect {
        let mut all: Option<Rect> = None;
        let mut add = |r: Rect| all = Some(all.map_or(r, |a| a.union(r)));
        if let Some(b) = self.bubble.as_ref().filter(|b| b.placed) {
            add(b.rect());
        }
        if let Some(p) = &self.art {
            add(p.at);
        }
        for p in self.strokes.iter().flat_map(|s| &s.pts) {
            add(Rect::new(p[0] - 2.0, p[1] - 2.0, 4.0, 4.0));
        }
        if let (Some(_), Some(a)) = (self.number, self.about) {
            add(badge(a));
        }
        all.or(self.about).unwrap_or_default()
    }
    fn is_open(&self) -> bool {
        self.gone.is_none() && (!self.after_line || self.drawn > 0.62)
    }
    fn is_here(&self) -> bool {
        self.gone.is_none() && !self.hidden
    }
    /// Its line, its number and its words, one by one: a note may lie between an arrow and its end.
    fn parts(&self) -> impl Iterator<Item = Rect> + '_ {
        let words = self.bubble.as_ref().filter(|b| b.placed).map(Bubble::rect);
        let art = self.art.as_ref().map(|p| p.at);
        let badge = self.about.filter(|_| self.number.is_some()).map(badge);
        words.into_iter().chain(art).chain(self.about).chain(badge)
    }
    fn shift(&mut self, dx: f32, dy: f32) {
        for p in self.strokes.iter_mut().flat_map(|s| &mut s.pts) {
            (p[0], p[1]) = (p[0] + dx, p[1] + dy);
        }
        if let Shapes::Arrow(from) = &mut self.line {
            *from = (from.0 + dx, from.1 + dy);
        }
        if let Some(b) = &mut self.bubble {
            (b.root.x, b.root.y) = (b.root.x + dx, b.root.y + dy);
            for (s, by) in b.at.iter_mut().zip([dx, dy]) {
                (s.x, s.to) = (s.x + by, s.to + by);
            }
        }
    }
}

/// Where the round number of a step sits: beside a line of words or a button, so that it
/// covers no letter, and on the corner of anything bigger.
fn badge(a: Rect) -> Rect {
    const SIZE: f32 = 25.0;
    const GAP: f32 = 5.0;
    if a.h <= 44.0 && a.x >= SIZE + GAP {
        Rect::new(a.x - SIZE - GAP, a.y + (a.h - SIZE) / 2.0, SIZE, SIZE)
    } else {
        Rect::new(a.x - 15.0, a.y - 13.0, SIZE, SIZE)
    }
}

pub struct Stage {
    pub ui: Ui<Tap>,
    pub glider: Glider,
    marks: Vec<Mark>,
    /// The first colours of a picture that is still being thought up.
    wash: Option<u32>,
    size: Spot,
    nest: Spot,
    taste: Taste,
    light: [Spring; 4],
    dim: Spring,
    mouse: Option<Spot>,
    count: u32,
    /// Places that must stay free: the orb and its glass.
    keep_free: Vec<Rect>,
    /// The part of the screen without the taskbar.
    work: Rect,
    /// What there is to see on the screen, and the controls in it.
    ground: Option<Ground>,
    controls: Vec<Rect>,
    /// Where the user looks, about: the middle of the window in front.
    gaze: Spot,
    /// Seconds that a new card still waits for the ground.
    waits: f32,
    /// Screen pixels per unit, known after the first frame.
    pub scale: f32,
    /// Drawings that are gone and may leave the graphics card.
    wiped: Vec<u32>,
    /// The thin line round the window it works in: x, y, w, h, and how visible it is.
    rim: [Spring; 4],
    rim_shown: Spring,
}

impl Stage {
    /// Size of the screen in units.
    pub fn new(w: f32, h: f32) -> Stage {
        Stage {
            ui: Ui::new(),
            glider: Glider::default(),
            marks: Vec::new(),
            wash: None,
            size: (w, h),
            nest: (w * 0.5, 34.0),
            taste: Taste { ink: OWN, bubble: None, size: 1.0 },
            light: [Spring::new(0.0, 0.42, 0.9); 4],
            dim: Spring::new(0.0, 0.34, 1.0),
            mouse: None,
            count: 0,
            keep_free: Vec::new(),
            work: Rect::new(0.0, 0.0, w, h),
            ground: None,
            controls: Vec::new(),
            gaze: (w * 0.5, h * 0.5),
            waits: 0.0,
            scale: 1.25,
            wiped: Vec::new(),
            rim: [Spring::new(0.0, 0.10, 1.0); 4],
            rim_shown: Spring::new(0.0, 0.26, 1.0),
        }
    }

    /// Several screens share one graphics card, so their drawings need different numbers.
    pub fn numbered_from(mut self, n: u32) -> Stage {
        self.count = n;
        self
    }

    pub fn is_empty(&self) -> bool {
        self.marks.is_empty()
    }

    /// Where the orb is, so the glider can come out of it and go back in.
    pub fn orb_at(&mut self, nest: Spot, areas: &[Rect]) {
        self.nest = nest;
        self.keep_free = areas.to_vec();
        self.glider.follow_home(nest);
    }

    /// The part of the screen that may be used.
    pub fn works_in(mut self, work: Rect) -> Stage {
        self.work = work;
        self
    }

    /// What there is to see on this screen now. Words that lie in the way go to a better place.
    pub fn ground(&mut self, g: Ground) {
        self.ground = Some(g);
        self.waits = 0.0;
        self.make_way();
    }
    /// A picture of the screen is on its way.
    pub fn expects_ground(&mut self) {
        self.waits = PATIENCE;
    }
    pub fn controls(&mut self, all: Vec<Rect>) {
        self.controls = all;
    }
    pub fn looks_at(&mut self, at: Spot) {
        self.gaze = at;
    }

    /// Something that has to stay with its thing: number and place, in units.
    pub fn tied(&self) -> impl Iterator<Item = (u32, Rect)> + '_ {
        self.marks.iter().filter(|m| m.gone.is_none()).filter_map(|m| Some((m.id, m.about?)))
    }
    /// Its thing is out of sight, so it waits.
    pub fn is_hidden(&self, id: u32) -> bool {
        self.marks.iter().any(|m| m.id == id && m.hidden)
    }
    pub fn has(&self, id: u32) -> bool {
        self.marks.iter().any(|m| m.id == id && m.gone.is_none())
    }
    /// There are words or marks, and not only a drawing.
    pub fn has_notes(&self) -> bool {
        self.marks.iter().any(|m| m.gone.is_none() && m.art.is_none())
    }
    /// The mouse is on this one.
    pub fn is_near(&self, id: u32) -> bool {
        self.marks.iter().any(|m| m.id == id && m.near.to > 0.9)
    }

    /// A thin line round the window that Glider works in. True if that is news.
    pub fn rim(&mut self, around: Option<Rect>) -> bool {
        let shown = around.is_some() as u8 as f32;
        let mut news = std::mem::replace(&mut self.rim_shown.to, shown) != shown;
        if let Some(a) = around {
            for (s, g) in self.rim.iter_mut().zip([a.x, a.y, a.w, a.h]) {
                news |= s.to != g;
                if self.rim_shown.x < 0.02 {
                    s.snap(g);
                }
                s.to = g;
            }
        }
        news
    }
    pub fn has_rim(&self) -> bool {
        self.rim_shown.to > 0.0 || self.rim_shown.x > 0.004
    }

    fn paint_rim(&mut self, c: &mut Canvas, dt: f32) -> bool {
        let mut moving = false;
        for s in self.rim.iter_mut().chain([&mut self.rim_shown]) {
            if self.ui.still {
                s.snap(s.to);
            } else {
                moving |= s.step(dt);
            }
        }
        let [x, y, w, h] = self.rim.map(|s| s.x);
        let shown = self.rim_shown.x.clamp(0.0, 1.0);
        if shown > 0.004 {
            c.ring(Rect::new(x, y, w, h).grow(1.5), 9.5, 1.6, OWN.a(0.85 * shown));
        }
        moving
    }

    // ------------------------------------------------------------- orders

    /// Sends the glider to a spot. Seconds until it lands.
    pub fn fly(&mut self, to: Spot, press: bool) -> f32 {
        self.glider.leave(self.nest);
        self.glider.go(to, if press { Landing::Press } else { Landing::Rest })
    }

    pub fn home(&mut self) {
        if self.glider.is_out() {
            self.glider.go(self.nest, Landing::Home);
        }
    }

    /// Draws something. `area` is where its target is, in units. The number of what was made.
    pub fn show(&mut self, what: &Show, area: Option<Rect>) -> Option<u32> {
        match (what, area) {
            (Show::Say { text, near: Some(_) }, Some(a)) => Some(self.note(a, text, true)),
            (Show::Say { text, .. }, _) => Some(self.answer(text)),
            (Show::Circle { label, .. }, Some(a)) => Some(self.with_line(a, Shapes::Around, label.as_deref())),
            (Show::Underline { .. }, Some(a)) => Some(self.with_line(a, Shapes::Under, None)),
            (Show::Arrow { label: Some(text), .. }, Some(a)) if !text.trim().is_empty() => Some(self.note(a, text, true)),
            (Show::Arrow { .. }, Some(a)) => Some(self.arrow(a)),
            (Show::Step { n, text, .. }, Some(a)) => Some(self.step_mark(*n, a, text.as_deref())),
            (Show::Spotlight { .. }, Some(a)) => Some(self.spotlight(a)),
            // Its thing is not on the screen. The words are still worth reading.
            (Show::Circle { label: Some(t), .. } | Show::Arrow { label: Some(t), .. } | Show::Step { text: Some(t), .. }, None) => Some(self.answer(t)),
            (Show::Style { bubble, ink, size }, _) => {
                self.restyle(bubble.as_deref(), ink.as_deref(), *size);
                None
            }
            (Show::Unmark, _) => {
                self.unmark();
                None
            }
            (Show::Clear, _) => {
                self.clear();
                None
            }
            _ => None,
        }
    }

    /// A question about one thing on the screen: a ring around it, and the question beside it. The number of both, so
    /// that they go away with the answer and the user's drawings stay.
    pub fn ask(&mut self, what: &str, area: Option<Rect>) -> u32 {
        let Some(area) = area else { return self.card(what, Sort::Question) };
        let mut m = self.mark(Some(area), Shapes::Around, Some((what, Sort::Question)));
        // The words are what he needs. They do not wait for the ring.
        m.after_line = false;
        self.hand_to_glider(&m);
        self.keep(m)
    }

    /// The answer in words, where the screen is free. A new one takes the place of the old one.
    pub fn answer(&mut self, text: &str) -> u32 {
        let old = self.marks.iter_mut().rev().filter(|m| m.gone.is_none());
        let old = old.filter_map(|m| Some((m.id, m.bubble.as_mut()?))).find(|(_, b)| b.sort == Sort::Answer);
        if let Some((id, b)) = old {
            if text.starts_with(b.text.as_str()) {
                if b.text != text {
                    text.clone_into(&mut b.text);
                    b.fresh = true;
                }
                return id;
            }
            self.remove(id);
        }
        self.card(text, Sort::Answer)
    }
    pub fn take_answer(&mut self) {
        let is_it = |m: &&mut Mark| m.bubble.as_ref().is_some_and(|b| b.sort == Sort::Answer);
        for m in self.marks.iter_mut().filter(is_it) {
            m.gone.get_or_insert(0.0);
        }
    }

    /// What the user says, under the orb. Empty = nothing any more.
    pub fn caption(&mut self, text: &str) {
        let text = text.trim();
        let is_it = |m: &&mut Mark| m.gone.is_none() && m.bubble.as_ref().is_some_and(|b| b.sort == Sort::Caption);
        match self.marks.iter_mut().find(is_it) {
            Some(m) if text.is_empty() => m.gone = Some(0.0),
            Some(m) => {
                if let Some(b) = m.bubble.as_mut().filter(|b| b.text != text) {
                    text.clone_into(&mut b.text);
                    b.fresh = true;
                }
            }
            None if text.is_empty() => {}
            None => drop(self.card(text, Sort::Caption)),
        }
    }

    fn card(&mut self, text: &str, sort: Sort) -> u32 {
        let m = self.mark(None, Shapes::None, Some((text, sort)));
        self.keep(m)
    }
    fn keep(&mut self, m: Mark) -> u32 {
        let id = m.id;
        self.marks.push(m);
        id
    }

    // ------------------------------------------------------------- things that move

    /// What a mark is about is somewhere else now. Everything that belongs to it goes along.
    pub fn moved(&mut self, id: u32, to: Rect) {
        let width = self.line_width();
        let Some(m) = self.marks.iter_mut().find(|m| m.id == id && m.gone.is_none()) else { return };
        let Some(from) = m.about.replace(to).filter(|f| *f != to) else { return };
        let (dx, dy) = (to.x - from.x, to.y - from.y);
        m.shift(dx, dy);
        for (s, by) in m.slide.iter_mut().zip([dx, dy]) {
            s.x = if m.hidden || m.seen.x < 0.05 { 0.0 } else { s.x - by };
        }
        if (to.w - from.w).abs() > 2.0 || (to.h - from.h).abs() > 2.0 {
            redraw(m, width);
            if let Some(b) = m.bubble.as_mut().filter(|b| b.placed) {
                b.fresh = true;
            }
        }
        if self.glider.is_out() && self.glider.is_free() && (dx.abs() > 2.0 || dy.abs() > 2.0) {
            self.home(); // It showed the place and has nothing more to do there.
        }
        self.keep_clear(id);
    }

    /// What it is about went out of sight, or came back.
    pub fn hide(&mut self, id: u32, yes: bool) {
        let Some(m) = self.marks.iter_mut().find(|m| m.id == id && m.gone.is_none()) else { return };
        if std::mem::replace(&mut m.hidden, yes) && !yes {
            m.slide.iter_mut().for_each(|s| s.snap(0.0));
            self.keep_clear(id);
            // Nobody saw it on the way, so it is simply there.
            if let Some(b) = self.marks.iter_mut().find(|m| m.id == id).and_then(|m| m.bubble.as_mut()) {
                b.at.iter_mut().for_each(|s| s.snap(s.to));
            }
        }
    }

    /// For another screen: what it is about has gone there.
    pub fn take(&mut self, id: u32) -> Option<Moving> {
        let n = self.marks.iter().position(|m| m.id == id && m.gone.is_none() && m.art.is_none())?;
        Some(Moving(self.marks.remove(n)))
    }
    pub fn put(&mut self, Moving(mut m): Moving, about: Rect) {
        if let Some(from) = m.about.replace(about) {
            m.shift(about.x - from.x, about.y - from.y);
        }
        m.slide.iter_mut().for_each(|s| s.snap(0.0));
        redraw(&mut m, self.line_width());
        if let Some(b) = &mut m.bubble {
            b.placed = false;
        }
        self.marks.push(m);
    }

    /// A note that left the screen on the way, or lies on something now, finds a new place.
    fn keep_clear(&mut self, id: u32) {
        let Some(m) = self.marks.iter().find(|m| m.id == id) else { return };
        let (Some(b), Some(about)) = (m.bubble.as_ref().filter(|b| b.placed), m.about) else { return };
        let r = b.rect();
        let inside = r.intersect(self.work);
        let hit = |o: Rect| {
            let o = r.intersect(o);
            o.w > 1.0 && o.h > 1.0
        };
        let others = self.marks.iter().filter(|o| o.id != id && o.is_here()).filter_map(|o| o.bubble.as_ref()).filter(|b| b.placed).map(Bubble::rect);
        let is_bad = inside.w * inside.h < r.w * r.h - 1.0 || hit(about) || self.keep_free.iter().copied().chain(others).any(hit);
        if is_bad {
            self.settle(id, (r.w, r.h));
        }
    }

    /// The screen below looks different. Whatever covers much of it now, and would lie better elsewhere, goes there.
    fn make_way(&mut self) {
        let all: Vec<(u32, Rect)> = self.marks.iter().filter(|m| m.is_here()).filter_map(|m| Some((m.id, m.bubble.as_ref().filter(|b| b.placed && b.sort != Sort::Caption)?.rect()))).collect();
        for (id, r) in all {
            let about = self.marks.iter().find(|m| m.id == id).and_then(|m| m.about);
            let room = self.room(id);
            let now = room.cost(r);
            let other = match about {
                Some(a) => room.beside((r.w, r.h), a, self.apart(id)).cost,
                None => room.best((r.w, r.h), r.center()).cost,
            };
            // Words that jump about are worse than words that cover a little.
            if now > other * 1.5 + 0.02 * r.w * r.h + 60.0 {
                self.settle(id, (r.w, r.h));
            }
        }
    }

    /// A broad see-through pen over words. Not something models ask for by name:
    /// the app uses it when Glider reads a part of a page aloud.
    pub fn highlight(&mut self, area: Rect) {
        let mut m = self.mark(Some(area), Shapes::Over, None);
        m.pen = Pen { ink: self.taste.ink.a(0.22), glow: Color::CLEAR, edge: Color::CLEAR, edge_width: 0.0 };
        m.see_through = true;
        self.hand_to_glider(&m);
        self.marks.push(m);
    }

    pub fn clear(&mut self) {
        for (n, m) in self.marks.iter_mut().filter(|m| m.gone.is_none()).enumerate() {
            m.gone = Some(-(n as f32) * 0.03); // One after the other, quickly.
        }
    }

    /// All words and marks go, because something new is said. A picture is no such thing.
    pub fn unmark(&mut self) {
        // What the user is just saying belongs to him.
        let is_said = |m: &Mark| m.bubble.as_ref().is_some_and(|b| b.sort == Sort::Caption);
        for m in self.marks.iter_mut().filter(|m| m.art.is_none() && !is_said(m)) {
            m.gone.get_or_insert(0.0);
        }
    }

    pub fn remove(&mut self, id: u32) {
        if let Some(m) = self.marks.iter_mut().find(|m| m.id == id) {
            m.gone.get_or_insert(0.0);
        }
    }

    fn line_width(&self) -> f32 {
        LINE * self.taste.size.max(1.0)
    }

    fn mark(&mut self, about: Option<Rect>, line: Shapes, words: Option<(&str, Sort)>) -> Mark {
        self.count += 1;
        let root = about.unwrap_or_else(|| Rect::new(self.nest.0, self.nest.1 + 26.0, 1.0, 1.0));
        let bubble = words.filter(|(t, _)| !t.trim().is_empty()).map(|(t, sort)| Bubble {
            text: t.trim().to_owned(),
            sort,
            shape: Shape { columns: 1, wide: if sort == Sort::Caption { CAPTION } else { WIDEST }, size: self.taste.size },
            at: [
                Spring::new(root.center().0, 0.36, 0.78),
                Spring::new(root.center().1, 0.36, 0.78),
                Spring::new(12.0, 0.34, 0.86),
                Spring::new(12.0, 0.34, 0.86),
            ],
            root,
            grown: Spring::new(0.0, 0.30, 0.9),
            placed: false,
            fresh: false,
        });
        let mut m = Mark {
            id: self.count,
            art: None,
            about,
            line,
            strokes: Vec::new(),
            pen: Pen::of(self.taste.ink),
            see_through: false,
            drawn: 0.0,
            alone: false,
            gone: None,
            hidden: false,
            seen: Spring::new(1.0, 0.16, 1.0),
            slide: [Spring::new(0.0, 0.055, 1.0); 2],
            covers_all: false,
            light: false,
            number: None,
            pop: Spring::new(0.0, 0.28, 0.58),
            bubble,
            after_line: false,
            near: Spring::new(0.0, 0.18, 1.0),
        };
        redraw(&mut m, self.line_width());
        m.after_line = !m.strokes.is_empty();
        m
    }

    fn hand_to_glider(&mut self, m: &Mark) {
        self.glider.leave(self.nest);
        self.glider.draw(m.strokes.clone(), m.id);
        if let Some(a) = m.about {
            // Then it steps aside, so it covers neither the thing nor the words.
            let room = 24.0;
            let x = (a.right() + room).min(self.size.0 - 30.0);
            let y = (a.bottom() + room * 0.6).min(self.size.1 - 30.0);
            self.glider.then_rest_at((x, y));
        }
    }

    fn with_line(&mut self, a: Rect, line: Shapes, text: Option<&str>) -> u32 {
        let m = self.mark(Some(a), line, text.map(|t| (t, Sort::Note)));
        self.hand_to_glider(&m);
        self.keep(m)
    }

    /// Words about a thing, with an arrow from the words to it.
    fn note(&mut self, a: Rect, text: &str, leads: bool) -> u32 {
        let mut m = self.mark(Some(a), if leads { Shapes::Leader } else { Shapes::None }, Some((text, Sort::Note)));
        m.alone = true;
        self.glider.leave(self.nest);
        self.glider.then_go((a.x + a.w * 0.5, a.bottom() - a.h.min(16.0) * 0.2));
        self.keep(m)
    }

    fn step_mark(&mut self, n: u8, a: Rect, text: Option<&str>) -> u32 {
        let mut m = self.mark(Some(a), Shapes::Dot, text.map(|t| (t, Sort::Note)));
        m.number = Some(n);
        self.glider.leave(self.nest);
        self.glider.draw(m.strokes.clone(), m.id);
        self.glider.then_rest_at((a.x + a.w * 0.6, a.bottom() + 6.0));
        self.keep(m)
    }

    fn arrow(&mut self, a: Rect) -> u32 {
        // It starts at a free place next to the thing.
        let from = self.room(0).beside((10.0, 10.0), a, 62.0).at.center();
        let m = self.mark(Some(a), Shapes::Arrow(from), None);
        self.glider.leave(self.nest);
        self.glider.draw(m.strokes.clone(), m.id);
        self.keep(m)
    }

    /// Draws a picture, given as SVG, into a place on the screen: anything from one
    /// word to a whole painting. Returns its number, to change or remove it later.
    pub fn draw(&mut self, svg: &str, at: Rect, tool: Tool, seconds: Option<f32>) -> anyhow::Result<u32> {
        let k = self.scale;
        // A drawing is written piece by piece. All of them go into one picture, drawn in one go by one hand.
        let is_here = |o: &Rect| (o.x - at.x).abs() + (o.y - at.y).abs() + (o.w - at.w).abs() + (o.h - at.h).abs() < 1.0;
        let last = self.marks.iter_mut().rev().find(|m| m.gone.is_none() && m.art.is_some());
        if let Some(m) = last.filter(|_| seconds.is_none())
            && let Some(p) = m.art.as_mut().filter(|p| is_here(&p.at))
        {
            let was_done = p.art.finished();
            if let Some(added) = p.art.add(svg, tool, &mut self.ui.fonts) {
                added?;
                let (x, y) = p.art.tip();
                let id = m.id;
                if was_done {
                    self.glider.leave(self.nest);
                    self.glider.then_go((at.x + x / k, at.y + y / k));
                }
                return Ok(id);
            }
        }
        let mut art = Art::new(svg, (at.w * k).round() as u32, (at.h * k).round() as u32, tool, &mut self.ui.fonts)?;
        art.pace(seconds);
        Ok(self.begin(Box::new(art), at))
    }

    /// Paints what it sees in a picture, from broad strokes down to the last hair.
    /// `px` is RGBA in the size it should be painted at.
    pub fn paint(&mut self, px: &[u8], w: u32, h: u32, at: Rect) -> anyhow::Result<u32> {
        let id = self.begin(Box::new(Painting::new(px, w, h)?), at);
        self.marks.iter_mut().filter(|m| m.id == id).for_each(|m| m.covers_all = true);
        Ok(id)
    }

    /// Lays the first colours while the picture is still being thought up. `paint` then goes over them.
    pub fn dream(&mut self, wish: &str, at: Rect) {
        self.dream_over();
        if let Some(w) = crate::wash::Wash::new(wish, (at.w * self.scale) as u32, (at.h * self.scale) as u32) {
            self.wash = Some(self.begin(Box::new(w), at));
        }
    }

    /// There will be no picture.
    pub fn dream_over(&mut self) {
        if let Some(id) = self.wash.take() {
            self.end_wash(id);
            self.remove(id);
        }
    }

    fn end_wash(&mut self, id: u32) {
        if let Some(p) = self.marks.iter_mut().find(|m| m.id == id).and_then(|m| m.art.as_mut()) {
            p.art.finish();
        }
    }

    fn begin(&mut self, art: Box<dyn Work>, at: Rect) -> u32 {
        // The hand is free for the picture now. The first colours stay below it until they are covered.
        if let Some(id) = self.wash {
            self.end_wash(id);
        }
        let k = art.pixels().width() as f32 / at.w;
        let (x, y) = art.tip();
        let mut m = self.mark(None, Shapes::None, None);
        m.art = Some(Picture { art, at });
        self.glider.leave(self.nest);
        self.glider.then_go((at.x + x / k, at.y + y / k));
        self.marks.push(m);
        self.count
    }

    /// Something is still being drawn or painted.
    pub fn is_drawing(&self) -> bool {
        self.marks.iter().any(|m| m.gone.is_none() && m.art.as_ref().is_some_and(|p| !p.art.finished()))
    }

    /// How long the newest drawing takes, from start to end.
    pub fn takes(&self) -> f32 {
        self.marks.iter().rev().find_map(|m| m.art.as_ref()).map_or(0.0, |p| p.art.seconds())
    }

    /// The graphics card started over and needs every drawing again.
    pub fn again(&mut self) {
        self.marks.iter_mut().filter_map(|m| m.art.as_mut()).for_each(|p| p.art.again());
    }

    /// "Go faster", "slow down": for everything that is being drawn.
    pub fn hurry(&mut self, times: f32) {
        self.marks.iter_mut().filter_map(|m| m.art.as_mut()).filter(|p| !p.art.finished()).for_each(|p| p.art.hurry(times));
    }

    /// Takes away the newest thing: "get rid of that".
    pub fn undo(&mut self) {
        self.dream_over();
        if let Some(id) = self.marks.iter().rev().find(|m| m.gone.is_none()).map(|m| m.id) {
            self.remove(id);
        }
    }

    /// Sends new pixels of drawings to the graphics card. Call before painting.
    pub fn upload(&mut self, gpu: &mut Gpu) -> anyhow::Result<()> {
        for id in self.wiped.drain(..) {
            gpu.drop_art(id);
        }
        for m in &mut self.marks {
            if let Some(p) = &mut m.art
                && let Some(part) = p.art.take_change()
            {
                let px = p.art.pixels();
                gpu.put_art(m.id, px.width(), px.height(), px.data(), part)?;
            }
        }
        Ok(())
    }

    /// Lets the pointer draw on with the first picture that is not finished.
    fn go_on_drawing(&mut self, dt: f32) -> bool {
        let Some(m) = self.marks.iter_mut().find(|m| m.gone.is_none() && m.art.as_ref().is_some_and(|p| !p.art.finished())) else {
            return false;
        };
        let Some(p) = &mut m.art else { return false };
        if !self.glider.is_free() {
            return true;
        }
        let k = p.art.pixels().width() as f32 / p.at.w;
        p.art.step(dt);
        let (x, y) = p.art.tip();
        self.glider.hold((p.at.x + x / k, p.at.y + y / k));
        if p.art.finished() {
            // Steps aside to look at it.
            let x = (p.at.right() + 18.0).min(self.size.0 - 30.0);
            self.glider.then_go((x, (p.at.y + p.at.h * 0.72).min(self.size.1 - 30.0)));
            // A better version of a painting takes the place of the one before it. Strokes of a drawing never do that:
            // they come one by one at the same place, and all of them belong together.
            let (me, at) = (m.id, p.at);
            let is_here = |o: &Rect| (o.x - at.x).abs() + (o.y - at.y).abs() + (o.w - at.w).abs() + (o.h - at.h).abs() < 4.0;
            let covers = m.covers_all;
            let old: Vec<u32> = self
                .marks
                .iter()
                .filter(|m| covers && m.covers_all && m.id != me && m.gone.is_none() && m.art.as_ref().is_some_and(|p| is_here(&p.at)))
                .map(|m| m.id)
                .collect();
            old.into_iter().chain(self.wash.take()).for_each(|id| self.remove(id));
        }
        true
    }

    fn spotlight(&mut self, a: Rect) -> u32 {
        for m in self.marks.iter_mut().filter(|m| m.light) {
            m.gone.get_or_insert(0.0);
        }
        let mut m = self.mark(Some(a), Shapes::None, None);
        m.light = true;
        self.keep(m)
    }

    /// The light follows its thing, and goes out while that is not to be seen.
    fn turn_light(&mut self) {
        let lit = self.marks.iter().rev().find(|m| m.light && m.is_here()).and_then(|m| m.about);
        let was = std::mem::replace(&mut self.dim.to, if lit.is_some() { 0.52 } else { 0.0 });
        let Some(a) = lit.map(|a| a.grow(8.0)) else { return };
        let is_new = was == 0.0 && self.dim.x < 0.02;
        for (s, g) in self.light.iter_mut().zip([a.x, a.y, a.w, a.h]) {
            // Following is quick, going to another thing is slow.
            if s.to != g {
                s.response = if (s.x - g).abs() < 90.0 { 0.06 } else { 0.42 };
            }
            s.to = g;
        }
        if is_new {
            // Closes in from a little further away.
            for (s, (g, by)) in self.light.iter_mut().zip([(a.x, -60.0), (a.y, -60.0), (a.w, 120.0), (a.h, 120.0)]) {
                s.snap(g);
                (s.x, s.response) = (g + by, 0.42);
            }
        }
    }

    fn restyle(&mut self, bubble: Option<&str>, ink: Option<&str>, size: Option<f32>) {
        if let Some(c) = bubble {
            self.taste.bubble = colour(c);
        }
        if let Some(c) = ink.and_then(colour) {
            self.taste.ink = c;
            for m in self.marks.iter_mut().filter(|m| !m.see_through) {
                m.pen = Pen::of(c);
            }
        }
        if let Some(s) = size {
            self.taste.size = s.clamp(0.7, 2.5);
        }
    }

    // ------------------------------------------------------------- the mouse

    /// Where the user's own mouse is, so the small X can show up.
    pub fn point(&mut self, at: Option<Spot>) -> bool {
        self.mouse = at;
        match at {
            Some((x, y)) => self.ui.event(Event::Move { x, y }),
            None => self.ui.event(Event::Leave),
        };
        self.marks.iter().any(|m| m.near.to > 0.0)
    }

    /// The only spots here that ever catch the mouse: the X of what it is over.
    pub fn areas(&self) -> Vec<Rect> {
        self.marks.iter().filter(|m| m.near.to > 0.5 && m.is_here()).map(|m| cross(m.covers())).collect()
    }

    /// Everything made of glass that is on the screen now, for the copy of the desktop behind it.
    pub fn glass(&self) -> Option<Rect> {
        let all = self.marks.iter().filter(|m| m.seen.x > 0.02).filter_map(|m| m.bubble.as_ref()).filter(|b| b.placed);
        all.map(|b| now(b).union(b.rect())).reduce(Rect::union)
    }

    /// A click on one of those spots.
    pub fn click(&mut self, x: f32, y: f32) {
        if let Some(id) = self.marks.iter().rev().find(|m| m.near.to > 0.5 && cross(m.covers()).grow(3.0).contains(x, y)).map(|m| m.id) {
            self.remove(id);
        }
    }

    // ------------------------------------------------------------- places

    fn talk(&self, id: u32, b: &Bubble, s: Shape) -> View<Tap> {
        let ink = self.taste.bubble.map_or(Color::ON_GLASS, Color::readable_ink);
        let sized = |t: Type| Type { size: t.size * s.size, line: t.line * s.size, ..t };
        if b.sort == Sort::Caption {
            let quiet = if self.taste.bubble.is_some() { ink } else { Color::ON_GLASS.a(0.78) };
            return row([words(b.text.clone(), sized(HEARD)).name(("words", id)).ink(quiet).max_w(s.wide)]).pad2(5.0, 12.0);
        }
        if s.columns == 1 && prose::is_plain(&b.text) {
            let mut v = words(b.text.clone(), sized(TALK)).name(("words", id)).ink(ink).max_w(s.wide);
            if b.text.chars().count() <= WRITTEN {
                v = v.arrive().pen();
            }
            return row([v]).pad2(10.0, 16.0);
        }
        prose::columns(&b.text, s.columns, s.wide, GUTTER, s.size, ink, Tap::Nothing).ink(ink).pad2(13.0, 18.0)
    }

    fn is_short(&self, id: u32) -> bool {
        self.marks.iter().any(|m| m.id == id && m.bubble.as_ref().is_some_and(|b| b.text.chars().count() < 60 && !b.text.contains('\n')))
    }

    /// How far the words are from their thing.
    fn apart(&self, id: u32) -> f32 {
        let leads = self.marks.iter().any(|m| m.id == id && m.line == Shapes::Leader);
        if leads { ARROW } else { APART }
    }

    /// The screen as it is for this mark: everything else is in its way.
    fn room(&self, id: u32) -> Room {
        let others = self.marks.iter().filter(|m| m.id != id && m.is_here());
        let mut never: Vec<Rect> = others.flat_map(Mark::parts).chain(self.keep_free.iter().copied()).collect();
        // Room for what the user says next.
        let low = self.under_the_orb();
        never.push(Rect::new(self.nest.0 - 110.0, low - 8.0, 220.0, 34.0));
        Room::new(self.work, self.ground.as_ref(), &self.controls, &never, self.mouse)
    }
    fn under_the_orb(&self) -> f32 {
        self.keep_free.iter().fold(self.nest.1 + 34.0, |y, r| y.max(r.bottom())) + 8.0
    }

    /// Finds the place for the words of a mark, and for an answer also the shape: columns and width.
    fn settle(&mut self, id: u32, size: Spot) {
        let Some(n) = self.marks.iter().position(|m| m.id == id) else { return };
        let Some((sort, was)) = self.marks[n].bubble.as_ref().map(|b| (b.sort, b.placed.then(|| b.rect()))) else { return };
        let about = self.marks[n].about;
        let r = match (sort, about) {
            (Sort::Caption, _) => {
                let r = Rect::new(self.nest.0 - size.0 * 0.5, self.under_the_orb(), size.0, size.1);
                Rect { x: r.x.min(self.work.right() - r.w - 8.0).max(self.work.x + 8.0), ..r }
            }
            (_, Some(a)) => {
                let room = self.room(id);
                let ring = self.marks[n].strokes.iter().filter(|_| self.marks[n].line == Shapes::Around).flat_map(|s| &s.pts);
                let a = ring.fold(a, |a, p| a.union(Rect::new(p[0], p[1], 0.1, 0.1)));
                // Its number belongs to the thing.
                let a = if self.marks[n].number.is_some() { a.union(badge(self.marks[n].about.unwrap_or(a))) } else { a };
                room.beside(size, a, self.apart(id)).at
            }
            (_, None) => self.shape_of(n, was),
        };
        let width = self.line_width();
        let m = &mut self.marks[n];
        if let Some(b) = &mut m.bubble {
            if !b.placed && about.is_none() {
                // It opens where it stands and does not fly across the page.
                b.root = Rect::new(r.x, r.center().1, r.w, 1.0);
                for (s, x) in b.at.iter_mut().zip([r.x + r.w * 0.04, r.y + 14.0, r.w * 0.92, r.h * 0.86]) {
                    s.snap(x);
                }
            }
            b.placed = true;
            for (s, g) in b.at.iter_mut().zip([r.x, r.y, r.w, r.h]) {
                s.to = g;
            }
        }
        if m.line == Shapes::Leader {
            // The arrow is drawn anew from where the words are now.
            redraw(m, width);
            (m.drawn, m.alone) = (0.0, true);
        }
    }

    /// The best shape and place for an answer. All of it has to be seen, whatever its length.
    fn shape_of(&mut self, n: usize, was: Option<Rect>) -> Rect {
        const ALL: &[(usize, f32)] = &[(1, 250.0), (1, 330.0), (1, 410.0), (1, 500.0), (2, 330.0), (2, 420.0), (2, 520.0), (3, 330.0), (3, 420.0), (4, 250.0), (4, 340.0), (5, 270.0)];
        let id = self.marks[n].id;
        let room = self.room(id);
        let near = was.map_or(self.gaze, Rect::center);
        let shapes = if self.is_short(id) { &ALL[1..2] } else { ALL };
        let mut best: Option<(f32, Shape, Rect)> = None;
        for size in [1.0f32, 0.92, 0.84, 0.76, 0.68] {
            for &(columns, wide) in shapes {
                let shape = Shape { columns, wide, size: self.taste.size * size };
                let Some(v) = self.marks[n].bubble.as_ref().map(|b| self.talk(id, b, shape)) else { continue };
                let l = self.ui.lay(v, None, None);
                if l.w > room.work().w || l.h > room.work().h {
                    continue;
                }
                let p = room.best((l.w, l.h), near);
                let tall = (l.h / l.w - 1.3).max(0.0) * 90.0 + (l.h - room.work().h * 0.7).max(0.0) * 1.5;
                let cost = p.cost + tall + columns as f32 * 24.0;
                if best.is_none_or(|b| cost < b.0) {
                    best = Some((cost, shape, p.at));
                }
            }
            // Smaller letters only when it does not fit otherwise.
            if best.is_some_and(|b| b.0 < BAD) {
                break;
            }
        }
        let work = room.work();
        let (_, shape, at) = best.unwrap_or((0.0, Shape { columns: 5, wide: work.w / 5.0 - GUTTER, size: 0.6 }, work));
        if let Some(b) = &mut self.marks[n].bubble {
            b.shape = shape;
        }
        at
    }

    // ------------------------------------------------------------- painting

    pub fn frame(&mut self, c: &mut Canvas, dt: f32) -> Beat {
        self.ui.begin(c.scale, dt);
        self.scale = c.scale;
        let drawing = self.go_on_drawing(dt);
        let (news, mut moving) = self.glider.step(dt);
        moving |= drawing;
        for n in news {
            if let News::Drawing { mark, part } = n
                && let Some(m) = self.marks.iter_mut().find(|m| m.id == mark)
            {
                m.drawn = m.drawn.max(part);
            }
        }
        for id in self.glider.left_undone() {
            if let Some(m) = self.marks.iter_mut().find(|m| m.id == id) {
                m.alone = true;
            }
        }
        self.turn_light();
        moving |= self.move_marks(dt);
        moving |= self.paint_light(c, dt);
        moving |= self.paint_rim(c, dt);
        if self.waits > 0.0 {
            self.waits -= dt;
            moving = true;
        }
        let laid = self.lay_bubbles();
        for m in &self.marks {
            if let Some(p) = &m.art {
                c.save();
                c.fade(1.0 - m.gone.map_or(0.0, |g| ease_out((g / 0.30).clamp(0.0, 1.0))));
                c.art(m.id, p.at);
                c.restore();
            }
        }
        for n in 0..self.marks.len() {
            let m = &self.marks[n];
            if m.seen.x < 0.01 {
                continue;
            }
            c.save();
            c.fade(m.seen.x.clamp(0.0, 1.0));
            c.translate(m.slide[0].x, m.slide[1].x);
            // The arrow comes out from under the words.
            if m.line == Shapes::Leader {
                paint_line(m, c);
            }
            // The words belong to the glass that was painted last, so each note is painted whole.
            if let Some(b) = &m.bubble {
                self.paint_bubble(b, c);
            }
            if let (Some(b), Some(l), true) = (&m.bubble, laid.get(&m.id), m.is_open()) {
                let area = now(b);
                c.save();
                c.clip(area, round_of(b, area));
                c.fade(((b.grown.x - 0.35) * 2.0).clamp(0.0, 1.0));
                self.ui.draw(l, b.at[0].x, b.at[1].x, c);
                c.restore();
            }
            c.restore();
        }
        for n in 0..self.marks.len() {
            let m = &self.marks[n];
            if m.seen.x < 0.01 {
                continue;
            }
            c.save();
            c.fade(m.seen.x.clamp(0.0, 1.0));
            c.translate(m.slide[0].x, m.slide[1].x);
            if m.line != Shapes::Leader {
                paint_line(m, c);
            }
            self.paint_badge(n, c);
            self.paint_cross(n, c);
            c.restore();
        }
        self.glider.paint(c);
        self.ui.end(c);
        if moving || self.ui.moving() { Beat::Full } else { Beat::Still }
    }

    fn move_marks(&mut self, dt: f32) -> bool {
        const LEAVES: f32 = 0.42;
        let mouse = self.mouse;
        let mut moving = false;
        for m in &mut self.marks {
            // An arrow waits for the words it comes from.
            let waits = m.line == Shapes::Leader && m.bubble.as_ref().is_some_and(|b| b.grown.x < 0.6);
            if m.alone && m.drawn < 1.0 && !waits {
                m.drawn = (m.drawn + dt / 0.35).min(1.0);
                moving = true;
            }
            let open = m.is_open();
            m.seen.to = !m.hidden as u8 as f32;
            moving |= m.seen.step(dt);
            for s in &mut m.slide {
                moving |= s.step(dt);
            }
            let over = m.is_here() && mouse.is_some_and(|(x, y)| {
                let all = m.covers();
                all.grow(4.0).contains(x, y) || (m.near.to > 0.5 && cross(all).grow(8.0).contains(x, y))
            });
            // An answer shows its X all the time: it is the one thing that nobody asked to stay.
            let is_card = m.is_here() && m.bubble.as_ref().is_some_and(|b| b.placed && b.sort == Sort::Answer);
            m.near.to = if over { 1.0 } else if is_card { 0.62 } else { 0.0 };
            m.pop.to = (m.number.is_some() && m.drawn > 0.0 && m.gone.is_none()) as u8 as f32;
            moving |= m.near.step(dt) | m.pop.step(dt);
            if let Some(b) = &mut m.bubble {
                b.grown.to = (open && b.placed) as u8 as f32;
                moving |= b.grown.step(dt);
                if m.gone.is_some_and(|g| g >= 0.0) {
                    let (x, y) = b.root.center();
                    for (s, g) in b.at.iter_mut().zip([x - 5.0, y - 5.0, 10.0, 10.0]) {
                        s.to = g;
                    }
                }
                for s in &mut b.at {
                    moving |= s.step(dt);
                }
            }
            if let Some(g) = &mut m.gone {
                *g += dt;
                moving = true;
            }
        }
        let wiped = &mut self.wiped;
        self.marks.retain(|m| {
            let stays = m.gone.is_none_or(|g| g < LEAVES);
            if !stays && m.art.is_some() {
                wiped.push(m.id);
            }
            stays
        });
        moving
    }

    /// Lays out the words, and finds a place for those that have none or another size now.
    fn lay_bubbles(&mut self) -> HashMap<u32, Laid<Tap>> {
        let mut out = HashMap::new();
        for n in 0..self.marks.len() {
            let m = &self.marks[n];
            let Some(b) = m.bubble.as_ref().filter(|_| m.is_open()) else { continue };
            let (id, placed, fresh) = (m.id, b.placed, b.fresh);
            if !placed && self.waits > 0.0 && b.sort != Sort::Caption {
                continue;
            }
            let v = self.talk(id, b, b.shape);
            let mut l = self.ui.lay(v, None, None);
            if !placed || fresh {
                let shape = b.shape;
                self.settle(id, (l.w, l.h));
                let Some(b) = &mut self.marks[n].bubble else { continue };
                b.fresh = false;
                if b.shape != shape {
                    let m = &self.marks[n];
                    let Some(b) = &m.bubble else { continue };
                    let v = self.talk(id, b, b.shape);
                    l = self.ui.lay(v, None, None);
                }
            }
            out.insert(id, l);
        }
        out
    }

    fn paint_bubble(&self, b: &Bubble, c: &mut Canvas) {
        let grown = b.grown.x.clamp(0.0, 1.0);
        if grown < 0.02 || !b.placed {
            return;
        }
        let r = now(b);
        c.save();
        c.fade((grown * 2.0).min(1.0));
        // Light on a light page and dark on a dark one, and the words are the opposite.
        let tint = self.taste.bubble.unwrap_or(Color::CLEAR);
        c.glass(&Glass { tint, ..Glass::sheet(r, round_of(b, r)) });
        c.restore();
    }

    fn paint_light(&mut self, c: &mut Canvas, dt: f32) -> bool {
        let mut moving = self.dim.step(dt);
        for s in &mut self.light {
            moving |= s.step(dt);
        }
        if self.dim.x > 0.004 {
            let hole = Rect::new(self.light[0].x, self.light[1].x, self.light[2].x, self.light[3].x);
            c.spotlight(Rect::new(0.0, 0.0, self.size.0, self.size.1), hole, 14.0, 9.0, Color::hex(0x04060B).a(self.dim.x));
        }
        moving
    }

    fn paint_badge(&mut self, n: usize, c: &mut Canvas) {
        let m = &self.marks[n];
        let (Some(number), Some(a)) = (m.number, m.about) else { return };
        let grow = m.pop.x.max(0.0);
        if grow < 0.02 {
            return;
        }
        let r = badge(a);
        let (x, y) = r.center();
        let label = line(number.to_string(), Type { size: 11.5, line: 15.0, weight: 650, track: 0.0, mono: false, even: false }).ink(Color::WHITE);
        let ink = m.pen.ink;
        let l = self.ui.lay(label, None, None);
        c.save();
        c.zoom(x, y, grow);
        c.shadow(r, r.w * 0.5, 4.0, Color::BLACK.a(0.30), false);
        c.round(r, r.w * 0.5, ink.mix(Color::BLACK, 0.12));
        self.ui.draw(&l, x - l.w * 0.5, y - l.h * 0.5, c);
        c.restore();
    }

    /// The small X that takes one thing away.
    fn paint_cross(&mut self, n: usize, c: &mut Canvas) {
        let m = &self.marks[n];
        let show = m.near.x.clamp(0.0, 1.0);
        if show < 0.02 {
            return;
        }
        let r = cross(m.covers());
        let (x, y) = r.center();
        let lit = self.mouse.is_some_and(|(mx, my)| r.grow(3.0).contains(mx, my));
        c.save();
        c.fade(show);
        c.zoom(x, y, 0.7 + 0.3 * show);
        c.shadow(r, r.w * 0.5, 5.0, Color::BLACK.a(0.35), false);
        c.round(r, r.w * 0.5, if lit { Color::hex(0x3A3D43) } else { Color::hex(0x1B1D20) });
        c.ring(r, r.w * 0.5, 0.8, Color::WHITE.a(0.22));
        c.icon(Pic::Close.get(), x - 6.0, y - 6.0, 12.0, 1.25, INK, 1.0);
        c.restore();
    }
}

fn cross(all: Rect) -> Rect {
    Rect::new((all.x - 9.0).max(4.0), (all.y - 9.0).max(4.0), 20.0, 20.0)
}

fn now(b: &Bubble) -> Rect {
    Rect::new(b.at[0].x, b.at[1].x, b.at[2].x.max(4.0), b.at[3].x.max(4.0))
}

fn round_of(b: &Bubble, r: Rect) -> f32 {
    let most = if b.sort == Sort::Caption { 12.0 } else { 13.0 };
    (r.h * 0.5).min(most)
}

/// The line that belongs to where the thing and the words are now.
fn redraw(m: &mut Mark, width: f32) {
    let Some(a) = m.about else { return };
    m.strokes = match m.line {
        Shapes::None => Vec::new(),
        Shapes::Around => ink::around(a, width),
        Shapes::Under => ink::underline(a, width),
        Shapes::Over => ink::highlight(a),
        Shapes::Arrow(from) => ink::arrow(from, nearest(a.grow(6.0), from), width * 1.08),
        Shapes::Leader => {
            let Some(b) = m.bubble.as_ref().filter(|b| b.placed) else { return };
            let words = b.rect();
            let end = nearest(a.grow(5.0), nearest(words, a.center()));
            let start = nearest(words.grow(-6.0), end);
            if (start.0 - end.0).hypot(start.1 - end.1) < 16.0 { Vec::new() } else { ink::arrow(start, end, width) }
        }
        // A dot is enough to bring the glider here; the number pops up under its nose.
        Shapes::Dot => {
            let (x, y) = badge(a).center();
            ink::underline(Rect::new(x - 1.0, y - 5.0, 2.0, 1.0), 0.01)
        }
    };
}

fn nearest(r: Rect, p: Spot) -> Spot {
    (p.0.clamp(r.x, r.right()), p.1.clamp(r.y, r.bottom()))
}

fn paint_line(m: &Mark, c: &mut Canvas) {
    if m.strokes.is_empty() || m.number.is_some() || m.drawn <= 0.0 {
        return;
    }
    // Taken away: the line runs after itself, from its start to its end.
    let from = m.gone.map_or(0.0, |g| ease_out((g / 0.30).clamp(0.0, 1.0)));
    if from >= 1.0 {
        return;
    }
    if m.see_through {
        // One flat shape for every line of text, so nothing gets darker where pieces meet.
        let total: f32 = m.strokes.iter().map(Stroke::length).sum();
        let mut left = m.drawn * total;
        for s in &m.strokes {
            let part = (left / s.length().max(1e-3)).clamp(0.0, 1.0);
            left -= s.length();
            if part > 0.0 {
                let (a, _) = s.at(from);
                let (b, _) = s.at(part);
                c.save();
                c.fade(1.0 - from);
                c.round(Rect::new(a[0], a[1] - a[2], (b[0] - a[0]).max(1.0), a[2] * 2.0), 4.0, m.pen.ink);
                c.restore();
            }
        }
        return;
    }
    ink::paint(c, &m.strokes, from, m.drawn, m.pen);
    // Fresh ink is still bright, right behind the glider's nose.
    if m.drawn < 1.0 {
        let fresh = Pen { ink: Color::hex(0xFFE6BE).a(0.85), glow: Color::hex(0xFFE6BE).a(0.85), edge: Color::CLEAR, edge_width: 0.0 };
        ink::paint(c, &m.strokes, (m.drawn - 0.07).max(0.0), m.drawn, fresh);
    }
}

/// "#RRGGBB" or a plain colour name.
fn colour(s: &str) -> Option<Color> {
    let s = s.trim().to_lowercase();
    if let Some(h) = s.strip_prefix('#')
        && h.len() == 6
    {
        return u32::from_str_radix(h, 16).ok().map(Color::hex);
    }
    Some(Color::hex(match s.as_str() {
        "blue" => 0x1F7DFF,
        "sky" | "light blue" | "cyan" => 0x57CFFF,
        "navy" | "dark blue" => 0x16308C,
        "white" => 0xFFFFFF,
        "black" | "dark" => 0x121316,
        "grey" | "gray" => 0x8C9096,
        "green" => 0x2FB765,
        "red" => 0xE5484D,
        "coral" => 0xFF7A66,
        "orange" => 0xF58A2B,
        "yellow" => 0xFFD84D,
        "pink" => 0xF07CB0,
        "purple" | "violet" => 0x7C5CE0,
        "teal" => 0x1FA7A0,
        "brown" => 0x8A5A3B,
        _ => return None,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_covers_no_words() {
        for a in [Rect::new(80.0, 200.0, 160.0, 18.0), Rect::new(30.0, 200.0, 60.0, 44.0)] {
            let b = badge(a);
            assert!(b.x >= 0.0 && b.x + b.w < a.x && (b.center().1 - a.center().1).abs() < 0.01, "{b:?}");
        }
        // A big thing has room for it on its corner, and at the edge of the screen it has to go there.
        assert!(badge(Rect::new(80.0, 80.0, 300.0, 200.0)).y < 80.0);
        assert!(badge(Rect::new(4.0, 80.0, 90.0, 20.0)).y < 80.0);
    }
    use glider_core::act::Target;

    fn play(s: &mut Stage, seconds: f32) -> Beat {
        let mut c = Canvas::new(1.25);
        let mut beat = Beat::Full;
        for _ in 0..(seconds * 60.0) as usize {
            c.clear(1.25);
            beat = s.frame(&mut c, 1.0 / 60.0);
        }
        beat
    }

    fn target() -> Target {
        Target::At(glider_core::scene::Point { x: 0, y: 0 })
    }

    #[test]
    fn bubbles_stay_on_the_screen_and_off_their_target() {
        for area in [Rect::new(4.0, 4.0, 90.0, 26.0), Rect::new(1080.0, 680.0, 60.0, 30.0), Rect::new(500.0, 300.0, 160.0, 30.0)] {
            let mut s = Stage::new(1152.0, 720.0);
            s.show(&Show::Say { text: "This is the button you are looking for, it sends the mail".into(), near: Some(target()) }, Some(area));
            play(&mut s, 2.0);
            let r = s.marks[0].covers();
            assert!(r.x >= 9.0 && r.y >= 9.0 && r.right() <= 1143.0 && r.bottom() <= 711.0, "{r:?}");
            let o = r.intersect(area);
            assert!(o.w * o.h < 1.0, "covers its target: {r:?} {area:?}");
        }
    }

    #[test]
    fn marks_leave_when_the_page_changes() {
        let mut s = Stage::new(1000.0, 700.0);
        s.show(&Show::Circle { on: target(), label: Some("My pick".into()) }, Some(Rect::new(300.0, 300.0, 80.0, 30.0)));
        s.show(&Show::Spotlight { on: target() }, Some(Rect::new(300.0, 300.0, 80.0, 30.0)));
        s.show(&Show::Unmark, None);
        play(&mut s, 0.02);
        assert!(s.dim.to == 0.0 && s.marks.iter().all(|m| m.gone.is_some()));
    }

    #[test]
    fn everything_leaves_after_clear_and_then_rests() {
        let mut s = Stage::new(1152.0, 720.0);
        s.show(&Show::Circle { on: target(), label: Some("Free at 4".into()) }, Some(Rect::new(300.0, 300.0, 80.0, 30.0)));
        play(&mut s, 2.5);
        assert_eq!(s.marks.len(), 1);
        assert_eq!(s.marks[0].drawn, 1.0);
        s.show(&Show::Clear, None);
        play(&mut s, 0.8);
        assert!(s.is_empty());
        assert_eq!(play(&mut s, 1.5), Beat::Still);
    }

    #[test]
    fn ink_finishes_when_the_glider_is_needed_elsewhere() {
        let mut s = Stage::new(1152.0, 720.0);
        s.show(&Show::Circle { on: target(), label: None }, Some(Rect::new(300.0, 300.0, 80.0, 30.0)));
        play(&mut s, 0.1);
        s.fly((900.0, 600.0), true);
        play(&mut s, 1.0);
        assert_eq!(s.marks[0].drawn, 1.0);
    }

    /// A lesson comes stroke by stroke, all at the same place. Once each stroke wiped out the ones before it.
    #[test]
    fn strokes_of_one_drawing_stay_and_only_a_new_painting_replaces_the_old_one() {
        let mut s = Stage::new(1152.0, 720.0);
        let at = Rect::new(200.0, 100.0, 300.0, 200.0);
        for x in [10, 60, 110] {
            let svg = format!("<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 300 200'><rect x='{x}' y='20' width='30' height='30' fill='#c33'/></svg>");
            s.draw(&svg, at, Tool::Pen, None).unwrap();
        }
        play(&mut s, 20.0);
        assert!(!s.is_drawing());
        assert_eq!(s.marks.len(), 1, "one drawing");
        let seen = |s: &Stage, x: usize| {
            let p = s.marks[0].art.as_ref().unwrap().art.pixels();
            let k = p.width() as f32 / 300.0;
            p.pixel((x as f32 * k) as u32, (35.0 * k) as u32).unwrap().alpha()
        };
        assert_eq!([25, 75, 125, 150].map(|x| seen(&s, x)), [255, 255, 255, 0], "all strokes stay");
        let px = [90u8, 90, 90, 255].repeat(60 * 40);
        for _ in 0..2 {
            s.paint(&px, 60, 40, at).unwrap();
            while s.is_drawing() {
                play(&mut s, 5.0);
            }
            play(&mut s, 2.0);
        }
        assert_eq!(s.marks.len(), 2, "the strokes and the newer painting");
    }

    #[test]
    fn the_cross_takes_one_thing_away() {
        let mut s = Stage::new(1152.0, 720.0);
        let area = Rect::new(300.0, 300.0, 80.0, 30.0);
        s.show(&Show::Circle { on: target(), label: None }, Some(area));
        s.show(&Show::Underline { on: target() }, Some(Rect::new(700.0, 500.0, 80.0, 20.0)));
        play(&mut s, 3.0);
        assert!(s.areas().is_empty(), "nothing catches the mouse by itself");
        s.point(Some((340.0, 315.0)));
        play(&mut s, 0.5);
        let x = s.areas()[0].center();
        s.point(Some(x));
        play(&mut s, 0.1);
        s.click(x.0, x.1);
        play(&mut s, 1.0);
        assert_eq!(s.marks.len(), 1);
    }

    #[test]
    fn a_drawing_is_made_with_the_pointer_and_goes_away() {
        let mut s = Stage::new(1152.0, 720.0);
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><circle cx="50" cy="50" r="40" fill="none" stroke="#d22" stroke-width="4"/></svg>"##;
        let at = Rect::new(300.0, 200.0, 200.0, 200.0);
        s.draw(svg, at, Tool::Pen, None).unwrap();
        let mut c = Canvas::new(1.25);
        let mut on_line = 0;
        for _ in 0..240 {
            c.clear(1.25);
            s.frame(&mut c, 1.0 / 60.0);
            let (x, y) = s.glider.nose();
            on_line += (((x - 400.0).hypot(y - 300.0) - 80.0).abs() < 2.0) as u32;
        }
        assert!(on_line > 10, "the pointer holds the pen: {on_line}");
        assert!(!s.is_drawing());
        assert_eq!(play(&mut s, 1.0), Beat::Still, "a finished drawing costs nothing");
        s.undo();
        play(&mut s, 0.8);
        assert!(s.is_empty());
        assert!(s.draw("nonsense", at, Tool::Pen, None).is_err());
    }

    #[test]
    fn the_line_round_a_window_comes_moves_and_goes() {
        let mut s = Stage::new(1152.0, 720.0);
        let a = Rect::new(200.0, 200.0, 500.0, 300.0);
        assert!(s.rim(Some(a)) && !s.rim(Some(a)));
        assert_eq!(play(&mut s, 1.0), Beat::Still);
        assert!(s.has_rim() && s.rim(Some(Rect { x: 240.0, ..a })));
        assert_eq!(play(&mut s, 0.05), Beat::Full);
        play(&mut s, 1.0);
        assert_eq!(s.rim[0].x, 240.0);
        assert!(s.rim(None));
        assert_eq!(play(&mut s, 1.5), Beat::Still);
        assert!(!s.has_rim());
    }

    fn say(text: &str) -> Show {
        Show::Say { text: text.into(), near: None }
    }
    fn note(text: &str) -> Show {
        Show::Say { text: text.into(), near: Some(target()) }
    }
    fn words(s: &Stage, id: u32) -> Rect {
        s.marks.iter().find(|m| m.id == id).unwrap().bubble.as_ref().unwrap().rect()
    }

    /// Words on the left half of the screen, and nothing on the right.
    fn half(w: f32, h: f32) -> Ground {
        let (wide, tall) = ((w / crate::room::CELL) as usize, (h / crate::room::CELL) as usize);
        Ground { wide, tall, busy: (0..wide * tall).map(|n| if n % wide < wide / 2 { 220 } else { 0 }).collect() }
    }

    #[test]
    fn an_answer_goes_where_the_screen_is_free_and_all_of_it_is_seen() {
        let orb = Rect::new(500.0, 0.0, 150.0, 80.0);
        for text in ["Nine.".to_owned(), "It costs less there. ".repeat(12), "This is a sentence that says something, and it is not short. ".repeat(60), "word ".repeat(1600)] {
            let mut s = Stage::new(1152.0, 720.0).works_in(Rect::new(0.0, 0.0, 1152.0, 680.0));
            s.orb_at((576.0, 40.0), &[orb]);
            s.ground(half(1152.0, 720.0));
            let id = s.show(&say(&text), None).unwrap();
            play(&mut s, 1.0);
            let r = words(&s, id);
            assert!(r.x >= 0.0 && r.y >= 0.0 && r.right() <= 1152.0 && r.bottom() <= 680.0, "{} letters: {r:?}", text.len());
            let i = r.intersect(orb);
            assert!(i.w * i.h < 0.1, "{} letters: {r:?}", text.len());
            if text.len() < 1000 {
                assert!(r.x >= 570.0, "in the free half: {r:?}");
            }
            // The glass is as large as its words.
            let b = s.marks[0].bubble.as_ref().unwrap();
            let v = s.talk(id, b, b.shape);
            let l = s.ui.lay(v, None, None);
            assert!((l.w - r.w).abs() < 1.0 && (l.h - r.h).abs() < 1.0, "{} {} {r:?}", l.w, l.h);
        }
    }

    #[test]
    fn a_new_answer_takes_the_place_of_the_old_and_a_longer_one_goes_on() {
        let mut s = Stage::new(1152.0, 720.0);
        let one = s.answer("It is nine.");
        play(&mut s, 0.5);
        assert_eq!(s.answer("It is nine.\n\nShall I wake you?"), one);
        play(&mut s, 0.5);
        let two = s.answer("Rain, all day.");
        assert_ne!(one, two);
        play(&mut s, 0.8);
        assert_eq!(s.marks.len(), 1);
        s.caption("and tomorrow");
        s.unmark();
        play(&mut s, 0.8);
        assert_eq!(s.marks.len(), 1, "what he says stays");
        s.caption("");
        play(&mut s, 0.8);
        assert!(s.is_empty());
    }

    #[test]
    fn notes_never_lie_on_each_other_or_on_what_they_are_about() {
        let mut s = Stage::new(1152.0, 720.0);
        let all: Vec<Rect> = (0..5).map(|n| Rect::new(420.0, 200.0 + 34.0 * n as f32, 220.0, 24.0)).collect();
        let ids: Vec<u32> = all.iter().map(|a| s.show(&note("This one is the cheapest of all that leave before noon"), Some(*a)).unwrap()).collect();
        play(&mut s, 2.5);
        let notes: Vec<Rect> = ids.iter().map(|i| words(&s, *i)).collect();
        for (n, a) in notes.iter().enumerate() {
            assert!(all.iter().all(|t| t.intersect(*a).w * t.intersect(*a).h < 1.0), "{a:?}");
            assert!(notes[n + 1..].iter().all(|b| b.intersect(*a).w * b.intersect(*a).h < 1.0), "{notes:?}");
        }
    }

    #[test]
    fn a_note_goes_along_hides_and_comes_back() {
        let mut s = Stage::new(1152.0, 720.0);
        let a = Rect::new(300.0, 400.0, 90.0, 26.0);
        let id = s.show(&note("Press this"), Some(a)).unwrap();
        play(&mut s, 3.0);
        let r = words(&s, id);
        s.moved(id, Rect { y: 340.0, ..a });
        assert_eq!(words(&s, id), Rect { y: r.y - 60.0, ..r }, "it belongs to its thing at once");
        assert!((s.marks[0].slide[1].x - 60.0).abs() < 0.1, "and glides there");
        play(&mut s, 0.5);
        assert!(s.marks[0].slide[1].x.abs() < 0.2);
        s.hide(id, true);
        play(&mut s, 0.5);
        assert!(s.marks[0].seen.x < 0.02 && s.tied().count() == 1);
        // It comes back at the edge: the words are on the screen again, beside it.
        s.moved(id, Rect::new(4.0, 690.0, 90.0, 26.0));
        s.hide(id, false);
        play(&mut s, 0.5);
        let r = words(&s, id);
        assert!(s.marks[0].seen.x > 0.98 && r.x >= 0.0 && r.bottom() <= 720.0 && r.intersect(Rect::new(4.0, 690.0, 90.0, 26.0)).w < 0.1, "{r:?}");
        // To another screen and still whole.
        let mut other = Stage::new(1000.0, 700.0);
        other.put(s.take(id).unwrap(), Rect::new(500.0, 300.0, 90.0, 26.0));
        play(&mut other, 1.0);
        assert!(s.tied().count() == 0 && other.tied().next().unwrap().1.x == 500.0);
        assert!((words(&other, id).center().0 - 545.0).abs() < 320.0);
    }

    #[test]
    fn colours_can_be_asked_for_in_words() {
        assert_eq!(colour("Green"), Some(Color::hex(0x2FB765)));
        assert_eq!(colour("#0A84FF"), Some(Color::hex(0x0A84FF)));
        assert_eq!(colour("zigzag"), None);
    }
}
