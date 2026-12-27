//! Finds circles and arcs in rows of points on paper. In a triangle file a circle is
//! really a polygon, so this also says how far its flat sides are from the true circle.

use std::f64::consts::{PI, TAU};

use super::math::{P2, solve, to_segment};

/// Neighbouring sides that turn more than this make a corner, not a curve.
pub const SHARPEST: f64 = 75.0 * PI / 180.0;

/// A circle, or a part of one, found in a row of points.
#[derive(Clone, Copy, Debug)]
pub struct Ring {
    pub centre: P2,
    /// The best circle through the corners.
    pub r: f64,
    /// How far the nearest and the farthest corner are from the centre.
    pub nearest: f64,
    pub farthest: f64,
    /// How far the nearest point of a flat side is from the centre. A round bar of this
    /// radius just fits through a hole made of these sides.
    pub flats: f64,
    pub sides: usize,
    /// The angle it covers, in radians. More than zero if it turns to the left.
    pub sweep: f64,
}

/// The circle with the least squared distance to all points.
pub fn fit(points: &[P2]) -> Option<(P2, f64)> {
    let n = points.len() as f64;
    let middle = (points.iter().fold(P2::ZERO.to_vec2(), |s, p| s + p.to_vec2()) / n).to_point();
    let scale = points.iter().map(|p| (*p - middle).hypot()).fold(0.0, f64::max);
    if scale <= 0.0 {
        return None;
    }
    // First x² + y² = ax + by + c, which can be solved at once. It is shifted and scaled
    // so that small circles far from zero stay exact.
    let mut normal = ([[0.0; 3]; 3], [0.0; 3]);
    let add = |to: &mut ([[f64; 3]; 3], [f64; 3]), row: [f64; 3], value: f64| {
        for i in 0..3 {
            for j in 0..3 {
                to.0[i][j] += row[i] * row[j];
            }
            to.1[i] += row[i] * value;
        }
    };
    for p in points {
        let q = (*p - middle) / scale;
        add(&mut normal, [q.x, q.y, 1.0], q.hypot2());
    }
    let [a, b, c] = solve(normal.0, normal.1)?;
    let (mut x, mut y) = (a / 2.0, b / 2.0);
    let mut r = (c + x * x + y * y).sqrt();
    // That gives more weight to points farther out. A few steps make the distances equal.
    for _ in 0..4 {
        let mut normal = ([[0.0; 3]; 3], [0.0; 3]);
        for p in points {
            let q = (*p - middle) / scale;
            let (dx, dy) = (q.x - x, q.y - y);
            let d = dx.hypot(dy).max(1e-12);
            add(&mut normal, [dx / d, dy / d, 1.0], d - r);
        }
        let Some(step) = solve(normal.0, normal.1) else { break };
        (x, y, r) = (x + step[0], y + step[1], r + step[2]);
    }
    (r.is_finite() && r > 0.0).then(|| (middle + kurbo::Vec2::new(x, y) * scale, r * scale))
}

/// The angle from side `a` to side `b`, more than zero to the left.
fn turn(a: kurbo::Vec2, b: kurbo::Vec2) -> f64 {
    a.cross(b).atan2(a.dot(b))
}

fn ring(points: &[P2], closed: bool, sweep: f64) -> Option<Ring> {
    let (centre, r) = fit(points)?;
    let far = points.iter().map(|p| (*p - centre).hypot());
    let (nearest, farthest) = far.fold((f64::MAX, 0.0f64), |(low, high), d| (low.min(d), high.max(d)));
    let last = closed.then(|| (points[points.len() - 1], points[0]));
    let sides = points.windows(2).map(|w| (w[0], w[1])).chain(last);
    let flats = sides.map(|(a, b)| to_segment(centre, a, b)).fold(f64::MAX, f64::min);
    Some(Ring { centre, r, nearest, farthest, flats, sides: points.len() - usize::from(!closed), sweep })
}

