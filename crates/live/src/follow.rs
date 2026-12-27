//! Keeps every note on its thing. A thread of its own watches the pixels of the screens that hold notes: when a page is
//! scrolled it finds the thing again a little higher, when its window moves it goes along, when something else is there
//! now it says so. It is told of changes by the graphics card, so while nothing moves it does nothing, and while there
//! are no notes it sleeps. Nothing it sees is kept or sent anywhere.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

use glider_core::face::Whereabouts;
use glider_core::{Area, Point};
use glider_eyes::ScreenEyes;
use glider_screens::room::{CELL, Ground};

use crate::seek::Ask;

/// What was found out.
#[derive(Clone, Debug, PartialEq)]
pub enum Found {
    /// It is here, and it can be seen.
    At(u32, Area),
    /// It cannot be seen now.
    Hidden(u32),
    /// Its window was closed.
    Closed(u32),
    /// What there is to see on a screen.
    Ground(Area, Ground),
}

enum Order {
    Tie(u32, Area),
    Untie(u32),
    /// What the list of controls says.
    Told(u32, Whereabouts),
    /// Screens with words that lie on something, and their scale.
    Floors(Vec<(Area, f32)>),
    /// New pixels on some screen.
    Changed,
}

/// A piece of the screen in shades of grey, in desktop pixels.
pub struct Gray {
    pub area: Area,
    pub px: Vec<u8>,
}

impl Gray {
    fn at(&self, x: i32, y: i32) -> Option<u8> {
        let (x, y) = (x - self.area.x, y - self.area.y);
        (x >= 0 && y >= 0 && x < self.area.w && y < self.area.h).then(|| self.px[(y * self.area.w + x) as usize])
    }
}

/// One edge: the shades on both sides of it.
#[derive(Clone, Copy)]
struct Dot {
    /// Counted from the corner of the thing.
    x: i32,
    y: i32,
    light: u8,
    /// The other side, two dots to the right or below.
    other: u8,
    right: bool,
    /// It is in the thing itself, not in what is around it.
    core: bool,
}

impl Dot {
    /// The same edge is there, if the thing is here. `None`: it is out of sight.
    fn is_same(&self, g: &Gray, x: i32, y: i32) -> Option<bool> {
        let (px, py) = (x + self.x, y + self.y);
        let now = g.at(px, py)?;
        let other = if self.right { g.at(px + 2, py) } else { g.at(px, py + 2) };
        Some(now.abs_diff(self.light) <= SHADE && other.is_none_or(|o| o.abs_diff(self.other) <= SHADE))
    }
}

/// All edges in this area, or many of them.
fn edges(g: &Gray, on: Area, a: Area) -> Vec<Dot> {
    let mut all: Vec<Dot> = Vec::new();
    let step = if a.w as i64 * a.h as i64 > 90_000 { 3 } else { 1 };
    for y in (a.y..a.bottom() - 2).step_by(step) {
        for x in (a.x..a.x + a.w - 2).step_by(step) {
            let (Some(v), Some(r), Some(d)) = (g.at(x, y), g.at(x + 2, y), g.at(x, y + 2)) else { continue };
            let right = r.abs_diff(v) >= d.abs_diff(v);
            let other = if right { r } else { d };
            if other.abs_diff(v) >= 34 {
                all.push(Dot { x: x - on.x, y: y - on.y, light: v, other, right, core: on.contains(Point::new(x, y)) });
            }
        }
    }
    let n = all.len().min(3000);
    (0..n).map(|i| all[i * all.len() / n]).collect()
}

/// In no order: the first few then say already whether a place is worth more.
fn mix(dots: &mut [Dot]) {
    let mut seed = 0x9E37u32;
    for i in (1..dots.len()).rev() {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        dots.swap(i, (seed >> 8) as usize % (i + 1));
    }
}

/// Edges in and around a thing: enough to know it again, and little enough to look for it at every height.
struct Patch {
    /// Where it was taken.
    on: Area,
    dots: Vec<Dot>,
    /// Every edge, for the last look at a place that is far from here.
    all: Vec<Dot>,
    /// So much has to be the same. More, if other things here look nearly like it: the rows of a table do.
    need: f32,
    /// There is nothing like the thing itself here, so it is known without what is around it.
    is_one: bool,
    /// Something here looks just like it with everything around it. Once out of sight, only the list can tell.
    has_twin: bool,
    /// The part of the screen that holds all dots, counted like them.
    reach: Area,
}

const DOTS: usize = 256;
/// With fewer than this nobody could tell it from a blank page.
const FEW: usize = 48;
/// So many in the thing itself are enough to know it by itself.
const CORE: usize = 24;
const LIKE: f32 = 0.86;
/// After a jump there may be things here that nobody has seen yet: the same name in another row, with another sum.
const SURE: f32 = 0.95;
const JUMP: i32 = 60;
/// With another thing as like as this, more of what is around it is taken in to tell them apart.
const TWINS: f32 = 0.85;
/// Two shades that differ no more than this are the same.
const SHADE: u8 = 20;

