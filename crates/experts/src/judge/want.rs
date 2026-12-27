//! The wanted numbers, and the comparison with what was measured.

use serde_json::{Map, Value};

use super::holes::Round;
use super::math::{V3, v3};
use super::round::sides_needed;
use super::words::{mm, off, round as describe, summary};
use super::{Part, Wall};

/// Used when nobody says how exact it has to be. The answer always names it.
const USUAL: f64 = 0.05;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum From {
    /// The zero point of the file.
    #[default]
    File,
    Centre,
    /// The lowest corner of the part.
    Corner,
}

/// One thing that has to be right.
#[derive(Clone, Debug)]
pub struct Want {
    what: What,
    /// The most it may be off, in millimetres (or in the unit of the thing).
    tolerance: Option<f64>,
    count: Option<usize>,
}

#[derive(Clone, Debug)]
enum What {
    Size(Vec<f64>),
    Volume(f64),
    Area(f64),
    Length(f64),
    Watertight(bool),
    Bodies(usize),
    ThroughHoles(usize),
    Closed(usize),
    Round { is_hole: bool, diameter: f64, at: Vec<Vec<f64>>, from: From, through: Option<bool>, depth: Option<f64>, round: Option<f64> },
    Radius(f64),
    Wall { distance: f64, axis: Option<usize>, is_gap: bool },
    MinWall(f64),
}

/// The result for one wanted number.
#[derive(Clone, Debug)]
pub struct Check {
    pub is_right: bool,
    pub text: String,
    /// How far the worst number is off, in millimetres or in the unit of the thing.
    pub off: f64,
}

const NAMES: &str = "size, volume, area, length, watertight, bodies, through_holes, outlines, hole, pin, radius, wall, gap, min_wall; \
                     with them: at, from, through, depth, round, count, axis, tol";

impl Want {
    /// Reads `[{"size":[60,60,6]},{"hole":3.4,"at":[[15.5,15.5]],"tol":0.05}]`. An unknown
    /// word is an error: a check that is silently left out would look like a pass.
    pub fn read(value: &Value) -> Result<Vec<Want>, String> {
        match value {
            Value::Null => Ok(Vec::new()),
            Value::String(text) => Want::read(&serde_json::from_str(text).map_err(|e| format!("`want` is not valid JSON: {e}."))?),
            Value::Array(list) => list.iter().map(Want::read).collect::<Result<Vec<_>, _>>().map(|l| l.concat()),
            Value::Object(map) => Want::from_map(map),
            other => Err(format!("`want` is a list like [{{\"size\":[60,60,6]}}], not {other}.")),
        }
    }

    fn from_map(map: &Map<String, Value>) -> Result<Vec<Want>, String> {
        let number = |name: &str| map.get(name).map(|v| positive(name, v)).transpose();
        let count = |name: &str, v: &Value| v.as_u64().map(|n| n as usize).ok_or(format!("`{name}` must be a whole number, not {v}."));
        let flag = |name: &str, v: &Value| v.as_bool().ok_or(format!("`{name}` must be true or false, not {v}."));
        let tolerance = number("tol")?;
        let amount = map.get("count").map(|v| count("count", v)).transpose()?;
        let mut out = Vec::new();
        for (name, value) in map {
            let what = match name.as_str() {
                "size" => What::Size(list(name, value)?),
                "volume" => What::Volume(positive(name, value)?),
                "area" => What::Area(positive(name, value)?),
                "length" => What::Length(positive(name, value)?),
                "watertight" => What::Watertight(flag(name, value)?),
                "bodies" => What::Bodies(count(name, value)?),
                "through_holes" => What::ThroughHoles(count(name, value)?),
                "outlines" => What::Closed(count(name, value)?),
                "hole" | "pin" => What::Round {
                    is_hole: name == "hole",
                    diameter: positive(name, value)?,
                    at: map.get("at").map(places).transpose()?.unwrap_or_default(),
                    from: from(map.get("from"))?,
                    through: map.get("through").map(|v| flag("through", v)).transpose()?,
                    depth: number("depth")?,
                    round: number("round")?,
                },
                "radius" => What::Radius(positive(name, value)?),
                "wall" | "gap" => What::Wall { distance: positive(name, value)?, axis: map.get("axis").map(axis).transpose()?, is_gap: name == "gap" },
                "min_wall" => What::MinWall(positive(name, value)?),
                "at" | "from" | "through" | "depth" | "round" | "count" | "axis" | "tol" => continue,
                other => return Err(format!("There is no check called `{other}`. There are: {NAMES}.")),
            };
            out.push(Want { what, tolerance, count: amount });
        }
        // A word that nothing here looks at would look like a passed check as well.
        let uses = |fits: fn(&What) -> bool| out.iter().any(|w: &Want| fits(&w.what));
        for (name, is_used) in [
            ("at", uses(|w| matches!(w, What::Round { .. }))),
            ("from", uses(|w| matches!(w, What::Round { .. }))),
            ("through", uses(|w| matches!(w, What::Round { .. }))),
            ("depth", uses(|w| matches!(w, What::Round { .. }))),
            ("round", uses(|w| matches!(w, What::Round { .. }))),
            ("count", uses(|w| matches!(w, What::Round { .. } | What::Radius(_)))),
            ("axis", uses(|w| matches!(w, What::Wall { .. }))),
        ] {
            if map.contains_key(name) && !is_used && !out.is_empty() {
                return Err(format!("`{name}` does not belong to anything in {}. at, from, through, depth and round go with hole or pin, count with hole, pin or radius, axis with wall or gap.", Value::Object(map.clone())));
            }
        }
        let places = out.iter().find_map(|w| if let What::Round { at, .. } = &w.what { Some(at.len()) } else { None }).unwrap_or(0);
        if let Some(amount) = amount.filter(|n| places > 0 && *n != places) {
            return Err(format!("`count` says {amount}, but `at` names {places} places. Name every place, or leave out one of the two."));
        }
        if out.is_empty() {
            return Err(format!("Nothing to check in {}. There are: {NAMES}.", Value::Object(map.clone())));
        }
        Ok(out)
    }
}

