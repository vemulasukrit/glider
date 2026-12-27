//! Lays out, paints and remembers a screen described with `view`.
//!
//! One frame: `begin`, then `lay` and `draw` for each tree, then `end`.
//! Between frames, `event` turns mouse and keys into the screen's messages.
//! Nothing runs while nothing moves: `moving` and `wake` say when to paint again.

use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use taffy::prelude::{AvailableSpace, NodeId, Size, TaffyTree, length};

use crate::canvas::{Canvas, Color, Inst, Rect, Shimmer};
use crate::edit::{Edit, Step};
use crate::spring::Spring;
use crate::text::{Fit, Fonts, Mark, Shaped, Type};
use crate::theme;
use crate::view::{Act, Body, Enter, Field, Key, Pen, Pointer, Scroll, View, Words, key};

const BULLET: &str = "•";

// ------------------------------------------------------------------ memory

/// What is kept about a named box from one description to the next.
struct Mem {
    seen: u64,
    hover: Spring,
    press: Spring,
    born: Spring,
    glide: Option<[Spring; 4]>,
    height: Option<Spring>,
    scroll: Spring,
    scroll_max: f32,
    /// Scrollbars show themselves only around scrolling.
    bar: f32,
    follow: bool,
    caret: [Spring; 2],
    picture: Option<Picture>,
    /// When each word of a growing text arrived, in seconds.
    words: Vec<f64>,
}

/// How something looked in its last frame, so it can fade away after it is gone.
struct Picture {
    insts: Vec<Inst>,
    points: Vec<[f32; 4]>,
    /// Seconds it takes to go.
    slow: f32,
}

impl Mem {
    fn new(seen: u64) -> Mem {
        Mem {
            seen,
            hover: Spring::new(0.0, 0.16, 1.0),
            press: Spring::new(0.0, 0.18, 0.8),
            born: Spring::new(0.0, 0.32, 0.92),
            glide: None,
            height: None,
            scroll: Spring::new(0.0, 0.17, 1.0),
            scroll_max: 0.0,
            bar: 0.0,
            follow: true,
            caret: [Spring::new(-1.0, 0.10, 1.0), Spring::new(-1.0, 0.10, 1.0)],
            picture: None,
            words: Vec::new(),
        }
    }
}

/// The last picture of something that is gone, fading away.
struct Ghost {
    insts: Vec<Inst>,
    points: Vec<[f32; 4]>,
    life: Spring,
}

#[derive(Clone)]
enum What {
    Box,
    Field { width: f32, ty: Type, secret: bool, enter_sends: bool },
    Words { order: u64, text: Rc<str>, marks: Rc<[Mark]>, ty: Type },
    Scroll,
    Thumb { scroll: Key, travel: f32 },
}

struct Hit<M> {
    key: Key,
    area: Rect,
    /// Where the words are: the area without its padding.
    inner: Rect,
    clip: Rect,
    act: Option<Rc<Act<M>>>,
    what: What,
    label: Option<Rc<str>>,
}

/// Something a person could press or fill, for tests and screen readers.
#[derive(Clone, Debug)]
pub struct Readable {
    pub label: String,
    pub area: Rect,
    pub fillable: bool,
}

#[derive(Clone)]
struct Leaf {
    text: Rc<str>,
    marks: Rc<[Mark]>,
    ty: Type,
    lines: u16,
}

#[derive(Clone, Copy)]
struct Env {
    ink: Color,
    clip: Rect,
    /// Where scrolled content starts, so slides are measured against it.
    base: (f32, f32),
    scroller: Key,
}

struct Later<'v, M> {
    view: &'v View<M>,
    x: f32,
    y: f32,
    env: Env,
}

/// A tree with sizes, ready to be painted anywhere.
pub struct Laid<M> {
    view: View<M>,
    pub w: f32,
    pub h: f32,
}

// ------------------------------------------------------------------ events

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nav {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    Back,
    Delete,
    Enter,
    Tab,
    Escape,
    Letter(char),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Move { x: f32, y: f32 },
    Leave,
    Down { x: f32, y: f32, clicks: u8, shift: bool },
    Up { x: f32, y: f32 },
    /// Right button.
    Alt { x: f32, y: f32 },
    Wheel { x: f32, y: f32, dy: f32 },
    Press(Nav, Mods),
    Type(String),
    Compose { text: String, caret: usize },
    Paste(String),
}

pub struct Reply<M> {
    pub messages: Vec<M>,
    /// False when nothing here wanted the event.
    pub used: bool,
    pub copy: Option<String>,
    /// Ctrl+V was pressed: fetch the clipboard and send `Event::Paste`.
    pub wants_paste: bool,
}

impl<M> Default for Reply<M> {
    fn default() -> Self {
        Reply { messages: Vec::new(), used: false, copy: None, wants_paste: false }
    }
}

struct Held {
    key: Key,
    area: Rect,
    start: (f32, f32),
    from: f32,
}

#[derive(Clone, Copy, PartialEq)]
struct Picked {
    anchor: (u64, usize),
    head: (u64, usize),
}

// ---------------------------------------------------------------------- ui

pub struct Ui<M> {
    pub fonts: Fonts,
    scale: f32,
    time: f64,
    dt: f32,
    frame: u64,
    tree: TaffyTree<Leaf>,
    mem: HashMap<Key, Mem>,
    edits: HashMap<Key, Edit>,
    hits: Vec<Hit<M>>,
    next: Vec<Hit<M>>,
    ghosts: Vec<Ghost>,
    mouse: Option<(f32, f32)>,
    rested: f32,
    hover: Key,
    held: Option<Held>,
    focus: Key,
    focus_by_keys: bool,
    caret_since: f64,
    caret_area: Rect,
    follow_caret: bool,
    picked: Option<Picked>,
    texts: BTreeMap<u64, Rc<str>>,
    moving: bool,
    wake: f32,
    /// Skips every animation: used for pictures and for people who turned motion off.
    pub still: bool,
}

impl<M: Clone + 'static> Default for Ui<M> {
    fn default() -> Self {
        Self::new()
    }
}

