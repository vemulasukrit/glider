//! Soft shapes in space. Every shape knows how far away a point is from its skin;
//! a part melts its shapes together, and measures the distances once on a lattice
//! so that light and brush can ask for them millions of times.

use crate::math::{V3, fbm, mix, v};
use crate::scene::{Form, Joint, Part, Section, Shape};

const FAR: f32 = 1e9;
/// Cells along one side of a brick. Every brick has a short list of the shapes that matter there.
const BRICK: usize = 4;
/// More shapes than this never matter in one brick. It keeps a heap of shapes in one place affordable.
const CROWD: usize = 96;

pub struct Solid {
    pub shapes: Vec<Shape>,
    /// For every shape: where each of its links begins, 0 to 1 along the whole.
    runs: Vec<Vec<f32>>,
    lumpy: (f32, f32),
    /// One of the shapes is a hull.
    loft: bool,
    pub lo: V3,
    pub hi: V3,
    /// The shapes themselves, without the margin of the lattice.
    pub tight: (V3, V3),
    n: [usize; 3],
    h: f32,
    nodes: Vec<f32>,
    bricks: Vec<Vec<(u16, u16)>>,
    /// Half of the thinnest side, a measure for how fine the thing is.
    pub thin: f32,
    /// Radius of the thinnest shape in it.
    pub thinnest: f32,
}

/// What lies under a point of the skin: how far along its shape, and which way the shape runs.
#[derive(Clone, Copy, Debug, Default)]
pub struct Spot {
    pub along: f32,
    pub way: V3,
}

fn links(f: &Form) -> usize {
    match f {
        Form::Chain(l) | Form::Leaf { line: l, .. } => l.len() - 1,
        Form::Hull { line, .. } => line.len() - 1,
        _ => 1,
    }
}

/// Distance to a cone with round ends (after Inigo Quilez).
fn round_cone(p: V3, a: Joint, b: Joint) -> f32 {
    let ba = b.at - a.at;
    let (l2, rr) = (ba.dot(ba), a.r - b.r);
    let a2 = l2 - rr * rr;
    if a2 <= 1e-9 {
        // One ball swallows the other.
        return ((p - a.at).len() - a.r).min((p - b.at).len() - b.r);
    }
    let il2 = 1.0 / l2;
    let pa = p - a.at;
    let y = pa.dot(ba);
    let z = y - l2;
    let q = pa * l2 - ba * y;
    let x2 = q.dot(q);
    let (y2, z2) = (y * y * l2, z * z * l2);
    let k = rr.signum() * rr * rr * x2;
    if z.signum() * a2 * z2 > k {
        return (x2 + z2).sqrt() * il2 - b.r;
    }
    if y.signum() * a2 * y2 < k {
        return (x2 + y2).sqrt() * il2 - a.r;
    }
    ((x2 * a2 * il2).sqrt() + y * rr) * il2 - a.r
}

fn flat2(x: f32, y: f32) -> f32 {
    let (ox, oy) = (x.max(0.0), y.max(0.0));
    (ox * ox + oy * oy).sqrt() + x.max(y).min(0.0)
}

