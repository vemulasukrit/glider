//! A painter that needs only words. A model describes a scene in a few short lines;
//! this crate builds it from soft shapes, lights it, and paints every hair, needle
//! and stroke in the colour it has in that light. No pictures go in, no network, no window.

mod animals;
mod bodies;
mod brush;
mod finish;
mod ground;
mod hair;
mod letters;
mod made;
mod math;
mod nature;
mod people;
mod pool;
mod props;
mod read;
mod render;
mod room;
mod scene;
mod skin;
mod sky;
mod solid;
mod words;
mod world;

/// The text that a ready-made row stands for, such as `person man walk`. For tuning only.
#[doc(hidden)]
pub fn spell(row: &str) -> String {
    let (rows, _) = words::rows(row);
    rows.iter().map(|r| if r.name == "animal" { animals::build(r).0 } else { people::build(r).0 }).collect()
}

pub const HOW: &str = include_str!("how.txt");

/// The longest side that is painted. More detail than this no brush shows.
const LONGEST: f32 = 2400.0;
const MOST_PIXELS: f32 = 3.4e6;

/// A finished picture.
pub struct Painting {
    pub wide: u32,
    pub tall: u32,
    /// Red, green, blue and full alpha, row by row.
    pub rgba: Vec<u8>,
    /// One byte per pixel: 0 is the farthest (sky), 255 the nearest. A hand that paints
    /// the pixels in this order works from the background to the details in front.
    pub near: Vec<u8>,
    /// What was skipped or left out, in a few short lines. Empty when everything was understood.
    pub warnings: Vec<String>,
}

/// Paints like [`paint`], but shows the picture early: `show` gets a rough version after a
/// moment, a finer one when the last takes long, all in the size of the finished picture.
/// When `show` answers false the work is given up and the last version comes back.
pub fn paint_steps(text: &str, wide: u32, tall: u32, mut show: impl FnMut(&Painting) -> bool) -> Result<Painting, String> {
    let mut took = 0.0f32;
    for k in [4, 2] {
        if wide / k < 120 || tall / k < 80 || (k == 2 && took < 0.35) {
            continue;
        }
        let begin = std::time::Instant::now();
        let small = paint(text, wide / k, tall / k)?;
        took = begin.elapsed().as_secs_f32();
        let rough = small.stretched(k);
        if !show(&rough) {
            return Ok(rough);
        }
    }
    paint(text, wide, tall)
}

impl Painting {
    /// The same picture `k` times as large, softly.
    fn stretched(&self, k: u32) -> Painting {
        let (w, h) = (self.wide as usize, self.tall as usize);
        let (wide, tall) = (w * k as usize, h * k as usize);
        let mut rgba = Vec::with_capacity(wide * tall * 4);
        let mut near = Vec::with_capacity(wide * tall);
        for y in 0..tall {
            let q = ((y as f32 + 0.5) / k as f32 - 0.5).clamp(0.0, h as f32 - 1.0);
            let (y0, fy) = (q as usize, q.fract());
            let y1 = (y0 + 1).min(h - 1);
            for x in 0..wide {
                let q = ((x as f32 + 0.5) / k as f32 - 0.5).clamp(0.0, w as f32 - 1.0);
                let (x0, fx) = (q as usize, q.fract());
                let x1 = (x0 + 1).min(w - 1);
                let of = |list: &[u8], n: usize, c: usize| {
                    let g = |x: usize, y: usize| f32::from(list[(y * w + x) * n + c]);
                    (math::mix(math::mix(g(x0, y0), g(x1, y0), fx), math::mix(g(x0, y1), g(x1, y1), fx), fy) + 0.5) as u8
                };
                rgba.extend([of(&self.rgba, 4, 0), of(&self.rgba, 4, 1), of(&self.rgba, 4, 2), 255]);
                near.push(of(&self.near, 1, 0));
            }
        }
        Painting { wide: wide as u32, tall: tall as u32, rgba, near, warnings: self.warnings.clone() }
    }
}

