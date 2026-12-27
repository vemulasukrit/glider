//! Turns the thousands of nodes of a window into the short list a model reads:
//! what can be pressed or filled, what it is called, and the words around it.

use std::borrow::Cow;

use glider_core::{Area, Can, Item, Kind};

use crate::moments;
use crate::node::{Maker, Node, children, inside, own_words};
use crate::order::reading_order;
use crate::words::{Search, from_program_name, plain, says_something};

pub const USUAL_LIMIT: usize = 150;

/// What to list.
pub struct Wish<'a> {
    /// The visible part of the window.
    pub window: Area,
    /// Nodes before this index belong to open menus and lists that float above the window.
    pub popups_end: usize,
    pub search: Option<&'a Search>,
    pub limit: usize,
    /// The window is minimized, so positions mean nothing.
    pub no_places: bool,
}

/// One control that made it into the list, and the node it came from.
pub struct Line {
    pub node: usize,
    pub item: Item,
}

#[derive(Default)]
pub struct Flat {
    pub lines: Vec<Line>,
    pub more: usize,
    pub thin: bool,
}

/// How much a line matters when there is not room for all. The first matters most.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Weight {
    /// Has the keyboard, or is part of an open menu.
    Now,
    /// Buttons and fields.
    Main,
    Landmark,
    /// Links and rows.
    Entry,
    Words,
    Nameless,
    Frame,
}

struct Draft {
    node: usize,
    weight: Weight,
    /// The listed line this one is inside of.
    up: Option<usize>,
    kept: bool,
    /// Set when several pieces of text were joined into this line.
    joined: Option<(String, Area)>,
    /// How well it fits the search words.
    hits: u8,
}

pub fn flatten(nodes: &[Node], wish: &Wish) -> Flat {
    let mut pass = Pass { nodes, names: Names::find(nodes), sight: parts_in_sight(nodes, wish), wish, drafts: Vec::new(), hidden: 0 };
    let mut root = 0;
    while root < nodes.len() {
        pass.visit(root, None, None);
        root = nodes[root].end.max(root + 1);
    }
    if wish.search.is_some() {
        pass.keep_best_hits();
    } else {
        pass.drop_repeats();
        pass.join_words();
    }
    pass.drop_empty_frames();
    let scrolled_away = pass.hidden.max(pass.beyond_the_edges());
    let cut = choose(&mut pass.drafts, wish.limit);
    pass.drop_empty_frames();
    let thin = !wish.no_places && wish.search.is_none() && pass.is_thin();
    Flat { more: scrolled_away + cut, thin, lines: pass.lines() }
}

struct Pass<'a> {
    nodes: &'a [Node],
    names: Names<'a>,
    /// The part of each node that can be seen, empty if none.
    sight: Vec<Area>,
    wish: &'a Wish<'a>,
    drafts: Vec<Draft>,
    hidden: usize,
}

