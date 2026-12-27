//! Circles, arrows and notes belong to what they point at. When that is gone, they go: nobody has to say "clear".

use glider_core::face::{Placed, Show};
use glider_core::{Area, Item, Kind, Scene};

use super::Live;

/// After a task a mark is read soon. So long, in seconds, it stays on a page that does not change.
const READ: f64 = 60.0;
/// A control that has moved further than this, in pixels, has left its circle.
const NEAR: i32 = 24;

pub(super) struct Mark {
    window: isize,
    title: String,
    on: Option<(Kind, String, Area)>,
    /// Several numbered steps are followed one by one, and that takes its time.
    is_step: bool,
    at: f64,
}

impl Mark {
    pub(super) fn new(scene: &Scene, on: Option<&Item>, is_step: bool, at: f64) -> Mark {
        let window = scene.window.as_ref();
        let on = on.filter(|i| !i.name.trim().is_empty() && !i.area.is_empty()).map(|i| (i.kind, i.name.clone(), i.area));
        Mark { window: window.map_or(0, |w| w.hwnd as isize), title: window.map_or(String::new(), |w| plain(&w.title)), on, is_step, at }
    }

    /// Is what it points at still there, where it was?
    fn holds(&self, scene: &Scene) -> bool {
        // Nothing could be read. That says nothing.
        let Some(w) = &scene.window else { return true };
        if w.hwnd as isize != self.window || plain(&w.title) != self.title {
            return false;
        }
        let Some((kind, name, area)) = &self.on else { return true };
        let is_near = |a: &Area| (a.x - area.x).abs() <= NEAR && (a.y - area.y).abs() <= NEAR;
        scene.items.is_empty() || scene.items.iter().any(|i| i.kind == *kind && i.name == *name && is_near(&i.area))
    }
}

/// "(3) Inbox" and "(4) Inbox" are the same page.
fn plain(title: &str) -> String {
    title.chars().filter(|c| c.is_alphabetic()).collect()
}

impl Live {
    /// The screen was read again. True if marks went away.
    pub(super) fn tidy_marks(&mut self) {
        if self.marks.is_empty() {
            return;
        }
        let (now, is_over) = (self.now(), self.task.is_none());
        let is_done = |m: &Mark| !m.holds(&self.scene) || is_over && !m.is_step && now - m.at > READ;
        if self.marks.iter().any(is_done) {
            self.unmark();
        }
    }

    pub(super) fn unmark(&mut self) {
        if !std::mem::take(&mut self.marks).is_empty() {
            glider_core::trail::note("takes its marks away");
            self.body().face.show(Placed { show: Show::Unmark, area: None });
        }
    }
}

#[cfg(test)]
mod tests {
    use glider_core::WindowInfo;

    use super::*;

    fn page(hwnd: u64, title: &str, items: &[(&str, i32)]) -> Scene {
        let items = items.iter().map(|(name, y)| Item { kind: Kind::Button, name: (*name).into(), area: Area::new(100, *y, 80, 30), ..Item::default() }).collect();
        Scene { window: Some(WindowInfo { hwnd: hwnd as _, title: title.into(), ..WindowInfo::default() }), items, ..Scene::default() }
    }

    #[test]
    fn a_mark_holds_only_while_its_thing_is_there() {
        let times = page(1, "(2) Showtimes", &[("06:30 PM", 300), ("09:45 PM", 300)]);
        let m = Mark::new(&times, Some(&times.items[0]), false, 0.0);
        assert!(m.holds(&times));
        assert!(m.holds(&page(1, "(3) Showtimes", &[("06:30 PM", 310)])), "a counter in the title is no new page");
        assert!(!m.holds(&page(1, "(2) Showtimes", &[("06:30 PM", 40)])), "scrolled away");
        assert!(!m.holds(&page(1, "(2) Showtimes", &[("Pay", 300)])), "the seats are there now");
        assert!(!m.holds(&page(1, "Seats", &[("06:30 PM", 300)])));
        assert!(!m.holds(&page(2, "(2) Showtimes", &[("06:30 PM", 300)])));
        assert!(m.holds(&Scene::default()), "nothing could be read");
        let place = Mark::new(&times, None, false, 0.0);
        assert!(place.holds(&page(1, "Showtimes", &[])) && !place.holds(&page(1, "Pay", &[])));
    }
}
