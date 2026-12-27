//! Scrolling: ask the list or page itself, then turn the wheel over it by message, and
//! only then with the user's mouse.

use std::time::{Duration, Instant};

use glider_core::{How, Kind, Outcome, Point, Stop, Target};
use windows::Win32::UI::HiDpi::GetDpiForWindow;

use crate::DeskHands;
use crate::act::{Tried, nap};
use crate::aim::{Aim, Control, LOOK, control_from};
use crate::desktop::{info, root_hit};
use crate::input::{Event, pointer, send};
use crate::messages::{self, Listener, listener_at};
use crate::node::Node;
use crate::patterns::{Along, Scrolled};
use crate::win::{Handle, hwnd};

const MOST_CLICKS: i32 = 100;
/// How far one wheel click goes in most programs, in pixels at normal scaling.
const CLICK: f64 = 100.0;
/// Percentages closer to an end than this are at the end.
const ALMOST: f64 = 0.1;

/// What came of asking one list or page.
enum Asked {
    Moved(Scrolled),
    /// It cannot go further that way, but the page around it may.
    AtEnd,
    /// It only scrolls the other way, or not at all.
    NotThisWay,
    /// It says it can but does not.
    Stuck,
}

impl DeskHands {
    pub(crate) fn scroll(&self, on: Option<Target>, down: i32, right: i32, stop: &Stop) -> Tried {
        let (down, right) = (down.clamp(-MOST_CLICKS, MOST_CLICKS), right.clamp(-MOST_CLICKS, MOST_CLICKS));
        if (down, right) == (0, 0) {
            return Ok(Outcome::done("scrolled by nothing", How::Direct));
        }
        let aim = match on {
            Some(on) => self.aim(on, stop)?,
            None => self.main_part(stop)?,
        };
        let mut was_at_end = false;
        for part in self.scrolling_parts(&aim, stop)? {
            match self.ask_to_scroll(aim.top, &part, down, right, stop)? {
                Asked::Moved(now) => return Ok(Outcome::done(describe(&part, now, down, right), How::Direct)),
                Asked::AtEnd => was_at_end = true,
                Asked::NotThisWay => {}
                Asked::Stuck => {
                    was_at_end = false;
                    break;
                }
            }
        }
        if was_at_end {
            return Ok(Outcome::done(format!("nothing moved {}, because it is at the {} already", way_words(down, right), end_words(down, right)), How::Direct));
        }
        self.turn_wheel(&aim, down, right, stop)
    }

    /// What somebody means by "scroll down" without saying where: the biggest part of
    /// the window that scrolls.
    fn main_part(&self, stop: &Stop) -> Tried<Aim> {
        let window = info(self.window_for_keys()?);
        let snapshot = self.read_during(window.hwnd, false, stop)?;
        let size = |n: &Node| {
            let part = n.area.intersect(window.area);
            i64::from(part.w) * i64::from(part.h)
        };
        let scrolls = |&i: &usize| snapshot.nodes[i].can.scroll && !snapshot.nodes[i].offscreen && size(&snapshot.nodes[i]) > 0;
        let biggest = (0..snapshot.nodes.len()).filter(scrolls).max_by_key(|&i| size(&snapshot.nodes[i]));
        let control = biggest.map(|i| control_from(&snapshot, i));
        let spot = control.is_none().then_some(window.area.center());
        Ok(Aim { top: window.hwnd, control, spot })
    }

    /// Everything that scrolls around the target, the innermost first.
    pub(crate) fn scrolling_parts(&self, aim: &Aim, stop: &Stop) -> Tried<Vec<Control>> {
        const MOST_STEPS: usize = 30;
        let Some(control) = aim.control.clone() else { return Ok(Vec::new()) };
        let found = self.ask_about(LOOK, stop, move |client| {
            let mut found = Vec::new();
            let mut at = (control.element, control.node);
            for _ in 0..MOST_STEPS {
                let around = client.around(&at.0);
                if at.1.can.scroll {
                    found.push(Control { name: at.1.name.clone(), element: at.0, node: at.1 });
                }
                match around {
                    Ok(next) => at = next,
                    Err(_) => break,
                }
            }
            Ok(found)
        })?;
        Ok(found.unwrap_or_default())
    }