impl Pass<'_> {
    /// `up` is the listed line around this node, `owner` the control or row it is a part of.
    fn visit(&mut self, i: usize, up: Option<usize>, owner: Option<usize>) {
        let nodes = self.nodes;
        let n = &nodes[i];
        if n.junk {
            return;
        }
        let weight = self.weigh(i, owner);
        let up_inside = weight.and_then(|w| self.list(i, w, up)).or(up);
        // The options of a closed dropdown are not on the screen in any sense.
        if n.kind == Kind::Combo && n.open == Some(false) {
            return;
        }
        let has_parts = n.is_control() || n.is_row() || n.kind == Kind::Heading || is_card(nodes, i);
        let owner = if weight.is_some() && has_parts { Some(i) } else { owner };
        for child in self.in_reading_order(i) {
            self.visit(child, up_inside, owner);
        }
    }

    /// Adds a line, unless the control is scrolled away or not what was searched for.
    fn list(&mut self, i: usize, weight: Weight, up: Option<usize>) -> Option<usize> {
        let hits = self.hits(i);
        if hits == 0 {
            return None;
        }
        if self.wish.search.is_none() && !self.wish.no_places && self.sight[i].is_empty() {
            self.hidden += usize::from(weight != Weight::Frame);
            return None;
        }
        self.drafts.push(Draft { node: i, weight, up, kept: true, joined: None, hits });
        Some(self.drafts.len() - 1)
    }

    /// Web pages and lists already come in the right order. Other windows list their
    /// parts in the order the programmer made them, so those are sorted by place.
    fn in_reading_order(&self, i: usize) -> Vec<usize> {
        let native: Vec<usize> = children(self.nodes, i).collect();
        let sorted_already = matches!(self.nodes[i].kind, Kind::List | Kind::Tree | Kind::Table | Kind::Menu | Kind::Row | Kind::Combo)
            || native.iter().any(|&c| self.nodes[c].maker == Maker::Web);
        if sorted_already || native.len() < 2 {
            return native;
        }
        let boxes: Vec<Area> = native.iter().map(|&c| self.reach(c)).collect();
        reading_order(&boxes).into_iter().map(|n| native[n]).collect()
    }

    /// The box of a node, or of what is in it when the node itself has none.
    fn reach(&self, i: usize) -> Area {
        if !self.nodes[i].area.is_empty() {
            return self.nodes[i].area;
        }
        inside(self.nodes, i).map(|j| self.nodes[j].area).fold(Area::default(), Area::union)
    }

    fn hits(&self, i: usize) -> u8 {
        let Some(search) = self.wish.search else {
            return 1;
        };
        let n = &self.nodes[i];
        let mut text = format!("{} {} {}", self.names.shown[i], n.help, n.kind.word());
        if !n.password
            && let Some(value) = &n.value
        {
            text = format!("{text} {value}");
        }
        if n.is_control() || n.is_row() {
            text = format!("{text} {}", words_inside(self.nodes, i).join(" "));
        }
        if tick_of(self.nodes, i).is_some() {
            text += " checkbox";
        }
        search.hits(&text)
    }

    /// Whether a node deserves a line, and how important the line is.
    fn weigh(&self, i: usize, owner: Option<usize>) -> Option<Weight> {
        let n = &self.nodes[i];
        let named = says_something(&self.names.shown[i]);
        // A mail and the box to tick it are one line: "row ... off".
        if owner.is_some_and(|o| tick_of(self.nodes, o) == Some(i)) {
            return None;
        }
        if self.names.is_label[i] || owner.is_some_and(|o| self.is_part_of(i, o)) || self.is_speck(i) {
            return None;
        }
        let weight = match n.kind {
            _ if n.is_control() && !named && !n.password && n.value.is_none() => Weight::Nameless,
            _ if n.is_row() && !n.is_active() => self.weigh_plain_row(i)?,
            _ if n.is_row() && n.value.is_none() && is_cell_address(&n.name) => Weight::Nameless,
            Kind::Link | Kind::Item | Kind::Row | Kind::Cell | Kind::TreeItem => Weight::Entry,
            _ if n.is_control() => Weight::Main,
            Kind::Heading | Kind::Document if named => Weight::Landmark,
            _ if n.dialog && named && n.parent.is_some() => Weight::Landmark,
            _ if named && (is_card(self.nodes, i) || (n.is_frame() && (n.can.expand || n.can.toggle))) => Weight::Main,
            Kind::Text | Kind::Image | Kind::Progress if named => Weight::Words,
            _ if n.is_frame() && named && !self.repeats_the_title(i) => Weight::Frame,
            _ => return None,
        };
        let now = i < self.wish.popups_end || (n.focused && !n.is_frame());
        Some(if now && weight != Weight::Frame { Weight::Now } else { weight })
    }

    /// A row nobody can click is worth a line for its words, unless it only wraps controls.
    fn weigh_plain_row(&self, i: usize) -> Option<Weight> {
        let has_controls = inside(self.nodes, i).any(|j| self.nodes[j].is_control());
        let has_words = !words_inside(self.nodes, i).is_empty() || text_beside_controls(self.nodes, i).is_some();
        ((has_words || !has_controls) && says_something(&self.names.shown[i])).then_some(Weight::Words)
    }

    /// Text meant only for screen readers is often drawn one pixel big.
    fn is_speck(&self, i: usize) -> bool {
        let a = self.nodes[i].area;
        !self.wish.no_places && !a.is_empty() && (a.w <= 2 || a.h <= 2)
    }

    /// True for frames that only say again which window this is.
    fn repeats_the_title(&self, i: usize) -> bool {
        let Some(parent) = self.nodes[i].parent else {
            return true;
        };
        let root = std::iter::successors(Some(parent), |&p| self.nodes[p].parent).last().unwrap_or(parent);
        let title = plain(&self.names.shown[root]);
        let all_in_title = plain(&self.names.shown[i]).split(' ').all(|w| title.split(' ').any(|t| t == w));
        let (whole, part) = (self.nodes[root].area, self.nodes[i].area);
        let nearly_all = i64::from(part.w) * i64::from(part.h) * 10 >= i64::from(whole.w) * i64::from(whole.h) * 7;
        self.names.shown[parent] == self.names.shown[i] || (all_in_title && nearly_all)
    }

    /// True for the pieces a control is made of: its label, its arrow, the parts of its row.
    fn is_part_of(&self, i: usize, owner: usize) -> bool {
        let (n, o) = (&self.nodes[i], &self.nodes[owner]);
        if n.kind == Kind::Cell && self.wish.search.is_some() {
            return false;
        }
        if (n.is_words() && !n.is_control()) || n.kind == Kind::Cell || n.kind == Kind::Progress {
            return !is_elsewhere(o.area, n.area);
        }
        if n.is_frame() {
            return !n.dialog;
        }
        if o.kind == Kind::Heading {
            // A link inside a heading is what gets pressed; the heading steps aside later.
            return false;
        }
        let part_by_kind = match o.kind {
            Kind::Edit => n.kind == Kind::Spinner && moments::sort_of(self.nodes, owner).is_some(),
            Kind::Slider => true,
            Kind::Spinner => n.kind != Kind::Edit || o.can.fill,
            Kind::Combo => n.kind == Kind::Button || (n.kind == Kind::Edit && (o.can.fill || !n.can.fill)),
            Kind::Tab => n.kind == Kind::Button && !is_elsewhere(o.area, n.area),
            _ if o.is_row() || o.kind == Kind::TreeItem => n.kind == Kind::Edit && !n.can.fill,
            _ => false,
        };
        part_by_kind || (!self.names.shown[i].is_empty() && self.names.shown[i] == self.names.shown[owner])
    }

    /// Only the best kind of hit is worth showing: exact words beat a likely typing mistake.
    fn keep_best_hits(&mut self) {
        let best = self.drafts.iter().map(|d| d.hits.min(2)).max().unwrap_or(0);
        for d in &mut self.drafts {
            d.kept = d.hits.min(2) == best;
        }
    }

    /// Drops text that says the same as the control or heading right next to it.
    fn drop_repeats(&mut self) {
        let plain_names: Vec<String> = self.drafts.iter().map(|d| plain(&self.names.shown[d.node])).collect();
        let is_words = |d: &Draft| matches!(self.nodes[d.node].kind, Kind::Text | Kind::Image | Kind::Heading) && d.weight != Weight::Now;
        for n in 0..self.drafts.len() {
            if !is_words(&self.drafts[n]) {
                continue;
            }
            let same_as = |other: usize| {
                let (a, b) = (&self.nodes[self.drafts[n].node], &self.nodes[self.drafts[other].node]);
                let gives_way = match a.kind {
                    // A link of the same name nearby does not make the title of a page useless.
                    Kind::Heading => !b.is_words() && inside(self.nodes, self.drafts[n].node).contains(&self.drafts[other].node),
                    _ => !b.is_words() || b.kind == Kind::Heading,
                };
                gives_way && plain_names[other] == plain_names[n]
            };
            let near = [n.checked_sub(1), Some(n + 1), Some(n + 2)];
            if near.into_iter().flatten().any(|o| o < self.drafts.len() && same_as(o)) {
                self.drafts[n].kept = false;
            }
        }
        // A frame around a single control of the same name adds nothing.
        for n in 0..self.drafts.len().saturating_sub(1) {
            if self.drafts[n].weight == Weight::Frame && self.drafts[n + 1].up == Some(n) && plain_names[n] == plain_names[n + 1] {
                self.drafts[n].kept = false;
            }
        }
    }

    /// Pages split a sentence into many pieces. Pieces next to each other become one line.
    fn join_words(&mut self) {
        let mut last: Option<usize> = None;
        for n in 0..self.drafts.len() {
            if !self.drafts[n].kept {
                continue;
            }
            match last {
                Some(l) if self.continues(l, n) => {
                    let (text, area) = self.text_of(l);
                    let (more, more_area) = self.text_of(n);
                    self.drafts[l].joined = Some((format!("{text} {more}"), area.union(more_area)));
                    self.drafts[n].kept = false;
                }
                _ => last = Some(n),
            }
        }
    }

    fn text_of(&self, n: usize) -> (String, Area) {
        let d = &self.drafts[n];
        d.joined.clone().unwrap_or_else(|| (self.names.shown[d.node].to_string(), self.sight[d.node]))
    }

    /// True if text `b` stands right behind text `a` on the same line.
    fn continues(&self, a: usize, b: usize) -> bool {
        const LONGEST: usize = 240;
        let (na, nb) = (&self.nodes[self.drafts[a].node], &self.nodes[self.drafts[b].node]);
        let plain_text = |n: &Node| n.kind == Kind::Text && !n.can.press && n.maker == Maker::Web;
        if !plain_text(na) || !plain_text(nb) || na.parent != nb.parent {
            return false;
        }
        let ((text, a), (more, b)) = (self.text_of(a), self.text_of(b));
        let same_line = (a.bottom().min(b.bottom()) - a.y.max(b.y)) * 2 >= a.h.min(b.h);
        same_line && (-4..=40).contains(&(b.x - a.right())) && text.len() + more.len() < LONGEST
    }

    /// A frame is only worth its line if something inside it is listed.
    fn drop_empty_frames(&mut self) {
        let mut has_inside = vec![false; self.drafts.len()];
        // Lines come after the frame they are in, so going backwards sees the inside first.
        for n in (0..self.drafts.len()).rev() {
            let d = &mut self.drafts[n];
            d.kept &= d.weight != Weight::Frame || has_inside[n];
            if (d.kept || has_inside[n])
                && let Some(up) = d.up
            {
                has_inside[up] = true;
            }
        }
    }

    /// About how many lines there are above and below what lists and pages show now.
    /// Long lists do not even make the rows nobody sees, so counting would not find them.
    fn beyond_the_edges(&self) -> usize {
        if self.wish.search.is_some() || self.wish.no_places {
            return 0;
        }
        let share = |i: usize| {
            let around = std::iter::successors(self.nodes[i].parent, |&p| self.nodes[p].parent);
            around.map(|p| self.nodes[p].shows).find(|&s| s < 1.0).unwrap_or(1.0)
        };
        let lines = self.drafts.iter().filter(|d| d.kept && d.weight != Weight::Frame);
        round_off(lines.map(|d| 1.0 / share(d.node) - 1.0).sum())
    }

    /// True if a picture is needed: almost nothing is described, or one big part is blank.
    fn is_thin(&self) -> bool {
        const ENOUGH: usize = 5;
        let useful = self.drafts.iter().filter(|d| d.kept && d.weight < Weight::Nameless).count();
        if useful < ENOUGH {
            return true;
        }
        let size = |a: Area| i64::from(a.w) * i64::from(a.h);
        let whole = size(self.wish.window).max(1);
        (0..self.nodes.len()).any(|i| size(self.sight[i]) * 10 >= whole * 4 && self.is_blank(i))
    }

    /// Says nothing about what is drawn in it: a canvas, a video, a drawing.
    fn is_blank(&self, i: usize) -> bool {
        let n = &self.nodes[i];
        let enough = match n.kind {
            // One line of text on a page is a short page. Two buttons on a drawing say nothing about it.
            Kind::Document => 1,
            Kind::Image => 3,
            // Pages have plenty of empty boxes. Their drawings are images.
            Kind::Group | Kind::Other if n.maker != Maker::Web && !n.class.starts_with("Chrome_") => 3,
            _ => return false,
        };
        let has_words = n.value.as_ref().is_some_and(|v| n.kind != Kind::Document || !v.contains("://"));
        let on_it = self.drafts.iter().filter(|d| d.kept && d.node != i && self.sight[i].contains(self.sight[d.node].center()));
        !n.junk && !has_words && on_it.take(enough).count() < enough
    }

    fn lines(&self) -> Vec<Line> {
        let mut depth = vec![0u8; self.drafts.len()];
        let mut lines = Vec::new();
        for (n, d) in self.drafts.iter().enumerate() {
            depth[n] = d.up.map_or(0, |up| depth[up].saturating_add(u8::from(self.drafts[up].kept)));
            if d.kept {
                lines.push(Line { node: d.node, item: self.item(n, depth[n]) });
            }
        }
        lines
    }

    fn item(&self, draft: usize, depth: u8) -> Item {
        let i = self.drafts[draft].node;
        let n = &self.nodes[i];
        let (name, area) = self.text_of(draft);
        let tick = tick_of(self.nodes, i).map(|t| &self.nodes[t]);
        Item {
            id: 0,
            kind: shown_kind(self.nodes, i),
            name,
            value: self.shown_value(i),
            area: if area.is_empty() { n.area } else { area },
            can: Can { toggle: n.can.toggle || tick.is_some(), ..n.can },
            on: tick.map_or(if n.partly { None } else { n.on }, |t| t.on),
            open: n.open,
            enabled: n.enabled,
            focused: n.focused || (n.in_parts && inside(self.nodes, i).any(|j| self.nodes[j].focused)),
            password: n.password,
            depth,
        }
    }

    fn shown_value(&self, i: usize) -> Option<String> {
        let n = &self.nodes[i];
        if n.password {
            return None;
        }
        if n.partly {
            return Some("partly ticked".into());
        }
        match n.kind {
            Kind::Edit if n.in_parts => moments::written_in(self.nodes, i).or_else(|| n.value.clone()),
            Kind::Edit | Kind::Combo | Kind::Spinner | Kind::Slider | Kind::Progress | Kind::Document => n.value.clone(),
            Kind::Item | Kind::Row | Kind::Cell | Kind::TreeItem => self.rest_of_row(i).or_else(|| n.value.clone()),
            _ => None,
        }
    }

    /// What a row says besides its name: date, size, sender.
    fn rest_of_row(&self, i: usize) -> Option<String> {
        let name = plain(&self.names.shown[i]);
        let rest: Vec<&str> = words_inside(self.nodes, i).into_iter().filter(|w| !name.contains(&plain(w))).collect();
        (!rest.is_empty()).then(|| shorten(&rest.join(", "), 200))
    }
}

