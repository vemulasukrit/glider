//! Our own upright copy of a whole screen, and finding out what really changed on it.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use anyhow::{Result, bail};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D11::{ID3D11PixelShader, ID3D11ShaderResourceView};

use crate::card::{COMPARE, Card, Handle, Numbers, PLACE, Pass, Sheet, Turns};
use crate::marks::{Marker, cells_of};
use crate::port::Fresh;

/// Nobody keeps a still for longer than this unless the graphics card hangs.
const STUCK: Duration = Duration::from_secs(1);

/// With more boxes than this, one big one is faster.
const MANY: usize = 48;

/// The image of a screen. Written by the device that reads the screen, read by the one that
/// makes pictures.
pub(crate) struct Still {
    /// Tells one still from all others, also after it is gone.
    pub id: u64,
    pub w: i32,
    pub h: i32,
    /// The graphics card it is on, and the device that made it.
    pub luid: i64,
    pub card: u64,
    pub handle: Handle,
    sheet: Sheet,
    turns: Turns,
}

impl Still {
    pub fn new(card: &Card, w: i32, h: i32) -> Result<Still> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let (sheet, handle) = Sheet::shared(card, w as u32, h as u32)?;
        let turns = Turns::of(&sheet.texture)?;
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        Ok(Still { id, w, h, luid: card.luid, card: card.id, handle, sheet, turns })
    }
}

/// Keeps a still up to date.
pub(crate) struct Keeper {
    /// The device it was made for.
    pub card: u64,
    place: ID3D11PixelShader,
    marker: Marker,
}

impl Keeper {
    /// For screens up to `w` by `h`.
    pub fn new(card: &Card, w: i32, h: i32) -> Result<Keeper> {
        Ok(Keeper { card: card.id, place: card.shader(PLACE)?, marker: Marker::new(card, &card.shader(COMPARE)?, w, h)? })
    }

    /// Copies the changed parts of a new image into the still.
    ///
    /// Windows calls everything changed that was drawn again, even if it looks the same. For the
    /// parts in `exact` this finds out: it returns the boxes, at most one per cell, in which
    /// pixels are really different now.
    pub fn take_in(&self, card: &Card, still: &Still, fresh: &Fresh, exact: &[RECT]) -> Result<Vec<RECT>> {
        let image = card.view(&fresh.texture)?;
        let cells: Vec<RECT> = tidy(exact, still.w, still.h).iter().map(cells_of).collect();
        {
            let Some(_turn) = still.turns.take(STUCK)? else { bail!("the graphics card does not answer") };
            if !cells.is_empty() {
                self.marker.compare(card, &still.sheet.view, (&image, fresh.turn), (still.w, still.h), &cells);
            }
            self.copy(card, still, &image, fresh);
        }
        if cells.is_empty() { Ok(Vec::new()) } else { self.marker.read(card, &cells) }
    }

    fn copy(&self, card: &Card, still: &Still, image: &ID3D11ShaderResourceView, fresh: &Fresh) {
        let parts = tidy(&fresh.parts, still.w, still.h);
        if fresh.turn == 0 {
            for p in &parts {
                card.copy(&fresh.texture, *p, &still.sheet.texture, p.left as u32, p.top as u32);
            }
        } else if !parts.is_empty() {
            card.draw(&Pass {
                shader: &self.place,
                source: image,
                newer: None,
                target: &still.sheet.target,
                parts: &parts,
                numbers: Numbers { last: [still.w - 1, still.h - 1], turn: fresh.turn, ..Numbers::default() },
            });
        }
    }
}

/// Leaves out what is outside of the screen or empty, and makes one box of very many.
fn tidy(parts: &[RECT], w: i32, h: i32) -> Vec<RECT> {
    let inside: Vec<RECT> = parts.iter().map(|p| clip(p, w, h)).filter(|p| !empty(p)).collect();
    if inside.len() > MANY { vec![bounds(&inside)] } else { inside }
}

pub(crate) fn empty(p: &RECT) -> bool {
    p.left >= p.right || p.top >= p.bottom
}

pub(crate) fn clip(p: &RECT, w: i32, h: i32) -> RECT {
    RECT { left: p.left.max(0), top: p.top.max(0), right: p.right.min(w), bottom: p.bottom.min(h) }
}

pub(crate) fn overlap(a: &RECT, b: &RECT) -> RECT {
    RECT { left: a.left.max(b.left), top: a.top.max(b.top), right: a.right.min(b.right), bottom: a.bottom.min(b.bottom) }
}

