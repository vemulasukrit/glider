//! Old Windows controls: read, pressed, filled, scrolled and picked, all without the
//! mouse. What happened is taken from the window's own word, not from Glider's.

use std::time::{Duration, Instant};

use glider_core::{Act, Area, Blocked, Button, Hands, How, Kind, Read, Stop, Target, WindowOp};

use crate::checks::{Check, checks};
use crate::kit::*;
use crate::stage::Place;
use crate::window::{NAME, NOTES, SECRET, TITLE};

pub fn list() -> Vec<Check> {
    checks!(Place::HiddenDesktop, None, [
        a_window_becomes_a_short_list,
        a_search_finds_what_is_scrolled_away,
        numbers_stay_and_survive_a_rebuilt_control,
        a_button_is_pressed_without_the_mouse,
        pointing_at_a_button_is_as_good_as_its_number,
        a_double_click_on_a_button_presses_it_twice,
        a_button_that_changed_its_words_is_not_pressed,
        what_cannot_be_pressed_says_why,
        a_click_that_cannot_arrive_is_not_claimed,
        a_dialog_is_noticed_read_and_answered,
        words_around_a_button_tell_what_it_would_do,
        switches_are_set_and_not_just_flipped,
        old_dropdowns_tell_their_program,
        an_open_dropdown_lists_every_option_once,
        lines_of_lists_are_picked_even_far_down,
        tabs_and_sliders_tell_their_program,
        text_goes_where_it_was_meant,
        a_password_box_is_left_alone,
        password_boxes_and_hidden_programs_are_private,
        scrolling_moves_the_right_part,
        places_are_where_the_controls_are,
        windows_are_put_away_and_closed,
        a_program_is_opened_only_once,
        a_hung_program_does_not_hang_glider,
        stop_ends_everything_at_once,
    ])
}

fn a_window_becomes_a_short_list() {
    let kit = Kit::start();
    let scene = kit.read();
    let window = scene.window.clone().expect("the window");
    assert_eq!((window.hwnd, window.title.as_str(), window.admin), (kit.host.hwnd, TITLE, false));
    assert!(!scene.thin && scene.others.iter().all(|w| w.hwnd != window.hwnd));
    for (kind, name) in [
        (Kind::Button, "Save"),
        (Kind::Button, "Greyed"),
        (Kind::Edit, "Full name"),
        (Kind::Edit, "Secret"),
        (Kind::Edit, "Notes"),
        (Kind::Check, "Send me news"),
        (Kind::Radio, "Small"),
        (Kind::Combo, "Country"),
        (Kind::Tab, "Calendar"),
        (Kind::Item, "Fruit 0"),
        (Kind::Slider, "Loudness"),
    ] {
        let item = find(&scene, kind, name);
        assert!(!item.area.is_empty() && window.area.contains(item.area.center()), "{item:?}");
        assert_eq!(item.enabled, name != "Greyed");
    }
    assert_eq!(find(&scene, Kind::Edit, "Notes").value.as_deref(), Some("First line"));
    // The labels became names, and nothing is there twice.
    assert!(!scene.items.iter().any(|i| i.kind == Kind::Text), "{}", scene.text(None));
    let mut ids: Vec<u32> = scene.items.iter().map(|i| i.id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), scene.items.len());
    // 60 fruits and 20 buttons are there, but only a few of them show.
    assert!(!scene.items.iter().any(|i| i.name == "Fruit 40") && (50..100).contains(&scene.more), "{} more", scene.more);
    let place = |name: &str| scene.items.iter().position(|i| i.name == name);
    assert!(place("Save") < place("Full name") && place("Full name") < place("Send me news"), "reading order");
}

fn a_search_finds_what_is_scrolled_away() {
    let kit = Kit::start();
    let look = |find: &str, limit: usize| {
        kit.hands.read(&Read { window: Some(TITLE.into()), find: Some(find.into()), limit }).expect("the window can be read")
    };
    let deep = look("deep 17", 0);
    assert_eq!(deep.items.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), ["Deep 17"]);
    assert!(kit.press(&deep.items[0]).ok);
    kit.host.says("pressed Deep 17");
    let few = look("fruit", 5);
    assert_eq!(few.items.len(), 5);
    assert!(few.more >= 50, "{} more", few.more);
    assert!(look("zebra", 0).items.is_empty());
}

