//! The six styles of the floating part: the petals always sit on top of the status. `places <wallpapers> <output folder>`

#[path = "studio/mod.rs"]
mod studio;

use glider_screens::mark::{Pose, REST};
use glider_screens::orb::{Feel, Life, Mood};
use glider_screens::parts::*;
use glider_ui::theme::*;
use glider_ui::view::*;
use glider_ui::*;
use studio::*;

const TAG: Type = Type { size: 11.0, line: 15.0, weight: 570, track: 0.0, mono: false, even: false };
const SOFT: Type = Type { size: 10.5, line: 14.5, weight: 480, track: 0.0, mono: false, even: false };

fn pebble(c: &mut Canvas, at: (f32, f32), r: f32, mood: Mood, voice: f32, away: bool) {
    let feel = Feel { mood, mic: true, voice, away, radius: r, ..Feel::default() };
    let mut life = Life::new(r);
    for _ in 0..230 {
        life.step(&feel, 1.0 / 60.0, false);
    }
    life.paint(c, at.0, at.1);
}

/// Clear light glass; `bead` is a rounder part that melts into it.
fn glass(c: &mut Canvas, bar: Rect, radius: f32, bead: (f32, f32, f32)) {
    c.glass(&Glass {
        bar,
        bar_radius: radius,
        bead,
        melt_bead: 13.0,
        tint: Color::hex(0xFBFAF9),
        smoke: (0.56, 0.80),
        blur: 7.0,
        bend: 11.0,
        edge: 10.0,
        shadow: 0.24,
        seep: [Color::CLEAR, Color::CLEAR],
        frost: Color::WHITE.a(0.45),
        ..Glass::default()
    });
}

fn say(s: &str) -> View<()> {
    line(s.to_owned(), TAG).ink(COAL)
}
fn soft(s: &str) -> View<()> {
    line(s.to_owned(), SOFT).ink(COAL2)
}

fn steps() -> View<()> {
    let one = |p: Pic, s: &str, now: bool| row([icon(p, 9.5).ink(COAL2), if now { say(s) } else { soft(s) }]).center().gap(7.0).h(19.0);
    col([one(Pic::Check, "Read Maya's email", false), one(Pic::Check, "Found week 51", false), one(Pic::Right, "Writing the answer", true)])
}

/// The petals on top of a sheet of glass that holds `v`. Returns the sheet.
fn on_top(ui: &mut Ui<()>, c: &mut Canvas, (x, y): (f32, f32), r: f32, side: f32, v: View<()>, mood: Mood, voice: f32, away: bool) -> Rect {
    let l = ui.lay(v, None, None);
    let top = y + r * 0.86;
    let sheet = Rect::new(x - l.w * side, top, l.w, l.h);
    glass(c, sheet, (l.h * 0.5).min(14.0), (x, y + r * 0.25, r * 0.62));
    pebble(c, (x, y), r, mood, voice, away);
    ui.draw(&l, sheet.x, sheet.y, c);
    sheet
}

fn tag(kids: Vec<View<()>>) -> View<()> {
    row(kids).center().gap(6.0).h(25.0).pad4(0.0, 5.0, 0.0, 12.0)
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let out = std::path::PathBuf::from(&a[2]);
    std::fs::create_dir_all(&out).unwrap();
    let (w, h) = (1200u32, 760u32);
    let mut s = Studio::new(&a[1], w, h);
    let (uw, uh) = (w as f32 / K, h as f32 / K);
    let win = Rect::new(100.0, 112.0, 640.0, 330.0);
    for (k, name) in ["rest", "talk", "steps", "answer", "mouse", "window"].into_iter().enumerate() {
        let desk = s.desk(["lake", "lake", "sand", "grey", "lake", "sand"][k]);
        let mut under: Ui<()> = Ui::new();
        under.still = true;
        let mut c = Canvas::new(K);
        under.begin(K, 0.0);
        windows(&mut under, &mut c, vec![(win, sheet_window())]);
        if name == "window" {
            c.ring(win.grow(1.5), 11.5, 1.6, OWN.a(0.85));
        }
        c.round(Rect::new(0.0, uh - 36.0, uw, 36.0), 0.0, Color::hex(0x1B1D22).a(0.86));
        for n in 0..7 {
            c.round(Rect::new(uw * 0.5 - 122.0 + 36.0 * n as f32, uh - 28.0, 20.0, 20.0), 6.0, Color::WHITE.a(0.20));
        }
        under.end(&mut c);
        s.dress(&desk, &mut under.fonts, &c);

        c.clear(K);
        let mut ui: Ui<()> = Ui::new();
        ui.still = true;
        ui.begin(K, 0.0);
        let mid = (uw * 0.5, 33.0);
        let point = |c: &mut Canvas, x: f32, y: f32| Pose { nose: (x, y), size: 18.0, heading: REST }.draw_pointer(c, 0.0);
        match name {
            // Nobody needs it: a small closed pebble looks in from the edge.
            "rest" => {
                let mut life = Life::new(15.0);
                for _ in 0..200 {
                    life.step(&Feel { mic: false, radius: 15.0, ..Feel::default() }, 1.0 / 60.0, false);
                }
                life.paint(&mut c, mid.0, 1.0);
            }
            // It hears you: what you say, as you say it.
            "talk" => {
                on_top(&mut ui, &mut c, mid, 25.0, 0.5, tag(vec![say("tell Maya it went up"), stop_button(())]), Mood::Calm, 0.6, false);
            }
            // Longer work: the status unfolds into the last steps.
            "steps" => {
                let v = row([steps(), stop_button(())]).top().gap(16.0).pad4(8.0, 8.0, 8.0, 13.0);
                on_top(&mut ui, &mut c, mid, 25.0, 0.5, v, Mood::Working, 0.0, true);
                point(&mut c, 470.0, 300.0);
            }
            // An answer worth reading: a small card, still one piece with the petals.
            "answer" => {
                let v = col([say("Rice is down 33%, fruit is up a third"), words("You spent 412.00 on food this week, 4% more than last week. Shall I tell Maya?".to_owned(), SOFT).ink(COAL2).max_w(236.0)]).gap(3.0).pad4(10.0, 15.0, 11.0, 15.0);
                on_top(&mut ui, &mut c, mid, 25.0, 0.5, v, Mood::Asking, 0.0, false);
            }
            // Teaching or pointing: small, right next to your mouse.
            "mouse" => {
                let (x, y) = (462.0, 292.0);
                c.poly(&[[x, y], [x, y + 17.0], [x + 4.2, y + 13.2], [x + 12.0, y + 12.4]], 1.4, Color::WHITE, None, Some((3.0, 0.4)));
                let v = row([say("This one went up a third")]).center().h(22.0).pad2(0.0, 11.0);
                on_top(&mut ui, &mut c, (x + 42.0, y + 28.0), 15.0, 0.16, v, Mood::Calm, 0.2, false);
            }
            // At work in one window: it sits on that window's edge.
            _ => {
                on_top(&mut ui, &mut c, (win.right() - 92.0, win.y - 27.0), 20.0, 0.5, tag(vec![say("Checking week 51"), stop_button(())]), Mood::Thinking, 0.0, true);
                point(&mut c, 470.0, 300.0);
            }
        }
        ui.end(&mut c);
        s.over(&desk, &mut [(&mut ui.fonts, &c)], 1.0);
        s.save(&out.join(format!("style-{}-{name}.png", k + 1)), Rect::new(0.0, 0.0, uw, uh));
    }
}
