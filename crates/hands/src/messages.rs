//! Clicks, letters and wheel turns sent to a window as messages. The user's pointer and
//! keyboard are not involved, and the window may be in the background.
//!
//! Only for windows known to listen: old Windows controls, and everything built on
//! Chromium (tried with Edge 159: clicks, letters, keys and the wheel all arrive).

use glider_core::{Area, Button, Point};
use windows::Win32::Foundation::{LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::Controls::{EM_REPLACESEL, EM_SETSEL};
use windows::Win32::UI::HiDpi::{GetWindowDpiAwarenessContext, PhysicalToLogicalPointForPerMonitorDPI, SetThreadDpiAwarenessContext};
use windows::Win32::UI::Input::KeyboardAndMouse::{MAPVK_VK_TO_VSC, MapVirtualKeyW};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::coords::{pack, to_win};
use crate::desktop::{inner_windows, outer_area};
use crate::input::{WHEEL_CLICK, is_extended};
use crate::patterns::Over;
use crate::win::{Handle, class, hwnd, wide};

/// A window that listens to messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Listener {
    /// A web page, or the frame of a browser around it.
    Page(Handle),
    /// An old Windows control.
    Control(Handle),
}

impl Listener {
    pub fn handle(self) -> Handle {
        match self {
            Listener::Page(h) | Listener::Control(h) => h,
        }
    }
}

const PAGE: &str = "Chrome_RenderWidgetHostHWND";

/// The part of the top window `top` that would get a click at this spot, if it is one
/// that listens to messages. Windows in front of `top` do not matter.
pub fn listener_at(top: Handle, spot: Point) -> Option<Listener> {
    let part = part_at(top, spot);
    let kind = class(part);
    let listener = if kind == PAGE || kind.starts_with("Chrome_WidgetWin") {
        Listener::Page(part)
    } else if listens(&kind) {
        Listener::Control(part)
    } else {
        return None;
    };
    // A click on a frame or a scroll bar makes Windows follow the real pointer.
    (ask(part, WM_NCHITTEST, 0, pack(spot.x, spot.y)) == Some(HTCLIENT as usize)).then_some(listener)
}

/// The window that takes the letters for a field at `area`: the page it is on, or the
/// frame of a browser around that.
pub fn page_around(top: Handle, area: Area) -> Option<Handle> {
    let shared = |&w: &Handle| {
        let part = outer_area(w).intersect(area);
        i64::from(part.w) * i64::from(part.h)
    };
    let pages = inner_windows(top).into_iter().filter(|&w| class(w) == PAGE && is_visible(w));
    let best = pages.filter(|w| shared(w) > 0).max_by_key(shared);
    best.or_else(|| class(top).starts_with("Chrome_WidgetWin").then_some(top))
}

fn is_visible(h: Handle) -> bool {
    unsafe { IsWindowVisible(hwnd(h)) }.as_bool()
}

/// The innermost window at a spot, looking only inside `top`.
fn part_at(top: Handle, spot: Point) -> Handle {
    let inner = inner_windows(top);
    let mut part = top;
    // Parents come before what is inside them, and what is in front before what is behind.
    loop {
        let inside = |&&w: &&Handle| unsafe { GetAncestor(hwnd(w), GA_PARENT) }.0 as Handle == part;
        let hit = |&&w: &&Handle| is_visible(w) && class(w) != "Intermediate D3D Window" && outer_area(w).contains(spot);
        match inner.iter().filter(inside).find(hit) {
            Some(&next) => part = next,
            None => return part,
        }
    }
}

/// Kinds of windows that take posted clicks for real ones.
fn listens(class: &str) -> bool {
    const WHOLE: [&str; 12] = [
        "Button", "ListBox", "ComboBox", "ComboLBox", "Edit", "Static", "SysListView32", "SysTreeView32", "SysTabControl32",
        "SysHeader32", "ToolbarWindow32", "#32770",
    ];
    const START: [&str; 7] = ["msctls_", "Afx:", "ThunderRT6", "WindowsForms10.", "TfrmMain", "TButton", "RichEdit"];
    WHOLE.iter().any(|w| w.eq_ignore_ascii_case(class)) || START.iter().any(|s| class.starts_with(s))
}

/// Where a spot is inside a window, in the pixels that window itself counts in. A program
/// that knows nothing of scaling counts in bigger pixels than the screen has.
fn inside(window: Handle, spot: Point) -> POINT {
    let mut p = to_win(spot);
    unsafe {
        let _ = PhysicalToLogicalPointForPerMonitorDPI(Some(hwnd(window)), &mut p);
        let ours = SetThreadDpiAwarenessContext(GetWindowDpiAwarenessContext(hwnd(window)));
        let _ = ScreenToClient(hwnd(window), &mut p);
        if !ours.0.is_null() {
            SetThreadDpiAwarenessContext(ours);
        }
    }
    p
}

fn post(window: Handle, message: u32, w: usize, l: isize) -> bool {
    unsafe { PostMessageW(Some(hwnd(window)), message, WPARAM(w), LPARAM(l)) }.is_ok()
}

