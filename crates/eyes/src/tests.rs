//! The eyes as a whole, looking at a pretend desktop.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use glider_core::{Area, Eyes, Look, LookAt, Picture, Stop};

use crate::backdrop::Changed;
use crate::card::tests::{pixels, soft_card};
use crate::fake::{Board, Colour, FakeDesk, FakeWorld};
use crate::hurry::Hurry;
use crate::lock::lock;
use crate::port::Trouble;
use crate::{Backdrop, Change, EyesOptions, Memory, ScreenEyes, Way};

const MAIN: Area = Area::new(0, 0, 320, 200);
/// Left of the main screen and a bit higher.
const LEFT: Area = Area::new(-300, -40, 300, 180);
const BLACK: Colour = [0, 0, 0];

fn eyes_on(desk: &Arc<FakeDesk>) -> ScreenEyes {
    eyes_with(desk, EyesOptions::default())
}

fn eyes_with(desk: &Arc<FakeDesk>, options: EyesOptions) -> ScreenEyes {
    ScreenEyes::on(Box::new(FakeWorld(desk.clone())), options).unwrap()
}

fn sharp(at: LookAt) -> Look {
    Look { at, max_w: 2000, max_h: 2000, sharp: true }
}

/// The colours of a lossless picture as [blue, green, red].
pub(crate) fn colours(p: &Picture) -> Vec<Colour> {
    assert_eq!(p.mime, "image/png");
    let mut reader = png::Decoder::new(std::io::Cursor::new(&p.bytes[..])).read_info().unwrap();
    let mut out = vec![0; reader.output_buffer_size().unwrap()];
    reader.next_frame(&mut out).unwrap();
    out.as_chunks::<3>().0.iter().map(|c| [c[2], c[1], c[0]]).collect()
}

pub(crate) fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(10), "waited too long for: {what}");
        thread::sleep(Duration::from_millis(2));
    }
}

/// Every pixel of a lossless 1:1 picture must be what the screens show there.
fn assert_shows(p: &Picture, boards: &[Arc<Board>], black: &[Area]) {
    let got = colours(p);
    assert_eq!((p.w as i32, p.h as i32), (p.covers.w, p.covers.h));
    for y in 0..p.covers.h {
        for x in 0..p.covers.w {
            let at = glider_core::Point::new(p.covers.x + x, p.covers.y + y);
            let board = boards.iter().find(|b| b.area.contains(at));
            let hidden = black.iter().any(|b| b.contains(at));
            let wanted = board.filter(|_| !hidden).map_or(BLACK, |b| b.colour(at.x, at.y));
            assert_eq!(got[(y * p.covers.w + x) as usize], wanted, "at {at:?}");
        }
    }
}

// Pictures

#[test]
fn pictures_show_the_right_pixels_also_left_of_the_main_screen() {
    let desk = FakeDesk::new([Board::new(MAIN), Board::new(LEFT)]);
    let eyes = eyes_on(&desk);
    let boards = [desk.board(0), desk.board(1)];
    // One on the left screen, one across both, one that hangs off every edge.
    for area in [Area::new(-250, -30, 60, 50), Area::new(-40, 20, 90, 70), Area::new(-1000, -1000, 5000, 5000)] {
        let p = eyes.look(&sharp(LookAt::Area(area))).unwrap();
        assert_eq!(p.covers, area.intersect(MAIN.union(LEFT)));
        assert_shows(&p, &boards, &[]);
    }
    let error = eyes.look(&sharp(LookAt::Area(Area::new(500, 0, 10, 10)))).unwrap_err();
    assert!(error.to_string().contains("on a screen"), "{error}");
    for strange in [Area::new(i32::MAX, i32::MIN, i32::MAX, i32::MAX), Area::new(5, 5, -7, 9)] {
        assert!(eyes.look(&sharp(LookAt::Area(strange))).is_err());
    }
}

#[test]
fn turned_screens_give_upright_pictures() {
    for turn in 1..4 {
        let desk = FakeDesk::new([Board::new(Area::new(0, 0, 200, 320)).turned(turn)]);
        let eyes = eyes_on(&desk);
        let board = desk.board(0);
        assert_shows(&eyes.look(&sharp(LookAt::Screen)).unwrap(), &[board.clone()], &[]);
        board.paint(Area::new(30, 50, 20, 40), [9, 8, 7]);
        assert_shows(&eyes.look(&sharp(LookAt::Screen)).unwrap(), &[board], &[]);
    }
}

#[test]
fn shrunk_pictures_keep_colours_in_their_places() {
    let desk = FakeDesk::new([Board::new(MAIN), Board::new(LEFT)]);
    let eyes = eyes_on(&desk);
    let red = Area::new(-200, 40, 60, 50);
    desk.board(1).draw(LEFT, |_, _| Some([200, 200, 200]));
    desk.board(1).paint(red, [0, 0, 255]);
    let p = eyes.look(&Look { at: LookAt::Area(LEFT), max_w: 140, max_h: 100, sharp: true }).unwrap();
    assert_eq!((p.w, p.h, p.covers), (140, 84, LEFT));
    let got = colours(&p);
    for y in 0..p.h {
        for x in 0..p.w {
            let at = p.to_desktop(x as f64, y as f64);
            let wanted = match (red.grow(6).contains(at), red.grow(-6).contains(at)) {
                (_, true) => [0, 0, 255],
                (false, _) => [200, 200, 200],
                _ => continue, // the edge itself may be blurred
            };
            assert_eq!(got[(y * p.w + x) as usize], wanted, "at {at:?}");
        }
    }
    let small = eyes.look(&Look { at: LookAt::Area(LEFT), max_w: 140, max_h: 100, sharp: false }).unwrap();
    assert_eq!((small.mime, small.print), ("image/jpeg", p.print), "the same pixels, only packed differently");
}

