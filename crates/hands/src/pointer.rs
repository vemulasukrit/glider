//! The user's own pointer, borrowed for what only works with it: hovering, dragging and
//! holding a button down. It goes back soon, and at once when the user takes it.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use glider_core::{Blocked, Button, How, Outcome, Point, Stop, Target};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;

use crate::DeskHands;
use crate::act::{Tried, nap};
use crate::aim::Aim;
use crate::coords::{distance, glide};
use crate::desktop::root_hit;
use crate::input::{Event, Held, let_go, pointer, send};
use crate::keys::parse_held;
use crate::win::RealPixels;

/// A pointer further than this from where Glider put it was moved by the user.
const A_NUDGE: f64 = 8.0;
/// How long the pointer stays for something that shows only while it hovers there.
const HOVER: Duration = Duration::from_secs(8);
/// No button stays down longer than this, whatever goes wrong.
const LONGEST_DOWN: Duration = Duration::from_secs(10);

#[derive(Default)]
pub struct Pointer(Arc<Mutex<Option<Loan>>>);

struct Loan {
    /// Where the user left the pointer.
    home: Point,
    /// Where Glider put it.
    placed: Point,
    button_down: bool,
    until: Instant,
    stop: Stop,
}

impl Loan {
    fn was_taken_back(&self) -> bool {
        stays_at(self.placed).is_err()
    }

    /// Lets go of everything. The pointer only goes home if it is still where it was put.
    fn give_back(self) {
        let goes_home = !self.was_taken_back();
        if self.button_down {
            let_go([&NEVER_MIND[..], &[Event::ButtonUp(Button::Left)]].concat());
        }
        if goes_home {
            let _ = send(&[Event::Go(self.home)]);
        }
    }
}

/// Escape. Pressed before the button is let go, it keeps most programs from dropping what
/// is dragged just anywhere.
const NEVER_MIND: [Event; 2] = [Event::KeyDown(VK_ESCAPE.0), Event::KeyUp(VK_ESCAPE.0)];

fn locked(loan: &Mutex<Option<Loan>>) -> MutexGuard<'_, Option<Loan>> {
    loan.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Pointer {
    pub fn is_borrowed(&self) -> bool {
        locked(&self.0).is_some()
    }

    pub fn holds_button(&self) -> bool {
        locked(&self.0).as_ref().is_some_and(|l| l.button_down)
    }

    pub fn give_back(&self) {
        let loan = locked(&self.0).take();
        if let Some(loan) = loan {
            loan.give_back();
        }
    }

    /// Borrows the pointer, or keeps it, and puts it on a spot.
    fn put(&self, spot: Point, stay: Duration, stop: &Stop) -> Tried<()> {
        let mut loan = locked(&self.0);
        let now = pointer().unwrap_or(spot);
        let (home, button_down) = match &*loan {
            // The watcher lets go of the button right after this.
            Some(l) if l.button_down && l.was_taken_back() => return Err(taken_over()),
            Some(l) if !l.was_taken_back() => (l.home, l.button_down),
            _ => (now, false),
        };
        if button_down {
            // The lock stays closed on the way, or the watcher would take these moves
            // for the user's.
            let moved = move_along(&[now, spot], stop);
            if let (Err(why), Some(l), Some(reached)) = (&moved, &mut *loan, pointer())
                && !is_taken_over(why)
            {
                // Stopped on the way: this is still Glider's doing, so it goes home from here.
                l.placed = reached;
            }
            moved?;
        } else {
            // Programs only notice a pointer that moves, not one that is suddenly there.
            let step = Point::new(spot.x - 3, spot.y - 2);
            send(&[Event::Go(step), Event::Go(spot)]).map_err(Outcome::failed)?;
        }
        let new = Loan { home, placed: spot, button_down, until: Instant::now() + stay, stop: stop.clone() };
        if loan.replace(new).is_some() || self.look_after() {
            return Ok(());
        }
        drop(loan);
        self.give_back();
        Err(Outcome::failed("Windows has no thread left to look after the mouse"))
    }

    fn press_button(&self) -> Tried<()> {
        let mut loan = locked(&self.0);
        let Some(loan) = &mut *loan else { return Err(Outcome::failed("the pointer went back before the button was pressed")) };
        stays_at(loan.placed)?;
        // In one go with the place, or a user who moves the mouse just now would press there.
        send(&[Event::Go(loan.placed), Event::ButtonDown(Button::Left)]).map_err(Outcome::failed)?;
        loan.button_down = true;
        loan.until = Instant::now() + LONGEST_DOWN;
        Ok(())
    }

    fn release_button(&self) -> Tried<()> {
        let mut loan = locked(&self.0);
        let Some(loan) = loan.as_mut().filter(|l| l.button_down) else { return Err(Outcome::failed("the button was not held down")) };
        // If the user has the mouse, the watcher calls the drag off, so that nothing is dropped.
        stays_at(loan.placed)?;
        send(&[Event::Go(loan.placed), Event::ButtonUp(Button::Left)]).map_err(Outcome::failed)?;
        loan.button_down = false;
        Ok(())
    }

    /// Ends the loan when its time is up, on stop, or when the user moves the mouse.
    /// False if there is nobody to do that.
    fn look_after(&self) -> bool {
        let shared = self.0.clone();
        let looking = move || {
            let _pixels = RealPixels::enter();
            loop {
                std::thread::sleep(Duration::from_millis(25));
                let mut loan = locked(&shared);
                let Some(l) = &*loan else { return };
                if l.stop.is_cancelled() || Instant::now() >= l.until || l.was_taken_back() {
                    if let Some(over) = loan.take() {
                        over.give_back();
                    }
                    return;
                }
            }
        };
        std::thread::Builder::new().name("glider-hands-pointer".into()).spawn(looking).is_ok()
    }
}

