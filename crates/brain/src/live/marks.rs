//! Notes, circles and arrows belong to what they point at. The screen moves them along with the pixels. Here the list of
//! controls says what the pixels cannot know: that the thing is on another page now, or is something else by now.

use glider_core::face::{Placed, Show, Whereabouts};
use glider_core::{Area, Item, Kind, Scene};

use super::Live;

/// After a task a note is read soon. So long, in seconds, it stays.
const READ: f64 = 180.0;
/// Its thing has not been seen for so long: the user has moved on.
const MISSED: f64 = 120.0;

pub(super) struct Mark {
    key: u32,
    window: isize,
    title: String,
    on: Option<Item>,
    /// Several numbered steps are followed one by one, and that takes its time.
    is_step: bool,
    at: f64,
    told: Whereabouts,
    away: Option<f64>,
}

impl Mark {
    pub(super) fn new(key: u32, scene: &Scene, on: Option<&Item>, is_step: bool, at: f64) -> Mark {
        let window = scene.window.as_ref();
        let on = on.filter(|i| !i.name.trim().is_empty() && !i.area.is_empty()).cloned();
        let title = window.map_or(String::new(), |w| plain(&w.title));
        Mark { key, window: window.map_or(0, |w| w.hwnd as isize), title, on, is_step, at, told: Whereabouts::Unsure, away: None }
    }

    /// Where its thing is now. None = this look says nothing about it: another window is in front, or nothing could be read.
    fn look(&self, scene: &Scene) -> Option<Whereabouts> {
        let w = scene.window.as_ref().filter(|w| w.hwnd as isize == self.window)?;
        let is_page = plain(&w.title) == self.title;
        let Some(on) = &self.on else { return Some(if is_page { Whereabouts::Unsure } else { Whereabouts::Away }) };
        let is_it = |i: &&Item| i.kind == on.kind && i.name == on.name;
        if let Some(i) = scene.items.iter().find(|i| i.id == on.id) {
            // A box that is filled keeps its name. A button that says something else now is another button.
            return Some(if is_it(&i) || i.can.fill || is_counter(on, i) { Whereabouts::At(i.area) } else { Whereabouts::Gone });
        }
        let mut alike = scene.items.iter().filter(is_it);
        match (alike.next(), alike.next()) {
            // The page was built anew, and there is exactly one like it.
            (Some(i), None) => Some(Whereabouts::At(i.area)),
            _ if !is_page => Some(Whereabouts::Away),
            // The list is not all there is, or there are several like it.
            (Some(_), _) => Some(Whereabouts::Unsure),
            (None, _) if scene.items.is_empty() || scene.more > 0 || scene.thin => Some(Whereabouts::Unsure),
            (None, _) => Some(Whereabouts::Away),
        }
    }
}

/// "Inbox 3" and "Inbox 4" are the same thing.
fn is_counter(a: &Item, b: &Item) -> bool {
    a.kind == b.kind && !plain(&a.name).is_empty() && plain(&a.name) == plain(&b.name)
}

/// "(3) Inbox" and "(4) Inbox" are the same page.
fn plain(title: &str) -> String {
    title.chars().filter(|c| c.is_alphabetic()).collect()
}

/// What the user may want to press, fill or read next. Whole pages and groups are only what these lie in.
fn is_control(i: &Item) -> bool {
    let is_frame = matches!(i.kind, Kind::Document | Kind::Group | Kind::List | Kind::Table | Kind::Tree | Kind::Toolbar | Kind::Menu | Kind::Other);
    !i.area.is_empty() && (i.can.press || i.can.fill || i.can.toggle || i.can.select || i.can.expand || i.can.range) && !is_frame
}

impl Live {
    /// The screen was read again.
    pub(super) fn tidy_marks(&mut self) {
        let face = self.body().face.clone();
        face.controls(self.scene.items.iter().filter(|i| is_control(i)).map(|i| i.area).collect::<Vec<Area>>());
        if self.marks.is_empty() {
            return;
        }
        let (now, is_over, scene) = (self.now(), self.task.is_none(), self.scene.clone());
        self.marks.retain_mut(|m| {
            let seen = m.look(&scene);
            m.away = if seen == Some(Whereabouts::Away) { m.away.or(Some(now)) } else { m.away.filter(|_| seen.is_none()) };
            let is_old = is_over && (!m.is_step && now - m.at > READ || m.away.is_some_and(|since| now - since > MISSED));
            let news = if is_old { Some(Whereabouts::Gone) } else { seen };
            // Where it is, is said again and again: the pixels may have lost it since.
            if let Some(w) = news.filter(|w| *w != m.told || matches!(w, Whereabouts::At(_))) {
                m.told = w;
                face.whereabouts(m.key, w);
            }
            news != Some(Whereabouts::Gone)
        });
        self.rest_if_bare();
    }