/// Sends a message and waits for the answer, but not for long. `None` if there is none.
fn ask(window: Handle, message: u32, w: usize, l: isize) -> Option<usize> {
    const LONGEST_MS: u32 = 1000;
    ask_within(LONGEST_MS, window, message, w, l)
}

fn ask_within(limit_ms: u32, window: Handle, message: u32, w: usize, l: isize) -> Option<usize> {
    let mut answer = 0;
    let went = unsafe { SendMessageTimeoutW(hwnd(window), message, WPARAM(w), LPARAM(l), SMTO_ABORTIFHUNG, limit_ms, Some(&mut answer)) };
    (went.0 != 0).then_some(answer)
}

/// True if a window takes messages right now, and has taken all that were sent before.
pub fn is_answering(window: Handle) -> bool {
    const AT_ONCE_MS: u32 = 60;
    ask_within(AT_ONCE_MS, window, WM_NULL, 0, 0).is_some()
}

/// Clicks a spot in a listening window.
pub fn click(to: Listener, spot: Point, button: Button, times: u8) -> bool {
    let window = to.handle();
    let p = inside(window, spot);
    let place = pack(p.x, p.y);
    let (down, up, again, held) = match button {
        Button::Left => (WM_LBUTTONDOWN, WM_LBUTTONUP, WM_LBUTTONDBLCLK, 0x01),
        Button::Right => (WM_RBUTTONDOWN, WM_RBUTTONUP, WM_RBUTTONDBLCLK, 0x02),
        Button::Middle => (WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MBUTTONDBLCLK, 0x10),
    };
    let mut fine = post(window, WM_MOUSEMOVE, 0, place);
    for n in 0..times {
        // Old controls only hear about a double click through a message of its own.
        let press = if n % 2 == 1 { again } else { down };
        fine &= post(window, press, held, place) && post(window, up, 0, place);
    }
    fine
}

/// Turns the wheel over a listening window. Positive is down and right.
pub fn wheel(to: Listener, spot: Point, down: i32, right: i32) -> bool {
    let turn = |message: u32, clicks: i32| clicks == 0 || post(to.handle(), message, wheel_word(clicks), pack(spot.x, spot.y));
    turn(WM_MOUSEWHEEL, -down) && turn(WM_MOUSEHWHEEL, right)
}

/// The turn sits in the upper half of the number, with its sign.
fn wheel_word(clicks: i32) -> usize {
    let turn = clicks.saturating_mul(WHEEL_CLICK).clamp(-32_000, 32_000) as i16;
    (u32::from(turn as u16) << 16) as usize
}

/// Types letters into whatever has the keyboard inside this window.
pub fn write(window: Handle, letters: &[u16]) -> bool {
    letters.iter().all(|&unit| post(window, WM_CHAR, usize::from(unit), 1))
}

/// Presses a single key without Ctrl and the like, which messages cannot carry.
pub fn strike(window: Handle, key: u16) -> bool {
    let place = unsafe { MapVirtualKeyW(u32::from(key), MAPVK_VK_TO_VSC) } as isize;
    let down = 1 | (place << 16) | (isize::from(is_extended(key)) << 24);
    let up = down | (0b11 << 30);
    post(window, WM_KEYDOWN, usize::from(key), down) && post(window, WM_KEYUP, usize::from(key), up)
}

/// Asks a window to paste. Browsers do, even in the background, but most programs built
/// like them do not know this message. False if it surely did not paste: a window that has
/// not answered yet may still do it.
pub fn paste(window: Handle) -> bool {
    const PASTE: isize = 38;
    ask(window, WM_APPCOMMAND, window as usize, PASTE << 16) != Some(0)
}

/// Old lists and rows of tabs that say nothing to their program when somebody else picks
/// something in them (tried with UI Automation on Windows 11).
pub fn picks_in_silence(list: Handle) -> bool {
    let kind = class(list).to_lowercase();
    ["listbox", "combolbox", "tabcontrol", "pagecontrol"].iter().any(|k| kind.contains(k))
}

/// The options of an old dropdown. `None` if it is something else, or draws its options
/// itself and cannot tell what they say.
pub fn dropdown_options(dropdown: Handle) -> Option<Vec<String>> {
    const DRAWS_ITSELF: isize = (CBS_OWNERDRAWFIXED | CBS_OWNERDRAWVARIABLE) as isize;
    const MOST: usize = 5000;
    let kind = class(dropdown).to_lowercase();
    if !kind.contains("combobox") || kind.starts_with("comboboxex") {
        return None;
    }
    let style = unsafe { GetWindowLongPtrW(hwnd(dropdown), GWL_STYLE) };
    if style & DRAWS_ITSELF != 0 && style & CBS_HASSTRINGS as isize == 0 {
        return None;
    }
    let count = ask(dropdown, CB_GETCOUNT, 0, 0)?;
    (0..count.min(MOST)).map(|n| dropdown_option(dropdown, n)).collect()
}

