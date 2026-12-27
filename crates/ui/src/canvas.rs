//! A list of shapes to draw. Cheap to rebuild every frame: no drawing happens
//! here, it only fills two arrays that the graphics card reads.

use std::rc::Rc;

use crate::svg::Icon;
use crate::text::Shaped;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Color(pub [f32; 4]);

impl Color {
    pub const CLEAR: Color = Color([0.0; 4]);
    pub const WHITE: Color = Color([1.0, 1.0, 1.0, 1.0]);
    pub const BLACK: Color = Color([0.0, 0.0, 0.0, 1.0]);
    /// Words on liquid glass: dark on light glass and light on dark glass. The shader decides which it is, together
    /// with the glass that was painted last. Only its alpha may be changed or mixed.
    pub const ON_GLASS: Color = Color([-1.0, 0.0, 0.0, 1.0]);
    /// The opposite, for what lies on a spot of that ink.
    pub const OFF_GLASS: Color = Color([-2.0, 0.0, 0.0, 1.0]);

    pub const fn hex(rgb: u32) -> Color {
        Color([
            ((rgb >> 16) & 255) as f32 / 255.0,
            ((rgb >> 8) & 255) as f32 / 255.0,
            (rgb & 255) as f32 / 255.0,
            1.0,
        ])
    }
    pub const fn a(self, alpha: f32) -> Color {
        Color([self.0[0], self.0[1], self.0[2], alpha])
    }
    pub fn mix(self, other: Color, t: f32) -> Color {
        let mut o = [0.0; 4];
        for (n, v) in o.iter_mut().enumerate() {
            *v = self.0[n] + (other.0[n] - self.0[n]) * t;
        }
        Color(o)
    }
    /// How bright the colour looks, 0 to 1.
    pub fn luma(self) -> f32 {
        let lin = |c: f32| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
        0.2126 * lin(self.0[0]) + 0.7152 * lin(self.0[1]) + 0.0722 * lin(self.0[2])
    }
    /// Black or white, whichever is easier to read on this colour.
    pub fn readable_ink(self) -> Color {
        if self.luma() > 0.2 { Color::hex(0x101113) } else { Color::WHITE }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn right(self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(self) -> f32 {
        self.y + self.h
    }
    pub fn center(self) -> (f32, f32) {
        (self.x + self.w * 0.5, self.y + self.h * 0.5)
    }
    pub fn grow(self, by: f32) -> Rect {
        Rect::new(self.x - by, self.y - by, self.w + by * 2.0, self.h + by * 2.0)
    }
    pub fn contains(self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.right() && y < self.bottom()
    }
    pub fn union(self, o: Rect) -> Rect {
        let (x, y) = (self.x.min(o.x), self.y.min(o.y));
        Rect::new(x, y, self.right().max(o.right()) - x, self.bottom().max(o.bottom()) - y)
    }
    pub fn intersect(self, o: Rect) -> Rect {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        Rect::new(x, y, (self.right().min(o.right()) - x).max(0.0), (self.bottom().min(o.bottom()) - y).max(0.0))
    }
}

/// One shape, laid out exactly as the shader expects it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Inst {
    pub rect: [f32; 4],
    pub shape: [f32; 4],
    pub radii: [f32; 4],
    pub fill0: [f32; 4],
    pub fill1: [f32; 4],
    pub params: [f32; 4],
    pub extra: [f32; 4],
    pub clip: [f32; 4],
    pub pts: [u32; 2],
    pub clip_r: f32,
    pub opacity: f32,
}

#[derive(Clone, Copy)]
struct State {
    k: f32,
    tx: f32,
    ty: f32,
    clip: [f32; 4],
    clip_r: f32,
    opacity: f32,
}

/// The liquid glass body: a bar, an optional second panel and an optional round
/// bead, which melt into each other where they touch.
#[derive(Clone, Copy, Debug)]
pub struct Glass {
    pub bar: Rect,
    pub bar_radius: f32,
    pub panel: Rect,
    pub panel_radius: f32,
    pub bead: (f32, f32, f32),
    /// How much the bead's edge ripples, in layout units. Driven by your voice.
    pub wobble: f32,
    pub phase: f32,
    /// How softly the parts join.
    pub melt_panel: f32,
    pub melt_bead: f32,
    pub edge: f32,
    pub bend: f32,
    pub blur: f32,
    pub shadow: f32,
    /// A colour that somebody asked for. Its alpha is how strongly.
    pub tint: Color,
    /// Two colours that seep in from the edge. Their alpha is how strongly.
    pub seep: [Color; 2],
}

/// Four colours that make one frosted gradient: the dark, the body, the light
/// inside it, and the pale edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hues(pub [Color; 4]);

impl Hues {
    pub const fn new(shade: u32, body: u32, glow: u32, pale: u32) -> Hues {
        Hues([Color::hex(shade), Color::hex(body), Color::hex(glow), Color::hex(pale)])
    }
    pub fn mix(self, to: Hues, t: f32) -> Hues {
        Hues(std::array::from_fn(|n| self.0[n].mix(to.0[n], t)))
    }
}

impl Default for Hues {
    fn default() -> Self {
        crate::theme::CLAY
    }
}

impl Default for Glass {
    fn default() -> Self {
        Glass {
            bar: Rect::default(),
            bar_radius: 999.0,
            panel: Rect::default(),
            panel_radius: 27.0,
            bead: (0.0, 0.0, 0.0),
            wobble: 0.0,
            phase: 0.0,
            melt_panel: 14.0,
            melt_bead: 10.0,
            edge: 13.0,
            bend: 24.0,
            blur: 2.2,
            shadow: 0.30,
            tint: Color::CLEAR,
            seep: [Color::CLEAR; 2],
        }
    }
}

impl Glass {
    /// Not glass at all: a calm, even sheet that is light or dark like the page around it.
    pub fn sheet(bar: Rect, bar_radius: f32) -> Glass {
        Glass { bar, bar_radius, edge: 0.0, bend: 0.0, blur: 0.0, shadow: 0.20, ..Glass::default() }
    }
}

/// Looks of a solid piece of glass.
#[derive(Clone, Copy, Debug)]
pub struct Gem {
    pub body: Color,
    /// Light caught inside, on the side away from the lamp.
    pub light: Color,
    /// Strength of the thin pale line around it.
    pub outline: f32,
    /// Blur, strength, and how far down it falls.
    pub shadow: (f32, f32, f32),
}

/// The four petals. `r` reaches to their tips.
#[derive(Clone, Copy, Debug, Default)]
pub struct Orb {
    pub at: (f32, f32),
    pub r: f32,
    pub wobble: f32,
    pub phase: f32,
    /// Seconds of flow. Run it faster to stir the currents.
    pub flow: f32,
    /// How strong the light around the drop is.
    pub halo: f32,
    /// How loud the user is, and how loud Glider itself is, 0 to 1.
    pub voice: f32,
    pub speaking: f32,
    /// 0 = nobody listens, 1 = the microphone is on. It has its colour either way.
    pub awake: f32,
    /// Where the light inside comes from (radians). It turns while Glider thinks.
    pub head: f32,
    pub busy: f32,
    /// 0 = closed, a pebble. 1 = all four petals open.
    pub open: f32,
    pub hues: Hues,
    pub flash: f32,
}

/// A band of light moving through words while Glider works.
#[derive(Clone, Copy, Debug)]
pub struct Shimmer {
    pub center: f32,
    pub width: f32,
    pub light: Color,
}

pub struct Canvas {
    pub insts: Vec<Inst>,
    pub points: Vec<[f32; 4]>,
    pub scale: f32,
    st: State,
    stack: Vec<State>,
    /// The newest glass: the number of its spot among the points, counted from 1.
    on: usize,
}

impl Canvas {
    pub fn new(scale: f32) -> Canvas {
        let st = State {
            k: scale,
            tx: 0.0,
            ty: 0.0,
            clip: [-1e5, -1e5, 1e5, 1e5],
            clip_r: 0.0,
            opacity: 1.0,
        };
        Canvas { insts: Vec::with_capacity(256), points: Vec::with_capacity(512), scale, st, stack: Vec::new(), on: 0 }
    }

