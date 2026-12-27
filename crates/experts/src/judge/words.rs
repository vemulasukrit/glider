//! Numbers and measured things in short words.

use super::holes::{Bend, Round};
use super::math::V3;
use super::{Part, Wall};

/// Up to four decimals, a tenth of a micrometre, and no zeros at the end.
pub fn mm(value: f64) -> String {
    let text = format!("{value:.4}");
    let short = text.trim_end_matches('0').trim_end_matches('.');
    if short == "-0" { "0".into() } else { short.into() }
}

/// How far something is off, in the unit that is easiest to read.
pub fn off(value: f64) -> String {
    let micro = value * 1000.0;
    match micro.abs() {
        m if m < 0.05 => "0 µm".into(),
        m if m < 10.0 => format!("{micro:+.1} µm"),
        m if m < 1000.0 => format!("{micro:+.0} µm"),
        _ => format!("{} mm", if value > 0.0 { format!("+{}", mm(value)) } else { mm(value) }),
    }
}

pub fn place(p: V3) -> String {
    p.to_array().map(mm).join(", ")
}

fn axis(axis: V3) -> String {
    let main = axis.main_axis();
    if axis.to_array()[main].abs() > 0.99999 { ["x", "y", "z"][main].into() } else { format!("({})", axis.to_array().map(|n| format!("{n:.3}")).join(", ")) }
}

pub fn round(r: &Round, is_solid: bool) -> String {
    let mut out = format!("{} ⌀{} at {}", if r.is_hole { "hole" } else { "pin" }, mm(r.diameter), place(r.centre));
    if is_solid {
        let depth = if r.is_through { "through, " } else if r.is_hole { "not through, " } else { "" };
        out += &format!(" along {}, {depth}{} long, {} sides", axis(r.axis), mm(r.length), r.sides);
    }
    out
}

fn bend(b: &Bend) -> String {
    format!("radius {} over {:.0}°", mm(b.radius), b.degrees)
}

fn wall(w: &Wall) -> String {
    format!("{} along {}", mm(w.thickness), axis(w.normal))
}

/// Equal lines as one, with their number in front, and the rest only counted.
fn list(name: &str, items: impl Iterator<Item = String>, most: usize) -> Option<String> {
    let mut lines: Vec<(String, usize)> = Vec::new();
    for item in items {
        match lines.iter_mut().find(|(l, _)| *l == item) {
            Some((_, count)) => *count += 1,
            None => lines.push((item, 1)),
        }
    }
    let more = lines.len().saturating_sub(most);
    let shown: Vec<String> = lines.into_iter().take(most).map(|(l, n)| if n > 1 { format!("{n} x {l}") } else { l }).collect();
    let rest = if more > 0 { format!("; and {more} more") } else { String::new() };
    (!shown.is_empty()).then(|| format!("{name}: {}{rest}", shown.join("; ")))
}

/// Everything that was measured, as a few lines for a model.
pub fn summary(part: &Part) -> String {
    let size = part.size();
    let mut out = Vec::new();
    if let Some(s) = &part.solid {
        out.push(format!("Size {} x {} x {} mm, from {} to {}", mm(size.x), mm(size.y), mm(size.z), place(part.min), place(part.max)));
        let tunnels = s.tunnels.map_or("unknown".into(), |t| t.to_string());
        out.push(format!(
            "Volume {:.2} mm³, area {:.2} mm², {}, bodies {}, hollow spaces {}, ways through {tunnels}, {} triangles",
            s.volume,
            s.area,
            if s.is_closed { "watertight" } else { "NOT watertight" },
            s.bodies,
            s.hollows,
            s.triangles
        ));
    }
    if let Some(l) = &part.lines {
        out.push(format!("Size {} x {} mm, from {}, {} to {}, {}", mm(size.x), mm(size.y), mm(part.min.x), mm(part.min.y), mm(part.max.x), mm(part.max.y)));
        out.push(format!("Lines {} mm long, {} closed outlines, {} open ends, enclosed area {:.2} mm²", mm(l.length), l.closed, l.open_ends, l.area));
    }
    let is_solid = part.solid.is_some();
    out.extend(list("Round", part.rounds.iter().map(|r| round(r, is_solid)), 40));
    out.extend(list("Curved edges", part.bends.iter().map(bend), 12));
    out.extend(list("Walls", part.walls.walls.iter().map(wall), 8));
    out.extend(list("Gaps", part.walls.gaps.iter().map(wall), 8));
    out.extend(part.walls.thinnest.map(|t| format!("Thinnest place {}", mm(t))));
    out.extend(part.notes.iter().cloned());
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_short_and_honest() {
        assert_eq!((mm(3.40000001), mm(-0.00001), mm(22.4966)), ("3.4".into(), "0".into(), "22.4966".into()));
        assert_eq!((off(0.00001), off(-0.0034), off(0.05), off(-1.5)), ("0 µm".into(), "-3.4 µm".into(), "+50 µm".into(), "-1.5 mm".into()));
    }

    #[test]
    fn equal_things_are_counted() {
        assert_eq!(list("A", ["x", "y", "x", "z"].iter().map(|s| s.to_string()), 2), Some("A: 2 x x; y; and 1 more".into()));
        assert_eq!(list("A", std::iter::empty(), 2), None);
    }
}
