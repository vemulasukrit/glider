//! The room behind a window. It is never built: a ray that goes through the pane meets
//! imagined walls, shelves and lamps, so a street of lit windows costs one line each.

use crate::math::{V3, cells, fbm, mix, noise, step, v, vivid};
use crate::scene::{Inside, Room};
use crate::skin::deeper;
use crate::world::{Thing, shown};

/// What the eye sees at the point `p` of the pane, looking along `d`, both in the frame of the
/// part. The pane lies in the plane of x and y around the middle of the part.
pub fn see(t: &Thing, r: &Room, p: V3, d: V3) -> V3 {
    let at = t.part.place.at;
    // Every window has its own number, which decides who lives behind it.
    let id = noise(v(at.x * 3.7 + 0.5, at.y * 5.1 + 0.5, at.z * 4.3 + 0.5) + p_cell(p, r));
    let ink = t.part.stuff.ink;
    let (w, h) = (r.wide * 0.5, r.high * 0.5);
    let nobody = r.inside == Inside::Home && id < 0.36;
    if r.inside == Inside::Dark || nobody {
        // Only the curtains and a grey ceiling can be guessed.
        let veil = 0.5 + 0.5 * (p.x / w * 9.0 + id * 9.0).sin();
        return v(0.010, 0.012, 0.018) + ink * (0.010 * veil);
    }
    let (wall, floor, deep) = match r.inside {
        Inside::Shop => (w * 1.02, h * 1.0, r.high * 0.95),
        _ => (w + r.high * 0.9, h * 1.25, r.high * 1.9),
    };
    let d = if d.z > -0.05 { v(d.x, d.y, -0.05) } else { d };
    // Where the ray leaves the box of the room.
    let tx = if d.x.abs() < 1e-5 { 1e9 } else { (wall * d.x.signum() - p.x) / d.x };
    let ty = if d.y.abs() < 1e-5 { 1e9 } else { (floor * d.y.signum() - p.y) / d.y };
    let tz = -deep / d.z;
    let t = tx.min(ty).min(tz).max(0.0);
    let q = v(p.x + d.x * t, p.y + d.y * t, d.z * t);
    let lamp = v((id - 0.5) * w * 0.8, h * 0.72, -deep * 0.45);
    let n = if tz <= tx && tz <= ty { v(0.0, 0.0, 1.0) } else if tx < ty { v(-d.x.signum(), 0.0, 0.0) } else { v(0.0, -d.y.signum(), 0.0) };
    let mut c = v(0.62, 0.52, 0.42).mix(ink, 0.45);
    if n.y > 0.5 {
        c = v(0.20, 0.13, 0.08);
    } else if n.z > 0.5 || n.x.abs() > 0.5 {
        c = match r.inside {
            Inside::Shop => shelves(if n.z > 0.5 { q.x } else { q.z }, q.y, r.high, id, c),
            _ => parlour(q.x, q.y, r.high, id, c),
        };
    }
    let way = lamp - q;
    let far = way.len();
    let lit = 0.16 + 1.25 * (n.dot(way / far.max(1e-5)).max(0.0) * 0.75 + 0.25) / (0.35 + (far / (r.high * 0.62)).powi(2));
    let mut c = c * lit;
    // The lamp itself hangs in front of the back wall.
    let near = near_ray(p, d, lamp, t) / (r.high * 0.055);
    c = c.mix(v(3.2, 2.9, 2.4), step(1.25, 0.8, near)) + v(1.0, 0.8, 0.5) * (0.35 * (-near * 0.35).exp());
    if r.inside == Inside::Shop {
        c = goods_in_front(p, d, r, id, lamp, c);
    } else {
        let side = (p.x + d.x * 0.06 * r.high).abs() / w;
        let fold = 0.62 + 0.38 * (side * 40.0).sin();
        c = c.mix(v(0.55, 0.36, 0.24).mix(ink, 0.5) * (fold * 0.62), step(0.66, 0.72, side + 0.05 * (p.y / h)));
    }
    // The light has the colour that was asked for.
    let k = shown(ink.mix(v(1.0, 0.92, 0.80) * ink.most(), 0.22));
    let c = c * k * (1.35 / k.grey().max(0.08)) * mix(k.grey().clamp(0.05, 1.0), 0.6, 0.55);
    // Not all rooms are equally bright.
    vivid(c, 1.05) * (0.8 + 0.45 * id)
}