#[test]
fn looks_at_the_screen_of_the_front_window() {
    let desk = FakeDesk::new([Board::new(MAIN), Board::new(LEFT)]);
    let eyes = eyes_on(&desk);
    let covers = |at| eyes.look(&sharp(at)).unwrap().covers;
    assert_eq!((covers(LookAt::Screen), covers(LookAt::Front)), (MAIN, MAIN), "nothing in front");
    *lock(&desk.front) = Some(Area::new(-120, 10, 150, 60));
    assert_eq!(covers(LookAt::Screen), LEFT, "most of the window is there");
    assert_eq!(covers(LookAt::Front), Area::new(-120, 10, 150, 60));
    *lock(&desk.front) = Some(Area::new(250, 150, 400, 400));
    assert_eq!(covers(LookAt::Front), Area::new(250, 150, 70, 50), "only what is on a screen");
    *lock(&desk.front) = Some(Area::new(9000, 0, 10, 10));
    assert_eq!(covers(LookAt::Front), MAIN, "a window that is nowhere");
}

#[test]
fn fingerprints_change_only_with_the_pixels() {
    let desk = FakeDesk::new([Board::new(MAIN)]);
    let eyes = eyes_on(&desk);
    let look = || eyes.look(&Look::screen(160, 100)).unwrap().print;
    let first = look();
    desk.board(0).repaint(MAIN);
    assert_eq!(first, look());
    desk.board(0).paint(Area::new(100, 100, 8, 8), [255, 0, 255]);
    assert_ne!(first, look());
}

// Private areas

#[test]
fn private_areas_are_black_in_every_picture() {
    let desk = FakeDesk::new([Board::new(MAIN), Board::new(LEFT)]);
    let eyes = eyes_on(&desk);
    let private = vec![Area::new(-30, 10, 60, 40), Area::new(300, 190, 500, 500), Area::new(7, 7, 0, 5)];
    let list = private.clone();
    eyes.set_private(Arc::new(move || list.clone()));
    let p = eyes.look(&sharp(LookAt::Area(Area::new(-300, -40, 620, 240)))).unwrap();
    assert_shows(&p, &[desk.board(0), desk.board(1)], &private);

    // Shrunk, nothing of it may shine through at the edges.
    desk.board(0).draw(MAIN, |_, _| Some(BLACK));
    desk.board(0).paint(private[0], [255, 255, 255]);
    let p = eyes.look(&Look { at: LookAt::Area(MAIN), max_w: 111, max_h: 90, sharp: true }).unwrap();
    assert!(colours(&p).iter().all(|c| *c == BLACK));
}

#[test]
fn private_windows_that_move_are_covered_everywhere() {
    let desk = FakeDesk::new([Board::new(MAIN)]);
    let eyes = eyes_on(&desk);
    let board = desk.board(0);
    let calls = Arc::new(AtomicU32::new(0));
    let count = calls.clone();
    eyes.look(&Look::screen(100, 100)).unwrap();

    // A window that jumps every time somebody asks, and draws itself at the new place.
    eyes.set_private(Arc::new(move || {
        let n = count.fetch_add(1, Ordering::SeqCst) as i32;
        let area = Area::new(n * 40, 20, 40, 40);
        board.paint(area, [255, 255, 255]);
        vec![area]
    }));
    let p = eyes.look(&sharp(LookAt::Screen)).unwrap();
    assert!(calls.load(Ordering::SeqCst) >= 3);
    let white = colours(&p).iter().filter(|c| **c == [255, 255, 255]).count();
    assert_eq!(white, 0, "the window can be seen");
}

#[test]
fn private_areas_that_stay_cost_no_time() {
    let desk = FakeDesk::new([Board::new(MAIN)]);
    let eyes = eyes_on(&desk);
    eyes.set_private(Arc::new(|| vec![Area::new(10, 10, 50, 20)]));
    let start = Instant::now();
    eyes.look(&Look::screen(100, 100)).unwrap();
    assert!(start.elapsed() >= ms(20), "at first it may not be visible yet");
    wait_for("a look without a pause", || eyes.look_timed(&Look::screen(100, 100)).unwrap().1.wait < ms(15));
}

#[test]
fn asks_for_private_areas_once_when_nothing_moves() {
    let desk = FakeDesk::new([Board::new(MAIN)]);
    let eyes = eyes_on(&desk);
    let calls = Arc::new(AtomicU32::new(0));
    let count = calls.clone();
    eyes.set_private(Arc::new(move || {
        count.fetch_add(1, Ordering::SeqCst);
        Vec::new()
    }));
    let calls_for_a_look = || {
        let before = calls.load(Ordering::SeqCst);
        eyes.look(&Look::screen(100, 100)).unwrap();
        calls.load(Ordering::SeqCst) - before
    };
    assert_eq!(calls_for_a_look(), 2, "nothing is known about a screen that was asleep");
    // On a busy PC the thread of the screen may be late, and then asking twice is right.
    wait_for("a look that asks once", || calls_for_a_look() == 1);
}

// Only what changed

/// Pastes pictures in their original size onto what somebody knew before.
fn paste(known: &mut [Colour], all: Area, change: &Change) {
    for p in &change.pictures {
        assert_eq!((p.w as i32, p.h as i32), (p.covers.w, p.covers.h), "this test needs original sizes");
        for (n, colour) in colours(p).into_iter().enumerate() {
            let (x, y) = (p.covers.x - all.x + n as i32 % p.covers.w, p.covers.y - all.y + n as i32 / p.covers.w);
            known[(y * all.w + x) as usize] = colour;
        }
    }
}

