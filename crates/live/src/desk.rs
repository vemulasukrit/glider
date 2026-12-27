//! One see-through sheet over a screen: the pointer, ink, drawings and bubbles.

use anyhow::Result;
use glider_core::{Area, Screen};
use glider_screens::stage::Stage;
use glider_shell::{Kind, Pane};
use glider_ui::Canvas;

use crate::glass::Look;
use crate::kit::{Due, Kit, to_desktop};

/// Edge of the small piece of desktop behind the pointer that its glass bends, in units.
const AROUND: f32 = 120.0;
/// Most X buttons at once: the mouse is only ever over a few things.
const CROSSES: usize = 3;

pub struct Sheet {
    pub screen: Screen,
    pub stage: Stage,
    pub due: Due,
    /// Made when there is something to show and given back after a while, because it is as
    /// large as the screen.
    panes: Option<Panes>,
    empty_since: Option<f64>,
    canvas: Canvas,
}

struct Panes {
    ink: Pane,
    crosses: Vec<Pane>,
    look: Option<Look>,
}

impl Sheet {
    /// `n` counts the screens.
    pub fn new(screen: Screen, n: usize) -> Sheet {
        let (w, h) = (screen.area.w as f32 / screen.scale, screen.area.h as f32 / screen.scale);
        let stage = Stage::new(w, h).numbered_from(n as u32 * 1_000_000);
        Sheet { canvas: Canvas::new(screen.scale), screen, stage, due: Due::default(), panes: None, empty_since: None }
    }

    fn corner(&self) -> (i32, i32) {
        (self.screen.area.x, self.screen.area.y)
    }

    pub fn is_empty(&self) -> bool {
        self.stage.is_empty() && !self.stage.glider.is_out() && !self.stage.has_rim()
    }

    pub fn owns(&self, pane: isize) -> bool {
        self.panes.as_ref().is_some_and(|p| p.crosses.iter().any(|c| c.id() == pane))
    }
    /// A press on an X, in desktop pixels.
    pub fn press(&mut self, x: f32, y: f32) {
        let (cx, cy) = self.corner();
        self.stage.click((x - cx as f32) / self.screen.scale, (y - cy as f32) / self.screen.scale);
        self.due.dirty = true;
    }
    pub fn corner_of(&self, pane: isize) -> Option<Area> {
        self.panes.as_ref()?.crosses.iter().find(|c| c.id() == pane).map(Pane::area)
    }

    /// The user's own mouse, so that the X can show up next to what it is over.
    pub fn mouse(&mut self, x: i32, y: i32) {
        let k = self.screen.scale;
        let here = self.screen.area.contains(glider_core::Point::new(x, y));
        let before = self.stage.areas().len();
        let near = self.stage.point(here.then(|| ((x - self.screen.area.x) as f32 / k, (y - self.screen.area.y) as f32 / k)));
        self.due.dirty |= near || before > 0;
    }

    /// The windows or the graphics device are gone.
    pub fn remake(&mut self) {
        self.panes = None;
        self.stage.again();
        self.due = Due::default();
    }

    pub fn frame(&mut self, kit: &mut Kit, now: f64) -> Result<()> {
        if self.is_empty() && self.panes.is_none() {
            // Still counts as a frame, so that a wake-up starts calmly.
            self.due.step(now);
            self.due.beat = glider_screens::orb::Beat::Still;
            return Ok(());
        }
        let dt = self.due.step(now);
        self.canvas.clear(self.screen.scale);
        let canvas = &mut self.canvas;
        self.due.beat = kit.write(|s: &mut Stage| &mut s.ui, &mut self.stage, |s| s.frame(canvas, dt));
        self.stage.upload(&mut kit.gpu)?;
        let corner = self.corner();
        let k = self.screen.scale;
        let (nx, ny) = self.stage.glider.nose();
        let size = (AROUND * k) as i32;
        let around = Area::new(corner.0 + (nx * k) as i32 - size / 2, corner.1 + (ny * k) as i32 - size / 2, size, size);
        if self.panes.is_none() {
            self.panes = Some(Panes { ink: kit.pane(Kind::Ink, self.screen.area, "Glider")?, crosses: Vec::new(), look: kit.look(around) });
        }
        let Some(p) = &mut self.panes else { return Ok(()) };
        let out = self.stage.glider.is_out();
        if let Some(l) = &p.look {
            l.pause(!out);
            if out {
                l.follow(around);
            }
        }
        kit.draw(&mut p.ink, &self.canvas, p.look.as_ref().filter(|_| out))?;
        let some = !self.stage.is_empty() || out || self.stage.has_rim();
        kit.show(&mut p.ink, some);
        let spots = self.stage.areas();
        while p.crosses.len() < spots.len().min(CROSSES) {
            p.crosses.push(kit.pane(Kind::Float, Area::new(corner.0, corner.1, 1, 1), "Glider")?);
        }
        for (n, c) in p.crosses.iter_mut().enumerate() {
            if let Some(r) = spots.get(n) {
                c.place(to_desktop(*r, corner, k))?;
            }
            kit.show(c, n < spots.len());
        }
        Ok(())
    }

    /// Gives the memory back when the sheet was empty for a while.
    pub fn tidy(&mut self, now: f64) {
        if !self.is_empty() || self.panes.is_none() {
            self.empty_since = None;
        } else if now - *self.empty_since.get_or_insert(now) > 20.0 {
            self.panes = None;
            self.empty_since = None;
        }
    }
    pub fn wants_tidying(&self) -> bool {
        self.panes.is_some() && self.is_empty()
    }

    pub fn raise(&self) {
        if let Some(p) = &self.panes {
            p.ink.raise();
            p.crosses.iter().filter(|c| c.is_shown()).for_each(Pane::raise);
        }
    }
    pub fn canvas(&self) -> &Canvas {
        &self.canvas
    }
}