fn positive(name: &str, value: &Value) -> Result<f64, String> {
    let number = value.as_f64().or_else(|| value.as_str()?.trim().parse().ok());
    number.filter(|n| *n > 0.0 && n.is_finite()).ok_or(format!("`{name}` must be a number above zero, not {value}."))
}

fn list(name: &str, value: &Value) -> Result<Vec<f64>, String> {
    let numbers: Option<Vec<f64>> = value.as_array().and_then(|l| l.iter().map(Value::as_f64).collect());
    numbers.filter(|l| (2..=3).contains(&l.len())).ok_or(format!("`{name}` must be two or three numbers like [60,60,6], not {value}."))
}

/// One place, or a list of them.
fn places(value: &Value) -> Result<Vec<Vec<f64>>, String> {
    match value.as_array() {
        Some(all) if all.first().is_some_and(Value::is_array) => all.iter().map(|p| list("at", p)).collect(),
        _ => Ok(vec![list("at", value)?]),
    }
}

fn from(value: Option<&Value>) -> Result<From, String> {
    match value.map(|v| v.as_str().unwrap_or_default()) {
        None | Some("file" | "zero" | "origin") => Ok(From::File),
        Some("centre" | "center" | "middle") => Ok(From::Centre),
        Some("corner") => Ok(From::Corner),
        _ => Err("`from` must be \"file\", \"centre\" or \"corner\".".into()),
    }
}

fn axis(value: &Value) -> Result<usize, String> {
    match value.as_str() {
        Some("x") => Ok(0),
        Some("y") => Ok(1),
        Some("z") => Ok(2),
        _ => Err("`axis` must be \"x\", \"y\" or \"z\".".into()),
    }
}

/// Checks every wanted number. The second list names round things that nobody asked for.
pub fn compare(part: &Part, wants: &[Want]) -> (Vec<Check>, Vec<String>) {
    let mut judge = Judge { part, asked: vec![false; part.rounds.len()] };
    let checks: Vec<Check> = wants.iter().flat_map(|w| judge.check(w)).collect();
    let asks = |hole: bool| wants.iter().any(|w| matches!(w.what, What::Round { is_hole, .. } if is_hole == hole));
    let extra = part.rounds.iter().zip(&judge.asked).filter(|(r, asked)| !**asked && asks(r.is_hole));
    (checks, extra.map(|(r, _)| describe(r, part.solid.is_some())).collect())
}

/// The answer for a model: first what is wrong, then what is right.
pub fn verdict(part: &Part, wants: &[Want]) -> String {
    let (checks, extra) = compare(part, wants);
    let wrong = checks.iter().filter(|c| !c.is_right).count();
    let mut out = vec![match (checks.len(), wrong) {
        (0, _) => String::new(),
        (n, 0) => format!("RIGHT: all {n} checks passed."),
        (n, _) => format!("WRONG: {wrong} of {n} checks failed."),
    }];
    out.extend(checks.iter().filter(|c| !c.is_right).map(|c| format!("- WRONG {}", c.text)));
    out.extend(checks.iter().filter(|c| c.is_right).map(|c| format!("- ok {}", c.text)));
    if !extra.is_empty() {
        let shown: Vec<String> = extra.iter().take(12).cloned().collect();
        out.push(format!("Not asked for, but there ({}): {}", extra.len(), shown.join("; ")));
    }
    // With every number right, only the notes add something.
    out.push(if checks.is_empty() || wrong > 0 { format!("Measured:\n{}", summary(part)) } else { part.notes.join("\n") });
    out.retain(|line| !line.is_empty());
    out.join("\n")
}

