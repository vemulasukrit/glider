//! Looks at the main window on every page. `window <wallpapers> <output folder> [page]`

#[path = "studio/mod.rs"]
mod studio;

use glider_core::face::Status;
use glider_screens::window::*;
use glider_ui::*;
use studio::*;

fn chat(id: u64, title: &str, age: &str, group: &str, light: Light) -> ChatRow {
    ChatRow { id, title: title.into(), age: age.into(), group: group.into(), light, pinned: group == "Pinned" }
}

fn step(pic: Pic, text: &str, how: How, seconds: f32) -> Step {
    Step { pic: Some(pic), text: text.into(), how, seconds, ..Step::default() }
}

fn job(id: u64, name: &str, note: &str, how: How, seconds: f32, tokens: u32) -> Job {
    Job { id, helper: true, name: name.into(), note: note.into(), how, seconds, tokens }
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
}

fn day() -> Facts {
    let long = |text: &str| step(Pic::Eye, text, How::Done, 0.6);
    Facts {
        chats: vec![
            chat(1, "Motor plate for the print", "now", "Pinned", Light::Running),
            chat(2, "Food costs, week 51", "2h", "Today", Light::Ready),
            chat(3, "Move Maya's call to Friday", "3h", "Today", Light::Quiet),
            chat(4, "Clean up the downloads folder", "5h", "Today", Light::NeedsYou),
            chat(5, "Learn to trim clips in Resolve", "1d", "Yesterday", Light::Quiet),
            chat(6, "Flight options to Pune", "1d", "Yesterday", Light::Quiet),
            chat(7, "Koi pond painting", "4d", "Last week", Light::Quiet),
            chat(8, "Explain this circuit", "6d", "Last week", Light::Quiet),
        ],
        now: 1,
        title: "Motor plate for the print".into(),
        items: vec![
            Item::Earlier { turns: 38, text: "Motor choice, bracket, first two prints".into() },
            Item::User { text: "make me a plate for this motor, 6 mm thick, and check the holes really fit".into(), files: vec!["NEMA 17 drawing.pdf".into()], spoken: true },
            Item::Steps { steps: vec![long("Read NEMA 17 drawing.pdf"), long("Built the plate in Blender"), long("Checked the plate against the drawing"), long("Saved motor plate.stl")], seconds: 7.4, tokens: 5200, running: false, open: false },
            Item::Answer {
                text: "The plate is ready, and every size is within **0.01 mm** of the drawing.\n\n| Part | Drawing | Measured |\n|---|---|---|\n| Centre bore | 22.5 mm | 22.498 mm |\n| Screw holes | 3.4 mm | 3.398 mm |\n| Hole spacing | 31 mm | 31.000 mm |\n\nPrinted holes usually come out a little tight. If the screws bite, I can open them to `3.6 mm`.".into(),
                writing: false,
            },
            Item::User { text: "yes do that and round the corners more".into(), files: vec![], spoken: true },
            Item::Steps {
                steps: vec![
                    long("Looked up how you print"),
                    long("Opened the holes to 3.6 mm"),
                    long("Measured the walls"),
                    Step { note: "8 mm keeps 3.9 mm of wall around the screw holes. 12 mm cut into them last time, so that is ruled out.".into(), from: vec!["Memory".into(), "NEMA 17 drawing.pdf".into()], ..step(Pic::Pen, "Rounding the corners to 8 mm\u{2026}", How::Running, 1.8) },
                    step(Pic::Eye, "Measure every hole again", How::Waiting, 0.0),
                    step(Pic::Folder, "Save the new file", How::Waiting, 0.0),
                ],
                seconds: 4.0,
                tokens: 2100,
                running: true,
                open: false,
            },
        ],
        status: Status::Working { label: "Rounding the corners".into() },
        empty: true,
        mic: true,
        models: pairs(&[("Pick for me", "The lightest one that can do it"), ("Claude Haiku 5.5", "Quick. In your Claude plan"), ("Claude Opus 5.6", "For the hardest work. Uses more of your plan"), ("GPT-6 Luna", "Quick. In your ChatGPT plan")]),
        model: 1,
        efforts: ["Low", "Medium", "High", "Extra", "Max"].map(String::from).to_vec(),
        effort: 1,
        extras: vec![("Quick answers".into(), "Faster, uses more of your plan".into(), false)],
        modes: pairs(&[("Ask first", "Asks before it changes anything"), ("Accept edits", "Changes files, asks for the rest"), ("Plan", "Looks and thinks, changes nothing"), ("Auto", "Works alone, asks only for risky things"), ("Everything", "Never asks. Only for a PC you can lose")]),
        mode: 3,
        commands: pairs(&[("/goal", "Keep going until something is true"), ("/helpers", "Split the work between several helpers"), ("/compact", "Shorten this chat, keep what matters"), ("/memory", "See and change what it remembers"), ("/undo", "Take back the last change"), ("/usage", "What this chat used"), ("/export", "Save this chat as a file")]),
        folder: "glider".into(),
        branch: "main".into(),
        fill: Fill { open: false, full: 0.19, most: 80_000, parts: vec![("Instructions".into(), 1100), ("Tools".into(), 1900), ("Memory".into(), 300), ("Pictures".into(), 4200), ("Results".into(), 5100), ("Chat".into(), 2700)] },
        spend: "Included in your plan".into(),
        limits: vec![Limit { name: "5 hours".into(), used: 0.22, note: "resets at 14:00".into() }, Limit { name: "This week".into(), used: 0.07, note: "resets Monday".into() }],
        who: ("Sam".into(), "Claude Max".into()),
        goal: Some(Goal { text: "Every hole within 0.02 mm, and the plate prints without supports".into(), done: 5, of: 8, since: "2 h 14 min".into(), ruled_out: pairs(&[("Round the corners to 12 mm", "Cuts into the screw holes"), ("Bevel tool on all edges", "Moves the bore by 0.3 mm")]) }),
        plan: vec![("Read the drawing".into(), How::Done), ("Build the plate".into(), How::Done), ("Open the holes to 3.6 mm".into(), How::Done), ("Round the corners".into(), How::Running), ("Measure every hole again".into(), How::Waiting), ("Save and slice".into(), How::Waiting)],
        jobs: vec![
            job(1, "Slice the plate", "Layer 41 of 60", How::Running, 38.0, 0),
            job(2, "Find M3 screw lengths", "Reading 2 shops", How::Running, 12.0, 3100),
            job(3, "Check the print settings", "0.2 mm layers fit", How::Done, 9.0, 1400),
        ],
        changes: vec![
            Change { file: "plate.py".into(), plus: 12, minus: 3, open: true, lines: vec![(41, ' ', "size = 60.0".into()), (42, '-', "hole = 3.4".into()), (42, '+', "hole = 3.6".into()), (43, '-', "corner = 3.0".into()), (43, '+', "corner = 8.0".into()), (44, ' ', "wall = 3.9".into())] },
            Change { file: "check_holes.py".into(), plus: 34, minus: 0, ..Change::default() },
        ],
        terminal: "PS glider> python plate.py\nplate  60.000 x 60.000 x 6.000\nholes  4 x 3.598\nok".into(),
        ideas: vec![(Pic::Mail, "Answer my mail".into()), (Pic::Eye, "Explain this screen".into()), (Pic::Pen, "Draw something".into()), (Pic::Hand, "Teach me this app".into())],
        projects: vec![(1, "Printer upgrades".into(), "6 chats, 11 files".into()), (2, "Cafe".into(), "14 chats, 3 files".into())],
        memory: vec![
            Note { id: 1, text: "Prints in PLA on a 0.4 mm nozzle".into(), from: "You said it on 12 December".into(), kind: "Your work".into() },
            Note { id: 2, text: "Food costs are kept in Food costs.xlsx, one row per week".into(), from: "You said it on 9 December".into(), kind: "Your work".into() },
            Note { id: 3, text: "Wants short answers with the number first".into(), from: "You said it on 3 December".into(), kind: "How you like things".into() },
        ],
        memory_on: true,
        tools: vec![
            ToolRow { pic: Pic::Eye, name: "See the screen".into(), note: "Only while you ask for something. Password boxes are always blacked out.".into(), on: true, group: "On this PC".into() },
            ToolRow { pic: Pic::Pointer, name: "Press and type".into(), note: "In the background, without taking your mouse".into(), on: true, group: "On this PC".into() },
            ToolRow { pic: Pic::Folder, name: "Files".into(), note: "Read, write and tidy, with a way back".into(), on: true, group: "On this PC".into() },
            ToolRow { pic: Pic::Terminal, name: "Commands".into(), note: "Anything that changes the PC is read back to you first".into(), on: true, group: "On this PC".into() },
            ToolRow { pic: Pic::Pen, name: "Draw and paint".into(), note: "On top of any window".into(), on: true, group: "On this PC".into() },
            ToolRow { pic: Pic::Window, name: "Blender".into(), note: "Exact parts, measured afterwards".into(), on: true, group: "Expert apps found here".into() },
            ToolRow { pic: Pic::Window, name: "KiCad".into(), note: "Boards that pass their own rule check".into(), on: true, group: "Expert apps found here".into() },
            ToolRow { pic: Pic::Globe, name: "Web pages".into(), note: "Search and read".into(), on: false, group: "Online".into() },
        ],
        recipes: vec![
            Recipe { name: "Weekly food costs".into(), say: "do the food costs".into(), steps: 9, seconds: 4.1 },
            Recipe { name: "Quiet the PC for a call".into(), say: "I have a call".into(), steps: 3, seconds: 0.8 },
        ],
        timers: vec![Timer { name: "Weekly food costs".into(), when: "Every Monday at 9:00".into(), on: true }, Timer { name: "Tell me when the print ends".into(), when: "When the printer says done".into(), on: true }],
        settings: settings(),
        ..Facts::default()
    }
}

