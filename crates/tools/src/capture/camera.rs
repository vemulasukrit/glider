//! One look through the camera, for something the user holds up. What it sees is on the screen the whole time, and the
//! camera goes off by itself after a few seconds.

use std::time::{Duration, Instant};

use glider_core::{Area, Picture, Stop};
use windows::Win32::Media::MediaFoundation::*;

use super::mf::Films;
use super::preview::Preview;

/// The first pictures are dark, because the camera still gets used to the light.
const WARM: Duration = Duration::from_millis(1200);
/// The user needs a moment to hold it still.
const LEAST: Duration = Duration::from_millis(3000);
const LONGEST: Duration = Duration::from_millis(8000);

struct Shot {
    w: u32,
    h: u32,
    /// Blue, green, red and one empty byte, from top to bottom.
    px: Vec<u8>,
}

fn plain(e: windows::core::Error) -> String {
    match e.code().0 as u32 {
        0x8007_0005 => "Windows does not let programs use the camera. Settings, Privacy & security, Camera switches it on.".into(),
        0xC00D_3704 | 0xC00D_3EA2 | 0x8007_0020 => "Another program uses the camera now, or it was taken away.".into(),
        _ => format!("The camera did not work: {}", e.message()),
    }
}

/// The sharpest picture of a few seconds. `place` is the part of the screen that is free, and its scale.
pub fn look(place: (Area, f32), stop: &Stop) -> Result<Picture, String> {
    let films = Films::start().map_err(|_| "This Windows has no Media Feature Pack, so the camera cannot be used.".to_string())?;
    let camera = films.cameras().map_err(plain)?.into_iter().next().ok_or("This PC has no camera.")?;
    // SAFETY: the source belongs to us until it is shut down.
    let source: IMFMediaSource = unsafe { camera.ActivateObject() }.map_err(plain)?;
    let shot = watch(&films, &source, place, stop).map_err(plain);
    // The light beside the camera goes out here, whatever happened.
    unsafe {
        let _ = source.Shutdown();
        let _ = camera.ShutdownObject();
    }
    let shot = shot?.ok_or(if stop.is_cancelled() { "Stopped." } else { "The camera sent no picture." })?;
    pack(&shot)
}

fn watch(films: &Films, source: &IMFMediaSource, place: (Area, f32), stop: &Stop) -> windows::core::Result<Option<Shot>> {
    const FIRST: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    let how = films.notes()?;
    let want = films.kind()?;
    // SAFETY: every object is ours, and a buffer is only read while it is locked.
    unsafe {
        how.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
        let reader = films.reader_of(source, &how)?;
        let native = best(&reader, FIRST);
        if let Some(n) = &native {
            let _ = reader.SetCurrentMediaType(FIRST, None, n);
        }
        want.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        want.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
        reader.SetCurrentMediaType(FIRST, None, &want)?;
        let now = reader.GetCurrentMediaType(FIRST)?;
        let size = now.GetUINT64(&MF_MT_FRAME_SIZE)?;
        let (w, h) = ((size >> 32) as u32, size as u32);
        let from_below = now.GetUINT32(&MF_MT_DEFAULT_STRIDE).is_ok_and(|s| (s as i32) < 0);
        let mut preview = Preview::open(place, w, h);
        let began = Instant::now();
        let mut best: Option<(f32, Shot)> = None;
        let mut empty = 0;
        loop {
            let gone = began.elapsed();
            if stop.is_cancelled() {
                return Ok(None);
            }
            if gone > LONGEST || gone > LEAST && best.is_some() {
                return Ok(best.map(|(_, shot)| shot));
            }
            let (mut flags, mut sample) = (0, None);
            reader.ReadSample(FIRST, 0, None, Some(&mut flags), None, Some(&mut sample))?;
            let Some(sample) = sample else {
                empty += 1;
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 || empty > 200 {
                    return Ok(best.map(|(_, shot)| shot));
                }
                std::thread::sleep(Duration::from_millis(10));
                continue;
            };
            let memory = sample.ConvertToContiguousBuffer()?;
            let (mut at, mut long) = (std::ptr::null_mut(), 0);
            memory.Lock(&mut at, None, Some(&mut long))?;
            let row = w as usize * 4;
            let whole = (row * h as usize).min(long as usize);
            let mut px = std::slice::from_raw_parts(at, whole).to_vec();
            memory.Unlock()?;
            px.resize(row * h as usize, 0);
            if from_below {
                px = px.chunks_exact(row).rev().flatten().copied().collect();
            }
            preview.show(&px, (gone.as_secs_f32() / LEAST.as_secs_f32()).min(1.0));
            if gone > WARM {
                let sharp = sharpness(&px, w as usize, h as usize);
                if best.as_ref().is_none_or(|(s, _)| sharp > *s) {
                    best = Some((sharp, Shot { w, h, px }));
                }
            }
        }
    }
}

