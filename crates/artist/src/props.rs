//! Ready-made things around people, in metres: chair, armchair, table, bench, market stall,
//! house, a corner of a room, a crowd. One row each; rows indented below add to them.
//! Who sits on a chair or bench is written at the same place with the same turn.

use crate::made::{Sheet, hex};
use crate::math::{Dice, V3, linear, v};
use crate::words::{AXIS, Args, INK, Key, Known, Row, args};

const PROPS: &Known = &[
    ("at", 3), ("turn", 1), ("tilt", 1), ("roll", 1), ("size", 1), ("times", 1), ("step", 3), ("ring", 1), ("axis", AXIS), ("mirror", 0),
    ("w", 1), ("d", 1), ("h", 1), ("high", 1), ("round", 0), ("cushion", INK), ("cloth", INK), ("floor", INK), ("walls", INK), ("wall", INK), ("roof", INK), ("window", INK), ("curtain", INK), ("curtains", INK),
    ("left", 0), ("right", 0), ("back", 0), ("none", 0), ("night", 0), ("light", INK), ("fruit", 0), ("vegetables", 0), ("flowers", 0), ("bread", 0), ("fish", 0), ("books", 0), ("cloths", 0),
    ("area", 4), ("walk", 0), ("walking", 0), ("stand", 0), ("standing", 0), ("talk", 0), ("talking", 0), ("sit", 0), ("sitting", 0), ("kids", 0), ("children", 0), ("door", INK), ("shop", 0), ("floors", 1), ("wood", 0), ("metal", 0), ("wooden", 0),
];

pub fn is(name: &str) -> bool {
    matches!(name, "chair" | "armchair" | "sofa" | "table" | "desk" | "bench" | "stall" | "room" | "house" | "people" | "crowd")
}

pub fn build(r: &Row) -> (String, Args) {
    let a = args(&r.rest, PROPS);
    let mut s = Sheet::default();
    let mut d = Dice::new(57, r.no as u64);
    let mut a = a;
    match r.name.as_str() {
        "chair" => chair(&a, &mut s),
        "armchair" | "sofa" => armchair(&a, &mut s, r.name == "sofa"),
        "table" | "desk" => table(&a, &mut s),
        "bench" => bench(&a, &mut s),
        "stall" => stall(&a, &mut s, &mut d),
        "room" => room(&a, &mut s),
        "house" => house(&a, &mut s, &mut d),
        _ => {
            crowd(&a, &mut s, &mut d);
            // The area says where they are.
            a.keys.retain(|k: &Key| !matches!(k.name, "turn" | "at"));
        }
    }
    (s.0, a)
}

fn c(r: f32, g: f32, b: f32) -> V3 {
    linear(v(r, g, b))
}

fn chair(a: &Args, s: &mut Sheet) {
    let ink = a.inks.first().copied().unwrap_or(c(0.47, 0.30, 0.18));
    s.row(format!("part chair wood {} {}", hex(ink), hex(ink * 0.45)));
    s.row("cone .185 .44 .235 .019, .195 .012 .250 .013 mirror\ncone .175 .45 -.135 .020, .185 .012 -.185 .013 mirror");
    s.row("chain .175 .45 -.135 .019, .180 .70 -.165 .017, .185 .93 -.215 .016 mirror");
    s.row("hull 0 .452 -.155 .37 .034, 0 .455 .05 .41 .036, 0 .450 .245 .42 .034 square .5");
    s.row("rod -.18 .20 .235 .009, .18 .20 .235 .009\nrod .182 .16 .24 .009, .182 .16 -.165 .009 mirror");
    s.row("chain -.18 .90 -.205 .026, 0 .92 -.235 .030, .18 .90 -.205 .026\nchain -.175 .68 -.165 .014, 0 .685 -.19 .016, .175 .68 -.165 .014");
    if let Some(k) = a.key("cushion") {
        s.row(format!("part cushion cloth {}", hex(k.ink.unwrap_or(c(0.62, 0.32, 0.24)))));
        s.row("hull 0 .485 -.135 .34 .030, 0 .490 -.09 .37 .055, 0 .492 .05 .385 .060, 0 .490 .19 .38 .055, 0 .485 .235 .35 .030 square .4\nfolds 0 .50 .18 .20 way .6 .2 1 w .05 power .6");
    }
}

