//! The message box with every control on it, its menus, and questions to the user.

use glider_ui::Pic;

use super::*;

pub(super) fn chip(p: Pic, text: &str, drop: Option<Tap>) -> View<Tap> {
    let mut kids = vec![icon(p, 13.0).ink(INK2), line(text.to_owned(), SMALL).max_w(170.0)];
    if let Some(m) = drop {
        kids.push(row([icon(Pic::Close, 10.0)]).size(16.0, 16.0).center().middle().round(8.0).ink(INK3).hover(LIFT2).hover_ink(INK).tip("Remove").press(m));
    }
    row(kids).h(26.0).center().gap(S3).pad4(0.0, S5, 0.0, S5).round(9.0).fill(LIFT).ring(LINE)
}

/// Roughly how much of the talk the message box covers.
pub(super) fn room(f: &Facts) -> f32 {
    let ask = f.ask.as_ref().map_or(0.0, |a| 70.0 + 42.0 * a.options.len() as f32 + if a.detail.is_empty() { 0.0 } else { 40.0 });
    112.0 + ask + 24.0 * f.waiting.len() as f32 + if f.files.is_empty() { 0.0 } else { 34.0 }
}

pub(super) fn composer(f: &Facts, wide: f32) -> View<Tap> {
    let mut stack: Vec<View<Tap>> = Vec::new();
    if let Some(a) = &f.ask {
        stack.push(ask(a));
    }
    let mut kids: Vec<View<Tap>> = Vec::new();
    // What waits to be read after the current step.
    for (n, w) in f.waiting.iter().enumerate() {
        let drop = tiny_button(Pic::Close, "Take it back", Tap::Unqueue(n));
        kids.push(row([icon(Pic::Clock, 12.0), line(w.clone(), SMALL).grow(), drop]).center().gap(S4).ink(INK2).pad4(0.0, 0.0, 0.0, S4));
    }
    if !f.files.is_empty() {
        kids.push(row(f.files.iter().enumerate().map(|(n, t)| chip(Pic::File, t, Some(Tap::DropFile(n))))).gap(S3).wrap().pad4(S2, 0.0, S3, S3));
    }
    let hint = match (f.items.is_empty(), f.busy()) {
        (true, _) => "Say it or type it",
        (_, true) => "Add something while it works",
        _ => "What next?",
    };
    let talk = icon_button(if f.mic { Pic::Mic } else { Pic::MicOff }, if f.mic { "Listening. Press to stop" } else { "Talk" }, Tap::Talk).when(f.mic, |v| v.ink(INK));
    let go = if f.busy() && f.empty { round_button(Pic::Stop, "Stop  Esc", Tap::Stop, true) } else { round_button(Pic::Send, "Send  Enter", Tap::Send, !f.empty) };
    let words = field(MESSAGE, hint, READ).submit(Tap::Send).change(Tap::Typed).full().max_h(168.0);
    kids.push(row([icon_button(Pic::Plus, "Add a file", Tap::Attach), col([words]).grow().pad4(4.0, S2, 4.0, S3), talk, go]).bottom().gap(S3));
    let body = glassy(col(kids), 0.80).w(wide).pad4(S4, S4, S4, S4).round(23.0).name("composer").glide();
    let commands = match f.menu {
        Menu::Commands => commands(f, wide),
        Menu::Files => files(f, wide),
        _ => gap(0.0),
    };
    stack.push(pile([body, commands]));
    stack.push(foot(f));
    col(stack).gap(S3).w(wide)
}

/// Under the box, quietly: where it works and what it may do, then who thinks and
/// how hard.
fn foot(f: &Facts) -> View<Tap> {
    let mode = f.modes.get(f.mode).map_or("", |m| &m.0);
    let mut kids = Vec::new();
    if f.tab == Tab::Code {
        kids.push(picker(Some(Pic::Folder), last(&f.folder), "", f.menu == Menu::Files, Tap::Folder, "The folder it works in"));
        if !f.branch.is_empty() {
            kids.push(row([icon(Pic::Branch, 12.0), line(f.branch.clone(), SMALL)]).center().gap(S3).ink(INK3).pad2(0.0, S3));
        }
    }
    let modes = picker(Some(Pic::Shield), mode, "", f.menu == Menu::Modes, Tap::Open(Menu::Modes), "How much it may do by itself");
    kids.push(pile([modes, if f.menu == Menu::Modes { mode_menu(f) } else { gap(0.0) }]));
    kids.push(space());
    let (model, effort) = (f.models.get(f.model).map_or("", |m| &m.0), f.efforts.get(f.effort).map_or("", |e| e));
    let models = picker(None, model, effort, f.menu == Menu::Models, Tap::Open(Menu::Models), "Which plan does the work");
    kids.push(pile([models, if f.menu == Menu::Models { model_menu(f) } else { gap(0.0) }]));
    if !f.items.is_empty() {
        let left = format!("{:.0}% of this chat's room used", f.fill.full * 100.0);
        let ring = ring_meter(f.fill.full, if f.fill.full > 0.8 { AMBER } else { ACCENT });
        kids.push(row([ring]).size(24.0, 24.0).center().middle().round(12.0).hover(LIFT2).tip(&left).press(Tap::Pane(Pane::Overview)));
    }
    row(kids).center().h(24.0).pad2(0.0, S4)
}