/// A sheet along a curve. `i` is one of its pieces. The pieces meet on the planes that halve
/// their corners, so a sheet that widens and bends stays one smooth sheet without steps.
fn leaf(p: V3, line: &[Joint], i: usize, face: V3, cup: f32, thick: f32, folds: f32) -> f32 {
    let n = line.len();
    let (a, b) = (line[i], line[i + 1]);
    let way = |i: usize| (line[(i + 1).min(n - 1)].at - line[i.saturating_sub(1)].at).unit();
    let (ta, tb) = (way(i), way(i + 1));
    let (da, db) = ((p - a.at).dot(ta), (b.at - p).dot(tb));
    let k = (da / (da + db + if da + db >= 0.0 { 1e-9 } else { -1e-9 })).clamp(0.0, 1.0);
    let k = if da <= 0.0 { 0.0 } else if db <= 0.0 { 1.0 } else { k };
    let t = ta.mix(tb, k).unit();
    let w = mix(a.r, b.r, k);
    let q = p - a.at.mix(b.at, k);
    let over = if da <= 0.0 || db <= 0.0 { q.dot(t).abs() } else { 0.0 };
    // The sheet turns with the curve but keeps looking the same way.
    let face = face.along(t);
    let face = if face.len() < 1e-3 { t.side() } else { face.unit() };
    let side = t.cross(face);
    let u = q.dot(side);
    let u1 = u.clamp(-w, w);
    let mut f = q.dot(face) - cup * u1 * u1 / (w + 1e-6);
    let mut slope = 0.8;
    if folds > 0.0 {
        let along = (i as f32 + k) / (n - 1) as f32;
        let deep = w * (0.10 + 0.55 * along) / folds;
        f -= deep * (u1 / (w + 1e-6) * folds * std::f32::consts::PI + 0.7 + along * 0.9).sin();
        slope = 0.5;
    }
    let d = flat2(u.abs() - w, f.abs() - thick * 0.5);
    // Only a piece at the very end of the sheet ends round; between pieces the next one goes on.
    let d = if over > 1e-5 { (d.max(0.0).powi(2) + over * over).sqrt() } else { d };
    d * slope - thick * 0.15
}

/// A slice of a hull at `z` along it: middle, half width, half height.
fn slice(a: &Section, b: &Section, k: f32) -> Section {
    Section { at: a.at.mix(b.at, k), wide: mix(a.wide, b.wide, k), high: mix(a.high, b.high, k) }
}

/// Distance to one stretch of a hull. `square`: 0 round sections, 1 nearly boxes.
/// `ends`: the stretch is the first, the last one.
fn hull(q: V3, a: &Section, b: &Section, square: f32, ends: (bool, bool)) -> f32 {
    let l = (b.at.z - a.at.z).max(1e-6);
    let k = ((q.z - a.at.z) / l).clamp(0.0, 1.0);
    let s = slice(a, b, k);
    let (x, y) = (q.x - s.at.x, q.y - s.at.y);
    let (w, h) = (s.wide.max(1e-4), s.high.max(1e-4));
    // A rounded box whose corners grow into a full ellipse.
    let n = 2.0 + 5.0 * square * square;
    let r = ((x.abs() / w).powf(n) + (y.abs() / h).powf(n)).powf(1.0 / n);
    let d = if r < 1e-3 { -w.min(h) } else { (r - 1.0) * x.hypot(y) / r };
    // Where the outline slants, the skin is nearer than the slice says.
    let slant = ((b.wide - a.wide).abs().max((b.high - a.high).abs() + (b.at.y - a.at.y).abs())) / l;
    let d = d / (1.0 + slant * slant).sqrt() * 0.9;
    let over = (a.at.z - q.z).max(q.z - b.at.z);
    if over > 0.0 {
        return d.max(0.0).hypot(over);
    }
    let front = if ends.0 { a.at.z - q.z } else { -FAR };
    let back = if ends.1 { q.z - b.at.z } else { -FAR };
    d.max(front).max(back)
}

fn lathe(q: V3, line: &[[f32; 2]]) -> f32 {
    let (r, y) = ((q.x * q.x + q.z * q.z).sqrt(), q.y);
    let n = line.len();
    // The outline closed over the axis.
    let point = |i: usize| match i {
        0 => [0.0, line[0][0]],
        i if i <= n => [line[i - 1][1], line[i - 1][0]],
        _ => [0.0, line[n - 1][0]],
    };
    let mut d = FAR;
    let mut inside = false;
    let mut a = point(n + 1);
    for i in 0..n + 2 {
        let b = point(i);
        let (ex, ey, wx, wy) = (b[0] - a[0], b[1] - a[1], r - a[0], y - a[1]);
        let on_axis = a[0] == 0.0 && b[0] == 0.0;
        if !on_axis {
            let t = ((wx * ex + wy * ey) / (ex * ex + ey * ey + 1e-12)).clamp(0.0, 1.0);
            let (dx, dy) = (wx - ex * t, wy - ey * t);
            d = d.min(dx * dx + dy * dy);
        }
        if (a[1] > y) != (b[1] > y) && r < (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]) + a[0] {
            inside = !inside;
        }
        a = b;
    }
    if inside { -d.sqrt() } else { d.sqrt() }
}

