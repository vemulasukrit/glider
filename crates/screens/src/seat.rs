//! Where Glider sits. Plain facts go in; one of three styles and a place on the screen come
//! out. Nothing here knows about windows of Windows, so every rule can be tested.

use glider_ui::Rect;

use crate::bar::{TALL, WIDE};

pub type Spot = (f32, f32);

/// The three looks. There is always exactly one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Style {
    /// Asleep: small, looks in from the top edge.
    #[default]
    Rest,
    /// Awake, at the top of the screen.
    Talk,
    /// At work in one window: sits on its top edge.
    Window,
}

impl Style {
    /// Size of the petals.
    pub fn radius(self) -> f32 {
        match self {
            Style::Rest => 15.0,
            Style::Window => 20.0,
            Style::Talk => 25.0,
        }
    }
}

/// The glass begins this far below the middle of the petals, as a part of their radius.
pub const TUCK: f32 = 0.86;
/// Open petals reach a little further than their radius.
const REACH: f32 = 1.25;
/// Middle of the petals from the top of the screen, awake and asleep.
const HIGH: f32 = 33.0;
const ASLEEP_Y: f32 = 1.0;
/// What stays free at the edge of the screen.
const EDGE: f32 = 8.0;
/// The glass lies over the top edge of a window by a little less than half.
const OVERLAP: f32 = 10.0;
/// Room for the three buttons of a window, when Windows does not say.
const BUTTONS: f32 = 138.0;
/// A window needs this much more room than necessary before the petals come. Then they stay
/// until there is really none, also when a hand holds the window right at the limit.
const SURE: f32 = 12.0;

/// The window Glider works in, in units of the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Room {
    /// Tells one window from another.
    pub id: isize,
    pub area: Rect,
    /// Maximised, minimised or out of sight: there is no edge to sit on.
    pub shut: bool,
    /// Width of its buttons. 0 = not known.
    pub buttons: f32,
}

/// What is around, in units of the screen that Glider is on.
#[derive(Clone, Debug, PartialEq)]
pub struct Desk {
    pub size: Spot,
    pub window: Option<Room>,
    /// The user wants it at the top of the screen, whatever it does.
    pub always_top: bool,
}

impl Default for Desk {
    fn default() -> Desk {
        Desk { size: crate::bar::LAYER, window: None, always_top: false }
    }
}

/// What is going on, as far as it decides the style.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Going {
    pub awake: bool,
    pub busy: bool,
    /// The text box needs the room at the top.
    pub typing: bool,
}

/// Where the petals are. The glass hangs under their middle.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Seat {
    pub style: Style,
    /// The middle of the petals.
    pub at: Spot,
}

impl Seat {
    /// Petals and glass together.
    pub fn whole(&self) -> Rect {
        let r = self.style.radius();
        let glass = Rect::new(self.at.0 - WIDE * 0.5, self.at.1 + r * TUCK, WIDE, TALL);
        glass.union(Rect::new(self.at.0 - r * REACH, self.at.1 - r * REACH, r * REACH * 2.0, r * REACH * 2.0))
    }
}

/// Decides everything. `was` is where it sits now: a place that is still good is kept.
pub fn seat(g: &Going, d: &Desk, was: &Seat) -> Seat {
    let window = d.window.filter(|_| g.busy && !g.typing && !d.always_top);
    window.and_then(|r| on_window(&r, d, was.style == Style::Window)).unwrap_or_else(|| {
        let (style, y) = if g.awake || g.busy || g.typing { (Style::Talk, HIGH) } else { (Style::Rest, ASLEEP_Y) };
        Seat { style, at: (d.size.0 * 0.5, y) }
    })
}

/// On the top edge, near the right end, left of the buttons.
fn on_window(room: &Room, d: &Desk, sits: bool) -> Option<Seat> {
    let a = room.area;
    let right = (a.right() - room.buttons.max(BUTTONS) - EDGE).min(d.size.0 - EDGE);
    let left = (a.x + EDGE).max(EDGE);
    let s = Seat { style: Style::Window, at: (right - WIDE * 0.5, a.y - OVERLAP - Style::Window.radius() * TUCK) };
    let (whole, more) = (s.whole(), if sits { 0.0 } else { SURE });
    let fits = !room.shut && whole.x >= left + more && whole.y >= 2.0 + more && whole.bottom() <= d.size.1 - EDGE - more;
    fits.then_some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NEW: Seat = Seat { style: Style::Rest, at: (0.0, 0.0) };
    const BUSY: Going = Going { awake: true, busy: true, typing: false };

    fn desk(area: Rect) -> Desk {
        Desk { size: (1200.0, 760.0), window: Some(Room { area, ..Room::default() }), always_top: false }
    }

    #[test]
    fn what_is_going_on_decides_the_style() {
        let d = desk(Rect::new(200.0, 200.0, 700.0, 400.0));
        let style = |g: Going, d: &Desk| seat(&g, d, &NEW).style;
        assert_eq!(style(Going::default(), &d), Style::Rest);
        assert_eq!(style(Going { awake: true, ..Going::default() }, &d), Style::Talk);
        assert_eq!(style(BUSY, &d), Style::Window);
        assert_eq!(style(Going { typing: true, ..BUSY }, &d), Style::Talk);
        assert_eq!(style(BUSY, &Desk { always_top: true, ..d.clone() }), Style::Talk);
        assert_eq!(style(BUSY, &Desk { window: None, ..d }), Style::Talk);
    }

    #[test]
    fn on_a_window_the_buttons_stay_free_and_all_of_it_is_on_the_screen() {
        for x in [-600.0, 0.0, 300.0, 900.0] {
            for buttons in [0.0, 200.0] {
                let mut d = desk(Rect::new(x, 200.0, 700.0, 400.0));
                d.window.as_mut().unwrap().buttons = buttons;
                let s = seat(&BUSY, &d, &NEW);
                let r = s.whole();
                assert!(r.x >= 0.0 && r.right() <= 1200.0, "{x}: {r:?}");
                assert!(s.style == Style::Talk || r.right() <= x + 700.0 - buttons.max(BUTTONS), "{x}: {r:?}");
            }
        }
    }

    #[test]
    fn it_goes_to_the_top_when_there_is_no_edge_to_sit_on() {
        let at = |area: Rect| seat(&BUSY, &desk(area), &NEW).style;
        assert_eq!(at(Rect::new(0.0, 0.0, 1200.0, 720.0)), Style::Talk, "maximised by hand");
        assert_eq!(at(Rect::new(200.0, 20.0, 700.0, 400.0)), Style::Talk, "too high");
        assert_eq!(at(Rect::new(200.0, 200.0, 240.0, 400.0)), Style::Talk, "too narrow");
        assert_eq!(at(Rect::new(200.0, 755.0, 700.0, 400.0)), Style::Talk, "nearly out of sight");
        let mut shut = desk(Rect::new(200.0, 200.0, 700.0, 400.0));
        shut.window.as_mut().unwrap().shut = true;
        assert_eq!(seat(&BUSY, &shut, &NEW).style, Style::Talk);
    }
}
