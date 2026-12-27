//! Where the message box of the Claude app has its signs. Windows' own help for screen readers knows it.

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{GetDC, GetPixel, ReleaseDC};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationCacheRequest, IUIAutomationCondition, IUIAutomationElement, TreeScope_Descendants, UIA_BoundingRectanglePropertyId, UIA_ButtonControlTypeId, UIA_ControlTypePropertyId, UIA_EditControlTypeId, UIA_IsOffscreenPropertyId,
};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GA_ROOT, GetAncestor, GetClassNameW, GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindowVisible, WindowFromPoint};
use windows::core::{BOOL, PWSTR, Result};

/// Left, top, right, bottom.
pub type Rect = [i32; 4];

/// Where the sign belongs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub window: isize,
    /// Where that window was at that moment.
    pub home: Rect,
    pub at: Rect,
    pub is_dark: bool,
}

pub struct Finder {
    ui: IUIAutomation,
    both: IUIAutomationCondition,
    kept: IUIAutomationCacheRequest,
    last: Option<HWND>,
}

impl Finder {
    /// On a thread that has started COM.
    pub fn new() -> Result<Finder> {
        unsafe {
            let ui: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
            let kind = |id: i32| ui.CreatePropertyCondition(UIA_ControlTypePropertyId, &id.into());
            let both = ui.CreateOrCondition(&kind(UIA_ButtonControlTypeId.0)?, &kind(UIA_EditControlTypeId.0)?)?;
            let kept = ui.CreateCacheRequest()?;
            for p in [UIA_BoundingRectanglePropertyId, UIA_ControlTypePropertyId, UIA_IsOffscreenPropertyId] {
                kept.AddProperty(p)?;
            }
            Ok(Finder { ui, both, kept, last: None })
        }
    }

    pub fn look(&mut self) -> Option<Place> {
        let window = self.window()?;
        self.last = Some(window);
        let home = window_rect(window)?;
        let (mut boxes, mut buttons) = (Vec::new(), Vec::new());
        unsafe {
            let all = self.ui.ElementFromHandle(window).ok()?.FindAllBuildCache(TreeScope_Descendants, &self.both, &self.kept).ok()?;
            for i in 0..all.Length().ok()? {
                let Ok(e): Result<IUIAutomationElement> = all.GetElement(i) else { continue };
                if e.CachedIsOffscreen().is_ok_and(|o| o.as_bool()) {
                    continue;
                }
                let (Ok(r), Ok(kind)) = (e.CachedBoundingRectangle(), e.CachedControlType()) else { continue };
                if kind == UIA_EditControlTypeId { &mut boxes } else { &mut buttons }.push([r.left, r.top, r.right, r.bottom]);
            }
        }
        let (first, at) = place(&boxes, &buttons)?;
        // Something else may lie over it, another program or a part of the app.
        let middle = POINT { x: (first[0] + first[2]) / 2, y: (first[1] + first[3]) / 2 };
        if unsafe { GetAncestor(WindowFromPoint(middle), GA_ROOT) } != window {
            return None;
        }
        Some(Place { window: window.0 as isize, home, at, is_dark: is_dark(at[0] - 3, middle.y) })
    }

    /// The Claude window in front, or else the one from before, or else the uppermost.
    fn window(&self) -> Option<HWND> {
        let front = unsafe { GetForegroundWindow() };
        if is_claude(front) {
            return Some(front);
        }
        if let Some(last) = self.last.filter(|w| is_claude(*w)) {
            return Some(last);
        }
        let mut found = HWND::default();
        // Ends with an "error" as soon as it is found.
        let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut found as isize)) };
        (!found.is_invalid()).then_some(found)
    }
}

unsafe extern "system" fn each(window: HWND, found: LPARAM) -> BOOL {
    if !is_claude(window) {
        return true.into();
    }
    // SAFETY: `window()` waits with its variable until this is over.
    unsafe { *(found.0 as *mut HWND) = window };
    false.into()
}

/// A window of the app that can be seen.
fn is_claude(window: HWND) -> bool {
    unsafe {
        if window.is_invalid() || !IsWindowVisible(window).as_bool() || IsIconic(window).as_bool() {
            return false;
        }
        let mut class = [0u16; 32];
        let n = GetClassNameW(window, &mut class) as usize;
        if String::from_utf16_lossy(&class[..n]) != "Chrome_WidgetWin_1" {
            return false;
        }
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4);
        let mut process = 0;
        GetWindowThreadProcessId(window, Some(&mut process));
        cloaked == 0 && name(process).is_some_and(|n| n.rsplit('\\').next().is_some_and(|f| f.eq_ignore_ascii_case("claude.exe")))
    }
}