/// Leaves out changes that lie completely inside of an ignored area.
pub(crate) fn drop_ignored(changed: &mut Vec<RECT>, ignored: &[RECT]) {
    changed.retain(|c| !ignored.iter().any(|i| overlap(c, i) == *c));
}

pub(crate) fn touch(a: &RECT, b: &RECT) -> bool {
    a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
}

pub(crate) fn bounds(parts: &[RECT]) -> RECT {
    let all = |f: fn(&RECT) -> i32| parts.iter().map(f);
    RECT {
        left: all(|p| p.left).min().unwrap_or(0),
        top: all(|p| p.top).min().unwrap_or(0),
        right: all(|p| p.right).max().unwrap_or(0),
        bottom: all(|p| p.bottom).max().unwrap_or(0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::card::tests::{painted, pixels, soft_card};
    use crate::port::whole;

    const W: i32 = 70;
    const H: i32 = 50;

    fn colour(x: i32, y: i32) -> [u8; 3] {
        [x as u8, y as u8, 9]
    }

    /// What a card without any turning stores for an upright image.
    fn stored(card: &Card, turn: u32, upright: impl Fn(i32, i32) -> [u8; 3]) -> Sheet {
        let (w, h) = (W as u32, H as u32);
        match turn {
            1 => painted(card, h, w, |x, y| upright(W - 1 - y, x)),
            2 => painted(card, w, h, |x, y| upright(W - 1 - x, H - 1 - y)),
            3 => painted(card, h, w, |x, y| upright(y, H - 1 - x)),
            _ => painted(card, w, h, upright),
        }
    }

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT { left, top, right, bottom }
    }

    fn content(card: &Card, still: &Still) -> Vec<[u8; 3]> {
        let _turn = still.turns.take(STUCK).unwrap().unwrap();
        pixels(card, &still.sheet.texture)
    }

    #[test]
    fn finds_exactly_the_pixels_that_changed() {
        let card = soft_card();
        for turn in 0..4 {
            let still = Still::new(&card, W, H).unwrap();
            let keeper = Keeper::new(&card, W, H).unwrap();
            let show = |image: &Sheet, parts: Vec<RECT>, exact: &[RECT]| {
                let fresh = Fresh { texture: image.texture.clone(), turn, parts };
                keeper.take_in(&card, &still, &fresh, exact).unwrap()
            };
            let all = whole(W, H);
            assert!(show(&stored(&card, turn, colour), vec![all], &[]).is_empty(), "nobody asked to compare");
            assert!(show(&stored(&card, turn, colour), vec![all], &[all]).is_empty(), "drawn again, looks the same");

            // Two pixels in one cell, one in the last, only partly visible cell.
            let changed = |x: i32, y: i32| match (x, y) {
                (17, 3) | (20, 9) | (69, 49) => [255, 255, 255],
                _ => colour(x, y),
            };
            let found = show(&stored(&card, turn, changed), vec![all, all], &[all, rect(16, 0, 40, 40)]);
            assert_eq!(found, [rect(17, 3, 21, 10), rect(69, 49, 70, 50)], "turn {turn}");

            let copy = content(&card, &still);
            for y in 0..H {
                for x in 0..W {
                    assert_eq!(copy[(y * W + x) as usize], changed(x, y), "turn {turn} at {x},{y}");
                }
            }
        }
    }

    #[test]
    fn copies_only_the_changed_parts() {
        let card = soft_card();
        let still = Still::new(&card, W, H).unwrap();
        let keeper = Keeper::new(&card, W, H).unwrap();
        let show = |c: [u8; 3], part: RECT| {
            let image = painted(&card, W as u32, H as u32, |_, _| c);
            let fresh = Fresh { texture: image.texture.clone(), turn: 0, parts: vec![part] };
            keeper.take_in(&card, &still, &fresh, &[]).unwrap();
        };
        show([1, 1, 1], whole(W, H));
        // Partly outside, as Windows sometimes reports it.
        show([2, 2, 2], rect(60, -5, 90, 4));
        let copy = content(&card, &still);
        assert_eq!(copy.iter().filter(|p| **p == [2, 2, 2]).count(), 10 * 4);
        assert_eq!(copy[60], [2, 2, 2]);
    }

    #[test]
    fn many_boxes_become_one() {
        let many: Vec<RECT> = (0..100).map(|n| rect(n, n, n + 1, n + 1)).collect();
        assert_eq!(tidy(&many, 80, 60), [rect(0, 0, 60, 60)]);
        assert_eq!(tidy(&[rect(5, 5, 5, 9), rect(-3, -3, 2, 1), rect(90, 0, 99, 9)], 80, 60), [rect(0, 0, 2, 1)]);
    }
}
