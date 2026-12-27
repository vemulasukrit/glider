//! Turns a packed picture into plain pixels in the size it is painted at.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use glider_core::Picture;
use windows::Graphics::Imaging::*;
use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};

/// RGBA, not multiplied. The picture keeps its shape and fits into `w` x `h`. Takes a few
/// milliseconds, so not on the thread that draws.
pub fn open(p: &Picture, w: u32, h: u32) -> Result<(Vec<u8>, u32, u32)> {
    open_bytes(&p.bytes, w, h)
}

/// Every kind of picture that Windows can open: PNG, JPEG, WebP, BMP, GIF, HEIC, TIFF, icons.
pub fn open_bytes(bytes: &[u8], w: u32, h: u32) -> Result<(Vec<u8>, u32, u32)> {
    let stream = InMemoryRandomAccessStream::new()?;
    let write = DataWriter::CreateDataWriter(&stream.GetOutputStreamAt(0)?)?;
    write.WriteBytes(bytes)?;
    write.StoreAsync()?.join()?;
    write.FlushAsync()?.join()?;
    let dec = BitmapDecoder::CreateAsync(&stream)?.join().context("this picture does not open")?;
    let (pw, ph) = (dec.PixelWidth()?.max(1), dec.PixelHeight()?.max(1));
    let k = (w as f32 / pw as f32).min(h as f32 / ph as f32);
    let (nw, nh) = (((pw as f32 * k) as u32).max(4), ((ph as f32 * k) as u32).max(4));
    let fit = BitmapTransform::new()?;
    fit.SetScaledWidth(nw)?;
    fit.SetScaledHeight(nh)?;
    fit.SetInterpolationMode(BitmapInterpolationMode::Fant)?;
    let got = dec.GetPixelDataTransformedAsync(BitmapPixelFormat::Rgba8, BitmapAlphaMode::Straight, &fit, ExifOrientationMode::IgnoreExifOrientation, ColorManagementMode::DoNotColorManage)?.join()?;
    Ok((got.DetachPixelData()?.to_vec(), nw, nh))
}

/// Models see nothing more in a larger picture.
const SEEN: u32 = 1568;
const PICTURES: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp", "gif", "heic", "heif", "avif", "tif", "tiff", "ico", "jfif"];

/// Keeps a pasted picture as a file, so that it can be sent, opened and moved like any other.
pub fn keep(bytes: &[u8]) -> Result<PathBuf> {
    let (mut px, w, h) = open_bytes(bytes, 4096, 4096)?;
    save(&mut px, w, h)
}

/// The same picture in a size and kind that models take. None if it is no picture.
pub fn for_model(path: &Path) -> Option<PathBuf> {
    let kind = path.extension()?.to_str()?.to_lowercase();
    if !PICTURES.contains(&kind.as_str()) {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    if let Some(p) = glider_core::picture_of(&bytes)
        && p.w.max(p.h) <= SEEN
        && bytes.len() < 3_000_000
    {
        return Some(path.to_owned());
    }
    let (mut px, w, h) = open_bytes(&bytes, SEEN, SEEN).ok()?;
    save(&mut px, w, h).ok()
}

fn save(px: &mut [u8], w: u32, h: u32) -> Result<PathBuf> {
    for p in px.chunks_exact_mut(4) {
        // See-through parts become white.
        let a = u32::from(p[3]);
        p[..3].iter_mut().for_each(|c| *c = ((u32::from(*c) * a + 255 * (255 - a)) / 255) as u8);
        p[3] = 255;
    }
    let size = tiny_skia::IntSize::from_wh(w, h).context("an empty picture")?;
    let png = tiny_skia::Pixmap::from_vec(px.to_vec(), size).context("an empty picture")?.encode_png()?;
    let folder = glider_core::paths::home().join("pasted");
    std::fs::create_dir_all(&folder)?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_millis());
    let to = folder.join(format!("picture {now}.png"));
    std::fs::write(&to, png)?;
    Ok(to)
}

/// Pictures\\Glider\\name.png, never one that is there already.
pub fn place_for(name: &str) -> Option<PathBuf> {
    let folder = match std::env::var_os("GLIDER_HOME") {
        Some(home) => PathBuf::from(home).join("pictures"),
        None => PathBuf::from(std::env::var_os("USERPROFILE")?).join("Pictures").join("Glider"),
    };
    std::fs::create_dir_all(&folder).ok()?;
    let name: String = name.chars().filter(|c| c.is_alphanumeric() || " -_".contains(*c)).take(60).collect();
    let name = Some(name.trim()).filter(|n| !n.is_empty()).unwrap_or("painting").to_string();
    (1..1000).map(|n| folder.join(if n == 1 { format!("{name}.png") } else { format!("{name} {n}.png") })).find(|p| !p.exists())
}

/// RGBA as a PNG.
pub fn png(px: Vec<u8>, w: u32, h: u32) -> Result<Vec<u8>> {
    let size = tiny_skia::IntSize::from_wh(w, h).context("an empty picture")?;
    Ok(tiny_skia::Pixmap::from_vec(px, size).context("an empty picture")?.encode_png()?)
}

/// The finished painting as a file.
pub fn painted(from: &Picture, (w, h): (u32, u32), to: &Path) -> Result<()> {
    let (px, w, h) = open(from, w, h)?;
    let mut all = glider_screens::paint::Painting::new(&px, w, h)?;
    glider_screens::art::Work::finish(&mut all);
    let png = glider_screens::art::Work::pixels(&all).encode_png()?;
    std::fs::write(to, png).context("the picture folder takes nothing")
}
