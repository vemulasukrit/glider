//! The "clipboard" tool: reads what Ctrl+V would paste, or puts text, a picture or a file there. Every program takes
//! something from the clipboard, so this is the way into all of them.

use std::path::{Path, PathBuf};
use std::time::Duration;

use glider_core::Tool;
use serde_json::json;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, CountClipboardFormats, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{CF_BITMAP, CF_DIB, CF_HDROP, CF_UNICODETEXT, CLIPBOARD_FORMAT};
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE};
use windows::core::{PCWSTR, w};

use crate::Answer;
use crate::ask::Ask;
use crate::risk::cut_in_the_middle;
use crate::win::{wide, with_limit};

/// The program that copied something may have to prepare it first, and may hang.
const LIMIT: Duration = Duration::from_secs(5);
/// Letters in one answer.
const MOST: usize = 12_000;

pub fn tool() -> Tool {
    Tool {
        name: "clipboard".into(),
        about: "Reads what the user copied, or puts text, a picture or any file there. Ctrl+V then puts it into whatever program is open: a painting or a \
                diagram into a slide, a document, a mail or a drawing. Example: {\"do\":\"set\",\"file\":\"C:\\\\cat.png\"}"
            .into(),
        schema: json!({
            "type": "object",
            "properties": {"do": {"type": "string", "enum": ["read", "set"]}, "text": {"type": "string"}, "file": {"type": "string", "description": "full path"}, "svg": {"type": "string", "description": "a drawing"}},
            "required": ["do"]
        }),
    }
}

pub fn call(ask: &Ask) -> Answer {
    if let Some(file) = ask.text(&["file", "path", "picture", "image"]) {
        return work(move || set_file(Path::new(file.trim())));
    }
    // Drawing programs read SVG themselves.
    if let Some(svg) = ask.text(&["svg", "drawing", "script"]) {
        work(move || set(&svg))?;
        return Ok("The clipboard now holds the drawing as SVG. Ctrl+V pastes it.".into());
    }
    let text = ask.text(&["text", "content", "value", "data", "to"]);
    let wants_to_set = match ask.word(&["do", "action", "op", "operation", "mode"]) {
        Some(word) => match word.to_lowercase().as_str() {
            "set" | "write" | "copy" | "put" | "store" => true,
            "clear" | "empty" => return work(|| set("")).map(|()| "The clipboard is empty now.".into()),
            "read" | "get" | "paste" | "show" | "list" => false,
            _ => return Err(format!("\"{word}\" is not something this tool does. Use read or set.")),
        },
        None => text.is_some(),
    };
    if !wants_to_set {
        return work(read).and_then(told);
    }
    let text = text.ok_or("Say what to put there, in text. Example: {\"do\":\"set\",\"text\":\"Hello\"}")?;
    let letters = text.chars().count();
    work(move || set(&text))?;
    Ok(format!("The clipboard now holds this text ({letters} letters). Ctrl+V pastes it."))
}

/// Lays a file there: a picture as a picture, everything else as a copied file.
pub fn put_file(file: PathBuf) -> Answer {
    work(move || set_file(&file))
}

fn work<T: Send + 'static>(work: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    with_limit(LIMIT, work).unwrap_or_else(|| Err("The program that copied this does not answer.".into()))
}

fn told(found: Found) -> Answer {
    Ok(match found {
        Found::Nothing => "The clipboard is empty.".into(),
        Found::Picture => "The clipboard holds a picture and no text.".into(),
        Found::Other => "The clipboard holds something that is not text.".into(),
        Found::Private => return Err("The clipboard holds something marked as private, probably a password. Glider does not read that.".into()),
        Found::Files(files) => {
            let names: Vec<String> = files.iter().take(20).map(|f| f.display().to_string()).collect();
            let more = if files.len() > 20 { format!("\n… and {} more", files.len() - 20) } else { String::new() };
            format!("The clipboard holds {} copied {}:\n{}{more}", files.len(), if files.len() == 1 { "file" } else { "files" }, names.join("\n"))
        }
        Found::Text(text) => format!("The clipboard holds this text ({} letters):\n{}", text.chars().count(), cut_in_the_middle(&text, MOST)),
    })
}

#[derive(Debug, PartialEq)]
enum Found {
    Text(String),
    Files(Vec<PathBuf>),
    Picture,
    /// Password managers mark what they copy.
    Private,
    Other,
    Nothing,
}

fn read() -> Result<Found, String> {
    let _open = Open::new(None)?;
    Ok(if is_private() {
        Found::Private
    } else if has(CF_UNICODETEXT) {
        Found::Text(data(CF_UNICODETEXT.0.into(), text_in).ok_or("The text in the clipboard could not be read.")?)
    } else if has(CF_HDROP) {
        Found::Files(copied_files())
    } else if has(CF_DIB) || has(CF_BITMAP) {
        Found::Picture
    // SAFETY: only counts.
    } else if unsafe { CountClipboardFormats() } > 0 {
        Found::Other
    } else {
        Found::Nothing
    })
}

