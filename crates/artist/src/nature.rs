//! Trees, grass, flowers, snow and stars. They are painted with strokes at their
//! place in the world, never built as solid shapes: this is how a painter does it.

use crate::brush::{Back, Stroke, Tip};
use crate::ground;
use crate::math::{Dice, V3, fbm, linear, mix, noise, step, tone, v};
use crate::pool;
use crate::render::{GROUND, SKY};
use crate::scene::*;
use crate::skin::{deeper, lighter};
use crate::sky;
use crate::world::{Shade, World};

/// A tree that has found its place.
#[derive(Clone, Copy, Debug)]
pub struct Tree {
    grow: Grow,
    at: V3,
    high: f32,
    ink: V3,
    ink2: V3,
    snow: f32,
    seed: u64,
}

fn is_tree(g: Grow) -> bool {
    matches!(g, Grow::Conifers | Grow::Pines | Grow::Trees | Grow::Bare | Grow::Bushes)
}

/// Rocks are solid, so they become parts before the world is measured.
pub fn rocks(scene: &Scene, mid: V3, size: f32) -> Vec<Part> {
    let mut out = Vec::new();
    for (i, s) in scene.scatter.iter().enumerate().filter(|s| s.1.grow == Grow::Rocks) {
        let mut d = Dice::new(scene.seed, 900 + i as u64);
        let a = s.area.unwrap_or([mid.x - size * 2.2, mid.z - size * 1.6, mid.x + size * 2.2, mid.z + size * 0.8]);
        let [lo, hi] = s.size.unwrap_or([size * 0.05, size * 0.20]);
        for k in 0..s.count.min(70) {
            let r = mix(lo, hi, d.one().powi(2)) * 0.5;
            let at = v(d.from(a[0], a[2]), scene.level + r * 0.25, d.from(a[1], a[3]));
            // Rocks in the middle of the subject would only be in the way.
            if s.area.is_none() && (at - v(mid.x, at.y, mid.z)).len() < size * 0.7 {
                continue;
            }
            let ink = s.inks.first().copied().unwrap_or(linear(v(0.50, 0.49, 0.48)));
            let mut stuff = Stuff::new(Kind::Stone, ink);
            stuff.ink2 = s.inks.get(1).copied();
            // Three different rocks are enough when each lies another way round.
            let form = k % 3;
            stuff.lumpy = (0.16 + 0.05 * form as f32, 0.9 + 0.3 * form as f32);
            let shape = Shape { form: Form::Egg { at: v(form as f32 * 3.0, 0.0, 0.0), r: v(1.0, 0.68 + 0.1 * form as f32, 0.84), turn: Turn::NONE }, blend: 0.0, cut: false };
            let place = Place { turn: Turn::new(d.from(0.0, 360.0), d.off(12.0), d.off(12.0)), size: r, at };
            let place = Place { at: place.at - place.turn.on(v(form as f32 * 3.0, 0.0, 0.0)) * r, ..place };
            let mut tints = vec![];
            let snowy = scene.ground.as_ref().is_some_and(|g| g.soil == Soil::Snow);
            if s.snow > 0.0 || snowy {
                tints.push(Tint { ink: v(0.88, 0.91, 0.96), spots: vec![Where::Up(1.05 - 0.6 * s.snow.max(if snowy { 0.6 } else { 0.0 }))], soft: None, strength: 1.0, place: Place::HOME });
            }
            out.push(Part { shapes: vec![shape], tints, ..Part::new(stuff, place) });
        }
    }
    out
}

use crate::math::{Place, Turn};

/// Finds a place for every tree. Trees without an area stand behind the subject.
pub fn plant(w: &World) -> Vec<Tree> {
    let mut out: Vec<Tree> = Vec::new();
    let w0 = &w.view;
    let away = (w.mid - w0.eye).len();
    for (i, s) in w.scene.scatter.iter().enumerate().filter(|s| is_tree(s.1.grow)) {
        let mut d = Dice::new(w.scene.seed, 100 + i as u64);
        let bush = s.grow == Grow::Bushes;
        let [lo, hi] = s.size.unwrap_or(if bush { [w.size * 0.25, w.size * 0.55] } else { [w.size * 1.5, w.size * 3.0] });
        let green = match s.grow {
            Grow::Conifers | Grow::Pines => v(0.11, 0.23, 0.22),
            Grow::Bare => v(0.27, 0.23, 0.21),
            _ => v(0.33, 0.43, 0.16),
        };
        let ink = s.inks.first().copied().unwrap_or(linear(green));
        let ink2 = s.inks.get(1).copied().unwrap_or(if matches!(s.grow, Grow::Bare) { ink } else { lighter(ink).mix(ink, 0.4) });
        let mine = out.len();
        // Trees do not grow in open water: without an area they stand on the far shore.
        let at_sea = w.scene.ground.as_ref().is_some_and(|g| g.soil == Soil::Water);
        for k in 0..s.count.min(MOST_TREES.saturating_sub(out.len())) {
            let mut best = (f32::MIN, V3::default());
            for _ in 0..6 {
                let at = match s.area {
                    Some(a) => v(d.from(a[0], a[2]), 0.0, d.from(a[1], a[3])),
                    None => {
                        let far = away * if at_sea { d.from(5.0, 6.5) } else { mix(1.7, 6.0, d.one().powf(1.5)) };
                        let half = far * (w0.wide as f32 * 0.5 / w0.focal) * 1.15;
                        let flat = v(w0.fwd.x, 0.0, w0.fwd.z).unit();
                        v(w0.eye.x, 0.0, w0.eye.z) + flat * far + w0.right * d.from(-half, half)
                    }
                };
                // The freest of a few places: trees keep apart from each other.
                let free = out[mine..].iter().map(|t| (t.at - at).len()).fold(1e6, f32::min);
                if free > best.0 {
                    best = (free, at);
                }
            }
            let mut at = best.1;
            at.y = w.scene.level + ground::height(w, at.x, at.z);
            let wild = 1.0 + d.off(0.10);
            out.push(Tree { grow: s.grow, at, high: d.from(lo, hi), ink: ink * wild, ink2: ink2 * wild, snow: s.snow, seed: (i * 1000 + k) as u64 });
        }
    }
    out
}