/// Several panes may share one part: each gets its own number by its place in the part.
fn p_cell(p: V3, r: &Room) -> V3 {
    v((p.x / r.wide + 0.5).floor() * 3.3, (p.y / r.high + 0.5).floor() * 7.9, 0.0)
}

fn near_ray(p: V3, d: V3, at: V3, to: f32) -> f32 {
    let k = (at - p).dot(d).clamp(0.0, to);
    (p + d * k - at).len()
}

/// Boards with bottles, books and boxes of all sizes.
fn shelves(x: f32, y: f32, high: f32, id: f32, wall: V3) -> V3 {
    let row = high / 5.0;
    let (j, fy) = ((y / row).floor(), (y / row).rem_euclid(1.0));
    if !(0.07..=0.93).contains(&fy) {
        return v(0.16, 0.09, 0.05);
    }
    let wide = row * 0.34;
    let (a, b, kind) = cells(v(x / wide, j * 3.0 + 0.5, id * 40.0));
    let tall = 0.35 + 0.5 * kind;
    if fy < tall && b - a > 0.10 {
        let hue = noise(v(kind * 91.0, j * 7.0, 2.0));
        let ink = v(0.55, 0.16, 0.10).mix(v(0.12, 0.30, 0.34), step(0.35, 0.6, hue)).mix(v(0.75, 0.62, 0.34), step(0.62, 0.8, hue));
        return ink * (0.55 + 0.7 * kind) * (1.0 - 0.5 * a);
    }
    wall * 0.55
}

/// A picture on the wall and the top of a cupboard.
fn parlour(x: f32, y: f32, high: f32, id: f32, wall: V3) -> V3 {
    let (x, y) = (x / high + (id - 0.5) * 0.9, y / high);
    if x.abs() < 0.17 && (y - 0.12).abs() < 0.12 {
        return if x.abs() < 0.145 && (y - 0.12).abs() < 0.095 { v(0.16, 0.24, 0.24) * (0.6 + noise(v(x * 30.0, y * 30.0, id))) } else { v(0.22, 0.12, 0.05) };
    }
    if y < -0.24 && (x - 0.55).abs() < 0.32 {
        return v(0.15, 0.08, 0.05);
    }
    wall
}

/// Things on the sill of a shop window: dark against the light, with a lit rim.
fn goods_in_front(p: V3, d: V3, r: &Room, id: f32, lamp: V3, c: V3) -> V3 {
    let mut c = c;
    for (layer, deep) in [(0, 0.42), (1, 0.16)] {
        let t = -deep * r.high / d.z;
        let q = p + d * t;
        let step_x = r.high * (0.30 - 0.06 * layer as f32);
        let i = (q.x / step_x).floor();
        let (kind, big) = (noise(v(i * 5.3 + 0.5, layer as f32 * 9.0, id * 30.0)), noise(v(i * 7.7 + 0.5, 4.0, id * 30.0)));
        if kind < 0.28 {
            continue;
        }
        let x = ((q.x / step_x).rem_euclid(1.0) - 0.5) * 2.0;
        let y = (q.y + r.high * 0.5) / (r.high * (0.24 + 0.30 * big));
        // A vase, a box, a hat stand: a few outlines are enough at this size.
        let half = if kind < 0.5 { 0.55 } else if kind < 0.68 { 0.34 + 0.22 * (y * 5.0).sin() } else { (0.62 * (1.0 - (y - 0.45).abs() * 1.3)).max(0.12) };
        if y < 1.0 && y > 0.0 && x.abs() < half {
            let ink = v(0.45, 0.20, 0.12).mix(v(0.20, 0.28, 0.32), step(0.4, 0.6, big)).mix(v(0.7, 0.6, 0.45), step(0.6, 0.75, fbm(v(i, 1.0, id * 9.0), 2)));
            let lit = 0.22 + 0.75 * step(0.2, 1.0, x / half * (lamp.x - q.x).signum()) * step(0.1, 1.0, y);
            c = deeper(ink) * lit;
        }
    }
    c
}
