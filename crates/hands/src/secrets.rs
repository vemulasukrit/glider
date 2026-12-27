//! What must be black in every picture: password boxes and programs the user keeps
//! hidden. Asked for several times per picture, so searching happens rarely and only
//! the places are looked up every time.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use glider_core::Area;

use crate::DeskHands;
use crate::desktop::{app_of, inner_windows, is_window, outer_area, visible_area};
use crate::messages::is_password_field;
use crate::uia::{Client, Element, Fault, Snapshot};
use crate::win::Handle;

/// Password boxes appear when a page changes, so a window is searched again after this.
const SEARCH_AGAIN: Duration = Duration::from_millis(700);
/// Windows that take long to search are searched less often.
const TIMES_ITS_COST: u32 = 20;
/// The first picture of a window waits this long for the search. Later ones do not wait.
const FIRST_SEARCH: Duration = Duration::from_millis(400);
/// A search that took longer than this will never come back.
const LOST: Duration = Duration::from_secs(12);
/// Longest for asking known boxes where they are now.
const PLACES: Duration = Duration::from_millis(250);

#[derive(Default)]
pub struct Secrets(Arc<Mutex<HashMap<Handle, Known>>>);

/// The password boxes of one window.
#[derive(Default)]
struct Known {
    boxes: Vec<Box>,
    searched: Option<Instant>,
    cost: Duration,
    searching_since: Option<Instant>,
}

struct Box {
    element: Element,
    area: Area,
}

impl Known {
    fn is_due(&self) -> bool {
        let busy = self.searching_since.is_some_and(|since| since.elapsed() < LOST);
        let pause = SEARCH_AGAIN.max(self.cost * TIMES_ITS_COST);
        !busy && self.searched.is_none_or(|at| at.elapsed() > pause)
    }
}

fn locked(known: &Mutex<HashMap<Handle, Known>>) -> MutexGuard<'_, HashMap<Handle, Known>> {
    known.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Secrets {
    /// Reading a window finds its password boxes as well, without extra work.
    pub fn learn(&self, window: Handle, snapshot: &Snapshot) {
        let found = snapshot.nodes.iter().zip(&snapshot.elements).filter(|(n, _)| n.password);
        let boxes: Vec<Box> = found.map(|(n, e)| Box { element: e.clone(), area: n.area }).collect();
        let mut all = locked(&self.0);
        let known = all.entry(window).or_default();
        // What is scrolled away is not in every reading, so nothing is taken out here.
        if !boxes.is_empty() {
            known.boxes = boxes;
        }
    }
}

impl DeskHands {
    /// Hidden programs and password boxes, as far as they can be seen right now.
    /// The same screen always gives the same list in the same order.
    pub(crate) fn secret_areas(&self) -> Vec<Area> {
        locked(&self.secrets.0).retain(|&window, _| is_window(window));
        self.desk.seen_parts(|window| {
            if self.desk.is_hidden(&app_of(window)) {
                return vec![visible_area(window)];
            }
            let own = inner_windows(window).into_iter().filter(|&w| is_password_field(w)).map(outer_area);
            let mut boxes: Vec<Area> = own.chain(self.boxes_in(window)).map(|a| a.intersect(visible_area(window))).collect();
            boxes.retain(|a| !a.is_empty());
            boxes.sort_by_key(|a| (a.y, a.x, a.w, a.h));
            boxes.dedup();
            boxes
        })
    }

    /// Password boxes that are no windows of their own, as on web pages.
    fn boxes_in(&self, window: Handle) -> Vec<Area> {
        // Asking a page that Glider never read would wake it and slow the browser down.
        // Such a page shows its passwords as dots like any other.
        if !self.reader.is_awake(window) {
            return Vec::new();
        }
        let is_new = {
            let mut all = locked(&self.secrets.0);
            let known = all.entry(window).or_default();
            if known.is_due() {
                known.searching_since = Some(Instant::now());
                Some(known.searched.is_none())
            } else {
                None
            }
        };
        if let Some(is_new) = is_new {
            let (client, secrets) = (self.client.clone(), self.secrets.0.clone());
            let wait = if is_new { FIRST_SEARCH } else { Duration::ZERO };
            // Even if this stops waiting, the search goes on and notes what it finds.
            let _ = self.crew.ask(wait, None, move || search(&client, window, &secrets));
        }
        self.places_of_known(window)
    }

    fn places_of_known(&self, window: Handle) -> Vec<Area> {
        let known: Vec<(Element, Area)> = match locked(&self.secrets.0).get(&window) {
            Some(known) if !known.boxes.is_empty() => known.boxes.iter().map(|b| (b.element.clone(), b.area)).collect(),
            _ => return Vec::new(),
        };
        let last: Vec<Area> = known.iter().map(|(_, area)| *area).collect();
        // Better black where it was than showing it because the program is slow.
        let now = self.crew.ask(PLACES, None, move || {
            let place = |(element, last): (Element, Area)| match element.place() {
                Ok(area) => area,
                Err(Fault::Gone) => Area::default(),
                Err(_) => last,
            };
            known.into_iter().map(place).collect::<Vec<Area>>()
        });
        now.unwrap_or(last)
    }
}

fn search(client: &Client, window: Handle, secrets: &Mutex<HashMap<Handle, Known>>) {
    let started = Instant::now();
    let found = client.passwords_in(window);
    let boxes = found.map(|all| all.into_iter().map(|element| Box { area: element.place().unwrap_or_default(), element }).collect());
    let mut all = locked(secrets);
    let known = all.entry(window).or_default();
    if let Ok(boxes) = boxes {
        known.boxes = boxes;
    }
    known.searched = Some(Instant::now());
    known.cost = started.elapsed();
    known.searching_since = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slow_windows_are_searched_less_often() {
        let ago = |ms: u64| Instant::now().checked_sub(Duration::from_millis(ms));
        assert!(Known::default().is_due());
        let quick = Known { searched: ago(1000), cost: Duration::from_millis(5), ..Known::default() };
        assert!(quick.is_due());
        let slow = Known { searched: ago(1000), cost: Duration::from_millis(200), ..Known::default() };
        assert!(!slow.is_due());
        let busy = Known { searching_since: ago(100), ..Known::default() };
        assert!(!busy.is_due());
        let stuck = Known { searching_since: ago(60_000), ..Known::default() };
        assert!(stuck.is_due());
    }
}
