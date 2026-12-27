//! Windows messages in, our own events out. They wait in a queue, so nothing of the
//! app ever runs in the middle of a Windows call.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};

use glider_core::Area;
use glider_ui::{Event, Mods, Nav, Pointer};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::Ime::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{DragFinish, DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::PCWSTR;

use crate::pane::Kind;
use crate::pump;

/// Something that happened to one of our windows.
#[derive(Clone, Debug, PartialEq)]
pub struct Heard {
    /// `Pane::id`, or 0 when it is about the whole PC.
    pub pane: isize,
    pub what: What,
}

#[derive(Clone, Debug, PartialEq)]
pub enum What {
    /// Positions are in units from the corner of the window.
    Ui(Event),
    /// The window was moved or resized, in desktop pixels.
    Moved(Area),
    /// It moved to a screen with another scale: pixels per unit, and where Windows wants it.
    Scale(f32, Area),
    Focus(bool),
    Minimised(bool),
    /// Alt+F4 or the taskbar's close.
    Close,
    /// One of our shortcuts, by its number.
    Shortcut(i32),
    /// Files were dropped on the window.
    Dropped(Vec<String>),
    /// Screens were added, removed or changed.
    Screens,
    /// Windows is about to shut down or sign out.
    Leaving,
}

const TICK: usize = 1;
/// How near the edge the main window can be resized, in units.
const EDGE: f32 = 6.0;

struct Known {
    kind: Kind,
    /// The mouse is inside, and Windows will tell when it leaves.
    inside: bool,
    /// The last press: when, where, and how many in a row.
    pressed: (u32, i32, i32, u8),
    /// The first half of a letter that needs two.
    half: Option<u16>,
}

thread_local! {
    static KNOWN: RefCell<HashMap<isize, Known>> = RefCell::default();
    static QUEUE: RefCell<VecDeque<Heard>> = RefCell::default();
    static CARET: Cell<RECT> = Cell::default();
    static SHAPE: Cell<PCWSTR> = const { Cell::new(IDC_ARROW) };
}

pub(crate) fn know(hwnd: HWND, kind: Kind) {
    KNOWN.with_borrow_mut(|k| k.insert(hwnd.0 as isize, Known { kind, inside: false, pressed: (0, 0, 0, 0), half: None }));
}
pub(crate) fn forget(hwnd: HWND) {
    KNOWN.with_borrow_mut(|k| k.remove(&(hwnd.0 as isize)));
}
/// Everything that happened so far. The pump hands it out by itself; this is for the turns that
/// run while Windows holds the loop, see [`crate::set_turn`].
pub fn take() -> Vec<Heard> {
    QUEUE.with_borrow_mut(|q| q.drain(..).collect())
}
pub(crate) fn push(pane: isize, what: What) {
    QUEUE.with_borrow_mut(|q| {
        // Only the last of many mouse moves matters.
        if let (What::Ui(Event::Move { .. }), Some(Heard { pane: p, what: What::Ui(Event::Move { .. }) })) = (&what, q.back())
            && *p == pane
        {
            q.pop_back();
        }
        q.push_back(Heard { pane, what });
    });
}
/// The shape of the mouse over our windows from now on.
pub fn point_with(p: Pointer) {
    SHAPE.set(match p {
        Pointer::Arrow => IDC_ARROW,
        Pointer::Hand => IDC_HAND,
        Pointer::Text => IDC_IBEAM,
    });
}
/// Where the caret is, in pixels of the window with the focus, for the list of choices
/// that phonetic keyboards show.
pub(crate) fn caret(r: RECT) {
    CARET.set(r);
}

fn with<R>(hwnd: HWND, f: impl FnOnce(&mut Known) -> R) -> Option<R> {
    KNOWN.with(|k| k.try_borrow_mut().ok()?.get_mut(&(hwnd.0 as isize)).map(f))
}

fn scale(hwnd: HWND) -> f32 {
    unsafe { GetDpiForWindow(hwnd) }.max(96) as f32 / 96.0
}

/// The paths in a drop, or in files that were copied in Explorer.
pub fn files_of(drop: HDROP) -> Vec<String> {
    let many = unsafe { DragQueryFileW(drop, u32::MAX, None) };
    (0..many)
        .map(|n| {
            let mut name = vec![0u16; unsafe { DragQueryFileW(drop, n, None) } as usize + 1];
            let long = unsafe { DragQueryFileW(drop, n, Some(&mut name)) } as usize;
            String::from_utf16_lossy(&name[..long])
        })
        .filter(|p| !p.is_empty())
        .collect()
}

fn spot(l: LPARAM) -> (i32, i32) {
    ((l.0 & 0xffff) as i16 as i32, (l.0 >> 16 & 0xffff) as i16 as i32)
}

pub(crate) unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let Some(kind) = with(hwnd, |k| k.kind) else { return unsafe { DefWindowProcW(hwnd, msg, w, l) } };
    let id = hwnd.0 as isize;
    let tell = |what| push(id, what);
    match msg {
        // The whole window is ours: no title bar and no frame.
        WM_NCCALCSIZE if kind == Kind::Window && w.0 != 0 => {
            unsafe { keep_inside_screen(hwnd, l) };
            return LRESULT(0);
        }
        WM_NCHITTEST if kind == Kind::Window => return LRESULT(unsafe { edge(hwnd, l) } as isize),
        WM_NCHITTEST if kind == Kind::Float => return LRESULT(HTCLIENT as isize),
        WM_MOUSEACTIVATE if kind != Kind::Window => return LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => return LRESULT(1),
        WM_DROPFILES => {
            let drop = HDROP(w.0 as *mut _);
            let files = files_of(drop);
            unsafe { DragFinish(drop) };
            tell(What::Dropped(files));
            return LRESULT(0);
        }
        WM_SETCURSOR if l.0 as u32 & 0xffff == HTCLIENT => {
            unsafe { SetCursor(LoadCursorW(None, SHAPE.get()).ok()) };
            return LRESULT(1);
        }
        WM_PAINT => {
            // Only this pair ends the request. After ValidateRect alone Windows may ask for ever.
            let mut p = PAINTSTRUCT::default();
            unsafe {
                BeginPaint(hwnd, &mut p);
                let _ = EndPaint(hwnd, &p);
            }
            return LRESULT(0);
        }
        WM_GETMINMAXINFO if kind == Kind::Window => {
            let k = scale(hwnd);
            unsafe { (*(l.0 as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: (760.0 * k) as i32, y: (480.0 * k) as i32 } };
            return LRESULT(0);
        }
        WM_WINDOWPOSCHANGED => {
            let p = unsafe { &*(l.0 as *const WINDOWPOS) };
            if kind == Kind::Window && !unsafe { IsIconic(hwnd) }.as_bool() && !(p.flags.contains(SWP_NOMOVE) && p.flags.contains(SWP_NOSIZE)) {
                tell(What::Moved(client(hwnd)));
            }
        }
        WM_SIZE => {
            tell(What::Minimised(w.0 as u32 == SIZE_MINIMIZED));
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            let r = unsafe { *(l.0 as *const RECT) };
            tell(What::Scale((w.0 & 0xffff).max(96) as f32 / 96.0, Area { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top }));
            return LRESULT(0);
        }
        WM_DISPLAYCHANGE => push(0, What::Screens),
        // Moving a window runs a loop inside Windows. The timer keeps us drawing meanwhile.
        WM_ENTERSIZEMOVE => {
            unsafe { SetTimer(Some(hwnd), TICK, 8, None) };
        }
        WM_EXITSIZEMOVE => {
            let _ = unsafe { KillTimer(Some(hwnd), TICK) };
        }
        WM_TIMER if w.0 == TICK => {
            pump::turn();
            return LRESULT(0);
        }
        WM_SETFOCUS => tell(What::Focus(true)),
        WM_KILLFOCUS => tell(What::Focus(false)),
        WM_CLOSE => {
            tell(What::Close);
            return LRESULT(0);
        }
        WM_ENDSESSION if w.0 != 0 => {
            push(0, What::Leaving);
            // There is no later: Windows ends the program when this returns.
            pump::turn();
            return LRESULT(0);
        }
        _ => {
            if mouse(hwnd, msg, w, l) || keyboard(hwnd, msg, w, l) {
                return LRESULT(0);
            }
            // Our own text shows the letters being composed, so Windows must not.
            if msg == WM_IME_SETCONTEXT {
                return unsafe { DefWindowProcW(hwnd, msg, w, LPARAM(l.0 & !(ISC_SHOWUICOMPOSITIONWINDOW as isize))) };
            }
        }
    }
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}

/// The window's inside, in desktop pixels.
fn client(hwnd: HWND) -> Area {
    let mut r = RECT::default();
    let mut p = POINT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut r);
        let _ = ClientToScreen(hwnd, &mut p);
    }
    Area { x: p.x, y: p.y, w: r.right, h: r.bottom }
}

