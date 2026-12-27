//! The tiny window, and the two threads behind it: one looks where it belongs, this one stands there.

use std::cell::RefCell;
use std::sync::atomic::AtomicU8;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, SelectObject};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    CHILDID_SELF, CreateWindowExW, DefWindowProcW, DispatchMessageW, EVENT_OBJECT_LOCATIONCHANGE, GetMessageW, HWND_TOPMOST, IDC_ARROW, KillTimer, LoadCursorW, MA_NOACTIVATE, MSG, OBJID_WINDOW, PostMessageW, RegisterClassW, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOSIZE,
    SetTimer, SetWindowPos, ShowWindow, ULW_ALPHA, UpdateLayeredWindow, WINEVENT_OUTOFCONTEXT, WM_APP, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::w;

use crate::find::{Finder, Place, Rect, window_rect};
use crate::{Look, paint, read};

/// So often it is looked where the message box is while things move, and after a while without a change.
const EVERY: Duration = Duration::from_millis(200);
const CALM: Duration = Duration::from_millis(800);
const TRIES: u32 = 10;
/// Nobody works with the app now, so more rarely.
const SELDOM: Duration = Duration::from_millis(1500);
const FOUND: u32 = WM_APP + 1;
const MOVES: usize = 1;

struct Here {
    window: HWND,
    hidden: bool,
    look: Arc<AtomicU8>,
    pressed: Box<dyn Fn()>,
    found: Arc<Mutex<Option<Place>>>,
    place: Option<Place>,
    is_over: bool,
    hover: f32,
    began: Instant,
    shown: Option<(Rect, Look, bool, u32, u32)>,
}

thread_local! {
    static HERE: RefCell<Option<Here>> = const { RefCell::new(None) };
}

pub fn run(look: &Arc<AtomicU8>, hidden: bool, pressed: Box<dyn Fn() + Send>, ready: Sender<()>) {
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let Ok(module) = GetModuleHandleW(None) else { return };
        let class = WNDCLASSW { lpfnWndProc: Some(hears), hInstance: module.into(), lpszClassName: w!("GliderSpot"), hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), ..Default::default() };
        RegisterClassW(&class);
        let style = WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
        let Ok(window) = CreateWindowExW(style, w!("GliderSpot"), w!("Glider"), WS_POPUP, 0, 0, 1, 1, None, None, Some(module.into()), None) else { return };
        let found = Arc::<Mutex<Option<Place>>>::default();
        HERE.with_borrow_mut(|h| {
            *h = Some(Here { window, hidden, look: look.clone(), pressed, found: found.clone(), place: None, is_over: false, hover: 0.0, began: Instant::now(), shown: None });
        });
        // Whoever drags the app's window sees the sign go with it.
        SetWinEventHook(EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE, None, Some(moved), 0, 0, WINEVENT_OUTOFCONTEXT);
        let to = window.0 as isize;
        let _ = std::thread::Builder::new().name("glider spot finder".into()).spawn(move || search(to, &found, ready));
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            DispatchMessageW(&m);
        }
    }
}

fn search(to: isize, found: &Mutex<Option<Place>>, ready: Sender<()>) {
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    // Windows refuses while another part of Glider starts the same service.
    let Some(mut finder) = (0..TRIES).find_map(|n| {
        std::thread::sleep(EVERY * n);
        Finder::new().ok()
    }) else {
        return;
    };
    let _ = ready.send(());
    let (mut last, mut pause) = (None, EVERY);
    loop {
        let began = Instant::now();
        let place = finder.look();
        *found.lock().unwrap_or_else(|e| e.into_inner()) = place;
        let _ = unsafe { PostMessageW(Some(HWND(to as *mut _)), FOUND, WPARAM(0), LPARAM(0)) };
        // The search is the app's work too. It never takes more than a small part of the time.
        pause = if std::mem::replace(&mut last, place) == place { (pause * 5 / 4).min(CALM) } else { EVERY };
        std::thread::sleep(if place.is_some() { pause } else { SELDOM }.max(began.elapsed() * 12));
    }
}

unsafe extern "system" fn moved(_: HWINEVENTHOOK, _: u32, window: HWND, object: i32, child: i32, _: u32, _: u32) {
    if object != OBJID_WINDOW.0 || child != CHILDID_SELF as i32 {
        return;
    }
    with(|h| {
        let (Some(p), Some(now)) = (h.place, window_rect(window)) else { return };
        if p.window != window.0 as isize || p.home == now {
            return;
        }
        let (dx, dy) = (now[0] - p.home[0], now[1] - p.home[1]);
        if (now[2] - now[0], now[3] - now[1]) == (p.home[2] - p.home[0], p.home[3] - p.home[1]) {
            h.place = Some(Place { home: now, at: [p.at[0] + dx, p.at[1] + dy, p.at[2] + dx, p.at[3] + dy], ..p });
        } else {
            // Another size: everything in it goes elsewhere. The next look knows where.
            h.place = None;
        }
        h.draw();
    });
}

