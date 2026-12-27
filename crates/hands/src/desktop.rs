//! Which windows are on the desktop, whose they are and what covers what.

use glider_core::{Area, Point, WindowInfo};
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DWMWINDOWATTRIBUTE, DwmGetWindowAttribute};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::BOOL;

use crate::coords::{area_of, to_win, uncovered};
use crate::win::{Handle, class, hwnd, owner, program, title};
use crate::words::{fit, plain};

/// Windows of the shell itself. They are always there and never what somebody works in.
const SHELL: [&str; 9] = [
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "NotifyIconOverflowWindow",
    "TopLevelWindowForOverflowXamlIsland",
    "XamlExplorerHostIslandWindow",
    "ForegroundStaging",
    "MultitaskingViewFrame",
];

/// What the user has in front of them, not counting Glider itself.
#[derive(Debug)]
pub enum Front {
    Window(WindowInfo),
    /// A program the user keeps hidden from Glider.
    Hidden,
    /// Nothing but the desktop and its icons.
    Desktop,
}

/// Looks at windows with the eyes of the user: Glider's own windows do not count, and
/// neither do those of programs the user wants kept private.
pub struct Desk {
    hidden: Vec<String>,
    ignore_pid: u32,
}

impl Desk {
    pub fn new(hidden_apps: &[String], ignore_pid: u32) -> Desk {
        let clean = |name: &String| {
            let name = name.trim().to_lowercase();
            name.strip_suffix(".exe").unwrap_or(&name).to_owned()
        };
        Desk { hidden: hidden_apps.iter().map(clean).filter(|n| !n.is_empty()).collect(), ignore_pid }
    }

    pub fn is_ours(&self, h: Handle) -> bool {
        let (pid, _) = owner(h);
        pid == 0 || pid == self.ignore_pid || pid == std::process::id()
    }

    /// "keepass" hides "keepass" and "keepass2", but "word" does not hide "wordpad".
    pub fn is_hidden(&self, app: &str) -> bool {
        self.hidden.iter().any(|h| app.strip_prefix(h.as_str()).is_some_and(|rest| !rest.starts_with(char::is_alphabetic)))
    }

    /// The windows a person would name, front to back.
    pub fn all(&self) -> Vec<WindowInfo> {
        let front = match self.front() {
            Front::Window(w) => w.hwnd,
            _ => 0,
        };
        in_order()
            .into_iter()
            .filter(|&w| is_normal(w) && !self.is_ours(w))
            .map(info)
            .filter(|w| !self.is_hidden(&w.app))
            .map(|w| WindowInfo { front: w.hwnd == front, ..w })
            .collect()
    }

    pub fn front(&self) -> Front {
        let now = unsafe { GetForegroundWindow() }.0 as Handle;
        let kind = if now == 0 { String::new() } else { class(now) };
        if kind == "Progman" || kind == "WorkerW" {
            return Front::Desktop;
        }
        let real = now != 0 && !self.is_ours(now) && !is_shell(&kind) && is_on_screen(now);
        let window = if real { Some(now) } else { self.top_window() };
        match window.map(info) {
            Some(w) if self.is_hidden(&w.app) => Front::Hidden,
            Some(w) => Front::Window(WindowInfo { front: true, ..w }),
            None => Front::Desktop,
        }
    }

    /// The first real window, for when Glider's own bar or the taskbar has the keyboard.
    fn top_window(&self) -> Option<Handle> {
        in_order().into_iter().find(|&w| is_normal(w) && !self.is_ours(w) && !is_minimized(w))
    }

    /// The window somebody means by a few words of its title or program name.
    pub fn find(&self, name: &str) -> Result<WindowInfo, String> {
        let asked = plain(name);
        if matches!(asked.as_str(), "" | "front" | "current" | "active" | "this" | "front window" | "current window" | "active window") {
            return match self.front() {
                Front::Window(w) => Ok(w),
                Front::Hidden => Err(HIDDEN.into()),
                Front::Desktop => Err("no window is open in front, only the desktop".into()),
            };
        }
        let mut best: Option<(u32, WindowInfo)> = None;
        let windows = self.all();
        for w in &windows {
            let score = fits(&asked, w);
            // The first of equals wins, because that is the one used last.
            if score > best.as_ref().map_or(0, |b| b.0) {
                best = Some((score, w.clone()));
            }
        }
        match best {
            Some((_, w)) => Ok(modal_dialog_of(&w).unwrap_or(w)),
            None if self.hides_name(&asked) => Err(HIDDEN.into()),
            None if windows.is_empty() => Err(format!("no window matches \"{name}\"; none is open")),
            None => Err(format!("no window matches \"{name}\"; open ones: {}", titles(&windows))),
        }
    }