impl DeskHands {
    pub(crate) fn hover(&self, on: Target, stop: &Stop) -> Tried {
        let aim = self.aim(on, stop)?;
        let spot = self.spot_on(&aim, stop)?;
        if !self.pointer.holds_button() {
            self.make_reachable(aim.top, spot, stop)?;
        }
        self.pointer.put(spot, if self.pointer.holds_button() { LONGEST_DOWN } else { HOVER }, stop)?;
        nap(60, stop)?;
        Ok(Outcome::done(format!("the pointer is on {}; it goes back after the next action", aim.words()), How::Mouse))
    }

    /// Presses or releases the left button on its own, for a drag done step by step.
    pub(crate) fn mouse_button(&self, down: bool, on: Option<Target>, stop: &Stop) -> Tried {
        if down == self.pointer.holds_button() {
            return Err(Outcome::failed(if down { "the button is down already; release it first" } else { "the button is not held down" }));
        }
        let mut place = String::new();
        if let Some(on) = on {
            let aim = self.aim(on, stop)?;
            let spot = self.spot_on(&aim, stop)?;
            if !self.pointer.holds_button() {
                self.make_reachable(aim.top, spot, stop)?;
            }
            self.pointer.put(spot, LONGEST_DOWN, stop)?;
            nap(40, stop)?;
            place = format!(" on {}", aim.words());
        } else if down && !self.pointer.is_borrowed() {
            return Err(Outcome::failed("say where to press the button"));
        }
        if down {
            self.pointer.press_button()?;
            return Ok(Outcome::done(format!("the button is down{place}; release it within 10 seconds"), How::Mouse));
        }
        self.pointer.release_button()?;
        nap(40, stop)?;
        self.pointer.give_back();
        Ok(Outcome::done(format!("released the button{place}"), How::Mouse))
    }

    pub(crate) fn drag(&self, path: &[Target], hold: &[String], stop: &Stop) -> Tried {
        let held = parse_held(hold).map_err(Outcome::failed)?;
        if path.len() < 2 {
            return Err(Outcome::failed("a drag needs a start and an end"));
        }
        self.pointer.give_back();
        let (aims, spots) = self.spots_together(path, stop)?;
        self.make_reachable(aims[0].top, spots[0], stop)?;
        if let Some((aim, _)) = aims.iter().zip(&spots).find(|(aim, spot)| root_hit(**spot) != aim.top) {
            return Err(Outcome::failed(format!("another window covers {}, so nothing can be dragged there", aim.words())));
        }
        drag_along(&spots, &held, stop)?;
        let end = aims.last().map(Aim::words).unwrap_or_default();
        Ok(Outcome::done(format!("dragged {} to {end} with the mouse and put it back", aims[0].words()), How::Mouse))
    }