/// An estimate should look like one: 1587.3 becomes 1600.
fn round_off(n: f64) -> usize {
    let n = n.round().clamp(0.0, 1e6);
    if n < 20.0 {
        return n as usize;
    }
    let step = 10f64.powf(n.log10().floor() - 1.0);
    ((n / step).round() * step) as usize
}

/// Which lines stay when there are more than fit. Returns how many were cut.
fn choose(drafts: &mut [Draft], limit: usize) -> usize {
    let count = |drafts: &[Draft], w: Weight| drafts.iter().filter(|d| d.kept && d.weight == w).count();
    let all = drafts.iter().filter(|d| d.kept && d.weight != Weight::Frame).count();
    // Text must not push out the controls of a long page, nor the controls all of its text.
    let for_words = count(drafts, Weight::Words).min(limit * 3 / 10);
    let mut room = limit - for_words;
    for weight in [Weight::Now, Weight::Main, Weight::Landmark, Weight::Entry, Weight::Words, Weight::Nameless, Weight::Frame] {
        if weight == Weight::Words {
            room += for_words;
        }
        for d in drafts.iter_mut().filter(|d| d.kept && d.weight == weight) {
            d.kept = room > 0;
            room = room.saturating_sub(1);
        }
    }
    all - drafts.iter().filter(|d| d.kept && d.weight != Weight::Frame).count()
}