fn settings() -> Vec<Setting> {
    let mut all = Vec::new();
    let mut add = |section: &str, group: &str, name: &str, note: &str, knob: Knob| all.push(Setting { section: section.into(), group: group.into(), name: name.into(), note: note.into(), knob });
    let pick = |names: &[&str], now| Knob::Choice(names.iter().map(|n| n.to_string()).collect(), now);
    let (on, off) = (Knob::Switch(true), Knob::Switch(false));
    add("General", "Window", "Start with the PC", "", on.clone());
    add("General", "Window", "Less motion", "", off.clone());
    add("General", "Window", "Text size", "", pick(&["Small", "Normal", "Large"], 1));
    add("General", "Answers", "Style", "How much it explains", pick(&["Normal", "Short", "Explains", "Teaches"], 1));
    add("General", "Answers", "Suggest what to say next", "", on.clone());
    add("General", "Keys", "Call Glider", "", Knob::Keys("Ctrl+Shift+Space".into()));
    add("Accounts", "", "ChatGPT", "Voice and thinking from your own plan", Knob::Account(None));
    add("Accounts", "", "Claude", "Thinking from your own plan, through Claude Code", Knob::Account(Some("Signed in".into())));
    add("Voice", "", "Listen", "", pick(&["Always", "On shortcut", "Never"], 0));
    add("Voice", "", "Speak answers", "", on.clone());
    add("Screen", "", "Show Glider in recordings", "Off: screen shares never see it", off.clone());
    add("Screen", "", "Show its own pointer", "", on.clone());
    add("Models", "", "Model for new chats", "", Knob::Fact("Claude Haiku 5.5".into()));
    add("Models", "", "Effort for new chats", "", pick(&["Low", "Medium", "High", "Extra", "Max"], 1));
    add("Permissions", "", "New chats start with", "", pick(&["Ask first", "Edits", "Plan", "Auto"], 3));
    add("Permissions", "", "Allow \"Everything\"", "Never asks. Only for a PC you can lose", off.clone());
    add("Notifications", "Tell me when", "It needs a decision", "", pick(&["Off", "Dot", "Banner"], 2));
    add("Notifications", "Tell me when", "A task is done", "", pick(&["Off", "Dot", "Banner"], 1));
    add("Notifications", "", "Sound", "", on.clone());
    add("Work", "While it works", "Keep the PC awake", "", on.clone());
    add("Work", "While it works", "Also on battery", "", off.clone());
    add("Work", "Chats", "Put away old chats", "After 14 quiet days", on.clone());
    add("Work", "Chats", "Put away merged work", "", on);
    add("Work", "Code", "Name of new branches", "", Knob::Fact("glider/".into()));
    add("Memory", "", "Remember things about me", "", Knob::Switch(true));
    add("Memory", "", "Remember what failed", "So it never tries the same dead end twice", Knob::Switch(true));
    add("Usage", "", "Stop before my plan runs out", "", pick(&["Never", "At 80%", "At 95%"], 2));
    all
}

