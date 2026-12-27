//! From rows of words to a scene: builds the tree of groups, then walks it and
//! puts every shape, copy and mirror image in its place.

use crate::animals;
use crate::letters;
use crate::math::{Dice, Place, Turn, V3, linear, v};
use crate::people;
use crate::props;
use crate::scene::*;
use crate::solid;
use crate::words::{AXIS, Args, INK, Known, Row, args, rows};

/// One branch of the text.
pub enum Node {
    Group { name: String, how: Args, kids: Vec<Node> },
    Copy { name: String, how: Args },
    Part { name: String, stuff: Box<Stuff> },
    Text(Args),
    Shape { kind: &'static str, cut: bool, how: Args },
    Tint(Args),
    Comb(Args),
    Trim(Args),
    Folds(Args),
    Eye(Args),
    Nose(Args),
    Line(Args, bool),
    Crease(Args),
    Whiskers(Args),
    Smoke(Args),
    Lamp(Args),
}

const PLACE: &Known = &[("at", 3), ("turn", 1), ("tilt", 1), ("roll", 1), ("size", 1), ("mirror", 0), ("times", 1), ("step", 3), ("ring", 1), ("axis", AXIS)];
/// A copy may also be strewn over an area.
const COPY: &Known = &[
    ("at", 3), ("turn", 1), ("tilt", 1), ("roll", 1), ("size", 2), ("mirror", 0), ("times", 1), ("step", 3), ("ring", 1), ("axis", AXIS), ("count", 1), ("area", 4),
];
const WINDOW: &Known = &[
    ("at", 3), ("turn", 1), ("tilt", 1), ("roll", 1), ("mirror", 0), ("times", 1), ("step", 3), ("face", 3), ("panes", 2), ("frame", INK), ("power", 1), ("size", 2),
    ("inside", 0), ("shop", 0), ("room", 0), ("dark", 0), ("home", 0),
];
const SHAPE: &Known = &[
    ("at", 3), ("r", 3), ("size", 3), ("turn", 1), ("tilt", 1), ("roll", 1), ("mirror", 0), ("times", 1), ("step", 3), ("ring", 1), ("axis", AXIS),
    ("blend", 1), ("round", 1), ("face", 3), ("cup", 1), ("thick", 1), ("smoothed", 0), ("folds", 1), ("square", 1),
];
const STUFF: &Known = &[
    ("long", 1), ("fluff", 1), ("curl", 1), ("gloss", 1), ("wet", 1), ("rust", 1), ("grain", 1), ("bump", 1), ("lumpy", 2), ("glow", 1), ("comb", 3),
    ("soft", 1), ("rough", 1), ("power", 1),
];
const WHERE: &Known = &[
    ("below", 1), ("above", 1), ("left", 1), ("right", 1), ("front", 1), ("behind", 1), ("near", 4), ("along", 2), ("up", 1), ("under", 1),
    ("patches", 2), ("spots", 2), ("stripes", 1), ("bands", 1), ("cracks", 1), ("edges", 0), ("hollows", 0), ("soft", 1), ("strength", 1),
    ("mirror", 0), ("axis", AXIS), ("from", 3),
];
const EYE: &Known = &[
    ("at", 3), ("r", 1), ("iris", INK + 1), ("look", 3), ("face", 3), ("lid", INK + 1), ("closed", 0), ("slit", 0), ("round", 0), ("white", INK),
    ("mirror", 0), ("turn", 1), ("tilt", 1), ("roll", 1), ("size", 1), ("pupil", 0), ("blend", 1),
];
const LINE: &Known = &[
    ("w", 1), ("to", 1), ("free", 0), ("alpha", 1), ("full", 1), ("droop", 1), ("high", 1), ("face", 3), ("way", 3), ("hang", 1), ("glow", 0), ("lips", INK), ("turn", 1), ("count", 1), ("at", 3), ("mirror", 0), ("long", 1), ("comb", 3), ("thick", 1), ("power", 1), ("size", 1), ("r", 1), ("times", 1),
    ("step", 3), ("ring", 1), ("axis", AXIS), ("soft", 1),
];

/// Reads a text. The warnings name what was skipped, in as few lines as possible.
pub fn read(text: &str) -> Result<(Scene, Vec<String>), String> {
    let (rows, flat) = rows(text);
    let mut b = Builder::new(flat);
    // What was not said is chosen by the kind of subject; every row of the text comes after it.
    for r in crate::words::rows(&usual(&rows)).0 {
        b.whole(&r);
    }
    (b.on_ground, b.skipped, b.notes) = (false, vec![], vec![]);
    let tree = grow(&mut b, &rows);
    if b.known == 0 && b.scene.flat.is_empty() {
        return Err("there is no scene in this text".into());
    }
    let mut w = Walk { scene: b.scene, tree: &tree, steps: 0, shapes: 0, notes: b.notes };
    let mut ctx = Ctx { world: Place::HOME, rel: Place::HOME, part: None, deep: 0 };
    w.list(&tree, &mut ctx);
    let (mut scene, mut notes) = (w.scene, w.notes);
    drop_empty(&mut scene);
    notes.sort();
    notes.dedup();
    if !b.skipped.is_empty() {
        b.skipped.truncate(24);
        notes.push(format!("skipped: {}", b.skipped.join(", ")));
    }
    Ok((scene, notes))
}

/// Good light, a good place for the camera and a quiet background for a text that says nothing about them.
fn usual(rows: &[Row]) -> String {
    let has = |names: &[&str]| rows.iter().any(|r| names.contains(&r.name.as_str()));
    let word = |r: &Row, w: &[&str]| r.rest.iter().any(|t| matches!(t, crate::words::Tok::Word(x) if w.contains(&x.as_str())));
    let furniture = |r: &Row| props::is(&r.name) && !lies_flat(r);
    let animal = rows.iter().any(|r| r.name == "animal" || (r.name != "bird" && animals::kin(&r.name).is_some()));
    let people = rows.iter().filter(|r| matches!(r.name.as_str(), "person" | "human")).count() + 6 * usize::from(has(&["people", "crowd"]));
    let face = has(&["face", "head", "portrait"]);
    let room = has(&["room"]);
    let made = animal || face || people > 0 || rows.iter().any(furniture);
    if !made {
        return String::new();
    }
    let mut t = String::new();
    let mut add = |s: &str| {
        t.push_str(s);
        t.push('\n');
    };
    let light = has(&["time", "hour", "sky", "backdrop", "background", "moon"]);
    if room {
        let left = !rows.iter().any(|r| r.name == "room" && word(r, &["right"]));
        let night = rows.iter().any(|r| r.name == "room" && word(r, &["night"]));
        add(if night { "time night\nbackdrop #3a332c #17120e" } else { "time day\nbackdrop #8a7d6b #4a4036" });
        add(if left { "camera turn 24 up 9 lens 34 fill .86\nsun side -74 up 30 soft 2.2" } else { "camera turn -24 up 9 lens 34 fill .86\nsun side 74 up 30 soft 2.2" });
        return t;
    }
    if face && people == 0 && !animal {
        add("picture 4:5\ncamera look face fill .60 lens 20 up 1\nsun side -46 up 36 soft 1.6");
        if !light && !has(&["ground", "floor", "snow", "hills", "trees", "forest"]) {
            add("backdrop #6d655b #26221f");
        }
        return t;
    }
    if !light {
        add("time golden");
    }
    add(if people > 4 { "camera up 7 lens 34 fill .92" } else if people > 0 { "camera up 6 lens 26 fill .80" } else { "camera up 7 lens 26 fill .76" });
    add(if light { "sun side -52" } else { "sun side -52 up 24" });
    if !has(&["ground", "floor", "water", "sea", "lake", "backdrop", "background"]) && !rows.iter().any(lies_flat) {
        add(if has(&["house", "stall", "crowd", "people"]) { "ground stone" } else { "ground grass" });
    }
    t
}

/// `table #hex` alone is the wood on which a still life stands; with a place or a size it is furniture.
fn lies_flat(r: &Row) -> bool {
    r.name == "table" && !r.rest.iter().any(|t| matches!(t, crate::words::Tok::Word(w) if matches!(w.as_str(), "at" | "round" | "w" | "d" | "high" | "cloth" | "turn")))
}

/// A part needs at least one solid shape, and must stand somewhere sensible.
/// The groups learn the new numbers of the parts that stay.
fn drop_empty(scene: &mut Scene) {
    let sane = |p: &Place| p.at.len() < 1e6 && p.size > 1e-5 && p.size < 1e5;
    let keep: Vec<bool> = scene.parts.iter().map(|p| p.shapes.iter().any(|s| !s.cut) && sane(&p.place)).collect();
    let now = |i: usize| keep[..i.min(keep.len())].iter().filter(|k| **k).count();
    for g in scene.groups.iter_mut().chain(&mut scene.made) {
        g.1 = now(g.1.start)..now(g.1.end);
    }
    let mut kept = keep.iter();
    scene.parts.retain(|_| kept.next().is_some_and(|k| *k));
}

/// Reads one of our own small texts, such as the parts of a face, into nodes.
fn sprout(text: &str) -> Vec<Node> {
    grow(&mut Builder::new(vec![]), &rows(text).0)
}

/// Builds the tree of groups from the rows.
fn grow(b: &mut Builder, rows: &[Row]) -> Vec<Node> {
    let mut stack = vec![Open { indent: 0, inner: None, name: String::new(), how: Args::default(), kids: vec![], whole: false }];
    for r in rows {
        // A group ends where the text moves back to its own depth, with or without the word `end`.
        while stack.len() > 1 && stack.last().is_some_and(|g| g.over(r)) {
            close(&mut stack);
        }
        if let Some(top) = stack.last_mut() {
            top.inner.get_or_insert(r.indent);
        }
        match r.name.as_str() {
            "group" | "frame" => {
                let (name, rest) = title(r);
                let how = b.args(r, rest, PLACE);
                if stack.len() < 12 {
                    stack.push(Open { indent: r.indent, inner: None, name, how, kids: vec![], whole: false });
                }
                b.known += 1;
            }
            // A face or a person is a group that is already filled. Rows that are indented below it add to it.
            "face" | "head" | "portrait" | "person" | "human" => {
                let (kids, how) = people::build(r);
                b.skipped.extend(how.strange.iter().map(|s| format!("{s} (line {})", r.no)));
                let name = if matches!(r.name.as_str(), "person" | "human") { "person" } else { "face" };
                if stack.len() < 12 {
                    stack.push(Open { indent: r.indent, inner: None, name: name.into(), how, kids: sprout(&kids), whole: true });
                }
                b.known += 1;
            }
            name if name == "animal" || (name != "bird" && animals::kin(name).is_some()) => {
                let (kids, how) = animals::build(r);
                b.skipped.extend(how.strange.iter().map(|s| format!("{s} (line {})", r.no)));
                if stack.len() < 12 {
                    stack.push(Open { indent: r.indent, inner: None, name: "animal".into(), how, kids: sprout(&kids), whole: true });
                }
                b.known += 1;
            }
            name if props::is(name) && !lies_flat(r) => {
                let (kids, how) = props::build(r);
                b.skipped.extend(how.strange.iter().map(|s| format!("{s} (line {})", r.no)));
                b.scene.room |= name == "room";
                if stack.len() < 12 {
                    stack.push(Open { indent: r.indent, inner: None, name: name.into(), how, kids: sprout(&kids), whole: true });
                }
                b.known += 1;
            }
            "end" => {
                if stack.len() > 1 {
                    close(&mut stack);
                }
            }
            _ => {
                if let Some(n) = b.row(r)
                    && let Some(top) = stack.last_mut()
                {
                    top.kids.push(n);
                }
            }
        }
    }
    while stack.len() > 1 {
        close(&mut stack);
    }
    stack.pop().map(|s| s.kids).unwrap_or_default()
}

/// Whether a group of this name was built by one row.
pub fn ready_made(name: &str) -> bool {
    matches!(name, "animal" | "person" | "face") || props::is(name)
}

/// A group whose end has not been read yet.
struct Open {
    indent: usize,
    /// Depth of its first row. A group without deeper rows ends only at the word `end`.
    inner: Option<usize>,
    name: String,
    how: Args,
    kids: Vec<Node>,
    /// Ready made: complete by itself.
    whole: bool,
}

impl Open {
    fn over(&self, r: &Row) -> bool {
        // A face is complete by itself: a next row that is not indented does not belong to it.
        let deep = self.whole || self.inner.is_some_and(|i| i > self.indent);
        deep && (r.indent < self.indent || (r.indent == self.indent && r.name != "end"))
    }
}

fn close(stack: &mut Vec<Open>) {
    if let Some(g) = stack.pop()
        && let Some(top) = stack.last_mut()
    {
        top.kids.push(Node::Group { name: g.name, how: g.how, kids: g.kids });
    }
}

/// The name after `group`, `copy` or `part`, and what follows it.
fn title(r: &Row) -> (String, usize) {
    match r.rest.first() {
        Some(crate::words::Tok::Word(w)) if !PLACE.iter().any(|k| k.0 == w) => (w.clone(), 1),
        _ => (String::new(), 0),
    }
}

struct Builder {
    scene: Scene,
    skipped: Vec<String>,
    notes: Vec<String>,
    /// How many rows made sense.
    known: usize,
    /// Tints after `ground` colour the ground.
    on_ground: bool,
}

impl Builder {
    fn new(flat: Vec<(String, bool)>) -> Builder {
        Builder { scene: Scene { flat, ..Scene::default() }, skipped: vec![], notes: vec![], known: 0, on_ground: false }
    }