fn name(process: u32) -> Option<String> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?;
        let mut text = [0u16; 1024];
        let mut length = text.len() as u32;
        let done = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(text.as_mut_ptr()), &mut length);
        let _ = CloseHandle(process);
        done.ok().map(|()| String::from_utf16_lossy(&text[..length as usize]))
    }
}

pub fn window_rect(window: HWND) -> Option<Rect> {
    let mut r = RECT::default();
    unsafe { GetWindowRect(window, &mut r) }.ok()?;
    Some([r.left, r.top, r.right, r.bottom])
}

fn is_dark(x: i32, y: i32) -> bool {
    let c = unsafe {
        let screen = GetDC(None);
        let c = GetPixel(screen, x, y).0;
        ReleaseDC(None, screen);
        c
    };
    // Outside the screen it is all ones.
    c == u32::MAX || (c & 255) * 3 + (c >> 8 & 255) * 6 + (c >> 16 & 255) < 1280
}

/// The first sign of the row in the message box, and the place before it. Names are of no use: every language has others.
fn place(boxes: &[Rect], buttons: &[Rect]) -> Option<(Rect, Rect)> {
    boxes.iter().filter(|b| b[2] - b[0] > 200).filter_map(|b| row(b, buttons)).max_by_key(|(count, first, _)| (*count, first[1])).map(|(_, first, at)| (first, at))
}

/// The signs at the right end of one box, from right to left: how many, the last of them, and the place after it.
fn row(b: &Rect, buttons: &[Rect]) -> Option<(usize, Rect, Rect)> {
    let middle = |r: &Rect| (r[1] + r[3]) / 2;
    let near: Vec<&Rect> = buttons
        .iter()
        .filter(|r| {
            let (w, h) = (r[2] - r[0], r[3] - r[1]);
            (20..=90).contains(&w) && (w - h).abs() <= 4 && r[0] > (b[0] + b[2]) / 2 && r[0] < b[2] + 2 * w && middle(r) >= b[1] && middle(r) < b[3] + 2 * h
        })
        .collect();
    // The app has another row below the box. The upper one is in it.
    let line = near.iter().map(|r| middle(r)).min()?;
    let mut signs: Vec<&Rect> = near.into_iter().filter(|r| (middle(r) - line).abs() <= 4).collect();
    signs.sort_by_key(|r| -r[0]);
    let mut first = *signs.first()?;
    let (w, mut gap, mut count) = (first[2] - first[0], (first[2] - first[0]) / 4, 1);
    for r in &signs[1..] {
        let g = first[0] - r[2];
        if g < 0 || g > w {
            break;
        }
        (gap, first, count) = (g, r, count + 1);
    }
    let left = first[0] - gap - w;
    (left > b[0]).then_some((count, *first, [left, first[1], left + w, first[3]]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: i32, y: i32, w: i32, h: i32) -> Rect {
        [x, y, x + w, y + h]
    }

    /// As the app was on 26 December 2026.
    #[test]
    fn it_stands_before_the_signs_of_the_message_box() {
        let buttons = [
            at(334, 1400, 35, 35), at(777, 1099, 31, 31), at(1190, 1205, 35, 35), at(1133, 1280, 90, 33), at(430, 1350, 35, 35), at(1102, 1350, 36, 35), at(1147, 1350, 36, 35), at(1192, 1350, 36, 35),
            at(432, 1405, 88, 30), at(1162, 1407, 26, 26), at(1190, 1405, 40, 30), at(1670, 1385, 36, 35), at(1710, 1385, 36, 35),
        ];
        assert_eq!(place(&[at(475, 1354, 753, 27)], &buttons), Some((at(1102, 1350, 36, 35), at(1057, 1350, 36, 35))));
    }

    #[test]
    fn a_long_text_has_the_signs_below_it() {
        let buttons = [at(1147, 1350, 36, 35), at(1192, 1350, 36, 35), at(430, 1350, 35, 35), at(1162, 1407, 26, 26)];
        assert_eq!(place(&[at(440, 1200, 790, 140)], &buttons).map(|p| p.1), Some(at(1102, 1350, 36, 35)));
    }

    #[test]
    fn without_a_message_box_there_is_no_place() {
        assert_eq!(place(&[], &[at(1192, 1350, 36, 35)]), None);
        assert_eq!(place(&[at(475, 100, 753, 27)], &[at(1192, 1350, 36, 35)]), None);
    }
}
