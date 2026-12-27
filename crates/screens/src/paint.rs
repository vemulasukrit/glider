//! Glider paints from a picture it can see: a photo, a frame of a film, a piece of
//! the screen. Like a trained painter it starts with a broad brush, steps back,
//! compares, and goes on with finer brushes only where the painting is still
//! wrong. Strokes follow the shapes. There is no limit on time or on the number
//! of strokes: it is finished when the finest brush has nothing left to fix.

use std::f32::consts::PI;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use tiny_skia::Pixmap;

use crate::art::Work;

/// One pull of the brush. Every point has its own colour, so a fine brush can
/// follow light and shadow along the way.
#[derive(Clone, Debug)]
struct Pull {
    pts: Vec<[f32; 2]>,
    ink: Vec<[f32; 3]>,
    r: f32,
    seed: u32,
}

impl Pull {
    /// The canvas this pull can touch: left, top, right, bottom.
    fn bounds(&self) -> [f32; 4] {
        let m = self.r + 2.5;
        self.pts.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, p| {
            [b[0].min(p[0] - m), b[1].min(p[1] - m), b[2].max(p[0] + m), b[3].max(p[1] + m)]
        })
    }
}

/// What one brush size has to do.
struct Layer {
    pulls: Vec<Pull>,
    /// The canvas when this brush is done.
    after: Vec<u8>,
}

/// Brush sizes from the largest to a single hair, in pixels.
fn brushes(w: usize, h: usize) -> Vec<f32> {
    let mut r = (w.min(h) as f32 / 13.0).max(3.0);
    let mut out = Vec::new();
    while r > 1.0 {
        out.push(r);
        r *= 0.56;
    }
    out.extend([1.0, 0.7]);
    out
}

/// How far a colour may be off before that brush fixes it (0 to 1).
fn tolerance(r: f32) -> f32 {
    (0.010 + 0.0045 * r).min(0.075)
}

/// The canvas on the easel. The hand paints on it, the screen looks at it.
struct Easel {
    px: Vec<u8>,
    /// Left, top, right, bottom of what is new since the screen last looked.
    fresh: Option<[f32; 4]>,
    tip: (f32, f32),
    strokes: usize,
    progress: f32,
    done: bool,
}

/// A painting in the making. Three work side by side and never wait for the screen:
/// the eye compares and plans, the hand paints, and `step` only shows what is new.
pub struct Painting {
    canvas: Pixmap,
    easel: Arc<Mutex<Easel>>,
    /// The screen wants to look now. The hand steps back until it has.
    wanted: Arc<AtomicBool>,
    /// The PC is too busy to paint in time. The rest of the strokes is left out, and the sharp picture comes.
    late: Arc<AtomicBool>,
    /// When the clock was last looked at. None before the first step.
    seen: Option<Instant>,
    /// Seconds that have gone by, each counted at the pace of its time.
    gone: f32,
    /// Hands out working time, in seconds of a practised hand.
    time: Sender<f32>,
    /// Time handed out but not used yet, in milliseconds.
    owed: Arc<AtomicU32>,
    tip: (f32, f32),
    fresh: Option<[u32; 4]>,
    done: bool,
    progress: f32,
    strokes: usize,
    pace: f32,
}

/// More unused time than this means the PC is busy. The painting then takes longer
/// instead of jumping ahead.
const MOST_OWED: u32 = 150;
/// Seconds for the last step from paint to the sharp picture.
const VARNISH: f32 = 0.7;
/// So many times longer than planned, and it is late.
const PATIENCE: f32 = 1.4;