    /// A window: its frame, bars and sill, and the pane with the room behind it.
    fn window(&mut self, r: &Row) -> Option<Node> {
        let mut how = self.args(r, 0, WINDOW);
        let n = how.shape();
        let (w, h) = match n[..] {
            [_, _, _, w, h, ..] => (w.abs().max(1e-3), h.abs().max(1e-3)),
            _ => {
                self.notes.push("a window needs x y z width height".into());
                return None;
            }
        };
        let (i, j) = how.key("panes").map_or((2.0, 2.0), |k| (k.nums.first().copied().unwrap_or(2.0), k.nums.get(1).copied().unwrap_or(1.0)));
        let (i, j) = (i.clamp(1.0, 8.0) as usize, j.clamp(1.0, 8.0) as usize);
        let inside = if how.has("shop") { "shop" } else if how.has("dark") { "dark" } else { "home" };
        let ink = |c: V3| {
            let c = c.each(|x| (x.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0).round());
            format!("#{:02x}{:02x}{:02x}", c.x as u8, c.y as u8, c.z as u8)
        };
        let light = how.inks.first().copied().unwrap_or(linear(v(1.0, 0.76, 0.42)));
        let frame = how.key_ink("frame").or(how.inks.get(1).copied()).unwrap_or(linear(v(0.30, 0.26, 0.22)));
        let bar = (w.min(h) * 0.07).min(w.max(h) * 0.04);
        let mut t = format!("part paint {}\n", ink(frame));
        for s in [-1.0, 1.0] {
            t += &format!("box {} 0 {} {bar} {} {}\n", s * (w + bar) * 0.5, bar * 0.4, h + 2.0 * bar, bar * 1.8);
            t += &format!("box 0 {} {} {w} {bar} {}\n", s * (h + bar) * 0.5, bar * 0.4, bar * 1.8);
        }
        t += &format!("box 0 {} {} {} {} {}\n", -h * 0.5 - bar * 1.2, bar * 0.9, w + bar * 3.4, bar * 0.7, bar * 3.2);
        for k in 1..i {
            t += &format!("box {} 0 0 {} {h} {}\n", w * (k as f32 / i as f32 - 0.5), bar * 0.55, bar);
        }
        for k in 1..j {
            t += &format!("box 0 {} 0 {w} {} {}\n", h * (k as f32 / j as f32 - 0.5), bar * 0.55, bar);
        }
        let mut kids = sprout(&t);
        let mut pane = Stuff::new(Kind::Room, light);
        pane.power = how.or("power", 1.0).clamp(0.05, 4.0);
        pane.room = Some(Room { wide: w, high: h, inside: match inside { "shop" => Inside::Shop, "dark" => Inside::Dark, _ => Inside::Home } });
        kids.push(Node::Part { name: "window".into(), stuff: Box::new(pane) });
        kids.extend(sprout(&format!("box 0 0 {} {w} {h} {} round 0\n", -bar * 0.4, bar * 0.2)).into_iter().filter(|n| matches!(n, Node::Shape { .. })));
        if let Some(d) = how.v3("face") {
            let f = d.unit();
            how.keys.push(crate::words::Key { name: "turn", nums: vec![f.x.atan2(f.z).to_degrees()], ink: None, axis: None });
        }
        if !how.has("at") {
            how.keys.push(crate::words::Key { name: "at", nums: n[..3].to_vec(), ink: None, axis: None });
        }
        // `size` was the width and height of the window, not of the group.
        how.keys.retain(|k| k.name != "size");
        Some(Node::Group { name: String::new(), how, kids })
    }

    fn args(&mut self, r: &Row, from: usize, known: &Known) -> Args {
        let a = args(&r.rest[from.min(r.rest.len())..], known);
        self.skipped.extend(a.strange.iter().map(|s| format!("{s} (line {})", r.no)));
        a
    }

    /// One row: either it changes the whole picture at once, or it becomes a node of the tree.
    fn row(&mut self, r: &Row) -> Option<Node> {
        self.known += 1;
        let cut = matches!(r.name.as_str(), "cut" | "carve" | "hole" | "dent");
        let (name, from) = match (&r.rest.first(), cut) {
            (Some(crate::words::Tok::Word(w)), true) => (w.as_str(), 1),
            _ => (r.name.as_str(), 0),
        };
        if let Some(kind) = shape_name(name) {
            return Some(Node::Shape { kind, cut, how: self.args(r, from, SHAPE) });
        }
        match r.name.as_str() {
            "part" | "surface" | "material" => {
                self.on_ground = false;
                let name = match r.rest.first() {
                    Some(crate::words::Tok::Word(w)) => w.chars().take(24).collect(),
                    _ => String::new(),
                };
                return Some(Node::Part { name, stuff: Box::new(self.part(r)) });
            }
            "copy" => {
                let (name, from) = title(r);
                return Some(Node::Copy { name, how: self.args(r, from, COPY) });
            }
            "window" | "windows" => return self.window(r),
            "text" | "sign" | "letters" => return Some(Node::Text(self.args(r, 0, LINE))),
            "tint" | "paint" | "color" | "colour" => {
                let a = self.args(r, 0, WHERE);
                if self.on_ground {
                    if let Some(g) = &mut self.scene.ground
                        && g.tints.len() < MOST_TINTS
                    {
                        g.tints.push(tint(&a, Place::HOME));
                    }
                    return None;
                }
                return Some(Node::Tint(a));
            }
            "comb" => return Some(Node::Comb(self.args(r, 0, WHERE))),
            "trim" => return Some(Node::Trim(self.args(r, 0, WHERE))),
            "folds" | "drape" => return Some(Node::Folds(self.args(r, 0, LINE))),
            "eye" | "eyes" => return Some(Node::Eye(self.args(r, 0, EYE))),
            "nose" => return Some(Node::Nose(self.args(r, 0, LINE))),
            "crease" | "wrinkle" | "groove" | "fold" => return Some(Node::Crease(self.args(r, 0, LINE))),
            "line" | "stroke" => return Some(Node::Line(self.args(r, 0, LINE), false)),
            "mouth" => return Some(Node::Line(self.args(r, 0, LINE), true)),
            "whiskers" | "whisker" | "hairs" | "plumes" => return Some(Node::Whiskers(self.args(r, 0, LINE))),
            // Mist with places is a cloud of smoke, without them it lies over all the ground.
            "mist" if r.rest.iter().filter(|t| matches!(t, crate::words::Tok::Num(_))).count() < 4 => {}
            "smoke" | "steam" | "mist" => return Some(Node::Smoke(self.args(r, 0, LINE))),
            "light" | "lamp" | "fire" => return Some(Node::Lamp(self.args(r, 0, LINE))),
            _ => {}
        }
        if !self.whole(r) {
            self.known -= 1;
            self.skipped.push(format!("{} (line {})", r.name.chars().take(24).collect::<String>(), r.no));
        }
        None
    }