    /// Asleep, the screen is only watched for the sake of the notes on it.
    fn rest_if_bare(&mut self) {
        if self.dozing && self.marks.is_empty() {
            self.awake.send_replace(false);
        }
    }

    pub(super) fn unmark(&mut self) {
        self.marks.clear();
        self.rest_if_bare();
        self.body().face.show(Placed { show: Show::Unmark, area: None, key: 0 });
    }

    /// The first thing that a task shows takes the place of what the tasks before it left on the screen.
    pub(super) fn answers(&mut self) {
        if self.task.as_mut().is_some_and(|t| !std::mem::replace(&mut t.answered, true)) {
            self.unmark();
        }
    }
}

#[cfg(test)]
mod tests {
    use glider_core::WindowInfo;

    use super::*;

    fn page(hwnd: u64, title: &str, items: &[(u32, &str, i32)]) -> Scene {
        let items = items.iter().map(|(id, name, y)| Item { id: *id, kind: Kind::Button, name: (*name).into(), area: Area::new(100, *y, 80, 30), ..Item::default() }).collect();
        Scene { window: Some(WindowInfo { hwnd: hwnd as _, title: title.into(), ..WindowInfo::default() }), items, ..Scene::default() }
    }
    fn at(y: i32) -> Option<Whereabouts> {
        Some(Whereabouts::At(Area::new(100, y, 80, 30)))
    }

    #[test]
    fn a_note_goes_with_its_thing_and_is_dropped_when_it_is_another() {
        let times = page(1, "(2) Showtimes", &[(1, "06:30 PM", 300), (2, "09:45 PM", 340)]);
        let m = Mark::new(7, &times, Some(&times.items[0]), false, 0.0);
        assert_eq!(m.look(&times), at(300));
        assert_eq!(m.look(&page(1, "(3) Showtimes", &[(1, "06:30 PM", 40)])), at(40), "scrolled");
        assert_eq!(m.look(&page(1, "Showtimes", &[(9, "06:30 PM", 90)])), at(90), "built anew");
        assert_eq!(m.look(&page(1, "Showtimes", &[(2, "09:45 PM", 300)])), Some(Whereabouts::Away), "scrolled out of sight");
        assert_eq!(m.look(&page(1, "Showtimes", &[(1, "Sold out", 300)])), Some(Whereabouts::Gone), "the note would be a lie");
        assert_eq!(m.look(&page(1, "Seats", &[(5, "Pay", 300)])), Some(Whereabouts::Away), "another tab, perhaps he comes back");
        assert_eq!(m.look(&page(2, "Showtimes", &[(1, "06:30 PM", 300)])), None, "another window is in front");
        assert_eq!(m.look(&Scene::default()), None);
        let two = page(1, "Showtimes", &[(8, "06:30 PM", 90), (9, "06:30 PM", 200)]);
        assert_eq!(m.look(&two), Some(Whereabouts::Unsure), "which of the two?");
        let place = Mark::new(8, &times, None, false, 0.0);
        assert_eq!((place.look(&page(1, "Showtimes", &[])), place.look(&page(1, "Pay", &[]))), (Some(Whereabouts::Unsure), Some(Whereabouts::Away)));
    }

    #[test]
    fn a_counter_in_a_name_changes_nothing_but_a_new_word_does() {
        let before = page(1, "Mail", &[(1, "Inbox 3", 10)]);
        let m = Mark::new(1, &before, Some(&before.items[0]), false, 0.0);
        assert_eq!(m.look(&page(1, "Mail", &[(1, "Inbox 4", 10)])), at(10));
        assert_eq!(m.look(&page(1, "Mail", &[(1, "Sent 4", 10)])), Some(Whereabouts::Gone));
    }
}
