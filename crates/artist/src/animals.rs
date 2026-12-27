//! Animals from one row: `animal fox at x y z walk #coat`. The bones come first, each species
//! with its own measures; flesh, coat and markings are laid around them in the scene language.

use crate::made::{Sheet, hex};
use crate::math::{Dice, V3, linear, mix, v};
use crate::words::{AXIS, Args, INK, Key, Known, Row, args};

const ANIMALS: &Known = &[
    ("at", 3), ("turn", 1), ("tilt", 1), ("roll", 1), ("size", 1), ("high", 1), ("mirror", 0), ("times", 1), ("step", 3), ("ring", 1), ("axis", AXIS),
    ("fox", 0), ("dog", 0), ("puppy", 0), ("cat", 0), ("kitten", 0), ("wolf", 0), ("horse", 0), ("foal", 0), ("deer", 0), ("stag", 0), ("cow", 0), ("lion", 0), ("lioness", 0), ("bear", 0), ("rabbit", 0), ("bird", 0), ("kind", 0),
    ("stand", 0), ("walk", 0), ("sit", 0), ("lie", 0), ("sleep", 0), ("run", 0), ("graze", 0), ("fly", 0),
    ("standing", 0), ("walking", 0), ("sitting", 0), ("lying", 0), ("sleeping", 0), ("asleep", 0), ("running", 0), ("grazing", 0), ("flying", 0), ("curled", 0), ("jump", 0),
    ("eyes", INK), ("belly", INK), ("legs", INK), ("mane", INK), ("nose", INK), ("back", INK), ("patches", INK + 1), ("stripes", INK + 1), ("spots", INK + 1), ("collar", INK), ("saddle", INK),
    ("coat", 1), ("long", 1), ("short", 0), ("fluffy", 0), ("fluff", 1), ("curl", 1), ("fat", 1), ("thin", 1), ("look", 1), ("nod", 1), ("ears", INK), ("floppy", 0), ("pointed", 0), ("antlers", 0), ("horns", 0), ("young", 0),
];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kin {
    Fox,
    Wolf,
    Dog,
    Cat,
    Lion,
    Bear,
    Rabbit,
    Horse,
    Cow,
    Deer,
    Bird,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Pose {
    Stand,
    Walk,
    Run,
    Sit,
    Lie,
    Sleep,
    Graze,
    Fly,
}

/// The measures of one species, in shares of the height at the shoulder.
struct Frame {
    /// Height at the shoulder in metres.
    high: f32,
    /// From the point of the shoulder to the hip.
    long: f32,
    /// Depth and half width of the chest, thickness of the loin.
    chest: f32,
    wide: f32,
    loin: f32,
    /// Neck: length, angle above the level, radius at the shoulder and at the head.
    neck: (f32, f32, f32, f32),
    /// Length of the head and how far it looks down.
    head: f32,
    nod: f32,
    /// Heights of elbow, wrist, fetlock, then stifle, hock, fetlock of the hind leg.
    fore: [f32; 3],
    hind: [f32; 3],
    /// Radius of the leg at elbow, wrist, foot; of the thigh.
    leg: [f32; 3],
    thigh: f32,
    /// Tail: length and radius.
    tail: (f32, f32),
    /// Hair length on the body.
    hair: f32,
    hoof: bool,
}

fn frame(k: Kin) -> Frame {
    let f = Frame { high: 0.4, long: 0.94, chest: 0.42, wide: 0.150, loin: 0.35, neck: (0.33, 42.0, 0.122, 0.072), head: 0.45, nod: 6.0, fore: [0.52, 0.21, 0.07], hind: [0.54, 0.25, 0.07], leg: [0.058, 0.034, 0.038], thigh: 0.135, tail: (0.98, 0.120), hair: 0.105, hoof: false };
    match k {
        Kin::Fox => f,
        Kin::Wolf => Frame { high: 0.80, long: 0.88, chest: 0.46, wide: 0.150, loin: 0.385, neck: (0.34, 30.0, 0.150, 0.085), head: 0.40, nod: 8.0, fore: [0.53, 0.21, 0.07], leg: [0.060, 0.034, 0.044], thigh: 0.150, tail: (0.62, 0.085), hair: 0.095, ..f },
        Kin::Dog => Frame { high: 0.56, long: 0.83, chest: 0.46, wide: 0.150, loin: 0.385, neck: (0.33, 48.0, 0.125, 0.082), head: 0.43, nod: 8.0, fore: [0.51, 0.20, 0.07], leg: [0.060, 0.037, 0.046], thigh: 0.150, tail: (0.62, 0.050), hair: 0.050, ..f },
        Kin::Cat => Frame { high: 0.26, long: 1.00, chest: 0.44, wide: 0.150, loin: 0.420, neck: (0.22, 40.0, 0.120, 0.086), head: 0.43, nod: 4.0, fore: [0.52, 0.20, 0.07], hind: [0.55, 0.24, 0.07], leg: [0.064, 0.040, 0.048], thigh: 0.155, tail: (1.02, 0.050), hair: 0.075, ..f },
        Kin::Lion => Frame { high: 1.10, long: 0.98, chest: 0.47, wide: 0.150, loin: 0.385, neck: (0.28, 28.0, 0.155, 0.098), head: 0.40, nod: 8.0, fore: [0.53, 0.20, 0.07], hind: [0.55, 0.24, 0.07], leg: [0.080, 0.052, 0.070], thigh: 0.170, tail: (0.86, 0.030), hair: 0.024, ..f },
        Kin::Bear => Frame { high: 1.05, long: 0.86, chest: 0.60, wide: 0.225, loin: 0.52, neck: (0.26, 14.0, 0.195, 0.125), head: 0.44, nod: 10.0, fore: [0.50, 0.19, 0.08], hind: [0.50, 0.20, 0.07], leg: [0.120, 0.088, 0.100], thigh: 0.215, tail: (0.08, 0.05), hair: 0.085, ..f },
        Kin::Rabbit => Frame { high: 0.20, long: 0.95, chest: 0.52, wide: 0.200, loin: 0.52, neck: (0.18, 46.0, 0.15, 0.115), head: 0.50, nod: 4.0, fore: [0.44, 0.17, 0.07], hind: [0.52, 0.20, 0.06], leg: [0.070, 0.055, 0.060], thigh: 0.19, tail: (0.14, 0.09), hair: 0.085, ..f },
        Kin::Horse => Frame { high: 1.60, long: 0.76, chest: 0.46, wide: 0.150, loin: 0.425, neck: (0.55, 47.0, 0.148, 0.072), head: 0.435, nod: 44.0, fore: [0.55, 0.30, 0.10], hind: [0.56, 0.33, 0.11], leg: [0.056, 0.027, 0.026], thigh: 0.160, tail: (0.62, 0.06), hair: 0.009, hoof: true },
        Kin::Cow => Frame { high: 1.40, long: 0.95, chest: 0.54, wide: 0.205, loin: 0.545, neck: (0.36, 18.0, 0.150, 0.092), head: 0.40, nod: 34.0, fore: [0.47, 0.25, 0.09], hind: [0.50, 0.31, 0.10], leg: [0.066, 0.034, 0.036], thigh: 0.165, tail: (0.66, 0.022), hair: 0.012, hoof: true },
        Kin::Deer => Frame { high: 0.95, long: 0.78, chest: 0.40, wide: 0.125, loin: 0.345, neck: (0.47, 58.0, 0.098, 0.052), head: 0.33, nod: 16.0, fore: [0.55, 0.30, 0.09], hind: [0.57, 0.34, 0.10], leg: [0.040, 0.020, 0.018], thigh: 0.135, tail: (0.13, 0.04), hair: 0.022, hoof: true },
        Kin::Bird => Frame { high: 0.14, ..f },
    }
}

struct Beast {
    kin: Kin,
    pose: Pose,
    f: Frame,
    coat: V3,
    dark: V3,
    belly: Option<V3>,
    legs: Option<V3>,
    mane: V3,
    nose: V3,
    eyes: V3,
    ears: Option<V3>,
    marks: Vec<(String, V3)>,
    collar: Option<V3>,
    saddle: Option<V3>,
    look: f32,
    nod: f32,
    floppy: bool,
    antlers: bool,
    horns: bool,
    wool: (f32, f32),
}

/// Which animal a row means: `animal fox`, or `fox` alone.
pub fn kin(w: &str) -> Option<Kin> {
    Some(match w {
        "fox" => Kin::Fox,
        "wolf" => Kin::Wolf,
        "dog" | "puppy" => Kin::Dog,
        "cat" | "kitten" => Kin::Cat,
        "lion" | "lioness" => Kin::Lion,
        "bear" => Kin::Bear,
        "rabbit" | "hare" | "bunny" => Kin::Rabbit,
        "horse" | "foal" | "pony" => Kin::Horse,
        "cow" | "bull" => Kin::Cow,
        "deer" | "stag" | "doe" => Kin::Deer,
        "bird" | "robin" | "sparrow" => Kin::Bird,
        _ => return None,
    })
}

/// The text of an animal and the words of the row that place it.
pub fn build(r: &Row) -> (String, Args) {
    let mut a = args(&r.rest, ANIMALS);
    let first = ANIMALS.iter().find(|k| k.0 != "kind" && a.has(k.0) && kin(k.0).is_some()).map(|k| k.0);
    let name = if r.name == "animal" { first.unwrap_or("dog") } else { r.name.as_str() };
    let k = kin(name).unwrap_or(Kin::Dog);
    let b = Beast::new(k, name, &a, r.no);
    // `size` and `high` both mean the height at the shoulder, for a bird from beak to tail.
    let high = a.num("high").or(a.num("size")).unwrap_or(b.f.high).abs().max(1e-3);
    a.keys.retain(|k| k.name != "size");
    a.keys.push(Key { name: "size", nums: vec![high], ink: None, axis: None });
    if !a.has("turn") {
        // From the side and a little from the front an animal shows itself best.
        a.keys.push(Key { name: "turn", nums: vec![if b.pose == Pose::Sleep { 20.0 } else { 56.0 }], ink: None, axis: None });
    }
    let mut s = Sheet::default();
    match k {
        Kin::Bird => b.bird(&mut s),
        Kin::Rabbit if !matches!(b.pose, Pose::Run | Pose::Walk) => b.crouch(&mut s),
        _ if b.pose == Pose::Sleep && !b.f.hoof && k != Kin::Bear => b.curled(&mut s),
        _ => b.whole(&mut s),
    }
    (s.0, a)
}

/// One leg after its bones have been turned: shoulder or hip, elbow or stifle, wrist or hock, fetlock, toe.
type Leg = [V3; 5];

impl Beast {
    fn new(k: Kin, name: &str, a: &Args, no: usize) -> Beast {
        let has = |w: &str| a.has(w);
        let hexed = |r: f32, g: f32, b: f32| linear(v(r, g, b));
        let mut f = frame(k);
        let pose = if has("run") || has("running") || has("jump") {
            Pose::Run
        } else if has("walk") || has("walking") {
            Pose::Walk
        } else if has("sleep") || has("sleeping") || has("asleep") || has("curled") {
            Pose::Sleep
        } else if has("sit") || has("sitting") {
            if f.hoof { Pose::Lie } else { Pose::Sit }
        } else if has("lie") || has("lying") {
            Pose::Lie
        } else if has("graze") || has("grazing") {
            Pose::Graze
        } else if has("fly") || has("flying") {
            Pose::Fly
        } else {
            Pose::Stand
        };
        let young = matches!(name, "puppy" | "kitten" | "foal") || has("young");
        if young {
            f.high *= if f.hoof { 0.62 } else { 0.55 };
            f.head *= if f.hoof { 1.10 } else { 1.18 };
            f.long *= if f.hoof { 0.84 } else { 0.94 };
        }
        let (coat, dark, belly, legs, eyes, nose) = match k {
            Kin::Fox => (hexed(0.80, 0.40, 0.13), hexed(0.55, 0.23, 0.08), Some(hexed(0.96, 0.92, 0.85)), Some(hexed(0.13, 0.09, 0.08)), hexed(0.72, 0.46, 0.12), hexed(0.09, 0.08, 0.09)),
            Kin::Wolf => (hexed(0.52, 0.49, 0.45), hexed(0.25, 0.23, 0.22), Some(hexed(0.84, 0.81, 0.76)), Some(hexed(0.68, 0.63, 0.56)), hexed(0.80, 0.60, 0.20), hexed(0.09, 0.08, 0.09)),
            Kin::Dog => (hexed(0.80, 0.62, 0.38), hexed(0.62, 0.43, 0.23), Some(hexed(0.92, 0.80, 0.60)), None, hexed(0.32, 0.19, 0.10), hexed(0.10, 0.08, 0.08)),
            Kin::Cat => (hexed(0.52, 0.47, 0.42), hexed(0.30, 0.26, 0.23), Some(hexed(0.88, 0.84, 0.78)), None, hexed(0.55, 0.62, 0.22), hexed(0.70, 0.40, 0.38)),
            Kin::Lion => (hexed(0.79, 0.62, 0.39), hexed(0.65, 0.46, 0.26), Some(hexed(0.90, 0.80, 0.63)), None, hexed(0.74, 0.50, 0.16), hexed(0.24, 0.15, 0.13)),
            Kin::Bear => (hexed(0.40, 0.26, 0.16), hexed(0.22, 0.13, 0.08), None, Some(hexed(0.24, 0.15, 0.10)), hexed(0.22, 0.13, 0.07), hexed(0.09, 0.08, 0.08)),
            Kin::Rabbit => (hexed(0.58, 0.47, 0.35), hexed(0.38, 0.29, 0.21), Some(hexed(0.92, 0.88, 0.82)), None, hexed(0.20, 0.11, 0.07), hexed(0.62, 0.40, 0.36)),
            Kin::Horse => (hexed(0.47, 0.26, 0.14), hexed(0.29, 0.14, 0.08), None, Some(hexed(0.12, 0.09, 0.08)), hexed(0.18, 0.10, 0.06), hexed(0.20, 0.15, 0.14)),
            Kin::Cow => (hexed(0.90, 0.87, 0.82), hexed(0.76, 0.71, 0.65), None, None, hexed(0.16, 0.09, 0.06), hexed(0.46, 0.33, 0.31)),
            Kin::Deer => (hexed(0.62, 0.41, 0.24), hexed(0.44, 0.27, 0.16), Some(hexed(0.90, 0.83, 0.72)), None, hexed(0.13, 0.08, 0.05), hexed(0.10, 0.08, 0.08)),
            Kin::Bird => (hexed(0.45, 0.35, 0.26), hexed(0.28, 0.21, 0.16), Some(hexed(0.86, 0.80, 0.70)), None, hexed(0.06, 0.04, 0.04), hexed(0.30, 0.24, 0.20)),
        };
        // A colour of its own changes the whole coat; the usual markings then follow it.
        let own = a.inks.first().copied();
        let coat_ink = own.unwrap_or(coat);
        let dark = a.inks.get(1).copied().or(a.key_ink("back")).unwrap_or(if own.is_some() { crate::skin::deeper(coat_ink).mix(coat_ink, 0.35) } else { dark });
        let pale = coat_ink.mix(hexed(0.97, 0.94, 0.88), 0.55);
        let keeps = matches!(k, Kin::Fox);
        let belly = a.key_ink("belly").or(if own.is_some() && !keeps { belly.map(|_| pale) } else { belly });
        let legs = a.key_ink("legs").or(if own.is_some() && !keeps && k != Kin::Horse { None } else if own.is_some() && k == Kin::Horse && coat_ink.grey() > 0.35 { None } else { legs });
        let mut marks: Vec<(String, V3)> = Vec::new();
        let mark = |w: &str, usual: f32| a.key(w).map(|k| (k.nums.first().copied().unwrap_or(usual), k.ink.unwrap_or(dark * 0.5)));
        if let Some((n, c)) = mark("patches", if k == Kin::Cow { 0.30 } else { 0.26 }) {
            marks.push((format!("patches {n} .50 soft .012"), c));
        } else if k == Kin::Cow && own.is_none() {
            marks.push(("patches .42 .52 soft .008".into(), hexed(0.11, 0.09, 0.09)));
        }
        if let Some((n, c)) = mark("stripes", 0.13) {
            marks.push((format!("stripes {n} axis z above .30 soft .02 strength .85"), c));
        } else if k == Kin::Cat && own.is_none() {
            marks.push(("stripes .105 axis z above .34 soft .03 strength .75".into(), hexed(0.17, 0.14, 0.12)));
        }
        if let Some((n, c)) = mark("spots", 0.10) {
            marks.push((format!("spots {n} .42 above .35 soft .01 strength .9"), c));
        } else if k == Kin::Deer && young {
            marks.push(("spots .11 .32 above .55 soft .01 strength .7".into(), hexed(0.95, 0.90, 0.80)));
        }
        let mane = a.key_ink("mane").unwrap_or(match k {
            Kin::Lion => hexed(0.42, 0.23, 0.11),
            Kin::Horse => coat_ink.mix(hexed(0.09, 0.06, 0.05), 0.88),
            _ => dark,
        });
        let k_long = a.num("coat").or(a.num("long")).map(|x| x.clamp(0.0, 4.0)).unwrap_or(if has("fluffy") || has("long") { 1.7 } else if has("short") { 0.45 } else { 1.0 });
        f.hair *= k_long;
        let fat = a.flag("fat", 0.6, 0.0).clamp(0.0, 1.0) - a.flag("thin", 0.6, 0.0).clamp(0.0, 1.0);
        (f.chest, f.wide, f.loin) = (f.chest * (1.0 + 0.10 * fat), f.wide * (1.0 + 0.32 * fat), f.loin * (1.0 + 0.30 * fat));
        let mut d = Dice::new(77, no as u64);
        Beast {
            kin: k,
            pose,
            coat: coat_ink,
            dark,
            belly,
            legs,
            mane,
            nose: a.key_ink("nose").unwrap_or(nose),
            eyes: a.key_ink("eyes").unwrap_or(eyes),
            ears: a.key_ink("ears").or((k == Kin::Fox).then(|| hexed(0.12, 0.08, 0.07))),
            marks,
            collar: a.key("collar").map(|k| k.ink.unwrap_or(hexed(0.65, 0.12, 0.10))),
            saddle: a.key("saddle").map(|k| k.ink.unwrap_or(hexed(0.35, 0.18, 0.09))),
            look: a.num("look").unwrap_or(if matches!(pose, Pose::Run | Pose::Graze | Pose::Sleep) { 0.0 } else { -14.0 + d.off(6.0) }).clamp(-110.0, 110.0),
            nod: a.num("nod").unwrap_or(0.0).clamp(-60.0, 80.0),
            floppy: has("floppy") || (k == Kin::Dog && !has("pointed")),
            antlers: has("antlers") || name == "stag",
            horns: has("horns") || name == "bull",
            wool: (a.or("fluff", if has("fluffy") { 0.5 } else { 0.22 }), a.or("curl", 0.0)),
            f,
        }
    }

    /// The bones of the four legs in this pose, before the body is set on the ground: fore left, fore right, hind left, hind right.
    fn legs(&self) -> [Leg; 4] {
        let f = &self.f;
        let l = f.long;
        // Upper arm, forearm, hand, toes; thigh, shin, foot, toes, as they stand.
        let hoof = if f.hoof { 1.0 } else { 0.0 };
        let fore: [V3; 5] = [v(f.wide * 0.62, f.fore[0] + 0.17, l * 0.5 + 0.02), v(f.wide * 0.70, f.fore[0], l * 0.5 - 0.10), v(f.wide * 0.62, f.fore[1], l * 0.5 - 0.075), v(f.wide * 0.62, f.fore[2], l * 0.5 - 0.055 - 0.015 * hoof), v(f.wide * 0.64, 0.028, l * 0.5 - 0.005 + 0.015 * hoof)];
        let hind: [V3; 5] = [v(f.wide * 0.55, 0.78, -l * 0.5), v(f.wide * 0.72, f.hind[0], -l * 0.5 + 0.135), v(f.wide * 0.60, f.hind[1], -l * 0.5 - 0.125), v(f.wide * 0.60, f.hind[2], -l * 0.5 - 0.085 + 0.02 * hoof), v(f.wide * 0.62, 0.028, -l * 0.5 - 0.03 + 0.02 * hoof)];
        // How far every bone swings forward, in degrees: upper, lower, hand or foot, toes.
        let swing: [[f32; 4]; 4] = match self.pose {
            Pose::Walk => [[16.0, 24.0, -26.0, -30.0], [-8.0, -20.0, -24.0, -14.0], [-12.0, -20.0, -26.0, -34.0], [16.0, 14.0, 20.0, 12.0]],
            Pose::Run => [[52.0, 66.0, 58.0, 50.0], [40.0, 72.0, 8.0, -20.0], [-42.0, -36.0, -62.0, -88.0], [-28.0, -26.0, -48.0, -74.0]],
            _ => [[7.0, 7.0, 4.0, 0.0], [-6.0, -6.0, -6.0, -2.0], [-9.0, -9.0, -10.0, -4.0], [8.0, 6.0, 8.0, 3.0]],
        };
        let swing = if f.hoof && self.pose == Pose::Run { [[44.0, 58.0, 48.0, 36.0], [36.0, 62.0, -52.0, -100.0], [-38.0, -30.0, -48.0, -70.0], [10.0, -8.0, -34.0, -66.0]] } else { swing };
        let turn = |leg: [V3; 5], s: [f32; 4], side: f32| -> Leg {
            let mut out = [v(leg[0].x * side, leg[0].y, leg[0].z); 5];
            for i in 0..4 {
                let b = leg[i + 1] - leg[i];
                let (sn, cs) = s[i].to_radians().sin_cos();
                // Forward means that the lower end moves towards +z.
                out[i + 1] = out[i] + v(b.x * side, b.y * cs - b.z * sn, b.z * cs - b.y * sn);
            }
            out
        };
        [turn(fore, swing[0], -1.0), turn(fore, swing[1], 1.0), turn(hind, swing[2], -1.0), turn(hind, swing[3], 1.0)]
    }

    fn fur(&self, s: &mut Sheet, name: &str, ink: V3, dark: V3, long: f32) {
        s.row(format!("part {name} fur {} {} long {long:.4} fluff {} curl {}", hex(ink), hex(dark), self.wool.0, self.wool.1));
    }

    /// Standing, walking, running, sitting, lying, grazing.
    fn whole(&self, s: &mut Sheet) {
        let f = &self.f;
        let l = f.long;
        let mut legs = self.legs();
        let sit = self.pose == Pose::Sit;
        let lie = matches!(self.pose, Pose::Lie | Pose::Sleep);
        // The trunk is one stiff piece: how far it leans back, and around which point.
        let mut lean = 0.0f32;
        let mut drop;
        let hip = v(0.0, 0.80, -l * 0.5);
        if sit {
            lean = match self.kin {
                Kin::Cat => 58.0,
                Kin::Bear => 62.0,
                _ => 50.0,
            };
            drop = 0.80 - 0.235;
        } else if lie {
            drop = 0.97 - f.chest * 0.99;
        } else {
            let low = legs.iter().map(|l| l[4].y).fold(f32::MAX, f32::min);
            drop = low - 0.028;
            if self.pose == Pose::Run {
                drop -= 0.10;
                lean = if f.hoof { 6.0 } else { 3.0 };
            }
        }
        let (sn, cs) = lean.to_radians().sin_cos();
        let up = |p: V3| {
            let q = p - hip;
            hip + v(q.x, q.y * cs + q.z * sn, q.z * cs - q.y * sn) - v(0.0, drop, 0.0)
        };
        if sit {
            let shoulder = up(v(0.0, f.fore[0] + 0.16, l * 0.5 - 0.02));
            for (i, side) in [(0, -1.0), (1, 1.0)] {
                let top = shoulder + v(side * f.wide * 0.60, 0.0, 0.0);
                let foot = v(side * f.wide * 0.52, 0.030, shoulder.z + 0.03 + 0.03 * i as f32);
                let wrist = v(side * f.wide * 0.56, f.fore[1] * 0.80, foot.z - 0.045);
                let elbow = v(side * f.wide * 0.80, mix(top.y, wrist.y, 0.42), mix(top.z, wrist.z, 0.42) - 0.055);
                legs[i] = [top, elbow, wrist, v(foot.x, f.fore[2] * 0.9, foot.z - 0.03), foot];
                let h = hip - v(0.0, drop, 0.0);
                let x = side * f.wide;
                legs[i + 2] = [h + v(x * 0.75, 0.01, 0.02), v(x * 1.30, 0.29, h.z + 0.29), v(x * 1.22, 0.055, h.z + 0.00), v(x * 1.35, 0.045, h.z + 0.20), v(x * 1.42, 0.030, h.z + 0.30)];
            }
        } else if lie {
            for (i, side) in [(0, -1.0), (1, 1.0)] {
                let x = side * f.wide;
                let z = l * 0.5;
                let h = -l * 0.5;
                legs[i] = if f.hoof {
                    // Folded under the chest.
                    [v(x * 0.7, f.chest * 0.62, z), v(x * 1.00, 0.13, z - 0.10), v(x * 0.95, 0.055, z + 0.16), v(x * 0.75, 0.040, z - 0.02), v(x * 0.70, 0.030, z - 0.08)]
                } else {
                    [v(x * 0.7, f.chest * 0.62, z), v(x * 1.05, 0.10, z - 0.10), v(x * 0.90, 0.045, z + 0.18 + 0.05 * i as f32), v(x * 0.86, 0.040, z + 0.31 + 0.05 * i as f32), v(x * 0.86, 0.030, z + 0.37 + 0.05 * i as f32)]
                };
                legs[i + 2] = [v(x * 0.75, 0.30, h), v(x * 1.45, 0.20, h + 0.27), v(x * 1.55, 0.060, h + 0.02), v(x * 1.62, 0.045, h + 0.22), v(x * 1.66, 0.032, h + 0.30)];
            }
        } else {
            for l in legs.iter_mut() {
                let top = up(l[0]);
                let by = top - l[0];
                for p in l.iter_mut() {
                    *p = *p + by;
                }
                // A leg that carries weight reaches the ground.
                let foot = l[4].y;
                if self.pose != Pose::Run && foot < 0.09 {
                    let k = (top.y - 0.028) / (top.y - foot).max(1e-3);
                    l[1..].iter_mut().for_each(|p| p.y = top.y - (top.y - p.y) * k);
                }
            }
        }
        // Tail first: it lies behind everything.
        let root = up(v(0.0, if f.hoof { 0.90 } else { 0.86 }, -l * 0.5 - 0.125));
        self.tail(s, root, sit, lie);

        self.fur(s, "coat", self.coat, self.dark, f.hair);
        s.row("comb 0 -.22 -1");
        // The trunk: withers, back, croup above; chest, belly, flank below.
        let w = f.wide * 2.0;
        let deep = 1.0 - f.chest;
        let slim = 0.97 - f.loin;
        let bull = if self.kin == Kin::Bear { 0.05 } else { 0.0 };
        let sec = |z: f32, top: f32, low: f32, wide: f32| (up(v(0.0, (top + low) * 0.5, z)), wide, top - low);
        let trunk = [
            sec(l * 0.5 + 0.135, 0.83, 0.62, w * 0.46),
            sec(l * 0.5 + 0.07, 0.93, deep + 0.075, w * 0.80),
            sec(l * 0.5 - 0.03, 0.985 + bull, deep + 0.005, w * 0.94),
            sec(l * 0.24, 0.965 + bull, deep - 0.005, w * 1.03),
            sec(0.0, 0.940, mix(deep, slim, 0.45), w * 1.06),
            sec(-l * 0.25, 0.945, slim, w * 0.94),
            sec(-l * 0.5 + 0.02, 0.965, slim + 0.045, w * 0.90),
            sec(-l * 0.5 - 0.09, 0.915, 0.665, w * 0.66),
            sec(-l * 0.5 - 0.145, 0.86, 0.74, w * 0.34),
        ];
        if sit || lean.abs() > 20.0 {
            // Leaning far back the slices would be cut askew: round links follow the spine instead.
            let pts: Vec<(V3, f32)> = trunk.iter().map(|(p, w, h)| (*p, (w * 0.5 + h * 0.5) * 0.5)).collect();
            s.chain(&[(pts[1].0, pts[1].1 * 0.92), (pts[2].0, pts[2].1), (pts[3].0, pts[3].1 * 1.02), (pts[4].0, pts[4].1), (pts[5].0, pts[5].1 * 1.08), (pts[6].0, pts[6].1 * 1.12), (pts[7].0, pts[7].1)], "");
            let chest = up(v(0.0, deep + 0.15, l * 0.5 + 0.03));
            s.egg(chest, v(f.wide * 0.80, 0.15, 0.13), "blend .10");
        } else {
            s.hull(&trunk, "square .06");
        }
        // Shoulder blade and upper arm, haunch and thigh stand out under the skin.
        for (i, leg) in legs.iter().enumerate() {
            self.leg(s, leg, i < 2, sit, lie);
        }
        for side in [-1.0f32, 1.0] {
            if !lie && !sit {
                s.chain(&[(up(v(side * f.wide * 0.50, 0.90, l * 0.5 - 0.06)), 0.075), (up(v(side * f.wide * 0.80, 0.72, l * 0.5 + 0.045)), 0.095)], "blend .09");
            } else {
                s.egg(up(v(side * f.wide * 0.66, 0.74, l * 0.5 + 0.02)), v(f.wide * 0.52, 0.17, 0.12), "blend .08");
            }
        }
        // Neck and head.
        let base = up(v(0.0, 0.82, l * 0.5 + 0.02));
        let (long, mut angle, r0, r1) = f.neck;
        let mut nod = f.nod + self.nod;
        match self.pose {
            Pose::Graze => (angle, nod) = (if f.hoof { -48.0 } else { -36.0 }, 62.0),
            Pose::Run => (angle, nod) = (angle * 0.62, nod * 0.8),
            Pose::Walk => angle *= 0.92,
            Pose::Sit => angle = angle.max(58.0).min(70.0),
            Pose::Sleep => (angle, nod) = (if f.hoof { 10.0 } else { -28.0 }, if f.hoof { 40.0 } else { 6.0 }),
            _ => {}
        }
        let (sn, cs) = angle.to_radians().sin_cos();
        let aside = (self.look * 0.35).to_radians().sin();
        let long = if self.pose == Pose::Graze { long * if f.hoof { 1.28 } else { 1.1 } } else { long };
        let mut end = base + v(aside * long * 0.5, sn * long, cs * long);
        if self.pose == Pose::Sleep {
            end.y = end.y.max(f.head * 0.30);
        }
        if self.pose == Pose::Graze {
            end.y = end.y.max(f.head * 0.62);
        }
        let bow = if f.hoof && self.pose != Pose::Graze { v(0.0, 0.055, -0.035) } else { v(0.0, 0.02, 0.0) };
        let mid = base.mix(end, 0.5) + bow;
        let front = up(v(0.0, 0.70, l * 0.5 + 0.055));
        s.chain(&[(base - v(0.0, 0.05, 0.05), r0 * 1.02), (mid, mix(r0, r1, 0.52)), (end, r1)], "blend .07");
        if !matches!(self.pose, Pose::Sleep) {
            // The throat runs down into the breast.
            s.chain(&[(front, r0 * 0.80), (mid.mix(front, 0.36), mix(r0, r1, 0.5) * 0.88), (end - v(0.0, r1 * 0.35, 0.0), r1 * 0.78)], "blend .07");
        }
        self.colours(s, legs[0][3].y.max(0.05), sit, lie, &front);
        // The hair gets short towards the feet and on the head.
        let low = if lie { 0.13 } else if sit { 0.22 } else { f.fore[0] * 0.80 };
        s.row(format!("trim .22 below {low:.3} soft {:.3}", low * 0.45));
        if f.hoof {
            let ink = if self.kin == Kin::Horse { "#4a3c33" } else { "#2c2520" };
            s.row(format!("part hoof wet {ink} gloss .25"));
            for p in &legs {
                let r = f.leg[2];
                let way = (p[4] - p[3]).unit();
                let on = p[4].y < 0.09;
                let (top, low) = if on { (p[4] + v(0.0, 0.016, 0.0), v(p[4].x, 0.0, p[4].z + 0.014)) } else { (p[4], p[4] + way * 0.05) };
                s.row(format!("rod {:.4} {:.4} {:.4} {:.4}, {:.4} {:.4} {:.4} {:.4}", top.x, top.y + 0.014, top.z, r * 1.08, low.x, low.y, low.z, r * 1.42));
            }
            self.fur(s, "neck", self.coat, self.dark, f.hair);
            s.row(format!("ball {:.4} {:.4} {:.4} {:.4}", end.x, end.y, end.z, r1 * 0.9));
        }
        let size = f.head;
        let at = end + v(aside * size * 0.10, size * 0.07, size * 0.16);
        s.row(format!("group head at {:.4} {:.4} {:.4} turn {:.1} tilt {:.1} size {size}", at.x, at.y, at.z, self.look, nod));
        self.head(s);
        s.row("end");
        if self.kin == Kin::Lion && self.mane.grey() < 2.0 && !matches!(self.pose, Pose::Fly) {
            self.lion_mane(s, base, end, front);
        }
        if self.kin == Kin::Horse {
            self.horse_mane(s, base, mid, end, nod, r1);
        }
        if let Some(c) = self.collar {
            let way = (end - base).unit();
            let q = base.mix(end, 0.78);
            s.row(format!("part collar cloth {}\nchain {:.4} {:.4} {:.4} {:.4}, {:.4} {:.4} {:.4} {:.4}", hex(c), q.x, q.y, q.z, mix(r0, r1, 0.75) * 1.16, q.x + way.x * 0.03, q.y + way.y * 0.03, q.z + way.z * 0.03, mix(r0, r1, 0.8) * 1.14));
        }
        if let Some(c) = self.saddle {
            let c = hex(c);
            let y = 0.955 - drop;
            s.row(format!("part saddle cloth {c} gloss .5"));
            s.row(format!("hull 0 {:.3} {:.3} {:.3} .10, 0 {:.3} .06 {:.3} .07, 0 {:.3} -.14 {:.3} .11 square .3", y + 0.03, l * 0.27, w * 0.6, y, w * 0.86, y + 0.045, w * 0.9));
            for side in [-1.0f32, 1.0] {
                let x = side * (f.wide * 1.06 + 0.012);
                s.row(format!("leaf {:.3} {:.3} .06 .13, {x:.3} {:.3} .07 .14, {x:.3} {:.3} .08 .11 face {side} 0 0 thick .014", x * 0.80, y, y - 0.16, y - 0.34));
            }
        }
    }

    fn colours(&self, s: &mut Sheet, foot: f32, sit: bool, lie: bool, breast: &V3) {
        let f = &self.f;
        let (deep, front) = (1.0 - f.chest, f.long * 0.5);
        for (w, c) in &self.marks {
            s.row(format!("tint {} {w}", hex(*c)));
        }
        if let Some(c) = self.belly {
            let c = hex(c);
            if !lie {
                s.row(format!("tint {c} under .45 above {:.3} strength .85", foot + 0.10));
            }
            if matches!(self.kin, Kin::Fox | Kin::Wolf | Kin::Cat | Kin::Dog) {
                // Throat and breast.
                s.row(format!("tint {c} near {:.3} {:.3} {:.3} {:.3} soft .06 strength .95", breast.x, breast.y - 0.02, breast.z + 0.13, if self.kin == Kin::Fox { 0.20 } else { 0.17 }));
            }
        }
        if let Some(c) = self.legs {
            let high = match self.kin {
                Kin::Fox => 0.27,
                Kin::Horse => 0.27,
                Kin::Wolf => 0.42,
                _ => 0.36,
            };
            if lie || sit {
                s.row(format!("tint {} below {:.3} front {:.3} soft .04 strength .92", hex(c), if lie { 0.11 } else { 0.24 }, front * if lie { 1.3 } else { 0.2 }));
            } else {
                s.row(format!("tint {} below {high} soft .06 strength .94", hex(c)));
            }
        }
        if matches!(self.kin, Kin::Fox | Kin::Wolf | Kin::Dog | Kin::Deer) && !sit {
            s.row(format!("tint {} up .72 above {:.3} strength .5", hex(self.dark), deep));
        }
    }

    fn leg(&self, s: &mut Sheet, p: &Leg, fore: bool, sit: bool, lie: bool) {
        let f = &self.f;
        let [r0, r1, r2] = f.leg;
        let side = p[1].x.signum();
        let short = "blend .05";
        if fore {
            s.chain(&[(p[0], r0 * 1.55), (p[1], r0 * 1.16)], "blend .10");
            s.chain(&[(p[1], r0 * 1.12), (p[1].mix(p[2], 0.35), r0 * 0.94), (p[2].mix(p[1], 0.12), r1 * 1.02), (p[2], r1 * 1.08), (p[3].mix(p[2], 0.45), r1 * 0.86), (p[3], r1 * 0.98)], short);
        } else {
            let t = f.thigh;
            if sit || lie {
                // The folded thigh lies as one round mass against the flank.
                let q = p[0].mix(p[1], 0.55);
                s.egg(q + v(-side * 0.02, 0.0, 0.0), v(t * 0.72, t * 1.05, t * 1.45), "blend .08");
                s.chain(&[(p[1], r0 * 1.15), (p[2], r1 * 1.15)], "blend .06");
            } else {
                s.chain(&[(p[0] + v(0.0, -0.01, -0.01), t * 0.98), (p[0].mix(p[1], 0.55) + v(side * 0.005, 0.0, -0.02), t * 0.86), (p[1], t * 0.60)], "blend .11");
                // Back of the thigh, down to the tendon above the hock.
                s.chain(&[(p[0] + v(0.0, -0.05, -0.07), t * 0.66), (p[1].mix(p[2], 0.45) + v(0.0, 0.01, -0.02), t * 0.46), (p[2] + v(0.0, 0.035, -0.012), r1 * 0.80)], "blend .08");
                s.chain(&[(p[1], t * 0.56), (p[1].mix(p[2], 0.5) + v(0.0, 0.0, 0.012), r0 * 1.04), (p[2], r1 * 1.18)], "blend .07");
            }
            s.chain(&[(p[2], r1 * 1.16), (p[2].mix(p[3], 0.4), r1 * 0.94), (p[3], r1 * 0.98)], short);
        }
        // The foot: a hoof on its pastern, or a paw with toes.
        let way = v(p[4].x - p[3].x, 0.0, p[4].z - p[3].z);
        let way = if way.len() < 0.004 { v(0.0, 0.0, 1.0) } else { way.unit() };
        let down = (p[4] - p[3]).unit();
        if f.hoof {
            let low = p[4] + v(0.0, 0.004, 0.0);
            s.chain(&[(p[3].mix(p[2], 0.08), r1 * 1.12), (p[3].mix(low, 0.55), r1 * 0.90), (low + v(0.0, 0.022, 0.0) - way * 0.004, r2 * 1.05)], "blend .012");
            return;
        }
        let flat = down.y > -0.86 || p[4].y < 0.06;
        let toe = if flat { way } else { down };
        let mid = p[4] + v(0.0, 0.004, 0.0) + toe * (r2 * 0.35);
        s.chain(&[(p[3], r1 * 1.0), (mid - toe * (r2 * 0.4) + v(0.0, 0.004, 0.0), r2 * 0.90), (mid + toe * (r2 * 0.55), r2 * 0.66)], "blend .03");
        let across = v(toe.z, 0.0, -toe.x).unit();
        for (k, out) in [(-1.35f32, 0.55f32), (-0.45, 0.85), (0.45, 0.85), (1.35, 0.55)] {
            let q = mid + toe * (r2 * out) + across * (r2 * 0.40 * k) - v(0.0, r2 * 0.16, 0.0);
            s.egg(q, v(r2 * 0.30, r2 * 0.36, r2 * 0.46), "blend .008");
        }
    }

    fn tail(&self, s: &mut Sheet, root: V3, sit: bool, lie: bool) {
        let f = &self.f;
        let (long, r) = f.tail;
        let low = |p: V3, r: f32| v(p.x, p.y.max(r * 0.9), p.z);
        let path = |pts: &[(f32, f32, f32)]| -> Vec<V3> { pts.iter().map(|(x, y, z)| root + v(*x, *y, *z) * long).collect() };
        let bushy = matches!(self.kin, Kin::Fox | Kin::Wolf);
        let run = self.pose == Pose::Run;
        let pts = if sit || lie {
            // It lies on the ground around the haunch.
            let d = root.y;
            vec![root, root + v(0.10, -d * 0.55, -0.12), root + v(0.26, -d + r * 0.7, -0.08) , root + v(f.wide * 2.2, -d + r * 0.8, 0.22 * long), root + v(f.wide * 2.1, -d + r * 0.5, 0.55 * long)]
        } else if run {
            path(&[(0.0, 0.0, 0.0), (0.0, 0.02, -0.25), (0.0, 0.0, -0.55), (0.0, 0.04, -0.82), (0.0, 0.10, -1.0)])
        } else {
            match self.kin {
                Kin::Cat => path(&[(0.0, 0.0, 0.0), (0.0, -0.06, -0.22), (0.02, -0.02, -0.46), (0.06, 0.20, -0.62), (0.10, 0.42, -0.60)]),
                Kin::Dog => path(&[(0.0, 0.0, 0.0), (0.0, -0.05, -0.24), (0.0, -0.02, -0.50), (0.0, 0.10, -0.76), (0.0, 0.28, -0.94)]),
                Kin::Fox => path(&[(0.0, 0.0, 0.0), (0.0, -0.10, -0.16), (0.02, -0.28, -0.42), (0.04, -0.40, -0.72), (0.05, -0.42, -0.98)]),
                Kin::Wolf => path(&[(0.0, 0.0, 0.0), (0.0, -0.14, -0.16), (0.0, -0.44, -0.30), (0.0, -0.74, -0.36), (0.0, -0.95, -0.36)]),
                Kin::Lion | Kin::Cow => path(&[(0.0, 0.0, 0.0), (0.0, -0.18, -0.12), (0.0, -0.46, -0.13), (0.02, -0.74, -0.12), (0.04, -0.95, -0.16)]),
                Kin::Horse => path(&[(0.0, 0.0, 0.0), (0.0, -0.08, -0.13), (0.01, -0.40, -0.20), (0.02, -0.75, -0.17), (0.03, -1.05, -0.16)]),
                _ => path(&[(0.0, 0.0, 0.0), (0.0, -0.10, -0.30), (0.0, -0.35, -0.55), (0.0, -0.65, -0.70), (0.0, -0.95, -0.75)]),
            }
        };
        let shape = match self.kin {
            Kin::Fox => [0.50, 0.95, 1.12, 0.98, 0.16],
            Kin::Wolf => [0.62, 0.95, 1.05, 0.85, 0.18],
            Kin::Dog | Kin::Cat => [1.05, 0.95, 0.84, 0.72, 0.42],
            Kin::Horse => [0.55, 0.85, 1.15, 0.95, 0.30],
            _ => [1.2, 0.9, 0.75, 0.68, 0.6],
        };
        let line: Vec<(V3, f32)> = pts.iter().zip(shape).map(|(p, k)| (low(*p, r * k), r * k)).collect();
        match self.kin {
            Kin::Horse => {
                s.row(format!("part tail hair {} {} long .30", hex(self.mane), hex(self.mane * 0.5)));
                s.chain(&line, "");
            }
            Kin::Lion | Kin::Cow => {
                self.fur(s, "tail", self.coat, self.dark, f.hair);
                s.chain(&line, "");
                let end = line[4].0;
                self.fur(s, "tuft", if self.kin == Kin::Cow { self.coat } else { self.mane * 0.7 }, self.mane * 0.4, 0.10);
                s.chain(&[(end + v(0.0, 0.05, 0.0), 0.022), (end - v(0.0, 0.03, 0.0), 0.042), (end - v(0.0, 0.10, 0.01), 0.012)], "");
            }
            _ => {
                self.fur(s, "tail", self.coat, self.dark, f.hair * if bushy { 1.55 } else { 0.95 });
                s.chain(&line, "");
                if self.kin == Kin::Fox {
                    s.row("tint #f4efe6 along .80 1");
                    s.row(format!("tint {} along .45 .80 strength .55", hex(self.dark)));
                } else if self.kin == Kin::Cat && self.marks.len() == 1 {
                    s.row(format!("tint {} bands 5 strength .7", hex(self.marks[0].1)));
                }
            }
        }
    }

    /// The head in its own frame: the middle of the skull at 0, the nose towards +z, 1 = from the
    /// back of the skull to the tip of the nose.
    fn head(&self, s: &mut Sheet) {
        let shut = if self.pose == Pose::Sleep { "closed" } else { "" };
        let eyes = hex(self.eyes);
        let nose = hex(self.nose);
        let pale = hex(self.belly.unwrap_or(self.coat.mix(v(0.8, 0.75, 0.68), 0.4)));
        let dark = hex(self.dark);
        let deep = hex(self.dark * 0.35);
        let ear = self.ears.map(hex).unwrap_or(dark.clone());
        let hair = self.f.hair / self.f.head;
        match self.kin {
            Kin::Fox | Kin::Wolf | Kin::Dog => {
                let (thick, wide): (f32, f32) = match self.kin {
                    Kin::Fox => (0.78, 1.0),
                    Kin::Wolf => (1.02, 1.04),
                    _ => (1.16, 1.02),
                };
                s.row(format!("egg 0 .02 -.04 {} .215 .27", 0.225 * wide));
                // Cheeks with their ruff, brow, bridge of the nose, muzzle, jaw.
                s.row(format!("egg {} -.075 .02 .13 .135 .17 blend .08 mirror", 0.125 * wide));
                s.row(format!("chain 0 .075 .13 {}, 0 -.005 .28 {}, 0 -.055 .44 {}, 0 -.075 .565 {} blend .07", 0.150, 0.100 * thick, 0.078 * thick, 0.066 * thick));
                s.row(format!("egg {} -.105 .47 {} {} .105 blend .04 mirror", 0.030 * thick, 0.050 * thick, 0.052 * thick));
                s.row(format!("chain 0 -.150 .10 .085, 0 -.150 .32 {}, 0 -.150 .50 {} blend .05", 0.060 * thick, 0.040 * thick));
                s.row("egg .085 .085 .165 .065 .045 .075 blend .05 mirror".to_string());
                s.row("comb from 0 -.05 .75");
                s.row(format!("trim {:.2} near 0 -.05 .30 .42 soft .16", if self.kin == Kin::Fox { 0.30 } else { 0.36 }));
                s.row(format!("trim {:.2} near 0 -.09 .56 .20 soft .08", 0.5));
                if self.kin == Kin::Fox {
                    s.row(format!("tint {pale} below -.085 front .02 soft .035 strength .97"));
                    s.row(format!("tint {pale} near .19 -.13 .04 .13 soft .05 mirror strength .95"));
                    s.row(format!("tint {dark} near .075 -.045 .36 .055 soft .03 mirror strength .55"));
                } else if self.kin == Kin::Wolf {
                    s.row(format!("tint {pale} below -.10 front -.05 soft .05 strength .95"));
                    s.row(format!("tint {pale} near .10 .085 .20 .055 soft .03 mirror strength .8"));
                    s.row(format!("tint {dark} near 0 .02 .33 .10 soft .06 strength .55"));
                } else {
                    s.row(format!("tint {pale} below -.10 front .1 soft .05 strength .6"));
                }
                s.row(format!("eye .122 .032 .218 .040 iris {eyes} 1 face .62 .10 1 lid .20 {shut} mirror"));
                s.row(format!("line {deep} w .011 alpha .75 0 -.146 .600, .038 -.158 .555, .074 -.146 .44, .100 -.124 .34 mirror"));
                if self.floppy {
                    let long = (hair * 0.55).max(0.03);
                    s.row(format!("part ears fur {ear} {deep} long {:.4} fluff .15", long * self.f.head));
                    s.row("chain .165 .165 -.06 .055, .235 .130 -.03 .070, .262 .010 .015 .078, .258 -.100 .035 .060, .245 -.165 .040 .022 mirror");
                    s.row("comb .2 -1 .1");
                } else {
                    let tall = if self.kin == Kin::Fox { 1.0 } else { 0.78 };
                    s.row(format!("part ears fur {ear} {deep} long {:.4} fluff .1", 0.035 * self.f.head));
                    s.row(format!("leaf .120 .150 -.075 .095, .150 {:.3} -.095 .080, .178 {:.3} -.110 .042, .192 {:.3} -.115 .006 face .35 .05 1 cup .55 thick .030 mirror", 0.15 + 0.12 * tall, 0.15 + 0.23 * tall, 0.15 + 0.31 * tall));
                    s.row("comb .15 1 0");
                    s.row(format!("part inner fur {} long {:.4} fluff .4 glow .5", hex(self.belly.unwrap_or(self.coat).mix(self.coat, 0.35)), 0.09 * self.f.head));
                    s.row(format!("leaf .122 .165 -.050 .066, .150 {:.3} -.068 .054, .174 {:.3} -.086 .018 face .35 .05 1 cup .55 thick .014 mirror", 0.15 + 0.12 * tall, 0.15 + 0.22 * tall));
                    s.row("comb .1 1 .1");
                }
                s.row(format!("nose 0 {} .612 {} {nose}", if self.kin == Kin::Dog { -0.055 } else { -0.060 }, 0.044 * thick.min(1.1)));
                if self.kin != Kin::Dog {
                    s.row("whiskers .05 -.10 .54 6 long .26 w .003 mirror");
                }
            }
            Kin::Cat | Kin::Lion => {
                let lion = self.kin == Kin::Lion;
                let m = if lion { 1.0 } else { 0.0 };
                s.row(format!("egg 0 .02 -.02 {} {} .27", 0.255 - 0.02 * m, 0.235 - 0.01 * m));
                s.row("egg .125 -.085 .07 .125 .115 .15 blend .07 mirror");
                s.row(format!("chain 0 .07 .13 .13, 0 .0 .235 {}, 0 -.055 {} {} blend .06", 0.085 + 0.03 * m, 0.285 + 0.12 * m, 0.060 + 0.035 * m));
                // The pads of the whiskers and the chin.
                s.row(format!("egg {} -.105 {} {} {} {} blend .035 mirror", 0.050 + 0.018 * m, 0.265 + 0.11 * m, 0.070 + 0.018 * m, 0.055 + 0.012 * m, 0.075 + 0.02 * m));
                s.row(format!("egg 0 -.165 {} .060 .045 .06 blend .04", 0.235 + 0.10 * m));
                s.row("comb from 0 -.04 .6");
                s.row(format!("trim .34 near 0 -.03 .22 .34 soft .10\ntrim .55 near 0 -.09 {} .13 soft .05", 0.30 + 0.1 * m));
                s.row(format!("tint {pale} near 0 -.15 {} .13 soft .045 strength .95", 0.27 + 0.1 * m));
                s.row(format!("tint {pale} near .105 .085 .20 .040 soft .02 mirror strength .6"));
                if !lion && self.marks.iter().any(|m| m.0.starts_with("stripes")) {
                    let c = hex(self.marks[0].1);
                    // The M of a tabby cat.
                    s.row(format!("tint {c} stripes .085 axis x above .10 behind .20 soft .015 strength .8"));
                    s.row(format!("line {c} w .022 .165 .02 .20, .225 .0 .09, .25 -.02 0 mirror"));
                    s.row(format!("line {c} w .018 .13 -.05 .235, .20 -.075 .14, .235 -.09 .04 mirror"));
                }
                let (x, r) = if lion { (0.122, 0.036) } else { (0.120, 0.052) };
                s.row(format!("eye {x} .020 {} {r} iris {eyes} {} face .42 .02 1 lid .14 {shut} {} mirror", 0.228 + 0.02 * m, if lion { 1.0 } else { 0.96 }, if lion { "" } else { "slit" }));
                let z = 0.335 + 0.135 * m;
                s.row(format!("line {deep} w {} 0 {} {z}, 0 -.118 {} ", 0.012, -0.085, z + 0.002));
                s.row(format!("line {deep} w .013 0 -.120 {}, .040 -.142 {}, .090 -.128 {} mirror", z + 0.004, z - 0.02, z - 0.07));
                if lion {
                    s.row(format!("part ears fur {} {deep} long {:.4} fluff .3\negg .200 .185 -.06 .070 .075 .04 mirror\ncut egg .205 .185 -.015 .045 .048 .035 mirror", hex(self.coat), 0.03 * self.f.head));
                    s.row(format!("nose 0 -.035 {} .052 {nose}", 0.455));
                } else {
                    s.row(format!("part ears fur {} {dark} long {:.4} fluff .1", hex(self.coat.mix(self.dark, 0.35)), 0.035 * self.f.head));
                    s.row("leaf .150 .150 -.030 .100, .185 .265 -.045 .070, .212 .355 -.055 .010 face .38 0 1 cup .55 thick .030 mirror\ncomb .15 1 0");
                    s.row(format!("part inner skin {} glow .7", hex(linear(v(0.80, 0.56, 0.50)))));
                    s.row("leaf .152 .165 -.008 .066, .182 .255 -.024 .046, .204 .325 -.036 .006 face .38 0 1 cup .55 thick .010 mirror");
                    s.row(format!("nose 0 -.052 {} .026 {nose}", 0.332));
                }
                s.row(format!("whiskers {} -.10 {} 9 long {} w .0035 #e8e2d6 mirror", 0.075 + 0.02 * m, 0.30 + 0.1 * m, 0.36));
            }
            Kin::Bear => {
                s.row("egg 0 .02 -.04 .265 .235 .27\negg .135 -.07 .0 .15 .16 .18 blend .09 mirror");
                s.row("chain 0 .04 .16 .15, 0 -.045 .34 .105, 0 -.075 .47 .085 blend .08\nchain 0 -.155 .12 .10, 0 -.15 .42 .06 blend .06");
                s.row("comb from 0 -.05 .7\ntrim .32 near 0 -.05 .34 .34 soft .12");
                s.row(format!("tint {} near 0 -.07 .46 .17 soft .06 strength .75", hex(self.coat.mix(linear(v(0.78, 0.62, 0.44)), 0.5))));
                s.row(format!("eye .100 .045 .245 .026 iris {eyes} .95 face .5 .05 1 lid .12 {shut} mirror"));
                s.row(format!("line {deep} w .014 0 -.150 .52, .05 -.160 .47, .10 -.140 .34 mirror"));
                s.row(format!("part ears fur {} {dark} long {:.4} fluff .3\negg .195 .215 -.08 .075 .080 .045 mirror\ncut egg .200 .215 -.035 .045 .050 .035 mirror", hex(self.coat), 0.09 * self.f.head));
                s.row(format!("nose 0 -.045 .545 .050 {nose}"));
            }
            Kin::Rabbit => {
                s.row("egg 0 .03 -.02 .185 .205 .27\negg .09 -.075 .10 .105 .115 .15 blend .08 mirror\negg 0 -.06 .24 .095 .095 .10 blend .07");
                s.row("comb from 0 -.05 .6\ntrim .35 near 0 -.02 .2 .30 soft .10");
                s.row(format!("tint {pale} near 0 -.14 .28 .11 soft .04 strength .9\ntint {pale} near .15 .04 .12 .085 soft .03 mirror strength .7"));
                s.row(format!("eye .150 .045 .120 .052 iris {eyes} 1 face 1 .06 .45 lid .10 {shut} mirror"));
                s.row(format!("part ears fur {} {dark} long {:.4} fluff .1", hex(self.coat), 0.04 * self.f.head));
                s.row("leaf .070 .17 -.06 .055, .095 .36 -.13 .078, .110 .55 -.20 .070, .112 .70 -.25 .012 face .45 .12 1 cup .7 thick .028 mirror\ncomb .1 1 -.2");
                s.row(format!("part inner skin {} glow .8", hex(linear(v(0.80, 0.58, 0.52)))));
                s.row("leaf .072 .20 -.040 .034, .096 .36 -.108 .050, .110 .53 -.176 .042, .112 .64 -.216 .006 face .45 .12 1 cup .7 thick .010 mirror");
                s.row(format!("nose 0 -.045 .335 .024 {nose}\nline {deep} w .010 0 -.075 .335, 0 -.105 .325\nline {deep} w .010 0 -.105 .325, .035 -.125 .30 mirror\nwhiskers .05 -.07 .30 7 long .34 w .003 mirror"));
            }
            Kin::Horse | Kin::Deer | Kin::Cow => self.long_head(s, &eyes, &nose, &pale, &dark, &deep, shut),
            Kin::Bird => {}
        }
    }

    /// Horse, deer and cow: long faces with eyes at the side.
    #[allow(clippy::too_many_arguments)]
    fn long_head(&self, s: &mut Sheet, eyes: &str, nose: &str, pale: &str, dark: &str, deep: &str, shut: &str) {
        let coat = hex(self.coat);
        let short = self.f.hair.max(0.008) * 0.8;
        match self.kin {
            Kin::Horse => {
                s.row("egg 0 .02 -.03 .125 .150 .17");
                s.row("chain 0 .055 .10 .118, 0 .035 .33 .092, 0 .010 .56 .078, 0 -.015 .72 .076 blend .06");
                s.row("chain 0 -.09 .06 .125, 0 -.085 .34 .078, 0 -.085 .62 .066, 0 -.085 .74 .052 blend .05");
                s.row("egg .060 -.070 .03 .075 .135 .155 blend .05 mirror\negg .075 .070 .150 .050 .038 .070 blend .035 mirror");
                s.row("egg .048 -.010 .745 .036 .042 .050 blend .03 mirror\ncut egg .068 .002 .780 .016 .024 .026 blend .012 mirror");
                s.row(format!("tint {} near 0 -.05 .78 .16 soft .07 strength .75\ntrim .6 near 0 -.05 .4 .6 soft .1", hex(self.coat.mix(self.nose, 0.8))));
                if self.marks.is_empty() && self.coat.grey() < 0.30 {
                    s.row("tint #efe8de near 0 .125 .20 .036 soft .012 strength .9\ntint #efe8de near 0 .10 .36 .022 soft .012 strength .8\ntint #efe8de near 0 .10 .28 .018 soft .010 strength .8");
                }
                s.row(format!("eye .104 .052 .175 .030 iris {eyes} 1 face 1 .10 .55 lid .16 {shut} mirror"));
                s.row(format!("line {deep} w .010 0 -.075 .795, .040 -.080 .745, .058 -.075 .655 mirror"));
                s.row(format!("part ears fur {coat} {dark} long {short:.4} fluff .1\nleaf .062 .125 -.07 .034, .078 .200 -.075 .040, .086 .270 -.070 .026, .084 .315 -.060 .004 face .45 0 1 cup .8 thick .018 mirror\ncomb 0 1 0"));
            }
            Kin::Deer => {
                s.row("egg 0 .02 -.02 .155 .165 .20\nchain 0 .055 .12 .115, 0 .0 .34 .078, 0 -.045 .55 .056, 0 -.055 .63 .050 blend .06");
                s.row("chain 0 -.09 .06 .10, 0 -.095 .32 .058, 0 -.095 .56 .038 blend .05\negg .07 .07 .150 .060 .045 .080 blend .04 mirror");
                s.row(format!("comb from 0 -.05 .8\ntrim .6 near 0 -.05 .4 .5 soft .1\ntint {pale} below -.105 front .15 soft .03 strength .85\ntint {pale} near .10 .035 .20 .06 soft .03 mirror strength .4"));
                s.row(format!("tint {dark} near 0 .10 .15 .13 soft .07 strength .55"));
                s.row(format!("eye .130 .045 .175 .044 iris {eyes} 1 face 1 .06 .60 lid .08 {shut} mirror"));
                s.row(format!("line {deep} w .011 0 -.105 .66, .036 -.110 .60, .060 -.10 .48 mirror"));
                s.row(format!("part ears fur {coat} {dark} long {short:.4} fluff .1\nleaf .115 .13 -.08 .045, .22 .20 -.11 .078, .33 .27 -.13 .066, .43 .32 -.14 .006 face .2 -.1 1 cup .8 thick .022 mirror\ncomb 1 .6 -.1"));
                s.row(format!("part inner fur {pale} long {:.4} fluff .2 glow .6\nleaf .130 .14 -.055 .028, .22 .20 -.082 .052, .32 .265 -.104 .042, .39 .30 -.116 .006 face .2 -.1 1 cup .8 thick .010 mirror\ncomb 1 .6 .1", short * 1.6));
                s.row(format!("nose 0 -.040 .672 .040 {nose}"));
                if self.antlers {
                    s.row("part antlers bark #7a5f42 #4d3a28 grain .05");
                    s.row("chain .07 .16 -.05 .032, .14 .40 -.16 .028, .32 .72 -.24 .025, .44 1.02 -.16 .020, .40 1.28 .0 .008 blend .02 mirror");
                    s.row("cone .09 .24 -.08 .022, .12 .40 .14 .006 blend .02 mirror\ncone .19 .50 -.19 .022, .24 .66 .06 .006 blend .02 mirror\ncone .34 .78 -.24 .020, .52 .98 -.36 .006 blend .02 mirror\ncone .42 .96 -.19 .018, .58 1.18 -.12 .005 blend .02 mirror");
                }
            }
            _ => {
                s.row("egg 0 .03 -.02 .185 .165 .18\nchain 0 .06 .10 .150, 0 .02 .34 .115, 0 -.02 .56 .100, 0 -.035 .66 .100 blend .06");
                s.row("chain 0 -.10 .06 .115, 0 -.105 .36 .080, 0 -.105 .62 .070 blend .05\negg .095 .075 .150 .060 .045 .075 blend .04 mirror");
                s.row("egg .052 -.045 .690 .048 .050 .050 blend .03 mirror");
                s.row(format!("trim .6 near 0 -.05 .4 .5 soft .1\ntint {nose} near 0 -.040 .75 .100 soft .02"));
                s.row(format!("eye .148 .055 .195 .036 iris {eyes} 1 face 1 .08 .55 lid .14 {shut} mirror"));
                s.row(format!("part muzzle wet {nose} gloss .25\negg 0 -.020 .712 .088 .050 .046\ncut egg .052 -.010 .756 .020 .015 .020 blend .01 mirror"));
                s.row(format!("line {deep} w .012 0 -.105 .74, .055 -.112 .70, .095 -.10 .56 mirror"));
                s.row(format!("part ears fur {} {deep} long {:.4} fluff .3\nleaf .15 .10 -.07 .040, .25 .105 -.075 .066, .35 .085 -.07 .055, .43 .050 -.06 .008 face .15 -.25 1 cup .8 thick .024 mirror\ncomb 1 -.1 0", hex(self.marks.first().map_or(self.coat, |m| m.1)), short * 1.8));
                if self.horns {
                    s.row("part horns clay #d9cdb4 #6b5c48 gloss .4\nchain .11 .17 -.05 .036, .24 .22 -.05 .032, .33 .32 0 .022, .34 .42 .05 .006 mirror");
                }
            }
        }
    }

    fn lion_mane(&self, s: &mut Sheet, base: V3, end: V3, front: V3) {
        let c = self.mane;
        let k = self.f.head;
        s.row(format!("part mane hair {} {} long .17 fluff .2 curl .15 comb 0 -.45 -1", hex(c), hex(c * 0.42)));
        s.chain(&[(base + v(0.0, 0.02, -0.06), 0.175), (base.mix(end, 0.6) + v(0.0, 0.01, 0.0), 0.215), (end + v(0.0, 0.03, -0.01), 0.175)], "");
        s.chain(&[(front + v(0.0, -0.10, -0.03), 0.125), (front.mix(end, 0.45) + v(0.0, -0.02, 0.01), 0.165), (end + v(0.0, -0.10, 0.0), 0.120)], "blend .09");
        s.egg(end + v(0.0, 0.075, 0.015), v(0.155, 0.135, 0.10), "blend .06");
        // Lighter around the face; the face itself stays free.
        let f = end + v(0.0, 0.02, k * 0.55);
        s.row(format!("cut egg {:.3} {:.3} {:.3} {:.3} {:.3} {:.3} blend .03", f.x, f.y, f.z, k * 0.31, k * 0.30, k * 0.42));
        s.row(format!("comb from {:.3} {:.3} {:.3} front {:.3} soft .08", f.x, f.y + 0.09, f.z + 0.10, f.z - 0.12));
        s.row(format!("comb 0 -1 -.25 below {:.3}", end.y - 0.13));
        s.row(format!("tint {} near {:.3} {:.3} {:.3} {:.3} soft .08 strength .75", hex(c.mix(self.coat, 0.65)), f.x, f.y, f.z, k * 0.62));
    }

    fn horse_mane(&self, s: &mut Sheet, base: V3, mid: V3, end: V3, nod: f32, r: f32) {
        let c = self.mane;
        // It falls over one side of the crest.
        let over = v(0.045, 0.0, 0.0);
        let way = (end - base).unit();
        let up = v(0.0, way.z, -way.y);
        let run = self.pose == Pose::Run;
        s.row(format!("part mane hair {} {} long .11", hex(c), hex(c * 0.5)));
        let r0 = self.f.neck.2;
        let top = [base + up * (r0 * 0.86) - way * 0.02, mid + up * (mix(r0, r, 0.52) * 0.92), end + up * (r * 0.95) - way * 0.01];
        s.chain(&[(top[0], 0.026), (top[1], 0.036), (top[2], 0.032)], "");
        for (i, t) in top.iter().enumerate() {
            let low = if run { *t + v(0.03, -0.02, -0.16) } else { *t + over + v(0.040, -0.15 - 0.02 * i as f32, 0.015) };
            s.chain(&[(*t + over * 0.4, 0.034), (t.mix(low, 0.55) + over * 0.7, 0.036), (low, 0.014)], "blend .05");
        }
        s.row(if run { "comb .15 -.35 -1" } else { "comb .32 -1 .08" });
        // The tuft on the forehead.
        s.row(format!("group at {:.4} {:.4} {:.4} turn {:.1} tilt {nod:.1} size {}", end.x, end.y + self.f.head * 0.08, end.z + self.f.head * 0.10, self.look, self.f.head));
        s.row(format!("part forelock hair {} {} long .14\nchain 0 .175 -.04 .035, .012 .175 .07 .034, .020 .135 .19 .010\ncomb .1 -.4 1", hex(c), hex(c * 0.5)));
        s.row("end");
    }

    /// A dog, fox, cat asleep: the body is a ring, the head rests on the haunch, the tail closes the circle.
    fn curled(&self, s: &mut Sheet) {
        let f = &self.f;
        let r = f.chest * 0.5;
        let big = 0.36 * f.long;
        let around = |deg: f32, r: f32, y: f32| v(deg.to_radians().sin() * r, y, -deg.to_radians().cos() * r * 0.86);
        self.fur(s, "tail", self.coat, self.dark, f.hair * if self.kin == Kin::Fox { 1.5 } else { 1.0 });
        let (tl, tr) = f.tail;
        let _ = tl;
        let t = tr * if self.kin == Kin::Fox { 0.95 } else { 1.15 };
        let ring = big + r * 0.62;
        s.chain(&[(around(118.0, ring, t * 0.95), t * 0.62), (around(145.0, ring * 1.04, t * 0.92), t * 1.0), (around(178.0, ring * 1.04, t * 0.88), t * 1.08), (around(207.0, ring * 1.02, t * 0.85), t * 0.96), (around(232.0, ring * 1.0, t * 0.7), t * 0.22)], "");
        if self.kin == Kin::Fox {
            s.row("tint #f4efe6 along .78 1");
            s.row(format!("tint {} along .45 .78 strength .5", hex(self.dark)));
        } else if self.kin == Kin::Cat && self.marks.len() == 1 {
            s.row(format!("tint {} bands 5 strength .7", hex(self.marks[0].1)));
        }
        self.fur(s, "coat", self.coat, self.dark, f.hair * 1.05);
        // Shoulder at the left, back behind, haunch at the right.
        s.chain(&[(around(-92.0, big * 0.96, r * 0.80), r * 0.80), (around(-55.0, big, r * 0.92), r * 0.94), (around(-12.0, big, r * 0.98), r * 1.0), (around(32.0, big, r * 0.98), r * 1.02), (around(75.0, big * 0.98, r * 0.92), r * 1.0), (around(112.0, big * 0.94, r * 0.72), r * 0.78)], "");
        s.egg(around(88.0, big * 1.05, r * 0.80) + v(0.0, 0.0, 0.06), v(r * 0.86, r * 0.78, r * 1.02), "blend .08");
        s.egg(v(0.0, r * 0.45, 0.05), v(big * 0.9, r * 0.52, big * 0.75), "blend .10");
        // Hair runs around the ring from the head to the tail.
        s.row(format!("comb -.4 -.5 -1 left {:.3}\ncomb 1 -.42 -.1 behind {:.3}\ncomb .35 -.62 1 right {:.3} strength 1", -big * 0.75, -big * 0.30, big * 0.72));
        for (w, c) in &self.marks {
            let w = w.replace("above .34", "above .06").replace("above .30", "above .05").replace("above .35", "above .06").replace("axis z", "axis x");
            s.row(format!("tint {} {w}", hex(*c)));
        }
        s.row(format!("tint {} up .75 strength .4", hex(self.dark)));
        // Neck, then the head laid down in front, looking along the ring.
        let k = f.head;
        let neck = around(-100.0, big * 0.92, r * 0.85);
        let at = v(-big * 0.62, k * 0.33, big * 0.74 + k * 0.10);
        s.chain(&[(neck, r * 0.76), (neck.mix(at, 0.6) + v(-0.03, 0.03, 0.0), r * 0.62), (at, k * 0.27)], "blend .10");
        // A forepaw looks out under the chin.
        let q = v(at.x - k * 0.10, 0.045, at.z + k * 0.12);
        s.chain(&[(q + v(-0.06, 0.03, -0.12), 0.060), (q, 0.046), (q + v(0.12, -0.002, 0.075), 0.044)], "blend .03");
        if let Some(c) = self.legs {
            s.row(format!("tint {} near {:.3} {:.3} {:.3} .115 soft .03 strength .95", hex(c), q.x + 0.05, q.y - 0.02, q.z + 0.05));
        }
        s.row(format!("group head at {:.4} {:.4} {:.4} turn 58 tilt 13 roll 7 size {k}", at.x, at.y, at.z));
        self.head(s);
        s.row("end");
    }

    /// A rabbit in its usual round shape, on its long hind feet.
    fn crouch(&self, s: &mut Sheet) {
        let f = &self.f;
        self.fur(s, "tail", linear(v(0.93, 0.90, 0.85)), self.coat, 0.07);
        s.row("ball 0 .26 -.70 .10");
        self.fur(s, "coat", self.coat, self.dark, f.hair);
        s.row("comb 0 -.45 -1");
        let up = if self.pose == Pose::Sit { 0.16 } else { 0.0 };
        s.chain(&[(v(0.0, 0.42 + up, 0.22), 0.215), (v(0.0, 0.50 + up * 0.7, -0.02), 0.290), (v(0.0, 0.47, -0.30), 0.350), (v(0.0, 0.36, -0.50), 0.270)], "");
        s.row("egg .185 .28 -.30 .165 .26 .29 blend .08 mirror");
        s.row("chain .20 .075 -.42 .070, .225 .060 -.12 .062, .225 .050 .04 .048 blend .05 mirror");
        s.row(format!("chain .095 {:.3} .28 .085, .100 .13 .32 .060, .100 .050 .36 .050, .105 .040 .43 .042 blend .05 mirror", 0.32 + up));
        if let Some(c) = self.belly {
            s.row(format!("tint {} under .5 strength .9\ntint {} near 0 {:.3} .42 .13 soft .05 strength .7", hex(c), hex(c), 0.30 + up));
        }
        s.row(format!("trim .4 below .12 soft .05\ntint {} up .7 strength .4", hex(self.dark)));
        for (w, c) in &self.marks {
            s.row(format!("tint {} {w}", hex(*c)));
        }
        let at = v(0.0, 0.74 + up, 0.42);
        s.chain(&[(v(0.0, 0.50 + up, 0.20), 0.20), (at - v(0.0, 0.03, 0.06), 0.155)], "blend .10");
        s.row(format!("group head at 0 {:.3} {:.3} turn {:.1} tilt {:.1} size {}", at.y, at.z, self.look, f.nod + self.nod, f.head));
        self.head(s);
        s.row("end");
    }

    /// A small songbird, 1 long from beak to tail.
    fn bird(&self, s: &mut Sheet) {
        let (c, d) = (hex(self.coat), hex(self.dark));
        let belly = hex(self.belly.unwrap_or(self.coat));
        let fly = matches!(self.pose, Pose::Fly | Pose::Run);
        let y = if fly { 0.0 } else { 0.36 };
        let tilt = if fly { 4.0 } else { -24.0 };
        s.row("part claws skin #6b4a3a");
        if !fly {
            for x in [-1.0f32, 1.0] {
                let (x, z) = (0.055 * x, 0.02);
                s.row(format!("chain {x} .20 -.01 .016, {:.3} .10 -.035 .011, {:.3} .012 {z} .010", x * 1.05, x * 1.1));
                for a in [-0.045f32, 0.0f32, 0.045f32] {
                    s.row(format!("cone {:.3} .012 {z} .010, {:.3} .010 {:.3} .006", x * 1.1, x * 1.1 + a, z + 0.085 - a.abs() * 0.4));
                }
                s.row(format!("cone {:.3} .012 {z} .010, {:.3} .010 {:.3} .006", x * 1.1, x * 1.1, z - 0.065));
            }
        }
        s.row(format!("group at 0 {y} 0 tilt {tilt}"));
        s.row(format!("part tail feathers {d} {} long .20", hex(self.dark * 0.5)));
        s.row("leaf 0 .02 -.22 .045, 0 .0 -.40 .055, 0 -.02 -.60 .060 face 0 1 .1 cup -.2 thick .022\ncomb 0 -.05 -1");
        s.row(format!("part body feathers {c} {d} long .085 fluff .2"));
        s.row("chain 0 .03 .17 .125, 0 0 .03 .165, 0 -.01 -.12 .125, 0 .01 -.26 .055\negg 0 -.035 .09 .145 .145 .16 blend .06");
        s.row("ball 0 .165 .225 .115 blend .10\ncomb 0 -.15 -1\ntrim .5 near 0 .17 .27 .16 soft .05");
        s.row(format!("tint {belly} under .15 soft .05 strength .95\ntint {belly} near 0 -.02 .24 .14 soft .04 strength .9"));
        if let Some(b) = self.ears.or(self.marks.first().map(|m| m.1)) {
            s.row(format!("tint {} near 0 .04 .28 .15 soft .04", hex(b)));
        }
        s.row(format!("eye .070 .185 .290 .021 iris {} 1 face 1 .05 .55 lid .05 mirror", hex(self.eyes)));
        if fly {
            s.row(format!("part wings feathers {c} {d} long .17"));
            s.row("leaf .09 .08 .05 .13, .30 .24 .03 .16, .55 .36 -.06 .15, .80 .42 -.22 .05 face 0 1 .15 cup -.3 thick .02 mirror\ncomb .55 0 -1");
            s.row(format!("tint {d} right .45 strength .6\ntint {d} left -.45 strength .6"));
        } else {
            s.row(format!("part wings feathers {} {d} long .15", hex(self.coat.mix(self.dark, 0.45))));
            s.row("chain .115 .06 .10 .055, .150 .02 -.05 .072, .115 .0 -.22 .050, .050 .0 -.38 .016 mirror\ncomb 0 -.1 -1");
            s.row(format!("tint {} behind -.14 strength .6", hex(self.dark * 0.6)));
        }
        s.row(format!("part beak wet {}\ncone 0 .165 .325 .026, 0 .150 .405 .004", hex(self.nose)));
        s.row("end");
    }
}