impl<M: Clone + 'static> Ui<M> {
    pub fn new() -> Ui<M> {
        let mut tree = TaffyTree::with_capacity(256);
        tree.disable_rounding();
        Ui {
            fonts: Fonts::new(),
            scale: 1.0,
            time: 0.0,
            dt: 0.0,
            frame: 0,
            tree,
            mem: HashMap::new(),
            edits: HashMap::new(),
            hits: Vec::new(),
            next: Vec::new(),
            ghosts: Vec::new(),
            mouse: None,
            rested: 0.0,
            hover: 0,
            held: None,
            focus: 0,
            focus_by_keys: false,
            caret_since: 0.0,
            caret_area: Rect::default(),
            follow_caret: false,
            picked: None,
            texts: BTreeMap::new(),
            moving: false,
            wake: f32::INFINITY,
            still: false,
        }
    }

    // ------------------------------------------------------------- asking

    /// Something is still moving: paint another frame soon.
    pub fn moving(&self) -> bool {
        self.moving
    }
    /// Seconds until something changes by itself (a blinking caret, a hint).
    pub fn wake(&self) -> Option<f32> {
        self.wake.is_finite().then_some(self.wake.max(0.0))
    }
    pub fn time(&self) -> f64 {
        self.time
    }
    pub fn edit(&mut self, name: impl std::hash::Hash) -> &mut Edit {
        self.edits.entry(key(name)).or_default()
    }
    pub fn focus(&mut self, name: impl std::hash::Hash) {
        self.set_focus(key(name), false);
    }
    pub fn unfocus(&mut self) {
        self.focus = 0;
    }
    pub fn is_focused(&self, name: impl std::hash::Hash) -> bool {
        self.focus == key(name)
    }
    /// True while a text box has the keyboard. Language keyboards need to know.
    pub fn typing(&self) -> bool {
        self.edits.contains_key(&self.focus) && self.focus != 0
    }
    /// Where the caret is, so a language keyboard can place its list next to it.
    pub fn caret_area(&self) -> Rect {
        self.caret_area
    }
    pub fn pointer(&self) -> Pointer {
        let Some((x, y)) = self.mouse else { return Pointer::Arrow };
        self.at(x, y).and_then(|h| h.act.as_ref().map(|a| a.pointer)).unwrap_or_default()
    }
    /// This spot moves the window when dragged.
    pub fn is_grip(&self, x: f32, y: f32) -> bool {
        self.at(x, y).is_some_and(|h| h.act.as_ref().is_some_and(|a| a.grip))
    }
    /// Something here wants the mouse.
    pub fn covers(&self, x: f32, y: f32) -> bool {
        self.at(x, y).is_some()
    }
    pub fn scroll_to(&mut self, name: impl std::hash::Hash, y: f32) {
        let frame = self.frame;
        let m = self.mem.entry(key(name)).or_insert_with(|| Mem::new(frame));
        m.scroll.to = y.max(0.0);
        m.follow = false;
    }
    pub fn scroll_end(&mut self, name: impl std::hash::Hash) {
        let frame = self.frame;
        self.mem.entry(key(name)).or_insert_with(|| Mem::new(frame)).follow = true;
    }

    /// Everything on screen that can be pressed or filled.
    pub fn readable(&self) -> Vec<Readable> {
        self.hits
            .iter()
            .filter(|h| h.act.as_ref().is_some_and(|a| a.press.is_some() || a.drag.is_some()) || matches!(h.what, What::Field { .. }))
            .map(|h| Readable {
                label: h.label.as_deref().unwrap_or("").to_owned(),
                area: h.area,
                fillable: matches!(h.what, What::Field { .. }),
            })
            .collect()
    }

    fn at(&self, x: f32, y: f32) -> Option<&Hit<M>> {
        self.hits.iter().rev().find(|h| {
            h.area.contains(x, y) && h.clip.contains(x, y) && !matches!(h.what, What::Scroll) && h.act.is_some()
        })
    }

    // -------------------------------------------------------------- frame

    pub fn begin(&mut self, scale: f32, dt: f32) {
        self.scale = scale;
        self.dt = dt.clamp(0.0, 0.05);
        self.time += self.dt as f64;
        self.frame += 1;
        self.moving = false;
        self.wake = f32::INFINITY;
        self.tree.clear();
        self.next.clear();
        self.fonts.begin_frame();
        if self.picked.is_none() {
            self.texts.clear();
        }
    }

    /// Works out sizes. `None` lets the content decide.
    pub fn lay(&mut self, mut view: View<M>, w: Option<f32>, h: Option<f32>) -> Laid<M> {
        if let Some(w) = w {
            view.style.size.width = length(w);
        }
        if let Some(h) = h {
            view.style.size.height = length(h);
        }
        let root = self.plant(&mut view, 0x9E37_79B9_7F4A_7C15);
        let room = Size {
            width: w.map_or(AvailableSpace::MaxContent, AvailableSpace::Definite),
            height: h.map_or(AvailableSpace::MaxContent, AvailableSpace::Definite),
        };
        let (fonts, scale) = (&mut self.fonts, self.scale);
        let done = self.tree.compute_layout_with_measure(root, room, |inputs, _, leaf, style| {
            taffy::compute_leaf_layout(inputs, style, |_, _| 0.0, |known, room| match leaf {
                Some(l) => measure(fonts, scale, l, known, room),
                None => Size::ZERO,
            })
        });
        debug_assert!(done.is_ok());
        let size = self.tree.layout(root).map(|l| l.size).unwrap_or(Size::ZERO);
        Laid { view, w: size.width, h: size.height }
    }

    fn plant(&mut self, v: &mut View<M>, name: Key) -> NodeId {
        let name = *v.key.get_or_insert(name);
        if v.look.ease_height
            && let Some(h) = self.mem.get(&name).and_then(|m| m.height)
        {
            v.style.size.height = length(h.x.max(0.0));
        }
        let leaf = match &v.body {
            Body::Words(w) => Some(Leaf { text: w.text.clone(), marks: w.marks.clone(), ty: w.ty, lines: w.lines }),
            Body::Field(f) => {
                let text = shown(self.edits.entry(name).or_default(), f.secret);
                let text: Rc<str> = if text.is_empty() { " ".into() } else { text.into() };
                Some(Leaf { text, marks: Rc::from([]), ty: f.ty, lines: 0 })
            }
            _ => None,
        };
        let style = v.style.clone();
        let node = match leaf {
            Some(l) => self.tree.new_leaf_with_context(style, l),
            None => {
                let mut kids = Vec::with_capacity(v.kids.len());
                for (n, k) in v.kids.iter_mut().enumerate() {
                    let auto = name.rotate_left(7).wrapping_mul(0x100_0000_01B3) ^ (n as u64 + 1);
                    kids.push(self.plant(k, auto));
                }
                self.tree.new_with_children(style, &kids)
            }
        }
        .expect("the layout tree only fails for unknown nodes");
        v.node = Some(node);
        node
    }

    pub fn draw(&mut self, laid: &Laid<M>, x: f32, y: f32, c: &mut Canvas) {
        let far = Rect::new(-1e5, -1e5, 2e5, 2e5);
        let env = Env { ink: theme::INK, clip: far, base: (0.0, 0.0), scroller: 0 };
        let mut later = Vec::new();
        self.paint(&laid.view, x, y, env, c, &mut later);
        // Menus are painted last, so nothing covers them. A menu may open another one.
        let mut n = 0;
        while n < later.len() {
            let Later { view, x, y, env } = later[n];
            self.paint_box(view, x, y, env, c, &mut later);
            n += 1;
        }
    }

    pub fn end(&mut self, c: &mut Canvas) {
        std::mem::swap(&mut self.hits, &mut self.next);
        self.let_go_of_the_past(c);
        let over = self.mouse.and_then(|(x, y)| self.at(x, y).map(|h| h.key)).unwrap_or(0);
        if over != self.hover {
            self.hover = over;
            self.rested = 0.0;
            self.moving = true;
        }
        self.hint(c);
    }

    /// Boxes that were here a moment ago and are gone now fade out.
    fn let_go_of_the_past(&mut self, c: &mut Canvas) {
        let frame = self.frame;
        let ghosts = &mut self.ghosts;
        let still = self.still;
        self.mem.retain(|_, m| {
            if m.seen < frame
                && let Some(p) = m.picture.take()
                && !still
            {
                let mut life = Spring::new(1.0, p.slow, 1.0);
                life.to = 0.0;
                ghosts.push(Ghost { insts: p.insts, points: p.points, life });
            }
            m.seen + 240 > frame
        });
        for g in ghosts.iter_mut() {
            g.life.step(self.dt);
            let first = c.points.len() as u32;
            c.points.extend(&g.points);
            c.insts.extend(g.insts.iter().map(|i| {
                let mut i = *i;
                i.opacity *= g.life.x.clamp(0.0, 1.0);
                i.pts[0] += first;
                i
            }));
        }
        ghosts.retain(|g| g.life.x > 0.01);
        self.moving |= !ghosts.is_empty();
    }

    /// The small label that explains a button.
    fn hint(&mut self, c: &mut Canvas) {
        const WAIT: f32 = 0.5;
        let Some((area, tip)) = self
            .hits
            .iter()
            .rev()
            .find(|h| h.key == self.hover && h.act.is_some())
            .and_then(|h| Some((h.area, h.act.as_ref()?.tip.clone()?)))
        else {
            return;
        };
        if self.held.is_some() || self.still {
            return;
        }
        self.rested += self.dt;
        if self.rested < WAIT {
            self.wake = self.wake.min(WAIT - self.rested);
            return;
        }
        let show = ((self.rested - WAIT) / 0.12).min(1.0);
        self.moving |= show < 1.0;
        let t = self.fonts.shape(&tip, theme::SMALL, self.scale, None, 1);
        let (w, h) = (t.w / self.scale + 14.0, 22.0);
        let x = area.center().0 - w * 0.5;
        let above = area.y > h + 10.0;
        let y = if above { area.y - h - 6.0 } else { area.bottom() + 6.0 };
        c.save();
        c.fade(show);
        let r = Rect::new(x.max(4.0), y, w, h);
        c.shadow(r, 7.0, 8.0, Color::BLACK.a(0.35), false);
        c.round(r, 7.0, Color::hex(0x24262A));
        c.text(&t, r.x + 7.0, r.y + 3.0, theme::INK, None);
        c.restore();
    }

    // ------------------------------------------------------------ painting

    fn snap(&self, r: Rect) -> Rect {
        let k = self.scale;
        let (x, y) = ((r.x * k).round() / k, (r.y * k).round() / k);
        Rect::new(x, y, (r.right() * k).round() / k - x, (r.bottom() * k).round() / k - y)
    }

    fn step(&mut self, mut s: Spring) -> Spring {
        if self.still {
            s.snap(s.to);
        } else {
            self.moving |= s.step(self.dt);
        }
        s
    }

    fn paint<'v>(&mut self, v: &'v View<M>, x: f32, y: f32, env: Env, c: &mut Canvas, later: &mut Vec<Later<'v, M>>) {
        if v.look.above {
            later.push(Later { view: v, x, y, env });
        } else {
            self.paint_box(v, x, y, env, c, later);
        }
    }

    fn paint_box<'v>(&mut self, v: &'v View<M>, x: f32, y: f32, mut env: Env, c: &mut Canvas, later: &mut Vec<Later<'v, M>>) {
        let Some(layout) = v.node.and_then(|n| self.tree.layout(n).ok()).copied() else { return };
        let name = v.key.unwrap_or(0);
        let look = &v.look;
        let mut area = Rect::new(x + layout.location.x, y + layout.location.y, layout.size.width, layout.size.height);
        let acts = v.act.is_some();
        let remembers = acts || look.glide || look.ease_height || look.enter != Enter::Still || v.scroll != Scroll::No;

        let (mut hover, mut press, mut born) = (0.0, 0.0, 1.0);
        if remembers {
            let frame = self.frame;
            let held = self.held.as_ref().is_some_and(|h| h.key == name);
            let over = self.hover == name && self.held.as_ref().is_none_or(|h| h.key == name);
            let m = self.mem.entry(name).or_insert_with(|| Mem::new(frame));
            m.seen = frame;
            m.hover.to = over as u8 as f32;
            m.press.to = (held && over) as u8 as f32;
            m.born.to = 1.0;
            let (h, p, b) = (m.hover, m.press, m.born);
            let (h, p) = (self.step(h), self.step(p));
            let b = if look.enter == Enter::Still { Spring { x: 1.0, ..b } } else { self.step(b) };
            if look.glide {
                area = self.slide(name, area, env.base);
            }
            let m = self.mem.get_mut(&name).expect("just added");
            (m.hover, m.press, m.born) = (h, p, b);
            (hover, press, born) = (h.x.clamp(0.0, 1.0), p.x, b.x.clamp(0.0, 1.0));
        }
        if !look.glide {
            area = self.snap(area);
        }

        let first = (c.insts.len(), c.points.len());
        let moved = born < 1.0 || press.abs() > 0.001 || look.fade < 1.0 || look.clip;
        if moved {
            c.save();
            c.fade(born * look.fade);
            match look.enter {
                Enter::Rise => c.translate(0.0, (1.0 - born) * 7.0),
                Enter::Pop => c.zoom(area.center().0, area.y, 0.94 + 0.06 * born),
                _ => {}
            }
            if look.squeeze != 1.0 {
                let (cx, cy) = area.center();
                c.zoom(cx, cy, 1.0 + (look.squeeze - 1.0) * press);
            }
        }

        self.paint_back(v, area, hover, c);
        if let Some(ink) = look.ink {
            env.ink = ink;
        }
        if let Some(ink) = look.hover_ink {
            env.ink = env.ink.mix(ink, hover);
        }
        if look.clip {
            c.clip(area, look.round[0]);
            env.clip = env.clip.intersect(area);
        }
        let pad = layout.padding;
        let inner = Rect::new(area.x + pad.left, area.y + pad.top, (area.w - pad.left - pad.right).max(0.0), (area.h - pad.top - pad.bottom).max(0.0));
        // Words wrap at the width they were measured with. The box itself may be up to
        // a pixel wider, because its edges sit on whole pixels.
        let inner = match v.body {
            Body::Words(_) => Rect { w: (layout.size.width - pad.left - pad.right).max(0.0), ..inner },
            _ => inner,
        };
        self.note(v, name, area, inner, env);
        self.paint_body(v, name, inner, hover, env, c);
        self.paint_kids(v, name, area, env, c, later);

        if moved {
            c.restore();
        }
        if self.focus == name && self.focus_by_keys && !matches!(v.body, Body::Field(_)) {
            c.ring(area.grow(2.5), look.round[0] + 2.5, 1.5, theme::ACCENT);
        }
        if matches!(look.enter, Enter::Pop | Enter::Fade) && (born > 0.99 || look.enter == Enter::Fade) && !self.still {
            let insts = c.insts[first.0..].iter().map(|i| {
                let mut i = *i;
                i.pts[0] = i.pts[0].saturating_sub(first.1 as u32);
                i
            });
            let slow = if look.enter == Enter::Pop { 0.20 } else { 0.15 };
            let picture = Some(Picture { insts: insts.collect(), points: c.points[first.1..].to_vec(), slow });
            if let Some(m) = self.mem.get_mut(&name) {
                m.picture = picture;
            }
        }
    }

    /// Moves a box towards its new place instead of jumping there.
    fn slide(&mut self, name: Key, area: Rect, base: (f32, f32)) -> Rect {
        let goal = [area.x - base.0, area.y - base.1, area.w, area.h];
        let mut s = self
            .mem
            .get(&name)
            .and_then(|m| m.glide)
            .unwrap_or_else(|| goal.map(|g| Spring::new(g, 0.30, 0.86)));
        for (s, g) in s.iter_mut().zip(goal) {
            s.to = g;
            *s = self.step(*s);
        }
        if let Some(m) = self.mem.get_mut(&name) {
            m.glide = Some(s);
        }
        Rect::new(s[0].x + base.0, s[1].x + base.1, s[2].x.max(0.0), s[3].x.max(0.0))
    }

    fn paint_back(&mut self, v: &View<M>, area: Rect, hover: f32, c: &mut Canvas) {
        let l = &v.look;
        if let Some((blur, down, strength)) = l.shadow {
            let below = Rect::new(area.x, area.y + down, area.w, area.h);
            c.shadow(below, l.round[0], blur, Color::BLACK.a(strength), false);
        }
        if let Some((tint, dark)) = l.lens {
            c.lens(area, l.round[0], tint, dark);
        }
        let fill = blend(l.fill, l.hover, hover);
        if fill.0[3] > 0.0 || l.fill_to.is_some() {
            c.round4(area, l.round, fill, l.fill_to, 0.0, Color::CLEAR);
        }
        if l.ring_w > 0.0 {
            // One real screen pixel, whatever the scale.
            c.round4(area, l.round, Color::CLEAR, None, l.ring_w / self.scale, l.ring);
        }
    }

    /// Remembers where a box is, for the mouse, the keyboard and screen readers.
    fn note(&mut self, v: &View<M>, name: Key, area: Rect, inner: Rect, env: Env) {
        let what = match &v.body {
            Body::Field(f) => What::Field { width: inner.w, ty: f.ty, secret: f.secret, enter_sends: f.enter_sends },
            Body::Words(Words { select: Some(order), text, marks, ty, .. }) => {
                What::Words { order: *order, text: text.clone(), marks: marks.clone(), ty: *ty }
            }
            _ => What::Box,
        };
        if v.act.is_none() && matches!(what, What::Box) {
            return;
        }
        let label = v.act.as_ref().and_then(|a| a.tip.clone()).or_else(|| match &v.body {
            Body::Field(f) => Some(f.hint.clone()),
            _ => first_words(v),
        });
        self.next.push(Hit { key: name, area, inner, clip: env.clip, act: v.act.clone(), what, label });
    }

    fn paint_body(&mut self, v: &View<M>, name: Key, area: Rect, hover: f32, env: Env, c: &mut Canvas) {
        match &v.body {
            Body::Box => {}
            Body::Words(w) => self.paint_words(w, name, area, env.ink, c),
            Body::Icon { pic, size, weight, progress, spin } => {
                let turn = if *spin {
                    self.moving = true;
                    (self.time as f32 * 5.0) % std::f32::consts::TAU
                } else {
                    0.0
                };
                let (cx, cy) = area.center();
                let half = size * 0.5;
                c.icon_turned(pic.get(), cx - half, cy - half, *size, *weight, env.ink, *progress, turn);
            }
            Body::Field(f) => self.paint_field(f, name, area, env, c),
            Body::Draw(f) => {
                let mut pen = Pen { canvas: c, fonts: &mut self.fonts, area, hover, time: self.time as f32 };
                f(&mut pen);
            }
        }
    }

    fn width_px(&self, w: f32) -> Option<f32> {
        Some((w * self.scale + 0.01).ceil())
    }

    /// How far each word of a growing text has arrived, 0 to 1.
    fn arrivals(&mut self, name: Key, count: usize) -> Vec<f32> {
        const GAP: f64 = 0.034;
        const TAKES: f64 = 0.24;
        if self.still {
            return Vec::new();
        }
        let (now, frame) = (self.time, self.frame);
        let m = self.mem.entry(name).or_insert_with(|| Mem::new(frame));
        m.seen = frame;
        m.words.truncate(count);
        while m.words.len() < count {
            // Words that come together still arrive one after the other.
            let after = m.words.last().map_or(now, |t| (t + GAP).max(now));
            m.words.push(after);
        }
        let shown: Vec<f32> = m.words.iter().map(|t| crate::spring::ease_out(((now - t) / TAKES) as f32)).collect();
        self.moving |= shown.last().is_some_and(|s| *s < 1.0);
        shown
    }

    fn paint_words(&mut self, w: &Words, name: Key, area: Rect, ink: Color, c: &mut Canvas) {
        let k = self.scale;
        let px = self.width_px(area.w);
        let t = self.fonts.shape_marked(&w.text, &w.marks, w.ty, k, px, w.lines, Fit::Wrap);
        for b in &t.boxes {
            if w.marks.get(b.mark as usize).is_some_and(|m| m.mono) {
                let r = Rect::new(area.x + b.x / k - 3.0, area.y + b.y / k + 1.0, b.w / k + 6.0, b.h / k - 2.0);
                c.round(r, 4.0, theme::LIFT);
            }
        }
        if let Some(order) = w.select {
            self.texts.insert(order, w.text.clone());
            if let Some((a, b)) = self.picked_part(order, w.text.len()) {
                for r in self.fonts.selection(&w.text, &w.marks, w.ty, k, px, a, b) {
                    let r = Rect::new(area.x + r[0] / k, area.y + r[1] / k, r[2] / k, r[3] / k);
                    c.round(r, 2.0, theme::ACCENT.a(0.38));
                }
            }
        }
        let shimmer = w.shimmer.then(|| {
            self.moving = true;
            let wide = t.w / k;
            let at = (self.time as f32 / 1.9).fract();
            Shimmer { center: area.x - 50.0 + (wide + 100.0) * at, width: 42.0, light: if ink.luma() < 0.5 { ink.a(ink.0[3] * 0.36) } else { Color::WHITE } }
        });
        let shown = if w.arrive { self.arrivals(name, w.text.split_whitespace().count()) } else { Vec::new() };
        c.text_toned(&t, area.x, area.y, ink, &w.tones, shimmer, &shown);
        if w.pen && !shown.is_empty() {
            self.paint_pen(&t, w.ty.line, name, area, &shown, ink, c);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_pen(&mut self, t: &Shaped, line: f32, name: Key, area: Rect, shown: &[f32], ink: Color, c: &mut Canvas) {
        const LEAVES: f64 = 0.30;
        const R: f32 = 3.4;
        let k = self.scale;
        let Some(m) = self.mem.get_mut(&name) else { return };
        // The last word needs a moment to settle. Only then the pen is lifted.
        let done = m.words.last().map_or(1.0, |t| (self.time - t - 0.10) / LEAVES).clamp(0.0, 1.0) as f32;
        if done >= 1.0 {
            return;
        }
        let Some(g) = t.glyphs.iter().rev().find(|g| shown.get(g.word as usize).is_none_or(|s| *s > 0.02)) else { return };
        let row = ((g.y + g.h * 0.5) / k / line).floor().max(0.0);
        let goal = [(g.x + g.w) / k + R + 3.5, (row + 0.54) * line];
        let mut at = m.caret;
        for (s, g) in at.iter_mut().zip(goal) {
            // A new line is begun, not travelled to.
            if s.x < 0.0 || (s.x - g).abs() > 60.0 {
                s.snap(g);
            }
            s.to = g;
            *s = self.step(*s);
        }
        self.mem.get_mut(&name).expect("just seen").caret = at;
        self.moving = true;
        let r = R * (1.0 - done);
        c.round(Rect::new(area.x + at[0].x - r, area.y + at[1].x - r, r * 2.0, r * 2.0), r, ink);
    }

    fn picked_part(&self, order: u64, len: usize) -> Option<(usize, usize)> {
        let p = self.picked?;
        let (a, b) = if p.anchor <= p.head { (p.anchor, p.head) } else { (p.head, p.anchor) };
        if order < a.0 || order > b.0 {
            return None;
        }
        let from = if order == a.0 { a.1 } else { 0 };
        let to = if order == b.0 { b.1 } else { len };
        (from < to).then_some((from, to))
    }

    fn paint_field(&mut self, f: &Field, name: Key, area: Rect, env: Env, c: &mut Canvas) {
        let k = self.scale;
        let px = self.width_px(area.w);
        let e = self.edits.entry(name).or_default();
        let text = shown(e, f.secret);
        let (range, caret, composing) = (e.range(), e.caret(), e.composing());
        let pos = |n: usize| if f.secret { e.text()[..n].chars().count() * BULLET.len() } else { n };
        let (range, caret) = ((pos(range.0), pos(range.1)), pos(caret));
        let focused = self.focus == name;

        if text.is_empty() {
            let t = self.fonts.shape(&f.hint, f.ty, k, px, 1);
            c.text(&t, area.x, area.y, env.ink.a(env.ink.0[3] * 0.42), None);
        }
        for r in self.fonts.selection(&text, &[], f.ty, k, px, range.0, range.1) {
            let r = Rect::new(area.x + r[0] / k, area.y + r[1] / k, r[2] / k, r[3] / k);
            c.round(r, 2.0, theme::ACCENT.a(if focused { 0.42 } else { 0.18 }));
        }
        if let Some((a, b)) = composing {
            for r in self.fonts.selection(&text, &[], f.ty, k, px, a, b) {
                c.round(Rect::new(area.x + r[0] / k, area.y + (r[1] + r[3]) / k - 2.0, r[2] / k, 1.0), 0.0, theme::INK2);
            }
        }
        let t = self.fonts.shape(&text, f.ty, k, px, 0);
        c.text(&t, area.x, area.y, env.ink, None);
        if focused {
            self.paint_caret(&text, f.ty, name, area, caret, range.0 == range.1, env, c);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_caret(&mut self, text: &str, ty: Type, name: Key, area: Rect, at: usize, alone: bool, env: Env, c: &mut Canvas) {
        const BLINK: f64 = 0.53;
        let k = self.scale;
        let px = self.width_px(area.w);
        let (cx, cy, _) = self.fonts.caret(text, ty, k, px, at);
        let frame = self.frame;
        let mut s = self.mem.entry(name).or_insert_with(|| Mem::new(frame)).caret;
        let goal = [cx / k, cy / k];
        for (s, g) in s.iter_mut().zip(goal) {
            if s.x < 0.0 || self.still {
                s.snap(g);
            }
            s.to = g;
            *s = self.step(*s);
        }
        self.mem.get_mut(&name).expect("just added").caret = s;
        let tall = ty.size * 1.24;
        let bar = Rect::new(area.x + s[0].x - 0.75, area.y + s[1].x + (ty.line - tall) * 0.5, 1.5, tall);
        self.caret_area = Rect::new(area.x + goal[0], area.y + goal[1], 1.0, ty.line);
        if self.follow_caret && env.scroller != 0 {
            self.follow_caret = false;
            self.bring_into_view(env.scroller, env.clip);
        }
        let phase = (self.time - self.caret_since) % (2.0 * BLINK);
        if self.still || !alone || phase < BLINK {
            c.round(bar, 0.75, env.ink);
        }
        if !self.still {
            self.wake = self.wake.min((BLINK - phase % BLINK) as f32 + 0.005);
        }
    }

    fn bring_into_view(&mut self, scroller: Key, window: Rect) {
        let caret = self.caret_area;
        if let Some(m) = self.mem.get_mut(&scroller) {
            let up = window.y - caret.y;
            let down = caret.bottom() - window.bottom();
            if up > 0.5 {
                m.scroll.to = (m.scroll.to - up).max(0.0);
            } else if down > 0.5 {
                m.scroll.to += down;
            }
            self.moving = true;
        }
    }

    fn paint_kids<'v>(&mut self, v: &'v View<M>, name: Key, area: Rect, mut env: Env, c: &mut Canvas, later: &mut Vec<Later<'v, M>>) {
        if v.look.ease_height && !v.kids.is_empty() {
            let ends = v.kids.iter().filter_map(|k| self.tree.layout(k.node?).ok()).map(|l| l.location.y + l.size.height);
            let tall = ends.fold(0.0, f32::max) + bottom_pad(v);
            self.ease_height(name, tall);
        }
        if v.scroll == Scroll::No {
            for k in &v.kids {
                self.paint(k, area.x, area.y, env, c, later);
            }
            return;
        }

        let tall = v.kids.first().and_then(|k| k.node).and_then(|n| self.tree.layout(n).ok()).map_or(0.0, |l| l.size.height);
        let max = (tall - area.h).max(0.0);
        let shift = self.scrolled(name, max, v.scroll == Scroll::FollowEnd);
        self.next.push(Hit { key: name, area, inner: area, clip: env.clip, act: None, what: What::Scroll, label: None });
        env.base = (area.x, area.y - shift);
        env.scroller = name;
        for k in &v.kids {
            self.paint(k, area.x, area.y - shift, env, c, later);
        }
        if max > 0.5 {
            self.paint_scrollbar(name, area, tall, shift, max, env, c);
        }
    }

    fn ease_height(&mut self, name: Key, tall: f32) {
        let old = self.mem.get(&name).and_then(|m| m.height);
        let mut s = old.unwrap_or_else(|| Spring::new(tall, 0.30, 0.9));
        s.to = tall;
        s = self.step(s);
        if let Some(m) = self.mem.get_mut(&name) {
            m.height = Some(s);
        }
        if old.is_none() {
            self.moving = true;
        }
    }

    fn scrolled(&mut self, name: Key, max: f32, follow: bool) -> f32 {
        let frame = self.frame;
        let m = self.mem.entry(name).or_insert_with(|| Mem::new(frame));
        m.seen = frame;
        let first = m.scroll_max == 0.0 && m.scroll.x == 0.0;
        if follow && m.follow {
            m.scroll.to = max;
            if first {
                m.scroll.snap(max);
            }
        }
        m.scroll.to = m.scroll.to.clamp(0.0, max);
        m.scroll_max = max;
        let s = m.scroll;
        let s = self.step(s);
        let m = self.mem.get_mut(&name).expect("just added");
        m.scroll = s;
        // Whole pixels keep the words sharp while they move.
        (s.x.clamp(0.0, max) * self.scale).round() / self.scale
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_scrollbar(&mut self, name: Key, area: Rect, tall: f32, shift: f32, max: f32, env: Env, c: &mut Canvas) {
        let grab = key((name, "bar"));
        let holding = self.held.as_ref().is_some_and(|h| h.key == grab);
        let near = self.mouse.is_some_and(|(x, y)| area.contains(x, y) && x > area.right() - 14.0);
        let dt = self.dt;
        let Some(m) = self.mem.get_mut(&name) else { return };
        if holding || near || !m.scroll.done() {
            m.bar = 1.2;
        }
        let show = (m.bar / 0.3).clamp(0.0, 1.0);
        if m.bar > 0.0 {
            m.bar -= dt;
            self.moving = true;
        }
        let size = (area.h / tall * area.h).clamp(28.0, area.h);
        let travel = area.h - size - 6.0;
        let top = area.y + 3.0 + travel * shift / max;
        let wide = if near || holding { 6.0 } else { 4.0 };
        let r = Rect::new(area.right() - wide - 3.0, top, wide, size);
        if show > 0.0 {
            c.round(r, wide * 0.5, Color::WHITE.a(0.26 * show));
        }
        let act = Act { pointer: Pointer::Arrow, block: true, ..Act::default() };
        self.next.push(Hit {
            key: grab,
            area: Rect::new(area.right() - 12.0, top, 12.0, size),
            inner: r,
            clip: env.clip,
            act: Some(Rc::new(act)),
            what: What::Thumb { scroll: name, travel: travel.max(1.0) },
            label: None,
        });
    }

    // -------------------------------------------------------------- events

    fn set_focus(&mut self, name: Key, by_keys: bool) {
        if self.focus != name {
            self.focus = name;
            if let Some(m) = self.mem.get_mut(&name) {
                m.caret[0].x = -1.0;
                m.caret[1].x = -1.0;
            }
        }
        self.focus_by_keys = by_keys;
        self.show_caret();
    }

    fn show_caret(&mut self) {
        self.caret_since = self.time;
        self.follow_caret = true;
        self.moving = true;
    }

    /// Handles one event and says what it meant.
    pub fn event(&mut self, e: Event) -> Reply<M> {
        let mut r = Reply::default();
        match e {
            Event::Move { x, y } => self.on_move(x, y, &mut r),
            Event::Leave => {
                self.mouse = None;
                self.moving = true;
            }
            Event::Down { x, y, clicks, shift } => self.on_down(x, y, clicks, shift, &mut r),
            Event::Up { x, y } => self.on_up(x, y, &mut r),
            Event::Alt { x, y } => {
                self.mouse = Some((x, y));
                if let Some(m) = self.at(x, y).and_then(|h| h.act.as_ref()?.alt.clone()) {
                    r.messages.push(m);
                    r.used = true;
                }
            }
            Event::Wheel { x, y, dy } => self.on_wheel(x, y, dy, &mut r),
            Event::Press(nav, mods) => self.on_key(nav, mods, &mut r),
            Event::Type(s) | Event::Paste(s) => self.change_text(&mut r, |e| e.insert(&s)),
            Event::Compose { text, caret } => self.change_text(&mut r, |e| {
                if text.is_empty() { e.stop_composing() } else { e.compose(&text, caret) }
            }),
        }
        self.moving |= r.used;
        r
    }

    fn change_text(&mut self, r: &mut Reply<M>, f: impl FnOnce(&mut Edit)) {
        let focus = self.focus;
        if !self.typing() {
            return;
        }
        let Some(e) = self.edits.get_mut(&focus) else { return };
        let before = e.text().to_owned();
        f(e);
        if e.text() != before
            && let Some(m) = self.hit(focus).and_then(|h| h.act.as_ref()?.change.clone())
        {
            r.messages.push(m);
        }
        r.used = true;
        self.show_caret();
    }

    fn hit(&self, key: Key) -> Option<&Hit<M>> {
        self.hits.iter().rev().find(|h| h.key == key && !matches!(h.what, What::Scroll))
    }

    fn text_spot(&mut self, key: Key, x: f32, y: f32) -> Option<usize> {
        let h = self.hits.iter().rev().find(|h| h.key == key && !matches!(h.what, What::Scroll))?;
        let (area, what) = (h.inner, h.what.clone());
        let k = self.scale;
        let px = self.width_px(area.w);
        let (tx, ty_) = ((x - area.x) * k, (y - area.y) * k);
        match what {
            What::Field { ty, secret, .. } => {
                let e = self.edits.get(&key)?;
                let at = self.fonts.hit(&shown(e, secret), &[], ty, k, px, tx, ty_);
                Some(if secret {
                    let n = at / BULLET.len();
                    e.text().char_indices().nth(n).map_or(e.text().len(), |(i, _)| i)
                } else {
                    at
                })
            }
            What::Words { text, marks, ty, .. } => {
                if ty_ < 0.0 {
                    return Some(0);
                }
                Some(self.fonts.hit(&text, &marks, ty, k, px, tx, ty_))
            }
            _ => None,
        }
    }

    fn on_move(&mut self, x: f32, y: f32, r: &mut Reply<M>) {
        if self.mouse != Some((x, y)) {
            self.rested = 0.0;
        }
        self.mouse = Some((x, y));
        let over = self.at(x, y).map_or(0, |h| h.key);
        if over != self.hover {
            self.hover = over;
            self.moving = true;
        }
        r.used = over != 0;
        let Some(held) = &self.held else { return };
        let (key, area, start, from) = (held.key, held.area, held.start, held.from);
        r.used = true;
        let Some(hit) = self.hit(key) else { return };
        match hit.what.clone() {
            What::Thumb { scroll, travel } => {
                if let Some(m) = self.mem.get_mut(&scroll) {
                    let to = (from + (y - start.1) / travel * m.scroll_max).clamp(0.0, m.scroll_max);
                    m.scroll.snap(to);
                    m.follow = to >= m.scroll_max - 4.0;
                    self.moving = true;
                }
            }
            What::Field { .. } => {
                if let Some(at) = self.text_spot(key, x, y)
                    && let Some(e) = self.edits.get_mut(&key)
                {
                    e.place(at, true);
                    self.show_caret();
                }
            }
            What::Words { .. } => self.pick_to(x, y),
            _ => {
                if let Some(f) = hit.act.as_ref().and_then(|a| a.drag.clone()) {
                    r.messages.push(f(((x - area.x) / area.w).clamp(0.0, 1.0), ((y - area.y) / area.h).clamp(0.0, 1.0)));
                }
            }
        }
    }

    /// Extends the selection to the words nearest to the mouse.
    fn pick_to(&mut self, x: f32, y: f32) {
        let near = self
            .hits
            .iter()
            .filter(|h| matches!(h.what, What::Words { .. }))
            .min_by(|a, b| away(a.area, y).total_cmp(&away(b.area, y)))
            .and_then(|h| match &h.what {
                What::Words { order, .. } => Some((h.key, *order)),
                _ => None,
            });
        if let Some((key, order)) = near
            && let Some(at) = self.text_spot(key, x, y)
            && let Some(p) = &mut self.picked
        {
            p.head = (order, at);
            self.moving = true;
        }
    }

    fn on_down(&mut self, x: f32, y: f32, clicks: u8, shift: bool, r: &mut Reply<M>) {
        self.mouse = Some((x, y));
        self.rested = 0.0;
        self.picked = None;
        self.moving = true;
        for h in self.hits.iter().rev() {
            if let Some(m) = h.act.as_ref().and_then(|a| a.outside.clone())
                && !h.area.contains(x, y)
            {
                r.messages.push(m);
                r.used = true;
            }
        }
        let Some(h) = self.at(x, y) else {
            self.focus = 0;
            return;
        };
        let (key, area, what, act) = (h.key, h.area, h.what.clone(), h.act.clone());
        r.used = true;
        self.hover = key;
        let mut from = 0.0;
        match &what {
            What::Field { .. } => {
                self.set_focus(key, false);
                if let Some(at) = self.text_spot(key, x, y)
                    && let Some(e) = self.edits.get_mut(&key)
                {
                    match clicks {
                        0 | 1 => e.place(at, shift),
                        2 => e.select_word(at),
                        _ => e.select_line(at),
                    }
                }
            }
            What::Words { order, text, .. } => {
                self.focus = 0;
                if let Some(at) = self.text_spot(key, x, y) {
                    let (a, b) = match clicks {
                        0 | 1 => (at, at),
                        2 => word_at(text, at),
                        _ => (0, text.len()),
                    };
                    self.texts.insert(*order, text.clone());
                    self.picked = Some(Picked { anchor: (*order, a), head: (*order, b) });
                }
            }
            What::Thumb { scroll, .. } => from = self.mem.get(scroll).map_or(0.0, |m| m.scroll.x),
            _ => {
                if !act.as_ref().is_some_and(|a| a.block && a.press.is_none()) {
                    self.focus = if self.typing() && act.as_ref().is_some_and(|a| a.press.is_some()) { self.focus } else { 0 };
                }
            }
        }
        self.held = Some(Held { key, area, start: (x, y), from });
        if let Some(f) = act.and_then(|a| a.drag.clone()) {
            r.messages.push(f(((x - area.x) / area.w).clamp(0.0, 1.0), ((y - area.y) / area.h).clamp(0.0, 1.0)));
        }
    }

    fn on_up(&mut self, x: f32, y: f32, r: &mut Reply<M>) {
        self.mouse = Some((x, y));
        self.moving = true;
        let Some(held) = self.held.take() else { return };
        r.used = true;
        if self.picked.is_some_and(|p| p.anchor == p.head) {
            self.picked = None;
        }
        let Some(h) = self.at(x, y).filter(|h| h.key == held.key) else { return };
        let Some(act) = h.act.clone() else { return };
        if let (What::Words { marks, .. }, Some(f)) = (h.what.clone(), &act.link)
            && self.picked.is_none()
            && let Some(at) = self.text_spot(held.key, x, y)
            && let Some(m) = marks.iter().find(|m| m.link > 0 && at >= m.from && at <= m.to)
        {
            r.messages.push(f(m.link));
            return;
        }
        r.messages.extend(act.press.clone());
    }

    fn on_wheel(&mut self, x: f32, y: f32, dy: f32, r: &mut Reply<M>) {
        self.mouse = Some((x, y));
        let inside: Vec<Key> = self
            .hits
            .iter()
            .rev()
            .filter(|h| matches!(h.what, What::Scroll) && h.area.contains(x, y) && h.clip.contains(x, y))
            .map(|h| h.key)
            .collect();
        // The innermost list that can still move takes it.
        for k in inside {
            let Some(m) = self.mem.get_mut(&k) else { continue };
            let to = (m.scroll.to + dy).clamp(0.0, m.scroll_max);
            if (to - m.scroll.to).abs() > 0.01 {
                m.scroll.to = to;
                m.follow = to >= m.scroll_max - 4.0;
                m.bar = 1.2;
                r.used = true;
                self.moving = true;
                return;
            }
        }
    }

    fn on_key(&mut self, nav: Nav, mods: Mods, r: &mut Reply<M>) {
        if nav == Nav::Tab && !mods.ctrl && !mods.alt {
            self.next_focus(mods.shift);
            r.used = true;
            return;
        }
        if self.typing() {
            self.on_edit_key(nav, mods, r);
            return;
        }
        match nav {
            Nav::Letter('c') if mods.ctrl => {
                r.copy = self.picked_text();
                r.used = r.copy.is_some();
            }
            Nav::Enter | Nav::Letter(' ') if self.focus != 0 => {
                if let Some(m) = self.hit(self.focus).and_then(|h| h.act.as_ref()?.press.clone()) {
                    r.messages.push(m);
                    r.used = true;
                }
            }
            _ => {}
        }
    }

    fn picked_text(&self) -> Option<String> {
        let parts: Vec<&str> = self
            .texts
            .iter()
            .filter_map(|(order, text)| self.picked_part(*order, text.len()).and_then(|(a, b)| text.get(a..b)))
            .collect();
        (!parts.is_empty()).then(|| parts.join("\n"))
    }

    fn next_focus(&mut self, back: bool) {
        let able: Vec<Key> = self
            .hits
            .iter()
            .filter(|h| matches!(h.what, What::Field { .. }) || h.act.as_ref().is_some_and(|a| a.press.is_some()))
            .map(|h| h.key)
            .collect();
        if able.is_empty() {
            return;
        }
        let n = able.len();
        let to = match able.iter().position(|k| *k == self.focus) {
            Some(i) if back => (i + n - 1) % n,
            Some(i) => (i + 1) % n,
            None if back => n - 1,
            None => 0,
        };
        self.set_focus(able[to], true);
    }

    fn on_edit_key(&mut self, nav: Nav, mods: Mods, r: &mut Reply<M>) {
        let focus = self.focus;
        let Some(hit) = self.hit(focus) else { return };
        let (act, what) = (hit.act.clone(), hit.what.clone());
        let What::Field { width, ty, secret, enter_sends } = what else { return };
        let (ctrl, shift) = (mods.ctrl, mods.shift);
        let far = if ctrl { Step::Word } else { Step::Letter };
        r.used = true;
        match nav {
            Nav::Enter if enter_sends != (shift || ctrl) => {
                if let Some(m) = act.and_then(|a| a.submit.clone()) {
                    r.messages.push(m);
                }
            }
            Nav::Enter => self.change_text(r, |e| e.insert("\n")),
            Nav::Back => self.change_text(r, |e| e.delete(true, far)),
            Nav::Delete => self.change_text(r, |e| e.delete(false, far)),
            Nav::Left => self.change_text(r, |e| e.go(true, far, shift)),
            Nav::Right => self.change_text(r, |e| e.go(false, far, shift)),
            Nav::Home => self.change_text(r, |e| e.go(true, if ctrl { Step::All } else { Step::Line }, shift)),
            Nav::End => self.change_text(r, |e| e.go(false, if ctrl { Step::All } else { Step::Line }, shift)),
            Nav::Up | Nav::Down if !secret => r.used = self.up_down(nav == Nav::Up, width, ty, shift),
            Nav::Letter(l) if ctrl && !mods.alt => match l {
                'a' => self.change_text(r, |e| e.select_all()),
                'z' if !shift => self.change_text(r, |e| _ = e.undo()),
                'z' | 'y' => self.change_text(r, |e| _ = e.redo()),
                'c' | 'x' if !secret => {
                    let e = self.edits.entry(focus).or_default();
                    let words = e.selected().to_owned();
                    if words.is_empty() {
                        r.copy = self.picked_text();
                    } else {
                        r.copy = Some(words);
                        if l == 'x' {
                            self.change_text(r, |e| e.delete(true, Step::Letter));
                        }
                    }
                }
                'v' => r.wants_paste = true,
                _ => r.used = false,
            },
            _ => r.used = false,
        }
    }

    /// Moves the caret one line. False when there is no such line.
    fn up_down(&mut self, up: bool, width: f32, ty: Type, extend: bool) -> bool {
        let focus = self.focus;
        let k = self.scale;
        let px = self.width_px(width);
        let Some(e) = self.edits.get(&focus) else { return false };
        let (text, at, goal) = (e.text().to_owned(), e.caret(), e.goal);
        let (x, y, h) = self.fonts.caret(&text, ty, k, px, at);
        let goal = goal.unwrap_or(x);
        let to_y = if up { y - h * 0.5 } else { y + h * 1.5 };
        let tall = self.fonts.shape(&text, ty, k, px, 0).h;
        if to_y < 0.0 || to_y > tall {
            return false;
        }
        let to = self.fonts.hit(&text, &[], ty, k, px, goal, to_y);
        if let Some(e) = self.edits.get_mut(&focus) {
            e.place(to, extend);
            e.goal = Some(goal);
        }
        self.show_caret();
        true
    }
}

// ----------------------------------------------------------------- helpers

fn measure(fonts: &mut Fonts, scale: f32, l: &Leaf, known: Size<Option<f32>>, room: Size<AvailableSpace>) -> Size<f32> {
    if let Size { width: Some(width), height: Some(height) } = known {
        return Size { width: width.max(0.0), height: height.max(0.0) };
    }
    let narrow = known.width.is_none() && room.width == AvailableSpace::MinContent;
    if narrow && l.lines == 1 {
        return Size { width: 0.0, height: known.height.unwrap_or(l.ty.line) };
    }
    // Padding can ask for more than there is, which leaves less than nothing for words.
    let width = known.width.or(match room.width {
        AvailableSpace::Definite(w) => Some(w),
        _ => None,
    });
    let width = width.map(|w| w.max(0.0));
    let (px, fit) = if narrow { (Some(0.0), Fit::Words) } else { (width.map(|w| (w * scale + 0.01).ceil()), Fit::Wrap) };
    let s = fonts.shape_marked(&l.text, &l.marks, l.ty, scale, px, l.lines, fit);
    Size { width: known.width.unwrap_or(s.w.ceil() / scale).max(0.0), height: known.height.unwrap_or(s.h / scale).max(0.0) }
}

/// The hover colour laid over the fill.
fn blend(fill: Color, hover: Color, t: f32) -> Color {
    if hover.0[3] == 0.0 || t <= 0.0 {
        return fill;
    }
    if fill.0[3] == 0.0 {
        return hover.a(hover.0[3] * t);
    }
    fill.mix(hover, t)
}

fn shown(e: &Edit, secret: bool) -> String {
    if secret { BULLET.repeat(e.text().chars().count()) } else { e.text().to_owned() }
}

fn first_words<M>(v: &View<M>) -> Option<Rc<str>> {
    if let Body::Words(w) = &v.body {
        return Some(w.text.clone());
    }
    v.kids.iter().find_map(first_words)
}

fn bottom_pad<M>(v: &View<M>) -> f32 {
    v.style.padding.bottom.into_raw().value()
}

fn away(r: Rect, y: f32) -> f32 {
    if y < r.y { r.y - y } else { (y - r.bottom()).max(0.0) }
}

fn word_at(text: &str, at: usize) -> (usize, usize) {
    let mut e = Edit::default();
    e.set(text);
    e.select_word(at);
    e.range()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::*;
    use crate::view::*;

    #[derive(Clone, Debug, PartialEq)]
    enum Msg {
        Save,
        Cancel,
        Send,
        Typed,
        Close,
        Volume(u8),
        Open(u16),
    }

    struct Rig {
        ui: Ui<Msg>,
        canvas: Canvas,
    }

    impl Rig {
        fn new() -> Rig {
            Rig { ui: Ui::new(), canvas: Canvas::new(1.25) }
        }
        fn frame(&mut self, v: View<Msg>, w: f32, h: f32) {
            self.canvas.clear(1.25);
            self.ui.begin(1.25, 0.016);
            let l = self.ui.lay(v, Some(w), Some(h));
            self.ui.draw(&l, 0.0, 0.0, &mut self.canvas);
            self.ui.end(&mut self.canvas);
        }
        fn find(&self, label: &str) -> Rect {
            let all = self.ui.readable();
            all.iter().find(|r| r.label == label).unwrap_or_else(|| panic!("no {label} in {all:?}")).area
        }
        fn click(&mut self, x: f32, y: f32) -> Vec<Msg> {
            let mut m = self.ui.event(Event::Down { x, y, clicks: 1, shift: false }).messages;
            m.extend(self.ui.event(Event::Up { x, y }).messages);
            m
        }
        fn key(&mut self, n: Nav) -> Reply<Msg> {
            self.ui.event(Event::Press(n, Mods::default()))
        }
    }

    #[test]
    fn rows_grids_and_leftover_space() {
        let mut r = Rig::new();
        r.frame(
            col([
                row([line("Save", BODY).press(Msg::Save), space(), line("Cancel", BODY).press(Msg::Cancel)]).pad(10.0),
                grid(&[Track::Px(80.0), Track::Part(1.0), Track::Part(1.0)], [
                    line("a", BODY).press(Msg::Save),
                    line("b", BODY).press(Msg::Save),
                    line("c", BODY).press(Msg::Save),
                ]),
            ]),
            400.0,
            300.0,
        );
        // Within one real pixel, because edges are rounded to the screen's pixels.
        assert!((r.find("Save").x - 10.0).abs() < 0.8);
        assert!((r.find("Cancel").right() - 390.0).abs() < 1.0);
        assert!((r.find("b").x - 80.0).abs() < 0.8);
        assert!((r.find("c").x - 240.0).abs() < 1.0);
    }

    #[test]
    fn long_words_shrink_and_short_ones_stay() {
        let mut r = Rig::new();
        let long = "A very long file name that can not possibly fit in this small place.xlsx";
        r.frame(row([line(long, BODY).press(Msg::Save), line("9 KB", BODY).keep_size().press(Msg::Cancel)]).gap(8.0), 160.0, 40.0);
        let (a, b) = (r.find(long), r.find("9 KB"));
        assert!(a.right() <= b.x && b.right() <= 160.5, "{a:?} {b:?}");
        assert!(b.w > 20.0);
    }

    #[test]
    fn press_happens_only_when_released_on_the_same_thing() {
        let mut r = Rig::new();
        let v = || row([line("Save", BODY).pad(8.0).press(Msg::Save), line("Cancel", BODY).pad(8.0).press(Msg::Cancel)]);
        r.frame(v(), 200.0, 40.0);
        let (sx, sy) = r.find("Save").center();
        let (cx, cy) = r.find("Cancel").center();
        assert_eq!(r.click(sx, sy), [Msg::Save]);
        r.ui.event(Event::Down { x: sx, y: sy, clicks: 1, shift: false });
        assert!(r.ui.event(Event::Up { x: cx, y: cy }).messages.is_empty());
    }

    #[test]
    fn menu_on_top_takes_the_click_and_closes_when_clicked_outside() {
        let mut r = Rig::new();
        let v = || {
            pile([
                line("Under", BODY).size(300.0, 200.0).press(Msg::Save),
                col([line("Choice", BODY).press(Msg::Send)])
                    .size(100.0, 60.0)
                    .at(Some(20.0), None, None, Some(20.0))
                    .above()
                    .outside(Msg::Close),
            ])
        };
        r.frame(v(), 300.0, 200.0);
        assert_eq!(r.click(30.0, 30.0), [Msg::Send]);
        assert_eq!(r.click(60.0, 70.0), [], "the empty part of the menu stops the click");
        assert_eq!(r.click(250.0, 150.0), [Msg::Close, Msg::Save]);
    }

    #[test]
    fn typing_sending_and_new_lines() {
        let mut r = Rig::new();
        let v = || field("box", "Ask Glider", BODY).submit(Msg::Send).change(Msg::Typed);
        r.frame(v(), 200.0, 80.0);
        assert!(!r.ui.event(Event::Type("x".into())).used, "nothing is focused yet");
        r.ui.focus("box");
        assert_eq!(r.ui.event(Event::Type("hi".into())).messages, [Msg::Typed]);
        assert_eq!(r.key(Nav::Enter).messages, [Msg::Send]);
        let with_shift = Mods { shift: true, ..Mods::default() };
        assert_eq!(r.ui.event(Event::Press(Nav::Enter, with_shift)).messages, [Msg::Typed]);
        r.ui.event(Event::Type("there".into()));
        assert_eq!(r.ui.edit("box").text(), "hi\nthere");
        r.frame(v(), 200.0, 80.0);
        assert!(r.key(Nav::Up).used);
        assert_eq!(r.ui.edit("box").caret(), 2);
        assert!(!r.key(Nav::Up).used, "already on the first line");
        let ctrl = Mods { ctrl: true, ..Mods::default() };
        r.ui.event(Event::Press(Nav::Letter('a'), ctrl));
        assert_eq!(r.ui.event(Event::Press(Nav::Letter('x'), ctrl)).copy.as_deref(), Some("hi\nthere"));
        assert!(r.ui.edit("box").is_empty());
        assert!(r.ui.event(Event::Press(Nav::Letter('v'), ctrl)).wants_paste);
    }

    #[test]
    fn padding_moves_the_words_and_the_caret_with_them() {
        let mut r = Rig::new();
        r.ui.edit("box").set("wwww");
        let v = || field("box", "", BODY).pad4(12.0, 0.0, 12.0, 30.0);
        r.frame(v(), 200.0, 42.0);
        let first = r.canvas.insts.iter().find(|i| i.params[0] == 2.0).expect("a letter");
        assert!(first.shape[0] >= 30.0 * 1.25 - 1.0 && first.shape[1] >= 12.0 * 1.25 - 1.0, "{:?}", first.shape);
        let quarter = r.ui.fonts.shape("w", BODY, 1.25, None, 0).w / 1.25;
        r.click(30.0 + quarter * 2.1, 20.0);
        assert_eq!(r.ui.edit("box").caret(), 2);
    }

    #[test]
    fn a_click_puts_the_caret_between_letters() {
        let mut r = Rig::new();
        let v = || field("box", "", BODY);
        r.ui.edit("box").set("wwww");
        r.frame(v(), 200.0, 40.0);
        let quarter = r.ui.fonts.shape("w", BODY, 1.25, None, 0).w / 1.25;
        r.click(quarter * 2.1, 8.0);
        assert_eq!(r.ui.edit("box").caret(), 2);
    }

    #[test]
    fn secret_text_is_never_painted_or_copied() {
        let mut r = Rig::new();
        r.ui.edit("key").set("sk-ant-123");
        r.frame(field("key", "Paste your key", BODY).secret(), 200.0, 40.0);
        r.ui.focus("key");
        let ctrl = Mods { ctrl: true, ..Mods::default() };
        r.ui.event(Event::Press(Nav::Letter('a'), ctrl));
        assert_eq!(r.ui.event(Event::Press(Nav::Letter('c'), ctrl)).copy, None);
        r.frame(field("key", "Paste your key", BODY).secret(), 200.0, 40.0);
        let bullets = r.canvas.insts.iter().filter(|i| i.params[0] == 2.0).count();
        assert_eq!(bullets, 10, "ten equal dots");
    }

    #[test]
    fn long_lists_scroll_and_follow_the_newest_line() {
        let mut r = Rig::new();
        let list = |n: usize| scroll_to_end("chat", col((0..n).map(|i| line(format!("row {i}"), BODY).h(20.0).press(Msg::Open(i as u16)))));
        r.frame(list(20), 200.0, 100.0);
        assert!((r.find("row 19").bottom() - 100.0).abs() < 1.0, "starts at the end");
        r.ui.event(Event::Wheel { x: 50.0, y: 50.0, dy: -80.0 });
        for _ in 0..60 {
            r.frame(list(20), 200.0, 100.0);
        }
        assert!((r.find("row 15").bottom() - 100.0).abs() < 1.0, "{:?}", r.find("row 15"));
        for _ in 0..30 {
            r.frame(list(21), 200.0, 100.0);
        }
        assert!((r.find("row 15").bottom() - 100.0).abs() < 1.0, "reading older lines is not disturbed");
        r.ui.event(Event::Wheel { x: 50.0, y: 50.0, dy: 500.0 });
        for _ in 0..60 {
            r.frame(list(22), 200.0, 100.0);
        }
        assert!((r.find("row 21").bottom() - 100.0).abs() < 1.0);
    }

    #[test]
    fn sliders_follow_the_mouse() {
        let mut r = Rig::new();
        r.frame(row([gap::<Msg>(20.0).w(100.0).drag(|x, _| Msg::Volume((x * 100.0).round() as u8))]), 200.0, 40.0);
        assert_eq!(r.ui.event(Event::Down { x: 25.0, y: 10.0, clicks: 1, shift: false }).messages, [Msg::Volume(25)]);
        assert_eq!(r.ui.event(Event::Move { x: 500.0, y: 90.0 }).messages, [Msg::Volume(100)]);
        r.ui.event(Event::Up { x: 500.0, y: 90.0 });
        assert!(r.ui.event(Event::Move { x: 30.0, y: 10.0 }).messages.is_empty());
    }

    #[test]
    fn words_can_be_selected_across_paragraphs_and_links_open() {
        let mut r = Rig::new();
        let text = "See the report now";
        let marks: Rc<[Mark]> = Rc::from([Mark { from: 8, to: 14, link: 3, ..Mark::default() }]);
        let v = || {
            col([
                words("First line", BODY).select(1),
                marked(text, marks.clone(), Rc::from([]), BODY).select(2).links(Msg::Open),
            ])
        };
        r.frame(v(), 300.0, 60.0);
        r.ui.event(Event::Down { x: 0.0, y: 5.0, clicks: 1, shift: false });
        r.ui.event(Event::Move { x: 290.0, y: 27.0 });
        r.ui.event(Event::Up { x: 290.0, y: 27.0 });
        let ctrl = Mods { ctrl: true, ..Mods::default() };
        assert_eq!(r.ui.event(Event::Press(Nav::Letter('c'), ctrl)).copy.as_deref(), Some("First line\nSee the report now"));
        r.frame(v(), 300.0, 60.0);
        let before = r.ui.fonts.shape("See the re", BODY, 1.25, None, 0).w / 1.25;
        assert_eq!(r.click(before, 27.0), [Msg::Open(3)]);
    }

    #[test]
    fn everything_comes_to_rest() {
        let mut r = Rig::new();
        let v = |on: bool| {
            let mut kids = vec![
                gap::<Msg>(30.0).name("light").glide().fill(LIFT).at(Some(0.0), None, None, Some(if on { 100.0 } else { 0.0 })),
                line("Save", BODY).press(Msg::Save).hover(LIFT).squeeze(0.96),
            ];
            if on {
                kids.push(col([line("Menu", BODY)]).name("menu").enter(Enter::Pop).above());
            }
            pile(kids)
        };
        for n in 0..240 {
            r.frame(v((60..120).contains(&n)), 200.0, 60.0);
        }
        assert!(!r.ui.moving(), "a still screen must not ask for more frames");
        assert_eq!(r.ui.wake(), None);
        assert!(r.ui.ghosts.is_empty());
    }

    #[test]
    fn keyboard_reaches_every_button() {
        let mut r = Rig::new();
        r.frame(row([line("Save", BODY).press(Msg::Save), field("f", "Name", BODY).w(50.0), line("Cancel", BODY).press(Msg::Cancel)]), 300.0, 40.0);
        r.key(Nav::Tab);
        assert_eq!(r.key(Nav::Enter).messages, [Msg::Save]);
        r.key(Nav::Tab);
        assert!(r.ui.is_focused("f"));
        r.key(Nav::Tab);
        assert_eq!(r.key(Nav::Letter(' ')).messages, [Msg::Cancel]);
    }
}
