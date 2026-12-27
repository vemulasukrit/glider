//! A drawing on paper, whatever kind of file it came from: lines, arcs and free curves
//! in millimetres. Joins them into outlines and measures those.

use std::collections::HashMap;
use std::f64::consts::TAU;

use kurbo::{Affine, ParamCurve, ParamCurveArclen, ParamCurveArea, ParamCurveExtrema, PathSeg};

use super::holes::{Bend, Round};
use super::math::{Groups, P2, V3, v3};
use super::mesh::Places;
use super::round::{self, Ring};

/// Ends that are nearer than this belong together, in millimetres.
const JOINED: f64 = 1e-3;

#[derive(Clone, Debug)]
pub enum Curve {
    Line(P2, P2),
    /// Angles in radians. A full circle has a sweep of a whole turn.
    Arc { centre: P2, r: f64, start: f64, sweep: f64 },
    Smooth(PathSeg),
    /// Many points on a curve that has no simple formula.
    Dense(Vec<P2>),
}

/// What only drawings have.
#[derive(Clone, Debug, Default)]
pub struct Lines {
    /// Of everything drawn, added up.
    pub length: f64,
    pub closed: usize,
    /// Ends that nothing is joined to.
    pub open_ends: usize,
    /// Inside the outlines, without the holes in them.
    pub area: f64,
    /// Drawn twice at the same place.
    pub doubled: usize,
}

pub struct Outlines {
    pub min: V3,
    pub max: V3,
    pub lines: Lines,
    pub rounds: Vec<Round>,
    pub bends: Vec<Bend>,
}

impl Curve {
    pub fn circle(centre: P2, r: f64) -> Curve {
        Curve::Arc { centre, r, start: 0.0, sweep: TAU }
    }

    /// Through three points, in this order.
    pub fn through(a: P2, b: P2, c: P2) -> Curve {
        let (ab, ac) = (b - a, c - a);
        let turn = 2.0 * ab.cross(ac);
        if turn.abs() <= 1e-9 * ac.hypot2().max(1e-12) {
            return Curve::Line(a, c);
        }
        let centre = a + kurbo::Vec2::new(ac.y * ab.hypot2() - ab.y * ac.hypot2(), ab.x * ac.hypot2() - ac.x * ab.hypot2()) / turn;
        let (start, end) = ((a - centre).atan2(), (c - centre).atan2());
        let left = (end - start).rem_euclid(TAU);
        Curve::Arc { centre, r: (a - centre).hypot(), start, sweep: if turn > 0.0 { left } else { left - TAU } }
    }

    fn is_round(&self) -> bool {
        matches!(self, Curve::Arc { sweep, .. } if sweep.abs() >= TAU - 1e-9)
    }

    fn at(&self, t: f64) -> P2 {
        match self {
            Curve::Line(a, b) => a.lerp(*b, t),
            Curve::Arc { centre, r, start, sweep } => *centre + kurbo::Vec2::from_angle(start + sweep * t) * *r,
            Curve::Smooth(s) => s.eval(t),
            Curve::Dense(points) => points[((points.len() - 1) as f64 * t).round() as usize],
        }
    }

    /// The curve as a row of points, without the last one.
    fn walk(&self) -> Vec<P2> {
        let steps = match self {
            Curve::Line(..) => 1,
            Curve::Arc { sweep, .. } => ((sweep.abs() / TAU * 64.0).ceil() as usize).max(8),
            Curve::Smooth(_) => 16,
            Curve::Dense(points) => points.len() - 1,
        };
        (0..steps).map(|i| self.at(i as f64 / steps as f64)).collect()
    }

    fn length(&self) -> f64 {
        match self {
            Curve::Line(a, b) => (*b - *a).hypot(),
            Curve::Arc { r, sweep, .. } => r * sweep.abs(),
            Curve::Smooth(s) => s.arclen(1e-7),
            Curve::Dense(points) => points.windows(2).map(|w| (w[1] - w[0]).hypot()).sum(),
        }
    }

    /// The area swept by a line from zero to a point that moves along the curve.
    fn swept(&self) -> f64 {
        let straight = |a: P2, b: P2| a.to_vec2().cross(b.to_vec2()) / 2.0;
        match self {
            Curve::Line(a, b) => straight(*a, *b),
            Curve::Arc { r, sweep, .. } => straight(self.at(0.0), self.at(1.0)) + r * r * (sweep - sweep.sin()) / 2.0,
            Curve::Smooth(s) => s.signed_area(),
            Curve::Dense(points) => points.windows(2).map(|w| straight(w[0], w[1])).sum(),
        }
    }