/// A closed row of points as one full circle. It does not have to be perfect, so that a
/// bad one can still be measured, but it must clearly be meant as one.
pub fn full(points: &[P2]) -> Option<Ring> {
    let n = points.len();
    if n < 5 {
        return None;
    }
    let side = |i: usize| points[(i + 1) % n] - points[i % n];
    let turns: Vec<f64> = (0..n).map(|i| turn(side(i), side(i + 1))).collect();
    let sweep: f64 = turns.iter().sum();
    let straight = 0.5f64.to_radians();
    let is_curve = turns.iter().all(|t| t * sweep.signum() > -straight && t.abs() <= SHARPEST);
    let mut long: Vec<f64> = (0..n).map(|i| side(i).hypot()).collect();
    long.sort_by(f64::total_cmp);
    // The eight corners of a bevelled square also lie on one circle, but its sides are
    // very different.
    if !is_curve || (sweep.abs() - TAU).abs() > 1e-6 || long[n - 1] > 3.0 * long[n / 4] {
        return None;
    }
    let ring = ring(points, true, sweep)?;
    // In a square with rounded corners the turns are all in the corners.
    let is_even = turns.iter().enumerate().all(|(i, t)| {
        let expected = (covers(side(i).hypot(), ring.r) + covers(side(i + 1).hypot(), ring.r)) / 2.0;
        (t.abs() - expected).abs() <= 0.5 * expected + straight
    });
    (is_even && ring.farthest - ring.nearest < 0.16 * ring.r).then_some(ring)
}

/// The angle a side of this length covers on a circle.
fn covers(side: f64, r: f64) -> f64 {
    2.0 * (side / (2.0 * r)).min(1.0).asin()
}

/// All arcs in a row of points, for example the rounded corners of an outline.
pub fn arcs(points: &[P2], closed: bool, grain: f64) -> Vec<Ring> {
    let mut row = points.to_vec();
    if closed && points.len() > 2 {
        // Starts behind the longest side, so that no arc is cut in two by the start.
        let n = points.len();
        let long = |i: usize| (points[(i + 1) % n] - points[i]).hypot();
        let longest = (0..n).max_by(|&a, &b| long(a).total_cmp(&long(b))).unwrap_or(0);
        row.rotate_left((longest + 1) % n);
        row.push(row[0]);
    }
    let mut found = Vec::new();
    let mut start = 0;
    while start + 4 <= row.len() {
        match longest_arc(&row[start..], grain) {
            // Less than this is a slight bend, and its radius is mostly guesswork.
            Some((count, ring)) if ring.sweep.abs() > 0.15 => {
                found.push(ring);
                start += count - 1;
            }
            _ => start += 1,
        }
    }
    found
}

/// The longest arc that begins at the first point, and its number of points.
fn longest_arc(row: &[P2], grain: f64) -> Option<(usize, Ring)> {
    let mut good = (4, one_arc(&row[..4], grain)?);
    let mut too_many = row.len() + 1;
    // First in growing steps, then back in halves: long rows would take too long otherwise.
    while good.0 + 1 < too_many {
        let next = if too_many > row.len() { (good.0 + 1 + good.0 / 4).min(row.len()) } else { good.0.midpoint(too_many) };
        match one_arc(&row[..next], grain) {
            Some(ring) => good = (next, ring),
            None => too_many = next,
        }
    }
    Some(good)
}

/// These points as one arc, if that is what they are.
fn one_arc(points: &[P2], grain: f64) -> Option<Ring> {
    let sides: Vec<kurbo::Vec2> = points.windows(2).map(|w| w[1] - w[0]).collect();
    let turns: Vec<f64> = sides.windows(2).map(|w| turn(w[0], w[1])).collect();
    let mut long: Vec<f64> = sides.iter().map(|s| s.hypot()).collect();
    long.sort_by(f64::total_cmp);
    if long[0] <= 0.0 || long[long.len() - 1] > 3.0 * long[long.len() / 4] {
        return None;
    }
    let total: f64 = turns.iter().sum();
    let same_way = turns.iter().all(|t| t * total.signum() > 0.0 && t.abs() <= SHARPEST);
    if !same_way {
        return None;
    }
    let (_, r) = fit(points)?;
    // On a circle the turn at a corner follows from the two sides next to it. This is
    // what tells the start of an arc from the straight line before it.
    let fits = turns.iter().zip(sides.windows(2)).all(|(t, w)| {
        let expected = (covers(w[0].hypot(), r) + covers(w[1].hypot(), r)) / 2.0;
        (t.abs() - expected).abs() <= 0.15 * expected + 16.0 * grain / long[0]
    });
    let sweep = sides.iter().map(|s| covers(s.hypot(), r)).sum::<f64>().min(TAU) * total.signum();
    let ring = ring(points, false, sweep)?;
    let off = (ring.farthest - r).max(r - ring.nearest);
    (fits && off <= (16.0 * grain).max(1e-3 * r)).then_some(ring)
}

