//! Everything that is not a conversation: search, memory, tools, settings.

use glider_ui::Pic;

use super::*;

pub(super) fn page(f: &Facts, room: f32) -> View<Tap> {
    let wide = COLUMN.min(room - 2.0 * S7);
    match f.place {
        Place::Search => sheet("Search", "", search(f), wide),
        Place::Projects => sheet("Projects", "Folders it has worked in, each with its own chats.", projects(f), wide),
        Place::Timers => sheet("Scheduled", "Work that starts by itself, at a time or when something happens.", timers(f), wide),
        Place::Memory => sheet("Memory", "What Glider knows about you. It stays on this PC.", memory(f), wide),
        Place::Tools => sheet("Tools", "", tools(f), wide),
        Place::Recipes => sheet("Recipes", "Jobs it has done before and can repeat at once.", recipes(f), wide),
        _ => settings(f, room),
    }
}

fn sheet(title: &str, note: &str, body: View<Tap>, wide: f32) -> View<Tap> {
    let mut head = vec![words(title.to_owned(), TITLE)];
    if !note.is_empty() {
        head.push(words(note.to_owned(), BODY).ink(INK2));
    }
    let inside = col([col(head).gap(S2).margin(0.0, 0.0, S6, 0.0), body]).w(wide).pad4(S6, 0.0, S8, 0.0);
    scroll(("page", title), row([inside]).middle())
}

/// Rows with a hairline between them, under small headings.
fn listed<'a, T: 'a>(list: &'a [T], group: impl Fn(&'a T) -> &'a str, make: impl Fn(usize, &'a T) -> View<Tap>) -> View<Tap> {
    let mut out: Vec<View<Tap>> = Vec::new();
    let mut now = None;
    for (n, t) in list.iter().enumerate() {
        let g = group(t);
        if now != Some(g) {
            if !g.is_empty() {
                out.push(line(g.to_owned(), TINY).ink(INK3).margin(if n == 0 { 0.0 } else { S7 }, 0.0, S3, 0.0));
            }
            now = Some(g);
        } else {
            out.push(rule());
        }
        out.push(make(n, t));
    }
    col(out)
}

fn two_lines(name: &str, note: &str) -> View<Tap> {
    let mut kids = vec![words(name.to_owned(), STRONG)];
    if !note.is_empty() {
        kids.push(words(note.to_owned(), SMALL).ink(INK3));
    }
    col(kids).gap(1.0).grow()
}

fn empty(p: Pic, text: &str) -> View<Tap> {
    row([icon(p, 16.0), words(text.to_owned(), BODY)]).center().gap(S5).ink(INK3).pad2(S6, 0.0)
}

fn search(f: &Facts) -> View<Tap> {
    let box_ = row([icon(Pic::Search, 15.0).ink(INK3), field(FIND, "Find a chat", BODY).change(Tap::Find).grow()]).center().gap(S5).h(34.0).pad2(0.0, S5).round(11.0).fill(LIFT).ring(LINE);
    let list = if f.found.is_empty() {
        empty(Pic::Search, "Nothing yet. Type a word you remember.")
    } else {
        listed(&f.found, |_| "", |_, c| {
            row([line(c.title.clone(), BODY).grow(), line(c.age.clone(), SMALL).ink(INK3)]).center().h(32.0).pad2(0.0, S3).hover_ink(INK).press(Tap::Chat(c.id)).name(("found", c.id))
        })
    };
    col([box_, list]).gap(S6)
}

fn memory(f: &Facts) -> View<Tap> {
    let top = row([two_lines("Use memory", "Off: nothing is read or saved, and nothing is deleted"), switch("memory on", f.memory_on, Tap::PauseMemory)]).center().gap(S6).margin(0.0, 0.0, S7, 0.0);
    let list = if f.memory.is_empty() {
        empty(Pic::Memory, "Say \"remember that…\" and it shows up here.")
    } else {
        listed(&f.memory, |m| &m.kind, |_, m| {
            row([two_lines(&m.text, &m.from), tiny_button(Pic::Pen, "Change", Tap::EditMemory(m.id)), tiny_button(Pic::Bin, "Forget", Tap::ForgetMemory(m.id))])
                .center()
                .gap(S3)
                .pad2(S4, 0.0)
                .name(("memory", m.id))
                .enter(Enter::Fade)
        })
    };
    col([top, list])
}

