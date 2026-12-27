//! The petals and their glass on the real screen. The drawing never catches the mouse; three
//! small empty windows lie exactly over what is seen and do that. The layer is small and goes
//! wherever the petals go: over the top edge, on a window, to another screen.

use anyhow::Result;
use glider_core::{Area, Point, Screen};
use glider_screens::bar::{ANCHOR, Bar, Facts, LAYER, Tap};
use glider_screens::orb::Beat;
use glider_screens::seat::{Desk, Room, Seat, Style};
use glider_shell::{Kind, Pane};
use glider_ui::{Canvas, Event, Rect, Reply};

use crate::glass::Look;
use crate::kit::{Due, Kit, to_desktop, to_units};
use crate::seek::Found;

/// One screen, and what is on it that the petals must know.
#[derive(Clone, Debug, Default)]
pub struct Ground {
    pub area: Area,
    pub scale: f32,
    pub main: bool,
}

impl Ground {
    pub fn of(s: &Screen) -> Ground {
        Ground { area: s.area, scale: s.scale, main: s.main }
    }
    fn px(&self, (x, y): (f32, f32)) -> (f32, f32) {
        (self.area.x as f32 + x * self.scale, self.area.y as f32 + y * self.scale)
    }
    fn same(&self, o: &Ground) -> bool {
        self.area == o.area && self.scale == o.scale
    }
}

pub struct OrbView {
    pub bar: Bar,
    pub facts: Facts,
    pub due: Due,
    pane: Pane,
    catch: [Pane; 3],
    canvas: Canvas,
    look: Option<Look>,
    /// Pixels per unit of the layer. While it flies to a screen with another scale it keeps
    /// the old one until it is there.
    scale: f32,
    /// The screen it is on, or on its way to. The bar counts in units of this screen.
    on: Ground,
    crossing: bool,
    /// Which of the catching windows the mouse is in.
    inside: isize,
    /// The windows are new, and the user was typing into the old one.
    retype: bool,
    /// The window that had the keyboard before the user typed here.
    before: isize,
}

/// The layer, so that the middle of the petals is at `at` on the desktop.
fn layer_at(at: (f32, f32), k: f32) -> Area {
    let (x, y) = ((at.0 - ANCHOR.0 * k).round() as i32, (at.1 - ANCHOR.1 * k).round() as i32);
    Area::new(x, y, (LAYER.0 * k).round() as i32, (LAYER.1 * k).round() as i32)
}

fn panes(kit: &Kit, area: Area) -> Result<(Pane, [Pane; 3], Option<Look>)> {
    let pane = kit.pane(Kind::Ink, area, "Glider")?;
    let small = Area::new(area.x, area.y, 1, 1);
    let catch = [kit.pane(Kind::Float, small, "Glider")?, kit.pane(Kind::Float, small, "Glider")?, kit.pane(Kind::Float, small, "Glider")?];
    Ok((pane, catch, kit.look(area)))
}

/// What the bar has to know about one screen.
fn desk_on(g: &Ground, window: Option<&Found>, always_top: bool) -> Desk {
    Desk {
        size: (g.area.w as f32 / g.scale, g.area.h as f32 / g.scale),
        window: window.map(|w| Room { id: w.id, area: to_units(w.area, (g.area.x, g.area.y), g.scale), shut: w.shut, buttons: w.buttons as f32 / g.scale }),
        always_top,
    }
}

/// Finds the screen for what is going on, and leaves its desk in the facts. Work in a window happens where the window
/// is; everything else on the main screen. `was` is where it sits now, and on which screen.
fn choose(f: &mut Facts, was: (&Seat, Option<usize>), all: &[Ground], window: Option<&Found>, always_top: bool) -> usize {
    let main = all.iter().position(|g| g.main).unwrap_or(0);
    // A window may reach over two screens. It belongs to the one that has most of it. While the
    // petals sit on it, it takes clearly more than half to bring them to the other screen.
    let stays = was.1.filter(|_| was.0.style == Style::Window);
    let most = |w: &Found| {
        let part = |n: usize| {
            let i = all[n].area.intersect(w.area);
            i.w as i64 * i.h as i64 * if stays == Some(n) { 3 } else { 2 }
        };
        (0..all.len()).max_by_key(|n| part(*n)).filter(|n| part(*n) > 0)
    };
    let on_window = window.and_then(most);
    if let Some(n) = on_window {
        f.desk = desk_on(&all[n], window, always_top);
        if f.seat(was.0).style == Style::Window {
            return n;
        }
    }
    f.desk = desk_on(&all[main], window.filter(|_| on_window == Some(main)), always_top);
    main
}

