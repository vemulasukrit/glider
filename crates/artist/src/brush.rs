//! Pulls of the brush. Every hair, needle, blade of grass and stroke of paint is
//! one curve that swells and tapers, with the colour of its root and of its tip.

use crate::math::{V3, mix, step};
use crate::pool;

/// How the width runs from start to end.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tip {
    /// Thin at the root, thickest at a third, a fine point.
    Hair,
    /// Wide at the start, pointed at the end.
    Blade,
    /// Like a leaf: round, thickest in the middle.
    Leaf,
    /// Like a feather: narrow at the root, widest behind the middle, a short round point.
    Plume,
    /// The same width all along, round ends.
    Flat,
}

#[derive(Clone, Copy, Debug)]
pub struct Stroke {
    pub p: [[f32; 2]; 4],
    pub w: f32,
    pub tip: Tip,
    /// Screen colours.
    pub from: V3,
    pub to: V3,
    pub alpha: f32,
    /// Softness of the sides, 0 to 1 of the width.
    pub soft: f32,
    /// Streaks of the bristles, 0 to 1.
    pub dry: f32,
    /// Distance from the eye at both ends, and the thing it grows on.
    pub far: [f32; 2],
    pub on: u32,
    /// How much further than the surface of its own thing it may lie and still be seen.
    /// Below 0 the stroke never leaves its own thing.
    pub slack: f32,
    pub key: f32,
    pub seed: u32,
}

impl Stroke {
    pub fn new(a: [f32; 2], bend: [f32; 2], b: [f32; 2], w: f32, ink: V3, far: f32) -> Stroke {
        // A quadratic curve written as a cubic one.
        let c = |p: [f32; 2]| [p[0] + (bend[0] - p[0]) * 0.667, p[1] + (bend[1] - p[1]) * 0.667];
        Stroke { p: [a, c(a), c(b), b], w, tip: Tip::Hair, from: ink, to: ink, alpha: 1.0, soft: 0.0, dry: 0.0, far: [far, far], on: u32::MAX, slack: 0.0, key: far, seed: 0 }
    }
    /// One round touch of the brush.
    pub fn dot(at: [f32; 2], w: f32, ink: V3, far: f32) -> Stroke {
        Stroke { tip: Tip::Flat, ..Stroke::new([at[0] - 0.05, at[1]], at, [at[0] + 0.05, at[1]], w, ink, far) }
    }
    /// The part of the picture it can touch.
    fn place(&self, wide: f32, tall: f32) -> Option<[f32; 4]> {
        let m = self.w * 0.75 + 1.5;
        let far = |k: usize| self.p.iter().fold((f32::MAX, f32::MIN), |a, p| (a.0.min(p[k]), a.1.max(p[k])));
        let ((x0, x1), (y0, y1)) = (far(0), far(1));
        let seen = x1 + m > 0.0 && y1 + m > 0.0 && x0 - m < wide && y0 - m < tall;
        // Something so close that it would cover everything is not a stroke any more.
        let sane = x1 - x0 < 8.0 * wide && y1 - y0 < 8.0 * tall && m < wide * 2.0;
        (seen && sane).then(|| [(x0 - m).max(0.0), (y0 - m).max(0.0), (x1 + m).min(wide - 1.0), (y1 + m).min(tall - 1.0)])
    }
    fn at(&self, t: f32) -> [f32; 2] {
        let s = 1.0 - t;
        let (a, b, c, d) = (s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t);
        std::array::from_fn(|k| a * self.p[0][k] + b * self.p[1][k] + c * self.p[2][k] + d * self.p[3][k])
    }
    fn half(&self, t: f32) -> f32 {
        0.5 * self.w
            * match self.tip {
                Tip::Hair => (0.35 + 2.2 * t).min(1.0) * (1.0 - t.powi(3)).max(0.0).powf(0.8) * (1.15 - 0.45 * t),
                Tip::Blade => (1.0 - t).powf(0.7),
                Tip::Leaf => (4.0 * t * (1.0 - t)).max(0.0).powf(0.55),
                Tip::Plume => (0.45 + 1.1 * t).min(1.0) * (1.0 - ((t - 0.55) / 0.45).max(0.0).powf(1.8)).max(0.0).powf(0.8),
                Tip::Flat => 1.0,
            }
    }
}

