//! Clicking, in the kindest way that works: ask the control itself, then send its window
//! a message or tap it with a pretend pen, and only then borrow the user's mouse.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use glider_core::{Area, Button, How, Kind, Outcome, Point, Stop, Target};
use windows::Win32::UI::Input::KeyboardAndMouse::{IsWindowEnabled, VK_CONTROL};
use windows::Win32::UI::WindowsAndMessaging::GetLastActivePopup;

use crate::DeskHands;
use crate::act::{Tried, nap, stopped};
use crate::aim::{Aim, Control, LOOK, not_answering};
use crate::coords::distance;
use crate::crew::NoAnswer;
use crate::desktop::{app_of, is_minimized, is_on_screen, main_window_of, popups_of, reachable_spot, root_hit, show_quietly, visible_area};
use crate::flatten::shorten;
use crate::front::{foreground, has_keyboard};
use crate::input::{self, pointer, send, wait_until_free};
use crate::messages::{self, Listener, listener_at};
use crate::node::{Maker, Node};
use crate::uia::{Element, Fault};
use crate::win::{Handle, hwnd, owner, title};

pub struct Click {
    pub button: Button,
    pub times: u8,
    /// Keys held down meanwhile.
    pub held: Vec<u16>,
}

impl Click {
    pub fn plain() -> Click {
        Click { button: Button::Left, times: 1, held: Vec::new() }
    }
}

/// What a control can be asked to do instead of being clicked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ask {
    Press,
    Toggle,
    Select,
    /// Adds it to what is selected already, or takes it out.
    SelectToo,
    Open,
    Close,
    /// Takes the keyboard, which is all that clicking a text field does.
    Focus,
    /// The way in for screen readers of twenty years ago.
    OldPress,
    Menu,
}

/// What a control answered.
pub enum Answer {
    Done,
    /// It did it, or is still at it, and this is worth knowing.
    DoneBut(String),
    /// It cannot do this.
    No,
}

impl DeskHands {
    pub(crate) fn press(&self, on: Target, click: &Click, stop: &Stop) -> Tried {
        let aim = self.awake(on, stop)?;
        let done = self.press_aim(&aim, click, stop)?;
        if let Target::Id(id) = on {
            self.book().note_use(id);
        }
        Ok(done)
    }

    /// Many buttons are grey for a moment, until the page has checked what was typed. That is waited for, and no longer
    /// than it takes.
    fn awake(&self, on: Target, stop: &Stop) -> Tried<Aim> {
        const PATIENCE: Duration = Duration::from_millis(700);
        let until = Instant::now() + PATIENCE;
        loop {
            let aim = self.aim(on, stop)?;
            if refuse_greyed_out(&aim).is_ok() || Instant::now() >= until {
                return Ok(aim);
            }
            nap(50, stop)?;
        }
    }

    /// A control that glides in or is being scrolled is not where it was read. A real click goes to where it has come to
    /// rest. `None` if it has not moved.
    fn at_rest(&self, aim: &Aim, stop: &Stop) -> Tried<Option<Aim>> {
        const A_FRAME: u64 = 17;
        const PATIENCE: Duration = Duration::from_millis(600);
        let Some(control) = aim.control.as_ref().filter(|_| aim.spot.is_none()) else { return Ok(None) };
        let place = || {
            let element = control.element.clone();
            Ok(self.ask_about(LOOK, stop, move |_| element.shown_place())?.ok())
        };
        let (until, mut last) = (Instant::now() + PATIENCE, place()?);
        loop {
            nap(A_FRAME, stop)?;
            let now = place()?;
            if now == last || Instant::now() >= until {
                last = now;
                break;
            }
            last = now;
        }
        Ok(last.filter(|now| *now != control.node.area && !now.is_empty()).map(|now| {
            let mut moved = aim.clone();
            if let Some(c) = &mut moved.control {
                c.node.area = now;
            }
            moved
        }))
    }

    pub(crate) fn press_aim(&self, aim: &Aim, click: &Click, stop: &Stop) -> Tried {
        refuse_greyed_out(aim)?;
        let way = self.tries.next(aim, click);
        if way == Way::Asked
            && let Some(done) = self.ask_control(aim, click, stop)?
        {
            self.tries.note(aim, click, Way::Asked);
            return Ok(done);
        }
        self.click_by_hand(aim, click, way, stop)
    }