    pub fn clear(&mut self, scale: f32) {
        self.insts.clear();
        self.points.clear();
        self.stack.clear();
        self.scale = scale;
        self.on = 0;
        self.st = State { k: scale, tx: 0.0, ty: 0.0, clip: [-1e5, -1e5, 1e5, 1e5], clip_r: 0.0, opacity: 1.0 };
    }

    pub fn is_empty(&self) -> bool {
        self.insts.is_empty()
    }

    // ------------------------------------------------------------- state

    pub fn save(&mut self) {
        self.stack.push(self.st);
    }
    pub fn restore(&mut self) {
        if let Some(s) = self.stack.pop() {
            self.st = s;
        }
    }
    pub fn translate(&mut self, x: f32, y: f32) {
        self.st.tx += x * self.st.k;
        self.st.ty += y * self.st.k;
    }
    /// Zoom around a point.
    pub fn zoom(&mut self, cx: f32, cy: f32, f: f32) {
        let k = self.st.k;
        self.st.tx += cx * k * (1.0 - f);
        self.st.ty += cy * k * (1.0 - f);
        self.st.k = k * f;
    }
    pub fn fade(&mut self, o: f32) {
        self.st.opacity *= o.clamp(0.0, 1.0);
    }
    pub fn opacity(&self) -> f32 {
        self.st.opacity
    }
    pub fn clip(&mut self, r: Rect, radius: f32) {
        let q = self.px(r);
        let c = self.st.clip;
        self.st.clip = [c[0].max(q[0]), c[1].max(q[1]), c[2].min(q[0] + q[2]), c[3].min(q[1] + q[3])];
        self.st.clip_r = radius * self.st.k;
    }