/// A maximised window sticks out over the screen by the width of the frame we do not have.
unsafe fn keep_inside_screen(hwnd: HWND, l: LPARAM) {
    unsafe {
        if !IsZoomed(hwnd).as_bool() {
            return;
        }
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info).as_bool() {
            (*(l.0 as *mut NCCALCSIZE_PARAMS)).rgrc[0] = info.rcWork;
        }
    }
}

unsafe fn edge(hwnd: HWND, l: LPARAM) -> u32 {
    if unsafe { IsZoomed(hwnd) }.as_bool() {
        return HTCLIENT;
    }
    let (a, (x, y)) = (client(hwnd), spot(l));
    let e = (EDGE * scale(hwnd)) as i32;
    let (left, right) = (x < a.x + e, x >= a.x + a.w - e);
    let (top, bottom) = (y < a.y + e, y >= a.y + a.h - e);
    match (left, right, top, bottom) {
        (true, _, true, _) => HTTOPLEFT,
        (_, true, true, _) => HTTOPRIGHT,
        (true, _, _, true) => HTBOTTOMLEFT,
        (_, true, _, true) => HTBOTTOMRIGHT,
        (true, ..) => HTLEFT,
        (_, true, ..) => HTRIGHT,
        (_, _, true, _) => HTTOP,
        (.., true) => HTBOTTOM,
        _ => HTCLIENT,
    }
}

