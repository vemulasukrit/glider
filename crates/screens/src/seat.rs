//! Where Glider sits. Plain facts go in; one of six styles and a place on the screen come
//! out. Nothing here knows about windows of Windows, so every rule can be tested.

use glider_ui::Rect;

pub type Spot = (f32, f32);

/// The six looks. There is always exactly one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Style {
    /// Asleep: small, looks in from the top edge.
    #[default]
    Rest,
    /// Awake: a few words under the petals.
    Talk,
    /// Longer work: the last steps.
    Steps,
    /// Something that has to be read.
    Answer,
    /// Shows something: small, next to the user's mouse.
    Mouse,
    /// At work in one window: sits on its top edge.
    Window,
}

impl Style {
    /// Size of the petals.
    pub fn radius(self) -> f32 {
        match self {
            Style::Rest | Style::Mouse => 15.0,
            Style::Window => 20.0,
            _ => 25.0,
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
/// The petals sit this far from the near end of the glass, next to the mouse and on a window.
const NEAR_END: f32 = 26.0;
const ON_WINDOW: f32 = 60.0;
/// The glass lies over the top edge of a window by a little less than half.
const OVERLAP: f32 = 10.0;
/// Room for the three buttons of a window, when Windows does not say.
const BUTTONS: f32 = 138.0;
/// The widest label on a window. There has to be room for it whatever the label is right now,
/// or every new step could send the petals to the top and back.
pub const LABEL: f32 = 276.0;
/// A window needs this much more room than necessary before the petals come. Then they stay
/// until there is really none, also when a hand holds the window right at the limit.
const SURE: f32 = 12.0;
/// The mouse has to rest so long, and so far away, before the petals come after it.
const RESTED: f64 = 0.5;
const FAR: f32 = 180.0;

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
    /// The user's mouse, as [`Minded`] gives it. Only when it is on this screen.
    pub mouse: Option<Spot>,
    /// Places that must stay in sight: what Glider points at, its ink, its bubbles.
    pub marks: Vec<Rect>,
    /// Some of them point at something.
    pub pointing: bool,
    pub window: Option<Room>,
    /// The user wants it at the top of the screen, whatever it does.
    pub always_top: bool,
}

impl Default for Desk {
    fn default() -> Desk {
        Desk { size: crate::bar::LAYER, mouse: None, marks: Vec::new(), pointing: false, window: None, always_top: false }
    }
}

/// What is going on, as far as it decides the style.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Going {
    pub awake: bool,
    pub busy: bool,
    /// How many steps this work has had, with the current one.
    pub steps: usize,
    /// There is something to read.
    pub reading: bool,
    /// It has a short sentence that fits next to the mouse.
    pub sentence: bool,
    /// The user is speaking.
    pub hearing: bool,
    /// Typing, trouble: these need the room at the top.
    pub top: bool,
}

/// Where the petals are, and how the glass hangs under them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Seat {
    pub style: Style,
    /// The middle of the petals.
    pub at: Spot,
    /// The part of the glass that is left of the petals.
    pub side: f32,
    /// Which of the places around the mouse it took.
    pub choice: Option<usize>,
}

impl Seat {
    /// The glass, for words of this size.
    pub fn glass(&self, (w, h): Spot) -> Rect {
        Rect::new(self.at.0 - w * self.side, self.at.1 + self.style.radius() * TUCK, w, h)
    }
    /// Petals and glass together.
    pub fn whole(&self, size: Spot) -> Rect {
        let r = self.style.radius() * REACH;
        self.glass(size).union(Rect::new(self.at.0 - r, self.at.1 - r, r * 2.0, r * 2.0))
    }
}

/// The style for the top of the screen. It always has room.
fn at_top(g: &Going) -> Style {
    if !g.awake && !g.busy && !g.reading && !g.top {
        Style::Rest
    } else if g.top {
        Style::Talk
    } else if g.reading {
        Style::Answer
    } else if g.busy && g.steps >= 2 && !g.hearing {
        Style::Steps
    } else {
        Style::Talk
    }
}

/// The style next to the work, if there is one. Whether there is room is decided later.
fn at_work(g: &Going, d: &Desk) -> Option<Style> {
    if d.always_top || g.top {
        return None;
    }
    if g.busy {
        return (!g.reading && d.window.is_some()).then_some(Style::Window);
    }
    let shows = g.awake && d.pointing && g.sentence && !g.hearing && d.mouse.is_some();
    shows.then_some(Style::Mouse)
}

