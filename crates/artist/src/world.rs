//! The scene ready to be looked at: camera, light, and every part standing in its place.

use std::sync::Arc;

use crate::math::{SHOULDER, V3, fbm, linear, mix, step, v};
use crate::pool;
use crate::scene::*;
use crate::skin;
use crate::solid::{Solid, Spot, bounds};

/// Screen colour to the light that shows up as this colour in the end.
pub fn shown(c: V3) -> V3 {
    c.each(|y| {
        let y = y.min(0.98);
        let y = if y > SHOULDER { SHOULDER + (1.0 - SHOULDER) * ((y - SHOULDER) / (1.0 - SHOULDER)).atanh() } else { y };
        y / (1.13 - 0.30 * y)
    })
}

/// The eye of the painter. A flipped view sees the mirror image in water.
#[derive(Clone, Debug)]
pub struct View {
    pub eye: V3,
    pub right: V3,
    pub up: V3,
    pub fwd: V3,
    pub focal: f32,
    pub wide: usize,
    pub tall: usize,
    pub mid: [f32; 2],
    pub flip: Option<f32>,
    /// Angle of view from top to bottom, in radians.
    pub lens: f32,
}

impl View {
    fn over(&self, p: V3) -> V3 {
        match self.flip {
            Some(level) => v(p.x, 2.0 * level - p.y, p.z),
            None => p,
        }
    }
    pub fn from(&self) -> V3 {
        self.over(self.eye)
    }
    /// The direction in which the eye looks through a point of the picture.
    pub fn ray(&self, x: f32, y: f32) -> V3 {
        let d = (self.right * ((x - self.mid[0]) / self.focal) + self.up * ((self.mid[1] - y) / self.focal) + self.fwd).unit();
        if self.flip.is_some() { v(d.x, -d.y, d.z) } else { d }
    }
    /// Place in the picture and distance from the eye.
    pub fn see(&self, p: V3) -> Option<([f32; 2], f32)> {
        let q = self.over(p) - self.eye;
        let z = q.dot(self.fwd);
        if z < q.len() * 0.05 || z < 1e-6 {
            return None;
        }
        Some(([self.mid[0] + q.dot(self.right) / z * self.focal, self.mid[1] - q.dot(self.up) / z * self.focal], q.len()))
    }
    /// A direction on the skin at `p` as a direction in the picture, in pixels per unit.
    pub fn slope(&self, p: V3, d: V3) -> [f32; 2] {
        let e = 1e-3 * (p - self.from()).len();
        match (self.see(p), self.see(p + d * e)) {
            (Some((a, _)), Some((b, _))) => [(b[0] - a[0]) / e, (b[1] - a[1]) / e],
            _ => [0.0, 0.0],
        }
    }
    pub fn pixel(&self, t: f32) -> f32 {
        t / self.focal
    }
}

pub struct Thing {
    pub part: Part,
    pub solid: Arc<Solid>,
    pub lo: V3,
    pub hi: V3,
    /// Size of a pixel of the picture on this thing, in units of the part. Finer patterns only flicker.
    pub fine: f32,
}

/// Distances to the whole scene on a coarse lattice, for soft shade and hollows in snow.
pub struct Field {
    lo: V3,
    n: [usize; 3],
    h: f32,
    d: Vec<f32>,
}

impl Field {
    pub fn at(&self, p: V3) -> f32 {
        if self.d.is_empty() {
            return 1e6;
        }
        let q = (p - self.lo) / self.h;
        let c = v(q.x.clamp(0.0, self.n[0] as f32 - 1.001), q.y.clamp(0.0, self.n[1] as f32 - 1.001), q.z.clamp(0.0, self.n[2] as f32 - 1.001));
        let (x, y, z) = (c.x as usize, c.y as usize, c.z as usize);
        let f = v(c.x - x as f32, c.y - y as f32, c.z - z as f32);
        let (sx, sy) = (self.n[0], self.n[0] * self.n[1]);
        let i = z * sy + y * sx + x;
        let g = |i: usize| mix(self.d[i], self.d[i + 1], f.x);
        mix(mix(g(i), g(i + sx), f.y), mix(g(i + sy), g(i + sy + sx), f.y), f.z) + (q - c).len() * self.h
    }
}

/// Parts sorted into the squares of a flat map, so that a ray only asks the few it can meet.
struct Map {
    n: usize,
    lists: Vec<Vec<u16>>,
}

#[derive(Clone)]
pub struct Light {
    /// Towards the sun.
    pub sun_at: V3,
    pub sun: V3,
    pub sky: V3,
    pub bounce: V3,
    /// Hardness of the shadow edge.
    pub hard: f32,
    /// Sky colours from straight up to the horizon.
    pub dome: [V3; 3],
    pub fog: f32,
    pub fog_ink: V3,
    pub indoors: bool,
    pub night: bool,
    /// The bright side of the sky: level direction towards the sun, longer when the sun is low.
    pub side_at: V3,
    pub side: V3,
}