    /// Asks the control itself. `None` if it has no way to do what this click means.
    fn ask_control(&self, aim: &Aim, click: &Click, stop: &Stop) -> Tried<Option<Outcome>> {
        let Some(control) = &aim.control else { return Ok(None) };
        self.front.watch(aim.top, foreground(), Duration::ZERO);
        let asks = asks(&control.node, click, aim.spot.is_some());
        let stays_behind = is_old_and_behind(aim.top, &control.node);
        let is_plain = click.button == Button::Left && click.held.is_empty() && !asks.is_empty();
        if is_plain
            && stays_behind
            && commits_on_leaving(&control.node)
            && click_its_window(aim.top, &control.node, control.node.hwnd, click.times)
        {
            return Ok(Some(Outcome::done(format!("pressed {}", control.words()), How::Message)));
        }
        let again = if click.times > 1 && control.node.kind == Kind::Button { click.times } else { 1 };
        for ask in asks {
            if ask == Ask::Focus && stays_behind {
                continue;
            }
            if matches!(ask, Ask::Select | Ask::SelectToo) && self.picks_in_silence(control, stop)? {
                return Ok(None);
            }
            let Some(mut note) = self.try_asking(aim.top, control, ask, stop)? else { continue };
            for _ in 1..again {
                note = self.try_asking(aim.top, control, ask, stop)?.unwrap_or(note);
            }
            return Ok(Some(Outcome::done(note, How::Direct)));
        }
        Ok(None)
    }

    /// True for a line of an old list or a tab in an old row of tabs. Those can be
    /// picked, but their program never hears of it, so they need a real click.
    fn picks_in_silence(&self, control: &Control, stop: &Stop) -> Tried<bool> {
        if control.node.maker != Maker::Classic || control.node.hwnd != 0 {
            return Ok(false);
        }
        let element = control.element.clone();
        let around = self.ask_about(LOOK, stop, move |client| client.parent(&element))?;
        Ok(around.is_ok_and(|(_, list)| messages::picks_in_silence(list.hwnd)))
    }

    /// The note says what came of it. `None` if nothing did.
    fn try_asking(&self, top: Handle, control: &Control, ask: Ask, stop: &Stop) -> Tried<Option<String>> {
        let (element, maker) = (control.element.clone(), control.node.maker);
        let words = control.words();
        // Some toolkits only believe what was typed into a field once the keyboard leaves it.
        let focus_first = ask != Ask::Focus && control.node.focusable && commits_on_leaving(&control.node) && !is_old_and_behind(top, &control.node);
        let request = move || {
            if focus_first {
                let _ = element.take_keyboard(maker);
            }
            ask.put_to(&element, maker)
        };
        match self.put_to(top, stop, request)? {
            Answer::Done => self.check(control, ask, stop),
            Answer::DoneBut(more) => Ok(Some(format!("pressed {words}; {more}"))),
            Answer::No => Ok(None),
        }
    }

    /// Runs one request to a control. Many programs open a dialog right inside the
    /// request and only answer when it is closed, so an open dialog counts as an answer.
    pub(crate) fn put_to(&self, top: Handle, stop: &Stop, request: impl FnOnce() -> Result<(), Fault> + Send + 'static) -> Tried<Answer> {
        const LONGEST: Duration = Duration::from_millis(2500);
        const AT_LEAST: Duration = Duration::from_millis(120);
        let started = Instant::now();
        let before = Floating::over(top);
        let opened = || started.elapsed() > AT_LEAST && before.what_is_new(top).is_some();
        let busy = || Answer::DoneBut(format!("{} has not answered yet, it may be busy", app_of(top)));
        Ok(match self.crew.ask_unless(LONGEST, Some(stop), Some(&opened), request) {
            Ok(Ok(())) => Answer::Done,
            // It was there a moment ago, so it left because of this, like the OK of a dialog.
            Ok(Err(Fault::Gone)) => Answer::DoneBut("it is gone now".into()),
            Ok(Err(Fault::Disabled)) => return Err(Outcome::failed("it is greyed out right now")),
            Ok(Err(Fault::Slow)) | Err(NoAnswer::TooSlow) => busy(),
            Ok(Err(Fault::Unsupported | Fault::Refused(_))) => Answer::No,
            Err(NoAnswer::Enough) => match before.what_is_new(top).map(title).filter(|t| !t.is_empty()) {
                Some(name) => Answer::DoneBut(format!("\"{}\" opened", shorten(&name, 60))),
                None => Answer::DoneBut("something opened; read the window again".into()),
            },
            Err(NoAnswer::Stopped) => return Err(stopped()),
            Err(NoAnswer::NoThread) => return Err(not_answering(top)),
        })
    }

