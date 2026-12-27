use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant, UNIX_EPOCH};

use glider_brain::lines::{Cond, reach, read_line};
use glider_brain::mind::Tried;
use glider_core::{Area, Can, How, WindowInfo};

use super::*;
use crate::state::{Restless, prints};
use crate::tuning::Tuning;

/// The same numbers every time, so that a failed test can be looked at again.
struct Dice(u64);

impl Dice {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % n
    }
    fn chance(&mut self, p: f64) -> bool {
        (self.below(1_000_000) as f64) < p * 1e6
    }
}

/// What the pretend PC answers about needs. Whatever was not set is not known.
#[derive(Default)]
struct Needs(RefCell<HashMap<Need, Met>>);

impl Needs {
    fn set(&self, need: Need, met: Met) {
        self.0.borrow_mut().insert(need, met);
    }
    /// A folder answers for everything in it.
    fn ask(&self, need: &Need) -> Met {
        let known = self.0.borrow();
        let inside = |(k, _): &(&Need, &Met)| matches!((k, need), (Need::Right { what: a, by: x }, Need::Right { what: b, by: y }) if x == y && b.starts_with(&format!("{a}\\")));
        known.get(need).copied().or_else(|| known.iter().find(inside).map(|(_, m)| *m)).unwrap_or(Met::NotKnown)
    }
}

/// One task: the book, the screen and the clock. Steps go through `begin`, `may`, `end` and `add`, as in
/// the real loop.
struct Stage {
    book: Book,
    scene: Scene,
    needs: Needs,
    now: f64,
    steps: u64,
    spot: Spot,
}

fn item(id: u32, kind: Kind, name: &str) -> Item {
    let can = Can { press: matches!(kind, Kind::Button | Kind::MenuItem | Kind::Link), fill: kind == Kind::Edit, ..Can::default() };
    Item { id, kind, name: name.into(), enabled: true, can, value: (kind == Kind::Edit).then(String::new), ..Item::default() }
}

fn window(app: &str, title: &str, items: Vec<Item>) -> Scene {
    let window = WindowInfo { hwnd: 7, app: app.into(), title: title.into(), area: Area::new(0, 0, 640, 640), ..WindowInfo::default() };
    Scene { window: Some(window), items, ..Scene::default() }
}

fn form() -> Scene {
    window("ledger", "Budget - Ledger", vec![item(1, Kind::Button, "Export"), item(2, Kind::Edit, "Date"), item(3, Kind::Button, "Next"), item(4, Kind::Text, "Page 1"), item(5, Kind::Button, "Save")])
}

/// What a step does in a test.
enum Does {
    Nothing,
    Fails(&'static str),
    /// Tools and fields: the brain has read the result back.
    Done,
    /// The scene that is there afterwards.
    Shows(Box<dyn Fn(&mut Scene)>),
}

fn shows(change: impl Fn(&mut Scene) + 'static) -> Does {
    Does::Shows(Box::new(change))
}

impl Stage {
    fn new(scene: Scene) -> Stage {
        Stage { book: Book::new(Tuning::default(), Vec::new()), scene, needs: Needs::default(), now: 100.0, steps: 0, spot: Spot::default() }
    }

    fn a_try(&self, line: &str) -> Try {
        let line = read_line(line).unwrap_or_else(|e| panic!("{line}: {}", e.why));
        let id = match bare(&line) {
            Line::Press { on: On::Row(id), .. } | Line::Set { on: On::Row(id), .. } => Some(*id),
            _ => None,
        };
        let item = id.and_then(|id| self.scene.item(id));
        let words = match (bare(&line), item) {
            (Line::Press { .. }, Some(i)) => format!("press {} \"{}\"", i.kind.word(), i.name),
            (Line::Set { .. }, Some(i)) => format!("set {} \"{}\"", i.kind.word(), i.name),
            // The brain leaves typed text out of the name of a step.
            (Line::Type { .. }, _) => "type".into(),
            (other, _) => other.to_string(),
        };
        let app = self.scene.window.as_ref().map_or("", |w| w.app.as_str());
        let step = Step { goal: 1, line: &line, words: &words, app, reach: reach(&line, item.map(|i| i.kind)), scene: &self.scene, item, risk: None, about: "" };
        let before = prints(&self.scene, target(&step), self.spot.version.as_deref(), &Restless::default());
        begin(&step, &self.spot, before)
    }

    fn may(&mut self, line: &str) -> May {
        let next = self.a_try(line);
        self.ask(&next)
    }

    /// Asks the gate and waits as the brain does. What comes back is never a wait.
    fn ask(&mut self, next: &Try) -> May {
        for _ in 0..6 {
            self.book.clock(UNIX_EPOCH + Duration::from_secs_f64(self.now + 1e6), self.now);
            match self.book.may(next, &|n| self.needs.ask(n)) {
                May::Wait { ms } => self.now += f64::from(ms) / 1000.0 + 0.01,
                other => return other,
            }
        }
        panic!("it waits for ever: {}", next.way);
    }

    fn run(&mut self, next: Try, does: Does, wanted: Option<(&str, bool, bool)>) -> (Verdict, Vec<Ban>) {
        self.steps += 1;
        self.now += 1.0;
        let is_tool = next.exact.tool;
        let (seen, error) = match does {
            Does::Nothing => (Seen::CannotTell, ""),
            Does::Fails(error) => (Seen::Failed, error),
            Does::Done => (Seen::Confirmed, ""),
            Does::Shows(change) => {
                change(&mut self.scene);
                (Seen::Confirmed, "")
            }
        };
        let tried = Tried { goal: 1, line: next.way.clone(), app: next.app.clone(), reach: Reach::Lasting, seen, note: String::new(), at: self.now };
        let cond = wanted.map(|(text, ..)| match read_line(&format!("expect {text}")) {
            Ok(Line::Expect { cond }) => cond,
            other => panic!("{other:?}"),
        });
        let wanted = cond.as_ref().zip(wanted).map(|(c, (_, before, now)): (&Cond, _)| (c, before, now));
        let after = After { step: self.steps, tried: &tried, scene: &self.scene, how: How::Direct, blocked: None, error, wanted, pixels: None, user: false, ms: 20 };
        let item = self.scene.items.iter().find(|i| !is_tool && state::identity(&self.scene, i) == next.object);
        let now = prints(&self.scene, item, self.spot.version.as_deref(), &Restless::default());
        let a = end(next, &after, now, self.now);
        let bans = self.book.add(a);
        (self.book.attempts().last().map_or(Verdict::Changed, |a| a.verdict), bans)
    }

