//! What things are made of: colours, patterns and relief at one point, and how light plays on them.

use std::f32::consts::TAU;

use crate::math::{V3, cells, fbm, mix, noise, step, v, vivid};
use crate::scene::*;
use crate::solid::Spot;
use crate::world::{Thing, World, shown};

/// One point of a surface, ready to be lit.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub ink: V3,
    /// Turned by the relief, in the frame of the part.
    pub n: V3,
    pub gloss: f32,
    pub rough: f32,
    pub metal: f32,
    /// How far light creeps around the edge, for red, green and blue.
    pub creep: V3,
    /// Light caught by down and dust along the outline.
    pub rim: f32,
    pub glow: f32,
    pub own: V3,
    /// Above 1 a glowing thing is white-hot where it faces the eye.
    pub hot: f32,
    /// What a polished surface mirrors here. None: the sky or the room around.
    pub mirror: Option<V3>,
}

/// Bright, dark and deep versions of a colour as a painter would mix them: deeper is also more colourful.
pub fn deeper(c: V3) -> V3 {
    let m = c.most().max(1e-3);
    vivid(c * c / m, 1.05) * 0.85
}

pub fn lighter(c: V3) -> V3 {
    c.mix(v(1.0, 0.86, 0.66) * (c.grey() * 1.5 + 0.14).min(0.9), 0.42)
}

/// Where a tint or a comb applies, 0 to 1. `wild` shifts the border from hair to hair.
struct Here {
    p: V3,
    along: f32,
    up: f32,
    bend: f32,
    wild: f32,
    soft: f32,
}

fn mask(list: &[Where], h: &Here) -> f32 {
    let mut m = 1.0f32;
    let s = h.soft;
    // Natural borders are never straight.
    let wave = (fbm(h.p / (s * 4.0 + 1e-6), 2) - 0.5) * s * 1.6 + h.wild * s * 0.7;
    for w in list {
        m *= match *w {
            Where::Below(y) => step(y + s, y - s, h.p.y + wave),
            Where::Above(y) => step(y - s, y + s, h.p.y + wave),
            Where::Left(x) => step(x + s, x - s, h.p.x + wave),
            Where::Right(x) => step(x - s, x + s, h.p.x + wave),
            Where::Front(z) => step(z - s, z + s, h.p.z + wave),
            Where::Behind(z) => step(z + s, z - s, h.p.z + wave),
            Where::Near(c, r, mirror) => {
                let p = if mirror { v(h.p.x.abs(), h.p.y, h.p.z) - v(c.x.abs(), c.y, c.z) } else { h.p - c };
                let s = s.min(r * 0.6);
                step(r + s, (r - s).max(0.0), p.len() + wave.clamp(-r * 0.3, r * 0.3))
            }
            Where::Line(ref pts, r) => {
                let mut near = (f32::MAX, 0.0);
                for (i, l) in pts.windows(2).enumerate() {
                    let (e, q) = (l[1] - l[0], h.p - l[0]);
                    let k = (q.dot(e) / e.dot(e).max(1e-12)).clamp(0.0, 1.0);
                    let d = (q - e * k).len();
                    if d < near.0 {
                        near = (d, (i as f32 + k) / (pts.len() - 1) as f32 * 2.0 - 1.0);
                    }
                }
                let r = r * (0.30 + 0.70 * (1.0 - near.1 * near.1).max(0.0).powf(0.6));
                step(r + s, (r - s).max(0.0), near.0)
            }
            Where::Along(a, b) => {
                let t = h.along + h.wild * 0.03 + (fbm(h.p / (s * 4.0 + 1e-6), 2) - 0.5) * 0.10;
                (if a <= 0.0 { 1.0 } else { step(a - 0.04, a + 0.04, t) }) * if b >= 1.0 { 1.0 } else { step(b + 0.04, b - 0.04, t) }
            }
            Where::Up(k) => step(k - 0.22, k + 0.22, h.up + h.wild * 0.1 + (fbm(h.p / (s * 5.0 + 1e-6), 3) - 0.5) * 0.6),
            Where::Under(k) => step(k - 0.25, k + 0.25, -h.up + h.wild * 0.1),
            Where::Patches(size, k) => {
                let f = (fbm(h.p / size, 4) - 0.5) * 1.9 + 0.5;
                step(1.0 - k - 0.10, 1.0 - k + 0.10, f + h.wild * 0.05)
            }
            Where::Spots(size, k) => {
                let (d, _, id) = cells(h.p / size + v(0.0, wave / size, 0.0));
                let r = k * (0.5 + 0.5 * id);
                step(r + 0.09, r - 0.09, d + h.wild * 0.04)
            }
            Where::Stripes(size, way) => {
                let x = h.p.dot(way) / size + (fbm(h.p / (size * 1.6), 3) - 0.5) * 1.5;
                step(-0.35, 0.35, (x * TAU).sin() + h.wild * 0.2)
            }
            Where::Bands(n) => step(-0.25, 0.25, (h.along * n * TAU).sin() + h.wild * 0.2),
            Where::Cracks(size) => crack(h.p / size),
            Where::Edges => step(0.04, 0.22, h.bend + (noise(h.p / (s + 1e-6) * 2.0) - 0.5) * 0.16),
            Where::Hollows => step(0.02, -0.25, h.bend),
        };
    }
    m
}

