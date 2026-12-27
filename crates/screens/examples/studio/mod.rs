//! A pretend PC for looking at Glider's screens. Everything happens inside the
//! graphics card: no window opens and the real desktop is never touched.
#![allow(dead_code)]

use std::path::{Path, PathBuf};

use glider_ui::theme::*;
use glider_ui::view::*;
use glider_ui::*;

/// Pixels per unit, like the owner's laptop at 125%.
pub const K: f32 = 1.25;

pub struct Studio {
    pub gpu: Gpu,
    looks: PathBuf,
    pub w: u32,
    pub h: u32,
    result: Sheet,
}

/// One pretend desktop, ready to be looked through by glass.
pub struct Desk {
    pub wall: Sheet,
    pub now: Sheet,
}

impl Studio {
    /// `looks` holds stand-in wallpapers of 2256 x 1504 pixels.
    pub fn new(looks: &str, w: u32, h: u32) -> Studio {
        let gpu = Gpu::new().expect("graphics card");
        let result = gpu.sheet(w, h, true).expect("picture");
        Studio { gpu, looks: looks.into(), w, h, result }
    }

    pub fn desk(&mut self, wall: &str) -> Desk {
        const FULL: (u32, u32) = (2256, 1504);
        let px = std::fs::read(self.looks.join(format!("{wall}.bgra"))).expect("stand-in wallpaper");
        let (w, h) = (self.w, self.h);
        let f = (w as f32 / FULL.0 as f32).max(h as f32 / FULL.1 as f32);
        let (dx, dy) = ((FULL.0 as f32 - w as f32 / f) * 0.5, (FULL.1 as f32 - h as f32 / f) * 0.5);
        let mut small = vec![255u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let sx = (dx + (x as f32 + 0.5) / f).clamp(0.0, FULL.0 as f32 - 1.0);
                let sy = (dy + (y as f32 + 0.5) / f).clamp(0.0, FULL.1 as f32 - 1.0);
                let s = ((sy as u32 * FULL.0 + sx as u32) * 4) as usize;
                let d = ((y * w + x) * 4) as usize;
                small[d..d + 3].copy_from_slice(&px[s..s + 3]);
            }
        }
        let wall = self.gpu.sheet_from_bgra(w, h, &small).unwrap();
        let now = self.gpu.sheet_from_bgra(w, h, &small).unwrap();
        Desk { wall, now }
    }

    /// Paints pretend windows on the wallpaper.
    pub fn dress(&mut self, d: &Desk, fonts: &mut Fonts, c: &Canvas) {
        self.gpu.upload_glyphs(fonts);
        self.gpu.copy(&d.wall, &d.now);
        self.gpu.paint_on(&d.now, c, None, 0.0).unwrap();
        self.gpu.refresh_mips(&d.now);
    }

    /// Lays Glider over the desktop. `at` is where the layer starts, in units.
    pub fn over(&mut self, d: &Desk, layers: &mut [(&mut Fonts, &Canvas)], time: f32) {
        self.gpu.copy(&d.now, &self.result);
        for (fonts, c) in layers.iter_mut() {
            self.gpu.upload_glyphs(fonts);
            let behind = Behind { sheet: &d.now, x: 0.0, y: 0.0 };
            self.gpu.paint_on(&self.result.clone(), c, Some(behind), time).unwrap();
        }
    }

    /// The same, when every letter is on the graphics card already.
    pub fn over_ready(&mut self, d: &Desk, layers: &[&Canvas], time: f32) {
        self.gpu.copy(&d.now, &self.result);
        for c in layers {
            let behind = Behind { sheet: &d.now, x: 0.0, y: 0.0 };
            self.gpu.paint_on(&self.result.clone(), c, Some(behind), time).unwrap();
        }
    }

    pub fn pixels(&self) -> Vec<u8> {
        self.gpu.read_back(&self.result.tex, 0, 0, self.w, self.h).unwrap()
    }

    /// Saves a part of the picture, given in units.
    pub fn save(&self, path: &Path, crop: Rect) {
        let (x, y) = ((crop.x * K).max(0.0) as u32, (crop.y * K).max(0.0) as u32);
        let (w, h) = (((crop.w * K) as u32).min(self.w - x), ((crop.h * K) as u32).min(self.h - y));
        let px = self.gpu.read_back(&self.result.tex, x, y, w, h).unwrap();
        let mut p = tiny_skia::Pixmap::new(w, h).unwrap();
        for (d, s) in p.data_mut().chunks_exact_mut(4).zip(px.chunks_exact(4)) {
            d.copy_from_slice(&[s[2], s[1], s[0], 255]);
        }
        p.save_png(path).unwrap();
        println!("{}", path.display());
    }
}

// ------------------------------------------------------- pretend programs

pub fn t<M>(s: &str, ty: Type, c: u32) -> View<M> {
    line(s.to_owned(), ty).ink(Color::hex(c))
}

/// Paints windows with a shadow, back to front.
pub fn windows(ui: &mut Ui<()>, c: &mut Canvas, list: Vec<(Rect, View<()>)>) {
    for (r, v) in list {
        c.shadow(Rect::new(r.x, r.y + 6.0, r.w, r.h), 10.0, 22.0, Color::BLACK.a(0.34), false);
        let l = ui.lay(v, Some(r.w), Some(r.h));
        ui.draw(&l, r.x, r.y, c);
    }
}