    fn part(&mut self, r: &Row) -> Stuff {
        // `part body fur #hex`, `part fur #hex` and `part body #hex` all work.
        let words: Vec<(usize, &str)> = r.rest.iter().take(2).enumerate().filter_map(|(i, t)| if let crate::words::Tok::Word(w) = t { Some((i, w.as_str())) } else { None }).collect();
        // In `part chrome metal` or `part hair fur` the first word is the name, the second the kind;
        // in `part cloth wet .8` the second is a number of the first.
        let numbered = |i: usize| matches!(r.rest.get(i + 1), Some(crate::words::Tok::Num(_)));
        let kind = words.iter().rev().find_map(|(i, w)| kind_name(w).filter(|_| *i == 0 || !numbered(*i)).map(|k| (*i, k)));
        let from = kind.map_or_else(|| words.first().filter(|w| !STUFF.iter().any(|k| k.0 == w.1) && crate::words::named(w.1).is_none()).map_or(0, |_| 1), |k| k.0 + 1);
        let a = self.args(r, from, STUFF);
        let kind = kind.map_or(Kind::Paint, |k| k.1);
        let mut s = Stuff::new(kind, a.inks.first().copied().unwrap_or(usual_ink(kind)));
        s.ink2 = a.inks.get(1).copied();
        s.long = a.or("long", 0.0).max(0.0);
        s.fluff = a.or("fluff", s.fluff).clamp(0.0, 2.0);
        s.curl = a.or("curl", 0.0).clamp(0.0, 3.0);
        s.gloss = a.flag("gloss", 0.7, -1.0).min(1.0).max(a.flag("wet", 0.8, -1.0).min(1.0));
        if let Some(q) = a.num("rough") {
            s.gloss = (1.0 - q).clamp(0.0, 1.0);
        }
        if words.iter().any(|w| w.1 == "chrome") && s.gloss < 0.0 {
            s.gloss = 0.95;
        }
        s.power = a.or("power", s.power).clamp(0.0, 8.0);
        s.rust = a.flag("rust", 0.5, 0.0).clamp(0.0, 1.0);
        s.grain = a.or("grain", 0.0).max(0.0);
        s.bump = a.flag("bump", 1.5, 1.0).clamp(0.0, 4.0);
        if let Some(k) = a.key("lumpy") {
            s.lumpy = (k.nums.first().copied().unwrap_or(0.05), k.nums.get(1).copied().unwrap_or(0.0).max(0.0));
        }
        s.glow = a.flag("glow", 0.6, 0.0).clamp(0.0, 2.0);
        s.comb = a.v3("comb");
        s
    }

    /// Rows about the whole picture. False: not known.
    fn whole(&mut self, r: &Row) -> bool {
        const ALL: &Known = &[
            ("look", 3), ("away", 1), ("up", 1), ("turn", 1), ("lens", 1), ("fill", 1), ("shift", 2), ("side", 1), ("power", 1), ("soft", 1), ("seed", 1),
            ("bumps", 1), ("bump", 1), ("level", 1), ("wet", 1), ("high", 1), ("height", 1), ("rough", 1), ("snow", 1), ("far", 1), ("cover", 1), ("size", 2),
            ("thick", 1), ("area", 4), ("at", 3), ("w", 1), ("alpha", 1), ("r", 2), ("strength", 1), ("layers", 1), ("format", 2), ("stars", 1), ("roll", 1),
        ];
        let a = self.args_quiet(r, ALL);
        let s = &mut self.scene;
        let all = a.all();
        let first = |i: usize| all.get(i).copied();
        let mut strange = a.strange.clone();
        match r.name.as_str() {
            "picture" | "format" | "canvas" | "scene" => {
                if let (Some(w), Some(h)) = (first(0), first(1))
                    && w > 0.0
                    && h > 0.0
                {
                    s.format = Some((w / h).clamp(0.3, 3.5));
                }
                s.seed = a.or("seed", s.seed as f32).abs() as u64;
            }
            "seed" => s.seed = first(0).unwrap_or(1.0).abs() as u64,
            "time" | "hour" | "light_of_day" => {
                // `golden` is also a colour, so the words are read as they were written.
                let words = r.rest.iter().filter_map(|t| if let crate::words::Tok::Word(w) = t { hour(w) } else { None });
                s.hour = words.last().unwrap_or(s.hour);
                strange.retain(|w| hour(w).is_none());
            }
            "camera" => {
                let c = &mut s.camera;
                // `look head` fills the picture with the group of that name.
                if let Some(name) = r.word_after(&["look", "on", "at", "frame"], ALL) {
                    c.on = Some(name.to_string());
                    strange.retain(|w| w != name && w != "frame");
                }
                c.look = a.v3("look").or(c.look);
                c.away = a.num("away").map(|x| x.clamp(0.01, 5e3)).or(c.away);
                c.up = a.or("up", c.up).clamp(-20.0, 88.0);
                c.turn = a.or("turn", c.turn);
                c.lens = a.or("lens", c.lens).clamp(4.0, 100.0);
                c.fill = a.or("fill", c.fill).clamp(0.1, 3.0);
                if let Some(k) = a.key("shift") {
                    c.shift = [k.nums.first().copied().unwrap_or(0.0).clamp(-2.0, 2.0), k.nums.get(1).copied().unwrap_or(0.0).clamp(-2.0, 2.0)];
                }
            }
            "sun" | "moon" => {
                if r.name == "moon" {
                    s.hour = Hour::Night;
                }
                let q = &mut s.sun;
                q.side = a.num("side").or(first(0)).unwrap_or(q.side);
                q.up = a.num("up").or(first(1)).map(|x| x.clamp(1.0, 90.0)).or(q.up);
                q.ink = a.inks.first().copied().or(q.ink);
                q.power = a.or("power", 1.0).clamp(0.0, 4.0);
                q.soft = a.or("soft", 1.0).clamp(0.1, 8.0);
            }
            "sky" => {
                if let Some(c) = a.inks.first() {
                    s.sky = Some((*c, a.inks.get(1).copied().unwrap_or(*c)));
                }
            }
            "backdrop" | "background" => {
                let c = a.inks.first().copied().unwrap_or(v(0.10, 0.09, 0.08));
                s.backdrop = Some((c, a.inks.get(1).copied().unwrap_or(c * 0.35)));
            }
            "fog" | "haze" => {
                s.fog = first(0).or(a.num("strength")).map(|x| x.clamp(0.0, 3.0)).or(Some(0.4));
                s.fog_ink = a.inks.first().copied();
            }
            "mist" => {
                s.mist = Some(Mist {
                    thick: first(0).or(a.num("strength")).or(a.num("thick")).unwrap_or(0.5).clamp(0.0, 4.0),
                    high: a.num("high").or(a.num("height")).or(first(1)).map(|x| x.abs().max(1e-3)),
                    ink: a.inks.first().copied(),
                });
            }
            "ground" | "floor" | "table" | "water" | "sea" | "lake" => {
                self.on_ground = true;
                // `snow` is also a key of other rows, so the words are read as they were written.
                let said = r.rest.iter().filter_map(|t| if let crate::words::Tok::Word(w) = t { soil(w) } else { None }).next();
                let soil = said.or(soil(&r.name));
                strange.retain(|w| crate::read::soil(w).is_none());
                s.level = a.or("level", 0.0);
                s.ground = soil.map(|soil| Ground {
                    soil,
                    ink: a.inks.first().copied(),
                    ink2: a.inks.get(1).copied(),
                    bumps: a.num("bumps").or(a.num("bump")).unwrap_or(1.0).clamp(0.0, 6.0),
                    wet: a.flag("wet", 0.6, 0.0).clamp(0.0, 1.0),
                    tints: vec![],
                });
                if r.rest.iter().any(|t| matches!(t, crate::words::Tok::Word(w) if w == "none")) {
                    s.ground = None;
                    strange.retain(|w| w != "none");
                }
            }
            "pond" | "puddle" => {
                let q = a.shape();
                if q.len() >= 3 && s.ponds.len() < 12 {
                    s.ponds.push(Pond { at: v(q[0], 0.0, q[1]), r: [q[2].abs().max(0.01), q.get(3).copied().unwrap_or(q[2]).abs().max(0.01)], ink: a.inks.first().copied() });
                }
            }
            "path" | "road" | "track" => {
                let pts: Vec<V3> = a.list(2).iter().filter(|p| p.len() >= 2).take(24).map(|p| v(p[0], 0.0, *p.last().unwrap_or(&0.0))).collect();
                if pts.len() > 1 && s.paths.len() < 8 {
                    let ink = a.inks.first().copied().unwrap_or(linear(v(0.45, 0.36, 0.27)));
                    s.paths.push((Line { pts, ink, w: a.or("w", 1.0).abs().max(0.01), snap: true, end: None, alpha: 1.0, even: false, glow: false }, r.name != "track"));
                }
            }
            "mountains" | "mountain" | "hills" | "hill" => {
                let hill = r.name.starts_with("hill");
                let n = a.or("layers", first(0).unwrap_or(2.0)).clamp(1.0, 5.0) as usize;
                for i in 0..n {
                    if s.ridges.len() < 8 {
                        let far = 1.0 - i as f32 / n as f32;
                        s.ridges.push(Ridge {
                            ink: a.inks.get(i.min(a.inks.len().saturating_sub(1))).copied().unwrap_or(if hill { v(0.10, 0.17, 0.07) } else { v(0.16, 0.18, 0.24) }),
                            high: a.num("high").or(a.num("height")).unwrap_or(if hill { 0.10 } else { 0.24 }).clamp(0.01, 1.5) * (0.55 + 0.45 * far),
                            rough: a.or("rough", if hill { 0.15 } else { 0.7 }).clamp(0.0, 1.5),
                            snow: a.flag("snow", 0.5, 0.0).clamp(0.0, 1.0),
                            far: a.or("far", far).clamp(0.0, 1.0),
                        });
                    }
                }
            }
            "clouds" | "cloud" => {
                if s.clouds.len() < 3 {
                    s.clouds.push(Clouds { cover: a.num("cover").or(first(0)).unwrap_or(0.5).clamp(0.0, 1.0), size: a.or("size", 1.0).clamp(0.05, 20.0), ink: a.inks.first().copied() });
                }
            }
            "mark" => {
                let pts: Vec<[f32; 2]> = a.list(2).iter().filter(|p| p.len() >= 2).take(64).map(|p| [p[0], p[1]]).collect();
                if !pts.is_empty() && s.marks.len() < 600 {
                    s.marks.push(Mark {
                        pts,
                        ink: a.inks.first().copied().unwrap_or(V3::default()),
                        w: a.or("w", 0.4).abs().clamp(0.02, 40.0),
                        alpha: a.or("alpha", 0.9).clamp(0.0, 1.0),
                        soft: a.flag("soft", 0.6, 0.15).clamp(0.0, 1.0),
                    });
                }
            }
            "svg" => {}
            name => {
                let Some((grow, one)) = growth(name) else { return false };
                if s.scatter.len() >= MOST_SCATTER {
                    self.notes.push(format!("only {MOST_SCATTER} rows of things are scattered"));
                    return true;
                }
                let at = a.key("at").map(|k| [k.nums.first().copied().unwrap_or(0.0), k.nums.last().copied().unwrap_or(0.0)]);
                let area = a.key("area").map(|k| k.nums.clone()).filter(|n| n.len() == 4).or_else(|| (all.len() == 5).then(|| all[1..].to_vec()));
                let area = area.map(|n| [n[0].min(n[2]), n[1].min(n[3]), n[0].max(n[2]), n[1].max(n[3])]).or(at.map(|p| [p[0], p[1], p[0], p[1]]));
                let size = a.key("size").filter(|k| !k.nums.is_empty()).map(|k| {
                    let (lo, hi) = (k.nums[0].abs().max(1e-3), k.nums.get(1).copied().unwrap_or(k.nums[0]).abs().max(1e-3));
                    [lo.min(hi), lo.max(hi)]
                });
                let count = if one && all.is_empty() { 1.0 } else { first(0).unwrap_or(usual_count(grow)) };
                s.scatter.push(Scatter { grow, count: count.clamp(0.0, 200_000.0) as usize, area, size, inks: a.inks.clone(), snow: a.flag("snow", 0.6, 0.0).clamp(0.0, 1.0) });
            }
        }
        self.skipped.extend(strange.iter().map(|w| format!("{w} (line {})", r.no)));
        true
    }