#[test]
fn small_pictures_add_up_to_the_whole_screen() {
    let desk = FakeDesk::new([Board::new(Area::new(0, 0, 900, 600)), Board::new(Area::new(-700, -50, 700, 500))]);
    let eyes = eyes_on(&desk);
    let all = Area::new(-700, -50, 1600, 650);
    let ask = sharp(LookAt::Area(all));
    let (mut memory, mut known) = (Memory::default(), vec![BLACK; 1600 * 650]);
    let first = eyes.look_again(&ask, &mut memory).unwrap();
    assert!(first.whole && first.areas == [all]);
    paste(&mut known, all, &first);

    // Numbers that look random but are the same every time.
    let mut seed = 7u64;
    let mut random = |below: i32| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((seed >> 33) % below as u64) as i32
    };
    let (mut shown, mut steps) = (0, 0);
    for step in 0..25 {
        let mut painted = Vec::new();
        for _ in 0..random(5) {
            let side = |r: &mut dyn FnMut(i32) -> i32| if r(4) == 0 { 1 + r(300) } else { 1 + r(40) };
            let (w, h) = (side(&mut random), side(&mut random));
            let area = Area::new(random(1600) - 700, random(650) - 50, w, h);
            let colour = [random(256) as u8, random(256) as u8, step as u8];
            desk.board(0).paint(area, colour);
            desk.board(1).paint(area, colour);
            painted.push(area);
        }
        let change = eyes.look_again(&ask, &mut memory).unwrap();
        assert_eq!(change.whole, change.pictures.first().is_some_and(|p| p.covers == all));
        assert!(change.pictures.len() <= 3);
        paste(&mut known, all, &change);
        assert!(known == colours(&eyes.look(&ask).unwrap()), "step {step}: something new was not shown");
        for area in &change.areas {
            assert!(painted.iter().any(|p| !p.intersect(*area).is_empty()), "{area:?} did not change");
            assert!(change.pictures.iter().any(|p| p.covers.intersect(*area) == *area));
        }
        shown += change.pictures.iter().map(|p| p.w * p.h).sum::<u32>();
        steps += 1;
    }
    assert!(shown < steps * 1600 * 650 / 4, "only {shown} pixels instead of {}", steps * 1600 * 650);
}

#[test]
fn shrunk_small_pictures_look_like_the_place_they_cover() {
    let desk = FakeDesk::new([Board::new(Area::new(0, 0, 900, 600))]);
    let eyes = eyes_on(&desk);
    let ask = |at, max_w, max_h| Look { at, max_w, max_h, sharp: true };
    let mut memory = Memory::default();
    eyes.look_again(&ask(LookAt::Screen, 450, 300), &mut memory).unwrap();
    // Slowly changing colours, so that being off by one pixel is no difference but being elsewhere is.
    desk.board(0).draw(Area::new(300, 200, 400, 260), |x, y| Some([(x / 4) as u8, (y / 3) as u8, 90]));
    desk.board(0).wait_until_seen();
    let change = eyes.look_again(&ask(LookAt::Screen, 450, 300), &mut memory).unwrap();
    let p = &change.pictures[0];
    assert!(!change.whole && (p.w as i32) < p.covers.w, "{p:?}");
    let same = eyes.look(&ask(LookAt::Area(p.covers), p.w, p.h)).unwrap();
    assert_eq!(p.covers, same.covers);
    for (n, colour) in colours(p).iter().enumerate() {
        let at = p.to_desktop((n as u32 % p.w) as f64, (n as u32 / p.w) as f64);
        if Area::new(310, 210, 380, 240).contains(at) {
            let wanted = desk.board(0).colour(at.x, at.y);
            assert!(colour.iter().zip(wanted).all(|(a, b)| a.abs_diff(b) <= 2), "{colour:?} instead of {wanted:?} at {at:?}");
        }
    }
}

#[test]
fn nothing_new_costs_no_picture() {
    let desk = FakeDesk::new([Board::new(MAIN)]);
    let eyes = eyes_with(&desk, EyesOptions { linger: ms(50), ..EyesOptions::default() });
    let mut memory = Memory::default();
    eyes.look_again(&Look::screen(160, 100), &mut memory).unwrap();
    for _ in 0..2 {
        desk.board(0).repaint(MAIN);
        let change = eyes.look_again(&Look::screen(160, 100), &mut memory).unwrap();
        assert!(change.areas.is_empty() && change.pictures.is_empty() && !change.whole);
        wait_for("sleep", || eyes.sights()[0].way == Way::Asleep);
    }
    // What happened while nobody watched is still noticed.
    desk.board(0).paint(Area::new(100, 60, 30, 9), [1, 2, 3]);
    let change = eyes.look_again(&Look::screen(160, 100), &mut memory).unwrap();
    assert_eq!(change.areas, [Area::new(100, 60, 30, 9)]);

    memory.forget();
    assert!(eyes.look_again(&Look::screen(160, 100), &mut memory).unwrap().whole);
}

#[test]
fn another_place_or_device_is_shown_completely() {
    let desk = FakeDesk::new([Board::new(MAIN), Board::new(LEFT)]);
    let eyes = eyes_on(&desk);
    let mut memory = Memory::default();
    let mut look = || eyes.look_again(&Look { at: LookAt::Front, ..sharp(LookAt::Front) }, &mut memory).unwrap();
    assert!(look().whole);
    assert!(!look().whole);
    *lock(&desk.front) = Some(Area::new(-120, 10, 100, 60));
    let change = look();
    assert!(change.whole && change.areas == [Area::new(-120, 10, 100, 60)]);
    assert!(!look().whole);
    // The driver starts over: what was seen is lost with the old device.
    eyes.desk.lose_labs();
    let change = look();
    assert!(change.whole);
    assert_shows(&change.pictures[0], &[desk.board(1)], &[]);
    assert!(!look().whole);
}

#[test]
fn news_never_show_private_areas_but_what_was_behind_them() {
    let desk = FakeDesk::new([Board::new(MAIN)]);
    let eyes = eyes_on(&desk);
    let board = desk.board(0);
    let secret = Arc::new(Mutex::new(vec![Area::new(40, 40, 50, 30)]));
    let list = secret.clone();
    eyes.set_private(Arc::new(move || lock(&list).clone()));
    let (ask, mut memory) = (sharp(LookAt::Screen), Memory::default());
    eyes.look_again(&ask, &mut memory).unwrap();

    board.paint(Area::new(45, 45, 20, 20), [255, 255, 255]);
    let change = eyes.look_again(&ask, &mut memory).unwrap();
    assert!(change.areas.is_empty(), "even that something changed there is private");
    board.paint(Area::new(80, 60, 20, 20), [255, 255, 255]);
    let change = eyes.look_again(&ask, &mut memory).unwrap();
    assert_eq!(change.areas.len(), 1);
    assert_shows(&change.pictures[0], &[board.clone()], &lock(&secret));

    lock(&secret).clear();
    let change = eyes.look_again(&ask, &mut memory).unwrap();
    assert_eq!(change.areas, [Area::new(40, 40, 50, 30)]);
    assert_shows(&change.pictures[0], &[board], &[]);
}

