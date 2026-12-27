//! Finds quickly what a straight line through the part hits first.

use super::math::V3;
use super::mesh::Mesh;

pub struct Tree {
    nodes: Vec<Node>,
    faces: Vec<u32>,
    corners: Vec<[V3; 3]>,
}

struct Node {
    min: V3,
    max: V3,
    /// Of a leaf: its part of the list of triangles. Else `count` is 0, one child is the
    /// next node and `start` is the other one.
    start: u32,
    count: u32,
}

/// Sorts triangles into this many slices when it looks for a good place to split.
const SLICES: usize = 16;
/// Deeper than this it only halves, so that strange files cannot make it endless.
const DEEP: usize = 48;

/// A box, and how many triangles are in it.
#[derive(Clone, Copy)]
struct Room {
    min: V3,
    max: V3,
    count: usize,
}

impl Room {
    const EMPTY: Room = Room { min: V3 { x: f64::MAX, y: f64::MAX, z: f64::MAX }, max: V3 { x: f64::MIN, y: f64::MIN, z: f64::MIN }, count: 0 };

    fn with(self, other: Room) -> Room {
        Room { min: self.min.min(other.min), max: self.max.max(other.max), count: self.count + other.count }
    }

    fn of(corners: &[V3; 3]) -> Room {
        let [a, b, c] = *corners;
        Room { min: a.min(b).min(c), max: a.max(b).max(c), count: 1 }
    }

    /// How much work it is to search it: how often a line meets the box, which goes with
    /// its surface, times the triangles in it.
    fn cost(&self) -> f64 {
        if self.count == 0 {
            return 0.0;
        }
        let d = self.max - self.min;
        (d.x * d.y + d.y * d.z + d.z * d.x) * self.count as f64
    }
}

/// The middle of a triangle, three times as far out, which is good enough to compare.
fn middle(corners: &[V3; 3]) -> V3 {
    corners[0] + corners[1] + corners[2]
}

impl Tree {
    pub fn new(mesh: &Mesh) -> Tree {
        let corners: Vec<[V3; 3]> = (0..mesh.faces.len() as u32).map(|f| mesh.corners(f)).collect();
        let mut tree = Tree { nodes: Vec::new(), faces: (0..corners.len() as u32).collect(), corners };
        if !tree.faces.is_empty() {
            tree.split(0, tree.faces.len(), 0);
        }
        tree
    }

    fn split(&mut self, from: usize, to: usize, depth: usize) {
        let room = self.faces[from..to].iter().fold(Room::EMPTY, |r, f| r.with(Room::of(&self.corners[*f as usize])));
        let at = self.nodes.len();
        self.nodes.push(Node { min: room.min, max: room.max, start: from as u32, count: (to - from) as u32 });
        if to - from <= 4 {
            return;
        }
        let half = if depth < DEEP { self.sort_apart(from, to) } else { None };
        let half = half.unwrap_or_else(|| self.halve(from, to, (room.max - room.min).main_axis()));
        self.split(from, half, depth + 1);
        self.nodes[at].count = 0;
        self.nodes[at].start = self.nodes.len() as u32;
        self.split(half, to, depth + 1);
    }

    fn halve(&mut self, from: usize, to: usize, axis: usize) -> usize {
        let corners = &self.corners;
        let along = |f: &u32| middle(&corners[*f as usize]).to_array()[axis];
        let half = from.midpoint(to);
        self.faces[from..to].select_nth_unstable_by(half - from, |a, b| along(a).total_cmp(&along(b)));
        half
    }

    /// Splits where the two halves are the least work to search. Simple halving would put
    /// the long thin triangles of a flat face into one box with the walls of the holes in
    /// it, and then every line has to look at nearly everything.
    fn sort_apart(&mut self, from: usize, to: usize) -> Option<usize> {
        let faces = &mut self.faces[from..to];
        let corners = &self.corners;
        let place = |f: u32| middle(&corners[f as usize]);
        let first = place(faces[0]);
        let (low, high) = faces.iter().fold((first, first), |(low, high), f| (low.min(place(*f)), high.max(place(*f))));
        let (low, wide) = (low.to_array(), (high - low).to_array());
        let slice = |f: u32, axis: usize| (((place(f).to_array()[axis] - low[axis]) / wide[axis] * SLICES as f64) as usize).min(SLICES - 1);
        let mut best: Option<(f64, usize, usize)> = None;
        for axis in (0..3).filter(|a| wide[*a] > 0.0) {
            let mut slices = [Room::EMPTY; SLICES];
            for f in faces.iter() {
                let i = slice(*f, axis);
                slices[i] = slices[i].with(Room::of(&corners[*f as usize]));
            }
            let mut after = [0.0; SLICES];
            let mut room = Room::EMPTY;
            for i in (1..SLICES).rev() {
                room = room.with(slices[i]);
                after[i] = room.cost();
            }
            let mut before = Room::EMPTY;
            for i in 1..SLICES {
                before = before.with(slices[i - 1]);
                let cost = before.cost() + after[i];
                if before.count > 0 && before.count < faces.len() && best.is_none_or(|(least, ..)| cost < least) {
                    best = Some((cost, axis, i));
                }
            }
        }
        let (_, axis, cut) = best?;
        let mut half = 0;
        for i in 0..faces.len() {
            if slice(faces[i], axis) < cut {
                faces.swap(i, half);
                half += 1;
            }
        }
        Some(from + half)
    }

