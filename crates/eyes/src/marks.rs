//! Finding out which pixels are different between two images, on the graphics card.

use std::time::Duration;

use anyhow::Result;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D11::{ID3D11PixelShader, ID3D11ShaderResourceView};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R32_UINT;

use crate::card::{Card, Numbers, Pass, Sheet, Tray};
use crate::grid::CELL;
use crate::still::bounds;

/// Compares images and remembers the answer until it is read.
pub(crate) struct Marker {
    compare: ID3D11PixelShader,
    /// One number per cell, see the shader `compare`.
    marks: Sheet,
    tray: Tray,
}

impl Marker {
    /// For images up to `w` by `h`. The shader is made once per device, because that is slow.
    pub fn new(card: &Card, compare: &ID3D11PixelShader, w: i32, h: i32) -> Result<Marker> {
        let (across, down) = (w.unsigned_abs().div_ceil(CELL as u32), h.unsigned_abs().div_ceil(CELL as u32));
        Ok(Marker {
            compare: compare.clone(),
            marks: Sheet::new(card, across, down, DXGI_FORMAT_R32_UINT)?,
            tray: Tray::new(card, across, down, DXGI_FORMAT_R32_UINT)?,
        })
    }

    /// Compares two images of `w` by `h` in these cells. `now` may lie turned in memory.
    pub fn compare(
        &self,
        card: &Card,
        before: &ID3D11ShaderResourceView,
        (now, turn): (&ID3D11ShaderResourceView, u32),
        (w, h): (i32, i32),
        cells: &[RECT],
    ) {
        card.draw(&Pass {
            shader: &self.compare,
            source: before,
            newer: Some(now),
            target: &self.marks.target,
            parts: cells,
            numbers: Numbers { last: [w - 1, h - 1], turn, ..Numbers::default() },
        });
        self.tray.fill(card, &self.marks.texture, bounds(cells));
    }

    /// Sends the work off, for those who want to [`Marker::wait`] for it.
    pub fn send(&self, card: &Card) -> Result<()> {
        self.tray.send(card)
    }

    pub fn wait(&self, limit: Duration) -> bool {
        self.tray.wait(limit)
    }

    /// The boxes, at most one per cell, in which pixels are different. `cells` must be the same
    /// that were compared.
    pub fn read(&self, card: &Card, cells: &[RECT]) -> Result<Vec<RECT>> {
        let around = bounds(cells);
        let across = (around.right - around.left) as usize;
        let down = (around.bottom - around.top) as usize;
        let mut marks = Vec::with_capacity(across * down);
        self.tray.read(card, across * 4, down, |_, row| {
            marks.extend(row.as_chunks::<4>().0.iter().map(|m| u32::from_le_bytes(*m)));
        })?;
        let mut changed = Vec::new();
        for part in cells {
            for y in part.top..part.bottom {
                for x in part.left..part.right {
                    let at = (y - around.top) as usize * across + (x - around.left) as usize;
                    // Taken out, because parts may overlap.
                    if let Some(mark) = marks.get_mut(at) {
                        changed.extend(changed_box(x, y, std::mem::take(mark)));
                    }
                }
            }
        }
        Ok(changed)
    }
}

/// Reads what the shader `compare` wrote about the cell in column `x` and row `y`.
fn changed_box(x: i32, y: i32, mark: u32) -> Option<RECT> {
    let part = |shift: u32| (mark >> shift & 15) as i32;
    (mark != 0).then(|| RECT {
        left: x * CELL + part(0),
        top: y * CELL + part(4),
        right: x * CELL + part(8) + 1,
        bottom: y * CELL + part(12) + 1,
    })
}

/// The cells that a box of pixels touches.
pub(crate) fn cells_of(p: &RECT) -> RECT {
    let up = |v: i32| (v + CELL - 1) / CELL;
    RECT { left: p.left / CELL, top: p.top / CELL, right: up(p.right), bottom: up(p.bottom) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::card::COMPARE;
    use crate::card::tests::{painted, soft_card};

    #[test]
    fn leftovers_outside_of_the_images_do_not_count() {
        // Textures are used again for smaller images, and then hold old pixels beyond the edge.
        let card = soft_card();
        let (w, h) = (35, 21);
        let image = |rest: u8| painted(&card, 64, 48, move |x, y| if x < w && y < h { [1, 2, 3] } else { [rest; 3] });
        let marker = Marker::new(&card, &card.shader(COMPARE).unwrap(), w, h).unwrap();
        let cells = [cells_of(&RECT { left: 0, top: 0, right: w, bottom: h })];
        marker.compare(&card, &image(50).view, (&image(99).view, 0), (w, h), &cells);
        assert!(marker.read(&card, &cells).unwrap().is_empty());
    }

    #[test]
    fn boxes_are_rounded_outwards_to_cells() {
        let rect = |left, top, right, bottom| RECT { left, top, right, bottom };
        assert_eq!(cells_of(&rect(15, 16, 17, 32)), rect(0, 1, 2, 2));
    }
}