#[test]
fn a_caret_is_shown_once_and_ignored_areas_later() {
    let desk = FakeDesk::new([Board::new(Area::new(0, 0, 900, 600))]);
    let eyes = eyes_on(&desk);
    let board = desk.board(0);
    let (caret, bar) = (Area::new(300, 200, 2, 18), Area::new(600, 500, 100, 50));
    let mut memory = Memory::default();
    let mut look = || eyes.look_again(&Look::screen(450, 300), &mut memory).unwrap().areas;
    look();
    let blink = |on: bool| board.paint(caret, if on { BLACK } else { [255, 255, 255] });
    blink(true);
    assert_eq!(look(), [caret]);
    for n in 0..4 {
        blink(n % 2 == 1);
        assert!(look().is_empty(), "blink {n}");
    }
    eyes.set_ignore(vec![bar]);
    board.paint(bar, [3, 3, 3]);
    assert!(look().is_empty());
    eyes.set_ignore(Vec::new());
    assert_eq!(look(), [bar], "it was never shown, so it still is news");
    assert!(look().is_empty());
}

#[test]
fn an_error_forgets_nothing() {
    let desk = FakeDesk::new([Board::new(MAIN)]);
    let eyes = eyes_with(&desk, EyesOptions { linger: ms(30), ..EyesOptions::default() });
    let mut memory = Memory::default();
    eyes.look_again(&Look::screen(160, 100), &mut memory).unwrap();
    wait_for("sleep", || eyes.sights()[0].way == Way::Asleep);
    desk.board(0).paint(Area::new(100, 60, 30, 9), [1, 2, 3]);
    desk.board(0).fail_to_open(&vec![Trouble::Secure; 6]);
    assert!(eyes.look_again(&Look::screen(160, 100), &mut memory).is_err());
    let mut areas = Vec::new();
    wait_for("the unlocked screen", || {
        eyes.look_again(&Look::screen(160, 100), &mut memory).map(|change| areas = change.areas).is_ok()
    });
    assert_eq!(areas, [Area::new(100, 60, 30, 9)]);
}

// Waking, sleeping and trouble

#[test]
fn sleeps_when_nobody_needs_it_and_wakes_up_with_fresh_pixels() {
    let desk = FakeDesk::new([Board::new(MAIN), Board::new(LEFT)]);
    let eyes = eyes_with(&desk, EyesOptions { linger: ms(600), ..EyesOptions::default() });
    let board = desk.board(0);
    assert!(!board.is_open() && eyes.sights().iter().all(|s| s.way == Way::Asleep));

    eyes.look(&Look::screen(100, 100)).unwrap();
    assert_eq!(board.times_opened(), 1);
    assert_eq!(desk.board(1).times_opened(), 0, "nobody looked at the other screen");
    wait_for("the screen to be closed", || !board.is_open());
    wait_for("sleep", || eyes.sights()[0].way == Way::Asleep);
    let looks = board.times_looked();
    board.paint(Area::new(10, 10, 100, 100), [1, 2, 3]);
    thread::sleep(Duration::from_millis(100));
    assert_eq!(board.times_looked(), looks, "asleep means asleep");

    assert_shows(&eyes.look(&sharp(LookAt::Screen)).unwrap(), &[board.clone()], &[]);
    assert_eq!(board.times_opened(), 2);
}

#[test]
fn getting_ready_opens_the_screen_in_front_and_nothing_else() {
    let desk = FakeDesk::new([Board::new(MAIN), Board::new(LEFT)]);
    let eyes = eyes_on(&desk);
    *lock(&desk.front) = Some(LEFT);
    eyes.get_ready();
    wait_for("the screen to be open", || eyes.sights()[1].way == Way::Duplication);
    assert_eq!(desk.board(0).times_opened(), 0);
    assert_shows(&eyes.look(&sharp(LookAt::Screen)).unwrap(), &[desk.board(1)], &[]);
    assert_eq!(desk.board(1).times_opened(), 1);
}

#[test]
fn answers_arrive_even_without_any_patience() {
    let desk = FakeDesk::new([Board::new(MAIN)]);
    let eyes = eyes_with(&desk, EyesOptions { linger: Duration::ZERO, ..EyesOptions::default() });
    for n in 1..=5 {
        assert_shows(&eyes.look(&sharp(LookAt::Screen)).unwrap(), &[desk.board(0)], &[]);
        assert_eq!(desk.board(0).times_opened(), n);
        wait_for("sleep", || eyes.sights()[0].way == Way::Asleep);
    }
}

#[test]
fn a_busy_screen_that_nobody_needs_is_left_alone() {
    let desk = FakeDesk::new([Board::new(MAIN)]);
    let eyes = eyes_with(&desk, EyesOptions { linger: Duration::from_secs(30), ..EyesOptions::default() });
    let board = desk.board(0);
    eyes.look(&Look::screen(100, 100)).unwrap();
    assert_eq!(eyes.sights()[0].way, Way::Duplication);
    let before = board.times_looked();
    let movie = |n: i32| board.draw(Area::new(0, 0, 200, 150), |x, y| Some([(x + n) as u8, y as u8, 0]));
    for n in 0..150 {
        movie(n);
        thread::sleep(Duration::from_millis(8));
    }
    let looks = board.times_looked() - before;
    assert!((5..60).contains(&looks), "{looks} looks at 150 images");
    movie(777);
    // Like on a real screen, it takes a moment until something new is visible.
    let newest: Vec<Colour> = (0..MAIN.h).flat_map(|y| (0..MAIN.w).map(move |x| (x, y))).map(|(x, y)| board.colour(x, y)).collect();
    wait_for("the newest image", || colours(&eyes.look(&sharp(LookAt::Screen)).unwrap()) == newest);
}

