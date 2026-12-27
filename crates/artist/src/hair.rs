//! Fur, feathers and leaves: thousands of single strokes that start on the skin,
//! run where the hair runs, and have the colour that hair has in this light.

use crate::brush::{Stroke, Tip};
use crate::math::{Dice, fbm, mix, step, tone, v};
use crate::pool;
use crate::render::Seen;
use crate::scene::{Kind, MOST_STROKES};
use crate::skin::{look, shade, trimmed, way};
use crate::world::World;

/// One pass of the brush over a coat, measured in hair lengths.
struct Pass {
    /// How many layers of paint this pass lays over the skin.
    cover: f32,
    long: f32,
    w: [f32; 2],
    /// Widest stroke in pixels of a picture 800 high. Long hair is not thicker hair.
    most: f32,
    /// How much single hairs differ, and how much whole tufts do.
    vary: f32,
    tuft: f32,
    /// Only along the outline, standing out.
    rim: bool,
}

const fn pass(cover: f32, long: f32, w0: f32, w1: f32, most: f32, vary: f32, tuft: f32, rim: bool) -> Pass {
    Pass { cover, long, w: [w0, w1], most, vary, tuft, rim }
}

/// From the broad tones to single hairs.
const FUR: [Pass; 5] = [
    pass(4.8, 1.20, 0.60, 0.85, 26.0, 0.03, 0.4, false),
    pass(4.6, 1.30, 0.27, 0.44, 12.0, 0.06, 0.7, false),
    pass(4.0, 1.05, 0.10, 0.17, 4.6, 0.18, 1.0, false),
    pass(3.2, 1.10, 0.040, 0.075, 2.2, 0.32, 1.0, false),
    pass(2.6, 0.85, 0.035, 0.065, 1.9, 0.24, 0.6, true),
];
/// The hair of people: broad locks, strands on them, single shining hairs, a few loose ones.
const HAIR: [Pass; 4] = [
    pass(3.6, 1.00, 0.16, 0.24, 15.0, 0.03, 0.10, false),
    pass(4.2, 1.05, 0.060, 0.100, 6.0, 0.06, 0.12, false),
    pass(3.6, 1.10, 0.018, 0.034, 1.9, 0.20, 0.15, false),
    pass(0.35, 0.70, 0.010, 0.016, 1.0, 0.16, 0.10, true),
];
const FEATHERS: [Pass; 4] = [
    pass(5.5, 1.10, 0.34, 0.48, 40.0, 0.04, 0.4, false),
    pass(5.0, 1.10, 0.19, 0.27, 24.0, 0.08, 0.5, false),
    pass(4.5, 0.95, 0.11, 0.17, 13.0, 0.10, 0.6, false),
    pass(1.6, 0.55, 0.020, 0.035, 1.8, 0.14, 0.6, false),
];
const LEAVES: [Pass; 3] = [pass(4.5, 1.30, 0.70, 1.00, 60.0, 0.10, 0.8, false), pass(5.5, 1.00, 0.42, 0.62, 40.0, 0.22, 1.0, false), pass(7.0, 0.80, 0.34, 0.50, 40.0, 0.30, 1.0, false)];

/// No thing gets more strokes than this in one pass.
const MOST: usize = 90_000;

