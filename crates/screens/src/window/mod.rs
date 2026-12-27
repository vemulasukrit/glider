//! The main window, laid out like the desktop apps people know: chats on the left
//! with a Chat and a Code side, one conversation in the middle with one message box
//! that holds every control, and beside it, only when asked for, what is going on.
//! Everything is plain data in, shapes out.

mod boxes;
mod facts;
mod panes;
mod pages;
mod side;
mod talk;

pub use facts::*;

use glider_ui::theme::*;
use glider_ui::view::*;
use glider_ui::{Canvas, Color, Event, Rect, Reply, Type, Ui};

use crate::orb::Beat;
use crate::parts::*;

pub const SIZE: (f32, f32) = (1180.0, 780.0);
const SIDE: f32 = 236.0;
const PANE: f32 = 316.0;
/// Widest line of the conversation.
const COLUMN: f32 = 680.0;
const HEAD: f32 = 46.0;
const ROUND: f32 = 20.0;
/// Words that are read, not glanced at.
const READ: Type = Type { size: 13.0, line: 19.5, weight: 400, track: 0.0, mono: false, even: false };
/// Clear glass is only for what floats: the message box, menus and questions.
/// Everything else stays flat, so long sessions stay calm.
const GLASS: Color = Color::hex(0x222224);

fn glassy(v: View<Tap>, dark: f32) -> View<Tap> {
    v.lens(GLASS, dark)
}

/// Names of the text boxes.
pub const MESSAGE: &str = "message";
pub const FIND: &str = "find";
pub const ADDRESS: &str = "address";

#[derive(Default)]
pub struct Window {
    pub ui: Ui<Tap>,
}

impl Window {
    pub fn new() -> Window {
        Window::default()
    }

    pub fn event(&mut self, e: Event) -> Reply<Tap> {
        self.ui.event(e)
    }

    /// Paints the window into `area`, in units.
    pub fn frame(&mut self, f: &Facts, area: Rect, c: &mut Canvas, dt: f32) -> Beat {
        self.ui.begin(c.scale, dt);
        let left = if f.side_closed { 0.0 } else { SIDE };
        back(area, left, c);
        let mut kids = vec![middle(f, area.w - left)];
        if !f.side_closed {
            kids.insert(0, side::side(f));
        }
        let laid = self.ui.lay(row(kids).ink(INK), Some(area.w), Some(area.h));
        c.save();
        c.clip(area, ROUND);
        self.ui.draw(&laid, area.x, area.y, c);
        c.restore();
        self.ui.end(c);
        if self.ui.moving() || f.busy() { Beat::Full } else { Beat::Still }
    }
}

/// One calm, near-black panel that gets a touch lighter towards the bottom, with a
/// thin edge that catches the light.
fn back(area: Rect, left: f32, c: &mut Canvas) {
    c.shadow(area.grow(-4.0), ROUND, 26.0, Color::BLACK.a(0.55), true);
    c.gradient(area, ROUND, NIGHT, PANEL, 0.0);
    c.ring(area, ROUND, 1.0, Color::WHITE.a(0.12));
    let low = Rect::new(area.x + ROUND, area.bottom() - 1.0, area.w - 2.0 * ROUND, 1.0);
    c.gradient(low, 0.0, Color::WHITE.a(0.05), Color::WHITE.a(0.26), std::f32::consts::FRAC_PI_2);
    if left > 0.0 {
        c.round(Rect::new(area.x + left, area.y + 1.0, 1.0, area.h - 2.0), 0.0, Color::WHITE.a(0.06));
    }
}

fn middle(f: &Facts, wide: f32) -> View<Tap> {
    let pane = f.place == Place::Chat && f.pane != Pane::None;
    let beside = if f.pane == Pane::Web { (wide * 0.58).max(PANE).min((wide - 340.0).max(PANE)) } else { PANE };
    let room = wide - if pane { beside } else { 0.0 };
    let body = match f.place {
        Place::Chat => talk::talk(f, COLUMN.min(room - 2.0 * S7)),
        _ => pages::page(f, room),
    };
    let body = body.name(("page", f.place)).enter(Enter::Fade).w(room).full_h().keep_size();
    let mut below = vec![body];
    if pane {
        below.push(panes::pane(f, beside));
    }
    col([head(f), row(below).grow().min_h(0.0)]).w(wide).full_h().keep_size()
}

fn head(f: &Facts) -> View<Tap> {
    let tool = |p, tip: &str, m, on: bool| icon_button(p, tip, m).round(9.0).fill(if on { LIFT2 } else { Color::CLEAR }).when(on, |v| v.ink(INK));
    let pane = |p, tip: &str, to: Pane| tool(p, tip, Tap::Pane(if f.pane == to { Pane::None } else { to }), f.pane == to);
    let mut kids = Vec::new();
    if f.side_closed {
        kids.push(tool(glider_ui::Pic::Side, "Show the chats", Tap::Side, false));
    }
    if f.place == Place::Chat {
        kids.push(line(f.title.clone(), STRONG));
        if f.tab == Tab::Code && !f.items.is_empty() {
            kids.push(line(boxes::last(&f.folder).to_owned(), SMALL).ink(INK3));
        }
    }
    kids.push(space());
    if f.place == Place::Chat {
        kids.push(pane(glider_ui::Pic::Globe, "Browser", Pane::Web));
    }
    if f.place == Place::Chat && !f.items.is_empty() {
        use glider_ui::Pic;
        if f.tab == Tab::Code {
            kids.push(pane(Pic::Diff, "Changes", Pane::Changes));
            kids.push(pane(Pic::Terminal, "Terminal", Pane::Terminal));
        }
        kids.push(pane(Pic::List, "Plan", Pane::Plan));
        kids.push(pane(Pic::Helpers, "Helpers and background tasks", Pane::Jobs));
        kids.push(pane(Pic::Panel, "Overview", Pane::Overview));
        kids.push(gap(1.0).h(14.0).fill(LINE).margin(0.0, S4, 0.0, S4));
    }
    use glider_ui::Pic;
    kids.extend([tool(Pic::Minus, "Minimise", Tap::Minimise, false), tool(Pic::Window, "Maximise", Tap::Maximise, false), tool(Pic::Close, "Close", Tap::Close, false)]);
    row(kids).h(HEAD).keep_size().center().gap(S2).pad4(0.0, S5, 0.0, S6).grip()
}

fn tiny_button(p: glider_ui::Pic, tip: &str, m: Tap) -> View<Tap> {
    row([icon(p, 13.0)]).size(24.0, 22.0).center().middle().round(7.0).ink(INK3).hover(LIFT2).hover_ink(INK).tip(tip).press(m)
}

/// Where something came from: "Memory", "Food costs.xlsx".
fn pill(text: &str) -> View<Tap> {
    row([line(text.to_owned(), SMALL).max_w(220.0)]).h(23.0).center().pad2(0.0, 12.0).round(11.5).ring(LINE).ink(INK3)
}

fn thousands(n: u32) -> String {
    if n < 1000 { n.to_string() } else if n < 10_000 { format!("{:.1}K", n as f32 / 1000.0) } else { format!("{}K", n / 1000) }
}

/// The mark of a step, a job or a line of the plan.
fn mark(how: How) -> View<Tap> {
    use glider_ui::Pic;
    match how {
        How::Done => icon(Pic::Check, SIGN).ink(INK3),
        How::Running => thinking(),
        How::Waiting => waiting(),
        How::Failed => icon(Pic::Warn, SIGN + 1.0).ink(CORAL),
        How::NotRun => icon(Pic::Minus, SIGN).ink(INK3),
    }
}
