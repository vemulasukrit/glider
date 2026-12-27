//! The ground: snow drifts, dunes, meadow, stones, boards, a table, and still or moving water.

use std::f32::consts::TAU;

use crate::math::{V3, cells, fbm, linear, mix, noise, step, v};
use crate::scene::{Grow, Soil, Where};
use crate::skin::{Look, deeper};
use crate::world::World;

/// The noise below was tuned for a subject of this radius; other sizes are measured against it.
const TUNED: f32 = 350.0;

pub fn usual(s: Soil) -> V3 {
    linear(match s {
        Soil::Snow => v(0.95, 0.96, 0.98),
        Soil::Sand => v(0.82, 0.70, 0.52),
        Soil::Grass => v(0.34, 0.43, 0.18),
        Soil::Earth => v(0.42, 0.33, 0.25),
        Soil::Stone => v(0.55, 0.53, 0.50),
        Soil::Asphalt => v(0.24, 0.24, 0.25),
        Soil::Water => v(0.10, 0.22, 0.26),
        Soil::Floor => v(0.50, 0.34, 0.21),
        Soil::Table => v(0.42, 0.28, 0.18),
        Soil::Plain => v(0.60, 0.57, 0.53),
    })
}

/// A point on the ground, ready to be lit. `water` is 1 where it is water.
pub struct Spot {
    pub look: Look,
    pub water: f32,
    /// How much this ground draws mirrored lights out into streaks: wet, but not smooth.
    pub streak: f32,
}

/// Which way a brush runs over this kind of ground.
pub fn way(w: &World) -> V3 {
    match w.scene.ground.as_ref().map(|g| g.soil) {
        Some(Soil::Floor) => v(0.0, 0.0, 1.0),
        _ => v(1.0, 0.0, 0.12),
    }
}

/// How deep inside a pond this place is, above 0 inside.
fn pond(w: &World, x: f32, z: f32) -> f32 {
    let mut best = -1.0f32;
    for p in &w.scene.ponds {
        let (dx, dz) = ((x - p.at.x) / p.r[0], (z - p.at.z) / p.r[1]);
        let d = (dx * dx + dz * dz).sqrt();
        if d < 1.6 {
            best = best.max(1.0 - d + (fbm(v(dx * 3.0, dz * 3.0, 4.0), 3) - 0.5) * 0.35);
        }
    }
    best
}

fn all_water(w: &World) -> bool {
    w.scene.ground.as_ref().is_some_and(|g| g.soil == Soil::Water)
}