    /// Points that decide how much room the curve takes.
    fn outermost(&self) -> Vec<P2> {
        let mut out = vec![self.at(0.0), self.at(1.0)];
        match self {
            Curve::Line(..) => {}
            Curve::Arc { centre, r, start, sweep } => {
                for quarter in 0..4 {
                    let angle = TAU / 4.0 * f64::from(quarter);
                    let into = if *sweep > 0.0 { angle - start } else { start - angle }.rem_euclid(TAU);
                    if into <= sweep.abs() {
                        out.push(*centre + kurbo::Vec2::from_angle(angle) * *r);
                    }
                }
            }
            Curve::Smooth(s) => {
                let room = s.bounding_box();
                out.extend([P2::new(room.x0, room.y0), P2::new(room.x1, room.y1)]);
            }
            Curve::Dense(points) => out.extend(points),
        }
        out
    }

    /// The curve after a move, a turn or a change of size.
    pub fn moved(&self, by: Affine) -> Vec<Curve> {
        let [a, b, c, d, ..] = by.as_coeffs();
        let is_even = (a * c + b * d).abs() < 1e-9 * (a * a + b * b) && ((a * a + b * b) - (c * c + d * d)).abs() < 1e-9 * (a * a + b * b);
        match self {
            Curve::Line(p, q) => vec![Curve::Line(by * *p, by * *q)],
            Curve::Arc { centre, r, sweep, .. } if is_even => {
                let centre = by * *centre;
                let start = (by * self.at(0.0) - centre).atan2();
                vec![Curve::Arc { centre, r: r * a.hypot(b), start, sweep: sweep * by.determinant().signum() }]
            }
            // Pulled in one direction a circle becomes an ellipse.
            Curve::Arc { centre, r, start, sweep } => cubics(*centre, (*r, *r).into(), *start, *sweep, 0.0).iter().flat_map(|c| c.moved(by)).collect(),
            Curve::Smooth(s) => vec![Curve::Smooth(by * *s)],
            Curve::Dense(points) => vec![Curve::Dense(points.iter().map(|p| by * *p).collect())],
        }
    }
}

pub fn ellipse(centre: P2, radii: kurbo::Vec2, start: f64, sweep: f64, tilt: f64) -> Vec<Curve> {
    if (radii.x - radii.y).abs() <= 1e-9 * radii.x.abs() {
        return vec![Curve::Arc { centre, r: radii.x, start: start + tilt, sweep }];
    }
    cubics(centre, radii, start, sweep, tilt)
}

/// A part of an ellipse as free curves, exact to a millionth.
fn cubics(centre: P2, radii: kurbo::Vec2, start: f64, sweep: f64, tilt: f64) -> Vec<Curve> {
    let mut from = centre + (Affine::rotate(tilt) * P2::new(radii.x * start.cos(), radii.y * start.sin())).to_vec2();
    let mut out = Vec::new();
    kurbo::Arc::new(centre, radii, start, sweep, tilt).to_cubic_beziers(1e-6, |a, b, c| {
        out.push(Curve::Smooth(PathSeg::Cubic(kurbo::CubicBez::new(from, a, b, c))));
        from = c;
    });
    out
}

/// Curves joined end to end.
struct Outline {
    points: Vec<P2>,
    is_closed: bool,
    has_curves: bool,
    area: f64,
}

pub fn measure(curves: &[Curve]) -> Result<Outlines, String> {
    let curves: Vec<&Curve> = curves.iter().filter(|c| c.length() > JOINED / 10.0).collect();
    if curves.is_empty() {
        return Err("There are no lines in this drawing.".into());
    }
    let all: Vec<V3> = curves.iter().flat_map(|c| c.outermost()).map(|p| v3(p.x, p.y, 0.0)).collect();
    let (min, max) = all.iter().fold((all[0], all[0]), |(low, high), p| (low.min(*p), high.max(*p)));
    let (outlines, open_ends) = join(&curves);
    let mut out = Outlines {
        min,
        max,
        lines: Lines {
            length: curves.iter().map(|c| c.length()).sum(),
            closed: outlines.iter().filter(|o| o.is_closed).count(),
            open_ends,
            area: enclosed(&outlines),
            doubled: doubled(&curves),
        },
        rounds: Vec::new(),
        bends: Vec::new(),
    };
    for outline in &outlines {
        match outline.is_closed.then(|| round::full(&outline.points)).flatten() {
            Some(ring) => out.rounds.push(drawn_round(&ring, outline.has_curves)),
            None => out.bends.extend(round::arcs(&outline.points, outline.is_closed, 1e-6).iter().map(|r| drawn_bend(r, outline.has_curves))),
        }
    }
    Ok(out)
}