#[test]
fn gets_over_passing_trouble() {
    let desk = FakeDesk::new([Board::new(MAIN)]);
    let eyes = eyes_on(&desk);
    let board = desk.board(0);
    board.fail_to_open(&[Trouble::Lost, Trouble::Device, Trouble::Moved]);
    assert_shows(&eyes.look(&sharp(LookAt::Screen)).unwrap(), &[board.clone()], &[]);
    for trouble in [Trouble::Lost, Trouble::Device] {
        board.wait_until_seen();
        board.break_down(trouble);
        wait_for("the screen to be opened again", || board.is_open());
        board.paint(Area::new(20, 20, 50, 50), [4, 5, 6]);
        assert_shows(&eyes.look(&sharp(LookAt::Screen)).unwrap(), &[board.clone()], &[]);
    }
}

#[test]
fn says_so_when_windows_hides_the_screen() {
    let desk = FakeDesk::new([Board::new(MAIN)]);
    let eyes = eyes_on(&desk);
    desk.board(0).fail_to_open(&vec![Trouble::Secure; 6]);
    let start = Instant::now();
    let error = eyes.look(&Look::screen(100, 100)).unwrap_err();
    assert!(error.to_string().contains("lock screen"), "{error}");
    assert!(start.elapsed() < Duration::from_secs(2), "no reason to wait");
    // The screen is unlocked. The next look tries again and works.
    wait_for("a picture", || eyes.look(&Look::screen(100, 100)).is_ok());
}

#[test]
fn copies_the_screen_when_windows_refuses_the_fast_way() {
    let desk = FakeDesk::new([Board::new(MAIN).copying()]);
    let eyes = eyes_on(&desk);
    let board = desk.board(0);
    for colour in [[1, 1, 1], [2, 2, 2]] {
        board.paint(Area::new(5, 5, 50, 50), colour);
        assert_shows(&eyes.look(&sharp(LookAt::Screen)).unwrap(), &[board.clone()], &[]);
    }
    assert_eq!(eyes.sights()[0].way, Way::Copying("this is a test".into()));
    let told = Counter::default();
    let glass = eyes.backdrop(Area::new(100, 100, 40, 30), told.callback()).unwrap();
    wait_for("the first pixels", || glass.shows().is_some());
    board.paint(Area::new(110, 110, 5, 5), [7, 7, 7]);
    wait_for("the change", || content(&glass)[10 * 40 + 10] == [7, 7, 7]);
}

#[test]
fn notices_when_screens_come_and_go() {
    let desk = FakeDesk::new([Board::new(MAIN)]);
    let eyes = eyes_on(&desk);
    let told = Counter::default();
    eyes.on_screens_changed(told.callback());
    let glass = eyes.backdrop(Area::new(-100, 20, 30, 20), Counter::default().callback()).unwrap();
    wait_for("the edge of the main screen", || glass.shows().is_some());
    assert_eq!(content(&glass)[0], desk.board(0).colour(0, 20));

    desk.show([Board::new(MAIN), Board::new(LEFT)]);
    eyes.desk.refresh();
    assert_eq!((told.count(), eyes.screens().len()), (1, 2));
    wait_for("the pixels of the new screen", || content(&glass)[0] == desk.board(1).colour(-100, 20));

    desk.show([Board::new(Area::new(0, 0, 100, 100))]);
    eyes.desk.refresh();
    eyes.desk.refresh();
    assert_eq!((told.count(), eyes.screens().len()), (2, 1));
    assert_eq!(eyes.look(&sharp(LookAt::Screen)).unwrap().covers, Area::new(0, 0, 100, 100));
}

#[test]
fn a_screen_without_a_thread_says_so_and_gets_one_later() {
    let desk = FakeDesk::new([Board::new(MAIN)]);
    desk.no_threads.store(true, Ordering::SeqCst);
    let eyes = eyes_on(&desk);
    assert_eq!(eyes.screens().len(), 1, "the screen is there, even if nobody can watch it");
    let why = |way: &Way| matches!(way, Way::Blind(why) if why.contains("could not start what watches this screen: this is a test"));
    assert!(why(&eyes.sights()[0].way), "{:?}", eyes.sights());
    let start = Instant::now();
    let error = eyes.look(&Look::screen(100, 100)).unwrap_err();
    assert!(error.to_string().contains("could not start"), "{error}");
    assert!(!eyes.settle(ms(50), ms(5_000)) && start.elapsed() < ms(2_000), "no reason to wait");
    let told = Counter::default();
    let glass = eyes.backdrop(Area::new(10, 10, 20, 20), told.callback()).unwrap();

    // Memory is free again. Nothing has to change on the screens for it to work.
    desk.no_threads.store(false, Ordering::SeqCst);
    assert_shows(&eyes.look(&sharp(LookAt::Screen)).unwrap(), &[desk.board(0)], &[]);
    assert_eq!(eyes.sights()[0].way, Way::Duplication);
    assert!(eyes.settle(ms(50), ms(5_000)));
    wait_for("the backdrop that was waiting", || glass.shows().is_some());
}

#[test]
fn a_moment_without_screens_ends_nothing() {
    let desk = FakeDesk::new([Board::new(MAIN)]);
    let eyes = eyes_on(&desk);
    let told = Counter::default();
    eyes.on_screens_changed(told.callback());
    let board = desk.board(0);
    eyes.look(&Look::screen(100, 100)).unwrap();
    let (watcher, look) = thread::scope(|s| {
        let watcher = s.spawn(|| (eyes.settle(ms(300), ms(20_000)), Instant::now()));
        thread::sleep(ms(100));
        desk.show([]);
        assert!(eyes.desk.refresh(), "this answer has to be asked again");
        // Longer than the watcher needs quiet, so a still screen that is not there does not count.
        let look = s.spawn(|| (eyes.look(&sharp(LookAt::Screen)), Instant::now()));
        thread::sleep(ms(600));
        assert_eq!(eyes.screens().len(), 1);
        let back = Instant::now();
        desk.show_again(&board);
        let (still, end) = watcher.join().unwrap();
        assert!(still && end - back >= ms(300), "the quiet time begins when the screen is back");
        let (picture, end) = look.join().unwrap();
        assert!(end >= back, "nobody may see pixels of a screen that is not there");
        (still, picture.unwrap())
    });
    assert!(watcher);
    assert_shows(&look, &[board.clone()], &[]);
    assert_eq!((told.count(), board.times_opened()), (0, 1), "nothing has changed");

    // Another screen instead of the old one, right while somebody waits.
    thread::scope(|s| {
        let watcher = s.spawn(|| eyes.settle(ms(300), ms(20_000)));
        thread::sleep(ms(100));
        desk.show([Board::new(Area::new(0, 0, 100, 100))]);
        eyes.desk.refresh();
        assert!(watcher.join().unwrap(), "the watcher goes on with the new screen");
    });
    assert_eq!(told.count(), 1);

    // Without any screen for long, there is none.
    desk.show([]);
    assert!(eyes.desk.refresh());
    let stop = Stop::new();
    stop.cancel();
    assert!(!eyes.settle_or_stop(ms(300), ms(20_000), &stop));
    eyes.desk.been_dark_for(ms(6_000));
    // The timer of the watch may have been first.
    eyes.desk.refresh();
    assert!(eyes.screens().is_empty() && !eyes.settle(ms(10), ms(20_000)));
    assert!(eyes.look(&Look::screen(100, 100)).is_err());
    assert_eq!(told.count(), 2);
}

