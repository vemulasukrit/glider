//! What an agent may start: an app for the user, and helpers nobody sees.

use std::env;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use glider_core::{Engine, Settings, Stop};
use glider_link::agents::{Nobody, Place, open_in};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Console::GetConsoleProcessList;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, SW_SHOWNOACTIVATE, ShowWindow, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::w;

use crate::agents::sign_of_life;

/// Nothing here outlives a failed test for long.
const LONGEST: Duration = Duration::from_secs(20);

/// Starts this program again in another role, tied to nothing of ours.
#[expect(clippy::zombie_processes, reason = "Windows has none, and it should outlive us")]
pub fn start(role: &str) {
    let me = env::current_exe().expect("Windows knows where we are");
    let nothing = Stdio::null;
    Command::new(me).arg(role).stdin(nothing()).stdout(nothing()).stderr(nothing()).spawn().expect("it could start us once");
}

/// Starts something that keeps our own output open for longer than we live. Codex does
/// that without wanting to: whatever it starts inherits its output.
pub fn start_clinging() {
    start_in_our_place("clinger");
}

/// Starts this program again in another role, with our own input and output.
#[expect(clippy::zombie_processes, reason = "Windows has none, and it should outlive us")]
pub fn start_in_our_place(role: &str) {
    let me = env::current_exe().expect("Windows knows where we are");
    Command::new(me).arg(role).spawn().expect("it could start us once");
}

pub fn clinger() {
    thread::sleep(LONGEST);
}

/// An app with a window. It counts as visible, but lies far outside of every screen, so
/// the person at this PC never sees it.
pub fn window() {
    let _alive = sign_of_life("window");
    start("helper");
    // SAFETY: a plain window of a class Windows brings along, used on this thread only.
    unsafe {
        let look = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let window: HWND = CreateWindowExW(look, w!("STATIC"), w!("test"), WS_POPUP, -32000, -32000, 10, 10, None, None, None, None).expect("a window");
        let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
        let _shown = sign_of_life("shown");
        until_closed(|| {
            let mut message = MSG::default();
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&message);
            }
        });
    }
}

pub fn helper() {
    let _alive = sign_of_life("helper");
    until_closed(|| {});
}

/// The test puts a file there when it has seen enough.
fn until_closed(meanwhile: impl Fn()) {
    let began = Instant::now();
    while began.elapsed() < LONGEST && !Path::new("../close").exists() {
        meanwhile();
        thread::sleep(Duration::from_millis(10));
    }
}

/// An app like Glider, which will be ended by force in the middle of a request.
pub fn host() {
    let home = PathBuf::from(env::args().next_back().unwrap_or_default());
    let tokio = tokio::runtime::Runtime::new().expect("a test can't go on without it");
    tokio.block_on(async {
        let settings = Settings { engine: Engine::ClaudeCode, ..Settings::default() };
        let place = Place { program: env::current_exe().ok(), glider: "glider.exe".into(), home };
        let mut opened = open_in(&settings, Arc::new(Nobody), place).expect("it is there");
        let _ = opened.agent.ask("deaf".into(), None, &mut |_| {}, &Stop::new()).await;
    });
}

/// The programs that share a console with this one. A console of our own is one that
/// has no window and disturbs nobody.
pub fn on_our_console() -> Vec<u32> {
    let mut all = [0; 64];
    // SAFETY: the list is as long as the slice.
    let count = unsafe { GetConsoleProcessList(&mut all) } as usize;
    all[..count.min(all.len())].to_vec()
}