/// Height above the level of the ground.
pub fn height(w: &World, x: f32, z: f32) -> f32 {
    let Some(g) = &w.scene.ground else { return 0.0 };
    if g.bumps <= 0.0 || g.soil == Soil::Water {
        return 0.0;
    }
    let k = TUNED / w.size;
    let (px, pz) = ((x - w.mid.x) * k, (z - w.mid.z) * k);
    let far = (px * px + pz * pz).sqrt();
    let fade = step(60.0 * TUNED, 6.0 * TUNED, far);
    if fade <= 0.0 {
        return 0.0;
    }
    let p = v(px, 3.0 + w.scene.seed as f32 * 7.31 % 97.0, pz);
    let mut h = match g.soil {
        Soil::Snow => {
            let q = v(p.x * 0.0040, p.y, p.z * 0.0052);
            105.0 * (fbm(v(q.x * 0.75, q.y, q.z * 1.3), 2) - 0.5) + 15.0 * (fbm(v(q.x * 1.9, q.y + 8.0, q.z * 5.1), 2) - 0.5) + 1.6 * (noise(v(q.x * 8.5, q.y, q.z * 27.0)) - 0.5)
        }
        Soil::Sand => {
            let big = 70.0 * (fbm(v(p.x * 0.003, p.y, p.z * 0.004), 2) - 0.5);
            let warp = 90.0 * fbm(v(p.x * 0.008, p.y, p.z * 0.008), 3);
            let r = ((p.z * 0.9 + p.x * 0.25 + warp) / 21.0 * TAU).sin();
            big + 1.7 * (r - 0.35 * r * r) * step(0.30, 0.60, fbm(v(p.x * 0.006, p.y + 5.0, p.z * 0.006), 2))
        }
        Soil::Grass => 46.0 * (fbm(v(p.x * 0.004, p.y, p.z * 0.004), 3) - 0.5) + 5.0 * (noise(v(p.x * 0.05, p.y, p.z * 0.05)) - 0.5),
        Soil::Earth => {
            let clod = cells(v(p.x * 0.06, p.y, p.z * 0.06));
            34.0 * (fbm(v(p.x * 0.005, p.y, p.z * 0.005), 3) - 0.5) + 11.0 * (fbm(v(p.x * 0.04, p.y, p.z * 0.04), 3) - 0.5) + 4.0 * step(0.45, 0.10, clod.0) * step(0.6, 0.8, clod.2)
        }
        Soil::Stone => {
            let (a, b, id) = cells(v(p.x / 74.0, 0.5, p.z / 60.0));
            6.0 * step(0.02, 0.16, b - a) + 5.0 * (id - 0.5) - 4.0 * a * a + 1.5 * (fbm(v(p.x * 0.05, p.y, p.z * 0.05), 3) - 0.5)
        }
        Soil::Asphalt => 10.0 * (fbm(v(p.x * 0.004, p.y, p.z * 0.004), 2) - 0.5),
        Soil::Floor => {
            let (_, edge) = board(p.x);
            2.4 * step(0.0, 0.045, edge) + 0.4 * noise(v(p.x * 0.2, p.y, p.z * 0.01))
        }
        _ => 0.0,
    };
    // Hills lie flat around the things, so that nothing hangs over a hollow.
    let near = w.field.at(v(x, w.scene.level + w.size * 0.012, z)) * k;
    if !matches!(g.soil, Soil::Floor | Soil::Stone | Soil::Asphalt) {
        h *= 1.0 - 0.95 * (-(near.max(0.0) / 70.0).powi(2)).exp();
    }
    // Snow, sand and earth sink under a heavy body and are pushed up around it.
    if matches!(g.soil, Soil::Snow | Soil::Sand | Soil::Earth) {
        let d = near;
        // No step under the body: the lattice is coarse, and a step would stand in front of thin feet.
        h += -5.0 * (-(d.max(0.0) / 26.0).powi(2)).exp() + 6.0 * (-((d - 58.0) / 24.0).powi(2)).exp();
    }
    if !w.scene.paths.is_empty() {
        h *= 1.0 - 0.7 * path(w, x, z).1;
    }
    let mut h = h * g.bumps * fade / k;
    if !w.scene.ponds.is_empty() {
        let d = pond(w, x, z);
        h = mix(h, -0.02 * w.size, step(-0.12, 0.05, d));
    }
    h
}

/// Which board lies here and how far its nearest edge is.
fn board(x: f32) -> (f32, f32) {
    let q = x / 52.0;
    let i = q.floor();
    (i, (q - i).min(1.0 - (q - i)))
}

/// Colour of a painted path and how much of it lies here.
fn path(w: &World, x: f32, z: f32) -> (V3, f32) {
    let mut out = (V3::default(), 0.0f32);
    for (l, _) in &w.scene.paths {
        let p = v(x, 0.0, z);
        let mut d = f32::MAX;
        for s in l.pts.windows(2) {
            let e = s[1] - s[0];
            let t = ((p - s[0]).dot(e) / (e.dot(e) + 1e-9)).clamp(0.0, 1.0);
            d = d.min((p - s[0] - e * t).len());
        }
        let half = l.w * 0.5;
        let k = step(half * 1.15, half * 0.85, d + (fbm(p * (3.0 / l.w), 3) - 0.5) * half * 0.5);
        if k > out.1 {
            out = (l.ink, k);
        }
    }
    out
}

/// Where a ray meets the ground, as a distance.
pub fn hit(w: &World, o: V3, d: V3) -> Option<f32> {
    w.scene.ground.as_ref()?;
    if d.y > -1e-5 {
        return None;
    }
    let flat = (w.scene.level - o.y) / d.y;
    if flat <= 0.0 || flat > 4000.0 * w.size {
        return None;
    }
    let ground = |t: f32| {
        let p = o + d * t;
        w.scene.level + height(w, p.x, p.z) - o.y
    };
    let mut t = flat;
    // At a flat angle the hills shift the meeting point a lot, so it is found step by step.
    for _ in 0..7 {
        let want = ground(t) / d.y;
        t += (want - t).clamp(-flat * 0.25, flat * 0.25) * 0.75;
        t = t.max(flat * 0.2);
    }
    if (ground(t) / d.y - t).abs() < flat * 0.002 {
        return Some(t);
    }
    // Behind steep hills those steps jump to and fro: there the first crossing is searched.
    let tall = 0.30 * w.size * w.scene.ground.as_ref()?.bumps.clamp(0.1, 4.0);
    let (first, last) = (((w.scene.level + tall - o.y) / d.y).max(flat * 0.05), (w.scene.level - tall - o.y) / d.y);
    let steps = 28;
    let mut near = first;
    for i in 1..=steps {
        let mut far = first + (last - first) * (i as f32 / steps as f32).powi(2);
        if d.y * far < ground(far) {
            for _ in 0..9 {
                let half = (near + far) * 0.5;
                if d.y * half < ground(half) { far = half } else { near = half }
            }
            return Some(far);
        }
        near = far;
    }
    Some(t)
}