/// Paints a scene text into a picture that fits into `wide` x `tall`.
pub fn paint(text: &str, wide: u32, tall: u32) -> Result<Painting, String> {
    let (scene, mut warnings) = read::read(text)?;
    if wide == 0 || tall == 0 {
        return Err("the picture has no size".into());
    }
    let (w, h) = fit(scene.format.unwrap_or(wide as f32 / tall as f32), wide as f32, tall as f32);
    let mut watch = pool::Watch::new();
    let mut world = world::World::new(scene, w, h);
    let small = render::burden(&world);
    let (w, h) = ((w as f32 / small) as usize, (h as f32 / small) as usize);
    if small > 1.0 {
        warnings.push("so many things lie on top of each other that the picture was painted smaller".into());
        world.resize(w.max(16), h.max(16));
    }
    let (w, h) = (world.view.wide, world.view.tall);
    let behind = flat(&world.scene, false, w, h);
    let front = flat(&world.scene, true, w, h);
    let marks = world.scene.marks.clone();
    watch.lap("measure");
    let trees = nature::plant(&world);
    world.shades = nature::shades(&trees);
    let sketch = render::sketch(&world);
    world.expose(&sketch);
    watch.lap("plant and sketch");
    let shiny = world.scene.ground.as_ref().is_some_and(|g| g.wet > 0.0 || matches!(g.soil, scene::Soil::Water | scene::Soil::Floor | scene::Soil::Table)) || !world.scene.ponds.is_empty();
    let mirror = shiny.then(|| render::mirror(&world, &trees));
    let mut image = render::paint(&world, &trees, mirror, behind.as_deref(), false);
    finish::seam(&world, &mut image.px, &image.far, &image.on);
    strike(&marks, &mut image.px, w);
    watch.lap("paint");
    finish::settle(&world, &mut image.px, &image.far, &image.on);
    watch.lap("settle");
    warnings.extend(unseen(&world, &image.on));
    if let Some(f) = front {
        for (p, f) in image.px.iter_mut().zip(&f) {
            *p = *p * (1.0 - f[3]) + math::v(f[0], f[1], f[2]);
        }
    }
    let rgba = image.px.iter().flat_map(|c| [c.x, c.y, c.z, 1.0].map(|x| (x.clamp(0.0, 1.0) * 255.0 + 0.5) as u8)).collect();
    let first = image.far.iter().copied().fold(f32::MAX, f32::min).max(1e-3);
    let near = image.far.iter().map(|f| if *f > 1e6 { 0 } else { (255.0 * (first / f.max(first)).sqrt()) as u8 }).collect();
    Ok(Painting { wide: w as u32, tall: h as u32, rgba, near, warnings })
}

/// Parts that nobody will find in the picture, with the reason: a model that never hears
/// about them would think they were painted.
fn unseen(w: &world::World, on: &[u32]) -> Option<String> {
    let mut count = vec![0usize; w.things.len()];
    for k in on {
        if let Some(c) = count.get_mut(*k as usize) {
            *c += 1;
        }
    }
    let mut names: Vec<(&str, usize, &str)> = Vec::new();
    // Of a ready-made thing only the whole matters, not whether its far ear can be seen.
    let within = |i: usize| w.scene.made.iter().find(|g| g.1.contains(&i)).map(|g| g.0.as_str());
    for ((t, n), own) in w.things.iter().zip(&count).enumerate().map(|(i, t)| (t, within(i))).filter(|(t, own)| (own.is_some() || !t.0.part.name.is_empty()) && t.0.part.stuff.kind != scene::Kind::Glass) {
        let name = own.unwrap_or(&t.part.name);
        let mid = (t.lo + t.hi) * 0.5;
        let why = match w.view.see(mid) {
            None => "behind the camera",
            Some((p, _)) if *n == 0 && (p[0] < 0.0 || p[1] < 0.0 || p[0] > w.view.wide as f32 || p[1] > w.view.tall as f32) => "outside the picture",
            Some((_, far)) => {
                let d = (mid - w.view.from()).unit();
                // How much black would still differ from the haze over it.
                let left = (w.air(math::V3::default(), far, d) - w.air(math::v(1.0, 1.0, 1.0), far, d)).abs().most();
                if left < 0.10 { "lost in the fog" } else if *n == 0 { "hidden behind or inside other things" } else { "" }
            }
        };
        let seen = if why.is_empty() || (*n > 0 && why != "lost in the fog") { on.len() } else { 0 };
        // Copies share a name: one that can be seen is enough.
        match names.iter_mut().find(|q| q.0 == name) {
            Some(q) => q.1 += seen,
            None => names.push((name, seen, why)),
        }
    }
    let lost: Vec<String> = names.iter().filter(|n| n.1 == 0).take(12).map(|n| format!("{} ({})", n.0, n.2)).collect();
    (!lost.is_empty()).then(|| format!("cannot be seen: {}", lost.join(", ")))
}

