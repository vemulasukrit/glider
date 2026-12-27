//! Skywriting: lines the glider draws on the screen. They look drawn by hand
//! because they are a little uneven, and always the same for the same place.

use std::f32::consts::TAU;

use glider_ui::{Canvas, Color, Rect};

/// One pull of the pen: x, y and half the line's width at every point.
#[derive(Clone, Debug, Default)]
pub struct Stroke {
    pub pts: Vec<[f32; 3]>,
    /// Distance from the start at every point.
    along: Vec<f32>,
}

impl Stroke {
    fn new(pts: Vec<[f32; 3]>) -> Stroke {
        let mut along = Vec::with_capacity(pts.len());
        let mut sum = 0.0;
        for (n, p) in pts.iter().enumerate() {
            if n > 0 {
                sum += (p[0] - pts[n - 1][0]).hypot(p[1] - pts[n - 1][1]);
            }
            along.push(sum);
        }
        Stroke { pts, along }
    }

    pub fn length(&self) -> f32 {
        self.along.last().copied().unwrap_or(0.0)
    }

    /// Place and direction of the pen after a part of the line, 0 to 1.
    pub fn at(&self, part: f32) -> ([f32; 3], f32) {
        if self.pts.len() < 2 {
            return (self.pts.first().copied().unwrap_or_default(), 0.0);
        }
        let want = self.length() * part.clamp(0.0, 1.0);
        let n = self.along.partition_point(|a| *a < want).clamp(1, self.pts.len() - 1);
        let (a, b) = (self.pts[n - 1], self.pts[n]);
        let step = (self.along[n] - self.along[n - 1]).max(1e-4);
        let f = ((want - self.along[n - 1]) / step).clamp(0.0, 1.0);
        let mid = [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f, a[2] + (b[2] - a[2]) * f];
        (mid, (b[1] - a[1]).atan2(b[0] - a[0]))
    }

    /// The points between two parts of the line.
    fn cut(&self, from: f32, to: f32) -> Vec<[f32; 3]> {
        if to <= from {
            return Vec::new();
        }
        let len = self.length();
        let mut out = vec![self.at(from).0];
        for (p, a) in self.pts.iter().zip(&self.along) {
            if *a > from * len + 0.01 && *a < to * len - 0.01 {
                out.push(*p);
            }
        }
        out.push(self.at(to).0);
        out
    }
}

/// Small numbers that look random but only depend on the place.
struct Hand(f32);

impl Hand {
    fn new(a: Rect) -> Hand {
        Hand((a.x * 12.989 + a.y * 78.233 + a.w * 37.719 + a.h * 9.151).sin().abs() * TAU)
    }
    fn wave(&self, t: f32, speed: f32, shift: f32) -> f32 {
        (t * speed + self.0 * shift).sin()
    }
}

/// Thin where the pen comes down and lifts off.
fn taper(t: f32, start: f32, end: f32) -> f32 {
    let a = (t / start.max(1e-3)).clamp(0.0, 1.0);
    let b = ((1.0 - t) / end.max(1e-3)).clamp(0.0, 1.0);
    0.35 + 0.65 * (a * (2.0 - a)).min(b * (2.0 - b))
}

/// A loop around something: round for small things, box-like for wide ones. The
/// end runs a little past the start, the way people circle things.
pub fn around(area: Rect, width: f32) -> Vec<Stroke> {
    let hand = Hand::new(area);
    let (cx, cy) = area.center();
    let aspect = (area.w / area.h.max(1.0)).max(area.h / area.w.max(1.0));
    // 2 = ellipse, higher = squarer.
    let square = 2.0 + ((aspect - 1.4) * 0.9).clamp(0.0, 1.7) + (area.w.min(area.h) / 220.0).min(1.0);
    let room = 5.0 + area.w.min(area.h).min(80.0) * 0.10;
    // A loop that hugs the corners has to be larger than the box it holds.
    let reach = 2f32.powf(1.0 / square);
    let (rx, ry) = ((area.w * 0.5) * reach.min(1.24) + room, (area.h * 0.5) * reach + room * 0.8);
    let turns = TAU * 1.055;
    let count = 64;
    let pts = (0..=count)
        .map(|n| {
            let t = n as f32 / count as f32;
            let a = -1.92 + t * turns;
            let (s, c) = a.sin_cos();
            let bend = |v: f32| v.signum() * v.abs().powf(2.0 / square);
            let uneven = 1.0 + 0.011 * hand.wave(a, 2.0, 1.0) + 0.007 * hand.wave(a, 3.0, 2.3) + 0.030 * (t - 0.12);
            let press = 0.88 + 0.16 * hand.wave(a, 1.0, 0.7);
            [cx + bend(c) * rx * uneven, cy + bend(s) * ry * uneven, width * press * taper(t, 0.06, 0.10)]
        })
        .collect();
    vec![Stroke::new(pts)]
}