fn mouse(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> bool {
    let k = scale(hwnd);
    let (px, py) = spot(l);
    let (x, y) = (px as f32 / k, py as f32 / k);
    let tell = |e| push(hwnd.0 as isize, What::Ui(e));
    match msg {
        WM_MOUSEMOVE => {
            if with(hwnd, |k| !std::mem::replace(&mut k.inside, true)) == Some(true) {
                let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                let _ = unsafe { TrackMouseEvent(&mut t) };
            }
            tell(Event::Move { x, y });
        }
        WM_MOUSELEAVE => {
            with(hwnd, |k| k.inside = false);
            tell(Event::Leave);
        }
        WM_LBUTTONDOWN => {
            // The keyboard may be in the browser inside this window.
            if with(hwnd, |k| k.kind) == Some(Kind::Window) && unsafe { GetFocus() } != hwnd {
                let _ = unsafe { SetFocus(Some(hwnd)) };
            }
            unsafe { SetCapture(hwnd) };
            let now = unsafe { GetMessageTime() } as u32;
            let clicks = with(hwnd, |s| {
                let (at, ox, oy, n) = s.pressed;
                let again = now.wrapping_sub(at) <= unsafe { GetDoubleClickTime() } && (px - ox).abs() < 5 && (py - oy).abs() < 5;
                let n = if again { n % 3 + 1 } else { 1 };
                s.pressed = (now, px, py, n);
                n
            });
            tell(Event::Down { x, y, clicks: clicks.unwrap_or(1), shift: held(VK_SHIFT) });
        }
        WM_LBUTTONUP => {
            let _ = unsafe { ReleaseCapture() };
            tell(Event::Up { x, y });
        }
        WM_RBUTTONUP => tell(Event::Alt { x, y }),
        WM_MOUSEWHEEL => {
            // The wheel gives desktop positions. Turned away from the hand it counts up, and the page goes up.
            let a = client(hwnd);
            let turns = (w.0 >> 16 & 0xffff) as i16 as f32 / 120.0;
            tell(Event::Wheel { x: (px - a.x) as f32 / k, y: (py - a.y) as f32 / k, dy: turns * -60.0 });
        }
        _ => return false,
    }
    true
}

fn held(key: VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(key.0 as i32) < 0 }
}

fn mods() -> Mods {
    Mods { ctrl: held(VK_CONTROL), shift: held(VK_SHIFT), alt: held(VK_MENU) }
}

fn nav(key: u16, m: Mods) -> Option<Nav> {
    Some(match VIRTUAL_KEY(key) {
        VK_LEFT => Nav::Left,
        VK_RIGHT => Nav::Right,
        VK_UP => Nav::Up,
        VK_DOWN => Nav::Down,
        VK_HOME => Nav::Home,
        VK_END => Nav::End,
        VK_PRIOR => Nav::PageUp,
        VK_NEXT => Nav::PageDown,
        VK_BACK => Nav::Back,
        VK_DELETE => Nav::Delete,
        VK_RETURN => Nav::Enter,
        VK_TAB => Nav::Tab,
        VK_ESCAPE => Nav::Escape,
        // Ctrl+Alt is AltGr on many keyboards, and types letters.
        _ if m.ctrl && !m.alt && (0x30..=0x5A).contains(&key) => Nav::Letter((key as u8 as char).to_ascii_lowercase()),
        _ => return None,
    })
}

