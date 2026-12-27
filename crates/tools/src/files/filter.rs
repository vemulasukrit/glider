//! Text out of PDF, RTF and old Office files, with the readers that Windows Search
//! uses. They come with Windows, so this needs no extra library.

use std::path::Path;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::REGDB_E_CLASSNOTREG;
use windows::Win32::Storage::IndexServer::{
    CHUNK_EOC, CHUNK_EOP, CHUNK_TEXT, FILTER_E_EMBEDDING_UNAVAILABLE, FILTER_E_END_OF_CHUNKS, FILTER_E_LINK_UNAVAILABLE, FILTER_E_PASSWORD,
    FILTER_S_LAST_TEXT, IFILTER_INIT_APPLY_INDEX_ATTRIBUTES, IFILTER_INIT_CANON_HYPHENS, IFILTER_INIT_CANON_PARAGRAPHS, IFILTER_INIT_CANON_SPACES, IFILTER_INIT_HARD_LINE_BREAKS, IFilter,
    STAT_CHUNK,
};
use windows::Win32::System::Com::StructuredStorage::PRSPEC_LPWSTR;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, IPersistStream, IStream};
use windows::Win32::System::Com::{STGM_READ, STGM_SHARE_DENY_NONE};
use windows::Win32::UI::Shell::PropertiesSystem::IInitializeWithStream;
use windows::Win32::UI::Shell::SHCreateStreamOnFileEx;
use windows::core::{GUID, HRESULT, Interface, PCWSTR, PWSTR};

use crate::win::{Com, take_string, trouble, wide_path, with_limit};

/// The kinds of file these readers are asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reader {
    Pdf,
    Rtf,
    /// Word, Excel and PowerPoint files from before 2007.
    OldOffice,
}

impl Reader {
    /// The readers Windows itself brings. Asking for them by number means that a
    /// reader some other program has put in their place is never loaded.
    const fn id(self) -> GUID {
        match self {
            Reader::Pdf => GUID::from_u128(0x6C337B26_3E38_4F98_813B_FBA18BAB64F5),
            Reader::Rtf => GUID::from_u128(0xE2403E98_663B_4DF6_B234_687789DB8560),
            Reader::OldOffice => GUID::from_u128(0xF07F3920_7B8C_11CF_9BE8_00AA004B9986),
        }
    }
}

/// Reads up to `most` letters. Gives up after `limit`, because a damaged file can
/// make these readers hang.
pub fn text(path: &Path, reader: Reader, most: usize, limit: Duration) -> Result<String, String> {
    let file = path.to_path_buf();
    let until = Instant::now() + limit;
    match with_limit(limit, move || read(&file, reader, most, until)) {
        Some(Ok(text)) if Instant::now() < until => Ok(text),
        Some(Err(why)) => Err(plain_reason(why.code())),
        _ => Err(format!("Reading it took longer than {} seconds.", limit.as_secs())),
    }
}

/// The readers describe problems in their own words, sometimes with pieces of the
/// file in them, so those words are never passed on.
fn plain_reason(code: HRESULT) -> String {
    /// What the PDF reader says about a file that needs a password.
    const PDF_IS_LOCKED: HRESULT = HRESULT(0x8004_8040_u32 as i32);
    match code {
        FILTER_E_PASSWORD | PDF_IS_LOCKED => "It is locked with a password.".into(),
        REGDB_E_CLASSNOTREG => "This Windows has no reader for that kind of file.".into(),
        // Codes of this kind carry an ordinary Windows error in the lower half.
        code if (code.0 as u32) >> 16 == 0x8007 => trouble(&std::io::Error::from_raw_os_error(code.0 & 0xFFFF)),
        _ => "It is damaged, or not really that kind of file.".into(),
    }
}