impl Painting {
    /// `px` is RGBA, not multiplied. See-through parts stay unpainted.
    pub fn new(px: &[u8], w: u32, h: u32) -> Result<Painting> {
        let Some(canvas) = Pixmap::new(w, h).filter(|_| w > 3 && h > 3) else { bail!("this picture has no size") };
        if px.len() != (w * h * 4) as usize {
            bail!("picture size does not match its pixels");
        }
        let (wide, high) = (w as usize, h as usize);
        let model = Model::new(px, wide, high);
        // At the very end the picture itself comes through, sharp to the last pixel.
        let sharp: Vec<u8> = px.chunks_exact(4).flat_map(|p| { let a = u32::from(p[3]); [p[0], p[1], p[2], 255].map(|c| ((u32::from(c) * a + 127) / 255) as u8) }).collect();
        let sizes = brushes(wide, high);
        let count = sizes.len();
        let (to_hand, layers) = sync_channel(1);
        // The eye works ahead: while one brush is at work, the next comparison is made.
        std::thread::Builder::new().name("glider painter eye".into()).spawn(move || {
            let mut own = vec![0u8; model.w * model.h * 4];
            for r in sizes {
                let pulls = model.plan(&own, r);
                lay_all(&mut own, model.w, model.h, &pulls);
                if to_hand.send(Layer { pulls, after: own.clone() }).is_err() {
                    return; // The painting was thrown away.
                }
            }
        })?;
        let tip = (w as f32 * 0.5, h as f32 * 0.4);
        let easel = Arc::new(Mutex::new(Easel { px: vec![0; wide * high * 4], fresh: None, tip, strokes: 0, progress: 0.0, done: false }));
        let (time, clock) = channel();
        let owed = Arc::new(AtomicU32::new(0));
        let (wanted, late) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let hand = Hand { easel: easel.clone(), wanted: wanted.clone(), late: late.clone(), clock, owed: owed.clone(), left: 0.0, quick: 1.0, w: wide, h: high };
        std::thread::Builder::new().name("glider painter hand".into()).spawn(move || hand.work(layers, count, &sharp))?;
        Ok(Painting { canvas, easel, wanted, late, seen: None, gone: 0.0, time, owed, tip, fresh: None, done: false, progress: 0.0, strokes: 0, pace: 1.0 })
    }

    pub fn strokes(&self) -> usize {
        self.strokes
    }

    /// Adds the time since the last look at the clock, at the pace it has now.
    fn count(&mut self) {
        if let Some(seen) = self.seen.replace(Instant::now()) {
            self.gone += seen.elapsed().as_secs_f32() * self.pace;
        }
    }

    /// Copies what is new from the easel. The lock is held for a moment only.
    fn look(&mut self) {
        // The screen never waits for the hand. If the canvas is not free now, it is seen in the next frame.
        self.wanted.store(true, Ordering::Release);
        let until = Instant::now() + Duration::from_millis(3);
        let free = loop {
            match self.easel.try_lock() {
                Ok(e) => break Some(e),
                Err(TryLockError::Poisoned(e)) => break Some(e.into_inner()),
                Err(TryLockError::WouldBlock) if Instant::now() < until => std::thread::yield_now(),
                Err(TryLockError::WouldBlock) => break None,
            }
        };
        self.wanted.store(false, Ordering::Release);
        let Some(mut e) = free else { return };
        (self.tip, self.done, self.progress, self.strokes) = (e.tip, e.done, e.progress, e.strokes);
        let Some(f) = e.fresh.take() else { return };
        let (w, h) = (self.canvas.width() as usize, self.canvas.height() as usize);
        let (x0, y0) = (f[0].clamp(0.0, w as f32) as usize, f[1].clamp(0.0, h as f32) as usize);
        let (x1, y1) = ((f[2].max(0.0).ceil() as usize).clamp(x0, w), (f[3].max(0.0).ceil() as usize).clamp(y0, h));
        for y in y0..y1 {
            let (a, b) = ((y * w + x0) * 4, (y * w + x1) * 4);
            self.canvas.data_mut()[a..b].copy_from_slice(&e.px[a..b]);
        }
        let new = [x0 as u32, y0 as u32, x1 as u32, y1 as u32];
        let all = self.fresh.map_or(new, |o| [o[0].min(new[0]), o[1].min(new[1]), o[2].max(new[2]), o[3].max(new[3])]);
        self.fresh = Some(all);
    }
}

struct Hand {
    easel: Arc<Mutex<Easel>>,
    wanted: Arc<AtomicBool>,
    late: Arc<AtomicBool>,
    clock: Receiver<f32>,
    owed: Arc<AtomicU32>,
    left: f32,
    /// How much faster than one calm pull after another this brush goes, 0 to 1.
    quick: f32,
    w: usize,
    h: usize,
}