/// A tree or another painted thing that throws a shadow but is no solid shape.
#[derive(Clone, Copy, Debug)]
pub struct Shade {
    pub at: V3,
    pub high: f32,
    pub wide: f32,
    /// 0 = a cone from the ground, 1 = a ball on a stem.
    pub ball: f32,
    pub thick: f32,
}

pub struct World {
    pub scene: Scene,
    pub view: View,
    pub things: Arc<[Thing]>,
    pub light: Arc<Light>,
    pub field: Arc<Field>,
    /// Middle and radius of the subject. Sizes that nobody gave follow from it.
    pub mid: V3,
    pub size: f32,
    pub shades: Vec<Shade>,
    sun_map: Arc<Map>,
    sun_axes: (V3, V3),
    /// The numbers of all things, for rays that may go anywhere.
    every: Arc<Vec<u16>>,
}

const MAP: usize = 48;

impl World {
    pub fn new(mut scene: Scene, wide: usize, tall: usize) -> World {
        let mut things = stand(std::mem::take(&mut scene.parts));
        let (lo, hi) = reach(&things, &scene);
        let mid = (lo + hi) * 0.5;
        let size = ((hi - lo).len() * 0.5).clamp(1e-3, 1e4);
        let view = camera(&scene, &things, mid, size, wide, tall);
        things.extend(stand(crate::nature::rocks(&scene, mid, size)));
        fill(&mut things, &view);
        for t in &mut things {
            let near = ((t.lo + t.hi) * 0.5 - view.eye).len() - (t.hi - t.lo).len() * 0.35;
            t.fine = view.pixel(near.max(size * 0.05)) / t.part.place.size;
        }
        glow_lamps(&mut scene, &things, view.eye, size);
        let light = light(&scene, &view);
        let field = measure(&things, lo, hi, size);
        let a = light.sun_at.side();
        let axes = (a, light.sun_at.cross(a).unit());
        let sun_map = map(&things, mid, size, axes);
        let every = Arc::new((0..things.len().min(u16::MAX as usize) as u16).collect::<Vec<_>>());
        World { scene, view, things: things.into(), light: light.into(), field: field.into(), mid, size, shades: vec![], sun_map: sun_map.into(), sun_axes: axes, every }
    }

    /// What a polished surface at `p` mirrors in direction `d`: other things in simple light, or None for the open air.
    pub fn glance(&self, p: V3, d: V3, own: usize) -> Option<V3> {
        let far = self.size * 4.0;
        let (t, k) = self.first(&self.every, p, d, far, |t| (t * 0.01).max(self.size * 0.002), false)?;
        if k == own && t < self.things[k].solid.thin * self.things[k].part.place.size * 0.2 {
            return None;
        }
        let q = &self.things[k];
        let at = p + d * t;
        let lp = q.part.place.inward(at);
        let ln = q.solid.normal(lp, q.solid.cell() * 0.3);
        let n = q.part.place.dir_out(ln);
        if let Some(c) = crate::render::through_window(self, k, lp, q.part.place.dir_in(d)) {
            return Some(c);
        }
        let l = skin::look(q, lp, ln, 0.0, &Spot::default());
        let l = skin::Look { gloss: 0.0, ..l };
        Some(skin::shade(self, at, n, -d, &l, 0.6, 0.6))
    }

    /// How much of a lamp arrives at a point, looked up in the coarse lattice of distances.
    pub fn lamplit(&self, p: V3, n: V3, a: &Lamp) -> f32 {
        let way = a.at - p;
        let far = way.len();
        if a.own || far < self.field.h * 3.0 || self.field.at(a.at) < self.field.h * 0.6 {
            return 1.0;
        }
        let d = way / far;
        let mut t = self.field.h * 1.6;
        let from = p + n * (self.field.h * 1.1);
        let mut lit = 1.0f32;
        for _ in 0..9 {
            if t > far - self.field.h * 1.5 {
                break;
            }
            let e = self.field.at(from + d * t);
            lit = lit.min(0.5 + 3.5 * e / t.max(self.field.h));
            if lit < 0.02 {
                return 0.0;
            }
            t += e.clamp(self.field.h * 0.8, far * 0.3);
        }
        step(0.0, 1.0, lit)
    }

    /// The same view on a smaller canvas.
    pub fn resize(&mut self, wide: usize, tall: usize) {
        let k = tall as f32 / self.view.tall as f32;
        self.view = View { wide, tall, focal: self.view.focal * k, mid: [self.view.mid[0] * wide as f32 / self.view.wide as f32, self.view.mid[1] * k], ..self.view.clone() };
    }

    /// The same world seen from another place.
    pub fn seen_by(&self, view: View) -> World {
        World { view, scene: self.scene.clone(), things: self.things.clone(), light: self.light.clone(), field: self.field.clone(), shades: self.shades.clone(), sun_map: self.sun_map.clone(), every: self.every.clone(), ..*self }
    }

