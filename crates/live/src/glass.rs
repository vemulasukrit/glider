//! What our glass bends: a small live copy of the desktop behind it.

use std::time::Duration;

use anyhow::Result;
use glider_core::Area;
use glider_eyes::{Backdrop, Glass, ScreenEyes};
use glider_shell::Waker;
use glider_ui::{Behind, Gpu, Sheet};

pub struct Look {
    drop: Backdrop,
    glass: Glass,
    /// Our own copy with its softer versions, so nobody waits for the lock while drawing.
    sheet: Sheet,
}

impl Look {
    pub fn new(eyes: &ScreenEyes, gpu: &Gpu, area: Area, waker: Waker) -> Result<Look> {
        let drop = eyes.backdrop(area, std::sync::Arc::new(move || waker.wake()))?;
        let glass = drop.open(&gpu.dev)?;
        let (w, h) = drop.size();
        Ok(Look { glass, sheet: gpu.sheet(w, h, true)?, drop })
    }

    /// Follows the thing it is behind.
    pub fn follow(&self, area: Area) {
        if self.drop.area() != area {
            self.drop.move_to(area);
        }
    }
    pub fn pause(&self, yes: bool) {
        self.drop.pause(yes);
    }

    /// The newest pixels for a layer whose corner is at `corner`. None until there are any.
    pub fn behind(&self, gpu: &Gpu, corner: (i32, i32)) -> Option<Behind<'_>> {
        let from = self.drop.shows()?;
        let copied = self.glass.read(Duration::from_millis(2), |tex| unsafe {
            gpu.ctx.CopySubresourceRegion(&self.sheet.tex, 0, 0, 0, 0, tex, 0, None);
        });
        if matches!(copied, Ok(Some(()))) {
            gpu.refresh_mips(&self.sheet);
        }
        Some(Behind { sheet: &self.sheet, x: (corner.0 - from.x) as f32, y: (corner.1 - from.y) as f32 })
    }
}