    /// Where all these targets are. Scrolling one of them into view can move another, so
    /// this makes sure that they can all be seen at the same time.
    fn spots_together(&self, path: &[Target], stop: &Stop) -> Tried<(Vec<Aim>, Vec<Point>)> {
        for _ in 0..2 {
            let aims = path.iter().map(|&on| self.aim(on, stop)).collect::<Tried<Vec<Aim>>>()?;
            let spots = aims.iter().map(|aim| self.spot_on(aim, stop)).collect::<Tried<Vec<Point>>>()?;
            if path.iter().zip(&spots).all(|(&on, &spot)| self.place_of(on).is_some_and(|area| area.contains(spot))) {
                return Ok((aims, spots));
            }
        }
        Err(Outcome::failed("the start and the end are not on the screen together; scroll so that both show, or drag in steps"))
    }
}

/// A whole drag. However it ends, the pointer goes home, unless the user has it by then.
fn drag_along(spots: &[Point], held: &[u16], stop: &Stop) -> Tried<()> {
    let home = pointer();
    let dragged = pick_up_and_drop(spots, held, stop);
    let is_users = dragged.as_ref().is_err_and(is_taken_over);
    if let Some(home) = home.filter(|_| !is_users) {
        let _ = send(&[Event::Go(home)]);
    }
    dragged
}

fn pick_up_and_drop(spots: &[Point], held: &[u16], stop: &Stop) -> Tried<()> {
    const PICKED_UP_MS: u64 = 90;
    const BEFORE_DROP_MS: u64 = 140;
    let (start, end) = (spots[0], spots[spots.len() - 1]);
    let _keys = Held::keys(held).map_err(Outcome::failed)?;
    send(&[Event::Go(start)]).map_err(Outcome::failed)?;
    nap(40, stop)?;
    let button = Held::press(&[Event::Go(start), Event::ButtonDown(Button::Left)]).map_err(Outcome::failed)?;
    let moved = nap(PICKED_UP_MS, stop)
        .and_then(|()| move_along(spots, stop))
        .and_then(|()| nap(BEFORE_DROP_MS, stop))
        .and_then(|()| stays_at(end));
    if moved.is_err() {
        let _ = send(&NEVER_MIND);
    }
    drop(button);
    // The program looks at the keys and the pointer when it notices the drop.
    std::thread::sleep(Duration::from_millis(30));
    moved
}

fn taken_over() -> Outcome {
    Outcome::blocked(Blocked::UserTookOver, "the user moved the mouse, so the drag was called off")
}

fn is_taken_over(why: &Outcome) -> bool {
    why.blocked == Some(Blocked::UserTookOver)
}

/// Fails if the pointer is not where Glider put it, because then the user has the mouse.
fn stays_at(spot: Point) -> Tried<()> {
    if pointer().is_some_and(|now| distance(now, spot) > A_NUDGE) { Err(taken_over()) } else { Ok(()) }
}

fn move_along(spots: &[Point], stop: &Stop) -> Tried<()> {
    let mut last = spots[0];
    for leg in spots.windows(2) {
        for next in glide(leg[0], leg[1]) {
            stays_at(last)?;
            send(&[Event::Go(next)]).map_err(Outcome::failed)?;
            last = next;
            nap(8, stop)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::still_down;

    #[test]
    fn calling_off_a_drag_leaves_only_the_button_to_let_go() {
        let whole = [&[Event::ButtonDown(Button::Left)][..], &NEVER_MIND].concat();
        assert_eq!(still_down(&whole), [Event::ButtonUp(Button::Left)]);
    }

    #[test]
    fn nothing_is_borrowed_at_first() {
        let pointer = Pointer::default();
        assert!(!pointer.is_borrowed());
        assert!(!pointer.holds_button());
        // Giving back what was never borrowed must not move anything.
        pointer.give_back();
        assert!(pointer.release_button().is_err() && pointer.press_button().is_err());
    }
}