fn link(f: &Form, i: usize, p: V3) -> f32 {
    match f {
        Form::Egg { at, r, turn } => {
            let q = turn.back(p - *at);
            if r.x == r.y && r.y == r.z {
                return q.len() - r.x;
            }
            let a = v(q.x / r.x, q.y / r.y, q.z / r.z);
            let b = v(a.x / r.x, a.y / r.y, a.z / r.z);
            let k = a.len();
            if k < 1e-4 { -r.x.min(r.y).min(r.z) } else { k * (k - 1.0) / b.len() }
        }
        Form::Chain(l) => round_cone(p, l[i], l[i + 1]),
        Form::Rod { a, b, ra, rb, round } => {
            let ba = *b - *a;
            let l = ba.len().max(1e-6);
            let t = ba / l;
            let y = (p - *a).dot(t);
            let x = (p - *a - t * y).len();
            let r = mix(*ra, *rb, (y / l).clamp(0.0, 1.0));
            // A sloping side is nearer than its height says.
            let slope = l / (l * l + (ra - rb) * (ra - rb)).sqrt();
            flat2((x - r) * slope + round, (y - l * 0.5).abs() - l * 0.5 + round) - round
        }
        Form::Box { at, half, turn, round } => {
            let q = turn.back(p - *at).abs() - *half + v(*round, *round, *round);
            q.max(V3::default()).len() + q.most().min(0.0) - round
        }
        Form::Roof { at, half, turn, thick } => {
            let q = turn.back(p - *at);
            let (nx, ny) = (half.y, half.x);
            let slope = (q.x.abs() * nx + (q.y - half.y) * ny) / nx.hypot(ny).max(1e-6);
            let shell = if *thick > 0.0 { slope.max(-slope - thick) } else { slope };
            shell.max(-q.y).max(q.z.abs() - half.z)
        }
        Form::Lathe { at, turn, line } => lathe(turn.back(p - *at), line),
        Form::Leaf { line, face, cup, thick, folds } => leaf(p, line, i, *face, *cup, *thick, *folds),
        Form::Hull { turn, line, square } => hull(turn.back(p), &line[i], &line[i + 1], *square, (i == 0, i + 2 == line.len())),
        Form::Hoop { at, turn, big, r } => {
            let q = turn.back(p - *at);
            let x = (q.x * q.x + q.z * q.z).sqrt() - big;
            (x * x + q.y * q.y).sqrt() - r
        }
        Form::Lid { at, turn, r, up, down } => {
            let q = turn.back(p - *at);
            let almond = 1.0 - (q.x / r).powi(2);
            let open = (q.y - up * almond).max(-down * almond - q.y).max(-q.z);
            (q.len() - r).max(-open * 0.75)
        }
    }
}