const UP: V3 = v3(0.0, 0.0, 1.0);

/// Holes and discs look the same on paper, so every circle counts as a hole.
pub fn drawn_round(ring: &Ring, is_exact: bool) -> Round {
    Round {
        is_hole: true,
        axis: UP,
        centre: v3(ring.centre.x, ring.centre.y, 0.0),
        diameter: ring.r * 2.0,
        flats: if is_exact { ring.nearest * 2.0 } else { ring.flats * 2.0 },
        roundness: ring.farthest - ring.nearest,
        sides: if is_exact { 0 } else { ring.sides },
        length: 0.0,
        is_through: true,
    }
}

fn drawn_bend(ring: &Ring, is_exact: bool) -> Bend {
    Bend {
        is_hollow: false,
        axis: UP,
        centre: v3(ring.centre.x, ring.centre.y, 0.0),
        radius: ring.r,
        flats: if is_exact { ring.nearest } else { ring.flats },
        degrees: ring.sweep.abs().to_degrees(),
        sides: if is_exact { 0 } else { ring.sides },
        length: 0.0,
    }
}

fn join(curves: &[&Curve]) -> (Vec<Outline>, usize) {
    let mut places = Places::new(JOINED);
    let mut number = |p: P2| places.number(v3(p.x, p.y, 0.0));
    let ends: Vec<[u32; 2]> = curves.iter().map(|c| [number(c.at(0.0)), number(c.at(1.0))]).collect();
    let mut at: HashMap<u32, Vec<usize>> = HashMap::new();
    let mut groups = Groups::new(places.points.len());
    for (i, [a, b]) in ends.iter().enumerate() {
        at.entry(*a).or_default().push(i);
        at.entry(*b).or_default().push(i);
        groups.join(*a, *b);
    }
    let open_ends = at.values().filter(|c| c.len() == 1).count();
    let mut used = vec![false; curves.len()];
    let mut out = Vec::new();
    // Open rows first, from one of their ends, so that they are not cut in the middle.
    let mut starts: Vec<usize> = (0..curves.len()).collect();
    starts.sort_by_key(|i| !ends[*i].iter().any(|e| at[e].len() == 1));
    for start in starts {
        if used[start] {
            continue;
        }
        let forwards = at[&ends[start][1]].len() != 1 || at[&ends[start][0]].len() == 1;
        let mut outline = Outline { points: Vec::new(), is_closed: false, has_curves: false, area: 0.0 };
        let first = ends[start][usize::from(!forwards)];
        let (mut here, mut next) = (first, Some(start));
        while let Some(i) = next {
            used[i] = true;
            let is_forwards = ends[i][0] == here;
            let mut points = curves[i].walk();
            if !is_forwards {
                points.push(curves[i].at(1.0));
                points.reverse();
                points.pop();
            }
            outline.points.extend(points);
            outline.has_curves |= !matches!(curves[i], Curve::Line(..));
            outline.area += curves[i].swept() * if is_forwards { 1.0 } else { -1.0 };
            here = ends[i][usize::from(is_forwards)];
            // Where three lines meet nobody can say which way the outline goes.
            next = (here != first && at[&here].len() == 2).then(|| at[&here].iter().copied().find(|n| !used[*n])).flatten();
            if next.is_none() {
                outline.is_closed = here == first;
                if !outline.is_closed {
                    outline.points.push(curves[i].at(if is_forwards { 1.0 } else { 0.0 }));
                }
            }
        }
        out.push(outline);
    }
    (out, open_ends)
}

/// The area of all closed outlines, where an outline inside another one is a hole.
fn enclosed(outlines: &[Outline]) -> f64 {
    let closed: Vec<&Outline> = outlines.iter().filter(|o| o.is_closed).collect();
    let depth = |o: &Outline| closed.iter().filter(|other| !std::ptr::eq(**other, o) && other.area.abs() > o.area.abs() && is_inside(o.points[0], &other.points)).count();
    closed.iter().map(|o| if depth(o) % 2 == 0 { o.area.abs() } else { -o.area.abs() }).sum()
}

fn is_inside(p: P2, outline: &[P2]) -> bool {
    let mut inside = false;
    for (i, a) in outline.iter().enumerate() {
        let b = outline[(i + 1) % outline.len()];
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            inside = !inside;
        }
    }
    inside
}