    /// The step if the gate lets it. True = it ran.
    fn step(&mut self, line: &str, does: Does) -> bool {
        let next = self.a_try(line);
        let is_go = matches!(self.ask(&next), May::Go { .. });
        if is_go {
            self.run(next, does, None);
        }
        is_go
    }
}

fn no(may: May) -> (bool, String, Vec<Route>, bool) {
    match may {
        May::No { dead, why, open, go_back } => (dead, why, open, go_back),
        other => panic!("{other:?}"),
    }
}

fn is_go(may: &May) -> bool {
    matches!(may, May::Go { .. })
}

fn right(what: &str, by: By) -> Need {
    Need::Right { what: what.into(), by }
}

const DENIED: &str = "Access to the path 'C:\\Program Files\\Tool\\a.txt' is denied.";

fn files(what: &str, path: &str) -> String {
    format!("use files {}", serde_json::json!({"do": what, "path": path, "text": "x"}))
}

fn shell(command: &str) -> String {
    format!("use shell {}", serde_json::json!({ "command": command }))
}

// ---------------------------------------------------------------- walls

#[test]
fn a_closed_folder_is_closed_in_every_wording_and_opens_at_once() {
    let mut s = Stage::new(form());
    s.needs.set(right("c:\\program files", By::Account), Met::No);
    assert!(s.step(&files("write", "C:\\Program Files\\Tool\\a.txt"), Does::Fails(DENIED)));
    for other in [
        files("write", "c:/program files/tool/A.txt"),
        files("write", "C:\\Program Files\\Tool\\b.txt"),
        shell("Set-Content 'C:\\Program Files\\Tool\\a.txt' hello"),
        shell("echo hi > \"C:\\Program Files\\Tool\\a.txt\""),
        shell("copy D:\\a.txt 'C:\\Program Files\\Tool\\'"),
        shell("New-Item -Path 'C:\\Program Files\\Tool\\c.txt'"),
    ] {
        let (dead, why, open, _) = no(s.may(&other));
        assert!(dead && why.contains("C:\\program files\\tool cannot be written (code checked)"), "{other}: {why}");
        assert!(!open.is_empty() && !open.contains(&Route::File) || open.contains(&Route::User), "{open:?}");
    }
    assert!(is_go(&s.may(&files("write", "D:\\Tool\\a.txt"))), "another folder is free");
    assert!(is_go(&s.may(&files("read", "C:\\Program Files\\Tool\\a.txt"))), "reading was never the trouble");
    s.needs.set(right("c:\\program files", By::Account), Met::Yes);
    let May::Go { different: Some(news) } = s.may(&files("write", "C:\\Program Files\\Tool\\a.txt")) else { panic!("still closed") };
    assert_eq!(news, "C:\\program files\\tool can be written now");
    s.needs.set(right("c:\\program files", By::Account), Met::No);
    assert!(no(s.may(&files("write", "C:\\Program Files\\Tool\\a.txt"))).0, "shut again, and nobody has to run into it first");
}

#[test]
fn a_save_button_hits_the_same_wall_before_it_is_pressed() {
    let mut s = Stage::new(form());
    s.needs.set(right("c:\\program files", By::Account), Met::No);
    s.step(&files("write", "C:\\Program Files\\Tool\\a.txt"), Does::Fails(DENIED));
    assert!(is_go(&s.may("press 5")), "without a known target nobody can say");
    s.spot.part_aim = "file \"C:\\Program Files\\Tool\\a.pdf\" exists".into();
    assert!(no(s.may("press 5")).0);
    assert!(is_go(&s.may("press 3")), "looking around stays free");
    // The name in the dialog says where it really goes.
    s.scene.items[1].value = Some("D:\\out\\a.pdf".into());
    assert!(is_go(&s.may("press 5")));
}

#[test]
fn a_wall_is_as_big_as_the_check_confirms() {
    let excel = |s: &Stage| s.a_try(r#"use expert {"program":"excel","script":"save","file":"D:\\docs\\a.xlsx"}"#);
    // Windows protects the folder only from programs it does not know.
    let mut s = Stage::new(form());
    s.needs.set(right("d:\\docs", By::Account), Met::Yes);
    s.needs.set(right("d:\\docs", By::Glider), Met::No);
    s.step(&files("write", "D:\\docs\\a.txt"), Does::Fails("a.txt: Windows does not allow it."));
    assert!(no(s.may(&shell("Set-Content D:\\docs\\b.txt x"))).0);
    let next = excel(&s);
    assert!(is_go(&s.ask(&next)), "Excel may still be allowed");
    // One file is read-only.
    let mut s = Stage::new(form());
    for by in [By::Account, By::Glider] {
        s.needs.set(right("d:\\docs", by), Met::Yes);
        s.needs.set(right("d:\\docs\\a.txt", by), Met::No);
    }
    s.step(&files("write", "D:\\docs\\a.txt"), Does::Fails("a.txt: Windows does not allow it."));
    assert!(no(s.may(&shell("del D:\\docs\\a.txt"))).0);
    assert!(is_go(&s.may(&files("write", "D:\\docs\\b.txt"))));
}

#[test]
fn an_error_that_no_check_confirms_closes_only_the_same_act() {
    let mut s = Stage::new(form());
    s.step(&files("write", "D:\\docs\\a.txt"), Does::Fails("a.txt: Windows does not allow it."));
    let (dead, why, ..) = no(s.may(&files("write", "D:\\docs\\a.txt")));
    assert!(!dead && why.contains("does not let Glider write D:\\docs\\a.txt"), "{why}");
    assert!(is_go(&s.may(&files("write", "D:\\docs\\b.txt"))));
    // The check says that the right is there, so the reason was another one: one more try.
    let mut s = Stage::new(form());
    s.needs.set(right("d:\\docs", By::Account), Met::Yes);
    s.needs.set(right("d:\\docs", By::Glider), Met::Yes);
    let mut ran = 0;
    for _ in 0..20 {
        ran += u32::from(s.step(&files("write", "D:\\docs\\a.txt"), Does::Fails("a.txt: Windows does not allow it.")));
    }
    assert_eq!(ran, 2, "a check that says yes must not open it for ever");
}

/// A sleeping network drive answers after the step that asked. The wall must stand all the same.
#[test]
fn a_need_that_is_looked_up_slowly_still_becomes_a_wall() {
    let mut s = Stage::new(form());
    let excel = Need::Program("excel".into());
    let missing = "excel is not installed. Class not registered (0x80040154).";
    let expert = |script: &str| format!("use expert {}", serde_json::json!({"program": "Excel", "script": script}));
    assert!(s.step(&expert("SaveAs \"D:\\a.csv\""), Does::Fails(missing)));
    assert!(is_go(&s.may("press 3")), "nobody knows yet");
    s.needs.set(excel, Met::No);
    assert!(is_go(&s.may("press 3")));
    let (dead, why, ..) = no(s.may(&expert("ActiveWorkbook.SaveAs \"D:\\b.csv\"")));
    assert!(dead && why.contains("excel"), "{why}");
    // What never gets an answer is not asked for ever.
    let mut s = Stage::new(form());
    assert!(s.step(&expert("SaveAs \"D:\\a.csv\""), Does::Fails(missing)));
    let asked = std::cell::Cell::new(0);
    for _ in 0..50 {
        let next = s.a_try("press 3");
        s.book.may(&next, &|n| {
            asked.set(asked.get() + u32::from(matches!(n, Need::Program(_))));
            Met::NotKnown
        });
    }
    assert!((2..=12).contains(&asked.get()), "asked {} times", asked.get());
}

#[test]
fn what_passes_is_waited_for_and_then_left() {
    let mut s = Stage::new(form());
    let busy = Need::Free("d:\\a.xlsx".into());
    s.needs.set(busy.clone(), Met::No);
    let line = files("write", "D:\\a.xlsx");
    assert!(s.step(&line, Does::Fails("a.xlsx: Another program has it open. (error 32)")));
    let began = s.now;
    let (dead, why, ..) = no(s.may(&line));
    assert!(!dead && why.contains("D:\\a.xlsx is in use") && why.contains("opens when the file is free"), "{why}");
    assert!((10.0..12.0).contains(&(s.now - began)), "0.5, 2 and 8 seconds: {}", s.now - began);
    s.needs.set(busy, Met::Yes);
    assert!(is_go(&s.may(&line)));
    // A timeout cannot be asked about. The same act goes again after a pause, three times.
    let mut s = Stage::new(form());
    let ran = (0..10).filter(|_| s.step(&shell("ping example.com"), Does::Fails("the server is temporarily unavailable (503)"))).count();
    assert_eq!(ran, 4);
    s.now += 120.0;
    assert!(is_go(&s.may(&shell("ping example.com"))), "later it is worth another try");
}

#[test]
fn a_missing_program_closes_all_its_commands() {
    let mut s = Stage::new(form());
    s.needs.set(Need::Program("ffmpeg".into()), Met::No);
    s.step(&shell("ffmpeg -i a.mp4 b.mp3"), Does::Fails("ffmpeg : The term 'ffmpeg' is not recognized as the name of a cmdlet"));
    let (dead, why, ..) = no(s.may(&shell("ffmpeg -version")));
    assert!(dead && why.contains("ffmpeg is not installed"), "{why}");
    s.needs.set(Need::Program("ffmpeg".into()), Met::Yes);
    assert!(is_go(&s.may(&shell("ffmpeg -i a.mp4 b.mp3"))));
}

// ---------------------------------------------------------------- the same act again

#[test]
fn a_dead_button_gets_two_presses_however_it_is_named() {
    let mut s = Stage::new(form());
    assert!(s.step("press 1", Does::Nothing));
    let pressed = s.now;
    assert!(s.step("press 1", Does::Nothing));
    assert!(s.now - pressed >= 2.5, "slow is not dead: {}", s.now - pressed);
    let (dead, why, open, go_back) = no(s.may("press 1"));
    assert!(!dead && !go_back && why == "nothing happened twice, form unchanged", "{why}");
    assert!(open.contains(&Route::Menu) && open.last() == Some(&Route::User) && !open.contains(&Route::Control), "{open:?}");
    // Named by its place in a picture, with the words of the control there.
    let line = read_line("press @10,10").unwrap();
    let step = Step { goal: 1, line: &line, words: "press button \"Export\"", app: "ledger", reach: Reach::Lasting, scene: &s.scene, item: None, risk: None, about: "" };
    let spot = begin(&step, &s.spot, prints(&s.scene, target(&step), None, &Restless::default()));
    let (_, _, _, go_back) = no(s.ask(&spot));
    assert!(go_back, "the second no means: go back");
    assert!(is_go(&s.may("press 3")), "other buttons are free");
}

#[test]
fn another_state_opens_a_way_three_times_and_no_more() {
    let mut s = Stage::new(form());
    let mut pressed = 0;
    for n in 0..30 {
        s.step("press 1", Does::Nothing);
        s.step("press 1", Does::Nothing);
        pressed = s.book.attempts().iter().filter(|a| a.what.object.contains("export")).count();
        let text = format!("{n}");
        let May::Go { .. } = s.may(&format!("set 2 \"{text}\"")) else { panic!("filling a field is never the trouble") };
        s.step(&format!("set 2 \"{text}\""), shows(move |scene| scene.items[1].value = Some(text.clone())));
    }
    assert_eq!(pressed, 5, "two at first, and one for each of three changes");
    let mut s = Stage::new(form());
    s.step("press 1", Does::Nothing);
    s.step("press 1", Does::Nothing);
    s.step("set 2 \"24/12\"", shows(|scene| scene.items[1].value = Some("24/12".into())));
    assert_eq!(s.may("press 1"), May::Go { different: Some("a field or a tick in this window is different".into()) });
}

#[test]
fn a_greyed_button_opens_when_it_is_not_grey() {
    let mut s = Stage::new(form());
    s.scene.items[0].enabled = false;
    s.step("press 1", Does::Fails("\"Export\" is greyed out right now and does nothing"));
    let (_, why, ..) = no(s.may("press 1"));
    assert!(why.contains("greyed out"), "{why}");
    s.scene.items[0].enabled = true;
    assert_eq!(s.may("press 1"), May::Go { different: Some("the control itself is in another state".into()) });
}

#[test]
fn a_slow_button_is_not_pressed_twice() {
    let mut s = Stage::new(form());
    assert!(s.step("press 1", Does::Nothing));
    s.scene.items[3].name = "Export finished".into();
    let (dead, why, ..) = no(s.may("press 1"));
    assert!(!dead && why.contains("it did work, only later"), "{why}");
    assert_eq!(s.book.attempts()[0].verdict, Verdict::Changed);
    assert!(is_go(&s.may("press 1")), "told once, then it is the model's choice");
}

/// An advert that changes says nothing about a dead button whose wish is known.
#[test]
fn a_change_that_nobody_wanted_is_no_late_win() {
    let mut s = Stage::new(form());
    let mut ran = 0;
    let mut told = Vec::new();
    for advert in ["Buy shoes", "Buy hats", "Fly to Rome", "Learn to sing", "Drink tea", "Read more", "Sleep well", "Eat fruit"] {
        let next = s.a_try("press 1");
        match s.ask(&next) {
            May::Go { .. } => {
                ran += 1;
                s.run(next, Does::Nothing, Some(("text \"Exported\"", false, false)));
            }
            May::No { why, .. } => told.push(why),
            other => panic!("{other:?}"),
        }
        s.scene.items[3].name = advert.into();
    }
    assert!(ran <= 3 && told.iter().all(|why| !why.contains("it did work")), "pressed {ran} times: {told:?}");
    assert!(s.book.attempts().iter().all(|a| a.verdict == Verdict::NoEffect));
    // What lasts is looked at once before it is done twice, because the wish may have been worded wrongly.
    let last = s.a_try("press 5");
    if last.class != Class::Plain {
        assert!(told.iter().any(|why| why.contains("look before you do it again")), "{told:?}");
    }
}

#[test]
fn a_late_effect_that_was_wanted_is_a_win() {
    let mut s = Stage::new(form());
    let next = s.a_try("press 1");
    assert!(is_go(&s.ask(&next)));
    assert_eq!(s.run(next, Does::Nothing, Some(("text \"Saved\"", false, false))).0, Verdict::NoEffect);
    assert_eq!(s.book.attempts()[0].what.aim, "text \"saved\"");
    s.scene.items[3].name = "Saved".into();
    let now = prints(&s.scene, None, None, &Restless::default());
    assert_eq!(s.book.look_again(1, now, Some(true)), Some(Verdict::Worked));
    assert_eq!(s.book.look_again(1, now, Some(true)), None, "only once");
}

#[test]
fn a_clock_does_not_make_a_dead_button_look_alive() {
    let mut s = Stage::new(form());
    let mut ran = 0;
    for n in 0..40 {
        // The clock ticks while the step runs and between the steps.
        ran += u32::from(s.step("press 1", shows(move |scene| scene.items[3].name = format!("10:{:02}", n % 60))));
        s.scene.items[3].name = format!("11:{n:02}");
    }
    assert!((2..=4).contains(&ran), "pressed {ran} times");
}

#[test]
fn next_paging_polling_and_plus_are_never_blocked() {
    let mut s = Stage::new(form());
    for n in 2..60 {
        assert!(s.step("press 3", shows(move |scene| scene.items[3].name = format!("Page {n}"))), "page {n}");
    }
    // With a wish that never comes true: the page is another one each time.
    for n in 60..90 {
        let next = s.a_try("press 3");
        assert!(is_go(&s.ask(&next)), "page {n}");
        s.scene.items[3].name = format!("Page {n}");
        s.run(next, Does::Done, Some(("text \"Total\"", false, false)));
    }
    for _ in 0..30 {
        assert!(s.step(&shell("Get-Date"), Does::Done), "asking again and again is no mistake");
        s.book.read("the same old answer");
    }
    let mut s = Stage::new(window("cad", "Part", vec![item(1, Kind::Button, "+"), Item { value: Some("0".into()), ..item(2, Kind::Edit, "Width") }]));
    for n in 1..60 {
        let next = s.a_try("press 1");
        assert!(is_go(&s.ask(&next)), "plus {n}");
        s.scene.items[1].value = Some(n.to_string());
        assert_eq!(s.run(next, Does::Done, Some(("2 = \"60\"", false, false))).0, Verdict::OffBy);
    }
}

#[test]
fn a_number_that_stops_coming_closer_rests() {
    let mut s = Stage::new(window("cad", "Part", vec![item(1, Kind::Button, "Go"), item(2, Kind::Edit, "Width")]));
    let try_with = |s: &mut Stage, text: f64, shown: f64| {
        let next = s.a_try(&format!("set 2 \"{text}\""));
        let may = s.ask(&next);
        if is_go(&may) {
            s.scene.items[1].value = Some(shown.to_string());
            s.run(next, Does::Done, Some(("2 = \"100\"", false, false)));
        }
        is_go(&may)
    };
    for (n, off) in [80.0, 40.0, 20.0, 10.0, 5.0, 2.0, 1.0].into_iter().enumerate() {
        assert!(try_with(&mut s, n as f64, 100.0 - off), "it halves each time, {off}");
    }
    let more = (0..20).take_while(|n| try_with(&mut s, 50.0 + f64::from(*n), 98.0)).count();
    assert_eq!(more, 3);
}

#[test]
fn a_wrong_text_is_not_sent_again_and_another_one_is() {
    let mut s = Stage::new(form());
    let slip = Does::Fails("ParserError: Missing closing ')' in expression.");
    assert!(s.step(&shell("Get-Item (a"), slip));
    assert!(no(s.may(&shell("Get-Item (a"))).1.contains("exactly the same text"));
    for n in 0..4 {
        assert!(s.step(&format!("use files {{\"do\":\"edit\",\"path\":\"a.txt\",\"x\":{n}}}"), Does::Fails("unknown field `x`")), "{n}");
    }
    assert_eq!(s.book.wrong_texts("files"), 4);
    assert!(s.step("use files {\"do\":\"edit\",\"path\":\"a.txt\",\"y\":1}", Does::Fails("unknown field `y`")));
    let next = s.a_try("use files {\"do\":\"edit\",\"path\":\"a.txt\",\"z\":1}");
    assert_eq!(s.book.failed_routes(&next.aim), 1);
    assert!(no(s.ask(&next)).1.contains("5 different texts"));
}

#[test]
fn two_spent_wordings_use_up_a_route() {
    let mut s = Stage::new(form());
    let odd = "COM error 0x800A03EC";
    for line in ["Remove-Item D:\\x\\a.txt", "Remove-Item D:\\x\\a.txt -Force"] {
        assert!(s.step(&shell(line), Does::Fails(odd)) && s.step(&shell(line), Does::Fails(odd)));
        assert!(!s.step(&shell(line), Does::Fails(odd)));
    }
    let (_, why, open, _) = no(s.may(&shell("Remove-Item D:\\x\\a.txt -Force -Recurse")));
    assert!(why.contains("2 other tries"), "{why}");
    assert!(open.contains(&Route::File) && !open.contains(&Route::Shell), "{open:?}");
    assert!(is_go(&s.may(&files("delete", "D:\\x\\a.txt"))), "the other route is free");
    assert!(is_go(&s.may(&shell("Remove-Item D:\\x\\b.txt"))), "the other file too");
}

#[test]
fn a_circle_is_stopped_and_honest_work_is_not() {
    let flip = |name: &'static str| shows(move |scene: &mut Scene| scene.items[3].name = name.into());
    let mut s = Stage::new(form());
    let mut ran = 0;
    for n in 0..20 {
        let (line, name) = if n % 2 == 0 { ("press 3", "Second") } else { ("press 5", "First") };
        ran += u32::from(s.step(line, flip(name)));
    }
    assert_eq!(ran, 4, "A-B-A-B, and then no more");
    s.book.moved_on();
    assert!(s.step("press 3", flip("Second")), "progress opens the circle");
    // Edit and test, again and again: each edit is another one.
    let mut s = Stage::new(form());
    for n in 0..30 {
        let edit = format!("use files {{\"do\":\"edit\",\"path\":\"D:\\\\a.rs\",\"text\":\"{n}\"}}");
        assert!(s.step(&edit, Does::Done) && s.step(&shell("cargo build"), Does::Done), "round {n}");
    }
}

/// The same error after every edit: the edits do not help, so it has to stop and think.
#[test]
fn a_build_with_the_same_error_after_each_edit_rests() {
    let build = shell("cargo build");
    let mut s = Stage::new(form());
    let rounds = (0..40).take_while(|n| s.step(&format!("use files {{\"do\":\"edit\",\"path\":\"D:\\\\a.rs\",\"text\":\"{n}\"}}"), Does::Done) && s.step(&build, Does::Fails("error: expected `;`"))).count();
    assert!((3..=12).contains(&rounds), "{rounds} rounds");
}

/// The usual way to work on a program: the build fails after most of the changes, each time with something else.
#[test]
fn a_build_that_fails_after_each_edit_may_go_on() {
    const ERRORS: [&str; 4] = ["error: expected `;`", "error: mismatched types", "error: cannot borrow `x`", "error: unused result"];
    let edit = |n: usize| format!("use files {{\"do\":\"edit\",\"path\":\"D:\\\\a.rs\",\"text\":\"{n}\"}}");
    let build = shell("cargo build");
    let mut s = Stage::new(form());
    for n in 0..40 {
        assert!(s.step(&edit(n), Does::Done), "edit {n}");
        assert!(s.step(&build, Does::Fails(ERRORS[n * 7 / 3 % 4])), "build {n}: {}", no(s.may(&build)).1);
    }
    s.step(&edit(99), Does::Done);
    assert!(s.book.ruled_out(false).is_empty(), "it may run, so it is not ruled out: {:?}", s.book.ruled_out(false));
    // Without a change it is still the same mistake.
    let more = (0..6).filter(|_| s.step(&build, Does::Fails(ERRORS[0]))).count();
    assert!(more <= 2, "ran {more} times without an edit");
    assert_eq!(s.book.ruled_out(false).len(), 1);
    // And what says the same after every change is dead at last.
    let mut s = Stage::new(form());
    let ran = (0..40).filter(|n| s.step(&edit(*n), Does::Done) && s.step(&build, Does::Fails("error: linker `link.exe` failed 12"))).count();
    assert!((5..=12).contains(&ran), "ran {ran} times");
}

// ---------------------------------------------------------------- never twice

fn send(s: &Stage, about: &str) -> Try {
    let line = read_line("press 5").unwrap();
    let step = Step { goal: 1, line: &line, words: "press button \"Save\"", app: "mail", reach: Reach::Lasting, scene: &s.scene, item: s.scene.item(5), risk: Some(Risk::Send), about };
    begin(&step, &s.spot, prints(&s.scene, s.scene.item(5), None, &Restless::default()))
}

/// The mail program may have sent it before the answer got lost, so none of these is a plain "failed".
#[test]
fn a_mail_whose_answer_got_lost_is_looked_up_first() {
    for error in ["HTTP 502", "status code: 500", "Bad Gateway", "The connection was closed unexpectedly", "Unexpected EOF", "Error 504: gateway timeout", "no response from server"] {
        let mut s = Stage::new(form());
        let maya = send(&s, "maya@example.com");
        assert_eq!(s.run(maya.clone(), Does::Fails(error), None).0, Verdict::Unknown, "{error}");
        assert!(!is_go(&s.ask(&maya)), "{error}");
    }
    for error in ["HTTP 429 too many requests", "status 503", "The address is not valid", "500 letters are too many"] {
        let mut s = Stage::new(form());
        let maya = send(&s, "maya@example.com");
        assert_eq!(s.run(maya.clone(), Does::Fails(error), None).0, Verdict::Failed, "it was not sent: {error}");
    }
}

#[test]
fn a_mail_goes_out_once() {
    let mut s = Stage::new(form());
    let maya = send(&s, "maya@example.com");
    assert_eq!(maya.class, Class::Once);
    assert!(is_go(&s.ask(&maya)));
    assert_eq!(s.run(maya.clone(), Does::Nothing, None).0, Verdict::Unknown);
    assert!(no(s.ask(&maya)).1.contains("Look it up first"));
    s.book.read("Sent folder: nothing is listed");
    assert!(matches!(s.ask(&maya), May::Ask { about, .. } if about == "maya@example.com"));
    let tom = send(&s, "tom@example.com");
    assert!(is_go(&s.ask(&tom)), "another person is another mail");
    s.run(tom.clone(), shows(|scene| scene.items[3].name = "Sent".into()), None);
    assert!(matches!(s.ask(&tom), May::Ask { .. }), "known to be sent: only with a new yes");
    let mark = maya.mark().unwrap();
    s.book.settle(&mark, Some(false), "", UNIX_EPOCH);
    assert!(is_go(&s.ask(&maya)), "clearly not sent, so it may go");
}

#[test]
fn a_command_that_ran_out_of_time_is_looked_up_first() {
    let mut s = Stage::new(form());
    let line = shell("Copy-Item D:\\big E:\\");
    assert!(s.step(&line, Does::Fails("It was not done after 60 s, so it was ended.")));
    assert_eq!(s.book.attempts()[0].verdict, Verdict::Unknown);
    assert!(no(s.may(&line)).1.contains("Look first"));
    s.book.read("E:\\ is empty");
    assert!(is_go(&s.may(&line)));
}

#[test]
fn a_no_of_the_user_holds_until_new_words() {
    let mut s = Stage::new(form());
    let next = s.a_try("press 5");
    let tried = Tried { goal: 1, line: next.way.clone(), app: "ledger".into(), reach: Reach::Lasting, seen: Seen::Refused, note: String::new(), at: 1.0 };
    let after = After { step: 1, tried: &tried, scene: &s.scene, how: How::Direct, blocked: None, error: "", wanted: None, pixels: None, user: false, ms: 1 };
    let before = next.before;
    s.book.add(end(next, &after, before, 1.0));
    assert_eq!(no(s.may("press 5")).1, "the user said no to it");
    assert!(is_go(&s.may("press 3")));
    s.book.spoke("go on");
    assert!(is_go(&s.may("press 5")));
    s.step("press 5", shows(|scene| scene.items[3].name = "Saved".into()));
    s.book.wrong("not that one!");
    assert_eq!(no(s.may("press 5")).1, "the user said: not that one!");
    for words in ["and make it blue", "don't press Save again", "no, not Save"] {
        s.book.spoke(words);
        assert!(!is_go(&s.may("press 5")), "it is still wrong after: {words}");
    }
    s.book.spoke("OK, press Save after all");
    assert!(is_go(&s.may("press 5")), "the user wants it now");
}

/// "That was wrong" closes what was done, not every other text in the same field or the button on the next page.
#[test]
fn what_was_wrong_is_closed_and_the_right_one_is_not() {
    let mut s = Stage::new(form());
    let write = |s: &mut Stage, text: &'static str| s.step(&format!("set 2 \"{text}\""), shows(move |scene| scene.items[1].value = Some(text.into())));
    assert!(write(&mut s, "Bob"));
    s.book.spoke("that was wrong");
    s.book.wrong("that was wrong");
    assert!(!write(&mut s, "Bob"));
    assert!(s.book.ruled_out(false)[0].contains("the user said: that was wrong"), "{:?}", s.book.ruled_out(false));
    assert!(write(&mut s, "Tom"), "another text is what he asks for");
    assert!(s.step("press 3", shows(|scene| *scene = window("ledger", "Taxes - Ledger", scene.items.clone()))));
    s.book.wrong("wrong page");
    assert!(!is_go(&s.may("press 3")));
    s.book.allow();
    assert!(is_go(&s.may("press 3")), "try that again anyway");
    let line = shell("Set-Content D:\\a.txt blue");
    assert!(s.step(&line, Does::Done));
    s.book.wrong("not blue");
    assert!(s.step(&files("write", "D:\\b.txt"), Does::Done));
    assert!(!is_go(&s.may(&line)), "other work does not make it right");
}

// ---------------------------------------------------------------- the end, and other days

#[test]
fn the_ways_run_out_honestly() {
    let mut s = Stage::new(form());
    let aim = s.a_try("press 1").aim;
    let probe = |_: &Need| Met::NotKnown;
    assert!(matches!(s.book.ending(&aim, &probe), Ending::StillOpen(_)));
    s.step("press 1", Does::Nothing);
    s.step("press 1", Does::Nothing);
    assert_eq!(s.book.failed_routes(&aim), 1);
    assert_eq!(s.book.ruled_out(false), ["press button \"Export\": nothing happened twice; opens when something changes there"]);
    assert!(s.book.ruled_out(true).is_empty());
    assert!(!is_go(&s.may("press 1")));
    assert_eq!(s.book.last_round(&aim), [Route::Control]);
    let more = (0..9).filter(|_| s.step("press 1", Does::Nothing)).count();
    assert_eq!(more, 3, "the last round has three tries");
    assert!(s.book.last_round(&aim).is_empty(), "and there is only one");
    // The folder itself is part of the wish, and this account may not write there.
    s.needs.set(right("c:\\program files", By::Account), Met::No);
    s.step(&files("write", "C:\\Program Files\\Tool\\a.txt"), Does::Fails(DENIED));
    let ending = s.book.ending("file \"C:\\Program Files\\Tool\\x.pdf\" exists", &|n| s.needs.ask(n));
    assert_eq!(ending, Ending::Impossible(right("c:\\program files\\tool", By::Account)));
    let open = s.book.open_routes("file \"C:\\Program Files\\Tool\\x.pdf\" exists", "excel", &|n| s.needs.ask(n));
    assert_eq!(open, [Route::User]);
}

#[test]
fn bans_of_other_days_are_checked_before_they_are_believed() {
    let mut s = Stage::new(form());
    s.needs.set(right("d:\\shut", By::Account), Met::No);
    let mut bans = s.run(s.a_try(&files("write", "D:\\shut\\a.txt")), Does::Fails("a.txt: Windows does not allow it."), None).1;
    assert!(bans.is_empty(), "an error alone is no proof");
    assert!(no(s.may(&files("write", "D:\\shut\\b.txt"))).0);
    bans.extend(s.run(s.a_try("press 1"), Does::Nothing, None).1);
    assert_eq!((bans.len(), bans[0].sure, bans[0].scope), (1, Sure::Proven, Scope::Thing));
    bans.extend(s.run(s.a_try("press 1"), Does::Nothing, None).1);
    assert_eq!((bans.len(), bans[1].sure, bans[1].route), (2, Sure::Seen(2), Some(Route::Control)));
    // Another day.
    let mut next = Stage::new(form());
    next.book = Book::new(Tuning::default(), bans.clone());
    assert!(is_go(&next.may(&files("write", "D:\\shut\\c.txt"))), "nobody can check it now, so it does not count");
    next.needs.set(right("d:\\shut", By::Account), Met::No);
    assert!(no(next.may(&files("write", "D:\\shut\\c.txt"))).0, "checked, and still true");
    assert!(is_go(&next.may("press 1")), "what was only seen never blocks on another day");
    let open = next.book.open_routes(&next.a_try("press 1").aim, "ledger", &|n| next.needs.ask(n));
    assert_eq!(&open[open.len() - 2..], [Route::Control, Route::User], "but it goes to the end: {open:?}");
    let won = next.run(next.a_try("press 1"), shows(|scene| scene.items[3].name = "Done".into()), None).1;
    assert_eq!(won.first().map(|b| b.wins), Some(1), "a win takes the ban back");
    assert!(next.book.lift(&bans[0].card) && !next.book.lift(&bans[0].card));
}

#[test]
fn an_option_is_tried_again_after_two_weeks() {
    let need = Need::Offers { app: "tar".into(), what: "tar --zstd".into() };
    let ban = |days: u64| Ban {
        card: "c".into(),
        aim: None,
        route: None,
        object: String::new(),
        need: need.clone(),
        sure: Sure::Proven,
        scope: Scope::Version,
        lifted: 0,
        seen: 1,
        wins: 0,
        last: UNIX_EPOCH + Duration::from_secs(100 * 86_400 - days * 86_400),
    };
    for (days, is_open) in [(3, false), (15, true)] {
        let mut book = Book::new(Tuning::default(), vec![ban(days)]);
        book.clock(UNIX_EPOCH + Duration::from_secs(100 * 86_400), 1.0);
        let mut next = Stage::new(form()).a_try(&shell("tar --zstd"));
        next.needs = vec![need.clone()];
        assert_eq!(is_go(&book.may(&next, &|_| Met::No)), is_open, "{days} days");
    }
}

// ---------------------------------------------------------------- what a step is

#[test]
fn care_is_taken_by_what_code_sees() {
    let of = |line: &str| {
        let line = read_line(line).unwrap();
        Class::of(&line, reach(&line, None), None)
    };
    for (line, class) in [
        ("press 1", Class::Plain),
        ("use shell {\"command\":\"Get-ChildItem\"}", Class::Plain),
        ("use shell {\"command\":\"Remove-Item a\"}", Class::Lasting),
        ("use files {\"do\":\"read\",\"path\":\"a\"}", Class::Plain),
        ("use files {\"do\":\"write\",\"path\":\"a\"}", Class::Lasting),
        ("use gmail_search_messages {}", Class::Plain),
        ("use gmail_send_message {}", Class::Once),
        ("use crm_thing {}", Class::Once),
        ("use task {\"do\":\"plan\"}", Class::Plain),
    ] {
        assert_eq!(of(line), class, "{line}");
    }
    let press = read_line("press 1").unwrap();
    assert_eq!(Class::of(&press, Reach::Lasting, Some(Risk::Pay)), Class::Once);
    assert_eq!(Class::of(&press, Reach::Lasting, Some(Risk::Delete)), Class::Lasting);
}

#[test]
fn nothing_typed_is_ever_in_a_record() {
    let mut s = Stage::new(form());
    let secret = "hunter2-very-secret";
    for line in [format!("set 2 \"{secret}\""), format!("type \"{secret}\""), format!("use files {{\"do\":\"write\",\"path\":\"D:\\\\a.txt\",\"text\":\"{secret}\"}}"), format!("use gmail_send_message {{\"body\":\"{secret}\"}}")] {
        let next = s.a_try(&line);
        s.run(next, Does::Done, Some((&format!("2 = \"{secret}\""), false, false)));
    }
    let all = format!("{:?}", s.book.attempts()) + &format!("{:?}", s.book.bans()) + &s.book.ruled_out(false).join(" ");
    assert!(!all.contains("hunter2"), "{all}");
    let log = serde_json::to_string(&s.book.attempts().iter().map(|a| crate::log::Entry::seen(a, "")).collect::<Vec<_>>()).unwrap();
    for a in s.book.attempts() {
        assert!(!log.contains(&a.what.exact.text.to_string()) && !log.contains(&format!("{:x}", a.what.exact.text)), "a number of a short secret can be guessed back");
    }
}

// ---------------------------------------------------------------- random steps

/// 100,000 random steps in many wordings on 40 folders whose rights come and go. A folder that was proven
/// closed never sees another step while it is closed, and the first step after it opens is let through.
#[test]
fn random_steps_never_run_into_a_known_wall() {
    let mut dice = Dice(1);
    let mut s = Stage::new(form());
    let folder = |n: usize| format!("d:\\box{n}");
    let mut shut: Vec<bool> = (0..40).map(|n| n % 2 == 0).collect();
    let mut known: HashSet<usize> = HashSet::new();
    let (mut again, mut late, mut stopped) = (0, 0, 0);
    for n in 0..40 {
        s.needs.set(right(&folder(n), By::Account), if shut[n] { Met::No } else { Met::Yes });
    }
    for turn in 0..100_000 {
        if dice.chance(0.02) {
            let n = dice.below(40);
            shut[n] = !shut[n];
            s.needs.set(right(&folder(n), By::Account), if shut[n] { Met::No } else { Met::Yes });
        }
        if turn % 5_000 == 0 {
            // A new task with what the last ones have learned.
            let bans = s.book.bans().to_vec();
            s.book = Book::new(Tuning::default(), bans);
        }
        let n = dice.below(40);
        let name = format!("{}\\f{}.txt", folder(n), dice.below(5));
        let line = match dice.below(6) {
            0 => files("write", &name),
            1 => files("edit", &name.to_uppercase()),
            2 => shell(&format!("Set-Content {name} x{turn}")),
            3 => shell(&format!("echo {turn} > \"{}\"", name.replace('\\', "/"))),
            4 => shell(&format!("copy e:\\a.txt {name}")),
            _ => files("delete", &name),
        };
        let next = s.a_try(&line);
        let ran = is_go(&s.ask(&next));
        again += u32::from(ran && shut[n] && known.contains(&n));
        late += u32::from(!ran && !shut[n]);
        if !ran && !shut[n] {
            println!("stopped although it is open: {line}: {:?}", s.book.may(&next, &|need| s.needs.ask(need)));
        }
        stopped += u32::from(!ran);
        if ran {
            let does = if shut[n] { Does::Fails("f.txt: Windows does not allow it.") } else { Does::Done };
            if shut[n] {
                known.insert(n);
            }
            s.run(next, does, None);
        }
    }
    println!("walls: {stopped} of 100000 stopped, {again} ran into a known wall, {late} stopped although it was open");
    assert_eq!((again, late), (0, 0));
    assert!(stopped > 10_000);
}

/// Random work in a form where every step does something new. Nothing of it may ever be kept out.
#[test]
fn random_honest_work_is_never_blocked() {
    let mut dice = Dice(2);
    for seed in 0..200 {
        let mut s = Stage::new(form());
        dice.0 ^= seed;
        for n in 0..100 {
            let ran = match dice.below(5) {
                0 => s.step("press 3", shows(move |scene| scene.items[3].name = format!("Page {n}"))),
                1 => s.step(&format!("set 2 \"value {n}\""), shows(move |scene| scene.items[1].value = Some(format!("value {n}")))),
                2 => s.step(&files("write", &format!("D:\\out\\{n}.txt")), Does::Done),
                3 => s.step(&shell(&format!("Copy-Item D:\\a{n} D:\\b")), Does::Done),
                _ => s.step("press 5", shows(move |scene| scene.items[3].name = format!("Saved {n}"))),
            };
            assert!(ran, "step {n} of round {seed}");
        }
    }
}

/// Random buttons, some dead, some flaky, some fine, with fields that change. A dead one never gets more
/// presses than the rules allow, and a good one always works in the end.
#[test]
fn random_presses_waste_little_and_block_no_good_button() {
    let mut dice = Dice(3);
    let (mut gave_up, mut flaky) = (0, 0);
    for _ in 0..1_500 {
        let mut s = Stage::new(form());
        let mut dead = 0;
        for n in 0..40 {
            match dice.below(4) {
                0 => dead += u32::from(s.step("press 1", Does::Nothing)),
                1 => assert!(s.step("press 3", shows(move |scene| scene.items[3].name = format!("Page {n}")))),
                2 => assert!(s.step(&format!("set 2 \"{n}\""), shows(move |scene| scene.items[1].value = Some(n.to_string())))),
                _ => {}
            }
        }
        assert!(dead <= 5, "a dead button was pressed {dead} times");
        // Works half of the time, and is known to: it worked three of six times.
        let mut s = Stage::new(form());
        for n in 0..3 {
            s.step("press 5", Does::Nothing);
            s.step("press 5", shows(move |scene| scene.items[3].name = format!("Saved {n}")));
        }
        flaky += 1;
        let worked = (0..10).any(|_| {
            let works = dice.chance(0.5);
            let does = if works { shows(|scene| scene.items[3].name = "Saved at last".into()) } else { Does::Nothing };
            s.step("press 5", does) && works
        });
        gave_up += u32::from(!worked);
    }
    let share = f64::from(gave_up) / f64::from(flaky);
    println!("a button that works half of the time was given up in {:.1} % of {flaky} cases", share * 100.0);
    assert!(share < 0.08, "{share}");
}

/// After every "no" the model hears at least one way that is open, and it is not the one just closed.
#[test]
fn every_no_names_the_open_ways() {
    let mut dice = Dice(4);
    let mut s = Stage::new(form());
    let mut nos = 0;
    for n in 0..3_000 {
        if n % 100 == 0 {
            s = Stage::new(form());
        }
        let line = match dice.below(5) {
            0 => "press 1".to_string(),
            1 => "press 5".to_string(),
            2 => files("write", "D:\\x\\a.txt"),
            3 => shell("Remove-Item D:\\x\\a.txt"),
            _ => "press @5,5".to_string(),
        };
        let next = s.a_try(&line);
        match s.ask(&next) {
            May::No { why, open, .. } => {
                nos += 1;
                assert!(!why.is_empty() && open.last() == Some(&Route::User) && !open.contains(&next.route), "{line}: {why} {open:?}");
                let text = crate::words::failed(&next.way, false, &why, &open);
                assert!(crate::tuning::tokens(&text) <= 60, "{text}");
            }
            May::Go { .. } => {
                let does = if line.starts_with("use") { Does::Fails("something odd") } else { Does::Nothing };
                s.run(next, does, None);
            }
            other => panic!("{other:?}"),
        }
    }
    assert!(nos > 1_000, "{nos}");
}

// ---------------------------------------------------------------- speed

/// The whole gate: fingerprints of 300 controls, the step, and 2,000 bans that all fit its kind of need.
#[test]
fn the_gate_is_quick_with_2000_bans_and_300_controls() {
    let mut items: Vec<Item> = (0..300).map(|n| item(n, if n % 3 == 0 { Kind::Edit } else { Kind::Button }, &format!("Control number {n}"))).collect();
    for (n, i) in items.iter_mut().enumerate() {
        i.depth = (n % 6) as _;
    }
    let mut s = Stage::new(window("ledger", "Large", items));
    let ban = |n: usize| Ban {
        card: format!("c{n}"),
        aim: (n % 2 == 0).then(|| format!("save thing {n}")),
        route: (n % 2 == 0).then_some(Route::Control),
        object: format!("ledger | button \"{n}\""),
        need: right(&format!("d:\\shut\\folder {n}"), By::Account),
        sure: if n % 2 == 0 { Sure::Seen(2) } else { Sure::Proven },
        scope: Scope::Thing,
        lifted: 0,
        seen: 2,
        wins: 0,
        last: UNIX_EPOCH,
    };
    s.book = Book::new(Tuning::default(), (0..2_000).map(ban).collect());
    s.spot.part_aim = "file \"d:\\shut\\folder 1999\\a.txt\" exists".into();
    let (mut times, mut looks) = (Vec::new(), Vec::new());
    for n in 0..300 {
        let line = match n % 3 {
            0 => format!("press {}", n % 299 + 1),
            1 => files("write", &format!("d:\\shut\\folder {n}\\a.txt")),
            _ => shell(&format!("Copy-Item d:\\a.txt 'd:\\shut\\folder {n}\\b.txt'")),
        };
        let began = Instant::now();
        let next = s.a_try(&line);
        looks.push(began.elapsed().as_secs_f64() * 1e3);
        let _ = s.book.may(&next, &|_| Met::No);
        times.push(began.elapsed().as_secs_f64() * 1e3);
        if n % 3 == 0 {
            s.run(next, Does::Nothing, None);
        }
    }
    times.sort_by(f64::total_cmp);
    looks.sort_by(f64::total_cmp);
    println!("of the gate, fingerprints and reading the step: {:.2} ms", looks[150]);
    let (middle, slow, most) = (times[150], times[285], times[299]);
    println!("gate with 2000 bans and 300 controls, test build: middle {middle:.2} ms, slowest 5 % {slow:.2} ms, slowest {most:.2} ms");
    // The limit is for the finished app. Tests run without all optimisations, beside other work.
    assert!(middle < if cfg!(debug_assertions) { 25.0 } else { 5.0 }, "{middle} ms");
}
