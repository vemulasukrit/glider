//! The left side: Chat or Code, places to go, and every conversation.

use glider_ui::Pic;

use super::*;

pub(super) fn side(f: &Facts) -> View<Tap> {
    let mut rows: Vec<View<Tap>> = Vec::new();
    let mut group = "";
    for chat in &f.chats {
        if chat.group != group {
            group = &chat.group;
            rows.push(row([line(group.to_owned(), TINY)]).pad4(S6, S5, S3, S5).ink(INK3));
        }
        rows.push(chat_row(chat, f.place == Place::Chat && chat.id == f.now));
    }
    let new = if f.tab == Tab::Chat { "New chat" } else { "New session" };
    let mut places = vec![place(Pic::Plus, new, Tap::New, false)];
    let mut go = |p, label: &str, to: Place| places.push(place(p, label, Tap::Go(to), f.place == to));
    go(Pic::Search, "Search", Place::Search);
    match f.tab {
        Tab::Chat => go(Pic::Layers, "Projects", Place::Projects),
        Tab::Code => go(Pic::Calendar, "Scheduled", Place::Timers),
    }
    go(Pic::Memory, "Memory", Place::Memory);
    go(Pic::Plug, "Tools", Place::Tools);
    go(Pic::Bolt, "Recipes", Place::Recipes);
    let tabs = tabs(f.tab);
    col([
        // The empty strip beside the tabs moves the window.
        row([tabs, space(), icon_button(Pic::Side, "Hide the chats", Tap::Side).round(9.0)]).h(HEAD).keep_size().pad4(0.0, S2, 0.0, 0.0).center().grip(),
        col(places).gap(1.0).pad4(S3, 0.0, 0.0, 0.0),
        scroll("chats", col(rows)).grow(),
        who(f),
    ])
    .w(SIDE)
    .full_h()
    .keep_size()
    .pad4(0.0, S5, S5, S5)
}

fn tabs(now: Tab) -> View<Tap> {
    let light = key("tab light");
    let one = |t: Tab, p: Pic, label: &str| {
        let mut kids = vec![icon(p, 14.0), line(label.to_owned(), SMALL)];
        if t == now {
            kids.insert(0, row([]).cover().named(light).glide().round(10.0).fill(LIFT2));
        }
        row(kids).h(26.0).pad2(0.0, S5).gap(S3).center().ink(if t == now { INK } else { INK3 }).hover_ink(INK).press(Tap::Tab(t)).name(("tab", t))
    };
    row([one(Tab::Chat, Pic::Chat, "Chat"), one(Tab::Code, Pic::Code, "Code")]).pad(2.0).round(12.0).fill(Color::BLACK.a(0.22)).ring(Color::WHITE.a(0.05)).keep_size()
}

fn place(p: Pic, label: &str, m: Tap, here: bool) -> View<Tap> {
    row([icon(p, 15.0), line(label.to_owned(), BODY)])
        .h(29.0)
        .keep_size()
        .center()
        .gap(S5)
        .pad2(0.0, S5)
        .round(9.0)
        .ink(if here { INK } else { INK2 })
        .fill(if here { LIFT2 } else { Color::CLEAR })
        .hover(LIFT)
        .hover_ink(INK)
        .press(m)
        .name(("place", label))
}

fn chat_row(chat: &ChatRow, here: bool) -> View<Tap> {
    let sign = match chat.light {
        Light::Quiet => line(chat.age.clone(), TINY).ink(INK3),
        Light::Running => thinking(),
        Light::NeedsYou => spot(AMBER),
        Light::Ready => spot(ACCENT),
        Light::Blocked => spot(CORAL),
    };
    row([line(chat.title.clone(), BODY).grow(), sign.keep_size()])
        .h(28.0)
        .keep_size()
        .center()
        .gap(S4)
        .pad2(0.0, S5)
        .round(9.0)
        .ink(if here { INK } else { INK2 })
        .fill(if here { LIFT2 } else { Color::CLEAR })
        .hover(LIFT)
        .hover_ink(INK)
        .press(Tap::Chat(chat.id))
        .alt(Tap::PinChat(chat.id))
        .name(("chat", chat.id))
        .enter(Enter::Fade)
}

/// Who is using it. The ring shows the limit that runs out first.
fn who(f: &Facts) -> View<Tap> {
    let (name, plan) = &f.who;
    let first: String = name.chars().take(1).collect::<String>().to_uppercase();
    let face = row([line(first, STRONG)]).size(28.0, 28.0).center().middle().round(14.0).fill(LIFT2).ring(LINE).keep_size();
    let mut kids = vec![face, col([line(name.clone(), BODY), line(plan.clone(), TINY).ink(INK3)]).grow()];
    if let Some(l) = f.limits.iter().max_by(|a, b| a.used.total_cmp(&b.used)) {
        let tip = format!("{}: {:.0}% used, {}", l.name, l.used * 100.0, l.note);
        kids.push(row([ring_meter(l.used, if l.used > 0.85 { AMBER } else { ACCENT })]).size(24.0, 24.0).center().middle().tip(&tip));
    }
    kids.push(icon(Pic::Tune, 15.0).ink(INK3));
    row(kids).h(42.0).keep_size().center().gap(S5).pad2(0.0, S4).round(12.0).fill(if f.place == Place::Settings { LIFT2 } else { Color::CLEAR }).hover(LIFT).press(Tap::Go(Place::Settings)).name("who")
}
