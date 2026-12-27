//! Puts a text on the clipboard for a single paste, and then puts back what the user
//! had there.
//!
//! The text itself is only handed out when somebody asks for it. That way Glider knows
//! the moment it was pasted, and does not have to guess how long to wait before putting
//! the old content back. Guessing wrong would paste the user's own content somewhere.

use std::cell::RefCell;
use std::sync::Once;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

use glider_core::{Outcome, Stop};
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{HSTRING, PCWSTR, w};

use crate::act::{Tried, wait_for};
use crate::messages::is_answering;
use crate::win::{Handle, owner, wide};

const TEXT: u32 = 13; // CF_UNICODETEXT
/// More than this is not copied away just for a paste.
const MOST_BYTES: usize = 48 << 20;
/// Getting ready means copying what is there, which its program may have to make first.
const READY_LIMIT: Duration = Duration::from_millis(2500);
const KEEP_LIMIT: Duration = Duration::from_millis(1500);
/// How long a program may take to come for the text once it was told to paste.
const TAKE_LIMIT: Duration = Duration::from_millis(1800);
/// Some programs fetch it twice.
const TAKE_AGAIN: Duration = Duration::from_millis(120);
/// If another program looked at the clipboard first, nobody tells us about the paste itself.
const TAKE_UNSEEN: Duration = Duration::from_millis(700);
/// A program that hangs may still paste when it wakes up. If the user's own content were
/// back by then, that would end up in there.
const HUNG_LIMIT: Duration = Duration::from_secs(8);

/// What came of a loan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lent {
    /// Somebody took the text, so it is on its way into the program.
    Taken,
    /// Nobody did, so nothing can have been pasted.
    NotTaken,
    /// The clipboard could not be used without losing what is on it.
    Unavailable,
}

/// Lends `text` to the clipboard while `paste` tells a program to paste. `paste` only says
/// no if the order surely did not get through. `reader` is the window that gets it.
pub fn lend(text: &str, reader: Handle, stop: &Stop, paste: impl FnOnce() -> Tried<bool>) -> Tried<Lent> {
    let (tell_ready, ready) = channel();
    let (tell_struck, struck) = channel();
    let (tell_end, end) = channel();
    let text = wide(&text.replace('\n', "\r\n"));
    // This thread finishes on its own whatever happens here, because the clipboard has
    // to go back to the user.
    let work = move || {
        let _ = tell_end.send(stand_in(text, reader, &tell_ready, &struck));
    };
    let started = std::thread::Builder::new().name("glider-hands-clipboard".into()).spawn(work);
    if started.is_err() || wait_for(&ready, READY_LIMIT, stop)?.is_none() {
        return Ok(Lent::Unavailable);
    }
    let order = paste();
    // Told to stop right after the order, the text still has to stay until it is taken.
    let _ = tell_struck.send(!matches!(order, Ok(false)));
    order?;
    match wait_for(&end, TAKE_LIMIT + READY_LIMIT, stop)? {
        Some(true) => Ok(Lent::Taken),
        Some(false) => Ok(Lent::NotTaken),
        None => Err(Outcome::failed("the program does not react right now, so the text may only show up later; look again in a moment")),
    }
}

/// The whole loan, from copying the old content to putting it back. True if the text was taken.
fn stand_in(text: Vec<u16>, reader: Handle, ready: &Sender<()>, struck: &Receiver<bool>) -> bool {
    let Some(window) = OfferWindow::open(text, owner(reader).0) else { return false };
    let Some(before) = keep(&window) else { return false };
    // If nobody listens any more, getting ready took too long, and there will be no paste.
    let taken = offer(&window, before.state) && ready.send(()).is_ok() && wait_until_taken(struck, reader);
    put_back(&window, &before.content);
    taken
}

/// What this thread's window has to give, and what happened to it.
#[derive(Default)]
struct Offer {
    text: Vec<u16>,
    reader: u32,
    taken: Option<Instant>,
    taken_by_reader: bool,
}

thread_local! {
    static OFFER: RefCell<Offer> = RefCell::default();
}

/// Windows asks this window for the text at the moment of pasting. Nobody sees it.
struct OfferWindow(HWND);

