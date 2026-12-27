//! Reads the shapes of an SVG picture in real millimetres.

use std::str::FromStr;

use kurbo::{Affine, Arc, CubicBez, PathSeg, QuadBez, SvgArc, Vec2};
use roxmltree::{Document, Node, ParsingOptions};
use svgtypes::{Length, LengthUnit, PathParser, PathSegment, PointsParser, Transform, ViewBox};

use super::flat::{Curve, ellipse};
use super::math::P2;

/// The web standard: 96 of these make an inch.
const PIXEL: f64 = 25.4 / 96.0;
/// `use` can point at itself.
const DEEPEST: usize = 32;

pub fn read(text: &str, notes: &mut Vec<String>) -> Result<Vec<Curve>, String> {
    let options = ParsingOptions { allow_dtd: true, ..ParsingOptions::default() };
    let document = Document::parse_with_options(text, options).map_err(|e| format!("This SVG cannot be read: {e}."))?;
    let root = document.root_element();
    if root.tag_name().name() != "svg" {
        return Err("This is not an SVG picture.".into());
    }
    let mut reader = Reader { out: Vec::new(), skipped: Vec::new(), page: page(root) };
    let scale = scale(root, notes);
    reader.children(root, Affine::scale(scale), 0);
    if !reader.skipped.is_empty() {
        reader.skipped.sort_unstable();
        reader.skipped.dedup();
        notes.push(format!("Not measured: {}.", reader.skipped.join(", ")));
    }
    notes.push("In an SVG y counts downwards.".into());
    Ok(reader.out)
}

fn length(node: Node, name: &str, whole: f64) -> Option<f64> {
    let length = Length::from_str(node.attribute(name)?.trim()).ok()?;
    let unit = match length.unit {
        LengthUnit::None | LengthUnit::Px => 1.0,
        LengthUnit::In => 96.0,
        LengthUnit::Cm => 10.0 / PIXEL,
        LengthUnit::Mm => 1.0 / PIXEL,
        LengthUnit::Pt => 96.0 / 72.0,
        LengthUnit::Pc => 16.0,
        LengthUnit::Em | LengthUnit::Ex => 16.0,
        LengthUnit::Percent => whole / 100.0,
    };
    Some(length.number * unit)
}

fn view_box(root: Node) -> Option<ViewBox> {
    ViewBox::from_str(root.attribute("viewBox")?).ok()
}

/// The size that percentages count from.
fn page(root: Node) -> (f64, f64) {
    let size = |name| length(root, name, 100.0).unwrap_or(100.0);
    view_box(root).map_or_else(|| (size("width"), size("height")), |v| (v.w, v.h))
}

/// How many millimetres one unit of the picture is.
fn scale(root: Node, notes: &mut Vec<String>) -> f64 {
    let is_real = |name| root.attribute(name).is_some_and(|w| ["mm", "cm", "in", "pt", "pc"].iter().any(|u| w.trim().ends_with(u)));
    if !is_real("width") && !is_real("height") {
        notes.push("The SVG gives no real size, so 96 units were taken as one inch. Set width and height in mm and a matching viewBox.".into());
    }
    let Some(view) = view_box(root) else { return PIXEL };
    let across = |name, units: f64| length(root, name, units).filter(|l| *l > 0.0).map(|l| l / units);
    // Without other orders a picture keeps its shape and fits into both.
    match (across("width", view.w), across("height", view.h)) {
        (Some(x), Some(y)) => x.min(y) * PIXEL,
        (Some(one), None) | (None, Some(one)) => one * PIXEL,
        _ => PIXEL,
    }
}

struct Reader {
    out: Vec<Curve>,
    skipped: Vec<String>,
    page: (f64, f64),
}

impl Reader {
    fn children(&mut self, node: Node, place: Affine, depth: usize) {
        for child in node.children().filter(Node::is_element) {
            self.element(child, place, depth + 1);
        }
    }

