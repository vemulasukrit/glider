//! Where a control is right now, and the words on it and around it. The words decide
//! whether pressing it needs the user's yes, so they are always asked for afresh.

use std::time::{Duration, Instant};

use glider_core::{Area, Kind, Point, Stop, Target};

use crate::DeskHands;
use crate::aim::Control;
use crate::desktop::{is_window, visible_area};
use crate::flatten::{Names, shorten};
use crate::node::{Node, inside};
use crate::uia::{Client, Element, Snapshot};
use crate::win::{title, whole_desktop};
use crate::words::says_something;

/// Long enough for every button. A whole article helps nobody to judge a button.
const LONGEST_NAME: usize = 200;
const LONGEST_LINE: usize = 160;
const MOST_LINES: usize = 12;

impl DeskHands {
    /// The part of a target that shows right now. `None` if it is gone or scrolled away.
    pub(crate) fn place_of(&self, on: Target) -> Option<Area> {
        const QUICK: Duration = Duration::from_millis(400);
        const A_SPOT: i32 = 24;
        match on {
            Target::Id(id) => {
                let card = self.book().card(id).cloned()?;
                let (top, element) = (if is_window(card.top) { card.top } else { card.window }, card.live?.control);
                let now = self.crew.ask(QUICK, None, move || element.shown_place()).ok()?.ok()?;
                Some(now.intersect(visible_area(top))).filter(|a| !a.is_empty())
            }
            Target::At(spot) => {
                let around = Area::new(spot.x - A_SPOT / 2, spot.y - A_SPOT / 2, A_SPOT, A_SPOT);
                let control = self.control_under(spot);
                Some(control.filter(|n| n.is_control() && n.area.contains(spot)).map_or(around, |n| n.area))
            }
        }
    }

    fn control_under(&self, spot: Point) -> Option<Node> {
        let top = self.desk.root_at(spot)?;
        self.may_touch(top).ok()?;
        self.control_at(top, spot, &Stop::new()).ok()?.map(|c| c.node)
    }

    /// First the control as `button "Send"`, then what stands around it, closest first,
    /// one per line, and the title of its window last.
    pub(crate) fn words_about(&self, on: Target) -> Option<String> {
        const PATIENCE: Duration = Duration::from_millis(1500);
        let aim = self.aim(on, &Stop::new()).ok()?;
        let window = title(aim.top);
        let Some(control) = aim.control else {
            // The program says nothing about that spot. Its title is better than nothing.
            return says_something(&window).then(|| format!("control \"\"\n{}", line(&window, LONGEST_LINE)));
        };
        let first = first_line(&control);
        let client = self.client.clone();
        let (help, value) = (control.node.help.clone(), control.node.value.clone().filter(|_| control.node.kind == Kind::Combo));
        let around = self.crew.ask(PATIENCE, None, move || surroundings(&client, control.element, &control.node)).unwrap_or_default();
        let more = [Some(help), value].into_iter().flatten().chain(around);
        Some(put_together(first, more, &window))
    }
}

/// The title always comes last, however much there is around the control.
fn put_together(first: String, more: impl Iterator<Item = String>, title: &str) -> String {
    let title = line(title, LONGEST_LINE);
    let mut lines = vec![first];
    for words in more.map(|w| line(&w, LONGEST_LINE)).filter(|w| says_something(w) && *w != title) {
        if lines.len() + 1 < MOST_LINES && !lines.contains(&words) {
            lines.push(words);
        }
    }
    lines.extend(Some(title).filter(|t| says_something(t)));
    lines.join("\n")
}

fn first_line(control: &Control) -> String {
    format!("{} \"{}\"", control.node.kind.word(), line(&control.name, LONGEST_NAME))
}

/// One line without the quotes that would end the name too early.
fn line(words: &str, longest: usize) -> String {
    shorten(&words.replace(['\n', '\r'], " ").replace('"', "'"), longest)
}

/// The words around a control: of the box it is in, the box around that, and so on up
/// to the dialog or page.
fn surroundings(client: &Client, control: Element, node: &Node) -> Vec<String> {
    const MOST_STEPS: usize = 10;
    /// Somebody is waiting to press this, and the closest words are known first.
    const LONG_ENOUGH: Duration = Duration::from_millis(200);
    let started = Instant::now();
    let mut found = Vec::new();
    let mut at = control;
    let mut known = Area::default();
    for _ in 0..MOST_STEPS {
        let Ok((around, node_around)) = client.around(&at) else { break };
        // Around a window there are only the windows of other programs.
        if node_around.hwnd == whole_desktop() {
            break;
        }
        at = around;
        // Many boxes only wrap another one, and hold nothing new.
        if node_around.area == known && !node_around.dialog {
            found.push(node_around.name);
            continue;
        }
        known = node_around.area;
        let asked = started.elapsed();
        let Ok(snapshot) = client.read_words(&at, node.offscreen) else { break };
        found.extend(words_in(&snapshot, node.area.center()));
        let is_whole = node_around.dialog || node_around.kind == Kind::Document || snapshot.nodes.len() > MOST_INSIDE;
        // The next box holds all of this one, so it takes at least as long again.
        let next = started.elapsed() * 2 - asked;
        if is_whole || next > LONG_ENOUGH {
            break;
        }
    }
    found
}

