//! Turns loose triangles into a surface: which corners are the same, which triangles
//! touch, how many bodies there are, and if the surface is closed.

use std::collections::HashMap;

use super::math::{Groups, V3, v3};
use super::stl::Soup;

/// No neighbour, or more than one.
pub const NONE: u32 = u32::MAX;

pub struct Mesh {
    pub points: Vec<V3>,
    pub faces: Vec<[u32; 3]>,
    /// For each side of each triangle (corner k to k + 1) the triangle on the other
    /// side, if there is exactly one and it is the right way round.
    pub mates: Vec<[u32; 3]>,
    pub grain: f64,
    pub shells: Vec<Shell>,
    /// Sides that belong to only one triangle: the rim of a hole in the surface.
    pub open: usize,
    /// Sides shared by three or more triangles.
    pub crowded: usize,
    /// Sides where one triangle faces out and its neighbour faces in.
    pub turned: usize,
    /// The whole surface faced inwards. It was turned round before measuring.
    pub was_inside_out: bool,
}

/// One connected piece of surface.
#[derive(Clone, Debug)]
pub struct Shell {
    /// Less than zero for the surface of a hollow space inside a body.
    pub volume: f64,
    pub area: f64,
    /// How many ways lead through it, like the hole of a ring. It is counted from how
    /// the triangles hang together and does not depend on any shape being recognised.
    pub tunnels: Option<i64>,
    pub min: V3,
    pub max: V3,
}

impl Mesh {
    pub fn new(soup: &Soup) -> Mesh {
        let (points, mut faces) = weld(soup);
        let was_inside_out = volume(&points, &faces) < 0.0;
        if was_inside_out {
            faces.iter_mut().for_each(|f| f.swap(1, 2));
        }
        let mut mesh = Mesh { points, mates: vec![[NONE; 3]; faces.len()], faces, grain: soup.grain, shells: Vec::new(), open: 0, crowded: 0, turned: 0, was_inside_out };
        mesh.connect();
        mesh
    }

    pub fn is_closed(&self) -> bool {
        self.open + self.crowded + self.turned == 0
    }

    pub fn corners(&self, face: u32) -> [V3; 3] {
        self.faces[face as usize].map(|p| self.points[p as usize])
    }

    /// Points along the normal, as long as twice the area.
    pub fn cross(&self, face: u32) -> V3 {
        let [a, b, c] = self.corners(face);
        (b - a).cross(c - a)
    }

    /// Finds the neighbours of every triangle and the pieces they form.
    fn connect(&mut self) {
        // Every side with its corners in order, so that equal ones end up side by side.
        let mut sides: Vec<(u32, u32, u32, u8)> = Vec::with_capacity(self.faces.len() * 3);
        for (i, f) in self.faces.iter().enumerate() {
            for k in 0..3 {
                let (a, b) = (f[k], f[(k + 1) % 3]);
                sides.push((a.min(b), a.max(b), i as u32, k as u8 | if a > b { 4 } else { 0 }));
            }
        }
        sides.sort_unstable();
        let mut pieces = Groups::new(self.faces.len());
        // A point where two parts of a surface only touch counts once for each part, so
        // corners are counted instead of points.
        let mut corners = Groups::new(self.faces.len() * 3);
        for same in sides.chunk_by(|a, b| (a.0, a.1) == (b.0, b.1)) {
            match same {
                [_] => self.open += 1,
                [a, b] => {
                    pieces.join(a.2, b.2);
                    if a.3 & 4 == b.3 & 4 {
                        self.turned += 1;
                        continue;
                    }
                    let (ka, kb) = (u32::from(a.3 & 3), u32::from(b.3 & 3));
                    self.mates[a.2 as usize][ka as usize] = b.2;
                    self.mates[b.2 as usize][kb as usize] = a.2;
                    // They run in opposite directions, so the start of one is the end of the other.
                    corners.join(a.2 * 3 + ka, b.2 * 3 + (kb + 1) % 3);
                    corners.join(a.2 * 3 + (ka + 1) % 3, b.2 * 3 + kb);
                }
                _ => self.crowded += 1,
            }
        }
        self.measure_shells(&mut pieces, &mut corners);
    }

