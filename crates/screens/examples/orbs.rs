//! Looks at the orb alone: every mood, at its real size and enlarged, on four
//! kinds of desktop. `orbs <wallpapers> <output folder>`

#[path = "studio/mod.rs"]
mod studio;

use glider_screens::orb::*;
use glider_ui::theme::*;
use glider_ui::view::line;
use glider_ui::*;
use studio::*;

fn moods() -> Vec<(&'static str, Feel, f32)> {
    let calm = Feel { mic: true, radius: 29.0, ..Feel::default() };
    vec![
        ("asleep", Feel { mic: false, ..calm }, 1.5),
        ("waking", calm, 0.23),
        ("listening", calm, 1.6),
        ("hears you", Feel { voice: 0.85, ..calm }, 1.2),
        ("thinking", Feel { mood: Mood::Thinking, ..calm }, 1.7),
        ("working", Feel { mood: Mood::Working, away: true, ..calm }, 1.5),
        ("speaking", Feel { speaking: 0.8, ..calm }, 1.3),
        ("done", Feel { mood: Mood::Done, ..calm }, 1.1),
        ("trouble", Feel { mood: Mood::Trouble, ..calm }, 1.1),
        ("your turn", Feel { mood: Mood::Yours, ..calm }, 1.1),
    ]
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let out = std::path::PathBuf::from(&a[2]);
    std::fs::create_dir_all(&out).unwrap();
    let (w, h) = (1500u32, 500u32);
    let mut s = Studio::new(&a[1], w, h);
    let (uw, uh) = (w as f32 / K, h as f32 / K);
    for (name, wall) in [("lake", "lake"), ("light", "grey"), ("dark", "night"), ("busy", "sand")] {
        let desk = s.desk(wall);
        let mut ui: Ui<()> = Ui::new();
        ui.still = true;
        let mut c = Canvas::new(K);
        ui.begin(K, 0.0);
        let full = Rect::new(30.0, 20.0, uw - 60.0, uh - 40.0);
        match name {
            "light" => windows(&mut ui, &mut c, vec![(full, sheet_window())]),
            "dark" => windows(&mut ui, &mut c, vec![(full, code_window())]),
            _ => {}
        }
        ui.end(&mut c);
        s.dress(&desk, &mut ui.fonts, &c);

        c.clear(K);
        ui.begin(K, 0.0);
        let list = moods();
        let step = uw / list.len() as f32;
        for (n, (label, feel, seconds)) in list.iter().enumerate() {
            let x = step * (n as f32 + 0.5);
            for (y, zoom) in [(66.0, 1.0f32), (238.0, 1.9)] {
                let mut life = Life::new(29.0);
                // Everybody but the first two starts awake.
                let calm = Feel { mic: true, radius: 29.0, ..Feel::default() };
                if n > 1 {
                    for _ in 0..90 {
                        life.step(&calm, 1.0 / 60.0, false);
                    }
                }
                for _ in 0..(seconds * 60.0) as usize {
                    life.step(feel, 1.0 / 60.0, false);
                }
                c.save();
                c.zoom(x, y, zoom);
                life.paint(&mut c, x, y);
                c.restore();
            }
            let l = ui.lay(line::<()>(label.to_string(), SMALL).ink(if name == "light" { Color::BLACK } else { INK }), None, None);
            ui.draw(&l, x - l.w * 0.5, 352.0, &mut c);
        }
        ui.end(&mut c);
        s.over(&desk, &mut [(&mut ui.fonts, &c)], 0.0);
        s.save(&out.join(format!("orbs-{name}.png")), Rect::new(0.0, 0.0, uw, uh));
    }
}