#[test]
fn a_look_ends_soon_after_a_stop() {
    let desk = FakeDesk::new([Board::new(MAIN)]);
    let eyes = eyes_on(&desk);
    let ask = Look::screen(100, 100);
    // Without a stop it is the same as any other look.
    assert_eq!(eyes.look_or_stop(&ask, &Stop::new()).unwrap().print, eyes.look(&ask).unwrap().print);
    let mut memory = Memory::default();
    assert!(eyes.look_again_or_stop(&ask, &mut memory, &Stop::new()).unwrap().whole);
    let stopped = Stop::new();
    stopped.cancel();
    assert_eq!(eyes.look_or_stop(&ask, &stopped).unwrap_err().to_string(), "Stopped.");

    /// Stops a look that is stuck, and says how long it took to come back.
    fn late(work: impl FnOnce(&Stop) -> Option<String> + Send) -> Duration {
        let stop = Stop::new();
        thread::scope(|s| {
            let look = s.spawn(|| (work(&stop), Instant::now()));
            thread::sleep(ms(150));
            assert!(!look.is_finished(), "it was not stuck");
            let at = Instant::now();
            stop.cancel();
            let (said, end) = look.join().unwrap();
            assert_eq!(said.as_deref(), Some("Stopped."));
            end - at
        })
    }
    // The graphics card is busy for good.
    eyes.desk.while_the_lab_is_taken(|| {
        let took = late(|stop| eyes.look_or_stop(&ask, stop).err().map(|e| e.to_string()));
        println!("Stop took {took:?} with a busy graphics card");
        assert!(took < ms(500), "{took:?}");
        let took = late(|stop| eyes.look_again_or_stop(&ask, &mut memory, stop).err().map(|e| e.to_string()));
        assert!(took < ms(500), "{took:?}");
    });
    // The screen does not answer.
    let desk = FakeDesk::new([Board::new(MAIN)]);
    let eyes = eyes_on(&desk);
    desk.board(0).fail_to_open(&vec![Trouble::Lost; 5000]);
    let took = late(|stop| eyes.look_or_stop(&ask, stop).err().map(|e| e.to_string()));
    println!("Stop took {took:?} with a screen that does not answer");
    assert!(took < ms(500), "{took:?}");
}

#[test]
fn everything_ends_when_nobody_holds_the_eyes() {
    let desk = FakeDesk::new([Board::new(MAIN), Board::new(LEFT)]);
    let eyes = eyes_on(&desk);
    eyes.look(&sharp(LookAt::Area(MAIN.union(LEFT)))).unwrap();
    let glass = eyes.backdrop(Area::new(10, 10, 20, 20), Counter::default().callback()).unwrap();
    let weak = Arc::downgrade(&eyes.desk);
    drop(eyes);
    glass.move_to(Area::new(50, 50, 20, 20));
    assert!(weak.upgrade().is_some(), "a backdrop keeps the eyes open");
    drop(glass);
    wait_for("the threads to end", || {
        let boards = [desk.board(0), desk.board(1)];
        weak.upgrade().is_none() && boards.iter().all(|b| !b.is_open() && Arc::strong_count(b) == 2)
    });
}

// Backdrops

/// Counts how often it is called.
#[derive(Clone, Default)]
struct Counter(Arc<AtomicU32>);

impl Counter {
    fn callback(&self) -> Changed {
        let count = self.0.clone();
        Arc::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
        })
    }

    fn count(&self) -> u32 {
        self.0.load(Ordering::SeqCst)
    }
}

/// What the interface sees when it opens the backdrop on a device of its own.
fn content(glass: &Backdrop) -> Vec<Colour> {
    let card = soft_card();
    let open = glass.open(&card.device).unwrap();
    open.read(Duration::from_secs(5), |texture| pixels(&card, texture)).unwrap().unwrap()
}

fn assert_glass(glass: &Backdrop, board: &Board) {
    let (area, screen, got) = (glass.area(), board.area, content(glass));
    assert_eq!(glass.shows(), Some(area));
    for y in 0..area.h {
        for x in 0..area.w {
            let near = |v: i32, from: i32, to: i32| v.clamp(from, to - 1);
            let (sx, sy) = (near(area.x + x, screen.x, screen.right()), near(area.y + y, screen.y, screen.bottom()));
            assert_eq!(got[(y * area.w + x) as usize], board.colour(sx, sy), "{x},{y} of {area:?}");
        }
    }
}