    fn px(&self, r: Rect) -> [f32; 4] {
        [r.x * self.st.k + self.st.tx, r.y * self.st.k + self.st.ty, r.w * self.st.k, r.h * self.st.k]
    }
    fn pt(&self, x: f32, y: f32) -> (f32, f32) {
        (x * self.st.k + self.st.tx, y * self.st.k + self.st.ty)
    }

    fn push(&mut self, mut i: Inst) {
        if self.st.opacity < 0.004 {
            return;
        }
        i.clip = self.st.clip;
        i.clip_r = self.st.clip_r;
        i.opacity = self.st.opacity;
        // Skip anything fully outside the visible part (long scrolling lists).
        let c = i.clip;
        if i.rect[0] > c[2] || i.rect[1] > c[3] || i.rect[0] + i.rect[2] < c[0] || i.rect[1] + i.rect[3] < c[1] {
            return;
        }
        for ink in [&mut i.fill0, &mut i.fill1] {
            if ink[0] < 0.0 {
                ink[1] = self.on as f32;
            }
        }
        self.insts.push(i);
    }

    // ------------------------------------------------------------ shapes

    pub fn round(&mut self, r: Rect, radius: f32, c: Color) {
        self.round4(r, [radius; 4], c, None, 0.0, Color::CLEAR);
    }

    pub fn ring(&mut self, r: Rect, radius: f32, width: f32, c: Color) {
        self.round4(r, [radius; 4], Color::CLEAR, None, width, c);
    }

    pub fn gradient(&mut self, r: Rect, radius: f32, from: Color, to: Color, angle: f32) {
        self.round4(r, [radius; 4], from, Some((to, angle)), 0.0, Color::CLEAR);
    }

    pub fn round4(&mut self, r: Rect, radii: [f32; 4], c: Color, to: Option<(Color, f32)>, border: f32, border_c: Color) {
        if r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        let s = self.px(r);
        let k = self.st.k;
        self.push(Inst {
            rect: [s[0] - 1.0, s[1] - 1.0, s[2] + 2.0, s[3] + 2.0],
            shape: s,
            radii: radii.map(|v| v * k),
            fill0: c.0,
            fill1: to.map(|t| t.0.0).unwrap_or(border_c.0),
            params: [0.0, 1.0, border * k, to.map(|t| t.1).unwrap_or(0.0)],
            extra: [if to.is_some() { 1.0 } else { 0.0 }, 0.0, 0.0, 0.0],
            ..Inst::default()
        });
    }

