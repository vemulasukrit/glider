//! Small pieces that every screen shares: buttons, chips, switches, meters.

use std::rc::Rc;

use glider_ui::theme::*;
use glider_ui::view::*;
use glider_ui::{Canvas, Color, Pic, Rect};

/// Dark words on a white button.
pub const PAPER_INK: Color = Color::hex(0x111214);

/// The one button that carries on. White, so it stands out on any glass.
pub fn main_button<M>(label: &str, m: M) -> View<M> {
    row([line(label, STRONG)])
        .h(30.0)
        .pad2(0.0, 14.0)
        .center()
        .middle()
        .round(15.0)
        .fill(Color::hex(0xF4F5F6))
        .hover(Color::WHITE)
        .ink(PAPER_INK)
        .squeeze(0.96)
        .press(m)
}

pub fn quiet_button<M>(label: &str, m: M) -> View<M> {
    row([line(label, STRONG)])
        .h(30.0)
        .pad2(0.0, 14.0)
        .center()
        .middle()
        .round(15.0)
        .fill(LIFT)
        .hover(LIFT2)
        .squeeze(0.96)
        .press(m)
}

/// A round button with only an icon. The tip says what it does.
pub fn icon_button<M>(pic: Pic, tip: &str, m: M) -> View<M> {
    row([icon(pic, 16.0)])
        .size(28.0, 28.0)
        .center()
        .middle()
        .round(14.0)
        .ink(INK2)
        .hover(LIFT2)
        .hover_ink(INK)
        .squeeze(0.90)
        .tip(tip)
        .press(m)
}

/// Words on liquid glass, dark or light, whatever can be read there.
pub const COAL: Color = Color::ON_GLASS;
pub const COAL2: Color = COAL.a(0.66);

/// The small round stop button: a spot of ink with a soft square.
pub fn stop_button<M>(m: M) -> View<M> {
    row([gap(5.6).round(1.8).fill(Color::OFF_GLASS)])
        .size(15.0, 15.0)
        .center()
        .middle()
        .round(7.5)
        .fill(COAL)
        .hover(COAL.a(0.80))
        .squeeze(0.88)
        .tip("Stop  Esc Esc")
        .press(m)
}

/// Closes Glider for good. Quieter than stop, which must be found first.
pub fn quit_button<M>(m: M) -> View<M> {
    row([icon(Pic::Close, 10.0)])
        .size(15.0, 15.0)
        .center()
        .middle()
        .round(7.5)
        .ink(COAL2)
        .hover(COAL.a(0.12))
        .hover_ink(COAL)
        .squeeze(0.88)
        .tip("Close Glider")
        .press(m)
}

/// A small icon button for light glass.
pub fn coal_button<M>(pic: Pic, tip: &str, m: M) -> View<M> {
    row([icon(pic, 15.0)])
        .size(24.0, 22.0)
        .center()
        .middle()
        .round(11.0)
        .ink(COAL2)
        .hover(COAL.a(0.10))
        .hover_ink(COAL)
        .squeeze(0.90)
        .tip(tip)
        .press(m)
}

/// Little keyboard keys: `Ctrl` `Space`.
pub fn keys<M>(shortcut: &str) -> View<M> {
    row(shortcut.split('+').map(|k| {
        row([line(k.trim().to_owned(), TINY)])
            .h(17.0)
            .min_w(17.0)
            .pad2(0.0, 5.0)
            .center()
            .middle()
            .round(4.5)
            .ink(INK2)
            .ring(Color::WHITE.a(0.20))
    }))
    .gap(S2)
    .center()
    .keep_size()
}

/// An on-off switch whose knob slides.
pub fn switch<M>(name: impl std::hash::Hash, on: bool, m: M) -> View<M> {
    let name = key(name);
    let knob = gap::<M>(16.0)
        .round(8.0)
        .fill(if on { PAPER_INK } else { Color::WHITE.a(0.72) })
        .named(name ^ 0xF00D)
        .glide()
        .at(Some(2.0), None, None, Some(if on { 16.0 } else { 2.0 }));
    pile([gap(1.0).size(34.0, 20.0), knob])
        .size(34.0, 20.0)
        .round(10.0)
        .fill(if on { ACCENT } else { Color::WHITE.a(0.18) })
        .named(name)
        .press(m)
}

/// One of several choices. The light slides from the old choice to the new one.
pub fn segments<M: Clone>(name: &str, choices: &[(&str, M)], now: usize) -> View<M> {
    let light = key((name, "light"));
    row(choices.iter().enumerate().map(|(n, (label, m))| {
        let mut kids = vec![line((*label).to_owned(), SMALL)];
        if n == now {
            kids.insert(0, row([]).cover().named(light).glide().round(12.0).fill(LIFT2));
        }
        row(kids)
            .h(24.0)
            .pad2(0.0, 11.0)
            .center()
            .middle()
            .ink(if n == now { INK } else { INK2 })
            .hover_ink(INK)
            .press(m.clone())
    }))
    .pad(2.0)
    .round(14.0)
    .fill(Color::WHITE.a(0.06))
    .keep_size()
}