unsafe extern "system" fn hears(window: HWND, message: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    match message {
        FOUND => with(|h| {
            let place = *h.found.lock().unwrap_or_else(|e| e.into_inner());
            // Seen before the window moved on: the next one is better.
            if let Some(p) = place
                && window_rect(HWND(p.window as *mut _)) != Some(p.home)
            {
                return;
            }
            h.place = place;
            h.draw();
        }),
        WM_TIMER => with(Here::draw),
        WM_MOUSEMOVE => with(|h| {
            if !std::mem::replace(&mut h.is_over, true) {
                let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: window, dwHoverTime: 0 };
                let _ = unsafe { TrackMouseEvent(&mut t) };
            }
            h.draw();
        }),
        WM_MOUSELEAVE => with(|h| {
            h.is_over = false;
            h.draw();
        }),
        WM_LBUTTONUP => with(|h| (h.pressed)()),
        // The message box keeps the keys.
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        _ => return unsafe { DefWindowProcW(window, message, a, b) },
    }
    LRESULT(0)
}

fn with(does: impl FnOnce(&mut Here)) {
    HERE.with(|h| {
        // Windows may call while it is being called. The next turn catches up.
        if let Ok(mut h) = h.try_borrow_mut()
            && let Some(h) = h.as_mut()
        {
            does(h);
        }
    });
}

impl Here {
    fn draw(&mut self) {
        if self.hidden {
            return;
        }
        let Some(p) = self.place else {
            if self.shown.take().is_some() {
                let _ = unsafe { ShowWindow(self.window, SW_HIDE) };
            }
            (self.is_over, self.hover) = (false, 0.0);
            return;
        };
        let look = read(&self.look);
        let goal = f32::from(self.is_over);
        self.hover += (goal - self.hover).clamp(-0.16, 0.16);
        let breathes = matches!(look, Look::Starting | Look::Working);
        let breath = if breathes { 0.5 - 0.5 * (self.began.elapsed().as_secs_f32() * std::f32::consts::TAU / 1.4).cos() } else { 0.0 };
        unsafe {
            if breathes || self.hover != goal {
                SetTimer(Some(self.window), MOVES, 16, None);
            } else {
                let _ = KillTimer(Some(self.window), MOVES);
            }
        }
        let now = (p.at, look, p.is_dark, (self.hover * 100.0) as u32, (breath * 100.0) as u32);
        let before = self.shown.replace(now);
        if before == Some(now) {
            return;
        }
        let is_same = before.is_some_and(|b| (b.0[2] - b.0[0], b.0[3] - b.0[1]) == (p.at[2] - p.at[0], p.at[3] - p.at[1]) && (b.1, b.2, b.3, b.4) == (now.1, now.2, now.3, now.4));
        if is_same {
            let _ = unsafe { SetWindowPos(self.window, Some(HWND_TOPMOST), p.at[0], p.at[1], 0, 0, SWP_NOACTIVATE | SWP_NOSIZE) };
            return;
        }
        let (w, h) = ((p.at[2] - p.at[0]).max(1), (p.at[3] - p.at[1]).max(1));
        put(self.window, p.at, w, h, &paint::button(w as usize, h as usize, look, p.is_dark, self.hover, breath));
        if before.is_none() {
            let _ = unsafe { ShowWindow(self.window, SW_SHOWNOACTIVATE) };
        }
    }
}

fn put(window: HWND, at: Rect, w: i32, h: i32, px: &[u8]) {
    unsafe {
        let head = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() };
        let info = BITMAPINFO { bmiHeader: head, ..Default::default() };
        let memory = CreateCompatibleDC(None);
        let mut to = std::ptr::null_mut();
        if let Ok(picture) = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut to, None, 0) {
            // SAFETY: Windows made room for exactly this many pixels of four bytes.
            std::ptr::copy_nonoverlapping(px.as_ptr(), to.cast(), px.len());
            let old = SelectObject(memory, picture.into());
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
            let (place, size, from) = (POINT { x: at[0], y: at[1] }, SIZE { cx: w, cy: h }, POINT::default());
            let _ = UpdateLayeredWindow(window, None, Some(&place), Some(&size), Some(memory), Some(&from), COLORREF(0), Some(&blend), ULW_ALPHA);
            SelectObject(memory, old);
            let _ = DeleteObject(picture.into());
        }
        let _ = DeleteDC(memory);
    }
}