impl OrbView {
    pub fn new(kit: &Kit, s: &Screen) -> Result<OrbView> {
        let on = Ground::of(s);
        let (pane, catch, look) = panes(kit, layer_at(on.px((s.area.w as f32 / s.scale * 0.5, 0.0)), s.scale))?;
        Ok(OrbView {
            bar: Bar::new(),
            facts: Facts::default(),
            due: Due::default(),
            pane,
            catch,
            canvas: Canvas::new(s.scale),
            look,
            scale: s.scale,
            on,
            crossing: false,
            inside: 0,
            retype: false,
            before: 0,
        })
    }

    /// New windows for the same orb: other screens, another graphics device.
    pub fn remake(&mut self, kit: &Kit, s: &Screen) -> Result<()> {
        // The old copy of the desktop goes first, so there are never two.
        self.look = None;
        self.bar.let_go();
        self.retype = self.facts.typing;
        self.go_to(Ground::of(s));
        (self.scale, self.crossing, self.inside) = (s.scale, false, 0);
        (self.pane, self.catch, self.look) = panes(kit, layer_at(self.at(), self.scale))?;
        self.due = Due::default();
        Ok(())
    }

    /// The middle of the petals, in desktop pixels.
    fn at(&self) -> (f32, f32) {
        self.on.px(self.bar.at())
    }

    /// The bar counts in units of another screen from now on. Nothing moves because of it.
    fn go_to(&mut self, to: Ground) {
        if !self.on.same(&to) {
            let from = &self.on;
            let by = |a: i32, b: i32| (a - b) as f32 / to.scale;
            self.bar.carry(from.scale / to.scale, (by(from.area.x, to.area.x), by(from.area.y, to.area.y)));
            self.crossing = true;
        }
        self.on = to;
    }

    /// The screen it is on, or on its way to.
    pub fn screen(&self) -> Area {
        self.on.area
    }

    /// Looks at everything around it and decides which screen it belongs to.
    pub fn look_around(&mut self, all: &[Ground], window: Option<&Found>, always_top: bool) {
        if all.is_empty() {
            return;
        }
        let old = std::mem::take(&mut self.facts.desk);
        let was = (self.bar.sits(), all.iter().position(|g| g.same(&self.on)));
        let n = choose(&mut self.facts, was, all, window, always_top);
        self.due.dirty |= old != self.facts.desk;
        self.go_to(all[n].clone());
    }

    /// The window that it sits on, for the line round it.
    pub fn sits_on(&self) -> Option<Rect> {
        self.facts.desk.window.filter(|_| self.bar.style() == Style::Window).map(|w| w.area)
    }

    /// Where the pointer lives while it is at home, and what must stay free, in desktop pixels.
    pub fn home(&self) -> ((f32, f32), Vec<Area>) {
        let a = self.pane.area();
        let (x, y) = self.bar.nest();
        let free = self.bar.areas().into_iter().filter(|r| r.w > 0.0).map(|r| to_desktop(r, (a.x, a.y), self.scale)).collect();
        ((a.x as f32 + x * self.scale, a.y as f32 + y * self.scale), free)
    }

    pub fn owns(&self, pane: isize) -> bool {
        self.catch.iter().any(|c| c.id() == pane)
    }