/// A picture goes in as a picture, everything else as a copied file.
fn set_file(file: &Path) -> Answer {
    if !file.is_absolute() || !file.exists() {
        return Err(format!("There is no {}. Give the full path.", file.display()));
    }
    let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let kind = file.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    let is_picture = ["png", "jpg", "jpeg", "webp", "bmp", "gif", "tif", "tiff", "heic"].contains(&kind.as_str());
    let forms: Vec<(u32, Vec<u8>)> = if is_picture {
        let bytes = std::fs::read(file).map_err(|e| format!("{name} could not be read: {e}"))?;
        let plain = plain_picture(&bytes).map_err(|e| format!("{name} does not open as a picture: {e}"))?;
        // Newer programs take the PNG with its see-through parts, all others the plain one.
        // SAFETY: the name is a constant.
        let png = (kind == "png").then(|| (unsafe { RegisterClipboardFormatW(w!("PNG")) }, bytes));
        png.into_iter().chain([(CF_DIB.0.into(), plain)]).collect()
    } else {
        // DROPFILES: where the names begin, a point, a flag, and that the names are wide. The list ends with an empty name.
        let mut list: Vec<u8> = [20u32, 0, 0, 0, 1].iter().flat_map(|n| n.to_le_bytes()).collect();
        list.extend(wide(file.display().to_string()).iter().chain([&0]).flat_map(|c| c.to_le_bytes()));
        vec![(CF_HDROP.0.into(), list)]
    };
    let owner = Owner::new()?;
    let _open = Open::new(Some(owner.0))?;
    let problem = |_| "Windows did not take it for the clipboard.".to_string();
    // SAFETY: the clipboard is open and ours until `_open` is dropped.
    unsafe { EmptyClipboard() }.map_err(problem)?;
    for (format, bytes) in forms {
        let memory = shared_copy(&bytes).map_err(problem)?;
        // SAFETY: from here on the memory belongs to Windows, unless this fails.
        if let Err(e) = unsafe { SetClipboardData(format, Some(HANDLE(memory.0))) } {
            let _ = unsafe { GlobalFree(Some(memory)) };
            return Err(problem(e));
        }
    }
    Ok(format!("The clipboard now holds {} {name}. Ctrl+V puts it into the open program.", if is_picture { "the picture" } else { "the file" }))
}

/// The picture as CF_DIB wants it: a header, then rows of blue, green, red from the bottom up, on white.
fn plain_picture(bytes: &[u8]) -> windows::core::Result<Vec<u8>> {
    use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat, BitmapTransform, ColorManagementMode, ExifOrientationMode};
    use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};
    let stream = InMemoryRandomAccessStream::new()?;
    let write = DataWriter::CreateDataWriter(&stream.GetOutputStreamAt(0)?)?;
    write.WriteBytes(bytes)?;
    write.StoreAsync()?.join()?;
    write.FlushAsync()?.join()?;
    let dec = BitmapDecoder::CreateAsync(&stream)?.join()?;
    let (w, h) = (dec.OrientedPixelWidth()?, dec.OrientedPixelHeight()?);
    let how = (BitmapPixelFormat::Bgra8, BitmapAlphaMode::Straight, ExifOrientationMode::RespectExifOrientation, ColorManagementMode::ColorManageToSRgb);
    let px = dec.GetPixelDataTransformedAsync(how.0, how.1, &BitmapTransform::new()?, how.2, how.3)?.join()?.DetachPixelData()?;
    // The size of the header, width, height, one plane of 32 bits, and nothing else to say.
    let mut out: Vec<u8> = [40, w, h, 1 | 32 << 16, 0, w * h * 4, 0, 0, 0, 0].iter().flat_map(|n: &u32| n.to_le_bytes()).collect();
    for row in px.chunks_exact((w * 4) as usize).rev() {
        for p in row.chunks_exact(4) {
            let a = u32::from(p[3]);
            out.extend([p[0], p[1], p[2]].map(|c| ((u32::from(c) * a + 255 * (255 - a)) / 255) as u8));
            out.push(255);
        }
    }
    Ok(out)
}

fn set(text: &str) -> Result<(), String> {
    // Programs on Windows expect lines to end like this.
    let text = wide(text.replace("\r\n", "\n").replace('\n', "\r\n"));
    let owner = Owner::new()?;
    let _open = Open::new(Some(owner.0))?;
    let problem = |_| "Windows did not take the text for the clipboard.".to_string();
    // SAFETY: the clipboard is open and ours until `_open` is dropped.
    unsafe { EmptyClipboard() }.map_err(problem)?;
    if text.len() > 1 {
        let memory = shared_copy(&text).map_err(problem)?;
        // SAFETY: from here on the memory belongs to Windows, unless this fails.
        if let Err(e) = unsafe { SetClipboardData(CF_UNICODETEXT.0.into(), Some(HANDLE(memory.0))) } {
            let _ = unsafe { GlobalFree(Some(memory)) };
            return Err(problem(e));
        }
    }
    Ok(())
}