/// Every small sign (thinking, waiting, done, a meter) fills one circle of this size,
/// so a column of them lines up and none looks larger than the next.
pub const SIGN: f32 = 11.0;

/// A place for a sign, at its one size.
fn sign<M>(paint: impl Fn(&mut glider_ui::view::Pen) + 'static) -> View<M> {
    draw(SIGN, SIGN, paint).keep_size()
}

/// A ring that fills up, used for how full the model's memory of this chat is.
pub fn ring_meter<M>(full: f32, c: Color) -> View<M> {
    sign(move |p| ring(p.canvas, p.area, 1.5, full, c))
}

pub fn ring(canvas: &mut Canvas, area: Rect, width: f32, full: f32, c: Color) {
    let (cx, cy) = area.center();
    let r = area.w * 0.5 - width * 0.5;
    canvas.ring(Rect::new(cx - r - width * 0.5, cy - r - width * 0.5, 2.0 * r + width, 2.0 * r + width), r + width * 0.5, width, Color::WHITE.a(0.16));
    let turns = full.clamp(0.0, 1.0);
    if turns <= 0.0 {
        return;
    }
    let steps = (turns * 40.0).ceil().max(2.0) as usize;
    let pts: Vec<[f32; 4]> = (0..=steps)
        .map(|n| {
            let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * turns * n as f32 / steps as f32;
            [cx + a.cos() * r, cy + a.sin() * r, width * 0.5, (n > 0) as u8 as f32]
        })
        .collect();
    canvas.ink(&pts, c, None, None);
}

/// The sign for thinking: two fine rings that circle through each other.
pub fn thinking<M>() -> View<M> {
    sign(|p| rings(p.canvas, p.area.center(), SIGN, p.time))
}

pub fn rings(canvas: &mut Canvas, (cx, cy): (f32, f32), size: f32, time: f32) {
    // Both together never leave the circle of the sign.
    let r = size * 0.335;
    let apart = size * 0.5 - r;
    let turn = 0.70 + time * 1.9 + 0.35 * (time * 1.9).sin();
    for (n, lit) in [0.95, 0.55].into_iter().enumerate() {
        let a = turn + std::f32::consts::PI * n as f32;
        let (x, y) = (cx + a.cos() * apart, cy + a.sin() * apart);
        canvas.ring(Rect::new(x - r, y - r, r * 2.0, r * 2.0), r, size * 0.105, Color::WHITE.a(lit));
    }
}

/// Three tiny dots: something that waits for its turn.
pub fn waiting<M>() -> View<M> {
    sign(|p| {
        let (x, y) = p.area.center();
        for n in 0..3 {
            let lit = 0.34 + 0.40 * (p.time * 2.4 - n as f32 * 0.8).sin().max(0.0);
            p.canvas.round(Rect::new(x - SIGN * 0.5 + n as f32 * 4.2, y - 1.3, 2.6, 2.6), 1.3, Color::WHITE.a(lit));
        }
    })
}

/// A state in one colour: a fine ring with a dot in the middle.
pub fn spot<M>(c: Color) -> View<M> {
    sign(move |p| {
        let (x, y) = p.area.center();
        p.canvas.ring(p.area, SIGN * 0.5, 1.15, c.a(0.45));
        p.canvas.round(Rect::new(x - 2.2, y - 2.2, 4.4, 4.4), 2.2, c);
    })
}

/// Dollars in the shortest honest form.
pub fn money(d: f64) -> String {
    if d <= 0.0 {
        "$0".into()
    } else if d < 0.0001 {
        "<$0.0001".into()
    } else if d < 0.01 {
        format!("${d:.4}")
    } else if d < 1.0 {
        format!("${d:.3}")
    } else {
        format!("${d:.2}")
    }
}

pub fn seconds(s: f32) -> String {
    if s < 10.0 {
        format!("{s:.1} s")
    } else if s < 60.0 {
        format!("{s:.0} s")
    } else {
        format!("{} min {:02} s", s as u32 / 60, s as u32 % 60)
    }
}

pub fn rc(s: &str) -> Rc<str> {
    Rc::from(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn money_is_short_and_never_hides_a_cost() {
        assert_eq!(money(0.0), "$0");
        assert_eq!(money(0.00002), "<$0.0001");
        assert_eq!(money(0.0009), "$0.0009");
        assert_eq!(money(0.0312), "$0.031");
        assert_eq!(money(3.456), "$3.46");
    }

    #[test]
    fn times_read_naturally() {
        assert_eq!(seconds(4.23), "4.2 s");
        assert_eq!(seconds(41.6), "42 s");
        assert_eq!(seconds(125.0), "2 min 05 s");
    }
}
