//! Reads the words in a picture with the reader that is part of Windows. It costs nothing and needs no internet, so
//! numbers on a page that says nothing about itself need no model.

use glider_core::{Area, Picture};
use windows::Graphics::Imaging::BitmapDecoder;
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};

/// The lines of words in it, and where each stands on the desktop.
pub fn read(picture: &Picture) -> Result<Vec<(String, Area)>, String> {
    lines(picture).map_err(|e| format!("Windows cannot read words here: {}", e.message()))
}

fn lines(picture: &Picture) -> windows::core::Result<Vec<(String, Area)>> {
    let stream = InMemoryRandomAccessStream::new()?;
    let writer = DataWriter::CreateDataWriter(&stream)?;
    writer.WriteBytes(&picture.bytes)?;
    writer.StoreAsync()?.join()?;
    writer.DetachStream()?;
    stream.Seek(0)?;
    let bitmap = BitmapDecoder::CreateAsync(&stream)?.join()?.GetSoftwareBitmapAsync()?.join()?;
    let engine = OcrEngine::TryCreateFromUserProfileLanguages()?;
    let mut all = Vec::new();
    for line in engine.RecognizeAsync(&bitmap)?.join()?.Lines()? {
        let mut place: Option<(f32, f32, f32, f32)> = None;
        for word in line.Words()? {
            let r = word.BoundingRect()?;
            let (l, t, right, bottom) = place.unwrap_or((r.X, r.Y, r.X, r.Y));
            place = Some((l.min(r.X), t.min(r.Y), right.max(r.X + r.Width), bottom.max(r.Y + r.Height)));
        }
        let (l, t, r, b) = place.unwrap_or_default();
        let (from, to) = (picture.to_desktop(l.into(), t.into()), picture.to_desktop(r.into(), b.into()));
        all.push((line.Text()?.to_string_lossy(), Area::new(from.x, from.y, (to.x - from.x).max(1), (to.y - from.y).max(1))));
    }
    Ok(all)
}