/// The largest picture up to Full HD that still comes often enough to look alive.
unsafe fn best(reader: &IMFSourceReader, stream: u32) -> Option<IMFMediaType> {
    let mut found: Option<(u64, IMFMediaType)> = None;
    for n in 0..200 {
        let Ok(kind) = (unsafe { reader.GetNativeMediaType(stream, n) }) else { break };
        let (Ok(size), Ok(rate)) = (unsafe { kind.GetUINT64(&MF_MT_FRAME_SIZE) }, unsafe { kind.GetUINT64(&MF_MT_FRAME_RATE) }) else { continue };
        let (w, h, rate) = (size >> 32, size & 0xFFFF_FFFF, (rate >> 32) as f64 / ((rate & 0xFFFF_FFFF).max(1)) as f64);
        if w > 1920 || h > 1200 || rate < 9.0 {
            continue;
        }
        if found.as_ref().is_none_or(|(most, _)| w * h > *most) {
            found = Some((w * h, kind));
        }
    }
    found.map(|(_, kind)| kind)
}

/// How much neighbours differ. Something held still has crisp edges; something that moves does not.
fn sharpness(px: &[u8], w: usize, h: usize) -> f32 {
    let green = |x: usize, y: usize| i32::from(px[(y * w + x) * 4 + 1]);
    let (mut sum, mut count) = (0i64, 0i64);
    for y in (1..h.saturating_sub(1)).step_by(3) {
        for x in (1..w.saturating_sub(1)).step_by(3) {
            let edge = 4 * green(x, y) - green(x - 1, y) - green(x + 1, y) - green(x, y - 1) - green(x, y + 1);
            sum += i64::from(edge * edge);
            count += 1;
        }
    }
    sum as f32 / count.max(1) as f32
}

/// Every dot becomes the middle of all the dots it stands for, so fine writing stays readable.
fn shrunk(px: &[u8], (w, h): (usize, usize), (to_w, to_h): (usize, usize)) -> Vec<u8> {
    let mut out = Vec::with_capacity(to_w * to_h * 3);
    for y in 0..to_h {
        let (y0, y1) = (y * h / to_h, ((y + 1) * h).div_ceil(to_h).min(h));
        for x in 0..to_w {
            let (x0, x1) = (x * w / to_w, ((x + 1) * w).div_ceil(to_w).min(w));
            let mut sum = [0u32; 3];
            for row in y0..y1 {
                for p in px[(row * w + x0) * 4..(row * w + x1) * 4].chunks_exact(4) {
                    (sum[0], sum[1], sum[2]) = (sum[0] + u32::from(p[2]), sum[1] + u32::from(p[1]), sum[2] + u32::from(p[0]));
                }
            }
            let count = ((y1 - y0) * (x1 - x0)) as u32;
            out.extend(sum.map(|s| (s / count) as u8));
        }
    }
    out
}

/// As the JPEG that a model gets, not larger than it can use.
fn pack(shot: &Shot) -> Result<Picture, String> {
    const MOST: f32 = 1400.0;
    let k = (MOST / shot.w.max(shot.h) as f32).min(1.0);
    let (w, h) = ((shot.w as f32 * k) as u32, (shot.h as f32 * k) as u32);
    let small = shrunk(&shot.px, (shot.w as usize, shot.h as usize), (w as usize, h as usize));
    let mut bytes = Vec::new();
    let coder = jpeg_encoder::Encoder::new(&mut bytes, 85);
    coder.encode(&small, w as u16, h as u16, jpeg_encoder::ColorType::Rgb).map_err(|e| format!("The picture could not be packed: {e}"))?;
    let print = bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |n, b| (n ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3));
    Ok(Picture { w, h, covers: Area::default(), bytes: bytes.into(), mime: "image/jpeg", print })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board(size: usize, blur: usize) -> Vec<u8> {
        let dot = |x: usize, y: usize| if (x / 8 + y / 8) % 2 == 0 { 230.0 } else { 20.0 };
        let mut out = Vec::new();
        for y in 0..size {
            for x in 0..size {
                let near: Vec<f32> = (0..=blur).map(|k| dot((x + k).min(size - 1), y)).collect();
                let v = (near.iter().sum::<f32>() / near.len() as f32) as u8;
                out.extend([v, v, v, 0]);
            }
        }
        out
    }

    #[test]
    fn what_is_held_still_wins() {
        let (still, moved) = (sharpness(&board(96, 0), 96, 96), sharpness(&board(96, 7), 96, 96));
        assert!(still > moved * 1.5, "{still} {moved}");
    }

    #[test]
    fn the_picture_is_small_enough_for_a_model() {
        let shot = Shot { w: 1920, h: 1080, px: vec![120; 1920 * 1080 * 4] };
        let p = pack(&shot).unwrap();
        assert_eq!((p.w, p.h, p.mime), (1400, 787, "image/jpeg"));
        assert!(p.bytes.starts_with(&[0xFF, 0xD8]) && p.bytes.len() < 300_000);
    }
}