pub fn underline(area: Rect, width: f32) -> Vec<Stroke> {
    let hand = Hand::new(area);
    let (x0, x1, y) = (area.x - 3.0, area.right() + 4.0, area.bottom() + 4.0);
    let count = 18;
    let pts = (0..=count)
        .map(|n| {
            let t = n as f32 / count as f32;
            let bow = -(t * std::f32::consts::PI).sin() * (area.w * 0.012).min(3.0);
            let y = y + bow + 0.9 * hand.wave(t, 5.0, 1.0);
            [x0 + (x1 - x0) * t, y, width * (0.95 + 0.14 * hand.wave(t, 4.0, 2.0)) * taper(t, 0.10, 0.22)]
        })
        .collect();
    vec![Stroke::new(pts)]
}

/// A broad see-through pen, one pull for every line of text.
pub fn highlight(area: Rect) -> Vec<Stroke> {
    let rows = (area.h / 30.0).round().max(1.0) as usize;
    let tall = area.h / rows as f32;
    (0..rows)
        .map(|r| {
            let y = area.y + tall * (r as f32 + 0.5);
            let pts = (0..=6)
                .map(|n| {
                    let t = n as f32 / 6.0;
                    [area.x - 1.0 + (area.w + 2.0) * t, y + (t - 0.5) * 0.8, tall * 0.5 + 1.0 + 0.3 * (t * 7.0 + r as f32).sin()]
                })
                .collect();
            Stroke::new(pts)
        })
        .collect()
}

/// A bowed arrow. The head is drawn last, as two quick strokes.
pub fn arrow(from: (f32, f32), to: (f32, f32), width: f32) -> Vec<Stroke> {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let len = dx.hypot(dy).max(1.0);
    let (nx, ny) = (-dy / len, dx / len);
    let side = if dx * dy >= 0.0 { 1.0 } else { -1.0 };
    let bow = (len * 0.20).min(46.0) * side;
    let mid = (from.0 + dx * 0.5 + nx * bow, from.1 + dy * 0.5 + ny * bow);
    let count = 26;
    let shaft: Vec<[f32; 3]> = (0..=count)
        .map(|n| {
            let t = n as f32 / count as f32;
            let u = 1.0 - t;
            let x = u * u * from.0 + 2.0 * u * t * mid.0 + t * t * to.0;
            let y = u * u * from.1 + 2.0 * u * t * mid.1 + t * t * to.1;
            [x, y, width * (0.72 + 0.34 * t) * taper(t, 0.16, 0.001)]
        })
        .collect();
    let end = (to.1 - mid.1).atan2(to.0 - mid.0);
    let wing = (len * 0.16).clamp(9.0, 17.0);
    let mut out = vec![Stroke::new(shaft)];
    for turn in [-0.55f32, 0.62] {
        let a = end + std::f32::consts::PI + turn;
        let tip = (to.0 + a.cos() * wing, to.1 + a.sin() * wing);
        let pts = (0..=5)
            .map(|n| {
                let t = n as f32 / 5.0;
                [to.0 + (tip.0 - to.0) * t, to.1 + (tip.1 - to.1) * t, width * 1.06 * (1.0 - 0.45 * t)]
            })
            .collect();
        out.push(Stroke::new(pts));
    }
    out
}

/// Colours of a line: the ink, and the edge that keeps it visible on any page.
#[derive(Clone, Copy, Debug)]
pub struct Pen {
    pub ink: Color,
    /// The colour the line melts into and back out of.
    pub glow: Color,
    pub edge: Color,
    pub edge_width: f32,
}

