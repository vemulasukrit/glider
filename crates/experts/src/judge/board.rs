//! Reads the outline and the drilled holes of a KiCad board straight from its file, so
//! that its size is not taken from KiCad's own word.

use kurbo::Vec2;

use super::flat::Curve;
use super::math::P2;
use super::svg::rectangle;

/// KiCad files are lists in brackets: (name value (name value) …).
enum Item<'a> {
    Word(&'a str),
    List(Vec<Item<'a>>),
}

impl<'a> Item<'a> {
    fn list(&self) -> &[Item<'a>] {
        if let Item::List(items) = self { items } else { &[] }
    }
    fn word(&self) -> &'a str {
        if let Item::Word(word) = self { word } else { "" }
    }
    fn name(&self) -> &'a str {
        self.list().first().map_or("", Item::word)
    }
    fn children<'b>(&'b self, name: &'b str) -> impl Iterator<Item = &'b Item<'a>> {
        self.list().iter().filter(move |i| i.name() == name)
    }
    fn child(&self, name: &str) -> Option<&Item<'a>> {
        self.list().iter().find(|i| i.name() == name)
    }
    /// The numbers in a list, without the words between them.
    fn numbers(&self) -> Vec<f64> {
        self.list().iter().skip(1).filter_map(|i| i.word().parse().ok()).collect()
    }
    fn number(&self, name: &str) -> Option<f64> {
        self.child(name)?.numbers().first().copied()
    }
    fn point(&self, name: &str) -> Option<P2> {
        let n = self.child(name)?.numbers();
        Some(P2::new(*n.first()?, *n.get(1)?))
    }
}

/// A drilled hole.
pub struct Drill {
    pub at: P2,
    pub diameter: f64,
}

pub struct Board {
    pub outline: Vec<Curve>,
    pub drills: Vec<Drill>,
    pub notes: Vec<String>,
}

pub fn read(text: &str) -> Result<Board, String> {
    let root = parse(text)?;
    if root.name() != "kicad_pcb" {
        return Err("This is not a KiCad board.".into());
    }
    let mut out = Board { outline: Vec::new(), drills: Vec::new(), notes: Vec::new() };
    let here = Place { at: Vec2::ZERO, angle: 0.0 };
    for item in root.list() {
        out.shape(item, "gr_", &here);
        if item.name() == "footprint" {
            out.footprint(item);
        }
    }
    let mut vias = 0;
    for via in root.children("via") {
        vias += 1;
        if let (Some(at), Some(diameter)) = (via.point("at"), via.number("drill")) {
            out.drills.push(Drill { at, diameter });
        }
    }
    let tracks: Vec<f64> = root.children("segment").chain(root.children("arc")).filter_map(|t| t.number("width")).collect();
    let narrowest = tracks.iter().copied().reduce(f64::min).map_or(String::new(), |w| format!(", the narrowest {w} mm wide"));
    let copper = root.child("layers").map_or(0, |l| l.list().iter().filter(|l| l.list().get(1).is_some_and(|n| n.word().ends_with(".Cu"))).count());
    out.notes.push(format!("{copper} copper layers, {} parts, {} tracks{narrowest}, {vias} vias.", root.children("footprint").count(), tracks.len()));
    Ok(out)
}

/// Where a part sits on the board, and how it is turned (degrees, against the clock).
struct Place {
    at: Vec2,
    angle: f64,
}

impl Place {
    fn put(&self, p: P2) -> P2 {
        // y counts downwards here, which turns the usual formula round.
        let (s, c) = self.angle.to_radians().sin_cos();
        P2::new(p.x * c + p.y * s, p.y * c - p.x * s) + self.at
    }
}

impl Board {
    fn footprint(&mut self, item: &Item) {
        let numbers = item.child("at").map(Item::numbers).unwrap_or_default();
        let get = |i: usize| numbers.get(i).copied().unwrap_or(0.0);
        let place = Place { at: Vec2::new(get(0), get(1)), angle: get(2) };
        for child in item.list() {
            self.shape(child, "fp_", &place);
        }
        for pad in item.children("pad") {
            let Some(drill) = pad.child("drill") else { continue };
            let sizes = drill.numbers();
            let is_oval = drill.list().iter().any(|i| i.word() == "oval") && sizes.len() > 1 && sizes[0] != sizes[1];
            match (pad.point("at"), sizes.first()) {
                (Some(_), Some(_)) if is_oval => self.notes.push(format!("A slot of {} x {} mm is not in the list of holes.", sizes[0], sizes[1])),
                (Some(at), Some(diameter)) => self.drills.push(Drill { at: place.put(at), diameter: *diameter }),
                _ => {}
            }
        }
    }