/// The box around the shape, as its two corners.
pub fn bounds(f: &Form) -> (V3, V3) {
    let ball = |c: V3, r: f32| (c - v(r, r, r), c + v(r, r, r));
    match f {
        Form::Egg { at, r, turn } => {
            let e = v((turn.0 * *r).len(), (turn.1 * *r).len(), (turn.2 * *r).len());
            (*at - e, *at + e)
        }
        Form::Chain(l) | Form::Leaf { line: l, .. } => l.iter().map(|j| ball(j.at, j.r * if matches!(f, Form::Leaf { .. }) { 1.6 } else { 1.0 })).fold((v(FAR, FAR, FAR), v(-FAR, -FAR, -FAR)), |a, b| (a.0.min(b.0), a.1.max(b.1))),
        Form::Hull { turn, line, .. } => line.iter().map(|s| ball(turn.on(s.at), s.wide.hypot(s.high))).fold((v(FAR, FAR, FAR), v(-FAR, -FAR, -FAR)), |a, b| (a.0.min(b.0), a.1.max(b.1))),
        Form::Rod { a, b, ra, rb, .. } => {
            let (p, q) = (ball(*a, *ra), ball(*b, *rb));
            (p.0.min(q.0), p.1.max(q.1))
        }
        Form::Box { at, half, turn, .. } => {
            let e = v((turn.0.abs() * *half).dot(v(1.0, 1.0, 1.0)), (turn.1.abs() * *half).dot(v(1.0, 1.0, 1.0)), (turn.2.abs() * *half).dot(v(1.0, 1.0, 1.0)));
            (*at - e, *at + e)
        }
        Form::Roof { at, half, turn, .. } => {
            let corner = |i: u32| *at + turn.on(v(if i & 1 == 0 { -half.x } else { half.x }, if i & 2 == 0 { 0.0 } else { half.y }, if i & 4 == 0 { -half.z } else { half.z }));
            (0..8).map(corner).fold((v(FAR, FAR, FAR), v(-FAR, -FAR, -FAR)), |a, c| (a.0.min(c), a.1.max(c)))
        }
        Form::Lathe { at, turn, line } => {
            let r = line.iter().map(|p| p[1]).fold(0.0, f32::max);
            let up = turn.on(v(0.0, 1.0, 0.0));
            line.iter().map(|p| ball(*at + up * p[0], r)).fold((v(FAR, FAR, FAR), v(-FAR, -FAR, -FAR)), |a, b| (a.0.min(b.0), a.1.max(b.1)))
        }
        Form::Hoop { at, big, r, .. } => ball(*at, big + r),
        Form::Lid { at, r, .. } => ball(*at, *r),
    }
}

/// The nearest point on the skin of some shapes that are not measured yet, if it is not further than `reach`.
pub fn onto(shapes: &[Shape], p: V3, reach: f32) -> Option<V3> {
    let far = |p: V3| {
        shapes.iter().fold(FAR, |d, s| {
            let e = (0..links(&s.form)).map(|i| link(&s.form, i, p)).fold(FAR, f32::min);
            if s.cut { -melt(-d, e, s.blend) } else { melt(d, e, s.blend) }
        })
    };
    let e = reach * 0.02;
    let mut q = p;
    for _ in 0..6 {
        let d = far(q);
        let slope = v(far(q + v(e, 0.0, 0.0)) - far(q - v(e, 0.0, 0.0)), far(q + v(0.0, e, 0.0)) - far(q - v(0.0, e, 0.0)), far(q + v(0.0, 0.0, e)) - far(q - v(0.0, 0.0, e)));
        q = q - slope.unit() * (d * 0.9);
        if (q - p).len() > reach {
            return None;
        }
        if d.abs() < e * 0.5 {
            break;
        }
    }
    Some(q)
}

fn melt(a: f32, b: f32, k: f32) -> f32 {
    let h = (k - (a - b).abs()).max(0.0);
    a.min(b) - if h > 0.0 && k > 0.0 { h * h / (4.0 * k) } else { 0.0 }
}

impl Solid {
    /// `cells`: how many cells the longest side gets.
    pub fn new(part: &Part, cells: usize) -> Solid {
        let mut s = Solid::frame(part, cells);
        s.list_bricks();
        s.measure();
        s
    }