    fn element(&mut self, node: Node, place: Affine, depth: usize) {
        let is_hidden = node.attribute("display") == Some("none") || node.attribute("style").is_some_and(|s| s.replace(' ', "").contains("display:none"));
        if is_hidden || depth > DEEPEST {
            return;
        }
        let place = node.attribute("transform").and_then(|t| Transform::from_str(t).ok()).map_or(place, |t| place * Affine::new([t.a, t.b, t.c, t.d, t.e, t.f]));
        let (w, h) = self.page;
        let x = |name| length(node, name, w).unwrap_or(0.0);
        let y = |name| length(node, name, h).unwrap_or(0.0);
        let r = |name| length(node, name, ((w * w + h * h) / 2.0).sqrt());
        let curves = match node.tag_name().name() {
            "g" | "a" | "switch" | "svg" => return self.children(node, place, depth),
            "use" => {
                let name = node.attributes().find(|a| a.name() == "href").map(|a| a.value().trim_start_matches('#').to_string());
                let target = name.and_then(|name| node.document().descendants().find(|n| n.attribute("id") == Some(name.as_str())));
                if let Some(target) = target {
                    let place = place * Affine::translate((x("x"), y("y")));
                    if target.tag_name().name() == "symbol" { self.children(target, place, depth) } else { self.element(target, place, depth + 1) }
                }
                return;
            }
            "path" => path(node.attribute("d").unwrap_or_default()),
            "line" => vec![Curve::Line(P2::new(x("x1"), y("y1")), P2::new(x("x2"), y("y2")))],
            name @ ("polyline" | "polygon") => {
                let points: Vec<P2> = PointsParser::from(node.attribute("points").unwrap_or_default()).map(P2::from).collect();
                let back = (name == "polygon" && points.len() > 2).then(|| Curve::Line(points[points.len() - 1], points[0]));
                points.windows(2).map(|w| Curve::Line(w[0], w[1])).chain(back).collect()
            }
            "circle" => vec![Curve::circle(P2::new(x("cx"), y("cy")), r("r").unwrap_or(0.0))],
            "ellipse" => ellipse(P2::new(x("cx"), y("cy")), Vec2::new(x("rx"), y("ry")), 0.0, std::f64::consts::TAU, 0.0),
            "rect" => {
                let (rx, ry) = (length(node, "rx", w), length(node, "ry", h));
                let radii = Vec2::new(rx.or(ry).unwrap_or(0.0).min(x("width") / 2.0), ry.or(rx).unwrap_or(0.0).min(y("height") / 2.0));
                rectangle(P2::new(x("x"), y("y")), x("width"), y("height"), radii)
            }
            name @ ("text" | "image") => {
                self.skipped.push(name.into());
                return;
            }
            _ => return,
        };
        self.out.extend(curves.iter().flat_map(|c| c.moved(place)));
    }
}

/// A rectangle, with rounded corners if `radii` is not zero.
pub fn rectangle(corner: P2, w: f64, h: f64, radii: Vec2) -> Vec<Curve> {
    let (x0, y0, x1, y1) = (corner.x, corner.y, corner.x + w, corner.y + h);
    let at = |x: f64, y: f64| P2::new(x, y);
    let mut out = vec![
        Curve::Line(at(x0 + radii.x, y0), at(x1 - radii.x, y0)),
        Curve::Line(at(x1, y0 + radii.y), at(x1, y1 - radii.y)),
        Curve::Line(at(x1 - radii.x, y1), at(x0 + radii.x, y1)),
        Curve::Line(at(x0, y1 - radii.y), at(x0, y0 + radii.y)),
    ];
    if radii.x > 0.0 && radii.y > 0.0 {
        let quarter = std::f64::consts::FRAC_PI_2;
        let centres = [(x1 - radii.x, y0 + radii.y, -quarter), (x1 - radii.x, y1 - radii.y, 0.0), (x0 + radii.x, y1 - radii.y, quarter), (x0 + radii.x, y0 + radii.y, 2.0 * quarter)];
        out.extend(centres.iter().flat_map(|(x, y, start)| ellipse(at(*x, *y), radii, *start, quarter, 0.0)));
    }
    out
}

