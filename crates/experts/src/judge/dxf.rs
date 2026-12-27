//! Reads the lines of a DXF drawing. The file is a long list of pairs: a number that
//! says what comes, and a value on the next line.
//! https://help.autodesk.com/view/OARX/2024/ENU/?guid=GUID-235B22E0-A567-4CF6-92D3-38A2306D73F3

use std::collections::{BTreeMap, HashMap};

use kurbo::{Affine, Vec2};

use super::flat::{Curve, ellipse};
use super::math::P2;

/// Blocks can be put into blocks, in a broken file even into themselves.
const DEEPEST: usize = 16;

/// One entity: its name and its pairs.
struct Entity<'a> {
    name: &'a str,
    pairs: Vec<(i32, &'a str)>,
}

impl Entity<'_> {
    fn number(&self, code: i32) -> Option<f64> {
        self.numbers(code).next()
    }
    fn numbers(&self, code: i32) -> impl Iterator<Item = f64> {
        self.pairs.iter().filter(move |(c, _)| *c == code).filter_map(|(_, v)| v.parse().ok())
    }
    fn or(&self, code: i32, usual: f64) -> f64 {
        self.number(code).unwrap_or(usual)
    }
    fn point(&self, code: i32) -> P2 {
        P2::new(self.or(code, 0.0), self.or(code + 10, 0.0))
    }
    fn text(&self, code: i32) -> &str {
        self.pairs.iter().find(|(c, _)| *c == code).map_or("", |(_, v)| v)
    }
    fn flag(&self, bit: i64) -> bool {
        self.or(70, 0.0) as i64 & bit != 0
    }
}

/// `unit` is used if the drawing does not say what its units are.
pub fn read(bytes: &[u8], unit: Option<f64>, notes: &mut Vec<String>) -> Result<Vec<Curve>, String> {
    if bytes.starts_with(b"AutoCAD Binary DXF") {
        return Err("This is a binary DXF. Save it as a text DXF (ASCII) and measure that.".into());
    }
    let text = String::from_utf8_lossy(bytes);
    let pairs = pairs(&text)?;
    let scale = unit.or_else(|| units(&pairs)).unwrap_or_else(|| {
        notes.push("The DXF does not say its unit, so 1 was taken as 1 mm.".into());
        1.0
    });
    let (entities, blocks) = entities(&pairs);
    let mut reader = Reader { blocks, out: Vec::new(), skipped: BTreeMap::new() };
    reader.all(&entities, Affine::scale(scale), 0);
    if !reader.skipped.is_empty() {
        let list: Vec<String> = reader.skipped.iter().map(|(name, count)| format!("{count} {name}")).collect();
        notes.push(format!("Not measured: {}.", list.join(", ")));
    }
    Ok(reader.out)
}

fn pairs(text: &str) -> Result<Vec<(i32, &str)>, String> {
    let mut lines = text.lines();
    let mut out = Vec::new();
    while let (Some(code), Some(value)) = (lines.next(), lines.next()) {
        let code = code.trim().parse().map_err(|_| format!("This is not a DXF drawing: line {} should be a number.", out.len() * 2 + 1))?;
        out.push((code, value.trim()));
    }
    Ok(out)
}

/// Millimetres per unit, from the setting $INSUNITS. 0 means "not said".
fn units(pairs: &[(i32, &str)]) -> Option<f64> {
    let at = pairs.iter().position(|p| *p == (9, "$INSUNITS"))?;
    match pairs.get(at + 1)?.1 {
        "1" => Some(25.4),
        "2" => Some(304.8),
        "4" => Some(1.0),
        "5" => Some(10.0),
        "6" => Some(1000.0),
        "8" => Some(25.4e-6),
        "9" => Some(0.0254),
        "13" => Some(0.001),
        "14" => Some(100.0),
        _ => None,
    }
}