fn armchair(a: &Args, s: &mut Sheet, sofa: bool) {
    let ink = a.inks.first().copied().unwrap_or(c(0.36, 0.42, 0.36));
    let w = a.or("w", if sofa { 1.9 } else { 0.86 });
    let x = w * 0.5 - 0.10;
    s.row("part feet wood #4a3020");
    s.row(format!("cone {x} .11 .30 .022, {x} .01 .32 .015 mirror\ncone {x} .11 -.28 .022, {x} .01 -.31 .015 mirror"));
    s.row(format!("part armchair cloth {} {}", hex(ink), hex(ink * 0.5)));
    s.row(format!("box 0 .22 .02 {} .24 .72 round .08", w - 0.06));
    s.row(format!("box 0 .62 -.30 {} .74 .20 round .20 tilt -9 blend .02", w - 0.10));
    s.row(format!("chain {x} .50 -.30 .085, {x} .565 .05 .090, {x} .545 .34 .088, {x} .40 .385 .070 mirror blend .03\nbox {x} .36 .03 .15 .34 .70 round .2 mirror blend .02"));
    s.row(format!("folds 0 .80 -.18 .34 way .3 1 0 w .07 power .5\nfolds {x} .52 .30 .16 way 0 .3 1 w .04 power .8\nfolds -{x} .52 .30 .16 way 0 .3 1 w .04 power .8"));
    s.row(format!("part cushion cloth {}", hex(a.key_ink("cushion").unwrap_or(ink * 1.08))));
    let n = if sofa { 3 } else { 1 };
    let each = (w - 0.30) / n as f32;
    for i in 0..n {
        let m = (i as f32 - (n as f32 - 1.0) * 0.5) * each;
        s.row(format!("hull {m} .395 -.22 {} .08, {m} .405 -.16 {} .13, {m} .415 .08 {} .15, {m} .405 .30 {} .13, {m} .395 .365 {} .07 square .5 blend .004", each * 0.92, each * 0.97, each * 0.985, each * 0.97, each * 0.92));
    }
    s.row("folds 0 .46 .20 .26 way .5 .2 1 w .06 power .6");
}

fn table(a: &Args, s: &mut Sheet) {
    let ink = a.inks.first().copied().unwrap_or(c(0.50, 0.32, 0.19));
    let h = a.num("high").or(a.num("h")).unwrap_or(0.74);
    let round = a.has("round") || !(a.has("w") || a.has("d"));
    let w = a.or("w", 0.72);
    let d = a.or("d", if round { w } else { w * 0.6 });
    if round {
        s.row(format!("part foot metal {}", if a.has("wood") { hex(ink * 0.6) } else { "#2c2a29".into() }));
        s.row(format!("rod 0 .03 0 .022, 0 {} 0 .022\nlathe 0 0 0, 0 .20, .015 .19, .035 .06, .07 .026 smoothed", h - 0.03));
        s.row(format!("part table wood {} {}", hex(ink), hex(ink * 0.45)));
        s.row(format!("lathe 0 {} 0, 0 {}, .006 {}, .030 {}, .036 {}", h - 0.036, w * 0.47, w * 0.495, w * 0.5, w * 0.485));
    } else {
        s.row(format!("part table wood {} {}", hex(ink), hex(ink * 0.45)));
        s.row(format!("box 0 {} 0 {w} .038 {d} round .02\nbox 0 {} 0 {} .08 {} round .01", h - 0.019, h - 0.075, w * 0.9, d * 0.86));
        let (x, z) = (w * 0.44, d * 0.40);
        s.row(format!("cone {x} {0} {z} .028, {x} .012 {z} .018 mirror\ncone {x} {0} -{z} .028, {x} .012 -{z} .018 mirror", h - 0.05));
    }
    if let Some(k) = a.key("cloth") {
        let ink = hex(k.ink.unwrap_or(c(0.90, 0.87, 0.81)));
        s.row(format!("part tablecloth cloth {ink}"));
        if round {
            s.row(format!("lathe 0 {} 0, 0 {}, .16 {}, .235 {}, .240 {} smoothed\nfolds 0 {} 0 .26 way 0 1 0 w .06 hang 15 power 1", h - 0.236, w * 0.56, w * 0.535, w * 0.51, w * 0.48, h));
        } else {
            s.row(format!("box 0 {} 0 {} .20 {} round .06\nfolds 0 {h} 0 .22 way 0 1 0 w .05 hang 21 power 1", h - 0.095, w + 0.03, d + 0.03));
        }
    }
}

