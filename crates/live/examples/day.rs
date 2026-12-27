//! Plays one task through the real windows without showing any of them, and saves pictures.
//! `day <output folder>`. Nothing appears on the screen and no model is asked.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Instant;

use glider_core::*;
use glider_live::{Engine, Link, News, Options, Watch, run};
use glider_screens::window::{Facts, Tap};
use glider_ui::{Canvas, Color, Gpu};

struct Nobody;
impl Engine for Nobody {
    fn send(&self, _: Command) {}
    fn listen(&self, _: bool) {}
    fn wake(&self) {}
    fn chat(&self, _: Vec<(bool, String)>) {}
    fn settings(&self, _: &Settings) {}
    fn tap(&self, _: &Tap, _: &Facts) {}
}

type Play = Vec<(f64, Box<dyn FnOnce(&Link)>)>;

/// Somebody asks for something and gets it. Times are seconds of the pretend clock.
fn play(main: Area) -> Play {
    let at = move |x: f32, y: f32| Point::new(main.x + (main.w as f32 * x) as i32, main.y + (main.h as f32 * y) as i32);
    let mut p: Play = Vec::new();
    let mut on = |t: f64, f: Box<dyn FnOnce(&Link)>| p.push((t, f));
    let work = |s: &'static str| -> Box<dyn FnOnce(&Link)> { Box::new(move |l| l.status(Status::Working { label: s.into() })) };
    on(0.4, Box::new(|l| l.heard("tell maya friday at four works, and send it", false)));
    on(1.2, Box::new(|l| l.heard("tell maya friday at four works, and send it", true)));
    on(1.2, Box::new(|l| l.status(Status::Thinking)));
    on(1.9, work("Opening Mail"));
    on(2.0, Box::new(move |l| { l.fly(at(0.35, 0.4), true); }));
    on(3.2, work("Writing to Maya"));
    on(3.2, Box::new(move |l| {
        let field = Area::new(at(0.4, 0.5).x, at(0.4, 0.5).y, 420, 60);
        l.show(Placed { show: Show::Circle { on: Target::Id(1), label: None }, area: Some(field), key: 0 });
        l.fly(at(0.52, 0.53), true);
    }));
    on(3.5, Box::new(|l| l.saying("Friday at 4 it is.")));
    on(5.0, Box::new(|l| l.status(Status::Done { text: "Sent".into(), seconds: 2.7, cost: 0.0 })));
    on(5.0, Box::new(|l| l.saying("Sent to Maya: Friday at 4 works for me.")));
    on(8.0, Box::new(|l| l.tell(News::Quit)));
    p
}

fn save(gpu: &mut Gpu, c: &Canvas, a: Area, back: Color, path: PathBuf) {
    let (w, h) = (a.w as u32, a.h as u32);
    let px = gpu.snapshot(w, h, c, None, 1.0).expect("picture");
    let mut p = tiny_skia::Pixmap::new(w, h).expect("size");
    let bg = [back.0[0], back.0[1], back.0[2]].map(|v| v * 255.0);
    for (d, s) in p.data_mut().chunks_exact_mut(4).zip(px.chunks_exact(4)) {
        let rest = 1.0 - s[3] as f32 / 255.0;
        for (k, from) in [2, 1, 0].into_iter().enumerate() {
            d[k] = (s[from] as f32 + bg[k] * rest).min(255.0) as u8;
        }
        d[3] = 255;
    }
    p.save_png(&path).expect("file");
    println!("{}", path.display());
}

fn main() -> anyhow::Result<()> {
    let out = PathBuf::from(std::env::args().nth(1).expect("output folder"));
    std::fs::create_dir_all(&out)?;
    // Not the owner's chats.
    let home = out.join("home");
    let _ = std::fs::remove_dir_all(&home);
    unsafe { std::env::set_var("GLIDER_HOME", &home) };
    let eyes = glider_eyes::ScreenEyes::start(Default::default())?;
    let main = eyes.screens().into_iter().find(|s| s.main).expect("a screen").area;
    let (link, news) = Link::new();
    let l = link.clone();
    let turns = Arc::new(AtomicU32::new(0));
    let n = turns.clone();
    let shots = [0.9f64, 1.7, 2.4, 4.3, 6.5];
    let mut play = play(main).into_iter().peekable();
    let mut next = 0;
    let folder = out.clone();
    let watch = move |w: &Watch, gpu: &mut Gpu| {
        n.fetch_add(1, Ordering::Relaxed);
        while play.peek().is_some_and(|p| w.seconds >= p.0) {
            play.next().map(|p| (p.1)(&l));
        }
        if next < shots.len() && w.seconds > shots[next] {
            save(gpu, w.orb.0, w.orb.1, Color::hex(0x5B7A8C), folder.join(format!("live-orb-{next}.png")));
            for (c, a) in &w.sheets {
                if !c.is_empty() {
                    save(gpu, c, *a, Color::hex(0x5B7A8C), folder.join(format!("live-sheet-{next}.png")));
                }
            }
            if let Some((c, a)) = w.window {
                save(gpu, c, a, Color::hex(0x5B7A8C), folder.join(format!("live-window-{next}.png")));
            }
            next += 1;
        }
        true
    };
    let t = Instant::now();
    run(Options { eyes, commands: Vec::new(), window: true, alone: false, now: None, hidden: true, pretend: true, watch: Some(Box::new(watch)) }, link, news, Box::new(Nobody))?;
    let (n, s) = (turns.load(Ordering::Relaxed), t.elapsed().as_secs_f32());
    println!("{n} pictures in {s:.1} s, {:.1} ms each with all windows", s * 1000.0 / n as f32);
    Ok(())
}
