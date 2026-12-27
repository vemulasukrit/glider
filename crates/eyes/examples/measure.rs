//! How fast are the eyes on this PC? Prints numbers only. No picture is shown, saved or sent.
//!
//! `cargo run -p glider-eyes --example measure`, or with `-- cold` at the end to see what the very first
//! picture costs without `get_ready`. `-- first` measures nothing but the first picture.
//!
//! It shows a tiny window in a corner for a few seconds, to have something that changes.

#[path = "window/mod.rs"]
mod window;

use std::arch::x86_64::_rdtsc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use glider_core::{Area, Eyes, Look, LookAt};
use glider_eyes::{EyesOptions, LookTime, Memory, ScreenEyes, Way};
use window::Window;
use windows::Win32::Foundation::{FILETIME, HANDLE};
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::Threading::{GetCurrentProcess, GetSystemTimes};

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// The middle one, the best one and the worst one, in milliseconds.
fn middle_and_worst(mut times: Vec<Duration>) -> String {
    times.sort();
    let (best, middle, worst) = (times.first(), times.get(times.len() / 2), times.last());
    let show = |t: Option<&Duration>| t.map_or(f64::NAN, |t| ms(*t));
    format!("{:6.2} ms (best {:.2}, worst {:.2})", show(middle), show(best), show(worst))
}

/// Processor cycles this program used so far.
fn cycles() -> u64 {
    windows_core::link!("kernel32.dll" "system" fn QueryProcessCycleTime(process: HANDLE, cycles: *mut u64) -> i32);
    let mut cycles = 0;
    unsafe { QueryProcessCycleTime(GetCurrentProcess(), &mut cycles) };
    cycles
}

/// Time that all threads of this program together kept the processor working. Unlike the clock, it does not grow when other
/// programs keep the processor busy.
fn worked() -> Duration {
    static RATE: std::sync::OnceLock<f64> = std::sync::OnceLock::new();
    let rate = RATE.get_or_init(|| {
        let (start, clock) = (Instant::now(), unsafe { _rdtsc() });
        thread::sleep(Duration::from_millis(200));
        (unsafe { _rdtsc() } - clock) as f64 / start.elapsed().as_secs_f64()
    });
    Duration::from_secs_f64(cycles() as f64 / rate)
}

/// How busy the whole PC is right now, in percent. Times measured on a busy PC say little.
fn load() -> f64 {
    let times = || {
        let (mut idle, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
        // If Windows does not say, the result is not a number, which is the truth.
        let _ = unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) };
        let number = |t: FILETIME| ((t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64) as f64;
        (number(idle), number(kernel) + number(user))
    };
    let before = times();
    thread::sleep(Duration::from_millis(1000));
    let after = times();
    100.0 - (after.0 - before.0) / (after.1 - before.1) * 100.0
}

/// How much of one processor core this program uses while `work` runs, in percent.
fn processor_use(work: impl FnOnce()) -> f64 {
    let (used, clock) = (cycles(), unsafe { _rdtsc() });
    work();
    (cycles() - used) as f64 / (unsafe { _rdtsc() } - clock) as f64 * 100.0
}

fn memory() -> f64 {
    let mut about = PROCESS_MEMORY_COUNTERS_EX::default();
    let size = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    let asked = unsafe { GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut about).cast(), size) };
    if asked.is_ok() { about.PrivateUsage as f64 / 1048576.0 } else { f64::NAN }
}

fn asleep(eyes: &ScreenEyes) -> bool {
    eyes.sights().iter().all(|s| s.way == Way::Asleep)
}

fn time_looks(eyes: &ScreenEyes, name: &str, look: Look, times: usize) -> anyhow::Result<()> {
    let (mut totals, mut work) = (Vec::new(), Vec::new());
    let mut parts: Vec<LookTime> = Vec::new();
    let mut about = String::new();
    for _ in 0..times {
        let (start, before) = (Instant::now(), worked());
        let (picture, time) = eyes.look_timed(&look)?;
        totals.push(start.elapsed());
        work.push(worked() - before);
        parts.push(time);
        about = format!("{} x {}, {} KB", picture.w, picture.h, picture.bytes.len() / 1024);
        thread::sleep(Duration::from_millis(30));
    }
    show_times(name, totals, work, &parts, &about);
    Ok(())
}