/// The thinking sign, large, at eight moments of its turn.
fn bubbles(s: &mut Studio, out: &std::path::Path) {
    use glider_screens::parts::*;
    use glider_ui::{Pic, theme::*, view::*};
    let desk = s.desk("night");
    let mut ui: Ui<()> = Ui::new();
    let mut c = Canvas::new(K);
    ui.begin(K, 0.0);
    c.round(Rect::new(0.0, 0.0, 420.0, 250.0), 0.0, NIGHT);
    // Every sign at its own size, and six times larger below, with the circle they fill.
    let signs: Vec<fn() -> View<()>> = vec![
        || thinking(), || waiting(), || ring_meter(0.62, ACCENT), || spot(AMBER), || spot(ACCENT), || icon(Pic::Check, SIGN).ink(INK3), || icon(Pic::Warn, SIGN + 1.0).ink(CORAL), || icon(Pic::Minus, SIGN).ink(INK3),
    ];
    for (n, v) in signs.iter().enumerate() {
        let l = ui.lay(v(), None, None);
        ui.draw(&l, 24.0 + 24.0 * n as f32, 22.0, &mut c);
        let (x, y) = (56.0 + 100.0 * (n % 4) as f32, 100.0 + 90.0 * (n / 4) as f32);
        c.save();
        c.zoom(x, y, 6.0);
        c.ring(Rect::new(x - SIGN * 0.5, y - SIGN * 0.5, SIGN, SIGN), SIGN * 0.5, 0.12, OWN.a(0.7));
        ui.draw(&l, x - l.w * 0.5, y - l.h * 0.5, &mut c);
        c.restore();
    }
    ui.end(&mut c);
    s.over(&desk, &mut [(&mut ui.fonts, &c)], 0.8);
    s.save(&out.join("signs.png"), Rect::new(0.0, 0.0, 420.0, 250.0));
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let out = std::path::PathBuf::from(&a[2]);
    let only = a.get(3).map(String::as_str);
    let (w, h) = (1480u32, 1000u32);
    let mut s = Studio::new(&a[1], w, h);
    if only == Some("bubbles") {
        return bubbles(&mut s, &out);
    }
    let area = Rect::new((w as f32 / K - SIZE.0) * 0.5, (h as f32 / K - SIZE.1) * 0.5, SIZE.0, SIZE.1);
    let f = |change: &dyn Fn(&mut Facts)| {
        let mut d = day();
        change(&mut d);
        d
    };
    let pages = [
        ("chat", "lake", f(&|_| {})),
        ("glass", "lake", f(&|d| d.items.iter_mut().for_each(|i| if let Item::Steps { open, running: true, .. } = i { *open = true }))),
        ("overview", "grey", f(&|d| { d.tab = Tab::Code; d.pane = Pane::Overview; d.chats.iter_mut().for_each(|c| if c.group != "Pinned" { c.group = if c.id < 5 { "glider" } else { "studio" }.into() }) })),
        ("changes", "grey", f(&|d| { d.tab = Tab::Code; d.pane = Pane::Changes })),
        ("jobs", "grey", f(&|d| d.pane = Pane::Jobs)),
        ("menu", "lake", f(&|d| d.menu = Menu::Models)),
        ("modes", "lake", f(&|d| d.menu = Menu::Modes)),
        ("commands", "lake", f(&|d| d.menu = Menu::Commands)),
        ("files", "lake", f(&|d| {
            d.menu = Menu::Files;
            let row = |pic, name: &str, folder| ShelfRow { pic, name: name.into(), folder };
            d.shelf = Shelf { title: r"C:\Users\sam\Documents".into(), inside: true, choose: false, rows: vec![row(Pic::Folder, "Invoices", true), row(Pic::Folder, "Motor", true), row(Pic::File, "Food costs.xlsx", false), row(Pic::File, "Rent December.pdf", false), row(Pic::File, "Holiday plan.docx", false)] };
        })),
        ("ask", "lake", f(&|d| { d.ask = Some(Ask { what: "Send this to Maya?".into(), detail: "Friday at 4 works. Same link?".into(), options: vec![] }); d.waiting = vec!["and make one for the other motor too".into()] })),
        ("new", "lake", f(&|d| { d.items.clear(); d.title.clear(); d.now = 0; d.status = Status::Idle })),
        ("first", "lake", f(&|d| { d.items.clear(); d.title.clear(); d.chats.clear(); d.now = 0; d.status = Status::Idle; d.settings.iter_mut().for_each(|s| if let Knob::Account(who) = &mut s.knob { *who = None }); d.settings.retain(|s| s.name != "ChatGPT") })),
        ("memory", "night", f(&|d| d.place = Place::Memory)),
        ("tools", "lake", f(&|d| d.place = Place::Tools)),
        ("settings", "sand", f(&|d| { d.place = Place::Settings; d.section = 6 })),
    ];
    for (name, wall, facts) in pages.into_iter().filter(|p| only.is_none_or(|o| o == p.0)) {
        let desk = s.desk(wall);
        let empty = Canvas::new(K);
        let mut win = Window::new();
        s.dress(&desk, &mut win.ui.fonts, &empty);
        let mut c = Canvas::new(K);
        let mut took = Vec::new();
        for n in 0..90 {
            c.clear(K);
            if name == "glass" && n == 5 {
                win.event(Event::Wheel { x: area.x + 600.0, y: area.y + 300.0, dy: 1.0 });
            }
            let t = std::time::Instant::now();
            win.frame(&facts, area, &mut c, 1.0 / 60.0);
            if n > 2 {
                took.push(t.elapsed().as_secs_f32() * 1000.0);
            }
        }
        s.over(&desk, &mut [(&mut win.ui.fonts, &c)], 1.5);
        s.save(&out.join(format!("window-{name}.png")), Rect::new(0.0, 0.0, w as f32 / K, h as f32 / K));
        took.sort_by(f32::total_cmp);
        println!("{name}: {:.1} ms to lay out and record, slowest {:.1}", took[took.len() / 2], took[took.len() - 1]);
    }
}