pub fn shades(trees: &[Tree]) -> Vec<Shade> {
    trees
        .iter()
        .map(|t| {
            let (wide, ball, thick) = match t.grow {
                Grow::Conifers => (0.17, 0.0, 0.70),
                Grow::Pines => (0.16, 1.0, 0.45),
                Grow::Trees => (0.36, 1.0, 0.75),
                Grow::Bare => (0.30, 1.0, 0.25),
                _ => (0.6, 0.0, 0.8),
            };
            Shade { at: t.at, high: t.high, wide: t.high * wide, ball, thick }
        })
        .collect()
}

/// The strokes of one tree, in pixels, with the light of the scene already mixed into its colours.
struct Easel<'a> {
    w: &'a World,
    d: Dice,
    out: Vec<Stroke>,
    far: f32,
    /// Pixels per unit.
    k: f32,
    /// Sun from the right is above 0.
    sun: f32,
    lit: f32,
    /// Below 1 when many trees share the work: fewer and broader strokes.
    fine: f32,
    /// The air in front of the tree from its foot to its top: what is left of its own colour, and the colour of the air.
    veil: [(f32, V3); 6],
    base: f32,
    tall: f32,
}

/// The air before a tree. Far leaves take the colour of the air, but a tree is never paler than
/// the sky behind it: it stands dark against the light, or it would look like salt.
fn veil(w: &World, t: &Tree) -> [(f32, V3); 6] {
    std::array::from_fn(|i| {
        let p = t.at + v(0.0, t.high * i as f32 / 5.0, 0.0);
        let way = p - w.view.from();
        let (far, d) = (way.len(), way.unit());
        let left = (w.air(v(1.0, 1.0, 1.0), far, d) - w.air(V3::default(), far, d)).x.clamp(0.0, 1.0);
        let air = w.air(V3::default(), far, d) / (1.0 - left).max(1e-3);
        let sky = sky::colour(w, v(d.x, d.y.max(0.02), d.z).unit());
        let green = t.ink / t.ink.most().max(1e-3);
        let air = air.mix(sky, 0.35);
        let dark = air * (sky.grey() / air.grey().max(1e-3)).min(1.0) * 0.72;
        // At the very end of the view a tree dissolves after all.
        (left.max(0.06), dark.mix(dark * green * (dark.grey() / (dark * green).grey().max(1e-3)), 0.30))
    })
}

impl Easel<'_> {
    fn mixed(&self, ink: V3, sun: f32, sky: f32) -> V3 {
        let q = &self.w.light;
        ink * (q.sun * (sun * self.lit) + q.sky * sky) + q.sun * (0.010 * sun)
    }
    /// A colour in the light of its place, seen through the air at this height of the picture.
    fn seen(&self, c: V3, y: f32) -> V3 {
        let k = ((self.base - y) / self.tall * 5.0).clamp(0.0, 4.999);
        let (a, b) = (self.veil[k as usize], self.veil[k as usize + 1]);
        let left = mix(a.0, b.0, k.fract());
        tone(c * left + a.1.mix(b.1, k.fract()) * (1.0 - left))
    }
    fn put(&mut self, a: [f32; 2], bend: [f32; 2], b: [f32; 2], w: f32, ink: V3, tip: Tip) {
        let order = self.out.len() as f32;
        let ink = self.seen(ink, bend[1]);
        let mut s = Stroke::new(a, bend, b, w, ink, self.far);
        s.tip = tip;
        s.slack = 0.0;
        // Strokes of one tree keep their own order.
        s.key = self.far - order * self.far * 1e-7;
        s.seed = self.d.bits() as u32;
        self.out.push(s);
    }
    fn vary(&mut self, c: V3, k: f32) -> V3 {
        c * self.d.off(k).exp()
    }
}

pub fn trees(w: &World, trees: &[Tree]) -> Vec<Stroke> {
    let made = pool::each(trees.len(), |i| {
        let t = &trees[i];
        let Some((at, far)) = w.view.see(t.at) else { return vec![] };
        let k = 1.0 / w.view.pixel((t.at - w.view.eye).dot(w.view.fwd).max(1e-3));
        let h = t.high * k;
        let wide = w.view.wide as f32;
        if h < 2.0 || at[0] < -h * 0.6 || at[0] > wide + h * 0.6 || at[1] - h > w.view.tall as f32 {
            return vec![];
        }
        let lit = w.sunlit(t.at + v(0.0, t.high * 0.6, 0.0) + w.light.sun_at * (t.high * 0.55), v(0.0, 1.0, 0.0));
        let mut e = Easel { w, d: Dice::new(w.scene.seed ^ 0x77, t.seed), out: vec![], far, k, veil: veil(w, t), base: at[1], tall: h, sun: w.light.sun_at.dot(w.view.right), lit: 0.35 + 0.65 * lit, fine: (36.0 / trees.len() as f32).min(1.0) };
        // In a mirror image the tree hangs down.
        let down = if w.view.flip.is_some() { -1.0 } else { 1.0 };
        if w.scene.ground.as_ref().is_some_and(|g| g.soil == Soil::Water) {
            shore(&mut e, t, at, h);
        }
        match t.grow {
            Grow::Conifers => fir(&mut e, t, at, h),
            Grow::Pines => pine(&mut e, t, at, h),
            Grow::Trees => crown(&mut e, t, at, h, true),
            Grow::Bushes => crown(&mut e, t, at, h, false),
            _ => bare(&mut e, t, at, h),
        }
        if down < 0.0 {
            for s in &mut e.out {
                for p in &mut s.p {
                    p[1] = 2.0 * at[1] - p[1];
                }
            }
        }
        let _ = e.k;
        e.out
    });
    made.into_iter().flatten().collect()
}

fn snow_inks(e: &Easel) -> (V3, V3) {
    (e.mixed(v(0.78, 0.83, 0.93), 0.04, 0.62), e.mixed(v(0.92, 0.92, 0.94), 0.55, 0.8))
}