fn tools(f: &Facts) -> View<Tap> {
    listed(&f.tools, |t| &t.group, |n, t| {
        row([badge(t.pic), two_lines(&t.name, &t.note), switch(("tool", n), t.on, Tap::ToggleTool(n))]).center().gap(S5).pad2(S4, 0.0)
    })
}

fn badge(p: Pic) -> View<Tap> {
    row([icon(p, 14.0)]).size(28.0, 28.0).keep_size().center().middle().round(9.0).fill(LIFT).ink(INK2)
}

fn recipes(f: &Facts) -> View<Tap> {
    if f.recipes.is_empty() {
        return empty(Pic::Bolt, "Do a job twice and Glider offers to keep it.");
    }
    listed(&f.recipes, |_| "", |n, r| {
        let note = format!("Say \"{}\"   {} steps, {}", r.say, r.steps, seconds(r.seconds));
        row([badge(Pic::Bolt), two_lines(&r.name, &note), tiny_button(Pic::Bin, "Delete", Tap::DeleteRecipe(n)), quiet_button("Run", Tap::RunRecipe(n))]).center().gap(S5).pad2(S4, 0.0)
    })
}

fn projects(f: &Facts) -> View<Tap> {
    if f.projects.is_empty() {
        return empty(Pic::Layers, "Pick a folder in the Code tab, and it shows up here.");
    }
    listed(&f.projects, |_| "", |_, (id, name, note)| {
        row([badge(Pic::Layers), two_lines(boxes::last(name), &format!("{note}   {name}")), icon(Pic::Right, 11.0).ink(INK3)]).center().gap(S5).pad2(S4, 0.0).press(Tap::Project(*id)).name(("project", id))
    })
}

fn timers(f: &Facts) -> View<Tap> {
    if f.timers.is_empty() {
        return empty(Pic::Calendar, "Say \"every Monday at nine\u{2026}\" to start one.");
    }
    listed(&f.timers, |_| "", |n, t| row([badge(Pic::Calendar), two_lines(&t.name, &t.when), switch(("timer", n), t.on, Tap::ToggleTimer(n))]).center().gap(S5).pad2(S4, 0.0))
}

/// A list of subjects on the left, and one subject at a time beside it.
fn settings(f: &Facts, room: f32) -> View<Tap> {
    let mut names: Vec<&str> = Vec::new();
    for s in &f.settings {
        if !names.contains(&s.section.as_str()) {
            names.push(&s.section);
        }
    }
    let now = names.get(f.section).copied().unwrap_or("");
    let list = names.iter().enumerate().map(|(n, t)| {
        let here = n == f.section;
        row([line((*t).to_owned(), BODY)]).h(28.0).center().pad2(0.0, S5).round(9.0).ink(if here { INK } else { INK2 }).fill(if here { LIFT2 } else { Color::CLEAR }).hover(LIFT).hover_ink(INK).press(Tap::Section(n)).name(("section", n))
    });
    let here: Vec<(usize, &Setting)> = f.settings.iter().enumerate().filter(|(_, s)| s.section == now).collect();
    let rows = listed(&here, |(_, s)| &s.group, |_, (n, s)| setting(*n, s));
    let wide = 560.0_f32.min(room - 168.0 - 3.0 * S7);
    row([col(list).gap(1.0).w(168.0).keep_size().pad4(S6, 0.0, 0.0, 0.0), row([sheet(now, "", rows, wide)]).grow().full_h()]).gap(S7).pad2(0.0, S6).full_h()
}

fn setting(n: usize, s: &Setting) -> View<Tap> {
    let knob = match &s.knob {
        Knob::Switch(on) => switch(("setting", n), *on, Tap::Setting(n)),
        Knob::Choice(names, now) => {
            let c: Vec<(&str, Tap)> = names.iter().enumerate().map(|(k, t)| (t.as_str(), Tap::Choose(n, k))).collect();
            segments(&s.name, &c, *now)
        }
        Knob::Account(Some(who)) => row([icon(Pic::Check, 13.0).ink(ACCENT), line(who.clone(), SMALL).ink(INK2)]).center().gap(S3),
        Knob::Account(None) => main_button("Sign in", Tap::SignIn(n)),
        Knob::Fact(t) => line(t.clone(), SMALL).ink(INK2),
        Knob::Keys(t) => row([keys(t)]).press(Tap::Setting(n)),
    };
    row([two_lines(&s.name, &s.note), knob.keep_size()]).center().gap(S6).pad2(S4, 0.0)
}