/// Thin winding lines between cells, 1 in the crack.
fn crack(p: V3) -> f32 {
    let q = p + v(fbm(p * 1.7, 2), fbm(p * 1.7 + v(9.0, 0.0, 0.0), 2), fbm(p * 1.7 + v(0.0, 9.0, 0.0), 2)) * 0.7;
    let (a, b, _) = cells(q);
    // Real cracks change their width and stop halfway, an even net looks like dried mud.
    let here = step(0.40, 0.62, fbm(p * 0.8 + v(4.0, 4.0, 4.0), 2));
    step(0.10, 0.02, b - a) * here
}

/// Bricks or tiles on a flat wall: 0 in the joint to 1 on the stone, and the number of the stone.
fn laid(p: V3, n: V3, g: f32, tiles: bool) -> (f32, f32) {
    let a = n.abs();
    let (x, y) = if a.y > a.x && a.y > a.z { (p.x, p.z) } else if a.x > a.z { (p.z, p.y) } else { (p.x, p.y) };
    let high = if tiles { g } else { g * 0.32 };
    let row = (y / high).floor();
    let x = x / g + if tiles { 0.0 } else { 0.5 * row.rem_euclid(2.0) + 0.06 * (noise(v(row * 7.3, 0.0, 0.0)) - 0.5) };
    let (fx, fy) = (x - x.floor(), y / high - row);
    let joint = if tiles { 0.03 } else { 0.035 };
    let edge = (fx.min(1.0 - fx) * g).min(fy.min(1.0 - fy) * high) / g;
    (step(joint * 0.35, joint * 1.1, edge), noise(v(x.floor() * 5.7, row * 3.9, 1.5)))
}

fn grain(t: &Thing) -> f32 {
    let s = &t.part.stuff;
    if s.grain > 0.0 {
        return s.grain;
    }
    t.solid.thin
        * match s.kind {
            Kind::Stone => 0.55,
            Kind::Brick => 0.12,
            Kind::Tiles => 0.16,
            Kind::Bark => 0.22,
            Kind::Wood => 0.30,
            Kind::Skin => 0.10,
            Kind::Scales => 0.20,
            Kind::Cloth => 0.05,
            Kind::Metal => 0.60,
            _ => 0.45,
        }
}

/// Splits a point into along and across the grain, stretched `long` times along it.
fn stretch(p: V3, way: V3, long: f32) -> V3 {
    let way = if way.len() < 0.5 { v(0.0, 1.0, 0.0) } else { way };
    let a = p.dot(way);
    p - way * (a * (1.0 - 1.0 / long))
}

/// Height of the relief, in units of the part. Only its slope is ever used.
/// `fine`: size of a pixel. A pattern finer than that is left away, or it would make steps and stripes.
fn relief(kind: Kind, p: V3, n: V3, way: V3, g: f32, fine: f32) -> f32 {
    match kind {
        Kind::Stone => {
            let q = p / g;
            g * (0.30 * fbm(q * 0.8, 4) + 0.06 * (1.0 - crack(q * 0.35)) + 0.03 * noise(q * 9.0))
        }
        Kind::Brick => g * (0.05 * laid(p, n, g, false).0 + 0.05 * fbm(p / g * 3.0, 3)),
        Kind::Tiles => g * 0.03 * laid(p, n, g, true).0,
        Kind::Bark => {
            let q = stretch(p, way, 5.0) / g;
            let q = q + v(0.5, 0.5, 0.5) * fbm(q * 0.7, 2);
            let r = 1.0 - (2.0 * fbm(q, 3) - 1.0).abs() * 2.0;
            g * (0.55 * r + 0.10 * noise(stretch(p, way, 2.0) / g * 5.0))
        }
        Kind::Wood => g * 0.10 * fbm(stretch(p, way, 14.0) / g * 3.0, 3),
        Kind::Skin => g * (0.016 * noise(p / g * 5.0) + 0.010 * noise(p / g * 11.0) + 0.060 * fbm(p / g * 0.8, 3)),
        Kind::Scales => {
            let q = stretch(p, way, 1.3) / g;
            let (a, b, _) = cells(q);
            g * (0.30 * step(0.0, 0.35, b - a) - 0.12 * a)
        }
        Kind::Cloth => {
            // Threads are as fine as the picture can show; coarse ones make a doll's dress.
            let thread = thread(g, fine);
            let q = p / thread;
            thread * 0.012 * (q.x * TAU).sin() * (q.y * TAU).sin() + g * (0.8 * fbm(stretch(p, v(0.0, 1.0, 0.0), 3.0) / (g * 14.0), 2) * 3.0)
        }
        Kind::Metal => g * 0.05 * fbm(p / g, 3),
        Kind::Clay => g * 0.10 * fbm(p / g * 1.5, 3),
        Kind::Snow => g * 0.25 * fbm(p / g, 4),
        Kind::Paint => g * 0.02 * fbm(p / g, 2),
        _ => 0.0,
    }
}

