//! The numbers a model uses to point at controls. The same control keeps its number
//! from one reading to the next, and a number is never given to a second control.

use std::collections::{HashMap, HashSet};

use glider_core::{Area, Kind};

use crate::coords::distance;
use crate::namesakes::{Row, ToldBy, all_words_in, beside, outward, words_in};
use crate::node::{Maker, Node};
use crate::words::{mostly_same, plain, still_says};

/// Handles of controls seen this many readings ago are let go. The control can still
/// be found again by its number, only a little slower.
const KEEP_HANDLES: u64 = 12;
const MOST_CARDS: usize = 20_000;

/// What Glider remembers about a control it has shown to a model.
#[derive(Clone, Debug)]
pub struct Card<E> {
    pub window: isize,
    /// The top window it is really in: the same one, or an open menu that floats above it.
    pub top: isize,
    pub kind: Kind,
    /// The words the model saw.
    pub name: String,
    /// The name the program itself gives, to notice when a control has become another one.
    pub own_name: String,
    pub code_name: String,
    pub area: Area,
    pub told_by: ToldBy,
    /// What stood beside a control without namesakes. The others may only have been out of sight.
    pub beside: Option<Row>,
    /// Its words changed from one reading to the next, like a price that moves, so another
    /// change means little.
    pub is_restless: bool,
    /// It was pressed since it was listed.
    pub is_used: bool,
    /// While the last readings still contain it.
    pub live: Option<Live<E>>,
    /// Its own window, for old controls that have one.
    pub hwnd: isize,
    pub runtime: Vec<i32>,
    class: String,
    pid: u32,
    seen: u64,
}

/// The live control, and the row that tells it from others with its name.
#[derive(Clone, Debug)]
pub struct Live<E> {
    pub control: E,
    pub row: Option<E>,
}

/// One listed control, on its way to a number.
pub struct Sighting<'a, E> {
    pub top: isize,
    /// The reading it is in, and where it is in there.
    pub nodes: &'a [Node],
    pub at: usize,
    pub name: &'a str,
    pub told_by: ToldBy,
    pub live: Live<E>,
}

impl<'a, E> Sighting<'a, E> {
    pub fn node(&self) -> &'a Node {
        &self.nodes[self.at]
    }

    /// Where the row is now that told this control from others. By now it may be the only
    /// one of its name.
    fn row_like(&self, before: &Row) -> usize {
        outward(self.nodes, self.at, before.steps)
    }
}

pub struct Book<E> {
    next: u32,
    readings: u64,
    cards: HashMap<u32, Card<E>>,
    numbers: HashMap<Key, Numbers>,
}

/// A window, and the id a control has in it.
type Key = (isize, Vec<i32>);

/// The controls that had one runtime id, the latest last.
#[derive(Default)]
struct Numbers {
    ids: Vec<u32>,
    /// Several controls had it at the same time, so it alone says nothing.
    is_shared: bool,
}

impl Numbers {
    /// A list that shows ever new content in the same rows must not grow without end.
    const MOST: usize = 40;

    fn note(&mut self, id: u32) {
        self.ids.retain(|&known| known != id);
        self.ids.push(id);
        if self.ids.len() > Self::MOST {
            self.ids.remove(0);
        }
    }
}

/// How a control is recognised.
#[derive(Clone, Copy)]
enum By {
    /// The program says it is the same one, and it says the same words.
    IdAndWords,
    /// A row, or something in a row, that says the same in another place. Lists put new
    /// words into old rows while they scroll, and when something is taken out.
    Words,
    /// The program says it is the same one, and its old words may well have become these.
    Id,
}

/// What makes a row, or something in a row, the one it is.
type Words = (Kind, String, String);

impl<E: Clone> Book<E> {
    pub fn new() -> Book<E> {
        Book { next: 1, readings: 0, cards: HashMap::new(), numbers: HashMap::new() }
    }

    pub fn card(&self, id: u32) -> Option<&Card<E>> {
        self.cards.get(&id)
    }

    pub fn note_use(&mut self, id: u32) {
        if let Some(card) = self.cards.get_mut(&id) {
            card.is_used = true;
        }
    }

    /// Gives every control of one reading its number, the old one if it had one.
    pub fn number(&mut self, window: isize, pid: u32, seen: &[Sighting<E>]) -> Vec<u32> {
        self.readings += 1;
        self.note_shared(window, seen);
        let known = self.recognise(window, pid, seen);
        let numbers: Vec<u32> = known.into_iter().map(|id| id.unwrap_or_else(|| self.fresh_number())).collect();
        for (&id, s) in numbers.iter().zip(seen) {
            let is_restless = self.cards.get(&id).is_some_and(|c| c.is_restless || says_something_else(c, s));
            self.cards.insert(id, Card { is_restless, ..card_of(s, window, pid, self.readings) });
            self.numbers.entry((window, s.node().runtime.clone())).or_default().note(id);
        }
        self.let_go();
        numbers
    }