fn show_times(name: &str, totals: Vec<Duration>, mut work: Vec<Duration>, parts: &[LookTime], about: &str) {
    let part = |f: fn(&LookTime) -> Duration| {
        let mut all: Vec<Duration> = parts.iter().map(f).collect();
        all.sort();
        all[all.len() / 2]
    };
    let middle = LookTime { wait: part(|t| t.wait), draw: part(|t| t.draw), read: part(|t| t.read), pack: part(|t| t.pack) };
    work.sort();
    println!("  {name:<18} {}   [{about}]", middle_and_worst(totals));
    println!("  {:<18} {}; work on all cores {:.2} ms", "", phases(&middle), ms(work[work.len() / 2]));
}

fn phases(t: &LookTime) -> String {
    format!("wait {:.2} + draw {:.2} + read {:.2} + pack {:.2}", ms(t.wait), ms(t.draw), ms(t.read), ms(t.pack))
}

/// What one step costs when only a little of the screen changed.
fn time_changes(eyes: &ScreenEyes) -> anyhow::Result<()> {
    let screen = eyes.screens().into_iter().find(|s| s.main).ok_or_else(|| anyhow::anyhow!("no screen"))?;
    let window = Window::show(Window::corner(&screen, 120, 48), [40, 40, 40])?;
    // Only the corner with our window counts here. Whatever else moves on the screen is ignored.
    let a = screen.area;
    let (x, y) = (window.area.x - 200, window.area.y - 200);
    let around = [
        Area::new(a.x, a.y, a.w, y - a.y),
        Area::new(a.x, y, x - a.x, a.h),
        Area::new(a.x, window.area.bottom() + 8, a.w, a.h),
    ];
    eyes.set_ignore(around.to_vec());
    let (ask, mut memory) = (Look { at: LookAt::Area(a), ..Look::screen(1176, 784) }, Memory::default());
    let first = Instant::now();
    eyes.look_again(&ask, &mut memory)?;
    println!("only what changed since the last look:");
    println!("  the first one shows everything       {:6.2} ms", ms(first.elapsed()));
    for (name, changes) in [("a button changed", true), ("nothing changed", false)] {
        let (mut totals, mut work, mut parts, mut about) = (Vec::new(), Vec::new(), Vec::new(), String::new());
        for n in 0..40u32 {
            if changes {
                window.paint([(n * 90) as u8, (n * 50) as u8, 200]);
                thread::sleep(Duration::from_millis(40));
            }
            let (start, before) = (Instant::now(), worked());
            let change = eyes.look_again(&ask, &mut memory)?;
            totals.push(start.elapsed());
            work.push(worked() - before);
            parts.push(change.time);
            let sizes: Vec<String> =
                change.pictures.iter().map(|p| format!("{} x {}, {:.1} KB", p.w, p.h, p.bytes.len() as f64 / 1024.0)).collect();
            about = if sizes.is_empty() { "no picture".into() } else { sizes.join(" and ") };
        }
        show_times(name, totals, work, &parts, &about);
    }
    eyes.set_ignore(Vec::new());
    Ok(())
}

fn time_restarts(eyes: &ScreenEyes) -> anyhow::Result<()> {
    let (mut looks, mut waits) = (Vec::new(), Vec::new());
    for _ in 0..6 {
        while !asleep(eyes) {
            thread::sleep(Duration::from_millis(20));
        }
        let start = Instant::now();
        let (_, time) = eyes.look_timed(&Look::screen(1176, 784))?;
        looks.push(start.elapsed());
        waits.push(time.wait);
    }
    println!("waking up again, until the first image {}", middle_and_worst(waits));
    println!("waking up again, whole picture         {}", middle_and_worst(looks));
    Ok(())
}