/// Width of a thread of cloth.
fn thread(g: f32, fine: f32) -> f32 {
    g.min(fine * 4.6).max(fine * 3.2)
}

/// Which way hair, bark or grain runs at a point, in the frame of the part.
pub fn way(t: &Thing, p: V3, spot: &Spot, wild: f32) -> V3 {
    let s = &t.part.stuff;
    let hairy = matches!(s.kind, Kind::Fur | Kind::Hair | Kind::Feathers | Kind::Leaves | Kind::Scales);
    let mut w = match s.comb {
        Some(c) => c.unit(),
        None if spot.way.len() > 0.5 => spot.way,
        // A head without a comb: hair goes from the face back and down.
        None => v(0.0, -0.45, -0.75).unit(),
    };
    if hairy && s.comb.is_none() {
        w = w + v(0.0, -0.32, 0.0);
    }
    for c in &t.part.combs {
        let q = c.place.inward(p);
        let m = if c.spots.is_empty() { 1.0 } else { mask(&c.spots, &Here { p: q, along: spot.along, up: 0.0, bend: 0.0, wild, soft: t.solid.thin / c.place.size * 0.3 }) };
        if m > 0.0 {
            let d = if c.from { (q - c.way).unit() } else { c.way.unit() };
            w = w.mix(c.place.dir_out(d), m);
        }
    }
    w.unit()
}

/// How long the hair is at a point, as a share of its usual length.
pub fn trimmed(t: &Thing, p: V3, spot: &Spot) -> f32 {
    t.part.trims.iter().fold(1.0, |k, c| {
        let soft = c.soft.unwrap_or(t.solid.thin / c.place.size * 0.35);
        let m = mask(&c.spots, &Here { p: c.place.inward(p), along: spot.along, up: 0.0, bend: 0.0, wild: 0.0, soft });
        k * mix(1.0, c.k, m)
    })
}

/// Light and dark locks and single strands along the way the hair lies: 1 in the middle.
pub fn strands(t: &Thing, p: V3, way: V3) -> f32 {
    let thin = t.solid.thin;
    let lock = stretch(p, way, 7.0) / (thin * 0.20).max(t.fine * 3.0);
    let hair = stretch(p, way, 14.0) / (thin * 0.035).max(t.fine * 1.6);
    1.0 + 1.15 * (fbm(lock + v(4.0, 8.0, 1.0), 2) - 0.5) + 0.55 * (noise(hair) - 0.5)
}

/// How much the skin bulges (above 0) or is hollow (below 0) around a point.
fn bend(t: &Thing, p: V3, n: V3) -> f32 {
    let e = t.solid.thin * 0.07;
    let (a, b) = (n.side() * e, n.cross(n.side()) * e);
    (t.solid.exact(p + a) + t.solid.exact(p - a) + t.solid.exact(p + b) + t.solid.exact(p - b)) * 0.25 / e
}

