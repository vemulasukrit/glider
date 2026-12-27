//! Typing, in the quietest way a field takes: ask it, send its window a message, and
//! only then use the real keyboard.
//!
//! A typed line break can send a half finished chat message, so text with line breaks is
//! never typed. It is pasted, and the user's clipboard is given back right after.

use std::time::{Duration, Instant};

use glider_core::{Blocked, How, Kind, Outcome, Stop, Target};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_BACK, VK_RETURN};

use crate::DeskHands;
use crate::act::{Tried, nap};
use crate::aim::{Aim, Control, LOOK, control_from, named, not_answering};
use crate::clipboard::{Lent, lend};
use crate::desktop::{HIDDEN, info};
use crate::flatten::{Names, shorten};
use crate::front::{foreground, has_keyboard};
use crate::messages::{self, page_around};
use crate::node::{Maker, Node, inside};
use crate::patterns::Over;
use crate::press::{Click, click_its_window, commits_on_leaving, is_old_and_behind, refuse_greyed_out};
use crate::uia::{Client, Element, Fault, Snapshot};
use crate::win::Handle;
use crate::words::says_something;

/// More letters than this are pasted into a page, because rich editors think about every one.
const MOST_LETTERS: usize = 300;
/// Where pasting is not possible, this many are still sent one by one.
const MOST_LETTERS_WITHOUT_PASTE: usize = 3000;

/// How text gets into a field.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    /// Sets the number of a slider or number field.
    Amount(f64),
    /// Sets the whole text at once.
    Fill,
    /// Old text fields take text as a message.
    OldField,
    /// Pages take letters and pasting as messages.
    Page,
    /// The real keyboard.
    Keys,
}

impl DeskHands {
    pub(crate) fn type_text(&self, text: &str, on: Option<Target>, replace: bool, enter: bool, stop: &Stop) -> Tried {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let field = match on {
            Some(on) => self.field_at(on, replace, stop)?,
            None => self.field_in_use(stop)?,
        };
        refuse(&field)?;
        // Letters for the cell of a table always replace what is in it, and nobody means
        // to add digits to a number.
        let is_replaced = |n: &Node| n.is_row() || matches!(n.kind, Kind::Spinner | Kind::Slider);
        let over = match on {
            _ if replace || field.control.as_ref().is_some_and(|c| is_replaced(&c.node)) => Over::Everything,
            Some(Target::Id(_)) => Over::End,
            _ => Over::Caret,
        };
        let mut done = match &field.control {
            _ if text.is_empty() && !replace => Outcome::done("typed nothing", How::Direct),
            Some(list) if is_only_picked_from(&list.node) => self.choose_in(&field, list, &text, stop)?,
            _ => self.put_text(&field, &text, over, stop)?,
        };
        self.remember_caret(&field);
        if enter && done.ok {
            let how = self.press_enter(&field, stop)?;
            done.note.push_str(", then pressed enter");
            done.how = if how == How::Keyboard { how } else { done.how };
        }
        Ok(done)
    }

    /// The field somebody means by pointing at it, at its frame or at its label.
    fn field_at(&self, on: Target, replace: bool, stop: &Stop) -> Tried<Aim> {
        let mut aim = self.aim(on, stop)?;
        let Some(control) = &aim.control else {
            // The program names no controls. A click there is all that can be done.
            self.press_aim(&aim, &Click::plain(), stop)?;
            nap(80, stop)?;
            return Ok(Aim { spot: None, ..aim });
        };
        if takes_text(&control.node) {
            // Pointing into a text that is there already means that place in it.
            let has_text = control.node.kind == Kind::Edit && control.node.value.is_some();
            if aim.spot.is_some() && has_text && !replace && refuse(&aim).is_ok() {
                self.press_aim(&aim, &Click::plain(), stop)?;
            }
            return Ok(aim);
        }
        let (words, around) = (control.words(), control.name.clone());
        let element = control.element.clone();
        let never = never_takes_text(&control.node);
        if let Ok(snapshot) = self.ask_about(LOOK, stop, move |client| client.read_inside(&element))? {
            match &fields_in(&snapshot)[..] {
                [only] => {
                    let mut field = control_from(&snapshot, *only);
                    if !says_something(&field.name) {
                        field.name = around;
                    }
                    aim.control = Some(field);
                }
                [] if never => return Err(Outcome::failed(format!("{words} is not a text field"))),
                [] => {}
                several => {
                    let names = Names::find(&snapshot.nodes);
                    let list: Vec<String> = several.iter().map(|&i| named(snapshot.nodes[i].kind, &names.shown[i])).collect();
                    return Err(Outcome::failed(format!("there are several fields in {words}: {}; say which one", list.join(", "))));
                }
            }
        } else if never {
            return Err(Outcome::failed(format!("{words} is not a text field")));
        }
        Ok(aim)
    }

