//! The conversation: what was said, what was done, and the steps on their thin line.

use glider_ui::Pic;

use super::*;
use crate::prose::{Pressed, prose};

pub(super) fn talk(f: &Facts, wide: f32) -> View<Tap> {
    if f.items.is_empty() {
        let hello = if f.tab == Tab::Chat { "What should we do?" } else { "What should we build?" };
        return col([
            space(),
            col([words(hello, BIG)]).center().margin(0.0, 0.0, S7, 0.0),
            boxes::composer(f, wide),
            match nobody(f) {
                Some(n) => sign_in(n, &f.settings[n], wide.min(430.0)),
                None => row(f.ideas.iter().enumerate().map(|(n, (p, t))| idea(n, *p, t))).wrap().gap(S4).margin(S6, 0.0, 0.0, 0.0).w(wide).middle(),
            },
            space(),
            space(),
        ])
        .center();
    }
    let last = f.items.len() - 1;
    let items = f.items.iter().enumerate().map(|(n, i)| item(n, i, n == last, wide));
    // The talk slides on under the message box, which is clear glass.
    let room = boxes::room(f);
    let list = row([col(items).gap(S6).w(wide).pad4(S5, 0.0, room, 0.0)]).middle();
    let dusk = draw(0.0, 0.0, |p| {
        let a = p.area;
        p.canvas.gradient(a, 0.0, PANEL.a(0.0), PANEL, 0.0);
    });
    pile([
        scroll_to_end(("talk", f.now), list).full().full_h(),
        dusk.full().h(66.0).at(None, Some(0.0), Some(0.0), Some(0.0)),
        row([boxes::composer(f, wide)]).middle().at(None, Some(0.0), Some(S4), Some(0.0)),
    ])
}

/// The first plan that could do the thinking, while nobody is signed in anywhere.
fn nobody(f: &Facts) -> Option<usize> {
    let mut plans = f.settings.iter().enumerate().filter_map(|(n, s)| if let Knob::Account(who) = &s.knob { Some((n, who)) } else { None });
    let first = plans.next()?;
    (first.1.is_none() && plans.all(|p| p.1.is_none())).then_some(first.0)
}

/// Without a plan nothing can think, so the start page says so and helps with one press.
fn sign_in(n: usize, plan: &Setting, wide: f32) -> View<Tap> {
    let text = col([line(format!("Sign in to {} to start", plan.name), STRONG), line(plan.note.clone(), SMALL).ink(INK3)]);
    let go = row([line("Sign in", STRONG)]).h(30.0).center().pad2(0.0, S6).round(15.0).ring(Color::WHITE.a(0.72)).hover(LIFT2).squeeze(0.96).press(Tap::SignIn(n));
    row([text.grow(), go.keep_size()]).w(wide).center().gap(S7).pad4(S5, S5, S5, S6).round(19.0).fill(LIFT).ring(LINE).margin(S6, 0.0, 0.0, 0.0).name("sign in").enter(Enter::Fade)
}

fn idea(n: usize, p: Pic, text: &str) -> View<Tap> {
    row([icon(p, 14.0), line(text.to_owned(), BODY)])
        .h(31.0)
        .center()
        .gap(S4)
        .pad2(0.0, 13.0)
        .round(15.5)
        .ring(LINE)
        .ink(INK2)
        .hover(LIFT)
        .hover_ink(INK)
        .press(Tap::Idea(n))
        .name(("idea", n))
}

fn item(n: usize, i: &Item, last: bool, wide: f32) -> View<Tap> {
    let v = match i {
        Item::User { text, files, spoken } => {
            let mut kids: Vec<View<Tap>> = files.iter().map(|t| boxes::chip(Pic::File, t, None)).collect();
            let mut said = vec![words(text.clone(), READ).select(n as u64 * 1000)];
            if *spoken {
                said.insert(0, icon(Pic::Mic, 13.0).ink(INK3).margin(4.0, 0.0, 0.0, 0.0));
            }
            kids.push(row(said).gap(S4).top().pad2(S5, 17.0).round4([20.0, 20.0, 5.0, 20.0]).fill(LIFT).ring(LINE).max_w(wide * 0.78));
            col(kids).gap(S3).bottom()
        }
        Item::Answer { text, writing } => {
            let body = prose(text, n as u64, |p| match p {
                Pressed::Link(l) => Tap::Link(l),
                Pressed::CopyCode(t) => Tap::CopyCode(t),
            });
            if *writing || !last {
                body
            } else {
                col([body, row([tiny_button(Pic::Copy, "Copy", Tap::Copy(n))]).margin(S3, 0.0, 0.0, 0.0)])
            }
        }
        Item::Steps { steps, seconds, tokens, running, open } => group(n, steps, *seconds, *tokens, *running, *open),
        Item::Earlier { turns, text } => row([
            icon(Pic::Right, 11.0),
            line(format!("{turns} earlier turns"), SMALL).ink(INK2).keep_size(),
            line(text.clone(), SMALL).grow(),
        ])
        .h(28.0)
        .center()
        .gap(S4)
        .ink(INK3)
        .hover_ink(INK)
        .press(Tap::Earlier),
        Item::Note { pic, text, undo } => {
            let mut kids = vec![icon(*pic, 13.0), line(text.clone(), SMALL)];
            if *undo {
                kids.push(row([line("Undo", SMALL)]).ink(INK2).hover_ink(INK).press(Tap::Undo(n)));
            }
            row(kids).center().gap(S4).ink(INK3)
        }
        Item::Trouble { what, fix } => row([
            icon(Pic::Warn, 15.0).ink(CORAL).margin(2.0, 0.0, 0.0, 0.0),
            col([words(what.clone(), STRONG), words(fix.clone(), BODY).ink(INK2)]).grow(),
        ])
        .top()
        .gap(S5),
    };
    v.name(("item", n)).enter(Enter::Rise)
}