fn picker(p: Option<Pic>, name: &str, more: &str, open: bool, m: Tap, tip: &str) -> View<Tap> {
    let mut kids: Vec<View<Tap>> = p.map(|p| icon(p, 13.0)).into_iter().collect();
    kids.push(line(name.to_owned(), SMALL).max_w(150.0));
    if !more.is_empty() {
        kids.push(line(more.to_owned(), SMALL).ink(INK3));
    }
    kids.push(icon(Pic::Down, 10.0).ink(INK3));
    row(kids).h(24.0).center().gap(S3).pad2(0.0, S4).round(12.0).ink(INK2).fill(if open { LIFT2 } else { Color::CLEAR }).hover(LIFT2).hover_ink(INK).tip(tip).press(m)
}

/// Dark, with one thin bright ring.
fn round_button(p: Pic, tip: &str, m: Tap, ready: bool) -> View<Tap> {
    row([icon(p, 15.0)])
        .size(30.0, 30.0)
        .center()
        .middle()
        .round(15.0)
        .fill(Color::WHITE.a(0.07))
        .ring(Color::WHITE.a(if ready { 0.72 } else { 0.14 }))
        .ink(if ready { INK } else { INK3 })
        .hover(Color::WHITE.a(0.15))
        .squeeze(0.90)
        .tip(tip)
        .press(m)
        .name("go")
}

// ------------------------------------------------------------------- menus

fn menu(kids: Vec<View<Tap>>, wide: f32, which: Menu) -> View<Tap> {
    glassy(col(kids), 0.965)
        .w(wide)
        .pad(S3)
        .round(17.0)
        .above()
        .block()
        .outside(Tap::Open(Menu::None))
        .name(("menu", which))
        .enter(Enter::Pop)
}

fn choice(name: &str, note: &str, on: bool, m: Tap) -> View<Tap> {
    let sign = if on { icon(Pic::Check, 13.0) } else { gap(13.0) };
    row([col([line(name.to_owned(), STRONG), words(note.to_owned(), SMALL).ink(INK3)]).grow(), sign.keep_size()]).center().gap(S5).pad2(S4, S5).round(11.0).hover(LIFT).press(m)
}

fn mode_menu(f: &Facts) -> View<Tap> {
    let kids = f.modes.iter().enumerate().map(|(n, (name, note))| choice(name, note, n == f.mode, Tap::Mode(n))).collect();
    menu(kids, 290.0, Menu::Modes).at(None, None, Some(30.0), Some(0.0))
}

fn model_menu(f: &Facts) -> View<Tap> {
    let mut kids: Vec<View<Tap>> = f.models.iter().enumerate().map(|(n, (name, note))| choice(name, note, n == f.model, Tap::Model(n))).collect();
    if !f.efforts.is_empty() {
        kids.push(rule().margin(S4, 0.0, S5, 0.0));
        kids.push(row([line("Effort", STRONG).grow(), line(f.efforts[f.effort.min(f.efforts.len() - 1)].clone(), SMALL).ink(INK2)]).pad2(0.0, S5));
        kids.push(effort(f.effort, f.efforts.len()));
        kids.push(row([line("Quicker, uses less", TINY).grow(), line("Thinks longer", TINY)]).ink(INK3).pad4(0.0, S5, S3, S5));
    }
    for (n, (name, note, on)) in f.extras.iter().enumerate() {
        kids.push(row([col([line(name.clone(), STRONG), words(note.clone(), SMALL).ink(INK3)]).grow(), switch(("extra", n), *on, Tap::Extra(n)).keep_size()]).center().gap(S5).pad2(S4, S5));
    }
    menu(kids, 304.0, Menu::Models).at(None, Some(0.0), Some(30.0), None)
}