    /// The field that has the keyboard in the window Glider works in.
    fn field_in_use(&self, stop: &Stop) -> Tried<Aim> {
        let window = self.window_for_keys()?;
        let control = if has_keyboard(window) { self.focused_control(window, stop)? } else { self.field_behind(window, stop)? };
        Ok(Aim { top: window, control: control.filter(|c| takes_text(&c.node)), spot: None })
    }

    /// The window that keys without a target are meant for.
    pub(crate) fn window_for_keys(&self) -> Tried<Handle> {
        use crate::desktop::Front;
        match self.workplace.now(&self.desk) {
            Front::Window(w) => self.may_touch(w.hwnd).map(|()| w.hwnd),
            Front::Hidden => Err(Outcome::failed(HIDDEN)),
            Front::Desktop => Err(Outcome::failed("no window is open that could take keys")),
        }
    }

    /// What has the keyboard right now, if it belongs to this window.
    pub(crate) fn focused_control(&self, window: Handle, stop: &Stop) -> Tried<Option<Control>> {
        let focused = self.ask_about(LOOK, stop, |client| client.focused())?;
        let name = |n: &Node| n.name.clone();
        Ok(focused.ok().filter(|_| has_keyboard(window)).map(|(element, node)| Control { name: name(&node), element, node }))
    }

    /// The field with the caret in a window behind the user's. Pages keep it there. For
    /// others it is the one Glider used last.
    fn field_behind(&self, window: Handle, stop: &Stop) -> Tried<Option<Control>> {
        if page_around(window, info(window).area).is_some()
            && let Ok(snapshot) = self.read_during(window, false, stop)
            && let Some(at) = snapshot.nodes.iter().rposition(|n| n.focused && takes_text(n))
        {
            return Ok(Some(control_from(&snapshot, at)));
        }
        let last = self.caret().clone().filter(|aim| aim.top == window).and_then(|aim| aim.control);
        let Some(control) = last else { return Ok(None) };
        let (element, before) = (control.element, control.node);
        let now = self.ask_about(LOOK, stop, move |client| client.look_anew(&element, before.hwnd, &before.runtime))?;
        Ok(now.ok().map(|(element, node)| Control { element, node, name: control.name }))
    }

    fn remember_caret(&self, field: &Aim) {
        if field.control.is_some() {
            *self.caret() = Some(field.clone());
        }
    }