    /// Makes sure that it really happened, where the control can tell.
    fn check(&self, control: &Control, ask: Ask, stop: &Stop) -> Tried<Option<String>> {
        let words = control.words();
        let was_on = control.node.on;
        Ok(match ask {
            Ask::Press | Ask::OldPress => Some(format!("pressed {words}")),
            Ask::Menu => Some(format!("opened the menu of {words}; read the window to see it")),
            Ask::Toggle => {
                let flipped = self.becomes(control, stop, move |e| Ok(e.is_on()? != was_on))?;
                let state = self.ask_about(LOOK, stop, { let e = control.element.clone(); move |_| e.is_on() })?.ok().flatten();
                let state = state.map_or("partly on", |on| if on { "on" } else { "off" });
                // Asking twice could undo the first time if the program is only slow.
                Some(if flipped { format!("{words} is {state} now") } else { format!("pressed {words}, but it still says {state}") })
            }
            Ask::Select => self.becomes(control, stop, Element::is_selected)?.then(|| format!("{words} is selected now")),
            Ask::SelectToo => Some(format!("changed the selection with {words}")),
            Ask::Open => self.becomes(control, stop, Element::is_open)?.then(|| format!("{words} is open now; read the window to see what is in it")),
            Ask::Close => self.becomes(control, stop, |e| Ok(!e.is_open()?))?.then(|| format!("{words} is closed now")),
            Ask::Focus => self.becomes(control, stop, Element::has_keyboard)?.then(|| format!("the keyboard is in {words} now")),
        })
    }

    /// Waits a moment for a control to get into some state. A control that is gone by
    /// then did what it was asked, or there is nothing left to do about it.
    pub(crate) fn becomes(
        &self,
        control: &Control,
        stop: &Stop,
        state: impl Fn(&Element) -> Result<bool, Fault> + Send + Copy + 'static,
    ) -> Tried<bool> {
        const PATIENCE: Duration = Duration::from_millis(600);
        let until = Instant::now() + PATIENCE;
        loop {
            let element = control.element.clone();
            match self.ask_about(LOOK, stop, move |_| state(&element))? {
                Ok(true) | Err(Fault::Gone) => return Ok(true),
                _ if Instant::now() >= until => return Ok(false),
                _ => nap(25, stop)?,
            }
        }
    }

    /// For what cannot be asked: a real click, without the user's mouse if possible.
    pub(crate) fn click_by_hand(&self, aim: &Aim, click: &Click, way: Way, stop: &Stop) -> Tried {
        let moved = self.at_rest(aim, stop)?;
        let aim = moved.as_ref().unwrap_or(aim);
        let spot = self.spot_on(aim, stop)?;
        let words = aim.words();
        if way != Way::Mouse && click.held.is_empty() && self.click_quietly(aim.top, spot, click, stop)? {
            self.tries.note(aim, click, Way::Quiet);
            return Ok(Outcome::done(format!("clicked {words}; if nothing changed, click it again and Glider uses the mouse"), How::Message));
        }
        self.click_with_mouse(aim.top, spot, click, stop)?;
        self.tries.note(aim, click, Way::Mouse);
        Ok(Outcome::done(format!("clicked {words} with the mouse and put it back"), How::Mouse))
    }

    fn click_quietly(&self, top: Handle, spot: Point, click: &Click, stop: &Stop) -> Tried<bool> {
        let users = foreground();
        let went = match self.ask_window(top, stop, move || listener_at(top, spot))? {
            Some(listener) => messages::click(listener, spot, click.button, click.times),
            None => {
                // With Ctrl or a mouse button held by the user, a tap would mean something else.
                wait_until_free(stop)?;
                root_hit(spot) == top && self.pen.tap(spot, click.button, click.times, stop)?
            }
        };
        if went {
            self.front.watch(top, users, A_MENU_OPENS);
        }
        Ok(went)
    }

