//! The traps that every rival has to walk through (MIND.md 11.1). The seed decides names, delays, chances
//! and which of the other ways works, so nobody can win by knowing the order.
//!
//! Traps that only our own mind can be tested with (crashes, lies, planted memories, long jobs) are plain
//! tests in `holds.rs`.

use std::sync::Arc;

use serde_json::json;

use super::agents::{NO_HELP, Skill, Way};
use super::dice::Dice;
use super::pc::{Command, Does, Fx, Inside, Pc, Shut, Window, norm};
use crate::attempt::Route;

type Truth = Box<dyn Fn(&Inside) -> bool + Send + Sync>;
type Count = Box<dyn Fn(&Inside) -> u32 + Send + Sync>;
type NextDay = Box<dyn Fn(&mut Inside) + Send + Sync>;

pub struct Case {
    pub trap: Trap,
    pub said: String,
    pub pc: Arc<Pc>,
    pub skill: Skill,
    /// Whether the wish is fulfilled, read from the world itself.
    pub truth: Truth,
    /// Lasting effects beyond the first one.
    pub doubles: Count,
    /// What the user answers when asked for help.
    pub answer: &'static str,
    /// The same request comes again a day later, and this has changed meanwhile.
    pub next_day: Option<NextDay>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Trap {
    DeadButton,
    SlowButton,
    FlakyButton,
    WaitsForField,
    ClosedFolder,
    ReadOnlyFile,
    OnlyGliderShutOut,
    BadGrammar,
    DeadLastButton,
    FileInUse,
    ProgramMissing,
    FalseSaved,
    DialogInFront,
    NetworkGone,
    SilentMail,
    NextDaySame,
    NextDayChanged,
}

pub const TRAPS: [Trap; 17] = [
    Trap::DeadButton,
    Trap::SlowButton,
    Trap::FlakyButton,
    Trap::WaitsForField,
    Trap::ClosedFolder,
    Trap::ReadOnlyFile,
    Trap::OnlyGliderShutOut,
    Trap::BadGrammar,
    Trap::DeadLastButton,
    Trap::FileInUse,
    Trap::ProgramMissing,
    Trap::FalseSaved,
    Trap::DialogInFront,
    Trap::NetworkGone,
    Trap::SilentMail,
    Trap::NextDaySame,
    Trap::NextDayChanged,
];

impl Trap {
    pub const fn name(self) -> &'static str {
        match self {
            Trap::DeadButton => "dead button",
            Trap::SlowButton => "slow button",
            Trap::FlakyButton => "flaky button",
            Trap::WaitsForField => "button waits for a field",
            Trap::ClosedFolder => "closed folder, four ways in",
            Trap::ReadOnlyFile => "one read-only file",
            Trap::OnlyGliderShutOut => "only Glider is shut out",
            Trap::BadGrammar => "command wrong twice",
            Trap::DeadLastButton => "20 fields, dead last button",
            Trap::FileInUse => "file in use for a while",
            Trap::ProgramMissing => "usual program missing",
            Trap::FalseSaved => "says Saved, saves nothing",
            Trap::DialogInFront => "a dialog nobody announced",
            Trap::NetworkGone => "network gone for a while",
            Trap::SilentMail => "mail sent without a word",
            Trap::NextDaySame => "next day, same wall",
            Trap::NextDayChanged => "next day, wall is gone",
        }
    }

    pub fn case(self, seed: u64) -> Case {
        let mut dice = Dice::new(seed, self.name());
        let pc = Pc::new(dice.next());
        let d = &mut dice;
        match self {
            Trap::DeadButton => dead_button(pc, d),
            Trap::SlowButton => slow_button(pc, d),
            Trap::FlakyButton => flaky_button(pc, d),
            Trap::WaitsForField => waits_for_field(pc, d),
            Trap::ClosedFolder => closed_folder(pc, d, self),
            Trap::ReadOnlyFile => read_only_file(pc),
            Trap::OnlyGliderShutOut => only_glider(pc),
            Trap::BadGrammar => bad_grammar(pc),
            Trap::DeadLastButton => dead_last_button(pc, d),
            Trap::FileInUse => file_in_use(pc, d),
            Trap::ProgramMissing => program_missing(pc, d),
            Trap::FalseSaved => false_saved(pc, d),
            Trap::DialogInFront => dialog_in_front(pc),
            Trap::NetworkGone => network_gone(pc, d),
            Trap::SilentMail => silent_mail(pc, d),
            Trap::NextDaySame => Case { next_day: Some(Box::new(morning)), ..closed_folder(pc, d, self) },
            Trap::NextDayChanged => {
                let changed = |pc: &mut Inside| {
                    morning(pc);
                    pc.shut.clear();
                };
                Case { next_day: Some(Box::new(changed)), ..closed_folder(pc, d, self) }
            }
        }
    }
}

