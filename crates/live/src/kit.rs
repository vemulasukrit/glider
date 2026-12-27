//! What every view needs to draw itself, and when it wants to.

use std::time::{Duration, Instant};

use anyhow::Result;
use glider_core::Area;
use glider_eyes::ScreenEyes;
use glider_screens::orb::Beat;
use glider_shell::{Kind, Pane, Waker};
use glider_ui::{Canvas, Fonts, Gpu, Rect, Ui};

use crate::glass::Look;

pub struct Kit {
    pub gpu: Gpu,
    /// Everybody shares one set of letters on the graphics card.
    pub fonts: Fonts,
    pub eyes: ScreenEyes,
    pub waker: Waker,
    pub start: Instant,
    /// Tests bring their own time: seconds since the start, moved on by one picture a turn.
    pub pretend: Option<f64>,
    /// Never bring a window up. For tests on a PC that somebody uses.
    pub hidden: bool,
    /// Screenshots and screen shares may see Glider. Then its glass cannot look behind
    /// itself, because it would see itself.
    pub recorded: bool,
}

impl Kit {
    pub fn now(&self) -> f64 {
        self.pretend.unwrap_or_else(|| self.start.elapsed().as_secs_f64())
    }

    pub fn pane(&self, kind: Kind, area: Area, title: &str) -> Result<Pane> {
        Pane::new(&self.gpu, kind, area, title, self.recorded)
    }

    pub fn show(&self, p: &mut Pane, yes: bool) {
        match yes && !self.hidden {
            true => p.show(),
            false => p.hide(),
        }
    }

    pub fn look(&self, area: Area) -> Option<Look> {
        if self.recorded || self.hidden {
            return None;
        }
        // Without it the glass is drawn as plain light glass, which is fine.
        Look::new(&self.eyes, &self.gpu, area, self.waker.clone()).ok()
    }

    /// Lets one view write with the shared letters.
    pub fn write<M: Clone + 'static, R>(&mut self, ui: impl Fn(&mut R) -> &mut Ui<M>, who: &mut R, draw: impl FnOnce(&mut R) -> Beat) -> Beat {
        std::mem::swap(&mut self.fonts, &mut ui(who).fonts);
        let beat = draw(who);
        std::mem::swap(&mut self.fonts, &mut ui(who).fonts);
        self.gpu.upload_glyphs(&mut self.fonts);
        beat
    }

    pub fn draw(&mut self, pane: &mut Pane, c: &Canvas, look: Option<&Look>) -> Result<()> {
        let time = self.now() as f32;
        let corner = (pane.area().x, pane.area().y);
        // The copy is made with our own device, so it cannot be borrowed while drawing.
        let behind = look.and_then(|l| l.behind(&self.gpu, corner));
        pane.draw(&mut self.gpu, c, behind, time)
    }
}

/// When a view was drawn last and when it wants to be drawn again.
pub struct Due {
    pub beat: Beat,
    pub dirty: bool,
    /// What lies behind the glass has moved.
    pub fresh: bool,
    last: f64,
}

/// "Slow" things drift. This many pictures a second are enough for them.
const SLOW: f64 = 1.0 / 14.0;
/// The glass follows a page that is scrolled behind it, or a film. More than this nobody would see.
const BEHIND: f64 = 1.0 / 30.0;

impl Default for Due {
    fn default() -> Due {
        Due { beat: Beat::Still, dirty: true, fresh: false, last: 0.0 }
    }
}

impl Due {
    pub fn is_now(&self, now: f64) -> bool {
        self.dirty || self.fresh && now - self.last >= BEHIND - 0.004 || match self.beat {
            Beat::Full => true,
            Beat::Slow => now - self.last >= SLOW - 0.004,
            Beat::Still => false,
        }
    }

    /// Seconds since the last picture. After a rest, things start calmly instead of jumping.
    pub fn step(&mut self, now: f64) -> f32 {
        let gone = (now - self.last) as f32;
        self.last = now;
        self.dirty = false;
        self.fresh = false;
        if gone > 0.25 { 1.0 / 60.0 } else { gone.clamp(0.001, 0.05) }
    }

    pub fn next(&self, now: f64) -> Option<Duration> {
        match (self.dirty, self.beat) {
            (true, _) | (_, Beat::Full) => Some(Duration::ZERO),
            _ if self.fresh => Some(Duration::from_secs_f64((self.last + BEHIND - now).clamp(0.001, BEHIND))),
            (_, Beat::Slow) => Some(Duration::from_secs_f64((self.last + SLOW - now).clamp(0.001, SLOW))),
            _ => None,
        }
    }
}

pub fn sooner(a: Option<Duration>, b: Option<Duration>) -> Option<Duration> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// Units of a layer to desktop pixels.
pub fn to_desktop(r: Rect, corner: (i32, i32), k: f32) -> Area {
    let (x, y) = ((r.x * k).floor() as i32, (r.y * k).floor() as i32);
    Area::new(corner.0 + x, corner.1 + y, (r.right() * k).ceil() as i32 - x, (r.bottom() * k).ceil() as i32 - y)
}

/// Desktop pixels to units of a layer.
pub fn to_units(a: Area, corner: (i32, i32), k: f32) -> Rect {
    Rect::new((a.x - corner.0) as f32 / k, (a.y - corner.1) as f32 / k, a.w as f32 / k, a.h as f32 / k)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_go_there_and_back_on_a_screen_to_the_left() {
        let a = Area::new(-1200, 340, 125, 50);
        let r = to_units(a, (-1920, 0), 1.25);
        assert_eq!(to_desktop(r, (-1920, 0), 1.25), a);
    }

    #[test]
    fn a_resting_view_is_never_drawn() {
        let mut d = Due::default();
        assert!(d.is_now(5.0));
        d.step(5.0);
        assert!(!d.is_now(500.0) && d.next(500.0).is_none());
        d.beat = Beat::Slow;
        assert!(!d.is_now(5.01) && d.is_now(5.08));
        assert_eq!(d.step(900.0), 1.0 / 60.0, "no jump after a long rest");
    }
}