    pub(crate) fn put_text(&self, field: &Aim, text: &str, over: Over, stop: &Stop) -> Tried {
        let Some(control) = &field.control else {
            self.type_with_keys(field, text, over, stop)?;
            return Ok(Outcome::done(format!("typed into {}; it does not say which field has the keyboard", place_words(field)), How::Keyboard));
        };
        if let Some(done) = self.fill_moment(field, control, text, stop)? {
            return Ok(done);
        }
        let before = self.text_in(control, stop)?;
        // In an empty field every place is the same, and replacing is the surest.
        let over = if before.as_deref() == Some("") { Over::Everything } else { over };
        let is_page = page_around(field.top, control.node.area).is_some() && control.node.maker == Maker::Web;
        for way in ways(&control.node, is_page, over, text) {
            if !self.go(way, field, control, text, over, stop)? {
                continue;
            }
            let (shows, now) = self.wait_for_text(control, &before, text, over, stop)?;
            let words = control.words();
            let how = way.how();
            match shows {
                Shows::It => return Ok(Outcome::done(format!("typed into {words}"), how)),
                Shows::Unknown => return Ok(Outcome::done(format!("typed into {words}; it does not say what is in it now"), how)),
                Shows::Other => {
                    let now = shorten(&now.unwrap_or_default(), 80);
                    return Ok(Outcome::done(format!("typed into {words}; it shows \"{now}\" now"), how));
                }
                // Trying again could put the text in twice, if the program is only slow.
                Shows::NoChange if over != Over::Everything => {
                    return Err(Outcome::failed(format!("typed into {words}, but nothing changed there; read the window again")));
                }
                Shows::NoChange => {}
            }
        }
        Err(Outcome::failed(format!("{} did not take the text", control.words())))
    }

    /// Tries one way. `false` if it is not possible here, so that nothing has happened.
    fn go(&self, way: Way, field: &Aim, control: &Control, text: &str, over: Over, stop: &Stop) -> Tried<bool> {
        let element = control.element.clone();
        self.front.watch(field.top, foreground(), Duration::ZERO);
        let answer = match way {
            Way::Amount(amount) => self.ask_about(LOOK, stop, move |_| element.set_amount(amount))?,
            Way::Fill => {
                self.step_into(field.top, control, stop)?;
                let text = text.to_owned();
                self.ask_about(LOOK, stop, move |_| element.fill(&text))?
            }
            Way::OldField => {
                self.step_into(field.top, control, stop)?;
                let Some(window) = old_field(&control.node) else { return Ok(false) };
                let text = text.to_owned();
                self.ask_window(field.top, stop, move || messages::insert(window, &text, over))?.then_some(()).ok_or(Fault::Slow)
            }
            Way::Page => return self.type_into_page(field, control, text, over, stop),
            Way::Keys => {
                self.front.end();
                return self.type_with_keys(field, text, over, stop).map(|()| true);
            }
        };
        match answer {
            Ok(()) => Ok(true),
            // It may still take the text later, and then it would be in there twice.
            Err(Fault::Slow) => Err(not_answering(field.top)),
            Err(_) => Ok(false),
        }
    }

    /// Some toolkits only believe what is in a field once the keyboard has been there and
    /// moved on, as it does for everybody who uses a mouse.
    fn step_into(&self, top: Handle, control: &Control, stop: &Stop) -> Tried<()> {
        let n = &control.node;
        if !commits_on_leaving(n) {
            return Ok(());
        }
        if is_old_and_behind(top, n) {
            if click_its_window(top, n, old_field(n).unwrap_or(n.hwnd), 1) {
                const TAKES_A_MOMENT: u64 = 40;
                nap(TAKES_A_MOMENT, stop)?;
            }
            return Ok(());
        }
        let (element, maker) = (control.element.clone(), n.maker);
        self.ask_about(LOOK, stop, move |_| element.take_keyboard(maker)).map(drop)
    }

    /// Types into a page, which may be behind other windows.
    fn type_into_page(&self, field: &Aim, control: &Control, text: &str, over: Over, stop: &Stop) -> Tried<bool> {
        let Some(page) = page_around(field.top, control.node.area) else { return Ok(false) };
        if !self.focus_in_page(control, over, stop)? {
            return Ok(false);
        }
        if text.is_empty() {
            return Ok(messages::strike(page, VK_BACK.0));
        }
        let (length, one_line) = (text.chars().count(), !text.contains(['\n', '\t']));
        if !one_line || length > MOST_LETTERS {
            let top = field.top;
            let lent = lend(text, page, stop, || self.ask_window(top, stop, move || messages::paste(top)))?;
            if lent == Lent::Taken || !one_line || length > MOST_LETTERS_WITHOUT_PASTE {
                return Ok(lent == Lent::Taken);
            }
        }
        let letters: Vec<u16> = text.encode_utf16().collect();
        for some in letters.chunks(40) {
            nap(3, stop)?;
            if !messages::write(page, some) {
                return Err(Outcome::blocked(Blocked::Gone, "the window closed while typing"));
            }
        }
        Ok(true)
    }