impl Hand {
    /// The canvas, but the screen goes first. Otherwise a quick hand would never let it look.
    fn take(&self) -> MutexGuard<'_, Easel> {
        while self.wanted.load(Ordering::Acquire) {
            std::thread::yield_now();
        }
        self.easel.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn work(mut self, layers: Receiver<Layer>, sizes: usize, sharp: &[u8]) {
        for brush in 0.. {
            let layer = loop {
                match layers.recv_timeout(Duration::from_millis(50)) {
                    Ok(layer) => break Some(layer),
                    Err(RecvTimeoutError::Timeout) if !self.late.load(Ordering::Relaxed) => {}
                    Err(_) => break None,
                }
            };
            let Some(layer) = layer else { break };
            let many = layer.pulls.len().max(1) as f32;
            let needs: f32 = layer.pulls.iter().map(|p| effort(p.r, way(&p.pts) + p.r)).sum();
            self.quick = layer.pulls.first().map_or(1.0, |p| (share(p.r) / needs.max(0.001)).min(1.0));
            for (n, p) in layer.pulls.iter().enumerate() {
                let progress = (brush as f32 + n as f32 / many) / sizes as f32;
                if !self.lay(p, &layer.after, progress) {
                    return; // The painting was thrown away.
                }
                if self.late.load(Ordering::Relaxed) {
                    break;
                }
            }
            if self.late.load(Ordering::Relaxed) {
                break;
            }
            let mut e = self.take();
            e.px.copy_from_slice(&layer.after);
            e.fresh = Some([0.0, 0.0, self.w as f32, self.h as f32]);
        }
        let painted = self.easel.lock().unwrap_or_else(|e| e.into_inner()).px.clone();
        let mut spent = 0.0;
        while spent < VARNISH {
            if self.left <= 0.0 {
                let Ok(t) = self.clock.recv() else { return };
                self.owed.fetch_sub(millis(t), Ordering::Relaxed);
                self.left += t;
            }
            spent += std::mem::take(&mut self.left);
            let part = ((spent / VARNISH).min(1.0) * 256.0) as i32;
            let mut e = self.take();
            for ((c, a), b) in e.px.iter_mut().zip(&painted).zip(sharp) {
                *c = (i32::from(*a) + (i32::from(*b) - i32::from(*a)) * part / 256) as u8;
            }
            e.fresh = Some([0.0, 0.0, self.w as f32, self.h as f32]);
        }
        let mut e = self.take();
        (e.done, e.progress) = (true, 1.0);
    }

    /// Lays one pull. A long one is seen growing; tiny ones go down many at a time.
    fn lay(&mut self, p: &Pull, after: &[u8], progress: f32) -> bool {
        let long = way(&p.pts) + p.r;
        let cost = effort(p.r, long) * self.quick;
        let mut spent = 0.0;
        while spent < cost {
            if self.left <= 0.0 {
                let Ok(t) = self.clock.recv() else { return false };
                self.owed.fetch_sub(millis(t), Ordering::Relaxed);
                self.left += t;
                continue;
            }
            let from = if spent > 0.0 { spent / cost * long } else { -1.0 };
            let part = ((spent + self.left) / cost).min(1.0);
            let used = (cost - spent).min(self.left);
            spent += used;
            self.left -= used;
            let whole = part >= 1.0;
            let mut e = self.take();
            if p.r < 6.0 {
                // Too small to be watched. What the eye worked out already is only uncovered.
                uncover(&mut e.px, after, self.w, self.h, p, from, part);
            } else {
                pull(&mut e.px, self.w, 0, p, from, if whole { f32::MAX } else { part * long });
            }
            let b = p.bounds();
            e.fresh = Some(e.fresh.map_or(b, |f| [f[0].min(b[0]), f[1].min(b[1]), f[2].max(b[2]), f[3].max(b[3])]));
            e.tip = at(&p.pts, part);
            e.strokes += whole as usize;
            e.progress = progress;
            if whole {
                return true;
            }
        }
        true
    }
}

fn millis(t: f32) -> u32 {
    (t.min(1e6) * 1000.0) as u32
}

/// Seconds one brush size gets at normal pace. The broad brushes are quick, so the
/// picture can be recognised within a few seconds; the time goes into the middle and
/// fine ones, where it comes to life. Nothing is left out to save time: every pull is
/// laid, only faster.
fn share(r: f32) -> f32 {
    match r {
        r if r > 20.0 => 0.7,
        r if r > 12.0 => 1.0,
        r if r > 3.0 => 2.2,
        r if r > 1.2 => 2.0,
        _ => 1.2,
    }
}

/// About how long a painting of this size takes at normal pace.
pub fn seconds(w: u32, h: u32) -> f32 {
    brushes(w as usize, h as usize).into_iter().map(share).sum::<f32>() + VARNISH
}

/// Seconds a practised hand needs for one pull.
fn effort(r: f32, long: f32) -> f32 {
    if r > 6.0 { 0.012 + long / 5200.0 } else { (0.0004 + long / 90_000.0) * (r / 2.0).clamp(0.35, 2.0) }
}

