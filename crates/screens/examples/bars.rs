//! Looks at the bar in every state, in its six styles, and half-way between them.
//! `bars <wallpapers> <output folder> [states|styles|ways]`

#[path = "studio/mod.rs"]
mod studio;

use glider_core::face::*;
use glider_screens::bar::*;
use glider_screens::mark::{Pose, REST};
use glider_screens::seat::{Desk as Around, Room};
use glider_screens::stage::Stage;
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
fn working(labels: &[&str]) -> Facts {
    let mut f = base();
    f.away = true;
    for l in labels {
        f.tell(Status::Working { label: (*l).into() });
    }
    f
}
fn approval(title: &str, detail: &str, risk: Risk) -> Facts {
    with(|f| f.approval = Some(Approval { title: title.into(), detail: detail.into(), yes: "Yes".into(), risk, area: None }))
}

const LONG: &str = "You spent 412.00 on food this week, 4% more than last week. Fruit went up the most, from 75.60 to 100.45. Vegetables, bakery and rice were a little cheaper. Oil and dairy went up by a few percent, which is normal for December. If fruit stays this dear, the week after New Year will cost about 420.00. You could buy apples and oranges at the market on Saturday: there they were about a fifth cheaper last month. I can put that on your list, write to Maya, or make a small chart of the last ten weeks for the kitchen wall.";