fn fit(format: f32, wide: f32, tall: f32) -> (usize, usize) {
    let format = if format.is_finite() { format.clamp(0.1, 10.0) } else { 1.5 };
    let (mut w, mut h) = if wide / tall > format { (tall * format, tall) } else { (wide, wide / format) };
    let k = (LONGEST / w.max(h)).min((MOST_PIXELS / (w * h)).sqrt()).min(1.0);
    (w, h) = (w * k, h * k);
    ((w.round() as usize).max(16), (h.round() as usize).max(16))
}

/// Loose brush lines laid flat over the picture.
fn strike(marks: &[scene::Mark], px: &mut [math::V3], wide: usize) {
    let tall = px.len() / wide;
    let back = vec![brush::Back { far: 0.0, on: 0 }; px.len()];
    let mut top = vec![0.0; px.len()];
    let mut all = Vec::new();
    for (i, m) in marks.iter().enumerate() {
        let at = |p: [f32; 2]| [p[0] * 0.01 * wide as f32, p[1] * 0.01 * tall as f32];
        let w = m.w * 0.01 * wide as f32;
        let ink = m.ink.each(|x| x.max(0.0).powf(1.0 / 2.2));
        let n = m.pts.len();
        let mut put = |mut s: brush::Stroke, tip| {
            (s.tip, s.alpha, s.soft, s.dry, s.seed, s.far) = (tip, m.alpha, m.soft, 0.3, i as u32, [-1.0; 2]);
            all.push(s);
        };
        match n {
            1 => put(brush::Stroke::dot(at(m.pts[0]), w, ink, 0.0), brush::Tip::Flat),
            2 | 3 => put(brush::Stroke::new(at(m.pts[0]), if n == 3 { at(m.pts[1]) } else { at([(m.pts[0][0] + m.pts[1][0]) * 0.5, (m.pts[0][1] + m.pts[1][1]) * 0.5]) }, at(m.pts[n - 1]), w, ink, 0.0), brush::Tip::Leaf),
            _ => {
                for k in 1..n - 1 {
                    let mid = |a: usize, b: usize| [(m.pts[a][0] + m.pts[b][0]) * 0.5, (m.pts[a][1] + m.pts[b][1]) * 0.5];
                    let a = if k == 1 { m.pts[0] } else { mid(k - 1, k) };
                    let b = if k == n - 2 { m.pts[n - 1] } else { mid(k, k + 1) };
                    put(brush::Stroke::new(at(a), at(m.pts[k]), at(b), w, ink, 0.0), brush::Tip::Flat);
                }
            }
        }
    }
    brush::pull(&all, px, &mut top, &back, wide);
}

/// Cooks the flat SVG layers behind or in front, as colours already multiplied by their alpha.
fn flat(scene: &scene::Scene, front: bool, w: usize, h: usize) -> Option<Vec<[f32; 4]>> {
    let mut out: Option<tiny_skia::Pixmap> = None;
    for (svg, _) in scene.flat.iter().filter(|f| f.1 == front && harmless(&f.0)) {
        let nothing = usvg::Resolvers {
            image_href: usvg::ImageHrefResolver { resolve_data: Box::new(|_, _, _, _| None), resolve_string: Box::new(|_, _, _| None) },
        };
        let Ok(tree) = usvg::Tree::from_str(svg, &usvg::Options::default(), &nothing) else { continue };
        let map = match &mut out {
            Some(m) => m,
            none => none.insert(tiny_skia::Pixmap::new(w as u32, h as u32)?),
        };
        let size = tree.size();
        resvg::render(&tree, tiny_skia::Transform::from_scale(w as f32 / size.width(), h as f32 / size.height()), &mut map.as_mut());
    }
    Some(out?.data().chunks_exact(4).map(|p| std::array::from_fn(|i| p[i] as f32 / 255.0)).collect())
}

/// Small SVG texts can be made to cost hours: copies of copies, filters over filters.
fn harmless(svg: &str) -> bool {
    let many = |w: &str| svg.matches(w).count();
    svg.len() < 64 * 1024 && many("<use") <= 8 && many("<!ENTITY") == 0 && many("<filter") <= 6 && many("<fe") <= 24 && many("<pattern") + many("<mask") + many("<clipPath") <= 10 && many("filter=") + many("filter:") <= 24
}