impl Patch {
    fn take(g: &Gray, on: Area, within: Area) -> Patch {
        let mut best: Option<(f32, Patch)> = None;
        // What stands beside it tells it from its twins: the name in the same row of a table. Above and below comes
        // last, because a heading there may stay while the page moves.
        for (x, y) in [(14, 14), (90, 14), (330, 14), (4000, 14), (330, 40), (330, 90), (330, 180), (330, 300)] {
            let a = Area::new(on.x - x, on.y - y, on.w + 2 * x, on.h + 2 * y).intersect(within).intersect(g.area);
            let all = edges(g, on, a);
            let mut one = Patch::choose(g, on, a, &all);
            let twin = one.twins(g).first().map_or(0.0, |t| t.0);
            let is_enough = all.len() >= DOTS && twin < TWINS;
            one.all = all;
            if best.as_ref().is_none_or(|(t, b)| b.dots.len() < DOTS && one.dots.len() > b.dots.len() || twin < *t - 0.03) {
                best = Some((twin, one));
            }
            if is_enough {
                break;
            }
        }
        let (twin, mut p) = best.unwrap_or_else(|| (0.0, Patch::choose(g, on, Area::default(), &[])));
        p.need = LIKE.max(twin + (1.0 - twin) * 0.6);
        p.has_twin = twin > 0.95;
        p.is_one = p.dots.iter().filter(|d| d.core).count() >= CORE && {
            let own = Patch { dots: p.dots.iter().filter(|d| d.core).copied().collect(), ..Patch::choose(g, on, Area::default(), &[]) };
            own.twins(g).first().is_none_or(|t| t.0 < 0.78)
        };
        p
    }

    /// The other places above and below that look most like it, and how much.
    fn twins(&self, g: &Gray) -> Vec<(f32, i32)> {
        let far = |y: &i32| (y - self.on.y).abs() > 5;
        let mut all: Vec<(f32, i32)> = (g.area.y..g.area.bottom() - self.on.h).filter(far).map(|y| (self.like(g, self.on.x, y, true, false), y)).filter(|t| t.0 > 0.5).collect();
        all.sort_by(|a, b| b.0.total_cmp(&a.0));
        all.truncate(16);
        all
    }

    /// The dots that say most: half of them from all over it, and half of those that its twins do not have.
    fn choose(g: &Gray, on: Area, a: Area, all: &[Dot]) -> Patch {
        let spread = |n: usize| -> Vec<Dot> { (0..n.min(all.len())).map(|i| all[i * all.len() / n.min(all.len())]).collect() };
        let mut p = Patch { on, dots: spread(DOTS), all: Vec::new(), need: LIKE, is_one: false, has_twin: false, reach: Area { x: a.x - on.x, y: a.y - on.y, ..a } };
        mix(&mut p.dots);
        let twins = p.twins(g);
        if all.len() > DOTS && twins.first().is_some_and(|t| t.0 > 0.6) {
            let mut telling: Vec<(usize, Dot)> = all.iter().map(|d| (twins.iter().filter(|t| d.is_same(g, on.x, t.1) == Some(true)).count(), *d)).collect();
            telling.sort_by_key(|t| t.0);
            telling.truncate(DOTS / 2);
            p.dots = spread(DOTS / 2);
            p.dots.extend(telling.into_iter().map(|t| t.1));
            mix(&mut p.dots);
        }
        p
    }

    /// The thing went to the side because its window has another width now. It is known by itself, in its own row.
    fn beside(&self, g: &Gray, x: i32, y: i32) -> Option<i32> {
        let core: Vec<&Dot> = self.dots.iter().filter(|d| d.core).collect();
        let like = |nx: i32| core.iter().filter(|d| d.is_same(g, nx, y) == Some(true)).count() as f32 / core.len() as f32;
        if core.len() < CORE {
            return None;
        }
        (g.area.x..g.area.x + g.area.w - self.on.w + 1).map(|nx| (like(nx), nx)).filter(|b| b.0 >= 0.94).min_by_key(|b| (b.1 - x).abs()).map(|b| b.1)
    }

    /// The part of the screen with all of it, if its corner is here.
    fn around(&self, x: i32, y: i32) -> Area {
        Area { x: x + self.reach.x, y: y + self.reach.y, ..self.reach }
    }

    fn is_weak(&self) -> bool {
        self.dots.len() < FEW
    }

    /// How much of it is the same with its corner here, 0 to 1. `quick` gives up early. `far` from where it was, what is
    /// around it has to be the same too, and most of it in sight.
    fn like(&self, g: &Gray, x: i32, y: i32, quick: bool, far: bool) -> f32 {
        let (mut same, mut seen, mut core, mut core_seen) = (0u32, 0u32, 0u32, 0u32);
        for (n, d) in self.dots.iter().enumerate() {
            if quick && (n == 8 && same * 2 < seen || n == 20 && same * 10 < seen * 6) {
                return 0.0;
            }
            let Some(is_same) = d.is_same(g, x, y) else { continue };
            seen += 1;
            same += is_same as u32;
            core_seen += d.core as u32;
            core += (d.core && is_same) as u32;
        }
        if seen < FEW as u32 || (seen as usize) * 4 < self.dots.len() * if far { 3 } else { 2 } {
            return 0.0;
        }
        // The less of it is in sight, the surer it has to be.
        let all = same as f32 / seen as f32 - 0.2 * (1.0 - seen as f32 / self.dots.len() as f32);
        // A title bar may lie over what is around it. The thing itself is what counts.
        let own = if self.is_one && !far && core_seen >= CORE as u32 { core as f32 / core_seen as f32 - 0.02 } else { 0.0 };
        all.max(own)
    }