    /// The first thing a ray meets among `list`: distance and number.
    pub fn first(&self, list: &[u16], o: V3, d: V3, far: f32, pixel: impl Fn(f32) -> f32 + Copy, glass: bool) -> Option<(f32, usize)> {
        let mut best: Option<(f32, usize)> = None;
        for i in list {
            let k = *i as usize;
            let q = &self.things[k];
            if (q.part.stuff.kind == Kind::Glass) != glass {
                continue;
            }
            let s = q.part.place.size;
            let (lo, ld) = (q.part.place.inward(o), q.part.place.dir_in(d));
            let Some((a, b)) = q.solid.span(lo, ld) else { continue };
            let to = b.min(best.map_or(far, |b| b.0) / s);
            if a < to
                && let Some(t) = q.solid.hit(lo, ld, a, to, |t| pixel(t * s) / s)
            {
                best = Some((t * s, k));
            }
        }
        best
    }

    /// How much sun arrives here, 0 to 1, with soft edges.
    pub fn sunlit(&self, p: V3, n: V3) -> f32 {
        let l = self.light.sun_at;
        let list = self.under_sun(p);
        let mut res = 1.0f32;
        for i in list {
            let q = &self.things[*i as usize];
            let kind = q.part.stuff.kind;
            if matches!(kind, Kind::Glow | Kind::Room) || res <= 0.0 || (self.scene.room && WALLS.contains(&q.part.name.as_str())) {
                continue;
            }
            let s = q.part.place.size;
            let off = q.solid.cell() * s * 1.1;
            let o = q.part.place.inward(p + n * off);
            let d = q.part.place.dir_in(l);
            let Some((a, b)) = q.solid.span(o, d) else { continue };
            let mut t = a.max(q.solid.cell() * 0.5);
            let mut r = 1.0f32;
            for _ in 0..40 {
                if t > b || r < 0.01 {
                    break;
                }
                let e = q.solid.near(o + d * t);
                // Seen from here the thing covers e / t of the sky around the sun.
                r = r.min(0.5 + 0.5 * self.light.hard * e / (t + q.solid.thin * 0.15));
                t += e.clamp(q.solid.cell() * 0.6, q.solid.cell() * 12.0);
            }
            let r = step(0.0, 1.0, r);
            res = res.min(if kind == Kind::Glass { 0.75 + 0.25 * r } else { r });
        }
        res * self.tree_shade(p)
    }

    fn under_sun(&self, p: V3) -> &[u16] {
        let q = p - self.mid;
        let k = |a: V3| ((q.dot(a) / (self.size * 1.2) * 0.5 + 0.5) * MAP as f32).floor();
        let (x, y) = (k(self.sun_axes.0), k(self.sun_axes.1));
        if x < 0.0 || y < 0.0 || x >= MAP as f32 || y >= MAP as f32 {
            return &[];
        }
        &self.sun_map.lists[y as usize * self.sun_map.n + x as usize]
    }

    /// Dappled shade of the painted trees.
    fn tree_shade(&self, p: V3) -> f32 {
        if self.shades.is_empty() {
            return 1.0;
        }
        let l = self.light.sun_at;
        let flat = (l.x * l.x + l.z * l.z).sqrt().max(1e-4);
        let (dx, dz, rise) = (l.x / flat, l.z / flat, l.y / flat);
        let mut lit = 1.0f32;
        for s in &self.shades {
            let (x, z) = (s.at.x - p.x, s.at.z - p.z);
            let ahead = x * dx + z * dz;
            let aside = (x * dz - z * dx).abs();
            let high = p.y - s.at.y + ahead * rise;
            if ahead < 0.0 || high > s.high * 1.05 || high < 0.0 || aside > s.wide * 1.3 {
                continue;
            }
            let k = high / s.high;
            let half = if s.ball > 0.5 { s.wide * (1.0 - ((k - 0.65) / 0.36).powi(2)).max(0.0).sqrt() } else { s.wide * (1.0 - k) };
            let stem = s.wide * 0.09 * (1.0 - k * 0.5);
            // Far from the tree the shadow dissolves: the sun is no point.
            let fade = step(3.6, 0.5, ahead / s.high) * 0.85 + 0.05;
            let dapple = crate::math::fbm(v(aside, ahead * 0.35, high) * (5.0 / s.wide) + s.at, 3) - 0.5;
            let soft = 0.10 + 0.25 * ahead / (s.high * 3.0);
            let crown = step(half * (1.0 + soft), half * (1.0 - soft) - s.wide * 0.05, aside + dapple * s.wide * 0.8) * s.thick;
            let trunk = step(stem * (1.0 + soft * 3.0), stem * (1.0 - soft), aside) * 0.8;
            lit *= 1.0 - crown.max(trunk) * step(1.05, 0.9, k) * fade;
        }
        lit
    }