fn bench(a: &Args, s: &mut Sheet) {
    let ink = a.inks.first().copied().unwrap_or(c(0.44, 0.29, 0.17));
    let w = a.or("w", 1.6);
    let x = w * 0.5 - 0.14;
    s.row("part iron metal #26282a");
    s.row(format!("chain {x} .012 .26 .018, {x} .22 .22 .017, {x} .43 .24 .018, {x} .435 -.12 .018, {x} .90 -.27 .016 mirror\nchain {x} .43 -.10 .018, {x} .20 -.15 .017, {x} .012 -.24 .018 mirror\nchain {x} .43 .24 .015, {x} .64 .25 .015, {x} .66 .10 .015, {x} .64 -.18 .015 mirror"));
    s.row(format!("part bench wood {} {}", hex(ink), hex(ink * 0.45)));
    for z in [-0.095f32, 0.015, 0.125, 0.235] {
        s.row(format!("box 0 .455 {z} {w} .028 .092 round .15"));
    }
    for (y, z) in [(0.60f32, -0.165f32), (0.72, -0.200), (0.84, -0.238)] {
        s.row(format!("box 0 {y} {z} {w} .088 .026 round .15 tilt -17"));
    }
}

/// Heaps of round goods in shallow boxes under a striped awning.
fn stall(a: &Args, s: &mut Sheet, d: &mut Dice) {
    let w = a.or("w", 2.2);
    let (one, two) = (a.inks.first().copied().unwrap_or(d.pick(&[c(0.70, 0.22, 0.17), c(0.24, 0.42, 0.36), c(0.77, 0.50, 0.17), c(0.26, 0.36, 0.52)])), a.inks.get(1).copied().unwrap_or(c(0.91, 0.87, 0.78)));
    let x = w * 0.5 - 0.05;
    s.row("part posts wood #6b4a30 #3a2618");
    s.row(format!("rod {x} 0 .42 .024, {x} 2.02 .42 .024 mirror\nrod {x} 0 -.42 .026, {x} 2.32 -.42 .026 mirror\nrod -{x} 2.02 .42 .02, {x} 2.02 .42 .02\nbox 0 .74 0 {w} .05 .84 round .02\nrod {x} .02 .34 .025, {x} .74 .34 .025 mirror"));
    s.row(format!("part front cloth {}", hex(one * 0.7)));
    s.row(format!("box 0 .40 .40 {} .62 .02 round .02\nfolds 0 .74 .40 .75 way 0 1 0 w .05 hang 40 power .6", w * 0.97));
    s.row(format!("part awning cloth {}", hex(one)));
    let z = 0.70;
    s.row(format!("leaf 0 2.36 -.50 {0}, 0 2.26 0 {0}, 0 2.05 {z} {0} face 0 1 .35 thick .018", w * 0.53));
    s.row(format!("box 0 1.95 {z} {} .17 .014 round .03 blend .02", w * 1.05));
    s.row(format!("tint {} stripes {} axis x soft .004", hex(two), w / 6.0));
    // What is sold: heaps in boxes, each of one kind.
    let goods: &[(V3, V3, f32)] = if a.has("flowers") {
        &[]
    } else if a.has("bread") {
        &[(c(0.74, 0.50, 0.25), c(0.45, 0.26, 0.11), 0.075), (c(0.80, 0.60, 0.33), c(0.52, 0.31, 0.14), 0.060), (c(0.62, 0.38, 0.19), c(0.34, 0.19, 0.09), 0.085)]
    } else {
        &[(c(0.76, 0.18, 0.12), c(0.45, 0.07, 0.05), 0.045), (c(0.90, 0.52, 0.12), c(0.70, 0.32, 0.05), 0.048), (c(0.48, 0.60, 0.20), c(0.28, 0.38, 0.10), 0.047), (c(0.88, 0.76, 0.25), c(0.60, 0.46, 0.08), 0.046), (c(0.34, 0.15, 0.27), c(0.16, 0.06, 0.13), 0.044), (c(0.30, 0.46, 0.18), c(0.14, 0.25, 0.07), 0.075)]
    };
    let n = ((w / 0.44) as usize).max(2);
    let each = (w - 0.10) / n as f32;
    let first = d.bits() as usize;
    for i in 0..n {
        let m = (i as f32 - (n as f32 - 1.0) * 0.5) * each;
        s.row(format!("group at {m} .80 .02 tilt 14"));
        s.row("part crate wood #9a7448 #5c4024");
        s.row(format!("box 0 -.03 0 {0} .10 .70 round .02\ncut box 0 .03 0 {1} .10 .66", each * 0.95, each * 0.88));
        if a.has("flowers") {
            let ink = d.pick(&[c(0.86, 0.30, 0.32), c(0.90, 0.66, 0.22), c(0.92, 0.88, 0.84), c(0.60, 0.38, 0.62), c(0.88, 0.52, 0.56)]);
            s.row(format!("part leaves leaves #4c7038 #2c4a22 long .06\negg 0 .10 0 {} .13 .30\npart flowers paint {} {}", each * 0.40, hex(ink), hex(ink * 0.5)));
            for j in 0..16 {
                let (x, z) = ((j % 4) as f32 - 1.5 + d.off(0.3), (j / 4) as f32 - 1.5 + d.off(0.3));
                s.row(format!("egg {:.3} {:.3} {:.3} .034 .026 .034 blend .004", x * each * 0.20, 0.235 - 0.02 * (x * x + z * z) * 0.5 + d.off(0.012), z * 0.15));
            }
        } else {
            let (ink, dark, r) = goods[(first + i) % goods.len()];
            s.row(format!("part goods wet {} {} gloss .18", hex(ink), hex(dark)));
            let across = ((each * 0.86 / (r * 2.0)) as usize).clamp(1, 5);
            let deep = ((0.64 / (r * 2.0)) as usize).clamp(2, 7);
            for p in 0..across * deep {
                let (i, j) = (p % across, p / across);
                let x = (i as f32 - (across as f32 - 1.0) * 0.5) * r * 2.02 + if j % 2 == 0 { r * 0.35 } else { -r * 0.35 };
                let z = (j as f32 - (deep as f32 - 1.0) * 0.5) * r * 1.95;
                let bulge = 0.035 * (1.0 - (x / (each * 0.5)).powi(2)).max(0.0);
                s.row(format!("ball {:.3} {:.3} {:.3} {:.3} blend .001", x + d.off(r * 0.12), 0.045 + bulge + d.off(r * 0.25), z, r * d.from(0.94, 1.06)));
            }
            s.row(format!("tint {} spots .06 .30 soft .02 strength .5", hex(ink.mix(c(0.9, 0.8, 0.4), 0.35))));
        }
        s.row("end");
    }
}