/// Drooping boughs from the top down, each a dark limb hung with needles.
fn fir(e: &mut Easel, t: &Tree, [x, base]: [f32; 2], h: f32) {
    let half = h * e.d.from(0.17, 0.24);
    let (lo, hi, warm) = (e.mixed(t.ink, 0.02, 0.42), e.mixed(t.ink2, 0.14, 0.75), e.mixed(t.ink2, 0.85, 0.7));
    let (cold, bright) = snow_inks(e);
    // Few and heavy boughs with gaps between them; many even ones look like a feather.
    let w = (h * 0.0085).clamp(0.8, 4.5);
    let rows = (8.0 + h / 24.0).clamp(7.0, 30.0) as usize;
    let trunk = e.mixed(v(0.10, 0.065, 0.045), 0.15, 0.6);
    let top = [x + e.d.off(h * 0.01), base - h];
    e.put([x, base + h * 0.01], [x, base - h * 0.5], top, h * 0.034, trunk, Tip::Blade);
    for i in 0..rows {
        let f = (i as f32 + e.d.one()) / rows as f32;
        let y = base - h * (1.0 - f) * 0.96 - h * 0.035;
        let first = if e.d.one() < 0.5 { -1.0 } else { 1.0 };
        for sd in [first, -first] {
            let l = half * (0.08 + 0.92 * f.powf(0.8)) * e.d.from(0.45, 1.18);
            let dr = e.d.from(0.06, 0.38) + 0.30 * f;
            let tip = [x + sd * l, (y + l * dr).min(base - 1.0)];
            let root = [x - sd * l * 0.12, y - l * 0.10];
            let bow = |a: [f32; 2], b: [f32; 2], up: f32| [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5 - up];
            let ink = lo * 0.85;
            e.put(root, bow(root, tip, l * 0.10), tip, w * 1.3 + l * 0.075, ink, Tip::Hair);
            let n = (4.0 + l / (w * 0.9) * e.fine).clamp(4.0, 64.0) as usize;
            for _ in 0..n {
                let q = e.d.one().powf(0.8);
                let a = [root[0] + (tip[0] - root[0]) * q + e.d.off(w * 0.3), root[1] + (tip[1] - root[1]) * q - l * 0.36 * q * (1.0 - q) + e.d.off(w * 0.3)];
                let long = (l * 0.17 + w * 2.3) * e.d.from(0.6, 1.3) * (1.1 - 0.5 * q);
                let an = dr + e.d.from(0.05, 1.25);
                let b = [a[0] + sd * an.cos() * long, (a[1] + an.sin() * long).min(base + e.d.off(2.0))];
                let light = (0.42 + sd * e.sun * 0.42 + e.d.off(0.25) - (an - dr) * 0.3).clamp(0.0, 1.0);
                let c = lo.mix(hi, light).mix(warm, (light - 0.55).max(0.0) * 1.5);
                let c = e.vary(c, 0.10);
                let wd = e.d.from(0.45, 0.95) * w;
                e.put(a, bow(a, b, long * 0.06), b, wd, c, Tip::Hair);
            }
            if t.snow > 0.0 && e.d.one() < t.snow * 0.9 {
                for _ in 0..(n / 4).max(2) {
                    let q = e.d.from(0.15, 1.0).powf(0.7);
                    let a = [root[0] + (tip[0] - root[0]) * q - sd * l * 0.05, root[1] + (tip[1] - root[1]) * q - l * 0.36 * q * (1.0 - q) - w * 0.6];
                    let long = l * e.d.from(0.07, 0.26);
                    let b = [a[0] + sd * long, a[1] + long * (dr + 0.15)];
                    let k = (0.45 + sd * e.sun * 0.5 + e.d.off(0.25)).clamp(0.0, 1.0);
                    let wd = e.d.from(0.5, 1.6) * w;
                    e.put(a, bow(a, b, long * 0.10), b, wd, cold.mix(bright, k), Tip::Leaf);
                }
            }
        }
    }
}

fn trunk(e: &mut Easel, ink: V3, a: [f32; 2], b: [f32; 2], w0: f32, w1: f32) {
    let (dark, mid, warm) = (e.mixed(ink, 0.0, 0.28), e.mixed(ink, 0.10, 0.80), e.mixed(lighter(ink), 0.80, 0.7));
    // The far side catches the blue of the sky.
    let cool = e.mixed(v(0.30, 0.33, 0.40), 0.0, 0.42);
    let at = |q: f32| [a[0] + (b[0] - a[0]) * q, a[1] + (b[1] - a[1]) * q, w0 + (w1 - w0) * q + w0 * 0.38 * (1.0 - q / 0.12).max(0.0).powi(3)];
    let steps = 24;
    for i in 0..steps {
        let f = |i: usize, o: f32| ((i as f32 + o) / steps as f32).powf(1.6);
        let (p, q) = (at(f(i, 0.0)), at(f(i, 1.3).min(1.0)));
        e.put([p[0], p[1]], [(p[0] + q[0]) * 0.5, (p[1] + q[1]) * 0.5], [q[0], q[1]], (p[2] + q[2]) * 0.5, dark, Tip::Flat);
    }
    if w0 < 2.5 {
        return;
    }
    let long = ((b[1] - a[1]).abs() + (b[0] - a[0]).abs()).max(1.0);
    let n = (long / (w0.powf(0.62) * 2.3 + 5.0) * w0 / (0.17 * w0.powf(0.72) + 0.7) * 1.5).clamp(6.0, 1400.0) as usize;
    for _ in 0..n {
        let (q, u) = (e.d.one(), e.d.from(-0.5, 0.5));
        let p = at(q);
        let l = (e.d.from(1.2, 3.4) * w0.powf(0.62) + 5.0) / long;
        let o = at((q + l).min(1.0));
        let s = [p[0] + u * p[2], p[1]];
        let t = [o[0] + u * o[2] + e.d.off(w0 * 0.04), o[1]];
        let sunny = u * 2.0 * e.sun;
        let k = e.d.one();
        let c = dark.mix(mid, k * k).mix(warm, step(0.35, 0.95, sunny) * e.d.from(0.0, 1.0)).mix(cool, step(0.45, 0.95, -sunny) * e.d.from(0.0, 0.7));
        let c = e.vary(c, 0.14);
        let wd = e.d.from(0.10, 0.24) * w0.powf(0.72) + 0.7;
        let m = [(s[0] + t[0]) * 0.5 + e.d.off(w0 * 0.03), (s[1] + t[1]) * 0.5];
        e.put(s, m, t, wd, c, Tip::Hair);
    }
}