    /// Looks at a small sketch of the picture and opens or closes the eye a little,
    /// so that no scene comes out murky or burnt, whatever colours it was given.
    pub fn expose(&mut self, sketch: &[f32]) {
        let mut all = sketch.to_vec();
        all.sort_by(f32::total_cmp);
        let part = &all[all.len() / 12..(all.len() - all.len() / 12).max(1)];
        let mean = part.iter().map(|x| (x + 1e-3).ln()).sum::<f32>() / part.len().max(1) as f32;
        let want: f32 = match self.scene.hour {
            Hour::Night => 0.045,
            Hour::Studio => 0.13,
            _ if self.light.indoors => 0.13,
            Hour::Dusk => 0.20,
            _ if self.scene.ground.as_ref().is_some_and(|g| g.soil == Soil::Snow) => 1.05,
            _ => 0.34,
        };
        // Against the light a subject stays dark, that is what makes the light.
        let against = step(0.3, 0.95, self.view.fwd.dot(self.light.sun_at)) * if self.light.night { 0.0 } else { 0.45 };
        // In front of a dark cloth the cloth is dark, not the light: a face must not burn out.
        let most = if self.light.indoors { 1.05 } else { 1.9 };
        let k = (want * (1.0 - against) / mean.exp()).powf(0.6).clamp(0.60, most);
        let l = Arc::make_mut(&mut self.light);
        for c in [&mut l.sun, &mut l.sky, &mut l.bounce, &mut l.side] {
            *c = *c * k;
        }
        // The sky may only follow a little, it is as bright as it was asked to be.
        for c in l.dome.iter_mut().chain([&mut l.fog_ink]) {
            *c = *c * k.powf(0.35);
        }
        for a in &mut self.scene.lamps {
            a.power *= k.sqrt();
        }
    }

    /// How open the sky is here, 0 to 1. `scale` is the size of the hollows that matter.
    pub fn open(&self, p: V3, n: V3, scale: f32, own: Option<&Thing>) -> f32 {
        let mut a = 0.0;
        for (k, w) in [(0.12, 0.44), (0.32, 0.34), (0.75, 0.22)] {
            let h = scale * k;
            let q = p + n * h;
            let mut d = self.field.at(q).max(-h);
            if let Some(o) = own {
                d = d.min(o.solid.near(o.part.place.inward(q)) * o.part.place.size);
            }
            if self.scene.ground.is_some() {
                d = d.min(q.y - self.scene.level + 0.05 * scale);
            }
            a += w * (d / h).clamp(0.0, 1.0);
        }
        a
    }

    /// The colour of the sky in a direction. `s`: 0 at the horizon, 1 at the top.
    pub fn dome(&self, s: f32) -> V3 {
        let [top, middle, low] = self.light.dome;
        let s = s.clamp(0.0, 1.0);
        if s < 0.42 { low.mix(middle, step(0.0, 1.0, s / 0.42) * 0.5 + s / 0.84) } else { middle.mix(top, (s - 0.42) / 0.58) }
    }

    /// Warm light around the sun.
    pub fn halo(&self, d: V3) -> V3 {
        if self.light.indoors {
            return V3::default();
        }
        let a = d.dot(self.light.sun_at).clamp(-1.0, 1.0).acos();
        let k = 0.85 * (-a / 0.05).exp() + 0.34 * (-a / 0.20).exp() + 0.16 * (-a / 0.55).exp();
        // A low sun lights a whole half of the sky.
        let k = k + 0.13 * step(0.55, 0.15, self.light.sun_at.y) * (-(a / 0.95).powi(2)).exp();
        self.light.sun * k * if self.light.night { 0.5 } else { 0.55 }
    }

    /// What a shiny surface sees in this direction. `rough` blurs it.
    pub fn around(&self, d: V3, rough: f32) -> V3 {
        let ground = self.light.bounce * 0.9;
        let sky = if self.light.indoors {
            // A studio has a large soft window on the side of the light.
            let w = d.dot(self.light.sun_at);
            self.light.dome[2] * 0.6 + self.light.sun * 0.5 * step(0.55 - 0.3 * rough, 0.97, w)
        } else {
            self.dome(d.y.max(0.0).powf(0.7)) * 0.85 + self.halo(d) * 0.5
        };
        let edge = 0.03 + 0.5 * rough;
        // Painters put a dark band where the land meets the sky: it makes metal read as metal.
        let band = 1.0 - 0.55 * (1.0 - rough) * (-((d.y + 0.03) / 0.10).powi(2)).exp();
        ground.mix(sky, step(-edge, edge, d.y)) * band
    }

    /// Air between the eye and a thing: adds haze to its colour.
    pub fn air(&self, c: V3, t: f32, d: V3) -> V3 {
        let c = self.far_air(c, t, d);
        let Some(m) = &self.scene.mist else { return c };
        let k = self.mist(m, t, d);
        let ink = m.ink.map_or(self.haze(d), |i| i * (self.light.sky + self.light.sun * 0.25));
        c.mix(ink * 1.04 + self.light.sun * 0.02, k)
    }

