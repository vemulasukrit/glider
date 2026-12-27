//! What Glider puts on the screen itself: its pointer, lines around and under
//! things, arrows, numbered steps, and bubbles with words. Everything stays
//! until it is cleared, and everything can be taken away by hand.

use std::collections::HashMap;

use glider_core::face::Show;
use glider_ui::spring::ease_out;
use glider_ui::theme::*;
use glider_ui::view::*;
use glider_ui::{Canvas, Color, Event, Glass, Gpu, Hues, Laid, Pic, Rect, Spring, Type, Ui};

use crate::art::{Art, Tool, Work};
use crate::fly::{Glider, Landing, News};
use crate::ink::{self, Pen, Stroke};
use crate::orb::Beat;
use crate::paint::Painting;
use crate::parts::COAL;

type Spot = (f32, f32);

/// Words in a bubble. Large enough to read while leaning back.
const TALK: Type = Type { size: 13.5, line: 19.0, weight: 510, track: -0.011, mono: false, even: false };
const WIDEST: f32 = 330.0;
const LINE: f32 = 2.0;
/// How far a bubble keeps away from what it talks about.
const APART: f32 = 14.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tap {
    Remove(u32),
}

/// Colours and size the user asked for.
#[derive(Clone, Copy, Debug)]
struct Taste {
    ink: Color,
    bubble: Option<Color>,
    size: f32,
}

struct Bubble {
    text: String,
    /// x, y, w, h.
    at: [Spring; 4],
    /// Where it grows out of.
    root: Rect,
    side: Side,
    grown: Spring,
    placed: bool,
}