impl Work for Painting {
    fn step(&mut self, dt: f32) -> bool {
        if self.done {
            return false;
        }
        self.count();
        if self.gone > seconds(self.canvas.width(), self.canvas.height()) * PATIENCE {
            self.late.store(true, Ordering::Relaxed);
        }
        let t = dt * self.pace;
        if self.owed.load(Ordering::Relaxed) < MOST_OWED.max(millis(t)) {
            self.owed.fetch_add(millis(t), Ordering::Relaxed);
            // Fails only when the hand is finished, and then there is nothing to do.
            let _ = self.time.send(t);
        }
        self.look();
        true
    }
    fn tip(&self) -> (f32, f32) {
        self.tip
    }
    fn finished(&self) -> bool {
        self.done
    }
    fn pixels(&self) -> &Pixmap {
        &self.canvas
    }
    fn take_change(&mut self) -> Option<[u32; 4]> {
        self.fresh.take().map(|f| [f[0], f[1], f[2] - f[0], f[3] - f[1]])
    }
    fn hurry(&mut self, times: f32) {
        // What has gone by so far went by at the old pace. Otherwise a painting told to hurry half way would
        // think it is late at once, and leave the rest of its strokes out.
        if self.seen.is_some() {
            self.count();
        }
        self.pace *= times.clamp(0.05, 1000.0);
    }
    fn finish(&mut self) {
        self.owed.fetch_add(millis(1e9), Ordering::Relaxed);
        let _ = self.time.send(1e9);
        while !self.done {
            std::thread::sleep(Duration::from_millis(2));
            self.look();
        }
    }
    fn again(&mut self) {
        self.fresh = Some([0, 0, self.canvas.width(), self.canvas.height()]);
    }
    fn seconds(&self) -> f32 {
        seconds(self.canvas.width(), self.canvas.height()) / self.pace
    }
    /// Which brush is in the hand, as a part of all of them.
    fn progress(&self) -> f32 {
        self.progress
    }
}

fn way(p: &[[f32; 2]]) -> f32 {
    p.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum()
}

fn at(p: &[[f32; 2]], part: f32) -> (f32, f32) {
    let mut left = way(p) * part;
    for w in p.windows(2) {
        let d = (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]);
        if left <= d {
            let t = left / d.max(1e-4);
            return (w[0][0] + (w[1][0] - w[0][0]) * t, w[0][1] + (w[1][1] - w[0][1]) * t);
        }
        left -= d;
    }
    let e = p[p.len() - 1];
    (e[0], e[1])
}

// ------------------------------------------------------------------ the eye

/// The picture to paint, as floats.
struct Model {
    w: usize,
    h: usize,
    rgb: Vec<[f32; 3]>,
    seen: Vec<bool>,
}

fn light(c: [f32; 3]) -> f32 {
    c[0] * 0.30 + c[1] * 0.59 + c[2] * 0.11
}

fn apart(a: [f32; 3], b: [f32; 3]) -> f32 {
    let (r, g, bl) = (a[0] - b[0], a[1] - b[1], a[2] - b[2]);
    (r * r * 0.30 + g * g * 0.59 + bl * bl * 0.11).sqrt()
}

/// Three box blurs are as good as a true soft blur, at a fixed cost.
fn blur(src: &[[f32; 3]], w: usize, h: usize, r: usize) -> Vec<[f32; 3]> {
    let mut a = src.to_vec();
    if r == 0 {
        return a;
    }
    let mut b = vec![[0.0f32; 3]; src.len()];
    let f = 1.0 / (2 * r + 1) as f32;
    let run = |from: &[[f32; 3]], to: &mut [[f32; 3]], n: usize, lines: usize, step: usize, next: usize| {
        for l in 0..lines {
            let get = |k: isize| from[l * next + k.clamp(0, n as isize - 1) as usize * step];
            let mut s = [0.0f32; 3];
            for k in -(r as isize)..=r as isize {
                let v = get(k);
                (0..3).for_each(|c| s[c] += v[c]);
            }
            for k in 0..n {
                to[l * next + k * step] = s.map(|v| v * f);
                let (i, o) = (get(k as isize + r as isize + 1), get(k as isize - r as isize));
                (0..3).for_each(|c| s[c] += i[c] - o[c]);
            }
        }
    };
    for _ in 0..2 {
        run(&a, &mut b, w, h, 1, w);
        run(&b, &mut a, h, w, w, 1);
    }
    a
}

impl Model {
    fn new(px: &[u8], w: usize, h: usize) -> Model {
        let rgb = px.chunks_exact(4).map(|p| [p[0], p[1], p[2]].map(|v| v as f32 / 255.0)).collect();
        let seen = px.chunks_exact(4).map(|p| p[3] > 127).collect();
        Model { w, h, rgb, seen }
    }