/// A corner of a room: floor, back wall, one side wall with a window.
fn room(a: &Args, s: &mut Sheet) {
    let (w, d, h) = (a.or("w", 5.0), a.or("d", 4.4), a.num("high").or(a.num("h")).unwrap_or(2.8));
    let ink = a.key_ink("walls").or(a.key_ink("wall")).or(a.inks.first().copied()).unwrap_or(c(0.74, 0.68, 0.58));
    let floor = a.key_ink("floor").or(a.inks.get(1).copied()).unwrap_or(c(0.44, 0.29, 0.18));
    // The side on which the wall with the window stands.
    let q = if a.has("right") { 1.0 } else { -1.0 };
    let back = a.has("back");
    let open = !a.has("none");
    let (x, z) = (w * 0.5, d * 0.5);
    s.row(format!("part wall plaster {} bump .15", hex(ink)));
    // Wide enough that the end of a wall never shows.
    s.row(format!("box {} {} {} {} {h} .12", -q * w * 0.75, h * 0.5, -z - 0.06, w * 2.5));
    s.row(format!("box {} {} {} .12 {h} {}", q * (x + 0.06), h * 0.5, d * 0.25, d * 1.5));
    let (ww, wh, wy) = (1.25, 1.35, 1.55);
    let at = if back { v(q * w * 0.12, wy, -z) } else { v(q * x, wy, d * 0.02) };
    let turn = if back { 0.0 } else { -q * 90.0 };
    s.row(format!("tint {} below .10 strength .5", hex(ink * 0.6)));
    s.row(format!("part skirting paint {}", hex(ink.mix(c(0.94, 0.91, 0.85), 0.6))));
    s.row(format!("box {} .05 {} {} .10 .03 round .1\nbox {} .05 {} .03 .10 {} round .1", -q * w * 0.75, -z + 0.015, w * 2.5, q * (x - 0.015), d * 0.25, d * 1.5));
    s.row(format!("part boards wood {} {}", hex(floor), hex(floor * 0.5)));
    s.row(format!("box {} -.03 {} {} .06 {} round .001\ntint {} stripes .16 axis x soft .004 strength .35", -q * w * 0.75, d * 0.5, w * 2.5, d * 2.0, hex(floor * 0.55)));
    if !open {
        return;
    }
    s.row(format!("group window at {:.3} {:.3} {:.3} turn {turn}", at.x, at.y, at.z));
    let night = a.has("night");
    let (sky, land) = if night { ("#26314c", "#141a26") } else { ("#f1f3ee", "#a9b893") };
    s.row(format!("part view glow {} power {}\nbox 0 0 .012 {ww} {wh} .012", a.key_ink("window").map_or(sky.to_string(), hex), if night { 0.25 } else { 1.15 }));
    s.row(format!("tint {land} below -.18 soft .22 strength .75\ntint {} patches .30 .45 below .10 soft .14 strength .55", if night { "#0c111b" } else { "#7f9670" }));
    let frame = hex(c(0.93, 0.90, 0.84));
    s.row(format!("part frame paint {frame}"));
    let (x, y) = (ww * 0.5, wh * 0.5);
    s.row(format!("box {x} 0 .03 .07 {0} .08 round .05 mirror\nbox 0 {y} .03 {1} .07 .08 round .05\nbox 0 -{y} .05 {2} .05 .16 round .1\nbox 0 0 .03 .045 {wh} .05 round .05\nbox 0 .22 .03 {ww} .035 .045 round .05", wh + 0.12, ww + 0.14, ww + 0.24));
    if a.has("curtain") || a.has("curtains") {
        let ink = hex(a.key_ink("curtain").or(a.key_ink("curtains")).unwrap_or(c(0.86, 0.80, 0.70)));
        s.row(format!("part curtain cloth {ink} glow .5"));
        s.row(format!("leaf {0} {1} .12 .20, {0} 0 .13 .17, {2} -{3} .13 .20 face 0 0 1 folds .22 thick .025 mirror\nrod -{4} {5} .12 .012, {4} {5} .12 .012", x + 0.08, y + 0.12, x + 0.12, y + 0.62, x + 0.36, y + 0.17));
    }
    s.row("end");
}