    /// Only the box and the sizes, before anything is measured.
    pub fn frame(part: &Part, cells: usize) -> Solid {
        let shapes = part.shapes.clone();
        let mut lo = v(FAR, FAR, FAR);
        let mut hi = -lo;
        let mut blend = 0.0f32;
        for s in shapes.iter().filter(|s| !s.cut) {
            let (a, b) = bounds(&s.form);
            lo = lo.min(a);
            hi = hi.max(b);
            blend = blend.max(s.blend);
        }
        let size = hi - lo;
        let longest = size.most().max(1e-4);
        let lumpy = (part.stuff.lumpy.0.abs().min(longest * 0.3), if part.stuff.lumpy.1 > 0.0 { part.stuff.lumpy.1.max(longest * 0.01) } else { longest * 0.2 });
        let h = longest / cells as f32;
        let pad = blend.min(longest) * 0.25 + lumpy.0 + h * 1.5;
        let tight = (lo, hi);
        let (lo, hi) = (lo - v(pad, pad, pad), hi + v(pad, pad, pad));
        let count = |a: f32| ((a / h / BRICK as f32).ceil() as usize).clamp(1, 24) * BRICK;
        let n = [count(hi.x - lo.x), count(hi.y - lo.y), count(hi.z - lo.z)];
        let runs = shapes.iter().map(|s| run(&s.form)).collect();
        let loft = shapes.iter().any(|s| !s.cut && matches!(s.form, Form::Hull { .. }));
        let mut s = Solid { shapes, runs, lumpy, loft, tight, lo, hi: lo + v(n[0] as f32, n[1] as f32, n[2] as f32) * h, n, h, nodes: vec![], bricks: vec![], thin: 0.5 * size.x.min(size.y).min(size.z).max(longest * 0.02), thinnest: 0.0 };
        s.thinnest = s.shapes.iter().filter(|s| !s.cut).map(|s| slim(&s.form)).fold(longest, f32::min);
        s
    }

    fn list_bricks(&mut self) {
        let [bx, by, bz] = self.n.map(|n| n / BRICK);
        let side = self.h * BRICK as f32;
        let reach = side * 0.87;
        let all: Vec<(u16, u16)> = self.shapes.iter().enumerate().flat_map(|(i, s)| (0..links(&s.form)).map(move |j| (i as u16, j as u16))).collect();
        self.bricks = Vec::with_capacity(bx * by * bz);
        let mut far = vec![0.0f32; all.len()];
        for z in 0..bz {
            for y in 0..by {
                for x in 0..bx {
                    let c = self.lo + v(x as f32 + 0.5, y as f32 + 0.5, z as f32 + 0.5) * side;
                    let mut near = FAR;
                    for (f, (i, j)) in far.iter_mut().zip(&all) {
                        let s = &self.shapes[*i as usize];
                        *f = link(&s.form, *j as usize, c);
                        if !s.cut {
                            near = near.min(*f);
                        }
                    }
                    let deep = (-near).max(0.0);
                    let list = all.iter().zip(&far).filter(|((i, _), f)| {
                        let s = &self.shapes[*i as usize];
                        // Shapes further away than this cannot change the skin inside the brick.
                        if s.cut { **f < 2.0 * reach + s.blend + deep } else { **f <= near + 2.2 * reach + s.blend * 1.2 }
                    });
                    let mut list: Vec<(f32, (u16, u16))> = list.map(|(l, f)| (*f, *l)).collect();
                    if list.len() > CROWD {
                        list.sort_by(|a, b| a.0.total_cmp(&b.0));
                        list.truncate(CROWD);
                        list.sort_by_key(|a| a.1);
                    }
                    self.bricks.push(list.into_iter().map(|l| l.1).collect());
                }
            }
        }
    }

    fn measure(&mut self) {
        let [nx, ny, nz] = self.n;
        let mut nodes = Vec::with_capacity((nx + 1) * (ny + 1) * (nz + 1));
        for z in 0..=nz {
            for y in 0..=ny {
                for x in 0..=nx {
                    nodes.push(self.exact(self.lo + v(x as f32, y as f32, z as f32) * self.h));
                }
            }
        }
        self.nodes = nodes;
    }

    pub fn cell(&self) -> f32 {
        self.h
    }

    /// The true distance, near the skin.
    pub fn exact(&self, p: V3) -> f32 {
        let q = (p - self.lo) / (self.h * BRICK as f32);
        let at = |x: f32, n: usize| (x.max(0.0) as usize).min(n / BRICK - 1);
        let (x, y, z) = (at(q.x, self.n[0]), at(q.y, self.n[1]), at(q.z, self.n[2]));
        let list = &self.bricks[(z * (self.n[1] / BRICK) + y) * (self.n[0] / BRICK) + x];
        let mut d = FAR;
        let mut i = 0;
        while i < list.len() {
            let n = list[i].0;
            let s = &self.shapes[n as usize];
            let mut e = FAR;
            while i < list.len() && list[i].0 == n {
                e = e.min(link(&s.form, list[i].1 as usize, p));
                i += 1;
            }
            d = if s.cut { -melt(-d, e, s.blend) } else { melt(d, e, s.blend) };
        }
        if self.lumpy.0 > 0.0 && d < self.lumpy.0 * 4.0 {
            d -= (fbm(p / self.lumpy.1, 3) - 0.5) * 2.0 * self.lumpy.0;
        }
        d
    }

