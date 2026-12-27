//! Web pages, in a copy of Microsoft Edge of our own that nobody can see. The page
//! writes down what happened to it, and that is what counts.

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use glider_core::{Act, Blocked, Hands, How, Item, Kind, Outcome, Read, Scene, Stop, Target};
use glider_hands::DeskHands;

use crate::browser::Browser;
use crate::checks::{Check, checks};
use crate::game::{page_live_claude_on_a_page_that_nobody_knows, page_live_video_tasks, page_loop_on_a_page_that_nobody_knows, page_loop_plays_by_rules_that_only_the_model_knows, page_loop_steers_an_arm_by_what_it_sees};
use crate::steps::page_steps_are_quick_and_certain;
use crate::kit::*;
use crate::stage::Place;

const NEEDS_EDGE: Option<&str> = Some("starts a copy of Microsoft Edge that nobody can see");

pub fn list() -> Vec<Check> {
    checks!(Place::HiddenDesktop, NEEDS_EDGE, [
        page_becomes_a_short_list,
        page_buttons_are_pressed_without_the_mouse,
        page_buttons_go_with_their_rows,
        page_fields_hear_every_letter,
        page_chats_are_not_sent_by_accident,
        page_dropdowns_tell_their_page,
        page_switches_and_numbers_tell_their_page,
        page_dates_and_times_are_one_field,
        page_menus_open_and_close,
        page_parts_scroll_by_themselves,
        page_passwords_stay_private,
        page_with_a_thousand_controls_is_cut_honestly,
        page_mails_are_ticked_by_their_rows,
        page_hears_every_step_at_once,
        page_live_claude_on_a_page_that_nobody_knows,
        page_live_video_tasks,
        page_loop_on_a_page_that_nobody_knows,
        page_loop_plays_by_rules_that_only_the_model_knows,
        page_loop_steers_an_arm_by_what_it_sees,
        page_steps_are_quick_and_certain,
    ])
}

/// One browser for all checks, because starting it takes seconds.
struct Page {
    hands: DeskHands,
    browser: Mutex<Option<Browser>>,
    title: &'static str,
}

static SHARED: OnceLock<Page> = OnceLock::new();

pub fn close_browser() {
    if let Some(page) = SHARED.get() {
        page.browser.lock().expect("one check at a time").take();
    }
}

fn page() -> &'static Page {
    let start = || Page { hands: start_hands(&[]), browser: Mutex::new(Browser::start("")), title: "Glider test page" };
    let page = SHARED.get_or_init(start);
    page.wait_until_it_shows();
    page
}