fn time_backdrop(eyes: &ScreenEyes) -> anyhow::Result<()> {
    let screen = eyes.screens().into_iter().find(|s| s.main).ok_or_else(|| anyhow::anyhow!("no screen"))?;
    let window = Window::show(Window::corner(&screen, 48, 48), [40, 40, 40])?;
    let told = Arc::new(AtomicU32::new(0));
    let count = told.clone();
    let area = Area::new(window.area.x - 560, window.area.y - 90, 640, 160);
    let changed = move || {
        count.fetch_add(1, Ordering::SeqCst);
    };
    let glass = eyes.backdrop(area, Arc::new(changed))?;
    window.wait(Duration::from_secs(2), || glass.shows().is_some());

    let moves = (0..200)
        .map(|n| {
            let start = Instant::now();
            glass.move_to(Area::new(area.x - n % 50, area.y, area.w, area.h));
            let took = start.elapsed();
            thread::sleep(Duration::from_millis(2));
            took
        })
        .collect();
    println!("backdrop of 640 x 160:");
    println!("  move_to, filled when it returns      {}", middle_and_worst(moves));

    glass.move_to(area);
    let mut news = Vec::new();
    let busy = processor_use(|| {
        for n in 0..120u32 {
            let before = told.load(Ordering::SeqCst);
            let start = Instant::now();
            window.paint([(n * 90) as u8, (n * 50) as u8, 200]);
            if window.wait(Duration::from_millis(500), || told.load(Ordering::SeqCst) > before) {
                news.push(start.elapsed());
            }
            thread::sleep(Duration::from_millis(7));
        }
    });
    let refreshes = news.len();
    println!("  from drawing to changed()            {}, {refreshes} of 120 seen", middle_and_worst(news));
    println!("  processor while it changes nonstop   {busy:6.2} % of one core, with this program's own polling");

    drop(window);
    thread::sleep(Duration::from_millis(300));
    let before = told.load(Ordering::SeqCst);
    let quiet = processor_use(|| thread::sleep(Duration::from_secs(5)));
    let news = told.load(Ordering::SeqCst) - before;
    println!("  processor, live for 5 seconds        {quiet:6.3} % of one core, {news} changes under it");
    glass.pause(true);
    Ok(())
}

/// Only the first picture, with and without a warning before it.
fn first_picture() -> anyhow::Result<()> {
    let eyes = ScreenEyes::start(EyesOptions::default())?;
    if !std::env::args().any(|a| a == "cold") {
        eyes.get_ready();
        thread::sleep(Duration::from_millis(1500));
    }
    let start = Instant::now();
    let (_, time) = eyes.look_timed(&Look::screen(1176, 784))?;
    println!("first picture {:6.2} ms = {}", ms(start.elapsed()), phases(&time));
    Ok(())
}

fn main() -> anyhow::Result<()> {
    if std::env::args().any(|a| a == "first") {
        return first_picture();
    }
    println!("the PC is busy with other things       {:6.0} %", load());
    let start = Instant::now();
    let eyes = ScreenEyes::start(EyesOptions { linger: Duration::from_millis(1500), ..EyesOptions::default() })?;
    let started = start.elapsed();
    let cold = std::env::args().any(|a| a == "cold");
    if !cold {
        eyes.get_ready();
        thread::sleep(Duration::from_millis(1500));
    }
    let first = Instant::now();
    let (_, time) = eyes.look_timed(&Look::screen(1176, 784))?;
    let took = first.elapsed();
    println!("start                                  {:6.2} ms", ms(started));
    let how = if cold { "without warning" } else { "after get_ready" };
    println!("first picture ever, {how}    {:6.2} ms = {}", ms(took), phases(&time));
    for s in eyes.sights() {
        println!("  screen {} x {} at {:.0}%: {:?}", s.screen.area.w, s.screen.area.h, s.screen.scale * 100.0, s.way);
    }

    println!("pictures while awake:");
    let full = |sharp| Look { at: LookAt::Screen, max_w: 9999, max_h: 9999, sharp };
    time_looks(&eyes, "1176 x 784, JPEG", Look::screen(1176, 784), 40)?;
    time_looks(&eyes, "full size, JPEG", full(false), 15)?;
    time_looks(&eyes, "1176 x 784, PNG", Look { sharp: true, ..Look::screen(1176, 784) }, 15)?;
    time_looks(&eyes, "full size, PNG", full(true), 8)?;
    println!("memory while awake                     {:6.1} MB", memory());

    time_changes(&eyes)?;
    time_restarts(&eyes)?;
    time_backdrop(&eyes)?;

    while !asleep(&eyes) {
        thread::sleep(Duration::from_millis(20));
    }
    println!("memory while asleep                    {:6.1} MB", memory());
    let idle = processor_use(|| thread::sleep(Duration::from_secs(5)));
    println!("processor, asleep for 5 seconds        {idle:6.3} % of one core");
    Ok(())
}
