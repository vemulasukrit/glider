//! From what a model points at to the live control. Everything is looked up again right
//! before it is touched: a number from a list that is a few seconds old may stand for a
//! button that says something else by now.

use std::time::Duration;

use glider_core::{Blocked, Kind, Outcome, Point, Stop, Target};

use crate::DeskHands;
use crate::act::{Tried, stopped};
use crate::book::Card;
use crate::coords::distance;
use crate::crew::NoAnswer;
use crate::desktop::{HIDDEN, app_of, info, is_window, main_window_of, root_hit};
use crate::flatten::{Names, shorten};
use crate::namesakes::{Namesakes, ToldBy, all_words_in, is_beside};
use crate::node::{Maker, Node, inside};
use crate::scene::sighting;
use crate::uia::{Client, Element, Fault, Snapshot};
use crate::win::{Handle, owner, program, title};
use crate::words::{mostly_same, plain, same_apart_from_numbers, says_something, still_says};

/// How long one question about one control may take.
pub const LOOK: Duration = Duration::from_millis(1500);

/// A live control with fresh facts.
#[derive(Clone)]
pub struct Control {
    pub element: Element,
    pub node: Node,
    /// What it is called, also when its program gives it no name.
    pub name: String,
}

impl Control {
    /// `button "Save"`, the way notes for the model call it.
    pub fn words(&self) -> String {
        named(self.node.kind, &self.name)
    }
}

/// What an action is going to touch.
#[derive(Clone)]
pub struct Aim {
    /// The top window it is in.
    pub top: Handle,
    pub control: Option<Control>,
    /// The exact spot, if the model pointed at one instead of naming a control.
    pub spot: Option<Point>,
}

impl Aim {
    pub fn words(&self) -> String {
        match (&self.control, self.spot) {
            (Some(control), _) if says_something(&control.name) => control.words(),
            (_, Some(p)) => format!("the spot {},{}", p.x, p.y),
            (Some(control), None) => control.words(),
            (None, None) => "nothing".into(),
        }
    }
}

pub fn named(kind: Kind, name: &str) -> String {
    if says_something(name) { format!("{} \"{}\"", kind.word(), shorten(name, 60)) } else { format!("{} without a name", kind.word()) }
}

fn gone(note: String) -> Outcome {
    Outcome::blocked(Blocked::Gone, note)
}

impl DeskHands {
    pub(crate) fn aim(&self, on: Target, stop: &Stop) -> Tried<Aim> {
        match on {
            Target::Id(id) => self.aim_at_number(id, stop),
            Target::At(spot) => self.aim_at_spot(spot, stop),
        }
    }

    fn aim_at_number(&self, id: u32, stop: &Stop) -> Tried<Aim> {
        let card = self.book().card(id).cloned();
        let card = card.ok_or_else(|| gone(format!("there is no control [{id}]; read the window again")))?;
        let words = named(card.kind, &card.name);
        if !is_window(card.window) {
            return Err(gone(format!("the window with {words} is closed")));
        }
        self.may_touch(card.window)?;
        self.workplace.note(card.window, &self.desk);
        let now = self.look_again(&card, stop)?;
        match now {
            Some((Fate::Same, aim)) => return Ok(aim),
            // A button that says "Pause" now is not the "Play" the model wanted to press.
            Some((Fate::Changed, aim)) => {
                let says = aim.control.map(|c| shorten(&c.node.name, 60)).unwrap_or_default();
                return Err(gone(format!("the control that was {words} says \"{says}\" now; read the window again")));
            }
            _ => {}
        }
        if let Some(aim) = self.find_again(id, &card, stop)? {
            return Ok(aim);
        }
        match now {
            // Once it was used, a new row is more likely than a new number in the old one.
            Some((Fate::Reused { alike: true }, aim)) if card.is_restless && !card.is_used => Ok(aim),
            Some(_) => Err(gone(format!("{words} belongs to something else now; read the window again"))),
            None => Err(gone(format!("{words} is not there any more; read the window again"))),
        }
    }

    /// The control a number stood for as it is now, and what has become of it. `None` if
    /// it does not exist any more.
    fn look_again(&self, card: &Card<Element>, stop: &Stop) -> Tried<Option<(Fate, Aim)>> {
        let Some(live) = card.live.clone() else { return Ok(None) };
        let (hwnd, runtime) = (card.hwnd, card.runtime.clone());
        let looking = move |client: &Client| {
            let (element, node) = client.look_anew(&live.control, hwnd, &runtime)?;
            let row = live.row.map(|row| client.read_words(&row, true)).transpose()?;
            Ok((element, node, row.map(|row| all_words_in(&row.nodes, 0))))
        };
        match self.ask_about(LOOK, stop, looking)? {
            Ok((_, node, _)) if is_dead(&node) => Ok(None),
            Ok((element, node, row)) => Ok(Some((fate_of(card, &node, row.as_deref()), aim_of(card, element, node)))),
            Err(Fault::Slow) => Err(not_answering(card.window)),
            Err(_) => Ok(None),
        }
    }

