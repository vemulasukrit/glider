//! The body of a person: bones that stand, walk, sit, run or lean, hands with fingers, and
//! clothes that hang from the shoulders and fold where the body bends. Everything is written
//! in the scene language. The body is 1.72 high in its own units, stands on y 0 and looks to +z.

use crate::made::{Sheet, hex, joint};
use crate::math::{Dice, V3, mix, v};
use crate::people::Person;

/// Height of the body in its own units.
pub const TALL: f32 = 1.72;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Pose {
    Stand,
    Walk,
    Run,
    Sit,
    Lean,
}

/// What one arm does.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Arm {
    Hang,
    Wave,
    /// The hand holds something in front of the chest.
    Hold,
    /// The hand is lifted to the mouth.
    Drink,
    /// Carries by a handle.
    Carry,
    /// Both hands in front, for a book or a box.
    Front,
    Point,
    /// An open hand that goes with the words.
    Talk,
    Cross,
    Pocket,
    Hip,
    Lap,
    /// At the ear: a phone.
    Ear,
    /// On a stick beside the foot.
    Prop,
    /// Lies on the edge of a table.
    Rest,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Upper {
    Coat,
    Jacket,
    Shirt,
    Sweater,
    Tee,
    Dress,
}

pub struct Bones {
    hip: V3,
    chest: V3,
    /// Eyes of the head, its size, its turn and tilt.
    pub head: (V3, f32, f32, f32, f32),
    neck: V3,
    shoulder: [V3; 2],
    elbow: [V3; 2],
    wrist: [V3; 2],
    socket: [V3; 2],
    knee: [V3; 2],
    ankle: [V3; 2],
    /// Direction and lift of the feet, in degrees.
    foot: [(f32, f32); 2],
    /// Where the fingers point, where the palm looks, how far they are closed.
    hand: [(V3, V3, f32); 2],
    /// 1 for a grown-up, less for the narrow limbs of a child.
    slim: f32,
}

const SIDE: [f32; 2] = [-1.0, 1.0];

/// Height of a seat.
const SEAT: f32 = 0.46;