    /// The window a click at this spot would reach, looking through Glider's own windows.
    pub fn root_at(&self, p: Point) -> Option<Handle> {
        let hit = root_hit(p);
        if hit != 0 && !self.is_ours(hit) {
            return Some(hit);
        }
        in_order().into_iter().find(|&w| !self.is_ours(w) && is_on_screen(w) && !lets_clicks_through(w) && visible_area(w).contains(p))
    }

    /// The parts of windows that `wanted` names, as far as no other window covers them.
    /// Front to back, so the same screen always gives the same list.
    pub fn seen_parts(&self, wanted: impl Fn(Handle) -> Vec<Area>) -> Vec<Area> {
        let mut above: Vec<Area> = Vec::new();
        let mut parts = Vec::new();
        for w in in_order().into_iter().filter(|&w| is_on_screen(w)) {
            let area = visible_area(w);
            if !self.is_ours(w) && !is_shell(&class(w)) && !uncovered(area, &above).is_empty() {
                parts.extend(wanted(w).into_iter().flat_map(|part| uncovered(part, &above)));
            }
            if hides_what_is_behind(w) {
                // Rounded corners let a little of the window behind show through.
                above.push(Area::new(area.x + 8, area.y, area.w - 16, area.h));
                above.push(Area::new(area.x, area.y + 8, area.w, area.h - 16));
            }
        }
        parts
    }

    /// True if these words mean a program the user keeps hidden.
    pub fn hides_name(&self, name: &str) -> bool {
        const PROBABLY: u32 = 60;
        let name = name.trim().to_lowercase();
        let name = name.strip_suffix(".exe").unwrap_or(&name);
        self.is_hidden(name) || self.hidden.iter().any(|h| fit(name, h) >= PROBABLY)
    }
}

pub const HIDDEN: &str = "the user keeps that program hidden from Glider";

fn fits(asked: &str, w: &WindowInfo) -> u32 {
    let direct = fit(asked, &w.title).max(fit(asked, &w.app));
    let other_name = crate::programs::usual_name(asked).map_or(0, |name| fit(name, &w.title).max(fit(name, &w.app)));
    direct.max(other_name)
}

fn titles(windows: &[WindowInfo]) -> String {
    let list: Vec<String> = windows.iter().take(12).map(|w| format!("\"{}\" ({})", crate::flatten::shorten(&w.title, 60), w.app)).collect();
    list.join(", ")
}

/// While a program asks something, its main window is switched off and the question
/// is what has to be read and answered.
fn modal_dialog_of(w: &WindowInfo) -> Option<WindowInfo> {
    use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
    if unsafe { IsWindowEnabled(hwnd(w.hwnd)) }.as_bool() {
        return None;
    }
    let popup = unsafe { GetLastActivePopup(hwnd(w.hwnd)) }.0 as Handle;
    let usable = popup != 0 && popup != w.hwnd && is_on_screen(popup) && unsafe { IsWindowEnabled(hwnd(popup)) }.as_bool();
    usable.then(|| WindowInfo { front: w.front, ..info(popup) })
}

/// All top windows, front to back.
pub fn in_order() -> Vec<Handle> {
    unsafe extern "system" fn note(h: HWND, list: LPARAM) -> BOOL {
        unsafe { &mut *(list.0 as *mut Vec<Handle>) }.push(h.0 as Handle);
        true.into()
    }
    let mut list: Vec<Handle> = Vec::with_capacity(256);
    let _ = unsafe { EnumWindows(Some(note), LPARAM(&raw mut list as isize)) };
    list
}

/// All windows inside a window, at any depth.
pub fn inner_windows(h: Handle) -> Vec<Handle> {
    unsafe extern "system" fn note(h: HWND, list: LPARAM) -> BOOL {
        unsafe { &mut *(list.0 as *mut Vec<Handle>) }.push(h.0 as Handle);
        true.into()
    }
    let mut list: Vec<Handle> = Vec::new();
    if h == 0 {
        // Windows would list every window there is.
        return list;
    }
    let _ = unsafe { EnumChildWindows(Some(hwnd(h)), Some(note), LPARAM(&raw mut list as isize)) };
    list
}