    /// Some programs give several controls the same runtime id, or none at all.
    fn note_shared(&mut self, window: isize, seen: &[Sighting<E>]) {
        let mut once = HashSet::new();
        for runtime in seen.iter().map(|s| &s.node().runtime) {
            if runtime.is_empty() || !once.insert(runtime) {
                self.numbers.entry((window, runtime.clone())).or_default().is_shared = true;
            }
        }
    }

    /// The numbers these controls had before. The surest matches are made first, so that a
    /// likely one never takes the number of another control.
    fn recognise(&self, window: isize, pid: u32, seen: &[Sighting<E>]) -> Vec<Option<u32>> {
        let rows = self.rows_by_words(window, pid);
        let mut numbers: Vec<Option<u32>> = vec![None; seen.len()];
        let mut given = HashSet::new();
        for by in [By::IdAndWords, By::Words, By::Id] {
            for (number, s) in numbers.iter_mut().zip(seen).filter(|(number, _)| number.is_none()) {
                let mut same_id = self.cards_with_id(window, pid, s).filter(|(id, _)| !given.contains(id));
                *number = match by {
                    By::IdAndWords => same_id.filter(|(_, c)| c.name == s.name && says_the_same(c, s)).min_by_key(|(_, c)| away(c, s)).map(|(id, _)| id),
                    By::Words => words_of(s.node().kind, s.name, &s.told_by).and_then(|w| rows.get(&w).copied()).filter(|id| !given.contains(id)),
                    By::Id if self.is_shared(window, s) => None,
                    By::Id => same_id.find(|(_, c)| may_have_become(c, s)).map(|(id, _)| id),
                };
                given.extend(*number);
            }
        }
        numbers
    }

    /// Controls of the same sort that had this runtime id, the latest first.
    fn cards_with_id<'b>(&'b self, window: isize, pid: u32, s: &'b Sighting<E>) -> impl Iterator<Item = (u32, &'b Card<E>)> {
        let known = self.numbers.get(&(window, s.node().runtime.clone()));
        let ids = known.into_iter().flat_map(|numbers| numbers.ids.iter().rev());
        ids.filter_map(|id| Some((*id, self.cards.get(id)?))).filter(move |(_, c)| c.pid == pid && is_same_sort(c, s.node()))
    }

    fn is_shared(&self, window: isize, s: &Sighting<E>) -> bool {
        self.numbers.get(&(window, s.node().runtime.clone())).is_some_and(|numbers| numbers.is_shared)
    }

    fn rows_by_words(&self, window: isize, pid: u32) -> HashMap<Words, u32> {
        let mut here: Vec<(&u32, &Card<E>)> = self.cards.iter().filter(|(_, c)| c.window == window && c.pid == pid).collect();
        // Of several that said the same, the one that was there last.
        here.sort_by_key(|(id, c)| (c.seen, **id));
        here.into_iter().filter_map(|(&id, c)| Some((words_of(c.kind, &c.name, &c.told_by)?, id))).collect()
    }

    /// The same control under a new handle, after its program rebuilt it.
    pub fn move_to(&mut self, id: u32, now: Sighting<E>) {
        let Some(card) = self.cards.get_mut(&id) else { return };
        if let Some(before) = self.numbers.get_mut(&(card.window, std::mem::take(&mut card.runtime))) {
            before.ids.retain(|&known| known != id);
        }
        self.numbers.entry((card.window, now.node().runtime.clone())).or_default().note(id);
        let fresh = card_of(&now, card.window, card.pid, self.readings);
        *card = Card { name: std::mem::take(&mut card.name), is_restless: card.is_restless, is_used: card.is_used, ..fresh };
    }

    fn fresh_number(&mut self) -> u32 {
        let id = self.next;
        self.next += 1;
        id
    }

    fn let_go(&mut self) {
        let old = self.readings.saturating_sub(KEEP_HANDLES);
        for card in self.cards.values_mut().filter(|c| c.seen < old) {
            card.live = None;
        }
        if self.cards.len() > MOST_CARDS {
            let mut ages: Vec<u64> = self.cards.values().map(|c| c.seen).collect();
            let middle = ages.len() / 2;
            let (_, limit, _) = ages.select_nth_unstable(middle);
            // Never what was just listed, however much that is.
            let limit = (*limit).min(self.readings - 1);
            self.cards.retain(|_, c| c.seen > limit);
            self.numbers.retain(|_, numbers| {
                numbers.ids.retain(|id| self.cards.contains_key(id));
                !numbers.ids.is_empty()
            });
        }
    }
}