/// A plain house: plaster front with rows of windows, a door or a shop below, a tiled roof.
fn house(a: &Args, s: &mut Sheet, d: &mut Dice) {
    let floors = a.or("floors", if a.has("shop") { 3.0 } else { 2.0 }).clamp(1.0, 7.0) as usize;
    let w = a.or("w", d.from(5.2, 7.4));
    let deep = a.or("d", 6.0);
    let each = 2.9;
    let h = a.num("high").or(a.num("h")).unwrap_or(floors as f32 * each + 0.35);
    let walls = [c(0.80, 0.71, 0.57), c(0.74, 0.58, 0.46), c(0.70, 0.68, 0.62), c(0.80, 0.63, 0.48), c(0.62, 0.65, 0.64), c(0.72, 0.52, 0.42)];
    let own = d.pick(&walls);
    let ink = a.key_ink("walls").or(a.key_ink("wall")).or(a.inks.first().copied()).unwrap_or(own);
    let roof = a.key_ink("roof").or(a.inks.get(1).copied()).unwrap_or(d.pick(&[c(0.50, 0.27, 0.19), c(0.42, 0.25, 0.20), c(0.34, 0.34, 0.37)]));
    let z = deep * 0.5;
    s.row(format!("part house plaster {} bump .3", hex(ink)));
    s.row(format!("box 0 {} 0 {w} {h} {deep}", h * 0.5));
    s.row(format!("tint {} below .7 soft .12 strength .45\ntint {} patches .9 .4 soft .3 strength .18", hex(ink * 0.55), hex(ink * 0.7)));
    s.row(format!("part roof tiles {} {}", hex(roof), hex(roof * 0.5)));
    s.row(format!("roof 0 {h} 0 {} {} {}", w + 0.3, deep * 0.36, deep + 0.7));
    s.row(format!("part trim plaster {}", hex(ink.mix(c(0.95, 0.92, 0.86), 0.65))));
    s.row(format!("box 0 {} {} {} .16 .14 round .03", h - 0.10, z + 0.05, w + 0.1));
    let n = ((w / 1.75) as usize).max(1);
    let lit = a.has("light") || a.has("night");
    for f in 0..floors {
        let shop = f == 0 && a.has("shop");
        for i in 0..n {
            let x = (i as f32 - (n as f32 - 1.0) * 0.5) * (w / n as f32);
            let y = f as f32 * each;
            if f == 0 && i == n / 2 && !shop {
                let door = a.key_ink("door").unwrap_or(c(0.28, 0.36, 0.32));
                s.row(format!("part door wood {} {}\nbox {x} 1.08 {} 1.0 2.12 .06 round .02\ncrease {x} .1 {1}, {x} 2.1 {1} w .02", hex(door), z + 0.01, z + 0.04));
                continue;
            }
            let light = lit && d.one() < 0.45;
            let shutters = f > 0 && !shop && d.one() < 0.9;
            s.row(format!("window {x} {} {} {} {} {}", y + if shop { 1.35 } else { 1.65 }, z + 0.01, if shop { w / n as f32 * 0.82 } else { 0.95 }, if shop { 2.0 } else { 1.45 }, if shop { "shop" } else if light { "home" } else { "dark" }));
            if shutters {
                let ink = roof.mix(c(0.30, 0.42, 0.38), 0.75);
                s.row(format!("part shutters wood {}\nbox {} {} {} .42 1.5 .05 round .02\nbox {} {1} {2} .42 1.5 .05 round .02\ntint {} stripes .08 axis y strength .4", hex(ink), x - 0.74, y + 1.65, z + 0.04, x + 0.74, hex(ink * 0.5)));
            }
        }
    }
}