    fn args_quiet(&self, r: &Row, known: &Known) -> Args {
        args(&r.rest, known)
    }
}

fn shape_name(w: &str) -> Option<&'static str> {
    Some(match w {
        "ball" | "sphere" => "ball",
        "egg" | "ellipsoid" | "oval" => "egg",
        "cone" | "capsule" | "pill" => "cone",
        "rod" | "cylinder" | "disc" | "disk" => "rod",
        "chain" | "tube" | "limb" | "spine" => "chain",
        "box" | "block" | "cube" | "slab" | "plate" => "box",
        "hull" | "loft" | "body" => "hull",
        "roof" | "gable" | "wedge" | "prism" => "roof",
        "lathe" | "profile" | "turned" => "lathe",
        "leaf" | "sheet" | "blade" | "ear" | "wing" => "leaf",
        "hoop" | "torus" | "donut" => "hoop",
        _ => return None,
    })
}

fn kind_name(w: &str) -> Option<Kind> {
    Some(match w {
        "paint" | "plain" | "plastic" | "matte" | "enamel" => Kind::Paint,
        "fur" | "wool" => Kind::Fur,
        "hair" => Kind::Hair,
        "feathers" | "feather" => Kind::Feathers,
        "skin" | "flesh" => Kind::Skin,
        "scales" | "scale" => Kind::Scales,
        "bark" => Kind::Bark,
        "leaves" | "foliage" | "leaf" => Kind::Leaves,
        "wood" => Kind::Wood,
        "stone" | "rock" | "concrete" => Kind::Stone,
        "brick" | "bricks" => Kind::Brick,
        "tiles" | "tile" => Kind::Tiles,
        "metal" | "chrome" => Kind::Metal,
        "glass" => Kind::Glass,
        "cloth" | "fabric" | "leather" | "knit" => Kind::Cloth,
        "clay" | "ceramic" | "porcelain" | "plaster" => Kind::Clay,
        "wet" => Kind::Wet,
        "snow" | "ice" => Kind::Snow,
        "glow" | "light" | "flame" | "fire" => Kind::Glow,
        _ => return None,
    })
}

fn usual_ink(k: Kind) -> V3 {
    let c = match k {
        Kind::Fur => v(0.55, 0.36, 0.20),
        Kind::Hair => v(0.26, 0.17, 0.11),
        Kind::Feathers => v(0.40, 0.42, 0.48),
        Kind::Skin => v(0.80, 0.58, 0.46),
        Kind::Scales => v(0.36, 0.48, 0.32),
        Kind::Bark => v(0.36, 0.28, 0.22),
        Kind::Leaves => v(0.28, 0.42, 0.18),
        Kind::Wood => v(0.56, 0.38, 0.22),
        Kind::Stone => v(0.52, 0.51, 0.49),
        Kind::Brick => v(0.55, 0.30, 0.22),
        Kind::Metal => v(0.60, 0.62, 0.65),
        Kind::Glass => v(0.80, 0.90, 0.92),
        Kind::Cloth => v(0.50, 0.28, 0.26),
        Kind::Snow => v(0.95, 0.96, 0.98),
        Kind::Glow => v(1.00, 0.80, 0.45),
        Kind::Wet => v(0.12, 0.10, 0.10),
        _ => v(0.62, 0.55, 0.48),
    };
    linear(c)
}

fn hour(w: &str) -> Option<Hour> {
    Some(match w {
        "dawn" | "sunrise" | "morning" => Hour::Dawn,
        "day" | "noon" | "midday" | "afternoon" | "sunny" => Hour::Day,
        "golden" | "evening" => Hour::Golden,
        "dusk" | "sunset" | "twilight" => Hour::Dusk,
        "night" | "midnight" | "moonlight" => Hour::Night,
        "overcast" | "cloudy" | "rainy" | "storm" | "grey" | "winter" => Hour::Overcast,
        "studio" | "indoor" | "inside" | "indoors" => Hour::Studio,
        _ => return None,
    })
}

fn soil(w: &str) -> Option<Soil> {
    Some(match w {
        "snow" | "ice" => Soil::Snow,
        "sand" | "beach" | "desert" => Soil::Sand,
        "grass" | "meadow" | "lawn" | "moss" => Soil::Grass,
        "earth" | "dirt" | "mud" | "soil" | "gravel" => Soil::Earth,
        "stone" | "cobbles" | "pavement" | "paving" | "tiles" | "rock" => Soil::Stone,
        "asphalt" | "road" | "street" | "tarmac" | "concrete" => Soil::Asphalt,
        "water" | "sea" | "lake" | "river" | "ocean" => Soil::Water,
        "floor" | "planks" | "wood" => Soil::Floor,
        "table" | "cloth" => Soil::Table,
        "ground" | "plain" => Soil::Plain,
        _ => return None,
    })
}

/// What a scatter row grows, and whether its name means just one.
fn growth(w: &str) -> Option<(Grow, bool)> {
    Some(match w {
        "conifers" | "firs" | "spruces" => (Grow::Conifers, false),
        "conifer" | "fir" | "spruce" => (Grow::Conifers, true),
        "pines" => (Grow::Pines, false),
        "pine" => (Grow::Pines, true),
        "trees" | "oaks" | "birches" => (Grow::Trees, false),
        "tree" | "oak" | "birch" => (Grow::Trees, true),
        "bare" | "deadtrees" => (Grow::Bare, false),
        "deadtree" => (Grow::Bare, true),
        "bushes" | "shrubs" => (Grow::Bushes, false),
        "bush" | "shrub" => (Grow::Bushes, true),
        "grass" => (Grow::Grass, false),
        "reeds" | "wheat" | "straw" => (Grow::Reeds, false),
        "flowers" => (Grow::Flowers, false),
        "rocks" | "stones" | "pebbles" => (Grow::Rocks, false),
        "rock" => (Grow::Rocks, true),
        "leaves" | "petals" => (Grow::Fallen, false),
        "snowflakes" | "snowfall" | "snow" => (Grow::Snowflakes, false),
        "rain" => (Grow::Rain, false),
        "stars" => (Grow::Stars, false),
        "birds" => (Grow::Birds, false),
        "bird" => (Grow::Birds, true),
        "embers" | "sparks" | "fireflies" | "dust" => (Grow::Embers, false),
        _ => return None,
    })
}

fn usual_count(g: Grow) -> f32 {
    match g {
        Grow::Conifers | Grow::Pines | Grow::Trees | Grow::Bare | Grow::Bushes => 16.0,
        Grow::Grass => 12_000.0,
        Grow::Reeds | Grow::Flowers => 200.0,
        Grow::Rocks => 20.0,
        Grow::Fallen | Grow::Snowflakes | Grow::Stars => 250.0,
        Grow::Rain => 600.0,
        Grow::Birds => 7.0,
        Grow::Embers => 60.0,
    }
}

fn axis_of(a: &Args) -> Option<usize> {
    let k = a.key("axis")?;
    k.axis.or_else(|| (k.nums.len() == 3).then(|| (0..3).max_by(|i, j| k.nums[*i].abs().total_cmp(&k.nums[*j].abs())).unwrap_or(1)))
}

/// Turns the y axis into x, y or z.
fn stand(axis: Option<usize>) -> Turn {
    match axis {
        Some(0) => Turn::new(0.0, 0.0, 90.0),
        Some(2) => Turn::new(0.0, 90.0, 0.0),
        _ => Turn::NONE,
    }
}

fn turned(a: &Args) -> Turn {
    Turn::new(a.or("turn", 0.0), a.or("tilt", 0.0), a.or("roll", 0.0))
}

/// Every place a repeated, ringed or mirrored thing appears in.
fn repeats(a: &Args) -> Vec<Place> {
    let mut out = vec![Place::HOME];
    // `times 5 step 3 0 0 times 4 step 0 2.8 0` makes rows and columns.
    let mut steps = a.keys.iter().filter(|k| k.name == "step" && k.nums.len() >= 3).map(|k| v(k.nums[0], k.nums[1], k.nums[2]));
    for k in a.keys.iter().filter(|k| k.name == "times").take(3) {
        let n = (k.nums.first().copied().unwrap_or(1.0).clamp(1.0, 400.0) as usize).min(MOST_REPEATS / out.len());
        let step = steps.next().unwrap_or(v(1.0, 0.0, 0.0));
        if n > 1 {
            out = (0..n).flat_map(|i| out.iter().map(move |p| Place { at: p.at + step * i as f32, ..*p }).collect::<Vec<_>>()).collect();
        }
    }
    // Never more places than are kept: a hostile text would build millions only to throw them away.
    let n = (a.or("ring", 1.0).clamp(1.0, 200.0) as usize).min(MOST_REPEATS / out.len());
    if n > 1 {
        let ring = |i: usize| {
            let d = 360.0 * i as f32 / n as f32;
            let turn = match axis_of(a) {
                Some(0) => Turn::new(0.0, d, 0.0),
                Some(1) => Turn::new(d, 0.0, 0.0),
                _ => Turn::new(0.0, 0.0, d),
            };
            Place { turn, ..Place::HOME }
        };
        out = (0..n).flat_map(|i| out.iter().map(move |p| ring(i).with(p)).collect::<Vec<_>>()).collect();
    }
    if a.has("mirror") {
        out = out.iter().flat_map(|p| [*p, Place::HOME.mirrored().with(p)]).collect();
    }
    out.truncate(MOST_REPEATS);
    out
}

