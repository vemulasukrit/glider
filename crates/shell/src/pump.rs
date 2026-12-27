//! The loop of the interface. It sleeps until there is a message, a call from another
//! thread, or the next picture is due. Asleep it uses nothing.

use std::cell::Cell;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use glider_ui::Rect;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::DirectComposition::DCompositionWaitForCompositorClock;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::input::{self, Heard, What};

thread_local! {
    static TURN: Cell<Option<fn()>> = const { Cell::new(None) };
}

/// What to run while Windows holds the loop, for example while the window is dragged.
/// It must cope with being called while it is running already.
pub fn set_turn(f: fn()) {
    TURN.set(Some(f));
}
pub(crate) fn turn() {
    if let Some(f) = TURN.get() {
        f();
    }
}

struct Signal(HANDLE);
// An event handle may be used from every thread.
unsafe impl Send for Signal {}
unsafe impl Sync for Signal {}
impl Drop for Signal {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Wakes the interface from another thread. Cheap to clone and to call.
#[derive(Clone)]
pub struct Waker(Arc<Signal>);

impl Waker {
    pub fn wake(&self) {
        let _ = unsafe { SetEvent(self.0.0) };
    }
}

pub struct Pump {
    signal: Arc<Signal>,
    shortcuts: Vec<i32>,
}

/// Keys that work everywhere on the PC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shortcut {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// The Windows number of the key.
    pub key: u16,
}

impl Pump {
    /// Call it once, before the first window is made.
    pub fn new() -> Result<Pump> {
        unsafe {
            // Fails when the program's manifest said so already, which is fine.
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let event = CreateEventW(None, false, false, None)?;
            Ok(Pump { signal: Arc::new(Signal(event)), shortcuts: Vec::new() })
        }
    }

    pub fn waker(&self) -> Waker {
        Waker(self.signal.clone())
    }

    /// Takes the first of these that no other program uses. Says which one it got.
    pub fn shortcut(&mut self, id: i32, choices: &[Shortcut]) -> Result<Shortcut> {
        for s in choices {
            let mut m = MOD_NOREPEAT;
            for (on, flag) in [(s.ctrl, MOD_CONTROL), (s.alt, MOD_ALT), (s.shift, MOD_SHIFT)] {
                if on {
                    m |= flag;
                }
            }
            if unsafe { RegisterHotKey(None, id, m, s.key as u32) }.is_ok() {
                self.shortcuts.push(id);
                return Ok(*s);
            }
        }
        bail!("every one of these shortcuts is used by another program")
    }

    /// Waits until there is something to do, then returns what happened. An empty list
    /// means that it is time for the next picture or that another thread called.
    /// `next`: when a picture is due. Zero means with the screen's own rhythm, `None` never.
    pub fn wait(&mut self, next: Option<Duration>) -> Vec<Heard> {
        let mut out = self.drain();
        if !out.is_empty() {
            return out;
        }
        let handles = [self.signal.0];
        match next {
            Some(Duration::ZERO) => {
                // The clock stops while the screen is off, so there is a limit.
                let began = std::time::Instant::now();
                unsafe { DCompositionWaitForCompositorClock(Some(&handles), 100) };
                // Without a screen, or while the PC is locked, the clock may not hold us at all.
                // Then the ordinary wait does, or this would run in circles at full speed.
                if began.elapsed() < Duration::from_micros(300) {
                    unsafe { MsgWaitForMultipleObjectsEx(Some(&handles), 16, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
                }
            }
            _ => {
                let ms = next.map_or(INFINITE, |d| d.as_millis().clamp(1, 1 << 30) as u32);
                unsafe { MsgWaitForMultipleObjectsEx(Some(&handles), ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
            }
        }
        out.extend(self.drain());
        out
    }

    fn drain(&mut self) -> Vec<Heard> {
        let start = Instant::now();
        let mut m = MSG::default();
        // A flood of messages must not keep the next picture waiting.
        while start.elapsed() < Duration::from_millis(6) && unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() {
            if m.message == WM_HOTKEY && m.hwnd.is_invalid() {
                input::push(0, What::Shortcut(m.wParam.0 as i32));
                continue;
            }
            unsafe {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
        input::take()
    }

    /// Tells phonetic keyboards where the caret is, in pixels of the window.
    pub fn caret(&self, r: Rect) {
        input::caret(RECT { left: r.x as i32, top: r.y as i32, right: r.right() as i32, bottom: r.bottom() as i32 });
    }
}

impl Drop for Pump {
    fn drop(&mut self) {
        for id in &self.shortcuts {
            let _ = unsafe { UnregisterHotKey(None, *id) };
        }
    }
}
