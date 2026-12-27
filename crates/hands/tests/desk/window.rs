//! The window that gets read, pressed and filled: plain old Windows controls.
//! Reports on its output what really happened to it, so that the checks do not have
//! to believe what Glider says about its own work.

use std::ffi::c_void;
use std::io::BufRead;
use std::process::ExitCode;
use std::sync::atomic::{AtomicI32, AtomicIsize, Ordering};
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_WINDOW, ClientToScreen, HBRUSH, UpdateWindow};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::LogicalToPhysicalPointForPerMonitorDPI;
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{HSTRING, PCWSTR, w};

pub const TITLE: &str = "Glider test window";

const SAVE: u32 = 100;
const ASK: u32 = 101;
const VANISH: u32 = 102;
const RENAME: u32 = 103;
pub const NAME: u32 = 105;
pub const SECRET: u32 = 106;
pub const NOTES: u32 = 107;
const NEWS: u32 = 110;
const SMALL: u32 = 111;
const LARGE: u32 = 112;
const COUNTRY: u32 = 120;
const FRUIT: u32 = 121;
const CITY: u32 = 122;
const TABS: u32 = 140;
const DEEP: u32 = 200;

const HANG: u32 = WM_APP + 1;
const REBUILD: u32 = WM_APP + 2;
const TELL: u32 = WM_APP + 3;
const WHERE: u32 = WM_APP + 4;

static MAIN: AtomicIsize = AtomicIsize::new(0);
static PAPER: AtomicIsize = AtomicIsize::new(0);
static SCROLLED: AtomicI32 = AtomicI32::new(0);

fn main_window() -> HWND {
    HWND(MAIN.load(Ordering::Relaxed) as *mut c_void)
}

fn say(what: &str) {
    println!("{what}");
}

pub fn run() -> ExitCode {
    unsafe {
        let _ = InitCommonControlsEx(&INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_BAR_CLASSES | ICC_TAB_CLASSES | ICC_TREEVIEW_CLASSES | ICC_LISTVIEW_CLASSES | ICC_STANDARD_CLASSES,
        });
        register(w!("GliderTestWindow"), Some(main_proc));
        register(w!("GliderTestScroller"), Some(scroller_proc));
        register(w!("GliderTestQuestion"), Some(question_proc));
        register(w!("GliderTestPaper"), Some(paper_proc));
        let main = make(w!("GliderTestWindow"), TITLE, WS_OVERLAPPEDWINDOW, (60, 40, 860, 700), None, 0);
        MAIN.store(main.0 as isize, Ordering::Relaxed);
        fill(main);
        let _ = ShowWindow(main, SW_SHOWNOACTIVATE);
        let _ = UpdateWindow(main);
        say(&format!("ready {}", main.0 as isize));
        std::thread::spawn(listen);
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            if !IsDialogMessageW(main, &message).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
    ExitCode::SUCCESS
}

/// Orders from the checks, one per line. The window closes when the checks end.
fn listen() {
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let (order, number) = line.split_once(' ').unwrap_or((&line, "0"));
        let number: usize = number.parse().unwrap_or(0);
        let message = match order {
            "hang" => HANG,
            "rebuild" => REBUILD,
            "tell" => TELL,
            "paper" => WHERE,
            _ => continue,
        };
        let _ = unsafe { PostMessageW(Some(main_window()), message, WPARAM(number), LPARAM(0)) };
    }
    std::process::exit(0);
}

unsafe fn register(name: PCWSTR, proc: WNDPROC) {
    let class = WNDCLASSW {
        lpfnWndProc: proc,
        lpszClassName: name,
        hInstance: unsafe { GetModuleHandleW(None) }.expect("this module").into(),
        hbrBackground: HBRUSH((COLOR_WINDOW.0 + 1) as usize as *mut c_void),
        ..Default::default()
    };
    assert_ne!(unsafe { RegisterClassW(&class) }, 0);
}

fn make(class: PCWSTR, text: &str, style: WINDOW_STYLE, at: (i32, i32, i32, i32), parent: Option<HWND>, id: u32) -> HWND {
    let menu = (id != 0).then_some(HMENU(id as usize as *mut c_void));
    unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), class, &HSTRING::from(text), style, at.0, at.1, at.2, at.3, parent, menu, None, None) }
        .expect("a control can be made")
}

fn child(parent: HWND, class: PCWSTR, text: &str, style: u32, at: (i32, i32, i32, i32), id: u32) -> HWND {
    make(class, text, WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style), at, Some(parent), id)
}