pub fn spot(w: &World, p: V3, pixel: f32) -> Option<Spot> {
    let g = w.scene.ground.as_ref()?;
    let k = TUNED / w.size;
    let mut water = if all_water(w) { 1.0 } else if w.scene.ponds.is_empty() { 0.0 } else { step(-0.03, 0.03, pond(w, p.x, p.z)) };
    let e = (4.0 / k).max(pixel * 1.2);
    let slope = |f: &dyn Fn(f32, f32) -> f32| v(f(p.x - e, p.z) - f(p.x + e, p.z), 2.0 * e, f(p.x, p.z - e) - f(p.x, p.z + e)).unit();
    let mut n = slope(&|x, z| height(w, x, z));
    let mut streak = 0.0;
    let ink = g.ink.unwrap_or(usual(g.soil));
    let q = v(p.x - w.mid.x, 0.0, p.z - w.mid.z) * k;
    let big = fbm(q * 0.006 + v(2.0, 1.0, 5.0), 4) - 0.5;
    let fine = noise(q * 0.35) - 0.5;
    let mut l = Look { ink, n, gloss: 0.0, rough: 0.9, metal: 0.0, creep: v(0.06, 0.05, 0.05), rim: 0.1, glow: 0.0, own: V3::default(), hot: 1.0, mirror: None };
    let other = g.ink2.unwrap_or(deeper(ink));
    match g.soil {
        Soil::Snow => {
            l.creep = v(0.16, 0.20, 0.26);
            l.ink = ink * (1.0 + 0.05 * big + 0.03 * fine);
        }
        Soil::Sand => l.ink = ink.mix(other, (0.25 + big * 1.4).clamp(0.0, 0.7)) * (1.0 + 0.14 * fine),
        Soil::Grass => {
            l.ink = ink.mix(other, (0.55 + big * 2.2).clamp(0.0, 1.0)) * (0.62 + 0.5 * noise(q * 0.12));
        }
        Soil::Earth => l.ink = ink.mix(other, (0.4 + big * 2.6 + fine * 0.4).clamp(0.0, 1.0)) * (0.92 + 0.25 * noise(q * 0.09)),
        Soil::Stone => {
            let (a, b, id) = cells(v(q.x / 74.0, 0.5, q.z / 60.0));
            l.ink = ink.mix(other, (id * 0.7 + big).clamp(0.0, 1.0)) * (0.85 + 0.3 * noise(q * 0.09)) * mix(0.38, 1.0, step(0.02, 0.14, b - a)) * (1.0 + 0.12 * fine);
        }
        Soil::Asphalt => {
            let grit = noise(q * 0.9) * 0.6 + noise(q * 2.1) * 0.4;
            let patch = step(0.60, 0.64, fbm(q * 0.0035 + v(1.0, 0.0, 7.0), 2));
            l.ink = ink.mix(other, (0.3 + big * 1.8 + patch * 0.35).clamp(0.0, 0.9)) * (0.72 + 0.56 * grit);
        }
        Soil::Floor => {
            let (i, edge) = board(q.x);
            let r = (fbm(v(q.x * 0.09 + i * 9.0, 1.0, q.z * 0.006), 3) * 12.0).sin() * 0.5 + 0.5;
            l.ink = ink.mix(other, r * 0.55 + 0.35 * noise(v(i * 3.7, 0.0, (q.z / 700.0 + i * 0.37).floor()))) * (0.95 + 0.12 * noise(v(q.x * 0.6, 0.0, q.z * 0.02))) * mix(0.25, 1.0, step(0.0, 0.03, edge));
            l.gloss = 0.35;
            l.rough = 0.45;
        }
        Soil::Table => {
            let r = (fbm(v(q.x * 0.010, 1.0, q.z * 0.10), 4) * 14.0).sin() * 0.5 + 0.5;
            l.ink = ink.mix(other, r * 0.45 + big * 0.5 + 0.1) * (0.96 + 0.10 * noise(v(q.x * 0.03, 0.0, q.z * 0.7)));
            l.gloss = 0.30;
            l.rough = 0.5;
        }
        Soil::Plain | Soil::Water => l.ink = ink * (1.0 + 0.20 * big + 0.05 * fine),
    }
    if !w.scene.paths.is_empty() {
        let (c, m) = path(w, p.x, p.z);
        l.ink = l.ink.mix(c * (0.85 + 0.35 * noise(q * 0.09) + 0.2 * fine), m);
    }
    for t in &g.tints {
        l.ink = l.ink.mix(t.ink * (1.0 + 0.3 * big), ground_mask(&t.spots, p, t.soft.unwrap_or(w.size * 0.06)) * t.strength);
    }
    if g.wet > 0.0 {
        // Wet ground is darker, and its hollows hold water.
        let film = step(1.0 - g.wet - 0.15, 1.0 - g.wet + 0.15, fbm(q * 0.008 + v(8.0, 0.0, 8.0), 3) * 0.8 + 0.15 - height(w, p.x, p.z) * k * 0.012);
        l.ink = l.ink * mix(1.0, 0.55, film.max(g.wet * 0.5));
        l.gloss = l.gloss.max(0.3 + 0.7 * film);
        l.rough = mix(l.rough, 0.08, film);
        water = water.max(film * 0.85);
        n = n.mix(v(0.0, 1.0, 0.0), film * 0.92).unit();
        if let Some(r) = rings(w, q) {
            n = (n + r * film).unit();
        }
        if matches!(g.soil, Soil::Asphalt | Soil::Stone | Soil::Plain) {
            streak = 1.0;
        }
    }
    if water > 0.0 && (all_water(w) || !w.scene.ponds.is_empty()) {
        let ink = if all_water(w) { ink } else { w.scene.ponds.iter().find_map(|p| p.ink).unwrap_or(usual(Soil::Water)) };
        let near = w.field.at(v(p.x, w.scene.level, p.z)) * k;
        let wave = |x: f32, z: f32| {
            let q = v(x - w.mid.x, 0.0, z - w.mid.z) * k;
            // Long flat waves, and rings around whatever stands in the water.
            let ring = if near < 260.0 { 1.3 * (near / 17.0 * TAU).sin() * (-near / 90.0).exp() } else { 0.0 };
            g.bumps * (9.0 * fbm(v(q.x * 0.010, 3.0, q.z * 0.034), 3) + 1.6 * noise(v(q.x * 0.06, 6.0, q.z * 0.15)) + ring) / k
        };
        let wn = slope(&wave);
        n = n.mix(wn, water).unit();
        l.ink = l.ink.mix(ink, water);
        l.gloss = mix(l.gloss, 1.0, water);
        l.rough = mix(l.rough, 0.10, water);
    }
    l.n = n;
    Some(Spot { look: l, water, streak })
}