    /// The distance looked up on the lattice: quick, a little rounded off.
    pub fn near(&self, p: V3) -> f32 {
        let q = (p - self.lo) / self.h;
        let c = v(q.x.clamp(0.0, self.n[0] as f32 - 0.001), q.y.clamp(0.0, self.n[1] as f32 - 0.001), q.z.clamp(0.0, self.n[2] as f32 - 0.001));
        let (x, y, z) = (c.x as usize, c.y as usize, c.z as usize);
        let (fx, fy, fz) = (c.x - x as f32, c.y - y as f32, c.z - z as f32);
        let (sx, sy) = (self.n[0] + 1, (self.n[0] + 1) * (self.n[1] + 1));
        let i = z * sy + y * sx + x;
        let g = |i: usize| mix(self.nodes[i], self.nodes[i + 1], fx);
        let a = mix(g(i), g(i + sx), fy);
        let b = mix(g(i + sy), g(i + sy + sx), fy);
        let over = q - c;
        let d = mix(a, b, fz);
        if over.dot(over) > 0.0 { d.max(0.0) + over.len() * self.h } else { d }
    }

    pub fn normal(&self, p: V3, e: f32) -> V3 {
        // A hull is built of many short stretches; a wider look keeps their joints out of the reflections.
        let e = if self.loft { e.max(self.h * 0.9) } else { e };
        let (a, b, c, d) = (v(1.0, -1.0, -1.0), v(-1.0, -1.0, 1.0), v(-1.0, 1.0, -1.0), v(1.0, 1.0, 1.0));
        (a * self.exact(p + a * e) + b * self.exact(p + b * e) + c * self.exact(p + c * e) + d * self.exact(p + d * e)).unit()
    }

    /// Walks along a ray until it meets the skin. `thin` is the size of a pixel there.
    pub fn hit(&self, o: V3, d: V3, from: f32, to: f32, pixel: impl Fn(f32) -> f32) -> Option<f32> {
        let mut t = from;
        for _ in 0..110 {
            if t > to {
                return None;
            }
            let p = o + d * t;
            let far = self.near(p);
            if far > self.h * 1.4 {
                t += (far - self.h * 0.7) * 0.95;
                continue;
            }
            let e = self.exact(p);
            let eps = pixel(t) * 0.25;
            if e < eps {
                return Some(t);
            }
            t += (e * 0.88).max(eps * 0.5);
        }
        None
    }

    /// Where the ray is inside the box of the part.
    pub fn span(&self, o: V3, d: V3) -> Option<(f32, f32)> {
        let (mut a, mut b) = (0.0f32, FAR);
        for (o, d, lo, hi) in [(o.x, d.x, self.lo.x, self.hi.x), (o.y, d.y, self.lo.y, self.hi.y), (o.z, d.z, self.lo.z, self.hi.z)] {
            let k = 1.0 / if d.abs() < 1e-9 { 1e-9 } else { d };
            let (p, q) = ((lo - o) * k, (hi - o) * k);
            a = a.max(p.min(q));
            b = b.min(p.max(q));
        }
        (a < b).then_some((a, b))
    }

