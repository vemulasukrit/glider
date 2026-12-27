//! The eyes on the real desktop. Ignored, because they need one: `cargo test -p glider-eyes -- --ignored`
//!
//! The tests show a small window that never takes the focus, and only check pixels inside of it.
//! No picture is kept.
//!
//! They compare exact colours, so they fail with "waited too long for: the window" while Windows
//! dims the screen behind one of its own dialogs. The eyes are right then: the screen is darker.

#[path = "../examples/window/mod.rs"]
mod window;

use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::Result;
use glider_core::{Area, Eyes, Look, LookAt, Point};
use windows::Win32::Foundation::RECT;

use crate::card::{Card, tests::pixels};
use crate::desk::World;
use crate::fake::Colour;
use crate::front::Windows;
use crate::gdi::Copier;
use crate::lock::lock;
use crate::port::{Fresh, Port, Trouble};
use crate::screens::Place;
use crate::tests::{colours, wait_for};
use crate::{EyesOptions, Memory, ScreenEyes, Way};
use window::Window;

const GREEN: Colour = [40, 200, 60];
const BLUE: Colour = [230, 90, 20];

/// One test at a time, because the windows are all in the same corner.
fn stage() -> (MutexGuard<'static, ()>, Window) {
    static STAGE: Mutex<()> = Mutex::new(());
    let turn = lock(&STAGE);
    let screens = crate::screens::list();
    let main = &screens.first().expect("a screen").screen;
    (turn, Window::show(Window::corner(main, 200, 100), GREEN).unwrap())
}

fn at(area: Area) -> Look {
    Look { at: LookAt::Area(area), max_w: 4000, max_h: 4000, sharp: true }
}

/// True once every pixel of the window has this colour.
fn shows(eyes: &ScreenEyes, window: &Window, colour: Colour) -> bool {
    colours(&eyes.look(&at(window.area)).unwrap()).iter().all(|c| *c == colour)
}

fn check_pictures(eyes: &ScreenEyes) {
    let (_turn, window) = stage();
    wait_for("the window", || shows(eyes, &window, GREEN));
    window.paint(BLUE);
    wait_for("the other colour", || shows(eyes, &window, BLUE));
    let hidden = Area::new(window.area.x + 10, window.area.y + 20, 50, 30);
    eyes.set_private(Arc::new(move || vec![hidden]));
    let picture = eyes.look(&at(window.area)).unwrap();
    for (n, colour) in colours(&picture).into_iter().enumerate() {
        let p = Point::new(window.area.x + n as i32 % window.area.w, window.area.y + n as i32 / window.area.w);
        assert_eq!(colour, if hidden.contains(p) { [0, 0, 0] } else { BLUE }, "at {p:?}");
    }
}

#[test]
#[ignore = "looks at the real desktop"]
fn sees_the_right_pixels() {
    let eyes = ScreenEyes::start(EyesOptions::default()).unwrap();
    check_pictures(&eyes);
    assert_eq!(eyes.sights()[0].way, Way::Duplication, "this needs a free place among the four that Windows allows");
}

#[test]
#[ignore = "looks at the real desktop"]
fn sees_the_same_when_copying_the_old_way() {
    let eyes = ScreenEyes::on(Box::new(OldWorld(Windows { ignore_pid: 0 })), EyesOptions::default()).unwrap();
    check_pictures(&eyes);
    assert!(matches!(eyes.sights()[0].way, Way::Copying(_)));
}

#[test]
#[ignore = "looks at the real desktop"]
fn does_not_see_windows_that_hide_from_capture() {
    let eyes = ScreenEyes::start(EyesOptions::default()).unwrap();
    let (_turn, window) = stage();
    wait_for("the window", || shows(&eyes, &window, GREEN));
    window.hide_from_capture().unwrap();
    wait_for("the window to vanish", || !colours(&eyes.look(&at(window.area)).unwrap()).contains(&GREEN));
}

