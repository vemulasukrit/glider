//! Copying the screen the old way. Slower, and nobody says what changed, but it always works.

use std::ffi::c_void;

use glider_core::Area;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D11::D3D11_BOX;
use windows::Win32::Graphics::Gdi::*;

use crate::card::{COLOURS, Card, Sheet};
use crate::port::{Fresh, Trouble};

pub(crate) struct Copier {
    area: Area,
    /// Ordinary memory that Windows can draw into, `area.w` by `area.h`.
    memory: HDC,
    bitmap: HBITMAP,
    before: HGDIOBJ,
    pixels: *const u8,
    sheet: Sheet,
}

impl Copier {
    pub fn new(card: &Card, area: Area) -> anyhow::Result<Copier> {
        let sheet = Sheet::new(card, area.w as u32, area.h as u32, COLOURS)?;
        let about = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: area.w,
                biHeight: -area.h, // negative means that the top row comes first
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels: *mut c_void = std::ptr::null_mut();
        unsafe {
            let bitmap = CreateDIBSection(None, &about, DIB_RGB_COLORS, &mut pixels, None, 0)?;
            let memory = CreateCompatibleDC(None);
            let before = SelectObject(memory, bitmap.into());
            Ok(Copier { area, memory, bitmap, before, pixels: pixels.cast(), sheet })
        }
    }

    /// Copies these parts of the screen.
    pub fn copy(&mut self, card: &Card, parts: &[RECT]) -> Result<Fresh, Trouble> {
        self.bring(parts)?;
        for part in parts {
            self.send(card, part);
        }
        Ok(Fresh { texture: self.sheet.texture.clone(), turn: 0, parts: parts.to_vec() })
    }

    fn bring(&self, parts: &[RECT]) -> windows::core::Result<()> {
        unsafe {
            let screen = GetDC(None);
            let copied = parts.iter().try_for_each(|p| {
                let (x, y) = (self.area.x + p.left, self.area.y + p.top);
                let (w, h) = (p.right - p.left, p.bottom - p.top);
                BitBlt(self.memory, p.left, p.top, w, h, Some(screen), x, y, SRCCOPY)
            });
            ReleaseDC(None, screen);
            // Windows may still be working on it. The pixels are only ours after this.
            let _ = GdiFlush();
            copied
        }
    }

    fn send(&self, card: &Card, part: &RECT) {
        let row = self.area.w as usize * 4;
        let start = part.top as usize * row + part.left as usize * 4;
        let place = D3D11_BOX {
            left: part.left as u32,
            top: part.top as u32,
            front: 0,
            right: part.right as u32,
            bottom: part.bottom as u32,
            back: 1,
        };
        // Safety: the callers only ask for parts inside the screen, and the memory holds all of it.
        unsafe {
            let from = self.pixels.add(start).cast();
            card.context.UpdateSubresource(&self.sheet.texture, 0, Some(&place), from, row as u32, 0);
        }
    }
}

impl Drop for Copier {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.memory, self.before);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.memory);
        }
    }
}
