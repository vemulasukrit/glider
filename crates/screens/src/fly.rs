//! How the arrow moves over the screen: along soft curves, a little higher in the
//! middle of a long way. It keeps its shape and only tilts slightly towards where
//! it is going. It always lands with its tip exactly on the spot.

use std::collections::VecDeque;
use std::f32::consts::{PI, TAU};

use glider_ui::spring::ease_out;
use glider_ui::{Canvas, Color, Rect, Spring};

use crate::ink::Stroke;
use crate::mark::{Pose, REST};

/// Length of the pointer from tip to tail.
const SIZE: f32 = 20.0;
/// The most it tilts, in radians.
const TILT: f32 = 0.30;
const RIPPLE: f32 = 0.46;

use glider_ui::theme::OWN;

type Spot = (f32, f32);

#[derive(Clone, Copy, Debug)]
struct Path {
    a: Spot,
    b: Spot,
    c: Spot,
    d: Spot,
}

impl Path {
    fn at(&self, t: f32) -> Spot {
        let u = 1.0 - t;
        let (k0, k1, k2, k3) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
        (
            k0 * self.a.0 + k1 * self.b.0 + k2 * self.c.0 + k3 * self.d.0,
            k0 * self.a.1 + k1 * self.b.1 + k2 * self.c.1 + k3 * self.d.1,
        )
    }
    fn towards(&self, t: f32) -> f32 {
        let (p, q) = (self.at((t - 0.01).max(0.0)), self.at((t + 0.01).min(1.0)));
        (q.1 - p.1).atan2(q.0 - p.0)
    }
}

