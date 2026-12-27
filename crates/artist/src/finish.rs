//! The painter's hand over the whole picture: visible strokes along the forms,
//! smoke, glow, and the last look at the balance of light.

use crate::brush::{Back, Stroke, Tip, pull};
use crate::math::{Dice, V3, fbm, mix, noise, step, tone, v, vivid};
use crate::pool;
use crate::render::{GROUND, SKY, Seen};
use crate::scene::{Grow, Hour, Joint, Kind, Smoke};
use crate::skin;
use crate::world::World;

/// Repaints the picture with strokes from broad to fine. A stroke ends where the
/// colour changes, so forms stay crisp; where two tones are close it runs across
/// and the edge gets lost, as in a real painting.
pub fn over_paint(w: &World, px: &mut Vec<V3>, seen: &[Seen], back: &[Back]) {
    let (wide, tall) = (w.view.wide, w.view.tall);
    let unit = (wide.min(tall) as f32 / 800.0).max(0.4);
    for (layer, (r, bound, alpha)) in [(8.5, 0.050, 0.80), (4.6, 0.045, 0.75), (2.4, 0.040, 0.60)].into_iter().enumerate() {
        let r = r * unit;
        let gap = r * 1.25;
        let from: &[V3] = px;
        let (nx, ny) = ((wide as f32 / gap) as usize + 1, (tall as f32 / gap) as usize + 1);
        let made = pool::each(ny, |j| {
            let mut d = Dice::new(w.scene.seed, (layer * 10_000 + j) as u64 + 300_000);
            (0..nx).filter_map(|i| touch(w, from, seen, [(i as f32 + d.one()) * gap, (j as f32 + d.one()) * gap], r, bound, alpha, &mut d)).collect::<Vec<_>>()
        });
        // Strokes of one layer lie in no visible order.
        let mut all: Vec<Stroke> = made.into_iter().flatten().collect();
        let mut d = Dice::new(w.scene.seed, 9 + layer as u64);
        for i in (1..all.len()).rev() {
            all.swap(i, (d.bits() % (i as u64 + 1)) as usize);
        }
        let mut top = vec![0.0; px.len()];
        pull(&all, px, &mut top, back, wide);
    }
}

/// The brush may change the tone of a surface, but it may not smear what is small or sharp:
/// the further a stroke is from the clean colour, the less of it stays. Outlines stay almost clean.
pub fn keep_detail(w: &World, px: &mut [V3], clean: &[V3], seen: &[Seen]) {
    let (wide, tall) = (w.view.wide, w.view.tall);
    pool::rows(px, wide, 16, |y0, strip| {
        for (i, p) in strip.iter_mut().enumerate() {
            let at = y0 * wide + i;
            let (x, y, on) = (at % wide, at / wide, seen[at].on);
            let edge = (x > 0 && seen[at - 1].on != on) || (x + 1 < wide && seen[at + 1].on != on) || (y > 0 && seen[at - wide].on != on) || (y + 1 < tall && seen[at + wide].on != on);
            let free = if edge { 0.012 } else { liveliness(w, on) };
            let d = *p - clean[at];
            *p = clean[at] + d * (free / (free + d.abs().most()));
        }
    });
}

/// How far the brush may go from the clean colour: far in the open sky, hardly at all on lacquer.
fn liveliness(w: &World, on: u32) -> f32 {
    match on {
        SKY => 0.16,
        GROUND => 0.10,
        k => {
            let s = &w.things[k as usize].part.stuff;
            match s.kind {
                _ if s.gloss > 0.6 => 0.018,
                Kind::Metal | Kind::Tiles | Kind::Eye => 0.030,
                Kind::Glow | Kind::Room => 0.025,
                Kind::Skin => 0.045,
                Kind::Stone | Kind::Bark | Kind::Snow => 0.09,
                _ => 0.065,
            }
        }
    }
}

