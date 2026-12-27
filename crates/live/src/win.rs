//! The main window on the real screen.

use anyhow::Result;
use glider_core::{Area, Screen};
use glider_screens::window::{Facts, SIZE, Tap, Window};
use glider_shell::{Kind, Pane};
use glider_ui::{Canvas, Event, Rect, Reply};

use crate::kit::{Due, Kit};
use crate::prefs::Own;

pub struct WinView {
    /// There is no window, whatever asks for it.
    never: bool,
    pub win: Window,
    pub due: Due,
    pub shown: bool,
    pane: Pane,
    canvas: Canvas,
    dpi: f32,
    minimised: bool,
}

/// The last place, if enough of it is still on a screen; else the middle of `s`.
fn place(own: &Own, s: &Screen, all: &[Screen]) -> Area {
    if let Some([x, y, w, h]) = own.window {
        let a = Area::new(x, y, w, h);
        let seen = all.iter().map(|s| s.work.intersect(a)).any(|i| i.w > 200 && i.h > 120);
        if seen && w > 300 && h > 200 {
            return a;
        }
    }
    let (w, h) = (((SIZE.0 * s.scale) as i32).min(s.work.w - 40), ((SIZE.1 * s.scale) as i32).min(s.work.h - 40));
    Area::new(s.work.x + (s.work.w - w) / 2, s.work.y + (s.work.h - h) / 2, w, h)
}

impl WinView {
    pub fn new(kit: &Kit, own: &Own, s: &Screen, all: &[Screen], never: bool) -> Result<WinView> {
        let pane = kit.pane(Kind::Window, place(own, s, all), "Glider")?;
        Ok(WinView { never, win: Window::new(), due: Due::default(), shown: false, dpi: pane.scale(), pane, canvas: Canvas::new(s.scale), minimised: false })
    }

    pub fn remake(&mut self, kit: &Kit) -> Result<()> {
        let area = self.pane.area();
        self.pane = kit.pane(Kind::Window, area, "Glider")?;
        self.dpi = self.pane.scale();
        self.due = Due::default();
        kit.show(&mut self.pane, self.shown);
        Ok(())
    }

    pub fn id(&self) -> isize {
        self.pane.id()
    }
    pub fn area(&self) -> Area {
        self.pane.area()
    }
    pub fn canvas(&self) -> &Canvas {
        &self.canvas
    }

    /// Positions arrive in units of the screen; larger text makes our own units larger.
    pub fn event(&mut self, e: Event, zoom: f32) -> Reply<Tap> {
        self.due.dirty = true;
        let k = 1.0 / zoom;
        let e = match e {
            Event::Move { x, y } => Event::Move { x: x * k, y: y * k },
            Event::Down { x, y, clicks, shift } => {
                if self.win.ui.is_grip(x * k, y * k) {
                    if clicks == 2 { self.pane.maximise() } else { self.pane.drag() }
                    return Reply::default();
                }
                Event::Down { x: x * k, y: y * k, clicks, shift }
            }
            Event::Up { x, y } => Event::Up { x: x * k, y: y * k },
            Event::Alt { x, y } => Event::Alt { x: x * k, y: y * k },
            Event::Wheel { x, y, dy } => Event::Wheel { x: x * k, y: y * k, dy: dy * k },
            other => other,
        };
        self.win.event(e)
    }

    pub fn open(&mut self, kit: &Kit) {
        if self.never {
            return;
        }
        self.shown = true;
        self.due.dirty = true;
        kit.show(&mut self.pane, true);
        if !kit.hidden {
            self.pane.take_focus();
        }
    }
    pub fn close(&mut self, kit: &Kit) {
        self.shown = false;
        kit.show(&mut self.pane, false);
    }
    pub fn minimise(&self) {
        self.pane.minimise();
    }
    pub fn maximise(&self) {
        self.pane.maximise();
    }
    pub fn set_minimised(&mut self, yes: bool) {
        self.minimised = yes;
        self.due.dirty |= !yes;
    }
    pub fn moved(&mut self, a: Area) -> Result<()> {
        if a.w > 0 && a.h > 0 {
            self.due.dirty |= (a.w, a.h) != (self.pane.area().w, self.pane.area().h);
            self.pane.follow(a)?;
        }
        Ok(())
    }
    pub fn rescaled(&mut self, k: f32, a: Area) -> Result<()> {
        self.dpi = k;
        self.due.dirty = true;
        self.pane.place(a)
    }
    /// Nobody sees it, so nothing is drawn.
    pub fn is_away(&self) -> bool {
        !self.shown || self.minimised
    }
    pub fn set_recorded(&self, yes: bool) {
        self.pane.set_recorded(yes);
    }

    pub fn frame(&mut self, kit: &mut Kit, f: &Facts, zoom: f32, now: f64) -> Result<()> {
        let dt = self.due.step(now);
        let k = self.dpi * zoom;
        self.canvas.clear(k);
        let a = self.pane.area();
        let all = Rect::new(0.0, 0.0, a.w as f32 / k, a.h as f32 / k);
        let canvas = &mut self.canvas;
        self.due.beat = kit.write(|w: &mut Window| &mut w.ui, &mut self.win, |w| w.frame(f, all, canvas, dt));
        kit.draw(&mut self.pane, &self.canvas, None)
    }

    /// Pixels of a unit.
    pub fn pixels(&self, zoom: f32) -> f32 {
        self.dpi * zoom
    }

    /// The caret in pixels of the window, for the lists of language keyboards.
    pub fn caret(&self, zoom: f32) -> Rect {
        let (r, k) = (self.win.ui.caret_area(), self.dpi * zoom);
        Rect::new(r.x * k, r.y * k, r.w * k, r.h * k)
    }
}