/// A track with one stop per level. The knob glides to the stop that is pressed.
fn effort(now: usize, many: usize) -> View<Tap> {
    let stops = (0..many).map(|n| {
        let here = n == now;
        let knob = gap(16.0).round(8.0).fill(Color::WHITE).shadow(4.0, 1.0, 0.4).named(key("effort knob")).glide();
        let sign = if here { knob } else { gap(4.0).round(2.0).fill(Color::WHITE.a(if n < now { 0.0 } else { 0.28 })) };
        row([sign]).h(26.0).grow().center().middle().press(Tap::Effort(n)).name(("effort", n))
    });
    let part = (now as f32 + 0.5) / many as f32;
    let track = draw(0.0, 26.0, move |p| {
        let a = p.area;
        let bar = Rect::new(a.x, a.y + a.h * 0.5 - 9.0, a.w, 18.0);
        p.canvas.round(bar, 9.0, Color::WHITE.a(0.07));
        p.canvas.gradient(Rect::new(bar.x, bar.y, a.w * part + 9.0, 18.0), 9.0, Color::WHITE.a(0.06), Color::WHITE.a(0.26), std::f32::consts::FRAC_PI_2);
    });
    pile([track.full(), row(stops)]).margin(S3, S4, S1, S4)
}

fn commands(f: &Facts, wide: f32) -> View<Tap> {
    let rows = f.commands.iter().enumerate().map(|(n, (name, note))| {
        row([line(name.clone(), STRONG).w(130.0).keep_size(), line(note.clone(), SMALL).ink(INK3).grow()]).h(31.0).keep_size().center().gap(S5).pad2(0.0, S5).round(10.0).fill(if n == 0 { LIFT2 } else { Color::CLEAR }).hover(LIFT).press(Tap::Command(n))
    });
    menu(vec![scroll("commands", col(rows)).max_h(260.0)], wide, Menu::Commands).at(None, None, Some(52.0), Some(0.0))
}

/// "studio" of "C:\\Users\\sam\\studio".
pub(super) fn last(folder: &str) -> &str {
    match folder.trim_end_matches('\\').rsplit(['\\', '/']).next() {
        Some("") | None => "Pick a folder",
        Some(name) => name,
    }
}

fn files(f: &Facts, wide: f32) -> View<Tap> {
    let s = &f.shelf;
    let up = if s.inside { tiny_button(Pic::Up, "One folder up", Tap::ShelfUp) } else { gap(0.0) };
    let here = if s.choose { quiet_button("Work here", Tap::ShelfHere) } else { gap(0.0) };
    let head = row([up, line(s.title.clone(), SMALL).ink(INK3).grow(), here]).h(30.0).keep_size().center().gap(S3).pad4(0.0, S3, 0.0, S4);
    let rows = s.rows.iter().enumerate().map(|(n, r)| {
        let more = if r.folder { icon(Pic::Right, 10.0).ink(INK3) } else { gap(0.0) };
        row([icon(r.pic, 14.0).ink(INK2), line(r.name.clone(), BODY).grow(), more]).h(29.0).keep_size().center().gap(S5).pad2(0.0, S5).round(10.0).hover(LIFT).press(Tap::Shelf(n))
    });
    let list = if s.rows.is_empty() { row([line("Nothing in here", SMALL).ink(INK3)]).pad(S5) } else { scroll(("files", s.title.as_str()), col(rows)).max_h(290.0) };
    menu(vec![head, list], wide, Menu::Files).at(None, None, Some(52.0), Some(0.0))
}

// ---------------------------------------------------------------- questions

/// A decision for the user. It can be spoken; for a choice, pressing works as well.
fn ask(a: &Ask) -> View<Tap> {
    let mut kids = vec![row([spot(AMBER), words(a.what.clone(), STRONG).grow()]).center().gap(S5)];
    if !a.detail.is_empty() {
        kids.push(words(a.detail.clone(), CODE).ink(INK2).pad2(S4, S5).round(10.0).fill(Color::BLACK.a(0.28)));
    }
    if a.options.is_empty() {
        kids.push(row([icon(Pic::Mic, 13.0), line("Say yes or no", SMALL)]).center().gap(S4).ink(INK2));
    }
    for (n, (name, note)) in a.options.iter().enumerate() {
        let number = row([line((n + 1).to_string(), COUNT)]).size(22.0, 22.0).center().middle().round(7.0).fill(LIFT2).keep_size();
        kids.push(row([number, col([line(name.clone(), STRONG), words(note.clone(), SMALL).ink(INK3)]).grow()]).center().gap(S5).pad2(S3, S3).round(11.0).hover(LIFT).press(Tap::Reply(n)));
    }
    glassy(col(kids), 0.86).gap(S4).pad4(S5, S6, S5, S6).round(20.0).name("ask").enter(Enter::Rise)
}
