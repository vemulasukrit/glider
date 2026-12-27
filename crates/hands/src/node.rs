//! One control the way its program describes it, copied out of UI Automation into
//! plain data. Everything that decides what a model gets to see works on these.

use std::collections::VecDeque;

use glider_core::{Area, Can, Kind};

/// Which toolkit drew a control. The same request can mean different things:
/// "invoke" is a single click on a web page and a double click in a file list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Maker {
    /// Old Windows controls, Windows Forms, Explorer.
    #[default]
    Classic,
    /// Chrome, Edge, Electron, Firefox.
    Web,
    /// Windows 11 style apps.
    Xaml,
    Wpf,
}

#[derive(Clone, Debug)]
pub struct Node {
    /// Nodes are stored parent first, each followed by everything inside it.
    /// `end` is the index after the last node inside this one.
    pub end: usize,
    pub parent: Option<usize>,
    /// The number UI Automation gives a control for as long as it lives.
    pub runtime: Vec<i32>,
    pub kind: Kind,
    /// Scroll bars, window frames and separators: skipped with all they contain.
    pub junk: bool,
    /// A window inside the window, such as "Save changes?".
    pub dialog: bool,
    pub name: String,
    /// Tooltip or longer description.
    pub help: String,
    /// The name the programmer gave it.
    pub code_name: String,
    pub class: String,
    pub maker: Maker,
    /// `None` when it is empty, has none, or must not be read.
    pub value: Option<String>,
    pub area: Area,
    pub can: Can,
    /// What a slider or number field is set to, and the highest it takes.
    pub amount: Option<f64>,
    pub most: Option<f64>,
    /// Can be filled but has no place for a caret: most likely a date or time field of a
    /// page, which is a row of small number fields.
    pub in_parts: bool,
    /// How much of what is inside can be seen without scrolling, from 0 to 1.
    pub shows: f64,
    pub on: Option<bool>,
    /// A checkbox that is neither on nor off.
    pub partly: bool,
    pub open: Option<bool>,
    pub enabled: bool,
    pub focused: bool,
    pub focusable: bool,
    /// Shows a text that nobody can change.
    pub read_only: bool,
    pub offscreen: bool,
    pub password: bool,
    /// Its own window, for old controls that have one.
    pub hwnd: isize,
}

impl Default for Node {
    fn default() -> Node {
        Node {
            end: 0,
            parent: None,
            runtime: Vec::new(),
            kind: Kind::Other,
            junk: false,
            dialog: false,
            name: String::new(),
            help: String::new(),
            code_name: String::new(),
            class: String::new(),
            maker: Maker::Classic,
            value: None,
            area: Area::default(),
            can: Can::default(),
            amount: None,
            most: None,
            in_parts: false,
            shows: 1.0,
            on: None,
            partly: false,
            open: None,
            enabled: false,
            focused: false,
            focusable: false,
            read_only: false,
            offscreen: false,
            password: false,
            hwnd: 0,
        }
    }
}

impl Node {
    /// Something a user presses, fills or picks, in contrast to text and frames.
    pub fn is_control(&self) -> bool {
        matches!(
            self.kind,
            Kind::Button
                | Kind::Link
                | Kind::Edit
                | Kind::Check
                | Kind::Radio
                | Kind::Combo
                | Kind::MenuItem
                | Kind::Tab
                | Kind::TreeItem
                | Kind::Slider
                | Kind::Spinner
        ) || (self.is_row() && self.is_active())
            || (self.is_words() && self.can.press)
    }

    /// A line of a list or table.
    pub fn is_row(&self) -> bool {
        matches!(self.kind, Kind::Item | Kind::Row | Kind::Cell)
    }

    pub fn is_field(&self) -> bool {
        matches!(self.kind, Kind::Edit | Kind::Combo | Kind::Spinner | Kind::Slider)
    }

    pub fn is_words(&self) -> bool {
        matches!(self.kind, Kind::Text | Kind::Heading | Kind::Image)
    }

    /// Only holds other controls together.
    pub fn is_frame(&self) -> bool {
        matches!(
            self.kind,
            Kind::Group | Kind::Toolbar | Kind::List | Kind::Tree | Kind::Table | Kind::Menu | Kind::Document | Kind::Other
        )
    }

    pub fn is_active(&self) -> bool {
        self.can.press || self.can.toggle || self.can.select || self.can.expand || self.can.fill
    }

    /// Using it may change what it says: "Follow" becomes "Following".
    pub fn changes_with_use(&self) -> bool {
        self.is_field() || matches!(self.kind, Kind::Button | Kind::Check | Kind::Radio | Kind::Tab | Kind::MenuItem)
    }
}

/// The nodes directly inside node `of`.
pub fn children(nodes: &[Node], of: usize) -> impl Iterator<Item = usize> + '_ {
    let end = nodes[of].end;
    let mut next = of + 1;
    std::iter::from_fn(move || {
        if next >= end {
            return None;
        }
        let this = next;
        // Never stand still, even if a node was put together wrongly.
        next = nodes[this].end.max(this + 1);
        Some(this)
    })
}

/// What a row says by itself. Browsers name a row after all that is in it, run together,
/// like "Plan.pdfRemove", and do not tell about the text in any other way. So the names of
/// the controls in it come off again at both ends.
pub fn own_words(nodes: &[Node], of: usize, is_left_out: fn(&Node) -> bool) -> &str {
    let mut words = nodes[of].name.as_str();
    if words.is_empty() || nodes[of].maker != Maker::Web {
        return words;
    }
    let names = inside(nodes, of).map(|i| &nodes[i]).filter(|n| is_left_out(n) && !n.name.is_empty());
    let mut names: VecDeque<&str> = names.map(|n| n.name.as_str()).collect();
    while let Some(rest) = names.back().and_then(|last| words.strip_suffix(last)) {
        words = rest.trim_end();
        names.pop_back();
    }
    while let Some(rest) = names.front().and_then(|first| words.strip_prefix(first)) {
        words = rest.trim_start();
        names.pop_front();
    }
    words
}

/// Everything inside node `of`, at any depth.
pub fn inside(nodes: &[Node], of: usize) -> std::ops::Range<usize> {
    of + 1..nodes[of].end.max(of + 1)
}