/// The strip of dark land that a tree by the water stands on.
fn shore(e: &mut Easel, t: &Tree, [x, y]: [f32; 2], h: f32) {
    let (dark, light) = (e.mixed(deeper(t.ink), 0.02, 0.35), e.mixed(t.ink, 0.25, 0.6));
    for i in 0..26 {
        let (l, w) = (h * e.d.from(0.25, 0.9), (h * e.d.from(0.02, 0.05)).max(1.0));
        let at = [x + e.d.off(h * 0.7), y - w * 0.4 - h * 0.012 * (i % 3) as f32];
        let c = dark.mix(light, if i % 3 == 0 { 0.1 } else { e.d.one() * 0.6 });
        e.put([at[0] - l, at[1] + w * 0.3], [at[0], at[1] - w * 0.4], [at[0] + l, at[1] + w * 0.3], w, c, Tip::Leaf);
    }
}

/// Snow or grass comes up around the foot of a trunk, or it would stand there like a cut post.
fn foot_of(e: &mut Easel, [x, y]: [f32; 2], w: f32) {
    let Some(g) = &e.w.scene.ground else { return };
    if matches!(g.soil, Soil::Water | Soil::Floor | Soil::Table) || w < 5.0 {
        return;
    }
    let ink = g.ink.unwrap_or(ground::usual(g.soil));
    let (dark, bright) = (e.mixed(ink, 0.03, 0.62), e.mixed(ink, 0.62, 0.95));
    let grass = g.soil == Soil::Grass;
    for i in 0..(14.0 + w * 0.5).min(70.0) as usize {
        let u = e.d.from(-1.25, 1.25);
        let c = dark.mix(bright, (0.5 + 0.45 * u * e.sun + e.d.off(0.25)).clamp(0.0, 1.0));
        let low = y + w * (0.10 - 0.16 * (1.0 - u * u).max(0.0)) + w * 0.10 * i as f32 / 40.0;
        if grass {
            let tip = [x + u * w + e.d.off(w * 0.15), low - w * e.d.from(0.15, 0.5)];
            e.put([x + u * w, low + w * 0.1], [x + u * w, low - w * 0.1], tip, w * 0.05 + 0.8, c, Tip::Hair);
        } else {
            let (l, wd) = (w * e.d.from(0.25, 0.6), w * e.d.from(0.10, 0.22));
            e.put([x + u * w - l, low + w * 0.05], [x + u * w, low - w * 0.06], [x + u * w + l, low + w * 0.05], wd, c, Tip::Leaf);
        }
    }
}

/// A bare stem that leaves the picture at the top, with tufted boughs.
fn pine(e: &mut Easel, t: &Tree, [x, base]: [f32; 2], h: f32) {
    let w = (h * 0.045).max(1.2);
    let bark = v(0.115, 0.070, 0.052);
    let lean = e.d.off(0.02);
    let (lo, hi) = (e.mixed(t.ink, 0.03, 0.45), e.mixed(t.ink2, 0.35, 0.95));
    let (cold, bright) = snow_inks(e);
    let boughs = 16;
    for i in 0..boughs {
        if i == boughs / 2 {
            trunk(e, bark, [x, base], [x + lean * h, base - h], w, w * 0.45);
            foot_of(e, [x, base], w);
        }
        let f = e.d.from(0.28, 1.0);
        let y = base - h * f;
        let sd = if e.d.one() < 0.5 { -1.0 } else { 1.0 };
        let l = h * e.d.from(0.08, 0.20) * (1.25 - 0.6 * f);
        let root = [x + lean * h * f, y];
        let tip = [sd * l, l * e.d.from(0.05, 0.35)];
        let at = |q: f32| [root[0] + tip[0] * q, root[1] + tip[1] * q - l * 0.3 * q * (1.0 - q)];
        let limb = e.mixed(bark, 0.12, 0.5);
        e.put(root, at(0.5), at(1.0), w * 0.24 + 0.8, limb, Tip::Blade);
        let n = (l * 0.9 * e.fine).clamp(8.0, 150.0) as usize;
        let fine = (w * 0.06).max(0.8);
        for _ in 0..n {
            let q = e.d.one().powf(0.75) * 0.95 + 0.05;
            let tw = e.d.from(0.0, l * 0.22 * (1.1 - q));
            let an = e.d.from(-0.5, 1.2);
            let p = at(q);
            let a = [p[0] + sd * an.cos() * tw, p[1] + an.sin() * tw];
            let an = an + e.d.off(0.6);
            let long = (3.0 + l * 0.075) * e.d.from(0.6, 1.3);
            let b = [a[0] + sd * an.cos() * long, a[1] + an.sin() * long];
            let k = (0.4 + sd * e.sun * 0.35 + e.d.off(0.3) - an * 0.2).clamp(0.0, 1.0);
            let wd = fine * e.d.from(0.7, 1.4);
            e.put(a, [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5 + 0.6], b, wd, lo.mix(hi, k), Tip::Hair);
        }
        if t.snow > 0.0 && e.d.one() < t.snow * 1.2 {
            for _ in 0..n / 5 {
                let q = e.d.from(0.08, 0.97);
                let p = at(q);
                let long = e.d.from(0.05, 0.12) * l;
                let k = (0.45 + sd * e.sun * 0.5 + e.d.off(0.3)).clamp(0.0, 1.0);
                let a = [p[0] + e.d.off(2.0), p[1] - w * 0.10];
                let wd = e.d.from(0.10, 0.22) * w;
                e.put(a, [a[0] + sd * long * 0.5, a[1]], [a[0] + sd * long, a[1] + long * 0.2], wd, cold.mix(bright, k), Tip::Leaf);
            }
        }
    }
}

/// Branches that fork again and again.
fn fork(e: &mut Easel, ink: V3, a: [f32; 2], an: f32, l: f32, w: f32, deep: u32, ends: &mut Vec<[f32; 2]>) {
    let b = [a[0] + an.cos() * l, a[1] - an.sin() * l];
    let m = [(a[0] + b[0]) * 0.5 + e.d.off(l * 0.07), (a[1] + b[1]) * 0.5 + e.d.off(l * 0.07)];
    if w > 5.0 {
        trunk(e, ink, a, b, w, w * 0.75);
    } else {
        let sun = (0.25 + 0.5 * e.sun * -(an.sin())).clamp(0.02, 0.6);
        let c = e.mixed(ink, sun, 0.5);
        let c = e.vary(c, 0.1);
        e.put(a, m, b, w, c, if deep == 0 { Tip::Blade } else { Tip::Flat });
    }
    if deep == 0 || l < 2.0 {
        ends.push(b);
        return;
    }
    let n = if e.d.one() < 0.35 { 3 } else { 2 };
    for i in 0..n {
        let spread = (i as f32 - (n - 1) as f32 * 0.5) * e.d.from(0.45, 0.85) + e.d.off(0.15);
        // Branches turn towards the light above.
        let to = an + spread + (1.57 - an - spread) * 0.10;
        let long = l * e.d.from(0.66, 0.86);
        fork(e, ink, b, to, long, w * 0.66, deep - 1, ends);
    }
}

