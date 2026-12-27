//! Plain text in all the ways it is stored on a Windows PC.

use windows::Win32::Globalization::{CP_UTF8, GetACP, WC_NO_BEST_FIT_CHARS, WideCharToMultiByte};
use windows::core::BOOL;

use crate::win::from_code_page;

/// How a file is stored, so that a changed text can be written back the same way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stored {
    Utf8,
    /// With the three bytes in front that some Windows programs look for.
    Utf8Marked,
    Utf16Little,
    Utf16Big,
    /// The old alphabet of this PC, such as Windows-1252.
    Old,
}

/// The text in these bytes, or None if they are not text.
pub fn decode(bytes: &[u8]) -> Option<String> {
    understand(bytes).map(|(text, _)| text)
}

pub fn understand(bytes: &[u8]) -> Option<(String, Stored)> {
    if let Some(rest) = bytes.strip_prefix(b"\xEF\xBB\xBF") {
        return Some((String::from_utf8_lossy(rest).into_owned(), Stored::Utf8Marked));
    }
    if let Some(rest) = bytes.strip_prefix(b"\xFF\xFE") {
        return Some((from_pairs(rest, u16::from_le_bytes), Stored::Utf16Little));
    }
    if let Some(rest) = bytes.strip_prefix(b"\xFE\xFF") {
        return Some((from_pairs(rest, u16::from_be_bytes), Stored::Utf16Big));
    }
    let start = &bytes[..bytes.len().min(8192)];
    if start.contains(&0) {
        // Every second byte is zero in western UTF-16 text without a mark in front, but
        // never two that belong together. Programs are full of those.
        let pairs = start.as_chunks::<2>().0;
        let is_paired = pairs.iter().filter(|pair| pair[1] == 0).count() * 10 >= start.len() * 4;
        let has_gap = pairs.contains(&[0, 0]);
        return (is_paired && !has_gap).then(|| (from_pairs(bytes, u16::from_le_bytes), Stored::Utf16Little));
    }
    let odd = start.iter().filter(|b| matches!(b, 1..=8 | 14..=26 | 28..=31)).count();
    if odd * 50 > start.len() {
        return None;
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => Some((text.to_string(), Stored::Utf8)),
        Err(_) => Some((from_old(bytes), Stored::Old)),
    }
}

/// A part of a long text may start and end in the middle of a letter.
pub fn without_half_letters(bytes: &[u8]) -> &[u8] {
    let half = bytes.iter().take(3).take_while(|b| **b & 0xC0 == 0x80).count();
    let bytes = &bytes[half..];
    match std::str::from_utf8(bytes) {
        Err(e) if e.error_len().is_none() => &bytes[..e.valid_up_to()],
        _ => bytes,
    }
}

/// True if writing the text back gives the same bytes again, so that nothing gets lost.
pub fn is_whole(bytes: &[u8], text: &str, stored: Stored) -> bool {
    // The mark in front of a UTF-16 text may be missing.
    encode(text, stored).is_some_and(|again| again.ends_with(bytes) && again.len() - bytes.len() <= 2)
}

/// None if the old alphabet lacks one of the letters.
pub fn encode(text: &str, stored: Stored) -> Option<Vec<u8>> {
    match stored {
        Stored::Utf8 => Some(text.as_bytes().to_vec()),
        Stored::Utf8Marked => Some([b"\xEF\xBB\xBF", text.as_bytes()].concat()),
        Stored::Utf16Little => Some([0xFEFF].into_iter().chain(text.encode_utf16()).flat_map(u16::to_le_bytes).collect()),
        Stored::Utf16Big => Some([0xFEFF].into_iter().chain(text.encode_utf16()).flat_map(u16::to_be_bytes).collect()),
        Stored::Old => to_old(text),
    }
}

fn from_pairs(bytes: &[u8], join: fn([u8; 2]) -> u16) -> String {
    let units = bytes.as_chunks().0.iter().map(|pair| join(*pair));
    char::decode_utf16(units).map(|c| c.unwrap_or('\u{FFFD}')).collect()
}

