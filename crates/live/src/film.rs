//! What a hidden test would have shown on the screen, photographed once a second into the folder in `GLIDER_FILM`.
//! A drawing that was only right in a test program has fooled us once. This is the real thing: the same sheets, the
//! same letters, the same order. Never in normal use, because a window that is shown can be looked at.

use std::path::PathBuf;

use anyhow::{Context, Result};
use glider_core::{Area, Screen};
use glider_ui::Canvas;

use crate::kit::Kit;

pub struct Film {
    to: PathBuf,
    next: f64,
    /// The last picture. The same one again is not kept.
    last: Vec<u8>,
}

impl Film {
    pub fn open(hidden: bool) -> Option<Film> {
        let to = PathBuf::from(std::env::var_os("GLIDER_FILM").filter(|_| hidden)?);
        std::fs::create_dir_all(&to).ok()?;
        Some(Film { to, next: 0.0, last: Vec::new() })
    }

    pub fn wait(&self, now: f64) -> f64 {
        (self.next - now).max(0.0)
    }

    pub fn shoot(&mut self, kit: &mut Kit, screen: &Screen, layers: &[(&Canvas, Area)], now: f64) -> Result<()> {
        if now < self.next {
            return Ok(());
        }
        self.next = now + 1.0;
        let (w, h) = (screen.area.w as u32, screen.area.h as u32);
        let mut px = [150u8, 140, 128, 255].repeat((w * h) as usize);
        for (c, a) in layers {
            // Each layer is a window of its own, and Windows lays them over each other.
            let (lw, lh) = (a.w.max(1) as u32, a.h.max(1) as u32);
            let own = kit.gpu.snapshot(lw, lh, c, None, now as f32)?;
            let (left, top) = (a.x - screen.area.x, a.y - screen.area.y);
            for (n, s) in own.chunks_exact(4).enumerate().filter(|(_, s)| s[3] > 0) {
                let (x, y) = (left + (n as u32 % lw) as i32, top + (n as u32 / lw) as i32);
                if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 {
                    continue;
                }
                let at = ((y as u32 * w + x as u32) * 4) as usize;
                for i in 0..3 {
                    px[at + i] = (u32::from(s[i]) + u32::from(px[at + i]) * (255 - u32::from(s[3])) / 255).min(255) as u8;
                }
            }
        }
        if px == self.last {
            return Ok(());
        }
        self.last.clone_from(&px);
        let to = self.to.join(format!("{now:07.1}.png"));
        std::thread::spawn(move || {
            px.chunks_exact_mut(4).for_each(|p| {
                p.swap(0, 2);
                p[3] = 255;
            });
            let size = tiny_skia::IntSize::from_wh(w, h).context("size")?;
            tiny_skia::Pixmap::from_vec(px, size).context("size")?.save_png(to).map_err(anyhow::Error::from)
        });
        Ok(())
    }
}