fn bare(e: &mut Easel, t: &Tree, at: [f32; 2], h: f32) {
    let deep = if h > 260.0 { 7 } else if h > 90.0 { 6 } else { 4 };
    let lean = 1.57 + e.d.off(0.08);
    fork(e, t.ink, at, lean, h * 0.27, (h * 0.045).max(1.0), deep, &mut Vec::new());
    foot_of(e, at, h * 0.045);
}

/// One mass of leaves at the end of a bough.
struct Mass {
    at: [f32; 2],
    r: f32,
    /// -1 behind the trunk, 1 in front.
    deep: f32,
}

/// A crown of leaves: boughs carry separate masses with sky between them. Each mass is dark below,
/// light towards the sun, and only its rim shows single leaves.
fn crown(e: &mut Easel, t: &Tree, [x, base]: [f32; 2], h: f32, stem: bool) {
    let bark = v(0.13, 0.085, 0.055);
    let l = e.w.light.sun_at;
    let sun = v(l.dot(e.w.view.right), l.dot(e.w.view.up), -l.dot(e.w.view.fwd)).unit();
    // Broad oaks, round limes and tall elms.
    let habit = e.d.one();
    let (rx, ry) = if stem { (h * mix(0.27, 0.42, habit), h * mix(0.34, 0.27, habit)) } else { (h * 0.72, h * 0.46) };
    let cy = if stem { base - h + ry * 1.02 } else { base - h * 0.44 };
    let lean = e.d.off(0.05);
    let n = if h > 220.0 { 17 } else if h > 90.0 { 13 } else { 9 };
    let mut masses: Vec<Mass> = Vec::new();
    for i in 0..n {
        // Spread evenly around the crown, most of them near its outline.
        let turn = i as f32 * 2.399 + e.d.off(0.5);
        let out = ((i as f32 + 0.6) / n as f32).sqrt() * e.d.from(0.80, 1.0);
        let at = [x + lean * h + turn.cos() * out * rx * 0.86, cy - turn.sin() * out * ry * 0.84];
        let low = ((at[1] - cy) / ry).max(0.0);
        masses.push(Mass { at, r: ry * e.d.from(0.26, 0.44) * (1.0 - 0.30 * low), deep: e.d.from(-1.0, 1.0) });
    }
    masses.sort_by(|a, b| a.deep.total_cmp(&b.deep));
    let leaf = ((h * 0.0080).clamp(1.5, 7.0) / e.fine.powf(0.35)).min(ry * 0.10 + 1.0);
    let split = [x + lean * h * 0.5, base - h * e.d.from(0.24, 0.34)];
    let front = masses.iter().position(|m| m.deep > -0.15).unwrap_or(0);
    for (i, m) in masses.iter().enumerate() {
        if stem && i == front {
            // The trunk and its boughs, seen through the gaps; a third of the masses hang before them.
            let w = (h * mix(0.040, 0.058, habit)).max(1.0);
            let top = [x + lean * h, cy + ry * 0.10];
            trunk(e, bark, [x, base], split, w, w * 0.70);
            let limb = e.mixed(bark, 0.10, 0.42);
            let bow = [mix(split[0], top[0], 0.5) + e.d.off(w * 0.6), mix(split[1], top[1], 0.5)];
            e.put(split, bow, top, w * 0.62, limb, Tip::Blade);
            for m in &masses {
                let from = [mix(split[0], top[0], e.d.from(0.0, 0.55)), mix(split[1], top[1], e.d.from(0.0, 0.55))];
                let to = [m.at[0], m.at[1] + m.r * 0.35];
                let bow = [mix(from[0], to[0], 0.55), mix(from[1], to[1], 0.35)];
                let c = e.vary(limb, 0.12);
                e.put(from, bow, to, (w * 0.34).max(0.9), c, Tip::Blade);
            }
            foot_of(e, [x, base], w);
        }
        mass(e, t, m, [x + lean * h, cy, rx, ry], sun, leaf);
    }
}

