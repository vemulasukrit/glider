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
/// Notes are glass too. The piece behind them grows in such steps, so that it is not made anew for every word.
const STEP: i32 = 256;
/// How far beside itself a note bends and blurs, in units.
const BESIDE: f32 = 36.0;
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

/// A piece of the screen that holds `needs`, with some room to grow.
fn room_for(needs: Area, screen: Area) -> Area {
    let up = |n: i32, most: i32| (((n + STEP - 1) / STEP) * STEP).min(most.max(n));
    let (w, h) = (up(needs.w, screen.w), up(needs.h, screen.h));
    Area::new(needs.x - (w - needs.w) / 2, needs.y - (h - needs.h) / 2, w, h)
}

impl Sheet {
    /// `n` counts the screens.
    pub fn new(screen: Screen, n: usize) -> Sheet {
        let (w, h) = (screen.area.w as f32 / screen.scale, screen.area.h as f32 / screen.scale);
        let work = crate::kit::to_units(screen.work, (screen.area.x, screen.area.y), screen.scale);
        let stage = Stage::new(w, h).numbered_from(n as u32 * 1_000_000).works_in(work);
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
        let out = self.stage.glider.is_out();
        let notes = self.stage.glass().map(|r| to_desktop(r.grow(BESIDE), corner, k).intersect(self.screen.area)).filter(|a| a.w > 0 && a.h > 0);
        let needs = match (notes, out) {
            (Some(n), true) => Some(n.union(around)),
            (Some(n), false) => Some(n),
            (None, true) => Some(around),
            (None, false) => None,
        };
        if self.panes.is_none() {
            let look = kit.look(needs.map_or(around, |n| room_for(n, self.screen.area)));
            self.panes = Some(Panes { ink: kit.pane(Kind::Ink, self.screen.area, "Glider")?, crosses: Vec::new(), look });
        }
        let Some(p) = &mut self.panes else { return Ok(()) };
        if let (Some(l), Some(needs)) = (&p.look, needs) {
            let has = l.area();
            if needs.w > has.w || needs.h > has.h {
                p.look = kit.look(room_for(needs, self.screen.area));
            } else if needs.intersect(has) != needs {
                l.follow(Area::new(needs.x - (has.w - needs.w) / 2, needs.y - (has.h - needs.h) / 2, has.w, has.h));
            }
        }
        if let Some(l) = &p.look {
            l.pause(needs.is_none());
        }
        kit.draw(&mut p.ink, &self.canvas, p.look.as_ref().filter(|_| needs.is_some()))?;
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

    /// Notices that the desktop has moved behind a note or the pointer.
    pub fn look_behind(&mut self) {
        self.due.fresh = !self.is_empty() && self.panes.as_ref().and_then(|p| p.look.as_ref()).is_some_and(Look::has_news);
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The true way of the pixels: the desktop is copied, and a note in glass is drawn over the copy. No window is shown.
    /// `GLIDER_LOOK` is a folder for a photo of it.
    #[test]
    #[ignore = "reads the real screen"]
    fn a_note_bends_the_real_desktop() {
        let pump = glider_shell::Pump::new().unwrap();
        let eyes = glider_eyes::ScreenEyes::start(Default::default()).unwrap();
        let mut gpu = glider_ui::Gpu::new().unwrap();
        let screen = glider_core::Eyes::screens(&eyes).into_iter().find(|s| s.main).unwrap();
        let mut sheet = Sheet::new(screen.clone(), 0);
        let on = glider_core::act::Target::At(glider_core::Point { x: 0, y: 0 });
        sheet.stage.show(&glider_core::face::Show::Say { text: "This note is made of glass".into(), near: Some(on) }, Some(glider_ui::Rect::new(300.0, 300.0, 40.0, 40.0)));
        for _ in 0..240 {
            sheet.canvas.clear(screen.scale);
            sheet.stage.frame(&mut sheet.canvas, 1.0 / 60.0);
        }
        let note = to_desktop(sheet.stage.glass().unwrap().grow(BESIDE), sheet.corner(), screen.scale).intersect(screen.area);
        let look = Look::new(&eyes, &gpu, room_for(note, screen.area), pump.waker()).unwrap();
        let began = std::time::Instant::now();
        while look.behind(&gpu, sheet.corner()).is_none() || began.elapsed().as_millis() < 300 {
            assert!(began.elapsed().as_secs() < 5, "no pixels came");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let (w, h) = (screen.area.w as u32, screen.area.h as u32);
        sheet.stage.upload(&mut gpu).unwrap();
        gpu.upload_glyphs(&mut sheet.stage.ui.fonts);
        let glass = gpu.snapshot(w, h, &sheet.canvas, look.behind(&gpu, sheet.corner()), 0.0).unwrap();
        let plain = gpu.snapshot(w, h, &sheet.canvas, None, 0.0).unwrap();
        if let Some(to) = std::env::var_os("GLIDER_LOOK") {
            let row = |y: i32| ((y * w as i32 + note.x) * 4) as usize;
            let cut: Vec<u8> = (note.y..note.bottom()).flat_map(|y| glass[row(y)..row(y) + note.w as usize * 4].chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], 255])).collect();
            let size = tiny_skia::IntSize::from_wh(note.w as u32, note.h as u32).unwrap();
            tiny_skia::Pixmap::from_vec(cut, size).unwrap().save_png(std::path::PathBuf::from(to).join("live-note.png")).unwrap();
        }
        let differ = glass.iter().zip(&plain).filter(|(a, b)| a.abs_diff(**b) > 3).count();
        assert!(differ > 2000, "the glass shows nothing of the desktop: {differ}");
    }
}