    pub fn event(&mut self, pane: isize, e: Event) -> Reply<Tap> {
        self.due.dirty = true;
        let Some(c) = self.catch.iter().find(|c| c.id() == pane) else { return Reply::default() };
        match e {
            Event::Move { .. } => self.inside = pane,
            // It only went over to the next of the three.
            Event::Leave if self.inside != pane => return Reply::default(),
            Event::Leave => self.inside = 0,
            _ => {}
        }
        // Both move together, so this holds also while everything is on its way.
        let (dx, dy) = ((c.area().x - self.pane.area().x) as f32 / self.scale, (c.area().y - self.pane.area().y) as f32 / self.scale);
        self.bar.event(shifted(e, c.scale() / self.scale, dx, dy))
    }

    /// The user wants to type. The keyboard comes here until `stop_typing`.
    pub fn type_here(&mut self, kit: &Kit) {
        self.facts.typing = true;
        self.bar.ui.focus(glider_screens::bar::ASK);
        if !kit.hidden {
            self.before = self.catch[0].take_focus();
        }
        self.due.dirty = true;
    }
    pub fn stop_typing(&mut self) {
        if std::mem::replace(&mut self.facts.typing, false) {
            self.bar.ui.unfocus();
            Pane::give_focus(std::mem::take(&mut self.before));
            self.due.dirty = true;
        }
    }

    pub fn frame(&mut self, kit: &mut Kit, now: f64) -> Result<()> {
        let dt = self.due.step(now);
        if self.scale != self.on.scale && (!self.crossing || self.on.area.contains(self.point())) {
            self.scale = self.on.scale;
        }
        self.bar.roams = self.crossing;
        self.canvas.clear(self.scale);
        let (facts, canvas) = (&self.facts, &mut self.canvas);
        self.due.beat = kit.write(|b: &mut Bar| &mut b.ui, &mut self.bar, |b| b.frame(facts, canvas, dt));

        let area = layer_at(self.at(), self.scale);
        let resized = (area.w, area.h) != (self.pane.area().w, self.pane.area().h);
        self.pane.place(area)?;
        if resized {
            self.look = None;
            self.look = kit.look(area);
        }
        if let Some(l) = &self.look {
            l.pause(!self.facts.awake);
            l.follow(area);
        }
        kit.draw(&mut self.pane, &self.canvas, self.look.as_ref().filter(|_| self.facts.awake))?;
        kit.show(&mut self.pane, true);
        let corner = (area.x, area.y);
        for (c, r) in self.catch.iter_mut().zip(self.bar.areas()) {
            let seen = r.intersect(Rect::new(0.0, 0.0, LAYER.0, LAYER.1));
            if seen.w > 0.5 && seen.h > 0.5 {
                c.place(to_desktop(seen, corner, self.scale))?;
            }
            let there = seen.w > 0.5 && seen.h > 0.5;
            kit.show(c, there);
            if !there && self.inside == c.id() {
                // It went away under the mouse.
                self.inside = 0;
                self.bar.let_go();
                self.due.dirty = true;
            }
        }
        if std::mem::take(&mut self.retype) && self.facts.typing && !kit.hidden {
            self.catch[0].take_focus();
        }
        if self.crossing && (self.due.beat != Beat::Full || self.arrived()) {
            self.crossing = false;
            self.due.dirty = true; // Once more, cut off at the edge of the new screen.
        }
        Ok(())
    }

    /// Notices that the desktop has moved behind the glass.
    pub fn look_behind(&mut self) {
        self.due.fresh = self.facts.awake && self.look.as_ref().is_some_and(Look::has_news);
    }

    fn point(&self) -> Point {
        let (x, y) = self.at();
        Point::new(x as i32, y as i32)
    }

    /// Everything that is seen is on the new screen.
    fn arrived(&self) -> bool {
        self.home().1.into_iter().all(|a| a.intersect(self.on.area) == a)
    }

    /// Other programs can push themselves in front of it.
    pub fn raise(&self) {
        self.pane.raise();
        self.catch.iter().filter(|c| c.is_shown()).for_each(Pane::raise);
    }