    /// Puts the caret into a field of a page. Letters travel to the page on another way
    /// than the caret does, so this waits until the caret has arrived.
    pub(crate) fn focus_in_page(&self, control: &Control, over: Over, stop: &Stop) -> Tried<bool> {
        const HANDED_ON_MS: u64 = 60;
        let (element, maker) = (control.element.clone(), control.node.maker);
        let focus = move |_: &Client| if element.has_keyboard()? { Ok(()) } else { element.take_keyboard(maker) };
        if self.ask_about(LOOK, stop, focus)?.is_err() {
            return Ok(false);
        }
        if control.node.in_parts {
            // It hands the keyboard on to the first of its parts.
            return nap(HANDED_ON_MS, stop).map(|()| true);
        }
        if !self.becomes(control, stop, Element::has_keyboard)? {
            return Ok(false);
        }
        if over == Over::Caret {
            return Ok(true);
        }
        let element = control.element.clone();
        match self.ask_about(LOOK, stop, move |_| element.place_caret(over))? {
            Ok(()) => self.becomes(control, stop, move |e| e.caret_is_placed(over)),
            // The parts of a date have no caret. Digits replace what is there.
            Err(Fault::Unsupported) => Ok(control.node.kind == Kind::Spinner),
            Err(_) => Ok(false),
        }
    }

    /// What a field contains. `None` if it does not say.
    fn text_in(&self, control: &Control, stop: &Stop) -> Tried<Option<String>> {
        let element = control.element.clone();
        // A number field of Windows Forms never says what is in it, but the field inside does.
        let inner = old_field(&control.node).filter(|&window| window != control.node.hwnd);
        let text = self.ask_about(LOOK, stop, move |_| match (inner, element.value()) {
            (Some(field), _) => messages::text_of(field).ok_or(Fault::Slow),
            (None, Err(Fault::Unsupported)) => element.amount().map(|a| a.to_string()),
            (None, text) => text,
        })?;
        Ok(text.ok())
    }

    /// Waits until the field shows what was typed, for as long as that may take.
    fn wait_for_text(&self, control: &Control, before: &Option<String>, text: &str, over: Over, stop: &Stop) -> Tried<(Shows, Option<String>)> {
        let patience = Duration::from_millis(900) + Duration::from_millis(4) * text.len().min(2000) as u32;
        let until = Instant::now() + patience;
        loop {
            let now = self.text_in(control, stop)?;
            let shows = compare(before.as_deref(), now.as_deref(), text, over);
            if matches!(shows, Shows::It | Shows::Unknown) || Instant::now() >= until {
                return Ok((shows, now));
            }
            nap(30, stop)?;
        }
    }

    fn press_enter(&self, field: &Aim, stop: &Stop) -> Tried<How> {
        if let Some(control) = &field.control {
            if old_field(&control.node).is_some_and(|window| messages::strike(window, VK_RETURN.0)) {
                return Ok(How::Message);
            }
            if control.node.maker == Maker::Web
                && let Some(page) = page_around(field.top, control.node.area)
                && self.focus_in_page(control, Over::Caret, stop)?
                && messages::strike(page, VK_RETURN.0)
            {
                return Ok(How::Message);
            }
        }
        self.enter_with_keys(field, stop)?;
        Ok(How::Keyboard)
    }
}

impl Way {
    fn how(self) -> How {
        match self {
            Way::Amount(_) | Way::Fill => How::Direct,
            Way::OldField | Way::Page => How::Message,
            Way::Keys => How::Keyboard,
        }
    }
}

/// `"Untitled - Notepad"`, for when nobody knows the field.
fn place_words(field: &Aim) -> String {
    let title = crate::win::title(field.top);
    if says_something(&title) { format!("\"{}\"", shorten(&title, 60)) } else { "that window".into() }
}