pub fn bones(p: &Person) -> Bones {
    let mut d = Dice::new(41, p.no);
    let kid = p.child;
    let size = mix(0.228 + 0.004 * p.man, 0.305, kid);
    let chin = TALL - size;
    let shoulder = chin - mix(0.090, 0.060, kid);
    let hip_y = mix(0.905, 0.80, kid);
    let trunk = shoulder - hip_y;
    let slim = mix(1.0, 0.86, kid);
    let half = (mix(0.166, 0.190, p.man) * slim - 0.012 * kid) * (1.0 + 0.10 * p.fat.max(0.0));
    let k = shoulder / 1.40;
    let (upper, fore) = (0.292 * k, 0.252 * k);
    let (thigh, shin) = (0.470 * hip_y, 0.436 * hip_y);
    let strong = if d.one() < 0.5 { 0 } else { 1 };
    let weak = 1 - strong;
    let s = SIDE[strong];

    // The trunk: where the hips are, how far it leans forwards and to a side, how the shoulders turn.
    let (mut hip, mut lean, mut side, mut twist, mut slope) = (v(s * 0.028, hip_y - 0.006, 0.0), 1.5, -s * 1.6, s * 5.0, -s * 2.6);
    let mut ankle = [V3::default(); 2];
    let mut foot = [(0.0, 0.0); 2];
    let mut bend = [v(0.0, 0.0, 1.0); 2];
    let low = 0.085 * mix(1.0, 0.85, kid);
    match p.pose {
        Pose::Stand => {
            // The weight rests on one leg under the body; the other knee is loose.
            ankle[strong] = v(s * 0.075, low, -0.015);
            foot[strong] = (s * 14.0, 0.0);
            ankle[weak] = v(-s * (0.125 + 0.02 * d.one()), low, 0.085 + 0.05 * d.one());
            foot[weak] = (-s * d.from(24.0, 38.0), 0.0);
            bend[weak] = v(-s * 0.45, 0.0, 1.0);
        }
        Pose::Lean => {
            hip = v(0.0, hip_y - 0.035, 0.03);
            (lean, side, twist, slope) = (-7.0, 0.0, s * 4.0, 0.0);
            ankle[strong] = v(s * 0.055, low, 0.13);
            foot[strong] = (s * 8.0, 0.0);
            ankle[weak] = v(s * 0.115, low + 0.01, 0.30);
            foot[weak] = (s * 14.0, 6.0);
        }
        Pose::Walk => {
            hip = v(0.0, hip_y - 0.030, 0.0);
            (lean, side, twist, slope) = (3.5, 0.0, s * 9.0, -s * 1.4);
            // The heel lands in front, the toes push off behind.
            ankle[strong] = v(s * 0.050, low + 0.018, 0.275 * k);
            foot[strong] = (s * 5.0, 16.0);
            ankle[weak] = v(-s * 0.060, low + 0.088, -0.345 * k);
            foot[weak] = (-s * 8.0, -38.0);
        }
        Pose::Run => {
            hip = v(0.0, hip_y + 0.015, 0.0);
            (lean, side, twist, slope) = (13.0, 0.0, s * 14.0, -s * 2.0);
            // One knee is thrown up, the other leg has just left the ground.
            ankle[strong] = v(s * 0.075, 0.42 * k, 0.090);
            foot[strong] = (0.0, -26.0);
            ankle[weak] = v(-s * 0.070, 0.255 * k, -0.560 * k);
            foot[weak] = (0.0, -68.0);
        }
        Pose::Sit => {
            let seat = p.seat.unwrap_or(SEAT);
            hip = v(0.0, seat + 0.085, 0.0);
            let busy = p.arms.iter().any(|a| matches!(a, Arm::Front | Arm::Rest | Arm::Talk | Arm::Hold));
            (lean, side, twist, slope) = (if busy { 7.0 } else { -4.0 }, d.off(1.5), d.off(6.0), d.off(1.5));
            let out = if p.lower_is_skirt() { 0.070 } else { 0.115 };
            // Feet reach the ground when the legs are long enough, a child lets them hang.
            let y = (seat + 0.06 - shin).max(low);
            ankle[strong] = v(s * out, y, thigh - 0.02 + 0.05 * d.one());
            ankle[weak] = v(-s * (out - 0.01), y, thigh - 0.15 + 0.06 * d.one());
            foot[strong] = (s * 9.0, 0.0);
            foot[weak] = (-s * 8.0, -8.0);
            if !p.lower_is_skirt() && kid < 0.3 && d.one() < 0.35 {
                // One leg lies over the other.
                ankle[weak] = v(s * 0.16, seat - 0.12, thigh + 0.13);
                foot[weak] = (s * 6.0, -14.0);
                bend[weak] = v(0.0, 1.0, 0.7);
            }
        }
    }
    let lean = lean + p.bow;
    let across = {
        let (sn, cs) = twist.to_radians().sin_cos();
        v(cs, 0.0, -sn)
    };
    let (ls, lc) = lean.to_radians().sin_cos();
    let spine = v(side.to_radians().sin(), lc, ls).unit();
    let chest = hip + spine * trunk;
    let slope = slope.to_radians().sin();
    let tilt_hip = if p.pose == Pose::Stand { 0.014 } else { 0.0 };
    let shoulders: [V3; 2] = std::array::from_fn(|i| chest + across * (SIDE[i] * half) + v(0.0, SIDE[i] * slope * half * 1.6 - 0.012, 0.0));
    let wide_hip = mix(0.092, 0.086, p.man) * slim;
    let socket: [V3; 2] = std::array::from_fn(|i| hip + v(SIDE[i] * wide_hip, SIDE[i] * s * tilt_hip, 0.0));
    let mut knee = [V3::default(); 2];
    for i in 0..2 {
        (knee[i], ankle[i]) = joint(socket[i], ankle[i], thigh, shin, bend[i]);
    }

    let mut elbow = [V3::default(); 2];
    let mut wrist = [V3::default(); 2];
    let mut hand = [(v(0.0, -1.0, 0.0), v(0.0, 0.0, 1.0), 0.3); 2];
    let front = v(-across.z, 0.0, across.x);
    let reach = upper + fore;
    for i in 0..2 {
        let q = SIDE[i];
        let sh = shoulders[i];
        // Numbers are in the frame of the shoulders: outwards, up, forwards.
        let to = |o: f32, u: f32, f: f32| sh + across * (o * q) + v(0.0, u, 0.0) + front * f;
        let dir = |o: f32, u: f32, f: f32| (across * (o * q) + v(0.0, u, 0.0) + front * f).unit();
        let swing = if i == strong { -1.0 } else { 1.0 };
        let mut pole = dir(0.55, -0.1, -1.0);
        (wrist[i], hand[i]) = match p.arms[i] {
            Arm::Hang => match p.pose {
                Pose::Run => {
                    pole = dir(0.35, -0.2, -1.0);
                    if swing > 0.0 { (to(-0.07, -0.13, 0.27), (dir(-0.35, 0.65, 0.7), dir(-1.0, 0.0, 0.0), 0.75)) } else { (to(0.07, -0.33, -0.02), (dir(0.0, -0.35, 1.0), dir(-1.0, 0.0, 0.0), 0.75)) }
                }
                Pose::Walk => (to(0.035, -0.955 * reach, swing * 0.24 + 0.05), (dir(-0.05, -1.0, 0.25 + 0.15 * swing), dir(-1.0, 0.0, 0.0), 0.42)),
                Pose::Lean => (to(0.075, -0.93 * reach, 0.09), (dir(0.0, -1.0, 0.2), dir(-1.0, 0.0, 0.2), 0.35)),
                _ => (to(0.055 + 0.02 * p.fat.max(0.0), -0.945 * reach, 0.045 + 0.05 * d.one()), (dir(-0.06, -1.0, 0.22), dir(-1.0, 0.0, -0.25), d.from(0.30, 0.48))),
            },
            Arm::Wave => {
                pole = dir(0.8, -0.8, 0.1);
                (to(0.17, 0.25, 0.11), (dir(0.10, 1.0, 0.05), dir(-0.1, 0.0, 1.0), 0.06))
            }
            Arm::Hold => (to(-0.045, -0.235, 0.275), (dir(-0.55, 0.12, 0.85), dir(-0.9, 0.0, -0.5), 0.72)),
            Arm::Drink => {
                pole = dir(0.7, -0.9, 0.1);
                (to(-0.085, 0.015, 0.200), (dir(-0.75, 0.45, 0.35), dir(-0.5, 0.0, -0.9), 0.70))
            }
            Arm::Front => {
                let y = if p.pose == Pose::Sit { -0.30 } else { -0.24 };
                (to(-0.055, y, 0.275), (dir(-0.25, 0.25, 1.0), dir(-0.6, 0.8, -0.2), 0.45))
            }
            Arm::Point => {
                pole = dir(0.4, -1.0, 0.0);
                (to(0.12, -0.02, 0.48), (dir(0.22, 0.02, 1.0), dir(-0.4, -1.0, 0.0), 0.0))
            }
            Arm::Talk => (to(0.055, -0.215, 0.290), (dir(-0.10, 0.45, 1.0), dir(-0.45, 1.0, 0.0), 0.24)),
            Arm::Cross => {
                let first = if i == 0 { 0.035 } else { 0.0 };
                pole = dir(0.6, -1.0, 0.25);
                (to(-half * 1.45, -0.235 - first, 0.185 + first * 0.6), (dir(-1.0, 0.10 + first, -0.25), dir(0.0, 0.0, -1.0), 0.32))
            }
            Arm::Pocket => (to(0.028, -0.86 * reach, 0.085), (dir(-0.25, -1.0, 0.25), dir(-1.0, 0.0, 0.0), 0.3)),
            Arm::Hip => {
                pole = dir(1.0, 0.0, -0.25);
                (hip + across * (q * (0.155 + 0.05 * p.fat.max(0.0))) + v(0.0, 0.115, 0.0) + front * 0.03, (dir(-0.45, -0.55, 0.75), dir(-1.0, 0.0, -0.3), 0.35))
            }
            Arm::Lap => {
                let y = (hip.y + 0.105).max(knee[i].y + 0.075);
                (v(knee[i].x * 0.85, y, knee[i].z - 0.17 + 0.05 * d.one()), (v(-0.12 * q, -0.22, 1.0).unit(), v(0.0, -1.0, 0.0), 0.35))
            }
            Arm::Rest => (v(q * 0.13, p.rest_y, hip.z + 0.36 + 0.03 * d.one()), (v(-0.55 * q, 0.02, 1.0).unit(), v(0.0, -1.0, 0.0), 0.30)),
            Arm::Ear => {
                pole = dir(0.8, -1.0, 0.25);
                (to(-half + size * 0.42, 0.165, 0.075), (dir(-0.1, 1.0, -0.15), dir(-1.0, 0.0, 0.0), 0.45))
            }
            Arm::Carry => (to(0.075, -0.985 * reach, 0.035), (dir(0.0, -1.0, 0.05), dir(-1.0, 0.0, 0.0), 0.92)),
            Arm::Prop => (to(0.105, -0.80 * reach, 0.185), (dir(-0.1, -0.35, 1.0), dir(-0.2, -1.0, 0.0), 0.85)),
        };
        (elbow[i], wrist[i]) = joint(sh, wrist[i], upper, fore, pole);
    }

    // The head stays level when the body leans, and looks where it is told to.
    let neck = chest + v(0.0, 0.028, -0.012) + spine * 0.01;
    let mut head = neck + v(0.0, 0.0, 0.020 + 0.05 * ls.max(0.0)) + v(spine.x * 0.10, chin - shoulder - 0.028 + size * 0.5, spine.z * 0.12);
    if p.nod > 12.0 {
        head = head + v(0.0, -0.0008 * p.nod, 0.0011 * p.nod);
    }
    Bones { hip, chest, head: (head, size, p.look, p.nod, d.off(2.5) - s * 1.0), neck, shoulder: shoulders, elbow, wrist, socket, knee, ankle, foot, hand, slim }
}