/// The old alphabet of this PC. Where Windows was switched to UTF-8 for everything,
/// old files are still most likely western ones.
fn old_alphabet() -> u32 {
    // SAFETY: takes nothing and always succeeds.
    match unsafe { GetACP() } {
        CP_UTF8 => 1252,
        page => page,
    }
}

pub fn from_old(bytes: &[u8]) -> String {
    from_code_page(bytes, old_alphabet())
}

fn to_old(text: &str) -> Option<Vec<u8>> {
    let units: Vec<u16> = text.encode_utf16().collect();
    if units.is_empty() {
        return Some(Vec::new());
    }
    let page = old_alphabet();
    let mut lost = BOOL(0);
    // SAFETY: as above. `lost` tells if a letter had to be replaced by a question mark.
    let out = unsafe {
        let length = WideCharToMultiByte(page, WC_NO_BEST_FIT_CHARS, &units, None, None, None);
        let mut out = vec![0u8; length.max(0) as usize];
        WideCharToMultiByte(page, WC_NO_BEST_FIT_CHARS, &units, Some(&mut out), None, Some(&mut lost));
        out
    };
    (!lost.as_bool() && !out.is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_way_goes_there_and_back() {
        let text = "Grüße\r\nनमस्ते\n";
        for stored in [Stored::Utf8, Stored::Utf8Marked, Stored::Utf16Little, Stored::Utf16Big] {
            let bytes = encode(text, stored).unwrap();
            assert_eq!(understand(&bytes), Some((text.to_string(), stored)));
        }
        assert_eq!(understand(b""), Some((String::new(), Stored::Utf8)));
    }

    #[test]
    fn old_files_are_read() {
        let bytes = b"caf\xE9 costs \x80 5";
        let (text, stored) = understand(bytes).unwrap();
        assert_eq!(stored, Stored::Old);
        assert!(text.starts_with("caf") && text.ends_with(" 5"));
        assert_eq!(encode(&text, stored).unwrap(), bytes);
        assert_eq!(encode("नमस्ते", Stored::Old), None);
    }

    #[test]
    fn text_without_a_mark_and_cut_text() {
        let pairs: Vec<u8> = "plain words".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(decode(&pairs).as_deref(), Some("plain words"));
        let cut = "₹abc₹".as_bytes();
        assert_eq!(without_half_letters(&cut[1..cut.len() - 1]), b"abc");
        assert_eq!(without_half_letters(b"caf\xE9 5"), b"caf\xE9 5");
        assert_eq!(without_half_letters(b"\xFF\xFEa\0"), b"\xFF\xFEa\0");
    }

    #[test]
    fn what_would_get_lost_is_noticed() {
        let is_kept = |bytes: &[u8]| {
            let (text, stored) = understand(bytes).unwrap();
            is_whole(bytes, &text, stored)
        };
        for bytes in [b"plain".as_slice(), b"caf\xE9", b"a \x81\x8D \xFF", b"\xFF\xFEa\0", b"a\0b\0c\0", b"\xEF\xBB\xBF\xE2\x82\xB9", b""] {
            assert!(is_kept(bytes), "{bytes:?}");
        }
        for bytes in [b"\xEF\xBB\xBFbroken \xE9 letter".as_slice(), b"\xFF\xFEa\0b", b"\xFF\xFE\0\xD8a\0"] {
            assert!(!is_kept(bytes), "{bytes:?}");
        }
    }

    #[test]
    fn pictures_and_programs_are_not_text() {
        assert_eq!(decode(b"MZ\x90\0\x03\0\0\0\x04\0\0\0\xFF\xFF\0\0\xB8\0\0\0"), None);
        assert_eq!(decode(b"\x89PNG\r\n\x1A\n\0\0\0\rIHDR"), None);
        assert_eq!(decode(&(0..=255).filter(|b| *b != 0).collect::<Vec<u8>>()), None);
    }
}
