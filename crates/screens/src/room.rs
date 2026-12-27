//! Where on a screen there is room for words. It knows three things: how much there is to see at every spot, where the
//! controls are, and what must never be covered. Everything is counted on a net of small squares, so that looking at
//! some ten thousand places takes less than a millisecond.

use glider_ui::Rect;

type Spot = (f32, f32);

/// One square of the net, in units.
pub const CELL: f32 = 8.0;
/// What stays free at the edge of the screen.
const EDGE: f32 = 12.0;
/// How far words keep away from other things.
const AIR: f32 = 7.0;

/// How much there is to see in every square of a screen, 0 to 255: nothing on plain paper, much on words.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ground {
    pub wide: usize,
    pub tall: usize,
    pub busy: Vec<u8>,
}

impl Ground {
    /// Looks at a picture of the screen in grey. `cell` is one square of the net in its dots.
    pub fn of(px: &[u8], (w, h): (usize, usize), cell: f32) -> Ground {
        let (wide, tall) = ((w as f32 / cell).ceil() as usize, (h as f32 / cell).ceil() as usize);
        let mut span = vec![(255u8, 0u8); wide * tall];
        let column: Vec<usize> = (0..w).step_by(2).map(|x| ((x as f32 / cell) as usize).min(wide - 1)).collect();
        // Every second line and dot is enough: letters are thicker than that.
        for y in (0..h).step_by(2) {
            let row = &mut span[((y as f32 / cell) as usize).min(tall - 1) * wide..][..wide];
            for (light, &n) in px[y * w..][..w].iter().step_by(2).zip(&column) {
                let (low, high) = &mut row[n];
                (*low, *high) = ((*low).min(*light), (*high).max(*light));
            }
        }
        // A soft change of light is no thing to look at. A thin line is, a little.
        let busy = span.into_iter().map(|(low, high)| (high.saturating_sub(low).saturating_sub(10) as u32 * 2).min(255) as u8).collect();
        Ground { wide, tall, busy }
    }

    /// Is it much the same as before? Then nobody has to look for a better place.
    pub fn is_like(&self, other: &Ground) -> bool {
        let is_other = |(a, b): (&u8, &u8)| a.abs_diff(*b) > 60;
        self.wide == other.wide && self.busy.len() == other.busy.len() && self.busy.iter().zip(&other.busy).filter(|p| is_other(*p)).count() * 100 < self.busy.len()
    }
}

/// Sums over the net: any rectangle is counted with four look-ups.
struct Sums {
    wide: usize,
    tall: usize,
    all: Vec<f32>,
}

impl Sums {
    fn new(wide: usize, tall: usize, at: impl Fn(usize, usize) -> f32) -> Sums {
        let mut all = vec![0.0; (wide + 1) * (tall + 1)];
        for y in 0..tall {
            let mut line = 0.0;
            for x in 0..wide {
                line += at(x, y);
                all[(y + 1) * (wide + 1) + x + 1] = all[y * (wide + 1) + x + 1] + line;
            }
        }
        Sums { wide, tall, all }
    }

    fn under(&self, r: Rect) -> f32 {
        let x = |v: f32| ((v / CELL).max(0.0) as usize).min(self.wide);
        let y = |v: f32| ((v / CELL).max(0.0) as usize).min(self.tall);
        let (l, t) = (x(r.x), y(r.y));
        let (r, b) = (x(r.right() + CELL - 0.01), y(r.bottom() + CELL - 0.01));
        let at = |x: usize, y: usize| self.all[y * (self.wide + 1) + x];
        at(r, b) - at(l, b) - at(r, t) + at(l, t)
    }
}

/// Everything that decides where words may go.
pub struct Room {
    /// The part of the screen that may be used, in units.
    work: Rect,
    sight: Sums,
    never: Sums,
    mouse: Option<Spot>,
}

/// A place, and what it costs. Less is better; from [`BAD`] on, something is covered that must not be.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub at: Rect,
    pub cost: f32,
}

pub const BAD: f32 = 1.0e6;

