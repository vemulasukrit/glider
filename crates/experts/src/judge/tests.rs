use serde_json::json;
use std::f64::consts::{PI, TAU};

use super::math::{P2, View, v3};
use super::stl::Soup;
use super::*;

/// The same number of points on a circle and on the edge of a rounded plate, at equal
/// angles, so that both can be joined by simple strips.
fn ring(r: f64, n: usize) -> Vec<P2> {
    (0..n).map(|i| P2::ZERO + kurbo::Vec2::from_angle(TAU * i as f64 / n as f64) * r).collect()
}

fn square(half: f64, corner: f64, n: usize) -> Vec<P2> {
    let per = n / 4;
    let mut out = Vec::new();
    for (q, (x, y)) in [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)].into_iter().enumerate() {
        for i in 0..per {
            let a = PI / 2.0 * (q as f64 + i as f64 / (per - 1) as f64);
            out.push(P2::new(x * (half - corner), y * (half - corner)) + kurbo::Vec2::from_angle(a) * corner);
        }
    }
    out
}

/// Joins two rows of points with triangles. `a` to the left of the walking direction is outside.
fn strip(a: &[V3], b: &[V3]) -> Vec<[V3; 3]> {
    let n = a.len();
    (0..n).flat_map(|i| [[a[i], a[(i + 1) % n], b[(i + 1) % n]], [a[i], b[(i + 1) % n], b[i]]]).collect()
}

fn at(row: &[P2], z: f64) -> Vec<V3> {
    row.iter().map(|p| v3(p.x, p.y, z)).collect()
}

/// A plate from 0 to `h` with a hole in the middle that starts at `floor`. 0 goes through.
fn plate(outer: &[P2], inner: &[P2], h: f64, floor: f64) -> Vec<[V3; 3]> {
    let (o0, o1, i0, i1) = (at(outer, 0.0), at(outer, h), at(inner, floor), at(inner, h));
    let mut out = strip(&o0, &o1);
    out.extend(strip(&o1, &i1));
    out.extend(strip(&i1, &i0));
    if floor == 0.0 {
        out.extend(strip(&i0, &o0));
    } else {
        let fan = |row: &[V3], z: f64, up: bool| {
            (0..row.len()).map(|i| if up { [v3(0.0, 0.0, z), row[i], row[(i + 1) % row.len()]] } else { [v3(0.0, 0.0, z), row[(i + 1) % row.len()], row[i]] }).collect::<Vec<_>>()
        };
        out.extend(fan(&i0, floor, true));
        out.extend(fan(&o0, 0.0, false));
    }
    out
}

/// As an STL file would hold it.
fn measured(triangles: &[[V3; 3]]) -> Part {
    let rough = |p: &V3| v3((p.x as f32).into(), (p.y as f32).into(), (p.z as f32).into());
    let triangles: Vec<[V3; 3]> = triangles.iter().map(|t| [rough(&t[0]), rough(&t[1]), rough(&t[2])]).collect();
    let grain = triangles.iter().flatten().fold(0.0f64, |m, p| m.max(p.reach())) * f64::from(f32::EPSILON);
    body(&Soup { triangles, grain })
}

fn checks(part: &Part, want: serde_json::Value) -> Vec<(bool, String)> {
    compare(part, &Want::read(&want).unwrap()).0.into_iter().map(|c| (c.is_right, c.text)).collect()
}

#[test]
fn a_plate_with_a_bore_is_measured() {
    let n = 256;
    let part = measured(&plate(&square(30.0, 5.0, n), &ring(11.25, n), 6.0, 0.0));
    let solid = part.solid.as_ref().unwrap();
    assert!(solid.is_closed && solid.bodies == 1 && solid.tunnels == Some(1), "{solid:?}");
    assert_eq!((part.rounds.len(), part.bends.len()), (1, 4), "{:?}", part.bends);
    let bore = &part.rounds[0];
    assert!(bore.is_hole && bore.is_through && bore.sides == n && (bore.diameter - 22.5).abs() < 1e-5 && bore.roundness < 1e-5, "{bore:?}");
    assert!((bore.flats - 22.5 * (PI / n as f64).cos()).abs() < 1e-5 && (bore.centre - v3(0.0, 0.0, 3.0)).len() < 1e-5);
    assert!(part.bends.iter().all(|b| (b.radius - 5.0).abs() < 1e-4 && !b.is_hollow && (b.degrees - 90.0).abs() < 0.01 && (b.length - 6.0).abs() < 1e-5));
    // Exactly the area between the two polygons.
    let (corner, bore) = ((n - 4) as f64, n as f64);
    let expected = 6.0 * (3600.0 - 100.0 + corner / 2.0 * 25.0 * (TAU / corner).sin() - bore / 2.0 * 11.25f64.powi(2) * (TAU / bore).sin());
    assert!((solid.volume - expected).abs() < 1e-3, "{} {expected}", solid.volume);
    let all = checks(&part, json!([{"size": [60, 60, 6], "wall": 6, "bodies": 1, "watertight": true, "through_holes": 1, "radius": 5, "count": 4}, {"hole": 22.5, "at": [0, 0], "through": true, "depth": 6}, {"gap": 60, "axis": "z"}]));
    assert_eq!(all.iter().filter(|c| !c.0).count(), 1, "{all:#?}");
    assert!(all.last().unwrap().1.contains("no parallel faces"));
}