fn send(h: HWND, message: u32, text: &str) {
    let text = HSTRING::from(text);
    unsafe { SendMessageW(h, message, None, Some(LPARAM(text.as_ptr() as isize))) };
}

fn fill(main: HWND) {
    let tab = WS_TABSTOP.0;
    child(main, w!("BUTTON"), "Save", tab, (20, 20, 90, 28), SAVE);
    child(main, w!("BUTTON"), "Ask something", tab, (120, 20, 120, 28), ASK);
    child(main, w!("BUTTON"), "Vanish", tab, (250, 20, 90, 28), VANISH);
    child(main, w!("BUTTON"), "Play", tab, (350, 20, 90, 28), RENAME);
    let grey = child(main, w!("BUTTON"), "Greyed", tab, (450, 20, 90, 28), 104);
    let _ = unsafe { EnableWindow(grey, false) };

    child(main, w!("STATIC"), "Full name:", 0, (20, 64, 80, 20), 0);
    child(main, w!("EDIT"), "", tab | WS_BORDER.0 | ES_AUTOHSCROLL as u32, (110, 62, 200, 24), NAME);
    child(main, w!("STATIC"), "Secret:", 0, (330, 64, 60, 20), 0);
    child(main, w!("EDIT"), "hunter2", tab | WS_BORDER.0 | (ES_AUTOHSCROLL | ES_PASSWORD) as u32, (400, 62, 160, 24), SECRET);
    child(main, w!("STATIC"), "Notes:", 0, (20, 98, 80, 20), 0);
    let lines = (ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN) as u32;
    child(main, w!("EDIT"), "First line", tab | WS_BORDER.0 | WS_VSCROLL.0 | lines, (110, 96, 450, 70), NOTES);

    child(main, w!("BUTTON"), "Send me news", tab | BS_AUTOCHECKBOX as u32, (20, 180, 160, 22), NEWS);
    child(main, w!("BUTTON"), "Small", tab | WS_GROUP.0 | BS_AUTORADIOBUTTON as u32, (200, 180, 80, 22), SMALL);
    child(main, w!("BUTTON"), "Large", BS_AUTORADIOBUTTON as u32, (290, 180, 80, 22), LARGE);

    child(main, w!("STATIC"), "Country:", 0, (20, 216, 80, 20), 0);
    let country = child(main, w!("COMBOBOX"), "", tab | WS_VSCROLL.0 | CBS_DROPDOWNLIST as u32, (110, 212, 200, 300), COUNTRY);
    for name in ["Brazil", "Canada", "France", "Germany", "India", "Indonesia", "Japan", "Kenya", "Norway", "Peru", "Spain", "United Kingdom", "United States"] {
        send(country, CB_ADDSTRING, name);
    }
    child(main, w!("STATIC"), "City:", 0, (580, 100, 50, 20), 0);
    let city = child(main, w!("COMBOBOX"), "", tab | WS_VSCROLL.0 | (CBS_DROPDOWN | CBS_AUTOHSCROLL) as u32, (640, 96, 180, 200), CITY);
    for name in ["Berlin", "Delhi", "Oslo"] {
        send(city, CB_ADDSTRING, name);
    }
    child(main, w!("STATIC"), "Fruit:", 0, (330, 216, 60, 20), 0);
    let fruit = child(main, w!("LISTBOX"), "Fruit", tab | WS_BORDER.0 | WS_VSCROLL.0 | LBS_NOTIFY as u32, (400, 212, 160, 90), FRUIT);
    for n in 0..60 {
        send(fruit, LB_ADDSTRING, &format!("Fruit {n}"));
    }
    child(main, w!("STATIC"), "Loudness:", 0, (20, 250, 80, 20), 0);
    child(main, TRACKBAR_CLASSW, "Loudness", tab, (110, 246, 200, 30), 130);
    let tabs = child(main, WC_TABCONTROLW, "Views", tab, (580, 20, 250, 60), TABS);
    for (n, name) in ["Mail", "Calendar", "Tasks"].into_iter().enumerate() {
        let mut name: Vec<u16> = name.encode_utf16().chain([0]).collect();
        let item = TCITEMW { mask: TCIF_TEXT, pszText: windows_core::PWSTR(name.as_mut_ptr()), ..Default::default() };
        unsafe { SendMessageW(tabs, TCM_INSERTITEMW, Some(WPARAM(n)), Some(LPARAM(&raw const item as isize))) };
    }

    let scroller = child(main, w!("GliderTestScroller"), "Long form", WS_VSCROLL.0 | WS_BORDER.0, (20, 320, 540, 200), 0);
    for n in 0..20 {
        child(scroller, w!("BUTTON"), &format!("Deep {n}"), 0, (10, 10 + n as i32 * 40, 100, 28), DEEP + n);
    }
    // Like a drawing program: it understands the mouse and keys, and says nothing about itself.
    let paper = child(main, w!("GliderTestPaper"), "", WS_BORDER.0, (580, 320, 250, 200), 0);
    PAPER.store(paper.0 as isize, Ordering::Relaxed);
    let range = SCROLLINFO { cbSize: size_of::<SCROLLINFO>() as u32, fMask: SIF_ALL, nMin: 0, nMax: 820, nPage: 200, ..Default::default() };
    unsafe { SetScrollInfo(scroller, SB_VERT, &range, true) };
}