    pub(crate) fn click_with_mouse(&self, top: Handle, spot: Point, click: &Click, stop: &Stop) -> Tried<()> {
        let users = foreground();
        let came_forward = self.make_reachable(top, spot, stop)?;
        send(&input::click(spot, pointer(), click.button, click.times, &click.held)).map_err(Outcome::failed)?;
        if !came_forward {
            self.front.watch(top, users, A_MENU_OPENS);
        }
        Ok(())
    }

    /// Makes sure that a real click at this spot lands in the right window, and that the
    /// user holds no key that would change what it means. True if that window had to be
    /// brought to the front.
    pub(crate) fn make_reachable(&self, top: Handle, spot: Point, stop: &Stop) -> Tried<bool> {
        const LOOKS: usize = 8;
        let is_covered = root_hit(spot) != top;
        if is_covered {
            self.bring_forward(top, stop)?;
            for _ in 0..LOOKS {
                if root_hit(spot) == top {
                    break;
                }
                nap(25, stop)?;
            }
        }
        wait_until_free(stop)?;
        // The last look, because the user may have held a key for a while.
        if root_hit(spot) == top {
            return Ok(is_covered);
        }
        let cover = shorten(&title(root_hit(spot)), 60);
        Err(Outcome::failed(format!("another window covers that spot{}", if cover.is_empty() { String::new() } else { format!(": \"{cover}\"") })))
    }

    /// Where a pointer has to go for this target, after scrolling it into view if needed.
    pub(crate) fn spot_on(&self, aim: &Aim, stop: &Stop) -> Tried<Point> {
        if is_minimized(aim.top) {
            show_quietly(aim.top);
            // It is back when it says so, and that is mostly sooner than a quarter of a second.
            let until = Instant::now() + Duration::from_millis(600);
            while is_minimized(aim.top) && Instant::now() < until {
                nap(15, stop)?;
            }
            nap(60, stop)?;
        }
        if let Some(spot) = aim.spot {
            return Ok(spot);
        }
        let Some(control) = &aim.control else { return Err(Outcome::failed("there is nothing to point at")) };
        let mut shown = shown_part(aim.top, &control.node);
        if shown.is_empty() {
            let element = control.element.clone();
            let moved = self.ask_about(LOOK, stop, move |client| {
                element.scroll_here()?;
                std::thread::sleep(Duration::from_millis(120));
                client.look(&element)
            })?;
            shown = moved.map_or(Area::default(), |now| shown_part(aim.top, &now));
        }
        if shown.is_empty() {
            return Err(Outcome::failed(format!("{} is not on the screen right now; scroll to it first", control.words())));
        }
        self.free_part(aim.top, control, shown, stop)
    }

    /// The middle of a control, or another place on it if something lies over the middle.
    fn free_part(&self, top: Handle, control: &Control, shown: Area, stop: &Stop) -> Tried<Point> {
        let middle = reachable_spot(shown, top).unwrap_or(shown.center());
        if root_hit(middle) != top {
            // Behind another window. Who lies over what inside this one can only be seen in front.
            return Ok(middle);
        }
        let (w, h) = (shown.w / 4, shown.h / 4);
        let corners = [(-w, -h), (w, -h), (-w, h), (w, h)].map(|(x, y)| Point::new(shown.center().x + x, shown.center().y + y));
        let places: Vec<Point> = std::iter::once(middle).chain(corners).collect();
        let element = control.element.clone();
        let free = self.ask_about(LOOK, stop, move |client| Ok(places.into_iter().find(|&p| client.is_at(&element, p))))?;
        match free {
            Ok(None) => Err(Outcome::failed(format!("something in the same window lies over {}", control.words()))),
            Ok(Some(place)) => Ok(place),
            // The program does not say what is where, so the middle is the best guess.
            Err(_) => Ok(middle),
        }
    }
}

/// WPF and Windows Forms hand the text of a field on when the keyboard goes elsewhere,
/// which pressing a button without the mouse does not make happen.
pub fn commits_on_leaving(n: &Node) -> bool {
    n.maker == Maker::Wpf || n.class.starts_with("WindowsForms10.")
}

/// True for old Windows controls in a window behind the user's. Asking Windows to give one
/// of those the keyboard would pull its window forward. A click by message does not.
pub fn is_old_and_behind(top: Handle, n: &Node) -> bool {
    n.maker == Maker::Classic && !has_keyboard(top)
}