/// The body with its clothes, without the head. `bust`: only what a portrait shows.
pub fn dress(p: &Person, b: &Bones, s: &mut Sheet, bust: bool) {
    let mut d = Dice::new(43, p.no);
    let up = p.upper;
    if !bust {
        legs(p, b, s, &mut d);
        for i in 0..2 {
            shoe(p, b, s, i);
        }
    }
    let bare = matches!(up, Upper::Tee) || (up == Upper::Dress && p.short_sleeves);
    if bare && !bust {
        s.row(format!("part arms skin {}", hex(p.skin)));
        for i in 0..2 {
            let (a, e, w) = (b.shoulder[i], b.elbow[i], b.wrist[i]);
            let k = b.slim * mix(0.88, 1.06, p.man);
            s.chain(&[(a.mix(e, 0.4), 0.042 * k), (a.mix(e, 0.85), 0.036 * k), (e, 0.034 * k), (e.mix(w, 0.28), 0.036 * k), (e.mix(w, 0.75), 0.026 * k), (w, 0.021 * k)], "blend .02");
        }
    }
    trunk(p, b, s, &mut d, bust);
    if !bust {
        for i in 0..2 {
            if p.arms[i] != Arm::Pocket {
                hand(p, b, s, i);
            }
        }
    }
}

/// Trousers, bare legs, shorts, stockings.
fn legs(p: &Person, b: &Bones, s: &mut Sheet, d: &mut Dice) {
    let k = b.slim * (1.0 + 0.22 * p.fat);
    let skirted = p.lower_is_skirt();
    if skirted || p.shorts.is_some() {
        s.row(format!("part legs skin {}", hex(p.legs.unwrap_or(p.skin))));
        for i in 0..2 {
            let (h, n, a) = (b.socket[i], b.knee[i], b.ankle[i]);
            let back = calf(n, a);
            s.chain(&[(h.mix(n, 0.25), 0.076 * k), (h.mix(n, 0.75), 0.056 * k), (n + (n - h.mix(a, 0.5)).unit() * 0.004, 0.046 * k), (n.mix(a, 0.30) + back * 0.014, 0.048 * k), (n.mix(a, 0.68) + back * 0.004, 0.031 * k), (a, 0.026 * k)], "blend .02");
        }
    }
    if let Some(c) = p.shorts {
        s.row(format!("part trousers cloth {}", hex(c)));
        for i in 0..2 {
            let (h, n) = (b.socket[i], b.knee[i]);
            s.chain(&[(h + v(0.0, 0.0, -0.005), 0.098 * k), (h.mix(n, 0.45), 0.083 * k), (h.mix(n, 0.78), 0.078 * k)], "blend .03");
            s.row(format!("cut ball {} {:.3}", at(n.mix(h, 0.10)), 0.075 * k));
            folds(s, h.mix(n, 0.15), 0.13, h - n, 0.035, 0.9);
        }
        return;
    }
    if skirted {
        return;
    }
    s.row(format!("part trousers cloth {}", hex(p.trousers)));
    let loose = if p.man > 0.5 { 1.0 } else { 0.90 };
    s.egg(b.hip + v(0.0, 0.035, -0.012), v(0.155 * k, 0.110, 0.112 * k), "");
    for i in 0..2 {
        let (h, n, a) = (b.socket[i], b.knee[i], b.ankle[i]);
        let back = calf(n, a);
        let cuff = a + (n - a).unit() * 0.005;
        s.chain(&[(h + v(0.0, 0.0, -0.006), 0.094 * k), (h.mix(n, 0.5), 0.077 * k * loose), (n, 0.062 * k * loose), (n.mix(a, 0.35) + back * 0.012, 0.060 * k * loose), (n.mix(a, 0.75) + back * 0.006, 0.052 * k * loose), (cuff, 0.052 * k * loose)], "blend .035");
        // Cloth bunches in the bend, behind the knee and over the shoe.
        let way = (n - a).unit();
        let bent = 1.0 - (h - n).unit().dot((n - a).unit());
        folds(s, n - calf(n, a) * -0.02, 0.125, way, 0.030, 0.75 + 1.4 * bent);
        folds(s, a + way * 0.06, 0.095, way + v(0.25, 0.0, 0.1), 0.027, 1.25);
        folds(s, h.mix(n, 0.22) + v(0.0, 0.0, 0.03), 0.12, v(SIDE[i] * 0.6, 0.8, 0.0), 0.034, 0.6 + 1.1 * bent);
        s.row(format!("crease {}, {}, {} w .006 power .35", at(h.mix(n, 0.3) + v(0.0, 0.0, 0.08)), at(n + v(0.0, 0.0, 0.062)), at(n.mix(a, 0.8) + v(0.0, 0.0, 0.052))));
    }
    let _ = d;
}

/// The side of the shin on which the muscle lies.
fn calf(knee: V3, ankle: V3) -> V3 {
    let d = (ankle - knee).unit();
    v(0.0, 0.0, -1.0).along(d).unit()
}

/// Numbers of a point as a row wants them.
fn at(p: V3) -> String {
    format!("{:.4} {:.4} {:.4}", p.x, p.y, p.z)
}

fn folds(s: &mut Sheet, p: V3, r: f32, way: V3, w: f32, power: f32) {
    let way = way.unit();
    s.row(format!("folds {} {r:.3} way {} w {w:.4} power {power:.2}", at(p), at(way)));
}