/// One pixel of the picture behind the strokes: how far it is and which thing it shows.
#[derive(Clone, Copy, Debug)]
pub struct Back {
    pub far: f32,
    pub on: u32,
}

const BAND: usize = 24;
/// Most layers of paint, measured with the boxes around the strokes.
const LAYERS: f64 = 700.0;

/// Paints the strokes in their order. `top` learns how far the uppermost paint is.
pub fn pull(strokes: &[Stroke], px: &mut [V3], top: &mut [f32], back: &[Back], wide: usize) {
    let tall = px.len() / wide.max(1);
    let bands = tall.div_ceil(BAND);
    let mut lists: Vec<Vec<u32>> = vec![Vec::new(); bands];
    // Left, top, right, bottom of every stroke inside the picture.
    let boxes: Vec<Option<[f32; 4]>> = strokes.iter().map(|s| s.place(wide as f32, tall as f32)).collect();
    let area: f64 = boxes.iter().flatten().map(|b| ((b[2] - b[0] + 1.0) * (b[3] - b[1] + 1.0)) as f64).sum();
    // Paint that lies hundreds of layers deep is never seen: then strokes are left out evenly.
    let keep = (LAYERS * px.len() as f64 / area.max(1.0)).min(1.0);
    let mut owed = 0.0;
    for (i, b) in boxes.iter().enumerate() {
        let Some(b) = b else { continue };
        owed += keep;
        if owed < 1.0 {
            continue;
        }
        owed -= 1.0;
        let (from, to) = (b[1] as usize / BAND, b[3] as usize / BAND);
        for l in &mut lists[from..=to.min(bands - 1)] {
            l.push(i as u32);
        }
    }
    let work: Vec<_> = px.chunks_mut(wide * BAND).zip(top.chunks_mut(wide * BAND)).map(|c| std::sync::Mutex::new(Some(c))).collect();
    pool::each(bands, |b| {
        let Some((px, top)) = work[b].lock().ok().and_then(|mut w| w.take()) else { return };
        let mut pad = Pad::default();
        let y0 = b * BAND;
        for i in &lists[b] {
            pad.stroke(&strokes[*i as usize], px, top, &back[y0 * wide..], wide, y0);
        }
    });
}

/// Scratch paper for one stroke: how much paint lands on each pixel, and where along the stroke.
#[derive(Default)]
struct Pad {
    cover: Vec<[f32; 3]>,
}