/// The fields inside a control, leaving out those that are only parts of another field.
fn fields_in(snapshot: &Snapshot) -> Vec<usize> {
    let nodes = &snapshot.nodes;
    let usable = |n: &Node| takes_text(n) && !matches!(n.kind, Kind::Slider) && n.enabled && !n.offscreen && !n.junk;
    let mut found: Vec<usize> = Vec::new();
    for i in (1..nodes.len()).filter(|&i| usable(&nodes[i])) {
        if !found.iter().any(|&f| inside(nodes, f).contains(&i)) {
            found.push(i);
        }
    }
    found
}

fn takes_text(n: &Node) -> bool {
    match n.kind {
        Kind::Edit | Kind::Combo | Kind::Spinner => true,
        Kind::Slider => n.can.range,
        Kind::Document => n.maker != Maker::Web,
        _ => n.can.fill,
    }
}

/// Things nobody types into, whatever else they may be.
fn never_takes_text(n: &Node) -> bool {
    matches!(n.kind, Kind::Button | Kind::Link | Kind::Check | Kind::Radio | Kind::Tab | Kind::MenuItem | Kind::TreeItem | Kind::Progress)
}

/// A dropdown without a text field: its options can be picked, but not typed.
fn is_only_picked_from(n: &Node) -> bool {
    n.kind == Kind::Combo && !n.can.fill && (n.can.expand || messages::is_plain_dropdown(n.hwnd))
}

/// The window that takes text for this control as a message, if there is one.
fn old_field(n: &Node) -> Option<Handle> {
    match n.kind {
        _ if messages::is_text_field(n.hwnd) => Some(n.hwnd),
        Kind::Combo | Kind::Spinner => messages::text_field_inside(n.hwnd),
        _ => None,
    }
}

fn refuse(field: &Aim) -> Tried<()> {
    let Some(control) = &field.control else { return Ok(()) };
    let n = &control.node;
    if n.password || old_field(n).is_some_and(messages::is_password_field) {
        return Err(Outcome::blocked(Blocked::Password, "that is a password box; only the user may type there"));
    }
    refuse_greyed_out(field)?;
    if n.read_only {
        return Err(Outcome::failed(format!("{} can only be read, not changed", control.words())));
    }
    Ok(())
}

/// The ways to try, kindest first.
fn ways(n: &Node, is_page: bool, over: Over, text: &str) -> Vec<Way> {
    let amount = text.trim().parse::<f64>().ok().filter(|a| a.is_finite() && n.can.range).map(Way::Amount);
    let fill = n.can.fill.then_some(Way::Fill);
    match n.kind {
        Kind::Slider => amount.into_iter().collect(),
        // Setting the amount of a page's number field would not tell the page about it.
        Kind::Spinner if is_page => vec![Way::Page, Way::Keys],
        Kind::Spinner => amount.into_iter().chain(fill).chain([Way::Keys]).collect(),
        _ if old_field(n).is_some() => vec![Way::OldField, Way::Keys],
        // Filling a rich editor changes what it shows, but the page never hears of it.
        _ if is_page => vec![Way::Page, Way::Keys],
        _ if over == Over::Everything => fill.into_iter().chain([Way::Keys]).collect(),
        _ => vec![Way::Keys],
    }
}

/// What a field shows after typing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shows {
    It,
    /// Something changed, but not into the typed text. Phone numbers get their dashes.
    Other,
    NoChange,
    Unknown,
}

/// Spaces and line breaks do not count, because programs keep them in many ways.
fn compare(before: Option<&str>, now: Option<&str>, text: &str, over: Over) -> Shows {
    let Some(now) = now else { return Shows::Unknown };
    let bare = |s: &str| s.chars().filter(|c| !c.is_whitespace() && !matches!(c, '\u{200B}' | '\u{FEFF}')).collect::<String>();
    let (was, is, wanted) = (before.map(bare), bare(now), bare(text));
    let same_number = matches!((now.trim().parse::<f64>(), text.trim().parse::<f64>()), (Ok(a), Ok(b)) if a == b);
    let shows_it = match over {
        Over::Everything => is == wanted || same_number,
        _ => is.contains(&wanted) && was.as_ref() != Some(&is),
    };
    if shows_it {
        Shows::It
    } else if was.is_none_or(|was| was != is) {
        Shows::Other
    } else {
        Shows::NoChange
    }
}