fn shoe(p: &Person, b: &Bones, s: &mut Sheet, i: usize) {
    let (turn, lift) = b.foot[i];
    let k = b.slim * mix(0.93, 1.05, p.man) * mix(1.0, 1.05, p.child);
    let a = b.ankle[i];
    let c = p.shoes;
    // The frame of the foot: the ankle at 0, the toes to +z.
    s.row(format!("group foot at {} turn {turn:.1} tilt {:.1} size {k:.3}", at(a), -lift));
    let low = -0.082;
    s.row(format!("part shoes wet {} gloss {}", hex(c), if p.boots { 0.35 } else { 0.28 }));
    s.chain(&[(v(0.0, low + 0.040, -0.030), 0.036), (v(0.0, low + 0.046, 0.030), 0.036), (v(SIDE[i] * 0.004, low + 0.036, 0.095), 0.038), (v(SIDE[i] * -0.002, low + 0.030, 0.142), 0.031)], "blend .02");
    s.chain(&[(v(0.0, low + 0.065, -0.026), 0.034), (v(0.0, if p.boots { 0.16 } else { 0.012 }, -0.012), if p.boots { 0.052 } else { 0.039 })], "blend .03");
    // Flat below, where the sole begins.
    s.row(format!("cut box 0 {:.3} .05 .3 .08 .5", low - 0.026));
    s.row(format!("crease -.03 {0} .062, 0 {1} .066, .03 {0} .062 w .006 power .7", low + 0.062, low + 0.078));
    s.row(format!("part sole cloth {}", hex(if p.sneakers { v(0.72, 0.70, 0.66) } else { c * 0.35 })));
    s.row(format!("hull 0 {0:.4} -.062 .056 .026, 0 {0:.4} -.045 .070 .026, 0 {0:.4} .03 .068 .026, 0 {0:.4} .095 .086 .026, 0 {0:.4} .150 .066 .024, 0 {1:.4} .176 .026 .020 square .3", low + 0.010, low + 0.013));
    s.row("end");
}

fn hand(p: &Person, b: &Bones, s: &mut Sheet, i: usize) {
    let (way, palm, close) = b.hand[i];
    let w = b.wrist[i];
    let k = b.slim * mix(0.92, 1.06, p.man) * 1.04;
    let palm = palm.along(way).unit();
    // The thumb lies on the side that points forwards or upwards when the arm hangs.
    let mut thumb = way.cross(palm).unit();
    if thumb.dot(v(0.0, 0.35, 1.0) - v(SIDE[i] * 0.5, 0.0, 0.0)) < 0.0 {
        thumb = -thumb;
    }
    if matches!(p.arms[i], Arm::Wave | Arm::Ear) {
        thumb = v(-SIDE[i], 0.0, 0.0).along(way).along(palm).unit();
    }
    s.row(format!("part hand skin {}", hex(p.skin)));
    // The flat of the hand.
    let near = w + way * (0.012 * k);
    let mid = w + way * (0.052 * k);
    s.chain(&[(w - way * 0.03, 0.022 * k), (near, 0.0215 * k)], "");
    s.chain(&[(near + thumb * (0.008 * k), 0.018 * k), (mid + thumb * (0.018 * k), 0.0165 * k), (w + way * (0.082 * k) + thumb * (0.024 * k), 0.0125 * k)], "blend .016");
    s.chain(&[(near - thumb * (0.008 * k), 0.017 * k), (mid - thumb * (0.016 * k), 0.0155 * k), (w + way * (0.078 * k) - thumb * (0.024 * k), 0.0115 * k)], "blend .016");
    // Four fingers, each with its bends: the little one closes most.
    for (j, (long, out)) in [(0.92f32, 1.5f32), (1.0, 0.5), (0.95, -0.5), (0.78, -1.5)].iter().enumerate() {
        let k0 = w + way * ((0.086 - 0.0022 * out.abs()) * k) + thumb * (out * 0.0165 * k);
        let bend = |deg: f32| {
            let (sn, cs) = deg.to_radians().sin_cos();
            way * cs + palm * sn
        };
        let c = (close + 0.06 * j as f32 * close).min(1.0);
        let point = p.arms[i] == Arm::Point && j == 0;
        let c = if point { 0.02 } else if p.arms[i] == Arm::Point { 0.95 } else { c };
        let spread = thumb * (out * 0.10 * (1.0 - c));
        let a = k0 + (bend(c * 62.0) + spread) * (0.040 * k * long);
        let e = a + (bend(c * 145.0) + spread) * (0.026 * k * long);
        let t = e + (bend(c * 190.0) + spread) * (0.018 * k * long);
        s.chain(&[(k0, 0.0098 * k), (a, 0.0088 * k), (e, 0.0080 * k), (t, 0.0068 * k)], "blend .004");
    }
    let root = w + way * (0.022 * k) + thumb * (0.020 * k) + palm * (0.004 * k);
    let knuckle = w + way * (0.056 * k) + thumb * ((0.047 - 0.012 * close) * k) + palm * ((0.006 + 0.020 * close) * k);
    let tip = knuckle + (way * (1.0 - 0.45 * close) + thumb * (0.15 - 0.75 * close) + palm * (0.15 + 0.55 * close)).unit() * (0.036 * k);
    s.chain(&[(root, 0.0135 * k), (knuckle, 0.0108 * k), (tip, 0.0082 * k)], "blend .010");
}

