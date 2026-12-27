//! Tells apart controls with the same name, like the ten "Delete" buttons of a list.
//!
//! When a row of a list goes away, many pages keep the buttons and only put other words
//! beside them. The third "Delete" is still there then, but it deletes something else. So
//! the words in the row of such a control are remembered, and they have to be there still
//! when the control is used.

use std::collections::HashMap;

use glider_core::Kind;

use crate::flatten::{Names, is_card};
use crate::node::{Node, inside, own_words};
use crate::words::{mostly_same, plain, says_something, still_says};

/// The part of a window that belongs to one control and to none of its namesakes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// How many steps out from the control it is.
    pub steps: usize,
    /// What stands there, leaving out buttons and fields: those change when they are used.
    pub words: String,
}

/// What tells a control from the others of its kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToldBy {
    /// No other one has its name.
    Name,
    Row(Row),
    /// Others have its name, and nothing stands beside it.
    Nothing,
}

impl ToldBy {
    pub fn row(&self) -> Option<&Row> {
        match self {
            ToldBy::Row(row) => Some(row),
            _ => None,
        }
    }
}

/// All controls of a reading that have the same kind and name, by where they are in it.
pub struct Namesakes<'a> {
    nodes: &'a [Node],
    names: &'a Names<'a>,
    groups: HashMap<(Kind, &'a str), Vec<usize>>,
}

impl<'a> Namesakes<'a> {
    pub fn find(nodes: &'a [Node], names: &'a Names<'a>) -> Namesakes<'a> {
        let mut groups: HashMap<(Kind, &str), Vec<usize>> = HashMap::new();
        for i in (0..nodes.len()).filter(|&i| nodes[i].is_control()) {
            groups.entry((nodes[i].kind, &*names.shown[i])).or_default().push(i);
        }
        Namesakes { nodes, names, groups }
    }

    pub fn told_by(&self, i: usize) -> ToldBy {
        let n = &self.nodes[i];
        let borrows_its_name = !says_something(&n.name) && !n.is_field() && (n.is_control() || n.is_row() || is_card(self.nodes, i));
        // The name such a row has by itself may change whenever one of its buttons is used.
        let is_named_after_its_buttons = n.is_row() && own_words(self.nodes, i, Node::changes_with_use).len() < n.name.len();
        let own = if borrows_its_name || is_named_after_its_buttons { words_in(self.nodes, i) } else { String::new() };
        if !own.is_empty() {
            return ToldBy::Row(Row { steps: 0, words: own });
        }
        if self.like(i).len() < 2 {
            return list_row(self.nodes, i).map_or(ToldBy::Name, ToldBy::Row);
        }
        let steps = boxes_around(self.nodes, i).take_while(|&part| !self.is_shared(part, i)).count();
        row_around(self.nodes, i, steps).map_or(ToldBy::Nothing, ToldBy::Row)
    }

    /// The controls with the kind and name of this one, itself included.
    fn like(&self, i: usize) -> &[usize] {
        self.groups.get(&(self.nodes[i].kind, &*self.names.shown[i])).map_or(&[], Vec::as_slice)
    }

    /// True if a part of the window holds another control like this one.
    fn is_shared(&self, part: usize, i: usize) -> bool {
        let like = self.like(i);
        let first = like.partition_point(|&other| other < part);
        like[first..].iter().take_while(|&&other| other < self.nodes[part].end).any(|&other| other != i)
    }

    /// The row around control `i`, if it says what this row said.
    pub fn same_row(&self, i: usize, row: &Row) -> Option<Row> {
        let part = outward(self.nodes, i, row.steps);
        let is_same = still_says(&row.words, &all_words_in(self.nodes, part)) && !self.is_shared(part, i);
        is_same.then(|| Row { steps: row.steps, words: words_in(self.nodes, part) })
    }
}

fn row_around(nodes: &[Node], i: usize, steps: usize) -> Option<Row> {
    /// With more in it than this it is no row, but half of the window.
    const MOST_IN_A_ROW: usize = 80;
    let part = outward(nodes, i, steps);
    let words = words_in(nodes, part);
    let is_row = steps > 0 && inside(nodes, part).len() < MOST_IN_A_ROW && !words.is_empty();
    is_row.then_some(Row { steps, words })
}

/// The row of a button that only has no namesakes because its list is that short.
/// A lone number beside it is no row but a count, like "Inbox 3".
fn list_row(nodes: &[Node], i: usize) -> Option<Row> {
    let is_line = |part: usize| matches!(nodes[part].kind, Kind::Item | Kind::Row | Kind::TreeItem);
    if !nodes[i].changes_with_use() {
        return None;
    }
    let line = boxes_around(nodes, i).position(is_line)?;
    row_around(nodes, i, line + 1).filter(|row| row.words.chars().any(char::is_alphabetic))
}

/// The closest words around a control. They prove little, because a clock may stand there,
/// but a control that has other words beside it all at once is hardly the same one.
pub fn beside(nodes: &[Node], i: usize) -> Option<Row> {
    let closest = boxes_around(nodes, i).position(|part| !words_in(nodes, part).is_empty())?;
    row_around(nodes, i, closest + 1)
}

/// True if about the same words still stand beside a control.
pub fn is_beside(nodes: &[Node], i: usize, row: &Row) -> bool {
    mostly_same(&row.words, &all_words_in(nodes, outward(nodes, i, row.steps)))
}

/// The boxes around a control, from the inside out. Those that only wrap a single other
/// one do not count, because the next reading may have one more or one less of them.
fn boxes_around(nodes: &[Node], i: usize) -> impl Iterator<Item = usize> + '_ {
    let holds_more = |inner: usize, outer: usize| inside(nodes, outer).len() > inside(nodes, inner).len() + 1;
    let says_more = |outer: usize| says_something(own_words(nodes, outer, Node::is_control));
    let around = std::iter::successors(nodes[i].parent, |&p| nodes[p].parent);
    let and_what_is_in_it = around.scan(i, |inner, outer| Some((std::mem::replace(inner, outer), outer)));
    and_what_is_in_it.filter(move |&(inner, outer)| holds_more(inner, outer) || says_more(outer)).map(|(_, outer)| outer)
}