type Blocks<'a> = HashMap<&'a str, (P2, Vec<Entity<'a>>)>;

/// Splits the pairs into the entities of the drawing and the blocks it can repeat.
fn entities<'a>(pairs: &[(i32, &'a str)]) -> (Vec<Entity<'a>>, Blocks<'a>) {
    let (mut drawing, mut blocks) = (Vec::new(), Blocks::new());
    let mut section = "";
    let mut block: Option<&str> = None;
    let mut starts: Vec<usize> = pairs.iter().enumerate().filter(|(_, p)| p.0 == 0).map(|(i, _)| i).collect();
    starts.push(pairs.len());
    for w in starts.windows(2) {
        let entity = Entity { name: pairs[w[0]].1, pairs: pairs[w[0] + 1..w[1]].to_vec() };
        match entity.name {
            "SECTION" => section = entity.pairs.iter().find(|(c, _)| *c == 2).map_or("", |(_, v)| v),
            "ENDSEC" | "EOF" => section = "",
            "BLOCK" if section == "BLOCKS" => {
                let name = entity.pairs.iter().find(|(c, _)| *c == 2).map_or("", |(_, v)| v);
                blocks.insert(name, (entity.point(10), Vec::new()));
                block = Some(name);
            }
            "ENDBLK" => block = None,
            _ if section == "ENTITIES" => drawing.push(entity),
            _ if section == "BLOCKS" => {
                if let Some((_, list)) = block.and_then(|b| blocks.get_mut(b)) {
                    list.push(entity);
                }
            }
            _ => {}
        }
    }
    (drawing, blocks)
}

struct Reader<'a> {
    blocks: Blocks<'a>,
    out: Vec<Curve>,
    skipped: BTreeMap<String, usize>,
}

impl Reader<'_> {
    fn all(&mut self, list: &[Entity], place: Affine, depth: usize) {
        let mut i = 0;
        while i < list.len() {
            let entity = &list[i];
            i += 1;
            // Turned over, with the arrow of the drawing plane pointing away from us.
            let is_mirrored = entity.name != "LINE" && entity.name != "SPLINE" && entity.name != "ELLIPSE" && entity.or(230, 1.0) < 0.0;
            let place = if is_mirrored { place * Affine::scale_non_uniform(-1.0, 1.0) } else { place };
            let curves = match entity.name {
                "LINE" => vec![Curve::Line(entity.point(10), entity.point(11))],
                "CIRCLE" => vec![Curve::circle(entity.point(10), entity.or(40, 0.0))],
                "ARC" => {
                    let (start, end) = (entity.or(50, 0.0).to_radians(), entity.or(51, 360.0).to_radians());
                    let sweep = (end - start).rem_euclid(std::f64::consts::TAU);
                    let sweep = if sweep < 1e-9 { std::f64::consts::TAU } else { sweep };
                    vec![Curve::Arc { centre: entity.point(10), r: entity.or(40, 0.0), start, sweep }]
                }
                "ELLIPSE" => oval(entity),
                "SPLINE" => spline(entity),
                "LWPOLYLINE" => polyline(&corners(entity), entity.flag(1)),
                "POLYLINE" => {
                    // Its corners follow as entities of their own.
                    let count = list[i..].iter().take_while(|e| e.name == "VERTEX").count();
                    let corners: Vec<(P2, f64)> = list[i..i + count].iter().filter(|v| !v.flag(16)).map(|v| (v.point(10), v.or(42, 0.0))).collect();
                    i += count;
                    polyline(&corners, entity.flag(1))
                }
                "INSERT" => {
                    self.insert(entity, place, depth);
                    continue;
                }
                "SEQEND" | "VERTEX" | "POINT" | "VIEWPORT" | "ATTRIB" => continue,
                other => {
                    *self.skipped.entry(other.to_string()).or_default() += 1;
                    continue;
                }
            };
            self.out.extend(curves.iter().flat_map(|c| c.moved(place)));
        }
    }

    fn insert(&mut self, entity: &Entity, place: Affine, depth: usize) {
        // Taken out while it is used, which also stops a block that contains itself.
        let Some((name, (base, list))) = self.blocks.remove_entry(entity.text(2)) else { return };
        if depth < DEEPEST {
            let size = Affine::scale_non_uniform(entity.or(41, 1.0), entity.or(42, 1.0));
            let turned = Affine::rotate(entity.or(50, 0.0).to_radians());
            let (columns, rows) = (entity.or(70, 1.0).clamp(1.0, 1000.0) as u32, entity.or(71, 1.0).clamp(1.0, 1000.0) as u32);
            for (column, row) in (0..columns).flat_map(|c| (0..rows).map(move |r| (c, r))) {
                let step = Vec2::new(f64::from(column) * entity.or(44, 0.0), f64::from(row) * entity.or(45, 0.0));
                let here = Affine::translate(entity.point(10).to_vec2()) * turned * Affine::translate(step) * size * Affine::translate(-base.to_vec2());
                self.all(&list, place * here, depth + 1);
            }
        }
        self.blocks.insert(name, (base, list));
    }
}

