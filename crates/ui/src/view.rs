//! Screens as trees of boxes. A screen is described afresh whenever something
//! changes: rows, columns and grids of words, icons and text boxes. `Ui` lays
//! the description out, paints it and turns clicks and keys into messages.
//! Nothing here comes from Windows.

use std::hash::{Hash, Hasher};
use std::rc::Rc;

use taffy::prelude::*;
use taffy::style::Overflow;

use crate::canvas::{Canvas, Color, Rect};
use crate::svg::Pic;
use crate::text::{Fonts, Mark, Type};
use crate::theme;

/// The name of a box that must be remembered from one description to the next.
pub type Key = u64;

pub fn key(name: impl Hash) -> Key {
    let mut h = std::hash::DefaultHasher::new();
    name.hash(&mut h);
    h.finish() | 1
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pointer {
    #[default]
    Arrow,
    Hand,
    Text,
}

/// How a box comes and goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Enter {
    #[default]
    Still,
    /// Fades in, and dissolves when it goes.
    Fade,
    /// Fades in while moving up a little. For new messages and rows.
    Rise,
    /// Grows out of its top edge, and shrinks away when it goes. For menus.
    Pop,
}

#[derive(Clone, Debug)]
pub(crate) struct Words {
    pub text: Rc<str>,
    pub marks: Rc<[Mark]>,
    pub tones: Rc<[Color]>,
    pub ty: Type,
    /// 0 = as many as needed.
    pub lines: u16,
    /// A band of light moves through the words.
    pub shimmer: bool,
    /// New words float in one after the other. For live speech.
    pub arrive: bool,
    /// A round dot writes them.
    pub pen: bool,
    /// Place in reading order, when the words can be selected with the mouse.
    pub select: Option<u64>,
}

#[derive(Clone, Debug)]
pub(crate) struct Field {
    pub hint: Rc<str>,
    pub ty: Type,
    /// Enter sends instead of starting a new line.
    pub enter_sends: bool,
    pub secret: bool,
}

/// What a custom drawing gets to work with.
pub struct Pen<'a> {
    pub canvas: &'a mut Canvas,
    pub fonts: &'a mut Fonts,
    pub area: Rect,
    /// 0 to 1, springy.
    pub hover: f32,
    pub time: f32,
}

