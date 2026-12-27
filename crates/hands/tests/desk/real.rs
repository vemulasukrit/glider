//! The same on the desktop where the user works, with the real pen, mouse and keyboard.
//!
//! They only touch a window they made themselves, and they expect that nobody uses the PC
//! for the few seconds they take. So they never run by themselves:
//! `cargo test -p glider-hands --test desk -- --ignored real`.

use std::time::Duration;

use glider_core::{Act, Area, Button, Hands, How, Kind, Point, Target, WindowOp};
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetPhysicalCursorPos};

use crate::checks::{Check, checks};
use crate::kit::{Kit, numbers};
use crate::stage::Place;
use crate::window::TITLE;

pub fn list() -> Vec<Check> {
    checks!(Place::RealDesktop, Some("borrows the real mouse and keyboard for some seconds"), [
        real_pen_taps_leave_the_mouse_alone,
        real_mouse_clicks_put_the_pointer_back,
        real_keys_arrive_and_the_front_comes_back,
        real_drags_go_from_here_to_there,
        real_hovering_ends_with_the_next_action,
        real_windows_come_to_the_front,
    ])
}

/// The test window with its sheet of paper, and what the desktop looked like before.
struct Sheet {
    kit: Kit,
    paper: Area,
    pointer: Point,
    front: isize,
}

impl Sheet {
    fn new() -> Sheet {
        let kit = Kit::start();
        kit.read();
        Sheet { paper: kit.host.paper(), pointer: pointer(), front: front(), kit }
    }

    /// Waits until the paper says that this happened, and that it happened here.
    #[track_caller]
    fn hears(&self, what: &str, here: Point) {
        let place = numbers(&self.kit.host.says(&format!("paper {what} ")));
        assert!((place[0] - here.x).abs() <= 2 && (place[1] - here.y).abs() <= 2, "{what} at {place:?}, not at {here:?}");
    }

    /// The pointer and the window in front are what they were before.
    #[track_caller]
    fn leaves_no_trace(&self) {
        let is_as_before = || (pointer(), front()) == (self.pointer, self.front);
        let waited = (0..50).any(|_| {
            std::thread::sleep(Duration::from_millis(20));
            is_as_before()
        });
        assert!(waited, "the pointer is at {:?}, not {:?}, and window {} is in front, not {}", pointer(), self.pointer, front(), self.front);
    }
}

fn pointer() -> Point {
    let mut p = POINT::default();
    let _ = unsafe { GetPhysicalCursorPos(&mut p) };
    Point::new(p.x, p.y)
}

fn front() -> isize {
    unsafe { GetForegroundWindow() }.0 as isize
}

fn real_pen_taps_leave_the_mouse_alone() {
    let sheet = Sheet::new();
    let spot = sheet.paper.center();
    let done = sheet.kit.does(Act::press(Target::At(spot)));
    assert_eq!(done.how, How::Message, "{done:?}");
    sheet.hears("left down", spot);
    sheet.hears("left up", spot);
    sheet.kit.does(Act::Press { on: Target::At(spot), button: Button::Right, times: 1, hold: vec![] });
    sheet.hears("right up", spot);
    sheet.leaves_no_trace();
}

fn real_mouse_clicks_put_the_pointer_back() {
    let sheet = Sheet::new();
    let spot = sheet.paper.center();
    let done = sheet.kit.does(Act::Press { on: Target::At(spot), button: Button::Middle, times: 1, hold: vec!["ctrl".into()] });
    assert_eq!(done.how, How::Mouse, "{done:?}");
    sheet.hears("middle down", spot);
    sheet.hears("middle up", spot);
    sheet.leaves_no_trace();
}

fn real_keys_arrive_and_the_front_comes_back() {
    let sheet = Sheet::new();
    let on = Some(Target::At(sheet.paper.center()));
    let done = sheet.kit.does(Act::Type { text: "H\u{e9}!".into(), on, replace: false, enter: false });
    assert_eq!(done.how, How::Keyboard, "{done:?}");
    for letter in ["H", "\u{e9}", "!"] {
        assert_eq!(sheet.kit.host.says("paper typed "), letter);
    }
    sheet.leaves_no_trace();
}

fn real_drags_go_from_here_to_there() {
    let sheet = Sheet::new();
    let (from, to) = (Point::new(sheet.paper.x + 30, sheet.paper.y + 30), Point::new(sheet.paper.right() - 30, sheet.paper.bottom() - 30));
    sheet.kit.does(Act::Drag { path: vec![Target::At(from), Target::At(to)], hold: vec![] });
    sheet.hears("left down", from);
    sheet.hears("left up", to);
    sheet.leaves_no_trace();
}

fn real_hovering_ends_with_the_next_action() {
    let sheet = Sheet::new();
    let spot = sheet.paper.center();
    sheet.kit.does(Act::Hover { on: Target::At(spot) });
    assert_eq!(pointer(), spot);
    let save = sheet.kit.item(Kind::Button, "Save");
    assert!(sheet.kit.press(&save).ok);
    sheet.kit.host.says("pressed Save");
    sheet.leaves_no_trace();
}

fn real_windows_come_to_the_front() {
    let sheet = Sheet::new();
    for op in [WindowOp::Focus, WindowOp::LeftHalf, WindowOp::RightHalf] {
        let done = sheet.kit.hands.window(TITLE, op);
        assert!(done.ok && front() == sheet.kit.host.hwnd, "{op:?}: {done:?}");
    }
}