/// Colour, relief and shine of a part at the point `p` with normal `n`, both in the frame of the part.
/// `wild` differs from hair to hair, -1 to 1.
pub fn look(t: &Thing, p: V3, n: V3, wild: f32, spot: &Spot) -> Look {
    let s = &t.part.stuff;
    let g = grain(t);
    let hard = !matches!(s.kind, Kind::Fur | Kind::Hair | Kind::Feathers | Kind::Leaves | Kind::Eye | Kind::Glow | Kind::Room);
    let curve = if hard { bend(t, p, n) } else { 0.0 };
    let mut l = plain(s, curve);
    if s.kind == Kind::Eye {
        return eye(s, p, l);
    }
    l.n = n;
    l.ink = base(s, p, n, spot, g, t.fine, wild);
    if s.kind == Kind::Hair {
        l.ink = l.ink * strands(t, p, way(t, p, spot, 0.0)).max(0.15);
    }
    let up = t.part.place.dir_out(n).y;
    let hairy = matches!(s.kind, Kind::Fur | Kind::Hair | Kind::Feathers | Kind::Leaves);
    for c in &t.part.tints {
        let k = c.place.size;
        // Colours of hair and skin run into each other, painted borders are sharper.
        let usual = if hairy || s.kind == Kind::Skin { 0.17 } else { 0.10 };
        // On living, translucent things such as blades of grass one colour fades into the next.
        let fade = if s.glow > 0.0 && s.kind != Kind::Glow { (t.solid.tight.1 - t.solid.tight.0).most() * 0.06 } else { 0.0 };
        let soft = c.soft.unwrap_or((t.solid.thin * usual).max(t.fine * 1.5).max(fade) / k);
        let m = mask(&c.spots, &Here { p: c.place.inward(p), along: spot.along, up, bend: curve, wild, soft }) * c.strength;
        if m > 0.0 {
            // A tint keeps a little of the variation underneath.
            let vary = (l.ink.grey() / s.ink.grey().max(0.02)).clamp(0.55, 1.45);
            let vary = if s.kind == Kind::Glow { 1.0 } else { vary };
            l.ink = l.ink.mix(c.ink * mix(1.0, vary, 0.6), m);
            l.metal *= 1.0 - m;
        }
    }
    if s.rust > 0.0 {
        rust(s, p, g, curve, up, &mut l);
    }
    if hard {
        // Hollows collect dirt and shade, edges are rubbed bright.
        let worn = if matches!(s.kind, Kind::Skin | Kind::Snow | Kind::Glass) { 0.35 } else { 1.0 };
        let worn = if l.gloss > 0.6 { worn * 0.4 } else { worn };
        l.ink = l.ink * (1.0 - 0.45 * worn * step(0.0, -0.30, curve)) * (1.0 + 0.22 * worn * step(0.05, 0.30, curve));
        // Polished things are smooth: relief on lacquer looks like clay.
        let bump = s.bump * if s.gloss > 0.6 && !matches!(s.kind, Kind::Brick | Kind::Tiles) { 0.15 } else { 1.0 };
        if bump > 0.0 {
            let e = (g * 0.12).max(t.fine * 0.6);
            let h = |q: V3| relief(s.kind, q, n, spot.way, g, t.fine);
            let o = h(p);
            let d = v(h(p + v(e, 0.0, 0.0)) - o, h(p + v(0.0, e, 0.0)) - o, h(p + v(0.0, 0.0, e)) - o) / e;
            l.n = (n - d.along(n) * bump).unit();
        }
        press(t, p, n, &mut l);
        for f in &t.part.folds {
            bunch(f, p, n, t.fine, &mut l);
        }
    }
    if s.kind == Kind::Glow {
        // It shines in the colour that was written down, tints and all.
        l.own = shown(l.ink);
        l.hot = s.power;
        l.ink = l.ink * 0.12;
    }
    l
}

/// Shine and softness of a kind of material.
fn plain(s: &Stuff, _curve: f32) -> Look {
    let none = V3::default();
    let (gloss, rough, metal, creep, rim) = match s.kind {
        Kind::Paint => (0.30, 0.45, 0.0, v(0.05, 0.04, 0.04), 0.12),
        Kind::Fur => (0.0, 1.0, 0.0, v(0.17, 0.17, 0.17), 1.0),
        Kind::Hair => (0.0, 1.0, 0.0, v(0.12, 0.12, 0.12), 0.5),
        Kind::Feathers => (0.10, 0.6, 0.0, v(0.14, 0.14, 0.14), 0.6),
        Kind::Skin => (0.26, 0.50, 0.0, v(0.26, 0.17, 0.13), 0.35),
        Kind::Scales => (0.45, 0.35, 0.0, v(0.08, 0.08, 0.08), 0.2),
        Kind::Bark => (0.0, 1.0, 0.0, v(0.05, 0.05, 0.05), 0.15),
        Kind::Leaves => (0.12, 0.5, 0.0, v(0.35, 0.40, 0.20), 0.4),
        Kind::Wood => (0.12, 0.6, 0.0, v(0.05, 0.04, 0.03), 0.08),
        Kind::Stone => (0.03, 0.9, 0.0, v(0.04, 0.04, 0.04), 0.08),
        Kind::Brick => (0.02, 0.9, 0.0, v(0.04, 0.03, 0.03), 0.05),
        Kind::Tiles => (0.55, 0.30, 0.0, v(0.04, 0.04, 0.04), 0.05),
        Kind::Metal => (1.0, 0.32, 0.85, none, 0.0),
        Kind::Glass => (1.0, 0.06, 0.0, none, 0.0),
        Kind::Cloth => (0.0, 1.0, 0.0, v(0.16, 0.14, 0.12), 0.5),
        Kind::Clay => (0.10, 0.65, 0.0, v(0.08, 0.06, 0.05), 0.12),
        Kind::Wet => (0.85, 0.22, 0.0, v(0.05, 0.05, 0.05), 0.1),
        Kind::Snow => (0.05, 0.8, 0.0, v(0.22, 0.26, 0.32), 0.3),
        Kind::Glow | Kind::Room => (0.0, 1.0, 0.0, none, 0.0),
        Kind::Eye => (0.8, 0.14, 0.0, v(0.20, 0.12, 0.10), 0.0),
    };
    let mut l = Look { ink: s.ink, n: v(0.0, 0.0, 1.0), gloss, rough, metal, creep, rim, glow: s.glow, own: none, hot: 1.0, mirror: None };
    if s.gloss >= 0.0 {
        l.gloss = if s.kind == Kind::Metal { 1.0 } else { s.gloss };
        l.rough = mix(0.75, 0.08, s.gloss);
    }
    l
}

