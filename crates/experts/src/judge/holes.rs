//! Finds holes, pins and rounded edges in a triangle surface and measures them.
//!
//! First by following the lines along which narrow flat faces meet: they all run in the
//! direction of the axis, and seen from there they are the corners of a polygon. Where a
//! program has cut the wall into crooked triangles, a cylinder is fitted instead.

use super::facets::{Facets, Fold};
use super::math::{Groups, P2, V3, View, solve, to_segment, upward};
use super::mesh::{Mesh, NONE};
use super::round::{self, Ring};
use super::tree::Tree;

/// A full circle: a hole or a pin.
#[derive(Clone, Debug)]
pub struct Round {
    pub is_hole: bool,
    pub axis: V3,
    /// On the axis, half way along.
    pub centre: V3,
    /// Of the best circle through the corners.
    pub diameter: f64,
    /// Between the flat sides, always a bit less. What fits through a hole.
    pub flats: f64,
    /// Farthest minus nearest corner, seen from the centre.
    pub roundness: f64,
    /// 0 for a true circle, which only drawings have.
    pub sides: usize,
    pub length: f64,
    /// Open at both ends, with nothing in between.
    pub is_through: bool,
}

/// A part of a circle: a rounded corner or edge.
#[derive(Clone, Debug)]
pub struct Bend {
    pub is_hollow: bool,
    pub axis: V3,
    pub centre: V3,
    pub radius: f64,
    pub flats: f64,
    pub degrees: f64,
    pub sides: usize,
    pub length: f64,
}

#[derive(Default)]
pub struct Curves {
    pub rounds: Vec<Round>,
    pub bends: Vec<Bend>,
    /// Flat faces that are only pieces of a round wall.
    pub is_curved: Vec<bool>,
}

pub fn find(mesh: &Mesh, facets: &Facets, tree: &Tree) -> Curves {
    let mut finder = Finder { mesh, facets, tree, out: Curves { is_curved: vec![false; facets.list.len()], ..Curves::default() } };
    let mut done = vec![false; facets.folds.len()];
    for start in 0..facets.folds.len() {
        if !done[start] {
            let chain = finder.chain(start as u32);
            chain.folds.iter().for_each(|f| done[*f as usize] = true);
            // It cannot be found twice, but a strange surface must not cost forever either.
            done[start] = true;
            finder.read(&chain);
        }
    }
    finder.crooked();
    finder.out
}

/// Flat faces side by side, and the parallel lines between them.
struct Chain {
    folds: Vec<u32>,
    facets: Vec<u32>,
    axis: V3,
    points: Vec<P2>,
    is_closed: bool,
}

struct Finder<'a> {
    mesh: &'a Mesh,
    facets: &'a Facets,
    tree: &'a Tree,
    out: Curves,
}

fn way(fold: &Fold) -> V3 {
    (fold.to - fold.from).unit().unwrap_or_default()
}