/// Things that can be clicked are called buttons, whatever the program calls them.
fn shown_kind(nodes: &[Node], i: usize) -> Kind {
    match nodes[i].kind {
        _ if is_card(nodes, i) => Kind::Button,
        Kind::Text if nodes[i].can.press => Kind::Link,
        kind => kind,
    }
}

/// A clickable box with some words and perhaps a few buttons in it. Pages also make
/// whole sections "clickable" for their own purposes, and those are no buttons.
pub fn is_card(nodes: &[Node], i: usize) -> bool {
    let n = &nodes[i];
    n.can.press
        && !n.dialog
        && matches!(n.kind, Kind::Group | Kind::Other)
        && n.end - i < 80
        && inside(nodes, i).filter(|&j| nodes[j].is_control()).count() < 5
}

/// "B7": an empty cell of a spreadsheet, one of hundreds.
fn is_cell_address(name: &str) -> bool {
    let bare: String = name.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    let digits = bare.trim_start_matches(|c: char| c.is_ascii_uppercase());
    let letters = bare.len() - digits.len();
    (1..=3).contains(&letters) && (1..=7).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit())
}

/// What can be seen of every node: its box, cut off by the window and by the lists
/// and pages it scrolls in.
fn parts_in_sight(nodes: &[Node], wish: &Wish) -> Vec<Area> {
    const EVERYWHERE: Area = Area::new(-100_000, -100_000, 200_000, 200_000);
    // A few programs say of everything that it is off the screen.
    let flags_count = nodes.iter().any(|n| !n.offscreen && n.parent.is_some() && !n.area.is_empty());
    let mut sight = vec![Area::default(); nodes.len()];
    let mut opening = vec![EVERYWHERE; nodes.len()];
    for (i, n) in nodes.iter().enumerate() {
        let around = match n.parent {
            Some(p) => opening[p],
            None if i < wish.popups_end => EVERYWHERE,
            None => wish.window,
        };
        let part = n.area.intersect(around);
        let scrolls = n.can.scroll || matches!(n.kind, Kind::Document | Kind::List | Kind::Tree | Kind::Table);
        let unfolds = n.open == Some(true) && matches!(n.kind, Kind::Combo | Kind::MenuItem | Kind::Button);
        opening[i] = match () {
            // An open list may hang out of the window it belongs to.
            () if unfolds => EVERYWHERE,
            () if scrolls && !part.is_empty() => part,
            () => around,
        };
        if !n.offscreen || !flags_count {
            sight[i] = part;
        }
    }
    sight
}