fn card_of<E: Clone>(s: &Sighting<E>, window: isize, pid: u32, reading: u64) -> Card<E> {
    let n = s.node();
    Card {
        window,
        top: s.top,
        kind: n.kind,
        name: s.name.to_owned(),
        own_name: n.name.clone(),
        code_name: n.code_name.clone(),
        area: n.area,
        told_by: s.told_by.clone(),
        beside: if s.told_by == ToldBy::Name { beside(s.nodes, s.at) } else { None },
        is_restless: false,
        is_used: false,
        live: Some(s.live.clone()),
        hwnd: n.hwnd,
        runtime: n.runtime.clone(),
        class: lasting_class(n),
        pid,
        seen: reading,
    }
}

/// Runtime ids can be handed to a new control once the old one is gone.
fn is_same_sort<E>(card: &Card<E>, n: &Node) -> bool {
    card.kind == n.kind && card.class == lasting_class(n) && (card.code_name == n.code_name || n.maker == Maker::Web)
}

/// Things whose name is all there is to them. Others may change their name: "Play"
/// becomes "Pause", and both are the same button.
fn is_its_name(kind: Kind) -> bool {
    matches!(kind, Kind::Item | Kind::Row | Kind::Cell | Kind::TreeItem | Kind::MenuItem | Kind::Link)
}

/// `None` for what is no row and in none. A table's cells say the same things many times,
/// so those are only the same in the same place.
fn words_of(kind: Kind, name: &str, told_by: &ToldBy) -> Option<Words> {
    let is_row = matches!(kind, Kind::Item | Kind::Row | Kind::TreeItem);
    let row = told_by.row();
    (is_row || row.is_some()).then(|| (kind, name.to_owned(), row.map_or(String::new(), |r| r.words.clone())))
}

/// True if its row and, for a row, its name still say all that they said before.
fn says_the_same<E>(card: &Card<E>, s: &Sighting<E>) -> bool {
    let row = card.told_by.row().is_none_or(|before| still_says(&before.words, &all_words_in(s.nodes, s.row_like(before))));
    row && (!is_its_name(card.kind) || still_says(&plain(&card.name), &plain(s.name)))
}

/// Not when it only says less, because a part of it was scrolled away.
fn says_something_else<E>(card: &Card<E>, s: &Sighting<E>) -> bool {
    let says_less = |before: &Row| still_says(&words_in(s.nodes, s.row_like(before)), &before.words);
    !says_the_same(card, s) && !card.told_by.row().is_some_and(says_less)
}

fn may_have_become<E>(card: &Card<E>, s: &Sighting<E>) -> bool {
    let row = card.told_by.row().is_none_or(|before| mostly_same(&before.words, &all_words_in(s.nodes, s.row_like(before))));
    row && (!is_its_name(card.kind) || mostly_same(&card.name, s.name))
}

/// How far it moved, in pixels.
fn away<E>(card: &Card<E>, s: &Sighting<E>) -> i64 {
    distance(card.area.center(), s.node().area.center()) as i64
}

