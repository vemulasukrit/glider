//! Puts triangles that lie in one plane together into one flat face, and lists where
//! two flat faces meet at a gentle angle. Round walls are made of such meetings.

use std::collections::VecDeque;

use super::math::V3;
use super::mesh::{Mesh, NONE};
use super::round::SHARPEST;

pub struct Facet {
    pub normal: V3,
    pub area: f64,
    pub faces: Vec<u32>,
}

/// The line where two flat faces meet.
pub struct Fold {
    pub facets: [u32; 2],
    pub from: V3,
    pub to: V3,
    /// The surface bends towards us, like the inner wall of a hole.
    pub hollow: bool,
}

pub struct Facets {
    pub list: Vec<Facet>,
    /// The flat face of each triangle.
    pub of: Vec<u32>,
    pub folds: Vec<Fold>,
    /// The folds around each flat face.
    pub around: Vec<Vec<u32>>,
}

impl Facets {
    pub fn new(mesh: &Mesh) -> Facets {
        let (list, of) = flatten(mesh);
        let folds = folds(mesh, &list, &of);
        let mut around = vec![Vec::new(); list.len()];
        for (i, fold) in folds.iter().enumerate() {
            for f in fold.facets {
                around[f as usize].push(i as u32);
            }
        }
        Facets { list, of, folds, around }
    }
}

fn flatten(mesh: &Mesh) -> (Vec<Facet>, Vec<u32>) {
    let near = (mesh.grain * 8.0).max(1e-12);
    // The height of a triangle over its longest side says how well it knows its plane.
    let height = |i: u32| {
        let [a, b, c] = mesh.corners(i);
        mesh.cross(i).len() / (b - a).len().max((c - b).len()).max((a - c).len())
    };
    let mut order: Vec<(f64, u32)> = (0..mesh.faces.len() as u32).map(|i| (height(i), i)).collect();
    // The best ones start. Others are compared with the first one only, never with their
    // neighbour, or a fine round wall would melt into one face step by step.
    order.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut of = vec![NONE; mesh.faces.len()];
    let mut list = Vec::new();
    let mut waiting = VecDeque::new();
    for (_, first) in order {
        if of[first as usize] != NONE {
            continue;
        }
        let number = list.len() as u32;
        let plane = mesh.cross(first).unit();
        let base = mesh.corners(first)[0];
        let (mut faces, mut sum) = (Vec::new(), V3::default());
        of[first as usize] = number;
        waiting.push_back(first);
        while let Some(face) = waiting.pop_front() {
            faces.push(face);
            sum = sum + mesh.cross(face);
            let Some(normal) = plane else { continue };
            for next in mesh.mates[face as usize] {
                if next == NONE || of[next as usize] != NONE {
                    continue;
                }
                let is_flat = mesh.corners(next).iter().all(|p| (*p - base).dot(normal).abs() <= near);
                // The second test keeps the two sides of a very thin sheet apart.
                if is_flat && mesh.cross(next).dot(normal) >= 0.0 {
                    of[next as usize] = number;
                    waiting.push_back(next);
                }
            }
        }
        list.push(Facet { normal: sum.unit().unwrap_or_default(), area: sum.len() / 2.0, faces });
    }
    (list, of)
}

fn folds(mesh: &Mesh, list: &[Facet], of: &[u32]) -> Vec<Fold> {
    let mut sides: Vec<(u32, u32, u32, u8)> = Vec::new();
    for (i, mates) in mesh.mates.iter().enumerate() {
        for (k, mate) in mates.iter().enumerate() {
            if *mate != NONE && of[i] < of[*mate as usize] {
                sides.push((of[i], of[*mate as usize], i as u32, k as u8));
            }
        }
    }
    sides.sort_unstable();
    sides.chunk_by(|a, b| (a.0, a.1) == (b.0, b.1)).filter_map(|same| fold(mesh, list, same)).collect()
}

/// All sides between the same two faces as one line.
fn fold(mesh: &Mesh, list: &[Facet], same: &[(u32, u32, u32, u8)]) -> Option<Fold> {
    let facets = [same[0].0, same[0].1];
    let [a, b] = facets.map(|f| &list[f as usize]);
    if a.normal.dot(b.normal) < SHARPEST.cos() {
        return None;
    }
    let ends = |s: &(u32, u32, u32, u8)| {
        let corner = mesh.corners(s.2);
        (corner[s.3 as usize], corner[(s.3 as usize + 1) % 3])
    };
    let (start, next) = ends(&same[0]);
    let way = (next - start).unit()?;
    let points = same.iter().map(ends).flat_map(|(p, q)| [p, q]);
    let (mut from, mut to) = (start, start);
    for p in points {
        if (p - from).dot(way) < 0.0 {
            from = p;
        }
        if (p - to).dot(way) > 0.0 {
            to = p;
        }
    }
    // Seen from the first face, does the second one rise or fall? Two planes always
    // answer this the same way along their common line.
    let hollow = a.normal.cross(b.normal).dot(way) < 0.0;
    Some(Fold { facets, from, to, hollow })
}

#[cfg(test)]
mod tests {
    use super::super::math::v3;
    use super::super::mesh::tests::{a_box, mesh};
    use super::*;

    #[test]
    fn a_box_has_six_faces_and_no_folds() {
        let f = Facets::new(&mesh(a_box(v3(0.0, 0.0, 0.0), v3(1.0, 2.0, 3.0))));
        assert_eq!((f.list.len(), f.folds.len()), (6, 0));
        assert!((f.list.iter().map(|f| f.area).sum::<f64>() - 22.0).abs() < 1e-12);
    }
}