    /// No letter of it is another one. One other digit makes another bill, however much of the rest is the same.
    fn is_whole(&self, g: &Gray, x: i32, y: i32) -> bool {
        let mut letters: HashMap<(i32, i32), (u32, u32)> = HashMap::new();
        for d in &self.all {
            if let Some(is_same) = d.is_same(g, x, y) {
                // Two rows of boxes, each half over the next, so that no letter lies on a border only.
                for half in [0, 1] {
                    let of = letters.entry(((d.x + half * 5).div_euclid(10) * 2 + half, d.y.div_euclid(24))).or_default();
                    *of = (of.0 + is_same as u32, of.1 + 1);
                }
            }
        }
        letters.values().all(|(same, all)| *all < 3 || same * 4 >= *all * 3)
    }

    /// Looks for it: where it should be, then above and below, then a little to the side, then everywhere.
    fn find(&self, g: &Gray, x: i32, y: i32, lost: bool, everywhere: bool) -> Option<(i32, i32)> {
        if self.is_weak() {
            return None;
        }
        if self.like(g, x, y, false, false) >= self.need {
            return Some((x, y));
        }
        let mut best = (0.0f32, 0, 0);
        let look = |best: &mut (f32, i32, i32), nx: i32, ny: i32| {
            let like = self.like(g, nx, ny, true, nx != x);
            // Of two that look alike, the nearer one.
            let score = like - ((nx - x).abs() + (ny - y).abs()) as f32 * 2.0e-5;
            let is_jump = lost || (ny - y).abs() > JUMP;
            let need = if is_jump { self.need.max(SURE) } else { self.need };
            if like >= need && score > best.0 && (!is_jump || self.is_whole(g, nx, ny)) {
                *best = (score, nx, ny);
            }
        };
        if lost && self.has_twin {
            return None;
        }
        for ny in g.area.y - self.on.h..g.area.bottom() {
            look(&mut best, x, ny);
        }
        if best.0 == 0.0 {
            for dx in 1..=48 {
                for dy in -3..=3 {
                    look(&mut best, x - dx, y + dy);
                    look(&mut best, x + dx, y + dy);
                }
            }
        }
        if best.0 == 0.0 && everywhere {
            for ny in g.area.y..g.area.bottom() {
                for nx in g.area.x..g.area.x + g.area.w {
                    look(&mut best, nx, ny);
                }
            }
            // Among a million places something always looks a little like it.
            if best.0 < 0.9 {
                return None;
            }
        }
        (best.0 > 0.0).then_some((best.1, best.2))
    }
}

struct Tie {
    id: u32,
    window: Option<isize>,
    /// Where its window was last.
    frame: Area,
    at: Area,
    patch: Option<Patch>,
    /// The pixels do not show it since then.
    lost: Option<f64>,
    /// When everything was searched for it, and how long to wait until the next time.
    searched: f64,
    pause: f64,
    /// There are newer pixels than those it was looked for in.
    owes: bool,
    /// Something in it changes all the time, a film for example. Then only the list and its window count.
    restless: u8,
    /// Its window has another size since the thing was seen last.
    resized: bool,
    away: bool,
    told: Option<Found>,
}

/// A page needs a moment to be built. A note that blinks for that is worse than one that waits.
const GRACE: f64 = 0.12;

#[derive(Default)]
struct Ties {
    all: Vec<Tie>,
    /// When a window or a page moved last.
    moved: f64,
}

impl Ties {
    fn tie(&mut self, id: u32, at: Area, windows: &impl Ask) {
        let window = windows.at(at.center());
        let frame = window.and_then(|w| windows.about(w)).map_or(Area::default(), |f| f.area);
        self.all.push(Tie { id, window, frame, at, patch: None, lost: None, searched: -9.0, pause: 0.0, owes: true, restless: 0, resized: false, away: false, told: None });
    }

    fn told(&mut self, id: u32, what: Whereabouts, now: f64) {
        let calm = now - self.moved > 0.30;
        let Some(t) = self.all.iter_mut().find(|t| t.id == id) else { return };
        match what {
            Whereabouts::At(a) if !a.is_empty() => {
                let (p, q) = (a.center(), t.at.center());
                let is_here = (p.x - q.x).abs() <= 6 && (p.y - q.y).abs() <= 6;
                t.away = false;
                if t.lost.is_some() && calm {
                    t.lost = None;
                    // The same place, and it only looks different: a mark in a box, a light on a button.
                    t.restless = if is_here { t.restless.saturating_add(1) } else { 0 };
                    (t.at, t.patch) = (a, None);
                } else if t.lost.is_none() && calm && !is_here {
                    (t.at, t.patch) = (a, None);
                }
            }
            Whereabouts::Away => t.away = true,
            _ => {}
        }
    }