fn states() -> Vec<(&'static str, Facts, f32)> {
    vec![
        ("asleep", with(|f| { f.awake = false; f.mic = false }), 1.5),
        ("listening", base(), 2.0),
        ("hears", with(|f| { f.level = 0.85; f.heard = "tell Maya it went up".into() }), 3.0),
        ("hears-long", with(|f| { f.level = 0.5; f.heard = "please write to Maya that the price of the fruit went up a third since last week and ask her for another shop".into() }), 3.0),
        ("thinking", with(|f| f.status = Status::Thinking), 3.0),
        ("working", working(&["Writing back to Maya"]), 3.0),
        ("steps", working(&["Read Maya's email", "Found week 51", "Writing the answer"]), 3.0),
        ("steps-long", { let mut f = working(&["Opening the big folder with all invoices of this year", "Reading invoice 2026-118 from the vegetable shop"]); f.went(false); f.tell(Status::Working { label: "Comparing every price with the one from last month".into() }); f }, 3.0),
        ("sendit", approval("Send it?", "To maya@example.com: Fruit went up a third", Risk::Send), 3.0),
        ("command", approval("Run this?", "winget upgrade --all --accept-package-agreements", Risk::Command), 3.0),
        ("question", with(|f| f.question = Some(Question { text: "What should the email say?".into(), choices: vec![] })), 3.0),
        ("choices", with(|f| f.question = Some(Question { text: "Which Maya do you mean?".into(), choices: vec!["Maya Chen".into(), "Maya Patel".into(), "Both".into()] })), 3.0),
        ("done", with(|f| f.status = Status::Done { text: "Sent".into(), seconds: 6.4, cost: 0.0 }), 3.0),
        ("muted", with(|f| f.mic = false), 3.0),
        ("yours", with(|f| f.status = Status::YourTurn), 3.0),
        ("caption", with(|f| { f.say = "Yes, I can hear you".into(); f.voice = 0.6 }), 4.0),
        ("trouble", with(|f| { f.status = Status::Trouble { what: "No internet".into(), fix: "I'll carry on when it is back.".into() }; f.fix = "Try now".into() }), 3.0),
        ("typing", with(|f| { f.typing = true; f.mic = false }), 3.0),
        ("suggestions", with(|f| { f.typing = true; f.suggestions = vec![Suggestion { pic: Pic::Mail, title: "Answer Maya's email".into(), note: "new".into() }, Suggestion { pic: Pic::Calendar, title: "Plan next week".into(), note: String::new() }] }), 3.0),
        ("answer", with(|f| f.answer = "Rice is down 33%, fruit is up a third. You spent 412.00 on food this week, 4% more than last week. Shall I tell Maya?".into()), 4.0),
        ("answer-long", with(|f| f.answer = LONG.into()), 4.0),
        ("answer-scroll", with(|f| f.answer = [LONG; 6].join("\n\n")), 4.0),
        ("reach", base(), 2.0),
        ("x-arabic", with(|f| f.heard = "\u{627}\u{643}\u{62A}\u{628} \u{625}\u{644}\u{649} \u{645}\u{627}\u{64A}\u{627} \u{623}\u{646} \u{633}\u{639}\u{631} \u{627}\u{644}\u{641}\u{627}\u{643}\u{647}\u{629} \u{627}\u{631}\u{62A}\u{641}\u{639} \u{647}\u{630}\u{627} \u{627}\u{644}\u{623}\u{633}\u{628}\u{648}\u{639} \u{643}\u{62B}\u{64A}\u{631}\u{627} \u{648}\u{627}\u{633}\u{623}\u{644}\u{647}\u{627} \u{639}\u{646} \u{645}\u{62A}\u{62C}\u{631}".into()), 3.0),
        ("x-hebrew", with(|f| f.say = "\u{5D4}\u{5D0}\u{5D5}\u{5E8}\u{5D6} \u{5D9}\u{5E8}\u{5D3} \u{5D1}\u{5E9}\u{5DC}\u{5D9}\u{5E9}. \u{5D4}\u{5D5}\u{5E6}\u{5D0}\u{5EA} 412.00 \u{5E2}\u{5DC} \u{5D0}\u{5D5}\u{5DB}\u{5DC} \u{5D4}\u{5E9}\u{5D1}\u{5D5}\u{5E2}, 4% \u{5D9}\u{5D5}\u{5EA}\u{5E8} \u{5DE}\u{5D4}\u{5E9}\u{5D1}\u{5D5}\u{5E2} \u{5E9}\u{5E2}\u{5D1}\u{5E8}. \u{5DC}\u{5E1}\u{5E4}\u{5E8} \u{5DC}\u{5DE}\u{5D0}\u{5D9}\u{5D4}?".into()), 3.0),
        ("x-faces", with(|f| f.heard = "tell the family \u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467} we land at nine \u{1F44D}\u{1F3FD} \u{2764}\u{FE0F} \u{1F1EE}\u{1F1F3}".into()), 3.0),
        ("x-hindi", with(|f| f.heard = "\u{92E}\u{93E}\u{92F}\u{93E} \u{915}\u{94B} \u{932}\u{93F}\u{916}\u{94B} \u{915}\u{93F} \u{92B}\u{932} \u{92E}\u{939}\u{902}\u{917}\u{947} \u{939}\u{94B} \u{917}\u{90F}".into()), 3.0),
        ("x-chinese", with(|f| f.status = Status::Done { text: "\u{6C34}\u{679C}\u{8FD9}\u{5468}\u{6DA8}\u{4EF7}\u{4E86}\u{4E09}\u{5206}\u{4E4B}\u{4E00}\u{3002}".repeat(3), seconds: 1.0, cost: 0.0 }), 3.0),
        ("x-word", with(|f| f.say = "Rindfleischetikettierungs\u{FC}berwachungsaufgaben\u{FC}bertragungsgesetz is the longest word. It is Rindfleischetikettierungs\u{FC}berwachungsaufgaben\u{FC}bertragungsgesetz".into()), 3.0),
        ("x-tiny", working(&["Go"]), 3.0),
        ("x-typing-busy", { let mut f = working(&["Writing back to Maya"]); f.typing = true; f }, 3.0),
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

fn all_states(a: &[String], out: &std::path::Path) {
    let (w, h) = (875u32, 560u32);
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
        for (state, mut facts, seconds) in states() {
            facts.desk.size = (uw, uh);
            let mut bar = Bar::new();
            let mut c = Canvas::new(K);
            for n in 0..(seconds * 60.0) as usize {
                c.clear(K);
                bar.frame_on_screen(&facts, &mut c, 1.0 / 60.0);
                if state == "reach" && n == 40 {
                    let (x, y) = bar.areas()[1].center();
                    bar.event(Event::Move { x, y: y + 1.0 });
                }
            }
            s.over(&desk, &mut [(&mut bar.ui.fonts, &c)], seconds);
            let tall = if state.starts_with("answer-") { uh } else { 190.0 };
            s.save(&out.join(format!("bar-{state}-{name}.png")), Rect::new(0.0, 0.0, uw, tall));
        }
    }
}

/// The desktop of the six styles.
const WIN: Rect = Rect::new(100.0, 112.0, 640.0, 330.0);
const MOUSE: (f32, f32) = (598.0, 402.0);
/// The cell that is explained: Fruit in week 51.
const CELL: Rect = Rect::new(530.0, 377.0, 62.0, 22.0);

fn six(size: (f32, f32)) -> Vec<(&'static str, &'static str, Facts)> {
    let around = |f: &mut Facts| f.desk = Around { size, ..Around::default() };
    let mut all = vec![
        ("rest", "lake", with(|f| { f.awake = false; f.mic = false })),
        ("talk", "lake", with(|f| { f.level = 0.6; f.heard = "tell Maya it went up".into() })),
        ("steps", "sand", working(&["Read Maya's email", "Found week 51", "Writing the answer"])),
        ("answer", "grey", with(|f| f.say = "Rice is down 33%, fruit is up a third. You spent 412.00 on food this week, 4% more than last week. Shall I tell Maya?".into())),
        ("mouse", "lake", with(|f| f.saying = "This one went up a third".into())),
        ("window", "sand", working(&["Checking week 51"])),
    ];
    all.iter_mut().for_each(|a| around(&mut a.2));
    (all[4].2.desk.mouse, all[4].2.desk.pointing, all[4].2.desk.marks) = (Some(MOUSE), true, vec![CELL]);
    all[5].2.desk.window = Some(Room { area: WIN, ..Room::default() });
    all
}

/// Everything on one screen: the bar, the line round the window, the pointer, the mouse.
struct Scene {
    bar: Bar,
    stage: Stage,
    c: Canvas,
    ink: Canvas,
}

impl Scene {
    fn new((w, h): (f32, f32)) -> Scene {
        Scene { bar: Bar::new(), stage: Stage::new(w, h), c: Canvas::new(K), ink: Canvas::new(K) }
    }
    fn play(&mut self, name: &str, f: &Facts, frames: usize) {
        for _ in 0..frames {
            self.c.clear(K);
            self.bar.frame_on_screen(f, &mut self.c, 1.0 / 60.0);
            self.stage.rim(f.desk.window.filter(|_| name == "window").map(|r| r.area));
            self.ink.clear(K);
            self.stage.frame(&mut self.ink, 1.0 / 60.0);
        }
        if f.away {
            Pose { nose: (470.0, 300.0), size: 18.0, heading: REST }.draw_pointer(&mut self.ink, 0.0);
        }
        if name == "mouse" {
            self.ink.ring(CELL.grow(3.0), 11.0, 1.8, theme::OWN);
            let (x, y) = MOUSE;
            self.ink.poly(&[[x, y], [x, y + 17.0], [x + 4.2, y + 13.2], [x + 12.0, y + 12.4]], 1.4, Color::WHITE, None, Some((3.0, 0.4)));
        }
    }
    fn save(&mut self, s: &mut Studio, desk: &Desk, path: &std::path::Path, crop: Rect) {
        s.over(desk, &mut [(&mut self.stage.ui.fonts, &self.ink), (&mut self.bar.ui.fonts, &self.c)], 1.0);
        s.save(path, crop);
    }
}

fn styles(a: &[String], out: &std::path::Path) {
    let (w, h) = (1200u32, 760u32);
    let mut s = Studio::new(&a[1], w, h);
    let size = (w as f32 / K, h as f32 / K);
    for (n, (name, wall, f)) in six(size).into_iter().enumerate() {
        let desk = dressed(&mut s, wall, vec![(WIN, sheet_window())]);
        let mut scene = Scene::new(size);
        scene.play(name, &f, 220);
        scene.save(&mut s, &desk, &out.join(format!("real-{}-{name}.png", n + 1)), Rect::new(0.0, 0.0, size.0, size.1));
    }
}

/// Three moments of the way from each style to another.
fn ways(a: &[String], out: &std::path::Path) {
    let (w, h) = (1200u32, 760u32);
    let mut s = Studio::new(&a[1], w, h);
    let size = (w as f32 / K, h as f32 / K);
    let all = six(size);
    let desk = dressed(&mut s, "lake", vec![(WIN, sheet_window())]);
    for (from, to) in [(0, 1), (1, 2), (2, 3), (1, 5), (5, 2), (3, 4), (4, 1), (3, 0)] {
        let mut scene = Scene::new(size);
        scene.play(all[from].0, &all[from].2, 200);
        for (n, frames) in [5, 6, 9].into_iter().enumerate() {
            scene.play(all[to].0, &all[to].2, frames);
            scene.save(&mut s, &desk, &out.join(format!("way-{}-{}-{}.png", all[from].0, all[to].0, n + 1)), Rect::new(200.0, 0.0, 640.0, 400.0));
        }
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let out = std::path::PathBuf::from(&a[2]);
    std::fs::create_dir_all(&out).unwrap();
    let what = a.get(3).map_or("all", String::as_str);
    for (name, draw) in [("states", all_states as fn(&[String], &std::path::Path)), ("styles", styles), ("ways", ways)] {
        if what == "all" || what == name {
            draw(&a, &out);
        }
    }
}