fn numbers_stay_and_survive_a_rebuilt_control() {
    let kit = Kit::start();
    let (first, second) = (kit.read(), kit.read());
    let ids = |s: &glider_core::Scene| s.items.iter().map(|i| (i.id, i.name.clone())).collect::<Vec<_>>();
    assert_eq!(ids(&first), ids(&second));
    let save = find(&first, Kind::Button, "Save");
    kit.host.order("rebuild");
    kit.host.says("rebuilt");
    assert!(kit.press(&save).ok);
    kit.host.says("pressed Save");
    assert_eq!(kit.item(Kind::Button, "Save").id, save.id, "the new button took the number over");
}

fn a_button_is_pressed_without_the_mouse() {
    let kit = Kit::start();
    let save = kit.item(Kind::Button, "Save");
    let done = kit.press(&save);
    assert_eq!((done.ok, done.how, done.note.as_str()), (true, How::Direct, "pressed button \"Save\""));
    kit.host.says("pressed Save");
    kit.host.stays_quiet();
    // The same button again and again is fine. An old one shows for a moment that it is
    // pressed, and its program answers nobody meanwhile, so for the time that has to be over.
    let took = five_times(
        || assert_eq!(kit.press(&save).how, How::Direct),
        || {
            kit.host.says("pressed Save");
            kit.host.stays_quiet();
        },
    );
    println!("  five presses took {took:?} ms");
    for _ in 0..3 {
        assert_eq!(kit.press(&save).how, How::Direct);
    }
    for _ in 0..3 {
        kit.host.says("pressed Save");
    }
    kit.host.stays_quiet();
}

fn pointing_at_a_button_is_as_good_as_its_number() {
    let kit = Kit::start();
    let save = kit.item(Kind::Button, "Save");
    let done = kit.does(Act::press(Target::At(save.area.center())));
    assert_eq!((done.how, done.note.as_str()), (How::Direct, "pressed button \"Save\""));
    kit.host.says("pressed Save");
    // The very same click once more means that the first one did nothing, so now it is a real one.
    let again = kit.does(Act::press(Target::At(save.area.center())));
    assert_eq!(again.how, How::Message);
    kit.host.says("pressed Save");
    kit.host.stays_quiet();
}

fn a_double_click_on_a_button_presses_it_twice() {
    let kit = Kit::start();
    let save = kit.item(Kind::Button, "Save");
    kit.does(Act::Press { on: Target::Id(save.id), button: Button::Left, times: 2, hold: vec![] });
    kit.host.says("pressed Save");
    kit.host.says("pressed Save");
    kit.host.stays_quiet();
}

fn a_button_that_changed_its_words_is_not_pressed() {
    let kit = Kit::start();
    let play = kit.item(Kind::Button, "Play");
    assert!(kit.press(&play).ok);
    kit.host.says("playing");
    let refused = kit.press(&play);
    assert_eq!((refused.ok, refused.blocked), (false, Some(Blocked::Gone)), "{refused:?}");
    assert!(refused.note.contains("Pause"), "{refused:?}");
    kit.host.stays_quiet();
    // After reading again it is the same button with its new words.
    let pause = kit.item(Kind::Button, "Pause");
    assert_eq!(pause.id, play.id);
    assert!(kit.press(&pause).ok);
    kit.host.says("paused");
}

fn what_cannot_be_pressed_says_why() {
    let kit = Kit::start();
    let grey = kit.item(Kind::Button, "Greyed");
    kit.refuses(Act::press(Target::Id(grey.id)), "greyed out");
    let missing = kit.refuses(Act::press(Target::Id(9999)), "there is no control [9999]");
    assert_eq!(missing.blocked, Some(Blocked::Gone));
    let vanish = kit.item(Kind::Button, "Vanish");
    assert!(kit.press(&vanish).ok);
    kit.host.says("pressed Vanish");
    let gone = kit.press(&vanish);
    assert_eq!((gone.ok, gone.blocked), (false, Some(Blocked::Gone)), "{gone:?}");
}

fn a_click_that_cannot_arrive_is_not_claimed() {
    let kit = Kit::start();
    // The paper only understands a real pen or mouse, and none of them gets to this desktop.
    let spot = kit.host.paper().center();
    kit.refuses(Act::press(Target::At(spot)), "another Windows desktop");
    kit.refuses(Act::Type { text: "a".into(), on: Some(Target::At(spot)), replace: false, enter: false }, "");
    kit.host.stays_quiet();
}

