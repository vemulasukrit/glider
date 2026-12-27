//! Notes and answers on the real screen, over a window of its own that scrolls, moves, changes its page and is covered.
//! `real <output folder>`. It takes half a minute, never takes the keyboard, and stops as soon as somebody touches the
//! PC. No model is asked. Set GLIDER_HOME to an empty folder.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command as Program, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use glider_core::face::Whereabouts;
use glider_core::*;
use glider_live::{Engine, Link, News, Options, Watch, run};
use glider_screens::window::{Facts, Tap};
use glider_ui::Gpu;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

// ------------------------------------------------------------------- the page: a program of its own

const TITLE: i32 = 44;
const ROW: i32 = 46;
static SCROLL: AtomicI32 = AtomicI32::new(0);
static PAGE: AtomicI32 = AtomicI32::new(0);
static DARK: AtomicBool = AtomicBool::new(false);

const WHO: &[&str] = &["Maya", "Arjun", "Lena", "Tom", "Priya", "Noah", "Sara", "Ivan", "Chloe", "Ravi", "Emma"];
const WHAT: &[&str] = &["fruit and vegetables", "a new keyboard", "the train to Delhi", "paper for the printer", "coffee beans", "two lamps", "repairs", "a chair"];

/// Button "Pay" of this row, in the window.
fn button(row: i32, wide: i32) -> Area {
    Area::new(wide - 170, TITLE + row * ROW + 8, 110, 30)
}

fn text(dc: HDC, s: &str, x: i32, y: i32, color: u32) {
    let all: Vec<u16> = s.encode_utf16().collect();
    unsafe {
        SetTextColor(dc, COLORREF(color));
        let _ = TextOutW(dc, x, y, &all);
    }
}

fn paint(h: HWND) {
    unsafe {
        let mut p = PAINTSTRUCT::default();
        let to = BeginPaint(h, &mut p);
        let mut r = RECT::default();
        let _ = GetClientRect(h, &mut r);
        let dc = CreateCompatibleDC(Some(to));
        let map = CreateCompatibleBitmap(to, r.right, r.bottom);
        let old = SelectObject(dc, map.into());
        let dark = DARK.load(Relaxed);
        let fill = |r: RECT, c: u32| {
            let b = CreateSolidBrush(COLORREF(c));
            FillRect(dc, &r, b);
            let _ = DeleteObject(b.into());
        };
        let (back, ink, soft) = if dark { (0x201c1a, 0xe8e8e8, 0x3a3432) } else { (0xffffff, 0x202020, 0xeeeae6) };
        fill(r, back);
        let font = CreateFontW(-19, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, w!("Segoe UI"));
        let was = SelectObject(dc, font.into());
        SetBkMode(dc, TRANSPARENT);
        let (scroll, page) = (SCROLL.load(Relaxed), PAGE.load(Relaxed));
        for row in (scroll / ROW - 1).max(0)..(scroll + r.bottom) / ROW + 1 {
            let y = TITLE + row * ROW - scroll;
            let n = (row * 7 + page * 13) as usize;
            fill(RECT { left: 24, top: y + ROW - 1, right: r.right - 24, bottom: y + ROW }, soft);
            text(dc, &format!("{}  bought {}", WHO[n % WHO.len()], WHAT[(n / 3 + row as usize) % WHAT.len()]), 30, y + 10, ink);
            text(dc, &format!("{}.{:02}", 12 + (n * 37) % 480, (n * 53) % 100), 420, y + 10, ink);
            let b = button(row, r.right);
            fill(RECT { left: b.x, top: b.y - scroll, right: b.right(), bottom: b.bottom() - scroll }, 0xd07a2e);
            text(dc, "Pay", b.x + 38, b.y - scroll + 2, 0xffffff);
        }
        fill(RECT { left: 0, top: 0, right: r.right, bottom: TITLE }, soft);
        text(dc, if page == 0 { "Test page: bills of this month" } else { "Test page: another tab" }, 16, 10, ink);
        let _ = BitBlt(to, 0, 0, r.right, r.bottom, Some(dc), 0, 0, SRCCOPY);
        SelectObject(dc, was);
        SelectObject(dc, old);
        let _ = DeleteObject(font.into());
        let _ = DeleteObject(map.into());
        let _ = DeleteDC(dc);
        let _ = EndPaint(h, &p);
    }
}

unsafe extern "system" fn page_window(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_PAINT => paint(h),
        WM_ERASEBKGND => return LRESULT(1),
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        _ => return unsafe { DefWindowProcW(h, m, w, l) },
    }
    LRESULT(0)
}