    pub fn canvas(&self) -> &Canvas {
        &self.canvas
    }
    pub fn area(&self) -> Area {
        self.pane.area()
    }
    pub fn set_recorded(&mut self, kit: &Kit) {
        self.pane.set_recorded(kit.recorded);
        for c in &self.catch {
            c.set_recorded(kit.recorded);
        }
        self.look = kit.look(self.pane.area());
        self.due.dirty = true;
    }
}

/// An event of a small window, told in the numbers of the layer: times `k`, then further.
pub fn shifted(e: Event, k: f32, dx: f32, dy: f32) -> Event {
    let (px, py) = (|x: f32| x * k + dx, |y: f32| y * k + dy);
    match e {
        Event::Move { x, y } => Event::Move { x: px(x), y: py(y) },
        Event::Down { x, y, clicks, shift } => Event::Down { x: px(x), y: py(y), clicks, shift },
        Event::Up { x, y } => Event::Up { x: px(x), y: py(y) },
        Event::Alt { x, y } => Event::Alt { x: px(x), y: py(y) },
        Event::Wheel { x, y, dy: turn } => Event::Wheel { x: px(x), y: py(y), dy: turn },
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glider_core::Status;

    /// It sat nowhere before.
    const NEW: (&Seat, Option<usize>) = (&Seat { style: Style::Rest, at: (0.0, 0.0) }, None);

    /// A laptop at 125% and a sharper screen at 200% on its left, a little higher.
    fn two() -> Vec<Ground> {
        vec![
            Ground { area: Area::new(0, 0, 1920, 1200), scale: 1.25, main: true },
            Ground { area: Area::new(-3840, -300, 3840, 2160), scale: 2.0, main: false },
        ]
    }
    fn working() -> Facts {
        Facts { awake: true, mic: true, away: true, status: Status::Working { label: "Checking week 51".into() }, ..Facts::default() }
    }
    fn found(area: Area) -> Found {
        Found { id: 5, area, ..Found::default() }
    }

    #[test]
    fn it_goes_to_the_screen_where_the_window_is() {
        let (all, mut f) = (two(), working());
        let w = found(Area::new(-3000, 300, 1600, 1000));
        assert_eq!(choose(&mut f, NEW, &all, Some(&w), false), 1);
        assert_eq!(f.desk.size, (1920.0, 1080.0));
        assert_eq!(f.desk.window.unwrap().area, Rect::new(420.0, 300.0, 800.0, 500.0));
        // Most of it is on the laptop now.
        let w = found(Area::new(-200, 300, 1600, 800));
        assert_eq!(choose(&mut f, NEW, &all, Some(&w), false), 0);
        // Half and half: it stays on the screen where it sits already.
        let w = found(Area::new(-850, 300, 1600, 800));
        let sits = Seat { style: Style::Window, ..*NEW.0 };
        assert_eq!([0, 1].map(|n| choose(&mut f, (&sits, Some(n)), &all, Some(&w), false)), [0, 1]);
        // Maximised over there: the top of the main screen.
        let w = Found { shut: true, ..found(Area::new(-3840, -300, 3840, 2160)) };
        assert_eq!(choose(&mut f, NEW, &all, Some(&w), false), 0);
        assert_eq!(f.seat(NEW.0).style, Style::Talk);
        // Moved to where no screen is.
        let w = found(Area::new(9000, 9000, 800, 600));
        assert_eq!(choose(&mut f, NEW, &all, Some(&w), false), 0);
        assert!(f.desk.window.is_none());
        let w = found(Area::new(-3000, 300, 1600, 1000));
        assert_eq!(choose(&mut f, NEW, &all, Some(&w), true), 0, "always at the top");
        assert_eq!(f.seat(NEW.0).style, Style::Talk);
    }

    #[test]
    fn nothing_moves_when_the_numbers_change() {
        let all = two();
        let (from, to) = (&all[0], &all[1]);
        let mut bar = Bar::new();
        let f = Facts { desk: Desk { size: (1536.0, 960.0), ..Desk::default() }, ..Facts::default() };
        bar.frame(&f, &mut Canvas::new(1.25), 0.016);
        let before = from.px(bar.at());
        let by = |a: i32, b: i32| (a - b) as f32 / to.scale;
        bar.carry(from.scale / to.scale, (by(from.area.x, to.area.x), by(from.area.y, to.area.y)));
        let after = to.px(bar.at());
        assert!((before.0 - after.0).abs() < 0.01 && (before.1 - after.1).abs() < 0.01, "{before:?} {after:?}");
    }

    #[test]
    fn the_layer_holds_the_petals_at_one_spot() {
        for k in [1.0, 1.25, 1.5, 2.0] {
            let a = layer_at((-700.0, 33.0 * k), k);
            assert!((a.x as f32 + ANCHOR.0 * k + 700.0).abs() <= 0.5 && (a.y as f32 + ANCHOR.1 * k - 33.0 * k).abs() <= 0.5);
        }
    }

    /// Real windows that are never shown.
    fn real(all: &[Ground]) -> (glider_shell::Pump, Kit, OrbView) {
        let pump = glider_shell::Pump::new().unwrap();
        let kit = Kit {
            gpu: glider_ui::Gpu::new().unwrap(),
            fonts: glider_ui::Fonts::new(),
            eyes: glider_eyes::ScreenEyes::start(Default::default()).unwrap(),
            waker: pump.waker(),
            start: std::time::Instant::now(),
            pretend: Some(0.0),
            hidden: true,
            recorded: false,
        };
        let o = OrbView::new(&kit, &screen(&kit, &all[0])).unwrap();
        (pump, kit, o)
    }
    fn screen(kit: &Kit, g: &Ground) -> Screen {
        let mut s = glider_core::Eyes::screens(&kit.eyes).into_iter().next().unwrap();
        (s.area, s.scale, s.main) = (g.area, g.scale, true);
        s
    }
    fn run(o: &mut OrbView, kit: &mut Kit, all: &[Ground], window: Option<&Found>, now: &mut f64, frames: usize) {
        for _ in 0..frames {
            *now += 1.0 / 60.0;
            kit.pretend = Some(*now);
            o.look_around(all, window, false);
            if o.due.is_now(*now) {
                o.frame(kit, *now).unwrap();
            }
        }
    }

    /// The real windows, never shown: they follow the petals to another screen, always lie
    /// over what is painted, and a press on stop counts on the way.
    #[test]
    fn the_real_windows_follow_and_catch_presses_on_the_way() {
        let all = two();
        let (_pump, mut kit, mut o) = real(&all);
        o.facts = working();
        let mut now = 0.0;
        let (mut presses, mut tried) = (0, 0);
        let places = [
            None,
            Some(found(Area::new(300, 300, 900, 700))),
            Some(found(Area::new(340, 330, 900, 700))),
            Some(found(Area::new(-3000, 300, 1600, 1000))),
            None,
        ];
        for window in places {
            for frame in 0..150 {
                now += 1.0 / 60.0;
                kit.pretend = Some(now);
                o.look_around(&all, window.as_ref(), false);
                if o.due.is_now(now) {
                    o.frame(&mut kit, now).unwrap();
                }
                let (k, layer) = (o.scale, o.area());
                for (c, r) in o.catch.iter().zip(o.bar.areas()) {
                    if r.w > 0.5 {
                        assert_eq!(c.area(), to_desktop(r, (layer.x, layer.y), k), "it catches what is seen");
                    }
                }
                let (home, at) = (o.home().0, o.at());
                assert!((home.0 - at.0).abs() <= 1.0 && (home.1 - at.1).abs() <= 1.0, "the pointer's home is with the petals");
                let glass = &o.catch[1];
                if frame % 10 == 9 && o.bar.areas()[1].w > 60.0 {
                    tried += 1;
                    // Only the way out lies behind the stop button.
                    let (w, h) = (glass.area().w as f32 / glass.scale(), glass.area().h as f32 / glass.scale());
                    let (id, x, y) = (glass.id(), w - 33.5 * k / glass.scale(), h * 0.5);
                    o.event(id, Event::Down { x, y, clicks: 1, shift: false });
                    presses += (o.event(id, Event::Up { x, y }).messages == [Tap::Stop]) as u32;
                }
            }
            let want = if window.is_some() { Style::Window } else { Style::Talk };
            assert_eq!(o.bar.style(), want);
            assert!(!o.crossing && o.on.area.contains(o.point()));
            assert_eq!((o.scale, o.on.scale), if window.is_some_and(|w| w.area.x < 0) { (2.0, 2.0) } else { (1.25, 1.25) });
        }
        assert_eq!(presses, tried, "every press on stop counts");
        assert!(o.catch.iter().all(|c| !c.is_shown()));
    }

    #[test]
    fn events_of_a_small_window_are_told_in_numbers_of_the_layer() {
        assert_eq!(shifted(Event::Move { x: 10.0, y: 4.0 }, 1.0, 300.0, 57.0), Event::Move { x: 310.0, y: 61.0 });
        // The small window is on the sharper screen already, the layer still has the old scale.
        assert_eq!(shifted(Event::Up { x: 10.0, y: 4.0 }, 1.6, 0.0, 0.0), Event::Up { x: 16.0, y: 6.4 });
    }

    #[test]
    fn a_window_between_two_screens_does_not_throw_it_from_one_to_the_other() {
        // 100% on the left, 150% on the right.
        let all = vec![
            Ground { area: Area::new(0, 0, 1920, 1080), scale: 1.0, main: true },
            Ground { area: Area::new(1920, 0, 2880, 1620), scale: 1.5, main: false },
        ];
        let (_pump, mut kit, mut o) = real(&all);
        o.facts = working();
        let (mut now, mut changes, mut was) = (0.0, 0, o.screen());
        // Slowly over the line, with a hand that is not quite still.
        for n in 0..240 {
            let shake = [0, 14, -9, 11, -13][n % 5];
            let w = found(Area::new(1200 + n as i32 * 2 + shake, 300, 900, 600));
            run(&mut o, &mut kit, &all, Some(&w), &mut now, 2);
            changes += (o.screen() != was) as u32;
            was = o.screen();
            let (layer, at) = (o.area(), o.at());
            assert!((layer.x as f32 + ANCHOR.0 * o.scale - at.0).abs() <= 1.0, "petals and layer belong together");
        }
        assert_eq!(changes, 1);
        run(&mut o, &mut kit, &all, Some(&found(Area::new(2600, 300, 900, 600))), &mut now, 120);
        assert_eq!((o.scale, o.screen(), o.crossing), (1.5, all[1].area, false));
        // The window is closed while they sit on it, over there.
        run(&mut o, &mut kit, &all, None, &mut now, 150);
        assert_eq!((o.bar.style(), o.scale, o.screen(), o.sits_on()), (Style::Talk, 1.0, all[0].area, None));
    }

    #[test]
    fn new_windows_forget_the_mouse_that_was_on_the_old_ones() {
        let all = two();
        let (_pump, mut kit, mut o) = real(&all);
        let mut now = 0.0;
        o.facts = Facts { awake: true, mic: true, ..Facts::default() };
        run(&mut o, &mut kit, &all, None, &mut now, 60);
        let id = o.catch[1].id();
        o.event(id, Event::Move { x: 20.0, y: 10.0 });
        o.event(id, Event::Down { x: 20.0, y: 10.0, clicks: 1, shift: false });
        let s = screen(&kit, &all[0]);
        o.remake(&kit, &s).unwrap();
        run(&mut o, &mut kit, &all, None, &mut now, 60);
        assert_eq!((o.bar.style(), o.scale), (Style::Talk, 1.25));
    }

    #[test]
    fn nothing_is_drawn_while_nothing_happens() {
        let all = two();
        let (_pump, mut kit, mut o) = real(&all);
        let mut now = 0.0;
        run(&mut o, &mut kit, &all, None, &mut now, 240);
        for n in 0..50 {
            o.look_around(&all, None, false);
            assert!(!o.due.is_now(now + n as f64) && o.due.next(now).is_none());
        }
    }
}