fn keyboard(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> bool {
    let tell = |e| push(hwnd.0 as isize, What::Ui(e));
    match msg {
        WM_KEYDOWN => {
            let m = mods();
            match nav(w.0 as u16, m) {
                Some(n) => tell(Event::Press(n, m)),
                None => return false,
            }
        }
        WM_CHAR => {
            if let Some(text) = with(hwnd, |k| letter(&mut k.half, w.0 as u16)).flatten() {
                tell(Event::Type(text));
            }
        }
        WM_IME_COMPOSITION => {
            let what = l.0 as u32;
            let Some((done, now, caret)) = composed(hwnd, what) else { return false };
            if let Some(t) = done {
                tell(Event::Compose { text: String::new(), caret: 0 });
                tell(Event::Type(t));
            }
            if let Some(text) = now {
                tell(Event::Compose { text, caret });
            }
        }
        WM_IME_STARTCOMPOSITION => {}
        WM_IME_ENDCOMPOSITION => tell(Event::Compose { text: String::new(), caret: 0 }),
        _ => return false,
    }
    true
}

/// Joins letters that Windows sends in two halves, and drops control signs.
fn letter(half: &mut Option<u16>, unit: u16) -> Option<String> {
    if (0xD800..0xDC00).contains(&unit) {
        *half = Some(unit);
        return None;
    }
    let units: Vec<u16> = half.take().into_iter().chain([unit]).collect();
    let text = String::from_utf16(&units).ok()?;
    (!text.chars().any(char::is_control)).then_some(text)
}

/// What a phonetic keyboard has finished, what it is still composing, and the caret in it.
fn composed(hwnd: HWND, what: u32) -> Option<(Option<String>, Option<String>, usize)> {
    unsafe {
        let ime = ImmGetContext(hwnd);
        if ime.is_invalid() {
            return None;
        }
        let read = |kind: IME_COMPOSITION_STRING| {
            let bytes = ImmGetCompositionStringW(ime, kind, None, 0).max(0) as u32;
            let mut buf = vec![0u16; bytes as usize / 2];
            ImmGetCompositionStringW(ime, kind, Some(buf.as_mut_ptr().cast()), bytes);
            buf
        };
        let done = (what & GCS_RESULTSTR.0 != 0).then(|| String::from_utf16_lossy(&read(GCS_RESULTSTR)));
        let mut caret = 0;
        let now = (what & GCS_COMPSTR.0 != 0).then(|| {
            let units = read(GCS_COMPSTR);
            let at = (ImmGetCompositionStringW(ime, GCS_CURSORPOS, None, 0).max(0) as usize).min(units.len());
            caret = String::from_utf16_lossy(&units[..at]).len();
            String::from_utf16_lossy(&units)
        });
        let r = CARET.get();
        let form = CANDIDATEFORM { dwIndex: 0, dwStyle: CFS_EXCLUDE, ptCurrentPos: POINT { x: r.left, y: r.bottom }, rcArea: r };
        let _ = ImmSetCandidateWindow(ime, &form);
        let _ = ImmReleaseContext(hwnd, ime);
        Some((done, now, caret))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_in_two_halves_are_joined() {
        let mut half = None;
        let units: Vec<u16> = "🌍".encode_utf16().collect();
        assert_eq!(letter(&mut half, units[0]), None);
        assert_eq!(letter(&mut half, units[1]), Some("🌍".into()));
        assert_eq!(letter(&mut half, 'न' as u16), Some("न".into()));
        assert_eq!(letter(&mut half, 8), None, "backspace is a key, not a letter");
    }

    #[test]
    fn a_lost_half_does_no_harm() {
        let mut half = Some(0xD83C);
        assert_eq!(letter(&mut half, 'a' as u16), None);
        assert_eq!(letter(&mut half, 'a' as u16), Some("a".into()));
    }

    #[test]
    fn alt_gr_types_and_ctrl_commands() {
        let m = |ctrl, alt| Mods { ctrl, alt, shift: false };
        assert_eq!(nav(b'C' as u16, m(true, false)), Some(Nav::Letter('c')));
        assert_eq!(nav(b'E' as u16, m(true, true)), None);
        assert_eq!(nav(b'E' as u16, m(false, false)), None);
    }

    #[test]
    fn only_the_last_mouse_move_waits() {
        take();
        for x in 0..50 {
            push(7, What::Ui(Event::Move { x: x as f32, y: 0.0 }));
        }
        push(7, What::Ui(Event::Leave));
        assert_eq!(take().len(), 2);
    }

    #[test]
    fn places_left_of_the_main_screen_are_negative() {
        let l = LPARAM(((-20i16 as u16 as u32) | (5u32 << 16)) as i32 as isize);
        assert_eq!(spot(l), (-20, 5));
    }
}