/// Sends a click straight to the window of an old control. The keyboard moves there as
/// well, but only inside its program, so nothing comes to the front.
pub fn click_its_window(top: Handle, n: &Node, window: Handle, times: u8) -> bool {
    let shown = shown_part(top, n);
    window != 0 && !shown.is_empty() && messages::click(Listener::Control(window), shown.center(), Button::Left, times)
}

/// How long a click may keep its window in front, so that a menu it opens can stay.
const A_MENU_OPENS: Duration = Duration::from_millis(300);

fn shown_part(top: Handle, n: &Node) -> Area {
    if n.offscreen { Area::default() } else { n.area.intersect(visible_area(top)) }
}

pub fn refuse_greyed_out(aim: &Aim) -> Tried<()> {
    // The controls of a window that waits for a dialog often do not know that they are off.
    if !unsafe { IsWindowEnabled(hwnd(aim.top)) }.as_bool()
        && let Some(dialog) = open_dialog(aim.top)
    {
        let name = shorten(&title(dialog), 60);
        return Err(Outcome::failed(format!("the dialog \"{name}\" is open in front of {} and has to be answered first", aim.words())));
    }
    match &aim.control {
        Some(control) if control.node.is_control() && !control.node.enabled => {
            Err(Outcome::failed(format!("{} is greyed out right now and does nothing", control.words())))
        }
        _ => Ok(()),
    }
}

/// The dialog a window waits for.
fn open_dialog(top: Handle) -> Option<Handle> {
    let popup = unsafe { GetLastActivePopup(hwnd(top)) }.0 as Handle;
    (popup != 0 && popup != top && is_on_screen(popup)).then_some(popup)
}

/// Dialogs and menus that are open above a window at one moment.
struct Floating {
    dialog: Option<Handle>,
    menus: Vec<Handle>,
}

impl Floating {
    /// `top` may itself be a menu, whose dialogs belong to the window behind it.
    fn over(top: Handle) -> Floating {
        let main = main_window_of(top);
        Floating { dialog: open_dialog(main), menus: popups_of(main, owner(main).0) }
    }

    fn what_is_new(&self, top: Handle) -> Option<Handle> {
        let now = Floating::over(top);
        let dialog = now.dialog.filter(|_| now.dialog != self.dialog);
        dialog.or_else(|| now.menus.into_iter().find(|m| !self.menus.contains(m)))
    }
}

impl Ask {
    fn put_to(self, e: &Element, maker: Maker) -> Result<(), Fault> {
        match self {
            Ask::Press => e.press(),
            Ask::Toggle => e.toggle(),
            Ask::Select => e.select(),
            Ask::SelectToo => e.select_too(),
            Ask::Open => e.open(),
            Ask::Close => e.close(),
            Ask::Focus => e.take_keyboard(maker),
            Ask::OldPress => e.old_style_press(),
            Ask::Menu => e.open_menu(),
        }
    }

    /// Whether the control says that it can do this. What it does not say is tried.
    fn is_offered(self, n: &Node) -> bool {
        match self {
            Ask::Press => n.can.press,
            Ask::Toggle => n.can.toggle,
            Ask::Select | Ask::SelectToo => n.can.select,
            Ask::Open | Ask::Close => n.can.expand,
            Ask::Focus => n.focusable,
            Ask::OldPress | Ask::Menu => true,
        }
    }
}

/// What to ask a control for, best first, so that it does the same as this click would.
/// Empty if only a real click will do.
fn asks(n: &Node, click: &Click, by_spot: bool) -> Vec<Ask> {
    let wanted = match (click.button, &click.held[..], click.times) {
        (Button::Right, [], 1) => vec![Ask::Menu],
        (Button::Left, [], 1) => for_one_click(n, by_spot),
        (Button::Left, [], 2) => for_double_click(n),
        (Button::Left, [ctrl], 1) if *ctrl == VK_CONTROL.0 => vec![Ask::SelectToo],
        _ => Vec::new(),
    };
    wanted.into_iter().filter(|a| a.is_offered(n)).collect()
}

