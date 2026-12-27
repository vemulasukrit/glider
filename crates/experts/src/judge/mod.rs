//! The independent judge. It reads a finished file with its own code, measures it, and
//! compares it with the wanted numbers. It never asks the program that made the file.

mod board;
mod dxf;
mod facets;
mod flat;
mod holes;
mod math;
mod mesh;
mod round;
mod stl;
mod svg;
mod tree;
mod walls;
mod want;
mod words;

use std::path::Path;

pub use flat::Lines;
pub use holes::{Bend, Round};
pub use math::V3;
pub use walls::{Wall, Walls};
pub use words::summary;
pub use want::{Check, Want, compare, verdict};

/// Everything that was measured in one file. All lengths are in millimetres.
#[derive(Default)]
pub struct Part {
    pub min: V3,
    pub max: V3,
    /// Only for bodies.
    pub solid: Option<Solid>,
    /// Only for drawings and boards.
    pub lines: Option<Lines>,
    pub rounds: Vec<Round>,
    pub bends: Vec<Bend>,
    pub walls: Walls,
    /// Things worth knowing that are not numbers.
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Solid {
    pub volume: f64,
    pub area: f64,
    pub triangles: usize,
    /// The surface has no rims, no crowded sides and one clear outside.
    pub is_closed: bool,
    pub bodies: usize,
    /// Closed spaces inside.
    pub hollows: usize,
    /// How many ways lead through it, counted without looking at any shape.
    pub tunnels: Option<i64>,
}

impl Part {
    pub fn size(&self) -> V3 {
        self.max - self.min
    }
}

/// Reads and measures an STL, DXF, SVG or KiCad board. `unit` says how many millimetres
/// one unit is, for files that do not say it themselves. STL never does.
pub fn measure(path: &Path, unit: Option<f64>) -> Result<Part, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("Could not read {}: {e}.", path.display()))?;
    let kind = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let mut notes = Vec::new();
    match kind.as_str() {
        "stl" => {
            let mut soup = stl::read(&bytes)?;
            let unit = unit.unwrap_or(1.0);
            soup.triangles.iter_mut().flatten().for_each(|p| *p = *p * unit);
            soup.grain *= unit;
            Ok(body(&soup))
        }
        "dxf" => drawing(&dxf::read(&bytes, unit, &mut notes)?, notes),
        "svg" => drawing(&svg::read(&String::from_utf8_lossy(&bytes), &mut notes)?, notes),
        "kicad_pcb" => circuit(&String::from_utf8_lossy(&bytes)),
        _ => Err("Only STL, DXF, SVG and .kicad_pcb files can be measured. Export the part as one of these.".into()),
    }
}

fn body(soup: &stl::Soup) -> Part {
    let mesh = mesh::Mesh::new(soup);
    if mesh.faces.is_empty() {
        return Part { notes: vec!["The surface has shrunk to nothing.".into()], ..Part::default() };
    }
    let facets = facets::Facets::new(&mesh);
    let tree = tree::Tree::new(&mesh);
    let curves = holes::find(&mesh, &facets, &tree);
    let walls = walls::find(&mesh, &facets, &curves.is_curved, &tree);
    let first = mesh.points[0];
    let (min, max) = mesh.points.iter().fold((first, first), |(low, high), p| (low.min(*p), high.max(*p)));
    let (solid, notes) = solid(&mesh);
    Part { min, max, solid: Some(solid), lines: None, rounds: curves.rounds, bends: curves.bends, walls, notes }
}

/// Tells bodies from the hollow spaces inside them, and names what is wrong with the surface.
fn solid(mesh: &mesh::Mesh) -> (Solid, Vec<String>) {
    let mut notes = Vec::new();
    let contains = |a: &mesh::Shell, b: &mesh::Shell| a.min.min(b.min) == a.min && a.max.max(b.max) == a.max;
    let (full, empty): (Vec<&mesh::Shell>, Vec<&mesh::Shell>) = mesh.shells.iter().partition(|s| s.volume >= 0.0);
    // A piece that faces inwards but is not inside another one is a body turned inside out.
    let (hollows, turned): (Vec<&mesh::Shell>, Vec<&mesh::Shell>) = empty.into_iter().partition(|e| full.iter().any(|f| contains(f, e)));
    let mut note = |is_so: bool, text: String| if is_so { notes.push(text) };
    note(mesh.open > 0, format!("The surface is open: {} sides have no neighbour.", mesh.open));
    note(mesh.crowded > 0, format!("{} sides are shared by more than two triangles.", mesh.crowded));
    note(mesh.turned > 0 || !turned.is_empty(), "Some faces point inwards. Recalculate the normals.".into());
    note(mesh.was_inside_out, "The whole surface pointed inwards. It was measured the other way round. Flip the normals.".into());
    let overlap = full.iter().enumerate().any(|(i, a)| full[i + 1..].iter().any(|b| b.min.max(a.min).min(b.max.min(a.max)) == b.min.max(a.min) && b.min.max(a.min) != b.max.min(a.max)));
    note(overlap, "Two bodies may overlap: join them with a boolean union, or the volume counts twice.".into());
    let solid = Solid {
        volume: mesh.shells.iter().map(|s| s.volume).sum(),
        area: mesh.shells.iter().map(|s| s.area).sum(),
        triangles: mesh.faces.len(),
        is_closed: mesh.is_closed(),
        bodies: full.len() + turned.len(),
        hollows: hollows.len(),
        tunnels: mesh.shells.iter().map(|s| s.tunnels).sum(),
    };
    (solid, notes)
}

fn drawing(curves: &[flat::Curve], mut notes: Vec<String>) -> Result<Part, String> {
    let m = flat::measure(curves)?;
    if m.lines.doubled > 0 {
        notes.push(format!("{} lines are drawn twice at the same place.", m.lines.doubled));
    }
    Ok(Part { min: m.min, max: m.max, lines: Some(m.lines), rounds: m.rounds, bends: m.bends, notes, ..Part::default() })
}

fn circuit(text: &str) -> Result<Part, String> {
    let board = board::read(text)?;
    if board.outline.is_empty() {
        return Err("The board has no outline. Draw one on the layer Edge.Cuts.".into());
    }
    let mut part = drawing(&board.outline, board.notes)?;
    // The outline of a round board is not a hole in it.
    let size = part.size();
    part.rounds.retain(|r| r.diameter < size.x * 0.999);
    part.rounds.extend(board.drills.iter().map(|d| Round {
        is_hole: true,
        axis: math::v3(0.0, 0.0, 1.0),
        centre: math::v3(d.at.x, d.at.y, 0.0),
        diameter: d.diameter,
        flats: d.diameter,
        roundness: 0.0,
        sides: 0,
        length: 0.0,
        is_through: true,
    }));
    Ok(part)
}

#[cfg(test)]
mod tests;