    /// Pages throw controls away and make the same ones again. The new one is as good
    /// as the old one, if it is clear which one that is.
    fn find_again(&self, id: u32, card: &Card<Element>, stop: &Stop) -> Tried<Option<Aim>> {
        let snapshot = self.read_during(card.window, true, stop)?;
        let Some((twin, told_by)) = twin_of(card, &snapshot.nodes) else { return Ok(None) };
        let sighting = sighting(&snapshot, twin, &card.name, told_by);
        let control = Control { element: sighting.live.control.clone(), node: sighting.node().clone(), name: card.name.clone() };
        let top = sighting.top;
        self.book().move_to(id, sighting);
        Ok(Some(Aim { top, control: Some(control), spot: None }))
    }

    fn aim_at_spot(&self, spot: Point, stop: &Stop) -> Tried<Aim> {
        let top = self.desk.root_at(spot);
        let top = top.ok_or_else(|| Outcome::failed(format!("there is no window at {},{}", spot.x, spot.y)))?;
        self.may_touch(top)?;
        self.workplace.note(main_window_of(top), &self.desk);
        Ok(Aim { top, control: self.control_at(top, spot, stop)?, spot: Some(spot) })
    }

    /// The control somebody means by pointing at a spot. `None` if the program does not say.
    pub(crate) fn control_at(&self, top: Handle, spot: Point, stop: &Stop) -> Tried<Option<Control>> {
        if root_hit(spot) != top {
            // One of Glider's own windows is in the way. Windows would tell about that one.
            return self.control_behind(top, spot, stop);
        }
        let found = self.ask_about(LOOK, stop, move |client| {
            let mut chain = vec![client.at(spot)?];
            while let Some((element, node)) = chain.last()
                && chain.len() < MOST_STEPS
                && !settles(node)
            {
                match client.parent(element) {
                    Ok(around) => chain.push(around),
                    Err(_) => break,
                }
            }
            let (element, node) = chain.swap_remove(meant(chain.iter().map(|(_, n)| n)));
            let name = name_of(client, &element, &node);
            Ok(Control { element, node, name })
        })?;
        Ok(found.ok())
    }

    fn control_behind(&self, top: Handle, spot: Point, stop: &Stop) -> Tried<Option<Control>> {
        let snapshot = self.read_during(top, false, stop)?;
        let hit = |&i: &usize| !snapshot.nodes[i].junk && !snapshot.nodes[i].offscreen && snapshot.nodes[i].area.contains(spot);
        let Some(deepest) = (snapshot.popups_end..snapshot.nodes.len()).rev().find(hit) else { return Ok(None) };
        let chain: Vec<usize> = std::iter::successors(Some(deepest), |&i| snapshot.nodes[i].parent).take(MOST_STEPS).collect();
        Ok(Some(control_from(&snapshot, chain[meant(chain.iter().map(|&i| &snapshot.nodes[i]))])))
    }

    /// Reads a whole window as a part of an action, which can be stopped at any time.
    pub(crate) fn read_during(&self, window: Handle, everything: bool, stop: &Stop) -> Tried<Snapshot> {
        let read = self.reader.read(&info(window), everything, Some(stop));
        if stop.is_cancelled() { Err(stopped()) } else { read.map_err(Outcome::failed) }
    }

    /// Refuses programs the user keeps hidden, and those Windows does not let us touch.
    pub(crate) fn may_touch(&self, top: Handle) -> Tried<()> {
        if self.desk.is_hidden(&app_of(top)) { Err(Outcome::failed(HIDDEN)) } else { refuse_admin(top) }
    }

