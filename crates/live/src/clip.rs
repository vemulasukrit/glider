//! The clipboard, for what the user copies or pastes in our own windows: words, pictures and files.

use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::UI::Shell::HDROP;
use windows::core::w;

const TEXT: u32 = 13; // CF_UNICODETEXT
const FILES: u32 = 15; // CF_HDROP
const DIB: u32 = 8; // CF_DIB

/// Closes the clipboard again, whatever happens.
struct Open;
impl Open {
    fn new() -> Option<Open> {
        // Another program may hold it for a moment.
        (0..8).find_map(|n| {
            if n > 0 {
                std::thread::sleep(std::time::Duration::from_millis(4));
            }
            unsafe { OpenClipboard(None::<HWND>) }.is_ok().then_some(Open)
        })
    }
}
impl Drop for Open {
    fn drop(&mut self) {
        let _ = unsafe { CloseClipboard() };
    }
}

pub fn put(text: &str) -> bool {
    let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let Some(_open) = Open::new() else { return false };
    unsafe {
        let Ok(mem) = GlobalAlloc(GMEM_MOVEABLE, units.len() * 2) else { return false };
        let p = GlobalLock(mem);
        if p.is_null() {
            let _ = GlobalFree(Some(mem));
            return false;
        }
        std::ptr::copy_nonoverlapping(units.as_ptr(), p.cast(), units.len());
        let _ = GlobalUnlock(mem);
        let _ = EmptyClipboard();
        // From here on the memory belongs to Windows, but only if it took it.
        if SetClipboardData(TEXT, Some(HANDLE(mem.0))).is_err() {
            let _ = GlobalFree(Some(mem));
            return false;
        }
    }
    true
}

/// What Ctrl+V can bring.
#[derive(Debug, PartialEq)]
pub enum Pasted {
    Text(String),
    /// Copied in Explorer.
    Files(Vec<String>),
    /// A picture file in memory: PNG or BMP.
    Picture(Vec<u8>),
}

pub fn get() -> Option<Pasted> {
    let _open = Open::new()?;
    if let Some(files) = unsafe { GetClipboardData(FILES) }.ok().map(|h| glider_shell::files_of(HDROP(h.0))).filter(|f| !f.is_empty()) {
        return Some(Pasted::Files(files));
    }
    // A table copied from Excel is there as words and as a picture. The words are what is wanted.
    if let Some(text) = text().filter(|t| !t.trim().is_empty()) {
        return Some(Pasted::Text(text));
    }
    let png = unsafe { RegisterClipboardFormatW(w!("PNG")) };
    bytes(png).or_else(|| bytes(DIB).and_then(|d| bmp(&d))).map(Pasted::Picture)
}

fn bytes(kind: u32) -> Option<Vec<u8>> {
    unsafe {
        let mem = HGLOBAL(GetClipboardData(kind).ok()?.0);
        let p = GlobalLock(mem) as *const u8;
        if p.is_null() {
            return None;
        }
        let all = std::slice::from_raw_parts(p, GlobalSize(mem)).to_vec();
        let _ = GlobalUnlock(mem);
        Some(all)
    }
}

/// The clipboard leaves out the first 14 bytes of a BMP file.
fn bmp(dib: &[u8]) -> Option<Vec<u8>> {
    let four = |at: usize| Some(u32::from_le_bytes(dib.get(at..at + 4)?.try_into().ok()?));
    let (head, bits, packed, used) = (four(0)?, u32::from(u16::from_le_bytes([*dib.get(14)?, *dib.get(15)?])), four(16)?, four(32)?);
    let colours = if used == 0 && bits <= 8 { 1 << bits } else { used };
    let masks = if packed == 3 && head == 40 { 12 } else { 0 };
    let start = 14 + head + masks + colours * 4;
    let mut out = b"BM".to_vec();
    out.extend((14 + dib.len() as u32).to_le_bytes());
    out.extend([0; 4]);
    out.extend(start.to_le_bytes());
    out.extend(dib);
    Some(out)
}

fn text() -> Option<String> {
    unsafe {
        let mem = HGLOBAL(GetClipboardData(TEXT).ok()?.0);
        let p = GlobalLock(mem) as *const u16;
        if p.is_null() {
            return None;
        }
        let most = GlobalSize(mem) / 2;
        let units = std::slice::from_raw_parts(p, most);
        let end = units.iter().position(|u| *u == 0).unwrap_or(most);
        let text = String::from_utf16_lossy(&units[..end]);
        let _ = GlobalUnlock(mem);
        Some(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copied_picture_becomes_a_file() {
        // 2 x 1 pixels, 32 bits, no packing.
        let mut dib = Vec::new();
        for n in [40u32, 2, 1] {
            dib.extend(n.to_le_bytes());
        }
        dib.extend([1, 0, 32, 0]);
        dib.extend([0u8; 24]);
        dib.extend([1, 2, 3, 255, 4, 5, 6, 255]);
        let file = bmp(&dib).unwrap();
        assert_eq!((&file[..2], u32::from_le_bytes(file[10..14].try_into().unwrap())), (&b"BM"[..], 54));
        assert_eq!(file.len(), 14 + dib.len());
        let (px, w, h) = crate::pixels::open_bytes(&file, 100, 100).unwrap();
        assert!(w >= 2 && h >= 1 && px.len() == (w * h * 4) as usize);
        assert_eq!(bmp(&[0; 5]), None);
    }
}