pub fn sheet_window() -> View<()> {
    let mut rows: Vec<View<()>> = vec![row([t("Food costs.xlsx", STRONG, 0x1F2328)]).h(38.0).pad2(0.0, 16.0).center()];
    let data = [
        ["", "A", "B", "C", "D", "E"],
        ["1", "Item", "Week 49", "Week 50", "Week 51", "Change"],
        ["2", "Rice", "48.00", "46.50", "31.20", "-33%"],
        ["3", "Vegetables", "96.40", "101.10", "98.75", "-2%"],
        ["4", "Dairy", "64.00", "61.80", "66.10", "+7%"],
        ["5", "Spices", "22.10", "19.90", "24.00", "+21%"],
        ["6", "Oil", "35.00", "35.00", "36.40", "+4%"],
        ["7", "Bakery", "58.20", "57.00", "55.10", "-3%"],
        ["8", "Fruit", "71.30", "75.60", "100.45", "+33%"],
        ["9", "Total", "395.00", "396.90", "412.00", "+4%"],
    ];
    for (n, r) in data.iter().enumerate() {
        let strong = n == 1 || n == 9;
        rows.push(gap(1.0).full().fill(Color::hex(0xDADDE1)));
        rows.push(
            grid(
                &[Track::Px(36.0), Track::Part(1.4), Track::Part(1.0), Track::Part(1.0), Track::Part(1.0), Track::Part(0.8)],
                r.iter().enumerate().map(|(k, s)| {
                    let grey = n == 0 || k == 0;
                    row([t(s, if strong && !grey { STRONG } else { BODY }, if grey { 0x80868B } else { 0x202124 })])
                        .h(27.0)
                        .pad2(0.0, 10.0)
                        .center()
                        .fill(if grey { Color::hex(0xF1F3F4) } else { Color::CLEAR })
                }),
            )
            .full(),
        );
    }
    col(rows).fill(Color::WHITE).round(9.0).clip()
}

pub fn code_window() -> View<()> {
    let lines = [
        ("fn main() {", 0xD7DAE0),
        ("    let costs = read_sheet(\"food.csv\");", 0x9CDCFE),
        ("    let total: f64 = costs.iter().sum();", 0x9CDCFE),
        ("    // tell the kitchen when we spend too much", 0x6A9955),
        ("    if total > 400.0 {", 0xD7DAE0),
        ("        notify(\"Over budget\", total);", 0xDCDCAA),
        ("    }", 0xD7DAE0),
        ("}", 0xD7DAE0),
    ];
    col([row([t("main.rs", SMALL, 0xBFC3C9)]).h(34.0).pad2(0.0, 16.0).center(), gap(1.0).full().fill(Color::hex(0x2B2D31))]
        .into_iter()
        .chain(lines.iter().enumerate().map(|(n, (s, c))| {
            row([t(&format!("{:>2}", n + 1), CODE, 0x5B6068).w(34.0), t(s, CODE, *c)]).h(22.0).pad2(0.0, 14.0).center()
        })))
    .fill(Color::hex(0x1B1D20))
    .round(9.0)
    .clip()
}

// ------------------------------------------------- the desk used in the film

/// What the pretend mail and calendar show right now.
#[derive(Clone, Default)]
pub struct Office {
    pub reply: String,
    pub sent: bool,
    /// The call has moved to Friday at 4.
    pub moved: bool,
}

/// Where the interesting things are, in units.
#[derive(Clone, Copy, Default, Debug)]
pub struct Places {
    pub line: Rect,
    pub reply: Rect,
    pub send: Rect,
    pub free: Rect,
    /// Where the next letter of the reply goes.
    pub caret: Rect,
}

fn mark(v: View<()>, name: &str) -> View<()> {
    v.name(name).tip(name).press(())
}

fn mail(o: &Office) -> View<()> {
    let big = Type { size: 14.0, line: 22.0, ..BODY };
    let grey = Color::hex(0xE4E6E9);
    let reply = if o.sent {
        row([t("Sent", STRONG, 0x188038)]).h(96.0).center()
    } else {
        let empty = o.reply.is_empty();
        let text = if empty { "Reply to Maya".to_owned() } else { o.reply.clone() };
        mark(col([words(text, big).ink(Color::hex(if empty { 0x9AA0A6 } else { 0x202124 }))]).h(96.0).pad2(12.0, 14.0).round(12.0).ring(Color::hex(0xC9CDD3)), "reply")
    };
    let send = mark(row([t("Send", STRONG, 0xFFFFFF)]).h(34.0).pad2(0.0, 22.0).center().round(17.0).fill(Color::hex(0x0B57D0)), "send");
    col([
        row([t("Mail", STRONG, 0x202124)]).h(40.0).pad2(0.0, 18.0).center(),
        gap(1.0).full().fill(grey),
        col([
            t("Friday's call", Type { size: 20.0, line: 28.0, ..TITLE }, 0x202124),
            row([
                row([t("M", STRONG, 0xFFFFFF)]).size(32.0, 32.0).center().middle().round(16.0).fill(Color::hex(0x7A6FD0)),
                col([t("Maya Chen", STRONG, 0x202124), t("to me, 9:42", SMALL, 0x80868B)]),
            ])
            .gap(11.0)
            .center()
            .margin(13.0, 0.0, 17.0, 0.0),
            t("Hi Sam,", big, 0x2B2D30),
            words("Something came up on Friday morning. Can we move our call to the afternoon?", big).ink(Color::hex(0x2B2D30)).margin(9.0, 0.0, 9.0, 0.0),
            row([mark(t("Any time after 3 works for me.", big, 0x2B2D30), "line")]),
            t("Maya", big, 0x2B2D30).margin(9.0, 0.0, 26.0, 0.0),
            reply,
            row([if o.sent { gap(34.0) } else { send }]).margin(13.0, 0.0, 0.0, 0.0),
        ])
        .pad4(20.0, 26.0, 22.0, 26.0),
    ])
    .fill(Color::WHITE)
    .round(10.0)
    .clip()
}