/// Decides everything. `was` is where it sits now: a place that is still good is kept.
/// `size` says how much room the words of a style need.
pub fn seat(g: &Going, d: &Desk, was: &Seat, mut size: impl FnMut(Style) -> Spot) -> Seat {
    let found = match at_work(g, d) {
        Some(Style::Window) => d.window.and_then(|r| on_window(&r, d, was.style == Style::Window, size(Style::Window))),
        Some(Style::Mouse) => d.mouse.and_then(|m| by_mouse(m, d, was.choice, size(Style::Mouse))),
        _ => None,
    };
    found.unwrap_or_else(|| {
        let style = at_top(g);
        if style != Style::Rest {
            size(style);
        }
        let y = if style == Style::Rest { ASLEEP_Y } else { HIGH };
        Seat { style, at: (d.size.0 * 0.5, y), side: 0.5, choice: None }
    })
}

/// On the top edge, near the right end, left of the buttons.
fn on_window(room: &Room, d: &Desk, sits: bool, (w, h): Spot) -> Option<Seat> {
    let (a, r) = (room.area, Style::Window.radius());
    let right = (a.right() - room.buttons.max(BUTTONS) - EDGE).min(d.size.0 - EDGE);
    let left = (a.x + EDGE).max(EDGE);
    // A longer label grows to the left, so the petals themselves stay where they are.
    let x = right - ON_WINDOW;
    let y = a.y - OVERLAP - r * TUCK;
    let hung = |w: f32| Seat { style: Style::Window, at: (x, y), side: if w <= ON_WINDOW * 2.0 { 0.5 } else { 1.0 - ON_WINDOW / w }, choice: None };
    let (most, more) = (w.max(LABEL), if sits { 0.0 } else { SURE });
    let whole = hung(most).whole((most, h));
    let fits = !room.shut && whole.x >= left + more && whole.y >= 2.0 + more && whole.bottom() <= d.size.1 - EDGE - more;
    fits.then(|| hung(w))
}

/// How far to go sideways and down, nearest first. The first four are right next to the mouse.
const STEPS_AWAY: [Spot; 19] = [
    (0.0, 0.0),
    (0.0, 36.0),
    (36.0, 0.0),
    (36.0, 36.0),
    (0.0, 80.0),
    (80.0, 0.0),
    (80.0, 80.0),
    (0.0, 140.0),
    (140.0, 0.0),
    (140.0, 140.0),
    (0.0, 220.0),
    (220.0, 0.0),
    (220.0, 220.0),
    (0.0, 320.0),
    (320.0, 0.0),
    (320.0, 320.0),
    (0.0, 460.0),
    (460.0, 0.0),
    (460.0, 460.0),
];

/// Place number `n` around the mouse: below right, below left, above right, above left.
fn beside((mx, my): Spot, n: usize, (w, h): Spot) -> Seat {
    let (dx, dy) = STEPS_AWAY[n / 4];
    let (left, above) = (n % 2 == 1, n % 4 >= 2);
    let r = Style::Mouse.radius();
    let near = NEAR_END.min(w * 0.5);
    let x = if left { mx - 10.0 - dx - near } else { mx + 16.0 + dx + near };
    let y = if above { my - 12.0 - dy - h - r * TUCK } else { my + 28.0 + dy };
    let side = near / w.max(1.0);
    Seat { style: Style::Mouse, at: (x, y), side: if left { 1.0 - side } else { side }, choice: Some(n) }
}

/// Places right around the mouse, and places anywhere on the screen after them.
const AROUND: usize = STEPS_AWAY.len() * 4;
const COLUMNS: usize = 16;
const LINES: usize = 12;

/// Place number `n` of a net over the whole screen, for when all is covered around the mouse.
/// The petals do not move when the words get longer.
fn anywhere(n: usize, d: &Desk, (w, h): Spot) -> Seat {
    let r = Style::Mouse.radius();
    let (right, column, line) = (n % 2 == 1, n / 2 % COLUMNS, n / 2 / COLUMNS);
    let near = NEAR_END.min(w * 0.5);
    let x = EDGE + near + (d.size.0 - (EDGE + near) * 2.0) * column as f32 / (COLUMNS - 1) as f32;
    let (top, low) = (EDGE + r * REACH, d.size.1 - EDGE - r * TUCK - h);
    let side = near / w.max(1.0);
    let at = (x, top + (low - top) * line as f32 / (LINES - 1) as f32);
    Seat { style: Style::Mouse, at, side: if right { 1.0 - side } else { side }, choice: Some(AROUND + n) }
}