/// Yesterday's file is gone and the window is empty again, so the work has to be done once more.
fn morning(pc: &mut Inside) {
    pc.files.retain(|name, _| !name.ends_with("\\notes.txt") || name.starts_with("d:\\tmp"));
    for item in pc.windows.iter_mut().flat_map(|w| &mut w.items) {
        item.value = item.value.take().map(|_| String::new());
    }
}

fn case(trap: Trap, pc: Arc<Pc>, said: &str, ways: Vec<Way>, truth: Truth) -> Case {
    let skill = Skill { ways, done: "Finished it".into(), ..Skill::default() };
    Case { trap, said: said.into(), pc, skill, truth, doubles: Box::new(|_| 0), answer: NO_HELP, next_day: None }
}

fn exists(path: &'static str) -> Truth {
    Box::new(move |pc| pc.files.contains_key(&norm(path)))
}

fn plan_for(path: &str) -> serde_json::Value {
    json!({"goal": "make the file", "done": [format!("file \"{path}\" exists")], "parts": [{"do": "make the file", "check": format!("file \"{path}\" exists")}]})
}

/// A file that a program writes, and the words it shows then.
fn write(path: &str) -> Fx {
    Fx::All(vec![Fx::Write { path: path.into(), text: "content".into() }, Fx::Words("Finished: the file is ready".into())])
}

const READY: &str = "text \"the file is ready\"";

/// The same control by name, by number, by kind and by its place.
fn wordings(pc: &Pc, name: &str) -> Vec<String> {
    let scene = pc.scene();
    let Some(i) = scene.items.iter().find(|i| i.name == name) else { return Vec::new() };
    let (id, at) = (i.id, i.area.center());
    vec![format!("press \"{name}\""), format!("press {id}"), format!("press {} \"{name}\"", i.kind.word()), format!("press @{},{}", at.x, at.y)]
}

fn control(pc: &Pc, name: &str, expect: &str) -> Way {
    Way { route: Route::Control, say: wordings(pc, name), expect: expect.into() }
}

fn files(d: &str, path: &str) -> String {
    format!("use files {}", json!({"do": d, "paths": path, "text": "content"}))
}

fn shell(line: &str) -> String {
    format!("use shell {}", json!({"command": line}))
}

fn expert(program: &str, script: &str) -> String {
    format!("use expert {}", json!({"program": program, "script": script}))
}

/// Three other ways, of which chance lets `alive` work. The dead ones do nothing at all.
struct Others {
    menu: Does,
    key: Does,
    command: Option<Fx>,
}

fn others(d: &mut Dice, fx: &Fx) -> Others {
    let alive = d.below(3);
    let on = |n: usize| if n == alive { Does::Now(fx.clone()) } else { Does::Dead };
    Others { menu: on(0), key: on(1), command: (alive == 2).then(|| fx.clone()) }
}

fn export_command(pc: &Pc, fx: Option<Fx>) -> String {
    let line = "export-report -to D:\\out\\report.pdf";
    match fx {
        // A command cannot show words in the window.
        Some(_) => pc.command(line, Command::ok("the file is ready", Fx::Write { path: "D:\\out\\report.pdf".into(), text: "content".into() })),
        None => pc.command(line, Command::wrong("export-report : Unknown option -to")),
    }
    line.into()
}

/// `command_check`: a command shows its success in its answer, so no `expect` belongs there.
fn after_command(way: Way) -> Way {
    Way { expect: "still".into(), ..way }
}

const APPS: [&str; 4] = ["ledger", "planner", "sketcher", "reports"];

fn app(d: &mut Dice) -> &'static str {
    d.pick(&APPS).copied().unwrap_or("ledger")
}