/// The clipboard while we use it. All other programs have to wait, so this is short.
struct Open;

impl Open {
    fn new(owner: Option<HWND>) -> Result<Open, String> {
        for _ in 0..50 {
            // SAFETY: closed again in `drop`.
            if unsafe { OpenClipboard(owner) }.is_ok() {
                return Ok(Open);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Err("Another program keeps the clipboard busy. Try again.".into())
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: it was opened by this thread.
        let _ = unsafe { CloseClipboard() };
    }
}

/// Whoever sets the clipboard needs a window. This one can never be seen, and it goes
/// away at once, because other programs would wait for its answers.
struct Owner(HWND);

impl Owner {
    fn new() -> Result<Owner, String> {
        // SAFETY: a plain window of a kind that Windows brings along.
        let window = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None) };
        window.map(Owner).map_err(|e| format!("The clipboard cannot be used right now. {}", e.message()))
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        // SAFETY: made by this thread.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

fn has(format: CLIPBOARD_FORMAT) -> bool {
    has_number(format.0.into())
}

fn has_number(format: u32) -> bool {
    // SAFETY: only asks.
    unsafe { IsClipboardFormatAvailable(format) }.is_ok()
}

/// Password managers and browsers mark passwords in one of these ways.
fn is_private() -> bool {
    let number = |name: &str| {
        let name = wide(name);
        // SAFETY: the name ends with a zero.
        unsafe { RegisterClipboardFormatW(PCWSTR(name.as_ptr())) }
    };
    let is_marked = ["ExcludeClipboardContentFromMonitorProcessing", "Clipboard Viewer Ignore"].iter().any(|name| has_number(number(name)));
    let history = number("CanIncludeInClipboardHistory");
    is_marked || has_number(history) && data(history, |bytes| bytes.iter().all(|b| *b == 0)).unwrap_or(true)
}

/// Hands the bytes of one format to `use_it`. The clipboard has to be open.
fn data<T>(format: u32, use_it: impl FnOnce(&[u8]) -> T) -> Option<T> {
    // SAFETY: the memory belongs to the clipboard and stays valid while it is open. It
    // is locked while we look at it, and never read beyond its size.
    unsafe {
        let memory = HGLOBAL(GetClipboardData(format).ok()?.0);
        let start = GlobalLock(memory);
        if start.is_null() {
            return None;
        }
        let result = use_it(std::slice::from_raw_parts(start.cast::<u8>(), GlobalSize(memory)));
        let _ = GlobalUnlock(memory);
        Some(result)
    }
}

/// The text ends at the first zero, not where the memory ends.
fn text_in(bytes: &[u8]) -> String {
    let units = bytes.as_chunks().0.iter().map(|pair| u16::from_le_bytes(*pair)).take_while(|unit| *unit != 0);
    let text: String = char::decode_utf16(units).map(|c| c.unwrap_or('\u{FFFD}')).collect();
    text.replace("\r\n", "\n")
}

fn copied_files() -> Vec<PathBuf> {
    // SAFETY: the list belongs to the clipboard, which is open. Asking without a buffer
    // tells how many names there are, and how long each one is.
    unsafe {
        let Ok(list) = GetClipboardData(CF_HDROP.0.into()) else { return Vec::new() };
        let list = HDROP(list.0);
        let count = DragQueryFileW(list, u32::MAX, None);
        let name = |n| {
            let mut name = vec![0u16; DragQueryFileW(list, n, None) as usize + 1];
            let length = DragQueryFileW(list, n, Some(&mut name)) as usize;
            PathBuf::from(String::from_utf16_lossy(&name[..length]))
        };
        (0..count).map(name).collect()
    }
}

/// Memory of the kind that can be handed to other programs.
fn shared_copy<T: Copy>(text: &[T]) -> windows::core::Result<HGLOBAL> {
    // SAFETY: the new memory has room for the whole text, and nobody else knows it yet.
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, size_of_val(text))?;
        let start = GlobalLock(memory);
        if start.is_null() {
            let _ = GlobalFree(Some(memory));
            return Err(windows::core::Error::from_thread());
        }
        std::ptr::copy_nonoverlapping(text.as_ptr().cast::<u8>(), start.cast(), size_of_val(text));
        let _ = GlobalUnlock(memory);
        Ok(memory)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::in_a_world_of_its_own;

    /// Puts bytes there under the name of a format, the way other programs do.
    fn put(name: &str, bytes: &[u16]) {
        let name = wide(name);
        let owner = Owner::new().unwrap();
        let _open = Open::new(Some(owner.0)).unwrap();
        unsafe {
            let format = RegisterClipboardFormatW(PCWSTR(name.as_ptr()));
            SetClipboardData(format, Some(HANDLE(shared_copy(bytes).unwrap().0))).unwrap();
        }
    }

    #[test]
    fn text_goes_in_and_out() {
        in_a_world_of_its_own("clipboard::tests::text_goes_in_and_out", || {
            set("₹499\nतेज़ 🙂").unwrap();
            assert_eq!(read(), Ok(Found::Text("₹499\nतेज़ 🙂".into())));
            assert!(data(CF_UNICODETEXT.0.into(), |_| ()).is_none(), "it was left open");
            set("").unwrap();
            assert_eq!(read(), Ok(Found::Nothing));
        });
    }

    #[test]
    fn pictures_and_files_go_in() {
        in_a_world_of_its_own("clipboard::tests::pictures_and_files_go_in", || {
            let folder = std::env::temp_dir().join(format!("glider clip {}", std::process::id()));
            std::fs::create_dir_all(&folder).unwrap();
            // Two pixels, red and blue, one above the other.
            let mut bmp: Vec<u8> = b"BM".to_vec();
            bmp.extend([62u32, 0, 54, 40, 1, 2, 1 | 24 << 16, 0, 8, 0, 0, 0, 0].iter().flat_map(|n| n.to_le_bytes()));
            bmp.extend([255, 0, 0, 0, 0, 0, 255, 0]);
            let (picture, part) = (folder.join("two.bmp"), folder.join("part é.step"));
            std::fs::write(&picture, &bmp).unwrap();
            std::fs::write(&part, "x").unwrap();
            assert!(set_file(&picture).unwrap().contains("the picture two.bmp"));
            assert_eq!(read(), Ok(Found::Picture));
            {
                let _open = Open::new(None).unwrap();
                let px = data(CF_DIB.0.into(), |b| b[40..48].to_vec()).unwrap();
                assert_eq!(px, [255, 0, 0, 255, 0, 0, 255, 255], "blue below, red above");
            }
            assert!(set_file(&part).unwrap().contains("the file"));
            assert_eq!(read(), Ok(Found::Files(vec![part])));
            assert!(set_file(Path::new("C:\\no\\such.png")).is_err() && set_file(Path::new("two.bmp")).is_err());
            std::fs::remove_dir_all(folder).unwrap();
        });
    }

    #[test]
    fn passwords_are_not_read() {
        in_a_world_of_its_own("clipboard::tests::passwords_are_not_read", || {
            for (mark, value, is_private) in [
                ("ExcludeClipboardContentFromMonitorProcessing", [0, 0], true),
                ("Clipboard Viewer Ignore", [1, 0], true),
                ("CanIncludeInClipboardHistory", [0, 0], true),
                ("CanIncludeInClipboardHistory", [1, 0], false),
                ("Something Else", [0, 0], false),
            ] {
                set("hunter2").unwrap();
                put(mark, &value);
                let wanted = if is_private { Found::Private } else { Found::Text("hunter2".into()) };
                assert_eq!(read(), Ok(wanted), "{mark}");
            }
            assert!(told(Found::Private).unwrap_err().contains("password"));
        });
    }

    #[test]
    fn a_busy_clipboard_is_waited_for() {
        in_a_world_of_its_own("clipboard::tests::a_busy_clipboard_is_waited_for", || {
            set("x").unwrap();
            let open = Open::new(None).unwrap();
            let (tell, hear) = std::sync::mpsc::channel();
            let station = crate::testing::Station::current();
            let other = std::thread::spawn(move || {
                station.enter();
                tell.send(()).unwrap();
                read()
            });
            hear.recv().unwrap();
            std::thread::sleep(Duration::from_millis(100));
            drop(open);
            assert_eq!(other.join().unwrap(), Ok(Found::Text("x".into())));
        });
    }

    #[test]
    fn answers_are_clear() {
        assert_eq!(told(Found::Text("a\nb".into())).unwrap(), "The clipboard holds this text (3 letters):\na\nb");
        assert_eq!(told(Found::Files(vec!["C:\\a.txt".into()])).unwrap(), "The clipboard holds 1 copied file:\nC:\\a.txt");
        let long = told(Found::Text("x".repeat(100_000))).unwrap();
        assert!(long.contains("100000 letters") && long.len() < 13_000);
        let ask = |input| Ask::read(&input, "text");
        assert!(call(&ask(json!({"do": "set"}))).unwrap_err().contains("in text"));
        assert!(call(&ask(json!({"do": "burn"}))).unwrap_err().contains("read or set"));
    }
}
