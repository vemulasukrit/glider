//! Pictures as text, because every protocol here is made of text.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use base64::Engine;
use base64::alphabet;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use glider_core::{Area, Picture};
use serde::{Deserialize, Serialize};

/// Some programs leave out the padding at the end. That is not worth losing a picture.
const LENIENT: GeneralPurpose =
    GeneralPurpose::new(&alphabet::STANDARD, GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent));

pub fn to_text(p: &Picture) -> String {
    base64::engine::general_purpose::STANDARD.encode(&p.bytes)
}

/// A picture that came from another program. Its size is read from the picture
/// itself, because MCP does not send it. It shows no part of our desktop.
pub fn from_text(data: &str, mime: &str) -> Result<Picture, String> {
    let bytes = LENIENT.decode(data.trim()).map_err(|_| "the picture arrived damaged".to_string())?;
    // Look at the bytes and not at the label: programs mislabel pictures.
    let (mime, size) = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        ("image/png", png_size(&bytes))
    } else if bytes.starts_with(b"\xFF\xD8") {
        ("image/jpeg", jpeg_size(&bytes))
    } else {
        return Err(format!("a picture of a kind Glider can't show ({mime})"));
    };
    let (w, h) = size.filter(|(w, h)| *w > 0 && *h > 0).ok_or("the picture arrived damaged")?;
    let mut print = DefaultHasher::new();
    bytes.hash(&mut print);
    Ok(Picture { w, h, covers: Area::default(), bytes: bytes.into(), mime, print: print.finish() })
}

fn png_size(b: &[u8]) -> Option<(u32, u32)> {
    let number = |at: usize| Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?));
    Some((number(16)?, number(20)?))
}

/// Walks the segments of a JPEG until the one that holds the size.
fn jpeg_size(b: &[u8]) -> Option<(u32, u32)> {
    let mut at = 2;
    loop {
        while *b.get(at)? != 0xFF {
            at += 1;
        }
        while *b.get(at)? == 0xFF {
            at += 1;
        }
        let kind = b[at];
        at += 1;
        // These have no body.
        if matches!(kind, 0x01 | 0xD0..=0xD8) {
            continue;
        }
        let long = u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?) as usize;
        if matches!(kind, 0xC0..=0xCF) && !matches!(kind, 0xC4 | 0xC8 | 0xCC) {
            let side = |i: usize| Some(u16::from_be_bytes(b.get(at + i..at + i + 2)?.try_into().ok()?) as u32);
            return Some((side(5)?, side(3)?));
        }
        at += long.max(2);
    }
}

/// A picture on its way through the pipe.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Sent {
    w: u32,
    h: u32,
    covers: Area,
    mime: String,
    print: u64,
    data: String,
}

impl Sent {
    pub fn pack(p: &Picture) -> Sent {
        Sent { w: p.w, h: p.h, covers: p.covers, mime: p.mime.into(), print: p.print, data: to_text(p) }
    }

    pub fn unpack(self) -> Option<Picture> {
        let mime = match self.mime.as_str() {
            "image/jpeg" => "image/jpeg",
            "image/png" => "image/png",
            _ => return None,
        };
        let bytes: Arc<[u8]> = LENIENT.decode(&self.data).ok()?.into();
        Some(Picture { w: self.w, h: self.h, covers: self.covers, bytes, mime, print: self.print })
    }
}

/// The smallest real pictures, for tests all over this crate.
#[cfg(test)]
pub mod samples {
    use super::*;

    /// The start of a PNG of the given size, padded to `bytes`.
    pub fn png(w: u32, h: u32, bytes: usize) -> Picture {
        let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        b.extend_from_slice(&w.to_be_bytes());
        b.extend_from_slice(&h.to_be_bytes());
        // Not repeating, so that nothing can shrink it on the way.
        b.extend((b.len()..bytes).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8));
        Picture { w, h, covers: Area::new(-1920, 40, 960, 540), bytes: b.into(), mime: "image/png", print: u64::MAX - 7 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_survives_the_pipe() {
        let p = samples::png(320, 200, 5000);
        let text = serde_json::to_string(&Sent::pack(&p)).unwrap();
        let back = serde_json::from_str::<Sent>(&text).unwrap().unpack().unwrap();
        assert_eq!((back.w, back.h, back.covers, back.mime, back.print), (p.w, p.h, p.covers, p.mime, p.print));
        assert_eq!(back.bytes, p.bytes);
    }

    #[test]
    fn sizes_are_read_from_the_picture_itself() {
        let png = samples::png(1176, 784, 100);
        let got = from_text(&to_text(&png), "image/webp").unwrap();
        assert_eq!((got.w, got.h, got.mime, got.covers), (1176, 784, "image/png", Area::default()));

        // Start, a comment with a fake size marker inside, a quality table, then the size.
        let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xFE, 0, 6, 0xFF, 0xC0, 1, 2, 0xFF, 0xFF, 0xC4, 0, 3, 9];
        jpeg.extend([0xFF, 0xC2, 0, 11, 8, 3, 0x10, 4, 0x98, 1, 1, 0x11, 0]);
        let text = base64::engine::general_purpose::STANDARD.encode(&jpeg);
        let got = from_text(text.trim_end_matches('='), "image/jpeg").unwrap();
        assert_eq!((got.w, got.h, got.mime), (1176, 784, "image/jpeg"));
    }

    #[test]
    fn damaged_or_unknown_pictures_say_so() {
        assert!(from_text("!!!", "image/png").is_err());
        assert!(from_text("R0lGODlh", "image/gif").unwrap_err().contains("image/gif"));
        // A picture that stops in the middle must not make us read past its end.
        let whole = [0xFFu8, 0xD8, 0xFF, 0xE0, 0, 4, 1, 2, 0xFF, 0xC0, 0, 11, 8, 3, 0x10, 4, 0x98];
        for n in 2..whole.len() {
            let text = base64::engine::general_purpose::STANDARD.encode(&whole[..n]);
            assert!(from_text(&text, "image/jpeg").is_err(), "{n}");
        }
    }
}