impl Room {
    /// `controls` may be covered if there is no other way, `never` may not.
    pub fn new(work: Rect, ground: Option<&Ground>, controls: &[Rect], never: &[Rect], mouse: Option<Spot>) -> Room {
        let (wide, tall) = ((work.right() / CELL).ceil() as usize, (work.bottom() / CELL).ceil() as usize);
        let mut sight = vec![0.0f32; wide * tall];
        if let Some(g) = ground {
            for y in 0..tall.min(g.tall) {
                for x in 0..wide.min(g.wide) {
                    sight[y * wide + x] = g.busy[y * g.wide + x] as f32 / 255.0;
                }
            }
        }
        let each = |list: &[Rect], by: f32, mut mark: Box<dyn FnMut(usize) + '_>| {
            for r in list {
                let r = r.grow(by).intersect(work);
                let (r_, b) = ((r.right() / CELL).ceil() as usize, (r.bottom() / CELL).ceil() as usize);
                for y in (r.y / CELL) as usize..b.min(tall) {
                    for x in (r.x / CELL) as usize..r_.min(wide) {
                        mark(y * wide + x);
                    }
                }
            }
        };
        each(controls, 2.0, Box::new(|n| sight[n] = sight[n].max(1.6)));
        let mut hard = vec![0.0f32; wide * tall];
        each(never, AIR, Box::new(|n| hard[n] = 1.0));
        Room {
            work: work.grow(-EDGE),
            sight: Sums::new(wide, tall, |x, y| sight[y * wide + x]),
            never: Sums::new(wide, tall, |x, y| hard[y * wide + x]),
            mouse,
        }
    }

    pub fn work(&self) -> Rect {
        self.work
    }

    /// What it costs to lie here, whatever it is about.
    pub fn cost(&self, r: Rect) -> f32 {
        let inside = r.intersect(self.work);
        let out = (r.w * r.h - inside.w * inside.h).max(0.0);
        let mut cost = self.sight.under(r) * 10.0;
        if out > 1.0 {
            cost += BAD + out;
        }
        let hard = self.never.under(r);
        if hard > 0.0 {
            cost += BAD + hard * 1000.0;
        }
        if self.mouse.is_some_and(|(x, y)| r.grow(14.0).contains(x, y)) {
            cost += 400.0;
        }
        cost
    }

    /// The best place for something of this size. `near` is what it should not be far from.
    pub fn best(&self, (w, h): Spot, near: Spot) -> Place {
        let mut best = Place { at: Rect::new(self.work.x, self.work.y, w, h), cost: f32::MAX };
        let steps = |room: f32| ((room.max(0.0) / (CELL * 2.0)).ceil() as usize).max(1);
        let (free_x, free_y) = ((self.work.w - w).max(0.0), (self.work.h - h).max(0.0));
        let (nx, ny) = (steps(free_x), steps(free_y));
        for iy in 0..=ny {
            for ix in 0..=nx {
                let r = Rect::new(self.work.x + free_x * ix as f32 / nx as f32, self.work.y + free_y * iy as f32 / ny as f32, w, h);
                let (cx, cy) = r.center();
                let cost = self.cost(r) + (cx - near.0).hypot(cy - near.1) * 0.12;
                if cost < best.cost {
                    best = Place { at: r, cost };
                }
            }
        }
        best
    }

    /// The best place beside a thing: close to it, never on it.
    pub fn beside(&self, (w, h): Spot, about: Rect, apart: f32) -> Place {
        let (cx, cy) = about.center();
        let mut best = Place { at: Rect::new(self.work.x, self.work.y, w, h), cost: f32::MAX };
        for (ring, more) in [0.0, 22.0, 54.0, 100.0, 170.0, 270.0, 400.0].into_iter().enumerate() {
            let apart = apart + more;
            for n in 0..36 {
                let shift = [0.0f32, -0.25, 0.25, -0.5, 0.5, -0.75, 0.75, -1.0, 1.0][n / 4];
                // Along the side, until it is only just beside it.
                let (along_x, along_y) = (shift * (w + about.w) * 0.5, shift * (h + about.h) * 0.5);
                let r = match n % 4 {
                    0 => Rect::new(about.right() + apart, cy - h * 0.5 + along_y, w, h),
                    1 => Rect::new(cx - w * 0.5 + along_x, about.bottom() + apart, w, h),
                    2 => Rect::new(about.x - apart - w, cy - h * 0.5 + along_y, w, h),
                    _ => Rect::new(cx - w * 0.5 + along_x, about.y - apart - h, w, h),
                };
                let mut cost = self.cost(r) + shift.abs() * 60.0 + (n % 4) as f32 * 6.0 + more * 1.6 + ring as f32 * 30.0;
                let on = r.intersect(about);
                if on.w * on.h > 1.0 {
                    cost += BAD + on.w * on.h;
                }
                if cost < best.cost {
                    best = Place { at: r, cost };
                }
            }
        }
        if best.cost < BAD {
            return best;
        }
        // All is full around it. Then anywhere on the screen, as near as it gets.
        let all = self.best((w, h), (cx, cy));
        let on = all.at.intersect(about);
        if on.w * on.h <= 1.0 && all.cost < best.cost { all } else { Place { at: self.inside(best.at), ..best } }
    }

    pub fn inside(&self, r: Rect) -> Rect {
        let x = r.x.min(self.work.right() - r.w).max(self.work.x);
        let y = r.y.min(self.work.bottom() - r.h).max(self.work.y);
        Rect { x, y, ..r }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORK: Rect = Rect::new(0.0, 0.0, 1200.0, 720.0);

    fn is_apart(a: Rect, b: Rect) -> bool {
        let i = a.intersect(b);
        i.w * i.h < 0.1
    }

    /// Words everywhere but in this part.
    fn page(free: Rect) -> Ground {
        let (wide, tall) = (150, 90);
        let busy = (0..wide * tall).map(|n| if free.contains((n % wide) as f32 * CELL + 4.0, (n / wide) as f32 * CELL + 4.0) { 0 } else { 200 }).collect();
        Ground { wide, tall, busy }
    }

    #[test]
    fn words_go_where_nothing_is_to_be_seen() {
        let free = Rect::new(800.0, 300.0, 380.0, 300.0);
        let room = Room::new(WORK, Some(&page(free)), &[], &[], None);
        let p = room.best((300.0, 200.0), (100.0, 100.0));
        assert!(p.at.intersect(free) == p.at && p.cost < 200.0, "{p:?}");
        // A button lies in the free part.
        let button = Rect::new(900.0, 320.0, 90.0, 30.0);
        let room = Room::new(WORK, Some(&page(free)), &[button], &[], None);
        let p = room.best((300.0, 200.0), (100.0, 100.0));
        assert!(is_apart(p.at, button) && p.at.intersect(free) == p.at, "{p:?}");
    }

    #[test]
    fn what_must_stay_in_sight_does_even_on_a_full_screen() {
        let ground = page(Rect::default());
        let never = [Rect::new(500.0, 0.0, 200.0, 90.0), Rect::new(0.0, 300.0, 1200.0, 60.0)];
        let room = Room::new(WORK, Some(&ground), &[], &never, None);
        let p = room.best((400.0, 260.0), (600.0, 40.0));
        assert!(p.cost < BAD && never.iter().all(|n| is_apart(p.at, *n)), "{p:?}");
    }

    #[test]
    fn a_note_is_beside_its_thing_on_the_screen_and_not_on_it() {
        for about in [Rect::new(4.0, 4.0, 90.0, 26.0), Rect::new(1130.0, 690.0, 60.0, 26.0), Rect::new(500.0, 300.0, 160.0, 30.0), Rect::new(300.0, 0.0, 600.0, 500.0)] {
            let p = Room::new(WORK, None, &[], &[], None).beside((260.0, 60.0), about, 14.0);
            assert!(p.cost < BAD && is_apart(p.at, about), "{about:?} {p:?}");
        }
        // Two notes for two things that lie close together.
        let (a, b) = (Rect::new(500.0, 300.0, 90.0, 24.0), Rect::new(500.0, 330.0, 90.0, 24.0));
        let one = Room::new(WORK, None, &[], &[b], None).beside((200.0, 60.0), a, 14.0);
        let two = Room::new(WORK, None, &[], &[a, one.at], None).beside((200.0, 60.0), b, 14.0);
        assert!(two.cost < BAD && is_apart(two.at, one.at), "{one:?} {two:?}");
    }
}