fn mass(e: &mut Easel, t: &Tree, m: &Mass, [cx, cy, rx, ry]: [f32; 4], sun: V3, leaf: f32) {
    let near = 0.5 + 0.5 * m.deep;
    let hue = e.d.off(0.05);
    let own = v(1.0 + hue, 1.0, 1.0 - hue);
    let dark = deeper(t.ink);
    // A mass is a heap of smaller tufts, flat below and round above.
    let tufts = ((m.r / leaf) * 0.9).clamp(4.0, 11.0) as usize;
    let mut spots: Vec<([f32; 2], f32)> = (0..tufts)
        .map(|i| {
            let a = i as f32 * 2.399 + e.d.off(0.6);
            let q = ((i as f32 + 0.4) / tufts as f32).sqrt();
            ([m.at[0] + a.cos() * q * m.r * 1.05, m.at[1] - a.sin() * q * m.r * if a.sin() > 0.0 { 0.80 } else { 0.42 }], m.r * e.d.from(0.30, 0.52))
        })
        .collect();
    // The lower ones first: the upper tufts lie over them.
    spots.sort_by(|a, b| b.0[1].total_cmp(&a.0[1]));
    for (at, r) in spots {
        for layer in 0..3 {
            let size = [2.7, 1.7, 1.0][layer] * leaf;
            let cover = [1.25, 1.5, 1.25][layer];
            let n = (r * r * 3.1 * cover / (size * size * 0.75) * mix(0.55, 1.0, e.fine)).clamp(3.0, 220.0) as usize;
            for _ in 0..n {
                let a = e.d.from(0.0, 6.283);
                let q = e.d.one().sqrt() * [0.92, 1.0, 1.16][layer];
                let (nx, ny) = (a.cos() * q, a.sin() * q);
                let nz = (1.0 - (nx * nx + ny * ny)).max(0.0).sqrt();
                let p = [at[0] + nx * r, at[1] - ny * r * 0.86];
                // The tuft, its mass and the whole crown together decide how much light a leaf gets.
                let part = v((p[0] - m.at[0]) / m.r, (m.at[1] - p[1]) / m.r, 0.45);
                let whole = v((p[0] - cx) / rx, (cy - p[1]) / ry, 0.45);
                let face = (v(nx, ny, nz) * 0.42 + part * 0.40 + whole * 0.34).dot(sun) + e.d.off(0.13);
                let up = (0.5 + 0.30 * part.y + 0.22 * whole.y + 0.10 * ny).clamp(0.0, 1.0);
                if layer == 2 && face < 0.34 && q < 0.9 {
                    continue;
                }
                let k = step(0.02, 0.95, face) * mix(0.45, 1.0, near);
                let sky = mix(0.16, 0.62, up) * mix(0.62, 1.0, near);
                let c = match layer {
                    0 => e.mixed(dark, 0.05 * k, sky * 0.62),
                    1 => e.mixed(dark.mix(t.ink, 0.35 + 0.65 * k).mix(t.ink2, 0.45 * k), 0.60 * k, sky),
                    _ => e.mixed(t.ink.mix(t.ink2, 0.35 + 0.65 * k), 0.95 * k, sky * 1.05),
                };
                let c = e.vary(c * own, 0.09);
                let an = e.d.from(-0.5, 3.64);
                let long = size * e.d.from(0.9, 1.7);
                let b = [p[0] + an.cos() * long, p[1] - an.sin() * long * 0.55 + long * 0.25];
                let wd = size * e.d.from(0.50, 0.85);
                let bow = [(p[0] + b[0]) * 0.5 + e.d.off(long * 0.12), (p[1] + b[1]) * 0.5 - long * 0.10];
                e.put(p, bow, b, wd, c, Tip::Leaf);
            }
        }
        if t.snow > 0.0 {
            let (cold, bright) = snow_inks(e);
            for _ in 0..(r / leaf * t.snow * 1.6) as usize {
                let a = e.d.from(0.5, 2.6);
                let p = [at[0] + a.cos() * r, at[1] - a.sin() * r * 0.86];
                let k = (0.5 + a.cos() * e.sun * 0.5 + e.d.off(0.2)).clamp(0.0, 1.0);
                let wd = leaf * e.d.from(0.9, 2.0);
                e.put(p, [p[0] + wd, p[1] - 1.0], [p[0] + wd * 2.0, p[1] + wd * 0.3], wd, cold.mix(bright, k), Tip::Leaf);
            }
        }
    }
}

/// Everything small that is strewn over the picture.
pub fn strew(w: &World, back: &[Back]) -> Vec<Stroke> {
    let mut out = Vec::new();
    for (i, s) in w.scene.scatter.iter().enumerate() {
        let mut d = Dice::new(w.scene.seed, 5000 + i as u64);
        match s.grow {
            Grow::Grass | Grow::Reeds | Grow::Flowers | Grow::Fallen => out.extend(field(w, s, i)),
            Grow::Snowflakes | Grow::Rain | Grow::Embers => falling(w, s, &mut d, &mut out),
            Grow::Stars => stars(w, s, back, &mut d, &mut out),
            Grow::Birds => birds(w, s, &mut d, &mut out),
            _ => {}
        }
    }
    if w.scene.ground.as_ref().is_some_and(|g| g.soil == Soil::Grass) {
        out.extend(meadow(w));
    }
    if w.scene.ground.as_ref().is_some_and(|g| g.soil == Soil::Snow) && w.view.flip.is_none() {
        sparkle(w, back, &mut out);
    }
    out
}

/// The light at the foot of something on the ground: sun and open sky. None where nothing can grow.
fn foot(w: &World, x: f32, z: f32, wade: bool) -> Option<(V3, f32, f32)> {
    let p = v(x, w.scene.level + ground::height(w, x, z), z);
    if w.field.at(p + v(0.0, w.size * 0.02, 0.0)) < w.size * 0.004 {
        return None;
    }
    let s = ground::spot(w, p, w.size * 0.01)?;
    if s.water > 0.4 && !wade {
        return None;
    }
    let up = v(0.0, 1.0, 0.0);
    Some((p, w.sunlit(p, up), w.open(p, up, w.size * 0.3, None)))
}

/// Grass wherever the ground is a meadow: as dense in the distance as in front.
fn meadow(w: &World) -> Vec<Stroke> {
    let g = w.scene.ground.as_ref();
    let ink = g.and_then(|g| g.ink).unwrap_or(ground::usual(Soil::Grass));
    let other = g.and_then(|g| g.ink2).unwrap_or(lighter(ink).mix(ink, 0.35));
    let high = w.size * 0.085 * g.map_or(1.0, |g| g.bumps.clamp(0.3, 3.0));
    let tall = w.view.tall as f32;
    let made = pool::each(w.view.tall / 8 + 12, |row| {
        let mut d = Dice::new(w.scene.seed, 70_000 + row as u64);
        let y = row as f32 * 8.0;
        let mut out = Vec::new();
        let Some(t) = ground::hit(w, w.view.from(), w.view.ray(w.view.wide as f32 * 0.5, y + 4.0)) else { return out };
        let px = high / w.view.pixel(t);
        let n = (w.view.wide as f32 * 8.0 / (0.045 * px * px + 5.0)).min(2600.0) as usize;
        for _ in 0..n {
            let (x, y) = (d.from(-20.0, w.view.wide as f32 + 20.0), y + d.from(0.0, 8.0));
            let Some(t) = ground::hit(w, w.view.from(), w.view.ray(x, y)) else { continue };
            let p = w.view.from() + w.view.ray(x, y) * t;
            let Some((p, lit, open)) = foot(w, p.x, p.z, false) else { continue };
            let c = ink.mix(other, (0.4 + (fbm(p * (3.0 / w.size), 3) - 0.5) * 2.4 + d.off(0.3)).clamp(0.0, 1.0));
            let long = high * d.from(0.5, 1.3) * (0.6 + 0.8 * noise(p * (2.2 / w.size)));
            blade(w, &mut d, p, long, 0.075, c, lit, open, &mut out);
        }
        out
    });
    let _ = tall;
    made.into_iter().flatten().collect()
}

