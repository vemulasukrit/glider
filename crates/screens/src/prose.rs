//! Turns the model's Markdown into views: headings, lists, tables, code and links.
//! It is forgiving, because an answer is shown while it is still being written.

use std::rc::Rc;

use glider_ui::theme::*;
use glider_ui::view::*;
use glider_ui::{Color, Mark, Pic, Type};

/// Longer lines than this are tiring to read.
const READ: Type = Type { size: 13.0, line: 19.5, weight: 400, track: 0.0, mono: false, even: false };

/// What can be pressed inside an answer.
#[derive(Clone, Debug, PartialEq)]
pub enum Pressed {
    Link(String),
    CopyCode(String),
}

#[derive(Clone, Debug, PartialEq)]
enum Block {
    Words(String),
    Title(String),
    Item { number: Option<String>, deep: u8, text: String },
    Code { lang: String, text: String },
    Table(Vec<Vec<String>>),
    Quote(String),
    Rule,
}

/// `order` is the place of this text on the page, for selecting across paragraphs.
pub fn prose<M: Clone + 'static>(text: &str, order: u64, say: impl Fn(Pressed) -> M + Clone + 'static) -> View<M> {
    let blocks = blocks(text);
    let mut kids = Vec::with_capacity(blocks.len());
    for (n, b) in blocks.iter().enumerate() {
        let at = order * 1000 + n as u64;
        let tight = matches!((b, n.checked_sub(1).map(|p| &blocks[p])), (Block::Item { .. }, Some(Block::Item { .. })));
        let above = match b {
            _ if n == 0 => 0.0,
            Block::Title(_) => S6,
            _ if tight => S2,
            _ => S5,
        };
        kids.push(block(b, at, say.clone()).margin(above, 0.0, 0.0, 0.0));
    }
    col(kids)
}

fn block<M: Clone + 'static>(b: &Block, at: u64, say: impl Fn(Pressed) -> M + Clone + 'static) -> View<M> {
    match b {
        Block::Words(t) => inline(t, READ, say).select(at),
        Block::Title(t) => inline(t, LEAD, say).select(at),
        Block::Quote(t) => row([gap(2.0).full_h().round(1.0).fill(Color::WHITE.a(0.22)), inline(t, READ, say).ink(INK2).select(at).grow()]).gap(S5),
        Block::Rule => rule(),
        Block::Item { number, deep, text } => {
            let sign = match number {
                Some(n) => row([line(format!("{n}."), COUNT)]).w(17.0).h(READ.line).center().ink(INK3),
                None => row([gap(4.0).round(2.0).fill(INK3)]).w(17.0).h(READ.line).center().pad4(0.0, 0.0, 0.0, 3.0),
            };
            row([sign.keep_size(), inline(text, READ, say).select(at).grow()]).top().pad4(0.0, 0.0, 0.0, *deep as f32 * 17.0)
        }
        Block::Code { lang, text } => code(lang, text, at, say),
        Block::Table(rows) => table(rows, say),
    }
}

fn code<M: Clone + 'static>(lang: &str, text: &str, at: u64, say: impl Fn(Pressed) -> M) -> View<M> {
    let copy = row([icon(Pic::Copy, 13.0)])
        .size(24.0, 22.0)
        .center()
        .middle()
        .round(7.0)
        .ink(INK3)
        .hover(LIFT)
        .hover_ink(INK)
        .tip("Copy")
        .press(say(Pressed::CopyCode(text.to_owned())));
    col([
        row([line(if lang.is_empty() { "text" } else { lang }.to_owned(), TINY).ink(INK3), space(), copy]).center().pad4(3.0, 4.0, 0.0, 12.0),
        words(text.to_owned(), CODE).select(at).pad4(0.0, 12.0, 10.0, 12.0),
    ])
    .round(10.0)
    .fill(Color::BLACK.a(0.34))
    .ring(LINE)
}

fn table<M: Clone + 'static>(rows: &[Vec<String>], say: impl Fn(Pressed) -> M + Clone + 'static) -> View<M> {
    let wide = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
    let tracks: Vec<Track> = (0..wide)
        .map(|c| Track::Part(rows.iter().filter_map(|r| r.get(c)).map(|t| t.chars().count()).max().unwrap_or(1).clamp(5, 30) as f32))
        .collect();
    let mut out = Vec::new();
    for (n, r) in rows.iter().enumerate() {
        if n > 0 {
            out.push(gap(1.0).full().h(1.0).fill(LINE));
        }
        let cells = (0..wide).map(|c| {
            let t = r.get(c).map_or("", String::as_str);
            let ty = if n == 0 { SMALL } else { BODY };
            row([inline(t, ty, say.clone()).ink(if n == 0 { INK3 } else { INK })]).pad2(S4, S5)
        });
        out.push(grid(&tracks, cells).full());
    }
    col(out).round(10.0).ring(LINE)
}