/// Many people, everyone different: some walk, some stand and talk in pairs.
fn crowd(a: &Args, s: &mut Sheet, d: &mut Dice) {
    let n = (a.all().first().copied().unwrap_or(8.0).clamp(1.0, 24.0)) as usize;
    let area = a.key("area").map(|k| k.nums.clone()).filter(|n| n.len() == 4).unwrap_or(vec![-3.0, -4.0, 3.0, 1.0]);
    let (x0, x1) = (area[0].min(area[2]), area[0].max(area[2]));
    let (z0, z1) = (area[1].min(area[3]), area[1].max(area[3]));
    let walk = a.has("walk") || a.has("walking");
    let talk = a.has("talk") || a.has("talking");
    let mut put: Vec<(f32, f32)> = Vec::new();
    let mut k = 0;
    while k < n {
        // The place that is farthest from everybody else, out of a few tries.
        let mut best = (0.0, 0.0, -1.0f32);
        for _ in 0..14 {
            let q = (d.from(x0, x1), d.from(z0, z1));
            // Next to each other in the picture is worth more than one behind the other.
            let far = put.iter().map(|p| ((p.0 - q.0) * 1.6).hypot((p.1 - q.1) * 0.8)).fold(9.0f32, f32::min);
            if far > best.2 {
                best = (q.0, q.1, far);
            }
        }
        let (x, z) = (best.0, best.1);
        put.push((x, z));
        let kind = |d: &mut Dice| {
            let origin = d.pick(&["", "", "", "african", "asian", "indian", "latin"]);
            let age = d.pick(&["age 24", "age 31", "age 42", "age 55", "age 72", "age 36"]);
            if d.one() < 0.12 { format!("{} {origin}", d.pick(&["girl age 8", "boy age 9", "girl age 11"])) } else { format!("{} {age} {origin}", d.pick(&["man", "woman"])) }
        };
        let extra = |d: &mut Dice| d.pick(&["bag", "", "hat", "scarf", "basket", "cap", "backpack", "", "glasses", ""]);
        let dress = |d: &mut Dice, who: &str| {
            if who.starts_with("woman") || who.starts_with("girl") { d.pick(&["dress", "skirt sweater", "coat", "jacket jeans", "dress", "blouse trousers"]) } else { d.pick(&["coat", "jacket", "shirt", "sweater jeans", "shirt jeans"]) }
        };
        let pair = k + 1 < n && if talk { true } else { !walk && d.one() < 0.42 };
        if pair {
            let turn = d.from(-50.0, 50.0);
            let (sn, cs) = turn.to_radians().sin_cos();
            for side in [-1.0f32, 1.0] {
                let who = kind(d);
                let (wear, more) = (dress(d, &who), if side > 0.0 { extra(d) } else { "" });
                let does = if side > 0.0 { "talk" } else { d.pick(&["", "crossed", "", "hips"]) };
                s.row(format!("person {who} at {:.2} 0 {:.2} turn {:.0} {does} {wear} {more}", x + side * 0.42 * cs, z - side * 0.42 * sn, turn - side * 82.0 + side * 22.0));
            }
            k += 2;
        } else {
            let who = kind(d);
            let (wear, more) = (dress(d, &who), extra(d));
            let turn = if d.one() < 0.5 { d.from(-75.0, 75.0) } else { d.from(105.0, 255.0) };
            let does = if walk || d.one() < 0.75 { "walk" } else { "stand" };
            s.row(format!("person {who} at {x:.2} 0 {z:.2} turn {turn:.0} {does} {wear} {more}"));
            k += 1;
        }
    }
}
