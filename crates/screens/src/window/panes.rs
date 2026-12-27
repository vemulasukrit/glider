//! What is going on, beside the conversation. Closed until asked for, one subject at
//! a time, one line per thing.

use glider_ui::Pic;

use super::*;

pub(super) fn pane(f: &Facts, wide: f32) -> View<Tap> {
    if f.pane == Pane::Web {
        return card(f, wide, web(f));
    }
    let (name, body) = match f.pane {
        Pane::Changes => ("Changes", changes(f)),
        Pane::Plan => ("Plan", plan(f)),
        Pane::Jobs => ("Running work", jobs(f)),
        Pane::Terminal => ("Terminal", words(f.terminal.clone(), CODE).ink(INK2).select(900_000)),
        _ => ("Overview", overview(f)),
    };
    let head = row([line(name, STRONG).grow(), tiny_button(Pic::Close, "Close", Tap::Pane(Pane::None))]).center().h(30.0).pad4(0.0, S4, 0.0, S6).keep_size();
    let inside = scroll(("pane", f.pane), body.pad4(S3, S6, S6, S6)).grow();
    card(f, wide, col([head, inside]))
}

/// A flat card. Its edge is all that parts it from the talk.
fn card(f: &Facts, wide: f32, inside: View<Tap>) -> View<Tap> {
    let card = inside.grow().round(16.0).fill(Color::WHITE.a(0.028)).ring(Color::WHITE.a(0.06)).clip();
    col([card]).w(wide).full_h().keep_size().pad4(0.0, S5, S5, 0.0).name(("side pane", f.pane)).enter(Enter::Fade)
}

/// The bar of the browser. The page itself is laid over the hole below it.
fn web(f: &Facts) -> View<Tap> {
    let hole = f.web.hole.clone();
    let field = row([field(ADDRESS, "Search or type an address", SMALL).submit(Tap::WebGo).grow()]).center().h(24.0).pad2(0.0, S4).round(8.0).fill(LIFT).grow();
    let again = if f.web.loading { row([thinking()]).size(24.0, 22.0).center().middle() } else { tiny_button(Pic::Refresh, "Load again", Tap::WebAgain) };
    let bar = row([
        tiny_button(Pic::Left, "Back", Tap::WebBack),
        tiny_button(Pic::Right, "Forward", Tap::WebForward),
        again,
        field,
        tiny_button(Pic::Close, "Close", Tap::Pane(Pane::None)),
    ]);
    let page = match f.web.trouble.is_empty() {
        true => draw(0.0, 0.0, move |p| hole.set(p.area)).full().grow(),
        false => words(f.web.trouble.clone(), SMALL).ink(INK3).pad4(S6, S6, S6, S6).grow(),
    };
    // The page has square corners. So far inside they do not reach the round ones of the card.
    col([bar.center().gap(S2).h(34.0).pad4(0.0, S3, 0.0, S3).keep_size(), col([page]).grow().pad4(0.0, 5.0, 5.0, 5.0)])
}

fn title(t: &str) -> View<Tap> {
    line(t.to_owned(), TINY).ink(INK3)
}

fn overview(f: &Facts) -> View<Tap> {
    let mut parts: Vec<View<Tap>> = Vec::new();
    if let Some(g) = &f.goal {
        parts.push(goal(g));
    }
    if !f.jobs.is_empty() {
        let running = f.jobs.iter().filter(|j| j.how == How::Running).count();
        let rows = f.jobs.iter().filter(|j| j.how != How::Done).take(4).map(job);
        parts.push(col([title(&format!("Running {running}")), col(rows)]).gap(S3));
    }
    if !f.changes.is_empty() {
        let rows = f.changes.iter().take(4).map(|c| file_line(c, Tap::Pane(Pane::Changes)));
        parts.push(col([title("Changes"), col(rows)]).gap(S3));
    }
    parts.push(context(f));
    if !f.limits.is_empty() {
        let rows = f.limits.iter().map(|l| {
            let c = if l.used > 0.85 { AMBER } else { ACCENT };
            row([line(l.name.clone(), SMALL).ink(INK2).w(86.0).keep_size(), bar(l.used, c).grow(), line(format!("{:.0}%", l.used * 100.0), COUNT).ink(INK3).w(30.0).keep_size()]).center().gap(S4).h(20.0).tip(&l.note)
        });
        parts.push(col([title("Your plan"), col(rows)]).gap(S3));
    }
    col(parts).gap(S7)
}

fn goal(g: &Goal) -> View<Tap> {
    let done = g.done as f32 / g.of.max(1) as f32;
    let mut kids = vec![
        row([title("Goal"), space(), line(g.since.clone(), COUNT).ink(INK3), tiny_button(Pic::Stop, "End this goal", Tap::EndGoal)]).center().gap(S3),
        words(g.text.clone(), BODY),
        row([bar(done, ACCENT).grow(), line(format!("{} of {}", g.done, g.of), COUNT).ink(INK3)]).center().gap(S5),
    ];
    if !g.ruled_out.is_empty() {
        kids.push(title("Tried, will not try again").margin(S4, 0.0, 0.0, 0.0));
        kids.extend(g.ruled_out.iter().map(|(what, why)| {
            row([icon(Pic::Close, 9.0).ink(CORAL).margin(4.0, 0.0, 0.0, 0.0), col([line(what.clone(), SMALL).ink(INK2), words(why.clone(), SMALL).ink(INK3)]).grow()]).top().gap(S4)
        }));
    }
    col(kids).gap(S4)
}