/// Stops at `until`, when nobody waits for the text any more.
fn read(path: &Path, reader: Reader, most: usize, until: Instant) -> windows::core::Result<String> {
    let _com = Com::free_threaded();
    let filter = open(path, reader)?;
    let mut out = String::new();
    // The last one looks out of place, but without it the readers for RTF and old Word
    // files say that there is no text at all.
    let wanted = IFILTER_INIT_CANON_PARAGRAPHS.0
        | IFILTER_INIT_HARD_LINE_BREAKS.0
        | IFILTER_INIT_CANON_HYPHENS.0
        | IFILTER_INIT_CANON_SPACES.0
        | IFILTER_INIT_APPLY_INDEX_ATTRIBUTES.0;
    let mut flags = 0u32;
    // SAFETY: `flags` is a local, and the empty list means "the text itself".
    HRESULT(unsafe { filter.Init(wanted as u32, &[], &mut flags) }).ok()?;
    let mut page = 0;
    while out.len() < most && Instant::now() < until {
        let mut chunk = STAT_CHUNK::default();
        // SAFETY: `chunk` is a local of the right type.
        let result = HRESULT(unsafe { filter.GetChunk(&mut chunk) });
        match result {
            FILTER_E_END_OF_CHUNKS => break,
            FILTER_E_EMBEDDING_UNAVAILABLE | FILTER_E_LINK_UNAVAILABLE => continue,
            other => other.ok()?,
        }
        free_name(&chunk);
        if chunk.flags.0 & CHUNK_TEXT.0 == 0 {
            continue;
        }
        if reader == Reader::Pdf {
            page += 1;
            let mut words = String::new();
            take_chunk(&filter, &mut words, most - out.len());
            add_page(&mut out, page, &words);
            continue;
        }
        match chunk.breakType {
            CHUNK_EOP | CHUNK_EOC => end_line(&mut out),
            _ if !out.is_empty() && !out.ends_with(char::is_whitespace) => out.push(' '),
            _ => {}
        }
        take_chunk(&filter, &mut out, most);
    }
    Ok(out)
}

/// The PDF reader gives every page as one endless line. Shorter lines make it possible
/// to ask for a part of the text.
fn add_page(out: &mut String, page: u32, words: &str) {
    const GOOD: usize = 100;
    const LONGEST: usize = 180;
    end_line(out);
    out.push_str(&format!("[page {page}]\n"));
    for line in words.lines() {
        let mut length = 0;
        for word in line.split_whitespace() {
            if length > 0 {
                let sentence_ended = length >= GOOD && out.ends_with(['.', '!', '?', ':', '।']);
                let is_full = length + word.len() >= LONGEST;
                out.push(if sentence_ended || is_full { '\n' } else { ' ' });
                length = if sentence_ended || is_full { 0 } else { length + 1 };
            }
            out.push_str(word);
            length += word.len();
        }
        end_line(out);
    }
}

fn open(path: &Path, reader: Reader) -> windows::core::Result<IFilter> {
    let name = wide_path(path);
    // SAFETY: plain COM calls; every pointer handed over is alive for the call.
    unsafe {
        let filter: IFilter = CoCreateInstance(&reader.id(), None, CLSCTX_INPROC_SERVER)?;
        let stream = || -> windows::core::Result<IStream> {
            SHCreateStreamOnFileEx(PCWSTR(name.as_ptr()), STGM_READ.0 | STGM_SHARE_DENY_NONE.0, 0, false, None)
        };
        if let Ok(start) = filter.cast::<IInitializeWithStream>() {
            start.Initialize(&stream()?, STGM_READ.0)?;
        } else if let Ok(start) = filter.cast::<IPersistStream>() {
            start.Load(&stream()?)?;
        } else {
            filter.cast::<IPersistFile>()?.Load(PCWSTR(name.as_ptr()), STGM_READ)?;
        }
        Ok(filter)
    }
}

/// Copies all text of the current piece.
fn take_chunk(filter: &IFilter, out: &mut String, most: usize) {
    let mut buffer = [0u16; 4096];
    let mut empty = 0;
    let mut last = ' ';
    while out.len() < most && empty < 100 {
        let mut length = buffer.len() as u32 - 1;
        // SAFETY: the buffer is as long as `length` says.
        let result = HRESULT(unsafe { filter.GetText(&mut length, PWSTR(buffer.as_mut_ptr())) });
        if result.is_err() {
            return;
        }
        let text = &buffer[..(length as usize).min(buffer.len())];
        empty = if text.is_empty() { empty + 1 } else { 0 };
        for c in char::decode_utf16(text.iter().copied()).map(|c| c.unwrap_or('\u{FFFD}')) {
            match c {
                '\n' if last == '\r' => {}
                '\u{2028}' | '\u{2029}' | '\r' | '\n' | '\u{b}' | '\u{c}' => end_line(out),
                // Word ends the cells of a table with this.
                '\u{7}' => out.push('\t'),
                c if c.is_control() && c != '\t' => {}
                c => out.push(c),
            }
            last = c;
        }
        if result == FILTER_S_LAST_TEXT {
            return;
        }
    }
}