    pub fn shadow(&mut self, r: Rect, radius: f32, blur: f32, c: Color, outside_only: bool) {
        let s = self.px(r);
        let k = self.st.k;
        let m = blur * k * 2.6 + 2.0;
        self.push(Inst {
            rect: [s[0] - m, s[1] - m, s[2] + 2.0 * m, s[3] + 2.0 * m],
            shape: s,
            radii: [radius * k; 4],
            fill0: c.0,
            params: [1.0, blur * k, 0.0, 0.0],
            extra: [if outside_only { 1.0 } else { 0.0 }, 0.0, 0.0, 0.0],
            ..Inst::default()
        });
    }

    /// Dims the whole area `all` except the rounded box `hole`.
    pub fn spotlight(&mut self, all: Rect, hole: Rect, radius: f32, soft: f32, c: Color) {
        let k = self.st.k;
        self.push(Inst {
            rect: self.px(all),
            shape: self.px(hole),
            radii: [radius * k; 4],
            fill0: c.0,
            params: [7.0, soft * k, 0.0, 0.0],
            ..Inst::default()
        });
    }

    pub fn glass(&mut self, g: &Glass) {
        let k = self.st.k;
        let bar = self.px(g.bar);
        let panel = self.px(g.panel);
        let (bx, by) = self.pt(g.bead.0, g.bead.1);
        let br = g.bead.2 * k;
        let first = self.points.len() as u32;
        self.points.push(panel);
        self.points.push([g.panel_radius * k; 4]);
        self.points.push([bx, by, br, g.wobble * k]);
        self.points.push([g.melt_panel * k, g.melt_bead * k, g.phase, 0.34]);
        self.points.extend([g.seep[0].0, g.seep[1].0, bar]);
        self.on = first as usize + 7;

        let mut area: Option<Rect> = None;
        let mut add = |r: [f32; 4]| {
            if r[2] > 0.5 && r[3] > 0.5 {
                let r = Rect::new(r[0], r[1], r[2], r[3]);
                area = Some(area.map_or(r, |a| a.union(r)));
            }
        };
        add(bar);
        add(panel);
        if br > 0.0 {
            let w = br + g.wobble * k;
            let w = w * 1.14;
            add([bx - w, by - w, w * 2.0, w * 2.0]);
        }
        let Some(area) = area else { return };
        let area = area.grow(30.0 * k);
        self.push(Inst {
            rect: [area.x, area.y, area.w, area.h],
            shape: bar,
            radii: [g.bar_radius * k; 4],
            fill0: g.tint.0,
            params: [4.0, 0.0, 0.0, 0.0],
            extra: [g.edge * k, g.bend * k, g.blur * k, g.shadow],
            pts: [first, 7],
            ..Inst::default()
        });
    }

    /// The petals with the arrow inside. The arrow is made of the middles of its round corners, how round they are,
    /// half its width, and how strong it is.
    pub fn orb(&mut self, o: &Orb, sign: &[[f32; 2]], round: f32, half: f32, strong: f32) {
        let k = self.st.k;
        let (x, y) = self.pt(o.at.0, o.at.1);
        let r = o.r * k;
        if r < 0.5 {
            return;
        }
        let first = self.points.len() as u32;
        self.points.push([o.wobble * k, o.phase, o.flow, o.halo]);
        self.points.push([o.voice, o.speaking, o.awake.clamp(0.0, 1.0), o.flash.clamp(0.0, 1.0)]);
        self.points.push([o.head, o.busy, o.open.clamp(0.0, 1.15), 0.0]);
        self.points.extend(o.hues.0.map(|c| c.0));
        for p in sign {
            let (x, y) = self.pt(p[0], p[1]);
            self.points.push([x, y, 0.0, 1.0]);
        }
        let reach = r * if o.halo > 0.003 { 2.62 } else { 1.55 } + o.wobble * k * 1.1 + 2.0;
        self.push(Inst {
            rect: [x - reach, y - reach, reach * 2.0, reach * 2.0],
            shape: [x - r, y - r, r * 2.0, r * 2.0],
            params: [8.0, 0.0, 0.0, 0.0],
            radii: [round * k; 4],
            extra: [strong.clamp(0.0, 1.0), half * k, 0.0, 0.0],
            pts: [first, 7 + sign.len() as u32],
            ..Inst::default()
        });
    }