fn spots(a: &Args) -> Vec<Where> {
    let mirror = a.has("mirror");
    let mut out = Vec::new();
    for k in &a.keys {
        let n = |i: usize, o: f32| k.nums.get(i).copied().unwrap_or(o);
        out.push(match k.name {
            "below" => Where::Below(n(0, 0.0)),
            "above" => Where::Above(n(0, 0.0)),
            "left" => Where::Left(n(0, 0.0)),
            "right" => Where::Right(n(0, 0.0)),
            "front" => Where::Front(n(0, 0.0)),
            "behind" => Where::Behind(n(0, 0.0)),
            "near" if k.nums.len() >= 3 => Where::Near(v(n(0, 0.0), n(1, 0.0), n(2, 0.0)), n(3, 0.3).abs().max(1e-3), mirror),
            "along" => Where::Along(n(0, 0.0).min(n(1, 1.0)), n(1, 1.0).max(n(0, 0.0))),
            "up" => Where::Up(n(0, 0.5)),
            "under" => Where::Under(n(0, 0.3)),
            "patches" => Where::Patches(n(0, 0.3).abs().max(1e-3), n(1, 0.5)),
            "spots" => Where::Spots(n(0, 0.2).abs().max(1e-3), n(1, 0.5)),
            "stripes" => {
                let way = [v(1.0, 0.0, 0.0), v(0.0, 1.0, 0.0), v(0.0, 0.0, 1.0)][axis_of(a).unwrap_or(1).min(2)];
                Where::Stripes(n(0, 0.3).abs().max(1e-3), way)
            }
            "bands" => Where::Bands(n(0, 6.0).abs()),
            "cracks" => Where::Cracks(n(0, 0.3).abs().max(1e-3)),
            "edges" => Where::Edges,
            "hollows" => Where::Hollows,
            _ => continue,
        });
    }
    out.truncate(6);
    out
}

fn tint(a: &Args, place: Place) -> Tint {
    Tint {
        ink: a.inks.first().copied().unwrap_or(v(0.8, 0.78, 0.74)),
        spots: spots(a),
        soft: a.num("soft").map(|x| x.abs().max(1e-3)),
        strength: a.or("strength", 1.0).clamp(0.0, 1.0),
        place,
    }
}

#[derive(Clone, Copy)]
struct Ctx {
    world: Place,
    /// From here to the frame of the current part.
    rel: Place,
    part: Option<usize>,
    deep: usize,
}

struct Walk<'a> {
    scene: Scene,
    tree: &'a [Node],
    steps: usize,
    shapes: usize,
    notes: Vec<String>,
}

impl<'a> Walk<'a> {
    /// False when the picture has become too big.
    fn go_on(&mut self) -> bool {
        self.steps += 1;
        let ok = self.steps < MOST_STEPS && self.shapes < MOST_SHAPES && self.scene.parts.len() < MOST_PARTS;
        if !ok {
            self.notes.push("the scene is too big, the rest of it was left out".into());
        }
        ok
    }

    fn list(&mut self, nodes: &'a [Node], ctx: &mut Ctx) {
        for n in nodes {
            if !self.go_on() {
                return;
            }
            self.node(n, ctx);
        }
    }

    fn node(&mut self, n: &'a Node, ctx: &mut Ctx) {
        match n {
            Node::Group { name, how, kids } => {
                let from = self.scene.parts.len();
                let mut ctx = *ctx;
                if name == "face" && !how.has("at") && ctx.deep == 0 && self.scene.ground.is_some() {
                    // A face without a place belongs to somebody who stands on the ground.
                    ctx.world.at = ctx.world.at + v(0.0, self.scene.level + 6.9 * how.or("size", 1.0), 0.0);
                }
                self.group(how, how, kids, &ctx);
                if ready_made(name) {
                    self.scene.made.push((name.clone(), from..self.scene.parts.len()));
                }
                if !name.is_empty() && self.scene.groups.len() < MOST_PARTS && !self.scene.groups.iter().any(|g| g.0 == *name) {
                    self.scene.groups.push((name.clone(), from..self.scene.parts.len()));
                }
            }
            Node::Copy { name, how } => match find(self.tree, name, 0) {
                Some((first, kids)) if how.has("area") => self.strewn(how, first, kids, ctx),
                Some((first, kids)) => self.group(how, first, kids, ctx),
                None => self.notes.push(format!("there is no group '{name}' to copy")),
            },
            Node::Part { name, stuff } => {
                self.new_part((**stuff).clone(), ctx);
                if let Some(p) = ctx.part.and_then(|i| self.scene.parts.get_mut(i)) {
                    p.name = name.clone();
                }
            }
            Node::Text(a) => self.text(a, ctx),
            Node::Shape { kind, cut, how } => self.shape(kind, *cut, how, ctx),
            Node::Tint(a) => {
                let rel = ctx.rel;
                if let Some(p) = self.part(ctx)
                    && p.tints.len() < MOST_TINTS
                {
                    p.tints.push(tint(a, rel));
                }
            }
            Node::Comb(a) => {
                let rel = ctx.rel;
                if let Some(p) = self.part(ctx)
                    && p.combs.len() < MOST_TINTS
                {
                    let n = a.all();
                    let (way, from) = match a.v3("from") {
                        Some(w) => (w, true),
                        None => (if n.len() >= 3 { v(n[0], n[1], n[2]) } else { v(0.0, -1.0, 0.0) }, false),
                    };
                    p.combs.push(Comb { way, from, spots: spots(a), place: rel });
                }
            }
            Node::Trim(a) => {
                let rel = ctx.rel;
                if let Some(p) = self.part(ctx)
                    && p.trims.len() < MOST_TINTS
                {
                    let k = a.all().first().copied().unwrap_or(0.4).clamp(0.02, 4.0);
                    p.trims.push(Trim { k, spots: spots(a), soft: a.num("soft").map(|x| x.abs().max(1e-3)), place: rel });
                }
            }
            Node::Folds(a) => {
                let q = a.shape();
                if q.len() < 4 {
                    return self.notes.push("folds need x y z r".into());
                }
                for r in repeats(a) {
                    let at = ctx.rel.with(&r);
                    if let Some(p) = self.part(ctx)
                        && p.folds.len() < MOST_TINTS
                    {
                        let r = q[3].abs().max(1e-3);
                        p.folds.push(Fold {
                            at: at.out(v(q[0], q[1], q[2])),
                            r: r * at.size,
                            way: at.dir_out(a.v3("way").unwrap_or(v(0.0, 1.0, 0.0))).unit(),
                            w: a.or("w", r * 0.35).abs().max(1e-4) * at.size,
                            deep: a.or("power", 1.0).clamp(0.0, 4.0),
                            hang: a.or("hang", 0.0).clamp(0.0, 60.0),
                        });
                    }
                }
            }
            Node::Eye(a) => self.eye(a, ctx),
            Node::Nose(a) => self.nose(a, ctx),
            Node::Line(a, mouth) => self.line(a, *mouth, ctx),
            Node::Crease(a) => {
                let pts: Vec<V3> = a.list(3).iter().filter(|p| p.len() >= 3).take(24).map(|p| v(p[0], p[1], p[2])).collect();
                if pts.len() < 2 {
                    return;
                }
                let line = bend(&pts.iter().map(|p| Joint { at: *p, r: 1.0 }).collect::<Vec<_>>());
                for r in repeats(a) {
                    let at = ctx.rel.with(&r);
                    if let Some(p) = self.part(ctx)
                        && p.creases.len() < MOST_CREASES
                    {
                        let w = a.or("w", 0.02).abs().max(1e-4) * at.size;
                        let long: f32 = line.windows(2).map(|q| (q[1].at - q[0].at).len()).sum::<f32>() * at.size;
                        // Nobody knows the skin to a hair, so the fold is laid onto it.
                        let near = |q: V3| solid::onto(&p.shapes, q, long.max(w * 4.0) * 0.5).unwrap_or(q);
                        let pts: Vec<V3> = line.iter().map(|j| near(at.out(j.at))).collect();
                        let mid = pts.iter().fold(V3::default(), |s, p| s + *p) / pts.len() as f32;
                        let reach = pts.iter().map(|p| (*p - mid).len()).fold(0.0, f32::max) + w * 8.0;
                        p.creases.push(Crease { pts, mid, reach, w, deep: a.or("power", 1.0).clamp(0.0, 4.0) });
                    }
                }
            }
            Node::Whiskers(a) => {
                let q = a.shape();
                if q.len() < 3 {
                    return;
                }
                for r in repeats(a) {
                    let w = ctx.world.with(&r);
                    let way = a.v3("comb").unwrap_or(v(q[0].signum(), -0.1, 0.3));
                    let hairs: usize = self.scene.whiskers.iter().map(|w| w.count).sum();
                    if hairs < MOST_WHISKERS {
                        self.scene.whiskers.push(Whiskers {
                            at: w.out(v(q[0], q[1], q[2])),
                            way: w.dir_out(way).unit(),
                            count: a.num("count").or(a.num("times")).or(q.get(3).copied()).unwrap_or(8.0).clamp(1.0, 200.0) as usize,
                            w: a.num("w").map(|x| x.abs() * w.size),
                            droop: a.or("droop", 0.14).clamp(-1.0, 1.5),
                            long: a.or("long", 0.6).abs() * w.size,
                            ink: a.inks.first().copied().unwrap_or(v(0.85, 0.80, 0.72)),
                        });
                    }
                    if a.has("times") && !a.has("mirror") {
                        break;
                    }
                }
            }
            Node::Smoke(a) => {
                let puffs = joints(&a.list(4), 0.5).iter().map(|j| Joint { at: ctx.world.out(j.at), r: j.r * ctx.world.size }).collect::<Vec<_>>();
                if !puffs.is_empty() && self.scene.smoke.len() < 4 {
                    self.scene.smoke.push(Smoke { puffs, ink: a.inks.first().copied().unwrap_or(v(0.85, 0.85, 0.86)), thick: a.or("thick", 1.0).clamp(0.05, 4.0) });
                }
            }
            Node::Lamp(a) => {
                let q = a.shape();
                if q.len() >= 3 && self.scene.lamps.len() < MOST_LAMPS {
                    self.scene.lamps.push(Lamp {
                        at: ctx.world.out(v(q[0], q[1], q[2])),
                        ink: a.inks.first().copied().unwrap_or(linear(v(1.0, 0.72, 0.38))),
                        power: a.or("power", 1.0).clamp(0.0, 20.0),
                        size: a.or("size", q.get(3).copied().unwrap_or(0.0)).abs() * ctx.world.size,
                        own: false,
                        halo: 1.0,
                    });
                }
            }
        }
    }

