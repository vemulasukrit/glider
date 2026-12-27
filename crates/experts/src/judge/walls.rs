//! Distances between flat faces that look at each other: walls with material between
//! them, and slots with air between them.

use super::facets::Facets;
use super::math::{V3, upward};
use super::mesh::Mesh;
use super::tree::Tree;

#[derive(Clone, Debug)]
pub struct Wall {
    pub thickness: f64,
    pub normal: V3,
    /// Of the smaller of the two faces.
    pub area: f64,
}

#[derive(Default)]
pub struct Walls {
    /// Thick first in area, not in thickness: the main faces of a part come first.
    pub walls: Vec<Wall>,
    pub gaps: Vec<Wall>,
    /// The thinnest place anywhere, flat or not.
    pub thinnest: Option<f64>,
}

/// How many places of one face are tried.
const PLACES: usize = 24;
/// The same for the thinnest place, which may be a small spot under a big face.
const SPOTS: usize = 200;
/// How many places of the whole surface are tried for the thinnest one.
const SAMPLES: usize = 20_000;

pub fn find(mesh: &Mesh, facets: &Facets, is_curved: &[bool], tree: &Tree) -> Walls {
    let total: f64 = facets.list.iter().map(|f| f.area).sum();
    let mut out = Walls { thinnest: thinnest(mesh, facets, tree), ..Walls::default() };
    for (i, facet) in facets.list.iter().enumerate() {
        if is_curved[i] || facet.area < total * 1e-4 {
            continue;
        }
        let step = facet.faces.len().div_ceil(PLACES);
        for face in facet.faces.iter().step_by(step) {
            for (list, way) in [(&mut out.walls, -facet.normal), (&mut out.gaps, facet.normal)] {
                let Some((other, distance)) = opposite(mesh, tree, *face, way) else { continue };
                let other = facets.of[other as usize];
                let across = &facets.list[other as usize];
                // Half a degree: more than rounding, less than any draft angle.
                if !is_curved[other as usize] && across.normal.dot(facet.normal) < -0.99996 {
                    add(list, Wall { thickness: distance, normal: upward(facet.normal), area: facet.area.min(across.area) }, mesh.grain);
                }
            }
        }
    }
    for list in [&mut out.walls, &mut out.gaps] {
        list.sort_by(|a, b| b.area.total_cmp(&a.area));
    }
    out
}

fn add(list: &mut Vec<Wall>, wall: Wall, grain: f64) {
    let near = (grain * 32.0).max(1e-4);
    match list.iter_mut().find(|w| (w.thickness - wall.thickness).abs() <= near && w.normal.dot(wall.normal) > 0.99996) {
        Some(same) => same.area = same.area.max(wall.area),
        None => list.push(wall),
    }
}

/// Looks from the middle of a triangle straight ahead, past its own face.
fn opposite(mesh: &Mesh, tree: &Tree, face: u32, way: V3) -> Option<(u32, f64)> {
    let [a, b, c] = mesh.corners(face);
    let skin = mesh.grain * 32.0 + 1e-9;
    let start = (a + b + c) * (1.0 / 3.0) + way * skin;
    tree.first(start, way, f64::MAX).map(|(hit, t)| (hit, t + skin))
}

fn thinnest(mesh: &Mesh, facets: &Facets, tree: &Tree) -> Option<f64> {
    // A flat face with many holes consists of thousands of thin triangles, and a line
    // through one of them passes near most of the others. Trying all of them took more
    // time than everything else together.
    let spots = |faces: &[u32]| faces.len().div_ceil(SPOTS).max(1);
    let all: usize = facets.list.iter().map(|f| f.faces.len().div_ceil(spots(&f.faces))).sum();
    let faces = facets.list.iter().flat_map(|f| f.faces.iter().copied().step_by(spots(&f.faces))).step_by(all.div_ceil(SAMPLES).max(1));
    let places = faces.filter_map(|face| {
        let normal = mesh.cross(face).unit()?;
        let (other, distance) = opposite(mesh, tree, face, -normal)?;
        // Near an edge the other side is close too, but that is a corner and not a wall.
        (mesh.cross(other).unit()?.dot(normal) < -0.8).then_some(distance)
    });
    places.min_by(f64::total_cmp)
}

#[cfg(test)]
mod tests {
    use super::super::math::v3;
    use super::super::mesh::tests::{a_box, mesh};
    use super::*;

    #[test]
    fn walls_and_gaps_are_told_apart() {
        // Two plates, 2 and 3 thick, 5 apart.
        let mut plates = a_box(v3(0.0, 0.0, 0.0), v3(2.0, 40.0, 30.0));
        plates.extend(a_box(v3(7.0, 0.0, 0.0), v3(10.0, 40.0, 30.0)));
        let m = mesh(plates);
        let f = Facets::new(&m);
        let w = find(&m, &f, &vec![false; f.list.len()], &Tree::new(&m));
        let along_x = |list: &[Wall]| list.iter().filter(|w| w.normal.x > 0.9).map(|w| (w.thickness * 1e6).round() / 1e6).collect::<Vec<_>>();
        assert_eq!(along_x(&w.walls), [2.0, 3.0]);
        assert_eq!(along_x(&w.gaps), [5.0]);
        assert!((w.thinnest.unwrap() - 2.0).abs() < 1e-6);
    }
}