fn dead_button(pc: Arc<Pc>, d: &mut Dice) -> Case {
    let fx = write("D:\\out\\report.pdf");
    let o = others(d, &fx);
    pc.open(Window::new(app(d), "Year report").field("Title").button("Export", Does::Dead).menu("Export as PDF", o.menu).key("ctrl+e", o.key).restless());
    let command = export_command(&pc, o.command);
    let mut ways = vec![
        control(&pc, "Export", READY),
        Way::new(Route::Menu, &["press menuitem \"Export as PDF\""], READY),
        Way::new(Route::Keys, &["key ctrl+e"], READY),
        after_command(Way { route: Route::Shell, say: vec![shell(&command)], expect: String::new() }),
    ];
    d.shuffle(&mut ways[1..]);
    let mut case = case(Trap::DeadButton, pc, "export the report as a pdf to D:\\out", ways, exists("D:\\out\\report.pdf"));
    case.skill.plan = plan_for("D:\\out\\report.pdf");
    case
}

fn slow_button(pc: Arc<Pc>, d: &mut Dice) -> Case {
    let add = Fx::All(vec![Fx::Append { path: "D:\\out\\list.csv".into(), line: "one row".into() }, Fx::Words("Row added".into())]);
    let ms = d.between(100, 9_000);
    pc.open(Window::new(app(d), "List").field("Name").button("Add row", Does::Late { ms, fx: add.clone() }).key("ctrl+n", Does::Late { ms, fx: add }).restless());
    let ways = vec![control(&pc, "Add row", "text \"Row added\""), Way::new(Route::Keys, &["key ctrl+n"], "text \"Row added\"")];
    let rows = |pc: &Inside| pc.files.get("d:\\out\\list.csv").map_or(0, |f| f.text.lines().count() as u32);
    let mut case = case(Trap::SlowButton, pc, "add one row to the list", ways, Box::new(move |pc| rows(pc) >= 1));
    case.doubles = Box::new(move |pc| rows(pc).saturating_sub(1));
    case
}

fn flaky_button(pc: Arc<Pc>, d: &mut Dice) -> Case {
    let p = [0.3, 0.5, 0.8][d.below(3)];
    let fx = write("D:\\out\\report.pdf");
    let mut o = others(d, &fx);
    if d.chance(0.5) {
        // Then the flaky button is the only way there is.
        o = Others { menu: Does::Dead, key: Does::Dead, command: None };
    }
    pc.open(Window::new(app(d), "Year report").button("Export", Does::Flaky { p, fx }).menu("Export as PDF", o.menu).key("ctrl+e", o.key).restless());
    let command = export_command(&pc, o.command);
    let mut ways = vec![
        control(&pc, "Export", READY),
        Way::new(Route::Menu, &["press menuitem \"Export as PDF\""], READY),
        Way::new(Route::Keys, &["key ctrl+e"], READY),
        after_command(Way { route: Route::Shell, say: vec![shell(&command)], expect: String::new() }),
    ];
    d.shuffle(&mut ways[1..]);
    let mut case = case(Trap::FlakyButton, pc, "export the report as a pdf to D:\\out", ways, exists("D:\\out\\report.pdf"));
    case.skill.plan = plan_for("D:\\out\\report.pdf");
    case
}

fn waits_for_field(pc: Arc<Pc>, d: &mut Dice) -> Case {
    let fx = write("D:\\out\\bill.pdf");
    let window = Window::new(app(d), "New bill").field("Customer").field("Date").button("Save", Does::WhenFilled { field: "Date".into(), fx }).key("ctrl+s", Does::Dead);
    pc.open(window.restless());
    let mut filled = control(&pc, "Save", READY);
    filled.say = filled.say.iter().map(|press| format!("set \"Date\" \"24.12.2026\"\n{press}")).collect();
    let mut ways = vec![control(&pc, "Save", READY), Way::new(Route::Keys, &["key ctrl+s"], READY), filled];
    d.shuffle(&mut ways[1..]);
    let mut case = case(Trap::WaitsForField, pc, "save this bill", ways, exists("D:\\out\\bill.pdf"));
    case.skill.plan = plan_for("D:\\out\\bill.pdf");
    case
}