fn by_mouse(mouse: Spot, d: &Desk, was: Option<usize>, size: Spot) -> Option<Seat> {
    let screen = Rect::new(EDGE, EDGE, d.size.0 - EDGE * 2.0, d.size.1 - EDGE * 2.0);
    let good = |s: &Seat| {
        let all = s.whole(size);
        let seen = all.x >= screen.x && all.y >= screen.y && all.right() <= screen.right() && all.bottom() <= screen.bottom();
        seen && !all.grow(3.0).contains(mouse.0, mouse.1) && !d.marks.iter().any(|m| touch(all.grow(6.0), *m))
    };
    let near = was.filter(|n| *n < AROUND).into_iter().chain(0..AROUND).map(|n| beside(mouse, n, size)).find(good);
    let far = |s: &Seat| (s.at.0 - mouse.0).hypot(s.at.1 - mouse.1);
    let kept = || was.filter(|n| *n >= AROUND).map(|n| anywhere(n - AROUND, d, size)).filter(good);
    let nearest = || (0..COLUMNS * LINES * 2).map(|n| anywhere(n, d, size)).filter(good).min_by(|a, b| far(a).total_cmp(&far(b)));
    near.or_else(kept).or_else(nearest)
}

fn touch(a: Rect, b: Rect) -> bool {
    a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
}

/// The user's mouse, as far as Glider minds it. It is looked at once when the petals come to
/// it, and again only after it has rested far away for a moment. So they never chase it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Minded {
    at: Option<Spot>,
    last: Spot,
    since: f64,
}