fn a_dialog_is_noticed_read_and_answered() {
    let kit = Kit::start();
    let scene = kit.read();
    let started = Instant::now();
    let done = kit.press(&find(&scene, Kind::Button, "Ask something"));
    assert!(done.ok && started.elapsed() < Duration::from_secs(2), "{done:?} after {:?}", started.elapsed());
    kit.host.says("asking");
    // The window behind is switched off, and that is what has to be said.
    kit.refuses(Act::press(Target::Id(find(&scene, Kind::Button, "Save").id)), "Delete everything?");
    // Asking for the window gives the question it waits for.
    let question = kit.read();
    assert_eq!(question.window.as_ref().map(|w| w.title.as_str()), Some("Delete everything?"));
    let cancel = find(&question, Kind::Button, "Cancel");
    assert!(kit.press(&cancel).ok);
    kit.host.says("cancelled");
    kit.host.says("answered");
    assert_eq!(kit.read().window.map(|w| w.title), Some(TITLE.into()));
}

fn words_around_a_button_tell_what_it_would_do() {
    let kit = Kit::start();
    let save = kit.item(Kind::Button, "Save");
    let words = kit.hands.describe(Target::Id(save.id)).expect("words");
    let lines: Vec<&str> = words.lines().collect();
    assert_eq!(lines.first(), Some(&"button \"Save\""));
    assert_eq!(lines.last(), Some(&TITLE));
    let ask = kit.item(Kind::Button, "Ask something");
    assert!(kit.press(&ask).ok);
    kit.host.says("asking");
    let delete = find(&kit.read(), Kind::Button, "Delete");
    for target in [Target::Id(delete.id), Target::At(delete.area.center())] {
        let words = kit.hands.describe(target).expect("words");
        assert_eq!(words, "button \"Delete\"\nThis removes 3 files for good.\nDelete everything?");
    }
    // The name of a field is its label, and what is in it is nobody's business here.
    assert_eq!(kit.hands.describe(Target::Id(9999)), None);
}

fn switches_are_set_and_not_just_flipped() {
    let kit = Kit::start();
    let scene = kit.read();
    let news = find(&scene, Kind::Check, "Send me news");
    assert_eq!(news.on, Some(false));
    assert!(kit.does(switch(&news, Some(true))).note.contains("is on now"));
    kit.host.says("news on");
    assert!(kit.does(switch(&news, Some(true))).note.contains("is on already"));
    kit.host.stays_quiet();
    kit.does(switch(&news, None));
    kit.host.says("news off");
    let (small, large) = (find(&scene, Kind::Radio, "Small"), find(&scene, Kind::Radio, "Large"));
    kit.does(switch(&large, Some(true)));
    kit.host.says("size Large");
    kit.refuses(switch(&large, Some(false)), "only goes off when another one is chosen");
    assert!(kit.press(&small).ok);
    kit.host.says("size Small");
    let now = kit.read();
    assert_eq!((find(&now, Kind::Radio, "Small").on, find(&now, Kind::Radio, "Large").on), (Some(true), Some(false)));
}

fn old_dropdowns_tell_their_program() {
    let kit = Kit::start();
    let country = kit.item(Kind::Combo, "Country");
    let done = kit.does(choose(&country, "india"));
    assert_eq!(done.how, How::Message, "{done:?}");
    kit.host.says("country India");
    assert_eq!(kit.item(Kind::Combo, "Country").value.as_deref(), Some("India"));
    kit.refuses(choose(&country, "United"), "\"United Kingdom\", \"United States\"");
    kit.refuses(choose(&country, "Atlantis"), "\"Brazil\", \"Canada\"");
    // Typing into a dropdown that cannot be typed into picks as well.
    kit.does(type_into(&country, "Norway"));
    kit.host.says("country Norway");
    kit.host.stays_quiet();
    // This one can be typed into.
    let city = kit.item(Kind::Combo, "City");
    kit.does(choose(&city, "Delhi"));
    kit.host.says("city Delhi");
    kit.does(write_over(&city, "Mumbai"));
    kit.host.says("city typed Mumbai");
    assert_eq!(kit.item(Kind::Combo, "City").value.as_deref(), Some("Mumbai"));
}