impl OfferWindow {
    fn open(text: Vec<u16>, reader: u32) -> Option<OfferWindow> {
        const CLASS: PCWSTR = w!("GliderClipboard");
        static KNOWN: Once = Once::new();
        let module = unsafe { GetModuleHandleW(None) }.ok()?;
        KNOWN.call_once(|| {
            let class = WNDCLASSW { lpfnWndProc: Some(answer), hInstance: module.into(), lpszClassName: CLASS, ..Default::default() };
            unsafe { RegisterClassW(&class) };
        });
        OFFER.set(Offer { text, reader, ..Offer::default() });
        let window = unsafe {
            CreateWindowExW(WINDOW_EX_STYLE(0), CLASS, None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(module.into()), None)
        };
        window.ok().map(OfferWindow)
    }

    /// Another program may have the clipboard open, usually only for a blink.
    fn open_clipboard(&self) -> Option<OpenedClipboard> {
        for _ in 0..40 {
            if unsafe { OpenClipboard(Some(self.0)) }.is_ok() {
                return Some(OpenedClipboard);
            }
            std::thread::sleep(Duration::from_millis(12));
        }
        None
    }

    fn owns_the_clipboard(&self) -> bool {
        unsafe { GetClipboardOwner() }.is_ok_and(|now| now == self.0)
    }
}

impl Drop for OfferWindow {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

struct OpenedClipboard;

impl Drop for OpenedClipboard {
    fn drop(&mut self) {
        let _ = unsafe { CloseClipboard() };
    }
}

unsafe extern "system" fn answer(h: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if message == WM_RENDERFORMAT && w.0 as u32 == TEXT {
        hand_over();
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(h, message, w, l) }
}

fn hand_over() {
    let asking = unsafe { GetOpenClipboardWindow() }.map(|w| owner(w.0 as Handle).0).unwrap_or(0);
    OFFER.with_borrow_mut(|offer| {
        let bytes: Vec<u8> = offer.text.iter().flat_map(|unit| unit.to_le_bytes()).collect();
        set(TEXT, &bytes);
        offer.taken = Some(Instant::now());
        // Some programs open the clipboard without saying who they are.
        offer.taken_by_reader |= asking == offer.reader || asking == 0;
    });
}

fn wait_until_taken(struck: &Receiver<bool>, reader: Handle) -> bool {
    let mut pasted_at = None;
    let mut until = Instant::now() + READY_LIMIT + TAKE_LIMIT;
    loop {
        listen(Duration::from_millis(10));
        match struck.try_recv() {
            Ok(true) => {
                pasted_at = Some(Instant::now());
                until = Instant::now() + TAKE_LIMIT;
            }
            Ok(false) => return false,
            // Whoever wanted to paste gave up waiting for the clipboard to be ready.
            Err(TryRecvError::Disconnected) if pasted_at.is_none() => return false,
            Err(_) => {}
        }
        let (taken, by_reader) = OFFER.with_borrow(|o| (o.taken, o.taken_by_reader));
        if let (Some(pasted), Some(taken)) = (pasted_at, taken)
            && taken.max(pasted).elapsed() >= if by_reader { TAKE_AGAIN } else { TAKE_UNSEEN }
        {
            return true;
        }
        if Instant::now() >= until {
            if pasted_at.is_none_or(|at| at.elapsed() > HUNG_LIMIT) || is_answering(reader) {
                return false;
            }
            until = Instant::now() + TAKE_UNSEEN;
        }
    }
}

/// Lets Windows deliver questions to this thread's window for a while.
fn listen(time: Duration) {
    unsafe {
        MsgWaitForMultipleObjectsEx(None, time.as_millis() as u32, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        let mut message = MSG::default();
        while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
            DispatchMessageW(&message);
        }
    }
}

struct Kept {
    format: u32,
    bytes: Vec<u8>,
}

/// What was on the clipboard.
struct Before {
    content: Vec<Kept>,
    /// Windows counts every change of the clipboard. This is the count that was copied.
    state: u32,
}

/// Copies what is on the clipboard. `None` if it is too much, or cannot be read: what
/// Glider has no copy of, it must not throw away.
fn keep(window: &OfferWindow) -> Option<Before> {
    let maker = unsafe { GetClipboardOwner() }.unwrap_or_default();
    if !maker.is_invalid() && unsafe { IsHungAppWindow(maker) }.as_bool() {
        return None;
    }
    let _open = window.open_clipboard()?;
    let started = Instant::now();
    let mut kept: Vec<Kept> = Vec::new();
    let mut room = MOST_BYTES;
    let mut format = 0;
    let mut is_empty = true;
    loop {
        format = unsafe { EnumClipboardFormats(format) };
        if format == 0 {
            let state = unsafe { GetClipboardSequenceNumber() };
            return (is_empty || !kept.is_empty()).then_some(Before { content: kept, state });
        }
        is_empty = false;
        let bytes = if can_be_copied(format, &name_of(format)) { bytes_of(format) } else { None };
        match bytes {
            Some(bytes) => {
                room = room.checked_sub(bytes.len())?;
                kept.push(Kept { format, bytes });
            }
            None if would_be_missed(format) => return None,
            None => {}
        }
        if started.elapsed() > KEEP_LIMIT {
            return None;
        }
    }
}

/// Text, pictures and files are what people copy. Programs add many more formats, and
/// often fail to deliver one of those.
fn would_be_missed(format: u32) -> bool {
    const PICTURE: u32 = 8;
    const FILES: u32 = 15;
    const NEWER_PICTURE: u32 = 17;
    matches!(format, TEXT | PICTURE | FILES | NEWER_PICTURE)
}

/// Most formats are plain memory. Pictures come a second time as plain memory, so the
/// kinds that are not can be left out.
fn can_be_copied(format: u32, name: &str) -> bool {
    const NOT_MEMORY: [u32; 9] = [2, 3, 9, 14, 0x80, 0x81, 0x82, 0x83, 0x8E];
    const LIVE_LINKS: [&str; 4] = ["DataObject", "Ole Private Data", "FileContents", "OlePrivateData"];
    let private = (0x0200..=0x03FF).contains(&format);
    !private && !NOT_MEMORY.contains(&format) && !LIVE_LINKS.contains(&name)
}

fn name_of(format: u32) -> String {
    let mut text = [0u16; 128];
    let length = unsafe { GetClipboardFormatNameW(format, &mut text) };
    String::from_utf16_lossy(&text[..length.max(0) as usize])
}

fn bytes_of(format: u32) -> Option<Vec<u8>> {
    let memory = HGLOBAL(unsafe { GetClipboardData(format) }.ok()?.0);
    unsafe {
        let size = GlobalSize(memory);
        let start = GlobalLock(memory).cast::<u8>();
        if start.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts(start, size).to_vec();
        let _ = GlobalUnlock(memory);
        Some(bytes)
    }
}

/// Puts plain memory on the opened clipboard, which owns it from then on.
fn set(format: u32, bytes: &[u8]) -> bool {
    unsafe {
        let Ok(memory) = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1)) else { return false };
        let start = GlobalLock(memory).cast::<u8>();
        if !start.is_null() {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), start, bytes.len());
            let _ = GlobalUnlock(memory);
            if SetClipboardData(format, Some(HANDLE(memory.0))).is_ok() {
                return true;
            }
        }
        let _ = GlobalFree(Some(memory));
        false
    }
}