unsafe extern "system" fn main_proc(h: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let (id, what) = ((w.0 & 0xFFFF) as u32, (w.0 >> 16) as u32);
    let from = HWND(l.0 as *mut c_void);
    match message {
        WM_COMMAND => {
            match (id, what) {
                (SAVE, BN_CLICKED) => say("pressed Save"),
                (ASK, BN_CLICKED) => ask(h),
                (VANISH, BN_CLICKED) => {
                    say("pressed Vanish");
                    let _ = unsafe { DestroyWindow(from) };
                }
                (RENAME, BN_CLICKED) => {
                    let playing = text_of(from) == "Pause";
                    say(if playing { "paused" } else { "playing" });
                    let _ = unsafe { SetWindowTextW(from, if playing { w!("Play") } else { w!("Pause") }) };
                }
                (NEWS, BN_CLICKED) => say(if is_ticked(from) { "news on" } else { "news off" }),
                (SMALL | LARGE, BN_CLICKED) if is_ticked(from) => say(&format!("size {}", text_of(from))),
                (COUNTRY, CBN_SELCHANGE) => say(&format!("country {}", picked(from, CB_GETCURSEL, CB_GETLBTEXT))),
                (CITY, CBN_SELCHANGE) => say(&format!("city {}", picked(from, CB_GETCURSEL, CB_GETLBTEXT))),
                (CITY, CBN_EDITCHANGE) => say(&format!("city typed {}", text_of(from))),
                (FRUIT, LBN_SELCHANGE) => say(&format!("fruit {}", picked(from, LB_GETCURSEL, LB_GETTEXT))),
                (DEEP.., BN_CLICKED) => say(&format!("pressed Deep {}", id - DEEP)),
                _ => {}
            }
            LRESULT(0)
        }
        WM_HSCROLL => {
            say(&format!("loudness {}", unsafe { SendMessageW(from, WM_USER, None, None) }.0));
            LRESULT(0)
        }
        WM_NOTIFY => {
            let note = unsafe { &*(l.0 as *const NMHDR) };
            if note.idFrom == TABS as usize && note.code == TCN_SELCHANGE {
                say(&format!("tab {}", unsafe { SendMessageW(note.hwndFrom, TCM_GETCURSEL, None, None) }.0));
            }
            LRESULT(0)
        }
        HANG => {
            std::thread::sleep(Duration::from_millis(w.0 as u64));
            say("awake again");
            LRESULT(0)
        }
        REBUILD => {
            rebuild_save(h);
            LRESULT(0)
        }
        TELL => {
            let control = unsafe { GetDlgItem(Some(h), w.0 as i32) }.expect("the control");
            say(&format!("has {:?}", text_of(control)));
            LRESULT(0)
        }
        WHERE => {
            let mut area = RECT::default();
            let _ = unsafe { GetWindowRect(HWND(PAPER.load(Ordering::Relaxed) as *mut c_void), &mut area) };
            let (from, to) = (on_screen(area.left, area.top), on_screen(area.right, area.bottom));
            say(&format!("paper at {} {} {} {}", from.x, from.y, to.x - from.x, to.y - from.y));
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(h, message, w, l) },
    }
}

/// This program knows nothing of scaling, so what it calls a pixel can be more than one.
fn on_screen(x: i32, y: i32) -> POINT {
    let mut p = POINT { x, y };
    let _ = unsafe { LogicalToPhysicalPointForPerMonitorDPI(Some(main_window()), &mut p) };
    p
}