/// On a web page the class holds styles that come and go, so it says nothing there.
fn lasting_class(n: &Node) -> String {
    if n.maker == Maker::Web { String::new() } else { n.class.clone() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flatten::Names;
    use crate::namesakes::Namesakes;

    fn node(runtime: i32, kind: Kind, name: &str) -> Node {
        Node { runtime: vec![42, runtime], kind, name: name.into(), class: "Button".into(), ..Node::default() }
    }

    const LIVE: Live<()> = Live { control: (), row: None };

    fn sighting(nodes: &[Node], at: usize, told_by: ToldBy) -> Sighting<'_, ()> {
        Sighting { top: 1, nodes, at, name: &nodes[at].name, told_by, live: LIVE }
    }

    fn numbers(book: &mut Book<()>, window: isize, nodes: &[Node]) -> Vec<u32> {
        let seen: Vec<Sighting<()>> = (0..nodes.len()).map(|at| sighting(nodes, at, ToldBy::Name)).collect();
        book.number(window, 7, &seen)
    }

    /// The Delete buttons of a page that keeps its boxes and only puts other words into them.
    fn deletes(book: &mut Book<()>, rows: &[&str]) -> Vec<u32> {
        let mut nodes = vec![Node { end: 1 + rows.len() * 3, ..node(0, Kind::Group, "") }];
        for (n, words) in rows.iter().enumerate() {
            let (row, runtime) = (nodes.len(), n as i32 * 10);
            nodes.push(Node { parent: Some(0), end: row + 3, ..node(runtime + 1, Kind::Group, "") });
            nodes.push(Node { parent: Some(row), end: row + 2, ..node(runtime + 2, Kind::Text, words) });
            nodes.push(Node { parent: Some(row), end: row + 3, ..node(runtime + 3, Kind::Button, "Delete") });
        }
        let names = Names::find(&nodes);
        let namesakes = Namesakes::find(&nodes, &names);
        let buttons = (0..nodes.len()).filter(|&i| nodes[i].kind == Kind::Button);
        let seen: Vec<Sighting<()>> = buttons.map(|i| sighting(&nodes, i, namesakes.told_by(i))).collect();
        book.number(1, 7, &seen)
    }

    #[test]
    fn the_same_control_keeps_its_number() {
        let mut book = Book::new();
        let first = numbers(&mut book, 1, &[node(1, Kind::Button, "Play"), node(2, Kind::Button, "Stop")]);
        // The list moved and the button changed its words, but these are the same two buttons.
        let second = numbers(&mut book, 1, &[node(9, Kind::Edit, ""), node(2, Kind::Button, "Stop"), node(1, Kind::Button, "Pause")]);
        assert_eq!(first, vec![1, 2]);
        assert_eq!(second, vec![3, 2, 1]);
        assert_eq!(book.card(1).map(|c| c.name.as_str()), Some("Pause"));
    }

    #[test]
    fn a_number_is_never_given_to_another_control() {
        let mut book = Book::new();
        let a = numbers(&mut book, 1, &[node(1, Kind::Button, "OK")]);
        assert_ne!(numbers(&mut book, 1, &[node(1, Kind::Edit, "OK")]), a, "another kind of control took the runtime id");
        assert_ne!(numbers(&mut book, 2, &[node(1, Kind::Button, "OK")]), a, "another window");
        let other_class = Node { class: "Other".into(), ..node(1, Kind::Button, "OK") };
        assert_ne!(numbers(&mut book, 1, &[other_class]), a);
        let gone = numbers(&mut book, 1, &[]);
        assert!(gone.is_empty());
        let later = numbers(&mut book, 1, &[node(77, Kind::Button, "New")]);
        assert!(later[0] > a[0]);
    }

    #[test]
    fn a_reused_row_with_other_content_is_another_control() {
        let mut book = Book::new();
        let a = numbers(&mut book, 1, &[node(1, Kind::Item, "Alice, 2 new messages")]);
        assert_eq!(numbers(&mut book, 1, &[node(1, Kind::Item, "Alice, 3 new messages")]), a);
        let b = numbers(&mut book, 1, &[node(1, Kind::Item, "Bob, invoice attached")]);
        assert_ne!(b, a);
        assert_eq!(numbers(&mut book, 1, &[node(1, Kind::Item, "Alice, 3 new messages")]), a, "scrolled back");
    }

    #[test]
    fn a_button_goes_with_its_row_and_not_with_its_place() {
        let mut book = Book::new();
        let before = deletes(&mut book, &["Invoice 1001", "Invoice 1002", "Invoice 1003"]);
        // The first row was taken out, and the page put the words of the others one row up.
        let after = deletes(&mut book, &["Invoice 1002", "Invoice 1003", "Invoice 1004"]);
        assert_eq!(after[..2], before[1..]);
        assert!(!before.contains(&after[2]), "never listed before");
        assert!(after.iter().all(|&id| book.card(id).is_some_and(|c| !c.is_restless)));
    }

    #[test]
    fn the_only_button_left_does_not_take_the_number_of_another_row() {
        let mut book = Book::new();
        let before = deletes(&mut book, &["Budget", "Holiday"]);
        // The first row was taken out. What is left has no namesakes any more.
        let last = deletes(&mut book, &["Holiday"]);
        assert_ne!(last[0], before[0]);
        assert_eq!(deletes(&mut book, &["Holiday"]), last);
        // Here nothing but a row at the end went away.
        let before = deletes(&mut book, &["Budget", "Holiday"]);
        assert_eq!(deletes(&mut book, &["Budget"]), before[..1]);
    }

    #[test]
    fn words_that_move_all_the_time_are_noticed() {
        let mut book = Book::new();
        let before = deletes(&mut book, &["Acme 12.50", "Zeta 7.10"]);
        assert_eq!(deletes(&mut book, &["Acme 12.55", "Zeta 7.10"]), before);
        assert_eq!(before.iter().map(|&id| book.card(id).map(|c| c.is_restless)).collect::<Vec<_>>(), [Some(true), Some(false)]);
        book.note_use(before[1]);
        assert!(book.card(before[1]).is_some_and(|c| c.is_used));
        deletes(&mut book, &["Acme 12.60", "Zeta"]);
        assert!(book.card(before[1]).is_some_and(|c| !c.is_used), "listed again");
        assert!(book.card(before[1]).is_some_and(|c| !c.is_restless), "a part of it was scrolled away");
    }

    #[test]
    fn a_list_that_changes_for_ever_does_not_fill_the_memory() {
        let mut book = Book::new();
        for n in 0..500 {
            let name: String = format!("{n}").chars().map(|c| char::from(c as u8 + 50)).collect();
            numbers(&mut book, 1, &[node(1, Kind::Item, &name)]);
        }
        assert!(book.numbers.values().all(|n| n.ids.len() <= Numbers::MOST));
    }

    #[test]
    fn a_very_long_list_keeps_all_its_cards() {
        let mut book = Book::new();
        let many: Vec<Node> = (0..MOST_CARDS as i32 + 50).map(|n| node(n, Kind::Button, "x")).collect();
        let given = numbers(&mut book, 1, &many);
        assert!(given.iter().all(|&id| book.card(id).is_some()));
    }

    #[test]
    fn controls_with_the_same_runtime_id_are_told_apart() {
        let mut book = Book::new();
        let (a, b) = (node(1, Kind::Button, "A"), node(1, Kind::Button, "B"));
        let twice = numbers(&mut book, 1, &[a.clone(), b.clone()]);
        assert_ne!(twice[0], twice[1]);
        assert_eq!(numbers(&mut book, 1, &[a.clone(), b.clone()]), twice, "in the same order");
        assert_eq!(numbers(&mut book, 1, &[b.clone(), a.clone()]), [twice[1], twice[0]], "in another order");
        assert_eq!(numbers(&mut book, 1, std::slice::from_ref(&b)), [twice[1]], "one of them alone");
        let other = numbers(&mut book, 1, &[node(1, Kind::Button, "C")]);
        assert!(!twice.contains(&other[0]), "with such an id only the words are certain");
    }

    #[test]
    fn a_newcomer_does_not_take_the_number_of_a_control_with_the_same_runtime_id() {
        let mut book = Book::new();
        let old = numbers(&mut book, 1, &[node(1, Kind::Button, "Old")]);
        let both = numbers(&mut book, 1, &[node(1, Kind::Button, "New"), node(1, Kind::Button, "Old")]);
        assert_eq!(both[1], old[0]);
        assert_ne!(both[0], old[0]);
    }

    #[test]
    fn controls_without_a_runtime_id_go_by_words_and_place() {
        let mut book = Book::new();
        let bare = |name: &str, y: i32| Node { runtime: Vec::new(), area: Area::new(0, y, 50, 20), ..node(0, Kind::Button, name) };
        let first = numbers(&mut book, 1, &[bare("Delete", 0), bare("Delete", 40), bare("Add", 80)]);
        assert_eq!(numbers(&mut book, 1, &[bare("Add", 80), bare("Delete", 41), bare("Delete", 1)]), [first[2], first[1], first[0]]);
        assert!(!first.contains(&numbers(&mut book, 1, &[bare("Save", 0)])[0]));
    }

    #[test]
    fn a_rebuilt_control_can_take_its_number_along() {
        let mut book = Book::new();
        let id = numbers(&mut book, 1, &[node(1, Kind::Button, "Send")])[0];
        book.move_to(id, sighting(&[node(50, Kind::Button, "Send")], 0, ToldBy::Name));
        assert_eq!(numbers(&mut book, 1, &[node(50, Kind::Button, "Send")]), vec![id]);
    }

    #[test]
    fn old_handles_and_old_cards_are_let_go() {
        let mut book = Book::new();
        let id = numbers(&mut book, 1, &[node(1, Kind::Button, "Old")])[0];
        for _ in 0..=KEEP_HANDLES + 1 {
            numbers(&mut book, 1, &[node(2, Kind::Button, "New")]);
        }
        assert!(book.card(id).is_some_and(|c| c.live.is_none()));
        for round in 0..30 {
            let many: Vec<Node> = (0..1000).map(|n| node(1000 * (round + 1) + n, Kind::Button, "x")).collect();
            numbers(&mut book, 1, &many);
        }
        assert!(book.cards.len() <= MOST_CARDS && book.numbers.len() <= MOST_CARDS);
        assert!(book.card(id).is_none());
    }
}