pub fn info(h: Handle) -> WindowInfo {
    let (pid, _) = owner(h);
    let content = content_pid(h).unwrap_or(pid);
    let program = program(content);
    let minimized = is_minimized(h);
    WindowInfo {
        hwnd: h,
        title: crate::words::tidy(&title(h)),
        app: program.name,
        pid: content,
        area: if minimized { Area::default() } else { visible_area(h) },
        front: false,
        minimized,
        admin: program.admin,
    }
}

pub fn app_of(h: Handle) -> String {
    program(content_pid(h).unwrap_or_else(|| owner(h).0)).name
}

/// Store apps live inside a frame that belongs to Windows. The app itself is a window in it.
fn content_pid(h: Handle) -> Option<u32> {
    if class(h) != "ApplicationFrameWindow" {
        return None;
    }
    let frame = owner(h).0;
    inner_windows(h).into_iter().filter(|&w| class(w) == "Windows.UI.Core.CoreWindow").map(|w| owner(w).0).find(|&pid| pid != frame)
}

fn attribute<T: Default>(h: Handle, which: DWMWINDOWATTRIBUTE) -> Option<T> {
    let mut value = T::default();
    unsafe { DwmGetWindowAttribute(hwnd(h), which, (&raw mut value).cast(), size_of::<T>() as u32) }.ok()?;
    Some(value)
}

/// Where a window is, without the invisible border Windows adds for resizing.
pub fn visible_area(h: Handle) -> Area {
    attribute::<RECT>(h, DWMWA_EXTENDED_FRAME_BOUNDS).map(area_of).filter(|a| !a.is_empty()).unwrap_or_else(|| outer_area(h))
}

pub fn outer_area(h: Handle) -> Area {
    let mut rect = RECT::default();
    match unsafe { GetWindowRect(hwnd(h), &mut rect) } {
        Ok(()) => area_of(rect),
        Err(_) => Area::default(),
    }
}

fn is_cloaked(h: Handle) -> bool {
    attribute::<u32>(h, DWMWA_CLOAKED).is_some_and(|c| c != 0)
}

pub fn is_minimized(h: Handle) -> bool {
    unsafe { IsIconic(hwnd(h)) }.as_bool()
}

/// Brings a minimized window back without giving it the keyboard.
pub fn show_quietly(h: Handle) {
    let _ = unsafe { ShowWindowAsync(hwnd(h), SW_SHOWNOACTIVATE) };
}

pub fn is_window(h: Handle) -> bool {
    unsafe { IsWindow(Some(hwnd(h))) }.as_bool()
}

/// Shown, not minimized, and not parked out of sight by Windows.
pub fn is_on_screen(h: Handle) -> bool {
    unsafe { IsWindowVisible(hwnd(h)) }.as_bool() && !is_minimized(h) && !is_cloaked(h)
}

fn style(h: Handle) -> WINDOW_STYLE {
    WINDOW_STYLE(unsafe { GetWindowLongPtrW(hwnd(h), GWL_STYLE) } as u32)
}

fn style_ex(h: Handle) -> WINDOW_EX_STYLE {
    WINDOW_EX_STYLE(unsafe { GetWindowLongPtrW(hwnd(h), GWL_EXSTYLE) } as u32)
}

fn is_shell(class: &str) -> bool {
    SHELL.contains(&class)
}

/// The kind of window that also shows up in Alt+Tab, plus dialogs with a title.
fn is_normal(h: Handle) -> bool {
    if !unsafe { IsWindowVisible(hwnd(h)) }.as_bool() || unsafe { GetWindowTextLengthW(hwnd(h)) } == 0 {
        return false;
    }
    let extra = style_ex(h);
    let wants_a_button = extra.contains(WS_EX_APPWINDOW);
    let owned = unsafe { GetWindow(hwnd(h), GW_OWNER) }.is_ok_and(|o| !o.is_invalid());
    let helper = extra.contains(WS_EX_TOOLWINDOW) || extra.contains(WS_EX_NOACTIVATE) || (owned && !style(h).contains(WS_CAPTION));
    (wants_a_button || !helper) && !is_cloaked(h) && !is_shell(&class(h))
}

/// Both flags together make a window see-through for clicks, like Glider's own ink layer.
fn lets_clicks_through(h: Handle) -> bool {
    style_ex(h).contains(WS_EX_TRANSPARENT | WS_EX_LAYERED)
}