    fn measure_shells(&mut self, pieces: &mut Groups, corners: &mut Groups) {
        let far = v3(f64::MAX, f64::MAX, f64::MAX);
        let empty = Shell { volume: 0.0, area: 0.0, tunnels: None, min: far, max: -far };
        let origin = self.points.first().copied().unwrap_or_default();
        let mut number: HashMap<u32, usize> = HashMap::new();
        // Triangles and different corners of each piece.
        let mut counts: Vec<(i64, i64)> = Vec::new();
        for i in 0..self.faces.len() as u32 {
            let at = *number.entry(pieces.of(i)).or_insert(counts.len());
            if at == counts.len() {
                counts.push((0, 0));
                self.shells.push(empty.clone());
            }
            counts[at].0 += 1;
            counts[at].1 += (0..3).filter(|k| corners.of(i * 3 + k) == i * 3 + k).count() as i64;
            let [a, b, c] = self.corners(i);
            let shell = &mut self.shells[at];
            shell.volume += (a - origin).dot((b - origin).cross(c - origin)) / 6.0;
            shell.area += (b - a).cross(c - a).len() / 2.0;
            shell.min = shell.min.min(a).min(b).min(c);
            shell.max = shell.max.max(a).max(b).max(c);
        }
        if self.is_closed() {
            for (shell, (faces, corners)) in self.shells.iter_mut().zip(counts) {
                // Euler: corners - sides + faces = 2 - 2 * tunnels, and a closed surface of
                // triangles has three sides for every two of them.
                shell.tunnels = Some((2 - (corners - faces / 2)) / 2);
            }
        }
    }
}

fn volume(points: &[V3], faces: &[[u32; 3]]) -> f64 {
    let origin = points.first().copied().unwrap_or_default();
    let corner = |i: u32| points[i as usize] - origin;
    faces.iter().map(|f| corner(f[0]).dot(corner(f[1]).cross(corner(f[2])))).sum::<f64>() / 6.0
}

/// Gives corners at the same place the same number, and drops triangles without a face.
fn weld(soup: &Soup) -> (Vec<V3>, Vec<[u32; 3]>) {
    let mut places = Places::new((soup.grain * 4.0).max(1e-12));
    let faces = soup.triangles.iter().map(|t| t.map(|p| places.number(p))).filter(|[a, b, c]| a != b && b != c && a != c).collect();
    (places.points, faces)
}

/// Numbers places. Two that are nearer than `near` get the same number.
pub struct Places {
    pub points: Vec<V3>,
    near: f64,
    /// The newest point in each box of space, and for each point the one before it in its box.
    newest: HashMap<[i64; 3], u32>,
    before: Vec<u32>,
}

impl Places {
    pub fn new(near: f64) -> Places {
        Places { points: Vec::new(), near, newest: HashMap::new(), before: Vec::new() }
    }

    fn boxed(&self, p: V3) -> [i64; 3] {
        // Boxes much bigger than `near`, so that most points only need to look into one.
        p.to_array().map(|n| (n / (self.near * 16.0)).floor() as i64)
    }

    pub fn number(&mut self, p: V3) -> u32 {
        let slack = v3(self.near, self.near, self.near);
        let (low, high) = (self.boxed(p - slack), self.boxed(p + slack));
        for x in low[0]..=high[0] {
            for y in low[1]..=high[1] {
                for z in low[2]..=high[2] {
                    if let Some(i) = self.in_box([x, y, z], p) {
                        return i;
                    }
                }
            }
        }
        let i = self.points.len() as u32;
        self.points.push(p);
        let before = self.newest.insert(self.boxed(p), i).unwrap_or(NONE);
        self.before.push(before);
        i
    }

