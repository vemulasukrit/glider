//! The real main window with a page in its browser, far outside the screen, and a photo of both together.
//! `beside <address> <out.png>`. Set GLIDER_HOME to an empty folder. Nothing appears and no model is asked.

use std::sync::Arc;
use std::time::Duration;

use glider_core::*;
use glider_live::{Engine, Link, News, Options, WebDeck, run};
use glider_screens::window::{Facts, Tap};
use serde_json::json;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[link(name = "user32")]
unsafe extern "system" {
    fn PrintWindow(window: HWND, to: HDC, how: u32) -> windows::core::BOOL;
}

struct Nobody;
impl Engine for Nobody {
    fn send(&self, _: Command) {}
    fn listen(&self, _: bool) {}
    fn wake(&self) {}
    fn chat(&self, _: Vec<(bool, String)>) {}
    fn settings(&self, _: &Settings) {}
    fn tap(&self, _: &Tap, _: &Facts) {}
}

unsafe extern "system" fn largest(h: HWND, best: LPARAM) -> windows::core::BOOL {
    unsafe {
        let best = &mut *(best.0 as *mut (i32, HWND));
        let (mut pid, mut r) = (0, RECT::default());
        GetWindowThreadProcessId(h, Some(&mut pid));
        let _ = GetWindowRect(h, &mut r);
        let ours = pid == std::process::id() && GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_APPWINDOW.0 != 0;
        if ours && r.right - r.left > best.0 {
            *best = (r.right - r.left, h);
        }
    }
    true.into()
}

fn window() -> HWND {
    let mut best = (0, HWND::default());
    let _ = unsafe { EnumWindows(Some(largest), LPARAM(&raw mut best as isize)) };
    best.1
}

unsafe extern "system" fn child(h: HWND, _: LPARAM) -> windows::core::BOOL {
    let (mut r, mut name) = (RECT::default(), [0u16; 60]);
    let n = unsafe {
        let _ = GetWindowRect(h, &mut r);
        GetClassNameW(h, &mut name)
    };
    println!("child {} seen {} at {} {} {}x{}", String::from_utf16_lossy(&name[..n as usize]), unsafe { IsWindowVisible(h) }.as_bool(), r.left, r.top, r.right - r.left, r.bottom - r.top);
    true.into()
}

fn photo(h: HWND, to: &str) {
    let _ = unsafe { EnumChildWindows(Some(h), Some(child), LPARAM(0)) };
    unsafe {
        let mut r = RECT::default();
        let _ = GetClientRect(h, &mut r);
        let (w, t) = (r.right, r.bottom);
        let screen = GetDC(None);
        let (dc, bmp) = (CreateCompatibleDC(Some(screen)), CreateCompatibleBitmap(screen, w, t));
        SelectObject(dc, bmp.into());
        println!("printed: {}", PrintWindow(h, dc, 2).as_bool());
        let head = BITMAPINFOHEADER { biSize: 40, biWidth: w, biHeight: -t, biPlanes: 1, biBitCount: 32, ..Default::default() };
        let mut px = vec![0u8; (w * t * 4) as usize];
        GetDIBits(dc, bmp, 0, t as u32, Some(px.as_mut_ptr().cast()), &mut BITMAPINFO { bmiHeader: head, ..Default::default() }, DIB_RGB_COLORS);
        for p in px.chunks_exact_mut(4) {
            p.swap(0, 2);
            p[3] = 255;
        }
        let size = tiny_skia::IntSize::from_wh(w as u32, t as u32).unwrap();
        tiny_skia::Pixmap::from_vec(px, size).unwrap().save_png(to).unwrap();
    }
}

fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    assert!(std::env::var_os("GLIDER_HOME").is_some(), "set GLIDER_HOME");
    let (link, news) = Link::new();
    let tell = link.clone();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            tokio::time::sleep(Duration::from_millis(1200)).await;
            let h = window();
            unsafe {
                let _ = SetWindowPos(h, None, -6000, 100, 1475, 975, SWP_NOACTIVATE | SWP_NOZORDER);
                let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            }
            let deck = WebDeck::new(tell.clone(), Arc::new(|_| None));
            let t = std::time::Instant::now();
            for order in [json!({"do": "open", "to": a[0]}), json!({"do": "pictures"}), json!({"do": "look"}), json!({"do": "press", "n": 9999})] {
                let r = deck.call("browser", order.clone(), &Stop::new()).await;
                println!("{:.2} s {order} failed {} picture {:?}\n{}\n", t.elapsed().as_secs_f32(), r.failed, r.picture.map(|p| (p.w, p.h)), r.text.chars().take(700).collect::<String>());
            }
            tokio::time::sleep(Duration::from_millis(700)).await;
            // Glider's windows stay out of pictures of the screen. This one shall be in one.
            let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::SetWindowDisplayAffinity(h, windows::Win32::UI::WindowsAndMessaging::WDA_NONE) };
            tokio::time::sleep(Duration::from_millis(400)).await;
            photo(h, &a[1]);
            tell.tell(News::Quit);
        });
    });
    let eyes = glider_eyes::ScreenEyes::start(Default::default())?;
    run(Options { eyes, commands: Vec::new(), window: true, alone: false, now: None, hidden: true, pretend: false, watch: None }, link, news, Box::new(Nobody))
}