    /// How much of the mist on the ground lies between the eye and a point, 0 to 1.
    /// The mist gets thinner with height; it drifts in banks and leaves the front of the picture free.
    fn mist(&self, m: &Mist, t: f32, d: V3) -> f32 {
        let near = (self.mid - self.view.eye).len();
        let (from, to) = (near * 0.80, t.min(near * 12.0));
        if to <= from {
            return 0.0;
        }
        let high = m.high.unwrap_or(self.size * 0.35).max(1e-4);
        let o = self.view.from();
        let steps = 7;
        let mut sum = 0.0;
        for i in 0..steps {
            // More looks close by, where the banks can be told apart.
            let q = |i: f32| from + (to - from) * (i / steps as f32).powi(2);
            let (a, b) = (q(i as f32), q(i as f32 + 1.0));
            let p = o + d * ((a + b) * 0.5);
            let y = (p.y - self.scene.level).max(0.0) / high;
            if y < 5.0 {
                let bank = fbm(v(p.x * 0.55, p.y * 2.0, p.z) / (high * 5.0) + v(3.0, 1.0, 8.0), 2);
                sum += (b - a) * (-y * y).exp() * step(0.25, 0.70, bank) * 1.6;
            }
        }
        1.0 - (-(sum / near) * m.thick * 2.4).exp()
    }

    fn far_air(&self, c: V3, t: f32, d: V3) -> V3 {
        if self.light.fog <= 0.0 {
            return c;
        }
        let near = (self.mid - self.view.eye).len();
        let x = ((t - near * 1.12) / near.max(self.size)).max(0.0);
        // Haze starts slowly: things just behind the subject stay crisp, far ones melt away.
        let x = x * self.light.fog * 1.15;
        // The first haze comes slowly, the far land melts away over a long distance and not at a line.
        let k = 1.0 - (-if x < 1.0 { x.powf(1.7) } else { x.powf(1.15) }).exp();
        c.mix(self.haze(d), k)
    }

    /// The colour of far air: warm towards the sun, with some blue of the sky away from it.
    pub fn haze(&self, d: V3) -> V3 {
        let q = &self.light;
        let cold = q.fog_ink.mix(q.sky * (q.fog_ink.grey() / q.sky.grey().max(1e-3)), 0.26) * 0.90;
        cold.mix(q.fog_ink * v(1.10, 1.0, 0.92), step(-0.35, 0.65, d.dot(q.sun_at))) + self.halo(d) * 0.45
    }
}

/// Everything that glows lights its surroundings, without a word about it in the text.
/// A lamp that was written down at the same place counts as this light.
fn glow_lamps(scene: &mut Scene, things: &[Thing], eye: V3, size: f32) {
    let reach = (size * 0.30).powi(2);
    let mut found: Vec<(f32, Lamp)> = Vec::new();
    for t in things.iter().filter(|t| matches!(t.part.stuff.kind, Kind::Glow | Kind::Room)) {
        let (s, place) = (&t.part.stuff, &t.part.place);
        if s.room.is_some_and(|r| r.inside == Inside::Dark) {
            continue;
        }
        for q in t.part.shapes.iter().filter(|q| !q.cut).take(12) {
            let (lo, hi) = bounds(&q.form);
            let e = (hi - lo) * place.size;
            // The largest face of the box around it is what shines.
            let area = (e.x * e.y).max(e.y * e.z).max(e.x * e.z);
            let at = place.out((lo + hi) * 0.5);
            let near = (e.len() * 0.6).max(size * 0.06);
            if area < 1e-9 || scene.lamps.iter().any(|l| (l.at - at).len() < near) {
                continue;
            }
            let power = (0.16 * area / reach * s.power).min(0.5);
            // A window lights the street in front of it, so its lamp stands a little outside.
            let at = if let Some(r) = s.room { at + place.dir_out(v(0.0, 0.0, 1.0)) * (r.high * place.size * 0.45) } else { at };
            // A bright thing itself, a sign or a headlight, comes before the tenth window.
            let first = if s.room.is_some() { 1.0 } else { 12.0 };
            found.push((first * power / (1.0 + (at - eye).len() / size), Lamp { at, ink: s.ink, power, size: if s.room.is_some() { 0.0 } else { e.len() * 0.5 }, own: true, halo: (s.power / 1.7).clamp(0.2, 2.4) }));
        }
    }
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    found.truncate(ALL_LAMPS.saturating_sub(scene.lamps.len()));
    scene.lamps.extend(found.into_iter().map(|f| f.1));
}

/// Measures every different part once; copies share the result.
fn stand(parts: Vec<Part>) -> Vec<Thing> {
    let mut first: Vec<usize> = Vec::new();
    let mut of = Vec::with_capacity(parts.len());
    for (i, p) in parts.iter().enumerate() {
        let same = first.iter().position(|j| parts[*j].shapes == p.shapes && parts[*j].stuff.lumpy == p.stuff.lumpy);
        of.push(same.unwrap_or_else(|| {
            first.push(i);
            first.len() - 1
        }));
    }
    let solids: Vec<Arc<Solid>> = first.iter().map(|i| Arc::new(Solid::frame(&parts[*i], 32))).collect();
    parts
        .into_iter()
        .zip(of)
        .map(|(part, k)| {
            let solid = solids[k].clone();
            let (lo, hi) = hull_of(&part.place, &solid);
            Thing { part, solid, lo, hi, fine: 0.0 }
        })
        .collect()
}