    fn ask_to_scroll(&self, top: Handle, part: &Control, down: i32, right: i32, stop: &Stop) -> Tried<Asked> {
        let Some(before) = self.scrolled(part, stop)? else { return Ok(Asked::NotThisWay) };
        let ways = [(before.down, down, part.node.area.h), (before.right, right, part.node.area.w)];
        let wanted = || ways.iter().filter(|(along, clicks, _)| *clicks != 0 && along.movable);
        if wanted().count() == 0 {
            return Ok(Asked::NotThisWay);
        }
        if wanted().all(|(along, clicks, _)| is_at_end(*along, *clicks)) {
            return Ok(Asked::AtEnd);
        }
        let scale = f64::from(unsafe { GetDpiForWindow(hwnd(top)) }.max(96)) / 96.0;
        let to = ways.map(|(along, clicks, length)| (clicks != 0 && along.movable).then(|| after(along, clicks, length, scale)));
        let pages = ways.map(|(along, clicks, length)| if along.movable { pages(clicks, length, scale) } else { 0 });
        let element = part.element.clone();
        let _ = self.ask_about(LOOK, stop, move |_| element.scroll_to(to[1], to[0]))?;
        if let Some(now) = self.moved_from(part, before, stop)? {
            return Ok(Asked::Moved(now));
        }
        // Some lists take no percentages, but go on by whole pages.
        let element = part.element.clone();
        let turned = self.ask_about(LOOK, stop, move |_| {
            for _ in 0..pages[0].abs().max(pages[1].abs()) {
                element.scroll_page(pages[1].signum(), pages[0].signum())?;
            }
            Ok(())
        })?;
        let now = if turned.is_ok() { self.moved_from(part, before, stop)? } else { None };
        Ok(now.map_or(Asked::Stuck, Asked::Moved))
    }

    fn scrolled(&self, part: &Control, stop: &Stop) -> Tried<Option<Scrolled>> {
        let element = part.element.clone();
        Ok(self.ask_about(LOOK, stop, move |_| element.scrolled())?.ok())
    }

    /// Where it is once it has come to rest. `None` if it does not move.
    fn moved_from(&self, part: &Control, before: Scrolled, stop: &Stop) -> Tried<Option<Scrolled>> {
        const PATIENCE: Duration = Duration::from_millis(600);
        let until = Instant::now() + PATIENCE;
        let mut last = before;
        loop {
            let now = self.scrolled(part, stop)?.unwrap_or(last);
            if now != before && now == last {
                return Ok(Some(now));
            }
            if Instant::now() >= until {
                return Ok((now != before).then_some(now));
            }
            last = now;
            nap(35, stop)?;
        }
    }

    fn turn_wheel(&self, aim: &Aim, down: i32, right: i32, stop: &Stop) -> Tried {
        let spot = self.spot_on(aim, stop)?;
        let done = |how: How| {
            let hand = if how == How::Mouse { " with the mouse and put it back" } else { "" };
            Outcome::done(format!("turned the wheel {} over {}{hand}; read the window to see what moved", way_words(down, right), aim.words()), how)
        };
        let top = aim.top;
        if let Some(listener) = self.ask_window(top, stop, move || listener_at(top, spot))? {
            // A page that is covered by another window ignores its wheel.
            if matches!(listener, Listener::Page(_)) && root_hit(spot) != top {
                self.make_reachable(top, spot, stop)?;
            }
            if messages::wheel(listener, spot, down, right) {
                return Ok(done(How::Message));
            }
        }
        self.make_reachable(top, spot, stop)?;
        send(&wheel_events(spot, pointer(), down, right)).map_err(Outcome::failed)?;
        Ok(done(How::Mouse))
    }
}

/// One click at a time, because some programs only count how often the wheel moved.
fn wheel_events(at: Point, home: Option<Point>, down: i32, right: i32) -> Vec<Event> {
    let mut events = vec![Event::Go(at)];
    events.extend((0..down.abs()).map(|_| Event::WheelDown(down.signum())));
    events.extend((0..right.abs()).map(|_| Event::WheelRight(right.signum())));
    events.extend(home.map(Event::Go));
    events
}