/// Layered windows may be half transparent, so only plain ones count as a cover.
fn hides_what_is_behind(h: Handle) -> bool {
    !style_ex(h).contains(WS_EX_LAYERED) && !style_ex(h).contains(WS_EX_TRANSPARENT) && !style_ex(h).contains(WS_EX_NOREDIRECTIONBITMAP)
}

/// The window that a menu or a dialog belongs to. Any other window belongs to itself.
pub fn main_window_of(h: Handle) -> Handle {
    let main = unsafe { GetAncestor(hwnd(h), GA_ROOTOWNER) }.0 as Handle;
    if main == 0 { h } else { main }
}

/// The top window a real click at this spot goes to, zero if none.
pub fn root_hit(p: Point) -> Handle {
    unsafe { GetAncestor(WindowFromPoint(to_win(p)), GA_ROOT) }.0 as Handle
}

/// A place inside `target` where a click really reaches the window `root`.
pub fn reachable_spot(target: Area, root: Handle) -> Option<Point> {
    if target.is_empty() {
        return None;
    }
    let reaches = |p: Point| root_hit(p) == root;
    let middle = target.center();
    if reaches(middle) {
        return Some(middle);
    }
    let above: Vec<Area> = in_order()
        .into_iter()
        .take_while(|&w| w != root)
        .filter(|&w| is_on_screen(w) && !lets_clicks_through(w))
        .map(visible_area)
        .collect();
    crate::coords::free_spot(target, &above).filter(|&p| reaches(p))
}

/// Open menus, dropdown lists and flyouts that belong to a window but float above it
/// as windows of their own.
pub fn popups_of(main: Handle, content_pid: u32) -> Vec<Handle> {
    const MOST: usize = 4;
    let frame = owner(main).0;
    in_order()
        .into_iter()
        .take_while(|&w| w != main)
        .filter(|&w| [frame, content_pid].contains(&owner(w).0) && is_on_screen(w) && is_popup(w))
        .take(MOST)
        .collect()
}

fn is_popup(h: Handle) -> bool {
    let kind = class(h);
    let area = visible_area(h);
    let hint_only = kind.contains("tooltip") || kind.contains("Tooltip");
    // These three together have crashed UI Automation when read (seen by cua-driver),
    // and they are only ever used for things like drag pictures.
    let fragile = style_ex(h).contains(WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW);
    let untitled = unsafe { GetWindowTextLengthW(hwnd(h)) } == 0 || kind == "#32768" || kind == "Xaml_WindowedPopupClass";
    untitled && !hint_only && !fragile && !lets_clicks_through(h) && area.w > 12 && area.h > 12
}

/// True while the list of an old dropdown hangs open, in whichever program.
pub fn old_dropdown_is_open() -> bool {
    in_order().into_iter().any(|w| unsafe { IsWindowVisible(hwnd(w)) }.as_bool() && class(w).eq_ignore_ascii_case("ComboLBox"))
}

/// The window that holds the desktop icons.
pub fn desktop_icons() -> Option<Handle> {
    in_order().into_iter().find(|&w| {
        matches!(class(w).as_str(), "Progman" | "WorkerW") && inner_windows(w).into_iter().any(|c| class(c) == "SHELLDLL_DefView")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_programs_are_matched_by_name_and_not_by_accident() {
        let desk = Desk::new(&["KeePass.exe".into(), " word ".into(), String::new()], 0);
        for app in ["keepass", "keepass2", "word", "word.app"] {
            assert!(desk.is_hidden(app), "{app}");
        }
        for app in ["wordpad", "chrome", "", "keepassxc"] {
            assert!(!desk.is_hidden(app), "{app}");
        }
        assert!(!Desk::new(&[], 0).is_hidden("anything"));
    }

    #[test]
    fn looking_at_the_desktop_never_shows_our_own_windows() {
        // Reads only what every program may read, and keeps nothing.
        let desk = Desk::new(&[], 0);
        let own = std::process::id();
        assert!(desk.all().iter().all(|w| w.pid != own && w.hwnd != 0 && !w.title.is_empty()));
        assert!(desk.all().iter().filter(|w| w.front).count() <= 1);
    }

    #[test]
    fn popups_need_a_main_window() {
        assert!(popups_of(0, 0).is_empty() && inner_windows(0).is_empty());
        assert_eq!(reachable_spot(Area::default(), 0), None);
    }
}