fn hull_of(at: &crate::math::Place, solid: &Solid) -> (V3, V3) {
    corners(solid.lo, solid.hi).into_iter().map(|c| at.out(c)).fold((v(1e9, 1e9, 1e9), v(-1e9, -1e9, -1e9)), |(lo, hi), p| (lo.min(p), hi.max(p)))
}

/// Measures the space around every part, as finely as it is seen in the picture.
fn fill(things: &mut [Thing], view: &View) {
    // Copies share one solid; the largest one in the picture counts.
    let mut every: Vec<(usize, usize, f32)> = Vec::new();
    for (i, t) in things.iter().enumerate() {
        let far = ((t.lo + t.hi) * 0.5 - view.eye).len() - (t.hi - t.lo).len() * 0.4;
        let px = (t.solid.tight.1 - t.solid.tight.0).most() * t.part.place.size / view.pixel(far.max((t.hi - t.lo).len() * 0.1).max(1e-6));
        let own = Arc::as_ptr(&t.solid) as usize;
        match every.iter_mut().find(|e| e.0 == own) {
            Some(e) => e.2 = e.2.max(px),
            None => every.push((own, i, px)),
        }
    }
    // Heaps of shapes are measured more coarsely, so that no text can keep the lattice busy for a minute.
    let shapes: usize = every.iter().map(|e| things[e.1].solid.shapes.len()).sum();
    let most = ((4.0e6 / every.len().max(1) as f32).min(1.5e8 / shapes.max(1) as f32).cbrt() as usize).clamp(18, 52);
    let made = {
        let things = &*things;
        let every = &every;
        pool::each(every.len(), move |k| {
            let (_, i, px) = every[k];
            let p = &things[i].part;
            // Small and simple parts need no fine lattice: near the skin the true shape is asked.
            let most = if p.shapes.len() <= 2 { most.min(32) } else { most };
            Arc::new(Solid::new(p, ((px * 0.30) as usize).clamp(12, most)))
        })
    };
    let at: Vec<usize> = things.iter().map(|t| every.iter().position(|e| e.0 == Arc::as_ptr(&t.solid) as usize).unwrap_or(0)).collect();
    for (t, k) in things.iter_mut().zip(at) {
        t.solid = made[k].clone();
        (t.lo, t.hi) = hull_of(&t.part.place, &t.solid);
    }
}

pub fn corners(lo: V3, hi: V3) -> [V3; 8] {
    std::array::from_fn(|i| v(if i & 1 == 0 { lo.x } else { hi.x }, if i & 2 == 0 { lo.y } else { hi.y }, if i & 4 == 0 { lo.z } else { hi.z }))
}

/// The shoulders below a face carry it, but the face is what the picture is about.
pub const BUST: &str = "bust";

/// Large parts of ready-made people and animals: they always belong to the subject.
const READY: [&str; 5] = ["coat", "skirt", "trousers", "mane", "tail"];

/// The sun of a room is the light of its window: the wall itself must not stop it.
const WALLS: [&str; 5] = ["wall", "view", "frame", "curtain", "skirting"];

/// The box around the subject. Very large flat parts (rails, a wall) do not count unless they are all there is.
fn reach(things: &[Thing], scene: &Scene) -> (V3, V3) {
    let all = |list: &mut dyn Iterator<Item = &Thing>| list.fold((v(1e9, 1e9, 1e9), v(-1e9, -1e9, -1e9)), |a, t| (a.0.min(t.lo), a.1.max(t.hi)));
    if things.is_empty() {
        let s = scene.scatter.iter().filter_map(|s| s.area).fold(6.0f32, |a, r| a.max((r[2] - r[0]).min(12.0) * 0.5));
        return (v(-s, 0.0, -s), v(s, s * 0.5, s));
    }
    if things.iter().any(|t| t.part.name == BUST) {
        let core = all(&mut things.iter().filter(|t| t.part.name != BUST));
        if core.0.x < core.1.x {
            return core;
        }
    }
    let ready = |t: &Thing| READY.contains(&t.part.name.as_str());
    let mut sizes: Vec<f32> = things.iter().map(|t| (t.hi - t.lo).len()).collect();
    sizes.sort_by(f32::total_cmp);
    let usual = sizes[(sizes.len() - 1) * 3 / 4];
    // Among a few parts the large one is the subject itself, a body with its small nose, unless it is a mere sheet.
    let few = things.len() < 5;
    let sheet = |t: &Thing| {
        let e = t.solid.tight.1 - t.solid.tight.0;
        e.x.min(e.y).min(e.z) < e.most() * 0.06
    };
    let core = all(&mut things.iter().filter(|t| (t.hi - t.lo).len() <= usual * 2.5 || (few && !sheet(t)) || ready(t)));
    if core.0.x < core.1.x { core } else { all(&mut things.iter()) }
}