#[test]
fn backdrops_follow_the_desktop() {
    let desk = FakeDesk::new([Board::new(MAIN), Board::new(LEFT)]);
    let eyes = eyes_on(&desk);
    let told = Counter::default();
    // Hangs off the top left corner of the left screen, where the edge has to repeat.
    let glass = eyes.backdrop(Area::new(-310, -55, 70, 50), told.callback()).unwrap();
    let left = desk.board(1);
    wait_for("the first pixels", || told.count() == 1);
    assert_glass(&glass, &left);

    left.paint(Area::new(-290, -30, 10, 10), [1, 2, 3]);
    wait_for("the change", || told.count() == 2);
    assert_glass(&glass, &left);

    // Elsewhere, on another screen, or drawn again without a difference: not worth a word.
    left.paint(Area::new(-100, 0, 50, 50), [3, 2, 1]);
    left.repaint(LEFT);
    desk.board(0).paint(MAIN, [5, 5, 5]);
    left.wait_until_seen();
    assert_eq!(told.count(), 2);

    // Moving fills it at once, and the mover does not need to be told. Only on a very busy PC it
    // may come a little later.
    let mut places = [Area::new(-100, 0, 70, 50), Area::new(-60, 120, 70, 50), Area::new(-150, 139, 70, 50)].into_iter().cycle();
    wait_for("moves that are done at once", || {
        let before = told.count();
        let at_once = places.by_ref().take(3).all(|area| {
            glass.move_to(area);
            let done = glass.shows() == Some(area);
            wait_for("the new place", || glass.shows() == Some(area));
            assert_glass(&glass, &left);
            done
        });
        at_once && told.count() == before
    });
    assert_eq!(glass.size(), (70, 50));
    let before = told.count();

    // To another screen, which first has to wake up.
    glass.move_to(Area::new(200, 100, 70, 50));
    wait_for("the other screen", || glass.shows() == Some(glass.area()));
    assert_glass(&glass, &desk.board(0));
    assert_eq!(told.count(), before + 1);
}

#[test]
fn paused_backdrops_cost_nothing() {
    let desk = FakeDesk::new([Board::new(MAIN)]);
    let eyes = eyes_with(&desk, EyesOptions { linger: Duration::from_millis(50), ..EyesOptions::default() });
    let board = desk.board(0);
    let told = Counter::default();
    let glass = eyes.backdrop(Area::new(20, 30, 64, 40), told.callback()).unwrap();
    wait_for("the first pixels", || told.count() == 1);
    thread::sleep(Duration::from_millis(200));
    assert!(board.is_open(), "a backdrop keeps the screen open");

    glass.pause(true);
    wait_for("the screen to be closed", || !board.is_open());
    board.paint(Area::new(20, 30, 5, 5), [9, 9, 9]);
    glass.move_to(Area::new(10, 10, 64, 40));
    assert_eq!((told.count(), board.is_open()), (1, false));

    glass.pause(false);
    wait_for("the new pixels", || glass.shows() == Some(Area::new(10, 10, 64, 40)));
    assert_glass(&glass, &board);
}

#[test]
fn backdrops_survive_a_driver_restart() {
    let desk = FakeDesk::new([Board::new(MAIN)]);
    let eyes = eyes_on(&desk);
    let board = desk.board(0);
    let told = Counter::default();
    let glass = eyes.backdrop(Area::new(20, 30, 64, 40), told.callback()).unwrap();
    wait_for("the first pixels", || told.count() == 1);
    board.break_down(Trouble::Device);
    board.draw(Area::new(25, 35, 5, 5), |_, _| Some([9, 9, 9]));
    wait_for("the change", || content(&glass)[5 * 64 + 5] == [9, 9, 9]);
    assert_glass(&glass, &board);

    // The device that paints dies as well: the backdrop gets a new texture and says so.
    let (handle, count) = (glass.handle(), told.count());
    eyes.desk.lose_labs();
    board.paint(Area::new(26, 36, 5, 5), [8, 8, 8]);
    wait_for("the new texture", || told.count() > count);
    assert_ne!(handle, glass.handle());
    assert_glass(&glass, &board);
}

#[test]
fn backdrops_work_across_graphics_cards() {
    const OTHER: i64 = 77;
    let desk = FakeDesk::new([Board::new(MAIN).on_card(OTHER)]);
    let eyes = eyes_on(&desk);
    let board = desk.board(0);
    let told = Counter::default();
    let glass = eyes.backdrop(Area::new(-10, 30, 64, 40), told.callback()).unwrap();
    assert_ne!(glass.adapter(), OTHER);
    wait_for("the first pixels", || told.count() == 1);
    assert_glass(&glass, &board);
    board.paint(Area::new(5, 35, 5, 5), [9, 9, 9]);
    wait_for("the change", || told.count() == 2);
    assert_glass(&glass, &board);
    glass.move_to(Area::new(100, 100, 64, 40));
    assert_glass(&glass, &board);

    let there = eyes_with(&desk, EyesOptions { draws_on: Some(OTHER), ..EyesOptions::default() });
    let glass = there.backdrop(Area::new(0, 0, 10, 10), told.callback()).unwrap();
    assert_eq!(glass.adapter(), OTHER);
    let error = glass.open(&soft_card().device).err().unwrap().to_string();
    assert!(error.contains("another graphics card"), "{error}");
}

#[test]
fn moving_and_looking_at_the_same_time_works() {
    let desk = FakeDesk::new([Board::new(MAIN), Board::new(LEFT)]);
    let eyes = eyes_on(&desk);
    let done = AtomicBool::new(false);
    thread::scope(|s| {
        for n in 0..3 {
            let (eyes, desk, done) = (&eyes, &desk, &done);
            s.spawn(move || {
                let glass = eyes.backdrop(Area::new(n * 30, 10, 50, 40), Arc::new(|| ())).unwrap();
                let mut x = n * 30;
                while !done.load(Ordering::SeqCst) {
                    x = (x + 37 + 300) % 600 - 300;
                    glass.move_to(Area::new(x, x / 4, 50, 40));
                    glass.pause(x % 5 == 0);
                }
                glass.pause(false);
                let desk = [desk.board(0), desk.board(1)];
                let board = &desk[usize::from(glass.area().center().x < 0)];
                glass.move_to(Area::new(board.area.x + 5, board.area.y + 5, 50, 40));
                wait_for("the last place", || glass.shows() == Some(glass.area()));
                assert_glass(&glass, board);
            });
        }
        let start = Instant::now();
        let mut n = 0;
        while start.elapsed() < Duration::from_secs(2) {
            n += 1;
            desk.board(n % 2).draw(Area::new(-300, 0, 600, 100), |x, _| Some([x as u8, n as u8, 3]));
            eyes.look(&Look { at: LookAt::Area(MAIN.union(LEFT)), max_w: 200, max_h: 200, sharp: false }).unwrap();
        }
        done.store(true, Ordering::SeqCst);
    });
}