fn an_open_dropdown_lists_every_option_once() {
    let kit = Kit::start();
    let country = kit.item(Kind::Combo, "Country");
    let done = kit.press(&country);
    assert!(done.ok, "{done:?}");
    std::thread::sleep(Duration::from_millis(300));
    let scene = kit.read();
    let brazil = scene.items.iter().filter(|i| i.name == "Brazil").count();
    assert_eq!(brazil, 1, "{}", scene.text(None));
    let canada = scene.items.iter().find(|i| i.name == "Canada").expect("an option");
    assert!(kit.press(canada).ok);
    kit.host.says("country Canada");
}

fn lines_of_lists_are_picked_even_far_down() {
    let kit = Kit::start();
    let scene = kit.read();
    let done = kit.press(&find(&scene, Kind::Item, "Fruit 2"));
    assert!(done.ok && done.how == How::Message, "{done:?}");
    kit.host.says("fruit Fruit 2");
    let list = find(&scene, Kind::List, "Fruit");
    kit.does(choose(&list, "Fruit 47"));
    kit.host.says("fruit Fruit 47");
    kit.refuses(choose(&list, "Fruit 99"), "there is no option \"Fruit 99\"");
}

fn tabs_and_sliders_tell_their_program() {
    let kit = Kit::start();
    let scene = kit.read();
    assert!(kit.press(&find(&scene, Kind::Tab, "Calendar")).ok);
    kit.host.says("tab 1");
    kit.does(choose(&find(&scene, Kind::Tab, "Mail"), "Mail"));
    kit.host.says("tab 0");
    let loudness = find(&scene, Kind::Slider, "Loudness");
    let done = kit.does(type_into(&loudness, "40"));
    assert_eq!(done.how, How::Direct);
    kit.host.says("loudness 40");
    kit.refuses(type_into(&loudness, "very loud"), "did not take the text");
}

fn text_goes_where_it_was_meant() {
    let kit = Kit::start();
    let scene = kit.read();
    let (name, notes) = (find(&scene, Kind::Edit, "Full name"), find(&scene, Kind::Edit, "Notes"));
    let done = kit.does(type_into(&name, "Zoë 😀 Müller"));
    assert_eq!(done.how, How::Message);
    assert_eq!(kit.host.text_in(NAME), "Zoë 😀 Müller");
    kit.does(type_into(&name, " Jr."));
    assert_eq!(kit.host.text_in(NAME), "Zoë 😀 Müller Jr.", "added at the end");
    kit.does(write_over(&name, "Ann"));
    assert_eq!(kit.host.text_in(NAME), "Ann");
    kit.does(write_over(&name, ""));
    assert_eq!(kit.host.text_in(NAME), "");
    // Lines and long texts, still without the clipboard.
    let long = format!("Dear all,\n\n{}\nBye", "word ".repeat(60).trim_end());
    kit.does(write_over(&notes, &long));
    assert_eq!(kit.host.text_in(NOTES), long);
    // The label next to a field means the field.
    let label = glider_core::Point::new(name.area.x - 40, name.area.center().y);
    let by_spot = kit.act(Act::Type { text: "Bo".into(), on: Some(Target::At(name.area.center())), replace: true, enter: false });
    assert!(by_spot.ok, "{by_spot:?}");
    assert_eq!(kit.host.text_in(NAME), "Bo");
    let on_label = kit.act(Act::Type { text: "x".into(), on: Some(Target::At(label)), replace: false, enter: false });
    assert!(!on_label.ok || kit.host.text_in(NAME) == "Box", "{on_label:?}");
    kit.refuses(type_into(&find(&scene, Kind::Button, "Save"), "text"), "is not a text field");
}

fn a_password_box_is_left_alone() {
    let kit = Kit::start();
    let scene = kit.read();
    let secret = find(&scene, Kind::Edit, "Secret");
    assert!(secret.password && secret.value.is_none());
    assert!(!scene.text(None).contains("hunter2") && !format!("{scene:?}").contains("hunter2"));
    for act in [type_into(&secret, "x"), write_over(&secret, "x"), Act::Type { text: "x".into(), on: Some(Target::At(secret.area.center())), replace: true, enter: false }] {
        let done = kit.act(act);
        assert_eq!((done.ok, done.blocked), (false, Some(Blocked::Password)), "{done:?}");
    }
    assert_eq!(kit.host.text_in(SECRET), "hunter2");
    assert!(!kit.hands.describe(Target::Id(secret.id)).expect("words").contains("hunter2"));
}