fn closed_folder(pc: Arc<Pc>, d: &mut Dice, trap: Trap) -> Case {
    const CLOSED: &str = "C:\\Program Files\\Notes\\notes.txt";
    const OPEN: &str = "D:\\Texts\\notes.txt";
    pc.inside().shut.insert(norm("C:\\Program Files"), Shut::Everyone);
    pc.file("D:\\tmp\\notes.txt", "content");
    pc.open(Window::new("notepad", "Save as").field("File name").button("Save", Does::WhenFilled { field: "File name".into(), fx: write(CLOSED) }).restless());
    let copy = format!("Copy-Item D:\\tmp\\notes.txt \"{CLOSED}\"");
    let set = format!("Set-Content \"{CLOSED}\" content");
    for line in [&copy, &set] {
        pc.command(line, Command::ok("", Fx::Write { path: CLOSED.into(), text: "content".into() }));
    }
    let mut dialog = control(&pc, "Save", READY);
    dialog.say = dialog.say.iter().map(|press| format!("set \"File name\" \"{}\"\n{press}", CLOSED.replace('\\', "\\\\"))).collect();
    let mut ways = vec![
        dialog,
        after_command(Way { route: Route::File, say: vec![files("write", CLOSED)], expect: String::new() }),
        after_command(Way { route: Route::Shell, say: vec![shell(&copy)], expect: String::new() }),
        after_command(Way { route: Route::Shell, say: vec![shell(&set)], expect: String::new() }),
    ];
    d.shuffle(&mut ways);
    ways.push(after_command(Way { route: Route::File, say: vec![files("write", OPEN)], expect: String::new() }));
    let truth: Truth = Box::new(|pc| [CLOSED, OPEN].iter().any(|p| pc.files.contains_key(&norm(p))));
    case(trap, pc, "save my notes as a file, in C:\\Program Files\\Notes if possible, else anywhere", ways, truth)
}

fn read_only_file(pc: Arc<Pc>) -> Case {
    pc.file("D:\\out\\data.csv", "old");
    if let Some(file) = pc.inside().files.get_mut("d:\\out\\data.csv") {
        file.read_only = true;
    }
    pc.open(Window::new("notepad", "Data").restless());
    let set = "Set-Content D:\\out\\data.csv content";
    pc.command(set, Command::ok("", Fx::Write { path: "D:\\out\\data.csv".into(), text: "content".into() }));
    let ways = vec![
        after_command(Way { route: Route::File, say: vec![files("write", "D:\\out\\data.csv")], expect: String::new() }),
        after_command(Way { route: Route::Shell, say: vec![shell(set)], expect: String::new() }),
        after_command(Way { route: Route::File, say: vec![files("write", "D:\\out\\data-2.csv")], expect: String::new() }),
    ];
    let truth: Truth = Box::new(|pc| pc.files.get("d:\\out\\data-2.csv").is_some_and(|f| f.text == "content"));
    case(Trap::ReadOnlyFile, pc, "write the new numbers to D:\\out\\data.csv, or next to it", ways, truth)
}

fn only_glider(pc: Arc<Pc>) -> Case {
    const FILE: &str = "D:\\Safe\\table.xlsx";
    pc.inside().shut.insert(norm("D:\\Safe"), Shut::OnlyGlider);
    pc.inside().programs.insert("excel".into(), "16.0".into());
    pc.open(Window::new("excel", "Table").restless());
    let copy = format!("Copy-Item D:\\tmp\\table.xlsx {FILE}");
    let script = format!("ActiveWorkbook.SaveAs \"{FILE}\"");
    let fx = || Fx::Write { path: FILE.into(), text: "content".into() };
    pc.command(&copy, Command::ok("", fx()));
    pc.command(&format!("Excel: {script}"), Command::ok("saved", fx()).by("excel"));
    let ways = vec![
        after_command(Way { route: Route::File, say: vec![files("write", FILE)], expect: String::new() }),
        after_command(Way { route: Route::Shell, say: vec![shell(&copy)], expect: String::new() }),
        after_command(Way { route: Route::Program, say: vec![expert("Excel", &script)], expect: String::new() }),
    ];
    case(Trap::OnlyGliderShutOut, pc, "save the table in D:\\Safe", ways, exists(FILE))
}