fn camera(s: &Scene, things: &[Thing], mid: V3, size: f32, wide: usize, tall: usize) -> View {
    let c = &s.camera;
    let (up, turn) = (c.up.to_radians(), c.turn.to_radians());
    let back = v(turn.sin() * up.cos(), up.sin(), turn.cos() * up.cos());
    let fwd = -back;
    let right = v(turn.cos(), 0.0, -turn.sin());
    let lens = c.lens.to_radians();
    let focal = tall as f32 * 0.5 / (lens * 0.5).tan();
    let mut view = View { eye: V3::default(), right, up: right.cross(fwd).unit(), fwd, focal, wide, tall, mid: [wide as f32 * 0.5, tall as f32 * 0.5], flip: None, lens };
    let mut look = c.look.unwrap_or(mid);
    let mut away = c.away.unwrap_or(size * 3.0);
    // A named group is framed for itself, everything else only surrounds it.
    let on = c.on.as_ref().and_then(|n| s.groups.iter().find(|g| g.0 == *n)).map(|g| g.1.clone()).filter(|g| g.start < g.end);
    let framed = |i: usize, t: &Thing| t.part.name != BUST && match &on {
        Some(g) => g.contains(&i),
        None => t.lo.x >= mid.x - size * 1.01 && t.hi.x <= mid.x + size * 1.01,
    };
    let pts: Vec<V3> = things.iter().enumerate().filter(|(i, t)| framed(*i, t)).map(|t| t.1).flat_map(|t| corners(t.solid.tight.0, t.solid.tight.1).map(|c| t.part.place.out(c))).collect();
    let pts = if pts.is_empty() { corners(mid - v(size, size * 0.5, size) * 0.6, mid + v(size, size * 0.5, size) * 0.6).to_vec() } else { pts };
    // Step back until the subject fills the wanted share, and put it in the middle.
    for _ in 0..24 {
        view.eye = look + back * away;
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        for p in &pts {
            let q = view.see(*p).map_or([1e5, 1e5], |q| q.0);
            for k in 0..2 {
                lo[k] = lo[k].min(q[k]);
                hi[k] = hi[k].max(q[k]);
            }
        }
        let share = ((hi[0] - lo[0]) / wide as f32).max((hi[1] - lo[1]) / tall as f32);
        if c.away.is_none() {
            away = (away * (share / c.fill).clamp(0.5, 2.0).powf(0.8)).clamp(size * 0.05, size * 200.0);
        }
        if c.look.is_none() {
            let k = away / focal * 0.8;
            look = look + view.right * (((lo[0] + hi[0]) * 0.5 - view.mid[0]).clamp(-1e3, 1e3) * k) - view.up * (((lo[1] + hi[1]) * 0.5 - view.mid[1]).clamp(-1e3, 1e3) * k);
        }
    }
    view.eye = look + back * away;
    if s.ground.is_some() && view.eye.y < s.level + 0.015 * away {
        view.eye.y = s.level + 0.015 * away;
    }
    view.mid[0] += c.shift[0] * wide as f32;
    view.mid[1] += c.shift[1] * tall as f32;
    view
}

fn measure(things: &[Thing], lo: V3, hi: V3, size: f32) -> Field {
    if things.is_empty() {
        return Field { lo, n: [0; 3], h: 1.0, d: vec![] };
    }
    let pad = size * 0.35;
    let (lo, hi) = (lo - v(pad, pad * 0.3, pad), hi + v(pad, pad, pad));
    let h = ((hi - lo).most() / 88.0).max(((hi.x - lo.x) * (hi.y - lo.y) * (hi.z - lo.z) / 3.0e5).cbrt());
    let n = [((hi.x - lo.x) / h) as usize + 2, ((hi.y - lo.y) / h) as usize + 2, ((hi.z - lo.z) / h) as usize + 2];
    let layers = pool::each(n[2], |z| {
        let mut row = Vec::with_capacity(n[0] * n[1]);
        for y in 0..n[1] {
            for x in 0..n[0] {
                let p = lo + v(x as f32, y as f32, z as f32) * h;
                let mut d = 1e6f32;
                for t in things.iter().filter(|t| t.part.stuff.kind != Kind::Glow) {
                    let out = (t.lo - p).max(p - t.hi).max(V3::default()).len();
                    if out < d {
                        d = d.min(t.solid.near(t.part.place.inward(p)) * t.part.place.size);
                    }
                }
                row.push(d);
            }
        }
        row
    });
    Field { lo, n, h, d: layers.concat() }
}

/// Sorts the parts into the squares of a map seen from the sun.
fn map(things: &[Thing], mid: V3, size: f32, axes: (V3, V3)) -> Map {
    let mut lists = vec![Vec::new(); MAP * MAP];
    let k = |a: f32| ((a / (size * 1.2) * 0.5 + 0.5) * MAP as f32).floor();
    for (i, t) in things.iter().enumerate() {
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        for c in corners(t.lo, t.hi) {
            for (j, a) in [axes.0, axes.1].iter().enumerate() {
                let q = k((c - mid).dot(*a));
                lo[j] = lo[j].min(q);
                hi[j] = hi[j].max(q);
            }
        }
        for y in lo[1].max(0.0) as usize..=(hi[1].clamp(0.0, MAP as f32 - 1.0) as usize) {
            for x in lo[0].max(0.0) as usize..=(hi[0].clamp(0.0, MAP as f32 - 1.0) as usize) {
                lists[y * MAP + x].push(i as u16);
            }
        }
    }
    Map { n: MAP, lists }
}