    fn in_box(&self, place: [i64; 3], p: V3) -> Option<u32> {
        let mut i = self.newest.get(&place).copied()?;
        while i != NONE {
            if (self.points[i as usize] - p).len() <= self.near {
                return Some(i);
            }
            i = self.before[i as usize];
        }
        None
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A box as twelve triangles that face outwards.
    pub fn a_box(low: V3, high: V3) -> Vec<[V3; 3]> {
        let p = |i: usize| v3([low.x, high.x][i & 1], [low.y, high.y][i >> 1 & 1], [low.z, high.z][i >> 2]);
        [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]]
            .iter()
            .flat_map(|q| [[p(q[0]), p(q[1]), p(q[2])], [p(q[0]), p(q[2]), p(q[3])]])
            .collect()
    }

    pub fn mesh(triangles: Vec<[V3; 3]>) -> Mesh {
        Mesh::new(&Soup { triangles, grain: 1e-6 })
    }

    const O: V3 = v3(0.0, 0.0, 0.0);

    #[test]
    fn a_box_is_closed_and_has_the_right_volume() {
        let m = mesh(a_box(O, v3(2.0, 3.0, 4.0)));
        assert!(m.is_closed());
        assert_eq!((m.points.len(), m.shells.len(), m.shells[0].tunnels), (8, 1, Some(0)));
        assert!((m.shells[0].volume - 24.0).abs() < 1e-12 && (m.shells[0].area - 52.0).abs() < 1e-12);
    }

    #[test]
    fn faults_are_counted() {
        let whole = a_box(O, v3(1.0, 1.0, 1.0));
        assert_eq!(mesh(whole[1..].to_vec()).open, 3);
        let mut one_turned = whole.clone();
        one_turned[0].swap(0, 1);
        assert_eq!(mesh(one_turned).turned, 3);
        let inside_out = mesh(whole.iter().map(|t| [t[0], t[2], t[1]]).collect());
        assert!(inside_out.was_inside_out && inside_out.is_closed() && inside_out.shells[0].volume > 0.0);
    }

    #[test]
    fn boxes_that_share_only_a_line_or_a_corner_are_two_bodies() {
        let mut line = a_box(O, v3(1.0, 1.0, 1.0));
        line.extend(a_box(v3(1.0, 1.0, 0.0), v3(2.0, 2.0, 1.0)));
        let m = mesh(line);
        assert_eq!((m.shells.len(), m.crowded), (2, 1));
        let mut corner = a_box(O, v3(1.0, 1.0, 1.0));
        corner.extend(a_box(v3(1.0, 1.0, 1.0), v3(2.0, 2.0, 2.0)));
        let m = mesh(corner);
        assert!(m.is_closed());
        assert_eq!(m.shells.iter().map(|s| s.tunnels).collect::<Vec<_>>(), [Some(0), Some(0)]);
    }

    #[test]
    fn a_hollow_space_has_a_volume_below_zero() {
        let mut hollow = a_box(O, v3(4.0, 4.0, 4.0));
        hollow.extend(a_box(v3(1.0, 1.0, 1.0), v3(2.0, 2.0, 2.0)).iter().map(|t| [t[0], t[2], t[1]]));
        let m = mesh(hollow);
        assert_eq!(m.shells.len(), 2);
        assert!((m.shells[1].volume + 1.0).abs() < 1e-12);
    }

    #[test]
    fn points_that_differ_by_rounding_are_welded() {
        let mut wobbly = a_box(O, v3(1.0, 1.0, 1.0));
        for (i, t) in wobbly.iter_mut().enumerate() {
            t[i % 3].x += 1.5e-6 * if i % 2 == 0 { 1.0 } else { -1.0 };
        }
        let m = mesh(wobbly);
        assert!(m.is_closed() && m.points.len() == 8);
    }
}
