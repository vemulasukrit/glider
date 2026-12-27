//! Films a part of the desktop into an MP4 that every program plays. Glider's own things are not in it.

use std::path::Path;
use std::time::{Duration, Instant};

use glider_core::{Area, Stop};
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush, GetDC, HBITMAP, HDC,
    HALFTONE, HGDIOBJ, ReleaseDC, SRCCOPY, SelectObject, SetStretchBltMode, StretchBlt,
};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::UI::WindowsAndMessaging::{CURSOR_SHOWING, CURSORINFO, DI_NORMAL, DrawIconEx, GetCursorInfo, GetIconInfo, ICONINFO};

use super::mf::{Films, pair};
use crate::win::wide_path;

const RATE: u32 = 20;
/// Wider films only get bigger, not clearer.
const WIDEST: i32 = 1920;
/// Windows counts film time in tenths of a microsecond.
const SECOND: i64 = 10_000_000;

fn plain(e: windows::core::Error) -> String {
    format!("The film could not be made: {}", e.message())
}

pub fn film(area: Area, seconds: f32, file: &Path, stop: &Stop) -> Result<(), String> {
    let films = Films::start().map_err(|_| "This Windows has no Media Feature Pack, so it cannot make films.".to_string())?;
    let shrink = (WIDEST as f32 / area.w as f32).min(1.0);
    // The format needs even numbers.
    let even = |n: i32| ((n as f32 * shrink) as i32 & !1).max(64);
    let size = if shrink < 1.0 { (even(area.w), even(area.h)) } else { ((area.w & !1).max(64), (area.h & !1).max(64)) };
    write(&films, area, size, seconds, file, stop).map_err(plain)?.then_some(()).ok_or_else(|| "Stopped.".into())
}

fn write(films: &Films, area: Area, (w, h): (i32, i32), seconds: f32, file: &Path, stop: &Stop) -> windows::core::Result<bool> {
    let bits = (w as u32 * h as u32 * 4).clamp(2_000_000, 14_000_000);
    let kind = |coding: &windows::core::GUID| -> windows::core::Result<IMFMediaType> {
        let k = films.kind()?;
        // SAFETY: plain setters of an object that is ours.
        unsafe {
            k.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            k.SetGUID(&MF_MT_SUBTYPE, coding)?;
            k.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            k.SetUINT64(&MF_MT_FRAME_SIZE, pair(w as u32, h as u32))?;
            k.SetUINT64(&MF_MT_FRAME_RATE, pair(RATE, 1))?;
            k.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
        }
        Ok(k)
    };
    let (coded, raw) = (kind(&MFVideoFormat_H264)?, kind(&MFVideoFormat_RGB32)?);
    let path = wide_path(file);
    let eye = Eye::open(area, w, h)?;
    // SAFETY: all objects are ours and live until the end. A frame is copied into memory of exactly its size.
    unsafe {
        coded.SetUINT32(&MF_MT_AVG_BITRATE, bits)?;
        raw.SetUINT32(&MF_MT_DEFAULT_STRIDE, (w * 4) as u32)?;
        let writer = films.writer(&path)?;
        let stream = writer.AddStream(&coded)?;
        writer.SetInputMediaType(stream, &raw, None)?;
        writer.BeginWriting()?;
        let (began, step) = (Instant::now(), Duration::from_secs(1) / RATE);
        let all = (seconds * RATE as f32).round() as u32;
        let mut n = 0;
        while n < all {
            if stop.is_cancelled() {
                return Ok(false);
            }
            eye.look();
            let bytes = eye.pixels();
            let memory = films.memory(bytes.len() as u32)?;
            let mut to = std::ptr::null_mut();
            memory.Lock(&mut to, None, None)?;
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), to, bytes.len());
            memory.Unlock()?;
            memory.SetCurrentLength(bytes.len() as u32)?;
            // On a slow PC a picture stays longer. The film never gets faster than life.
            let due = (began.elapsed().as_secs_f32() * RATE as f32) as u32;
            let next = due.clamp(n + 1, all);
            let sample = films.sample()?;
            sample.AddBuffer(&memory)?;
            sample.SetSampleTime(i64::from(n) * SECOND / i64::from(RATE))?;
            sample.SetSampleDuration(i64::from(next - n) * SECOND / i64::from(RATE))?;
            writer.WriteSample(stream, &sample)?;
            n = next;
            std::thread::sleep((step * n).saturating_sub(began.elapsed()));
        }
        writer.Finalize()?;
    }
    Ok(true)
}

