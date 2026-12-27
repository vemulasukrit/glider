//! Real pictures to paint from.

use std::sync::Arc;

use async_trait::async_trait;

use crate::{Area, Picture};

/// A picture somebody may paint from, as a library offers it.
#[derive(Clone, Debug)]
pub struct Model {
    pub title: String,
    /// Who made it and under which licence: "by Jane, CC BY 2.0".
    pub credit: String,
    /// A small version to choose by.
    pub small: Picture,
    /// Where the large one is.
    pub large: String,
}

/// A picture from its bytes: PNG or JPEG. Other kinds are not wanted.
pub fn picture_of(bytes: &[u8]) -> Option<Picture> {
    let (mime, w, h) = kind_of(bytes)?;
    Some(Picture { w, h, covers: Area::new(0, 0, w as i32, h as i32), print: bytes.len() as u64, bytes: Arc::from(bytes), mime })
}

/// What it is and how large, from its first bytes.
fn kind_of(b: &[u8]) -> Option<(&'static str, u32, u32)> {
    let two = |at: usize| Some(u32::from(u16::from_be_bytes([*b.get(at)?, *b.get(at + 1)?])));
    if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some(("image/png", (two(16)? << 16) | two(18)?, (two(20)? << 16) | two(22)?));
    }
    if !b.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut at = 2;
    loop {
        let (mark, kind) = (*b.get(at)?, *b.get(at + 1)?);
        if mark != 0xFF {
            return None;
        }
        if kind == 0xFF {
            at += 1;
        } else if (0xC0..=0xCF).contains(&kind) && !matches!(kind, 0xC4 | 0xC8 | 0xCC) {
            return Some(("image/jpeg", two(at + 7)?, two(at + 5)?));
        } else {
            at += 2 + two(at + 2)? as usize;
        }
    }
}

/// A picture that does not exist yet.
#[derive(Clone, Debug, Default)]
pub struct Wanted {
    /// Everything that shall be on it.
    pub what: String,
    /// Real pictures to learn from how a thing looks. They are never copied.
    pub study: Vec<Picture>,
    /// Only this picture shall change. With a part (left, top, width, height, each 0 to 1) that part is hidden and
    /// filled anew, and nothing else can change.
    pub change: Option<(Picture, Option<[f32; 4]>)>,
    /// Width by height of the place it is for. 0 = as it fits.
    pub shape: f32,
}

/// Gets every version of a picture while it becomes better.
pub type Drafts<'a> = dyn Fn(&Picture) + Send + Sync + 'a;

/// Makes pictures that never were.
#[async_trait]
pub trait Imagine: Send + Sync {
    /// Opens the door early, so the first picture comes sooner. Costs nothing.
    fn get_ready(&self) {}
    /// `show` gets every version on the way, so the user sees it grow.
    async fn make(&self, wanted: Wanted, show: &Drafts<'_>, stop: &crate::Stop) -> Result<Picture, String>;
}

#[async_trait]
pub trait Library: Send + Sync {
    /// The best few for these words. Empty if there are none or nobody answers.
    async fn find(&self, words: &str) -> Vec<Model>;
    async fn large(&self, model: &Model) -> Option<Picture>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_come_from_the_first_bytes() {
        let png = [&b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"[..], &[0, 0, 5, 0, 0, 0, 3, 32]].concat();
        assert_eq!(kind_of(&png), Some(("image/png", 1280, 800)));
        let jpeg = [0xFF, 0xD8, 0xFF, 0xE0, 0, 4, 1, 1, 0xFF, 0xC0, 0, 17, 8, 3, 32, 5, 0];
        assert_eq!(kind_of(&jpeg), Some(("image/jpeg", 1280, 800)));
        assert_eq!(kind_of(b"<html>"), None);
        assert_eq!(kind_of(&jpeg[..9]), None);
    }
}