// Waiting for the screen to keep still

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// What came out of a `settle` while something kept happening.
struct Settled {
    still: bool,
    took: Duration,
    /// How long before the end something happened last.
    calm: Duration,
}

/// Runs `settle` while something happens every few milliseconds. On a busy PC that can get out of
/// step, and then it says nothing about our code. So it repeats until everything was on time.
fn settle_while(eyes: &ScreenEyes, quiet: u64, max: u64, every: u64, happens: impl Fn(i32) -> bool + Sync) -> Settled {
    for _ in 0..50 {
        let (done, over) = (AtomicBool::new(false), AtomicBool::new(false));
        let log = Mutex::new(vec![Instant::now()]);
        let settled = thread::scope(|s| {
            s.spawn(|| {
                let _hurry = Hurry::up();
                for n in 0.. {
                    if done.load(Ordering::SeqCst) {
                        break;
                    }
                    if !happens(n) {
                        over.store(true, Ordering::SeqCst);
                        break;
                    }
                    lock(&log).push(Instant::now());
                    thread::sleep(ms(every));
                }
            });
            let start = Instant::now();
            let still = eyes.settle(ms(quiet), ms(max));
            let end = Instant::now();
            done.store(true, Ordering::SeqCst);
            let last = lock(&log).iter().rfind(|t| **t < end).copied().unwrap_or(start);
            Settled { still, took: end - start, calm: end - last }
        });
        let log = lock(&log);
        let until_the_end = over.load(Ordering::SeqCst) || settled.calm < ms(quiet / 2);
        if until_the_end && log.windows(2).all(|t| t[1] - t[0] < ms(quiet / 2)) {
            return settled;
        }
    }
    panic!("this PC is too busy for the test");
}

#[test]
fn a_still_screen_settles_after_the_quiet_time() {
    let desk = FakeDesk::new([Board::new(MAIN)]);
    let eyes = eyes_on(&desk);
    for _ in 0..2 {
        let start = Instant::now();
        assert!(eyes.settle(ms(120), ms(5_000)));
        let took = start.elapsed();
        assert!(took >= ms(120) && took < ms(1_500), "{took:?}");
    }
    let start = Instant::now();
    let still = eyes.settle(ms(300), ms(100));
    assert!(!still || start.elapsed() >= ms(300), "there was no time to be sure");
}

#[test]
fn carets_and_spinners_and_our_own_areas_do_not_disturb() {
    let desk = FakeDesk::new([Board::new(MAIN)]);
    let eyes = eyes_on(&desk);
    let board = desk.board(0);
    let blink = |area: Area, n: i32| {
        board.draw(area, |_, _| Some([[0, 0, 0], [255, 255, 255]][n as usize % 2]));
        true
    };
    let caret = settle_while(&eyes, 200, 9_000, 40, |n| blink(Area::new(100, 50, 2, 16), n));
    assert!(caret.still, "a caret: {:?}", caret.took);
    let spinner = settle_while(&eyes, 200, 9_000, 20, |n| blink(Area::new(200, 100, 24, 24), n));
    assert!(spinner.still, "a spinner: {:?}", spinner.took);
    eyes.set_ignore(vec![Area::new(0, 0, 200, 100)]);
    let ours = settle_while(&eyes, 200, 9_000, 20, |n| blink(Area::new(10, 10, 180, 80), n));
    assert!(ours.still, "our own bar: {:?}", ours.took);
}

#[test]
fn movies_run_into_the_limit() {
    let desk = FakeDesk::new([Board::new(MAIN)]);
    let eyes = eyes_on(&desk);
    let board = desk.board(0);
    let movie = settle_while(&eyes, 300, 900, 15, |n| {
        board.draw(Area::new(0, 0, 300, 150), |x, y| Some([(x + n * 3) as u8, y as u8, n as u8]));
        true
    });
    assert!(!movie.still && movie.took >= ms(900) && movie.took < ms(5_000), "{:?}", movie.took);
}

#[test]
fn waits_until_the_last_change_is_over() {
    let desk = FakeDesk::new([Board::new(MAIN), Board::new(LEFT)]);
    let eyes = eyes_on(&desk);
    *lock(&desk.front) = Some(Area::new(-200, 0, 100, 100));
    let left = desk.board(1);
    let settled = settle_while(&eyes, 250, 10_000, 60, |n| {
        left.draw(LEFT, |x, y| Some([x as u8, y as u8, n as u8]));
        n < 12
    });
    assert!(settled.still && settled.took >= ms(12 * 60), "gave up after {:?}", settled.took);
    assert!(settled.calm >= ms(250), "only {:?} after the last change", settled.calm);
}

#[test]
fn settling_ends_at_once_when_stopped() {
    let desk = FakeDesk::new([Board::new(MAIN)]);
    let eyes = eyes_on(&desk);
    let stop_one = || {
        let stop = Stop::new();
        thread::scope(|s| {
            let waiting = s.spawn(|| {
                let still = eyes.settle_or_stop(ms(20_000), ms(30_000), &stop);
                (still, Instant::now())
            });
            thread::sleep(ms(150));
            let stopped = Instant::now();
            stop.cancel();
            let (still, end) = waiting.join().unwrap();
            assert!(!still);
            end - stopped
        })
    };
    // On a busy PC this test itself may have to wait in line.
    wait_for("a stop within the blink of an eye", || stop_one() < ms(100));
}

#[test]
fn a_hidden_screen_never_counts_as_still() {
    let desk = FakeDesk::new([Board::new(MAIN)]);
    let eyes = eyes_on(&desk);
    desk.board(0).fail_to_open(&vec![Trouble::Secure; 50]);
    let start = Instant::now();
    assert!(!eyes.settle(ms(100), ms(5_000)));
    assert!(start.elapsed() < ms(2_000));
}