#[allow(clippy::too_many_arguments)]
fn blade(w: &World, d: &mut Dice, p: V3, long: f32, thin: f32, ink: V3, lit: f32, open: f32, out: &mut Vec<Stroke>) -> Option<V3> {
    let q = &w.light;
    let wind = v(0.32, 0.0, 0.05) + v(noise(p * (3.0 / w.size)) - 0.5, 0.0, noise(p * (3.0 / w.size) + v(9.0, 0.0, 0.0)) - 0.5) * 0.7;
    let lean = wind + d.off3(0.30);
    let half = p + (v(0.0, 1.0, 0.0) + lean * 0.35).unit() * (long * 0.55);
    let end = half + (v(0.0, 0.75, 0.0) + lean * 1.3).unit() * (long * 0.5);
    let ((a, fa), (m, _), (b, fb)) = (w.view.see(p)?, w.view.see(half)?, w.view.see(end)?);
    let dir = (p - w.view.from()).unit();
    // Light shines through grass when the sun stands behind it.
    let through = (dir.dot(q.sun_at)).max(0.0);
    let paint = |sun: f32, sky: f32| tone(w.air(ink * (q.sun * (sun * lit) + q.sky * (sky * open)) + ink * v(1.0, 0.9, 0.3) * q.sun * (0.35 * through * lit * sun), fa, dir));
    let k = d.off(0.14).exp();
    let mut s = Stroke::new(a, m, b, long * thin / w.view.pixel(fa), paint(0.18, 0.45) * k, fa);
    s.to = paint(0.72, 0.95) * k;
    s.tip = Tip::Blade;
    s.far = [fa, fb];
    s.on = GROUND;
    s.slack = long * 0.8;
    s.key = fa;
    s.seed = d.bits() as u32;
    out.push(s);
    Some(end)
}

fn field(w: &World, s: &Scatter, no: usize) -> Vec<Stroke> {
    let r = w.size;
    let a = s.area.unwrap_or([w.mid.x - r * 1.9, w.mid.z - r * 1.6, w.mid.x + r * 1.9, w.mid.z + r * 1.5]);
    let usual = match s.grow {
        Grow::Grass => [0.05, 0.13],
        Grow::Reeds => [0.20, 0.42],
        Grow::Flowers => [0.10, 0.20],
        _ => [0.03, 0.06],
    };
    let [lo, hi] = s.size.unwrap_or(usual.map(|x| x * r));
    let rows = w.scene.scatter.iter().filter(|s| matches!(s.grow, Grow::Grass | Grow::Reeds | Grow::Flowers | Grow::Fallen)).count();
    let count = s.count.min(240_000 / rows.max(1)).min(60_000);
    let made = pool::each(count.div_ceil(500), |piece| {
        let mut d = Dice::new(w.scene.seed, 200_000 + no as u64 * 1000 + piece as u64);
        let mut out = Vec::new();
        for _ in 0..500.min(count) {
            let (x, z) = (d.from(a[0], a[2]), d.from(a[1], a[3]));
            let Some((p, lit, open)) = foot(w, x, z, s.grow == Grow::Reeds) else { continue };
            let long = d.from(lo, hi);
            let one = |d: &mut Dice, o: V3| if s.inks.is_empty() { o } else { d.pick(&s.inks) };
            match s.grow {
                Grow::Grass => {
                    let c = one(&mut d, linear(v(0.42, 0.48, 0.20)));
                    blade(w, &mut d, p, long, 0.055, c, lit, open, &mut out);
                }
                Grow::Reeds => {
                    let c = one(&mut d, linear(v(0.66, 0.55, 0.32)));
                    if let Some(end) = blade(w, &mut d, p, long, 0.018, c, lit, open, &mut out) {
                        // The heavy head of the reed.
                        let more = blade(w, &mut d, end - v(0.0, long * 0.06, 0.0), long * 0.20, 0.16, deeper(c), lit, open, &mut out);
                        if more.is_some()
                            && let Some(q) = out.last_mut()
                        {
                            q.tip = Tip::Leaf;
                        }
                    }
                }
                Grow::Flowers => {
                    let c = one(&mut d, linear(v(0.85, 0.35, 0.30)));
                    if let Some(end) = blade(w, &mut d, p, long, 0.05, linear(v(0.33, 0.45, 0.18)), lit, open, &mut out) {
                        petals(w, &mut d, end, long * 0.30, c, lit, open, &mut out);
                    }
                }
                _ => {
                    let c = one(&mut d, linear(v(0.65, 0.32, 0.12)));
                    let way = v(d.off(1.0), 0.25, d.off(1.0)).unit() * long;
                    let (Some((a, f)), Some((b, _))) = (w.view.see(p), w.view.see(p + way)) else { continue };
                    let q = &w.light;
                    let ink = tone(w.air(c * (q.sun * (lit * d.from(0.3, 0.9)) + q.sky * open), f, (p - w.view.from()).unit()));
                    let mut t = Stroke::new(a, [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5 - 1.0], b, long * 0.5 / w.view.pixel(f), ink, f);
                    (t.tip, t.on, t.slack, t.to) = (Tip::Leaf, GROUND, long * 3.0, ink * 1.15);
                    out.push(t);
                }
            }
        }
        out
    });
    made.into_iter().flatten().collect()
}

#[allow(clippy::too_many_arguments)]
fn petals(w: &World, d: &mut Dice, at: V3, r: f32, ink: V3, lit: f32, open: f32, out: &mut Vec<Stroke>) {
    let q = &w.light;
    let Some((c, f)) = w.view.see(at) else { return };
    let px = r / w.view.pixel(f);
    let dir = (at - w.view.from()).unit();
    let paint = |k: f32| tone(w.air(ink * (q.sun * (0.75 * lit) + q.sky * open) * k, f, dir));
    let n = 6 + (d.one() * 4.0) as usize;
    let (squash, turn) = (d.from(0.45, 0.95), d.from(0.0, 6.28));
    for i in 0..n {
        let an = turn + i as f32 * 6.283 / n as f32 + d.off(0.15);
        let b = [c[0] + an.cos() * px, c[1] + an.sin() * px * squash];
        let mut s = Stroke::new(c, [(c[0] + b[0]) * 0.5, (c[1] + b[1]) * 0.5], b, px * 0.58, paint(0.66), f);
        s.to = paint(d.from(0.95, 1.25));
        (s.tip, s.on, s.slack, s.key) = (Tip::Leaf, GROUND, r * 6.0, f - r * 0.5);
        out.push(s);
    }
    let mut s = Stroke::dot(c, px * 0.42, tone(w.air(v(0.75, 0.50, 0.08) * (q.sun * (0.6 * lit) + q.sky * open), f, dir)), f);
    (s.on, s.slack, s.key) = (GROUND, r * 6.0, f - r * 0.6);
    out.push(s);
}