impl Pen {
    pub fn of(ink: Color) -> Pen {
        let edge = if ink.luma() > 0.62 { Color::BLACK.a(0.55) } else { Color::WHITE.a(0.92) };
        // Its own orange melts into honey, blues into a lighter sky; others get a little paler.
        let glow = if ink == glider_ui::theme::OWN {
            ink.mix(Color::hex(0xFFC24A), 0.80)
        } else if ink.0[2] > ink.0[0] + 0.2 {
            ink.mix(Color::hex(0x35C4FF), 0.70)
        } else {
            ink.mix(Color::WHITE, 0.22)
        };
        Pen { ink, glow, edge, edge_width: 1.35 }
    }
}

/// Paints the part of the strokes between two moments of drawing, 0 to 1 over
/// all of them together.
pub fn paint(c: &mut Canvas, strokes: &[Stroke], from: f32, to: f32, pen: Pen) {
    let total: f32 = strokes.iter().map(Stroke::length).sum();
    let mut pieces: Vec<Vec<[f32; 4]>> = Vec::new();
    let mut done = Vec::new();
    let mut before = 0.0;
    for s in strokes {
        let len = s.length().max(1e-3);
        let (a, b) = ((from * total - before) / len, (to * total - before) / len);
        before += len;
        let pts = s.cut(a.clamp(0.0, 1.0), b.clamp(0.0, 1.0));
        // Short pieces: each one only covers a small part of the screen, so even a
        // very large loop stays cheap to paint.
        let mut n = 0;
        while n + 1 < pts.len() {
            let last = (n + 4).min(pts.len() - 1);
            let share = (before - len + a.max(0.0) * len + (b.min(1.0) - a.max(0.0)) * len * n as f32 / pts.len() as f32) / total.max(1.0);
            done.push(share);
            pieces.push(pts[n..=last].iter().map(|p| [p[0], p[1], p[2], 1.0]).collect());
            n = last;
        }
    }
    if pen.edge.0[3] > 0.0 {
        for p in &pieces {
            let wide: Vec<[f32; 4]> = p.iter().map(|q| [q[0], q[1], q[2] + pen.edge_width, 1.0]).collect();
            c.ink(&wide, pen.edge, None, None);
        }
    }
    for (p, share) in pieces.iter().zip(done) {
        let light = 0.5 - 0.5 * (share * TAU * 1.5).cos();
        c.ink(p, pen.ink.mix(pen.glow, light), None, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_loop_really_goes_around() {
        for area in [Rect::new(100.0, 100.0, 40.0, 40.0), Rect::new(10.0, 700.0, 420.0, 34.0), Rect::new(300.0, 80.0, 60.0, 500.0)] {
            let s = &around(area, 2.0)[0];
            for corner in [(area.x, area.y), (area.right(), area.y), (area.x, area.bottom()), (area.right(), area.bottom())] {
                // Every corner of the target lies inside the loop.
                let mut inside = false;
                for w in s.pts.windows(2) {
                    let (a, b) = (w[0], w[1]);
                    if (a[1] > corner.1) != (b[1] > corner.1)
                        && corner.0 < (b[0] - a[0]) * (corner.1 - a[1]) / (b[1] - a[1]) + a[0]
                    {
                        inside = !inside;
                    }
                }
                let near = s.pts.iter().any(|p| (p[0] - corner.0).hypot(p[1] - corner.1) < 3.0);
                assert!(inside || near, "{area:?} corner {corner:?}");
            }
        }
    }

    #[test]
    fn the_pen_moves_from_start_to_end() {
        let s = &underline(Rect::new(10.0, 10.0, 200.0, 20.0), 2.0)[0];
        assert!(s.at(0.0).0[0] < 10.0 && s.at(1.0).0[0] > 210.0);
        assert!((s.at(0.5).0[0] - 110.0).abs() < 4.0);
        assert!(s.cut(0.25, 0.75).len() > 5 && s.cut(0.5, 0.5).is_empty());
    }

    #[test]
    fn the_same_place_gives_the_same_line() {
        let a = Rect::new(33.0, 44.0, 120.0, 40.0);
        assert_eq!(around(a, 2.0)[0].pts, around(a, 2.0)[0].pts);
    }
}