/// The corners of a light polyline. The bulge belongs to the corner before it.
fn corners(entity: &Entity) -> Vec<(P2, f64)> {
    let mut out: Vec<(P2, f64)> = Vec::new();
    for (code, value) in &entity.pairs {
        let number = value.parse().unwrap_or(0.0);
        match (code, out.last_mut()) {
            (10, _) => out.push((P2::new(number, 0.0), 0.0)),
            (20, Some(last)) => last.0.y = number,
            (42, Some(last)) => last.1 = number,
            _ => {}
        }
    }
    out
}

fn polyline(corners: &[(P2, f64)], is_closed: bool) -> Vec<Curve> {
    let n = corners.len();
    let count = if is_closed && n > 1 { n } else { n.saturating_sub(1) };
    (0..count)
        .map(|i| {
            let ((a, bulge), (b, _)) = (corners[i], corners[(i + 1) % n]);
            if bulge.abs() < 1e-12 {
                return Curve::Line(a, b);
            }
            // The bulge is the height of the arc over half of its chord.
            let half = (b - a) / 2.0;
            let top = a + half + Vec2::new(half.y, -half.x) * bulge;
            Curve::through(a, top, b)
        })
        .collect()
}

fn oval(entity: &Entity) -> Vec<Curve> {
    let long = entity.point(11).to_vec2();
    let way = if entity.or(230, 1.0) < 0.0 { -1.0 } else { 1.0 };
    let (start, end) = (entity.or(41, 0.0), entity.or(42, std::f64::consts::TAU));
    let sweep = (end - start).rem_euclid(std::f64::consts::TAU);
    let sweep = if sweep < 1e-9 { std::f64::consts::TAU } else { sweep };
    ellipse(entity.point(10), Vec2::new(long.hypot(), long.hypot() * entity.or(40, 1.0)), start * way, sweep * way, long.atan2())
}

/// A spline as many points. A cubic one is off by far less than a thousandth of its size.
fn spline(entity: &Entity) -> Vec<Curve> {
    let points = |x: i32| -> Vec<P2> { entity.numbers(x).zip(entity.numbers(x + 10)).map(|(x, y)| P2::new(x, y)).collect() };
    let (degree, knots, control) = (entity.or(71, 3.0) as usize, entity.numbers(40).collect::<Vec<_>>(), points(10));
    if degree == 0 || control.len() <= degree || knots.len() != control.len() + degree + 1 {
        // Some programs only write the points it goes through.
        let through = points(11);
        return if through.len() > 1 { vec![Curve::Dense(through)] } else { Vec::new() };
    }
    let mut weights: Vec<f64> = entity.numbers(41).collect();
    weights.resize(control.len(), 1.0);
    let mut out = Vec::new();
    for span in degree..control.len() {
        let (from, to) = (knots[span], knots[span + 1]);
        if to > from {
            let steps = 64;
            let first = usize::from(!out.is_empty());
            out.extend((first..=steps).map(|i| from + (to - from) * i as f64 / steps as f64).map(|t| on_spline(&control, &weights, &knots, degree, span, t)));
        }
    }
    if out.len() > 1 { vec![Curve::Dense(out)] } else { Vec::new() }
}

/// De Boor's way: mixes neighbours again and again until one point is left.
fn on_spline(control: &[P2], weights: &[f64], knots: &[f64], degree: usize, span: usize, t: f64) -> P2 {
    let mut mix: Vec<[f64; 3]> = (span - degree..=span).map(|i| [control[i].x * weights[i], control[i].y * weights[i], weights[i]]).collect();
    for round in 1..=degree {
        for j in (round..=degree).rev() {
            let i = j + span - degree;
            let wide = knots[i + degree + 1 - round] - knots[i];
            let k = if wide > 0.0 { (t - knots[i]) / wide } else { 0.0 };
            for n in 0..3 {
                mix[j][n] = (1.0 - k) * mix[j - 1][n] + k * mix[j][n];
            }
        }
    }
    let [x, y, w] = mix[degree];
    P2::new(x / w, y / w)
}