/// The colour before any tint, never quite even.
fn base(s: &Stuff, p: V3, n: V3, spot: &Spot, g: f32, fine: f32, wild: f32) -> V3 {
    let even = if s.gloss > 0.6 { 0.25 } else { 1.0 };
    let big = (fbm(p / (g * 5.0) + v(3.0, 7.0, 1.0), 3) - 0.5) * even;
    let c = s.ink;
    let other = s.ink2.unwrap_or(deeper(c));
    // Warm and cool versions of the same colour lie next to each other.
    let sway = |c: V3, k: f32| c * v(1.0 + big * k, 1.0 + big * k * 0.6, 1.0 - big * k * 0.4);
    match s.kind {
        Kind::Fur | Kind::Hair | Kind::Feathers | Kind::Leaves => {
            let clump = fbm(p / (g * 1.2) + v(5.0, 5.0, 5.0), 3) - 0.5;
            let c = c.mix(other, (0.28 + 0.30 * step(0.55, 0.98, n.y) + 1.1 * big + 1.1 * clump + 0.12 * wild).clamp(0.0, 1.0));
            c * (1.0 + 0.10 * wild)
        }
        Kind::Skin => {
            let blotch = fbm(p / (g * 7.0), 3) - 0.5;
            let small = fbm(p / (g * 1.3) + v(2.0, 9.0, 4.0), 2) - 0.5;
            let grain = noise(p / g * 4.0) - 0.5;
            // Blood shines through in some places, others are thinner and more olive.
            let red = c * v(1.06, 0.80, 0.76);
            let pale = c * v(0.96, 1.02, 0.96);
            let c = c.mix(red, (0.18 + blotch * 2.0 + small * 0.6).clamp(0.0, 1.0) * 0.8).mix(pale, (0.1 - blotch * 2.4).clamp(0.0, 0.8));
            let c = c.mix(other, if s.ink2.is_some() { (big * 2.4 + small + 0.18).clamp(0.0, 0.75) } else { 0.0 });
            c * (1.0 + grain * 0.10 + small * 0.12)
        }
        Kind::Bark => {
            let q = stretch(p, spot.way, 5.0) / g;
            let r = 1.0 - (2.0 * fbm(q + v(0.5, 0.5, 0.5) * fbm(q * 0.7, 2), 3) - 1.0).abs() * 2.0;
            c.mix(other * 0.45, step(0.75, 0.20, r)) * (1.0 + 0.5 * big)
        }
        Kind::Wood => {
            let q = stretch(p, spot.way, 16.0) / g;
            let r = (fbm(q * 0.9, 3) * 9.0 + noise(q * 7.0) * 0.8).sin() * 0.5 + 0.5;
            sway(c.mix(other, r * 0.65), 0.5) * (0.92 + 0.16 * noise(q * 14.0))
        }
        Kind::Stone => {
            let q = p / g;
            let c = c.mix(other, (0.5 + big * 2.4 + (noise(q * 3.0) - 0.5) * 0.5).clamp(0.0, 1.0) * 0.8);
            sway(c, 0.35) * (0.86 + 0.28 * noise(q * 11.0)) * (1.0 - 0.40 * crack(q * 0.35))
        }
        Kind::Brick => {
            let (stone, id) = laid(p, n, g, false);
            let wear = fbm(p / g * 0.35, 3) - 0.5;
            // No two bricks are burnt alike; soot and rain draw broad stains over the wall.
            let face = c.mix(deeper(c), (id * 1.5 - 0.35).clamp(0.0, 1.0) * 0.8) * (0.80 + 0.45 * id) * (0.92 + 0.16 * noise(p / g * 14.0));
            let joint = s.ink2.unwrap_or(c.mix(v(0.30, 0.28, 0.26), 0.6) * 0.75);
            joint.mix(face, stone) * (1.0 + 0.9 * wear)
        }
        Kind::Tiles => {
            let (stone, id) = laid(p, n, g, true);
            s.ink2.unwrap_or(c * 0.35).mix(c * (0.90 + 0.20 * id), stone) * (1.0 + 0.2 * big)
        }
        Kind::Scales => {
            let (a, b, id) = cells(stretch(p, spot.way, 1.3) / g);
            c.mix(other, (id * 0.8 + big).clamp(0.0, 1.0)) * mix(0.35, 1.12, step(0.0, 0.28, b - a)) * (1.0 + 0.3 * (0.5 - a))
        }
        Kind::Cloth => {
            let q = p / thread(g, fine);
            sway(c.mix(other, (big * 0.7 + 0.14).clamp(0.0, 0.5)), 0.3) * (0.95 + 0.10 * noise(q * 1.3)) * (1.0 + 0.05 * (q.x * TAU).sin() * (q.y * TAU).sin())
        }
        Kind::Metal => sway(c, 0.18) * (1.0 + 0.25 * big) * (0.95 + 0.10 * noise(stretch(p, v(0.0, 1.0, 0.0), 6.0) / g * 9.0)),
        Kind::Snow => c * (0.97 + 0.06 * big),
        Kind::Glass => c,
        Kind::Glow | Kind::Room => if s.ink2.is_some() { c.mix(other, (0.4 + big * 3.0).clamp(0.0, 1.0)) } else { c },
        _ => sway(if s.ink2.is_some() { c.mix(other, (0.5 + big * 3.0).clamp(0.0, 1.0)) } else { c }, 0.35) * (1.0 + 0.22 * big) * (1.0 + 0.06 * even * (noise(p / g * 6.0) - 0.5)),
    }
}