/// Copies a part of the desktop into a picture in memory, with the mouse on it.
struct Eye {
    area: Area,
    w: i32,
    h: i32,
    screen: HDC,
    own: HDC,
    picture: HBITMAP,
    before: HGDIOBJ,
    bits: *mut u8,
}

impl Eye {
    fn open(area: Area, w: i32, h: i32) -> windows::core::Result<Eye> {
        // Rows from top to bottom, four bytes for each dot.
        let head = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() };
        let about = BITMAPINFO { bmiHeader: head, ..Default::default() };
        let mut bits = std::ptr::null_mut();
        // SAFETY: everything that is made here is given back in `drop`.
        unsafe {
            let screen = GetDC(None);
            let own = CreateCompatibleDC(Some(screen));
            let picture = match CreateDIBSection(Some(own), &about, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(p) => p,
                Err(e) => {
                    let _ = DeleteDC(own);
                    ReleaseDC(None, screen);
                    return Err(e);
                }
            };
            let before = SelectObject(own, picture.into());
            SetStretchBltMode(own, HALFTONE);
            Ok(Eye { area, w, h, screen, own, picture, before, bits: bits.cast() })
        }
    }

    fn look(&self) {
        let a = self.area;
        // SAFETY: the handles are open as long as `self`. If the screen is locked nothing is copied, and the last picture stays.
        unsafe {
            if (self.w, self.h) == (a.w & !1, a.h & !1) {
                let _ = BitBlt(self.own, 0, 0, self.w, self.h, Some(self.screen), a.x, a.y, SRCCOPY);
            } else {
                let _ = StretchBlt(self.own, 0, 0, self.w, self.h, Some(self.screen), a.x, a.y, a.w, a.h, SRCCOPY);
            }
            self.mouse();
            let _ = GdiFlush();
        }
    }

    unsafe fn mouse(&self) {
        let mut c = CURSORINFO { cbSize: size_of::<CURSORINFO>() as u32, ..Default::default() };
        unsafe {
            if GetCursorInfo(&mut c).is_err() || c.flags != CURSOR_SHOWING {
                return;
            }
            let mut about = ICONINFO::default();
            if GetIconInfo(c.hCursor.into(), &mut about).is_err() {
                return;
            }
            let _ = DeleteObject(about.hbmMask.into());
            let _ = DeleteObject(about.hbmColor.into());
            let POINT { x, y } = c.ptScreenPos;
            let k = self.w as f32 / self.area.w as f32;
            let at = |v: i32, from: i32, hot: u32| ((v - from) as f32 * k) as i32 - hot as i32;
            let _ = DrawIconEx(self.own, at(x, self.area.x, about.xHotspot), at(y, self.area.y, about.yHotspot), c.hCursor.into(), 0, 0, 0, None, DI_NORMAL);
        }
    }

    fn pixels(&self) -> &[u8] {
        // SAFETY: Windows made the picture with exactly this many bytes.
        unsafe { std::slice::from_raw_parts(self.bits, (self.w * self.h * 4) as usize) }
    }
}

impl Drop for Eye {
    fn drop(&mut self) {
        // SAFETY: each was made in `open` and is given back once.
        unsafe {
            SelectObject(self.own, self.before);
            let _ = DeleteObject(self.picture.into());
            let _ = DeleteDC(self.own);
            ReleaseDC(None, self.screen);
        }
    }
}

/// Width, height and seconds of a film.
#[cfg(test)]
pub fn about(file: &Path) -> windows::core::Result<(u32, u32, f64)> {
    let films = Films::start()?;
    // SAFETY: only reads from a reader that is ours.
    unsafe {
        let reader = films.reader(&wide_path(file))?;
        let size = reader.GetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32)?.GetUINT64(&MF_MT_FRAME_SIZE)?;
        let long = reader.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)?;
        Ok(((size >> 32) as u32, size as u32, u64::try_from(&long)? as f64 / SECOND as f64))
    }
}