#[test]
#[ignore = "looks at the real desktop"]
fn finds_exactly_the_window_that_changed() {
    let eyes = ScreenEyes::start(EyesOptions::default()).unwrap();
    let (_turn, window) = stage();
    wait_for("the window", || shows(&eyes, &window, GREEN));
    let mut memory = Memory::default();
    let ask = Look { max_w: 1176, max_h: 784, sharp: true, at: LookAt::Area(window.area) };
    eyes.look_again(&ask, &mut memory).unwrap();
    let part = Area::new(window.area.x + 16, window.area.y + 16, 24, 12);
    window.paint_part(Area::new(16, 16, 24, 12), BLUE);
    let mut change = eyes.look_again(&ask, &mut memory).unwrap();
    wait_for("the change", || {
        if change.areas.is_empty() {
            change = eyes.look_again(&ask, &mut memory).unwrap();
        }
        !change.areas.is_empty()
    });
    assert_eq!(change.areas, [part]);
    assert!(eyes.look_again(&ask, &mut memory).unwrap().areas.is_empty());
}

#[test]
#[ignore = "looks at the real desktop"]
fn is_not_still_while_something_moves() {
    let eyes = ScreenEyes::start(EyesOptions::default()).unwrap();
    let (_turn, window) = stage();
    let waiting = thread::spawn({
        let eyes = eyes.clone();
        move || eyes.settle(Duration::from_millis(400), Duration::from_millis(1200))
    });
    let start = Instant::now();
    for n in 0u32.. {
        window.paint([(n % 12 * 20) as u8, 0, 200]);
        thread::sleep(Duration::from_millis(30));
        if waiting.is_finished() {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(10));
    }
    assert!(!waiting.join().unwrap());
}

#[test]
#[ignore = "looks at the real desktop"]
fn glass_shows_what_is_behind_it() {
    let eyes = ScreenEyes::start(EyesOptions::default()).unwrap();
    let (_turn, window) = stage();
    let glass = eyes.backdrop(window.area.grow(-4), Arc::new(|| ())).unwrap();
    let factory = crate::card::factory().unwrap();
    let card = Card::new(&crate::card::adapter(&factory, glass.adapter()).unwrap()).unwrap();
    let mut open = glass.open(&card.device).unwrap();
    let mut all = |colour: Colour| {
        wait_for("the colour behind the glass", || {
            let seen = open.read(Duration::from_millis(500), |texture| pixels(&card, texture));
            match seen {
                Ok(seen) => seen.is_some_and(|p| p.iter().all(|c| *c == colour)),
                Err(_) => {
                    open = glass.open(&card.device).unwrap();
                    false
                }
            }
        });
    };
    all(GREEN);
    window.paint(BLUE);
    all(BLUE);
}

/// The real desktop, but as if Windows refused to duplicate it.
struct OldWorld(Windows);

impl World for OldWorld {
    fn places(&self) -> Vec<Place> {
        self.0.places()
    }
    fn port(&self, place: &Place) -> Box<dyn Port> {
        Box::new(OldPort { area: place.screen.area, open: None })
    }
    fn front(&self) -> Option<Area> {
        self.0.front()
    }
    fn pointer(&self) -> Option<Point> {
        self.0.pointer()
    }
    fn home(&self) -> Result<i64> {
        self.0.home()
    }
    fn card(&self, luid: i64) -> Result<Card> {
        self.0.card(luid)
    }
}

struct OldPort {
    area: Area,
    open: Option<(Card, Copier)>,
}

impl Port for OldPort {
    fn open(&mut self) -> Result<(), Trouble> {
        let card = Card::any()?;
        let copier = Copier::new(&card, self.area)?;
        self.open = Some((card, copier));
        Ok(())
    }
    fn close(&mut self) {
        self.open = None;
    }
    fn next(&mut self, _: Duration, want: &[RECT]) -> Result<Option<Fresh>, Trouble> {
        let (card, copier) = self.open.as_mut().ok_or(Trouble::Lost)?;
        copier.copy(card, want).map(Some)
    }
    fn catch_up(&self) -> Duration {
        Duration::ZERO
    }
    fn card(&self) -> Option<&Card> {
        self.open.as_ref().map(|(card, _)| card)
    }
    fn copying(&self) -> Option<&str> {
        Some("this is a test")
    }
}