fn is_at_end(along: Along, clicks: i32) -> bool {
    if clicks > 0 { along.at >= 100.0 - ALMOST } else { along.at <= ALMOST }
}

/// Where this many wheel clicks lead, in percent of the way.
fn after(along: Along, clicks: i32, length: i32, scale: f64) -> f64 {
    let length = f64::from(length.max(1));
    let hidden = (length * 100.0 / along.shows - length).max(1.0);
    (along.at + f64::from(clicks) * CLICK * scale / hidden * 100.0).clamp(0.0, 100.0)
}

/// The same way in whole pages, at least one.
fn pages(clicks: i32, length: i32, scale: f64) -> i32 {
    let exact = f64::from(clicks) * CLICK * scale / f64::from(length.max(1));
    if clicks == 0 { 0 } else { (exact.abs().round().clamp(1.0, 30.0) as i32) * clicks.signum() }
}

fn way_words(down: i32, right: i32) -> &'static str {
    match (down.signum(), right.signum()) {
        (1, _) => "down",
        (-1, _) => "up",
        (_, 1) => "right",
        _ => "left",
    }
}

fn end_words(down: i32, right: i32) -> &'static str {
    if down > 0 || (down == 0 && right > 0) { "end" } else { "start" }
}

fn describe(part: &Control, now: Scrolled, down: i32, right: i32) -> String {
    let (along, clicks) = if down != 0 { (now.down, down) } else { (now.right, right) };
    let place = if part.node.kind == Kind::Document { "the page".into() } else { part.words() };
    let there = match along.at {
        at if at <= ALMOST => "at the start".into(),
        at if at >= 100.0 - ALMOST => "at the end".into(),
        at => format!("at {at:.0}% of the way"),
    };
    let further = if is_at_end(along, clicks) { "" } else { ", and there is more" };
    format!("scrolled {}; {place} is {there} now{further}", way_words(down, right))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::still_down;

    fn along(at: f64, shows: f64) -> Along {
        Along { movable: true, at, shows }
    }

    #[test]
    fn wheel_clicks_become_percent_of_the_way() {
        // 1000 of 5000 pixels show, so 4000 are hidden, and 4 clicks are 400 of them.
        assert_eq!(after(along(0.0, 20.0), 4, 1000, 1.0), 10.0);
        assert_eq!(after(along(50.0, 20.0), -4, 1000, 1.0), 40.0);
        assert_eq!(after(along(95.0, 20.0), 50, 1000, 1.0), 100.0);
        assert_eq!(after(along(10.0, 20.0), 4, 2000, 2.0), 20.0, "at double scaling a click goes twice as many pixels");
        assert!(after(along(0.0, 100.0), 1, 0, 1.0).is_finite());
    }

    #[test]
    fn pages_are_whole_and_at_least_one() {
        assert_eq!(pages(1, 1000, 1.0), 1);
        assert_eq!(pages(-1, 1000, 1.0), -1);
        assert_eq!(pages(25, 1000, 1.0), 3);
        assert_eq!(pages(0, 1000, 1.0), 0);
    }

    #[test]
    fn the_end_depends_on_the_direction() {
        assert!(is_at_end(along(100.0, 10.0), 3) && !is_at_end(along(100.0, 10.0), -3));
        assert!(is_at_end(along(0.0, 10.0), -1) && !is_at_end(along(0.0, 10.0), 1));
        assert_eq!((way_words(-2, 0), end_words(-2, 0)), ("up", "start"));
        assert_eq!((way_words(0, 2), end_words(0, 2)), ("right", "end"));
    }

    #[test]
    fn the_wheel_turns_click_by_click_and_the_pointer_goes_home() {
        let home = Point::new(1, 2);
        let events = wheel_events(Point::new(9, 9), Some(home), 3, 0);
        assert_eq!(events.iter().filter(|e| **e == Event::WheelDown(1)).count(), 3);
        assert_eq!((events[0], events[4]), (Event::Go(Point::new(9, 9)), Event::Go(home)));
        assert!(still_down(&events).is_empty());
    }
}