/// The box so many steps out from a control.
pub fn outward(nodes: &[Node], i: usize, steps: usize) -> usize {
    std::iter::once(i).chain(boxes_around(nodes, i)).nth(steps).unwrap_or(i)
}

/// What stands in one part of a window, as plain words. Long enough to tell it from others.
pub fn words_in(nodes: &[Node], part: usize) -> String {
    const MOST: usize = 60;
    let said: Vec<&str> = speakers(nodes, part).into_iter().map(|i| own_words(nodes, i, Node::changes_with_use)).collect();
    let said = plain(&said.join(" "));
    match said.match_indices(' ').nth(MOST) {
        Some((end, _)) => said[..end].to_owned(),
        None => said,
    }
}

/// Everything that stands there, to look for such words in. Half of the row may have been
/// scrolled away when they were read, and with it the button whose name is a part of its name.
pub fn all_words_in(nodes: &[Node], part: usize) -> String {
    let mut said: Vec<&str> = Vec::new();
    for i in speakers(nodes, part) {
        let own = own_words(nodes, i, Node::changes_with_use);
        said.push(own);
        said.extend(Some(nodes[i].name.as_str()).filter(|name| *name != own));
    }
    plain(&said.join(" "))
}

/// The nodes in a part of a window that say what it is about.
fn speakers(nodes: &[Node], part: usize) -> Vec<usize> {
    let Some(whole) = nodes.get(part) else { return Vec::new() };
    // What is in a folder comes and goes when it is opened and closed.
    if whole.kind == Kind::TreeItem && says_something(&whole.name) {
        return vec![part];
    }
    let mut speak = Vec::new();
    let mut next = part + 1;
    while next < whole.end {
        let n = &nodes[next];
        if n.junk || n.password || n.changes_with_use() {
            next = n.end.max(next + 1);
            continue;
        }
        if (n.is_words() || matches!(n.kind, Kind::Link | Kind::Cell)) && says_something(&n.name) {
            speak.push(next);
        }
        next += 1;
    }
    if whole.is_row() || speak.is_empty() {
        speak.insert(0, part);
    }
    speak
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node::Maker;

    fn node(kind: Kind, name: &str, parent: usize) -> Node {
        Node { kind, name: name.into(), parent: Some(parent), ..Node::default() }
    }

    /// A list where every row has a text, a number field and a Delete button.
    fn list(rows: &[&str]) -> Vec<Node> {
        let mut nodes = vec![Node { kind: Kind::Group, ..Node::default() }];
        for words in rows {
            let row = nodes.len();
            nodes.push(node(Kind::Group, "", 0));
            nodes.push(node(Kind::Text, words, row));
            nodes.push(node(Kind::Edit, "Amount", row));
            nodes.push(node(Kind::Button, "Delete", row));
        }
        let count = nodes.len();
        for (i, n) in nodes.iter_mut().enumerate() {
            n.end = match () {
                () if i == 0 => count,
                () if n.kind == Kind::Group => i + 4,
                () => i + 1,
            };
        }
        nodes
    }

    fn told_by(nodes: &[Node], i: usize) -> ToldBy {
        Namesakes::find(nodes, &Names::find(nodes)).told_by(i)
    }

    #[test]
    fn a_button_is_known_by_the_words_in_its_row() {
        let nodes = list(&["Invoice 1001, open", "Invoice 1002, paid"]);
        assert_eq!(told_by(&nodes, 4), ToldBy::Row(Row { steps: 1, words: "invoice 1001 open".into() }));
        assert_eq!(told_by(&nodes, 8), ToldBy::Row(Row { steps: 1, words: "invoice 1002 paid".into() }));
        assert_eq!(told_by(&nodes, 7), told_by(&nodes, 8), "the fields have the same name as well");
        assert_eq!(outward(&nodes, 8, 1), 5);
    }

    #[test]
    fn a_control_with_a_name_of_its_own_needs_nothing_else() {
        let nodes = list(&["Only one"]);
        assert_eq!(told_by(&nodes, 4), ToldBy::Name);
        assert_eq!(told_by(&list(&["", ""]), 4), ToldBy::Nothing, "nothing beside it tells them apart");
    }

    #[test]
    fn the_last_button_of_a_list_is_still_known_by_its_row() {
        let row = |words: &str| ToldBy::Row(Row { steps: 1, words: words.into() });
        assert_eq!(told_by(&rows_of_a_page(&[("Plan.pdf", "Remove")]), 2), row("plan pdf"));
        assert_eq!(told_by(&rows_of_a_page(&[("3", "Messages")]), 2), ToldBy::Name, "only a count");
        // Every tab has a button to close it.
        let mut tabs = rows_of_a_page(&[("Inbox", ""), ("Drafts", "")]);
        (tabs[1].kind, tabs[3].kind) = (Kind::Tab, Kind::Tab);
        (tabs[2].name, tabs[4].name) = ("Close".into(), "Close".into());
        assert_eq!(told_by(&tabs, 4), row("drafts"));
    }

    #[test]
    fn a_row_without_a_name_is_known_by_what_is_in_it() {
        let mut nodes = list(&["Alice, 2 new messages"]);
        nodes[1].kind = Kind::Item;
        assert_eq!(told_by(&nodes, 1), ToldBy::Row(Row { steps: 0, words: "alice 2 new messages".into() }));
    }

    #[test]
    fn the_row_is_found_again_only_where_its_words_are() {
        let before = list(&["Invoice 1001", "Invoice 1002", "Invoice 1003"]);
        let row = told_by(&before, 8).row().cloned().expect("a row");
        let find = |rows: &[&str]| {
            let nodes = list(rows);
            let names = Names::find(&nodes);
            let all = Namesakes::find(&nodes, &names);
            (0..nodes.len()).filter(|&i| nodes[i].kind == Kind::Button && all.same_row(i, &row).is_some()).collect::<Vec<_>>()
        };
        assert_eq!(find(&["Invoice 1002", "Invoice 1003"]), [4], "it moved up");
        assert_eq!(find(&["Invoice 1001", "Invoice 1003"]), Vec::<usize>::new(), "it is gone");
        assert_eq!(find(&["Invoice 1002"]), [4], "the only one left");
        assert_eq!(find(&["Invoice 1003"]), Vec::<usize>::new(), "the only one left is another one");
    }

    #[test]
    fn a_box_that_only_wraps_another_one_does_not_count() {
        let mut nodes = vec![
            Node { kind: Kind::Group, end: 5, ..Node::default() },
            node(Kind::Text, "Tea", 0),
            node(Kind::Group, "", 0),
            node(Kind::Group, "", 2),
            node(Kind::Button, "Delete", 3),
        ];
        nodes[1].end = 2;
        nodes[2..].iter_mut().for_each(|n| n.end = 5);
        assert_eq!(boxes_around(&nodes, 4).collect::<Vec<_>>(), [0]);
        assert_eq!((outward(&nodes, 4, 0), outward(&nodes, 4, 1), outward(&nodes, 4, 9)), (4, 0, 4));
    }

    /// The way a browser tells about a list where every row is a text and a button.
    fn rows_of_a_page(rows: &[(&str, &str)]) -> Vec<Node> {
        let mut nodes = vec![Node { kind: Kind::List, end: 1 + rows.len() * 2, ..Node::default() }];
        for (text, button) in rows {
            let row = nodes.len();
            nodes.push(Node { end: row + 2, ..node(Kind::Item, &format!("{text}{button}"), 0) });
            nodes.push(Node { end: row + 2, ..node(Kind::Button, button, row) });
        }
        nodes.iter_mut().for_each(|n| n.maker = Maker::Web);
        nodes
    }

    #[test]
    fn a_row_is_known_by_its_words_and_not_by_those_on_its_buttons() {
        let before = rows_of_a_page(&[("Alice", "Follow"), ("Bob", "Follow")]);
        let row = Row { steps: 0, words: "alice".into() };
        assert_eq!(told_by(&before, 1), ToldBy::Row(row.clone()));
        assert_eq!(told_by(&before, 2), ToldBy::Row(Row { steps: 1, words: "alice".into() }));
        let after = rows_of_a_page(&[("Alice", "Following"), ("Bob", "Follow")]);
        let names = Names::find(&after);
        assert_eq!(names.shown[1], "Alice");
        assert_eq!(Namesakes::find(&after, &names).same_row(1, &row), Some(row));
    }

    #[test]
    fn a_row_that_was_half_scrolled_away_is_still_the_same() {
        // Its button was below the edge, so nobody could tell its name from the row's.
        let mut before = rows_of_a_page(&[("Plan.pdf", "Remove")]);
        before.truncate(2);
        (before[0].end, before[1].end) = (2, 2);
        assert_eq!(words_in(&before, 1), "plan pdfremove");
        let whole = rows_of_a_page(&[("Plan.pdf", "Remove"), ("Budget.xls", "Remove")]);
        assert!(still_says(&words_in(&before, 1), &all_words_in(&whole, 1)));
        assert!(!still_says(&words_in(&before, 1), &all_words_in(&whole, 3)));
    }

    #[test]
    fn long_rows_are_remembered_by_how_they_start() {
        let nodes = list(&[&"word ".repeat(500)]);
        assert_eq!(words_in(&nodes, 1).split(' ').count(), 61);
        assert_eq!(all_words_in(&nodes, 1).split(' ').count(), 500);
    }

    #[test]
    fn other_words_beside_a_control_make_it_doubtful() {
        let before = list(&["Report A.pdf, 3 MB"]);
        let row = beside(&before, 4).expect("words");
        assert!(is_beside(&list(&["Report A.pdf, 4 MB"]), 4, &row));
        assert!(!is_beside(&list(&["Budget.xls, 5 MB"]), 4, &row));
        assert_eq!(beside(&list(&[""]), 4), None);
    }

    #[test]
    fn a_folder_stays_the_same_when_it_is_opened() {
        let mut nodes = vec![node(Kind::TreeItem, "Pictures", 0), node(Kind::TreeItem, "Summer", 0), node(Kind::Text, "Summer", 1)];
        nodes[0].parent = None;
        (nodes[0].end, nodes[1].end, nodes[2].end) = (3, 3, 3);
        assert_eq!(words_in(&nodes, 0), "pictures");
    }

    #[test]
    fn words_leave_out_what_changes_with_use() {
        let nodes = list(&["Tea"]);
        assert_eq!(words_in(&nodes, 1), "tea");
        assert_eq!(words_in(&nodes, 99), "");
        let bare = [Node { kind: Kind::Item, name: "report.pdf".into(), end: 1, ..Node::default() }];
        assert_eq!(words_in(&bare, 0), "report pdf");
    }
}