/// Words with bold, italic, code and links.
fn inline<M: 'static>(text: &str, ty: Type, say: impl Fn(Pressed) -> M + 'static) -> View<M> {
    let (plain, marks, links) = spans(text);
    let tones: Rc<[Color]> = Rc::from([ACCENT]);
    let v = marked(plain, Rc::from(marks), tones, ty);
    if links.is_empty() {
        return v;
    }
    v.links(move |n| say(Pressed::Link(links.get(n as usize - 1).cloned().unwrap_or_default())))
}

/// Takes the signs out and remembers what they meant.
fn spans(text: &str) -> (String, Vec<Mark>, Vec<String>) {
    let (mut out, mut marks, mut links) = (String::with_capacity(text.len()), Vec::new(), Vec::new());
    let blank = |from: usize, to: usize| Mark { from, to, bold: false, italic: false, mono: false, tone: 0, link: 0 };
    let mut rest = text;
    while !rest.is_empty() {
        let from = out.len();
        if let Some((inside, after)) = between(rest, "`", "`") {
            // A number stays on one line with its unit.
            if inside.starts_with(|c: char| c.is_ascii_digit()) && inside.len() < 14 { out.push_str(&inside.replace(' ', "\u{a0}")) } else { out.push_str(inside) }
            marks.push(Mark { mono: true, ..blank(from, out.len()) });
            rest = after;
        } else if let Some((inside, after)) = between(rest, "**", "**") {
            let (t, m, l) = spans(inside);
            out.push_str(&t);
            marks.push(Mark { bold: true, ..blank(from, out.len()) });
            // Bold words may hold code or a link.
            let known = links.len() as u16;
            marks.extend(m.into_iter().map(|m| Mark { from: m.from + from, to: m.to + from, bold: true, link: if m.link > 0 { m.link + known } else { 0 }, ..m }));
            links.extend(l);
            rest = after;
        } else if let Some((inside, after)) = between(rest, "*", "*").filter(|(i, _)| !i.starts_with(' ') && !i.ends_with(' ') && !i.contains('\n')) {
            out.push_str(inside);
            marks.push(Mark { italic: true, ..blank(from, out.len()) });
            rest = after;
        } else if let Some((name, url, after)) = link(rest) {
            out.push_str(name);
            links.push(url.to_owned());
            marks.push(Mark { tone: 1, link: links.len() as u16, ..blank(from, out.len()) });
            rest = after;
        } else {
            let Some(c) = rest.chars().next() else { break };
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    (out, marks, links)
}

fn between<'a>(s: &'a str, open: &str, close: &str) -> Option<(&'a str, &'a str)> {
    let inside = s.strip_prefix(open)?;
    let end = inside.find(close).filter(|n| *n > 0)?;
    Some((&inside[..end], &inside[end + close.len()..]))
}

/// `[name](https://…)`. Only web addresses become links: an answer must not be able
/// to start a program on this PC.
fn link(s: &str) -> Option<(&str, &str, &str)> {
    let (name, after) = between(s, "[", "]")?;
    let (url, after) = between(after, "(", ")")?;
    (url.starts_with("https://") || url.starts_with("http://")).then_some((name, url, after))
}

fn blocks(text: &str) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::new();
    let mut open: Option<(String, Vec<&str>)> = None;
    let mut para: Vec<&str> = Vec::new();
    let flush = |para: &mut Vec<&str>, out: &mut Vec<Block>| {
        if !para.is_empty() {
            out.push(Block::Words(para.join(" ")));
            para.clear();
        }
    };
    for l in text.lines() {
        let t = l.trim();
        if let Some((lang, lines)) = &mut open {
            if t == "```" {
                out.push(Block::Code { lang: std::mem::take(lang), text: lines.join("\n") });
                open = None;
            } else {
                lines.push(l);
            }
            continue;
        }
        if let Some(lang) = t.strip_prefix("```") {
            flush(&mut para, &mut out);
            open = Some((lang.trim().to_owned(), Vec::new()));
            continue;
        }
        let special = special(l, t);
        if t.is_empty() || special.is_some() {
            flush(&mut para, &mut out);
        }
        match special {
            Some(Block::Table(new)) => match out.last_mut() {
                Some(Block::Table(rows)) => rows.extend(new),
                _ => out.push(Block::Table(new)),
            },
            Some(b) => out.push(b),
            // Lines right below a list item belong to it.
            None if !t.is_empty() && para.is_empty() && l.starts_with("  ") => match out.last_mut() {
                Some(Block::Item { text, .. }) => {
                    text.push(' ');
                    text.push_str(t);
                }
                _ => para.push(t),
            },
            None if !t.is_empty() => para.push(t),
            None => {}
        }
    }
    flush(&mut para, &mut out);
    // Still being written: show the code so far.
    if let Some((lang, lines)) = open {
        out.push(Block::Code { lang, text: lines.join("\n") });
    }
    out.retain(|b| !matches!(b, Block::Table(r) if r.is_empty()));
    out
}