/// Coat, jacket, shirt, sweater, dress: the trunk with its sleeves.
fn trunk(p: &Person, b: &Bones, s: &mut Sheet, d: &mut Dice, bust: bool) {
    let up = p.upper;
    let (m, fat, k) = (p.man, p.fat, b.slim);
    let she = (1.0 - m) * (1.0 - p.child);
    // How far the cloth stands off the body.
    let air = match up {
        Upper::Coat => 0.024,
        Upper::Jacket => 0.018,
        Upper::Sweater => 0.014,
        _ => 0.006,
    };
    let name = if bust { crate::world::BUST } else { "coat" };
    let ink = p.coat;
    // A thick coat has some nap: soft light, no shine.
    s.row(format!("part {name} cloth {} {}", hex(ink), hex(ink * 0.5)));
    let spine = b.chest - b.hip;
    let on = |t: f32| b.hip + spine * t;
    let belly = 0.05 * fat.max(0.0);
    let sec = |t: f32, z: f32, w: f32, h: f32| (on(t) + v(0.0, 0.0, z), w * k * (1.0 + 0.20 * fat) + air * 2.0, h * k * (1.0 + 0.30 * fat) + air * 2.0);
    let shoulder = mix(0.285, 0.335, m);
    let mut line = vec![
        sec(-0.06, -0.004, mix(0.335, 0.320, m), 0.225),
        sec(0.10, -0.004, mix(0.330, 0.315, m), 0.220),
        sec(0.36, 0.004 + belly, mix(0.248, 0.288, m), 0.180),
        sec(0.62, 0.004 + belly * 0.5, mix(0.272, 0.330, m), 0.205),
        sec(0.82, 0.000, mix(0.300, 0.360, m), 0.215),
        sec(0.955, -0.008, shoulder, 0.165),
        sec(1.035, -0.016, 0.165, 0.128),
        sec(1.085, -0.018, 0.116, 0.112),
    ];
    if p.child > 0.3 {
        // Children have no waist, but a small round belly.
        line[2] = sec(0.36, 0.014, 0.300, 0.215);
    }
    s.hull(&line, "square .06");
    // The long muscles from the neck to the shoulders.
    for i in 0..2 {
        s.chain(&[(b.neck + v(SIDE[i] * 0.035, 0.012, -0.018), 0.036 * k), (b.neck.mix(b.shoulder[i], 0.62) + v(0.0, 0.004, -0.010), 0.044 * k)], "blend .05");
    }
    if she > 0.2 {
        for q in SIDE {
            s.egg(on(0.70) + v(q * 0.070 * k, 0.0, 0.078 + air), v(0.062, 0.068, 0.050) * (0.85 + 0.15 * she + 0.2 * fat), "blend .045");
        }
    }
    // Skirt part of a coat or dress, from the hips down.
    let hem = match up {
        Upper::Coat => Some((b.hip.y * 0.60, 0.225)),
        Upper::Jacket => Some((b.hip.y - 0.085, 0.185)),
        Upper::Dress => Some((b.hip.y * p.hem, 0.27)),
        _ => Some((b.hip.y - 0.035, 0.178)),
    };
    if let Some((y, w)) = hem {
        lap(p, b, s, y, w, air, up == Upper::Dress || up == Upper::Coat);
    }
    let short = matches!(up, Upper::Tee) || (up == Upper::Dress && p.short_sleeves);
    for i in 0..2 {
        let (a, e, w) = (b.shoulder[i], b.elbow[i], b.wrist[i]);
        let r = |x: f32| x * k * mix(0.90, 1.05, m) * (1.0 + 0.12 * fat) + air * 0.75;
        if short {
            s.chain(&[(a, r(0.054)), (a.mix(e, 0.30), r(0.052)), (a.mix(e, 0.52), r(0.054))], "blend .055");
            s.row(format!("cut ball {} {:.3}", at(a.mix(e, 0.66)), r(0.050)));
            folds(s, a.mix(e, 0.25), 0.10, a - e, 0.028, 0.8);
            continue;
        }
        let end = if bust { e } else { w };
        if bust {
            s.chain(&[(a, r(0.055)), (a.mix(e, 0.4), r(0.050)), (end, r(0.045))], "blend .06");
        } else {
            s.chain(&[(a, r(0.055)), (a.mix(e, 0.4), r(0.049)), (e, r(0.044)), (e.mix(w, 0.35), r(0.043)), (e.mix(w, 0.92), r(0.032) + air * 0.3)], "blend .055");
        }
        let bent = 1.0 - (e - a).unit().dot((w - e).unit());
        let much = 0.55 + 1.5 * bent;
        let inner = (a.mix(w, 0.5) - e).unit();
        folds(s, e + inner * 0.012, 0.105, (w - a).unit(), 0.027, much);
        if !bust {
            folds(s, w.mix(e, 0.22), 0.085, w - e, 0.024, 0.9);
            // The cuff.
            let q = e.mix(w, 0.86);
            let way = (w - e).unit();
            s.row(format!("rod {} {:.4}, {} {:.4} blend .003", at(q), r(0.0345), at(q + way * 0.022), r(0.0345)));
        }
        // Cloth pulls from the arm to the chest.
        folds(s, a.mix(e, 0.18) + v(-SIDE[i] * 0.045, -0.02, 0.05), 0.125, v(SIDE[i] * 0.8, 0.65, 0.0), 0.036, 0.7);
    }
    // Around the waist the cloth gives way.
    if matches!(up, Upper::Shirt | Upper::Sweater | Upper::Tee | Upper::Jacket) {
        folds(s, on(0.24) + v(0.05, 0.0, 0.07), 0.19, v(d.off(0.4), 1.0, 0.0), 0.046, 0.85);
        folds(s, on(0.22) + v(-0.06, 0.0, 0.07), 0.17, v(d.off(0.5), 1.0, 0.0), 0.040, 0.75);
    } else {
        folds(s, on(0.34) + v(0.0, 0.0, 0.08), 0.18, v(d.off(0.5), 1.0, 0.0), 0.048, 0.6);
    }
    closing(p, b, s, air, bust, &line);
}

/// The part below the waist: it hangs from the hips, follows the legs, or lies over the knees.
fn lap(p: &Person, b: &Bones, s: &mut Sheet, hem: f32, wide: f32, air: f32, hangs: bool) {
    let k = b.slim * (1.0 + 0.2 * p.fat);
    if p.pose == Pose::Sit {
        if hem < b.hip.y - 0.12 {
            // It lies on the thighs and falls over the knees.
            let far = if p.hem < 0.45 && p.upper == Upper::Dress || p.skirt.is_some() { 1.0 } else { 0.72 };
            for i in 0..2 {
                let (h, n) = (b.socket[i], b.knee[i]);
                s.chain(&[(h, 0.112 * k + air), (h.mix(n, 0.55 * far) + v(0.0, 0.010, 0.0), 0.092 * k + air), (h.mix(n, far) + v(0.0, 0.004, 0.0), 0.078 * k + air)], "blend .06");
                if far > 0.9 {
                    let low = n.mix(b.ankle[i], 0.45);
                    s.chain(&[(n, 0.076 * k + air), (low, 0.080 * k + air)], "blend .06");
                }
                folds(s, h.mix(n, 0.18) + v(0.0, 0.06, 0.02), 0.15, (n - h).unit() + v(0.3, 0.0, 0.0), 0.040, 1.3);
            }
        }
        return;
    }
    let (l, r) = (b.knee[0].mix(b.ankle[0], 0.2), b.knee[1].mix(b.ankle[1], 0.2));
    let t = ((b.hip.y - hem) / 0.5).clamp(0.0, 1.2);
    let mid = v((l.x + r.x) * 0.25 * t + b.hip.x, hem, (l.z + r.z) * 0.5 * t);
    let deep = 0.62 * wide + (l.z - r.z).abs() * 0.52 * t;
    let half = b.hip.mix(mid, 0.5) + v(0.0, 0.0, -0.004);
    s.hull(&[(b.hip + v(0.0, 0.09, -0.004), 0.31 * k + air * 2.0, 0.215 * k + air * 2.0), (half, wide * 1.80 * k + air * 2.0, (deep * 1.55).max(0.225) * k + air * 2.0), (mid, wide * 2.0 * k + air * 2.0, (deep * 1.95).max(0.225) * k + air * 2.0)], "square .06 blend .05");
    if hangs {
        // Long folds that open towards the hem, and an open bottom.
        let long = (b.hip.y + 0.05 - hem).max(0.1);
        s.row(format!("folds {} {long:.3} way 0 1 0 w .055 hang {} power 1", at(b.hip + v(0.0, 0.05, 0.0)), if p.upper == Upper::Coat { 7 } else { 13 }));
        s.row(format!("cut egg {:.4} {hem:.4} {:.4} {:.4} .05 {:.4}", mid.x, mid.z, wide * 0.92 * k, deep * 0.88 * k));
    }
}