/// True if `inner` lies outside `outer`, like the page that belongs to a tab.
fn is_elsewhere(outer: Area, inner: Area) -> bool {
    !outer.is_empty() && !inner.is_empty() && !outer.contains(inner.center())
}

/// What every node is called, after borrowing words for those without a name.
pub struct Names<'a> {
    pub shown: Vec<Cow<'a, str>>,
    /// Text that became the name of the field next to it, so it needs no line of its own.
    is_label: Vec<bool>,
}

impl<'a> Names<'a> {
    pub fn find(nodes: &'a [Node]) -> Names<'a> {
        let mut names = Names { shown: Vec::with_capacity(nodes.len()), is_label: vec![false; nodes.len()] };
        for i in 0..nodes.len() {
            let shown = names.name(nodes, i);
            // Says what can be written there.
            let sort = moments::sort_of(nodes, i).map(|sort| format!("{shown} ({sort})"));
            names.shown.push(sort.map_or(shown, Cow::Owned));
        }
        names
    }

    fn name(&mut self, nodes: &'a [Node], i: usize) -> Cow<'a, str> {
        let n = &nodes[i];
        if says_something(&n.name) {
            if n.is_row() || n.kind == Kind::Heading {
                let own = own_words(nodes, i, Node::changes_with_use);
                return Cow::Borrowed(if says_something(own) { own } else { &n.name });
            }
            if !n.is_field() && n.kind != Kind::List {
                return Cow::Borrowed(&n.name);
            }
            // Programs often name a field after the text beside it, which then says nothing new.
            if let Some(label) = label_of(nodes, i).filter(|&label| plain(&nodes[label].name) == plain(&n.name)) {
                self.is_label[label] = true;
            }
            return Cow::Borrowed(without_colon(&n.name));
        }
        let needs_a_name = n.is_control() || n.is_row() || n.password || is_card(nodes, i);
        if !needs_a_name {
            return Cow::Borrowed(&n.name);
        }
        if (n.is_field() || matches!(n.kind, Kind::Check | Kind::Radio))
            && let Some(label) = label_of(nodes, i)
        {
            self.is_label[label] = true;
            return Cow::Borrowed(without_colon(&nodes[label].name));
        }
        if !n.is_field() {
            let words = words_inside(nodes, i);
            if !words.is_empty() {
                return Cow::Owned(shorten(&words.join(if n.is_row() { ", " } else { " " }), 160));
            }
        }
        if says_something(&n.help) {
            return Cow::Borrowed(&n.help);
        }
        if n.kind == Kind::Link
            && let Some(address) = &n.value
        {
            return Cow::Owned(short_address(address));
        }
        from_program_name(&n.code_name).map_or(Cow::Borrowed(&n.name), Cow::Owned)
    }
}

/// The box in a row that marks it, as in a list of mails. A box with words of its own is a control for itself.
pub fn tick_of(nodes: &[Node], row: usize) -> Option<usize> {
    if !matches!(nodes[row].kind, Kind::Item | Kind::Row) || nodes[row].can.toggle {
        return None;
    }
    let of_row = plain(&nodes[row].name);
    let marks = |i: &usize| {
        let name = plain(&nodes[*i].name);
        name.is_empty() || name == of_row || matches!(name.as_str(), "select" | "select row" | "select item" | "checkbox" | "check box")
    };
    // A table inside of the row has rows with boxes of their own.
    let is_direct = |i: &usize| !std::iter::successors(nodes[*i].parent, |&p| nodes[p].parent).take_while(|&p| p != row).any(|p| matches!(nodes[p].kind, Kind::Item | Kind::Row));
    let mut ticks = inside(nodes, row).filter(|&i| nodes[i].kind == Kind::Check && nodes[i].can.toggle && !nodes[i].junk).filter(is_direct);
    let first = ticks.next().filter(marks)?;
    ticks.next().is_none_or(|second| !marks(&second)).then_some(first)
}

/// "Email: *" is the label of a field called "Email".
fn without_colon(label: &str) -> &str {
    label.trim_end_matches([':', '*', ' '])
}

/// Words that belong to node `of`, leaving out those of controls inside it.
fn words_inside(nodes: &[Node], of: usize) -> Vec<&str> {
    const MOST: usize = 24;
    let mut words: Vec<&str> = Vec::new();
    let end = nodes[of].end;
    let mut next = of + 1;
    while next < end && words.len() < MOST {
        let n = &nodes[next];
        let after = n.end.max(next + 1);
        let fills_a_cell = n.kind == Kind::Cell || (n.is_field() && !n.can.fill);
        if n.junk || n.password || is_elsewhere(nodes[of].area, n.area) || (n.is_control() && !fills_a_cell) {
            next = after;
            continue;
        }
        let holds_a_control = n.kind == Kind::Cell && inside(nodes, next).any(|j| nodes[j].is_control());
        let said = match &n.value {
            _ if !fills_a_cell && !n.is_words() => None,
            _ if holds_a_control => text_beside_controls(nodes, next),
            Some(value) if fills_a_cell => Some(value.as_str()),
            _ => Some(n.name.as_str()),
        };
        match said.filter(|said| says_something(said)) {
            Some(said) => {
                if !words.contains(&said) {
                    words.push(said);
                }
                next = after;
            }
            None => next += 1,
        }
    }
    words
}

/// What stands in a row of a page besides its controls.
fn text_beside_controls(nodes: &[Node], row: usize) -> Option<&str> {
    let says_it_all = nodes[row].maker == Maker::Web;
    Some(own_words(nodes, row, Node::is_control)).filter(|text| says_it_all && says_something(text))
}

/// The text next to a control that has no name of its own: left of a field or right
/// above it, right of a checkbox.
fn label_of(nodes: &[Node], control: usize) -> Option<usize> {
    let after = matches!(nodes[control].kind, Kind::Check | Kind::Radio);
    let mut around = nodes[control].parent?;
    for _ in 0..2 {
        let nearest = inside(nodes, around)
            .take(200)
            .filter(|&t| nodes[t].kind == Kind::Text && !nodes[t].offscreen && says_something(&nodes[t].name))
            .filter_map(|t| Some((label_distance(nodes[control].area, nodes[t].area, after)?, t)))
            .min();
        if let Some((_, label)) = nearest {
            return Some(label);
        }
        around = nodes[around].parent?;
    }
    None
}

fn label_distance(control: Area, text: Area, after: bool) -> Option<i32> {
    if control.is_empty() || text.is_empty() {
        return None;
    }
    let shared = control.bottom().min(text.bottom()) - control.y.max(text.y);
    let beside = if after { text.x - control.right() } else { control.x - text.right() };
    let farthest = if after { 40 } else { 240 };
    if shared * 2 >= control.h.min(text.h) && (-4..=farthest).contains(&beside) {
        return Some(beside.max(0));
    }
    let above = control.y - text.bottom();
    let lined_up = text.x < control.right() && text.right() > control.x;
    // A label above only counts when there is none beside.
    (!after && lined_up && (-4..=32).contains(&above)).then(|| 1000 + above.max(0))
}

/// "https://www.example.com/pricing?x=1" becomes "example.com/pricing".
fn short_address(url: &str) -> String {
    let bare = url.split_once("://").map_or(url, |(_, rest)| rest);
    let bare = bare.split(['?', '#']).next().unwrap_or(bare);
    shorten(bare.trim_start_matches("www.").trim_end_matches('/'), 60)
}

pub fn shorten(text: &str, most: usize) -> String {
    match text.char_indices().nth(most) {
        Some((cut, _)) => format!("{}…", text[..cut].trim_end()),
        None => text.to_owned(),
    }
}

#[cfg(test)]
#[path = "flatten_tests.rs"]
mod tests;