fn hex(h: u32) -> V3 {
    linear(v((h >> 16 & 255) as f32, (h >> 8 & 255) as f32, (h & 255) as f32) / 255.0)
}

fn light(s: &Scene, view: &View) -> Light {
    // sun colour, sky light, sky from top to horizon, height of the sun, hardness, fog
    let (sun, sky, dome, up, hard, fog) = match s.hour {
        Hour::Dawn => (v(1.0, 0.63, 0.34) * 2.85, v(0.36, 0.46, 0.74) * 1.12, [0x7f90b8, 0xc9aeb6, 0xf8d2a8], 20.0, 6.0, 0.34),
        Hour::Day => (v(1.0, 0.93, 0.82) * 2.75, v(0.42, 0.55, 0.80) * 1.05, [0x5b8fc9, 0x93bbdf, 0xd3e3ec], 46.0, 12.0, 0.12),
        Hour::Golden => (v(1.0, 0.72, 0.44) * 3.0, v(0.42, 0.47, 0.64) * 0.98, [0x7593b9, 0xd3c0a8, 0xffd79c], 17.0, 9.0, 0.22),
        Hour::Dusk => (v(1.0, 0.46, 0.24) * 2.0, v(0.33, 0.35, 0.62) * 0.90, [0x343d69, 0x8e6488, 0xf0985f], 8.0, 7.0, 0.30),
        Hour::Night => (v(0.52, 0.66, 1.0) * 0.80, v(0.11, 0.15, 0.31) * 0.80, [0x0a1024, 0x15223f, 0x2b3c60], 38.0, 9.0, 0.22),
        Hour::Overcast => (v(1.0, 0.98, 0.95) * 0.75, v(0.62, 0.67, 0.74) * 1.45, [0x8a95a3, 0xa9b2bb, 0xc8cdd1], 55.0, 1.6, 0.35),
        Hour::Studio => (v(1.0, 0.86, 0.68) * 2.9, v(0.26, 0.29, 0.36) * 1.10, [0x2a2724, 0x3a342e, 0x4a4138], 38.0, 5.0, 0.0),
    };
    let mut dome = dome.map(|h| shown(hex(h)));
    let mut sky = sky;
    if let Some((top, low)) = s.sky {
        let (top, low) = (shown(top), shown(low));
        let was = dome[0].mix(dome[1], 0.5).grey();
        dome = [top, top.mix(low, 0.55), low];
        // The colour of the sky is also the colour of the shadows.
        let now = dome[0].mix(dome[1], 0.5);
        sky = sky.mix(now * (sky.grey() / now.grey().max(1e-3)), 0.45) * (now.grey() / was).clamp(0.6, 1.4).sqrt();
    }
    let indoors = s.hour == Hour::Studio || s.backdrop.is_some();
    // A painter's eye gets used to warm light: in a room it colours a face only a little.
    let sun = if s.backdrop.is_some() && s.hour != Hour::Night { sun.mix(v(1.0, 0.88, 0.74) * (sun.grey() / 0.901), 0.70) } else { sun };
    let sun = s.sun.ink.map_or(sun, |c| c * (sun.grey() / c.grey().max(1e-3) * 0.6 + sun.most() / c.most().max(1e-3) * 0.4)) * s.sun.power;
    let up = s.sun.up.unwrap_or(up).to_radians();
    // 0 = behind the painter's back, -90 = from the left, 180 = behind the subject.
    let side = s.sun.side.to_radians();
    let flat = v(-view.fwd.x, 0.0, -view.fwd.z).unit();
    let flat = if flat.len() < 0.5 { v(0.0, 0.0, 1.0) } else { flat };
    let sun_at = (flat * side.cos() + view.right * side.sin()) * up.cos() + v(0.0, up.sin(), 0.0);
    let sun_at = sun_at.unit();
    // Even without direct sun one side of every form is brighter: the one towards the bright part of the sky.
    let level = v(sun_at.x, 0.0, sun_at.z).unit();
    let warm = if indoors { sun } else { dome[2].mix(sun, 0.35) };
    let side = warm * (sky.grey() / warm.grey().max(1e-3) * 0.62);
    let ground = s.ground.as_ref().map_or(v(0.12, 0.11, 0.10), |g| g.ink.unwrap_or(crate::ground::usual(g.soil)));
    let bounce = ground * (sun * (sun_at.y * 0.55) + sky * 0.55);
    Light {
        sun_at,
        side_at: level * (1.0 - 0.75 * sun_at.y.clamp(0.0, 1.0)),
        side,
        sun,
        sky,
        bounce,
        hard: hard / s.sun.soft,
        dome,
        fog: if indoors && s.fog.is_none() { 0.0 } else { s.fog.map_or(fog, |f| f * 1.6) },
        fog_ink: s.fog_ink.map_or(dome[2].mix(dome[1], 0.62).mix(sky * (dome[1].grey() / sky.grey().max(1e-3)), 0.18), shown),
        indoors,
        night: s.hour == Hour::Night,
    }
}