/// What a jacket, a coat, a shirt show in front: collar, lapels, buttons, pockets, seams.
fn closing(p: &Person, b: &Bones, s: &mut Sheet, air: f32, bust: bool, line: &[(V3, f32, f32)]) {
    let up = p.upper;
    let front = |i: usize| line[i].0 + v(0.0, 0.0, line[i].2 * 0.5);
    let n = b.neck;
    let k = b.slim;
    let dark = p.coat * 0.45;
    let r = 0.060 * k * mix(0.94, 1.06, p.man);
    match up {
        Upper::Tee | Upper::Dress => {
            // An open neck with its hem.
            s.row(format!("cut egg {:.4} {:.4} {:.4} {r:.4} .055 {:.4} blend .01", n.x, n.y + 0.045, n.z + 0.030, r * 1.02));
            s.row("tint #000000 hollows strength .3");
            if p.upper == Upper::Dress && p.child < 0.5 {
                // A belt.
                s.row(format!("crease {}, {}, {} w .010 power .9", at(line[2].0 + v(-line[2].1 * 0.45, 0.0, line[2].2 * 0.25)), at(front(2)), at(line[2].0 + v(line[2].1 * 0.45, 0.0, line[2].2 * 0.25))));
            }
        }
        Upper::Sweater => {
            s.row(format!("hoop {:.4} {:.4} {:.4} {:.4} .013 tilt 14 axis y blend .012", n.x, n.y + 0.012, n.z + 0.006, r * 0.98));
            s.row(format!("cut egg {:.4} {:.4} {:.4} {:.4} .05 {:.4} blend .006", n.x, n.y + 0.052, n.z + 0.016, r * 0.90, r * 0.95));
            s.row(format!("tint {} stripes .012 axis x strength .10", hex(dark)));
        }
        Upper::Shirt => {
            collar(p, s, n, r, 0.030, air);
            seam(s, front(5) + v(0.0, 0.01, 0.0), front(3), front(1), 0.004, 0.8);
            if bust || p.near {
                for t in [0.15f32, 0.45, 0.75] {
                    let q = front(5).mix(front(2), t);
                    s.egg(q + v(0.0, 0.0, 0.004), v(0.0045, 0.0045, 0.003), "blend .001");
                }
            }
        }
        Upper::Jacket | Upper::Coat => {
            collar(p, s, n, r, 0.046, air);
            let v0 = front(4) + v(0.0, 0.0, 0.004);
            let deep = if up == Upper::Jacket { 0.62 } else { 0.80 };
            let end = front(5).mix(front(3), deep);
            // Lapels fold back from the neck to the first button.
            for q in SIDE {
                let a = n + v(q * r * 0.80, 0.004, r * 0.72);
                let c = v0 + v(q * 0.050 * k, 0.030, 0.000);
                let f = v(q * 0.25, 0.10, 1.0);
                s.run("leaf", &[(a, 0.018 * k), (c, 0.026 * k), (end + v(q * 0.006, 0.0, 0.008), 0.004)], &format!("face {} thick .007 blend .004", at(f)));
            }
            seam(s, end, front(2), front(0) - v(0.0, 0.10, 0.0), 0.0055, 1.0);
            for t in [0.06f32, 0.40, 0.74] {
                let q = end.mix(front(1), t);
                s.egg(q + v(0.016, 0.0, 0.004), v(0.0075, 0.0075, 0.004), "blend .001");
            }
            if !bust {
                // Pockets.
                for q in SIDE {
                    let c = line[1].0 + v(q * line[1].1 * 0.33, -0.02, line[1].2 * 0.44);
                    s.row(format!("crease {}, {} w .006 power 1", at(c + v(-0.035, 0.008, 0.004)), at(c + v(0.035, -0.004, 0.0))));
                }
            }
            // What is worn below shows at the neck.
            let under = p.under;
            s.row(format!("part shirt cloth {}", hex(under)));
            s.run("leaf", &[(n + v(0.0, 0.010, r * 0.62), 0.040 * k), (front(5) + v(0.0, 0.0, -0.004), 0.036 * k), (end - v(0.0, 0.0, 0.002), 0.006)], "face 0 .25 1 cup -.5 thick .008");
            if let Some(c) = p.tie {
                s.row(format!("part tie cloth {} gloss .35", hex(c)));
                s.run("leaf", &[(n + v(0.0, -0.004, r * 0.86), 0.013), (front(5) + v(0.0, 0.0, 0.010), 0.012), (end + v(0.0, 0.0, 0.004), 0.018)], "face 0 .2 1 cup -.4 thick .010");
            }
        }
    }
}

fn collar(p: &Person, s: &mut Sheet, n: V3, r: f32, high: f32, air: f32) {
    let r = r + air * 0.5;
    let back = n + v(0.0, 0.026, -r * 0.86);
    let side = n + v(r * 0.98, 0.016, -r * 0.05);
    let tip = n + v(r * 0.46, -0.018, r * 1.02);
    for q in SIDE {
        let m = |p: V3| v(n.x + (p.x - n.x) * q, p.y, p.z);
        s.run("leaf", &[(m(back), high * 0.40), (m(side), high * 0.48), (m(tip), high * 0.36)], &format!("face {} thick .008 blend .004", at(v(q * 1.0, 0.25, 0.35))));
    }
    let _ = p;
}

fn seam(s: &mut Sheet, a: V3, b: V3, c: V3, w: f32, power: f32) {
    s.row(format!("crease {}, {}, {} w {w} power {power}", at(a), at(b), at(c)));
}