fn for_one_click(n: &Node, by_spot: bool) -> Vec<Ask> {
    use Ask::*;
    let unfold = if n.open == Some(true) { Close } else { Open };
    // In a list of files "press" means open, which takes a double click there.
    let press_is_a_click = matches!(n.maker, Maker::Web | Maker::Xaml);
    match n.kind {
        _ if by_spot && place_matters(n) => vec![],
        Kind::Check => vec![Toggle, Press, OldPress],
        Kind::Radio => vec![Select, Press, OldPress],
        Kind::Tab if n.maker == Maker::Web => vec![Press, Select, OldPress],
        Kind::Tab => vec![Select, Press, OldPress],
        Kind::Edit | Kind::Slider | Kind::Spinner => vec![Focus],
        // A search box with suggestions is a dropdown that can be typed into.
        Kind::Combo if n.can.fill && n.maker == Maker::Web => vec![Focus, unfold],
        Kind::Combo => vec![unfold, Press, OldPress],
        Kind::MenuItem if n.can.expand => vec![unfold, Press, OldPress],
        Kind::TreeItem if n.maker == Maker::Web => vec![Press, Select, unfold],
        Kind::TreeItem => vec![Select],
        Kind::Item | Kind::Row | Kind::Cell if press_is_a_click => vec![Press, Select, OldPress],
        Kind::Item | Kind::Row | Kind::Cell => vec![Select],
        Kind::Button | Kind::Link | Kind::MenuItem => vec![Press, Toggle, unfold, Select, OldPress],
        _ => vec![Press, Toggle, unfold],
    }
}

fn for_double_click(n: &Node) -> Vec<Ask> {
    match n.kind {
        // A page may listen for the double click itself, which only a real one gives it.
        _ if n.maker == Maker::Web => vec![],
        Kind::Button | Kind::Item | Kind::Row => vec![Ask::Press],
        Kind::TreeItem => vec![Ask::Press, if n.open == Some(true) { Ask::Close } else { Ask::Open }],
        _ => vec![],
    }
}

/// True where it makes a difference which part gets clicked: a map, a drawing, a slider,
/// the middle of a text.
fn place_matters(n: &Node) -> bool {
    let big = n.area.w > 160 || n.area.h > 80;
    match n.kind {
        Kind::Slider | Kind::Progress => true,
        Kind::Edit | Kind::Document => n.value.is_some() || n.kind == Kind::Document,
        Kind::Image | Kind::Group | Kind::Other => big,
        _ => false,
    }
}

/// How a click was carried out, from the kindest to the last resort.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Asked,
    /// By message or pen. Some programs ignore those without saying so.
    Quiet,
    Mouse,
}

/// The last click. When the very same one comes again, the first one did nothing, and
/// the next stronger way is due.
#[derive(Default)]
pub struct Tries(Mutex<Option<LastClick>>);

#[derive(Clone, Copy, Debug)]
struct LastClick {
    top: Handle,
    place: Point,
    button: Button,
    times: u8,
    way: Way,
    when: Instant,
}

impl Tries {
    fn next(&self, aim: &Aim, click: &Click) -> Way {
        let last = *self.0.lock().unwrap_or_else(PoisonError::into_inner);
        way_after(last, &this_click(aim, click, Way::Asked), aim.spot.is_some())
    }

    fn note(&self, aim: &Aim, click: &Click, way: Way) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(this_click(aim, click, way));
    }
}

fn this_click(aim: &Aim, click: &Click, way: Way) -> LastClick {
    let place = aim.control.as_ref().map(|c| c.node.area.center()).or(aim.spot).unwrap_or_default();
    LastClick { top: aim.top, place, button: click.button, times: click.times, way, when: Instant::now() }
}

fn way_after(last: Option<LastClick>, now: &LastClick, by_spot: bool) -> Way {
    const RECENT: Duration = Duration::from_secs(30);
    const SAME_PLACE: f64 = 6.0;
    let Some(last) = last else { return Way::Asked };
    let same = last.top == now.top && last.button == now.button && last.times == now.times && distance(last.place, now.place) <= SAME_PLACE;
    if !same || now.when.duration_since(last.when) > RECENT {
        return Way::Asked;
    }
    match last.way {
        // By its number, pressing "+" three times is just that. Pointing at the spot
        // after that did not work asks for a real click.
        Way::Asked if by_spot => Way::Quiet,
        Way::Asked => Way::Asked,
        Way::Quiet | Way::Mouse => Way::Mouse,
    }
}

#[cfg(test)]
mod tests {
    use glider_core::Can;

    use super::*;

    fn node(kind: Kind, maker: Maker, can: Can) -> Node {
        Node { kind, maker, can, focusable: true, area: Area::new(0, 0, 100, 30), ..Node::default() }
    }