    pub fn spot(&self, p: V3) -> Spot {
        let q = (p - self.lo) / (self.h * BRICK as f32);
        let at = |x: f32, n: usize| (x.max(0.0) as usize).min(n / BRICK - 1);
        let (x, y, z) = (at(q.x, self.n[0]), at(q.y, self.n[1]), at(q.z, self.n[2]));
        let mut best = (FAR, 0usize, 0usize);
        for (i, j) in &self.bricks[(z * (self.n[1] / BRICK) + y) * (self.n[0] / BRICK) + x] {
            let s = &self.shapes[*i as usize];
            if s.cut {
                continue;
            }
            let d = link(&s.form, *j as usize, p);
            if d < best.0 {
                best = (d, *i as usize, *j as usize);
            }
        }
        let (_, i, j) = best;
        let Some(s) = self.shapes.get(i) else { return Spot::default() };
        let run = &self.runs[i];
        let on = |a: V3, b: V3| {
            let ba = b - a;
            (((p - a).dot(ba) / (ba.dot(ba) + 1e-12)).clamp(0.0, 1.0), ba.unit())
        };
        match &s.form {
            Form::Chain(l) | Form::Leaf { line: l, .. } => {
                let (t, way) = on(l[j].at, l[j + 1].at);
                Spot { along: mix(run[j], run[j + 1], t), way }
            }
            Form::Rod { a, b, .. } => {
                let (along, way) = on(*a, *b);
                Spot { along, way }
            }
            Form::Egg { r, turn, at } => longest(*r, turn, p - *at),
            Form::Box { half, turn, at, .. } | Form::Roof { half, turn, at, .. } => longest(*half, turn, p - *at),
            Form::Hull { turn, line, .. } => {
                let (a, b) = (line[0].at.z, line[line.len() - 1].at.z);
                Spot { along: ((turn.back(p).z - a) / (b - a + 1e-9)).clamp(0.0, 1.0), way: turn.on(v(0.0, 0.0, 1.0)) }
            }
            Form::Lathe { at, turn, line } => {
                let up = turn.on(v(0.0, 1.0, 0.0));
                let (a, b) = (line[0][0], line[line.len() - 1][0]);
                Spot { along: (((p - *at).dot(up) - a) / (b - a + 1e-9)).clamp(0.0, 1.0), way: up }
            }
            Form::Hoop { at, turn, .. } => {
                let q = turn.back(p - *at);
                Spot { along: q.z.atan2(q.x) / std::f32::consts::TAU + 0.5, way: turn.on(v(-q.z, 0.0, q.x)).unit() }
            }
            Form::Lid { .. } => Spot::default(),
        }
    }
}

/// Half the thickness of a shape where it is thinnest.
fn slim(f: &Form) -> f32 {
    match f {
        Form::Chain(l) => l.iter().map(|j| j.r).fold(FAR, f32::min).max(l.iter().map(|j| j.r).fold(0.0, f32::max) * 0.4),
        Form::Leaf { thick, .. } => *thick,
        Form::Rod { ra, rb, .. } => ra.max(*rb),
        Form::Hoop { r, .. } => *r,
        Form::Egg { r, .. } => r.x.min(r.y).min(r.z),
        Form::Box { half, .. } | Form::Roof { half, .. } => half.x.min(half.y).min(half.z),
        Form::Lathe { line, .. } => line.iter().map(|p| p[1]).fold(0.0, f32::max),
        Form::Hull { line, .. } => line.iter().map(|s| s.wide.min(s.high)).fold(0.0, f32::max),
        Form::Lid { r, .. } => *r,
    }
}

fn longest(r: V3, turn: &crate::math::Turn, q: V3) -> Spot {
    let e = if r.x >= r.y && r.x >= r.z { v(1.0, 0.0, 0.0) } else if r.y >= r.z { v(0.0, 1.0, 0.0) } else { v(0.0, 0.0, 1.0) };
    let way = turn.on(e);
    let long = r.most();
    let round = r.x.min(r.y).min(r.z) > long * 0.8;
    Spot { along: (q.dot(way) / long * 0.5 + 0.5).clamp(0.0, 1.0), way: if round { V3::default() } else { way } }
}

fn run(f: &Form) -> Vec<f32> {
    match f {
        Form::Chain(l) | Form::Leaf { line: l, .. } => {
            let mut s = vec![0.0f32];
            for w in l.windows(2) {
                s.push(s[s.len() - 1] + (w[1].at - w[0].at).len());
            }
            let all = s[s.len() - 1].max(1e-9);
            s.iter().map(|x| x / all).collect()
        }
        _ => vec![0.0, 1.0],
    }
}