fn path(data: &str) -> Vec<Curve> {
    let mut out = Vec::new();
    let (mut here, mut start) = (P2::ZERO, P2::ZERO);
    // The last handle of a curve, which a smooth next one mirrors.
    let (mut cubic, mut quadratic) = (None, None);
    // A mistake ends the path there, as in a browser.
    for segment in PathParser::from(data).map_while(Result::ok) {
        let to = |abs: bool, x: f64, y: f64| if abs { P2::new(x, y) } else { here + Vec2::new(x, y) };
        let (old_cubic, old_quadratic) = (cubic.take(), quadratic.take());
        let mirrored = |handle: Option<P2>| handle.map_or(here, |h: P2| here + (here - h));
        let mut curve = |from: P2, a: P2, b: P2, end: P2| out.push(Curve::Smooth(PathSeg::Cubic(CubicBez::new(from, a, b, end))));
        let end = match segment {
            PathSegment::MoveTo { abs, x, y } => {
                start = to(abs, x, y);
                here = start;
                continue;
            }
            PathSegment::ClosePath { .. } => {
                if (here - start).hypot() > 0.0 {
                    out.push(Curve::Line(here, start));
                }
                start
            }
            PathSegment::LineTo { abs, x, y } => {
                let end = to(abs, x, y);
                out.push(Curve::Line(here, end));
                end
            }
            PathSegment::HorizontalLineTo { abs, x } => {
                let end = P2::new(if abs { x } else { here.x + x }, here.y);
                out.push(Curve::Line(here, end));
                end
            }
            PathSegment::VerticalLineTo { abs, y } => {
                let end = P2::new(here.x, if abs { y } else { here.y + y });
                out.push(Curve::Line(here, end));
                end
            }
            PathSegment::CurveTo { abs, x1, y1, x2, y2, x, y } => {
                let handle = to(abs, x2, y2);
                cubic = Some(handle);
                curve(here, to(abs, x1, y1), handle, to(abs, x, y));
                to(abs, x, y)
            }
            PathSegment::SmoothCurveTo { abs, x2, y2, x, y } => {
                let handle = to(abs, x2, y2);
                cubic = Some(handle);
                curve(here, mirrored(old_cubic), handle, to(abs, x, y));
                to(abs, x, y)
            }
            PathSegment::Quadratic { abs, x1, y1, x, y } => {
                let handle = to(abs, x1, y1);
                quadratic = Some(handle);
                out.push(Curve::Smooth(PathSeg::Quad(QuadBez::new(here, handle, to(abs, x, y)))));
                to(abs, x, y)
            }
            PathSegment::SmoothQuadratic { abs, x, y } => {
                let handle = mirrored(old_quadratic);
                quadratic = Some(handle);
                out.push(Curve::Smooth(PathSeg::Quad(QuadBez::new(here, handle, to(abs, x, y)))));
                to(abs, x, y)
            }
            PathSegment::EllipticalArc { abs, rx, ry, x_axis_rotation, large_arc, sweep, x, y } => {
                let end = to(abs, x, y);
                let arc = SvgArc { from: here, to: end, radii: Vec2::new(rx, ry), x_rotation: x_axis_rotation.to_radians(), large_arc, sweep };
                match Arc::from_svg_arc(&arc) {
                    Some(a) => out.extend(ellipse(a.center, a.radii, a.start_angle, a.sweep_angle, a.x_rotation)),
                    None => out.push(Curve::Line(here, end)),
                }
                end
            }
        };
        here = end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::flat::measure;
    use super::super::math::v3;
    use super::*;
    use std::f64::consts::PI;

    fn picture(size: &str, body: &str) -> super::super::flat::Outlines {
        let text = format!("<svg xmlns='http://www.w3.org/2000/svg' {size}>{body}</svg>");
        measure(&read(&text, &mut Vec::new()).unwrap()).unwrap()
    }

    const MM: &str = "width='100mm' height='50mm' viewBox='0 0 1000 500'";

    #[test]
    fn sizes_are_real_millimetres() {
        let m = picture(MM, "<rect x='100' y='100' width='600' height='300' rx='50'/>");
        assert!((m.min - v3(10.0, 10.0, 0.0)).len() < 1e-9 && (m.max - v3(70.0, 40.0, 0.0)).len() < 1e-9);
        assert!((m.lines.length - (100.0 + 40.0 + 10.0 * PI)).abs() < 1e-6 && m.bends.len() == 4);
        // Without a real size an inch is 96 units.
        let m = picture("", "<line x1='0' y1='0' x2='96' y2='0'/>");
        assert!((m.lines.length - 25.4).abs() < 1e-9);
    }

    #[test]
    fn all_ways_to_draw_a_circle_are_circles() {
        for body in [
            "<circle cx='300' cy='200' r='80'/>",
            "<path d='M 220 200 a 80 80 0 1 0 160 0 a 80 80 0 1 0 -160 0 z'/>",
            "<g transform='translate(300 200) rotate(30) scale(8)'><circle r='10'/></g>",
            "<defs><circle id='c' r='80'/></defs><use href='#c' x='300' y='200'/>",
        ] {
            let m = picture(MM, body);
            assert_eq!(m.rounds.len(), 1, "{body}");
            let round = &m.rounds[0];
            assert!((round.diameter - 16.0).abs() < 1e-6 && (round.centre - v3(30.0, 20.0, 0.0)).len() < 1e-6 && round.sides == 0, "{body} {round:?}");
        }
        // The usual four curves are not quite round, and it shows: 0.027 percent.
        let m = picture(MM, "<path d='M380 200 C380 244.18 344.18 280 300 280 S220 244.18 220 200 S255.82 120 300 120 S380 155.82 380 200Z'/>");
        assert!((m.rounds[0].roundness - 8.0 * 0.00027).abs() < 1e-4, "{:?}", m.rounds);
    }

    #[test]
    fn a_picture_that_uses_itself_ends() {
        let m = picture(MM, "<g id='a'><line x2='10' y2='0'/><use href='#a'/></g>");
        assert!(m.lines.length > 0.0);
    }
}
