//! Takes single files out of a zip archive. New Office files are zip archives.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use flate2::read::DeflateDecoder;

use super::text::{decode, without_half_letters};
use crate::win::trouble;

/// The most that is unpacked of one file inside. A few kilobytes can be made to grow
/// into many gigabytes, which would fill the memory.
const LARGEST: u64 = if cfg!(test) { 1 << 20 } else { 64 << 20 };
pub const DAMAGED: &str = "It is damaged, or not really that kind of file.";
pub const LOCKED: &str = "It is locked with a password.";

pub struct Zip<S = File> {
    source: S,
    entries: Vec<Entry>,
    /// A file inside was too large, so only its start was unpacked.
    pub was_cut: bool,
}

struct Entry {
    name: String,
    /// 0 is not packed at all, 8 is the usual way.
    method: u16,
    packed: u64,
    /// Where the entry starts in the archive.
    at: u64,
}

impl Zip {
    pub fn open(path: &Path) -> Result<Zip, String> {
        Zip::over(File::open(path).map_err(|e| trouble(&e))?)
    }
}

impl<S: Read + Seek> Zip<S> {
    fn over(mut source: S) -> Result<Zip<S>, String> {
        let mut start = [0; 4];
        if source.read_exact(&mut start).is_ok() && start == [0xD0, 0xCF, 0x11, 0xE0] {
            // Office wraps a file with a password into another kind of container.
            return Err(LOCKED.into());
        }
        let entries = read_index(&mut source).ok_or(DAMAGED)?;
        Ok(Zip { source, entries, was_cut: false })
    }

    /// The text of one file inside. None if there is no such file.
    pub fn text(&mut self, name: &str) -> Option<Result<String, String>> {
        let entry = self.entries.iter().position(|e| e.name.eq_ignore_ascii_case(name))?;
        let text = self.unpack(entry).and_then(|bytes| decode(without_half_letters(&bytes)));
        Some(text.ok_or_else(|| DAMAGED.to_string()))
    }

    fn unpack(&mut self, entry: usize) -> Option<Vec<u8>> {
        let Entry { method, packed, at, .. } = self.entries[entry];
        self.source.seek(SeekFrom::Start(at)).ok()?;
        let mut head = [0; 30];
        self.source.read_exact(&mut head).ok()?;
        if head[..4] != *b"PK\x03\x04" {
            return None;
        }
        // The name and the extra part are repeated here, and may differ in length.
        let skip = u64::from(two(&head, 26)?) + u64::from(two(&head, 28)?);
        self.source.seek(SeekFrom::Current(skip as i64)).ok()?;
        let source = (&mut self.source).take(packed);
        let mut out = Vec::new();
        match method {
            0 => source.take(LARGEST + 1).read_to_end(&mut out).ok()?,
            8 => DeflateDecoder::new(source).take(LARGEST + 1).read_to_end(&mut out).ok()?,
            _ => return None,
        };
        if out.len() as u64 > LARGEST {
            out.truncate(LARGEST as usize);
            self.was_cut = true;
        }
        Some(out)
    }
}

/// Reads the list of contents, which stands at the end of the archive.
fn read_index(source: &mut (impl Read + Seek)) -> Option<Vec<Entry>> {
    let length = source.seek(SeekFrom::End(0)).ok()?;
    // The closing record may be followed by a comment of up to 65,535 letters.
    let tail_length = length.min(65_535 + 22 + 20);
    let tail = part(source, length - tail_length, tail_length)?;
    let end = tail.windows(4).rposition(|w| w == b"PK\x05\x06").filter(|end| end + 22 <= tail.len())?;
    let (mut size, mut at) = (u64::from(four(&tail, end + 12)?), u64::from(four(&tail, end + 16)?));
    // Very large archives keep the real numbers in a second record.
    if at == u64::from(u32::MAX) || size == u64::from(u32::MAX) {
        let pointer = end.checked_sub(20).filter(|&p| tail[p..].starts_with(b"PK\x06\x07"))?;
        let record = part(source, eight(&tail, pointer + 8)?, 56)?;
        (size, at) = (eight(&record, 40)?, eight(&record, 48)?);
    }
    if size > LARGEST || at.checked_add(size)? > length {
        return None;
    }
    let index = part(source, at, size)?;
    let mut entries = Vec::new();
    let mut here = 0;
    while index.get(here..here + 4) == Some(b"PK\x01\x02") {
        let (name, extra, comment) = (two(&index, here + 28)? as usize, two(&index, here + 30)? as usize, two(&index, here + 32)? as usize);
        let names_at = here + 46;
        let mut entry = Entry {
            name: String::from_utf8_lossy(index.get(names_at..names_at + name)?).replace('\\', "/"),
            method: two(&index, here + 10)?,
            packed: four(&index, here + 20)?.into(),
            at: four(&index, here + 42)?.into(),
        };
        let full_size = four(&index, here + 24)?;
        large_numbers(&mut entry, full_size == u32::MAX, index.get(names_at + name..names_at + name + extra)?);
        entries.push(entry);
        here = names_at + name + extra + comment;
    }
    (!entries.is_empty()).then_some(entries)
}