/// True for old dropdowns without a text field, which can only be picked from.
pub fn is_plain_dropdown(window: Handle) -> bool {
    const KIND: isize = 0b11;
    let is_dropdown = class(window).to_lowercase().contains("combobox");
    is_dropdown && unsafe { GetWindowLongPtrW(hwnd(window), GWL_STYLE) } & KIND == CBS_DROPDOWNLIST as isize
}

fn dropdown_option(dropdown: Handle, n: usize) -> Option<String> {
    const MOST_LETTERS: usize = 4096;
    let length = ask(dropdown, CB_GETLBTEXTLEN, n, 0).filter(|&l| l < MOST_LETTERS)?;
    // The option can become longer between the two questions, but hardly this much.
    let mut text = vec![0u16; length + MOST_LETTERS];
    let length = ask(dropdown, CB_GETLBTEXT, n, text.as_mut_ptr() as isize).filter(|&l| l < text.len())?;
    Some(String::from_utf16_lossy(&text[..length]))
}

/// Picks an option of an old dropdown and tells its program, the way a click does.
pub fn pick_in_dropdown(dropdown: Handle, option: usize) -> bool {
    if ask(dropdown, CB_SETCURSEL, option, 0) != Some(option) {
        return false;
    }
    let (id, parent) = unsafe { (GetDlgCtrlID(hwnd(dropdown)), GetParent(hwnd(dropdown))) };
    let Ok(parent) = parent else { return false };
    let tell = |news: u32| ask(parent.0 as Handle, WM_COMMAND, (id as u16 as usize) | ((news as usize) << 16), dropdown);
    tell(CBN_SELENDOK);
    tell(CBN_SELCHANGE);
    ask(dropdown, CB_GETCURSEL, 0, 0) == Some(option)
}

/// The only text field inside a window, as in dropdowns that can be typed into and in
/// number fields with arrows.
pub fn text_field_inside(window: Handle) -> Option<Handle> {
    let mut fields = inner_windows(window).into_iter().filter(|&w| is_text_field(w));
    fields.next().filter(|_| fields.next().is_none())
}

/// True for the text fields of old programs, which take text as a message.
pub fn is_text_field(window: Handle) -> bool {
    let kind = class(window).to_lowercase();
    window != 0 && (kind == "edit" || kind.starts_with("richedit") || kind.starts_with("windowsforms10.edit") || kind == "tedit" || kind == "tmemo")
}

pub fn is_password_field(window: Handle) -> bool {
    const ES_PASSWORD: isize = 0x20;
    is_text_field(window) && unsafe { GetWindowLongPtrW(hwnd(window), GWL_STYLE) } & ES_PASSWORD != 0
}

/// What is written in an old text field of one line.
pub fn text_of(field: Handle) -> Option<String> {
    let mut text = vec![0u16; 4096];
    let length = ask(field, WM_GETTEXT, text.len(), text.as_mut_ptr() as isize)?;
    Some(String::from_utf16_lossy(&text[..length.min(text.len())]))
}

/// Puts text into an old text field, as if it had been typed there.
pub fn insert(field: Handle, text: &str, over: Over) -> bool {
    let selected = match over {
        Over::Everything => ask(field, EM_SETSEL, 0, -1),
        Over::End => ask(field, WM_GETTEXTLENGTH, 0, 0).and_then(|end| ask(field, EM_SETSEL, end, end as isize)),
        Over::Caret => Some(0),
    };
    const CAN_BE_UNDONE: usize = 1;
    let text = wide(&text.replace('\n', "\r\n"));
    selected.is_some() && ask(field, EM_REPLACESEL, CAN_BE_UNDONE, text.as_ptr() as isize).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_turns_keep_their_sign() {
        assert_eq!(wheel_word(1) >> 16, 120);
        assert_eq!((wheel_word(-3) >> 16) as u16 as i16, -360);
        assert_eq!((wheel_word(-100_000) >> 16) as u16 as i16, -32_000);
    }

    #[test]
    fn only_known_kinds_of_windows_get_messages() {
        for class in ["Button", "Edit", "SysListView32", "msctls_trackbar32", "WindowsForms10.BUTTON.app.0.141b42a_r8_ad1"] {
            assert!(listens(class), "{class}");
        }
        for class in ["Windows.UI.Core.CoreWindow", "Qt5152QWindowIcon", "UnityWndClass", "HwndWrapper[App;;1]", ""] {
            assert!(!listens(class), "{class}");
        }
    }

    #[test]
    fn a_window_that_does_not_exist_answers_nothing() {
        assert!(!is_text_field(0) && !is_password_field(0) && !is_plain_dropdown(0));
        assert_eq!(text_field_inside(0), None);
        assert!(!is_answering(0) && text_of(0).is_none());
        assert_eq!(ask(0x7FFF_FFF0, WM_NCHITTEST, 0, 0), None);
        assert_eq!(listener_at(0, Point::new(1, 1)), None);
    }
}