impl Pad {
    fn stroke(&mut self, s: &Stroke, px: &mut [V3], top: &mut [f32], back: &[Back], wide: usize, y0: usize) {
        let rows = px.len() / wide;
        // A hair thinner than a pixel is painted a pixel wide but paler.
        let thin = (s.w / 1.1).min(1.0);
        let w = s.w.max(1.1);
        let k = w / s.w.max(1e-6);
        let long: f32 = s.p.windows(2).map(|p| (p[1][0] - p[0][0]).hypot(p[1][1] - p[0][1])).sum();
        // A leaf needs points between its thin ends, or it would vanish.
        let n = ((long / (3.0 + w * 0.3)) as usize).clamp(if matches!(s.tip, Tip::Leaf | Tip::Plume) { 7 } else { 2 }, 18);
        let pts: [([f32; 2], f32); 19] = std::array::from_fn(|i| {
            let t = (i as f32 / n as f32).min(1.0);
            (s.at(t), (s.half(t) * k).max(0.12))
        });
        let pts = &pts[..=n];
        let m = w * 0.6 + 1.5;
        let f = |g: fn(f32, f32) -> f32, i: usize, o: f32| pts.iter().map(|p| p.0[i]).fold(o, g);
        let x0 = (f(f32::min, 0, f32::MAX) - m).floor().max(0.0) as usize;
        let x1 = (f(f32::max, 0, f32::MIN) + m).ceil().min(wide as f32) as usize;
        let ya = ((f(f32::min, 1, f32::MAX) - m).floor() - y0 as f32).max(0.0) as usize;
        let yb = ((f(f32::max, 1, f32::MIN) + m).ceil() - y0 as f32).clamp(0.0, rows as f32) as usize;
        if x0 >= x1 || ya >= yb {
            return;
        }
        let bw = x1 - x0;
        self.cover.clear();
        self.cover.resize(bw * (yb - ya), [0.0; 3]);
        for i in 0..n {
            let ((a, ra), (b, rb)) = (pts[i], pts[i + 1]);
            let r = ra.max(rb) + 1.0;
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let l2 = dx * dx + dy * dy + 1e-9;
            let l = l2.sqrt();
            let top_y = ((a[1].min(b[1]) - r) - y0 as f32).floor().max(ya as f32) as usize;
            let end_y = ((a[1].max(b[1]) + r) - y0 as f32).ceil().clamp(ya as f32, yb as f32) as usize;
            for y in top_y..end_y {
                let py = (y + y0) as f32 + 0.5;
                // Only the part of the row that this piece can reach.
                let (mut lo, mut hi) = (a[0].min(b[0]) - r, a[0].max(b[0]) + r);
                if dy.abs() > 1e-3 {
                    let x = a[0] + (py - a[1]) / dy * dx;
                    let half = r * l / dy.abs();
                    lo = lo.max(x - half);
                    hi = hi.min(x + half);
                }
                let lo = lo.floor().max(x0 as f32) as usize;
                let hi = hi.ceil().min(x1 as f32).max(0.0) as usize;
                for x in lo..hi {
                    let (ex, ey) = (x as f32 + 0.5 - a[0], py - a[1]);
                    let t = ((ex * dx + ey * dy) / l2).clamp(0.0, 1.0);
                    let d = (ex - dx * t).hypot(ey - dy * t);
                    let r = mix(ra, rb, t);
                    let edge = 0.5 + s.soft * r;
                    let c = ((r + 0.5 - d) / (2.0 * edge)).clamp(0.0, 1.0);
                    let q = &mut self.cover[(y - ya) * bw + x - x0];
                    if c > q[0] {
                        *q = [c, (i as f32 + t) / n as f32, (ex * dy - ey * dx) / l / r.max(0.3)];
                    }
                }
            }
        }
        for y in ya..yb {
            for x in x0..x1 {
                let [c, t, u] = self.cover[(y - ya) * bw + x - x0];
                if c <= 0.0 {
                    continue;
                }
                let i = y * wide + x;
                let far = mix(s.far[0], s.far[1], t);
                let b = back[i];
                let hidden = if s.slack < 0.0 { b.on != s.on } else if b.on == s.on { far > b.far + s.slack } else { far > b.far + s.slack * 0.02 };
                if hidden {
                    continue;
                }
                let c = if s.soft > 0.0 { c * c * (3.0 - 2.0 * c) } else { c };
                let mut a = c * s.alpha * thin;
                let mut ink = s.from.mix(s.to, t);
                if s.dry > 0.0 {
                    // Bristles leave lighter and darker streaks and run dry towards the end.
                    let h = streak(u * 3.4 + 20.0, s.seed);
                    ink = ink * (1.0 + (h - 0.5) * 0.22 * s.dry);
                    a *= 1.0 - s.dry * step(0.45, 1.0, t) * step(0.75, 0.25, h) * 0.8;
                }
                px[i] = px[i].mix(ink, a);
                if a > 0.4 {
                    top[i] = far;
                }
            }
        }
    }
}

fn streak(u: f32, seed: u32) -> f32 {
    let i = u.floor();
    let h = |i: f32| {
        let mut x = (i as i32 as u32).wrapping_mul(0x9E37_79B1) ^ seed;
        x = (x ^ (x >> 15)).wrapping_mul(0x85EB_CA77);
        ((x ^ (x >> 13)) >> 8) as f32 / 16_777_216.0
    };
    mix(h(i), h(i + 1.0), step(0.0, 1.0, u - i))
}