/// All strokes that grow on the things in the picture.
pub fn grow(w: &World, seen: &[Seen], calm: f32) -> Vec<Stroke> {
    let mut spots: Vec<Vec<u32>> = vec![Vec::new(); w.things.len()];
    for (i, s) in seen.iter().enumerate() {
        if let Some(l) = spots.get_mut(s.on as usize)
            && matches!(w.things[s.on as usize].part.stuff.kind, Kind::Fur | Kind::Hair | Kind::Feathers | Kind::Leaves)
        {
            l.push(i as u32);
        }
    }
    let mut jobs = Vec::new();
    for (k, px) in spots.iter().enumerate().filter(|s| !s.1.is_empty()) {
        let passes: &[Pass] = match w.things[k].part.stuff.kind {
            Kind::Fur => &FUR,
            Kind::Hair => &HAIR,
            Kind::Feathers => &FEATHERS,
            _ => &LEAVES,
        };
        for (j, p) in passes.iter().enumerate() {
            let long = length(w, k);
            let mid = seen[px[px.len() / 2] as usize].far;
            let l = long * p.long / w.view.pixel(mid);
            // Hairs thinner than a third of a pixel only make noise.
            if p.w[1] * l < 0.35 && j > 0 {
                continue;
            }
            let wide = ((p.w[0] + p.w[1]) * 0.5 * l).min(p.most * w.view.tall as f32 / 800.0);
            let n = (px.len() as f32 * p.cover / (wide * l).max(2.0) * calm) as usize;
            let n = (n + 1).min(MOST).min(px.len());
            // Cut into pieces of work so that all hands stay busy.
            let pieces = n.div_ceil(3000);
            jobs.extend((0..pieces).map(|q| (k, j, p, n / pieces + 1, q)));
        }
    }
    let all: usize = jobs.iter().map(|j| j.3).sum();
    let thin = (MOST_STROKES as f32 / all.max(1) as f32).min(1.0);
    let made = pool::each(jobs.len(), |i| {
        let (k, j, p, n, q) = jobs[i];
        let n = (n as f32 * thin) as usize;
        let mut dice = Dice::new(w.scene.seed, (k * 131 + j) as u64 * 7919 + q as u64);
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            let at = spots[k][(dice.one() * spots[k].len() as f32) as usize % spots[k].len()];
            one(w, k, at as usize, &seen[at as usize], p, j, &mut dice, &mut out);
        }
        out
    });
    made.into_iter().flatten().collect()
}

/// Hair length in the world.
fn length(w: &World, k: usize) -> f32 {
    let t = &w.things[k];
    let s = &t.part.stuff;
    let l = if s.long > 0.0 { s.long } else { t.solid.thin * if s.kind == Kind::Feathers { 0.40 } else { 0.24 } };
    l * t.part.place.size
}

