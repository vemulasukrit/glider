//! Makes a short film of Glider at work on a pretend desk, frame by frame and
//! off-screen. `film <wallpapers> <file.mp4>`

#[path = "studio/mod.rs"]
mod studio;

use std::io::Write;
use std::process::{Command, Stdio};

use glider_core::face::*;
use glider_screens::art::Tool;
use glider_screens::bar::*;
use glider_screens::stage::Stage;
use glider_ui::view::*;
use glider_ui::*;
use studio::*;

const W: u32 = 1600;
const H: u32 = 1000;
const FPS: f32 = 60.0;
const LONG: f32 = 28.5;
const REPLY: &str = "Friday at 4 works for me. Talk then!";
/// What the user says, and when. Only the film shows it; Glider never does.
const SAID: [(&str, f32, f32); 3] =
    [("tell Maya Friday at four works, and send it", 1.9, 4.9), ("okay now clear my screen and draw me a koi pond", 8.6, 11.6), ("beautiful. get rid of it", 24.4, 26.0)];

/// The words said between two moments.
fn spoken(text: &str, t: f32, from: f32, to: f32) -> String {
    let all: Vec<&str> = text.split(' ').collect();
    let n = ((t - from) / (to - from) * all.len() as f32).ceil().clamp(0.0, all.len() as f32) as usize;
    all[..n].join(" ")
}

/// How loud a voice is while it talks.
fn loud(t: f32, from: f32, to: f32) -> f32 {
    if t < from || t > to {
        return 0.0;
    }
    (0.42 + 0.34 * (t * 13.0).sin() * (t * 4.7).cos() + 0.24 * (t * 29.0).sin()).clamp(0.08, 1.0)
}

fn facts(t: f32) -> Facts {
    let mut f = Facts { awake: (0.6..27.6).contains(&t), ..Facts::default() };
    f.mic = f.awake;
    f.status = Status::Listening;
    f.level = SAID.iter().map(|(_, from, to)| loud(t, *from, *to)).fold(0.0, f32::max);
    let work = |s: &str| Status::Working { label: s.into() };
    match t {
        // It is on its way before the sentence is finished.
        t if (2.8..6.9).contains(&t) => f.status = work("Writing to Maya"),
        t if (6.9..8.5).contains(&t) => f.status = Status::Done { text: "Sent".into(), seconds: 0.0, cost: 0.0 },
        t if (10.0..11.3).contains(&t) => f.status = work("Clearing your screen"),
        t if (11.3..22.4).contains(&t) => f.status = work("Koi pond"),
        _ => {}
    }
    f
}