impl Finder<'_> {
    fn fold(&self, i: u32) -> &Fold {
        &self.facets.folds[i as usize]
    }

    fn corners_of(&self, facet: u32) -> impl Iterator<Item = V3> {
        self.facets.list[facet as usize].faces.iter().flat_map(|f| self.mesh.corners(*f))
    }

    /// Crosses a flat face from one fold to the parallel one on its other side. Also
    /// returns the place where the face ends there.
    fn cross(&self, facet: u32, from: u32) -> Option<(Option<u32>, V3)> {
        let grain = self.mesh.grain;
        let near = grain * 16.0;
        let along = way(self.fold(from));
        let across = self.facets.list[facet as usize].normal.cross(along);
        let here = self.fold(from).from.dot(across);
        let first = self.fold(from).from;
        let (mut low, mut high) = (first, first);
        for p in self.corners_of(facet) {
            if p.dot(across) < low.dot(across) {
                low = p;
            }
            if p.dot(across) > high.dot(across) {
                high = p;
            }
        }
        let (low_at, high_at) = (low.dot(across), high.dot(across));
        // A fold in the middle of a face does not belong to a row.
        let far = if here - low_at <= near { high } else if high_at - here <= near { low } else { return None };
        let next = self.facets.around[facet as usize].iter().copied().filter(|i| *i != from).find(|i| {
            let fold = self.fold(*i);
            let length = (fold.to - fold.from).len();
            let is_parallel = way(fold).cross(along).len() <= 0.004 + near / length.max(near);
            is_parallel && (fold.from.dot(across) - far.dot(across)).abs() <= near && (fold.to.dot(across) - far.dot(across)).abs() <= near * 2.0
        });
        Some((next, far))
    }

    /// Follows the row in one direction until it ends or comes back.
    fn follow(&self, start: u32, facet: u32) -> (Vec<u32>, Vec<u32>, Option<V3>, bool) {
        let (mut folds, mut facets) = (vec![start], vec![facet]);
        let (mut fold, mut facet) = (start, facet);
        loop {
            match self.cross(facet, fold) {
                Some((Some(next), _)) if next == start => return (folds, facets, None, true),
                Some((Some(next), end)) => {
                    let [a, b] = self.fold(next).facets;
                    let other = if a == facet { b } else { a };
                    if facets.contains(&other) && facets.len() > 1 {
                        return (folds, facets, Some(end), false);
                    }
                    folds.push(next);
                    facets.push(other);
                    (fold, facet) = (next, other);
                }
                Some((None, end)) => return (folds, facets, Some(end), false),
                None => {
                    facets.pop();
                    return (folds, facets, None, false);
                }
            }
        }
    }

    fn chain(&self, start: u32) -> Chain {
        let [a, b] = self.fold(start).facets;
        let (mut folds, mut facets, last, is_closed) = self.follow(start, b);
        let mut first = None;
        if !is_closed {
            let (more, before, end, _) = self.follow(start, a);
            first = end;
            folds.splice(0..0, more.into_iter().skip(1).rev());
            facets.splice(0..0, before.into_iter().rev());
        }
        let main = way(self.fold(start));
        let sum = folds.iter().map(|f| self.fold(*f)).map(|f| f.to - f.from).fold(V3::default(), |s, d| s + d * d.dot(main).signum());
        let axis = upward(sum.unit().unwrap_or(main));
        let view = View::along(axis);
        let middle = |f: &u32| view.flat((self.fold(*f).from + self.fold(*f).to) * 0.5);
        let points = first.map(|p| view.flat(p)).into_iter().chain(folds.iter().map(middle)).chain(last.map(|p| view.flat(p))).collect();
        Chain { folds, facets, axis, points, is_closed }
    }

    /// Looks for circles in the outline of a row and writes down what it finds.
    fn read(&mut self, chain: &Chain) {
        let view = View::along(chain.axis);
        let hollow = chain.folds.iter().filter(|f| self.fold(**f).hollow).count() * 2 > chain.folds.len();
        if let Some(ring) = chain.is_closed.then(|| round::full(&chain.points)).flatten() {
            let round = self.round(&chain.facets, &view, &ring, hollow);
            self.mark(&chain.facets);
            self.out.rounds.push(round);
            return;
        }
        for ring in round::arcs(&chain.points, chain.is_closed, self.mesh.grain) {
            let mine: Vec<u32> = chain.facets.iter().copied().filter(|f| self.is_on(*f, &view, &ring)).collect();
            let (low, high) = self.extent(&mine, chain.axis);
            // From outside, a hollow wall has its centre on our side.
            let is_hollow = mine.first().is_some_and(|f| self.faces_centre(*f, &view, ring.centre));
            self.out.bends.push(Bend {
                is_hollow,
                axis: chain.axis,
                centre: view.space(ring.centre, (low + high) / 2.0),
                radius: ring.r,
                flats: ring.flats,
                degrees: ring.sweep.abs().to_degrees(),
                sides: ring.sides,
                length: high - low,
            });
            self.mark(&mine);
        }
    }

    fn mark(&mut self, facets: &[u32]) {
        facets.iter().for_each(|f| self.out.is_curved[*f as usize] = true);
    }

    fn faces_centre(&self, facet: u32, view: &View, centre: P2) -> bool {
        let normal = view.flat(self.facets.list[facet as usize].normal).to_vec2();
        self.corners_of(facet).next().is_some_and(|p| (centre - view.flat(p)).dot(normal) > 0.0)
    }

    /// Is this flat face one of the short sides of the arc?
    fn is_on(&self, facet: u32, view: &View, ring: &Ring) -> bool {
        let near = (self.mesh.grain * 32.0).max(2e-3 * ring.r);
        let centre = self.corners_of(facet).map(|p| view.flat(p).to_vec2()).fold(kurbo::Vec2::ZERO, |s, p| s + p)
            / (3 * self.facets.list[facet as usize].faces.len()) as f64;
        self.corners_of(facet).all(|p| ((view.flat(p) - ring.centre).hypot() - ring.r).abs() <= near) && (centre.to_point() - ring.centre).hypot() > 0.75 * ring.r
    }

    fn extent(&self, facets: &[u32], axis: V3) -> (f64, f64) {
        let along = facets.iter().flat_map(|f| self.corners_of(*f)).map(|p| p.dot(axis));
        along.fold((f64::MAX, f64::MIN), |(low, high), a| (low.min(a), high.max(a)))
    }

    fn round(&self, facets: &[u32], view: &View, ring: &Ring, is_hole: bool) -> Round {
        let (low, high) = self.extent(facets, view.axis);
        let at = |along: f64| view.space(ring.centre, along);
        let centre = at((low + high) / 2.0);
        let inside = (high - low) * 1e-6;
        let is_open = is_hole && self.is_open(facets, view.axis, (low + high) / 2.0);
        Round {
            is_hole,
            axis: view.axis,
            centre,
            diameter: ring.r * 2.0,
            flats: ring.flats * 2.0,
            roundness: ring.farthest - ring.nearest,
            sides: ring.sides,
            length: high - low,
            is_through: is_open && !self.tree.touches(at(low + inside), at(high - inside)),
        }
    }

    /// At the open end of a hole the surface turns away outwards. At the bottom of a
    /// blind hole it faces back into the hole.
    fn is_open(&self, facets: &[u32], axis: V3, middle: f64) -> bool {
        let mine: std::collections::HashSet<u32> = facets.iter().copied().collect();
        let mut votes = [0.0; 2];
        for face in facets.iter().flat_map(|f| &self.facets.list[*f as usize].faces) {
            let corners = self.mesh.corners(*face);
            for (k, mate) in self.mesh.mates[*face as usize].iter().enumerate() {
                if *mate == NONE || mine.contains(&self.facets.of[*mate as usize]) {
                    continue;
                }
                let (p, q) = (corners[k], corners[(k + 1) % 3]);
                let is_high = (p + q).dot(axis) / 2.0 > middle;
                let lean = self.facets.list[self.facets.of[*mate as usize] as usize].normal.dot(axis) * if is_high { 1.0 } else { -1.0 };
                if lean.abs() > 0.1 {
                    votes[usize::from(is_high)] += (q - p).len() * lean.signum();
                }
            }
        }
        votes.iter().all(|v| *v > 0.0)
    }

    /// Round walls made of crooked triangles, which have no parallel lines to follow.
    fn crooked(&mut self) {
        let mut groups = Groups::new(self.facets.list.len());
        for fold in &self.facets.folds {
            let [a, b] = fold.facets;
            let is_free = |f: u32| !self.out.is_curved[f as usize];
            let is_gentle = self.facets.list[a as usize].normal.dot(self.facets.list[b as usize].normal) > 0.82;
            if is_free(a) && is_free(b) && is_gentle {
                groups.join(a, b);
            }
        }
        let mut pieces: std::collections::BTreeMap<u32, Vec<u32>> = std::collections::BTreeMap::new();
        for f in 0..self.facets.list.len() as u32 {
            if !self.facets.around[f as usize].is_empty() && !self.out.is_curved[f as usize] {
                pieces.entry(groups.of(f)).or_default().push(f);
            }
        }
        for facets in pieces.into_values().filter(|p| p.len() >= 12) {
            if let Some((view, ring)) = self.cylinder(&facets) {
                let is_hole = self.faces_centre(facets[0], &view, ring.centre);
                let round = self.round(&facets, &view, &ring, is_hole);
                self.mark(&facets);
                self.out.rounds.push(round);
            }
        }
    }

    /// Fits a cylinder, if these faces are the whole wall of one.
    fn cylinder(&self, facets: &[u32]) -> Option<(View, Ring)> {
        let normals: Vec<(V3, f64)> = facets.iter().map(|f| &self.facets.list[*f as usize]).map(|f| (f.normal, f.area)).collect();
        let axis = flattest(&normals)?;
        if normals.iter().any(|(n, _)| n.dot(axis).abs() > 0.3) {
            return None;
        }
        let mut points: Vec<V3> = facets.iter().flat_map(|f| self.corners_of(*f)).collect();
        points.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)).then(a.z.total_cmp(&b.z)));
        points.dedup();
        let pivot = points.iter().fold(V3::default(), |s, p| s + *p) * (1.0 / points.len() as f64);
        let mut view = View::along(axis);
        for _ in 0..12 {
            view = straighten(&view, &points, pivot)?;
        }
        let view = View::along(upward(view.axis));
        self.wall(facets, &view, &points).map(|ring| (view, ring))
    }

    /// The corners of a crooked wall as one circle, if they all lie on it and go round.
    fn wall(&self, facets: &[u32], view: &View, points: &[V3]) -> Option<Ring> {
        let flat: Vec<P2> = points.iter().map(|p| view.flat(*p)).collect();
        let (centre, r) = round::fit(&flat)?;
        let far = |p: &P2| (*p - centre).hypot();
        let (nearest, farthest) = flat.iter().map(far).fold((f64::MAX, 0.0f64), |(l, h), d| (l.min(d), h.max(d)));
        if farthest - nearest > (32.0 * self.mesh.grain).max(2e-3 * r) {
            return None;
        }
        let mut angles: Vec<f64> = flat.iter().map(|p| (p.y - centre.y).atan2(p.x - centre.x)).collect();
        angles.sort_by(f64::total_cmp);
        angles.dedup_by(|a, b| (*a - *b).abs() * r < 32.0 * self.mesh.grain);
        let back = angles[0] + std::f64::consts::TAU - angles[angles.len() - 1];
        let widest = angles.windows(2).map(|w| w[1] - w[0]).fold(back, f64::max);
        if angles.len() < 8 || widest > round::SHARPEST {
            return None;
        }
        let sides = facets.iter().flat_map(|f| &self.facets.list[*f as usize].faces).flat_map(|f| {
            let [a, b, c] = self.mesh.corners(*f).map(|p| view.flat(p));
            [(a, b), (b, c), (c, a)]
        });
        let flats = sides.map(|(a, b)| to_segment(centre, a, b)).fold(f64::MAX, f64::min);
        Some(Ring { centre, r, nearest, farthest, flats, sides: angles.len(), sweep: std::f64::consts::TAU })
    }
}