    /// One look at everything. `fresh`: there are new pixels. `see` gives a part of the screen, if it is there already.
    fn look(&mut self, now: f64, fresh: bool, windows: &impl Ask, see: &mut impl FnMut(Area) -> Option<Gray>) -> Vec<Found> {
        let mut out = Vec::new();
        for t in &mut self.all {
            let (mut hidden, mut went) = (false, false);
            if let Some(w) = t.window {
                let Some(f) = windows.about(w) else {
                    out.push(Found::Closed(t.id));
                    continue;
                };
                let (dx, dy) = (f.area.x - t.frame.x, f.area.y - t.frame.y);
                if !windows.is_there(w) {
                    hidden = true;
                } else if f.area != t.frame {
                    t.resized |= (f.area.w, f.area.h) != (t.frame.w, t.frame.h);
                    // Moved, not only made larger at that side.
                    if (dx, dy) != (0, 0) {
                        t.at = Area { x: t.at.x + dx, y: t.at.y + dy, ..t.at };
                    }
                    t.frame = f.area;
                    (self.moved, went) = (now, true);
                }
                let a = t.at;
                let spots = [a.center(), Point::new(a.x + a.w / 4, a.center().y), Point::new(a.x + a.w * 3 / 4, a.center().y)];
                hidden = hidden || spots.iter().filter(|p| windows.is_under(w, **p)).count() >= 2;
            }
            // The rest of its window, or of the screen.
            let within = if t.window.is_some() { t.frame } else { t.at.grow(900) };
            t.owes |= fresh || went || t.patch.is_none();
            let search = t.lost.is_some() && now - t.searched >= t.pause;
            // Most of the time it is still where it was, and a small piece of the screen says so.
            if !hidden && t.owes && !search && let Some(p) = t.patch.as_ref().filter(|p| !p.is_weak())
                && see(p.around(t.at.x, t.at.y)).is_some_and(|g| p.like(&g, t.at.x, t.at.y, false, false) >= p.need)
            {
                (t.lost, t.away, t.owes) = (None, false, false);
            }
            if !hidden && t.owes && (search || fresh || went || t.lost.is_none()) {
                let strip = match &t.patch {
                    Some(p) if !search && !t.resized => {
                        let a = p.around(t.at.x, t.at.y);
                        Area::new(a.x - 60, within.y, a.w + 120, within.h).intersect(within)
                    }
                    _ => within,
                };
                if let Some(g) = see(strip).filter(|g| !g.area.is_empty()) {
                    match &t.patch {
                        None => (t.patch, t.owes) = (Some(Patch::take(&g, t.at, within)), false),
                        Some(p) => match p.find(&g, t.at.x, t.at.y, t.lost.is_some(), search) {
                            Some((x, y)) => {
                                if (x, y) != (t.at.x, t.at.y) {
                                    t.at = Area { x, y, ..t.at };
                                    self.moved = now;
                                }
                                (t.lost, t.away, t.owes, t.pause, t.resized) = (None, false, false, 0.0, false);
                            }
                            None if p.is_weak() || t.restless >= 2 => t.owes = false,
                            None if t.resized && let Some(x) = p.beside(&g, t.at.x, t.at.y) => {
                                // Other things are beside it now, so it is learned again.
                                (t.at.x, t.patch, t.lost, t.away, t.pause, t.resized) = (x, None, None, false, 0.0, false);
                                self.moved = now;
                            }
                            None => {
                                if t.lost.is_none() {
                                    self.moved = now;
                                }
                                t.lost.get_or_insert(now);
                                if search {
                                    // Nobody searches the same picture twice, nor a film all the time.
                                    (t.owes, t.searched, t.pause) = (false, now, (t.pause * 1.6).clamp(0.2, 2.0));
                                }
                            }
                        },
                    }
                }
            }
            // Half of it scrolled out of its window is out of sight.
            let seen = t.at.intersect(within);
            let is_cut = seen.w * 2 < t.at.w || seen.h * 2 < t.at.h;
            let is_lost = t.lost.is_some_and(|since| now - since >= GRACE);
            let said = if hidden || is_cut || is_lost || t.away { Found::Hidden(t.id) } else { Found::At(t.id, t.at) };
            // While it is being looked for, the last word holds.
            if t.told.as_ref() != Some(&said) && (t.lost.is_none() || is_lost || hidden) {
                t.told = Some(said.clone());
                out.push(said);
            }
        }
        self.all.retain(|t| !out.contains(&Found::Closed(t.id)));
        out
    }
}

pub struct Follow {
    ask: Sender<Order>,
    answers: Receiver<Found>,
    tied: Vec<u32>,
    floors: Vec<(Area, f32)>,
}

impl Follow {
    /// `wake` is called when there is something new.
    pub fn new(eyes: ScreenEyes, windows: impl Ask, wake: impl Fn() + Send + 'static) -> Follow {
        let (ask, orders) = channel();
        let (tell, answers) = channel();
        let again = ask.clone();
        // Without the thread notes stay where they were put, and the list of controls still corrects them.
        let _ = std::thread::Builder::new().name("glider follow".into()).spawn(move || watch(&eyes, &windows, &orders, &again, &tell, &wake));
        Follow { ask, answers, tied: Vec::new(), floors: Vec::new() }
    }

    /// All notes that are there now, with their places in desktop pixels. New ones are followed from now on.
    pub fn these(&mut self, all: &[(u32, Area)]) {
        for id in self.tied.extract_if(.., |id| !all.iter().any(|a| a.0 == *id)) {
            let _ = self.ask.send(Order::Untie(id));
        }
        for (id, area) in all {
            if !self.tied.contains(id) {
                self.tied.push(*id);
                let _ = self.ask.send(Order::Tie(*id, *area));
            }
        }
    }
    pub fn told(&self, id: u32, what: Whereabouts) {
        let _ = self.ask.send(Order::Told(id, what));
    }
    /// The screens that have words on them: news of what lies below is wanted.
    pub fn floors(&mut self, all: Vec<(Area, f32)>, again: bool) {
        if again || all != self.floors {
            self.floors.clone_from(&all);
            let _ = self.ask.send(Order::Floors(all));
        }
    }
    /// What is new. Never waits.
    pub fn news(&self) -> Option<Found> {
        self.answers.try_recv().ok()
    }
}