/// Subtitles of the film.
fn subtitle(ui: &mut Ui<()>, c: &mut Canvas, t: f32, w: f32, h: f32) {
    let Some((text, from, to)) = SAID.iter().find(|(_, a, b)| t >= *a && t < b + 0.7) else { return };
    let v: View<()> = row([line(format!("\u{201c}{}\u{201d}", spoken(text, t, *from, *to)), Type { size: 19.0, line: 26.0, weight: 520, track: -0.01, mono: false, even: false }).ink(Color::WHITE)]).pad2(8.0, 16.0);
    let l = ui.lay(v, None, None);
    let r = Rect::new((w - l.w) * 0.5, h - 72.0, l.w, l.h);
    c.round(r, 12.0, Color::hex(0x000000).a(0.42));
    ui.draw(&l, r.x, r.y, c);
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut s = Studio::new(&a[1], W, H);
    let (uw, uh) = (W as f32 / K, H as f32 / K);
    let desk = s.desk("lake");
    let mut o = Office::default();
    let mut office_ui: Ui<()> = Ui::new();
    office_ui.still = true;
    let (mut desk_c, mut stage_c, mut bar_c) = (Canvas::new(K), Canvas::new(K), Canvas::new(K));
    // Everybody shares one set of letters on the graphics card.
    let mut fonts = Fonts::new();
    let (mut stage, mut bar) = (Stage::new(uw, uh), Bar::new());

    std::mem::swap(&mut fonts, &mut office_ui.fonts);
    let mut p = office_on(&mut office_ui, &mut desk_c, &o);
    s.dress(&desk, &mut office_ui.fonts, &desk_c);
    std::mem::swap(&mut fonts, &mut office_ui.fonts);

    let mut ff = Command::new("ffmpeg")
        .args(["-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "bgra", "-s", &format!("{W}x{H}"), "-r", "60", "-i", "-"])
        .args(["-c:v", "libx264", "-preset", "veryfast", "-crf", "18", "-pix_fmt", "yuv420p", "-movflags", "+faststart", &a[2]])
        .stdin(Stdio::piped())
        .spawn()
        .expect("ffmpeg");
    let mut pipe = ff.stdin.take().unwrap();

    let koi = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/art/koi.svg")).unwrap();
    let (mut gone, mut sub_ui, mut sub_c) = (0.0f32, Ui::<()>::new(), Canvas::new(K));
    sub_ui.still = true;
    let left = (uw - LAYER.0) * 0.5;
    let mut before = 0.0f32;
    for n in 0..(LONG * FPS) as usize {
        let t = n as f32 / FPS;
        let now = |at: f32| before < at && t >= at;
        let mut fresh = false;
        if now(2.7) {
            stage.fly((p.reply.x + 40.0, p.reply.y + 26.0), true);
        }
        if t > 3.4 && t < 5.6 {
            let k = (((t - 3.5) / 1.6).clamp(0.0, 1.0) * REPLY.len() as f32) as usize;
            if o.reply.len() != k {
                o.reply = REPLY[..k].into();
                fresh = true;
            }
        }
        if (3.45..5.55).contains(&t) {
            stage.glider.write_at(Some(p.caret));
        }
        if now(5.55) {
            stage.glider.write_at(None);
            stage.fly(p.send.center(), true);
        }
        if now(6.3) {
            (o.sent, o.moved) = (true, true);
            fresh = true;
        }
        if now(7.0) {
            stage.home();
        }
        // The window folds away, then the drawing begins on the empty desk.
        if (10.6..11.1).contains(&t) {
            gone = ((t - 10.6) / 0.32).clamp(0.0, 1.0);
            fresh = true;
        }
        if now(11.3) {
            stage.draw(&koi, Rect::new(uw * 0.5 - 400.0, 78.0, 800.0, 700.0), Tool::Pen, Some(10.2)).unwrap();
        }
        if now(22.6) {
            stage.home();
        }
        if now(25.6) {
            stage.show(&Show::Clear, None);
        }
        if fresh {
            std::mem::swap(&mut fonts, &mut office_ui.fonts);
            p = office_on(&mut office_ui, &mut desk_c, &o);
            desk_c.insts.iter_mut().for_each(|i| i.opacity *= 1.0 - gone);
            s.dress(&desk, &mut office_ui.fonts, &desk_c);
            std::mem::swap(&mut fonts, &mut office_ui.fonts);
        }

        let mut f = facts(t);
        f.away = stage.glider.is_out();
        std::mem::swap(&mut fonts, &mut bar.ui.fonts);
        bar_c.clear(K);
        bar_c.translate(left, 0.0);
        bar.frame_on_screen(&f, &mut bar_c, 1.0 / FPS);
        std::mem::swap(&mut fonts, &mut bar.ui.fonts);
        let nest = bar.at();
        stage.orb_at((nest.0 + left, nest.1), &[Rect::new(uw * 0.5 - 250.0, 0.0, 500.0, 70.0)]);

        std::mem::swap(&mut fonts, &mut stage.ui.fonts);
        stage_c.clear(K);
        stage.frame(&mut stage_c, 1.0 / FPS);
        std::mem::swap(&mut fonts, &mut stage.ui.fonts);

        std::mem::swap(&mut fonts, &mut sub_ui.fonts);
        sub_c.clear(K);
        sub_ui.begin(K, 1.0 / FPS);
        subtitle(&mut sub_ui, &mut sub_c, t, uw, uh);
        sub_ui.end(&mut sub_c);
        std::mem::swap(&mut fonts, &mut sub_ui.fonts);

        s.gpu.upload_glyphs(&mut fonts);
        stage.upload(&mut s.gpu).unwrap();
        s.over_ready(&desk, &[&bar_c, &stage_c, &sub_c], t);
        pipe.write_all(&s.pixels()).unwrap();
        before = t;
    }
    drop(pipe);
    ff.wait().unwrap();
}