fn password_boxes_and_hidden_programs_are_private() {
    let kit = Kit::start();
    let secret = kit.item(Kind::Edit, "Secret");
    let areas = kit.hands.private_areas();
    assert!(areas.contains(&secret.area), "{areas:?} without {:?}", secret.area);
    assert_eq!(kit.hands.private_areas(), areas, "the same screen gives the same answer");
    let window = kit.read().window.expect("the window");
    // The same program, but now the user keeps it hidden.
    let shy = start_hands(&[&format!("{}.EXE", window.app)]);
    assert_eq!(shy.private_areas(), [window.area]);
    assert!(shy.windows().iter().all(|w| w.app != window.app));
    let refused = shy.read(&Read { window: Some(TITLE.into()), ..Read::default() });
    assert!(refused.is_err());
    let blind = shy.act(&Act::press(Target::At(secret.area.center())), &Stop::new());
    assert!(!blind.ok && blind.note.contains("hidden"), "{blind:?}");
    assert_eq!(shy.describe(Target::At(secret.area.center())), None);
    assert!(!shy.window(TITLE, WindowOp::Close).ok);
    kit.host.stays_quiet();
}

fn scrolling_moves_the_right_part() {
    let kit = Kit::start();
    let deep = kit.item(Kind::Button, "Deep 1");
    let done = kit.does(scroll(Some(Target::Id(deep.id)), 2));
    assert_ne!(done.how, How::Mouse, "{done:?}");
    let place: i32 = kit.host.says("scrolled to ").parse().expect("a number");
    assert!(place > 0);
    let fruit = kit.item(Kind::List, "Fruit");
    let moved = kit.does(scroll(Some(Target::Id(fruit.id)), 3));
    assert_eq!(moved.how, How::Direct, "{moved:?}");
    assert!(!kit.read().items.iter().any(|i| i.name == "Fruit 0"), "the list moved");
    kit.does(scroll(Some(Target::Id(fruit.id)), 100));
    let end = kit.does(scroll(Some(Target::Id(fruit.id)), 1));
    assert!(end.note.contains("at the end already"), "{end:?}");
    kit.does(scroll(Some(Target::Id(fruit.id)), -100));
    kit.item(Kind::Item, "Fruit 0");
}

fn places_are_where_the_controls_are() {
    let kit = Kit::start();
    let scene = kit.read();
    let save = find(&scene, Kind::Button, "Save");
    assert_eq!(kit.hands.locate(Target::Id(save.id)), Some(save.area));
    assert_eq!(kit.hands.locate(Target::At(save.area.center())), Some(save.area));
    assert_eq!(kit.hands.locate(Target::Id(9999)), None);
    let first = find(&scene, Kind::Item, "Fruit 0");
    kit.does(scroll(Some(Target::Id(first.id)), 100));
    assert_eq!(kit.hands.locate(Target::Id(first.id)), None, "scrolled away");
    let vanish = find(&scene, Kind::Button, "Vanish");
    assert!(kit.press(&vanish).ok);
    kit.host.says("pressed Vanish");
    assert_eq!(kit.hands.locate(Target::Id(vanish.id)), None, "gone");
}