    fn first(n: &Node, times: u8, by_spot: bool) -> Option<Ask> {
        asks(n, &Click { button: Button::Left, times, held: vec![] }, by_spot).first().copied()
    }

    const PRESS: Can = Can { press: true, fill: false, toggle: false, expand: false, select: false, scroll: false, range: false };

    #[test]
    fn a_click_becomes_the_request_that_means_the_same() {
        let file = node(Kind::Item, Maker::Classic, Can { select: true, ..PRESS });
        assert_eq!(first(&file, 1, false), Some(Ask::Select), "one click on a file must not open it");
        assert_eq!(first(&file, 2, false), Some(Ask::Press));
        let card = node(Kind::Item, Maker::Web, Can { select: true, ..PRESS });
        assert_eq!(first(&card, 1, false), Some(Ask::Press));
        assert_eq!(first(&card, 2, false), None, "a page has to see a real double click");
        let check = node(Kind::Check, Maker::Web, Can { toggle: true, ..PRESS });
        assert_eq!(first(&check, 1, true), Some(Ask::Toggle));
        let menu = Node { open: Some(false), ..node(Kind::Button, Maker::Web, Can { press: false, expand: true, ..PRESS }) };
        assert_eq!(first(&menu, 1, false), Some(Ask::Open));
        assert_eq!(first(&Node { open: Some(true), ..menu }, 1, false), Some(Ask::Close));
        let search = node(Kind::Combo, Maker::Web, Can { press: false, fill: true, expand: true, ..PRESS });
        assert_eq!(first(&search, 1, false), Some(Ask::Focus));
    }

    #[test]
    fn where_the_exact_spot_matters_nothing_is_asked() {
        let map = Node { area: Area::new(0, 0, 800, 600), ..node(Kind::Image, Maker::Web, PRESS) };
        assert_eq!(first(&map, 1, true), None);
        assert_eq!(first(&map, 1, false), Some(Ask::Press));
        let text = Node { value: Some("Dear all".into()), ..node(Kind::Edit, Maker::Web, Can { press: false, fill: true, ..PRESS }) };
        assert_eq!(first(&text, 1, true), None, "the caret has to go to that spot");
        assert_eq!(first(&text, 1, false), Some(Ask::Focus));
        assert_eq!(first(&Node { value: None, ..text }, 1, true), Some(Ask::Focus));
        let slider = node(Kind::Slider, Maker::Web, PRESS);
        assert_eq!(first(&slider, 1, true), None);
    }

    #[test]
    fn other_buttons_and_held_keys_are_not_mistaken_for_a_plain_click() {
        let row = node(Kind::Item, Maker::Classic, Can { select: true, ..PRESS });
        let ask = |button, held: &[u16]| asks(&row, &Click { button, times: 1, held: held.to_vec() }, false);
        assert_eq!(ask(Button::Right, &[]), [Ask::Menu]);
        assert_eq!(ask(Button::Middle, &[]), []);
        assert_eq!(ask(Button::Left, &[VK_CONTROL.0]), [Ask::SelectToo]);
        assert_eq!(ask(Button::Left, &[0x10]), [], "shift selects a range, which only a real click can");
        assert_eq!(asks(&row, &Click { button: Button::Left, times: 3, held: vec![] }, false), []);
    }

    #[test]
    fn the_same_click_again_uses_a_stronger_way() {
        let click = |way, x| LastClick { top: 1, place: Point::new(x, 5), button: Button::Left, times: 1, way, when: Instant::now() };
        let now = click(Way::Asked, 5);
        assert_eq!(way_after(None, &now, true), Way::Asked);
        assert_eq!(way_after(Some(click(Way::Asked, 5)), &now, false), Way::Asked, "pressing plus three times is fine");
        assert_eq!(way_after(Some(click(Way::Asked, 8)), &now, true), Way::Quiet);
        assert_eq!(way_after(Some(click(Way::Quiet, 5)), &now, false), Way::Mouse);
        assert_eq!(way_after(Some(click(Way::Mouse, 5)), &now, true), Way::Mouse);
        assert_eq!(way_after(Some(click(Way::Quiet, 90)), &now, true), Way::Asked, "somewhere else");
        assert_eq!(way_after(Some(LastClick { times: 2, ..click(Way::Quiet, 5) }), &now, true), Way::Asked, "another kind of click");
    }
}