struct Judge<'a> {
    part: &'a Part,
    /// Which round things some check has asked for.
    asked: Vec<bool>,
}

/// One number against another.
fn number(name: &str, wanted: f64, got: f64, tolerance: f64) -> Check {
    let off_by = got - wanted;
    let is_right = off_by.abs() <= tolerance;
    Check { is_right, text: format!("{name}: wanted {} ±{}, is {} ({})", mm(wanted), mm(tolerance), mm(got), off(off_by)), off: off_by }
}

/// For areas and volumes, where micrometres make no sense.
fn amount(name: &str, unit: &str, wanted: f64, got: f64, tolerance: f64) -> Check {
    let off_by = got - wanted;
    let share = off_by / wanted * 100.0;
    Check { is_right: off_by.abs() <= tolerance, text: format!("{name}: wanted {} ±{}, is {} {unit} ({share:+.3} %)", mm(wanted), mm(tolerance), mm(got)), off: off_by }
}

fn exact(name: &str, wanted: usize, got: Option<i64>) -> Check {
    let is = got.map_or("unknown, because the surface is not closed".into(), |g| g.to_string());
    let off = got.map_or(f64::INFINITY, |g| g as f64 - wanted as f64);
    Check { is_right: off == 0.0, text: format!("{name}: wanted {wanted}, is {is}"), off }
}

fn missing(text: String) -> Check {
    Check { is_right: false, text, off: f64::INFINITY }
}