struct Mark {
    id: u32,
    art: Option<Picture>,
    /// What it is about. Empty when it is about nothing on the screen.
    about: Option<Rect>,
    strokes: Vec<Stroke>,
    pen: Pen,
    see_through: bool,
    drawn: f32,
    /// The glider was called away, so the ink finishes by itself.
    alone: bool,
    /// Seconds since it was taken away.
    gone: Option<f32>,
    /// A whole painting: a newer one at the same place replaces it.
    covers_all: bool,
    number: Option<u8>,
    pop: Spring,
    bubble: Option<Bubble>,
    /// The bubble waits until the line is nearly finished.
    after_line: bool,
    near: Spring,
}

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
            add(Rect::new(b.at[0].to, b.at[1].to, b.at[2].to, b.at[3].to));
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Right,
    Left,
    Below,
    Above,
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

    /// Something on this screen is being pointed at or explained.
    pub fn is_pointing(&self) -> bool {
        self.dim.to > 0.0 || self.marks.iter().any(|m| m.gone.is_none() && m.about.is_some())
    }

    /// Everything that must stay in sight: what the marks are about, their ink, the bubbles
    /// and the pointer that shows it.
    pub fn marked(&self) -> Vec<Rect> {
        let here = self.marks.iter().filter(|m| m.gone.is_none());
        let mut all: Vec<Rect> = here.flat_map(|m| [Some(m.covers()), m.about]).flatten().filter(|r| r.w > 0.0).collect();
        if self.dim.to > 0.0 {
            all.push(Rect::new(self.light[0].to, self.light[1].to, self.light[2].to, self.light[3].to));
        }
        if self.glider.is_out() && self.glider.is_free() {
            let (x, y) = self.glider.nose();
            all.push(Rect::new(x - 3.0, y - 3.0, 24.0, 24.0));
        }
        all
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

    /// Draws something. `area` is where its target is, in units. Seconds until it is done.
    pub fn show(&mut self, what: &Show, area: Option<Rect>) -> f32 {
        match what {
            Show::Say { text, near } => {
                let about = near.as_ref().and(area);
                let m = self.mark(about, Vec::new(), Some(text));
                if let Some(a) = about {
                    self.visit(a, &m);
                }
                self.marks.push(m);
            }
            // Names for things are never stuck onto the screen; what matters is said.
            Show::Circle { .. } => self.with_line(area, |a, w| ink::around(a, w)),
            Show::Underline { .. } => self.with_line(area, |a, w| ink::underline(a, w)),
            Show::Arrow { .. } => self.arrow(area),
            Show::Step { n, text, .. } => self.step_mark(*n, area, text.as_deref()),
            Show::Spotlight { .. } => self.spotlight(area),
            Show::Style { bubble, ink, size } => self.restyle(bubble.as_deref(), ink.as_deref(), *size),
            Show::Unmark => self.unmark(),
            Show::Clear => self.clear(),
        }
        self.glider.busy_for()
    }

    /// A question about one thing on the screen: a ring around it, and the question beside it. The numbers of both, so
    /// that they go away with the answer and the user's drawings stay.
    pub fn ask(&mut self, what: &str, area: Rect) -> Vec<u32> {
        let mut m = self.mark(Some(area), ink::around(area, LINE * self.taste.size.max(1.0)), Some(what));
        // The words are what he needs. They do not wait for the ring.
        m.after_line = false;
        self.hand_to_glider(&m);
        let id = m.id;
        self.marks.push(m);
        vec![id]
    }

    /// A broad see-through pen over words. Not something models ask for by name:
    /// the app uses it when Glider reads a part of a page aloud.
    pub fn highlight(&mut self, area: Rect) {
        let mut m = self.mark(Some(area), ink::highlight(area), None);
        m.pen = Pen { ink: self.taste.ink.a(0.22), glow: Color::CLEAR, edge: Color::CLEAR, edge_width: 0.0 };
        m.see_through = true;
        self.hand_to_glider(&m);
        self.marks.push(m);
    }

    pub fn clear(&mut self) {
        for (n, m) in self.marks.iter_mut().filter(|m| m.gone.is_none()).enumerate() {
            m.gone = Some(-(n as f32) * 0.03); // One after the other, quickly.
        }
        self.dim.to = 0.0;
    }

    /// The page below has changed, so nothing that points at it is right any more. A picture is no such thing.
    pub fn unmark(&mut self) {
        for m in self.marks.iter_mut().filter(|m| m.art.is_none()) {
            m.gone.get_or_insert(0.0);
        }
        self.dim.to = 0.0;
    }

    pub fn remove(&mut self, id: u32) {
        if let Some(m) = self.marks.iter_mut().find(|m| m.id == id) {
            m.gone.get_or_insert(0.0);
        }
    }

    /// Changes the words of the newest bubble while they are still coming in.
    pub fn say_more(&mut self, text: &str) {
        if let Some(b) = self.marks.iter_mut().rev().filter(|m| m.gone.is_none()).find_map(|m| m.bubble.as_mut()) {
            text.clone_into(&mut b.text);
        }
    }

    fn mark(&mut self, about: Option<Rect>, strokes: Vec<Stroke>, text: Option<&str>) -> Mark {
        self.count += 1;
        let after_line = !strokes.is_empty();
        let root = about.unwrap_or_else(|| Rect::new(self.nest.0, self.nest.1 + 26.0, 1.0, 1.0));
        let bubble = text.filter(|t| !t.is_empty()).map(|t| Bubble {
            text: t.to_owned(),
            at: [
                Spring::new(root.center().0, 0.36, 0.78),
                Spring::new(root.center().1, 0.36, 0.78),
                Spring::new(12.0, 0.34, 0.80),
                Spring::new(12.0, 0.34, 0.80),
            ],
            root,
            side: Side::Below,
            grown: Spring::new(0.0, 0.30, 0.9),
            placed: false,
        });
        Mark {
            id: self.count,
            art: None,
            about,
            strokes,
            pen: Pen::of(self.taste.ink),
            see_through: false,
            drawn: 0.0,
            alone: false,
            gone: None,
            covers_all: false,
            number: None,
            pop: Spring::new(0.0, 0.28, 0.58),
            bubble,
            after_line,
            near: Spring::new(0.0, 0.18, 1.0),
        }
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

    /// Flies next to something it only talks about.
    fn visit(&mut self, a: Rect, _m: &Mark) {
        self.glider.leave(self.nest);
        self.glider.then_go((a.x + a.w * 0.5, a.bottom() - a.h.min(16.0) * 0.2));
    }

    fn with_line(&mut self, area: Option<Rect>, line: impl Fn(Rect, f32) -> Vec<Stroke>) {
        let Some(a) = area else { return };
        let m = self.mark(Some(a), line(a, LINE * self.taste.size.max(1.0)), None);
        self.hand_to_glider(&m);
        self.marks.push(m);
    }

    fn step_mark(&mut self, n: u8, area: Option<Rect>, text: Option<&str>) {
        let Some(a) = area else { return };
        let (x, y) = badge(a).center();
        // A dot is enough to bring the glider here; the number pops up under its nose.
        let dot = ink::underline(Rect::new(x - 1.0, y - 5.0, 2.0, 1.0), 0.01);
        let mut m = self.mark(Some(a), dot, text);
        m.number = Some(n);
        self.glider.leave(self.nest);
        self.glider.draw(m.strokes.clone(), m.id);
        self.glider.then_rest_at((a.x + a.w * 0.6, a.bottom() + 6.0));
        self.marks.push(m);
    }

    fn arrow(&mut self, area: Option<Rect>) {
        let Some(a) = area else { return };
        let width = LINE * 1.08 * self.taste.size.max(1.0);
        // It starts at a free place next to the thing.
        let (from, _) = self.place((8.0, 8.0), a, 74.0);
        let start = nearest(from.grow(5.0), a.center());
        let end = nearest(a.grow(6.0), start);
        let m = self.mark(Some(a), ink::arrow(start, end, width), None);
        self.glider.leave(self.nest);
        self.glider.draw(m.strokes.clone(), m.id);
        self.marks.push(m);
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
        let mut m = self.mark(None, Vec::new(), None);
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

    fn spotlight(&mut self, area: Option<Rect>) {
        let Some(a) = area else {
            self.dim.to = 0.0;
            return;
        };
        let a = a.grow(8.0);
        let jump = self.dim.x < 0.02;
        for (s, g) in self.light.iter_mut().zip([a.x, a.y, a.w, a.h]) {
            s.to = g;
            if jump {
                s.snap(g);
            }
        }
        if jump {
            // Closes in from a little further away.
            (self.light[0].x, self.light[1].x) = (a.x - 60.0, a.y - 60.0);
            (self.light[2].x, self.light[3].x) = (a.w + 120.0, a.h + 120.0);
        }
        self.dim.to = 0.52;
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
        self.marks.iter().filter(|m| m.near.to > 0.5).map(|m| cross(m.covers())).collect()
    }

    /// Everything made of glass that is on the screen now, for the copy of the desktop behind it.
    pub fn glass(&self) -> Option<Rect> {
        let all = self.marks.iter().filter_map(|m| m.bubble.as_ref()).filter(|b| b.placed);
        all.map(|b| now(b).union(Rect::new(b.at[0].to, b.at[1].to, b.at[2].to, b.at[3].to))).reduce(Rect::union)
    }

    /// A click on one of those spots.
    pub fn click(&mut self, x: f32, y: f32) {
        if let Some(id) = self.marks.iter().rev().find(|m| m.near.to > 0.5 && cross(m.covers()).grow(3.0).contains(x, y)).map(|m| m.id) {
            self.remove(id);
        }
    }

    // ------------------------------------------------------------- places

    fn style(&self) -> Type {
        let k = self.taste.size;
        Type { size: TALK.size * k, line: TALK.line * k, ..TALK }
    }

    fn talk(&self, id: u32, text: &str) -> View<Tap> {
        let ty = self.style();
        let ink = self.taste.bubble.map_or(COAL, Color::readable_ink);
        row([words(text.to_owned(), ty).name(("words", id)).arrive().pen().ink(ink).max_w(WIDEST * self.taste.size)]).pad2(10.0, 16.0)
    }

    /// Finds the best free place next to something.
    fn place(&self, size: Spot, about: Rect, apart: f32) -> (Rect, Side) {
        let screen = Rect::new(10.0, 10.0, self.size.0 - 20.0, self.size.1 - 20.0);
        let busy: Vec<Rect> =
            self.marks.iter().filter(|m| m.gone.is_none()).map(Mark::covers).chain(self.keep_free.iter().copied()).collect();
        let (w, h) = size;
        let (cx, cy) = about.center();
        let mut best = (f32::MAX, Rect::default(), Side::Below);
        for (order, side) in [Side::Right, Side::Below, Side::Left, Side::Above].into_iter().enumerate() {
            for (k, shift) in [0.0f32, -0.32, 0.32, -0.6, 0.6].into_iter().enumerate() {
                let r = match side {
                    Side::Right => Rect::new(about.right() + apart, cy - h * 0.5 + shift * h.max(60.0), w, h),
                    Side::Left => Rect::new(about.x - apart - w, cy - h * 0.5 + shift * h.max(60.0), w, h),
                    Side::Below => Rect::new(cx - w * 0.5 + shift * w, about.bottom() + apart, w, h),
                    Side::Above => Rect::new(cx - w * 0.5 + shift * w, about.y - apart - h, w, h),
                };
                let seen = r.intersect(screen);
                let mut bad = (w * h - seen.w * seen.h) * 9.0 + order as f32 * 160.0 + k as f32 * 90.0;
                for b in &busy {
                    let o = r.grow(5.0).intersect(*b);
                    bad += o.w * o.h * 3.0;
                }
                if bad < best.0 {
                    best = (bad, r, side);
                }
            }
        }
        let r = best.1;
        let x = r.x.clamp(screen.x, (screen.right() - w).max(screen.x));
        let y = r.y.clamp(screen.y, (screen.bottom() - h).max(screen.y));
        (Rect::new(x, y, w, h), best.2)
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
        moving |= self.move_marks(dt);
        moving |= self.paint_light(c, dt);
        moving |= self.paint_rim(c, dt);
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
            // The words belong to the glass that was painted last, so each note is painted whole.
            if let Some(b) = &m.bubble {
                self.paint_bubble(b, c);
            }
            if let (Some(b), Some(l), true) = (&m.bubble, laid.get(&m.id), m.is_open()) {
                let area = now(b);
                c.save();
                c.clip(area, area.h.min(38.0) * 0.5);
                self.ui.draw(l, b.at[0].to, b.at[1].to, c);
                c.restore();
            }
        }
        for m in &self.marks {
            paint_line(m, c);
        }
        for n in 0..self.marks.len() {
            self.paint_badge(n, c);
            self.paint_cross(n, c);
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
            if m.alone && m.drawn < 1.0 {
                m.drawn = (m.drawn + dt / 0.35).min(1.0);
                moving = true;
            }
            let open = m.is_open();
            let over = m.gone.is_none() && mouse.is_some_and(|(x, y)| {
                let all = m.covers();
                all.grow(4.0).contains(x, y) || (m.near.to > 0.5 && cross(all).grow(8.0).contains(x, y))
            });
            m.near.to = over as u8 as f32;
            m.pop.to = (m.number.is_some() && m.drawn > 0.0 && m.gone.is_none()) as u8 as f32;
            moving |= m.near.step(dt) | m.pop.step(dt);
            if let Some(b) = &mut m.bubble {
                b.grown.to = open as u8 as f32;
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

    /// Lays out the words and moves their glass when they grow.
    fn lay_bubbles(&mut self) -> HashMap<u32, Laid<Tap>> {
        let mut out = HashMap::new();
        for n in 0..self.marks.len() {
            let m = &self.marks[n];
            let Some(b) = m.bubble.as_ref().filter(|_| m.is_open()) else { continue };
            let v = self.talk(m.id, &b.text);
            let (id, about, placed, side) = (m.id, m.about, b.placed, b.side);
            let l = self.ui.lay(v, None, None);
            let size = (l.w, l.h);
            out.insert(id, l);
            if !placed {
                let line = self.marks[n].strokes.iter().flat_map(|s| &s.pts).fold(about, |a, p| {
                    let dot = Rect::new(p[0], p[1], 0.1, 0.1);
                    Some(a.map_or(dot, |a| a.union(dot)))
                });
                let (r, side) = match line {
                    // Its own mark is not in the way of itself.
                    Some(a) => {
                        let gone = std::mem::replace(&mut self.marks[n].gone, Some(0.0));
                        let found = self.place(size, a, APART);
                        self.marks[n].gone = gone;
                        found
                    }
                    // Under the petals, and under the glass that hangs there.
                    None => {
                        let low = self.keep_free.iter().fold(self.nest.1 + 34.0, |y, r| y.max(r.bottom()));
                        (Rect::new(self.nest.0 - size.0 * 0.5, low + 10.0, size.0, size.1), Side::Below)
                    }
                };
                if let Some(b) = &mut self.marks[n].bubble {
                    b.side = side;
                    settle_at(b, r);
                }
            } else if let Some(b) = &mut self.marks[n].bubble {
                let old = Rect::new(b.at[0].to, b.at[1].to, b.at[2].to, b.at[3].to);
                if (old.w - size.0).abs() > 0.5 || (old.h - size.1).abs() > 0.5 {
                    let r = regrow(old, size, side, about);
                    settle_at(b, r);
                }
            }
        }
        out
    }

    fn paint_bubble(&self, b: &Bubble, c: &mut Canvas) {
        let grown = b.grown.x.clamp(0.0, 1.0);
        if grown < 0.02 || !b.placed {
            return;
        }
        let r = now(b);
        let round = r.h.min(40.0) * 0.5;
        c.save();
        c.fade((grown * 3.0).min(1.0));
        let tint = self.taste.bubble.map_or(Color::CLEAR, |b| b.a(0.86));
        c.glass(&Glass { bar: r, bar_radius: round, tint, ..Glass::default() });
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
        c.shadow(r, r.w * 0.42, 5.0, Color::BLACK.a(0.30), false);
        let hues = if ink == OWN { CLAY } else { Hues([ink.mix(Color::BLACK, 0.45), ink, ink.mix(Color::WHITE, 0.30), ink.mix(Color::WHITE, 0.78)]) };
        c.tile(r, r.w * 0.44, &hues, number as f32 * 1.7, 0.4);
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

fn settle_at(b: &mut Bubble, r: Rect) {
    b.placed = true;
    for (s, g) in b.at.iter_mut().zip([r.x, r.y, r.w, r.h]) {
        s.to = g;
    }
}

/// Words were added: the bubble grows away from what it talks about.
fn regrow(old: Rect, size: Spot, side: Side, about: Option<Rect>) -> Rect {
    let (w, h) = size;
    let middle = about.map_or(old.center(), |_| old.center());
    match side {
        Side::Right => Rect::new(old.x, middle.1 - h * 0.5, w, h),
        Side::Left => Rect::new(old.right() - w, middle.1 - h * 0.5, w, h),
        Side::Below => Rect::new(middle.0 - w * 0.5, old.y, w, h),
        Side::Above => Rect::new(middle.0 - w * 0.5, old.bottom() - h, w, h),
    }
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
    fn it_knows_what_it_points_at() {
        let mut s = Stage::new(1152.0, 720.0);
        assert!(!s.is_pointing() && s.marked().is_empty());
        let area = Rect::new(300.0, 300.0, 80.0, 30.0);
        s.show(&Show::Circle { on: target(), label: None }, Some(area));
        play(&mut s, 2.5);
        assert!(s.is_pointing() && s.marked().iter().any(|r| r.intersect(area) == area), "{:?}", s.marked());
        s.clear();
        s.home();
        play(&mut s, 1.5);
        assert!(!s.is_pointing() && s.marked().is_empty(), "{:?}", s.marked());
        s.show(&Show::Spotlight { on: target() }, Some(area));
        assert!(s.is_pointing() && s.marked()[0].intersect(area) == area);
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

    #[test]
    fn colours_can_be_asked_for_in_words() {
        assert_eq!(colour("Green"), Some(Color::hex(0x2FB765)));
        assert_eq!(colour("#0A84FF"), Some(Color::hex(0x0A84FF)));
        assert_eq!(colour("zigzag"), None);
    }
}