impl Page {
    fn wait_until_it_shows(&self) {
        let started = Instant::now();
        let ready = || self.look("").is_some_and(|s| s.items.iter().any(|i| i.name == "Save"));
        while !ready() {
            assert!(started.elapsed() < Duration::from_secs(30), "the page never showed; is Edge installed?");
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn look(&self, find: &str) -> Option<Scene> {
        self.hands.read(&Read { window: Some(self.title.into()), find: Some(find.into()).filter(|f: &String| !f.is_empty()), limit: 0 }).ok()
    }

    fn read(&self) -> Scene {
        self.look("").expect("the page can be read")
    }

    #[track_caller]
    fn item(&self, kind: Kind, name: &str) -> Item {
        find(&self.read(), kind, name)
    }

    /// Does something that has to work without the user's mouse and keyboard.
    #[track_caller]
    fn does(&self, act: Act) -> Outcome {
        let done = self.hands.act(&act, &Stop::new());
        assert!(done.ok && matches!(done.how, How::Direct | How::Message), "{done:?}");
        done
    }

    #[track_caller]
    fn press(&self, kind: Kind, name: &str) -> Outcome {
        self.does(Act::press(Target::Id(self.item(kind, name).id)))
    }

    /// Waits until the page says that this happened to it.
    #[track_caller]
    fn says(&self, what: &str) {
        let until = Instant::now() + Duration::from_secs(5);
        let mut said = String::new();
        while Instant::now() < until {
            said = self.said();
            if said == what {
                return;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        panic!("the page never said \"{what}\", but {said:?}");
    }

    /// The line at the end of the page, where it writes down what happened last.
    fn said(&self) -> String {
        const START: &str = "What happened last:";
        let line = self.read().items.into_iter().find_map(|i| i.name.strip_prefix(START).map(|said| said.trim().to_owned()));
        line.unwrap_or_default()
    }
}

fn page_becomes_a_short_list() {
    let page = page();
    let started = Instant::now();
    let scene = page.read();
    println!("  read {} controls in {} ms, {} more, {} ms by its own count", scene.items.len(), started.elapsed().as_millis(), scene.more, scene.ms);
    for (kind, name) in [
        (Kind::Heading, "Orders"),
        (Kind::Link, "1 late order"),
        (Kind::Edit, "Email"),
        (Kind::Edit, "Password"),
        (Kind::Check, "Send me news"),
        (Kind::Radio, "Small"),
        (Kind::Combo, "Country"),
        (Kind::Button, "Save"),
        (Kind::Button, "Settings"),
        (Kind::Button, "Print this page"),
        (Kind::Button, "Div button"),
        (Kind::Button, "Open 12"),
        (Kind::Slider, "Loudness"),
        (Kind::Edit, "Message"),
    ] {
        find(&scene, kind, name);
    }
    assert_eq!(find(&scene, Kind::Edit, "Comments").value.as_deref(), Some("Old text"));
    let has = |name: &str| scene.items.iter().any(|i| i.name.contains(name));
    assert!(!has("Indonesia"), "the dropdown is closed");
    assert!(!scene.thin && scene.items.len() < 90, "{} items", scene.items.len());
    let again = page.read();
    let ids = |s: &Scene| s.items.iter().map(|i| i.id).collect::<Vec<_>>();
    assert_eq!(ids(&scene), ids(&again));
}

fn page_buttons_are_pressed_without_the_mouse() {
    let page = page();
    assert_eq!(page.press(Kind::Button, "Save").how, How::Direct);
    page.says("saved");
    page.press(Kind::Button, "Div button");
    page.says("div pressed");
    let words = page.read().items.into_iter().find(|i| i.name == "Clickable words").expect("the words");
    page.does(Act::press(Target::Id(words.id)));
    page.says("words pressed");
    let save = page.item(Kind::Button, "Save");
    page.does(Act::press(Target::At(save.area.center())));
    page.says("saved");
    let press = || assert!(page.does(Act::press(Target::Id(save.id))).ok);
    let took = five_times(press, || page.says("saved"));
    println!("  five presses took {took:?} ms");
}

/// From the order to the moment the page itself notices, by the clock of the PC that both use.
fn page_hears_every_step_at_once() {
    const START: &str = "The page heard it at:";
    let page = page();
    let now = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).expect("it is after 1970").as_millis() as i64;
    let heard = || page.read().items.into_iter().find_map(|i| i.name.strip_prefix(START).and_then(|t| t.trim().parse::<i64>().ok())).unwrap_or_default();
    let (save, news, email) = (page.item(Kind::Button, "Save"), page.item(Kind::Check, "Send me news"), page.item(Kind::Edit, "Email"));
    let mut slow = Vec::new();
    for (what, act) in [
        ("press a button", Box::new(|_| Act::press(Target::Id(save.id))) as Box<dyn Fn(usize) -> Act>),
        ("tick a box", Box::new(|n| switch(&news, Some(n % 2 == 0)))),
        ("fill in a field", Box::new(|n| write_over(&email, &format!("maya{n}@example.com")))),
    ] {
        let mut all: Vec<i64> = (0..15)
            .map(|n| {
                let act = act(n);
                let (before, from) = (heard(), now());
                page.does(act);
                let until = Instant::now() + Duration::from_secs(3);
                let mut at = heard();
                while at <= before && Instant::now() < until {
                    std::thread::sleep(Duration::from_millis(10));
                    at = heard();
                }
                assert!(at > before, "{what}: the page noticed nothing, {:?}", page.read().items.iter().map(|i| i.name.clone()).filter(|n| n.contains("heard") || n.contains("happened") || n.starts_with("17")).collect::<Vec<_>>());
                at - from
            })
            .collect();
        all.sort_unstable();
        println!("  {what}: the page noticed it after {} ms (middle of 15), {} ms at worst", all[7], all[14]);
        slow.extend((all[7] > 100).then_some(what));
    }
    let mut reads: Vec<u128> = (0..15).map(|_| { let t = Instant::now(); page.read(); t.elapsed().as_millis() }).collect();
    reads.sort_unstable();
    println!("  read the whole page again: {} ms (middle of 15), {} ms at worst", reads[7], reads[14]);
    assert!(slow.is_empty(), "too slow: {slow:?}");
}

/// Seven mails took six seconds, and Claude had to ask for a picture first, because nobody saw the boxes.
fn page_mails_are_ticked_by_their_rows() {
    let page = page();
    let mails = |s: Scene| s.items.into_iter().filter(|i| i.name.starts_with("unread, ")).collect::<Vec<_>>();
    let all = mails(page.read());
    println!("  {:?}", all.iter().map(|i| i.line(None)).collect::<Vec<_>>());
    assert_eq!(all.len(), 4, "one line for each mail");
    assert!(all.iter().all(|i| i.kind == Kind::Row && i.on == Some(false) && i.can.toggle));
    let started = Instant::now();
    all.iter().take(3).for_each(|mail| _ = page.does(switch(mail, Some(true))));
    println!("  three mails were ticked in {} ms", started.elapsed().as_millis());
    page.says("ticked Indeed");
    let on: Vec<_> = mails(page.read()).iter().map(|i| i.on).collect();
    assert_eq!(on, [Some(true), Some(true), Some(true), Some(false)]);
    page.does(switch(&all[0], Some(false)));
    page.says("unticked Cloudhost");
    page.does(Act::press(Target::Id(all[3].id)));
    page.says("opened Maya Lin");
}

fn page_buttons_go_with_their_rows() {
    let page = page();
    let scene = page.read();
    // The model has to see which file each of the buttons is for.
    find(&scene, Kind::Item, "Plan 2025.pdf");
    let removes: Vec<Item> = scene.items.into_iter().filter(|i| i.name == "Remove").collect();
    assert_eq!(removes.len(), 3);
    let remove = |n: usize| Act::press(Target::Id(removes[n].id));
    let started = Instant::now();
    let words = page.hands.describe(remove(1).target().expect("a target")).expect("words");
    println!("  the words around a button took {} ms", started.elapsed().as_millis());
    assert!(words.starts_with("button \"Remove\"\nPlan 2025.pdf\n"), "{words}");
    // Two out of one reading. After the first one the page puts the other files one row up,
    // so what was the second button removes the third file now.
    page.does(remove(0));
    std::thread::sleep(Duration::from_millis(300));
    page.does(remove(1));
    page.says("removed Plan 2025.pdf");
    let again = page.hands.act(&remove(0), &Stop::new());
    assert_eq!((again.ok, again.blocked), (false, Some(Blocked::Gone)), "{again:?}");
    assert_eq!(page.said(), "removed Plan 2025.pdf");
    assert_eq!(page.item(Kind::Button, "Remove").id, removes[2].id, "the last file keeps its number");
}

fn page_fields_hear_every_letter() {
    let page = page();
    page.does(type_into(&page.item(Kind::Edit, "Email"), "sam@example.com"));
    page.says("email is sam@example.com");
    page.does(write_over(&page.item(Kind::Edit, "Email"), "kim@example.com"));
    page.says("email is kim@example.com");
    page.does(type_into(&page.item(Kind::Edit, "Comments"), " and new"));
    page.says("comments are Old text and new");
    page.does(type_into(&page.item(Kind::Edit, "Message"), "Grüße 😀"));
    page.says("note is Grüße 😀");
    page.does(write_over(&page.item(Kind::Edit, "Message"), "Bye"));
    page.says("note is Bye");
    page.does(write_over(&page.item(Kind::Edit, "Email"), ""));
    page.says("email is");
}

fn page_chats_are_not_sent_by_accident() {
    let page = page();
    let chat = page.item(Kind::Edit, "Chat");
    // The clipboard is closed off here, so this cannot be pasted. It must not be typed either.
    let refused = page.hands.act(&type_into(&chat, "one\ntwo"), &Stop::new());
    assert!(!refused.ok, "{refused:?}");
    assert!(!page.said().starts_with("SENT"), "{}", page.said());
    page.does(type_into(&chat, "hello"));
    page.says("chat is hello");
    page.does(Act::Type { text: " there".into(), on: Some(Target::Id(chat.id)), replace: false, enter: true });
    page.says("SENT hello there");
}

fn page_dropdowns_tell_their_page() {
    let page = page();
    let country = page.item(Kind::Combo, "Country");
    page.does(choose(&country, "Indonesia"));
    page.says("country Indonesia");
    assert_eq!(page.item(Kind::Combo, "Country").value.as_deref(), Some("Indonesia"));
    page.does(type_into(&country, "India"));
    page.says("country India");
    let several = page.hands.act(&choose(&country, "United"), &Stop::new());
    assert!(!several.ok && several.note.contains("\"United Kingdom\", \"United States\""), "{several:?}");
    // One that a page made itself and that only opens when a pointer goes down on it.
    page.does(choose(&page.item(Kind::Combo, "Color"), "Green"));
    page.says("color Green");
}

fn page_switches_and_numbers_tell_their_page() {
    let page = page();
    let news = page.item(Kind::Check, "Send me news");
    page.does(switch(&news, Some(true)));
    page.says("news true");
    assert!(page.does(switch(&news, Some(true))).note.contains("is on already"));
    page.does(switch(&news, Some(false)));
    page.says("news false");
    page.does(type_into(&page.item(Kind::Slider, "Loudness"), "7"));
    page.says("loudness 7");
    page.does(type_into(&page.item(Kind::Spinner, "Count"), "12"));
    page.says("count 12");
}

fn page_dates_and_times_are_one_field() {
    let page = page();
    let parts = |page: &Page| page.read().items.iter().filter(|i| i.name.contains("Month")).count();
    assert_eq!(parts(page), 0, "the model gets one line, not one for each number");
    let day = page.item(Kind::Edit, "Delivery (date)");
    let started = Instant::now();
    let done = page.does(type_into(&day, "2026-12-24"));
    println!("  a date took {} ms", started.elapsed().as_millis());
    assert_eq!(done.how, How::Message);
    page.says("delivery 2026-12-24");
    assert_eq!(page.item(Kind::Edit, "Delivery (date)").value.as_deref(), Some("2026-12-24"));
    page.does(write_over(&day, "2027-01-02"));
    page.says("delivery 2027-01-02");
    let wrong = page.hands.act(&type_into(&day, "tomorrow"), &Stop::new());
    assert!(!wrong.ok && wrong.note.contains("written like 2026-12-24"), "{wrong:?}");
    page.does(write_over(&day, ""));
    page.says("delivery");
    assert_eq!(page.item(Kind::Edit, "Delivery (date)").value, None);
    let alarm = page.item(Kind::Edit, "Alarm (time)");
    page.does(type_into(&alarm, "7:05 pm"));
    page.says("alarm 19:05");
    page.does(type_into(&alarm, "00:30"));
    page.says("alarm 00:30");
    assert_eq!(page.item(Kind::Edit, "Alarm (time)").value.as_deref(), Some("00:30"));
}

fn page_menus_open_and_close() {
    let page = page();
    page.press(Kind::Button, "More");
    let until = Instant::now() + Duration::from_secs(3);
    while !page.read().items.iter().any(|i| i.kind == Kind::MenuItem) {
        assert!(Instant::now() < until, "the menu never opened");
    }
    page.press(Kind::MenuItem, "Rename");
    page.says("menu Rename");
}

fn page_parts_scroll_by_themselves() {
    let page = page();
    let line = page.read().items.into_iter().find(|i| i.name.starts_with("Line 1")).expect("a line of the list");
    let done = page.does(scroll(Some(Target::Id(line.id)), 3));
    assert!(done.note.contains("% of the way"), "{done:?}");
    assert!(!page.read().items.iter().any(|i| i.name == "Line 0"));
    page.does(scroll(Some(Target::Id(line.id)), 100));
    page.read().items.iter().find(|i| i.name.contains("Line 39")).expect("the last line");
}

fn page_passwords_stay_private() {
    let page = page();
    let password = page.item(Kind::Edit, "Password");
    assert!(password.password && password.value.is_none());
    let refused = page.hands.act(&write_over(&password, "x"), &Stop::new());
    assert_eq!(refused.blocked, Some(Blocked::Password));
    let started = Instant::now();
    let areas = page.hands.private_areas();
    println!("  private areas in {} ms", started.elapsed().as_millis());
    assert!(areas.contains(&password.area), "{areas:?} without {:?}", password.area);
    assert_eq!(page.hands.private_areas(), areas);
    assert!(!format!("{:?}", page.read()).contains("hunter2"));
}

fn page_with_a_thousand_controls_is_cut_honestly() {
    let long = Page { hands: start_hands(&[]), browser: Mutex::new(Browser::start("?links=400")), title: "Glider long page" };
    let started = Instant::now();
    long.wait_until_it_shows();
    println!("  it showed {} ms after the browser was started", started.elapsed().as_millis());
    let times: Vec<u32> = (0..5).map(|_| long.read().ms).collect();
    let scene = long.read();
    println!("  read {} controls of about {}, five times in {times:?} ms", scene.items.len(), scene.items.len() + scene.more);
    assert!(scene.items.len() <= 150 && scene.more > 200);
    let deep = long.look("Like 377").expect("the page can be read");
    assert_eq!(deep.items.first().map(|i| i.name.as_str()), Some("Like 377"));
    println!("  found one far down in {} ms", deep.ms);
}