/// Which way the brush runs at a pixel: along the grain, around a form, across the ground.
fn flow(w: &World, s: &Seen, x: f32, y: f32) -> [f32; 2] {
    let k = 5.0 / w.view.tall as f32;
    let turn = (fbm(v(x * k, y * k, 3.0), 2) - 0.5) * 5.0;
    let soft = |d: [f32; 2], a: f32| {
        let l = d[0].hypot(d[1]).max(1e-6);
        let (s, c) = a.sin_cos();
        [(d[0] * c - d[1] * s) / l, (d[0] * s + d[1] * c) / l]
    };
    match s.on {
        SKY => soft([1.0, -0.10], turn * 0.10),
        GROUND => {
            let p = w.view.from() + w.view.ray(x, y) * s.far;
            let way = crate::ground::way(w).along(s.n);
            soft(w.view.slope(p, way), turn * 0.10)
        }
        k => {
            let t = &w.things[k as usize];
            if matches!(t.part.stuff.kind, Kind::Wood | Kind::Bark | Kind::Metal | Kind::Cloth) {
                let p = w.view.from() + w.view.ray(x, y) * s.far;
                let lp = t.part.place.inward(p);
                let way = t.part.place.dir_out(skin::way(t, lp, &t.solid.spot(lp), 0.0)).along(s.n);
                let d = w.view.slope(p, way);
                if d[0].hypot(d[1]) > 1e-4 {
                    return soft(d, turn * 0.06);
                }
            }
            let (a, b) = (s.n.dot(w.view.right), -s.n.dot(w.view.up));
            if a.hypot(b) < 0.12 { soft([1.0, 0.4], turn) } else { soft([-b, a], turn * 0.12) }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn touch(w: &World, from: &[V3], seen: &[Seen], [x, y]: [f32; 2], r: f32, bound: f32, alpha: f32, d: &mut Dice) -> Option<Stroke> {
    let (wide, tall) = (w.view.wide, w.view.tall);
    let at = |x: f32, y: f32| (x >= 0.0 && y >= 0.0 && x < wide as f32 && y < tall as f32).then(|| y as usize * wide + x as usize);
    let i = at(x, y)?;
    if w.things.get(seen[i].on as usize).is_some_and(|t| matches!(t.part.stuff.kind, Kind::Fur | Kind::Hair | Kind::Feathers | Kind::Leaves | Kind::Eye)) {
        return None;
    }
    let mut c = from[i];
    let same = |x: f32, y: f32, c: V3| at(x, y).is_none_or(|j| (from[j] - c).abs().most() < bound);
    let f = flow(w, &seen[i], x, y);
    let (nx, ny) = (-f[1] * r * 0.55, f[0] * r * 0.55);
    if !same(x + nx, y + ny, c) || !same(x - nx, y - ny, c) {
        return None;
    }
    // A brush mixes what lies under it.
    for (a, b) in [(nx, ny), (-nx, -ny)] {
        c = c.mix(at(x + a, y + b).map_or(c, |j| from[j]), 0.25);
    }
    let walk = |sign: f32| {
        let (mut px, mut py, mut dir) = (x, y, f);
        for i in 0..5 {
            let (qx, qy) = (px + dir[0] * sign * r * 0.75, py + dir[1] * sign * r * 0.75);
            if !same(qx, qy, c) {
                break;
            }
            (px, py) = (qx, qy);
            // Broad strokes follow the form around, fine ones are too short to need it.
            if r > 4.0
                && i % 2 == 1
                && let Some(j) = at(px, py)
            {
                let g = flow(w, &seen[j], px, py);
                dir = if g[0] * dir[0] + g[1] * dir[1] < 0.0 { [-g[0], -g[1]] } else { g };
            }
        }
        [px, py]
    };
    let (a, b) = (walk(-1.0), walk(1.0));
    if (a[0] - b[0]).hypot(a[1] - b[1]) < r * 0.9 {
        return None;
    }
    // No two strokes are mixed alike: some warmer, some cooler, some lighter.
    // On snow, sand and sky the brush is calm, on things it is lively.
    let calm = if seen[i].on == SKY || seen[i].on == GROUND { 0.45 } else { 1.0 };
    let skin = w.things.get(seen[i].on as usize).is_some_and(|t| matches!(t.part.stuff.kind, Kind::Skin | Kind::Clay | Kind::Paint));
    let warm = d.off(0.014) * calm;
    let c = c * d.off(0.030 * calm).exp() + v(warm, 0.0, -warm);
    let mut s = Stroke::new(a, [2.0 * x - (a[0] + b[0]) * 0.5, 2.0 * y - (a[1] + b[1]) * 0.5], b, r * d.from(0.8, 1.2), c, 0.0);
    (s.tip, s.alpha, s.soft, s.dry, s.seed) = (Tip::Flat, alpha, 0.35 + 0.35 * (1.0 - calm), if skin { 0.22 } else { 0.55 * calm * calm }, d.bits() as u32);
    (s.far, s.on, s.slack) = ([-1.0, -1.0], seen[i].on, -1.0);
    Some(s)
}

/// Steam and smoke: round billows that the sun lights from one side.
pub fn smoke(w: &World, px: &mut [V3], far: &mut [f32]) {
    for s in &w.scene.smoke {
        let mut puffs: Vec<Joint> = Vec::new();
        let mut d = Dice::new(w.scene.seed, 77);
        for q in s.puffs.windows(2) {
            let long = (q[1].at - q[0].at).len();
            let n = ((long / (0.45 * (q[0].r + q[1].r) * 0.5).max(1e-4)) as usize).clamp(1, 14);
            for i in 0..n {
                let t = i as f32 / n as f32;
                let r = mix(q[0].r, q[1].r, t);
                puffs.push(Joint { at: q[0].at.mix(q[1].at, t) + d.off3(r * 0.35), r: r * d.from(0.75, 1.2) });
            }
        }
        puffs.extend(s.puffs.last());
        puffs.truncate(90);
        one_smoke(w, s, &puffs, px, far);
    }
}

fn one_smoke(w: &World, s: &Smoke, puffs: &[Joint], px: &mut [V3], far: &mut [f32]) {
    let (wide, tall) = (w.view.wide, w.view.tall);
    let (mut lo, mut hi, mut near, mut deep) = ([f32::MAX; 2], [f32::MIN; 2], f32::MAX, 0.0f32);
    let mut circles = Vec::new();
    for p in puffs {
        let Some((c, f)) = w.view.see(p.at) else { continue };
        let r = p.r * 1.25 / w.view.pixel(f);
        circles.push((c, r, f, p.r * 1.25));
        for k in 0..2 {
            lo[k] = lo[k].min(c[k] - r);
            hi[k] = hi[k].max(c[k] + r);
        }
        near = near.min(f - p.r * 1.25);
        deep = deep.max(f + p.r * 1.25);
    }
    if circles.is_empty() {
        return;
    }
    let (x0, y0) = ((lo[0].max(0.0) as usize) & !1, (lo[1].max(0.0) as usize) & !1);
    let (x1, y1) = ((hi[0].clamp(0.0, wide as f32)) as usize, (hi[1].clamp(0.0, tall as f32)) as usize);
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let density = |p: V3, near: &[usize]| {
        let mut best = (9.0f32, 1.0f32);
        for i in near {
            let q = &puffs[*i];
            let d = (p - q.at).len() / q.r;
            if d < best.0 {
                best = (d, q.r);
            }
        }
        if best.0 > 1.25 { 0.0 } else { step(0.95, 0.45, best.0 + (fbm(p / (best.1 * 0.62), 4) - 0.5) * 1.5) }
    };
    let l = w.light.sun_at;
    let (nw, nh) = ((x1 - x0).div_ceil(2), (y1 - y0).div_ceil(2));
    // Every second pixel is enough for something this soft.
    let half = pool::each(nh, |j| {
        let mut row = Vec::with_capacity(nw);
        for i in 0..nw {
            let (x, y) = ((x0 + i * 2) as f32 + 1.0, (y0 + j * 2) as f32 + 1.0);
            let hit: Vec<usize> = (0..circles.len()).filter(|k| (circles[*k].0[0] - x).hypot(circles[*k].0[1] - y) < circles[*k].1).collect();
            if hit.is_empty() {
                row.push([0.0f32; 5]);
                continue;
            }
            let a = hit.iter().map(|k| circles[*k].2 - circles[*k].3).fold(f32::MAX, f32::min).max(1e-3);
            let b = hit.iter().map(|k| circles[*k].2 + circles[*k].3).fold(0.0, f32::max);
            let r = hit.iter().map(|k| puffs[*k].r).fold(0.0, f32::max);
            let d = w.view.ray(x, y);
            let n = 20;
            let h = (b - a) / n as f32;
            let (mut c, mut through, mut first) = (V3::default(), 1.0f32, b);
            for k in 0..n {
                let t = a + (k as f32 + 0.5) * h;
                let p = w.view.from() + d * t;
                let m = density(p, &hit);
                if m <= 0.0 {
                    continue;
                }
                first = first.min(t);
                let shade = density(p + l * (r * 0.30), &hit) * 0.6 + density(p + l * (r * 0.75), &hit) * 0.4;
                let bright = w.light.sun * (0.62 * (-shade * 2.6).exp()) + w.light.sky * 0.55 + w.light.bounce * 0.12;
                let take = 1.0 - (-m * s.thick * h / r * 5.0).exp();
                c += s.ink * bright * (through * take);
                through *= 1.0 - take;
                if through < 0.02 {
                    break;
                }
            }
            let c = w.air(c / (1.0 - through).max(1e-4), first, d);
            row.push([c.x, c.y, c.z, 1.0 - through, first]);
        }
        row
    });
    for y in y0..y1 {
        for x in x0..x1 {
            let (fx, fy) = ((x - x0) as f32 * 0.5 - 0.25, (y - y0) as f32 * 0.5 - 0.25);
            let (i, j) = (fx.max(0.0) as usize, fy.max(0.0) as usize);
            let (a, b) = ((fx - i as f32).clamp(0.0, 1.0), (fy - j as f32).clamp(0.0, 1.0));
            let g = |i: usize, j: usize| half[j.min(nh - 1)][i.min(nw - 1)];
            let (p, q, r, t) = (g(i, j), g(i + 1, j), g(i, j + 1), g(i + 1, j + 1));
            let m: [f32; 5] = std::array::from_fn(|k| {
                let weigh = |q: [f32; 5]| if k < 3 { q[k] * q[3] } else { q[k] };
                mix(mix(weigh(p), weigh(q), a), mix(weigh(r), weigh(t), a), b)
            });
            let at = y * wide + x;
            let first = [p, q, r, t].iter().filter(|q| q[3] > 0.0).map(|q| q[4]).fold(f32::MAX, f32::min);
            if m[3] <= 0.003 || first > far[at] {
                continue;
            }
            let c = tone(v(m[0], m[1], m[2]) / m[3]);
            px[at] = px[at].mix(c, m[3]);
            if m[3] > 0.5 {
                far[at] = first;
            }
        }
    }
}

/// The bright line that a low sun behind the subject draws along its outline. Broad strokes
/// cover it, so it is laid on last, as painters do.
pub fn seam(w: &World, px: &mut [V3], far: &[f32], on: &[u32]) {
    let sun = w.light.sun_at;
    let behind = step(0.35, 0.95, w.view.fwd.dot(sun));
    if behind <= 0.0 || w.light.night || w.light.indoors {
        return;
    }
    let (wide, tall) = (w.view.wide as isize, w.view.tall as isize);
    let reach = (tall as f32 / 190.0).max(1.5);
    let warm = w.light.sun * (1.0 / w.light.sun.most().max(1e-3));
    let (sx, sy) = (sun.dot(w.view.right), -sun.dot(w.view.up));
    let ways: Vec<(f32, f32, f32)> = (0..12)
        .map(|i| {
            let (y, x) = (i as f32 * std::f32::consts::TAU / 12.0).sin_cos();
            // The side towards the sun gets the most, the upper side more than the lower one.
            (x, y, (0.55 + 1.1 * (x * sx + y * sy) - 0.25 * y).clamp(0.12, 1.0))
        })
        .collect();
    let at = |x: isize, y: isize| (y.clamp(0, tall - 1) * wide + x.clamp(0, wide - 1)) as usize;
    // Hairs and feathers reach over the outline of their thing; there the thing is found beside them.
    let owner = |i: usize| {
        let (x, y) = (i as isize % wide, i as isize / wide);
        let beside = ways.iter().map(|(dx, dy, _)| at(x + (dx * reach * 2.0) as isize, y + (dy * reach * 2.0) as isize));
        let same = |j: &usize| (far[*j] / far[i] - 1.0).abs() < 0.06;
        w.things.get(on[i] as usize).or_else(|| beside.filter(same).find_map(|j| w.things.get(on[j] as usize)))
    };
    let shine = |i: usize| -> f32 {
        if far[i] > 1e6 {
            return 0.0;
        }
        let Some(t) = owner(i) else { return 0.0 };
        let s = &t.part.stuff;
        if matches!(s.kind, Kind::Metal | Kind::Glow | Kind::Room | Kind::Glass) {
            return 0.0;
        }
        let (x, y) = (i as isize % wide, i as isize / wide);
        let mut most = 0.0f32;
        for (dx, dy, k) in &ways {
            for step in 1..=4 {
                let r = reach * step as f32 / 4.0;
                let j = at(x + (dx * r).round() as isize, y + (dy * r).round() as isize);
                if far[j] > far[i] * 1.25 {
                    most = most.max(k * (1.0 - (step - 1) as f32 / 4.0));
                    break;
                }
            }
        }
        if most <= 0.0 {
            return 0.0;
        }
        // Far things wear it only as far as the haze lets it through.
        let d = w.view.ray(x as f32 + 0.5, y as f32 + 0.5);
        let clear = (w.air(v(1.0, 1.0, 1.0), far[i], d) - w.air(V3::default(), far[i], d)).x;
        most * behind * clear.clamp(0.0, 1.0).powi(2)
    };
    let mut k: Vec<f32> = vec![0.0; px.len()];
    pool::rows(&mut k, wide as usize, 16, |y0, strip| {
        for (i, k) in strip.iter_mut().enumerate() {
            *k = shine(y0 * wide as usize + i);
        }
    });
    for (i, c) in px.iter_mut().enumerate() {
        // A little softness, or the line would show the steps of the pixels.
        let (x, y) = (i as isize % wide, i as isize / wide);
        let k = (k[i] * 2.0 + k[at(x - 1, y)] + k[at(x + 1, y)] + k[at(x, y - 1)] + k[at(x, y + 1)]) / 6.0;
        if k <= 0.0 {
            continue;
        }
        // Dark things take less of it than pale ones, but never nothing.
        let ink = (*c * 0.9 + v(0.35, 0.35, 0.35)).min(v(1.0, 1.0, 1.0)) * warm.each(|x| x.powf(0.6));
        *c = c.mix((*c * 0.4 + ink).min(v(1.0, 1.0, 1.0)), k * 0.85);
    }
}

/// The last look: glow around lights, a calm frame, a little more warmth in the light and coolness in the shade.
pub fn settle(w: &World, px: &mut [V3], far: &[f32], on: &[u32]) {
    let (wide, tall) = (w.view.wide, w.view.tall);
    // In the dark, in rain and in haze every light has a halo.
    let dark = w.light.night || w.light.indoors || w.scene.hour == Hour::Dusk;
    let lamps: Vec<_> = w
        .scene
        .lamps
        .iter()
        .filter(|l| !l.own || (dark && l.size > 0.0))
        .filter_map(|l| {
            let (at, f) = w.view.see(l.at)?;
            let i = (at[1].clamp(0.0, tall as f32 - 1.0) as usize) * wide + at[0].clamp(0.0, wide as f32 - 1.0) as usize;
            let hidden = far[i] < f - w.size * 0.25;
            if l.own {
                // The bright thing itself is already painted: only the air around it glows.
                // A small lamp has a strong halo; a wide bright wall has hardly one.
                let across = l.size / w.view.pixel(f) / tall as f32;
                let small = 0.022 / (0.022 + across);
                let ink = l.ink / l.ink.most().max(1e-3) * ((1.0 + 0.5 * w.light.fog.min(1.0)) * l.halo * small);
                return (!hidden).then(|| (at, ink, (l.size.min(0.05 * tall as f32 * w.view.pixel(f)) * 1.5) / w.view.pixel(f) + tall as f32 * 0.006));
            }
            Some((at, l.ink * (l.power.sqrt() * if hidden { 0.25 } else { 1.0 }), (l.size + w.size * 0.05) / w.view.pixel(f)))
        })
        .collect();

    let rain = w.scene.scatter.iter().any(|s| s.grow == Grow::Rain);
    let halo = (if dark { 0.34 } else { 0.10 }) + 0.25 * w.light.fog.min(1.0) + if rain { 0.12 } else { 0.0 };
    let hot = |i: usize| w.things.get(on[i] as usize).map_or(0.0, |t| match t.part.stuff.kind {
        Kind::Glow => halo * (0.55 + 0.45 * t.part.stuff.power).min(2.4),
        Kind::Room => halo * 0.45,
        _ => 0.0,
    });
    let glow = bloom(px, wide, tall, hot);
    let (gw, gh) = (wide.div_ceil(4), tall.div_ceil(4));
    let k = w.scene.seed as f32;
    pool::rows(px, wide, 16, |y0, strip| {
        for (i, p) in strip.iter_mut().enumerate() {
            let (x, y) = (i % wide, y0 + i / wide);
            let (fx, fy) = (x as f32 / 4.0, y as f32 / 4.0);
            let (gx, gy) = (fx as usize, fy as usize);
            let g = |x: usize, y: usize| glow[y.min(gh - 1) * gw + x.min(gw - 1)];
            let b = g(gx, gy).mix(g(gx + 1, gy), fx.fract()).mix(g(gx, gy + 1).mix(g(gx + 1, gy + 1), fx.fract()), fy.fract());
            let mut c = *p + (v(1.0, 1.0, 1.0) - *p) * b * 0.55;
            for (at, ink, r) in &lamps {
                let d = (x as f32 - at[0]).hypot(y as f32 - at[1]) / r;
                let q = *ink * (0.55 * (-d * 1.1).exp() + 0.16 * (-d * 0.28).exp());
                c = c + (v(1.0, 1.0, 1.0) - c.min(v(1.0, 1.0, 1.0))) * q.min(v(1.0, 1.0, 1.0));
            }
            let (u, t) = (x as f32 / wide as f32 - 0.5, y as f32 / tall as f32 - 0.5);
            c = c * (1.0 - 0.24 * step(0.25, 0.98, (u * u * 1.6 + t * t * 1.9).sqrt() * 1.25));
            let l = c.grey();
            c = c + (v(0.014, -0.004, 0.004) * step(0.35, 0.85, l)) + (v(-0.010, -0.002, 0.016) * step(0.45, 0.05, l));
            c = vivid(c, 1.07);
            // A gentle curve: deeper darks, the lights stay.
            // At night the dark parts are really dark, or no light would seem to shine.
            c = if w.light.night { c.each(|x| mix(x, x.max(0.0).powf(1.40) * 1.10, 0.65)) } else { c.each(|x| mix(x, x * x * (3.0 - 2.0 * x), 0.16)) };
            let tooth = noise(v(x as f32 * 0.55, y as f32 * 0.55, k)) - 0.5;
            *p = c * (1.0 + tooth * 0.035);
        }
    });
}

/// A soft blur of everything very bright, at a quarter of the size.
fn bloom(px: &[V3], wide: usize, tall: usize, hot: impl Fn(usize) -> f32) -> Vec<V3> {
    let (gw, gh) = (wide.div_ceil(4), tall.div_ceil(4));
    let mut a = vec![V3::default(); gw * gh];
    for y in 0..gh {
        for x in 0..gw {
            let i = (y * 4 + 1).min(tall - 1) * wide + (x * 4 + 1).min(wide - 1);
            let c = px[i];
            // Coloured light keeps its colour in the halo.
            a[y * gw + x] = c * (step(0.80, 1.0, c.most()) * 0.30).max(hot(i)) * mix(1.0, c.most(), 0.5);
        }
    }
    let soft = |mut a: Vec<V3>, r: usize| {
        for _ in 0..3 {
            a = blur(&a, gw, gh, r);
            a = turn(&a, gw, gh);
            a = blur(&a, gh, gw, r);
            a = turn(&a, gh, gw);
        }
        a
    };
    // A narrow bright halo inside a wide faint one, as in a real eye.
    let near = soft(a, (tall / 220).max(1));
    let wider = soft(near.clone(), (tall / 45).max(2));
    near.iter().zip(&wider).map(|(a, b)| *a * 0.55 + *b * 0.75).collect()
}

fn turn(a: &[V3], w: usize, h: usize) -> Vec<V3> {
    (0..w * h).map(|i| a[(i % h) * w + i / h]).collect()
}

fn blur(a: &[V3], w: usize, h: usize, r: usize) -> Vec<V3> {
    let mut out = vec![V3::default(); a.len()];
    let k = 1.0 / (2 * r + 1) as f32;
    for y in 0..h {
        let row = &a[y * w..(y + 1) * w];
        let at = |i: isize| row[i.clamp(0, w as isize - 1) as usize];
        let mut s = (-(r as isize)..=r as isize).fold(V3::default(), |s, i| s + at(i));
        for x in 0..w {
            out[y * w + x] = s * k;
            s = s + at((x + r + 1) as isize) - at(x as isize - r as isize);
        }
    }
    out
}