    /// The first triangle on the way from `from` along `way`, and how many lengths of
    /// `way` it is away. Looks no farther than `limit`.
    pub fn first(&self, from: V3, way: V3, limit: f64) -> Option<(u32, f64)> {
        let mut best = None;
        let mut limit = limit;
        let enter = |i: u32, limit: f64| self.nodes.get(i as usize).and_then(|n| reached(n, from, way, limit)).map(|t| (i, t));
        let mut waiting: Vec<(u32, f64)> = enter(0, limit).into_iter().collect();
        while let Some((i, near)) = waiting.pop() {
            if near > limit {
                continue;
            }
            let node = &self.nodes[i as usize];
            if node.count == 0 {
                // The nearer one comes last, so it is looked at first and shortens the way.
                let mut next = [enter(i + 1, limit), enter(node.start, limit)];
                if next[0].is_some_and(|(_, a)| next[1].is_some_and(|(_, b)| a < b)) {
                    next.swap(0, 1);
                }
                waiting.extend(next.into_iter().flatten());
                continue;
            }
            for face in &self.faces[node.start as usize..(node.start + node.count) as usize] {
                if let Some(t) = hit(&self.corners[*face as usize], from, way).filter(|t| *t >= 0.0 && *t <= limit) {
                    limit = t;
                    best = Some((*face, t));
                }
            }
        }
        best
    }

    pub fn touches(&self, from: V3, to: V3) -> bool {
        self.first(from, to - from, 1.0).is_some()
    }
}

/// How far away the line enters the box, if it does so before `limit`.
fn reached(node: &Node, from: V3, way: V3, limit: f64) -> Option<f64> {
    let (mut enter, mut leave) = (0.0f64, limit);
    let slack = (node.max - node.min).reach() * 1e-9;
    for i in 0..3 {
        let (p, d) = (from.to_array()[i], way.to_array()[i]);
        let (low, high) = (node.min.to_array()[i] - slack, node.max.to_array()[i] + slack);
        if d == 0.0 {
            if p < low || p > high {
                return None;
            }
            continue;
        }
        let (a, b) = ((low - p) / d, (high - p) / d);
        enter = enter.max(a.min(b));
        leave = leave.min(a.max(b));
    }
    (enter <= leave).then_some(enter)
}

/// Where the line goes through the triangle. Its rim counts as inside, so that a line
/// cannot slip through between two neighbours.
fn hit([a, b, c]: &[V3; 3], from: V3, way: V3) -> Option<f64> {
    let (ab, ac) = (*b - *a, *c - *a);
    let p = way.cross(ac);
    let size = ab.dot(p);
    if size.abs() < 1e-300 {
        return None;
    }
    let s = from - *a;
    let u = s.dot(p) / size;
    let q = s.cross(ab);
    let v = way.dot(q) / size;
    let slack = -1e-9;
    (u >= slack && v >= slack && u + v <= 1.0 - slack).then(|| ac.dot(q) / size)
}

#[cfg(test)]
mod tests {
    use super::super::math::v3;
    use super::super::mesh::tests::{a_box, mesh};
    use super::*;

    #[test]
    fn lines_find_the_first_wall() {
        let mut two = a_box(v3(0.0, 0.0, 0.0), v3(1.0, 1.0, 1.0));
        two.extend(a_box(v3(3.0, 0.0, 0.0), v3(4.0, 1.0, 1.0)));
        let tree = Tree::new(&mesh(two));
        // Straight at the line where two triangles meet.
        let (_, t) = tree.first(v3(2.0, 0.5, 0.5), v3(1.0, 0.0, 0.0), 10.0).unwrap();
        assert!((t - 1.0).abs() < 1e-12);
        assert!(tree.first(v3(2.0, 0.5, 0.5), v3(1.0, 0.0, 0.0), 0.5).is_none());
        assert!(!tree.touches(v3(2.0, 0.5, 0.5), v3(2.0, 5.0, 0.5)));
    }

    #[test]
    fn the_quick_search_finds_what_the_slow_one_finds() {
        // Many boxes of different shapes in a heap, and lines in all directions.
        let mut state = 7u64;
        let mut number = || {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (state >> 33) as f64 / (1u64 << 31) as f64
        };
        let mut heap = Vec::new();
        for i in 0..300 {
            let low = v3(number() * 50.0, number() * 50.0, number() * 5.0);
            let long = if i % 3 == 0 { 30.0 } else { 1.0 };
            heap.extend(a_box(low, low + v3(0.1 + number() * long, 0.1 + number(), 0.1 + number() * 0.2)));
        }
        let m = mesh(heap);
        let tree = Tree::new(&m);
        assert_eq!(tree.nodes.iter().map(|n| n.count as usize).sum::<usize>(), m.faces.len());
        for _ in 0..500 {
            let from = v3(number() * 60.0 - 5.0, number() * 60.0 - 5.0, number() * 8.0 - 1.0);
            let way = v3(number() - 0.5, number() - 0.5, (number() - 0.5) * 0.3);
            let slow = tree.corners.iter().filter_map(|c| hit(c, from, way)).filter(|t| *t >= 0.0).min_by(f64::total_cmp);
            assert_eq!(tree.first(from, way, f64::MAX).map(|(_, t)| t), slow);
        }
    }
}