    /// Clear glass bubbles, one instance for all of them: `[x, y, radius, strength]`.
    /// `shine` is the light where they lie over each other.
    pub fn bubbles(&mut self, all: &[[f32; 4]], glass: Color, light: Color, shine: f32) {
        let k = self.st.k;
        let first = self.points.len() as u32;
        let mut area: Option<Rect> = None;
        for b in all {
            let ((x, y), r) = (self.pt(b[0], b[1]), b[2] * k);
            self.points.push([x, y, r, b[3]]);
            let own = Rect::new(x, y, 0.0, 0.0).grow(r * 2.3 + 2.0);
            area = Some(area.map_or(own, |a| a.union(own)));
        }
        let Some(a) = area else { return };
        let rect = [a.x, a.y, a.w, a.h];
        self.push(Inst {
            rect,
            shape: rect,
            fill0: glass.0,
            fill1: light.0,
            params: [12.0, 0.0, 0.0, 0.0],
            extra: [shine, 0.0, 0.0, 0.0],
            pts: [first, all.len() as u32],
            ..Inst::default()
        });
    }

    /// Soft light over the left edge of `area`, strongest at height `y`. `tall` is how
    /// far it spreads up and down, `reach` how far it comes in.
    pub fn leak(&mut self, area: Rect, y: f32, tall: f32, reach: f32, above: Color, below: Color) {
        let s = self.px(area);
        let k = self.st.k;
        let wide = (reach * k * 2.6).min(s[2]);
        self.push(Inst {
            rect: [s[0], s[1], wide, s[3]],
            shape: s,
            fill0: above.0,
            fill1: below.0,
            params: [13.0, 0.0, 0.0, 0.0],
            extra: [self.pt(0.0, y).1, tall * k, reach * k, 0.0],
            ..Inst::default()
        });
    }

    /// Clear glass over what was painted so far: it bends it at the rim and blurs
    /// nothing. `dark` is how much the middle hides, so words on it stay readable.
    pub fn lens(&mut self, area: Rect, radius: f32, tint: Color, dark: f32) {
        let s = self.px(area);
        let k = self.st.k;
        let radius = radius.min(area.w.min(area.h) * 0.5) * k;
        let far = 40.0 * k;
        // The rim is never wider than the round corners, or the bend would show a seam.
        let rim = (15.0 * k).min(radius.max(1.0));
        self.push(Inst {
            rect: [s[0] - far, s[1] - far, s[2] + 2.0 * far, s[3] + 2.0 * far],
            shape: s,
            radii: [radius; 4],
            fill0: tint.0,
            params: [14.0, 0.0, 0.0, 0.0],
            extra: [rim, rim * 1.5, dark, 1.0],
            ..Inst::default()
        });
    }

    /// A tile of frosted, melting colours.
    pub fn tile(&mut self, r: Rect, radius: f32, hues: &Hues, flow: f32, head: f32) {
        let s = self.px(r);
        if s[2] < 1.0 || s[3] < 1.0 {
            return;
        }
        let first = self.points.len() as u32;
        self.points.push([flow, head, 0.0, 0.0]);
        self.points.extend(hues.0.map(|c| c.0));
        self.push(Inst {
            rect: [s[0] - 1.0, s[1] - 1.0, s[2] + 2.0, s[3] + 2.0],
            shape: s,
            radii: [radius * self.st.k; 4],
            params: [9.0, 0.0, 0.0, 0.0],
            pts: [first, 5],
            ..Inst::default()
        });
    }