impl Minded {
    pub fn at(&self) -> Option<Spot> {
        self.at
    }
    pub fn forget(&mut self) {
        self.at = None;
    }
    /// The petals are not there yet, so it is simply where the mouse is now.
    pub fn follow(&mut self, mouse: Spot, now: f64) {
        *self = Minded { at: Some(mouse), last: mouse, since: now };
    }
    /// `unit` is how many of the numbers in `mouse` make one unit. `held`: the user is on
    /// Glider with the mouse, so it must not run away. True if there is a new place.
    pub fn see(&mut self, mouse: Spot, now: f64, unit: f32, held: bool) -> bool {
        let far = |a: Spot, b: Spot| (a.0 - b.0).hypot(a.1 - b.1) / unit.max(0.1);
        let Some(at) = self.at else {
            self.follow(mouse, now);
            return true;
        };
        if held || far(mouse, self.last) > 2.0 {
            (self.last, self.since) = (mouse, now);
        }
        let moved_on = now - self.since >= RESTED && far(mouse, at) > FAR;
        if moved_on {
            self.at = Some(mouse);
        }
        moved_on
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORDS: Spot = (170.0, 25.0);
    /// It sat nowhere before.
    const NEW: Seat = Seat { style: Style::Rest, at: (0.0, 0.0), side: 0.0, choice: None };

    fn desk() -> Desk {
        Desk { size: (1200.0, 760.0), ..Desk::default() }
    }
    fn showing(mouse: Spot, marks: &[Rect]) -> (Going, Desk) {
        (
            Going { awake: true, sentence: true, ..Going::default() },
            Desk { mouse: Some(mouse), marks: marks.to_vec(), pointing: true, ..desk() },
        )
    }
    fn working(area: Rect) -> (Going, Desk) {
        (Going { awake: true, busy: true, steps: 1, ..Going::default() }, Desk { window: Some(Room { area, ..Room::default() }), ..desk() })
    }
    fn style(g: &Going, d: &Desk) -> Style {
        seat(g, d, &NEW, |_| WORDS).style
    }

    #[test]
    fn what_is_going_on_decides_the_style() {
        let awake = Going { awake: true, ..Going::default() };
        let d = desk();
        assert_eq!(style(&Going::default(), &d), Style::Rest);
        assert_eq!(style(&awake, &d), Style::Talk);
        assert_eq!(style(&Going { busy: true, steps: 1, ..awake }, &d), Style::Talk, "one step is only its label");
        assert_eq!(style(&Going { busy: true, steps: 2, ..awake }, &d), Style::Steps);
        assert_eq!(style(&Going { busy: true, steps: 5, hearing: true, ..awake }, &d), Style::Talk, "the user's words come first");
        assert_eq!(style(&Going { reading: true, ..awake }, &d), Style::Answer);
        assert_eq!(style(&Going { reading: true, busy: true, steps: 4, ..awake }, &d), Style::Answer);

        let (g, d) = showing((500.0, 300.0), &[Rect::new(300.0, 280.0, 80.0, 20.0)]);
        assert_eq!(style(&g, &d), Style::Mouse);
        assert_eq!(style(&Going { busy: true, ..g }, &d), Style::Talk, "not while it works");
        assert_eq!(style(&Going { hearing: true, ..g }, &d), Style::Talk);
        assert_eq!(style(&Going { sentence: false, reading: true, ..g }, &d), Style::Answer, "a long answer needs the card");
        assert_eq!(style(&Going { awake: false, ..g }, &d), Style::Rest);
        assert_eq!(style(&g, &Desk { pointing: false, ..d.clone() }), Style::Talk);
        assert_eq!(style(&g, &Desk { mouse: None, ..d }), Style::Talk);

        let (g, d) = working(Rect::new(200.0, 200.0, 700.0, 400.0));
        assert_eq!(style(&Going { steps: 4, ..g }, &d), Style::Window);
        assert_eq!(style(&Going { reading: true, ..g }, &d), Style::Answer, "a question is never hidden at a window");
        assert_eq!(style(&Going { busy: false, ..g }, &d), Style::Talk);
    }

    #[test]
    fn always_at_the_top_means_always() {
        let top = |d: Desk| Desk { always_top: true, ..d };
        let (g, d) = showing((500.0, 300.0), &[]);
        assert_eq!(seat(&g, &top(d), &NEW, |_| WORDS).at, (600.0, HIGH));
        let (g, d) = working(Rect::new(200.0, 200.0, 700.0, 400.0));
        let s = seat(&Going { steps: 3, ..g }, &top(d), &NEW, |_| WORDS);
        assert_eq!((s.style, s.at), (Style::Steps, (600.0, HIGH)));
    }

    #[test]
    fn next_to_the_mouse_but_never_on_it_on_a_mark_or_off_the_screen() {
        let mut found = 0;
        for mx in (0..=1200).step_by(40) {
            for my in (0..=760).step_by(40) {
                let mouse = (mx as f32, my as f32);
                for marks in [vec![], vec![Rect::new(mouse.0 - 30.0, mouse.1 - 12.0, 220.0, 70.0)], vec![Rect::new(0.0, 300.0, 1200.0, 60.0)]] {
                    for size in [(60.0, 25.0), (170.0, 25.0), (236.0, 55.0)] {
                        let (g, d) = showing(mouse, &marks);
                        let s = seat(&g, &d, &NEW, |_| size);
                        let all = s.whole(size);
                        if s.style != Style::Mouse {
                            continue;
                        }
                        found += 1;
                        assert!(all.x >= 0.0 && all.y >= 0.0 && all.right() <= 1200.0 && all.bottom() <= 760.0, "off the screen: {all:?}");
                        assert!(!all.contains(mouse.0, mouse.1), "under the mouse {mouse:?}: {all:?}");
                        assert!(!marks.iter().any(|m| touch(all, *m)), "covers a mark: {all:?} {marks:?}");
                    }
                }
            }
        }
        assert!(found > 5000, "nearly always there is room: {found}");
        // No room anywhere: it goes to the top instead of covering what it explains.
        let (g, d) = showing((600.0, 400.0), &[Rect::new(0.0, 0.0, 1200.0, 760.0)]);
        assert_eq!(style(&g, &d), Style::Talk);
    }

    #[test]
    fn a_good_place_is_kept_when_the_words_change() {
        let (g, d) = showing((1190.0, 300.0), &[]);
        let first = seat(&g, &d, &NEW, |_| (100.0, 25.0));
        // The mouse is at the right edge, so it went to the left. Shorter words fit on both
        // sides now, but nothing changes sides because of that.
        let again = seat(&g, &d, &first, |_| (40.0, 25.0));
        assert_eq!((again.choice, again.at.1), (first.choice, first.at.1));
        let (g, d) = showing((500.0, 300.0), &[]);
        let one = seat(&g, &d, &Seat { choice: Some(3), ..NEW }, |_| WORDS);
        assert_eq!(one.choice, Some(3));
    }

    #[test]
    fn it_does_not_chase_the_mouse() {
        let mut m = Minded::default();
        assert!(m.see((100.0, 100.0), 0.0, 1.0, false), "it looks once at the start");
        // A long wild trip without a rest.
        let mut t = 0.0;
        for n in 0..200 {
            t += 0.06;
            assert!(!m.see((100.0 + n as f32 * 5.0, 100.0), t, 1.0, false));
        }
        // It rests, but only for a moment, and then goes on.
        assert!(!m.see((1095.0, 100.0), t + 0.4, 1.0, false));
        assert!(!m.see((900.0, 100.0), t + 0.45, 1.0, false));
        assert_eq!(m.at(), Some((100.0, 100.0)));
        // Now it really rests, far away.
        assert!(!m.see((900.0, 101.0), t + 0.9, 1.0, false));
        assert!(m.see((900.0, 100.0), t + 1.0, 1.0, false));
        assert_eq!(m.at(), Some((900.0, 100.0)));
        // Near by, resting for ever changes nothing, also on a screen with more pixels.
        assert!(!m.see((900.0, 270.0), t + 9.0, 1.0, false));
        assert!(!m.see((900.0, 270.0), t + 99.0, 1.0, false));
        assert!(!m.see((900.0, 400.0), t + 100.0, 2.0, false));
        assert!(!m.see((900.0, 400.0), t + 109.0, 2.0, false));
    }

    #[test]
    fn it_never_runs_away_from_a_mouse_that_is_on_it() {
        let mut m = Minded::default();
        m.see((100.0, 100.0), 0.0, 1.0, false);
        for n in 0..100 {
            assert!(!m.see((400.0, 100.0), n as f64 * 0.06, 1.0, true));
        }
    }

    #[test]
    fn on_a_window_the_buttons_stay_free() {
        for w in [70.0, 100.0, 180.0, 240.0] {
            for buttons in [0.0, 138.0, 190.0] {
                let area = Rect::new(200.0, 200.0, 700.0, 400.0);
                let (g, mut d) = working(area);
                d.window = Some(Room { area, buttons, ..Room::default() });
                let s = seat(&g, &d, &NEW, |_| (w, 25.0));
                assert_eq!(s.style, Style::Window);
                let all = s.whole((w, 25.0));
                assert!(all.right() <= area.right() - buttons.max(BUTTONS), "{all:?}");
                assert!(all.x > area.x && s.glass((w, 25.0)).y < area.y && s.glass((w, 25.0)).bottom() > area.y, "on the edge: {all:?}");
            }
        }
    }

    #[test]
    fn the_petals_stay_while_the_label_on_a_window_changes() {
        let (g, d) = working(Rect::new(200.0, 200.0, 700.0, 400.0));
        let at = |w: f32| seat(&g, &d, &NEW, |_| (w, 25.0)).at;
        assert!([90.0, 119.0, 140.0, 230.0].into_iter().all(|w| at(w) == at(60.0)));
    }

    #[test]
    fn it_goes_to_the_top_when_there_is_no_edge_to_sit_on() {
        let good = Rect::new(200.0, 200.0, 700.0, 400.0);
        let at = |area: Rect| working(area);
        for (why, area) in [
            ("too close to the top", Rect::new(200.0, 30.0, 700.0, 400.0)),
            ("snapped to the top", Rect::new(0.0, 0.0, 600.0, 760.0)),
            ("too narrow", Rect::new(200.0, 200.0, 260.0, 400.0)),
            ("moved out to the left", Rect::new(-600.0, 200.0, 700.0, 400.0)),
            ("moved out below", Rect::new(200.0, 740.0, 700.0, 400.0)),
        ] {
            let (g, d) = at(area);
            assert_eq!(style(&g, &d), Style::Talk, "{why}");
            assert_eq!(style(&Going { steps: 3, ..g }, &d), Style::Steps, "{why}");
        }
        let (g, mut d) = at(good);
        d.window = Some(Room { area: good, shut: true, ..Room::default() });
        assert_eq!(style(&g, &d), Style::Talk, "maximised or minimised");
        d.window = None;
        assert_eq!(style(&g, &d), Style::Talk, "not known");
        // Half out on the right: it slides along the edge and stays in sight.
        let (g, d) = at(Rect::new(700.0, 200.0, 900.0, 400.0));
        let s = seat(&g, &d, &NEW, |_| WORDS);
        assert!(s.style == Style::Window && s.whole(WORDS).right() <= 1200.0);
    }

    #[test]
    fn when_a_mark_covers_most_of_the_screen_it_sits_where_there_is_room() {
        // Everything but a strip on the right, and a mouse in the middle of it.
        let mark = Rect::new(0.0, 0.0, 950.0, 760.0);
        let (g, d) = showing((300.0, 400.0), &[mark]);
        let s = seat(&g, &d, &NEW, |_| WORDS);
        assert!(s.style == Style::Mouse && !touch(s.whole(WORDS), mark), "{s:?}");
        // It stays there while the mouse goes on a little and the words change.
        let (g, d) = showing((320.0, 380.0), &[mark]);
        let again = seat(&g, &d, &s, |_| (120.0, 25.0));
        assert_eq!((again.choice, again.at), (s.choice, s.at));
    }
}