/// A box with more in it than this is half of the page, and not all of it is about one button.
const MOST_INSIDE: usize = 150;

/// What a box is called, and the headings and plain text in it that are closest to a place.
/// Not what stands on other buttons: "Cancel" next to "Delete" says nothing about either.
/// Of a very full box only what is near that place.
fn words_in(snapshot: &Snapshot, place: Point) -> Vec<String> {
    const MOST: usize = 8;
    const NEAR: i64 = 250;
    let nodes = &snapshot.nodes;
    let names = Names::find(nodes);
    let is_full = nodes.len() > MOST_INSIDE;
    let mut on_controls = vec![false; nodes.len()];
    for i in (0..nodes.len()).filter(|&i| nodes[i].is_control()) {
        on_controls[inside(nodes, i)].fill(true);
    }
    let speaks = |&i: &usize| matches!(nodes[i].kind, Kind::Heading | Kind::Text) && !nodes[i].is_control() && !on_controls[i] && !nodes[i].junk;
    let is_near = |&i: &usize| !is_full || distance_to(nodes[i].area, place) < NEAR * NEAR;
    let mut words: Vec<usize> = (1..nodes.len()).filter(speaks).filter(is_near).collect();
    // Headings first: the question of a dialog matters more than its small print.
    words.sort_by_key(|&i| (nodes[i].kind != Kind::Heading, distance_to(nodes[i].area, place)));
    let own_name = names.shown.first().into_iter();
    own_name.chain(words.into_iter().map(|i| &names.shown[i])).filter(|w| says_something(w)).take(MOST).map(ToString::to_string).collect()
}

/// How far a place is from the nearest edge of a box, squared.
fn distance_to(area: Area, place: Point) -> i64 {
    let x = i64::from((area.x - place.x).max(place.x - area.right()).max(0));
    let y = i64::from((area.y - place.y).max(place.y - area.bottom()).max(0));
    x * x + y * y
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node::Node;

    #[test]
    fn the_title_is_last_however_much_there_is_to_say() {
        let more = (0..30).map(|n| format!("line {n}")).chain(["Settings".into()]);
        let text = put_together("button \"Delete\"".into(), more, "Settings");
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!((lines.len(), lines[0], lines[1], lines[MOST_LINES - 1]), (MOST_LINES, "button \"Delete\"", "line 0", "Settings"));
        let twice = ["Settings".to_owned(), "Sure?".to_owned(), "Sure?".to_owned()];
        assert_eq!(put_together("button \"OK\"".into(), twice.into_iter(), "Settings"), "button \"OK\"\nSure?\nSettings");
        assert_eq!(put_together("button \"OK\"".into(), std::iter::empty(), ""), "button \"OK\"");
    }

    #[test]
    fn the_closest_words_come_first_but_after_a_heading() {
        let node = |kind: Kind, name: &str, y: i32| Node { kind, name: name.into(), parent: Some(0), area: Area::new(0, y, 100, 20), end: 0, ..Node::default() };
        let mut nodes = vec![
            Node { kind: Kind::Group, area: Area::new(0, 0, 100, 400), ..Node::default() },
            node(Kind::Text, "far", 300),
            node(Kind::Text, "near", 90),
            node(Kind::Heading, "Danger zone", 0),
            node(Kind::Button, "Cancel", 130),
        ];
        let count = nodes.len();
        nodes.iter_mut().enumerate().for_each(|(i, n)| n.end = if i == 0 { count } else { i + 1 });
        let snapshot = Snapshot { nodes, ..Snapshot::default() };
        assert_eq!(words_in(&snapshot, Point::new(50, 140)), ["Danger zone", "near", "far"]);
        // On a page full of other things, only what is close by has to do with the button.
        let mut nodes = snapshot.nodes;
        nodes.extend((0..MOST_INSIDE as i32).map(|n| Node { end: count + n as usize + 1, ..node(Kind::Text, "article", 5000 + n * 30) }));
        nodes[0].end = nodes.len();
        assert_eq!(words_in(&Snapshot { nodes, ..Snapshot::default() }, Point::new(50, 500)), ["far"]);
        assert_eq!(distance_to(Area::new(10, 10, 5, 5), Point::new(12, 12)), 0);
        assert_eq!(distance_to(Area::new(10, 10, 5, 5), Point::new(7, 19)), 9 + 16);
    }

    #[test]
    fn a_line_never_ends_a_name_too_early() {
        assert_eq!(line("Delete \"Plan\"\nfor good?", 100), "Delete 'Plan' for good?");
        assert!(line(&"x".repeat(900), LONGEST_NAME).chars().count() <= LONGEST_NAME + 1);
    }
}