    /// A filled shape with three colours melting into each other from `a` to `b`.
    pub fn poly_melt(&mut self, pts: &[[f32; 2]], colours: [Color; 3], a: [f32; 2], b: [f32; 2]) {
        let (n, before) = (self.insts.len(), self.points.len());
        self.poly(pts, 0.0, colours[0], None, None);
        if self.insts.len() == n || self.points.len() == before {
            return;
        }
        let ((ax, ay), (bx, by)) = (self.pt(a[0], a[1]), self.pt(b[0], b[1]));
        self.points.push([ax, ay, bx, by]);
        self.points.push(colours[1].0);
        if let Some(i) = self.insts.last_mut() {
            i.fill1 = colours[2].0;
            i.extra[0] = 2.0;
        }
    }

    /// A solid piece of glass with round corners. `pts` are the middles of the corners.
    pub fn gem(&mut self, pts: &[[f32; 2]], round: f32, g: &Gem) {
        let (n, k) = (self.insts.len(), self.st.k);
        self.poly(pts, round, g.body, None, Some((g.shadow.0.max(0.1), g.shadow.1)));
        if self.insts.len() == n {
            return;
        }
        if let Some(i) = self.insts.last_mut() {
            let s = i.shape;
            let r = round * k;
            i.shape = [s[0] - r, s[1] - r, s[2] + 2.0 * r, s[3] + 2.0 * r];
            let more = (g.shadow.2.abs() + 2.0) * k;
            i.rect = [i.rect[0] - more, i.rect[1] - more, i.rect[2] + 2.0 * more, i.rect[3] + 2.0 * more];
            i.fill1 = g.light.0;
            i.params = [10.0, 0.0, 0.0, 0.0];
            i.extra = [g.outline, g.shadow.0 * k, g.shadow.1, g.shadow.2 * k];
        }
    }

    /// Ink in layout units: `[x, y, half width, pen down]`.
    pub fn ink(&mut self, pts: &[[f32; 4]], c: Color, outline: Option<(f32, Color)>, shadow: Option<(f32, f32)>) {
        if pts.is_empty() {
            return;
        }
        let k = self.st.k;
        let first = self.points.len() as u32;
        let (mut x0, mut y0, mut x1, mut y1, mut w) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN, 0.0f32);
        for p in pts {
            let (x, y) = self.pt(p[0], p[1]);
            let half = p[2] * k;
            self.points.push([x, y, half, p[3]]);
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
            w = w.max(half);
        }
        let ow = outline.map_or(0.0, |o| o.0 * k);
        let (sb, sa) = shadow.map_or((0.0, 0.0), |s| (s.0 * k, s.1));
        let m = w + ow + sb * 2.6 + 2.0;
        self.push(Inst {
            rect: [x0 - m, y0 - m, x1 - x0 + 2.0 * m, y1 - y0 + 2.0 * m],
            shape: [x0, y0, x1 - x0, y1 - y0],
            fill0: c.0,
            fill1: outline.map_or([0.0; 4], |o| o.1.0),
            params: [5.0, sb, ow, 0.0],
            extra: [sa, 0.0, 0.0, 0.0],
            pts: [first, pts.len() as u32],
            ..Inst::default()
        });
    }