/// While it works, every step is a stop on one thin line. When all is done they fold
/// into one quiet line, unless the user opened them.
/// Still running and not opened: only where it is now. What is done and what is still
/// to come are one line each, so a task of a thousand steps takes no more room than
/// one of five.
fn group(n: usize, steps: &[Step], seconds: f32, tokens: u32, running: bool, open: bool) -> View<Tap> {
    let refused = steps.iter().filter(|s| matches!(s.how, How::Failed | How::NotRun)).count();
    let mut head = if running {
        vec![row([thinking()]).size(STOP, STOP).center().middle().keep_size(), line("Thinking\u{2026}", LEAD).shimmer()]
    } else {
        let many = if steps.len() == 1 { "1 step".to_owned() } else { format!("{} steps", steps.len()) };
        vec![icon(Pic::Check, 14.0), line(many, BODY)]
    };
    head.push(line(self::seconds(seconds), COUNT).ink(INK3));
    if refused > 0 && !running {
        head.push(line(format!("{refused} did not run"), SMALL).ink(CORAL));
    }
    head.push(icon(if open { Pic::Down } else { Pic::Right }, 11.0).ink(INK3));
    let head = row(head).center().gap(S5).ink(INK2).hover_ink(INK).h(if running { STOP } else { 20.0 }).press(Tap::Steps(n)).name(("steps", n));
    let head = if tokens > 0 { head.tip(&format!("{} tokens", thousands(tokens))) } else { head };
    if !open && !running {
        return row([head]);
    }
    let last = steps.len().saturating_sub(1);
    let mut rows: Vec<View<Tap>> = Vec::new();
    if open || steps.len() <= 4 {
        rows.extend(steps.iter().enumerate().map(|(k, s)| step(n, k, s, k == last)));
    } else {
        let now = steps.iter().position(|s| s.how == How::Running).unwrap_or(last);
        if now > 0 {
            rows.push(folded(n, "before", Pic::Check, &format!("{now} done"), &steps[now - 1].text, now == last));
        }
        rows.push(step(n, now, &steps[now], now == last));
        if now < last {
            rows.push(folded(n, "after", Pic::Clock, &format!("{} to go", last - now), &steps[now + 1].text, true));
        }
    }
    col([row([head]), col(rows).pad4(S5, 0.0, 0.0, 0.0).ease_height().name(("rows", n))])
}

/// Many steps in one line: how many, and the one next to the running one.
fn folded(n: usize, name: &str, p: Pic, many: &str, text: &str, last: bool) -> View<Tap> {
    let thread = if last { gap(0.0) } else { gap(1.0).h(S5).fill(Color::WHITE.a(0.16)).margin(S1, 0.0, S1, 0.0) };
    let rail = col([row([icon(p, SIGN).ink(INK3)]).size(STOP, STOP).center().middle().keep_size(), thread]).center().w(STOP).keep_size();
    let words = row([line(many.to_owned(), READ).ink(INK2).keep_size(), line(text.to_owned(), SMALL).ink(INK3)]).center().gap(S4).h(STOP);
    row([rail, words.grow()]).gap(S5).keep_size().hover_ink(INK).press(Tap::Steps(n)).name((name, n))
}

/// Where the marks of the steps sit.
const STOP: f32 = 26.0;

fn step(n: usize, k: usize, s: &Step, last: bool) -> View<Tap> {
    let (ink, tail) = match s.how {
        How::Done => (INK2, self::seconds(s.seconds)),
        How::Running => (INK, self::seconds(s.seconds)),
        How::Waiting => (INK2, String::new()),
        How::Failed => (CORAL, "Failed".into()),
        How::NotRun => (INK3, "Not run".into()),
    };
    let label = line(s.text.clone(), READ).ink(ink).when(s.how == How::Running, |v| v.shimmer());
    let mut kids = vec![label, line(tail, TINY).ink(INK3)];
    if !s.more.is_empty() {
        kids.push(icon(if s.open { Pic::Down } else { Pic::Right }, 10.0).ink(INK3));
    }
    let mut top = row(kids).center().gap(S4).h(STOP);
    if !s.more.is_empty() {
        top = top.press(Tap::Step(n, k));
    }
    let mut body = vec![row([top])];
    if !s.note.is_empty() {
        body.push(words(s.note.clone(), BODY).ink(INK3));
    }
    if !s.from.is_empty() {
        body.push(row(s.from.iter().map(|t| pill(t))).gap(S4).wrap().margin(S4, 0.0, 0.0, 0.0));
    }
    if s.open {
        let more = words(s.more.clone(), CODE).ink(INK2).select(n as u64 * 1000 + 500 + k as u64);
        body.push(scroll(("more", n, k), more).max_h(180.0).pad2(S5, S6).margin(S4, 0.0, 0.0, 0.0).round(12.0).fill(Color::BLACK.a(0.28)).ring(Color::WHITE.a(0.05)));
    }
    // A thin line runs from this stop to the next one.
    let thread = if last { gap(0.0) } else { gap(1.0).grow().fill(Color::WHITE.a(0.16)).margin(S3, 0.0, S3, 0.0) };
    let rail = col([row([mark(s.how)]).size(STOP, STOP).center().middle().keep_size(), thread]).center().w(STOP).keep_size();
    let below = if last { 0.0 } else { S6 };
    row([rail, col(body).grow().pad4(0.0, 0.0, below, 0.0)]).gap(S5).keep_size().name(("step", n, k)).enter(Enter::Rise)
}