fn context(f: &Facts) -> View<Tap> {
    let used: u32 = f.fill.parts.iter().map(|p| p.1).sum();
    let parts = f.fill.parts.clone();
    let most = f.fill.most.max(1) as f32;
    let strip = draw(0.0, 6.0, move |p| {
        let a = p.area;
        p.canvas.round(a, 3.0, LIFT2);
        let mut x = a.x;
        for (n, (_, tokens)) in parts.iter().enumerate() {
            let w = (a.w * *tokens as f32 / most).max(2.0);
            p.canvas.round(Rect::new(x, a.y, w, a.h), if n == 0 { 3.0 } else { 1.0 }, share(n));
            x += w + 1.0;
        }
    })
    .full();
    let rows = f.fill.parts.iter().enumerate().map(|(n, (name, tokens))| {
        row([gap(6.0).round(2.0).fill(share(n)), line(name.clone(), SMALL).ink(INK2).grow(), line(thousands(*tokens), COUNT).ink(INK3)]).center().gap(S4).h(19.0)
    });
    let sign = icon(if f.fill.open { Pic::Down } else { Pic::Right }, 10.0);
    let head = row([title("In its head now"), space(), line(format!("{} of {}", thousands(used), thousands(f.fill.most)), COUNT), sign]).center().gap(S3).ink(INK3).hover_ink(INK).press(Tap::Fill);
    let rows = if f.fill.open { col(rows) } else { gap(0.0) };
    let spend = row([line("This chat", SMALL).ink(INK2).grow(), line(f.spend.clone(), SMALL).ink(INK3)]);
    col([head, strip, rows, spend]).gap(S4)
}

/// Shades of white, so the parts belong together.
fn share(n: usize) -> Color {
    Color::WHITE.a([0.92, 0.70, 0.52, 0.38, 0.27, 0.18][n.min(5)])
}

fn bar(full: f32, c: Color) -> View<Tap> {
    draw(0.0, 4.0, move |p| {
        let a = p.area;
        p.canvas.round(a, 2.0, LIFT2);
        p.canvas.round(Rect::new(a.x, a.y, (a.w * full.clamp(0.0, 1.0)).max(4.0), a.h), 2.0, c);
    })
}

/// One line for each helper or command. Press it to look inside.
fn job(j: &Job) -> View<Tap> {
    let live = matches!(j.how, How::Running | How::Waiting);
    let stop = if live { tiny_button(Pic::Stop, "Stop", Tap::StopJob(j.id)) } else { gap(0.0) };
    let what = col([line(j.name.clone(), BODY), line(j.note.clone(), SMALL).ink(if j.how == How::Failed { CORAL } else { INK3 })]).grow();
    row([row([mark(j.how)]).size(20.0, 20.0).center().middle().keep_size(), what, line(seconds(j.seconds), COUNT).ink(INK3), stop])
        .center()
        .gap(S4)
        .h(40.0)
        .keep_size()
        .ink(if live { INK } else { INK2 })
        .hover_ink(INK)
        .tip(&format!("{} tokens", thousands(j.tokens)))
        .press(Tap::OpenJob(j.id))
        .name(("job", j.id))
        .enter(Enter::Rise)
}

fn jobs(f: &Facts) -> View<Tap> {
    if f.jobs.is_empty() {
        return words("Nothing runs in the background.", SMALL).ink(INK3);
    }
    let live = |j: &&Job| matches!(j.how, How::Running | How::Waiting);
    let mut parts = vec![col(f.jobs.iter().filter(live).map(job))];
    let ended: Vec<&Job> = f.jobs.iter().filter(|j| !live(j)).collect();
    if !ended.is_empty() {
        parts.push(col([title(&format!("Finished {}", ended.len())), col(ended.into_iter().map(job))]).gap(S3));
    }
    col(parts).gap(S6)
}

fn plan(f: &Facts) -> View<Tap> {
    if f.plan.is_empty() {
        return words("No plan for this one.", SMALL).ink(INK3);
    }
    col(f.plan.iter().map(|(text, how)| {
        let ink = match how {
            How::Done => INK3,
            How::Running => INK,
            _ => INK2,
        };
        let sign = mark(*how);
        row([row([sign]).size(20.0, 20.0).center().middle().keep_size(), words(text.clone(), BODY).ink(ink).grow()]).top().gap(S4).pad2(S3, 0.0)
    }))
}

fn file_line(c: &Change, m: Tap) -> View<Tap> {
    row([
        line(c.file.clone(), SMALL).ink(INK2).grow(),
        line(format!("+{}", c.plus), COUNT).ink(GREEN),
        line(format!("\u{2212}{}", c.minus), COUNT).ink(CORAL),
    ])
    .center()
    .gap(S4)
    .h(24.0)
    .keep_size()
    .hover_ink(INK)
    .press(m)
    .name(("changed", &c.file))
}

fn changes(f: &Facts) -> View<Tap> {
    if f.changes.is_empty() {
        return words("Nothing changed yet.", SMALL).ink(INK3);
    }
    col(f.changes.iter().enumerate().map(|(n, c)| {
        let mut kids = vec![file_line(c, Tap::File(n))];
        if c.open {
            let small = Type { size: 9.75, line: 14.5, ..CODE };
            let lines = c.lines.iter().map(|(number, sign, text)| {
                let (ink, fill) = match sign {
                    '+' => (INK, GREEN.a(0.12)),
                    '-' => (INK2, CORAL.a(0.11)),
                    _ => (INK3, Color::CLEAR),
                };
                row([line(number.to_string(), small).ink(INK3).w(22.0).keep_size(), line(text.clone(), small).ink(ink).grow()]).gap(S3).pad2(0.0, S4).fill(fill)
            });
            kids.push(col(lines).pad2(S3, 0.0).round(10.0).fill(Color::BLACK.a(0.24)).clip().margin(S2, 0.0, S5, 0.0));
        }
        col(kids)
    }))
}