#[allow(clippy::too_many_arguments)]
fn one(w: &World, k: usize, pixel: usize, s: &Seen, pass: &Pass, layer: usize, dice: &mut Dice, out: &mut Vec<Stroke>) {
    let t = &w.things[k];
    let kind = t.part.stuff.kind;
    let (x, y) = ((pixel % w.view.wide) as f32 + dice.one(), (pixel / w.view.wide) as f32 + dice.one());
    let d = w.view.ray(x, y);
    let p = w.view.from() + d * s.far;
    let eye = -d;
    let facing = s.n.dot(eye);
    if pass.rim && facing > 0.45 {
        return;
    }
    let mut long = length(w, k) * pass.long * dice.from(0.78, 1.22);
    for e in &w.scene.short {
        long *= mix(0.16, 1.0, step(e.r * 1.0, e.r * 3.2, (p - e.at).len()));
    }
    let (lp, ln) = (t.part.place.inward(p), t.part.place.dir_in(s.n));
    let spot = t.solid.spot(lp);
    long *= trimmed(t, lp, &spot);
    if kind == Kind::Feathers {
        // Short and dense in front, long quills behind, as on every bird.
        long *= mix(0.70, 1.55, step(0.10, 1.0, spot.along));
    }
    let wild = dice.off(0.6).clamp(-1.0, 1.0);
    let mut l = look(t, lp, ln, wild, &spot);
    let n = s.n;
    let run = t.part.place.dir_out(way(t, lp, &spot, wild)).along(n);
    let run = if run.len() < 0.05 { v(0.0, -1.0, 0.1).along(n).unit() } else { run.unit() };
    let side = n.cross(run);
    // Neighbours lean together in tufts.
    let tuft = fbm(p / (long * 0.62) + v(11.0, 3.0, 7.0), 2) - 0.5;
    let big = fbm(p / (long * 1.6) + v(1.0, 30.0, 7.0), 2) - 0.5;
    let curl = t.part.stuff.curl;
    let people = kind == Kind::Hair;
    // A smooth coat lies in order, a fluffy one parts into tufts.
    let sleek = (t.part.stuff.fluff / 0.3).clamp(0.15, 1.0);
    let mut lean = tuft * (2.2 * sleek + 2.0 * curl) + dice.off(0.10 + 0.35 * curl);
    let mut lift = 0.16 + 0.5 * (t.part.stuff.fluff - 0.3);
    if people {
        lean = tuft * (0.25 + 2.6 * curl) + big * (0.5 + 2.0 * curl) + dice.off(0.05 + 0.25 * curl);
        lift = 0.02 + 0.25 * curl * t.part.stuff.fluff;
    }
    if kind == Kind::Leaves {
        lean = dice.off(1.6);
        lift = dice.from(0.1, 0.7);
    }
    if kind == Kind::Feathers {
        // Feathers lie in order, one over the other.
        lean *= 0.40;
        lift *= 0.45;
    }
    if pass.rim && people {
        lift = lift.max(0.05) + 0.10;
    } else if pass.rim {
        lift = lift.max(0.1) + 0.32 * (t.part.stuff.fluff / 0.3).clamp(0.12, 1.0);
    }
    let lift = (lift * (1.0 + dice.off(0.35))).max(0.0);
    let run = (run + side * (lean * 0.55)).unit();
    // Long hair hangs, short hair stands.
    let heavy = (long / (t.solid.thin * t.part.place.size) * 0.40).clamp(0.08, 0.75) * if kind == Kind::Feathers { 0.3 } else if people { 0.0 } else { 1.0 };
    let mut half = p + run * (long * 0.5) + n * (long * lift * 0.62);
    let mut run2 = run;
    if matches!(kind, Kind::Fur | Kind::Hair) {
        // Hair follows the form under it: where the body falls away the hair bends with it.
        let place = &t.part.place;
        let q = place.inward(half);
        let over = t.solid.near(q) * place.size - long * lift * 0.62;
        half = half - n * (over.clamp(0.0, long * 0.45) * if people { 1.0 } else { 0.8 });
        if people {
            let q = place.inward(half);
            let next = place.dir_out(way(t, q, &t.solid.spot(q), 0.0));
            run2 = (run2 * 0.35 + (next + side * (lean * 0.55)).unit() * 0.65 - n * (0.9 * over.clamp(0.0, long * 0.45) / long)).unit();
        }
    }
    let wave = side * (long * curl * 0.12 * dice.off(1.0));
    let end = half + (run2 * (1.0 - heavy) + v(0.0, -heavy, 0.0)).unit() * (long * 0.5) + n * (long * lift * 0.13) + wave;
    let nn = (n + run * dice.off(0.14) + side * (dice.off(0.12) + tuft * if people { 0.5 } else { 0.9 * mix(0.45, 1.0, sleek) })).unit();
    let nn = if kind == Kind::Leaves { (n + dice.off3(0.45)).unit() } else { nn };
    // A broad stroke stands for a whole patch, so it may not take the bright seam of one hair.
    let nn = if layer < 2 { (nn + eye * 0.45).unit() } else { nn };
    let lit = (s.lit * (1.0 + dice.off(0.16)) + dice.off(0.05)).clamp(0.0, 1.0);
    l.glow = l.glow.max(if kind == Kind::Leaves { 0.5 } else { 0.0 });
    let mut c = shade(w, p, nn, eye, &l, lit, s.open);
    if kind == Kind::Fur && s.lit > 0.05 {
        // Light runs across smooth hair in a band, at a right angle to the way it lies.
        let half = (w.light.sun_at + eye).unit();
        let across = 1.0 - run.dot(half).powi(2);
        let sleek = (1.1 - 1.6 * t.part.stuff.fluff).clamp(0.10, 1.0);
        c += w.light.sun * (l.ink * 0.9 + v(0.035, 0.035, 0.035)) * (0.42 * sleek * across.max(0.0).powf(26.0) * lit * (0.3 + 0.7 * facing.max(0.0)));
    }
    if people {
        // The shine of healthy hair: a pale band and a warm one beside it, broken up by the locks.
        let half = (w.light.sun_at * 0.8 + eye).unit();
        let k = run.dot(half);
        let (a, b) = ((1.0 - (k - 0.06).powi(2)).max(0.0).powf(46.0), (1.0 - (k + 0.14).powi(2)).max(0.0).powf(18.0));
        let light = w.light.sun * (0.25 + 0.75 * lit) + w.light.sky * 0.5;
        c += light * ((l.ink * 0.5 + v(0.045, 0.042, 0.038)) * (0.42 * a) + l.ink * (0.55 * b)) * (0.25 + 0.75 * facing.max(0.0)) * s.open.max(0.3);
    }
    let calm = if people { 0.35 } else { mix(0.55, 1.0, sleek) };
    c = c * (dice.off(pass.vary) + tuft * 1.7 * pass.tuft * calm + big * 0.9 * calm).exp();
    let (Some((a, fa)), Some((m, _)), Some((b, fb))) = (w.view.see(p), w.view.see(half), w.view.see(end)) else { return };
    let wide = dice.from(pass.w[0], pass.w[1]) * long / w.view.pixel(s.far);
    let wide = wide.min(pass.most * dice.from(0.7, 1.2) * w.view.tall as f32 / 800.0);
    let paint = |k: f32| tone(w.air(c * k, s.far, d));
    let fine = (layer >= 2 && kind == Kind::Fur) || (layer >= 1 && people);
    let mut q = Stroke::new(a, m, b, wide, paint(1.0), fa);
    (q.from, q.to) = if fine { (paint(0.70), paint(1.12)) } else { (paint(0.88), paint(1.04)) };
    q.far = [fa, fb];
    q.on = k as u32;
    q.slack = long * 1.6;
    if people {
        // Locks never spill over the face; only fine hairs may.
        q.slack = if layer < 2 { -1.0 } else { long * 0.5 };
        q.dry = if layer < 2 { 0.7 } else { 0.0 };
        q.alpha = if pass.rim { 0.6 } else { 1.0 };
    }
    q.seed = dice.bits() as u32;
    q.key = s.far + dice.off(long * 0.45);
    match kind {
        Kind::Feathers => {
            if layer == 3 {
                // Single barbs break up the smooth vanes.
                q.alpha = 0.55;
                q.key = s.far - long * 0.5;
                out.push(q);
                return;
            }
            q.tip = Tip::Plume;
            // The feather nearer to the head lies over the next one.
            q.key = s.far * 0.2 + p.dot(run) + dice.off(long * 0.15) - layer as f32 * long * 0.1;
            q.key = s.far + (q.key - s.far * 0.2 - w.mid.dot(run)) * 0.35;
            if layer > 0 {
                let mut dark = q;
                dark.w = dark.w * 1.08 + 0.8;
                (dark.from, dark.to) = (paint(0.80), paint(0.60));
                dark.alpha = 0.42;
                dark.key += 1e-4 * long;
                out.push(dark);
                q.dry = 0.5;
                (q.from, q.to) = (paint(0.72), paint(1.18));
                let mut quill = q;
                quill.w = (q.w * 0.09).max(0.5);
                quill.tip = Tip::Hair;
                (quill.from, quill.to) = (paint(1.35), paint(1.15));
                quill.alpha = 0.45;
                quill.key -= 1e-4 * long;
                out.push(quill);
            }
        }
        Kind::Leaves => {
            q.tip = Tip::Leaf;
            q.key = s.far + dice.off(long) - layer as f32 * long * 0.3;
        }
        _ => {
            if !fine {
                q.tip = Tip::Blade;
                q.soft = if layer == 0 { 0.4 } else { 0.2 };
                q.key += (2 - layer) as f32 * long * 0.5;
            }
        }
    }
    out.push(q);
}