/// The live copy of one screen.
struct Eye {
    screen: Area,
    glass: glider_eyes::Glass,
    drop: glider_eyes::Backdrop,
    tray: tray::Tray,
}

fn watch(eyes: &ScreenEyes, windows: &impl Ask, orders: &Receiver<Order>, again: &Sender<Order>, tell: &Sender<Found>, wake: &impl Fn()) {
    let start = std::time::Instant::now();
    let mut ties = Ties::default();
    let mut seen: Vec<Eye> = Vec::new();
    let mut floors: Vec<(Area, f32, Option<Ground>, bool)> = Vec::new();
    let news = Arc::new(AtomicBool::new(false));
    let (mut idle, mut changed_at, mut grounded, mut looked) = (0.0f64, -9.0f64, -9.0f64, -9.0f64);
    loop {
        let now = || start.elapsed().as_secs_f64();
        let wants = !ties.all.is_empty() || !floors.is_empty();
        let order = if !wants && seen.is_empty() {
            orders.recv().map_err(|_| RecvTimeoutError::Disconnected)
        } else {
            let is_moving = now() - ties.moved < 0.4 || ties.all.iter().any(|t| t.lost.is_some_and(|since| now() - since < 0.5));
            let owes = floors.iter().any(|f| f.2.is_none() || f.3);
            orders.recv_timeout(Duration::from_millis(if !wants { 1000 } else if is_moving { 12 } else if owes { 40 } else { 90 }))
        };
        // Everything that waits is taken together.
        let mut next = match order {
            Ok(o) => Some(o),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        while let Some(o) = next {
            match o {
                Order::Tie(id, area) => ties.tie(id, area, windows),
                Order::Untie(id) => ties.all.retain(|t| t.id != id),
                Order::Told(id, what) => ties.told(id, what, now()),
                Order::Floors(all) => floors = all.into_iter().map(|(a, k)| (a, k, None, true)).collect(),
                Order::Changed => {}
            }
            next = orders.try_recv().ok();
        }
        if ties.all.is_empty() && floors.is_empty() {
            // The copies take memory. They stay for a moment, in case the next note comes.
            if idle == 0.0 {
                idle = now();
                seen.iter().for_each(|e| e.drop.pause(true));
            } else if now() - idle > 12.0 {
                seen.clear();
            }
            continue;
        }
        if std::mem::take(&mut idle) > 0.0 {
            seen.iter().for_each(|e| e.drop.pause(false));
        }
        // No eye sees more than this, however fast the screen is.
        std::thread::sleep(Duration::from_secs_f64((looked + 0.010 - now()).clamp(0.0, 0.010)));
        looked = now();
        let fresh = news.swap(false, Ordering::Relaxed);
        if fresh {
            changed_at = now();
            floors.iter_mut().for_each(|f| f.3 = true);
        }
        let mut broken = false;
        let mut see = |a: Area| -> Option<Gray> {
            let screen = eyes_on(eyes, &mut seen, a, &news, again)?;
            screen.gray(a).inspect_err(|_| broken = true).ok()?
        };
        let mut out = ties.look(now(), fresh, windows, &mut see);
        // Where there is room for words is only looked at when the screen is still, or has not been for a while.
        let is_still = now() - changed_at > 0.30 || now() - grounded > 1.5;
        for f in floors.iter_mut().filter(|f| f.2.is_none() || f.3 && is_still) {
            let Some(g) = see(f.0) else { continue };
            let one = Ground::of(&g.px, (g.area.w as usize, g.area.h as usize), CELL * f.1);
            (f.3, grounded) = (false, now());
            if f.2.as_ref().is_none_or(|old| !old.is_like(&one)) {
                out.push(Found::Ground(f.0, one.clone()));
                f.2 = Some(one);
            }
        }
        if broken {
            seen.clear(); // The graphics driver started over.
        }
        let any = !out.is_empty();
        for n in out {
            if tell.send(n).is_err() {
                return;
            }
        }
        if any {
            wake();
        }
    }
}

/// The copy of the screen that has most of this area. It is made when it is needed.
fn eyes_on<'a>(eyes: &ScreenEyes, seen: &'a mut Vec<Eye>, a: Area, news: &Arc<AtomicBool>, again: &Sender<Order>) -> Option<&'a mut Eye> {
    use glider_core::Eyes;
    let part = |s: Area| s.intersect(a).w.max(0) as i64 * s.intersect(a).h.max(0) as i64;
    let screen = eyes.screens().into_iter().map(|s| s.area).max_by_key(|s| part(*s)).filter(|s| part(*s) > 0)?;
    if let Some(n) = seen.iter().position(|e| e.screen == screen) {
        return Some(&mut seen[n]);
    }
    let (news, again) = (news.clone(), again.clone());
    let changed = move || {
        if !news.swap(true, Ordering::Relaxed) {
            let _ = again.send(Order::Changed);
        }
    };
    let drop = eyes.backdrop(screen, Arc::new(changed)).ok()?;
    let tray = tray::Tray::new(drop.adapter()).ok()?;
    let glass = drop.open(tray.device()).ok()?;
    seen.push(Eye { screen, glass, drop, tray });
    seen.last_mut()
}