/// Things that are worn over the clothes or held in the hands.
pub fn things(p: &Person, b: &Bones, s: &mut Sheet, bust: bool) {
    let n = b.neck;
    let k = b.slim;
    if let Some(c) = p.skirt.filter(|_| !bust) {
        s.row(format!("part skirt cloth {}", hex(c)));
        let hem = b.hip.y * p.hem;
        s.hull(&[(b.hip + (b.chest - b.hip) * 0.30, 0.262 * k * (1.0 + 0.2 * p.fat) + 0.022, 0.195 * k + 0.022), (b.hip + v(0.0, 0.03, 0.0), 0.345 * k + 0.02, 0.240 * k + 0.02), (b.hip - v(0.0, 0.05, 0.0), 0.350 * k + 0.02, 0.250 * k + 0.02)], "square .06");
        lap(p, b, s, hem, if p.long_skirt { 0.215 } else { 0.225 }, 0.010, true);
    }
    if let Some(c) = p.apron.filter(|_| !bust) {
        let front = b.hip.mix(b.chest, 0.4) + v(0.0, 0.0, 0.145 * k);
        s.row(format!("part apron cloth {}", hex(c)));
        s.run("leaf", &[(b.hip.mix(b.chest, 0.80) + v(0.0, 0.0, 0.142 * k), 0.085 * k), (front, 0.120 * k), (b.hip + v(0.0, 0.0, 0.150 * k), 0.150 * k), (b.hip + v(0.0, -0.30, 0.165 * k), 0.160 * k)], "face 0 0 1 cup -.55 thick .008 folds .05");
        s.row(format!("line {} w .010 {}, {}, {}", hex(c * 0.9), at(b.hip.mix(b.chest, 0.86) + v(-0.07 * k, 0.0, 0.13 * k)), at(n + v(-0.055 * k, -0.01, 0.0)), at(n + v(-0.02, 0.0, -0.06))));
        s.row(format!("line {} w .010 {}, {}, {}", hex(c * 0.9), at(b.hip.mix(b.chest, 0.86) + v(0.07 * k, 0.0, 0.13 * k)), at(n + v(0.055 * k, -0.01, 0.0)), at(n + v(0.02, 0.0, -0.06))));
    }
    if let Some(c) = p.scarf {
        s.row(format!("part scarf cloth {} {} curl .3", hex(c), hex(c * 0.5)));
        let r = 0.074 * k;
        let ring: Vec<(V3, f32)> = (0..9)
            .map(|i| {
                let a = (i as f32 / 8.0) * std::f32::consts::TAU + 0.5;
                (n + v(a.sin() * r, 0.022 + 0.012 * (a * 2.0).sin() - 0.014 * a.cos(), a.cos() * r * 1.02), 0.027 + 0.004 * (a * 3.0).cos())
            })
            .collect();
        s.chain(&ring, "");
        s.run("leaf", &[(n + v(0.030, 0.000, r + 0.012), 0.030), (n + v(0.045, -0.10, 0.135 * k), 0.038), (n + v(0.050, -0.24, 0.142 * k), 0.040)], "face .1 0 1 cup -.3 thick .020 folds .12 blend .015");
        folds(s, n + v(0.0, 0.02, 0.06), 0.13, v(0.35, 1.0, 0.0), 0.026, 1.2);
    }
    if bust {
        return;
    }
    if let Some(c) = p.pack {
        s.row(format!("part pack cloth {}", hex(c)));
        let q = b.hip.mix(b.chest, 0.58) - v(0.0, 0.0, 0.205 * k);
        s.row(format!("box {} {:.3} {:.3} {:.3} round .06", at(q), 0.27 * k, 0.40 * k, 0.15 * k));
        s.row(format!("box {} {:.3} {:.3} {:.3} round .03 blend .01", at(q - v(0.0, 0.08 * k, 0.085 * k)), 0.20 * k, 0.17 * k, 0.06 * k));
        for q in SIDE {
            let a = b.neck.mix(b.shoulder[usize::from(q > 0.0)], 0.52);
            s.run("leaf", &[(a + v(0.0, 0.052, -0.09), 0.018), (a + v(0.0, 0.070, 0.0), 0.019), (a + v(q * 0.012, -0.02, 0.112), 0.019), (a + v(q * 0.03, -0.20, 0.098), 0.017)], &format!("face {} thick .012", at(v(q * 0.2, 0.6, 1.0))));
        }
    }
    for i in 0..2 {
        let (way, palm, _) = b.hand[i];
        let palm = palm.along(way).unit();
        // The middle of a closed hand.
        let grip = b.wrist[i] + way * (0.072 * k) + palm * (0.030 * k);
        let q = SIDE[i];
        if Some(i) != p.holds() {
            continue;
        }
        if let Some(c) = p.bag {
            bag(s, grip, c, k);
        } else if let Some(c) = p.basket {
            basket(s, grip, c, k, p.no);
        } else if let Some(c) = p.umbrella {
            umbrella(s, grip, b, c, q);
        } else if let Some(c) = p.cane {
            s.row(format!("part cane wood {}", hex(c)));
            s.row(format!("rod {} .011, {} .009", at(grip + v(0.0, 0.02, 0.0)), at(v(grip.x + q * 0.03, 0.0, grip.z + 0.06))));
            s.chain(&[(grip + v(0.0, 0.015, -0.055), 0.011), (grip + v(0.0, 0.030, -0.02), 0.013), (grip + v(0.0, 0.022, 0.03), 0.013)], "blend .01");
        } else if let Some(c) = p.balloon {
            let top = grip + v(q * 0.10, 0.85, -0.05);
            s.row(format!("part balloon wet {} gloss .7 glow .4", hex(c)));
            s.egg(top, v(0.135, 0.165, 0.135), "");
            s.row(format!("cone {} .022, {} .008 blend .02", at(top - v(0.0, 0.15, 0.0)), at(top - v(0.0, 0.185, 0.0))));
            s.row(format!("line #e8e4da w .004 free {}, {}, {}", at(grip), at(grip.mix(top, 0.5) + v(0.03, 0.0, 0.0)), at(top - v(0.0, 0.19, 0.0))));
        } else if let Some(c) = p.flowers {
            s.row("part stems leaves #3f6a34 #28481f".to_string());
            s.row(format!("cone {} .020, {} .050", at(grip - v(0.0, 0.09, 0.0)), at(grip + v(0.0, 0.10, 0.02))));
            s.row(format!("part flowers paint {} {}", hex(c), hex(c * 0.5)));
            for j in 0..9 {
                let a = j as f32 * 2.399;
                let r = 0.020 * (j as f32).sqrt();
                s.egg(grip + v(a.sin() * r, 0.15 - r * 0.4, 0.025 + a.cos() * r), v(0.021, 0.017, 0.021), "blend .004");
            }
            s.row(format!("tint {} spots .012 .5", hex(c.mix(v(1.0, 0.9, 0.7), 0.6))));
        } else if let Some(c) = p.phone {
            let up = if p.arms[i] == Arm::Ear { way } else { (way + v(0.0, 0.9, -0.2)).unit() };
            let _ = c;
            s.row("part phone wet #15161a gloss .7".to_string());
            s.row(format!("cone {} .013, {} .013", at(grip - up * 0.045), at(grip + up * 0.045)));
        } else if let Some(c) = p.book {
            let mid = (b.wrist[0] + b.wrist[1]) * 0.5 + v(0.0, 0.055, 0.105);
            s.row(format!("group book at {} tilt 38", at(mid)));
            s.row(format!("part cover cloth {}", hex(c)));
            s.row("box .058 0 0 .116 .165 .010 turn -16\nbox -.058 0 0 .116 .165 .010 turn 16");
            s.row("part pages paint #efe6d2");
            s.row("box .056 0 .012 .106 .152 .014 turn -13\nbox -.056 0 .012 .106 .152 .014 turn 13\ntint #6f675c stripes .013 axis y strength .35");
            s.row("end");
        } else if let Some(c) = p.crate_ {
            let mid = (b.wrist[0] + b.wrist[1]) * 0.5 + v(0.0, 0.05, 0.07);
            s.row(format!("part box wood {}\nbox {} .34 .20 .24 round .02", hex(c), at(mid)));
        } else if let Some(c) = p.cup {
            cup(s, grip, c, if p.arms[i] == Arm::Drink { -28.0 } else { 0.0 });
        }
    }
}