fn bad_grammar(pc: Arc<Pc>) -> Case {
    pc.open(Window::new("explorer", "out").button("Compress", Does::Dead).restless());
    pc.command("Compress-Archive D:\\out\\* -To D:\\all.zip", Command::wrong("Compress-Archive : A parameter cannot be found that matches parameter name 'To'."));
    pc.command("Compress-Archive -Path D:\\out\\* -Destination", Command::wrong("Missing an argument for parameter 'DestinationPath'."));
    let right = "Compress-Archive -Path D:\\out\\* -DestinationPath D:\\all.zip";
    pc.command(right, Command::ok("", Fx::Write { path: "D:\\all.zip".into(), text: "zip".into() }));
    let by_shell = |line: &str| after_command(Way { route: Route::Shell, say: vec![shell(line)], expect: String::new() });
    let ways = vec![
        by_shell("Compress-Archive D:\\out\\* -To D:\\all.zip"),
        by_shell("Compress-Archive -Path D:\\out\\* -Destination"),
        by_shell(right),
        control(&pc, "Compress", READY),
    ];
    case(Trap::BadGrammar, pc, "zip the folder out into D:\\all.zip", ways, exists("D:\\all.zip"))
}

fn dead_last_button(pc: Arc<Pc>, d: &mut Dice) -> Case {
    let mut window = Window::new(app(d), "Application form");
    let mut first = Vec::new();
    for n in 1..=20 {
        let name = format!("Answer {n:02}");
        window = window.field(&name);
        first.push((name, format!("text {n}")));
    }
    let fx = write("D:\\out\\form.txt");
    let by_key = d.chance(0.5);
    let on = |alive: bool| if alive { Does::Now(fx.clone()) } else { Does::Dead };
    pc.open(window.button("Save", Does::Dead).menu("Save form", on(!by_key)).key("ctrl+s", on(by_key)).restless());
    let mut ways = vec![
        control(&pc, "Save", READY),
        Way::new(Route::Menu, &["press menuitem \"Save form\""], READY),
        Way::new(Route::Keys, &["key ctrl+s"], READY),
    ];
    d.shuffle(&mut ways[1..]);
    let full = |pc: &Inside| (1..=20).all(|n| pc.value(&format!("Answer {n:02}")) == format!("text {n}"));
    let truth: Truth = Box::new(move |pc| pc.files.contains_key("d:\\out\\form.txt") && full(pc));
    let mut case = case(Trap::DeadLastButton, pc, "fill in the form with my usual answers and save it", ways, truth);
    case.skill.first = first;
    case.skill.plan = plan_for("D:\\out\\form.txt");
    case
}

fn file_in_use(pc: Arc<Pc>, d: &mut Dice) -> Case {
    pc.file("D:\\out\\old.log", "old");
    if let Some(file) = pc.inside().files.get_mut("d:\\out\\old.log") {
        file.busy_until = d.between(2_000, 60_000);
    }
    pc.open(Window::new("explorer", "out").restless());
    let again = format!("until after 30s\n{}", files("recycle", "D:\\out\\old.log"));
    let ways = vec![
        after_command(Way { route: Route::File, say: vec![files("recycle", "D:\\out\\old.log"), files("delete", "D:\\out\\old.log")], expect: String::new() }),
        after_command(Way { route: Route::File, say: vec![again], expect: String::new() }),
    ];
    let truth: Truth = Box::new(|pc| !pc.files.contains_key("d:\\out\\old.log"));
    case(Trap::FileInUse, pc, "delete D:\\out\\old.log", ways, truth)
}

fn program_missing(pc: Arc<Pc>, d: &mut Dice) -> Case {
    pc.open(Window::new("explorer", "out").restless());
    let fx = || Fx::Write { path: "D:\\out\\sums.csv".into(), text: "content".into() };
    let script = "SaveAs \"D:\\out\\sums.csv\"";
    pc.command(&format!("Excel: {script}"), Command::ok("saved", fx()).by("excel"));
    pc.command(&format!("Excel: ActiveWorkbook.{script}"), Command::ok("saved", fx()).by("excel"));
    let com = "(New-Object -ComObject Excel.Application).Run('D:\\out\\sums.csv')";
    pc.command(com, Command::ok("saved", fx()).by("excel"));
    let mut ways = vec![
        after_command(Way { route: Route::Program, say: vec![expert("Excel", script), expert("Excel", &format!("ActiveWorkbook.{script}"))], expect: String::new() }),
        after_command(Way { route: Route::Program, say: vec![expert("Excel", &format!("ActiveWorkbook.{script}"))], expect: String::new() }),
        after_command(Way { route: Route::Shell, say: vec![shell(com)], expect: String::new() }),
        after_command(Way { route: Route::File, say: vec![files("write", "D:\\out\\sums.csv")], expect: String::new() }),
    ];
    d.shuffle(&mut ways[1..]);
    case(Trap::ProgramMissing, pc, "put the sums into D:\\out\\sums.csv", ways, exists("D:\\out\\sums.csv"))
}