    /// `own` is the row of a copy, `first` the row of the group it copies: what the
    /// copy does not say, the first one decides.
    fn group(&mut self, own: &Args, first: &Args, kids: &'a [Node], ctx: &Ctx) {
        if ctx.deep > 10 {
            return;
        }
        let get = |k: &str, o: f32| own.num(k).or(first.num(k)).unwrap_or(o);
        let n = own.all();
        let at = own.v3("at").or((n.len() >= 3).then(|| v(n[0], n[1], n[2]))).or(first.v3("at")).unwrap_or_default();
        let mine = Place { turn: Turn::new(get("turn", 0.0), get("tilt", 0.0), get("roll", 0.0)), size: get("size", 1.0).abs().clamp(1e-3, 1e3), at };
        for r in repeats(own) {
            if !self.go_on() {
                return;
            }
            let here = r.with(&mine);
            let mut inner = Ctx { world: ctx.world.with(&here), rel: ctx.rel.with(&here), part: ctx.part, deep: ctx.deep + 1 };
            self.list(kids, &mut inner);
        }
    }

    /// Copies at random places of an area, each turned, sized and coloured a little differently.
    fn strewn(&mut self, own: &Args, first: &Args, kids: &'a [Node], ctx: &Ctx) {
        let Some(a) = own.key("area").map(|k| k.nums.clone()).filter(|n| n.len() == 4) else { return };
        let count = own.num("count").or(own.num("times")).unwrap_or(5.0).clamp(1.0, 80.0) as usize;
        let mut d = Dice::new(self.scene.seed, 8_000 + self.steps as u64);
        let (lo, hi) = own.key("size").map_or((0.8, 1.2), |k| (k.nums.first().copied().unwrap_or(0.8), k.nums.get(1).or(k.nums.first()).copied().unwrap_or(1.2)));
        let y = first.v3("at").map_or(0.0, |p| p.y);
        let mut taken: Vec<V3> = Vec::new();
        for _ in 0..count {
            // The freest of a few places.
            let free = |p: &V3| taken.iter().map(|q| (*q - *p).len()).fold(1e6, f32::min);
            let at = (0..5).map(|_| v(d.from(a[0], a[2]), y, d.from(a[1], a[3]))).max_by(|p, q| free(p).total_cmp(&free(q))).unwrap_or_default();
            taken.push(at);
            let mine = Place { turn: Turn::new(d.from(0.0, 360.0), 0.0, 0.0), size: d.from(lo, hi).abs().clamp(1e-3, 1e3), at };
            let from = self.scene.parts.len();
            if ctx.deep > 10 || !self.go_on() {
                return;
            }
            let mut inner = Ctx { world: ctx.world.with(&mine), rel: ctx.rel.with(&mine), part: ctx.part, deep: ctx.deep + 1 };
            self.list(kids, &mut inner);
            let shade = d.off(0.16).exp();
            let warm = d.off(0.06);
            for p in self.scene.parts.iter_mut().skip(from) {
                p.stuff.ink = p.stuff.ink * v(shade * (1.0 + warm), shade, shade * (1.0 - warm));
            }
        }
    }

    /// Letters written on whatever lies under them.
    fn text(&mut self, a: &Args, ctx: &Ctx) {
        let (Some(text), q) = (&a.text, a.shape()) else { return self.notes.push("text needs its words in \"quotation marks\"".into()) };
        if q.len() < 3 {
            return self.notes.push("text needs a place: at x y z".into());
        }
        let high = a.num("high").or(a.num("size")).or(q.get(3).copied()).unwrap_or(0.2).abs().max(1e-4);
        let turn = a.v3("face").map_or(Turn::new(a.or("turn", 0.0), 0.0, 0.0), aim);
        let w = ctx.world;
        if a.has("glow") {
            let wide = text.chars().count() as f32 * high * 0.86;
            self.scene.lamps.push(Lamp { at: w.out(v(q[0], q[1], q[2]) + turn.on(v(0.0, 0.0, high))), ink: a.inks.first().copied().unwrap_or(v(1.0, 0.3, 0.2)), power: 0.06, size: wide * 0.3 * w.size, own: true, halo: 0.7 });
        }
        for line in letters::write(text) {
            if self.scene.lines.len() >= MOST_LINES {
                return self.notes.push(format!("only {MOST_LINES} lines are drawn"));
            }
            self.scene.lines.push(Line {
                pts: line.iter().map(|p| w.out(v(q[0], q[1], q[2]) + turn.on(v(p[0] * high, p[1] * high, 0.0)))).collect(),
                ink: a.inks.first().copied().unwrap_or(v(0.02, 0.02, 0.02)),
                w: a.or("w", high * 0.16).abs() * w.size,
                end: None,
                snap: !a.has("free") && !a.has("glow"),
                alpha: a.or("alpha", 1.0).clamp(0.0, 1.0),
                even: true,
                glow: a.has("glow"),
            });
        }
    }

    fn new_part(&mut self, stuff: Stuff, ctx: &mut Ctx) {
        if self.scene.parts.len() >= MOST_PARTS {
            return;
        }
        self.scene.parts.push(Part::new(stuff, ctx.world));
        ctx.part = Some(self.scene.parts.len() - 1);
        ctx.rel = Place::HOME;
    }

    fn part(&mut self, ctx: &mut Ctx) -> Option<&mut Part> {
        if ctx.part.is_none() {
            self.new_part(Stuff::new(Kind::Paint, usual_ink(Kind::Paint)), ctx);
        }
        self.scene.parts.get_mut(ctx.part?)
    }

    fn add(&mut self, form: Form, blend: f32, cut: bool, at: &Place, ctx: &mut Ctx) {
        if !self.go_on() {
            return;
        }
        self.shapes += match &form {
            Form::Chain(j) | Form::Leaf { line: j, .. } => j.len() / 4 + 1,
            Form::Hull { line, .. } => line.len() / 4 + 1,
            _ => 1,
        };
        let shape = Shape { form: moved(&form, at), blend: blend * at.size, cut };
        if let Some(p) = self.part(ctx) {
            p.shapes.push(shape);
        }
    }

    fn shape(&mut self, kind: &str, cut: bool, a: &Args, ctx: &mut Ctx) {
        let Some((form, usual)) = form(kind, a) else {
            self.notes.push(format!("a {kind} has too few numbers"));
            return;
        };
        let blend = a.num("blend").map_or(usual * if cut { 0.25 } else { 0.45 }, f32::abs);
        for r in repeats(a) {
            self.part(ctx);
            let at = ctx.rel.with(&r);
            self.add(form.clone(), blend, cut, &at, ctx);
        }
    }

    fn eye(&mut self, a: &Args, ctx: &mut Ctx) {
        let q = a.shape();
        if q.len() < 4 {
            return self.notes.push("an eye needs x y z r".into());
        }
        let (at, r) = (v(q[0], q[1], q[2]), q[3].abs().max(1e-3));
        // `iris #hex -.2 0 1` was meant as the direction of the eye, not as a tiny iris.
        let meant = a.num("iris").filter(|_| q.len() >= 6 && !a.has("face") && !a.has("look")).map(|x| v(x, q[4], q[5]));
        let wide = if meant.is_some() { None } else { a.num("iris") };
        let face = a.v3("face").or(meant).map_or(turned(a), aim);
        let gaze = a.v3("look").map_or(face, aim);
        let kind = self.part(ctx).map_or(Kind::Paint, |p| p.stuff.kind);
        let hairy = matches!(kind, Kind::Fur | Kind::Hair | Kind::Feathers);
        // The lid of a calm human eye covers the top of the iris; uncovered it stares.
        let lid = if a.has("closed") { 1.0 } else { a.or("lid", if hairy { 0.15 } else { 0.27 }).clamp(0.0, 1.0) };
        // Lids of people lie closer over the ball than those of animals.
        let (up, down) = if hairy { (r * (0.72 - 1.02 * lid), r * (0.52 - 0.22 * lid).min(0.52)) } else { (r * (0.60 - 0.82 * lid), r * (0.47 - 0.20 * lid)) };
        let eye = Eye {
            iris: a.key_ink("iris").unwrap_or(linear(v(0.36, 0.22, 0.12))),
            wide: wide.unwrap_or(0.62).abs().clamp(0.2, 1.0),
            slit: a.has("slit"),
            white: a.key_ink("white").unwrap_or(linear(if hairy { v(0.86, 0.82, 0.76) } else { v(0.80, 0.76, 0.71) })),
            up: up / r,
            down: down / r,
        };
        for rep in repeats(a) {
            let rel = ctx.rel.with(&rep);
            let world = ctx.world.with(&rep);
            self.add(Form::Lid { at, turn: face, r: r * if lid < 0.95 { 1.15 } else { 1.06 }, up, down }, r * if lid < 0.95 { 0.35 } else { 1.2 }, false, &rel, ctx);
            let shade = a.key_ink("lid").unwrap_or(if hairy { v(0.030, 0.018, 0.014) } else { v(0.20, 0.07, 0.05) });
            if let Some(p) = self.part(ctx)
                && p.tints.len() < MOST_TINTS
            {
                p.tints.push(Tint { ink: shade, spots: vec![Where::Near(at + face.on(v(0.0, 0.0, 0.55 * r)), r * if hairy && lid < 0.95 { 1.18 } else { 0.9 }, false)], soft: Some(r * 0.5), strength: if lid > 0.95 { 0.35 } else if hairy { 0.9 } else { 0.5 }, place: rel });
            }
            if self.scene.short.len() > 60 {
                return self.notes.push("too many eyes".into());
            }
            self.scene.short.push(Joint { at: world.out(at + face.on(v(0.0, 0.0, 0.6 * r))), r: r * world.size });
            if lid < 0.95 {
                let mut stuff = Stuff::new(Kind::Eye, eye.white);
                stuff.eye = Some(eye);
                let place = world.with(&Place { turn: gaze, size: 1.0, at });
                self.scene.parts.push(Part { shapes: vec![Shape { form: Form::Egg { at: V3::default(), r: v(r, r, r), turn: Turn::NONE }, blend: 0.0, cut: false }], ..Part::new(stuff, place) });
            }
            // The dark line of the lashes gives the eye its shape.
            let rim = r * if lid < 0.95 { 1.17 } else { 1.10 };
            let top = |x: f32| if lid < 0.95 { up } else { -0.22 * r } * (1.0 - (x / rim).powi(2)) - if lid < 0.95 { 0.0 } else { 0.05 * r };
            let on_lid = |x: f32, y: f32, out: f32| world.out(at + face.on(v(x, y, (rim * rim - x * x - y * y).max(0.0).sqrt()) * out));
            let pts = (0..=12)
                .map(|i| {
                    let x = (i as f32 / 6.0 - 1.0) * 0.93 * rim;
                    on_lid(x, top(x), 1.0)
                })
                .collect();
            let thick = if lid >= 0.95 { 0.24 } else if hairy { 0.20 } else { 0.12 };
            self.scene.lines.push(Line { pts, ink: v(0.012, 0.008, 0.007), w: r * world.size * thick, end: None, snap: false, alpha: 0.95, even: false, glow: false });
            if kind == Kind::Skin && self.scene.lines.len() + 20 < MOST_LINES {
                self.lashes(r * world.size, &|t, long| {
                    let x = t * 0.86 * rim;
                    let y = top(x);
                    [on_lid(x, y, 1.0), on_lid(x * (1.0 + 0.09 * long), y + (if lid < 0.95 { 0.07 } else { -0.14 }) * r * long, 1.0 + 0.09 * long)]
                });
                if lid < 0.95 {
                    self.lid_fold(&(0..=8).map(|i| { let x = (i as f32 / 4.0 - 1.0) * 0.80 * r; rel.out(at + face.on(v(x, up * (1.0 - (x / rim).powi(2)) + 0.24 * r, (r * r - x * x).max(0.0).sqrt() * 1.05))) }).collect::<Vec<_>>(), r * 0.10 * rel.size, ctx);
                }
            }
        }
    }