fn special(l: &str, t: &str) -> Option<Block> {
    let deep = ((l.len() - l.trim_start().len()) / 2).min(4) as u8;
    if t.len() >= 3 && t.chars().all(|c| c == '-') {
        return Some(Block::Rule);
    }
    if t.starts_with('#') {
        return t.trim_start_matches('#').strip_prefix(' ').map(|t| Block::Title(t.trim().to_owned()));
    }
    if let Some(q) = t.strip_prefix("> ") {
        return Some(Block::Quote(q.to_owned()));
    }
    if let Some(i) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")) {
        return Some(Block::Item { number: None, deep, text: i.to_owned() });
    }
    if let Some((n, rest)) = t.split_once(". ")
        && !n.is_empty()
        && n.len() <= 3
        && n.bytes().all(|b| b.is_ascii_digit())
    {
        return Some(Block::Item { number: Some(n.to_owned()), deep, text: rest.to_owned() });
    }
    if t.len() > 2 && t.starts_with('|') && t.ends_with('|') {
        let cells: Vec<String> = t[1..t.len() - 1].split('|').map(|c| c.trim().to_owned()).collect();
        // The line of dashes under the heading.
        let dashes = cells.iter().all(|c| !c.is_empty() && c.chars().all(|c| "-: ".contains(c)));
        return Some(Block::Table(if dashes { vec![] } else { vec![cells] }));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_usual_blocks() {
        let b = blocks("## Costs\nFood went\nup.\n\n- rice\n- oil\n  and more\n1. call\n\n| A | B |\n|---|---|\n| 1 | 2 |\n\n```rust\nfn a() {}\n```\n> note\n---");
        assert_eq!(b[0], Block::Title("Costs".into()));
        assert_eq!(b[1], Block::Words("Food went up.".into()));
        assert_eq!(b[3], Block::Item { number: None, deep: 0, text: "oil and more".into() });
        assert_eq!(b[4], Block::Item { number: Some("1".into()), deep: 0, text: "call".into() });
        assert_eq!(b[5], Block::Table(vec![vec!["A".into(), "B".into()], vec!["1".into(), "2".into()]]));
        assert_eq!(b[6], Block::Code { lang: "rust".into(), text: "fn a() {}".into() });
        assert_eq!(b[8], Block::Rule);
    }

    #[test]
    fn half_written_answers_never_break() {
        let all = "# Hi **there** `code` [x](https://a.b) | a | é 🌍\n```py\nprint(1)\n```\n| a | b |\n|--";
        for (n, _) in all.char_indices() {
            let _ = blocks(&all[..n]);
            let (t, m, _) = spans(&all[..n]);
            assert!(m.iter().all(|m| t.is_char_boundary(m.from) && t.is_char_boundary(m.to)));
        }
    }

    #[test]
    fn signs_become_marks_and_only_web_links_work() {
        let (t, m, l) = spans("a **b `c`** and *d* [e](https://x.y) [f](file:///c:/bad.exe)");
        assert_eq!(t, "a b c and d e [f](file:///c:/bad.exe)");
        assert!(m[0].bold && m[1].mono && m[1].bold && m[2].italic);
        assert_eq!((m[3].link, m[3].tone), (1, 1));
        assert_eq!(l, ["https://x.y"]);
    }

    #[test]
    fn sums_are_not_italics() {
        assert_eq!(spans("2 * 3 * 4").0, "2 * 3 * 4");
    }
}