/// The rings that raindrops leave on standing water, as a tilt of the surface.
fn rings(w: &World, q: V3) -> Option<V3> {
    let rain = w.scene.scatter.iter().find(|s| s.grow == Grow::Rain)?;
    let size = 11.0;
    let p = v(q.x / size, 0.5, q.z / size);
    let (d, _, id) = cells(p);
    if id > (rain.count as f32 / 2500.0).clamp(0.15, 0.7) {
        return None;
    }
    // Every drop fell at another moment, so its ring has another width.
    let wide = 0.08 + 0.34 * (id * 97.0).fract();
    let wave = ((d - wide) * 42.0).sin() * (-((d - wide) / 0.07).powi(2)).exp() * (1.0 - wide * 1.6);
    let e = 0.02;
    let (dx, dz) = (cells(p + v(e, 0.0, 0.0)).0 - d, cells(p + v(0.0, 0.0, e)).0 - d);
    Some(v(dx, 0.0, dz) * (wave * 0.07 / e))
}

/// Tints of the ground know places, patches and spots.
fn ground_mask(list: &[Where], p: V3, soft: f32) -> f32 {
    let wave = (fbm(p / (soft * 3.0), 3) - 0.5) * soft * 1.6;
    list.iter().fold(1.0, |m, w| {
        m * match *w {
            Where::Left(x) => step(x + soft, x - soft, p.x + wave),
            Where::Right(x) => step(x - soft, x + soft, p.x + wave),
            Where::Front(z) => step(z - soft, z + soft, p.z + wave),
            Where::Behind(z) => step(z + soft, z - soft, p.z + wave),
            Where::Near(c, r, _) => step(r + soft, (r - soft).max(0.0), v(p.x - c.x, 0.0, p.z - c.z).len() + wave),
            Where::Patches(s, k) => step(1.0 - k - 0.1, 1.0 - k + 0.1, (fbm(p / s, 4) - 0.5) * 1.9 + 0.5),
            Where::Spots(s, k) => step(k * 0.8 + 0.08, k * 0.8 - 0.08, cells(v(p.x / s, 0.5, p.z / s)).0),
            _ => 1.0,
        }
    })
}
