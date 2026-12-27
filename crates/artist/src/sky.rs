//! What lies behind everything: sky, sun or moon, clouds, far hills, or the cloth of a studio.

use crate::math::{V3, fbm, linear, mix, noise, step, v};
use crate::scene::{Clouds, Ridge};
use crate::world::{World, shown};

pub fn colour(w: &World, d: V3) -> V3 {
    if w.light.indoors {
        return cloth(w, d);
    }
    let lens = w.view.lens;
    let high = d.y.clamp(-1.0, 1.0).asin();
    // The whole range of the sky is used, also when only a strip of it is in the picture.
    let top = (w.view.up.dot(v(0.0, 1.0, 0.0)).acos().copysign(w.view.fwd.y) + lens * 0.5 + 0.03).max(lens * 0.30);
    let mut c = w.dome(high / top) + w.halo(d);
    // Down at the horizon sky and land melt into the same air.
    c = c.mix(w.haze(d), (-high.max(0.0) / (lens * 0.060)).exp() * (w.light.fog * 6.0).min(1.0));
    c = disc(w, d, c);
    let side = d.dot(w.view.right).atan2(d.dot(w.view.fwd)) / lens;
    let el = high / lens;
    for k in &w.scene.clouds {
        c = clouds(w, k, side, el, d, c);
    }
    for r in &w.scene.ridges {
        c = ridge(w, r, side, el, d, c);
    }
    c
}

/// A painted cloth: brighter behind the lit side, with loose broad strokes in it.
fn cloth(w: &World, d: V3) -> V3 {
    let (a, b) = w.scene.backdrop.unwrap_or((linear(v(0.33, 0.29, 0.25)), linear(v(0.12, 0.105, 0.10))));
    let (x, y) = (d.dot(w.view.right) / w.view.lens, d.dot(w.view.up) / w.view.lens);
    let from = -w.light.sun_at.dot(w.view.right) * 0.35;
    let r = ((x - from).powi(2) + (y - 0.02).powi(2) * 1.3).sqrt();
    let blot = fbm(v(x * 3.0 + y * 1.4, y * 3.4, 2.0), 4) - 0.5;
    shown(a).mix(shown(b), step(0.05, 0.85, r + blot * 0.7)) * (1.0 + 0.35 * blot)
}

fn disc(w: &World, d: V3, c: V3) -> V3 {
    let a = d.dot(w.light.sun_at).clamp(-1.0, 1.0).acos();
    let r = w.view.lens * if w.light.night { 0.035 } else { 0.022 };
    if a > r * 1.2 {
        return c;
    }
    let k = step(r * 1.06, r * 0.94, a);
    let s = w.light.sun_at.side();
    let u = w.light.sun_at.cross(s);
    let spots = if w.light.night { 0.55 + 0.75 * fbm(v(d.dot(s) / r * 1.4, d.dot(u) / r * 1.4, 7.0), 3) } else { 1.0 };
    c.mix(w.light.sun * (if w.light.night { 1.6 } else { 2.2 }) * spots + v(0.3, 0.3, 0.3), k)
}

fn billow(p: V3) -> f32 {
    let (mut s, mut a, mut t, mut q) = (0.0, 0.5, 0.0, p);
    for i in 0..5 {
        let n = noise(q);
        // Round heads above, soft wool below.
        s += a * if i < 2 { n } else { 1.0 - (2.0 * n - 1.0).abs() };
        t += a;
        a *= 0.52;
        q = q * 2.1 + v(7.0, 3.0, 1.0);
    }
    s / t
}