fn page() -> anyhow::Result<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let class = WNDCLASSW { lpfnWndProc: Some(page_window), lpszClassName: w!("GliderTestPage"), style: CS_HREDRAW | CS_VREDRAW, ..Default::default() };
        RegisterClassW(&class);
        let new = |shown: bool| -> anyhow::Result<HWND> {
            let h = CreateWindowExW(WS_EX_TOPMOST | WS_EX_NOACTIVATE, w!("GliderTestPage"), w!("Glider test page"), WS_POPUP | WS_MINIMIZEBOX, 200, 200, 900, 640, None, None, None, None)?;
            if shown {
                let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            }
            Ok(h)
        };
        let (main, cover) = (new(true)?, new(false)?);
        let (main_id, cover_id) = (main.0 as isize, cover.0 as isize);
        let thread = windows::Win32::System::Threading::GetCurrentThreadId();
        std::thread::spawn(move || {
            let (main, cover) = (HWND(main_id as *mut _), HWND(cover_id as *mut _));
            for l in std::io::stdin().lines() {
                let Ok(l) = l else { break };
                let mut a = l.split(' ');
                let what = a.next().unwrap_or_default().to_owned();
                let n: Vec<i32> = a.filter_map(|n| n.parse().ok()).collect();
                let place = |h, n: &[i32]| SetWindowPos(h, None, n[0], n[1], n[2], n[3], SWP_NOACTIVATE | SWP_NOZORDER);
                match what.as_str() {
                    "scroll" => SCROLL.store(n[0], Relaxed),
                    "page" => PAGE.store(n[0], Relaxed),
                    "dark" => DARK.store(n[0] == 1, Relaxed),
                    "place" => drop(place(main, &n)),
                    "cover" => {
                        let _ = SetWindowPos(cover, Some(HWND_TOPMOST), n[0], n[1], n[2], n[3], SWP_NOACTIVATE | SWP_SHOWWINDOW);
                    }
                    "uncover" => drop(ShowWindowAsync(cover, SW_HIDE)),
                    "small" => drop(ShowWindowAsync(main, SW_SHOWMINNOACTIVE)),
                    "back" => drop(ShowWindowAsync(main, SW_SHOWNOACTIVATE)),
                    _ => break,
                }
                let _ = RedrawWindow(Some(main), None, None, RDW_INVALIDATE | RDW_UPDATENOW);
                println!("ok");
            }
            let _ = PostThreadMessageW(thread, WM_QUIT, WPARAM(0), LPARAM(0));
        });
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            DispatchMessageW(&m);
        }
    }
    Ok(())
}

// ------------------------------------------------------------------- the play

struct Nobody;
impl Engine for Nobody {
    fn send(&self, _: Command) {}
    fn listen(&self, _: bool) {}
    fn wake(&self) {}
    fn chat(&self, _: Vec<(bool, String)>) {}
    fn settings(&self, _: &Settings) {}
    fn tap(&self, _: &Tap, _: &Facts) {}
}

fn last_touch() -> u32 {
    let mut l = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    let _ = unsafe { GetLastInputInfo(&mut l) };
    l.dwTime
}

/// What the drawing thread sees: every note, its place, and whether it is hidden.
#[derive(Default)]
struct Seen {
    notes: Vec<(u32, Area, bool)>,
    photo: Option<String>,
}

struct Play {
    page: Child,
    to: ChildStdin,
    from: BufReader<std::process::ChildStdout>,
    seen: Arc<Mutex<Seen>>,
    link: Link,
    at: Area,
    scroll: i32,
    bad: u32,
}