    /// Asks a program something about one of its controls. A program that hangs only
    /// costs this one answer.
    pub(crate) fn ask_about<T: Send + 'static>(
        &self,
        limit: Duration,
        stop: &Stop,
        question: impl FnOnce(&Client) -> Result<T, Fault> + Send + 'static,
    ) -> Tried<Result<T, Fault>> {
        let client = self.client.clone();
        match self.crew.ask(limit, Some(stop), move || question(&client)) {
            Ok(answer) => Ok(answer),
            Err(NoAnswer::TooSlow | NoAnswer::Enough) => Ok(Err(Fault::Slow)),
            Err(NoAnswer::Stopped) => Err(stopped()),
            Err(NoAnswer::NoThread) => Err(Outcome::failed("too many programs are not responding; wait a little")),
        }
    }

    /// Asks an old window something by message, away from this thread for the same reason.
    pub(crate) fn ask_window<T: Send + 'static>(&self, top: Handle, stop: &Stop, question: impl FnOnce() -> T + Send + 'static) -> Tried<T> {
        const LONGEST: Duration = Duration::from_millis(2500);
        self.crew.ask(LONGEST, Some(stop), question).map_err(|e| if e == NoAnswer::Stopped { stopped() } else { not_answering(top) })
    }
}

/// A control out of a reading of its window.
pub fn control_from(snapshot: &Snapshot, at: usize) -> Control {
    let name = Names::find(&snapshot.nodes).shown[at].to_string();
    Control { element: snapshot.elements[at].clone(), node: snapshot.nodes[at].clone(), name }
}

/// Windows drops whatever Glider sends to a program that runs as administrator.
pub fn refuse_admin(top: Handle) -> Tried<()> {
    if !program(owner(top).0).admin {
        return Ok(());
    }
    let words = shorten(&title(top), 60);
    let note = format!("\"{words}\" runs as administrator, and Windows does not let Glider touch it; the user has to do this part");
    Err(Outcome::blocked(Blocked::Admin, note))
}

pub fn not_answering(window: Handle) -> Outcome {
    Outcome::failed(format!("{} is not answering right now; try again in a moment", app_of(window)))
}

fn aim_of(card: &Card<Element>, element: Element, now: Node) -> Aim {
    // Looked at alone, the cell of a page's table calls itself a row.
    let node = Node { kind: card.kind, ..now };
    let top = if is_window(card.top) { card.top } else { card.window };
    Aim { top, control: Some(Control { element, node, name: card.name.clone() }), spot: None }
}

/// Some programs keep answering for a control that is gone, only with nothing in it.
fn is_dead(now: &Node) -> bool {
    now.runtime.is_empty() && now.area.is_empty() && now.name.is_empty()
}

/// What has become of a control since it was listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fate {
    Same,
    /// Its row says something else now: lists put new words into old rows. `alike` if it
    /// says nearly the same as before.
    Reused { alike: bool },
    /// It does something else now.
    Changed,
}

/// `row` is what the row around it says now, if it is known by that.
fn fate_of<E>(card: &Card<E>, now: &Node, row: Option<&str>) -> Fate {
    let compare = |before: &str, now: &str| if still_says(before, now) { Fate::Same } else { Fate::Reused { alike: mostly_same(before, now) } };
    let known_by = card.told_by.row().zip(row);
    // Such a row may change its name whenever one of its buttons is used.
    let is_known_by_its_words = known_by.is_some_and(|(row, _)| row.steps == 0);
    let itself = match card.kind {
        Kind::Item | Kind::Row | Kind::TreeItem if is_known_by_its_words => Fate::Same,
        Kind::Item | Kind::Row | Kind::TreeItem => compare(&plain(&card.own_name), &plain(&now.name)),
        kind if keeps_its_meaning(kind, &card.own_name, &now.name) => Fate::Same,
        _ => Fate::Changed,
    };
    match known_by {
        Some((before, now)) if itself == Fate::Same => compare(&before.words, now),
        _ => itself,
    }
}

fn keeps_its_meaning(kind: Kind, before: &str, now: &str) -> bool {
    let long = before.split_whitespace().count() > 3;
    match kind {
        // Their names may be what is written in them.
        Kind::Edit | Kind::Document | Kind::Combo | Kind::Slider | Kind::Spinner | Kind::Progress | Kind::Text => true,
        _ if long || kind == Kind::Cell => mostly_same(before, now),
        _ => same_apart_from_numbers(before, now),
    }
}