/// How many sides a circle of this diameter needs, so that they stay within `tolerance`
/// of it (both across the full width).
pub fn sides_needed(diameter: f64, tolerance: f64) -> u32 {
    let ratio = (1.0 - tolerance / diameter).clamp(-1.0, 1.0);
    (PI / ratio.acos().max(1e-6)).ceil() as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn circle(x: f64, y: f64, r: f64, n: usize) -> Vec<P2> {
        (0..n).map(|i| TAU * i as f64 / n as f64).map(|a| P2::new(x + r * a.cos(), y + r * a.sin())).collect()
    }

    /// A box with rounded corners, `n` sides per corner.
    fn rounded(w: f64, h: f64, r: f64, n: usize) -> Vec<P2> {
        let corners = [(w - r, h - r), (r, h - r), (r, r), (w - r, r)];
        let mut out = Vec::new();
        for (q, (x, y)) in corners.into_iter().enumerate() {
            for i in 0..=n {
                let a = PI / 2.0 * (q as f64 + i as f64 / n as f64);
                out.push(P2::new(x + r * a.cos(), y + r * a.sin()));
            }
        }
        out
    }

    #[test]
    fn a_circle_far_from_zero_is_exact() {
        let ring = full(&circle(1500.0, -800.0, 1.7, 64)).unwrap();
        assert!((ring.centre - P2::new(1500.0, -800.0)).hypot() < 1e-10 && (ring.r - 1.7).abs() < 1e-10);
        assert!((ring.flats - 1.7 * (PI / 64.0).cos()).abs() < 1e-10);
        assert_eq!(ring.sides, 64);
    }

    #[test]
    fn a_bad_circle_is_measured_but_other_shapes_are_not_circles() {
        let oval: Vec<P2> = circle(0.0, 0.0, 1.0, 48).iter().map(|p| P2::new(p.x * 5.0, p.y * 5.1)).collect();
        let ring = full(&oval).unwrap();
        assert!((ring.farthest - ring.nearest - 0.1).abs() < 1e-9);
        assert!(full(&circle(0.0, 0.0, 1.0, 4)).is_none());
        assert!(full(&rounded(60.0, 60.0, 5.0, 8)).is_none());
        assert!(full(&rounded(5.0, 5.0, 2.0, 8)).is_none());
        // A square with cut corners: all eight corners are on one circle.
        let bevelled = [(5., 0.), (55., 0.), (60., 5.), (60., 55.), (55., 60.), (5., 60.), (0., 55.), (0., 5.)].map(|(x, y)| P2::new(x, y));
        assert!(full(&bevelled).is_none());
    }

    #[test]
    fn rounded_corners_are_found_wherever_the_row_starts() {
        for shift in [0, 3, 9, 20] {
            let mut row = rounded(60.0, 40.0, 5.0, 8);
            row.rotate_left(shift);
            let found = arcs(&row, true, 1e-6);
            assert_eq!(found.len(), 4, "{shift}");
            for ring in found {
                assert!((ring.r - 5.0).abs() < 1e-9 && (ring.sweep - PI / 2.0).abs() < 1e-9 && ring.sides == 8);
            }
        }
    }

    #[test]
    fn fine_arcs_with_rounded_numbers_survive() {
        // 90 degrees in 256 steps, written with a grain of 4 nanometres.
        let round = |n: f64| (n / 4e-6).round() * 4e-6;
        let row: Vec<P2> = rounded(60.0, 60.0, 5.0, 256).iter().map(|p| P2::new(round(p.x), round(p.y))).collect();
        let found = arcs(&row, true, 4e-6);
        assert_eq!(found.len(), 4);
        assert!(found.iter().all(|a| (a.r - 5.0).abs() < 1e-5));
    }

    #[test]
    fn the_number_of_sides_is_enough_and_not_too_much() {
        let n = sides_needed(22.5, 0.05);
        let lost = |n: u32| 22.5 * (1.0 - (PI / f64::from(n)).cos());
        assert!(lost(n) <= 0.05 && lost(n - 1) > 0.05, "{n}");
    }
}