fn calendar(o: &Office) -> View<()> {
    const ROW: f32 = 46.0;
    let days = ["Mon 4", "Tue 5", "Wed 6", "Thu 7", "Fri 8"];
    let hours = ["9 AM", "10 AM", "11 AM", "12 PM", "1 PM", "2 PM", "3 PM", "4 PM", "5 PM"];
    let event = |day: usize, hour: usize, long: f32, name: &str, c: u32| {
        col([t(name, SMALL, 0xFFFFFF)])
            .pad2(5.0, 7.0)
            .round(6.0)
            .fill(Color::hex(c))
            .at(Some(hour as f32 * ROW + 2.0), None, None, Some(56.0 + day as f32 * 97.0))
            .size(92.0, long * ROW - 4.0)
    };
    let mut kids: Vec<View<()>> = vec![gap(0.0).size(541.0, ROW * 9.0)];
    for (n, h) in hours.iter().enumerate() {
        kids.push(gap(0.0).h(1.0).fill(Color::hex(0xE8EAED)).at(Some(n as f32 * ROW), Some(0.0), None, Some(52.0)));
        kids.push(row([t(h, SMALL, 0x80868B)]).at(Some(n as f32 * ROW - 2.0), None, None, Some(8.0)));
    }
    for n in 0..5 {
        kids.push(gap(0.0).w(1.0).fill(Color::hex(0xE8EAED)).at(Some(0.0), None, Some(0.0), Some(52.0 + n as f32 * 97.0)));
    }
    kids.extend([
        event(0, 1, 1.0, "Stock check", 0x33805A),
        event(1, 5, 1.0, "Dentist", 0x9A6A1F),
        event(2, 3, 1.0, "Team lunch", 0x33805A),
        event(3, 0, 2.0, "Deliveries", 0x5F6B7A),
        event(4, 4, 1.0, "Bank", 0x5F6B7A),
        event(4, 5, 2.0, "Supplier visit", 0x9A6A1F),
        event(4, if o.moved { 7 } else { 1 }, 1.0, "Call with Maya", 0x3B6FD8),
        mark(gap(0.0).at(Some(7.0 * ROW + 2.0), None, None, Some(444.0)).size(92.0, ROW - 4.0), "free"),
    ]);
    col([
        row([t("Calendar", STRONG, 0x202124), space(), t("January 2027", BODY, 0x5F6368)]).h(40.0).pad2(0.0, 18.0).center(),
        gap(1.0).full().fill(Color::hex(0xE4E6E9)),
        row([gap(52.0)].into_iter().chain(days.iter().map(|d| row([t(d, SMALL, 0x5F6368)]).w(97.0).middle()))).h(34.0).center(),
        pile(kids),
    ])
    .fill(Color::WHITE)
    .round(10.0)
    .clip()
}

/// Lays the desk out for a screen of 1280 x 800 units.
pub fn office(o: &Office) -> (Places, Ui<()>, Canvas) {
    let mut ui: Ui<()> = Ui::new();
    ui.still = true;
    let mut c = Canvas::new(K);
    let p = office_on(&mut ui, &mut c, o);
    (p, ui, c)
}

pub fn office_on(ui: &mut Ui<()>, c: &mut Canvas, o: &Office) -> Places {
    c.clear(K);
    ui.begin(K, 0.0);
    windows(ui, c, vec![(Rect::new(74.0, 132.0, 520.0, 560.0), mail(o)), (Rect::new(660.0, 176.0, 541.0, 489.0), calendar(o))]);
    let typed = ui.lay(t(&o.reply, Type { size: 14.0, line: 22.0, ..BODY }, 0), None, None).w;
    ui.end(c);
    let find = |n: &str| ui.readable().into_iter().find(|r| r.label == n).map(|r| r.area).unwrap_or_default();
    let reply = find("reply");
    let caret = Rect::new(reply.x + 15.0 + typed, reply.y + 13.0, 1.0, 20.0);
    Places { line: find("line"), reply, send: find("send"), free: find("free"), caret }
}