/// One step towards the axis that brings all points to the same distance from it.
fn straighten(view: &View, points: &[V3], pivot: V3) -> Option<View> {
    let flat: Vec<P2> = points.iter().map(|p| view.flat(*p - pivot)).collect();
    let (centre, r) = round::fit(&flat)?;
    let (mut m, mut b) = ([[0.0; 5]; 5], [0.0; 5]);
    for (p, q) in points.iter().zip(&flat) {
        // Heights in units of the radius keep the equations well balanced.
        let height = (*p - pivot).dot(view.axis) / r;
        let out = (*q - centre) / (*q - centre).hypot().max(1e-12);
        let row = [out.x * height, out.y * height, out.x, out.y, 1.0];
        let off = (*q - centre).hypot() - r;
        for i in 0..5 {
            for j in 0..5 {
                m[i][j] += row[i] * row[j];
            }
            b[i] += row[i] * off;
        }
    }
    let step = solve(m, b)?;
    Some(view.tilted(step[0] / r, step[1] / r))
}

/// The direction that these normals have the least of: the axis, if they belong to a
/// round wall. Found by turning a table of their products until only its diagonal is left.
fn flattest(normals: &[(V3, f64)]) -> Option<V3> {
    let mut m = [[0.0; 3]; 3];
    for (n, weight) in normals {
        let n = n.to_array();
        for i in 0..3 {
            for j in 0..3 {
                m[i][j] += n[i] * n[j] * weight;
            }
        }
    }
    let mut turned = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for round in 0..60 {
        let (p, q) = [(0, 1), (0, 2), (1, 2)][round % 3];
        if m[p][q] == 0.0 {
            continue;
        }
        let angle = 0.5 * (2.0 * m[p][q]).atan2(m[p][p] - m[q][q]);
        let (s, c) = angle.sin_cos();
        for row in &mut m {
            (row[p], row[q]) = (c * row[p] + s * row[q], c * row[q] - s * row[p]);
        }
        for i in 0..3 {
            (m[p][i], m[q][i]) = (c * m[p][i] + s * m[q][i], c * m[q][i] - s * m[p][i]);
        }
        for row in &mut turned {
            (row[p], row[q]) = (c * row[p] + s * row[q], c * row[q] - s * row[p]);
        }
    }
    let least = (0..3).min_by(|&a, &b| m[a][a].total_cmp(&m[b][b]))?;
    V3 { x: turned[0][least], y: turned[1][least], z: turned[2][least] }.unit()
}