/// The one control in a new reading that must be the one on the card, and what tells it
/// from others now. `None` if it could be another one.
fn twin_of<E>(card: &Card<E>, nodes: &[Node]) -> Option<(usize, ToldBy)> {
    const SAME_PLACE: f64 = 40.0;
    // What has the name of a control that went away when it was pressed is the next one:
    // the "Next" of the next page.
    let is_risky = match card.told_by {
        ToldBy::Name => card.is_used && !matches!(card.kind, Kind::Item | Kind::Row | Kind::TreeItem),
        ToldBy::Row(_) => false,
        ToldBy::Nothing => true,
    };
    if is_risky {
        return None;
    }
    let names = Names::find(nodes);
    let namesakes = Namesakes::find(nodes, &names);
    let same = |i: usize| {
        let n = &nodes[i];
        let is_called_so = names.shown[i] == card.name || n.name == card.name;
        let looks_same = n.kind == card.kind && is_called_so && (n.maker == Maker::Web || n.code_name == card.code_name);
        match card.told_by.row() {
            _ if !looks_same => None,
            Some(row) => namesakes.same_row(i, row).map(|row| (i, ToldBy::Row(row))),
            None if card.beside.as_ref().is_some_and(|row| !is_beside(nodes, i, row)) => None,
            None => Some((i, namesakes.told_by(i))),
        }
    };
    let mut twins: Vec<(usize, ToldBy)> = (0..nodes.len()).filter_map(same).collect();
    if twins.len() > 1 {
        let away = |i: usize| distance(nodes[i].area.center(), card.area.center());
        twins.retain(|(i, _)| away(*i) <= SAME_PLACE);
        twins.sort_by(|(a, _), (b, _)| away(*a).total_cmp(&away(*b)));
    }
    twins.into_iter().next()
}

/// How far to look around a spot for the control it belongs to.
const MOST_STEPS: usize = 8;

/// True if looking further around this node cannot lead to what was meant.
fn settles(n: &Node) -> bool {
    n.is_control() || is_clickable_box(n) || holds_many(n)
}

fn is_clickable_box(n: &Node) -> bool {
    n.can.press && matches!(n.kind, Kind::Group | Kind::Other)
}

/// Whoever pointed at something in here did not mean all of this.
fn holds_many(n: &Node) -> bool {
    n.dialog || matches!(n.kind, Kind::Document | Kind::List | Kind::Tree | Kind::Table | Kind::Menu | Kind::Toolbar)
}

/// Which node was meant by pointing at the first one, where each is inside the next.
/// Pointing at the words on a button means the button.
fn meant<'a>(chain: impl Iterator<Item = &'a Node>) -> usize {
    for (steps, n) in chain.enumerate() {
        if n.is_control() || is_clickable_box(n) {
            return steps;
        }
        if holds_many(n) {
            break;
        }
    }
    0
}

/// The name of a control found by pointing. One without a name borrows the words in it.
fn name_of(client: &Client, element: &Element, node: &Node) -> String {
    if says_something(&node.name) || !(node.is_control() || is_clickable_box(node)) {
        return node.name.clone();
    }
    match client.read_inside(element) {
        Ok(snapshot) if !snapshot.nodes.is_empty() && inside(&snapshot.nodes, 0).len() < 200 => {
            Names::find(&snapshot.nodes).shown[0].to_string()
        }
        _ => node.help.clone(),
    }
}

#[cfg(test)]
mod tests {
    use glider_core::{Area, Can};

    use super::*;
    use crate::book::{Book, Live, Sighting};
    use crate::namesakes::{Row, beside};

    fn node(kind: Kind, press: bool) -> Node {
        Node { kind, can: Can { press, ..Can::default() }, ..Node::default() }
    }

    fn button(name: &str, y: i32) -> Node {
        Node { name: name.into(), area: Area::new(0, y, 80, 20), end: 1, ..node(Kind::Button, true) }
    }

    /// What Glider remembers about the first of these after a model has seen it.
    fn card(nodes: &[Node], used: bool) -> Card<()> {
        let names = Names::find(nodes);
        let told_by = Namesakes::find(nodes, &names).told_by(0);
        let mut book = Book::new();
        let seen = Sighting { top: 1, nodes, at: 0, name: &names.shown[0], told_by, live: Live { control: (), row: None } };
        let id = book.number(1, 1, &[seen])[0];
        if used {
            book.note_use(id);
        }
        book.card(id).cloned().expect("just written")
    }

    #[test]
    fn pointing_at_the_words_on_a_button_means_the_button() {
        let chain = [node(Kind::Text, false), node(Kind::Group, false), node(Kind::Button, true), node(Kind::Document, false)];
        assert_eq!(meant(chain.iter()), 2);
        assert!(settles(&chain[2]) && !settles(&chain[1]));
    }

    #[test]
    fn pointing_at_plain_text_does_not_mean_the_whole_list_around_it() {
        let list = Node { can: Can { press: true, ..Can::default() }, ..node(Kind::List, true) };
        let chain = [node(Kind::Text, false), node(Kind::Group, false), list, node(Kind::Button, true)];
        assert_eq!(meant(chain.iter()), 0);
        assert_eq!(meant([].iter()), 0);
    }