    /// A line of the board edge. `kind` is "gr_" for the board and "fp_" inside a part.
    fn shape(&mut self, item: &Item, kind: &str, place: &Place) {
        let Some(shape) = item.name().strip_prefix(kind) else { return };
        if item.child("layer").and_then(|l| l.list().get(1)).map(Item::word) != Some("Edge.Cuts") {
            return;
        }
        let point = |name| item.point(name).map(|p| place.put(p));
        let curves = match (shape, point("start"), point("mid"), point("end")) {
            ("line", Some(a), _, Some(b)) => vec![Curve::Line(a, b)],
            ("arc", Some(a), Some(m), Some(b)) => vec![Curve::through(a, m, b)],
            ("circle", ..) => match (point("center"), point("end")) {
                (Some(c), Some(e)) => vec![Curve::circle(c, (e - c).hypot())],
                _ => Vec::new(),
            },
            ("rect", ..) => match (item.point("start"), item.point("end")) {
                (Some(a), Some(b)) => {
                    let r = item.number("radius").unwrap_or(0.0);
                    let corner = P2::new(a.x.min(b.x), a.y.min(b.y));
                    let turned = kurbo::Affine::translate(place.at) * kurbo::Affine::rotate(-place.angle.to_radians());
                    rectangle(corner, (a.x - b.x).abs(), (a.y - b.y).abs(), Vec2::new(r, r)).iter().flat_map(|c| c.moved(turned)).collect()
                }
                _ => Vec::new(),
            },
            ("poly", ..) => {
                let points: Vec<P2> = item.child("pts").map(|p| p.children("xy").filter_map(|p| Some(place.put(P2::new(*p.numbers().first()?, *p.numbers().get(1)?)))).collect()).unwrap_or_default();
                (0..points.len()).map(|i| Curve::Line(points[i], points[(i + 1) % points.len()])).collect()
            }
            _ => {
                self.notes.push(format!("A {shape} on the board edge was not measured."));
                Vec::new()
            }
        };
        self.outline.extend(curves);
    }
}

fn parse(text: &str) -> Result<Item<'_>, String> {
    let bad = || "The board file is cut off or damaged.".to_string();
    let bytes = text.as_bytes();
    let mut open: Vec<Vec<Item>> = vec![Vec::new()];
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'(' => open.push(Vec::new()),
            b')' => {
                let done = open.pop().ok_or_else(bad)?;
                open.last_mut().ok_or_else(bad)?.push(Item::List(done));
            }
            b'"' => {
                let start = i + 1;
                i = start;
                while *bytes.get(i).ok_or_else(bad)? != b'"' {
                    i += if bytes[i] == b'\\' { 2 } else { 1 };
                }
                open.last_mut().ok_or_else(bad)?.push(Item::Word(&text[start..i]));
            }
            c if c.is_ascii_whitespace() => {}
            _ => {
                let start = i;
                while bytes.get(i + 1).is_some_and(|c| !c.is_ascii_whitespace() && !b"()\"".contains(c)) {
                    i += 1;
                }
                open.last_mut().ok_or_else(bad)?.push(Item::Word(&text[start..=i]));
            }
        }
        i += 1;
    }
    let mut top = open.pop().ok_or_else(bad)?;
    if !open.is_empty() {
        return Err(bad());
    }
    top.pop().ok_or_else(bad)
}

#[cfg(test)]
mod tests {
    use super::super::flat::measure;
    use super::super::math::v3;
    use super::*;

    const SMALL: &str = r#"(kicad_pcb (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
        (gr_rect (start 100 100) (end 130 120) (layer "Edge.Cuts"))
        (gr_text "a \") b" (layer "F.SilkS"))
        (footprint "R" (at 110 110 90) (pad "1" thru_hole circle (at 5 0 90) (size 2 2) (drill 1.1)) (pad "2" thru_hole oval (at 0 0) (drill oval 1 2)))
        (segment (start 1 1) (end 2 2) (width 0.25)) (via (at 105 105) (size 0.8) (drill 0.4)))"#;

    #[test]
    fn outline_holes_and_turned_parts() {
        let board = read(SMALL).unwrap();
        let m = measure(&board.outline).unwrap();
        assert!((m.max - m.min - v3(30.0, 20.0, 0.0)).len() < 1e-9 && m.lines.closed == 1);
        // Turned by 90 degrees against the clock, what was right is now above.
        assert!((board.drills[0].at - P2::new(110.0, 105.0)).hypot() < 1e-9 && board.drills[0].diameter == 1.1);
        assert_eq!(board.drills.len(), 2);
        assert_eq!(board.notes, ["A slot of 1 x 2 mm is not in the list of holes.", "2 copper layers, 1 parts, 1 tracks, the narrowest 0.25 mm wide, 1 vias."]);
    }

    #[test]
    fn damaged_files_are_refused() {
        assert!(read(&SMALL[..200]).is_err());
        assert!(read("(kicad_sch)").is_err());
        assert!(read(")").is_err());
        assert!(read("(a \"b").is_err());
    }
}