pub(crate) enum Body {
    Box,
    Words(Words),
    Icon { pic: Pic, size: f32, weight: f32, progress: f32, spin: bool },
    Field(Field),
    Draw(Rc<dyn Fn(&mut Pen)>),
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Look {
    pub fill: Color,
    pub fill_to: Option<(Color, f32)>,
    pub hover: Color,
    pub ring: Color,
    pub ring_w: f32,
    pub round: [f32; 4],
    pub shadow: Option<(f32, f32, f32)>,
    /// Size while pressed.
    pub squeeze: f32,
    pub fade: f32,
    pub ink: Option<Color>,
    pub hover_ink: Option<Color>,
    pub clip: bool,
    pub glide: bool,
    pub enter: Enter,
    pub above: bool,
    pub ease_height: bool,
    /// Clear glass: its tint, and how dark its middle is.
    pub lens: Option<(Color, f32)>,
}

/// What a box does when it is used.
pub(crate) struct Act<M> {
    pub press: Option<M>,
    pub alt: Option<M>,
    pub drag: Option<Rc<dyn Fn(f32, f32) -> M>>,
    pub link: Option<Rc<dyn Fn(u16) -> M>>,
    pub submit: Option<M>,
    pub change: Option<M>,
    pub outside: Option<M>,
    pub pointer: Pointer,
    pub tip: Option<Rc<str>>,
    /// Dragging this box moves the window.
    pub grip: bool,
    /// Clicks stop here instead of reaching what is underneath.
    pub block: bool,
}

impl<M> Default for Act<M> {
    fn default() -> Self {
        Act {
            press: None,
            alt: None,
            drag: None,
            link: None,
            submit: None,
            change: None,
            outside: None,
            pointer: Pointer::Arrow,
            tip: None,
            grip: false,
            block: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Scroll {
    No,
    Yes,
    /// Stays at the end while new things are added, until the user scrolls up.
    FollowEnd,
}

pub struct View<M> {
    pub style: Style,
    pub(crate) look: Look,
    pub(crate) body: Body,
    pub(crate) kids: Vec<View<M>>,
    pub(crate) key: Option<Key>,
    pub(crate) act: Option<Rc<Act<M>>>,
    pub(crate) scroll: Scroll,
    pub(crate) node: Option<NodeId>,
}

impl<M> View<M> {
    fn new(body: Body) -> View<M> {
        View {
            style: Style { display: Display::Flex, position: Position::Relative, ..Default::default() },
            look: Look {
                fill: Color::CLEAR,
                fill_to: None,
                hover: Color::CLEAR,
                ring: Color::CLEAR,
                ring_w: 0.0,
                round: [0.0; 4],
                shadow: None,
                squeeze: 1.0,
                fade: 1.0,
                ink: None,
                hover_ink: None,
                clip: false,
                glide: false,
                enter: Enter::Still,
                above: false,
                ease_height: false,
                lens: None,
            },
            body,
            kids: Vec::new(),
            key: None,
            act: None,
            scroll: Scroll::No,
            node: None,
        }
    }

    fn act(&mut self) -> &mut Act<M> {
        Rc::get_mut(self.act.get_or_insert_with(Default::default)).expect("a view being built is not shared")
    }

    // -------------------------------------------------------------- layout

    pub fn gap(mut self, g: f32) -> Self {
        self.style.gap = Size { width: length(g), height: length(g) };
        self
    }
    /// Different gaps between columns and between rows.
    pub fn gaps(mut self, columns: f32, rows: f32) -> Self {
        self.style.gap = Size { width: length(columns), height: length(rows) };
        self
    }
    pub fn pad(self, all: f32) -> Self {
        self.pad4(all, all, all, all)
    }
    /// Top and bottom, then left and right.
    pub fn pad2(self, v: f32, h: f32) -> Self {
        self.pad4(v, h, v, h)
    }
    pub fn pad4(mut self, top: f32, right: f32, bottom: f32, left: f32) -> Self {
        self.style.padding =
            taffy::Rect { top: length(top), right: length(right), bottom: length(bottom), left: length(left) };
        self
    }
    pub fn margin(mut self, top: f32, right: f32, bottom: f32, left: f32) -> Self {
        self.style.margin =
            taffy::Rect { top: length(top), right: length(right), bottom: length(bottom), left: length(left) };
        self
    }
    pub fn w(mut self, w: f32) -> Self {
        self.style.size.width = length(w);
        self.style.flex_shrink = 0.0;
        self
    }
    pub fn h(mut self, h: f32) -> Self {
        self.style.size.height = length(h);
        self.style.flex_shrink = 0.0;
        self
    }
    pub fn size(self, w: f32, h: f32) -> Self {
        self.w(w).h(h)
    }
    pub fn full(mut self) -> Self {
        self.style.size.width = percent(1.0);
        self
    }
    pub fn full_h(mut self) -> Self {
        self.style.size.height = percent(1.0);
        self
    }
    pub fn min_w(mut self, w: f32) -> Self {
        self.style.min_size.width = length(w);
        self
    }
    pub fn max_w(mut self, w: f32) -> Self {
        self.style.max_size.width = length(w);
        self
    }
    pub fn min_h(mut self, h: f32) -> Self {
        self.style.min_size.height = length(h);
        self
    }
    pub fn max_h(mut self, h: f32) -> Self {
        self.style.max_size.height = length(h);
        self
    }
    /// Takes the space that is left over.
    pub fn grow(mut self) -> Self {
        self.style.flex_grow = 1.0;
        self.style.flex_basis = length(0.0);
        self.style.min_size.width = length(0.0);
        self.style.min_size.height = length(0.0);
        self
    }
    pub fn keep_size(mut self) -> Self {
        self.style.flex_shrink = 0.0;
        self
    }
    /// Across the direction of the row or column.
    pub fn center(mut self) -> Self {
        self.style.align_items = AlignItems::CENTER;
        self
    }
    pub fn top(mut self) -> Self {
        self.style.align_items = AlignItems::START;
        self
    }
    pub fn bottom(mut self) -> Self {
        self.style.align_items = AlignItems::END;
        self
    }
    /// Along the direction of the row or column.
    pub fn middle(mut self) -> Self {
        self.style.justify_content = JustifyContent::CENTER;
        self
    }
    pub fn end(mut self) -> Self {
        self.style.justify_content = JustifyContent::END;
        self
    }
    pub fn between(mut self) -> Self {
        self.style.justify_content = JustifyContent::SPACE_BETWEEN;
        self
    }
    pub fn wrap(mut self) -> Self {
        self.style.flex_wrap = FlexWrap::Wrap;
        self
    }
    /// How this one box sits across its row or column.
    pub fn me(mut self, a: AlignItems) -> Self {
        self.style.align_self = Some(a);
        self
    }
    /// Takes several columns of a grid.
    pub fn span(mut self, columns: u16) -> Self {
        self.style.grid_column = span(columns);
        self
    }
    /// Placed freely inside its parent. `None` leaves that side open.
    pub fn at(mut self, top: Option<f32>, right: Option<f32>, bottom: Option<f32>, left: Option<f32>) -> Self {
        let side = |v: Option<f32>| v.map_or(auto(), length);
        self.style.position = Position::Absolute;
        self.style.inset = taffy::Rect { top: side(top), right: side(right), bottom: side(bottom), left: side(left) };
        self
    }
    /// Fills its parent, without taking part in its layout.
    pub fn cover(self) -> Self {
        self.at(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
    }

    // --------------------------------------------------------------- looks

    pub fn fill(mut self, c: Color) -> Self {
        self.look.fill = c;
        self
    }
    /// Clear glass that bends what lies under it. `dark` 0 hides nothing, 1 everything.
    pub fn lens(mut self, tint: Color, dark: f32) -> Self {
        self.look.lens = Some((tint, dark));
        self
    }
    /// A gradient from the fill to this colour. Angle 0 goes down.
    pub fn fill_to(mut self, c: Color, angle: f32) -> Self {
        self.look.fill_to = Some((c, angle));
        self
    }
    pub fn ring(mut self, c: Color) -> Self {
        self.look.ring = c;
        self.look.ring_w = 1.0;
        self
    }
    pub fn round(mut self, r: f32) -> Self {
        self.look.round = [r; 4];
        self
    }
    /// Top-left, top-right, bottom-right, bottom-left.
    pub fn round4(mut self, r: [f32; 4]) -> Self {
        self.look.round = r;
        self
    }
    pub fn shadow(mut self, blur: f32, down: f32, strength: f32) -> Self {
        self.look.shadow = Some((blur, down, strength));
        self
    }
    /// Colour of the words and icons in here, unless they say otherwise.
    pub fn ink(mut self, c: Color) -> Self {
        self.look.ink = Some(c);
        self
    }
    pub fn fade(mut self, o: f32) -> Self {
        self.look.fade = o;
        self
    }
    pub fn clip(mut self) -> Self {
        self.look.clip = true;
        self
    }
    /// When its place changes, it slides there. Needs a name.
    pub fn glide(mut self) -> Self {
        self.look.glide = true;
        self
    }
    pub fn enter(mut self, e: Enter) -> Self {
        self.look.enter = e;
        self
    }
    /// Painted above everything else, and gets clicks first.
    pub fn above(mut self) -> Self {
        self.look.above = true;
        self.act().block = true;
        self
    }
    /// Its height follows its content smoothly. Needs a name.
    pub fn ease_height(mut self) -> Self {
        self.look.ease_height = true;
        self.look.clip = true;
        self.style.flex_shrink = 0.0;
        self
    }

    // ----------------------------------------------------------- behaviour

    pub fn name(mut self, name: impl Hash) -> Self {
        self.key = Some(key(name));
        self
    }
    pub fn named(mut self, key: Key) -> Self {
        self.key = Some(key);
        self
    }
    pub fn press(mut self, m: M) -> Self {
        let a = self.act();
        a.press = Some(m);
        a.pointer = Pointer::Hand;
        self
    }
    /// Right click.
    pub fn alt(mut self, m: M) -> Self {
        self.act().alt = Some(m);
        self
    }
    /// Follows the mouse while it is held: position in the box, 0 to 1 each way.
    pub fn drag(mut self, f: impl Fn(f32, f32) -> M + 'static) -> Self {
        let a = self.act();
        a.drag = Some(Rc::new(f));
        a.pointer = Pointer::Hand;
        self
    }
    /// Links inside the words, by their number.
    pub fn links(mut self, f: impl Fn(u16) -> M + 'static) -> Self {
        self.act().link = Some(Rc::new(f));
        self
    }
    /// Pressed Enter in this text box.
    pub fn submit(mut self, m: M) -> Self {
        self.act().submit = Some(m);
        self
    }
    /// The words in this text box changed.
    pub fn change(mut self, m: M) -> Self {
        self.act().change = Some(m);
        self
    }
    /// Clicked anywhere else. For menus that close themselves.
    pub fn outside(mut self, m: M) -> Self {
        self.act().outside = Some(m);
        self
    }
    pub fn hover(mut self, c: Color) -> Self {
        self.look.hover = c;
        self
    }
    pub fn hover_ink(mut self, c: Color) -> Self {
        self.look.hover_ink = Some(c);
        self
    }
    pub fn squeeze(mut self, f: f32) -> Self {
        self.look.squeeze = f;
        self
    }
    /// Shown after resting the mouse on it. Also what screen readers hear.
    pub fn tip(mut self, t: &str) -> Self {
        self.act().tip = Some(t.into());
        self
    }
    pub fn grip(mut self) -> Self {
        self.act().grip = true;
        self
    }
    pub fn block(mut self) -> Self {
        self.act().block = true;
        self
    }

    // ---------------------------------------------------- words and boxes

    pub fn lines(mut self, n: u16) -> Self {
        if let Body::Words(w) = &mut self.body {
            w.lines = n;
            self.style.min_size.width = length(0.0);
        }
        self
    }
    pub fn shimmer(mut self) -> Self {
        if let Body::Words(w) = &mut self.body {
            w.shimmer = true;
        }
        self
    }
    /// Words float in one by one as the text grows. Give the view a name, so its
    /// old words are recognised.
    pub fn arrive(mut self) -> Self {
        if let Body::Words(w) = &mut self.body {
            w.arrive = true;
        }
        self
    }
    /// While words arrive, a round dot runs ahead of them like the tip of a pen. It leaves with the last one.
    pub fn pen(mut self) -> Self {
        if let Body::Words(w) = &mut self.body {
            w.pen = true;
        }
        self
    }
    /// The words can be selected and copied. `order` is their place in the page.
    pub fn select(mut self, order: u64) -> Self {
        if let Body::Words(w) = &mut self.body {
            w.select = Some(order);
        }
        self.act().pointer = Pointer::Text;
        self
    }
    pub fn weight(mut self, f: f32) -> Self {
        if let Body::Icon { weight, .. } = &mut self.body {
            *weight = f;
        }
        self
    }
    /// How much of an icon is drawn, 0 to 1. Icons draw themselves stroke by stroke.
    pub fn progress(mut self, f: f32) -> Self {
        if let Body::Icon { progress, .. } = &mut self.body {
            *progress = f;
        }
        self
    }
    pub fn spin(mut self) -> Self {
        if let Body::Icon { spin, .. } = &mut self.body {
            *spin = true;
        }
        self
    }
    /// Enter starts a new line instead of sending.
    pub fn enter_breaks(mut self) -> Self {
        if let Body::Field(f) = &mut self.body {
            f.enter_sends = false;
        }
        self
    }
    pub fn secret(mut self) -> Self {
        if let Body::Field(f) = &mut self.body {
            f.secret = true;
        }
        self
    }

    /// Changes the view only when something is so.
    pub fn when(self, yes: bool, f: impl FnOnce(Self) -> Self) -> Self {
        if yes { f(self) } else { self }
    }
}

pub fn row<M>(kids: impl IntoIterator<Item = View<M>>) -> View<M> {
    let mut v = View::new(Body::Box);
    v.kids = kids.into_iter().collect();
    v
}

pub fn col<M>(kids: impl IntoIterator<Item = View<M>>) -> View<M> {
    let mut v = row(kids);
    v.style.flex_direction = FlexDirection::Column;
    v
}

/// Boxes on top of each other. The first one decides the size.
pub fn pile<M>(kids: impl IntoIterator<Item = View<M>>) -> View<M> {
    let mut v = row(kids);
    for k in v.kids.iter_mut().skip(1) {
        if k.style.position != Position::Absolute {
            k.style.position = Position::Absolute;
            k.style.inset =
                taffy::Rect { top: length(0.0), right: length(0.0), bottom: length(0.0), left: length(0.0) };
        }
    }
    v
}

/// The width of one column of a grid.
#[derive(Clone, Copy, Debug)]
pub enum Track {
    /// As wide as its content.
    Fit,
    Px(f32),
    /// A share of what is left.
    Part(f32),
}

pub fn grid<M>(tracks: &[Track], kids: impl IntoIterator<Item = View<M>>) -> View<M> {
    let mut v = row(kids);
    v.style.display = Display::Grid;
    v.style.align_items = AlignItems::CENTER;
    v.style.grid_template_columns = tracks
        .iter()
        .map(|t| match *t {
            Track::Fit => max_content(),
            Track::Px(w) => length(w),
            Track::Part(f) => minmax(length(0.0), fr(f)),
        })
        .collect();
    v
}

pub fn words<M>(text: impl Into<Rc<str>>, ty: Type) -> View<M> {
    marked(text, Rc::from([]), Rc::from([]), ty)
}

pub fn marked<M>(text: impl Into<Rc<str>>, marks: Rc<[Mark]>, tones: Rc<[Color]>, ty: Type) -> View<M> {
    View::new(Body::Words(Words { text: text.into(), marks, tones, ty, lines: 0, shimmer: false, arrive: false, pen: false, select: None }))
}

/// Words on one line that end in "…" when there is no room.
pub fn line<M>(text: impl Into<Rc<str>>, ty: Type) -> View<M> {
    words(text, ty).lines(1)
}

pub fn icon<M>(pic: Pic, size: f32) -> View<M> {
    View::new(Body::Icon { pic, size, weight: 1.0, progress: 1.0, spin: false }).size(size, size)
}

/// A text box. The words live in `Ui`, under this name.
pub fn field<M>(name: impl Hash, hint: impl Into<Rc<str>>, ty: Type) -> View<M> {
    let mut v = View::new(Body::Field(Field { hint: hint.into(), ty, enter_sends: true, secret: false })).name(name);
    v.act().pointer = Pointer::Text;
    v
}

/// Our own drawing inside a box of the layout.
pub fn draw<M>(w: f32, h: f32, f: impl Fn(&mut Pen) + 'static) -> View<M> {
    View::new(Body::Draw(Rc::new(f))).size(w, h)
}

/// Pushes its neighbours apart.
pub fn space<M>() -> View<M> {
    View::new(Body::Box).grow()
}

pub fn gap<M>(size: f32) -> View<M> {
    View::new(Body::Box).size(size, size)
}

/// A hairline. Lists use these instead of boxes in boxes.
pub fn rule<M>() -> View<M> {
    View::new(Body::Box).h(1.0).full().fill(theme::LINE)
}

/// Content that is taller than its place. Needs a name of its own.
pub fn scroll<M>(name: impl Hash, content: View<M>) -> View<M> {
    let mut v = row([content.full().keep_size()]);
    v.style.flex_direction = FlexDirection::Column;
    v.style.overflow = taffy::Point { x: Overflow::Hidden, y: Overflow::Hidden };
    v.style.min_size = Size { width: length(0.0), height: length(0.0) };
    v.scroll = Scroll::Yes;
    v.look.clip = true;
    v.name(name)
}

/// The same, but it stays at the newest line, like a chat.
pub fn scroll_to_end<M>(name: impl Hash, content: View<M>) -> View<M> {
    let mut v = scroll(name, content);
    v.scroll = Scroll::FollowEnd;
    v
}