    #[test]
    fn a_control_that_changed_its_words_is_noticed() {
        assert!(!keeps_its_meaning(Kind::Button, "Play", "Pause"));
        assert!(!keeps_its_meaning(Kind::Button, "Save", ""));
        assert!(keeps_its_meaning(Kind::Button, "Like 12", "Like 13"));
        assert!(keeps_its_meaning(Kind::Button, "", ""));
        assert!(keeps_its_meaning(Kind::Edit, "First line", "Something else"));
        assert!(keeps_its_meaning(Kind::Cell, "12.50", "12.55"));
    }

    #[test]
    fn a_row_with_other_words_is_another_row() {
        let row = |name: &str| Node { kind: Kind::Item, ..button(name, 0) };
        let fate = |before: &str, now: &str| fate_of(&card(&[row(before)], false), &row(now), None);
        assert_eq!(fate("Invoice 1001", "Invoice 1001, paid"), Fate::Same);
        assert_eq!(fate("Invoice 1001", "Invoice 1002"), Fate::Reused { alike: true });
        assert_eq!(fate("Alice, lunch tomorrow", "Bob, invoice attached"), Fate::Reused { alike: false });
        // The same for a button that is known by the words in its row.
        let mut known = card(&[button("Delete", 0)], false);
        known.told_by = ToldBy::Row(Row { steps: 1, words: "invoice 1001".into() });
        assert_eq!(fate_of(&known, &button("Delete", 0), Some("invoice 1001 open")), Fate::Same);
        assert_eq!(fate_of(&known, &button("Delete", 0), Some("invoice 1002 open")), Fate::Reused { alike: true });
        assert_eq!(fate_of(&known, &button("Undo", 0), Some("invoice 1001 open")), Fate::Changed);
        // A browser names a row after its buttons as well, and one of those was pressed.
        let mut alice = card(&[row("AliceFollow")], false);
        alice.told_by = ToldBy::Row(Row { steps: 0, words: "alice".into() });
        assert_eq!(fate_of(&alice, &row("AliceFollowing"), Some("alice")), Fate::Same);
    }

    #[test]
    fn a_new_button_only_takes_over_if_it_must_be_the_same() {
        let place = |card: &Card<()>, nodes: &[Node]| twin_of(card, nodes).map(|(i, _)| i);
        let send = card(&[button("Send", 0)], false);
        assert_eq!(place(&send, &[button("Cancel", 0), button("Send", 300)]), Some(1), "the only one, wherever it is");
        assert_eq!(place(&send, &[button("Send", 300), button("Send", 10)]), Some(1), "of several the one in the same place");
        assert_eq!(place(&send, &[button("Send", 300), button("Send", 600)]), None);
        // "Next" was pressed and went away. The "Next" that is there now is on the next page.
        assert_eq!(place(&card(&[button("Next", 0)], true), &[button("Next", 0)]), None);
        // There were two before, and nobody can tell which one is left.
        assert_eq!(place(&card(&[button("Delete", 0), button("Delete", 40)], false), &[button("Delete", 0)]), None);
        // The others were only out of sight when this one was listed, and now it is gone.
        let row = |words: &str| Node { kind: Kind::Text, name: words.into(), parent: Some(0), end: 2, ..Node::default() };
        let page = |words: &str| [Node { end: 3, ..Node::default() }, row(words), Node { parent: Some(0), end: 3, ..button("Delete", 0) }];
        let mut listed = send.clone();
        (listed.name, listed.own_name) = ("Delete".into(), "Delete".into());
        listed.beside = beside(&page("Holiday in May"), 2);
        assert_eq!(place(&listed, &page("Holiday in June")), Some(2));
        assert_eq!(place(&listed, &page("Budget")), None);
    }

    #[test]
    fn things_without_a_name_are_called_by_their_place() {
        let mut aim = Aim { top: 0, control: None, spot: Some(Point::new(-3, 4)) };
        assert_eq!(aim.words(), "the spot -3,4");
        aim.spot = None;
        assert_eq!(aim.words(), "nothing");
        assert_eq!(named(Kind::Button, "Save"), "button \"Save\"");
        assert_eq!(named(Kind::Button, "…"), "button without a name");
        assert!(is_dead(&Node::default()) && !is_dead(&Node { area: Area::new(0, 0, 1, 1), ..Node::default() }));
    }
}