/// Creases bend the light and hold shade, deepest in the middle of the line.
fn press(t: &Thing, p: V3, n: V3, l: &mut Look) {
    for c in &t.part.creases {
        if (p - c.mid).dot(p - c.mid) > c.reach * c.reach {
            continue;
        }
        let (mut best, mut at) = (V3::default(), f32::MAX);
        let mut along = 0.0;
        for (i, s) in c.pts.windows(2).enumerate() {
            let e = s[1] - s[0];
            let k = ((p - s[0]).dot(e) / (e.dot(e) + 1e-12)).clamp(0.0, 1.0);
            let q = p - s[0] - e * k;
            // Height over the skin does not count: the line may float a little above it.
            let q = q.along(n) + n * (q.dot(n) * 0.40);
            if q.dot(q) < at {
                (at, best, along) = (q.dot(q), q, (i as f32 + k) / (c.pts.len() - 1) as f32);
            }
        }
        let w = c.w * (4.0 * along * (1.0 - along)).max(0.0).powf(0.45) + 1e-6;
        let d = at.sqrt() / w;
        if d > 4.0 {
            continue;
        }
        let hill = (-d * d * 0.5).exp() * c.deep;
        // The slope of the fold, with a soft swelling beside it.
        let push = best / (w * w) * (hill * w * 1.05) - best / (w * w) * (w * 0.22 * c.deep * (-(d - 2.0) * (d - 2.0)).exp());
        l.n = (l.n - push.along(n)).unit();
        l.ink = l.ink * (v(1.0, 1.0, 1.0) - v(0.50, 0.62, 0.66) * (0.9 * (-d * d * 1.6).exp() * c.deep.min(1.2)));
    }
}

/// Height of bunched or hanging cloth at a point.
fn cloth_wave(f: &Fold, p: V3) -> f32 {
    let q = p - f.at;
    if f.hang > 0.0 {
        // Folds that start under a waist or a shoulder and open towards the hem.
        let down = (-q.dot(f.way) / f.r).clamp(0.0, 1.0);
        let flat = q.along(f.way);
        let side = f.way.side();
        let a = flat.dot(side).atan2(flat.dot(f.way.cross(side)));
        let a = a + 0.55 * (fbm(v(a.cos() * 2.0, a.sin() * 2.0, down * 1.4 + f.at.x * 7.0), 2) - 0.5);
        let x = (a * f.hang * 0.5).sin();
        let much = 0.35 + 1.3 * noise(v(a.cos() * f.hang * 0.35 + 3.0, a.sin() * f.hang * 0.35, 1.0 + f.at.z * 9.0));
        return f.w * f.deep * 0.22 * step(0.0, 0.75, down) * much * (x + 0.30 * (2.0 * a * f.hang * 0.5 + 0.8).sin());
    }
    let d = q.len() / f.r;
    if d >= 1.0 {
        return 0.0;
    }
    let fall = (1.0 - d * d).powi(2);
    let own = f.at * (3.1 / f.w);
    // The ridges wander, run into each other and end.
    let u = q.dot(f.way) / f.w + 1.9 * (fbm(q / (f.w * 3.4) + own, 2) - 0.5);
    let much = step(0.25, 0.72, noise(q / (f.w * 2.3) + own + v(9.0, 2.0, 5.0)));
    f.w * f.deep * 0.26 * fall * much * ((u * TAU).sin() + 0.35 * (u * TAU * 2.0 + 1.1).sin())
}

fn bunch(f: &Fold, p: V3, n: V3, fine: f32, l: &mut Look) {
    if f.hang <= 0.0 && (p - f.at).dot(p - f.at) > f.r * f.r {
        return;
    }
    let e = (f.w * 0.10).max(fine * 0.7);
    // Folds that are finer than two pixels only make noise.
    let seen = step(1.2, 4.0, f.w / fine.max(1e-9));
    if seen <= 0.0 {
        return;
    }
    let o = cloth_wave(f, p);
    let d = v(cloth_wave(f, p + v(e, 0.0, 0.0)) - o, cloth_wave(f, p + v(0.0, e, 0.0)) - o, cloth_wave(f, p + v(0.0, 0.0, e)) - o) / e;
    l.n = (l.n - d.along(n) * seen).unit();
    let deep = (o / (f.w * 0.26 * f.deep.max(0.1))).clamp(-1.0, 1.0);
    l.ink = l.ink * (1.0 + seen * f.deep.min(1.0) * if deep < 0.0 { 0.34 * deep } else { 0.08 * deep });
}

