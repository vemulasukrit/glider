//! Looks at the world pixel by pixel, then paints it: broad strokes along the forms,
//! hair, trees, and at the end glass, smoke and glow.

use crate::brush::{Back, Stroke, Tip, pull};
use crate::finish;
use crate::ground;
use crate::hair;
use crate::math::{Dice, V3, fbm, mix, noise, step, tone, v};
use crate::nature::{self, Tree};
use crate::pool;
use crate::room;
use crate::scene::{Kind, Line};
use crate::skin::{look, shade};
use crate::sky;
use crate::world::{View, World, corners, shown};

/// What a pixel shows when it shows no part.
pub const SKY: u32 = u32::MAX;
pub const GROUND: u32 = u32::MAX - 1;

/// What was found behind one pixel.
#[derive(Clone, Copy, Debug)]
pub struct Seen {
    pub far: f32,
    pub on: u32,
    pub n: V3,
    pub lit: f32,
    pub open: f32,
}

/// The mirror image that water shows.
pub struct Mirror {
    px: Vec<V3>,
    wide: usize,
    tall: usize,
}

impl Mirror {
    fn at(&self, x: f32, y: f32) -> V3 {
        let x = x.clamp(0.0, self.wide as f32 - 1.01);
        let y = y.clamp(0.0, self.tall as f32 - 1.01);
        let (i, j) = (x as usize, y as usize);
        let g = |i: usize, j: usize| self.px[j * self.wide + i];
        let (fx, fy) = (x - i as f32, y - j as f32);
        let (i1, j1) = ((i + 1).min(self.wide - 1), (j + 1).min(self.tall - 1));
        g(i, j).mix(g(i1, j), fx).mix(g(i, j1).mix(g(i1, j1), fx), fy)
    }
}

const TILE: usize = 32;

/// What a window shows: the imagined room, and the street mirrored in the pane. None for all other things.
pub fn through_window(w: &World, k: usize, lp: V3, ld: V3) -> Option<V3> {
    let t = &w.things[k];
    let r = t.part.stuff.room.as_ref()?;
    if t.part.stuff.kind != Kind::Room || ld.z >= 0.0 {
        return None;
    }
    let inside = room::see(t, r, lp, ld);
    let d = t.part.place.dir_out(ld);
    let n = t.part.place.dir_out(v(0.0, 0.0, 1.0));
    let away = d - n * (2.0 * n.dot(d));
    let f = 0.05 + 0.75 * (1.0 + n.dot(d)).clamp(0.0, 1.0).powi(4);
    Some(inside * (1.0 - f) + w.around(away, 0.1) * f)
}

struct Eye<'a> {
    w: &'a World,
    tiles: Vec<Vec<u16>>,
    /// Squares in which something is only a pixel or two thick: there every pixel is looked at.
    slim: Vec<bool>,
    across: usize,
    mirror: Option<Mirror>,
}

