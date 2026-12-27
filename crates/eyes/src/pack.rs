//! Packing pixels as JPEG on several processor cores at once.
//!
//! A JPEG may contain "restart marks", after which nothing depends on what came before. So the
//! picture is cut into strips, every strip is packed by itself, and the results are put together
//! with such marks in between. It is an ordinary JPEG that every program can read.

use std::ops::Range;
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use jpeg_encoder::{ColorType, Encoder, SamplingFactor};

use crate::crew;

/// JPEG works on blocks of so many pixels.
const BLOCK: usize = 8;
/// Smaller strips are not worth waking somebody up.
const WORTH_IT: usize = 40_000;

/// Packs `w` by `h` pixels of blue, green, red and one unused byte.
pub(crate) fn jpeg(pixels: Arc<Vec<u8>>, w: usize, h: usize, quality: u8) -> Result<Vec<u8>> {
    let threads = crew::size();
    // Twice as many strips as threads, so that nobody has to wait long for the slowest one.
    let strips = if threads == 1 { 1 } else { (w * h / WORTH_IT).clamp(1, threads * 2) };
    jpeg_in_strips(pixels, w, h, quality, strips)
}

fn jpeg_in_strips(pixels: Arc<Vec<u8>>, w: usize, h: usize, quality: u8, strips: usize) -> Result<Vec<u8>> {
    let across = w.div_ceil(BLOCK).max(1);
    // Between two marks there are at most 65535 blocks, because that number has 16 bits.
    let rows = h.div_ceil(BLOCK).div_ceil(strips).clamp(1, (u16::MAX as usize / across).max(1));
    let strips = h.div_ceil(rows * BLOCK);
    let pack = move |n: usize| {
        let lines = n * rows * BLOCK..((n + 1) * rows * BLOCK).min(h);
        let marks = if strips > 1 { across * rows } else { 0 };
        strip(&pixels[lines.start * w * 4..lines.end * w * 4], w, lines.len(), quality, marks)
    };
    if strips <= 1 { pack(0) } else { join(&crew::share_out(strips, pack)?, h) }
}

/// A complete JPEG of some lines. `marks` is how many blocks there are between two marks.
fn strip(pixels: &[u8], w: usize, h: usize, quality: u8, marks: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::with_capacity(1024 + pixels.len() / 12);
    let mut encoder = Encoder::new(&mut bytes, quality.clamp(1, 100));
    // Full colour resolution: otherwise small coloured text turns to mush.
    encoder.set_sampling_factor(SamplingFactor::R_4_4_4);
    encoder.set_restart_interval(u16::try_from(marks)?);
    encoder.encode(pixels, u16::try_from(w)?, u16::try_from(h)?, ColorType::Bgra)?;
    Ok(bytes)
}

/// Makes one JPEG of `h` lines out of strips.
fn join(strips: &[Vec<u8>], h: usize) -> Result<Vec<u8>> {
    let mut all = Vec::with_capacity(strips.iter().map(Vec::len).sum());
    for (n, strip) in strips.iter().enumerate() {
        let parts = parts_of(strip)?;
        if n == 0 {
            all.extend_from_slice(&strip[..parts.data.start]);
            all[parts.height..parts.height + 2].copy_from_slice(&u16::try_from(h)?.to_be_bytes());
        } else {
            all.extend([0xFF, 0xD0 + (n as u8 - 1) % 8]);
        }
        all.extend_from_slice(&strip[parts.data]);
    }
    all.extend([0xFF, 0xD9]); // the end
    Ok(all)
}

/// Where things are in a JPEG.
struct Parts {
    /// The position of its height, two bytes.
    height: usize,
    /// The packed pixels, without the mark for the end.
    data: Range<usize>,
}

fn parts_of(jpeg: &[u8]) -> Result<Parts> {
    let mut height = None;
    let mut at = 2; // after the mark for the beginning
    while let Some(&[0xFF, kind, high, low]) = jpeg.get(at..at + 4) {
        let next = at + 2 + u16::from_be_bytes([high, low]) as usize;
        match kind {
            0xC0 => height = Some(at + 5),
            0xDA if next + 2 <= jpeg.len() => {
                let height = height.context("a JPEG without a size")?;
                return Ok(Parts { height, data: next..jpeg.len() - 2 });
            }
            _ => {}
        }
        at = next;
    }
    bail!("a JPEG without pixels")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(w: usize, h: usize) -> Arc<Vec<u8>> {
        let colour = |n: usize| [(n % w * 3) as u8, (n / w * 5) as u8, (n * n / 7 % 251) as u8, 9];
        Arc::new((0..w * h).flat_map(colour).collect())
    }

    fn unpack(jpeg: &[u8]) -> (Vec<u8>, (usize, usize)) {
        let mut decoder = zune_jpeg::JpegDecoder::new(std::io::Cursor::new(jpeg));
        let pixels = decoder.decode().unwrap();
        (pixels, decoder.dimensions().unwrap())
    }

    #[test]
    fn strips_give_the_same_picture_as_one_piece() {
        for (w, h) in [(1, 1), (8, 8), (333, 217), (64, 1000), (1000, 9), (1176, 784)] {
            let pixels = noise(w, h);
            let one = unpack(&jpeg_in_strips(pixels.clone(), w, h, 80, 1).unwrap());
            assert_eq!(one.1, (w, h));
            for strips in [2, 3, 16, 500] {
                let many = unpack(&jpeg_in_strips(pixels.clone(), w, h, 80, strips).unwrap());
                assert!(many == one, "{w} x {h} in {strips} strips");
            }
            assert!(unpack(&jpeg(pixels, w, h, 80).unwrap()) == one);
        }
    }

    #[test]
    fn very_wide_pictures_get_more_marks() {
        let (w, h) = (16384, 600);
        let packed = jpeg_in_strips(Arc::new(vec![200; w * h * 4]), w, h, 50, 1).unwrap();
        assert_eq!(unpack(&packed).1, (w, h));
        assert!(packed.windows(2).any(|b| b == [0xFF, 0xD0]), "one piece would have too many blocks");
    }

    #[test]
    fn strange_input_is_an_error_and_not_a_crash() {
        for bad in [&b""[..], b"\xFF\xD8", b"\xFF\xD8\xFF\xDA\x00\x02", b"\xFF\xD8\xFF\xC0\xFF\xFF", b"hello world"] {
            assert!(parts_of(bad).is_err());
        }
    }
}