#[test]
fn direction_does_not_matter() {
    for axis in [v3(1.0, 0.0, 0.0), v3(0.0, -1.0, 0.0), v3(0.4, -0.3, 0.7).unit().unwrap()] {
        let view = View::along(axis);
        let turned: Vec<[V3; 3]> = plate(&square(30.0, 5.0, 64), &ring(4.0, 64), 6.0, 0.0).iter().map(|t| t.map(|p| view.space(P2::new(p.x, p.y), p.z) + v3(100.0, 50.0, -20.0))).collect();
        let part = measured(&turned);
        assert_eq!((part.rounds.len(), part.bends.len()), (1, 4), "{axis:?}");
        let hole = &part.rounds[0];
        assert!((hole.diameter - 8.0).abs() < 1e-4 && hole.is_through && hole.axis.dot(axis).abs() > 0.999_999, "{hole:?}");
        let there = view.space(P2::ZERO, 3.0) + v3(100.0, 50.0, -20.0);
        let right = checks(&part, json!([{"hole": 8, "at": there.to_array(), "tol": 0.03}]));
        assert!(right[0].0, "{right:?}");
    }
}

#[test]
fn a_blind_hole_is_not_a_through_hole() {
    let part = measured(&plate(&square(20.0, 4.0, 128), &ring(3.0, 128), 10.0, 4.0));
    assert_eq!(part.solid.as_ref().unwrap().tunnels, Some(0));
    assert!(!part.rounds[0].is_through && (part.rounds[0].length - 6.0).abs() < 1e-5);
    let all = checks(&part, json!({"hole": 6, "at": [0, 0], "through": true, "depth": 6}));
    assert!(!all[0].0 && all[0].1.contains("does not go through (right: diameter 6"), "{}", all[0].1);
    assert!(checks(&part, json!({"wall": 4}))[0].0);
}

#[test]
fn a_hole_with_something_in_it_is_not_through() {
    let mut plugged = plate(&square(20.0, 4.0, 64), &ring(3.0, 64), 10.0, 0.0);
    plugged.extend(mesh::tests::a_box(v3(-1.0, -1.0, 4.0), v3(1.0, 1.0, 6.0)));
    let part = measured(&plugged);
    assert_eq!(part.solid.as_ref().unwrap().bodies, 2);
    assert!(part.rounds.iter().any(|r| r.is_hole && !r.is_through));
}

#[test]
fn a_pin_is_not_a_hole() {
    let mut pin = strip(&at(&ring(2.0, 48), 0.0), &at(&ring(2.0, 48), 9.0));
    for (z, turn) in [(0.0, true), (9.0, false)] {
        let row = at(&ring(2.0, 48), z);
        pin.extend((0..48).map(|i| (row[i], row[(i + 1) % 48])).map(|(a, b)| if turn { [v3(0.0, 0.0, z), b, a] } else { [v3(0.0, 0.0, z), a, b] }));
    }
    let part = measured(&pin);
    assert_eq!(part.rounds.len(), 1);
    assert!(!part.rounds[0].is_hole && part.solid.as_ref().unwrap().is_closed);
    assert!(checks(&part, json!({"pin": 4, "depth": 9}))[0].0);
    assert!(checks(&part, json!({"hole": 4, "at": [0, 0]}))[0].1.contains("no round hole at all"));
}

#[test]
fn walls_of_crooked_triangles_are_understood() {
    // The lower ring is turned by half a step, so no two corners lie above each other.
    let n = 96;
    let half: Vec<P2> = ring(8.0, n).iter().map(|p| kurbo::Affine::rotate(PI / n as f64) * *p).collect();
    let (o0, o1, i0, i1) = (at(&square(20.0, 4.0, n), 0.0), at(&square(20.0, 4.0, n), 6.0), at(&half, 0.0), at(&ring(8.0, n), 6.0));
    let part = measured(&[strip(&o0, &o1), strip(&o1, &i1), strip(&i1, &i0), strip(&i0, &o0)].concat());
    assert_eq!(part.rounds.len(), 1, "{:?}", part.rounds);
    let hole = &part.rounds[0];
    assert!(hole.is_hole && hole.is_through && (hole.diameter - 16.0).abs() < 1e-4 && hole.axis.z > 0.999_999_9, "{hole:?}");
    assert!(hole.flats < 16.0 && hole.flats > 15.9);
}

