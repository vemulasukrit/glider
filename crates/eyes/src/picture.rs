//! From pixels to a picture for a model: how large, from which screens, and packed how.

use std::ops::RangeInclusive;
use std::sync::Arc;

use anyhow::Result;
use glider_core::{Area, Picture};
use windows::Win32::Foundation::RECT;

use crate::crop::TILE;
use crate::lab::Shrink;
use crate::pack;

/// The size of a picture of a `w` by `h` area that fits into the box. Never larger than the area.
pub(crate) fn fit(w: i32, h: i32, max_w: u32, max_h: u32) -> (i32, i32) {
    let (max_w, max_h) = (max_w.clamp(1, i32::MAX as u32) as f64, max_h.clamp(1, i32::MAX as u32) as f64);
    let shrink = (max_w / w as f64).min(max_h / h as f64);
    if shrink >= 1.0 {
        return (w, h);
    }
    let size = |v: i32, max: f64| (v as f64 * shrink).round().clamp(1.0, max.floor()) as i32;
    let (fit_w, fit_h) = (size(w, max_w), size(h, max_h));
    whole_tiles(w, h, fit_w).unwrap_or((fit_w, fit_h))
}

/// A size of whole tiles, if there is one that is hardly smaller and has the same shape.
fn whole_tiles(w: i32, h: i32, fit_w: i32) -> Option<(i32, i32)> {
    let hardly_smaller: RangeInclusive<i32> = fit_w * 97 / 100..=fit_w;
    let across = fit_w / TILE * TILE;
    if across == 0 || !hardly_smaller.contains(&across) {
        return None;
    }
    let exact = across as f64 * h as f64 / w as f64;
    let down = (exact / TILE as f64).round() as i32 * TILE;
    (down > 0 && (exact - down as f64).abs() < 0.75).then_some((across, down))
}

/// What one screen adds to a picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Share {
    /// Which of the screens.
    pub screen: usize,
    /// The part of it, counted from its own corner.
    pub from: RECT,
    /// Where it goes in the picture.
    pub x: i32,
    pub y: i32,
    pub shrink: Shrink,
}

/// Divides a picture of size `(w, h)` among the screens it shows.
///
/// Every pixel of the picture belongs to the screen that its middle lies on, so nothing is left
/// out and nothing is painted twice.
pub(crate) fn shares(covers: Area, (w, h): (i32, i32), screens: &[Area]) -> Vec<Share> {
    let stride = [covers.w as f64 / w as f64, covers.h as f64 / h as f64];
    let first_after = |edge: i32, stride: f64| (edge as f64 / stride - 0.5).ceil() as i32;
    let share = |(screen, area): (usize, &Area)| {
        let part = covers.intersect(*area);
        let (left, top) = (part.x - covers.x, part.y - covers.y);
        let (x, y) = (first_after(left, stride[0]).max(0), first_after(top, stride[1]).max(0));
        let to_x = first_after(left + part.w, stride[0]).min(w);
        let to_y = first_after(top + part.h, stride[1]).min(h);
        let from = RECT {
            left: part.x - area.x,
            top: part.y - area.y,
            right: part.right() - area.x,
            bottom: part.bottom() - area.y,
        };
        let start = [(x as f64 * stride[0] - left as f64) as f32, (y as f64 * stride[1] - top as f64) as f32];
        let shrink = Shrink { w: to_x - x, h: to_y - y, start, stride: [stride[0] as f32, stride[1] as f32] };
        (!part.is_empty() && to_x > x && to_y > y).then_some(Share { screen, from, x, y, shrink })
    };
    screens.iter().enumerate().filter_map(share).collect()
}

/// A picture in the making. Places between the screens stay black.
pub(crate) struct Paper {
    w: i32,
    h: i32,
    /// Blue, green, red and one byte that means nothing, row by row.
    pixels: Vec<u8>,
}

impl Paper {
    pub fn new(w: i32, h: i32) -> Paper {
        Paper { w, h, pixels: vec![0; w as usize * h as usize * 4] }
    }

    pub fn put(&mut self, x: i32, y: i32, row: &[u8]) {
        let start = (y as usize * self.w as usize + x as usize) * 4;
        self.pixels[start..start + row.len()].copy_from_slice(row);
    }

    pub fn print(&self) -> u64 {
        fingerprint(&self.pixels, self.w, self.h)
    }

