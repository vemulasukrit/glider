//! Glider draws. A model writes a picture as SVG, which is what models are best
//! at, and this turns it into something drawn by hand: every line is pulled with
//! a pen that presses and lifts, and every colour is brushed in behind it. The
//! pointer holds the pen. What is finished is kept as pixels, so a drawing that
//! just stands there costs nothing.

use std::collections::HashMap;
use std::f32::consts::TAU;

use anyhow::{Result, anyhow, bail};
use tiny_skia::*;
use glider_ui::{Fonts, Type};
use usvg::{Node, Paint as Ink, PaintOrder};

/// What the picture is drawn with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    /// Clean line that swells and thins.
    #[default]
    Pen,
    /// Grainy and light, several passes.
    Pencil,
    /// Wide, soft, wet colour.
    Brush,
}

enum Step {
    /// A line pulled along a path.
    /// `even` = a pipe, a wall, a dashed line: exactly as given, without the pressure and the shake of a hand.
    Line { pts: Vec<[f32; 2]>, width: f32, paint: Paint<'static>, closed: bool, seed: u32, even: Option<Stroke> },
    /// A colour brushed in. `strokes` is the way the brush goes, `band` its width.
    Wash { shape: Path, rule: FillRule, paint: Paint<'static>, strokes: Vec<[f32; 2]>, band: f32 },
}

struct Move {
    step: Step,
    long: f32,
    takes: f32,
    /// The pen is lifted and carried here first.
    hop: f32,
}

/// One picture in the making, in its own pixels.
pub struct Art {
    moves: Vec<Move>,
    done: Pixmap,
    now: Pixmap,
    at: usize,
    spent: f32,
    tip: (f32, f32),
    came_from: (f32, f32),
    tool: Tool,
    /// The part that must be sent to the screen.
    changed: Option<[u32; 4]>,
    /// The part of `now` that holds a stroke which is not finished. Everything else is the same as in `done`.
    wet: Option<[u32; 4]>,
    /// Colours, markers and the like by their id. A later piece of the drawing may use what an earlier one defined.
    known: HashMap<String, String>,
    /// It has a time of its own to keep, so it does not hurry.
    timed: bool,
}

/// A drawing may be so many seconds behind whoever writes it. With more to do the hand gets quicker: a lesson of a
/// hundred strokes once lagged a whole minute.
const BEHIND: f32 = 3.0;
/// Lines wider than this many pixels are bodies, not pen strokes. A hand's pressure makes them look like sausages.
const BODY: f32 = 9.0;
/// However large the shape is, one stroke and one wash take no longer.
const LINE_S: f32 = 0.9;
const WASH_S: f32 = 0.4;

/// Something that takes shape on the screen over time, with the pointer as the pen.
pub trait Work {
    /// Goes on for `dt` seconds. False when there is nothing left to do.
    fn step(&mut self, dt: f32) -> bool;
    /// Where the pen touches, in the picture's pixels.
    fn tip(&self) -> (f32, f32);
    fn finished(&self) -> bool;
    /// The picture so far, colours already multiplied with their alpha.
    fn pixels(&self) -> &Pixmap;
    /// The part (x, y, w, h) that changed since the last call, so only that is sent to
    /// the screen.
    fn take_change(&mut self) -> Option<[u32; 4]>;
    /// "Go faster": 2 is twice as fast from here on, 0.5 half.
    fn hurry(&mut self, times: f32);
    /// Everything at once, for people who turned motion off.
    fn finish(&mut self);
    /// 0 to 1.
    fn progress(&self) -> f32;
    /// Everything counts as changed: the graphics card started over.
    fn again(&mut self);
    /// How long the whole of it takes.
    fn seconds(&self) -> f32;
    /// More of the same drawing, by the same pen and at the same place. None = this is no drawing that can grow.
    fn add(&mut self, _svg: &str, _tool: Tool, _fonts: &mut Fonts) -> Option<Result<()>> {
        None
    }
}

/// The widest picture a graphics card takes.
pub const WIDEST: u32 = 16_384;

impl Art {
    /// `w` and `h` are the size to draw at, in pixels. The picture is fitted into it.
    pub fn new(svg: &str, w: u32, h: u32, tool: Tool, fonts: &mut Fonts) -> Result<Art> {
        let mut known = HashMap::new();
        let moves = Art::read(&with_known(svg, &mut known)?, w, h, tool, fonts)?;
        let blank = || Pixmap::new(w, h).ok_or_else(|| anyhow!("no room for the drawing"));
        let mut art = Art { moves, done: blank()?, now: blank()?, at: 0, spent: 0.0, tip: (0.0, 0.0), came_from: (0.0, 0.0), tool, changed: Some([0, 0, w, h]), wet: None, known, timed: false };
        art.tip = art.moves[0].step.at(0.0);
        art.came_from = art.tip;
        art.pace(None);
        Ok(art)
    }

    fn read(svg: &str, w: u32, h: u32, tool: Tool, fonts: &mut Fonts) -> Result<Vec<Move>> {
        if w == 0 || h == 0 || w > WIDEST || h > WIDEST {
            bail!("a drawing must be between 1 and {WIDEST} pixels wide and high");
        }
        let opt = usvg::Options::default();
        let svg = &with_words(svg, fonts)?;
        // Pictures inside the picture could point at files on this PC, so none are loaded.
        let nothing = usvg::Resolvers {
            image_href: usvg::ImageHrefResolver { resolve_data: Box::new(|_, _, _, _| None), resolve_string: Box::new(|_, _, _| None) },
        };
        let tree = usvg::Tree::from_str(svg, &opt, &nothing)?;
        let s = tree.size();
        let f = (w as f32 / s.width()).min(h as f32 / s.height());
        let place = Transform::from_scale(f, f).post_translate((w as f32 - s.width() * f) * 0.5, (h as f32 - s.height() * f) * 0.5);
        let mut moves = Vec::new();
        collect(tree.root(), place, 1.0, tool, &mut moves);
        if moves.is_empty() {
            bail!("there is nothing to draw in this picture");
        }
        Ok(moves)
    }

    /// Plans the time of a quick, practised hand. A rich drawing simply takes longer;
    /// nothing is skipped or rushed unless `seconds` is given.
    pub fn pace(&mut self, seconds: Option<f32>) {
        self.timed = seconds.is_some();
        plan(&mut self.moves, self.tip);
        let sum: f32 = self.moves.iter().map(|m| m.takes + m.hop).sum();
        let f = seconds.map_or(1.0, |s| s / sum.max(1e-3));
        for m in &mut self.moves {
            m.takes *= f;
            m.hop *= f;
        }
    }

    pub fn seconds(&self) -> f32 {
        self.moves.iter().map(|m| m.takes + m.hop).sum()
    }

    /// How much of the plan is still to come.
    fn left(&self) -> f32 {
        self.moves[self.at.min(self.moves.len())..].iter().map(|m| m.takes + m.hop).sum::<f32>() - self.spent
    }

    fn touch(&mut self, part: [u32; 4]) {
        self.changed = Some(self.changed.map_or(part, |old| both(old, part)));
    }

    /// Takes what is finished over into the picture that is shown.
    fn dry(&mut self, part: [u32; 4]) {
        let [x, y, w, h] = part.map(|n| n as usize);
        let wide = self.now.width() as usize * 4;
        for row in y..y + h {
            let line = row * wide + x * 4..row * wide + (x + w) * 4;
            self.now.data_mut()[line.clone()].copy_from_slice(&self.done.data()[line]);
        }
        self.touch(part);
    }
}

fn both(a: [u32; 4], b: [u32; 4]) -> [u32; 4] {
    if a[2] == 0 || a[3] == 0 {
        return b;
    }
    if b[2] == 0 || b[3] == 0 {
        return a;
    }
    let (x, y) = (a[0].min(b[0]), a[1].min(b[1]));
    [x, y, (a[0] + a[2]).max(b[0] + b[2]) - x, (a[1] + a[3]).max(b[1] + b[3]) - y]
}

/// The time of every stroke, for a hand that starts at `from`.
fn plan(moves: &mut [Move], mut from: (f32, f32)) {
    for m in moves {
            let start = m.step.at(0.0);
            let far = (start.0 - from.0).hypot(start.1 - from.1);
            m.hop = if far < 2.0 { 0.0 } else { 0.022 + far / 9000.0 };
            m.takes = 0.03 + if matches!(m.step, Step::Line { .. }) { (m.long / 2600.0).min(LINE_S) } else { (m.long / 9000.0).min(WASH_S) };
            from = m.step.at(1.0);
    }
}

impl Work for Art {
    fn tip(&self) -> (f32, f32) {
        self.tip
    }

    fn finished(&self) -> bool {
        self.at >= self.moves.len()
    }

    fn pixels(&self) -> &Pixmap {
        &self.now
    }

    fn take_change(&mut self) -> Option<[u32; 4]> {
        self.changed.take()
    }

    fn hurry(&mut self, times: f32) {
        let f = 1.0 / times.clamp(0.05, 1000.0);
        for m in &mut self.moves {
            m.takes *= f;
            m.hop *= f;
        }
        self.spent *= f;
    }
    fn again(&mut self) {
        self.changed = Some([0, 0, self.now.width(), self.now.height()]);
    }
    fn add(&mut self, svg: &str, tool: Tool, fonts: &mut Fonts) -> Option<Result<()>> {
        if tool != self.tool {
            return None;
        }
        let whole = with_known(svg, &mut self.known);
        Some(whole.and_then(|svg| Art::read(&svg, self.now.width(), self.now.height(), tool, fonts)).map(|mut more| {
            if self.finished() {
                (self.spent, self.came_from) = (0.0, self.tip);
            }
            let from = self.moves.last().map_or(self.tip, |m| m.step.at(1.0));
            plan(&mut more, from);
            self.moves.append(&mut more);
        }))
    }
    fn seconds(&self) -> f32 {
        Art::seconds(self)
    }
    fn progress(&self) -> f32 {
        self.at as f32 / self.moves.len().max(1) as f32
    }
    fn step(&mut self, dt: f32) -> bool {
        if self.finished() {
            return false;
        }
        self.spent += if self.timed { dt } else { dt * (self.left() / BEHIND).max(1.0) };
        if let Some(part) = self.wet.take() {
            self.dry(part);
        }
        while let Some(m) = self.moves.get(self.at) {
            if self.spent < m.hop {
                // Carried through the air in a small arc.
                let t = ease(self.spent / m.hop);
                let (a, b) = (self.came_from, m.step.at(0.0));
                let lift = (t * std::f32::consts::PI).sin() * (b.0 - a.0).hypot(b.1 - a.1).min(60.0) * 0.10;
                self.tip = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t - lift);
                return true;
            }
            let area = m.step.area(self.now.width(), self.now.height());
            let part = ((self.spent - m.hop) / m.takes.max(1e-4)).min(1.0);
            if part < 1.0 {
                let part = if matches!(m.step, Step::Line { .. }) { ease(part) * 0.6 + part * 0.4 } else { part };
                m.step.draw(&mut self.now, part, self.tool);
                self.tip = m.step.at(part);
                self.wet = Some(area);
                self.touch(area);
                return true;
            }
            m.step.draw(&mut self.done, 1.0, self.tool);
            self.tip = m.step.at(1.0);
            self.came_from = self.tip;
            self.spent -= m.hop + m.takes;
            self.at += 1;
            self.dry(area);
        }
        true
    }

    fn finish(&mut self) {
        while !self.finished() {
            self.step(60.0);
        }
    }
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn hash(n: u32) -> f32 {
    let mut x = n.wrapping_mul(0x9E37_79B9) ^ 0x5bd1_e995;
    x ^= x >> 15;
    x = x.wrapping_mul(0x85EB_CA6B);
    x ^= x >> 13;
    (x & 0xffff) as f32 / 65535.0
}

/// Smooth noise along a line, from -1 to 1.
fn waver(seed: u32, x: f32) -> f32 {
    let n = x.floor();
    let t = ease(x - n);
    let at = |k: f32| hash(seed.wrapping_add((k as i64 as u32).wrapping_mul(7919))) * 2.0 - 1.0;
    at(n) + (at(n + 1.0) - at(n)) * t
}

// ------------------------------------------------------- reading the picture

const WORDS: &str = "glider-words-";

/// Remembers what this piece defines, and gives it what it uses without defining it.
fn with_known(svg: &str, known: &mut HashMap<String, String>) -> Result<String> {
    let doc = roxmltree::Document::parse(svg)?;
    let mut here = std::collections::HashSet::new();
    for n in doc.descendants() {
        let Some(id) = n.attribute("id") else { continue };
        here.insert(id.to_string());
        if n.parent().is_some_and(|p| p.tag_name().name() == "defs") {
            known.insert(id.to_string(), svg[n.range()].to_string());
        }
    }
    let (mut more, mut look) = (String::new(), vec![svg.to_string()]);
    while let Some(text) = look.pop() {
        for id in known.keys().filter(|id| text.contains(&format!("#{id})")) || text.contains(&format!("#{id}\"")) || text.contains(&format!("#{id}'"))) {
            if here.insert(id.clone()) {
                more.push_str(&known[id]);
                look.push(known[id].clone());
            }
        }
    }
    if more.is_empty() {
        return Ok(svg.to_string());
    }
    // Right behind the opening tag: before its first child.
    let Some(first) = doc.root_element().first_child().map(|c| c.range().start) else { return Ok(svg.to_string()) };
    Ok(format!("{}<defs>{more}</defs>{}", &svg[..first], &svg[first..]))
}

/// Turns `<text>` into outlines with our own font, so words are part of the picture.
fn with_words(svg: &str, fonts: &mut Fonts) -> Result<String> {
    let doc = roxmltree::Document::parse(svg)?;
    let mut out = String::with_capacity(svg.len());
    let mut at = 0;
    for (n, t) in doc.descendants().filter(|n| n.has_tag_name("text") || n.tag_name().name() == "text").enumerate() {
        let r = t.range();
        if r.start < at {
            continue;
        }
        // Things like size and place may sit on the parent.
        let find = |name: &str| {
            t.ancestors().find_map(|a| {
                let style = a.attribute("style").and_then(|s| {
                    s.split(';').filter_map(|p| p.split_once(':')).find(|(k, _)| k.trim() == name).map(|(_, v)| v.trim())
                });
                style.or(a.attribute(name))
            })
        };
        let number = |s: Option<&str>| s.and_then(|s| s.trim().trim_end_matches("px").parse::<f32>().ok());
        let size = number(find("font-size")).unwrap_or(16.0).clamp(1.0, 2000.0);
        let weight = match find("font-weight") {
            Some("bold") => 700,
            w => number(w).unwrap_or(500.0).clamp(100.0, 900.0) as u16,
        };
        let mono = find("font-family").is_some_and(|f| f.contains("mono"));
        let ty = Type { size, line: size * 1.3, weight, track: if size > 28.0 { -0.02 } else { -0.01 }, mono, even: false };
        out.push_str(&svg[at..r.start]);
        at = r.end;
        // Every `<tspan>` with its own place is a line of its own.
        let (mut x, mut y) = (number(t.attribute("x")).unwrap_or(0.0), number(t.attribute("y")).unwrap_or(0.0));
        for (k, part) in t.children().enumerate() {
            let words = if part.is_text() { part.text() } else { part.descendants().find_map(|c| c.text()) };
            let words = words.unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
            if words.is_empty() {
                continue;
            }
            x = number(part.attribute("x")).unwrap_or(x);
            y = number(part.attribute("y")).unwrap_or(y + number(part.attribute("dy")).unwrap_or(0.0));
            let (d, wide) = fonts.outline(&words, ty);
            let left = match find("text-anchor") {
                Some("middle") => x - wide * 0.5,
                Some("end") => x - wide,
                _ => x,
            };
            out.push_str("<g");
            for a in t.attributes().filter(|a| matches!(a.name(), "fill" | "stroke" | "stroke-width" | "opacity" | "fill-opacity" | "style" | "transform")) {
                let v = a.value().replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;");
                out.push_str(&format!(" {}=\"{v}\"", a.name()));
            }
            out.push_str(&format!("><path id=\"{WORDS}{n}-{k}\" transform=\"translate({left} {y})\" d=\"{d}\"/></g>"));
            x = left + wide;
        }
    }
    out.push_str(&svg[at..]);
    Ok(out)
}

fn collect(g: &usvg::Group, place: Transform, faint: f32, tool: Tool, out: &mut Vec<Move>) {
    let faint = faint * g.opacity().get();
    for node in g.children() {
        match node {
            Node::Group(g) => collect(g, place, faint, tool, out),
            Node::Path(p) if p.is_visible() => shape(p, place, faint, tool, out),
            _ => {}
        }
    }
}

fn shape(p: &usvg::Path, place: Transform, faint: f32, tool: Tool, out: &mut Vec<Move>) {
    let ts = p.abs_transform().post_concat(place);
    let Some(path) = p.data().clone().transform(ts) else { return };
    let grow = ((ts.sx * ts.sy - ts.kx * ts.ky).abs()).sqrt();
    let line = |out: &mut Vec<Move>| {
        let Some(s) = p.stroke() else { return };
        let Some(paint) = paint(s.paint(), s.opacity().get() * faint, ts) else { return };
        let width = (s.width().get() * grow).max(0.6);
        for (n, pts) in lines(&path).into_iter().enumerate() {
            let long = length(&pts);
            let closed = pts.len() > 3 && near(pts[0], pts[pts.len() - 1]) < 0.6;
            let seed = (out.len() as u32).wrapping_mul(31) ^ n as u32;
            let even = (tool == Tool::Pen && (width > BODY || s.dasharray().is_some())).then(|| Stroke {
                width,
                miter_limit: s.miterlimit().get(),
                line_cap: match s.linecap() {
                    usvg::LineCap::Butt => LineCap::Butt,
                    usvg::LineCap::Round => LineCap::Round,
                    usvg::LineCap::Square => LineCap::Square,
                },
                line_join: match s.linejoin() {
                    usvg::LineJoin::Round => LineJoin::Round,
                    usvg::LineJoin::Bevel => LineJoin::Bevel,
                    _ => LineJoin::Miter,
                },
                dash: s.dasharray().and_then(|d| StrokeDash::new(d.iter().map(|n| n * grow).collect(), s.dashoffset() * grow)),
            });
            let hand = if even.is_some() { pts } else { by_hand(&pts, long, width, seed, tool) };
            out.push(Move { step: Step::Line { pts: hand, width, paint: paint.clone(), closed, seed, even }, long, takes: 0.0, hop: 0.0 });
        }
    };
    let wash = |out: &mut Vec<Move>| {
        let Some(f) = p.fill() else { return };
        let Some(paint) = paint(f.paint(), f.opacity().get() * faint, ts) else { return };
        let rule = if matches!(f.rule(), usvg::FillRule::EvenOdd) { FillRule::EvenOdd } else { FillRule::Winding };
        let (strokes, band) = if p.id().starts_with(WORDS) { written(path.bounds()) } else { sweep(path.bounds()) };
        let long = length(&strokes).max(1.0);
        out.push(Move { step: Step::Wash { shape: path.clone(), rule, paint, strokes, band }, long, takes: 0.0, hop: 0.0 });
    };
    if p.paint_order() == PaintOrder::FillAndStroke {
        wash(out);
        line(out);
    } else {
        line(out);
        wash(out);
    }
}

fn paint(ink: &Ink, faint: f32, ts: Transform) -> Option<Paint<'static>> {
    let soft = |c: usvg::Color, a: f32| Color::from_rgba8(c.red, c.green, c.blue, (a.clamp(0.0, 1.0) * 255.0).round() as u8);
    let stops = |g: &usvg::BaseGradient| -> Vec<GradientStop> {
        g.stops().iter().map(|s| GradientStop::new(s.offset().get(), soft(s.color(), s.opacity().get() * faint))).collect()
    };
    let spread = |g: &usvg::BaseGradient| match g.spread_method() {
        usvg::SpreadMethod::Pad => SpreadMode::Pad,
        usvg::SpreadMethod::Reflect => SpreadMode::Reflect,
        usvg::SpreadMethod::Repeat => SpreadMode::Repeat,
    };
    let shader = match ink {
        Ink::Color(c) => Shader::SolidColor(soft(*c, faint)),
        Ink::LinearGradient(g) => {
            let (a, b) = (Point::from_xy(g.x1(), g.y1()), Point::from_xy(g.x2(), g.y2()));
            LinearGradient::new(a, b, stops(g), spread(g), g.transform().post_concat(ts))?
        }
        Ink::RadialGradient(g) => {
            let (a, b) = (Point::from_xy(g.fx(), g.fy()), Point::from_xy(g.cx(), g.cy()));
            RadialGradient::new(a, 0.0, b, g.r().get(), stops(g), spread(g), g.transform().post_concat(ts))?
        }
        Ink::Pattern(_) => return None,
    };
    Some(Paint { shader, anti_alias: true, ..Paint::default() })
}

fn near(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn length(p: &[[f32; 2]]) -> f32 {
    p.windows(2).map(|w| near(w[0], w[1])).sum()
}

/// Curves as many short steps, one list for every time the pen goes down.
fn lines(path: &Path) -> Vec<Vec<[f32; 2]>> {
    glider_ui::svg::flatten(path, Transform::identity()).into_iter().filter(|l| l.len() > 1).collect()
}

/// Evenly spaced points that waver a little, the way a calm hand does.
fn by_hand(p: &[[f32; 2]], long: f32, width: f32, seed: u32, tool: Tool) -> Vec<[f32; 2]> {
    let gap = (width * 0.55).clamp(1.2, 5.0);
    let n = ((long / gap).ceil() as usize).clamp(2, 4000);
    let shake = match tool {
        Tool::Pen => 0.30,
        Tool::Pencil => 0.65,
        Tool::Brush => 0.45,
    } * (long / 160.0).clamp(0.15, 1.0);
    let mut out = Vec::with_capacity(n + 1);
    let (mut k, mut before) = (0usize, 0.0f32);
    for i in 0..=n {
        let want = long * i as f32 / n as f32;
        while k + 2 < p.len() && before + near(p[k], p[k + 1]) < want {
            before += near(p[k], p[k + 1]);
            k += 1;
        }
        let d = near(p[k], p[k + 1]).max(1e-4);
        let t = ((want - before) / d).clamp(0.0, 1.0);
        let (ux, uy) = ((p[k + 1][0] - p[k][0]) / d, (p[k + 1][1] - p[k][1]) / d);
        // The ends stay where they belong, so shapes still close.
        let hold = (want.min(long - want) / 14.0).clamp(0.0, 1.0);
        let off = waver(seed, want / 34.0) * shake * hold;
        out.push([p[k][0] + ux * d * t - uy * off, p[k][1] + uy * d * t + ux * off]);
    }
    out
}

/// Words appear from left to right, the way they are written.
fn written(b: Rect) -> (Vec<[f32; 2]>, f32) {
    let band = b.height() * 1.7 + 4.0;
    let y = b.top() + b.height() * 0.62;
    (vec![[b.left() - band * 0.5, y], [b.right() + band * 0.5, y]], band)
}

/// The way of a brush that fills a box: slanted strokes, back and forth.
fn sweep(b: Rect) -> (Vec<[f32; 2]>, f32) {
    let (w, h) = (b.width().max(1.0), b.height().max(1.0));
    let band = (w.min(h) * 0.34).clamp(5.0, 70.0);
    let turn = -0.42f32;
    let (sin, cos) = turn.sin_cos();
    let (cx, cy) = (b.left() + w * 0.5, b.top() + h * 0.5);
    let along = (w * cos.abs() + h * sin.abs()) * 0.5 + band * 0.5;
    let across = (w * sin.abs() + h * cos.abs()) * 0.5 + band * 0.3;
    let rows = ((across * 2.0 / (band * 0.62)).ceil() as usize).max(1);
    let mut out = Vec::new();
    for n in 0..=rows {
        let v = -across + across * 2.0 * n as f32 / rows as f32;
        let dir = if n % 2 == 0 { 1.0 } else { -1.0 };
        for t in [-1.0f32, -0.5, 0.0, 0.5, 1.0] {
            let u = along * t * dir;
            let bow = (1.0 - t * t) * band * 0.12;
            out.push([cx + u * cos - (v - bow) * sin, cy + u * sin + (v - bow) * cos]);
        }
    }
    (out, band)
}

// ----------------------------------------------------------------- drawing

impl Step {
    /// The part of the picture (x, y, w, h) that it can change.
    fn area(&self, wide: u32, high: u32) -> [u32; 4] {
        let (l, t, r, b) = match self {
            Step::Line { pts, width, .. } => {
                let far = width * 2.5 + 4.0;
                let edge = |i: usize, f: fn(f32, f32) -> f32, from: f32| pts.iter().map(|p| p[i]).fold(from, f);
                (edge(0, f32::min, f32::MAX) - far, edge(1, f32::min, f32::MAX) - far, edge(0, f32::max, f32::MIN) + far, edge(1, f32::max, f32::MIN) + far)
            }
            Step::Wash { shape, .. } => {
                let b = shape.bounds();
                (b.left() - 2.0, b.top() - 2.0, b.right() + 2.0, b.bottom() + 2.0)
            }
        };
        let (x, y) = (l.clamp(0.0, wide as f32).floor() as u32, t.clamp(0.0, high as f32).floor() as u32);
        [x, y, (r.clamp(0.0, wide as f32).ceil() as u32).saturating_sub(x), (b.clamp(0.0, high as f32).ceil() as u32).saturating_sub(y)]
    }

    fn at(&self, part: f32) -> (f32, f32) {
        let p = match self {
            Step::Line { pts, .. } => pts,
            Step::Wash { strokes, shape, .. } => {
                // The brush stays near the shape instead of running past its edge.
                let q = along(strokes, part);
                let b = shape.bounds();
                return (q[0].clamp(b.left(), b.right()), q[1].clamp(b.top(), b.bottom()));
            }
        };
        let q = along(p, part);
        (q[0], q[1])
    }

    fn draw(&self, to: &mut Pixmap, part: f32, tool: Tool) {
        match self {
            Step::Line { pts, paint, closed, even: Some(stroke), .. } => {
                let mut pb = PathBuilder::new();
                pb.move_to(pts[0][0], pts[0][1]);
                if part >= 1.0 {
                    let end = if *closed { pts.len() - 1 } else { pts.len() };
                    pts[1..end].iter().for_each(|p| pb.line_to(p[0], p[1]));
                    if *closed {
                        pb.close();
                    }
                } else {
                    let mut left = length(pts) * part;
                    for w in pts.windows(2) {
                        let d = near(w[0], w[1]).max(1e-4);
                        let t = (left / d).min(1.0);
                        pb.line_to(w[0][0] + (w[1][0] - w[0][0]) * t, w[0][1] + (w[1][1] - w[0][1]) * t);
                        left -= d;
                        if left <= 0.0 {
                            break;
                        }
                    }
                }
                if let Some(way) = pb.finish() {
                    to.stroke_path(&way, paint, stroke, Transform::identity(), None);
                }
            }
            Step::Line { pts, width, paint, closed, seed, even: None } => {
                let n = ((pts.len() - 1) as f32 * part).ceil() as usize;
                if n == 0 {
                    return;
                }
                let passes = if tool == Tool::Pencil { 3 } else { 1 };
                for pass in 0..passes {
                    let mut p = paint.clone();
                    if tool == Tool::Pencil {
                        p.shader.apply_opacity(0.42);
                    } else if tool == Tool::Brush {
                        p.shader.apply_opacity(0.86);
                    }
                    if let Some(r) = ribbon(&pts[..=n], pts.len(), *width, *closed, seed.wrapping_add(pass * 101), tool) {
                        to.fill_path(&r, &p, FillRule::Winding, Transform::identity(), None);
                    }
                }
            }
            Step::Wash { shape, rule, paint, strokes, band } => {
                if part >= 1.0 {
                    to.fill_path(shape, paint, *rule, Transform::identity(), None);
                    return;
                }
                let long = length(strokes) * part;
                let mut pb = PathBuilder::new();
                pb.move_to(strokes[0][0], strokes[0][1]);
                let mut left = long;
                for w in strokes.windows(2) {
                    let d = near(w[0], w[1]).max(1e-4);
                    let t = (left / d).min(1.0);
                    pb.line_to(w[0][0] + (w[1][0] - w[0][0]) * t, w[0][1] + (w[1][1] - w[0][1]) * t);
                    left -= d;
                    if left <= 0.0 {
                        break;
                    }
                }
                let Some(way) = pb.finish() else { return };
                let brush = Stroke { width: *band, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default() };
                let (Some(trail), Some(mut mask)) = (way.stroke(&brush, 1.0), Mask::new(to.width(), to.height())) else { return };
                mask.fill_path(&trail, FillRule::Winding, true, Transform::identity());
                to.fill_path(shape, paint, *rule, Transform::identity(), Some(&mask));
            }
        }
    }
}

fn along(p: &[[f32; 2]], part: f32) -> [f32; 2] {
    let mut left = length(p) * part.clamp(0.0, 1.0);
    for w in p.windows(2) {
        let d = near(w[0], w[1]);
        if left <= d {
            let t = left / d.max(1e-4);
            return [w[0][0] + (w[1][0] - w[0][0]) * t, w[0][1] + (w[1][1] - w[0][1]) * t];
        }
        left -= d;
    }
    p[p.len() - 1]
}

/// The outline of a line whose width follows the pressure of the pen: light where
/// it lands and lifts, fuller in slow bends, thinner on quick straight pulls.
fn ribbon(p: &[[f32; 2]], full: usize, width: f32, closed: bool, seed: u32, tool: Tool) -> Option<Path> {
    let n = p.len();
    let ends = (22.0 / width.max(2.0)).clamp(3.0, 12.0);
    let deep = match tool {
        Tool::Pen => 0.34,
        Tool::Pencil => 0.30,
        Tool::Brush => 0.55,
    };
    let (mut left, mut right) = (Vec::with_capacity(n), Vec::with_capacity(n));
    for i in 0..n {
        let (a, b) = (p[i.saturating_sub(2)], p[(i + 2).min(n - 1)]);
        let d = near(a, b).max(1e-4);
        let (nx, ny) = (-(b[1] - a[1]) / d, (b[0] - a[0]) / d);
        let c = p[i];
        let bend = near([(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5], c) / d;
        let mut press = 0.90 + (bend * 2.2).min(0.22) + waver(seed ^ 77, i as f32 / 11.0) * 0.10;
        if !closed {
            let t = (i as f32 / ends).min((full - 1 - i) as f32 / ends).min(1.0);
            press *= 1.0 - deep * (1.0 - (t * TAU * 0.25).sin());
        }
        if tool == Tool::Pencil {
            press *= 0.52;
        }
        let off = if tool == Tool::Pencil { waver(seed, i as f32 / 6.0) * width * 0.32 } else { 0.0 };
        let half = width * 0.5 * press;
        left.push([c[0] + nx * (half + off), c[1] + ny * (half + off)]);
        right.push([c[0] - nx * (half - off), c[1] - ny * (half - off)]);
    }
    let mut pb = PathBuilder::new();
    pb.move_to(left[0][0], left[0][1]);
    for q in &left[1..] {
        pb.line_to(q[0], q[1]);
    }
    cap(&mut pb, left[n - 1], right[n - 1]);
    for q in right[..n - 1].iter().rev() {
        pb.line_to(q[0], q[1]);
    }
    cap(&mut pb, right[0], left[0]);
    pb.close();
    pb.finish()
}

/// A round end from one side of the line to the other.
fn cap(pb: &mut PathBuilder, a: [f32; 2], b: [f32; 2]) {
    let (cx, cy) = ((a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5);
    let (dx, dy) = (a[0] - cx, a[1] - cy);
    // Forward is to the right of the way from the middle to `a`.
    let (fx, fy) = (dy, -dx);
    const K: f32 = 0.5523;
    pb.cubic_to(a[0] + fx * K, a[1] + fy * K, cx + fx + dx * K, cy + fy + dy * K, cx + fx, cy + fy);
    pb.cubic_to(cx + fx - dx * K, cy + fy - dy * K, b[0] + fx * K, b[1] + fy * K, b[0], b[1]);
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEAF: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">
        <path d="M20 80 C20 30 60 15 85 15 C85 60 60 85 20 80Z" fill="#2fb765"/>
        <path d="M20 80 L70 32" stroke="#0b3d22" stroke-width="3" fill="none"/></svg>"##;

    #[test]
    fn a_later_piece_knows_the_colours_of_an_earlier_one() {
        let mut fonts = Fonts::new();
        let head = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 100 100\">";
        let one = format!("{head}<defs><linearGradient id=\"base\"><stop offset=\"0\" stop-color=\"#f00\"/></linearGradient><linearGradient id=\"red\" href=\"#base\"/></defs><rect width=\"9\" height=\"9\" fill=\"#00f\"/></svg>");
        let mut art = Art::new(&one, 100, 100, Tool::Pen, &mut fonts).unwrap();
        art.finish();
        art.add(&format!("{head}<rect x=\"40\" y=\"40\" width=\"30\" height=\"30\" fill=\"url(#red)\"/></svg>"), Tool::Pen, &mut fonts).unwrap().unwrap();
        art.finish();
        let p = art.pixels().pixel(55, 55).unwrap();
        assert_eq!((p.red(), p.green(), p.alpha()), (255, 0, 255));
        assert_eq!(art.pixels().pixel(4, 4).unwrap().blue(), 255, "the first piece is still there");
    }

    #[test]
    fn draws_stroke_by_stroke_and_ends_like_the_original() {
        let mut a = Art::new(LEAF, 200, 200, Tool::Pen, &mut Fonts::new()).unwrap();
        let total = a.seconds();
        assert!((0.1..3.0).contains(&total), "{total}");
        let filled = |a: &Art| a.pixels().pixels().iter().filter(|p| p.alpha() > 128).count();
        let mut last = 0;
        while !a.finished() {
            a.step(1.0 / 60.0);
            let now = filled(&a);
            assert!(now + 40 >= last, "something already drawn went away");
            last = now;
        }
        // The middle of the leaf is green, the corner is empty.
        assert_eq!(a.pixels().pixel(120, 60).map(|p| (p.red() < 80, p.green() > 150)), Some((true, true)));
        assert_eq!(a.pixels().pixel(5, 5).map(|p| p.alpha()), Some(0));
        assert!(!a.step(1.0), "a finished drawing costs nothing");
    }

    #[test]
    fn words_become_part_of_the_picture() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 60"><text x="100" y="40" text-anchor="middle" font-size="30" fill="#ff0000">Hi &amp; bye</text></svg>"##;
        let mut a = Art::new(svg, 200, 60, Tool::Pen, &mut Fonts::new()).unwrap();
        a.finish();
        let red: Vec<usize> = a.pixels().pixels().iter().enumerate().filter(|(_, p)| p.alpha() > 200 && p.red() > 200).map(|(n, _)| n % 200).collect();
        assert!(red.len() > 200, "{}", red.len());
        let (from, to) = (red.iter().min().unwrap(), red.iter().max().unwrap());
        assert!((from + to).abs_diff(200) < 8, "centred: {from} to {to}");
    }

    #[test]
    fn bad_pictures_are_turned_down_politely() {
        assert!(Art::new("not a picture", 100, 100, Tool::Pen, &mut Fonts::new()).is_err());
        assert!(Art::new(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 9 9"/>"#, 100, 100, Tool::Pen, &mut Fonts::new()).is_err());
        assert!(Art::new(LEAF, 0, 100, Tool::Pen, &mut Fonts::new()).is_err());
    }

    #[test]
    fn a_rich_drawing_takes_its_time_unless_told_to_hurry() {
        let draw = |n: usize| {
            let lines: String = (0..n).map(|k| format!(r##"<path d="M{} 20 L{} 580" stroke="#111" stroke-width="2"/>"##, k * 2 + 10, 590 - k * 2)).collect();
            Art::new(&format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 600 600">{lines}</svg>"#), 600, 600, Tool::Pencil, &mut Fonts::new()).unwrap()
        };
        let (few, mut many) = (draw(20), draw(240));
        let long = many.seconds();
        assert!(long > few.seconds() * 9.0, "twelve times the lines, so nothing is rushed: {long} against {}", few.seconds());
        many.hurry(10.0);
        assert!((many.seconds() - long * 0.1).abs() < 0.1);
        many.pace(Some(5.0));
        assert!((many.seconds() - 5.0).abs() < 0.1);
        many.finish();
        assert!(many.finished());
    }
}