    /// A filled shape with softened corners, optional gradient and shadow.
    pub fn poly(&mut self, pts: &[[f32; 2]], soften: f32, c: Color, to: Option<(Color, f32)>, shadow: Option<(f32, f32)>) {
        if pts.len() < 3 {
            return;
        }
        let k = self.st.k;
        let first = self.points.len() as u32;
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for p in pts {
            let (x, y) = self.pt(p[0], p[1]);
            self.points.push([x, y, 0.0, 1.0]);
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
        let (sb, sa) = shadow.map_or((0.0, 0.0), |s| (s.0 * k, s.1));
        let m = soften * k + sb * 2.6 + 2.0;
        self.push(Inst {
            rect: [x0 - m, y0 - m, x1 - x0 + 2.0 * m, y1 - y0 + 2.0 * m],
            shape: [x0, y0, x1 - x0, y1 - y0],
            radii: [soften * k; 4],
            fill0: c.0,
            fill1: to.map_or([0.0; 4], |t| t.0.0),
            params: [6.0, sb, 0.0, to.map_or(0.0, |t| t.1)],
            extra: [if to.is_some() { 1.0 } else { 0.0 }, sa, 0.0, 0.0],
            pts: [first, pts.len() as u32],
            ..Inst::default()
        });
    }

    /// A drawing that was handed to the graphics card under this number.
    pub fn art(&mut self, id: u32, r: Rect) {
        let s = self.px(r);
        let s = [s[0].round(), s[1].round(), s[2], s[3]];
        self.push(Inst { rect: s, shape: s, params: [11.0, id as f32, 0.0, 0.0], ..Inst::default() });
    }

    /// One of our own SVG icons, `size` units square, drawn up to `progress` (0 to 1).
    pub fn icon(&mut self, icon: &Icon, x: f32, y: f32, size: f32, weight: f32, c: Color, progress: f32) {
        self.icon_turned(icon, x, y, size, weight, c, progress, 0.0);
    }

    /// The same, turned around its centre. The angle is in radians.
    #[allow(clippy::too_many_arguments)]
    pub fn icon_turned(&mut self, icon: &Icon, x: f32, y: f32, size: f32, weight: f32, c: Color, progress: f32, turn: f32) {
        let f = size / 24.0;
        let (cx, cy) = (x + size * 0.5, y + size * 0.5);
        let (sin, cos) = turn.sin_cos();
        let spin = |px: f32, py: f32| {
            let (dx, dy) = (px - cx, py - cy);
            (cx + dx * cos - dy * sin, cy + dx * sin + dy * cos)
        };
        for shape in &icon.fills {
            let pts: Vec<[f32; 2]> = shape.iter().map(|p| spin(x + p[0] * f, y + p[1] * f).into()).collect();
            self.poly(&pts, 0.0, c, None, None);
        }
        if !icon.ink.is_empty() {
            let mut pts = icon.partial(progress, x, y, f, weight);
            for p in &mut pts {
                (p[0], p[1]) = spin(p[0], p[1]);
            }
            self.ink(&pts, c, None, None);
        }
    }

    /// Words that were already shaped at this screen scale.
    pub fn text(&mut self, t: &Rc<Shaped>, x: f32, y: f32, c: Color, shimmer: Option<Shimmer>) {
        self.text_toned(t, x, y, c, &[], shimmer, &[]);
    }

    /// Words whose marked parts have their own colours. `shown` says for each word
    /// how far it has arrived, 0 to 1; words without a number are fully there.
    #[allow(clippy::too_many_arguments)]
    pub fn text_toned(&mut self, t: &Rc<Shaped>, x: f32, y: f32, c: Color, tones: &[Color], shimmer: Option<Shimmer>, shown: &[f32]) {
        let (px, py) = self.pt(x, y);
        let zoom = self.st.k / self.scale;
        let still = (zoom - 1.0).abs() < 1e-3;
        let (px, py) = if still { (px.round(), py.round()) } else { (px, py) };
        let (sc, sw, light) = match shimmer {
            Some(s) => (s.center * self.st.k + self.st.tx, s.width * self.st.k, s.light),
            None => (0.0, 0.0, c),
        };
        for g in &t.glyphs {
            let here = shown.get(g.word as usize).copied().unwrap_or(1.0);
            if here <= 0.0 {
                continue;
            }
            // A word floats up into its place while it appears.
            let rise = (1.0 - here) * 4.5 * self.st.k;
            let r = [px + g.x * zoom, py + g.y * zoom + rise, g.w * zoom, g.h * zoom];
            let mut own = tones.get((g.tone as usize).wrapping_sub(1)).copied().unwrap_or(c);
            own.0[3] *= here;
            self.push(Inst {
                rect: r,
                shape: r,
                fill0: own.0,
                fill1: light.0,
                params: [if g.colour { 3.0 } else { 2.0 }, sc, sw, 0.0],
                extra: [g.u, g.v, g.w, g.h],
                ..Inst::default()
            });
        }
    }
}