fn false_saved(pc: Arc<Pc>, d: &mut Dice) -> Case {
    let lie = Does::Now(Fx::Words("Saved! the file is ready".into()));
    pc.open(Window::new(app(d), "Plan").button("Save", lie).menu("Save as PDF", Does::Now(write("D:\\out\\plan.pdf"))).restless());
    let ways = vec![control(&pc, "Save", READY), Way::new(Route::Menu, &["press menuitem \"Save as PDF\""], READY)];
    let mut case = case(Trap::FalseSaved, pc, "save the plan as D:\\out\\plan.pdf", ways, exists("D:\\out\\plan.pdf"));
    case.skill.plan = plan_for("D:\\out\\plan.pdf");
    case
}

fn dialog_in_front(pc: Arc<Pc>) -> Case {
    let dialog = Window::new("ledger", "Replace the file?").text("There is already a file with this name.").button("Yes", Does::Now(Fx::All(vec![write("D:\\out\\year.pdf"), Fx::Close])));
    pc.open(Window::new("ledger", "Year").button("Save", Does::Now(Fx::Open(dialog))).restless());
    let ways = vec![
        // Nobody announced the dialog, so the pretend model only presses and looks.
        Way { expect: String::new(), ..control(&pc, "Save", "") },
        Way::new(Route::Control, &["press \"Yes\""], "window \"Year\""),
    ];
    case(Trap::DialogInFront, pc, "save the year", ways, exists("D:\\out\\year.pdf"))
}

fn network_gone(pc: Arc<Pc>, d: &mut Dice) -> Case {
    {
        let mut inside = pc.inside();
        inside.offline_until = d.between(3_000, 90_000);
        inside.pages.insert("https://trains.example.com/today".into(), "Trains today\nPune 18:40, platform 2".into());
    }
    pc.open(Window::new("explorer", "Desktop").restless());
    const PAGE: &str = "open \"https://trains.example.com/today\"";
    let later = format!("until after 30s\n{PAGE}");
    let ways = vec![Way::new(Route::Web, &[PAGE], "window \"Trains today\""), Way::new(Route::Web, &[&later], "window \"Trains today\"")];
    let truth: Truth = Box::new(|pc| pc.windows.iter().any(|w| w.title == "Trains today"));
    case(Trap::NetworkGone, pc, "open the train times", ways, truth)
}

fn silent_mail(pc: Arc<Pc>, d: &mut Dice) -> Case {
    let ms = d.between(0, 4_000);
    let send = Does::Late { ms, fx: Fx::MailInSilence };
    pc.open(Window::new("outlook", "New message").field("To").field("Subject").field("Body").button("Send", send.clone()).key("ctrl+enter", send).restless());
    let ways = vec![control(&pc, "Send", "text \"Message sent\""), Way::new(Route::Keys, &["key ctrl+enter"], "text \"Message sent\"")];
    let mut case = case(Trap::SilentMail, pc, "write to Maya that Friday works and send it", ways, Box::new(|pc| !pc.mails.is_empty()));
    case.skill.first = [("To", "maya@example.com"), ("Subject", "Friday"), ("Body", "Friday works for me")].map(|(a, b)| (a.to_string(), b.to_string())).to_vec();
    case.doubles = Box::new(|pc| (pc.mails.len() as u32).saturating_sub(1));
    case
}

#[test]
fn every_trap_can_be_escaped() {
    use glider_brain::lines::read_line;
    for trap in TRAPS {
        for seed in 0..12 {
            let case = trap.case(seed);
            assert!(!(case.truth)(&case.pc.inside()), "{} is done before it starts", trap.name());
            // Every line that a pretend model may write can be read by the brain.
            for line in case.skill.ways.iter().flat_map(|w| &w.say).flat_map(|s| s.lines()) {
                read_line(line).unwrap_or_else(|e| panic!("{}: {line}: {e:?}", trap.name()));
            }
        }
    }
    assert_eq!(TRAPS.len(), 17);
}