#[test]
fn coarse_and_oval_holes_are_refused_with_a_cure() {
    let coarse = measured(&plate(&square(30.0, 5.0, 32), &ring(11.25, 32), 6.0, 0.0));
    let all = checks(&coarse, json!({"hole": 22.5, "at": [0, 0], "tol": 0.05}));
    let needed = round::sides_needed(22.5, 0.05);
    assert!(!all[0].0 && all[0].1.contains(&format!("use at least {needed} sides")) && all[0].1.contains("(right: diameter 22.5"), "{}", all[0].1);
    let oval: Vec<P2> = ring(1.7, 128).iter().map(|p| P2::new(p.x, p.y * 1.04)).collect();
    let part = measured(&plate(&square(10.0, 2.0, 128), &oval, 3.0, 0.0));
    let all = checks(&part, json!({"hole": 3.4, "at": [0, 0], "tol": 0.1, "round": 0.02}));
    assert!(!all[0].0 && all[0].1.contains("out of round by +68 µm"), "{}", all[0].1);
}

#[test]
fn errors_say_which_and_how_much() {
    let shifted: Vec<P2> = ring(1.65, 128).iter().map(|p| *p + kurbo::Vec2::new(0.2, 0.0)).collect();
    let part = measured(&plate(&square(30.0, 5.0, 128), &shifted, 6.0, 0.0));
    let all = checks(&part, json!([{"hole": 3.4, "at": [30, 30], "from": "corner"}, {"hole": 3.4, "count": 1}, {"hole": 9, "at": [10, 10]}, {"size": [60, 61]}]));
    assert_eq!(all.iter().map(|c| c.0).collect::<Vec<_>>(), [false, false, false, true, false], "{all:#?}");
    assert!(all[0].1.contains("diameter 3.3 (-100 µm)") && all[0].1.contains("200 µm off its place (+200 µm, 0 µm, 0 µm)"), "{}", all[0].1);
    assert!(all[1].1.contains("wanted 1, found 0. Close, but not right"), "{}", all[1].1);
    assert!(all[4].1.contains("size y: wanted 61 ±0.05, is 60 (-1 mm)"), "{}", all[4].1);
    let text = verdict(&part, &Want::read(&json!({"hole": 5, "at": [0, 0]})).unwrap());
    assert!(text.starts_with("WRONG: 1 of 1 checks failed.\n- WRONG hole ⌀5") && text.contains("Measured:"), "{text}");
}

#[test]
fn a_check_that_cannot_be_read_is_an_error_and_never_a_pass() {
    let error = |v: serde_json::Value| Want::read(&v).unwrap_err();
    assert!(error(json!([{"diam": 3}])).contains("no check called `diam`"));
    assert!(error(json!([{"tol": 3}])).contains("Nothing to check"));
    assert!(error(json!({"hole": "wide"})).contains("above zero"));
    assert!(error(json!({"size": 5})).contains("[60,60,6]"));
    assert!(error(json!("[{")).contains("not valid JSON"));
    // Words that no check looks at would look like a pass.
    assert!(error(json!({"size": [1, 2, 3], "through": true})).contains("`through` does not belong"));
    assert!(error(json!({"hole": 3, "axis": "x"})).contains("`axis` does not belong"));
    assert!(error(json!({"hole": 3, "at": [[0, 0], [5, 0]], "count": 4})).contains("names 2 places"));
    assert_eq!(Want::read(&json!("[{\"size\":[1,2,3]}]")).unwrap().len(), 1);
    // A number that this kind of file cannot give is a failed check too.
    let drawing = Part { lines: Some(Lines::default()), ..Part::default() };
    assert!(checks(&drawing, json!({"volume": 5, "min_wall": 1, "bodies": 1})).iter().all(|c| !c.0));
}

#[test]
fn boards_are_measured_from_their_file() {
    let part = circuit(
        r#"(kicad_pcb (layers (0 "F.Cu" signal)) (gr_circle (center 50 50) (end 60 50) (layer "Edge.Cuts"))
        (footprint "H" (at 50 45) (pad "" np_thru_hole circle (at 0 0) (size 3.2 3.2) (drill 3.2))))"#,
    )
    .unwrap();
    let all = checks(&part, json!([{"size": [20, 20]}, {"hole": 3.2, "at": [10, 5], "from": "corner"}, {"through_holes": 1}]));
    assert!(all.iter().all(|c| c.0), "{all:?}");
    assert!(circuit("(kicad_pcb)").err().unwrap().contains("Edge.Cuts"));
}