    /// Compares the painting with the picture and plans every pull for one brush.
    fn plan(&self, canvas: &[u8], r: f32) -> Vec<Pull> {
        let (w, h) = (self.w, self.h);
        let soft = blur(&self.rgb, w, h, (r * 0.45).round() as usize);
        let grain: Vec<f32> = blur(&self.rgb, w, h, (r * 0.6).ceil().max(1.0) as usize).into_iter().map(light).collect();
        let slope = |x: usize, y: usize| {
            let g = |x: usize, y: usize| grain[y.min(h - 1) * w + x.min(w - 1)];
            (g(x + 1, y) - g(x.saturating_sub(1), y), g(x, y + 1) - g(x, y.saturating_sub(1)))
        };
        // How wrong every spot still is. Empty canvas is as wrong as can be.
        let wrong = |n: usize| {
            let c = &canvas[n * 4..n * 4 + 4];
            if !self.seen[n] {
                return 0.0;
            }
            if c[3] < 200 { 1.0 } else { apart(soft[n], [c[0], c[1], c[2]].map(|v| v as f32 / 255.0)) }
        };
        let off: Vec<f32> = (0..w * h).map(wrong).collect();
        let step = (r * 0.95).max(1.0);
        let tol = tolerance(r);
        let (nx, ny) = ((w as f32 / step).ceil() as usize, (h as f32 / step).ceil() as usize);
        // The hand works through one part of the picture after the other.
        let field = if r > 12.0 { nx.max(ny) } else { ((90.0 / step) as usize).max(4) };
        let mut cells: Vec<(usize, usize)> = (0..ny).flat_map(|y| (0..nx).map(move |x| (x, y))).collect();
        cells.sort_by_cached_key(|&(x, y)| {
            let (fx, fy) = (x / field, y / field);
            (fy, if fy % 2 == 0 { fx } else { usize::MAX - fx }, (hash((y * nx + x) as u32) * 65535.0) as u32)
        });
        let mut out = Vec::new();
        // A fine pull takes the right colour of every spot on its way, so no other pull has to begin there.
        let mut passed = vec![false; nx * ny];
        for (cx, cy) in cells {
            if passed[cy * nx + cx] {
                continue;
            }
            let (x0, y0) = ((cx as f32 * step) as usize, (cy as f32 * step) as usize);
            let (x1, y1) = ((((cx + 1) as f32 * step) as usize).clamp(x0 + 1, w.max(x0 + 1)).min(w), (((cy + 1) as f32 * step) as usize).max(y0 + 1).min(h));
            let (mut sum, mut worst, mut n) = (0.0, (-1.0f32, 0usize, 0usize), 0.0f32);
            // When everything is equally wrong, the middle is the best place to start.
            let (mx, my) = ((x0 + x1) / 2, (y0 + y1) / 2);
            if mx < w && my < h {
                worst = (off[my * w + mx] + 0.004, mx, my);
            }
            for y in y0..y1 {
                for x in x0..x1 {
                    let e = off[y * w + x];
                    sum += e;
                    n += 1.0;
                    if e > worst.0 {
                        worst = (e, x, y);
                    }
                }
            }
            if n > 0.0 && sum / n > tol {
                let pull = self.follow(&soft, &off, &slope, worst.1, worst.2, r);
                if r < 5.0 {
                    for q in &pull.pts {
                        passed[((q[1] / step) as usize).min(ny - 1) * nx + ((q[0] / step) as usize).min(nx - 1)] = true;
                    }
                }
                out.push(pull);
            }
        }
        out
    }

