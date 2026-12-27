//! The sign itself: a cursor with soft corners, as wide as the signs beside it.

use crate::Look;

/// Of a field of 24 by 24. The round corners come on top.
const CURSOR: [(f32, f32); 4] = [(6.4, 6.4), (17.9, 10.7), (12.7, 12.7), (10.7, 17.9)];
const ROUND: f32 = 1.35;
/// The part of the button that the field takes, as with the signs beside it.
const FIELD: f32 = 0.74;
/// Where the dot of a waiting Glider is, and half its width.
const DOT: (f32, f32, f32) = (19.4, 18.8, 2.1);
const CLAY: [f32; 3] = [224.0, 116.0, 79.0];

/// Blue, green, red, alpha for a window, each already multiplied with alpha.
pub fn button(w: usize, h: usize, look: Look, is_dark: bool, hover: f32, breath: f32) -> Vec<u8> {
    let ink = match look {
        Look::Listening | Look::Working => CLAY,
        _ if is_dark => [250.0, 249.0, 245.0],
        _ => [31.0, 30.0, 29.0],
    };
    let strong = if matches!(look, Look::Starting | Look::Working) { 1.0 - 0.6 * breath } else { 1.0 };
    let back = if is_dark { 255.0 } else { 0.0 };
    let side = w.min(h) as f32;
    let scale = side * FIELD / 24.0;
    let mut out = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            let (dx, dy) = (x as f32 + 0.5 - w as f32 / 2.0, y as f32 + 0.5 - h as f32 / 2.0);
            // The middle of a cursor's weight is up and left of the middle of its box.
            let at = (dx / scale + 11.6, dy / scale + 11.6);
            let mut sign = (0.5 - (outside(at) - ROUND) * scale).clamp(0.0, 1.0) * strong;
            let mut ink = ink;
            let dot = (0.5 - ((at.0 - DOT.0).hypot(at.1 - DOT.1) - DOT.2) * scale).clamp(0.0, 1.0);
            if look == Look::Waiting && dot > 0.0 {
                (sign, ink) = (dot.max(sign), CLAY);
            }
            let field = (0.5 - corner(dx, dy, w as f32 / 2.0, h as f32 / 2.0, side * 0.24)).clamp(0.0, 1.0);
            // Never quite empty: Windows gives presses on empty places to the window below.
            let behind = (field * hover * 0.1).max(1.0 / 255.0);
            let alpha = sign + behind * (1.0 - sign);
            for c in [2, 1, 0] {
                out.push((ink[c] * sign + back * behind * (1.0 - sign)).round() as u8);
            }
            out.push((alpha * 255.0).round() as u8);
        }
    }
    out
}

/// How far a place is from the cursor. Below 0 inside.
fn outside(p: (f32, f32)) -> f32 {
    let (mut near, mut is_in) = (f32::MAX, false);
    for i in 0..CURSOR.len() {
        let (a, b) = (CURSOR[i], CURSOR[(i + 1) % CURSOR.len()]);
        let (ex, ey, px, py) = (b.0 - a.0, b.1 - a.1, p.0 - a.0, p.1 - a.1);
        let t = ((px * ex + py * ey) / (ex * ex + ey * ey)).clamp(0.0, 1.0);
        near = near.min((px - ex * t).hypot(py - ey * t));
        if (a.1 > p.1) != (b.1 > p.1) && p.0 < (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) + a.0 {
            is_in = !is_in;
        }
    }
    if is_in { -near } else { near }
}

/// The same for a box with round corners.
fn corner(x: f32, y: f32, w: f32, h: f32, r: f32) -> f32 {
    let (qx, qy) = (x.abs() - w + r, y.abs() - h + r);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_can_be_pressed_everywhere_and_is_white_in_the_middle() {
        let (w, h) = (36, 35);
        let px = button(w, h, Look::Off, true, 0.0, 0.0);
        assert!(px.chunks(4).all(|p| p[3] > 0));
        let middle = &px[((h / 2 - 1) * w + w / 2 - 1) * 4..][..4];
        assert!(middle.iter().all(|c| *c > 235), "{middle:?}");
        assert!(px[3] < 5, "the corner is clear");
        let waits = button(w, h, Look::Waiting, true, 0.0, 0.0);
        let is_clay = |p: &[u8]| p[3] > 200 && p[2] > p[0].saturating_mul(2);
        assert!(waits.chunks(4).any(is_clay) && !px.chunks(4).any(is_clay));
    }
}