fn clouds(w: &World, k: &Clouds, side: f32, el: f32, d: V3, under: V3) -> V3 {
    if el < -0.02 {
        return under;
    }
    // Clouds further away lie flatter and closer together.
    let q = v(side * 3.6 / k.size, el * 10.5 / k.size / (1.0 + el * 1.6), w.scene.seed as f32 * 0.71 % 50.0);
    let warp = v(fbm(q * 1.9, 4), fbm(q * 1.9 + v(5.0, 2.0, 0.0), 3), 0.0) * 0.75;
    let at = |q: V3| billow(q + warp) + 0.10 * (fbm(q * 0.45 + v(0.0, 0.0, 9.0), 2) - 0.5);
    let f = at(q);
    let edge = 0.74 - 0.42 * k.cover;
    let m = step(edge - 0.05, edge + 0.15, f) * step(-0.02, 0.05, el);
    if m <= 0.0 {
        return under;
    }
    let sun = v(w.light.sun_at.dot(w.view.right), w.light.sun_at.y.max(0.25), 0.0).unit();
    let thick = (at(q + sun * 0.16) - edge).max(0.0) * 0.65 + (at(q + sun * 0.40) - edge).max(0.0) * 0.35;
    let lit = (-thick * 11.0).exp();
    let ink = k.ink.unwrap_or(v(0.95, 0.95, 0.96));
    let bright = ink * (w.light.sun * 0.42 + w.light.sky * 0.55);
    let dark = ink * (w.light.sky * 0.62 + w.light.dome[2] * 0.22);
    // The thin edge near the sun glows.
    let glow = w.halo(d) * (1.0 - step(edge, edge + 0.22, f)) * 1.2;
    under.mix(dark.mix(bright, lit) + glow, m * 0.96)
}

fn crest(u: f32, rough: f32, seed: f32) -> f32 {
    let (mut s, mut a, mut f, mut t) = (0.0, 1.0, 1.3, 0.0);
    for i in 0..6 {
        let n = noise(v(u * f, seed + i as f32 * 3.1, 0.5));
        let sharp = 1.0 - (2.0 * n - 1.0).abs();
        s += a * mix(n, sharp, rough.min(1.0));
        t += a;
        a *= 0.28 + 0.22 * rough;
        f *= 2.1;
    }
    // Stretched, or all hills would be nearly the same height.
    ((s / t - 0.5) * 2.1 + 0.5).clamp(0.0, 1.2)
}

fn ridge(w: &World, r: &Ridge, side: f32, el: f32, d: V3, under: V3) -> V3 {
    let seed = w.scene.seed as f32 * 1.7 % 61.0 + r.far * 23.0;
    let top = r.high * (0.30 + 0.85 * crest(side, r.rough, seed));
    let edge = 1.5 / w.view.tall as f32;
    if el > top + edge || el < -0.6 {
        return under;
    }
    let deep = top - el;
    // Slopes run down from the crest and lean away from it.
    let face = |u: f32| fbm(v(u * 26.0 + deep / r.high.max(0.02) * 2.6 * (crest(side * 2.0, 1.0, seed + 5.0) - 0.35), deep / r.high.max(0.02) * 1.3, seed), 4);
    let sx = w.light.sun_at.dot(w.view.right);
    let tilt = (face(side + 0.012) - face(side - 0.012)) * 14.0 * r.rough.max(0.25) * -sx.signum();
    let lit = (0.45 + tilt + 0.25 * (1.0 - deep / top.max(0.01))).clamp(0.05, 1.0);
    let line = top * 0.45 + r.high * 0.5 * (1.0 - r.snow) + (face(side) - 0.5) * r.high * 0.9;
    let snow = if r.snow > 0.0 { step(line - 0.01, line + 0.01, el) } else { 0.0 };
    let ink = r.ink.mix(v(0.88, 0.90, 0.94), snow) * (0.8 + 0.4 * noise(v(side * 60.0, el * 60.0, seed)));
    let c = ink * (w.light.sun * (lit * 0.75) + w.light.sky * 0.75);
    let haze = (0.12 + 0.50 * r.far + 0.34 * step(0.75, 0.0, el / top.max(1e-3)) + 0.25 * w.light.fog).min(0.94);
    let c = c.mix(w.haze(d), haze);
    under.mix(c, step(top + edge, top - edge, el))
}