    pub fn png(&self) -> Result<Vec<u8>> {
        let colours: Vec<u8> = self.pixels.as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0]]).collect();
        let mut bytes = Vec::with_capacity(colours.len() / 8);
        let mut encoder = png::Encoder::new(&mut bytes, self.w as u32, self.h as u32);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&colours)?;
        writer.finish()?;
        Ok(bytes)
    }

    pub fn finish(self, covers: Area, sharp: bool, quality: u8) -> Result<Picture> {
        let (w, h, print) = (self.w as u32, self.h as u32, self.print());
        let (bytes, mime) = match sharp {
            true => (self.png()?, "image/png"),
            false => (pack::jpeg(Arc::new(self.pixels), w as usize, h as usize, quality)?, "image/jpeg"),
        };
        Ok(Picture { w, h, covers, bytes: bytes.into(), mime, print })
    }
}

/// The same pixels always give the same number, and almost surely nothing else does.
fn fingerprint(pixels: &[u8], w: i32, h: i32) -> u64 {
    const MIX: u64 = 0x9E37_79B9_7F4A_7C15;
    const COLOURS: u64 = 0x00FF_FFFF_00FF_FFFF;
    let stir = |sum: u64, eight: [u8; 8]| {
        let sum = (sum ^ (u64::from_le_bytes(eight) & COLOURS)).wrapping_mul(MIX);
        sum ^ sum >> 32
    };
    // Four sums side by side, because the processor can work on them at the same time.
    let mut sums = [1, 2, 3, (w as u64) << 32 | h as u64];
    let (blocks, rest) = pixels.as_chunks::<32>();
    for block in blocks {
        for (sum, eight) in sums.iter_mut().zip(block.as_chunks::<8>().0) {
            *sum = stir(*sum, *eight);
        }
    }
    for four in rest.as_chunks::<4>().0 {
        sums[0] = stir(sums[0], [four[0], four[1], four[2], 0, 0, 0, 0, 0]);
    }
    sums.into_iter().fold(0, |all, sum| stir(all.rotate_left(17) ^ sum, sum.to_be_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_obey_the_box_and_keep_the_shape() {
        // This laptop, in the box most models get: exactly 42 by 28 tiles.
        assert_eq!(fit(2256, 1504, 1176, 784), (1176, 784));
        assert_eq!(fit(1920, 1080, 1176, 784), (1176, 662));
        assert_eq!(fit(1080, 1920, 1176, 784), (441, 784));
        assert_eq!(fit(800, 600, 1176, 784), (800, 600), "never enlarged");
        assert_eq!(fit(1176, 784, 1176, 784), (1176, 784));
        assert_eq!(fit(5000, 3, 1176, 784), (1176, 1));
        assert_eq!(fit(300, 200, 0, 0), (1, 1));
        // 16:10 screens have a size of whole tiles just below the box.
        assert_eq!(fit(2560, 1600, 1350, 844), (1344, 840));
        for (w, h) in [(1366, 768), (3840, 2160), (2880, 1800), (3440, 1440), (1200, 1920), (777, 4000)] {
            for (max_w, max_h) in [(1176, 784), (1568, 1568), (640, 2000), (100, 90)] {
                let (fw, fh) = fit(w, h, max_w, max_h);
                assert!(fw <= max_w as i32 && fh <= max_h as i32 && fw <= w && fh <= h);
                let exact = fw as f64 * h as f64 / w as f64;
                assert!((exact - fh as f64).abs() < 1.0 || (exact * w as f64 / h as f64 - fw as f64).abs() < 1.0);
                let largest = fw as f64 >= max_w as f64 * 0.96 || fh as f64 >= max_h as f64 * 0.96;
                assert!(largest || (fw, fh) == (w, h), "{w}x{h} in {max_w}x{max_h} became {fw}x{fh}");
            }
        }
    }

    #[test]
    fn one_screen_is_one_share() {
        let screens = [Area::new(0, 0, 1920, 1080), Area::new(-2256, 100, 2256, 1504)];
        let s = shares(screens[1], (1176, 784), &screens);
        assert_eq!(s.len(), 1);
        assert_eq!((s[0].screen, s[0].x, s[0].y, s[0].shrink.w, s[0].shrink.h), (1, 0, 0, 1176, 784));
        assert_eq!(s[0].shrink.start, [0.0, 0.0]);
        assert_eq!((s[0].from.right, s[0].from.bottom), (2256, 1504));

        let s = shares(Area::new(-100, 200, 50, 60), (50, 60), &screens);
        assert_eq!((s[0].from.left, s[0].from.top), (2156, 100), "counted from the corner of the left screen");
        assert_eq!((s[0].shrink.start, s[0].shrink.stride), ([0.0, 0.0], [1.0, 1.0]));
    }

    #[test]
    fn several_screens_share_a_picture_without_gaps() {
        let screens = [Area::new(0, 0, 1000, 700), Area::new(-333, 50, 333, 650), Area::new(1000, -20, 501, 720)];
        let covers = Area::new(-333, 50, 1834, 650);
        for size in [(1834, 650), (917, 325), (600, 213), (77, 27)] {
            let parts = shares(covers, size, &screens);
            assert_eq!(parts.len(), 3);
            let mut painted = vec![0u8; (size.0 * size.1) as usize];
            for p in &parts {
                for y in p.y..p.y + p.shrink.h {
                    for x in p.x..p.x + p.shrink.w {
                        painted[(y * size.0 + x) as usize] += 1;
                        // The middle of each pixel must come from the screen that owns it.
                        let middle = p.shrink.start[0] + (x - p.x) as f32 * p.shrink.stride[0] + p.shrink.stride[0] / 2.0;
                        assert!(middle > -0.01 && middle < (p.from.right - p.from.left) as f32 + 0.01);
                    }
                }
            }
            assert!(painted.iter().all(|n| *n == 1), "{size:?}");
        }
        assert!(shares(Area::new(5000, 0, 10, 10), (10, 10), &screens).is_empty());
    }

    fn test_paper(w: i32, h: i32) -> Paper {
        let mut paper = Paper::new(w, h);
        for y in 0..h {
            // The fourth byte is noise on purpose: it must not matter.
            let row: Vec<u8> =
                (0..w).flat_map(|x| [(x * 3) as u8, (y * 2) as u8, ((x + y) / 2) as u8, (x * y) as u8]).collect();
            paper.put(0, y, &row);
        }
        paper
    }

    #[test]
    fn sharp_pictures_keep_every_pixel() {
        let paper = test_paper(37, 21);
        let bytes = paper.png().unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(bytes)).read_info().unwrap();
        let mut out = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut out).unwrap();
        for (a, b) in out.as_chunks::<3>().0.iter().zip(paper.pixels.as_chunks::<4>().0) {
            assert_eq!([a[2], a[1], a[0]], [b[0], b[1], b[2]]);
        }
    }

    #[test]
    fn small_pictures_keep_colours() {
        let mut paper = Paper::new(64, 48);
        // One pixel wide red and blue lines: with less colour resolution they would become grey.
        for y in 0..48 {
            let row: Vec<u8> = (0..64).flat_map(|x| if x % 8 < 4 { [30, 30, 220, 0] } else { [220, 30, 30, 0] }).collect();
            paper.put(0, y, &row);
        }
        let bytes = pack::jpeg(Arc::new(paper.pixels.clone()), 64, 48, 80).unwrap();
        let mut decoder = zune_jpeg::JpegDecoder::new(std::io::Cursor::new(&bytes));
        let out = decoder.decode().unwrap();
        for (a, b) in out.as_chunks::<3>().0.iter().zip(paper.pixels.as_chunks::<4>().0) {
            for (got, wanted) in [(a[0], b[2]), (a[1], b[1]), (a[2], b[0])] {
                assert!(got.abs_diff(wanted) < 25, "{a:?} instead of {b:?}");
            }
        }
    }

    #[test]
    fn fingerprints_notice_every_pixel_and_nothing_else() {
        let print = |change: &dyn Fn(&mut Paper)| {
            let mut paper = test_paper(37, 21);
            change(&mut paper);
            paper.print()
        };
        let before = print(&|_| {});
        assert_eq!(before, print(&|p| p.pixels.iter_mut().skip(3).step_by(4).for_each(|a| *a = 0)));
        let mut seen = std::collections::HashSet::from([before]);
        for n in 0..37 * 21 {
            assert!(seen.insert(print(&|p| p.pixels[n * 4 + n % 3] ^= 1)), "pixel {n}");
        }
        assert!(seen.insert(print(&|p| p.pixels.rotate_right(4))));
        assert_ne!(Paper::new(10, 20).print(), Paper::new(20, 10).print());
    }
}