/// Rust eats from hollows and seams outwards and runs down in streaks.
fn rust(s: &Stuff, p: V3, g: f32, curve: f32, up: f32, l: &mut Look) {
    let q = p / g;
    let runs = fbm(v(q.x * 7.0, q.y * 0.5, q.z * 7.0), 2) - 0.5;
    // Some plates are eaten through and others nearly whole; small specks lie over both.
    let plates = fbm(q * 0.45 + v(4.0, 0.0, 2.0), 3) - 0.5;
    let specks = fbm(q * 3.6 + v(0.0, 8.0, 2.0), 5) - 0.5;
    let f = 1.45 * plates + 1.05 * specks + 0.5 + 0.50 * runs - 0.40 * curve.clamp(-0.4, 0.25) + 0.07 * up;
    let edge = 1.0 - s.rust;
    // First a dull stain, then the crust itself.
    let stain = step(edge - 0.30, edge + 0.05, f) * 0.55;
    let m = step(edge - 0.06, edge + 0.20, f);
    let k = fbm(q * 5.0, 4);
    let warm = v(0.215, 0.078, 0.030).mix(v(0.070, 0.030, 0.020), step(0.40, 0.68, k)).mix(v(0.40, 0.175, 0.060), step(0.58, 0.80, fbm(q * 9.0 + v(3.0, 0.0, 0.0), 3)) * 0.75);
    l.ink = l.ink.mix(v(0.11, 0.058, 0.036), stain).mix(warm, m);
    l.metal *= 1.0 - m.max(stain);
    l.gloss = mix(l.gloss, 0.06, m.max(stain));
    l.rough = mix(l.rough, 0.9, m.max(stain));
}

/// The ball of an eye: white with a blush, a living iris, a pupil. The eye looks along +z.
fn eye(s: &Stuff, p: V3, mut l: Look) -> Look {
    let Some(e) = s.eye else { return l };
    let n = p.unit();
    l.n = n;
    let r = (n.x * n.x + n.y * n.y).sqrt();
    let k = r / (e.wide * 0.80);
    let a = n.y.atan2(n.x);
    // White, redder towards the corners, with a few veins.
    let vein = step(0.86, 0.97, 1.0 - (2.0 * fbm(v(n.x * 5.0, n.y * 9.0, 3.0), 3) - 1.0).abs());
    let corner = step(0.45, 0.95, n.x.abs());
    let mut c = e.white * v(1.0, 1.0 - 0.10 * vein, 1.0 - 0.10 * vein) * v(1.0, 0.94, 0.91).mix(v(0.95, 0.68, 0.62), corner);
    if n.z > 0.0 && k < 1.15 {
        let ray = noise(v(a * 9.0, k * 1.5, 1.0)) * 0.6 + noise(v(a * 23.0, k * 2.5, 5.0)) * 0.4;
        let near = lighter(e.iris).mix(v(0.75, 0.45, 0.14) * e.iris.most().max(0.2), 0.35);
        let mut i = e.iris * (0.75 + 1.1 * ray);
        i = i.mix(near, step(0.75, 0.42, k) * 0.55);
        // Light falls in from above and lights the iris from below.
        i = i * mix(0.55, 1.75, step(0.35, -0.45, n.y / e.wide));
        i = i * (1.0 - 0.80 * step(0.78, 1.0, k));
        let hole = if e.slit { ((n.x / (e.wide * 0.14)).powi(2) + (n.y / (e.wide * 0.72)).powi(2)).sqrt() } else { k / 0.42 };
        i = i.mix(v(0.004, 0.004, 0.005), step(1.14, 0.90, hole));
        c = c.mix(i, step(1.08, 0.94, k));
    }
    // The upper lid throws its shadow on the ball, the corners lie deep, and along the lower lid
    // runs a wet pink rim. Without these three an eye is only a sticker.
    let almond = (1.0 - n.x * n.x).max(0.0);
    let (up, down) = (e.up * almond, -e.down * almond);
    c = c * mix(0.22, 1.0, step(up + 0.02, up - 0.46, n.y)) * mix(0.50, 1.0, step(1.0, 0.62, n.x.abs()));
    let rim = step(down + 0.13, down + 0.05, n.y);
    c = c.mix(v(0.52, 0.27, 0.22) * e.white.most(), rim * 0.75);
    l.ink = c;
    l
}