fn falling(w: &World, s: &Scatter, d: &mut Dice, out: &mut Vec<Stroke>) {
    let away = (w.mid - w.view.eye).len();
    let h = w.view.tall as f32;
    let q = &w.light;
    for _ in 0..s.count.min(6000) {
        let (x, y) = (d.from(0.0, w.view.wide as f32), d.from(0.0, h));
        // Many far ones, a few large ones close to the eye.
        let near = d.one().powi(3);
        let far = away * mix(2.4, 0.35, near);
        match s.grow {
            Grow::Rain => {
                let l = h * d.from(0.02, 0.05) * (0.6 + near * 2.0);
                let mut t = Stroke::new([x, y], [x - l * 0.06, y + l * 0.5], [x - l * 0.12, y + l], 0.8 + near * 1.6, tone(q.sky * 0.9 + q.sun * 0.15), far);
                t.alpha = 0.30;
                out.push(t);
            }
            Grow::Embers => {
                let ink = s.inks.first().copied().unwrap_or(v(1.0, 0.42, 0.10));
                let r = h * d.from(0.0008, 0.003) * (1.0 + near * 2.0);
                let mut halo = Stroke::dot([x, y], r * 6.0, tone(ink * 1.4), far);
                (halo.alpha, halo.soft) = (0.18, 1.0);
                out.push(halo);
                out.push(Stroke::dot([x, y], r, tone(ink * 3.0 + v(0.4, 0.3, 0.2)), far));
            }
            _ => {
                let r = s.size.map_or(h * 0.0022, |z| z[1] / w.view.pixel(away)) * d.from(0.6, 1.4) * (1.0 + near * 4.0);
                let ink = s.inks.first().copied().unwrap_or(v(0.95, 0.96, 1.0));
                let mut t = Stroke::dot([x, y], r, tone(ink * (q.sun * 0.35 + q.sky * 0.85)), far);
                (t.alpha, t.soft) = (mix(0.85, 0.40, near), 0.3 + near * 0.7);
                out.push(t);
            }
        }
    }
}

fn stars(w: &World, s: &Scatter, back: &[Back], d: &mut Dice, out: &mut Vec<Stroke>) {
    for _ in 0..s.count.min(4000) {
        let (x, y) = (d.from(0.0, w.view.wide as f32), d.from(0.0, w.view.tall as f32));
        let i = (y as usize).min(w.view.tall - 1) * w.view.wide + (x as usize).min(w.view.wide - 1);
        if back[i].on != SKY {
            continue;
        }
        let big = d.one().powi(6);
        let warm = v(1.0, d.from(0.82, 1.0), d.from(0.75, 1.0));
        let mut t = Stroke::dot([x, y], 0.8 + 1.7 * big, warm, 1e8);
        t.alpha = 0.25 + 0.7 * d.one().powi(2);
        out.push(t);
    }
}

fn birds(w: &World, s: &Scatter, d: &mut Dice, out: &mut Vec<Stroke>) {
    let (wide, tall) = (w.view.wide as f32, w.view.tall as f32);
    let mid = [wide * d.from(0.25, 0.75), tall * d.from(0.14, 0.26)];
    let ink = s.inks.first().copied().unwrap_or(v(0.02, 0.02, 0.025));
    let dark = tone(ink + w.light.sky * 0.05).mix(tone(w.light.fog_ink), 0.18);
    for _ in 0..s.count.min(200) {
        let at = [mid[0] + d.off(wide * 0.14), mid[1] + d.off(tall * 0.07)];
        let r = tall * d.from(0.010, 0.019) * s.size.map_or(1.0, |z| (z[1] / w.size * 8.0).clamp(0.3, 6.0));
        let (up, tilt) = (d.from(-0.35, 0.75), d.off(0.35));
        for sd in [-1.0, 1.0] {
            let elbow = [at[0] + sd * r * 0.5, at[1] - r * (up * 0.8 + 0.15) + sd * tilt * r * 0.4];
            let tip = [at[0] + sd * r * 1.15, at[1] - r * up * 0.35 + sd * tilt * r];
            let mut t = Stroke::new(at, elbow, tip, r * 0.24, dark, 1e7);
            t.tip = Tip::Blade;
            out.push(t);
        }
        let mut body = Stroke::new([at[0] - r * 0.18, at[1] - r * 0.02], at, [at[0] + r * 0.32, at[1] + r * 0.05], r * 0.22, dark, 1e7);
        body.tip = Tip::Leaf;
        out.push(body);
    }
}

/// Crystals that catch the sun.
fn sparkle(w: &World, back: &[Back], out: &mut Vec<Stroke>) {
    let mut d = Dice::new(w.scene.seed, 31);
    let k = (w.view.tall as f32 / 800.0).max(0.5);
    for _ in 0..900 {
        let (x, y) = (d.from(0.0, w.view.wide as f32), d.from(0.0, w.view.tall as f32));
        let b = back[(y as usize).min(w.view.tall - 1) * w.view.wide + (x as usize).min(w.view.wide - 1)];
        if b.on != GROUND || d.one() > 0.8 {
            continue;
        }
        let p = w.view.from() + w.view.ray(x, y) * b.far;
        let lit = w.sunlit(p, v(0.0, 1.0, 0.0));
        if d.one() < 0.12 + lit {
            let mut s = Stroke::dot([x, y], d.from(0.8, 2.0) * k, tone(w.light.sun * 0.55 + w.light.sky), b.far);
            (s.on, s.slack, s.alpha) = (GROUND, w.size, d.from(0.35, 0.95));
            out.push(s);
        }
    }
}