pub fn cup(s: &mut Sheet, p: V3, c: V3, tilt: f32) {
    s.row(format!("group cup at {} tilt {tilt}", at(p)));
    s.row(format!("part cup wet {} gloss .55", hex(c)));
    s.row("lathe 0 -.042 0, 0 .024, .012 .031, .085 .036, .088 .034 smoothed\ncut lathe 0 -.03 0, 0 .022, .1 .034\nhoop .042 0 0 .018 .005 axis z");
    s.row("part drink wet #3a2114 gloss .6\nlathe 0 .018 0, 0 .032, .006 .032");
    s.row("end");
}

fn bag(s: &mut Sheet, grip: V3, c: V3, k: f32) {
    let q = grip - v(0.0, 0.215 * k + 0.02, 0.0);
    s.row(format!("part bag cloth {} gloss .2", hex(c)));
    s.hull(&[(q - v(0.0, 0.125 * k, 0.0), 0.10 * k, 0.25 * k), (q, 0.115 * k, 0.29 * k), (q + v(0.0, 0.115 * k, 0.0), 0.075 * k, 0.26 * k)], "square .5");
    folds(s, q + v(0.0, 0.08, 0.0), 0.16, v(0.2, 1.0, 0.3), 0.04, 0.8);
    for z in [-0.012f32, 0.016] {
        let top = q + v(0.0, 0.11 * k, z);
        s.chain(&[(top + v(z, 0.0, -0.075 * k), 0.006), (grip + v(z * 0.4, -0.012, -0.028), 0.006), (grip + v(z * 0.4, -0.012, 0.028), 0.006), (top + v(z, 0.0, 0.075 * k), 0.006)], "blend .002");
    }
}

fn basket(s: &mut Sheet, grip: V3, c: V3, k: f32, no: u64) {
    let q = grip - v(0.0, 0.225 * k, 0.0);
    s.row(format!("part basket wood {} {} lumpy .15", hex(c), hex(c * 0.5)));
    s.row(format!("lathe {:.4} {:.4} {:.4}, 0 .10, .05 .125, .13 .140, .135 .13 smoothed\ncut lathe {:.4} {:.4} {:.4}, 0 .09, .2 .135", q.x, q.y - 0.065, q.z, q.x, q.y - 0.045, q.z));
    s.row(format!("tint {} bands 7 strength .55", hex(c * 0.4)));
    s.chain(&[(q + v(0.0, 0.06, -0.135), 0.009), (q + v(0.0, 0.17, -0.10), 0.009), (grip - v(0.0, 0.004, 0.0), 0.010), (q + v(0.0, 0.17, 0.10), 0.009), (q + v(0.0, 0.06, 0.135), 0.009)], "");
    let mut d = Dice::new(9, no);
    for (j, ink) in ["#c23b22", "#d98324", "#6f8f2f"].iter().enumerate() {
        s.row(format!("part fruit wet {ink} gloss .3"));
        for i in 0..3 {
            let a = (j * 3 + i) as f32 * 2.399;
            let r = 0.030 * ((j * 3 + i) as f32).sqrt();
            s.row(format!("ball {} .032 blend .001", at(q + v(a.sin() * r, 0.075 - r * 0.25 + d.off(0.006), a.cos() * r))));
        }
    }
}

fn umbrella(s: &mut Sheet, grip: V3, b: &Bones, c: V3, q: f32) {
    let c = hex(c);
    let top = v(b.head.0.x * 0.4 + q * 0.06, b.head.0.y + 0.42, b.head.0.z + 0.05);
    let foot = grip.mix(top, -0.10);
    s.row(format!("part stick metal #30303a\nrod {} .008, {} .007", at(foot), at(top + v(0.0, 0.06, 0.0))));
    s.row(format!("part umbrella cloth {c} gloss .35\nlathe {0:.4} {1:.4} {2:.4}, 0 .56, .012 .555, .11 .47, .185 .31, .225 .12, .235 .01 smoothed\ncut lathe {0:.4} {3:.4} {2:.4}, -.02 .56, .1 .47, .175 .31, .215 .10, .222 .01 smoothed", top.x, top.y - 0.22, top.z, top.y - 0.25));
    for i in 0..4 {
        let an = i as f32 * std::f32::consts::FRAC_PI_4;
        let (x, z) = (an.cos(), an.sin());
        let p = |r: f32, y: f32| at(v(top.x + x * r, top.y + y, top.z + z * r));
        s.row(format!("crease {}, {}, {}, {}, {} w .008 power .6", p(-0.54, -0.20), p(-0.30, -0.03), at(top + v(0.0, 0.015, 0.0)), p(0.30, -0.03), p(0.54, -0.20)));
    }
}