/// How the light plays on a point. `lit`: share of the sun, `open`: share of the sky. All in the world.
pub fn shade(w: &World, p: V3, n: V3, to_eye: V3, l: &Look, lit: f32, open: f32) -> V3 {
    let q = &w.light;
    let face = n.dot(q.sun_at);
    let side = |c: f32| ((face + c) / (1.0 + c)).max(0.0);
    let sun = q.sun * v(side(l.creep.x), side(l.creep.y), side(l.creep.z)) * lit;
    let up = 0.5 + 0.5 * n.y;
    // Light that bounces inside a hollow takes the colour of the hollow.
    let o = v(open, open, open).mix(v(1.0, 1.0, 1.0), 0.0) + l.ink * (0.45 * open * (1.0 - open));
    let sky = q.sky * o.each(|x| (0.18 + 0.82 * x) * (0.30 + 0.70 * up));
    let low = q.bounce * ((1.0 - up) * (0.3 + 0.7 * open));
    // The bright part of the sky gives every form a lit and a shaded side, also away from the sun.
    let aside = n.dot(q.side_at);
    let sky = sky * (1.0 + 0.62 * aside) + q.side * (aside.max(0.0) * (0.25 + 0.75 * open));
    let mut e = sun + sky + low;
    let away = n * (2.0 * n.dot(to_eye)) - to_eye;
    let mut shine = V3::default();
    for a in &w.scene.lamps {
        let d = a.at - p;
        let far = d.len();
        let k = w.size * 0.30;
        let way = d / far.max(1e-6);
        let b = ((n.dot(way) + 0.25) / 1.25).max(0.0);
        let mut much = a.power * 2.2 * k * k / (far * far + k * k * 0.04);
        if much < 0.004 {
            continue;
        }
        if much * b > 0.05 {
            much *= w.lamplit(p, n, a);
        }
        e += a.ink * (much * b * (0.4 + 0.6 * open));
        if l.gloss > 0.25 && l.rough < 0.5 {
            // Lacquer and wet things show every lamp as a small bright spot.
            let sharp = 1.2 / (l.rough * l.rough + 0.004);
            shine += a.ink * (much.min(3.0) * away.dot(way).max(0.0).powf(sharp) * l.gloss * (0.6 + sharp * 0.012));
        }
    }
    let mut c = l.ink * e * (1.0 - l.metal) + shine;
    if l.glow > 0.0 {
        c += l.ink * l.ink.each(f32::sqrt) * q.sun * (l.glow * (0.35 + 0.65 * lit) * (0.35 + 0.65 * (-face).max(0.0)));
    }
    let nv = n.dot(to_eye).clamp(0.0, 1.0);
    if l.gloss > 0.0 {
        let f0 = v(1.0, 1.0, 1.0) * mix(0.04, 0.075, step(0.8, 1.0, l.gloss));
        let f0 = f0.mix(l.ink, l.metal);
        let edge = (1.0 - nv).powi(5) * (1.0 - l.rough * 0.7);
        let f = f0 + (v(1.0, 1.0, 1.0) - f0) * edge;
        // Something mirrored close by hides the sky, so its dark side counts as well.
        let image = l.mirror.unwrap_or_else(|| w.around(away, l.rough));
        c += image * f * (l.gloss * if l.mirror.is_some() { 1.0 } else { 0.25 + 0.75 * open });
        let half = (q.sun_at + to_eye).unit();
        let sharp = 2.0 / (l.rough * l.rough * l.rough * l.rough + 0.0016);
        let spot = n.dot(half).max(0.0).powf(sharp) * (sharp + 8.0) * 0.04;
        c += q.sun * f * (spot.min(9.0) * lit * l.gloss * step(-0.05, 0.15, face));
    }
    if l.rim > 0.0 {
        let r = (1.0 - nv).powf(2.6) * (0.35 + face).clamp(0.0, 1.0) * (0.25 + 0.75 * lit);
        c += q.sun * (0.36 * l.rim * r * (0.25 + l.ink.grey()));
        c += q.sun * l.ink * (0.055 * l.rim * (0.4 + 0.6 * open));
    }
    let behind = -to_eye.dot(q.sun_at);
    if behind > 0.15 && l.metal < 0.5 && !q.night {
        // With the sun behind it a thing is dark but wears a bright seam: light grazes its outline
        // and shines through the last hairs.
        let seam = (1.0 - nv).powf(1.7) * step(-0.55, 0.25, face) * step(0.15, 0.9, behind);
        c += q.sun * (l.ink * 0.9 + v(0.05, 0.05, 0.05)) * (seam * (0.55 + 0.60 * l.rim) * (0.35 + 0.65 * open));
    }
    if (q.indoors || q.night) && l.metal < 0.5 {
        // A cool light from behind lifts a dark outline off a dark background.
        c += q.sky * l.ink.each(f32::sqrt) * (0.55 * (1.0 - nv).powi(3) * open * (0.4 + 0.6 * up));
    }
    // A sign of common strength keeps its colour; only the middle of a stronger light burns out to white.
    let core = ((l.hot - 1.7) * 0.50).clamp(0.0, 0.92) * step(0.25, 1.0, nv);
    c + l.own.mix(v(1.0, 0.97, 0.92) * l.own.most(), core) * (1.12 + (l.hot - 1.0) * 0.70)
}