    /// Pulls the brush along the shape, as long as the colour keeps fitting.
    fn follow(&self, soft: &[[f32; 3]], off: &[f32], slope: &dyn Fn(usize, usize) -> (f32, f32), x: usize, y: usize, r: f32) -> Pull {
        let (w, h) = (self.w, self.h);
        let first = soft[y * w + x];
        let seed = (y * w + x) as u32;
        let fine = r < 5.0;
        let stride = (r * 0.9).max(1.0);
        let most = if fine { 14 } else { 9 };
        let (mut px, mut py) = (x as f32, y as f32);
        let (mut pts, mut ink) = (vec![[px, py]], vec![first]);
        let mut dir: Option<(f32, f32)> = None;
        for _ in 0..most {
            let (gx, gy) = slope(px as usize, py as usize);
            let g = gx.hypot(gy);
            // Along the edge, never across it. On plain ground, keep going.
            let mut d = if g > 0.004 {
                (-gy / g, gx / g)
            } else {
                dir.unwrap_or_else(|| {
                    let a = (hash(seed) - 0.5) * 0.7;
                    (a.cos(), a.sin())
                })
            };
            if let Some(l) = dir {
                if d.0 * l.0 + d.1 * l.1 < 0.0 {
                    d = (-d.0, -d.1);
                }
                d = (d.0 * 0.6 + l.0 * 0.4, d.1 * 0.6 + l.1 * 0.4);
                let n = d.0.hypot(d.1).max(1e-4);
                d = (d.0 / n, d.1 / n);
            }
            dir = Some(d);
            (px, py) = (px + d.0 * stride, py + d.1 * stride);
            if px < 0.0 || py < 0.0 || px >= w as f32 || py >= h as f32 {
                break;
            }
            let n = py as usize * w + px as usize;
            if !self.seen[n] {
                break;
            }
            let here = soft[n];
            if fine {
                // Nothing left to fix there: lift the brush.
                if off[n] < tolerance(r) * 0.6 && pts.len() > 2 {
                    break;
                }
                ink.push(here);
            } else {
                if apart(here, first) > off[n].max(0.03) && pts.len() > 1 {
                    break;
                }
                ink.push(first);
            }
            pts.push([px, py]);
        }
        Pull { pts, ink, r, seed }
    }
}

// ----------------------------------------------------------------- the brush

fn hash(n: u32) -> f32 {
    let mut x = n.wrapping_mul(0x9E37_79B9) ^ 0x5bd1_e995;
    x ^= x >> 15;
    x = x.wrapping_mul(0x85EB_CA6B);
    x ^= x >> 13;
    (x & 0xffff) as f32 / 65535.0
}

/// All pulls of one brush, each part of the canvas by another helper. The order within a part stays, so
/// the outcome is the same as one after the other.
fn lay_all(px: &mut [u8], w: usize, h: usize, pulls: &[Pull]) {
    let helpers = std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).clamp(1, 6));
    let rows = h.div_ceil(helpers);
    std::thread::scope(|s| {
        for (n, part) in px.chunks_mut(rows * w * 4).enumerate() {
            s.spawn(move || pulls.iter().for_each(|p| pull(part, w, n * rows, p, -1.0, f32::MAX)));
        }
    });
}

/// Copies what lies under the brush on its way from the finished canvas.
fn uncover(px: &mut [u8], after: &[u8], w: usize, h: usize, p: &Pull, from: f32, part: f32) {
    let last = p.pts.len() as f32 * part;
    let first = if from > 0.0 { (from / (way(&p.pts) + p.r) * p.pts.len() as f32) as usize } else { 0 };
    for q in p.pts.iter().take(last.ceil() as usize).skip(first) {
        let near = |v: f32, most: usize| ((v - p.r).max(0.0) as usize, ((v + p.r).ceil().max(0.0) as usize).min(most - 1));
        let ((x0, x1), (y0, y1)) = (near(q[0], w), near(q[1], h));
        for y in y0..=y1 {
            let row = (y * w + x0) * 4..(y * w + x1 + 1) * 4;
            px[row.clone()].copy_from_slice(&after[row]);
        }
    }
}

/// A straight piece of a pull.
struct Part {
    s: [f32; 2],
    d: [f32; 2],
    long: f32,
    before: f32,
    ink: [[f32; 3]; 2],
    x: [f32; 2],
    y: [f32; 2],
}