/// Sizes that do not fit into four bytes stand in an extra part, but only those.
fn large_numbers(entry: &mut Entry, full_size_too: bool, extra: &[u8]) {
    let mut at = 0;
    while let (Some(kind), Some(length)) = (two(extra, at), two(extra, at + 2)) {
        if kind == 1 {
            let mut next = at + 4 + if full_size_too { 8 } else { 0 };
            for number in [&mut entry.packed, &mut entry.at] {
                if *number == u64::from(u32::MAX)
                    && let Some(real) = eight(extra, next)
                {
                    *number = real;
                    next += 8;
                }
            }
        }
        at += 4 + length as usize;
    }
}

fn part(source: &mut (impl Read + Seek), at: u64, length: u64) -> Option<Vec<u8>> {
    source.seek(SeekFrom::Start(at)).ok()?;
    let mut out = Vec::new();
    source.take(length).read_to_end(&mut out).ok()?;
    (out.len() as u64 == length).then_some(out)
}

fn two(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn four(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn eight(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
}

/// Packs files for tests. Every second one is stored without packing.
#[cfg(test)]
pub fn pack(files: &[(&str, &str)]) -> Vec<u8> {
    use std::io::Write;
    let (mut out, mut index) = (Vec::new(), Vec::new());
    for (n, (name, text)) in files.iter().enumerate() {
        let packed = if n % 2 == 0 {
            let mut packer = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
            packer.write_all(text.as_bytes()).unwrap();
            packer.finish().unwrap()
        } else {
            text.as_bytes().to_vec()
        };
        let method: u16 = if n % 2 == 0 { 8 } else { 0 };
        let at = out.len() as u32;
        // Version, flags, method, time, date, checksum, sizes, length of the name, extra.
        let mut facts = Vec::new();
        for two in [20, 0, method, 0, 0, 0, 0] {
            facts.extend(two.to_le_bytes());
        }
        facts.extend((packed.len() as u32).to_le_bytes());
        facts.extend((text.len() as u32).to_le_bytes());
        facts.extend((name.len() as u16).to_le_bytes());
        facts.extend([0, 0]);
        out.extend(b"PK\x03\x04");
        out.extend(&facts);
        out.extend(name.as_bytes());
        out.extend(&packed);
        index.extend(b"PK\x01\x02\x14\x00");
        index.extend(&facts);
        index.extend([0; 10]);
        index.extend(at.to_le_bytes());
        index.extend(name.as_bytes());
    }
    let (at, count) = (out.len() as u32, (files.len() as u16).to_le_bytes());
    out.extend(&index);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend(count);
    out.extend(count);
    out.extend((index.len() as u32).to_le_bytes());
    out.extend(at.to_le_bytes());
    out.extend([0, 0]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn files_come_out_as_they_went_in() {
        let long = "all work and no play ".repeat(5000);
        let mut zip = Zip::over(Cursor::new(pack(&[("one.txt", &long), ("sub/two.txt", "héllo"), ("three.txt", "")]))).unwrap();
        assert_eq!(zip.entries.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["one.txt", "sub/two.txt", "three.txt"]);
        assert_eq!(zip.text("one.txt").unwrap().unwrap(), long);
        assert_eq!(zip.text("Sub/Two.txt").unwrap().unwrap(), "héllo");
        assert_eq!(zip.text("three.txt").unwrap().unwrap(), "");
        assert!(zip.text("four.txt").is_none());
    }

    #[test]
    fn damaged_archives_are_refused_and_never_crash() {
        let good = pack(&[("one.txt", "some words to pack"), ("two.txt", "more")]);
        for cut in 0..good.len() {
            assert!(Zip::over(Cursor::new(&good[..cut])).is_err(), "cut at {cut}");
        }
        for at in 0..good.len() {
            for flip in [0x01, 0x80, 0xFF] {
                let mut bad = good.clone();
                bad[at] ^= flip;
                if let Ok(mut zip) = Zip::over(Cursor::new(bad)) {
                    let _ = zip.text("one.txt");
                    let _ = zip.text("two.txt");
                }
            }
        }
        let locked = [0xD0, 0xCF, 0x11, 0xE0, 1, 2, 3];
        assert_eq!(Zip::over(Cursor::new(locked)).err().unwrap(), "It is locked with a password.");
    }

    #[test]
    fn a_small_file_cannot_fill_the_memory() {
        let bomb = pack(&[("big.txt", &"0".repeat(LARGEST as usize + 1))]);
        assert!(bomb.len() < 10_000);
        let mut zip = Zip::over(Cursor::new(bomb)).unwrap();
        assert_eq!(zip.text("big.txt").unwrap().unwrap().len(), LARGEST as usize);
        assert!(zip.was_cut);
    }
}