fn offer(window: &OfferWindow, copied_state: u32) -> bool {
    let Some(_open) = window.open_clipboard() else { return false };
    // Somebody may have copied something since, and there is no copy of that.
    if unsafe { GetClipboardSequenceNumber() } != copied_state || unsafe { EmptyClipboard() }.is_err() {
        return false;
    }
    // Without data this only announces the text. The empty answer looks like an error but is none.
    let _ = unsafe { SetClipboardData(TEXT, None) };
    keep_out_of_history();
    unsafe { IsClipboardFormatAvailable(TEXT) }.is_ok()
}

/// Asks clipboard histories and the cloud clipboard to look away: neither what Glider
/// types nor a second copy of the user's own content belongs there.
fn keep_out_of_history() {
    for name in ["ExcludeClipboardContentFromMonitorProcessing", "CanIncludeInClipboardHistory", "CanUploadToCloudClipboard", "Clipboard Viewer Ignore"] {
        let format = unsafe { RegisterClipboardFormatW(&HSTRING::from(name)) };
        if format != 0 {
            set(format, &0u32.to_le_bytes());
        }
    }
}

fn put_back(window: &OfferWindow, before: &[Kept]) {
    // Whoever copied something meanwhile wants to keep that.
    if !window.owns_the_clipboard() {
        return;
    }
    let Some(_open) = window.open_clipboard() else { return };
    if !window.owns_the_clipboard() || unsafe { EmptyClipboard() }.is_err() {
        return;
    }
    for kept in before {
        set(kept.format, &kept.bytes);
    }
    if !before.is_empty() {
        keep_out_of_history();
    }
}

#[cfg(test)]
#[path = "clipboard_tests.rs"]
mod tests;