impl<'a> Eye<'a> {
    fn new(w: &'a World, mirror: Option<Mirror>) -> Eye<'a> {
        let q = &w.view;
        let (across, down) = (q.wide.div_ceil(TILE), q.tall.div_ceil(TILE));
        let mut tiles = vec![Vec::new(); across * down];
        let mut slim = vec![false; across * down];
        for (i, t) in w.things.iter().enumerate() {
            let pts: Vec<_> = corners(t.lo, t.hi).iter().map(|c| q.see(*c)).collect();
            let (mut lo, mut hi) = ([0.0f32; 2], [q.wide as f32, q.tall as f32]);
            // A thing that reaches behind the eye may be anywhere in the picture.
            if pts.iter().all(Option::is_some) {
                for k in 0..2 {
                    lo[k] = pts.iter().flatten().map(|p| p.0[k]).fold(f32::MAX, f32::min).max(0.0);
                    hi[k] = pts.iter().flatten().map(|p| p.0[k]).fold(f32::MIN, f32::max).min(hi[k]);
                }
            }
            if lo[0] >= hi[0] || lo[1] >= hi[1] {
                continue;
            }
            let near = ((t.lo + t.hi) * 0.5 - q.eye).len().max(1e-6);
            let thin = t.solid.thinnest * t.part.place.size / q.pixel(near) < 1.6;
            for y in lo[1] as usize / TILE..=(hi[1] as usize / TILE).min(down - 1) {
                for x in lo[0] as usize / TILE..=(hi[0] as usize / TILE).min(across - 1) {
                    tiles[y * across + x].push(i as u16);
                    slim[y * across + x] |= thin;
                }
            }
        }
        Eye { w, tiles, slim, across, mirror }
    }

    fn list(&self, x: f32, y: f32) -> &[u16] {
        let (x, y) = ((x.max(0.0) as usize / TILE).min(self.across - 1), y.max(0.0) as usize / TILE);
        &self.tiles[(y * self.across + x).min(self.tiles.len() - 1)]
    }

    /// Looks at a strip of rows. Every second pixel of every second row is looked at first; where
    /// four of them agree, the pixels between them are not worth a look of their own.
    fn strip(&self, y0: usize, y1: usize) -> Vec<(V3, Seen)> {
        let (wide, tall) = (self.w.view.wide, self.w.view.tall);
        let look = |x: usize, y: usize| {
            let (c, q) = self.trace(x as f32 + 0.5, y as f32 + 0.5);
            (tone(c), q)
        };
        let across = wide / 2 + 1;
        let row = |y: usize| -> Vec<(V3, Seen)> { (0..across).map(|i| look((i * 2).min(wide - 1), y.min(tall - 1))).collect() };
        let mut out = Vec::with_capacity((y1 - y0) * wide);
        let mut above = row(y0);
        let mut y = y0;
        while y < y1 {
            let below = row(y + 2);
            for j in 0..2.min(y1 - y) {
                for x in 0..wide {
                    let (i, dx) = (x / 2, x % 2);
                    if j == 0 && dx == 0 {
                        out.push(above[i]);
                        continue;
                    }
                    let k = (i + 1).min(across - 1);
                    let four = [&above[i], &above[k], &below[i], &below[k]];
                    let slim = self.slim[(y / TILE * self.across + x / TILE).min(self.slim.len() - 1)];
                    if slim || !self.agree(four) {
                        out.push(look(x, y + j));
                        continue;
                    }
                    let (u, t) = (dx as f32 * 0.5, j as f32 * 0.5);
                    let k = [(1.0 - u) * (1.0 - t), u * (1.0 - t), (1.0 - u) * t, u * t];
                    let sum = |f: &dyn Fn(&(V3, Seen)) -> f32| four.iter().zip(k).map(|(q, k)| f(q) * k).sum::<f32>();
                    let sum3 = |f: &dyn Fn(&(V3, Seen)) -> V3| four.iter().zip(k).fold(V3::default(), |s, (q, k)| s + f(q) * k);
                    let on = four[0].1.on;
                    let far = if on == SKY { four[0].1.far } else { 1.0 / sum(&|q| 1.0 / q.1.far.max(1e-6)) };
                    out.push((sum3(&|q| q.0), Seen { far, on, n: sum3(&|q| q.1.n).unit(), lit: sum(&|q| q.1.lit), open: sum(&|q| q.1.open) }));
                }
            }
            above = below;
            y += 2;
        }
        out
    }

    /// Whether four pixels around a gap show the same smooth surface.
    fn agree(&self, q: [&(V3, Seen); 4]) -> bool {
        let on = q[0].1.on;
        if q.iter().any(|p| p.1.on != on) {
            return false;
        }
        let limit = match on {
            SKY => 0.06,
            GROUND => 0.055,
            k => match self.w.things[k as usize].part.stuff.kind {
                // Strokes will cover these anyway.
                Kind::Fur | Kind::Hair | Kind::Feathers | Kind::Leaves => 0.16,
                Kind::Eye | Kind::Room | Kind::Glow | Kind::Brick | Kind::Tiles => return false,
                _ => 0.022,
            },
        };
        let c = q[0].0;
        let same = |p: &&(V3, Seen)| (p.0 - c).abs().most() < limit && (on >= GROUND || p.1.n.dot(q[0].1.n) > 0.90 && (p.1.far - q[0].1.far).abs() < 0.03 * p.1.far);
        q[1..].iter().all(same) && (q[1].0 - q[2].0).abs().most() < limit
    }

    /// The light that comes from one point of the picture, and what is there.
    fn trace(&self, x: f32, y: f32) -> (V3, Seen) {
        let w = self.w;
        let (o, d) = (w.view.from(), w.view.ray(x, y));
        let floor = if w.view.flip.is_some() { None } else { ground::hit(w, o, d) };
        let thing = w.first(self.list(x, y), o, d, floor.unwrap_or(1e7), |t| w.view.pixel(t), false);
        if let Some((far, k)) = thing {
            // A little below the water line still counts, because waves bend the view past it.
            if !(w.view.flip.is_some() && (o + d * far).y < w.scene.level - w.size * 0.06) {
                return self.thing(o, d, far, k);
            }
        }
        match floor {
            Some(far) => {
                let (c, s) = self.floor(x, y, o + d * far, d, far);
                if !w.light.indoors {
                    return (c, s);
                }
                // In a studio the table fades into the cloth behind it.
                let near = (w.mid - w.view.eye).len();
                (c.mix(sky::colour(w, d), step(near * 1.05, near * 2.0, far)), s)
            }
            None => (sky::colour(w, d), Seen { far: f32::MAX, on: SKY, n: -d, lit: 1.0, open: 1.0 }),
        }
    }

    fn thing(&self, o: V3, d: V3, far: f32, k: usize) -> (V3, Seen) {
        let w = self.w;
        let t = &w.things[k];
        let place = &t.part.place;
        let p = o + d * far;
        let lp = place.inward(p);
        let e = (t.solid.cell() * 0.10).max(w.view.pixel(far) * 0.5 / place.size);
        let ln = t.solid.normal(lp, e);
        let n = place.dir_out(ln);
        let spot = t.solid.spot(lp);
        if let Some(c) = through_window(w, k, lp, place.dir_in(d)) {
            // Light cuts through haze better than anything it falls on.
            return (w.air(c, far * 0.8, d), Seen { far, on: k as u32, n, lit: 0.0, open: 1.0 });
        }
        let mut l = look(t, lp, ln, 0.0, &spot);
        let lit = if n.dot(w.light.sun_at) < -0.4 { 0.0 } else { w.sunlit(p, n) };
        let open = w.open(p, n, t.solid.thin * place.size * 0.75, Some(t));
        let nn = place.dir_out(l.n);
        if l.gloss > 0.5 && l.rough < 0.34 && w.view.flip.is_none() && t.part.stuff.kind != Kind::Eye {
            // Lacquer, chrome and wet things mirror what stands around them.
            let away = d - nn * (2.0 * nn.dot(d));
            l.mirror = w.glance(p + n * (t.solid.cell() * place.size * 0.5), away, k);
        }
        let mut c = shade(w, p, nn, -d, &l, lit, open);
        let far_seen = if t.part.stuff.kind == Kind::Glow { far * 0.8 } else { far };
        if t.part.stuff.kind == Kind::Eye {
            c += sparkle_of_life(w, n, -d);
        }
        (w.air(c, far_seen, d), Seen { far, on: k as u32, n, lit, open })
    }

    fn floor(&self, x: f32, y: f32, p: V3, d: V3, far: f32) -> (V3, Seen) {
        let w = self.w;
        let Some(s) = ground::spot(w, p, w.view.pixel(far)) else { return (sky::colour(w, d), Seen { far, on: SKY, n: -d, lit: 1.0, open: 1.0 }) };
        let up = v(0.0, 1.0, 0.0);
        let lit = w.sunlit(p, up);
        let open = w.open(p, up, w.size * 0.42, None);
        let mut l = s.look;
        let wet = l.gloss;
        // Shine is worked out below, with the true mirror image.
        l.gloss = 0.0;
        let touch = 1.0 - 0.55 * (-(w.field.at(p + up * (w.size * 0.02)) / (w.size * 0.03)).max(0.0)).exp();
        let mut c = shade(w, p, l.n, -d, &l, lit, open) * mix(touch, 1.0, s.water);
        if wet > 0.0 {
            let nv = l.n.dot(-d).clamp(0.0, 1.0);
            let f = mix(0.04, 0.10, s.water) + (1.0 - nv).powi(4) * mix(0.45, 0.88, s.water);
            let f = f * wet;
            let image = match &self.mirror {
                Some(m) => {
                    let k = w.view.tall as f32 * mix(0.30, 0.38, s.water);
                    let (sx, sy) = (m.wide as f32 / w.view.wide as f32, m.tall as f32 / w.view.tall as f32);
                    let (dx, dy) = (l.n.dot(w.view.right) * k, (l.n.z * w.view.fwd.z + l.n.x * w.view.fwd.x) * k * 2.2);
                    let blur = l.rough * 26.0 + 1.5 * s.water;
                    let g = |a: f32, b: f32| m.at((x + dx + a * blur) * sx, (y + dy + b * blur * 2.4) * sy);
                    if s.streak > 0.0 {
                        // Rough wet ground draws every light out into a long streak towards the eye.
                        let long = w.view.tall as f32 * 0.16 * s.streak;
                        let start = noise(v(x * 0.9, y * 0.23, 5.0)) - 0.5;
                        let mut sum = V3::default();
                        for i in 0..9 {
                            let b = (i as f32 + start) / 8.0 - 0.36;
                            sum += shown(m.at((x + dx * 0.4 + (noise(v(x * 0.5, i as f32, y * 0.5)) - 0.5) * 7.0) * sx, (y + dy * 0.4 - b * long) * sy)) * (1.0 - b.abs());
                        }
                        let sharp = shown(g(0.0, 0.0));
                        // Water stands only in the hollows; between them the grit breaks the image up.
                        let pool = step(0.60, 0.95, wet) * step(0.40, 0.62, fbm(p * (2.6 / w.size) + v(5.0, 0.0, 2.0), 3));
                        let grit = 0.55 + 0.45 * noise(p * (90.0 / w.size));
                        (sum / 6.0 * grit).mix(sharp, 0.12 + 0.70 * pool)
                    } else {
                        shown((g(0.0, 0.0) * 2.0 + g(-0.6, 0.3) + g(0.6, -0.3) + g(0.2, 1.0) + g(-0.2, -1.0)) / 6.0)
                    }
                }
                None => w.around(l.n * (2.0 * l.n.dot(-d)) + d, l.rough),
            };
            c = c * (1.0 - f) + image * f;
            let half = (w.light.sun_at - d).unit();
            let sharp = l.n.dot(half).max(0.0).powf(mix(60.0, 700.0, s.water));
            c += w.light.sun * (sharp * lit * wet * 2.5);
        }
        (w.air(c, far, d), Seen { far, on: GROUND, n: l.n, lit, open })
    }
}

/// The window or the sun mirrored in an eye. Without it an eye looks dead, so it is always there.
fn sparkle_of_life(w: &World, n: V3, to_eye: V3) -> V3 {
    let up = v(0.0, 1.0, 0.0);
    let main = (w.light.sun_at * 0.55 + to_eye * 1.1 + up * 0.30).unit();
    let low = (to_eye * 1.1 - w.light.sun_at * 0.35 - up * 0.22).unit();
    v(1.0, 0.97, 0.92) * (3.0 * step(0.977, 0.989, n.dot(main))) + w.light.sky * (0.35 * step(0.955, 0.995, n.dot(low)))
}

/// Two pixels that an eye would see an edge between.
fn differs(a: &Seen, b: &Seen, ca: V3, cb: V3) -> bool {
    if a.on != b.on {
        return true;
    }
    if a.on >= GROUND {
        return (ca - cb).abs().most() > 0.13;
    }
    ((a.far - b.far).abs() > 0.02 * a.far || a.n.dot(b.n) < 0.82) || (ca - cb).abs().most() > 0.13
}

pub struct Image {
    pub px: Vec<V3>,
    /// Distance of the uppermost paint.
    pub far: Vec<f32>,
    /// The thing that each pixel shows under the strokes.
    pub on: Vec<u32>,
}

/// Paints one view of the world. The mirror image is painted with a coarser hand.
pub fn paint(w: &World, trees: &[Tree], mirror: Option<Mirror>, behind: Option<&[[f32; 4]]>, coarse: bool) -> Image {
    let (wide, tall) = (w.view.wide, w.view.tall);
    let mut watch = pool::Watch::new();
    let eye = Eye::new(w, mirror);
    let strips = pool::each(tall.div_ceil(16), |s| eye.strip(s * 16, ((s + 1) * 16).min(tall)));
    let (mut px, seen): (Vec<V3>, Vec<Seen>) = strips.into_iter().flatten().unzip();
    watch.lap("look");
    if !coarse {
        smooth_edges(&eye, &mut px, &seen);
    }
    watch.lap("edges");
    if let Some(flat) = behind {
        for ((p, s), f) in px.iter_mut().zip(&seen).zip(flat) {
            if s.on == SKY {
                *p = *p * (1.0 - f[3]) + v(f[0], f[1], f[2]);
            }
        }
    }
    let back: Vec<Back> = seen.iter().map(|s| Back { far: s.far, on: s.on }).collect();
    let mut far: Vec<f32> = seen.iter().map(|s| s.far).collect();
    if !coarse {
        // Edges and small things stay as they are, the brush only gives the surfaces life.
        let clean = px.clone();
        finish::over_paint(w, &mut px, &seen, &back);
        finish::keep_detail(w, &mut px, &clean, &seen);
    }
    watch.lap("brush");
    let mut strokes = hair::grow(w, &seen, if coarse { 0.5 } else { 1.0 });
    watch.lap("hair");
    strokes.extend(nature::trees(w, trees));
    watch.lap("trees");
    strokes.extend(nature::strew(w, &back));
    watch.lap("strew");
    strokes.extend(lines(w));
    strokes.extend(whiskers(w));
    watch.lap(&format!("lines, all strokes {}", strokes.len()));
    // From far to near, as a painter works.
    strokes.sort_by(|a, b| b.key.total_cmp(&a.key));
    pull(&strokes, &mut px, &mut far, &back, wide);
    drop(strokes);
    watch.lap("pull");
    finish::smoke(w, &mut px, &mut far);
    glass(&eye, &mut px, &mut far);
    watch.lap("smoke and glass");
    Image { px, far, on: seen.into_iter().map(|s| s.on).collect() }
}

/// How many times smaller the picture must be so that it does not take forever.
/// Only scenes with hundreds of things on top of each other need this.
pub fn burden(w: &World) -> f32 {
    let eye = Eye::new(w, None);
    let work = eye.tiles.iter().map(|t| t.len() as f32).sum::<f32>() * (TILE * TILE) as f32;
    (work / 6.0e7).sqrt().max(1.0)
}

/// The brightness of every eighth pixel, for `World::expose`.
pub fn sketch(w: &World) -> Vec<f32> {
    let eye = Eye::new(w, None);
    let step = (w.view.tall / 90).max(1);
    pool::each(w.view.tall / step, |y| (0..w.view.wide / step).map(|x| eye.trace((x * step) as f32 + 0.5, (y * step) as f32 + 0.5).0.grey()).collect::<Vec<_>>()).concat()
}

pub fn mirror(w: &World, trees: &[Tree]) -> Mirror {
    let (wide, tall) = ((w.view.wide / 2).max(8), (w.view.tall / 2).max(8));
    let k = wide as f32 / w.view.wide as f32;
    let was = &w.view;
    let view = View { focal: was.focal * k, wide, tall, mid: [was.mid[0] * k, was.mid[1] * k], flip: Some(w.scene.level), ..was.clone() };
    let there = w.seen_by(view);
    let image = paint(&there, trees, None, None, true);
    Mirror { px: image.px, wide, tall }
}

/// Looks a few times more where edges run through a pixel.
fn smooth_edges(eye: &Eye, px: &mut [V3], seen: &[Seen]) {
    let (wide, tall) = (eye.w.view.wide, eye.w.view.tall);
    let first = px.to_vec();
    pool::rows(px, wide, 8, |y0, strip| {
        for (i, p) in strip.iter_mut().enumerate() {
            let at = y0 * wide + i;
            let (x, y) = (at % wide, at / wide);
            let edge = |j: usize| differs(&seen[at], &seen[j], first[at], first[j]);
            let any = (x > 0 && edge(at - 1)) || (x + 1 < wide && edge(at + 1)) || (y > 0 && edge(at - wide)) || (y + 1 < tall && edge(at + wide));
            // Hair is painted over its own thing later: only its outline counts.
            let covered = eye.w.things.get(seen[at].on as usize).is_some_and(|t| matches!(t.part.stuff.kind, Kind::Fur | Kind::Hair | Kind::Feathers | Kind::Leaves));
            if any && !covered {
                let more = [(0.125, 0.375), (0.375, 0.875), (0.625, 0.125), (0.875, 0.625)];
                let sum = more.iter().fold(first[at], |s, (a, b)| s + tone(eye.trace(x as f32 + a, y as f32 + b).0));
                *p = sum / 5.0;
            }
        }
    });
}

/// The nearest skin to a point: which thing, and the point moved onto it.
fn onto(w: &World, p: V3, reach: f32) -> Option<(usize, V3)> {
    let mut best: Option<(f32, usize)> = None;
    for (i, t) in w.things.iter().enumerate() {
        let out = (t.lo - p).max(p - t.hi).max(V3::default()).len();
        if out > reach || t.part.stuff.kind == Kind::Eye {
            continue;
        }
        let d = (t.solid.exact(t.part.place.inward(p)) * t.part.place.size).abs();
        if best.is_none_or(|b| d < b.0) {
            best = Some((d, i));
        }
    }
    let (_, i) = best?;
    let t = &w.things[i];
    let mut q = t.part.place.inward(p);
    for _ in 0..8 {
        let n = t.solid.normal(q, t.solid.cell() * 0.2);
        q = q - n * (t.solid.exact(q) * 0.9);
    }
    Some((i, t.part.place.out(q)))
}

fn lines(w: &World) -> Vec<Stroke> {
    let made = pool::each(w.scene.lines.len(), |i| line(w, &w.scene.lines[i], i as u32));
    made.into_iter().flatten().collect()
}

fn line(w: &World, l: &Line, no: u32) -> Vec<Stroke> {
    let long: f32 = l.pts.windows(2).map(|p| (p[1] - p[0]).len()).sum();
    let reach = if l.snap { long + w.size * 0.3 } else { l.w * 4.0 };
    let mut on = GROUND - 1;
    let mut pts: Vec<([f32; 2], f32)> = Vec::new();
    let mut lit = 1.0;
    for p in &l.pts {
        let hold = onto(w, *p, reach);
        let mut q = *p;
        if let Some((k, s)) = hold {
            on = k as u32;
            if l.snap {
                q = s;
            }
        }
        let Some(at) = w.view.see(q) else { return vec![] };
        pts.push(at);
        lit = w.sunlit(q, (w.view.from() - q).unit());
    }
    if pts.len() < 2 {
        return vec![];
    }
    let far = pts.iter().map(|p| p.1).sum::<f32>() / pts.len() as f32;
    let bright = if l.glow { shown(l.ink.mix(v(1.0, 1.0, 1.0) * l.ink.most(), 0.30)) * 1.6 } else { l.ink * (w.light.sun * (0.5 * lit) + w.light.sky * 0.8) };
    let ink = tone(w.air(bright, far, (l.pts[0] - w.view.from()).unit()));
    let width = l.w / w.view.pixel(far);
    let end = l.end.map(|e| e / w.view.pixel(far));
    let slack = l.w * 4.0 + long * 0.12;
    let finish = |mut s: Stroke| {
        (s.alpha, s.on, s.slack, s.key, s.seed, s.dry, s.soft) = (l.alpha, on, slack, far - slack, no, 0.4, 0.15);
        s
    };
    if !l.even && end.is_none() && (pts.len() <= 4 || pts.len() == 13) {
        // One pull of the brush through all points.
        let at = |t: f32| {
            let x = t * (pts.len() - 1) as f32;
            let i = (x as usize).min(pts.len() - 2);
            let f = x - i as f32;
            [mix(pts[i].0[0], pts[i + 1].0[0], f), mix(pts[i].0[1], pts[i + 1].0[1], f)]
        };
        let (a, b, c, d) = (at(0.0), at(1.0 / 3.0), at(2.0 / 3.0), at(1.0));
        let q = |k: usize| (-5.0 * a[k] + 18.0 * b[k] - 9.0 * c[k] + 2.0 * d[k]) / 6.0;
        let r = |k: usize| (2.0 * a[k] - 9.0 * b[k] + 18.0 * c[k] - 5.0 * d[k]) / 6.0;
        let mut s = Stroke::new(a, b, d, width, ink, far);
        (s.p, s.tip) = ([a, [q(0), q(1)], [r(0), r(1)], d], Tip::Leaf);
        return vec![finish(s)];
    }
    let n = pts.len();
    let mut halo = Vec::new();
    if l.glow {
        // The air around a neon tube glows too.
        for (wide, alpha) in [(7.0, 0.10), (3.2, 0.22)] {
            halo.extend(pts.windows(2).map(|p| {
                let mut s = finish(Stroke::new(p[0].0, [(p[0].0[0] + p[1].0[0]) * 0.5, (p[0].0[1] + p[1].0[1]) * 0.5], p[1].0, width * wide, tone(shown(l.ink)), far));
                (s.tip, s.alpha, s.soft, s.dry, s.key) = (Tip::Flat, alpha, 1.0, 0.0, far - slack * 0.9);
                s
            }));
        }
    }
    let strokes = (0..n - 1)
        .map(|i| {
            let (a, b) = (pts[i].0, pts[i + 1].0);
            let (p, q) = (pts[i.saturating_sub(1)].0, pts[(i + 2).min(n - 1)].0);
            let t = (i as f32 + 0.5) / (n - 1) as f32;
            let wide = match end {
                Some(e) => mix(width, e, t),
                None if l.even => width,
                None => width * (4.0 * t * (1.0 - t)).powf(0.4),
            };
            let mut s = Stroke::new(a, a, b, wide, ink, far);
            s.p = if l.even {
                std::array::from_fn(|i| std::array::from_fn(|k| mix(a[k], b[k], i as f32 / 3.0)))
            } else {
                [a, std::array::from_fn(|k| a[k] + (b[k] - p[k]) / 6.0), std::array::from_fn(|k| b[k] - (q[k] - a[k]) / 6.0), b]
            };
            s.tip = Tip::Flat;
            let mut s = finish(s);
            if l.even {
                (s.dry, s.soft) = (0.0, 0.0);
            }
            s
        });
    halo.extend(strokes);
    halo
}

fn whiskers(w: &World) -> Vec<Stroke> {
    let mut out = Vec::new();
    for (i, h) in w.scene.whiskers.iter().enumerate() {
        let mut d = Dice::new(w.scene.seed, 40_000 + i as u64);
        for _ in 0..h.count {
            let from = h.at + d.off3(h.long * 0.07);
            let (on, from) = onto(w, from, h.long).map_or((GROUND - 1, from), |q| (q.0 as u32, q.1));
            let long = h.long * d.from(0.6, 1.15);
            let way = (h.way + d.off3(0.38)).unit();
            let half = from + way * (long * 0.5) + v(0.0, long * 0.04, 0.0);
            let end = from + way * long - v(0.0, long * h.droop, 0.0);
            let (Some((a, fa)), Some((m, _)), Some((b, fb))) = (w.view.see(from), w.view.see(half), w.view.see(end)) else { continue };
            let ink = tone(w.air(h.ink * (w.light.sun * 0.6 + w.light.sky * 0.7), fa, (from - w.view.from()).unit()));
            let thin = h.w.map_or(long * 0.011, |w| w * d.from(0.7, 1.2));
            let mut s = Stroke::new(a, m, b, (thin / w.view.pixel(fa)).max(0.75), ink * d.off(0.10).exp(), fa);
            (s.tip, s.far, s.on, s.slack, s.alpha, s.key) = (Tip::Blade, [fa, fb], on, h.long * 0.4, 0.85, fa - h.long);
            out.push(s);
        }
    }
    out
}

/// Glass bends what is behind it, mirrors what is around it and is darkest at its edge.
fn glass(eye: &Eye, px: &mut [V3], far: &mut [f32]) {
    let w = eye.w;
    if !w.things.iter().any(|t| t.part.stuff.kind == Kind::Glass) {
        return;
    }
    let (wide, tall) = (w.view.wide, w.view.tall);
    let under = px.to_vec();
    let depth = far.to_vec();
    let o = w.view.from();
    let layer = pool::each(tall, |y| {
        let mut out = Vec::new();
        for x in 0..wide {
            let i = y * wide + x;
            let d = w.view.ray(x as f32 + 0.5, y as f32 + 0.5);
            let Some((t, k)) = w.first(eye.list(x as f32, y as f32), o, d, depth[i].min(1e7), |t| w.view.pixel(t), true) else { continue };
            let q = &w.things[k];
            let p = o + d * t;
            let lp = q.part.place.inward(p);
            let ln = q.solid.normal(lp, (q.solid.cell() * 0.1).max(w.view.pixel(t) * 0.5 / q.part.place.size));
            let n = q.part.place.dir_out(ln);
            let l = look(q, lp, ln, 0.0, &q.solid.spot(lp));
            let nv = n.dot(-d).clamp(0.0, 1.0);
            let shift = q.solid.thin * q.part.place.size / w.view.pixel(t) * 0.55 * (1.0 - nv);
            let (sx, sy) = (n.dot(w.view.right) * shift, -n.dot(w.view.up) * shift);
            let (bx, by) = ((x as f32 - sx).clamp(0.0, wide as f32 - 1.0) as usize, (y as f32 - sy).clamp(0.0, tall as f32 - 1.0) as usize);
            let edge = (1.0 - nv).powi(3);
            let through = shown(under[by * wide + bx]) * V3::default().mix(l.ink, 1.0).each(|c| c.powf(0.35 + 2.2 * edge)) * (1.0 - 0.45 * edge);
            let f = 0.05 + 0.75 * (1.0 - nv).powi(4);
            let mirror = w.around(n * (2.0 * n.dot(-d)) + d, 0.05);
            let half = (w.light.sun_at - d).unit();
            let glint = n.dot(half).max(0.0).powf(420.0) * 5.0 + 0.5 * step(0.55, 0.75, n.dot(w.light.sun_at)) * step(0.80, 0.6, n.dot(w.light.sun_at)) * 0.25;
            out.push((x, tone(through * (1.0 - f) + mirror * f + w.light.sun * glint), t));
        }
        out
    });
    for (y, row) in layer.into_iter().enumerate() {
        for (x, c, t) in row {
            px[y * wide + x] = c;
            far[y * wide + x] = t;
        }
    }
}