/// Lays one pull of paint on the canvas: the piece of its way after `from` up to
/// `until`, in pixels. Pieces one after the other give exactly the whole pull.
fn pull(px: &mut [u8], w: usize, top: usize, p: &Pull, from: f32, until: f32) {
    // `px` holds whole rows, and the first of them is `top`.
    let end = top + px.len() / (w * 4);
    let r = p.r;
    let (y0, y1) = p.pts.iter().fold((f32::MAX, f32::MIN), |(a, b), q| (a.min(q[1]), b.max(q[1])));
    let m = r + 1.5;
    let (y0, y1) = ((y0 - m).max(top as f32) as usize, ((y1 + m).ceil().max(0.0) as usize).min(end - 1));
    if y0 > y1 {
        return;
    }
    let hairs = r > 4.0;
    // The way in short pieces, each with the box it can colour. A curved pull is thin, so nearly all of the
    // box around the whole of it is none of its business.
    let mut before = 0.0;
    let last = p.pts.len() - 1;
    let parts: Vec<Part> = (0..last.max(1))
        .map(|k| {
            let (s, e) = (p.pts[k], p.pts[(k + 1).min(last)]);
            let (dx, dy) = (e[0] - s[0], e[1] - s[1]);
            let long = dx.hypot(dy).max(1e-4);
            let part = Part { s, d: [dx, dy], long, before, ink: [p.ink[k], p.ink[(k + 1).min(last)]], x: [s[0].min(e[0]) - m, s[0].max(e[0]) + m], y: [s[1].min(e[1]) - m, s[1].max(e[1]) + m] };
            before += long;
            part
        })
        .collect();
    let mut row: Vec<&Part> = Vec::with_capacity(parts.len());
    for y in y0..=y1 {
        let fy = y as f32;
        row.clear();
        row.extend(parts.iter().filter(|q| q.y[0] <= fy && fy <= q.y[1]));
        let (left, right) = row.iter().fold((f32::MAX, f32::MIN), |(l, r), q| (l.min(q.x[0]), r.max(q.x[1])));
        if left > right || right < 0.0 {
            continue;
        }
        for x in left.max(0.0) as usize..=(right.ceil() as usize).min(w - 1) {
            let fx = x as f32;
            // Nearest place on the way of the brush.
            let (mut near, mut side, mut along, mut c) = (f32::MAX, 0.0, 0.0, p.ink[0]);
            for q in &row {
                if fx < q.x[0] || fx > q.x[1] {
                    continue;
                }
                let [dx, dy] = q.d;
                let t = (((fx - q.s[0]) * dx + (fy - q.s[1]) * dy) / (q.long * q.long)).clamp(0.0, 1.0);
                let (qx, qy) = (fx - q.s[0] - dx * t, fy - q.s[1] - dy * t);
                let d = (qx * qx + qy * qy).sqrt();
                if d < near {
                    near = d;
                    side = (qx * -dy + qy * dx) / q.long;
                    along = q.before + t * q.long;
                    c = std::array::from_fn(|n| q.ink[0][n] + (q.ink[1][n] - q.ink[0][n]) * t);
                }
            }
            let mut a = (r + 0.5 - near).clamp(0.0, 1.0);
            if a <= 0.0 || along <= from || along > until {
                continue;
            }
            if hairs {
                // Bristles leave fine tracks, and the paint runs thin at the edge.
                let track = hash(p.seed ^ ((side + 200.0) * 1.4) as u32);
                let tone = (track - 0.5) * 0.035 + ((along * 0.05 + track * 6.0) * PI).sin() * 0.006;
                c = c.map(|v| v + tone);
                a *= 1.0 - 0.55 * ((near / r - 0.55) / 0.45).clamp(0.0, 1.0) * track;
            }
            let o = ((y - top) * w + x) * 4;
            let ink = [c[0], c[1], c[2], 1.0];
            for (n, v) in ink.iter().enumerate() {
                let old = px[o + n] as f32;
                px[o + n] = (old + (v.clamp(0.0, 1.0) * 255.0 - old) * a + 0.5) as u8;
            }
        }
    }
}