#[cfg(test)]
mod tests {
    use glider_core::Can;

    use super::*;

    fn node(kind: Kind, maker: Maker, can: Can) -> Node {
        Node { kind, maker, can, enabled: true, ..Node::default() }
    }

    const FILL: Can = Can { press: false, fill: true, toggle: false, expand: false, select: false, scroll: false, range: false };

    #[test]
    fn a_page_is_never_filled_behind_its_back() {
        let editor = node(Kind::Edit, Maker::Web, FILL);
        assert_eq!(ways(&editor, true, Over::Everything, "hi"), [Way::Page, Way::Keys]);
        // Firefox tells its pages.
        assert_eq!(ways(&editor, false, Over::Everything, "hi"), [Way::Fill, Way::Keys]);
        assert_eq!(ways(&editor, false, Over::End, "hi"), [Way::Keys], "filling would lose what is there");
    }

    #[test]
    fn numbers_are_set_and_not_typed() {
        let slider = node(Kind::Slider, Maker::Classic, Can { range: true, ..Can::default() });
        assert_eq!(ways(&slider, false, Over::End, " 40 "), [Way::Amount(40.0)]);
        assert_eq!(ways(&slider, false, Over::End, "loud"), []);
        let count = node(Kind::Spinner, Maker::Web, Can { range: true, ..FILL });
        assert_eq!(ways(&count, true, Over::Everything, "7")[0], Way::Page, "the page has to hear of it");
        assert_eq!(ways(&Node { maker: Maker::Xaml, ..count }, false, Over::Everything, "7")[0], Way::Amount(7.0));
    }

    #[test]
    fn what_a_field_shows_is_judged_fairly() {
        let judge = |before, now, text, over| compare(before, now, text, over);
        assert_eq!(judge(Some(""), Some("one\r\ntwo"), "one\ntwo", Over::Everything), Shows::It);
        assert_eq!(judge(Some("old"), Some("old and new"), " and new", Over::End), Shows::It);
        assert_eq!(judge(Some("5551234"), Some("(555) 123-4567"), "5551234567", Over::Everything), Shows::Other);
        assert_eq!(judge(Some("old"), Some("old"), "new", Over::Everything), Shows::NoChange);
        assert_eq!(judge(Some("new"), Some("new"), "new", Over::End), Shows::NoChange, "it was there before");
        assert_eq!(judge(Some("new"), Some("new"), "new", Over::Everything), Shows::It);
        assert_eq!(judge(Some("x"), None, "new", Over::End), Shows::Unknown);
        assert_eq!(judge(Some("old"), Some(""), "", Over::Everything), Shows::It, "cleared");
        assert_eq!(judge(Some("1"), Some("7.0"), "7", Over::Everything), Shows::It);
    }

    #[test]
    fn only_real_fields_take_text() {
        assert!(takes_text(&node(Kind::Edit, Maker::Web, Can::default())));
        assert!(takes_text(&node(Kind::Cell, Maker::Classic, FILL)), "the cell of a spreadsheet");
        assert!(!takes_text(&node(Kind::Document, Maker::Web, Can::default())), "a page is not a field");
        assert!(takes_text(&node(Kind::Document, Maker::Classic, Can::default())), "Word is one big field");
        assert!(!takes_text(&node(Kind::Button, Maker::Web, Can::default())));
        let pick = node(Kind::Combo, Maker::Web, Can { expand: true, ..Can::default() });
        assert!(is_only_picked_from(&pick));
        assert!(!is_only_picked_from(&node(Kind::Combo, Maker::Web, Can { expand: true, ..FILL })));
    }

}