/// One thing the glider does before the next one.
enum Leg {
    Fly { to: Spot, then: Landing },
    /// Draws a line that belongs to the mark with this number.
    Trace { strokes: Vec<Stroke>, mark: u32, takes: f32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Landing {
    /// Just points.
    Rest,
    Press,
    /// Presses twice.
    Twice,
    /// Slips into the orb and is gone.
    Home,
}

struct Flight {
    path: Path,
    takes: f32,
    done: f32,
    far: f32,
    then: Landing,
}

/// What just happened, so the rest of the screen can react.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum News {
    Drawing { mark: u32, part: f32 },
    Landed(Landing),
}

pub struct Glider {
    at: Spot,
    speed: Spot,
    heading: f32,
    height: f32,
    /// 0 = inside the orb, 1 = full size on the screen.
    out: Spring,
    dip: Spring,
    beam: Spring,
    caret: [Spring; 3],
    flight: Option<Flight>,
    trace: Option<(Vec<Stroke>, u32, f32, f32)>,
    todo: VecDeque<Leg>,
    ripples: Vec<(Spot, f32)>,
    /// Marks it was called away from. Their ink has to finish without it.
    left: Vec<u32>,
    time: f32,
    /// 1 = normal, larger = slower.
    pub pace: f32,
    typing: bool,
    held: bool,
}

impl Default for Glider {
    fn default() -> Self {
        Glider {
            at: (0.0, 0.0),
            speed: (0.0, 0.0),
            heading: REST,
            height: 0.0,
            out: Spring::new(0.0, 0.30, 0.82),
            dip: Spring::new(0.0, 0.20, 0.50),
            beam: Spring::new(0.0, 0.24, 0.86),
            caret: [Spring::new(0.0, 0.10, 1.0), Spring::new(0.0, 0.12, 1.0), Spring::new(18.0, 0.2, 1.0)],
            flight: None,
            trace: None,
            todo: VecDeque::new(),
            ripples: Vec::new(),
            left: Vec::new(),
            time: 0.0,
            pace: 1.0,
            typing: false,
            held: false,
        }
    }
}

fn turn(from: f32, to: f32) -> f32 {
    (to - from + PI).rem_euclid(TAU) - PI
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Glider {
    /// The glider is out on the screen, or on its way.
    pub fn is_out(&self) -> bool {
        self.out.to > 0.5 || self.flight.is_some() || !self.todo.is_empty()
    }
    pub fn nose(&self) -> Spot {
        self.at
    }

    fn time_for(&self, from: Spot, to: Spot) -> f32 {
        let far = (to.0 - from.0).hypot(to.1 - from.1);
        (0.10 + 0.22 * (far / 1000.0).powf(0.6)) * self.pace
    }

    /// Seconds until everything that is planned is finished.
    pub fn busy_for(&self) -> f32 {
        let mut from = self.flight.as_ref().map_or(self.at, |f| f.path.d);
        let mut sum = self.flight.as_ref().map_or(0.0, |f| f.takes - f.done) + self.trace.as_ref().map_or(0.0, |t| t.2 - t.3);
        for l in &self.todo {
            match l {
                Leg::Fly { to, .. } => {
                    sum += self.time_for(from, *to);
                    from = *to;
                }
                Leg::Trace { takes, strokes, .. } => {
                    sum += takes;
                    from = strokes.last().map_or(from, |s| (s.at(1.0).0[0], s.at(1.0).0[1]));
                }
            }
        }
        sum
    }

    /// Leaves the orb, if it is still inside.
    pub fn leave(&mut self, nest: Spot) {
        if !self.is_out() {
            self.at = nest;
            self.speed = (0.0, 260.0);
            self.heading = REST;
            self.out.snap(0.0);
            self.out.to = 1.0;
        }
    }

    /// Flies to a spot. A new order replaces what was planned, in mid-air if needed.
    pub fn go(&mut self, to: Spot, then: Landing) -> f32 {
        self.left.extend(self.trace.take().map(|t| t.1));
        self.left.extend(self.todo.drain(..).filter_map(|l| if let Leg::Trace { mark, .. } = l { Some(mark) } else { None }));
        self.typing = false;
        self.take_off(to, then);
        self.flight.as_ref().map_or(0.0, |f| f.takes)
    }

    /// Marks it was called away from since the last question.
    pub fn left_undone(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.left)
    }

    /// The orb may still be moving while the glider comes home.
    pub fn follow_home(&mut self, nest: Spot) {
        if let Some(f) = &mut self.flight
            && f.then == Landing::Home
        {
            let (dx, dy) = (nest.0 - f.path.d.0, nest.1 - f.path.d.1);
            f.path.c = (f.path.c.0 + dx, f.path.c.1 + dy);
            f.path.d = nest;
        }
    }

    /// Draws something, after whatever is planned already.
    pub fn draw(&mut self, strokes: Vec<Stroke>, mark: u32) {
        let Some(first) = strokes.first() else { return };
        let (p, _) = first.at(0.0);
        let long: f32 = strokes.iter().map(Stroke::length).sum();
        let takes = (0.20 + long / 2300.0).clamp(0.26, 0.85) * self.pace;
        self.typing = false;
        self.todo.push_back(Leg::Fly { to: (p[0], p[1]), then: Landing::Rest });
        self.todo.push_back(Leg::Trace { strokes, mark, takes });
        if self.flight.is_none() && self.trace.is_none() {
            self.next();
        }
    }

    /// Flies somewhere once everything planned is done.
    pub fn then_go(&mut self, to: Spot) {
        if self.flight.is_none() && self.trace.is_none() && self.todo.is_empty() {
            self.go(to, Landing::Rest);
        } else {
            self.then_rest_at(to);
        }
    }

    /// Moves aside after drawing, so it does not cover what it drew.
    pub fn then_rest_at(&mut self, to: Spot) {
        self.todo.push_back(Leg::Fly { to, then: Landing::Rest });
    }

    /// Nothing planned and nothing under way.
    pub fn is_free(&self) -> bool {
        self.flight.is_none() && self.trace.is_none() && self.todo.is_empty()
    }

    /// Holds the pen of a drawing at this spot for one frame.
    pub fn hold(&mut self, at: Spot) {
        self.at = at;
        self.held = true;
    }

    /// Turns into a text beam that follows the letters. `None` = back to paper.
    pub fn write_at(&mut self, caret: Option<Rect>) {
        match caret {
            Some(r) => {
                let goal = [r.x, r.center().1, r.h];
                for (s, g) in self.caret.iter_mut().zip(goal) {
                    if !self.typing {
                        s.snap(g);
                    }
                    s.to = g;
                }
                self.typing = true;
                self.at = (r.x, r.center().1);
            }
            None => self.typing = false,
        }
    }

    fn take_off(&mut self, to: Spot, then: Landing) {
        let from = self.at;
        let takes = self.time_for(from, to);
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        let far = dx.hypot(dy);
        let ahead = if far > 1.0 { (dx / far, dy / far) } else { (0.0, 0.0) };
        // A gentle bow to one side, the same side for the same direction.
        let side = if dx >= 0.0 { -1.0 } else { 1.0 };
        let bow = (far * 0.17).min(120.0) * side;
        let normal = (-ahead.1 * bow, ahead.0 * bow);
        let quick = self.speed.0.hypot(self.speed.1);
        let b = if quick > 40.0 {
            // Already moving: keep going that way first, then turn.
            let reach = (takes / 3.0).min(far * 0.6 / quick.max(1.0));
            (from.0 + self.speed.0 * reach + normal.0 * 0.4, from.1 + self.speed.1 * reach + normal.1 * 0.4)
        } else {
            (from.0 + dx * 0.28 + normal.0, from.1 + dy * 0.28 + normal.1)
        };
        let c = (to.0 - dx * 0.26 + normal.0 * 0.75, to.1 - dy * 0.26 + normal.1 * 0.75);
        self.out.to = 1.0;
        self.flight = Some(Flight { path: Path { a: from, b, c, d: to }, takes, done: 0.0, far, then });
    }

    fn next(&mut self) {
        match self.todo.pop_front() {
            Some(Leg::Fly { to, then }) => self.take_off(to, then),
            Some(Leg::Trace { strokes, mark, takes }) => self.trace = Some((strokes, mark, takes, 0.0)),
            None => {}
        }
    }

    /// Moves on by one frame. Returns what happened and whether anything still moves.
    pub fn step(&mut self, dt: f32) -> (Vec<News>, bool) {
        self.time += dt;
        let before = self.at;
        let mut news = Vec::new();
        let mut want = REST;
        if let Some(f) = &mut self.flight {
            f.done += dt;
            let t = (f.done / f.takes).min(1.0);
            // Starts briskly and lands softly.
            let q = 1.0 - (1.0 - t).powf(1.22);
            let s = q * q * q * (10.0 + q * (-15.0 + 6.0 * q));
            self.at = f.path.at(s);
            let long = (f.far / 90.0).min(1.0);
            let tilt = long * (1.0 - smooth(0.70, 0.99, t));
            want = REST + turn(REST, f.path.towards(s)).clamp(-TILT, TILT) * tilt;
            self.height = (s * PI).sin() * (f.far / 420.0).min(1.0);
            if t >= 1.0 {
                let then = f.then;
                self.at = f.path.d;
                self.flight = None;
                self.land(then);
                news.push(News::Landed(then));
                self.next();
            }
        } else if let Some((strokes, mark, takes, done)) = &mut self.trace {
            *done += dt;
            let t = (*done / *takes).min(1.0);
            let part = t * t * (3.0 - 2.0 * t) * 0.6 + t * 0.4;
            news.push(News::Drawing { mark: *mark, part });
            let total: f32 = strokes.iter().map(Stroke::length).sum();
            let mut left = part * total;
            for (n, s) in strokes.iter().enumerate() {
                if left <= s.length() || n + 1 == strokes.len() {
                    let (p, dir) = s.at(left / s.length().max(1e-3));
                    self.at = (p[0], p[1]);
                    // Like a pen in a hand: it leans with the line, just a little.
                    want = REST + turn(REST, dir).sin() * 0.16;
                    break;
                }
                left -= s.length();
            }
            self.height = 0.12;
            if t >= 1.0 {
                self.trace = None;
                self.next();
            }
        } else {
            self.height *= 1.0 - (dt * 9.0).min(1.0);
            if std::mem::take(&mut self.held) {
                self.height = 0.12;
            }
        }
        self.turn_to(want, dt);
        if dt > 0.0 {
            self.speed = ((self.at.0 - before.0) / dt, (self.at.1 - before.1) / dt);
        }
        (news, self.settle(dt))
    }

    fn turn_to(&mut self, want: f32, dt: f32) {
        self.heading += turn(self.heading, want) * (1.0 - (-dt * 17.0).exp());
    }

    fn land(&mut self, how: Landing) {
        match how {
            Landing::Rest => {}
            Landing::Press => self.press(0.0),
            Landing::Twice => {
                self.press(0.0);
                self.press(-0.13);
            }
            Landing::Home => self.out.to = 0.0,
        }
    }

    fn press(&mut self, age: f32) {
        self.dip.v = -9.0;
        self.ripples.push((self.at, age));
    }

    fn settle(&mut self, dt: f32) -> bool {
        self.beam.to = self.typing as u8 as f32;
        let mut moving = self.flight.is_some() || self.trace.is_some();
        for s in [&mut self.out, &mut self.dip, &mut self.beam] {
            moving |= s.step(dt);
        }
        for s in &mut self.caret {
            moving |= s.step(dt);
        }
        for r in &mut self.ripples {
            r.1 += dt;
        }
        self.ripples.retain(|r| r.1 < RIPPLE);
        moving || !self.ripples.is_empty()
    }

    fn pose(&self) -> Pose {
        let grown = self.out.x.clamp(0.0, 1.2);
        let size = SIZE * (0.80 + 0.20 * grown) * (1.0 + 0.06 * self.height) * (1.0 + 0.16 * self.dip.x);
        Pose { nose: self.at, size: size * (1.0 - 0.75 * self.beam.x.clamp(0.0, 1.0)), heading: self.heading }
    }

    pub fn paint(&self, c: &mut Canvas) {
        for (at, age) in &self.ripples {
            if *age >= 0.0 {
                ripple(c, *at, age / RIPPLE);
            }
        }
        let show = self.out.x.clamp(0.0, 1.0);
        let beam = self.beam.x.clamp(0.0, 1.0);
        if show > 0.02 && beam < 0.98 {
            c.save();
            c.fade(show * (1.0 - beam));
            self.pose().draw_pointer(c, self.height);
            c.restore();
        }
        if beam > 0.02 {
            let tall = self.caret[2].x * (0.35 + 0.65 * beam);
            let r = Rect::new(self.caret[0].x - 1.4, self.caret[1].x - tall * 0.5, 2.8, tall);
            c.save();
            c.fade(show * beam);
            c.shadow(r, 1.4, 5.0, OWN.a(0.75), false);
            c.round(r.grow(1.2), 2.6, Color::WHITE.a(0.95));
            c.round(r, 1.4, OWN);
            c.restore();
        }
    }

}

/// A ring that runs outward where something was pressed.
fn ripple(c: &mut Canvas, at: Spot, t: f32) {
    let grow = ease_out(t);
    let r = 4.0 + 21.0 * grow;
    let fade = (1.0 - t).powf(1.4);
    let area = Rect::new(at.0 - r, at.1 - r, r * 2.0, r * 2.0);
    c.round(area, r, OWN.a(0.26 * fade));
    let wide = 2.6 - 1.5 * grow;
    c.ring(area.grow(0.9), r + 0.9, wide + 1.8, Color::WHITE.a(0.75 * fade));
    c.ring(area, r, wide, OWN.a(fade));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(g: &mut Glider, seconds: f32) -> Vec<News> {
        let mut all = Vec::new();
        for _ in 0..(seconds * 120.0) as usize {
            all.extend(g.step(1.0 / 120.0).0);
        }
        all
    }

    #[test]
    fn lands_exactly_and_on_time() {
        let mut g = Glider::default();
        g.leave((600.0, 34.0));
        let takes = g.go((1312.5, 777.25), Landing::Press);
        assert!((0.3..0.8).contains(&takes), "{takes}");
        assert!(run(&mut g, takes - 0.05).is_empty());
        assert_eq!(run(&mut g, 0.1), [News::Landed(Landing::Press)]);
        assert_eq!(g.nose(), (1312.5, 777.25));
        run(&mut g, 1.0);
        assert!(turn(g.heading, REST).abs() < 0.06, "points like a pointer again");
    }

    #[test]
    fn a_new_order_in_mid_air_never_jumps() {
        let mut g = Glider::default();
        g.leave((100.0, 100.0));
        g.go((900.0, 500.0), Landing::Rest);
        run(&mut g, 0.25);
        let mut last = g.nose();
        g.go((200.0, 800.0), Landing::Rest);
        for _ in 0..120 {
            g.step(1.0 / 120.0);
            let now = g.nose();
            assert!((now.0 - last.0).hypot(now.1 - last.1) < 64.0, "jumped from {last:?} to {now:?}");
            last = now;
        }
        assert_eq!(last, (200.0, 800.0));
    }

    #[test]
    fn draws_after_flying_to_the_start() {
        let mut g = Glider::default();
        g.leave((100.0, 100.0));
        g.draw(crate::ink::underline(Rect::new(300.0, 300.0, 200.0, 20.0), 2.0), 7);
        let total = g.busy_for();
        let news = run(&mut g, total + 0.05);
        let parts: Vec<f32> = news.iter().filter_map(|n| if let News::Drawing { mark: 7, part } = n { Some(*part) } else { None }).collect();
        assert!(parts.len() > 20 && parts.windows(2).all(|w| w[1] >= w[0]));
        assert_eq!(parts.last(), Some(&1.0));
        assert!(!run(&mut g, 2.0).iter().any(|n| matches!(n, News::Drawing { .. })));
        assert!(!g.step(0.016).1, "rests without costing anything");
    }
}