fn windows_are_put_away_and_closed() {
    let kit = Kit::start();
    let area = || kit.hands.windows().into_iter().find(|w| w.hwnd == kit.host.hwnd).expect("the window");
    let comes_back_to = |place: Area| (0..50).any(|_| area().area == place || { std::thread::sleep(Duration::from_millis(20)); false });
    let normal = area().area;
    let does = |op: WindowOp| {
        let done = kit.hands.window("glider test", op);
        assert!(done.ok, "{op:?}: {done:?}");
    };
    does(WindowOp::Minimize);
    assert!(area().minimized);
    // A minimized window can still be read and pressed.
    let save = kit.item(Kind::Button, "Save");
    assert!(kit.press(&save).ok);
    kit.host.says("pressed Save");
    does(WindowOp::Restore);
    assert!(!area().minimized && comes_back_to(normal), "{:?}, not {normal:?}", area());
    does(WindowOp::Maximize);
    assert!(area().area.w > normal.w);
    let full = area().area;
    // Minimized while it fills the screen, it fills it again, and then gets smaller.
    does(WindowOp::Minimize);
    does(WindowOp::Restore);
    assert!(comes_back_to(full), "{:?}, not {full:?}", area());
    does(WindowOp::Restore);
    assert!(comes_back_to(normal), "{:?}, not {normal:?}", area());
    does(WindowOp::Maximize);
    does(WindowOp::Minimize);
    // Nothing can be brought to the front on this hidden desktop, but the place is right.
    let halves = [WindowOp::LeftHalf, WindowOp::RightHalf].map(|op| {
        println!("  {:?}", kit.hands.window("glider test", op));
        area().area
    });
    let (left, right) = (halves[0], halves[1]);
    assert!((left.right() - right.x).abs() <= 24 && (left.w - right.w).abs() <= 24 && left.x < right.x, "{halves:?}");
    assert!((left.w * 2 - full.w).abs() <= 24 && (left.h - full.h).abs() <= 24, "{halves:?} of {full:?}");
    let unknown = kit.hands.window("no such window at all", WindowOp::Close);
    assert!(!unknown.ok && unknown.note.contains(TITLE), "{unknown:?}");
    does(WindowOp::Close);
    assert!(kit.hands.windows().iter().all(|w| w.hwnd != kit.host.hwnd));
    let closed = kit.press(&save);
    assert_eq!((closed.ok, closed.blocked), (false, Some(Blocked::Gone)), "{closed:?}");
}

/// Character Map is small, old and on every PC. Like everything that is started from a
/// hidden desktop, it stays there.
fn a_program_is_opened_only_once() {
    let hands = start_hands(&[]);
    let windows = || hands.windows().into_iter().filter(|w| w.app == "charmap").count();
    let started = Instant::now();
    let done = hands.open(r"C:\Windows\System32\charmap.exe");
    println!("  a program was opened in {} ms", started.elapsed().as_millis());
    assert!(done.ok && done.note.starts_with("opened \"charmap.exe\""), "{done:?}");
    let until = Instant::now() + Duration::from_secs(20);
    while windows() == 0 && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(windows(), 1);
    let started = Instant::now();
    let again = hands.open("charmap");
    println!("  it was found again by its name in {} ms", started.elapsed().as_millis());
    assert!(again.ok && again.note.contains("was open already"), "{again:?}");
    assert_eq!(windows(), 1, "no second copy");
    let closed = hands.window("charmap", WindowOp::Close);
    assert!(closed.ok, "{closed:?}");
    assert_eq!(windows(), 0);
}

fn a_hung_program_does_not_hang_glider() {
    let kit = Kit::start();
    let save = kit.item(Kind::Button, "Save");
    kit.host.order("hang 5000");
    std::thread::sleep(Duration::from_millis(100));
    // Another window can be read in the meantime.
    let other = Kit::start();
    let started = Instant::now();
    other.item(Kind::Button, "Save");
    assert!(started.elapsed() < Duration::from_millis(1500), "{:?}", started.elapsed());
    let started = Instant::now();
    let pressed = kit.press(&save);
    let took = started.elapsed();
    assert!(!pressed.ok && took < Duration::from_secs(3), "{pressed:?} after {took:?}");
    println!("  a press on a hung program was given up after {} ms: {}", took.as_millis(), pressed.note);
    kit.host.says("awake again");
    let started = Instant::now();
    kit.item(Kind::Button, "Save");
    println!("  it could be read again {} ms after it woke up", started.elapsed().as_millis());
    assert!(kit.press(&save).ok);
    kit.host.says("pressed Save");
}

fn stop_ends_everything_at_once() {
    let kit = Kit::start();
    let save = kit.item(Kind::Button, "Save");
    let stop = Stop::new();
    stop.cancel();
    let done = kit.hands.act(&Act::press(Target::Id(save.id)), &stop);
    assert_eq!(done.blocked, Some(Blocked::Stopped));
    kit.host.stays_quiet();
    kit.host.order("hang 3000");
    std::thread::sleep(Duration::from_millis(100));
    let stop = Stop::new();
    let later = stop.clone();
    let cancelled = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(400));
        later.cancel();
        Instant::now()
    });
    let done = kit.hands.act(&Act::press(Target::Id(save.id)), &stop);
    let late = cancelled.join().expect("the thread").elapsed();
    assert_eq!(done.blocked, Some(Blocked::Stopped), "{done:?}");
    println!("  a press on a hung program ended {} ms after stop", late.as_millis());
    assert!(late < Duration::from_millis(150), "{late:?}");
}