/// How close two pictures are, in decibels. 30 is good, 35 is hard to tell apart.
pub fn likeness(px: &[u8], painted: &Pixmap) -> f32 {
    let (mut sum, mut n) = (0.0f64, 0u64);
    for (a, b) in px.chunks_exact(4).zip(painted.data().chunks_exact(4)).filter(|(a, _)| a[3] > 127) {
        for c in 0..3 {
            sum += (a[c] as f64 - b[c] as f64).powi(2);
        }
        n += 3;
    }
    (10.0 * (255.0f64 * 255.0 / (sum / n.max(1) as f64).max(1e-6)).log10()) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A ball in evening light on a table: soft shading, a hard edge, fine lines.
    fn still_life(w: usize, h: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            for x in 0..w {
                let (u, v) = (x as f32 / w as f32 - 0.5, y as f32 / h as f32 - 0.5);
                let d = u.hypot(v);
                let l = if d < 0.3 { 0.9 - (u + 0.12).hypot(v + 0.12) * 1.9 } else { 0.25 + v * 0.3 + if x % 40 < 2 { 0.2 } else { 0.0 } };
                out.extend([l * 255.0, l * 170.0 + 20.0, 190.0 - l * 120.0].map(|c| c.clamp(0.0, 255.0) as u8));
                out.push(255);
            }
        }
        out
    }

    #[test]
    fn comes_out_like_the_picture() {
        let px = still_life(240, 180);
        let mut p = Painting::new(&px, 240, 180).unwrap();
        p.finish();
        let good = likeness(&px, p.pixels());
        assert!(good > 30.0, "only {good:.1} dB alike");
        assert!(p.pixels().pixels().iter().all(|p| p.alpha() > 250), "a bare spot was left");
        assert!(!p.step(1.0), "finished paintings cost nothing");
    }

    #[test]
    fn a_pull_in_pieces_equals_the_whole_pull() {
        let p = Pull { pts: vec![[20.0, 20.0], [60.0, 30.0], [70.0, 70.0]], ink: vec![[0.9, 0.2, 0.1], [0.5, 0.5, 0.1], [0.1, 0.2, 0.8]], r: 9.0, seed: 7 };
        let (mut whole, mut pieces) = (vec![0u8; 100 * 100 * 4], vec![0u8; 100 * 100 * 4]);
        pull(&mut whole, 100, 0, &p, -1.0, f32::MAX);
        for (from, to) in [(-1.0, 7.5), (7.5, 40.0), (40.0, f32::MAX)] {
            pull(&mut pieces, 100, 0, &p, from, to);
        }
        assert!(whole == pieces);
    }

    #[test]
    fn see_through_parts_stay_bare() {
        let mut px = still_life(120, 120);
        px.chunks_exact_mut(4).enumerate().filter(|(n, _)| n % 120 < 40).for_each(|(_, p)| p[3] = 0);
        let mut p = Painting::new(&px, 120, 120).unwrap();
        p.finish();
        assert_eq!(p.pixels().pixel(4, 60).unwrap().alpha(), 0);
        assert!(p.pixels().pixel(90, 60).unwrap().alpha() > 250);
    }

    #[test]
    fn wrong_sizes_are_refused() {
        assert!(Painting::new(&still_life(160, 120), 100, 100).is_err());
        assert!(Painting::new(&[], 0, 0).is_err());
    }

    #[test]
    fn it_goes_no_faster_than_the_time_it_gets() {
        let px = still_life(160, 120);
        let mut p = Painting::new(&px, 160, 120).unwrap();
        std::thread::sleep(Duration::from_millis(60));
        p.look();
        assert_eq!(p.strokes(), 0, "nothing is painted before the hand gets time");
        // Hands out time, and waits until the hand has used it, however busy the PC is.
        let give = |p: &mut Painting, seconds: f32| {
            p.step(seconds);
            for _ in 0..500 {
                std::thread::sleep(Duration::from_millis(10));
                if p.owed.load(Ordering::Relaxed) == 0 {
                    break;
                }
            }
            // The time is taken first and painted with afterwards: wait until no stroke has come for a while.
            let (mut last, mut calm) = (p.strokes(), 0);
            for _ in 0..1000 {
                std::thread::sleep(Duration::from_millis(10));
                p.look();
                calm = if p.strokes() == last { calm + 1 } else { 0 };
                last = p.strokes();
                if calm == 50 {
                    break;
                }
            }
            last
        };
        let slow = give(&mut p, 0.1);
        p.hurry(20.0);
        let fast = give(&mut p, 0.1);
        assert!(fast > slow * 3, "{slow} then {fast}");
        assert!(!p.finished());
    }

    /// `PICTURE=… cargo test -p glider-screens measure -- --ignored --nocapture`
    #[test]
    #[ignore = "measures a picture named in PICTURE"]
    fn measure() {
        let pic = Pixmap::load_png(std::env::var("PICTURE").unwrap()).unwrap();
        let model = Model::new(pic.data(), pic.width() as usize, pic.height() as usize);
        let mut own = Pixmap::new(pic.width(), pic.height()).unwrap();
        let mut all = 0.0;
        for r in brushes(model.w, model.h) {
            let t = Instant::now();
            let pulls = model.plan(own.data(), r);
            let plan = t.elapsed().as_secs_f32() * 1000.0;
            let t = Instant::now();
            pulls.iter().for_each(|p| pull(own.data_mut(), model.w, 0, p, -1.0, f32::MAX));
            let secs = pulls.iter().map(|p| effort(p.r, way(&p.pts) + p.r)).sum::<f32>().min(share(r));
            all += secs;
            println!("brush {r:5.1}: {:6} pulls, seen in {plan:5.0} ms, painted in {:5.0} ms, a hand needs {secs:5.1} s, {:.1} dB", pulls.len(), t.elapsed().as_secs_f32() * 1000.0, likeness(pic.data(), &own));
        }
        println!("{all:.1} s in all");
    }
}