impl Play {
    fn tell(&mut self, s: &str) {
        let _ = writeln!(self.to, "{s}");
        let mut l = String::new();
        let _ = self.from.read_line(&mut l);
    }
    fn wait(&self, ms: u64) {
        std::thread::sleep(Duration::from_millis(ms));
    }
    fn target(&self, row: i32) -> Area {
        let b = button(row, self.at.w);
        Area { x: self.at.x + b.x, y: self.at.y + b.y - self.scroll, ..b }
    }
    /// How long until every note is where it belongs. `None` in the list: it must be hidden.
    fn check(&mut self, what: &str, want: &[Option<Area>]) {
        let from = Instant::now();
        let mut now;
        loop {
            now = self.seen.lock().unwrap().notes.clone();
            let fits = |(n, w): (&(u32, Area, bool), &Option<Area>)| match w {
                Some(a) => !n.2 && (n.1.x - a.x).abs() <= 2 && (n.1.y - a.y).abs() <= 2,
                None => n.2,
            };
            if now.len() == want.len() && now.iter().zip(want).all(fits) {
                println!("ok    {what}: after {} ms", from.elapsed().as_millis());
                return;
            }
            if from.elapsed().as_millis() > 2500 {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        self.bad += 1;
        println!("WRONG {what}: {now:?}, not {want:?}");
    }
    fn photo(&self, name: &str) {
        self.seen.lock().unwrap().photo = Some(name.into());
        while self.seen.lock().unwrap().photo.is_some() {
            self.wait(10);
        }
    }

    fn play(&mut self) {
        let (a, b) = (3, 8);
        self.tell(&format!("place {} {} {} {}", self.at.x, self.at.y, self.at.w, self.at.h));
        self.wait(500);
        self.link.heard("which bills are still open", true);
        self.link.status(Status::Thinking);
        self.wait(300);
        let show = |p: &Play, show: Show, row: i32, key: u32| p.link.show(Placed { show, area: Some(p.target(row)), key });
        show(self, Show::Circle { on: Target::Id(1), label: Some("Due today".into()) }, a, 1);
        show(self, Show::Say { text: "This one is twice what you paid last month".into(), near: Some(Target::Id(2)) }, b, 2);
        self.link.saying("Two bills are open. **Together 412.00**, both due this week.");
        self.link.status(Status::Done { text: "Two bills".into(), seconds: 1.0, cost: 0.0 });
        self.wait(1100);
        self.check("two notes", &[Some(self.target(a)), Some(self.target(b))]);
        self.photo("1-short");
        // Like a hand on a wheel: small steps, one for each picture.
        let mut worst = Duration::ZERO;
        for n in 1..=30 {
            self.scroll = n * 4;
            self.tell(&format!("scroll {}", self.scroll));
            let from = Instant::now();
            let want = self.target(a).y;
            while self.seen.lock().unwrap().notes.first().is_some_and(|s| (s.1.y - want).abs() > 1) && from.elapsed().as_millis() < 400 {
                std::thread::sleep(Duration::from_millis(1));
            }
            worst = worst.max(from.elapsed());
        }
        println!("      while scrolling: at most {} ms behind", worst.as_millis());
        self.check("scrolled a little", &[Some(self.target(a)), Some(self.target(b))]);
        self.photo("2-scrolled");
        self.scroll = 260;
        self.tell("scroll 260");
        self.check("one is out of sight", &[None, Some(self.target(b))]);
        self.scroll = 2600;
        self.tell("scroll 2600");
        self.check("both are out of sight", &[None, None]);
        self.scroll = 0;
        self.tell("scroll 0");
        self.check("back at the top", &[Some(self.target(a)), Some(self.target(b))]);
        self.tell("page 1");
        self.check("another tab", &[None, None]);
        self.wait(700);
        self.photo("3-another-tab");
        self.tell("page 0");
        self.check("the first tab again", &[Some(self.target(a)), Some(self.target(b))]);
        for n in 1..=25 {
            self.at.x += 6;
            self.at.y += 2;
            self.tell(&format!("place {} {} {} {}", self.at.x, self.at.y, self.at.w, self.at.h));
            self.wait(12);
            let _ = n;
        }
        self.check("the window was moved", &[Some(self.target(a)), Some(self.target(b))]);
        self.at.w += 120;
        self.at.h -= 60;
        self.tell(&format!("place {} {} {} {}", self.at.x, self.at.y, self.at.w, self.at.h));
        self.check("it was made wider", &[Some(self.target(a)), Some(self.target(b))]);
        self.wait(500);
        self.photo("4-wider");
        self.tell(&format!("cover {} {} {} {}", self.at.x + 300, self.at.y + 20, 900, 300));
        self.check("another window over the first", &[None, Some(self.target(b))]);
        self.tell("uncover");
        self.check("it is gone", &[Some(self.target(a)), Some(self.target(b))]);
        self.tell("small");
        self.check("minimised", &[None, None]);
        self.tell("back");
        self.check("and back", &[Some(self.target(a)), Some(self.target(b))]);
        self.tell("dark 1");
        // All colours are other ones, so the pixels say nothing. The list of controls does.
        self.wait(500);
        for (key, row) in [(1, a), (2, b)] {
            self.link.whereabouts(key, Whereabouts::At(self.target(row)));
        }
        self.check("a dark theme", &[Some(self.target(a)), Some(self.target(b))]);
        self.link.saying(LONG);
        self.wait(1500);
        self.photo("5-long-dark");
        self.tell("quit");
        let _ = self.page.wait();
        self.check("the window was closed", &[]);
        self.wait(300);
        self.link.tell(News::Escape);
        self.wait(600);
        self.photo("6-dismissed");
        println!("{} wrong", self.bad);
        self.link.tell(News::Quit);
    }
}

const LONG: &str = "**What changed this month**\n\nYou spent 1,284.60 in December, 9% more than in November. Most of it is fruit and vegetables, which went up by a third since the frost. Paper and coffee stayed where they were.\n\n**Still open**\n- Maya: 412.00, due today\n- Arjun: 96.40, due on Thursday\n- The train to Delhi: 58.15, already late by two days\n\n**What I would do**\nPay the train first, because the fee doubles after a week. Maya's bill can wait until this evening. Arjun has sent the same amount twice, on the 4th and on the 11th, so ask before you pay the second one.\n\n**Next month**\nIf prices stay like this, plan about 1,350.00. Buying apples and oranges at the market on Saturdays would bring it back under 1,250.00. I can remind you on Friday evening, and I can write to Arjun now if you like.";

fn main() -> anyhow::Result<()> {
    let first = std::env::args().nth(1).expect("output folder");
    if first == "page" {
        return page();
    }
    let out = std::path::PathBuf::from(first);
    std::fs::create_dir_all(&out)?;
    let eyes = glider_eyes::ScreenEyes::start(Default::default())?;
    let screen = eyes.screens().into_iter().find(|s| s.main).expect("a screen");
    let (link, news) = Link::new();
    let seen = Arc::new(Mutex::new(Seen::default()));
    let mut page = Program::new(std::env::current_exe()?).arg("page").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?;
    let (to, from) = (page.stdin.take().unwrap(), BufReader::new(page.stdout.take().unwrap()));
    let at = Area::new(screen.work.x + 90, screen.work.y + 170, 940, 640);
    let mut play = Play { page, to, from, seen: seen.clone(), link: link.clone(), at, scroll: 0, bad: 0 };
    std::thread::spawn(move || play.play());
    let touched = last_touch();
    let look = eyes.clone();
    let mut asked = None;
    let began = Instant::now();
    let watch = move |w: &Watch, gpu: &mut Gpu| {
        if last_touch() != touched {
            println!("somebody is here: stopped");
            return false;
        }

        if began.elapsed().as_secs() >= 40 {
            println!("too long");
            return false;
        }
        let mut s = seen.lock().unwrap();
        s.notes.clone_from(&w.notes);
        if s.photo.is_some() && asked.take().is_none() {
            asked = Some(()); // One more turn, so that the picture is of now.
        } else if let Some(name) = s.photo.take() {
            photo(&look, gpu, w, screen.area, &out.join(format!("{name}.png")));
        }
        true
    };
    run(Options { eyes, commands: Vec::new(), window: false, alone: true, now: None, hidden: false, pretend: false, watch: Some(Box::new(watch)) }, link, news, Box::new(Nobody))
}

/// The screen without Glider, and over it what Glider draws: nobody can take a picture of both at once.
fn photo(eyes: &glider_eyes::ScreenEyes, gpu: &mut Gpu, w: &Watch, screen: Area, to: &std::path::Path) {
    let p = eyes.look(&Look::screen(4096, 4096)).expect("a look");
    let (mut px, pw, ph) = glider_live::pixels::open(&p, p.w, p.h).expect("pixels");
    let below: Vec<u8> = px.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], 255]).collect();
    let below = gpu.sheet_from_bgra(pw, ph, &below).expect("sheet");
    let mut over = |c: &glider_ui::Canvas, a: Area| {
        let behind = glider_ui::Behind { sheet: &below, x: (a.x - screen.x) as f32, y: (a.y - screen.y) as f32 };
        let top = gpu.snapshot(a.w as u32, a.h as u32, c, Some(behind), 1.0).expect("picture");
        for (n, s) in top.chunks_exact(4).enumerate() {
            let (x, y) = (a.x - screen.x + n as i32 % a.w, a.y - screen.y + n as i32 / a.w);
            if x < 0 || y < 0 || x >= pw as i32 || y >= ph as i32 || s[3] == 0 {
                continue;
            }
            let d = &mut px[(y as usize * pw as usize + x as usize) * 4..][..4];
            for (k, from) in [2, 1, 0].into_iter().enumerate() {
                d[k] = (s[from] as u32 + d[k] as u32 * (255 - s[3] as u32) / 255).min(255) as u8;
            }
        }
    };
    for (c, a) in &w.sheets {
        over(c, *a);
    }
    over(w.orb.0, w.orb.1);
    let size = tiny_skia::IntSize::from_wh(pw, ph).expect("size");
    tiny_skia::Pixmap::from_vec(px, size).expect("picture").save_png(to).expect("file");
}
