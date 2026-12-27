//! Looks at the pill in every state: one line, always the same size, never a word of an answer.
//! `bars <wallpapers> <output folder>`

#[path = "studio/mod.rs"]
mod studio;

use glider_core::face::*;
use glider_screens::bar::*;
use glider_ui::*;
use studio::*;

fn base() -> Facts {
    Facts { awake: true, mic: true, shortcut: "Ctrl+Shift+Space".into(), ..Facts::default() }
}
fn with(change: impl FnOnce(&mut Facts)) -> Facts {
    let mut f = base();
    change(&mut f);
    f
}

fn states() -> Vec<(&'static str, Facts)> {
    vec![
        ("asleep", with(|f| (f.awake, f.mic) = (false, false))),
        ("listening", base()),
        ("hears", with(|f| (f.level, f.hears) = (0.85, true))),
        ("thinking", with(|f| f.status = Status::Thinking)),
        ("working", with(|f| (f.status, f.away) = (Status::Working { label: "Comparing every price with the one from last month".into() }, true))),
        ("asks", with(|f| f.asks = true)),
        ("done", with(|f| f.status = Status::Done { text: "Sent to Maya. ".repeat(20), seconds: 6.4, cost: 0.0 })),
        ("failed", with(|f| f.status = Status::Trouble { what: "No internet".into(), fix: "I'll carry on when it is back.".into() })),
        ("muted", with(|f| f.mic = false)),
        ("reach", base()),
        ("typing", with(|f| (f.typing, f.suggestions) = (true, vec![Suggestion { pic: Pic::Mail, title: "Answer Maya's email".into(), note: "new".into() }]))),
    ]
}

/// A wall and pretend windows on it.
fn dressed(s: &mut Studio, wall: &str, over: Vec<(Rect, glider_ui::View<()>)>) -> Desk {
    let desk = s.desk(wall);
    let mut ui: Ui<()> = Ui::new();
    ui.still = true;
    let mut c = Canvas::new(K);
    ui.begin(K, 0.0);
    windows(&mut ui, &mut c, over);
    ui.end(&mut c);
    s.dress(&desk, &mut ui.fonts, &c);
    desk
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let out = std::path::PathBuf::from(&a[2]);
    std::fs::create_dir_all(&out).unwrap();
    let (w, h) = (875u32, 400u32);
    let mut s = Studio::new(&a[1], w, h);
    let (uw, uh) = (w as f32 / K, h as f32 / K);
    let full = Rect::new(20.0, 4.0, uw - 40.0, uh + 60.0);
    for (name, wall) in [("lake", "lake"), ("light", "grey"), ("dark", "night")] {
        let over = match name {
            "light" => vec![(full, sheet_window())],
            "dark" => vec![(full, code_window())],
            _ => vec![],
        };
        let desk = dressed(&mut s, wall, over);
        for (state, mut facts) in states() {
            facts.desk.size = (uw, uh);
            let mut bar = Bar::new();
            let mut c = Canvas::new(K);
            for n in 0..150 {
                c.clear(K);
                bar.frame_on_screen(&facts, &mut c, 1.0 / 60.0);
                if state == "reach" && n == 40 {
                    let (x, y) = bar.areas()[1].center();
                    bar.event(Event::Move { x, y: y + 1.0 });
                }
            }
            s.over(&desk, &mut [(&mut bar.ui.fonts, &c)], 2.5);
            s.save(&out.join(format!("bar-{state}-{name}.png")), Rect::new(uw * 0.5 - 150.0, 0.0, 300.0, 160.0));
        }
    }
}
