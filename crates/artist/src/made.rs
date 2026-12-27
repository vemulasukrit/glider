//! Tools for ready-made things: they are written down in the scene language itself, so that
//! rows below them, such as a tint or a crease, still work on them.

use std::fmt::Write;

use crate::math::V3;

/// A small text that grows shape by shape.
#[derive(Default)]
pub struct Sheet(pub String);

/// A colour as the scene language writes it.
pub fn hex(c: V3) -> String {
    let c = c.each(|x| (x.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0).round());
    format!("#{:02x}{:02x}{:02x}", c.x as u8, c.y as u8, c.z as u8)
}

impl Sheet {
    pub fn row(&mut self, s: impl AsRef<str>) {
        self.0.push_str(s.as_ref());
        self.0.push('\n');
    }
    /// Points with their thickness, as `chain`, `leaf` or `cone` take them. `more` ends the row.
    pub fn run(&mut self, kind: &str, pts: &[(V3, f32)], more: &str) {
        self.0.push_str(kind);
        for (i, (p, r)) in pts.iter().enumerate() {
            let _ = write!(self.0, "{} {:.4} {:.4} {:.4} {:.4}", if i > 0 { "," } else { "" }, p.x, p.y, p.z, r);
        }
        self.row(format!(" {more}"));
    }
    pub fn chain(&mut self, pts: &[(V3, f32)], more: &str) {
        self.run("chain", pts, more);
    }
    pub fn egg(&mut self, at: V3, r: V3, more: &str) {
        self.row(format!("egg {:.4} {:.4} {:.4} {:.4} {:.4} {:.4} {more}", at.x, at.y, at.z, r.x, r.y, r.z));
    }
    /// Sections of a hull: middle, width, height.
    pub fn hull(&mut self, pts: &[(V3, f32, f32)], more: &str) {
        self.0.push_str("hull");
        for (i, (p, w, h)) in pts.iter().enumerate() {
            let _ = write!(self.0, "{} {:.4} {:.4} {:.4} {:.4} {:.4}", if i > 0 { "," } else { "" }, p.x, p.y, p.z, w, h);
        }
        self.row(format!(" {more}"));
    }
}

/// Where a joint between two bones lies, when both ends are known: a knee, an elbow.
/// It bends towards `to`. When the end is too far away the limb is stretched straight.
#[cfg_attr(not(test), allow(dead_code))]
pub fn joint(a: V3, b: V3, upper: f32, lower: f32, to: V3) -> (V3, V3) {
    let d = b - a;
    let far = d.len().clamp((upper - lower).abs() + 1e-3, (upper + lower) * 0.999);
    let way = d.unit();
    let along = (upper * upper - lower * lower + far * far) / (2.0 * far);
    let out = (upper * upper - along * along).max(0.0).sqrt();
    let side = to.along(way);
    let side = if side.len() < 1e-4 { way.side() } else { side.unit() };
    (a + way * along + side * out, a + way * far)
}