impl Eye {
    /// This part of the screen in grey. None = there are no pixels yet.
    fn gray(&mut self, a: Area) -> anyhow::Result<Option<Gray>> {
        let a = a.intersect(self.screen);
        if a.is_empty() || self.drop.shows() != Some(self.screen) {
            return Ok(None);
        }
        let here = Area { x: a.x - self.screen.x, y: a.y - self.screen.y, ..a };
        let copied = self.glass.read(Duration::from_millis(8), |tex| self.tray.fetch(tex, here))?;
        if copied.is_none() {
            return Ok(None);
        }
        Ok(Some(Gray { area: a, px: self.tray.gray(here)? }))
    }
}

/// Brings pixels from the graphics card.
mod tray {
    use anyhow::{Context, Result};
    use glider_core::Area;
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0};
    use windows::Win32::Graphics::Direct3D11::*;
    use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};

    pub struct Tray {
        dev: ID3D11Device,
        ctx: ID3D11DeviceContext,
        /// As large as the largest piece so far.
        tex: Option<(ID3D11Texture2D, i32, i32)>,
    }

    impl Tray {
        /// On the card with this number: two cards cannot share pixels.
        pub fn new(card: i64) -> Result<Tray> {
            let (mut dev, mut ctx) = (None, None);
            // SAFETY: plain calls; every pointer is to something that lives until the call is over.
            unsafe {
                let all: IDXGIFactory1 = CreateDXGIFactory1()?;
                let is_it = |n: &u32| all.EnumAdapters(*n).and_then(|a| a.GetDesc()).is_ok_and(|d| ((d.AdapterLuid.HighPart as i64) << 32 | d.AdapterLuid.LowPart as i64) == card);
                let n = (0..16).find(is_it).context("the graphics card is gone")?;
                D3D11CreateDevice(&all.EnumAdapters(n)?, D3D_DRIVER_TYPE_UNKNOWN, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, Some(&[D3D_FEATURE_LEVEL_11_0]), D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut ctx))?;
            }
            Ok(Tray { dev: dev.context("no graphics device")?, ctx: ctx.context("no graphics context")?, tex: None })
        }
        pub fn device(&self) -> &ID3D11Device {
            &self.dev
        }

        /// Starts the copy. Nobody waits for it here.
        pub fn fetch(&mut self, from: &ID3D11Texture2D, a: Area) -> Result<()> {
            if self.tex.as_ref().is_none_or(|(_, w, h)| *w < a.w || *h < a.h) {
                let (w, h) = self.tex.as_ref().map_or((a.w, a.h), |t| (t.1.max(a.w), t.2.max(a.h)));
                let d = D3D11_TEXTURE2D_DESC {
                    Width: w as u32,
                    Height: h as u32,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Usage: D3D11_USAGE_STAGING,
                    BindFlags: 0,
                    CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                    MiscFlags: 0,
                };
                let mut tex = None;
                // SAFETY: as above.
                unsafe { self.dev.CreateTexture2D(&d, None, Some(&mut tex))? };
                self.tex = Some((tex.context("no room for pixels")?, w, h));
            }
            let Some((to, ..)) = &self.tex else { return Ok(()) };
            let b = D3D11_BOX { left: a.x as u32, top: a.y as u32, front: 0, right: (a.x + a.w) as u32, bottom: a.bottom() as u32, back: 1 };
            // SAFETY: the piece lies inside both, the caller cut it off at the edge of the screen.
            unsafe { self.ctx.CopySubresourceRegion(to, 0, 0, 0, 0, from, 0, Some(&b)) };
            Ok(())
        }

        pub fn gray(&self, a: Area) -> Result<Vec<u8>> {
            let (tex, ..) = self.tex.as_ref().context("nothing was fetched")?;
            let mut out = Vec::with_capacity((a.w * a.h) as usize);
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            // SAFETY: the texture is at least `a.w` by `a.h`, and stays mapped while its rows are read.
            unsafe {
                self.ctx.Map(tex, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
                for y in 0..a.h as usize {
                    let row = std::slice::from_raw_parts((m.pData as *const u8).add(y * m.RowPitch as usize), a.w as usize * 4);
                    out.extend(row.chunks_exact(4).map(|p| ((p[0] as u32 * 29 + p[1] as u32 * 150 + p[2] as u32 * 77) >> 8) as u8));
                }
                self.ctx.Unmap(tex, 0);
            }
            Ok(out)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seek::Found as Win;
    use std::cell::RefCell;

    const PAGE: Area = Area::new(100, 80, 900, 600);

    /// A window with a long page in it.
    struct Desk {
        frame: Area,
        scroll: i32,
        /// Which page is open.
        tab: u32,
        there: bool,
        open: bool,
        under: Option<Area>,
        /// This button looks different: the mouse is on it.
        lit: Option<Area>,
    }
    struct Windows(RefCell<Desk>);
    // Only one thread is in these tests.
    unsafe impl Send for Windows {}
    impl Ask for Windows {
        fn at(&self, p: Point) -> Option<isize> {
            self.0.borrow().frame.contains(p).then_some(1)
        }
        fn about(&self, _: isize) -> Option<Win> {
            let d = self.0.borrow();
            d.open.then_some(Win { id: 1, area: d.frame, ..Win::default() })
        }
        fn is_there(&self, _: isize) -> bool {
            self.0.borrow().there
        }
        fn is_under(&self, _: isize, p: Point) -> bool {
            self.0.borrow().under.is_some_and(|a| a.contains(p))
        }
    }

    /// The same two numbers always give the same noise.
    fn noise(a: i32, b: i32) -> u32 {
        let mut n = (a as u32).wrapping_mul(0x9E37_79B1) ^ (b as u32).wrapping_mul(0x85EB_CA77);
        for _ in 0..2 {
            n = (n ^ n >> 15).wrapping_mul(0x2C1B_3C6D);
        }
        n >> 12
    }

    impl Desk {
        /// Rows of "words" that are never the same, on white, with a title bar that does not scroll.
        fn shade(&self, x: i32, y: i32) -> u8 {
            let (px, py) = (x - self.frame.x, y - self.frame.y);
            if px < 0 || py < 0 || px >= self.frame.w || py >= self.frame.h {
                return 90;
            }
            if py < 40 {
                return if (px / 5 + py / 7) % 4 == 0 { 20 } else { 230 };
            }
            let line = py + self.scroll;
            if self.lit.is_some_and(|a| a.contains(Point::new(px, line))) && line % 34 > 12 {
                return 160;
            }
            let (row, letter) = (line / 34, px / 7);
            let which = noise(row + self.tab as i32 * 1000, letter) % 32;
            // Letters have shapes: strokes of two dots.
            let ink = which > 5 && line % 34 < 12 && px % 7 < 6 && px < 700 && noise(which as i32, px % 7 / 2 + line % 34 / 2 * 4) % 2 == 0;
            if ink { 30 } else { 250 }
        }
        fn see(&self, a: Area) -> Option<Gray> {
            let px = (a.y..a.bottom()).flat_map(|y| (a.x..a.x + a.w).map(move |x| (x, y))).map(|(x, y)| self.shade(x, y)).collect();
            Some(Gray { area: a, px })
        }
    }

    struct Play {
        windows: Windows,
        ties: Ties,
        now: f64,
    }
    impl Play {
        fn new(at: Area) -> Play {
            let windows = Windows(RefCell::new(Desk { frame: PAGE, scroll: 0, tab: 1, there: true, open: true, under: None, lit: None }));
            let mut ties = Ties::default();
            ties.tie(7, at, &windows);
            let mut p = Play { windows, ties, now: 0.0 };
            assert_eq!(p.go(|_| {}), [Found::At(7, at)]);
            p
        }
        /// Something happens, and then a third of a second goes by.
        fn go(&mut self, change: impl FnOnce(&mut Desk)) -> Vec<Found> {
            change(&mut self.windows.0.borrow_mut());
            let mut out = Vec::new();
            for n in 0..20 {
                self.now += 0.017;
                let w = &self.windows;
                out.extend(self.ties.look(self.now, n == 0, w, &mut |a| w.0.borrow().see(a)));
            }
            out
        }
    }

    /// The fifth line of the page.
    const LINE: Area = Area::new(240, 80 + 34 * 5, 160, 14);

    #[test]
    fn it_goes_along_when_the_page_scrolls_or_the_window_moves() {
        let mut p = Play::new(LINE);
        for (scroll, y) in [(37, -37), (90, -90), (-140, 140), (0, 0)] {
            assert_eq!(p.go(|d| d.scroll = scroll), [Found::At(7, Area { y: LINE.y + y, ..LINE })], "{scroll}");
        }
        let moved = Area { x: LINE.x + 260, y: LINE.y + 40, ..LINE };
        assert_eq!(p.go(|d| d.frame = Area { x: PAGE.x + 260, y: PAGE.y + 40, ..PAGE }), [Found::At(7, moved)]);
        // Larger at the right and at the bottom: nothing in it moves.
        assert!(p.go(|d| d.frame = Area::new(PAGE.x + 260, PAGE.y + 40, 1100, 700)).is_empty());
    }

    #[test]
    fn it_hides_what_is_out_of_sight_and_brings_it_back() {
        let hidden = [Found::Hidden(7)];
        let back = [Found::At(7, LINE)];
        let mut p = Play::new(LINE);
        for (name, go, home) in [
            ("scrolled away", (|d| d.scroll = 2500) as fn(&mut Desk), (|d| d.scroll = 0) as fn(&mut Desk)),
            ("another tab", |d| d.tab = 2, |d| d.tab = 1),
            ("minimised", |d| d.there = false, |d| d.there = true),
            ("another window over it", |d| d.under = Some(PAGE), |d| d.under = None),
        ] {
            assert_eq!(p.go(go), hidden, "{name}");
            assert_eq!(p.go(home), back, "{name}, and back");
        }
        assert_eq!(p.go(|d| d.open = false), [Found::Closed(7)]);
        assert!(p.ties.all.is_empty());
    }

    #[test]
    fn a_light_on_a_button_is_no_reason_to_hide_and_the_list_has_the_last_word() {
        let mut p = Play::new(LINE);
        let row = Area::new(140, 34 * 5, 160, 34);
        assert!(p.go(|d| d.lit = Some(row)).is_empty());
        // Another page with a thing of the same name: the list knows where.
        assert_eq!(p.go(|d| d.tab = 3), [Found::Hidden(7)]);
        let there = Area::new(300, 420, 90, 24);
        p.ties.told(7, Whereabouts::At(there), p.now);
        assert_eq!(p.go(|_| {}), [Found::At(7, there)]);
        // It says what is on the screen, and the list comes late: it is not believed while the page moves.
        let up = Area { y: there.y - 60, ..there };
        assert_eq!(p.go(|d| d.scroll = 60), [Found::At(7, up)]);
        p.ties.moved = p.now;
        p.ties.told(7, Whereabouts::At(there), p.now);
        assert!(p.go(|_| {}).is_empty());
        // Nothing to see there at all: only the list can say that it is gone.
        let mut p = Play::new(Area::new(850, 500, 60, 30));
        p.ties.all[0].patch = Some(Patch { on: Area::default(), dots: Vec::new(), all: Vec::new(), need: 1.0, is_one: false, has_twin: false, reach: Area::default() });
        assert!(p.go(|d| d.tab = 5).is_empty());
        p.ties.told(7, Whereabouts::Away, p.now);
        assert_eq!(p.go(|_| {}), [Found::Hidden(7)]);
    }

    #[test]
    fn one_row_of_a_table_is_not_taken_for_the_next() {
        // Every row has the same button, and only a short number at the left is another one.
        let page = |scroll: i32| {
            let a = Area::new(0, 0, 700, 900);
            let shade = |x: i32, y: i32| {
                let (row, up) = ((y + scroll) / 40, (y + scroll) % 40);
                let is_button = (500..600).contains(&x) && (10..30).contains(&up) && ((x / 4 + up / 3) % 3 == 0 || up == 10);
                let is_number = (400..440).contains(&x) && (12..26).contains(&up) && noise(row, x / 5 * 100 + up / 4) % 3 == 0;
                if is_button || is_number { 30 } else { 245 }
            };
            Gray { area: a, px: (0..a.h).flat_map(|y| (0..a.w).map(move |x| (x, y))).map(|(x, y)| shade(x, y)).collect() }
        };
        let button = Area::new(500, 410, 100, 20);
        let g = page(0);
        let p = Patch::take(&g, button, g.area);
        assert_eq!(p.find(&page(40), 500, 410, false, false), Some((500, 370)), "one row further");
        assert_eq!(p.find(&page(80), 500, 410, false, false), Some((500, 330)));
        assert_eq!(p.find(&page(900), 500, 410, false, true), None, "it is far above, and the others are not it");
    }

    #[test]
    fn the_same_name_with_another_sum_is_another_row() {
        // Far down the page the same words come again, and only the sum beside them is new.
        let page = |scroll: i32| {
            let a = Area::new(0, 0, 900, 640);
            let shade = |x: i32, y: i32| {
                let (row, up) = ((y + scroll) / 46, (y + scroll) % 46);
                let letter = |which: u32| which > 5 && x % 9 < 7 && noise(which as i32, x % 9 / 2 + up / 2 * 5) % 2 == 0;
                let words = (30..330).contains(&x) && (10..26).contains(&up) && letter(noise(row % 55, x / 9) % 32);
                let sum = (420..474).contains(&x) && (10..26).contains(&up) && letter(noise(if x / 9 == 49 { row } else { row % 55 } + 500, x / 9) % 32);
                let button = (760..870).contains(&x) && (8..38).contains(&up);
                let pay = (800..830).contains(&x) && (14..30).contains(&up) && noise(x / 3, up / 3) % 2 == 0;
                if words || sum { 30 } else if button { if pay { 250 } else { 120 } } else { 245 }
            };
            Gray { area: a, px: (0..a.h).flat_map(|y| (0..a.w).map(move |x| (x, y))).map(|(x, y)| shade(x, y)).collect() }
        };
        let (g, button) = (page(0), Area::new(760, 8 * 46 + 8, 110, 30));
        let p = Patch::take(&g, button, g.area);
        assert_eq!(p.find(&page(260), 760, button.y, false, false), Some((760, button.y - 260)));
        // On the very same pixels nobody could tell it from a sum that has changed, so that is left to the next look of
        // the brain.
        for scroll in [2400, 2460, 2600, 2700] {
            let g = page(scroll);
            let twin = button.y + 55 * 46 - scroll;
            let like = p.like(&g, 760, twin, false, false);
            assert!(like > p.need, "it looks nearly like it: {like}");
            for lost in [false, true] {
                assert_eq!(p.find(&g, 760, button.y, lost, lost), None, "{scroll} {lost}");
            }
        }
    }

    #[test]
    fn a_look_takes_next_to_no_time() {
        let g = Desk { frame: Area::new(0, 0, 1900, 1100), scroll: 0, tab: 1, there: true, open: true, under: None, lit: None };
        let before = g.see(Area::new(0, 0, 900, 1100)).unwrap();
        let p = Patch::take(&before, LINE, before.area);
        let after = Desk { scroll: 100, ..g }.see(before.area).unwrap();
        let t = std::time::Instant::now();
        for _ in 0..20 {
            assert_eq!(p.find(&after, LINE.x, LINE.y, false, false), Some((LINE.x, LINE.y - 100)));
        }
        println!("one look: {:?}", t.elapsed() / 20);
        assert!(t.elapsed() < Duration::from_millis(400));
    }
}
