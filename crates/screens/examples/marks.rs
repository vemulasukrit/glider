//! Looks at the pointer and everything Glider draws on the screen.
//! `marks <wallpapers> <output folder>`

#[path = "studio/mod.rs"]
mod studio;

use glider_core::act::Target;
use glider_core::face::Show;
use glider_core::scene::Point;
use glider_screens::mark::{Pose, REST};
use glider_screens::stage::Stage;
use glider_ui::*;
use studio::*;

const W: u32 = 1600;
const H: u32 = 1000;

fn t() -> Target {
    Target::At(Point { x: 0, y: 0 })
}

fn play(s: &mut Stage, c: &mut Canvas, seconds: f32) {
    for _ in 0..(seconds * 120.0) as usize {
        c.clear(K);
        s.frame(c, 1.0 / 120.0);
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let out = std::path::PathBuf::from(&a[2]);
    std::fs::create_dir_all(&out).unwrap();
    let mut s = Studio::new(&a[1], W, H);
    let (uw, uh) = (W as f32 / K, H as f32 / K);
    let desk = s.desk("lake");
    let (places, mut ui, mut c) = office(&Office::default());
    s.dress(&desk, &mut ui.fonts, &c);

    type Scene = (&'static str, Rect, Box<dyn Fn(&mut Stage, &Places)>, f32);
    let near = |r: Rect, l: f32, t: f32, w: f32, h: f32| Rect::new(r.x - l, r.y - t, w, h);
    let scenes: Vec<Scene> = vec![
        ("fly", Rect::new(560.0, 200.0, 420.0, 300.0), Box::new(|s, _| { s.orb_at((640.0, 120.0), &[]); s.fly((930.0, 470.0), false); }), 0.36),
        ("press", near(places.send, 150.0, 200.0, 420.0, 300.0), Box::new(|s, p| { s.fly(p.send.center(), true); }), 0.69),
        ("circle", near(places.free, 300.0, 110.0, 420.0, 300.0), Box::new(|s, p| { s.show(&Show::Circle { on: t(), label: None }, Some(p.free)); }), 2.6),
        ("arrow", near(places.send, 90.0, 190.0, 420.0, 300.0), Box::new(|s, p| { s.show(&Show::Arrow { to: t(), label: None }, Some(p.send)); }), 2.6),
        ("label", near(places.free, 300.0, 110.0, 420.0, 300.0), Box::new(|s, p| { s.show(&Show::Circle { on: t(), label: Some("Maya is free here".into()) }, Some(p.free)); }), 2.6),
        ("read", near(places.line, 60.0, 90.0, 420.0, 300.0), Box::new(|s, p| { s.highlight(p.line); s.show(&Show::Say { text: "Any time after 3 works for Maya".into(), near: Some(t()) }, Some(p.line)); }), 2.8),
        ("ask", near(places.send, 190.0, 200.0, 420.0, 300.0), Box::new(|s, p| { s.ask("Send this to maya@kite.in?\nFriday plans\nSay yes or no.", Some(p.send)); }), 2.6),
        ("light", near(places.free, 300.0, 140.0, 420.0, 300.0), Box::new(|s, p| { s.show(&Show::Spotlight { on: t() }, Some(p.free)); s.show(&Show::Say { text: "This hour is empty".into(), near: Some(t()) }, Some(p.free)); }), 2.6),
    ];
    let px = s.gpu.read_back(&desk.now.tex, 0, 0, W, H).unwrap();
    let gray: Vec<u8> = px.chunks_exact(4).map(|p| ((p[0] as u32 + p[1] as u32 * 2 + p[2] as u32) / 4) as u8).collect();
    let ground = glider_screens::room::Ground::of(&gray, (W as usize, H as usize), 8.0 * K);
    for (name, crop, run, seconds) in &scenes {
        let mut st = Stage::new(uw, uh);
        st.ground(ground.clone());
        run(&mut st, &places);
        play(&mut st, &mut c, *seconds);
        s.over(&desk, &mut [(&mut st.ui.fonts, &c)], 0.0);
        s.save(&out.join(format!("mark-{name}.png")), *crop);
    }
    // One note while it writes itself.
    for (n, seconds) in [0.35f32, 0.6, 0.85, 1.1, 1.5, 2.6].into_iter().enumerate() {
        let mut st = Stage::new(uw, uh);
        st.show(&Show::Say { text: "This hour is empty, and Maya is free then".into(), near: Some(t()) }, Some(places.free));
        play(&mut st, &mut c, seconds);
        s.over(&desk, &mut [(&mut st.ui.fonts, &c)], 0.0);
        s.save(&out.join(format!("mark-pen{n}.png")), near(places.free, 300.0, 140.0, 420.0, 300.0));
    }
    // Answers, short and long, on light and on dark pages.
    let long = "## Your week\nYou have **6 meetings**, two more than last week. Most of them are on Tuesday, and Friday is free after lunch.\n\n- Tuesday 10:00: Plan with Maya\n- Tuesday 14:30: Costs of the kitchen, bring the *Food costs* sheet\n- Thursday 9:00: Call with the printer\n\nMaya asked for a time on Friday. **After 3** suits both of you. The room on the second floor is free then, and nobody has booked it yet. If you want to keep the afternoon for yourself, Thursday at 11 works as well.";
    for (name, text) in [("short", "It is 9:40 in Tokyo.".to_owned()), ("mid", "Maya can do any time after 3 on Friday, and you are free then too. The room on the second floor is not booked.".to_owned()), ("long", long.to_owned()), ("huge", [long; 5].join("\n\n"))] {
        let mut st = Stage::new(uw, uh);
        st.orb_at((uw * 0.5, 26.0), &[Rect::new(uw * 0.5 - 70.0, 0.0, 140.0, 78.0)]);
        st.ground(ground.clone());
        // The box for the reply is above its button.
        let send = places.send;
        st.controls(vec![send, Rect::new(send.x, send.y - 138.0 / K, 586.0 / K, 124.0 / K)]);
        st.show(&Show::Say { text, near: None }, None);
        play(&mut st, &mut c, 3.5);
        s.over(&desk, &mut [(&mut st.ui.fonts, &c)], 0.0);
        s.save(&out.join(format!("mark-answer-{name}.png")), Rect::new(0.0, 0.0, uw, uh));
    }
    // Steps, all together.
    let mut st = Stage::new(uw, uh);
    st.ground(ground.clone());
    for (n, r, text) in [(1u8, places.line, "Read when Maya is free"), (2, places.free, "Pick the empty hour"), (3, places.send, "Then send")] {
        st.show(&Show::Step { n, on: t(), text: Some(text.into()) }, Some(r));
    }
    play(&mut st, &mut c, 5.0);
    s.over(&desk, &mut [(&mut st.ui.fonts, &c)], 0.0);
    s.save(&out.join("mark-steps.png"), Rect::new(0.0, 0.0, uw, uh));
    // The pointer alone, large, on light and dark.
    c.clear(K);
    c.round(Rect::new(0.0, 0.0, 420.0, 300.0), 0.0, Color::hex(0x101114));
    c.round(Rect::new(210.0, 0.0, 210.0, 300.0), 0.0, Color::hex(0xF6F7F9));
    for x in [0.0, 210.0] {
        Pose { nose: (x + 52.0, 52.0), size: 130.0, heading: REST }.draw_pointer(&mut c, 0.0);
        for (k, size) in [20.0f32, 34.0].into_iter().enumerate() {
            Pose { nose: (x + 40.0 + 60.0 * k as f32, 228.0), size, heading: REST }.draw_pointer(&mut c, 0.0);
        }
        Pose { nose: (x + 188.0, 236.0), size: 20.0, heading: -1.95 }.draw_pointer(&mut c, 0.6);
    }
    let mut none = Fonts::new();
    s.over(&desk, &mut [(&mut none, &c)], 0.0);
    s.save(&out.join("mark-pointer.png"), Rect::new(0.0, 0.0, 420.0, 300.0));
}