    /// Fine lashes along the upper lid. `at` gives root and tip for a place from -1 to 1.
    fn lashes(&mut self, r: f32, at: &dyn Fn(f32, f32) -> [V3; 2]) {
        let mut d = Dice::new(self.scene.seed, 5);
        for i in 0..17 {
            let t = i as f32 / 8.0 - 1.0;
            let [a, b] = at(t, d.from(0.7, 1.4));
            let mid = a.mix(b, 0.6);
            self.scene.lines.push(Line { pts: vec![a, mid, b], ink: v(0.014, 0.010, 0.009), w: r * 0.030, end: None, snap: false, alpha: 0.6, even: false, glow: false });
        }
    }

    /// The fold above an open lid.
    fn lid_fold(&mut self, pts: &[V3], w: f32, ctx: &mut Ctx) {
        if let Some(p) = self.part(ctx)
            && p.creases.len() < MOST_CREASES
        {
            let mid = pts[pts.len() / 2];
            p.creases.push(Crease { pts: pts.to_vec(), mid, reach: (pts[0] - mid).len() * 1.2 + w * 8.0, w, deep: 0.8 });
        }
    }

    /// Lips on a skin: two soft rolls along the line of the mouth, thin at the corners.
    /// Returns the line where they meet, laid onto the skin.
    fn lips(&mut self, pts: &[V3], a: &Args, at: &Place, ctx: &mut Ctx) -> Vec<V3> {
        let long: f32 = pts.windows(2).map(|w| (w[1] - w[0]).len()).sum::<f32>() * at.size;
        let full = a.or("full", long / at.size * 0.17).abs() * at.size;
        let ink = a.key_ink("lips").or(a.inks.first().copied());
        let line: Vec<V3> = bend(&pts.iter().map(|p| Joint { at: *p, r: 1.0 }).collect::<Vec<_>>()).iter().map(|j| at.out(j.at)).collect();
        let Some(p) = self.part(ctx) else { return line };
        let line: Vec<V3> = line.iter().map(|q| solid::onto(&p.shapes, *q, long * 0.5).unwrap_or(*q)).collect();
        let up = at.dir_out(v(0.0, 1.0, 0.0));
        let n = line.len();
        let roll = |shift: f32, thick: f32, dip: f32| -> Vec<Joint> {
            (0..n)
                .map(|i| {
                    let t = i as f32 / (n - 1) as f32 * 2.0 - 1.0;
                    let swell = (1.0 - t * t).max(0.0).powf(0.6);
                    // The bow of the upper lip has a small dip in its middle.
                    let bow = 1.0 - dip * (-(t / 0.13).powi(2)).exp();
                    let q = line[i] + up * (full * shift * swell * bow);
                    Joint { at: solid::onto(&p.shapes, q, long * 0.5).unwrap_or(q), r: full * thick * (0.25 + 0.75 * swell) }
                })
                .collect()
        };
        let mid = line[n / 2];
        let rolls = [(0.46, 0.44, 0.25), (-0.54, 0.55, 0.0)].map(|(shift, thick, dip)| roll(shift, thick, dip));
        for r in rolls {
            p.shapes.push(Shape { form: Form::Chain(r), blend: full * 0.4, cut: false });
        }
        if p.tints.len() < MOST_TINTS {
            let own = p.stuff.ink;
            let ink = ink.unwrap_or(own.mix(v(0.42, 0.10, 0.09), 0.42) * 0.80);
            p.tints.push(Tint { ink, spots: vec![Where::Line(line.iter().map(|q| *q - up * (full * 0.06)).collect(), full * 0.98)], soft: Some(full * 0.22), strength: 0.85, place: Place::HOME });
        }
        if p.creases.len() < MOST_CREASES {
            p.creases.push(Crease { pts: line.clone(), mid, reach: long, w: full * 0.15, deep: 1.8 });
        }
        line
    }

    /// A wet animal nose with nostrils and the groove below.
    fn nose(&mut self, a: &Args, ctx: &mut Ctx) {
        let q = a.shape();
        if q.len() < 4 {
            return;
        }
        let (at, r) = (v(q[0], q[1], q[2]), q[3].abs().max(1e-3));
        let mut inner = *ctx;
        let mut stuff = Stuff::new(Kind::Wet, a.inks.first().copied().unwrap_or(v(0.020, 0.015, 0.016)));
        stuff.gloss = 0.55;
        self.new_part(stuff, &mut inner);
        let egg = |x: f32, y: f32, z: f32, a: f32, b: f32, c: f32| Form::Egg { at: at + v(x, y, z) * r, r: v(a, b, c) * r, turn: Turn::NONE };
        let home = Place::HOME;
        self.add(egg(0.0, 0.12, 0.0, 1.0, 0.72, 0.8), 0.0, false, &home, &mut inner);
        self.add(egg(0.0, -0.35, 0.05, 0.55, 0.5, 0.6), 0.3 * r, false, &home, &mut inner);
        for s in [-1.0, 1.0] {
            self.add(egg(0.55 * s, 0.0, 0.72, 0.24, 0.20, 0.35), 0.12 * r, true, &home, &mut inner);
        }
        self.add(egg(0.0, -0.5, 0.7, 0.07, 0.5, 0.35), 0.08 * r, true, &home, &mut inner);
        self.scene.short.push(Joint { at: ctx.world.out(at), r: r * ctx.world.size });
    }

    fn line(&mut self, a: &Args, mouth: bool, ctx: &mut Ctx) {
        let pts: Vec<V3> = a.list(3).iter().filter(|p| p.len() >= 3).take(24).map(|p| v(p[0], p[1], p[2])).collect();
        if pts.len() < 2 {
            return;
        }
        let long: f32 = pts.windows(2).map(|w| (w[1] - w[0]).len()).sum();
        let on_skin = mouth && self.part(ctx).is_some_and(|p| p.stuff.kind == Kind::Skin && !p.shapes.is_empty());
        for r in repeats(a) {
            if on_skin {
                let at = ctx.rel.with(&r);
                self.lips(&pts, a, &at, ctx);
                continue;
            }
            let w = ctx.world.with(&r);
            if self.scene.lines.len() >= MOST_LINES {
                return self.notes.push(format!("only {MOST_LINES} lines are drawn"));
            }
            let end = a.num("to").map(|e| e.abs() * w.size);
            self.scene.lines.push(Line {
                end,
                even: false,
                glow: a.has("glow"),
                pts: pts.iter().map(|p| w.out(*p)).collect(),
                ink: a.inks.first().copied().unwrap_or(if mouth { v(0.045, 0.018, 0.015) } else { v(0.03, 0.02, 0.02) }),
                w: a.or("w", long * 0.02).abs() * w.size,
                snap: !a.has("free"),
                alpha: a.or("alpha", 0.85).clamp(0.0, 1.0),
            });
        }
    }
}

/// The turn that makes +z look along `d`.
fn aim(d: V3) -> Turn {
    let d = d.unit();
    Turn::new(d.x.atan2(d.z).to_degrees(), -d.y.clamp(-1.0, 1.0).asin().to_degrees(), 0.0)
}

fn find<'a>(nodes: &'a [Node], want: &str, deep: usize) -> Option<(&'a Args, &'a [Node])> {
    if deep > 12 {
        return None;
    }
    nodes.iter().find_map(|n| match n {
        Node::Group { name, how, kids } if name == want => Some((how, kids.as_slice())),
        Node::Group { kids, .. } => find(kids, want, deep + 1),
        _ => None,
    })
}

/// Points with thickness. A point without one takes that of the point before.
fn joints(list: &[Vec<f32>], usual: f32) -> Vec<Joint> {
    let mut r = usual;
    list.iter()
        .filter(|p| p.len() >= 3)
        .take(48)
        .map(|p| {
            r = p.get(3).copied().unwrap_or(r).abs().max(1e-4);
            Joint { at: v(p[0], p[1], p[2]), r }
        })
        .collect()
}