fn end_line(out: &mut String) {
    let kept = out.trim_end_matches([' ', '\t']).len();
    out.truncate(kept);
    if !out.is_empty() && !out.ends_with("\n\n") {
        out.push('\n');
    }
}

/// A piece may carry a property name that is ours to free.
fn free_name(chunk: &STAT_CHUNK) {
    let property = &chunk.attribute.psProperty;
    if property.ulKind == PRSPEC_LPWSTR {
        // SAFETY: the kind says that the union holds a string allocated for us.
        unsafe { take_string(property.Anonymous.lpwstr) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;

    const LIMIT: Duration = Duration::from_secs(30);

    /// The smallest PDF with one line of text on each page.
    fn pdf(pages: &[&str]) -> Vec<u8> {
        let mut parts = vec!["<< /Type /Catalog /Pages 2 0 R >>".to_string()];
        let kids: Vec<String> = (0..pages.len()).map(|n| format!("{} 0 R", 4 + n * 2)).collect();
        parts.push(format!("<< /Type /Pages /Count {} /Kids [{}] >>", pages.len(), kids.join(" ")));
        parts.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into());
        for (n, words) in pages.iter().enumerate() {
            let draw = format!("BT /F1 12 Tf 72 720 Td ({words}) Tj ET");
            parts.push(format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents {} 0 R /Resources << /Font << /F1 3 0 R >> >> >>",
                5 + n * 2
            ));
            parts.push(format!("<< /Length {} >>\nstream\n{draw}\nendstream", draw.len()));
        }
        let mut file = String::from("%PDF-1.4\n");
        let mut starts = Vec::new();
        for (n, part) in parts.iter().enumerate() {
            starts.push(file.len());
            file.push_str(&format!("{} 0 obj\n{part}\nendobj\n", n + 1));
        }
        let table = file.len();
        file.push_str(&format!("xref\n0 {}\n0000000000 65535 f \n", parts.len() + 1));
        starts.iter().for_each(|at| file.push_str(&format!("{at:010} 00000 n \n")));
        file.push_str(&format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n", parts.len() + 1));
        file.into_bytes()
    }

    #[test]
    fn a_pdf_is_read_page_by_page() {
        let temp = Folder::new();
        let file = temp.file("a.pdf", pdf(&["Total due 499 rupees", "Thank you"]));
        assert_eq!(text(&file, Reader::Pdf, 10_000, LIMIT).unwrap(), "[page 1]\nTotal due 499 rupees\n\n[page 2]\nThank you\n");
    }

    #[test]
    fn rich_text_is_read_without_its_codes() {
        let temp = Folder::new();
        let file = temp.file("a.rtf", r"{\rtf1\ansi{\fonttbl{\f0 Arial;}}\f0 Hello \b big\b0  world.\par Second line.\par}");
        let found = text(&file, Reader::Rtf, 10_000, LIMIT).unwrap();
        assert_eq!(found.trim_end(), "Hello big world.\nSecond line.");
    }

    #[test]
    fn damaged_files_get_a_plain_answer() {
        let temp = Folder::new();
        let file = temp.file("a.pdf", "this is no pdf \u{1}\u{2}");
        assert_eq!(text(&file, Reader::Pdf, 100, LIMIT).unwrap_err(), "It is damaged, or not really that kind of file.");
        assert_eq!(text(&temp.path().join("gone.pdf"), Reader::Pdf, 100, LIMIT).unwrap_err(), "It is not there.");
        assert_eq!(plain_reason(HRESULT(0x8007_0020_u32 as i32)), "Another program has it open.");
    }

    #[test]
    fn long_pages_get_lines() {
        let mut out = String::from("before");
        add_page(&mut out, 3, &"word ".repeat(100));
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines[..2], ["before", "[page 3]"]);
        assert!(lines.len() > 4 && lines[2..].iter().all(|l| l.len() <= 180 && !l.ends_with(' ')));
    }
}