/// Tells about every press, letter and turn of the wheel, and where on the screen it was.
unsafe extern "system" fn paper_proc(h: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let what = match message {
        WM_LBUTTONDOWN => "left down",
        WM_LBUTTONUP => "left up",
        WM_RBUTTONUP => "right up",
        WM_MBUTTONDOWN => "middle down",
        WM_MBUTTONUP => "middle up",
        WM_CHAR => {
            say(&format!("paper typed {}", char::from_u32(w.0 as u32).unwrap_or('?')));
            return LRESULT(0);
        }
        _ => return unsafe { DefWindowProcW(h, message, w, l) },
    };
    if message == WM_LBUTTONDOWN {
        let _ = unsafe { SetFocus(Some(h)) };
    }
    let mut p = POINT { x: i32::from(l.0 as u16 as i16), y: i32::from((l.0 >> 16) as u16 as i16) };
    let _ = unsafe { ClientToScreen(h, &mut p) };
    let p = on_screen(p.x, p.y);
    say(&format!("paper {what} {} {}", p.x, p.y));
    LRESULT(0)
}

/// Throws the Save button away and makes a new one in its place, the way web pages do.
fn rebuild_save(main: HWND) {
    let old = unsafe { GetDlgItem(Some(main), SAVE as i32) }.expect("the button");
    let _ = unsafe { DestroyWindow(old) };
    child(main, w!("BUTTON"), "Save", WS_TABSTOP.0, (20, 20, 90, 28), SAVE);
    say("rebuilt");
}

fn text_of(h: HWND) -> String {
    let mut text = [0u16; 2048];
    let length = unsafe { GetWindowTextW(h, &mut text) };
    String::from_utf16_lossy(&text[..length as usize])
}

fn is_ticked(h: HWND) -> bool {
    unsafe { SendMessageW(h, BM_GETCHECK, None, None) }.0 == 1
}

/// The line that is selected in a list or a dropdown.
fn picked(h: HWND, which: u32, text: u32) -> String {
    let mut words = [0u16; 128];
    let length = unsafe {
        let n = SendMessageW(h, which, None, None).0;
        SendMessageW(h, text, Some(WPARAM(n as usize)), Some(LPARAM(words.as_mut_ptr() as isize))).0
    };
    String::from_utf16_lossy(&words[..length.clamp(0, 128) as usize])
}

/// A question that stops the program until it is answered, like "Save changes?".
fn ask(main: HWND) {
    let question = make(w!("GliderTestQuestion"), "Delete everything?", WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_VISIBLE, (200, 200, 320, 160), Some(main), 0);
    child(question, w!("STATIC"), "This removes 3 files for good.", 0, (10, 10, 280, 20), 0);
    child(question, w!("BUTTON"), "Delete", WS_TABSTOP.0, (10, 60, 90, 28), 1);
    child(question, w!("BUTTON"), "Cancel", WS_TABSTOP.0, (110, 60, 90, 28), 2);
    unsafe {
        let _ = EnableWindow(main, false);
        let _ = SetFocus(Some(question));
        say("asking");
        let mut message = MSG::default();
        while IsWindow(Some(question)).as_bool() && GetMessageW(&mut message, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    say("answered");
}

unsafe extern "system" fn question_proc(h: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_COMMAND | WM_CLOSE => {
            say(if message == WM_COMMAND && w.0 & 0xFFFF == 1 { "deleted" } else { "cancelled" });
            unsafe {
                let _ = EnableWindow(main_window(), true);
                let _ = DestroyWindow(h);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(h, message, w, l) },
    }
}

unsafe extern "system" fn scroller_proc(h: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let step = match message {
        WM_VSCROLL => match SCROLLBAR_COMMAND((w.0 & 0xFFFF) as i32) {
            SB_LINEDOWN => 40,
            SB_LINEUP => -40,
            SB_PAGEDOWN => 160,
            SB_PAGEUP => -160,
            SB_THUMBPOSITION | SB_THUMBTRACK => (w.0 >> 16) as i32 - SCROLLED.load(Ordering::Relaxed),
            _ => 0,
        },
        WM_MOUSEWHEEL => -i32::from((w.0 >> 16) as u16 as i16) / 120 * 100,
        WM_COMMAND => return unsafe { SendMessageW(main_window(), message, Some(w), Some(l)) },
        _ => return unsafe { DefWindowProcW(h, message, w, l) },
    };
    let old = SCROLLED.load(Ordering::Relaxed);
    let new = (old + step).clamp(0, 620);
    SCROLLED.store(new, Ordering::Relaxed);
    unsafe {
        let place = SCROLLINFO { cbSize: size_of::<SCROLLINFO>() as u32, fMask: SIF_POS, nPos: new, ..Default::default() };
        SetScrollInfo(h, SB_VERT, &place, true);
        ScrollWindowEx(h, 0, old - new, None, None, None, None, SW_SCROLLCHILDREN | SW_INVALIDATE | SW_ERASE);
    }
    say(&format!("scrolled to {new}"));
    LRESULT(0)
}