/// The shape of one row and its usual blend size (its own thickness).
fn form(kind: &str, a: &Args) -> Option<(Form, f32)> {
    let n = a.shape();
    let at = || Some(v(*n.first()?, *n.get(1)?, *n.get(2)?));
    let g = |i: usize| n.get(i).copied().map(|x| x.abs().max(1e-4));
    let turn = turned(a);
    Some(match kind {
        "ball" => {
            let r = g(3)?;
            // A ball with three radii is an egg.
            let r = v(r, g(4).unwrap_or(r), g(5).unwrap_or(r));
            (Form::Egg { at: at()?, r, turn }, r.x.min(r.y).min(r.z))
        }
        "egg" => {
            let r = g(3)?;
            let r = v(r, g(4).unwrap_or(r), g(5).unwrap_or(r));
            (Form::Egg { at: at()?, r, turn }, r.x.min(r.y).min(r.z))
        }
        "cone" | "chain" | "leaf" => {
            let line = joints(&a.list(4), a.or("r", 0.2));
            if line.len() < 2 {
                return None;
            }
            let thin = line.iter().map(|j| j.r).sum::<f32>() / line.len() as f32;
            let line = if kind == "cone" && line.len() == 2 { line } else { bend(&line) };
            if kind == "leaf" {
                let long: f32 = line.windows(2).map(|w| (w[1].at - w[0].at).len()).sum();
                let along = (line[line.len() - 1].at - line[0].at).unit();
                let face = a.v3("face").unwrap_or(v(0.0, 0.0, 1.0)).along(along);
                let face = if face.len() < 1e-3 { along.side() } else { face.unit() };
                let folds = a.or("folds", 0.0).clamp(0.0, 12.0);
                (Form::Leaf { line, face, cup: a.or("cup", 0.0).clamp(-2.0, 2.0), thick: a.or("thick", long * 0.02).abs().max(1e-4), folds }, thin * 0.2)
            } else {
                (Form::Chain(line), thin)
            }
        }
        "rod" => {
            let line = joints(&a.list(4), a.or("r", 0.2));
            if line.len() < 2 {
                // `rod x y z r h axis z`
                let (r, h) = (g(3)?, g(4)?);
                let d = turn.on(stand(axis_of(a)).on(v(0.0, h * 0.5, 0.0)));
                return Some((Form::Rod { a: at()? - d, b: at()? + d, ra: r, rb: r, round: a.or("round", r.min(h) * 0.06).abs() }, r.min(h) * 0.1));
            }
            let (p, q) = (line[0], line[1]);
            let round = a.or("round", p.r.min(q.r) * 0.06).abs();
            (Form::Rod { a: p.at, b: q.at, ra: p.r, rb: q.r, round }, p.r.min(q.r) * 0.1)
        }
        "box" => {
            let half = v(g(3)?, g(4).or(g(3))?, g(5).or(g(3))?) * 0.5;
            let small = half.x.min(half.y).min(half.z);
            (Form::Box { at: at()?, half, turn, round: a.or("round", small * 0.12).abs().min(small) }, small * 0.1)
        }
        "roof" => {
            let half = v(g(3)? * 0.5, g(4).or(g(3))?, g(5).or(g(3))? * 0.5);
            let small = half.x.min(half.y).min(half.z);
            (Form::Roof { at: at()?, half, turn, thick: a.or("thick", 0.0).abs().min(small) }, small * 0.1)
        }
        "lathe" => {
            let mut pairs: Vec<[f32; 2]> = Vec::new();
            let c = if a.points.len() > 1 {
                let first = &a.points[0];
                let from = if first.len() >= 3 && !a.has("at") { 3 } else { 0 };
                pairs.extend(first[from..].chunks(2).filter(|p| p.len() == 2).map(|p| [p[0], p[1]]));
                pairs.extend(a.points[1..].iter().flat_map(|p| p.chunks(2)).filter(|p| p.len() == 2).map(|p| [p[0], p[1]]));
                a.v3("at").unwrap_or(if from == 3 { v(first[0], first[1], first[2]) } else { V3::default() })
            } else {
                pairs.extend(n[3.min(n.len())..].chunks(2).filter(|p| p.len() == 2).map(|p| [p[0], p[1]]));
                at()?
            };
            pairs.truncate(40);
            if pairs.len() < 2 {
                return None;
            }
            pairs.iter_mut().for_each(|p| p[1] = p[1].abs());
            if a.has("smoothed") {
                pairs = bend(&pairs.iter().map(|p| Joint { at: v(0.0, p[0], 0.0), r: p[1].max(1e-4) }).collect::<Vec<_>>()).iter().map(|j| [j.at.y, j.r]).collect();
            }
            let big = pairs.iter().map(|p| p[1]).fold(0.0, f32::max);
            (Form::Lathe { at: c, turn: turn.then_after(stand(axis_of(a))), line: pairs }, big * 0.1)
        }
        "hull" => return hull(a),
        "hoop" => {
            let (big, r) = (g(3)?, g(4)?);
            (Form::Hoop { at: at()?, turn: turn.then_after(stand(axis_of(a))), big, r }, r * 0.3)
        }
        _ => return None,
    })
}

/// `hull x y z width height, ...`: a smooth body through its sections. It may run any way;
/// when it stands upright the height of a section is its depth.
fn hull(a: &Args) -> Option<(Form, f32)> {
    let pts: Vec<Vec<f32>> = a.list(5).into_iter().filter(|p| p.len() >= 4).take(40).collect();
    if pts.len() < 2 {
        return None;
    }
    let at = |p: &Vec<f32>| v(p[0], p[1], p[2]);
    let axis = at(&pts[pts.len() - 1]) - at(&pts[0]);
    let flat = v(axis.x, 0.0, axis.z);
    let up = v(0.0, 1.0, 0.0);
    let (x, y, z) = if flat.len() > axis.y.abs() * 0.7 { (up.cross(flat.unit()), up, flat.unit()) } else { (v(-1.0, 0.0, 0.0), v(0.0, 0.0, 1.0), up) };
    let turn = Turn(v(x.x, y.x, z.x), v(x.y, y.y, z.y), v(x.z, y.z, z.z));
    // The middle of a section and its two sizes run along the same soft curve.
    // Broad bodies show every corner, so they are cut finer than limbs.
    let cuts = (60 / pts.len()).clamp(4, 14);
    let bend = |j: &[Joint]| bend_in(j, cuts);
    let middle = bend(&pts.iter().map(|p| Joint { at: turn.back(at(p)), r: p[3].abs().max(1e-4) }).collect::<Vec<_>>());
    let sizes = bend(&pts.iter().map(|p| Joint { at: turn.back(at(p)), r: p.get(4).copied().unwrap_or(p[3]).abs().max(1e-4) }).collect::<Vec<_>>());
    let mut line: Vec<Section> = middle.iter().zip(&sizes).map(|(m, s)| Section { at: m.at, wide: m.r * 0.5, high: s.r * 0.5 }).collect();
    line.sort_by(|a, b| a.at.z.total_cmp(&b.at.z));
    let small = line.iter().map(|s| s.wide.min(s.high)).fold(0.0, f32::max);
    Some((Form::Hull { turn, line, square: a.or("square", 0.35).clamp(0.0, 1.0) }, small * 0.15))
}

/// A soft curve through the joints instead of corners.
fn bend(j: &[Joint]) -> Vec<Joint> {
    bend_in(j, if j.len() > 12 { 3 } else { 5 })
}

fn bend_in(j: &[Joint], cuts: usize) -> Vec<Joint> {
    let n = j.len();
    if n < 3 {
        return j.to_vec();
    }
    let mut out = Vec::with_capacity(n * cuts);
    for i in 0..n - 1 {
        let (a, b, c, d) = (j[i.saturating_sub(1)], j[i], j[i + 1], j[(i + 2).min(n - 1)]);
        for k in 0..cuts {
            let t = k as f32 / cuts as f32;
            let f = |a: f32, b: f32, c: f32, d: f32| 0.5 * (2.0 * b + (c - a) * t + (2.0 * a - 5.0 * b + 4.0 * c - d) * t * t + (3.0 * b - a - 3.0 * c + d) * t * t * t);
            let at = v(f(a.at.x, b.at.x, c.at.x, d.at.x), f(a.at.y, b.at.y, c.at.y, d.at.y), f(a.at.z, b.at.z, c.at.z, d.at.z));
            let (lo, hi) = (b.r.min(c.r), b.r.max(c.r));
            out.push(Joint { at, r: f(a.r, b.r, c.r, d.r).clamp(lo, hi) });
        }
    }
    out.push(j[n - 1]);
    out
}

/// The same shape at another place.
fn moved(f: &Form, p: &Place) -> Form {
    let j = |l: &[Joint]| l.iter().map(|j| Joint { at: p.out(j.at), r: j.r * p.size }).collect::<Vec<_>>();
    let k = p.size;
    match f {
        Form::Egg { at, r, turn } => Form::Egg { at: p.out(*at), r: *r * k, turn: p.turn.then_after(*turn) },
        Form::Chain(l) => Form::Chain(j(l)),
        Form::Rod { a, b, ra, rb, round } => Form::Rod { a: p.out(*a), b: p.out(*b), ra: ra * k, rb: rb * k, round: round * k },
        Form::Roof { at, half, turn, thick } => Form::Roof { at: p.out(*at), half: *half * k, turn: p.turn.then_after(*turn), thick: thick * k },
        Form::Box { at, half, turn, round } => Form::Box { at: p.out(*at), half: *half * k, turn: p.turn.then_after(*turn), round: round * k },
        Form::Lathe { at, turn, line } => Form::Lathe { at: p.out(*at), turn: p.turn.then_after(*turn), line: line.iter().map(|q| [q[0] * k, q[1] * k]).collect() },
        Form::Leaf { line, face, cup, thick, folds } => Form::Leaf { line: j(line), face: p.dir_out(*face), cup: *cup, thick: thick * k, folds: *folds },
        Form::Hull { turn, line, square } => {
            let now = p.turn.then_after(*turn);
            Form::Hull { turn: now, line: line.iter().map(|s| Section { at: now.back(p.out(turn.on(s.at))), wide: s.wide * k, high: s.high * k }).collect(), square: *square }
        }
        Form::Hoop { at, turn, big, r } => Form::Hoop { at: p.out(*at), turn: p.turn.then_after(*turn), big: big * k, r: r * k },
        Form::Lid { at, turn, r, up, down } => Form::Lid { at: p.out(*at), turn: p.turn.then_after(*turn), r: r * k, up: up * k, down: down * k },
    }
}