/// Curves that lie on top of another one. A laser would cut them twice.
fn doubled(curves: &[&Curve]) -> usize {
    let round = |p: P2| ((p.x / JOINED).round() as i64, (p.y / JOINED).round() as i64);
    let mut keys: Vec<_> = curves
        .iter()
        .map(|c| {
            let (a, b) = (round(c.at(0.0)), round(c.at(1.0)));
            // Full circles may start anywhere, so their centre is what counts.
            let middle = if let Curve::Arc { centre, r, .. } = c { if c.is_round() { return (round(*centre), round(P2::new(*r, 0.0)), (0, 0)) } else { round(c.at(0.5)) } } else { round(c.at(0.5)) };
            (a.min(b), a.max(b), middle)
        })
        .collect();
    let before = keys.len();
    keys.sort_unstable();
    keys.dedup();
    before - keys.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    /// A 60 x 40 plate with rounded corners of 5 and one hole of 10.
    fn plate() -> Vec<Curve> {
        let p = P2::new;
        let corner = |x: f64, y: f64, start: f64| Curve::Arc { centre: p(x, y), r: 5.0, start, sweep: PI / 2.0 };
        vec![
            Curve::Line(p(5.0, 0.0), p(55.0, 0.0)),
            corner(55.0, 5.0, -PI / 2.0),
            // Drawn the other way round, as happens all the time.
            Curve::Line(p(60.0, 35.0), p(60.0, 5.0)),
            corner(55.0, 35.0, 0.0),
            Curve::Line(p(55.0, 40.0), p(5.0, 40.0)),
            corner(5.0, 35.0, PI / 2.0),
            Curve::Line(p(0.0, 35.0), p(0.0, 5.0)),
            corner(5.0, 5.0, PI),
            Curve::circle(p(20.0, 20.0), 5.0),
        ]
    }

    #[test]
    fn a_plate_is_measured_exactly() {
        let m = measure(&plate()).unwrap();
        assert!(m.min.len() < 1e-9 && (m.max - v3(60.0, 40.0, 0.0)).len() < 1e-9);
        assert!((m.lines.length - (100.0 + 60.0 + 10.0 * PI + 10.0 * PI)).abs() < 1e-9);
        assert_eq!((m.lines.closed, m.lines.open_ends, m.lines.doubled), (2, 0, 0));
        assert!((m.lines.area - (2400.0 - 100.0 + 25.0 * PI - 25.0 * PI)).abs() < 1e-9, "{}", m.lines.area);
        assert_eq!((m.rounds.len(), m.bends.len()), (1, 4));
        assert!((m.rounds[0].diameter - 10.0).abs() < 1e-9 && m.bends.iter().all(|b| (b.radius - 5.0).abs() < 1e-9 && (b.degrees - 90.0).abs() < 0.1));
    }

    #[test]
    fn faults_in_a_drawing_are_seen() {
        let mut faulty = plate();
        faulty.push(faulty[0].clone());
        faulty.remove(2);
        let m = measure(&faulty).unwrap();
        assert_eq!((m.lines.doubled, m.lines.open_ends), (1, 2));
    }

    #[test]
    fn arcs_through_three_points_go_the_right_way() {
        let p = P2::new;
        for (b, sweep) in [(p(0.0, 1.0), -PI), (p(0.0, -1.0), PI)] {
            let Curve::Arc { centre, r, sweep: got, .. } = Curve::through(p(-1.0, 0.0), b, p(1.0, 0.0)) else { panic!() };
            assert!(centre.to_vec2().hypot() < 1e-12 && (r - 1.0).abs() < 1e-12 && (got - sweep).abs() < 1e-12);
        }
    }

    #[test]
    fn a_circle_pulled_in_one_direction_is_an_ellipse() {
        let pulled = Curve::circle(P2::ZERO, 1.0).moved(Affine::new([5.0, 0.0, 0.0, 3.0, 0.0, 0.0]));
        let m = measure(&pulled).unwrap();
        assert!((m.max - v3(5.0, 3.0, 0.0)).len() < 1e-5 && (m.lines.area - 15.0 * PI).abs() < 1e-3);
        // Mirrored and doubled in size it is still a circle.
        assert!(matches!(Curve::circle(P2::ZERO, 1.0).moved(Affine::new([-2.0, 0.0, 0.0, 2.0, 0.0, 0.0]))[..], [Curve::Arc { r, .. }] if (r - 2.0).abs() < 1e-12));
    }
}