#[cfg(test)]
mod tests {
    use super::super::flat::{Outlines, measure};
    use super::super::math::v3;
    use super::*;
    use std::f64::consts::PI;

    /// Writes pairs like "0 LINE 10 5.0" one below the other.
    fn file(header: &str, blocks: &str, entities: &str) -> String {
        let part = |name: &str, body: &str| format!("0 SECTION 2 {name} {body} 0 ENDSEC ");
        let words = part("HEADER", header) + &part("BLOCKS", blocks) + &part("ENTITIES", entities) + "0 EOF";
        words.split_whitespace().collect::<Vec<_>>().join("\n")
    }

    fn drawing(header: &str, blocks: &str, entities: &str) -> Outlines {
        measure(&read(file(header, blocks, entities).as_bytes(), None, &mut Vec::new()).unwrap()).unwrap()
    }

    #[test]
    fn units_come_from_the_file() {
        let line = "0 LINE 10 0 20 0 11 2 21 0";
        assert!((drawing("9 $INSUNITS 70 1", "", line).lines.length - 50.8).abs() < 1e-9);
        let mut notes = Vec::new();
        read(file("9 $INSUNITS 70 0", "", line).as_bytes(), None, &mut notes).unwrap();
        assert!(notes[0].contains("1 mm"));
    }

    #[test]
    fn bulges_make_arcs() {
        // A slot 30 long and 10 wide: two half circles with a bulge of one.
        let m = drawing("", "", "0 LWPOLYLINE 90 4 70 1 10 0 20 0 10 20 20 0 42 1 10 20 20 10 10 0 20 10 42 1");
        assert!((m.min - v3(-5.0, 0.0, 0.0)).len() < 1e-9 && (m.max - v3(25.0, 10.0, 0.0)).len() < 1e-9, "{:?} {:?}", m.min, m.max);
        assert!((m.lines.area - (200.0 + 25.0 * PI)).abs() < 1e-9 && m.lines.closed == 1);
        assert!(m.bends.len() == 2 && m.bends.iter().all(|b| (b.radius - 5.0).abs() < 1e-9 && (b.degrees - 180.0).abs() < 0.1));
    }

    #[test]
    fn blocks_are_placed_and_a_block_inside_itself_ends() {
        let block = "0 BLOCK 2 H 10 1 20 1 0 CIRCLE 10 1 20 1 40 1.7 0 INSERT 2 H 0 ENDBLK";
        let m = drawing("", block, "0 INSERT 2 H 10 5 20 6 0 INSERT 2 H 10 -5 20 6 41 2 42 2");
        let mut found: Vec<_> = m.rounds.iter().map(|r| (r.centre.x.round(), (r.diameter * 1e9).round() / 1e9)).collect();
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        assert_eq!(found, [(-5.0, 6.8), (5.0, 3.4)]);
    }

    #[test]
    fn a_spline_that_is_an_exact_circle_is_round() {
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let control = [(1, 0, 1.0), (1, 1, w), (0, 1, 1.0), (-1, 1, w), (-1, 0, 1.0), (-1, -1, w), (0, -1, 1.0), (1, -1, w), (1, 0, 1.0)];
        let knots = [0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 4].map(|k| format!("40 {k} ")).concat();
        let body = control.map(|(x, y, w)| format!("41 {w} 10 {} 20 {} ", x * 9, y * 9)).concat();
        let m = drawing("", "", format!("0 SPLINE 71 2 {knots}{body}").trim());
        assert!((m.rounds[0].diameter - 18.0).abs() < 1e-9 && m.rounds[0].roundness < 1e-9);
    }

    #[test]
    fn what_is_left_out_is_named() {
        let mut notes = Vec::new();
        read(file("9 $INSUNITS 70 4", "", "0 TEXT 1 hi 0 LINE 11 1 21 1").as_bytes(), None, &mut notes).unwrap();
        assert_eq!(notes, ["Not measured: 1 TEXT."]);
        assert!(read(b"hello\nworld", None, &mut notes).unwrap_err().contains("not a DXF"));
    }
}