impl Judge<'_> {
    fn check(&mut self, want: &Want) -> Vec<Check> {
        let part = self.part;
        let tolerance = want.tolerance.unwrap_or(USUAL);
        // Half a percent, if nobody says better.
        let share = |whole: f64| want.tolerance.unwrap_or(whole * 0.005);
        let only = |kind: &str| missing(format!("{kind} cannot be measured in this kind of file"));
        match &want.what {
            What::Size(size) => {
                let names = ["size x", "size y", "size z"];
                size.iter().zip(part.size().to_array()).zip(names).map(|((w, got), name)| number(name, *w, got, tolerance)).collect()
            }
            What::Volume(v) => vec![part.solid.as_ref().map_or_else(|| only("volume"), |s| amount("volume", "mm³", *v, s.volume, share(*v)))],
            What::Area(a) => {
                let got = part.solid.as_ref().map(|s| s.area).or(part.lines.as_ref().map(|l| l.area));
                vec![got.map_or_else(|| only("area"), |got| amount("area", "mm²", *a, got, share(*a)))]
            }
            What::Length(l) => vec![part.lines.as_ref().map_or_else(|| only("length"), |lines| number("length of all lines", *l, lines.length, tolerance))],
            What::Watertight(w) => vec![part.solid.as_ref().map_or_else(|| only("watertight"), |s| {
                Check { is_right: s.is_closed == *w, text: format!("watertight: wanted {w}, is {}", s.is_closed), off: f64::from(u8::from(s.is_closed != *w)) }
            })],
            What::Bodies(n) => vec![part.solid.as_ref().map_or_else(|| only("bodies"), |s| exact("bodies", *n, Some(s.bodies as i64)))],
            What::ThroughHoles(n) => {
                let through = part.rounds.iter().filter(|r| r.is_hole && r.is_through).count() as i64;
                vec![exact("ways through the part", *n, part.solid.as_ref().map_or(Some(through), |s| s.tunnels))]
            }
            What::Closed(n) => vec![part.lines.as_ref().map_or_else(|| only("outlines"), |l| exact("closed outlines", *n, Some(l.closed as i64)))],
            What::Round { is_hole, at, .. } => {
                let found: Vec<Check> = if at.is_empty() { vec![self.anywhere(want, *is_hole, tolerance)] } else { at.iter().map(|p| self.placed(want, p, tolerance)).collect() };
                found
            }
            What::Radius(r) => vec![self.radius(*r, tolerance, want.count)],
            What::Wall { distance, axis, is_gap } => vec![self.wall(*distance, *axis, *is_gap, tolerance)],
            What::MinWall(least) => vec![match part.walls.thinnest {
                Some(t) => Check { is_right: t >= least - want.tolerance.unwrap_or(0.0), text: format!("thinnest place: wanted at least {}, is {}", mm(*least), mm(t)), off: (t - least).min(0.0) },
                None => only("the thinnest place"),
            }],
        }
    }

    /// Everything that is asked about one hole or pin, without its place.
    fn details(&self, want: &Want, round: &Round, tolerance: f64) -> (Vec<String>, Vec<String>, f64) {
        let What::Round { diameter, through, depth, round: roundness, .. } = &want.what else { return Default::default() };
        let (mut good, mut bad, mut worst) = (Vec::new(), Vec::new(), 0.0f64);
        let mut note = |is_right: bool, text: String, by: f64| {
            if is_right { good.push(text) } else { bad.push(text) }
            if by.abs() > worst.abs() {
                worst = by;
            }
        };
        let by = round.diameter - diameter;
        note(by.abs() <= tolerance, format!("diameter {} ({})", mm(round.diameter), off(by)), by);
        // In a triangle file the wall between two corners cuts into the hole. That is a
        // real error of the finished part, so it has to be inside the tolerance as well.
        let lost = round.flats - diameter;
        if round.sides > 0 {
            let is_right = lost.abs() <= tolerance;
            let cure = if is_right || by.abs() > tolerance { String::new() } else { format!(": use at least {} sides", sides_needed(*diameter, tolerance)) };
            note(is_right, format!("{} between its {} flat sides ({}){cure}", mm(round.flats), round.sides, off(lost)), lost);
        }
        let limit = roundness.unwrap_or(tolerance);
        if roundness.is_some() || round.roundness > limit {
            note(round.roundness <= limit, format!("out of round by {}", off(round.roundness)), round.roundness);
        }
        if let Some(through) = through {
            note(round.is_through == *through, if round.is_through { "goes through".into() } else { "does not go through".into() }, 0.0);
        }
        if let Some(depth) = depth {
            let by = round.length - depth;
            note(by.abs() <= tolerance, format!("depth {} ({})", mm(round.length), off(by)), by);
        }
        (good, bad, worst)
    }

    fn rounds(&self, is_hole: bool) -> impl Iterator<Item = (usize, &Round)> {
        self.part.rounds.iter().enumerate().filter(move |(_, r)| r.is_hole == is_hole)
    }

    fn placed(&mut self, want: &Want, at: &[f64], tolerance: f64) -> Check {
        let What::Round { is_hole, diameter, from, .. } = &want.what else { return missing(String::new()) };
        let name = format!("{} ⌀{} at {}", if *is_hole { "hole" } else { "pin" }, mm(*diameter), at.iter().map(|n| mm(*n)).collect::<Vec<_>>().join(", "));
        let zero = match from {
            From::File => V3::default(),
            From::Centre => (self.part.min + self.part.max) * 0.5,
            From::Corner => self.part.min,
        };
        let near = self.rounds(*is_hole).map(|(i, r)| (i, miss(r, at, zero))).min_by(|(i, a), (j, b)| {
            // A hole of the wrong size at the right place is meant more likely than the reverse.
            let score = |i: usize, miss: &V3| miss.len() + 0.5 * (self.part.rounds[i].diameter - diameter).abs();
            score(*i, a).total_cmp(&score(*j, b))
        });
        let Some((i, miss)) = near else { return missing(format!("{name}: there is no round {} at all", if *is_hole { "hole" } else { "pin" })) };
        let round = &self.part.rounds[i];
        if miss.len() > (diameter * 2.0).max(tolerance * 20.0) {
            return missing(format!("{name}: nothing there. The nearest is {}", describe(round, self.part.solid.is_some())));
        }
        self.asked[i] = true;
        let (mut good, mut bad, mut worst) = self.details(want, round, tolerance);
        let by = miss.len();
        let text = if by < 5e-5 { "exactly in place".into() } else { format!("{} off its place ({})", off(by).trim_start_matches('+'), miss.to_array().map(off).join(", ")) };
        if by <= tolerance { good.push(text) } else { bad.push(text) }
        if by > worst.abs() {
            worst = by;
        }
        finish(&name, tolerance, bad, good, worst)
    }

    /// Without a place, everything that fits counts, and near misses are named.
    fn anywhere(&mut self, want: &Want, is_hole: bool, tolerance: f64) -> Check {
        let What::Round { diameter, .. } = &want.what else { return missing(String::new()) };
        let kind = if is_hole { "hole" } else { "pin" };
        let name = format!("{kind} ⌀{}", mm(*diameter));
        let like: Vec<(usize, &Round)> = self.rounds(is_hole).filter(|(_, r)| (r.diameter - diameter).abs() <= (0.1 * diameter).max(tolerance * 4.0)).collect();
        let mut fitting = Vec::new();
        let (mut first_bad, mut worst) = (None, 0.0f64);
        for (i, round) in like {
            let (_, bad, off) = self.details(want, round, tolerance);
            if off.abs() > worst.abs() {
                worst = off;
            }
            if bad.is_empty() {
                fitting.push(i);
            } else {
                first_bad.get_or_insert_with(|| format!("{}: {}", describe(round, self.part.solid.is_some()), bad.join(", ")));
            }
        }
        fitting.iter().for_each(|i| self.asked[*i] = true);
        let n = fitting.len();
        let is_right = want.count.map_or(n > 0, |c| c == n);
        let wanted = want.count.map_or("at least 1".into(), |c| c.to_string());
        let miss = first_bad.map_or(String::new(), |b| format!(". Close, but not right: {b}"));
        let off = if is_right { worst } else if worst == 0.0 { f64::INFINITY } else { worst };
        Check { is_right, text: format!("{name} ±{}: wanted {wanted}, found {n}{miss}", mm(tolerance)), off }
    }

    fn radius(&self, wanted: f64, tolerance: f64, count: Option<usize>) -> Check {
        let name = format!("radius {} ±{}", mm(wanted), mm(tolerance));
        let nearest = self.part.bends.iter().min_by(|a, b| (a.radius - wanted).abs().total_cmp(&(b.radius - wanted).abs()));
        let Some(nearest) = nearest else { return missing(format!("{name}: there are no rounded edges or corners (at least 3 sides each)")) };
        let fits = |b: &&super::Bend| (b.radius - wanted).abs() <= tolerance && (b.flats - wanted).abs() <= tolerance;
        let n = self.part.bends.iter().filter(fits).count();
        let is_right = count.map_or(n > 0, |c| c == n);
        let flat = if nearest.sides > 0 { format!(", {} at its {} flat sides ({})", mm(nearest.flats), nearest.sides, off(nearest.flats - wanted)) } else { String::new() };
        let asked = count.map_or(String::new(), |c| format!(" of {c}"));
        let text = format!("{name}: found {n}{asked}. The nearest is {} ({}){flat}", mm(nearest.radius), off(nearest.radius - wanted));
        let by = [nearest.radius - wanted, nearest.flats - wanted].into_iter().max_by(|a, b| a.abs().total_cmp(&b.abs())).unwrap_or(0.0);
        Check { is_right, text, off: by }
    }

    fn wall(&self, wanted: f64, axis: Option<usize>, is_gap: bool, tolerance: f64) -> Check {
        let (kind, list) = if is_gap { ("gap", &self.part.walls.gaps) } else { ("wall", &self.part.walls.walls) };
        let along = |w: &&Wall| axis.is_none_or(|a| w.normal.to_array()[a].abs() > 0.999);
        let nearest = list.iter().filter(along).min_by(|a, b| (a.thickness - wanted).abs().total_cmp(&(b.thickness - wanted).abs()));
        match nearest {
            Some(w) => number(kind, wanted, w.thickness, tolerance),
            None => missing(format!("{kind} {}: there are no parallel faces like that", mm(wanted))),
        }
    }
}

/// How far the axis is from the wanted place. Two numbers count in the plane across the
/// hole, three in space.
fn miss(round: &Round, at: &[f64], zero: V3) -> V3 {
    let main = round.axis.main_axis();
    let centre = (round.centre - zero).to_array();
    let point = match at {
        [x, y, z] => v3(*x, *y, *z),
        _ => {
            let mut given = at.iter();
            let mut p = centre;
            (0..3).filter(|i| *i != main).for_each(|i| p[i] = given.next().copied().unwrap_or(0.0));
            v3(p[0], p[1], p[2])
        }
    };
    let away = (round.centre - zero) - point;
    away - round.axis * away.dot(round.axis)
}

fn finish(name: &str, tolerance: f64, bad: Vec<String>, good: Vec<String>, off: f64) -> Check {
    let is_right = bad.is_empty();
    // What is wrong comes first, and what is right with the same hole is worth knowing too.
    let all = if is_right { good.join(", ") } else if good.is_empty() { bad.join(", ") } else { format!("{} (right: {})", bad.join(", "), good.join(", ")) };
    Check { is_right, text: format!("{name} ±{}: {all}", mm(tolerance)), off }
}
