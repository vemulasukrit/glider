//! Words. Glider ships its own font (Inter) and only opens the PC's fonts when
//! it meets a script Inter doesn't have, such as Hindi, Telugu or emoji.

use std::collections::HashMap;
use std::rc::Rc;

use cosmic_text::{
    Attrs, Buffer, CacheKey, CacheKeyFlags, Cursor, Ellipsize, EllipsizeHeightLimit, Family, FeatureTag, FontFeatures,
    FontSystem, Metrics, Shaping, SwashCache, SwashContent, Weight, Wrap, fontdb,
};

const LATIN: &[u8] = include_bytes!("../assets/fonts/Inter-Latin.ttf");
const LATIN_EXT: &[u8] = include_bytes!("../assets/fonts/Inter-LatinExt.ttf");
const MONO: &[u8] = include_bytes!("../assets/fonts/Mono-Regular.ttf");
const MONO_BOLD: &[u8] = include_bytes!("../assets/fonts/Mono-Medium.ttf");

/// The glyph sheet is a square this many pixels wide.
pub const SHEET: u32 = 1024;
pub const PICTURES: u32 = 512;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Type {
    pub size: f32,
    pub line: f32,
    pub weight: u16,
    pub track: f32,
    pub mono: bool,
    /// Every digit equally wide, so running counters don't wobble.
    pub even: bool,
}

/// How one part of a text differs from the rest of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Mark {
    /// Byte positions in the text.
    pub from: usize,
    pub to: usize,
    pub bold: bool,
    pub italic: bool,
    pub mono: bool,
    /// 0 = the text's own colour, otherwise the colour with this number.
    pub tone: u8,
    /// 0 = not a link, otherwise the link's number.
    pub link: u16,
}

#[derive(Clone, Copy, Debug)]
pub struct Glyph {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub u: f32,
    pub v: f32,
    pub colour: bool,
    pub tone: u8,
    /// Which word of the text this letter belongs to, counted from 0.
    pub word: u16,
}

/// Where a marked part ended up, in screen pixels. A part that wraps has several.
#[derive(Clone, Copy, Debug)]
pub struct MarkBox {
    pub mark: u16,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// Words laid out at an exact screen scale, ready to draw.
#[derive(Debug)]
pub struct Shaped {
    pub glyphs: Vec<Glyph>,
    /// Boxes of code and links, for backgrounds and clicks.
    pub boxes: Vec<MarkBox>,
    /// Size in screen pixels.
    pub w: f32,
    pub h: f32,
    pub lines: usize,
    /// Some words did not fit and were replaced by "…".
    pub cut: bool,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    text: String,
    marks: Vec<Mark>,
    size: u32,
    line: u32,
    weight: u16,
    track: u32,
    flags: u8,
    width: u32,
    max_lines: u16,
}

/// Where lines may break.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    /// Between words, and inside a word only when it is longer than the line.
    Wrap,
    /// Only between words. Used to find out how narrow a text can get.
    Words,
}

pub struct Upload {
    pub colour: bool,
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub data: Vec<u8>,
}

/// Knows which word every letter belongs to, so words can arrive one by one.
struct WordCount(Vec<(u16, Vec<usize>)>);

impl WordCount {
    fn new(b: &Buffer) -> WordCount {
        let mut before = 0u16;
        WordCount(
            b.lines
                .iter()
                .map(|l| {
                    let t = l.text();
                    let starts: Vec<usize> = t
                        .char_indices()
                        .filter(|(n, c)| !c.is_whitespace() && t[..*n].chars().next_back().is_none_or(char::is_whitespace))
                        .map(|(n, _)| n)
                        .collect();
                    let first = before;
                    before = before.saturating_add(starts.len() as u16);
                    (first, starts)
                })
                .collect(),
        )
    }

    fn at(&self, line: usize, byte: usize) -> u16 {
        self.0.get(line).map_or(0, |(first, starts)| {
            let n = starts.partition_point(|s| *s <= byte);
            first.saturating_add(n.saturating_sub(1) as u16)
        })
    }
}

#[derive(Clone, Copy)]
struct Slot {
    u: f32,
    v: f32,
    w: f32,
    h: f32,
    left: f32,
    top: f32,
    colour: bool,
}

#[derive(Default)]
struct Shelf {
    x: u32,
    y: u32,
    row: u32,
}

impl Shelf {
    fn place(&mut self, w: u32, h: u32, side: u32) -> Option<(u32, u32)> {
        if self.x + w + 1 > side {
            self.x = 0;
            self.y += self.row + 1;
            self.row = 0;
        }
        if self.y + h + 1 > side || w + 1 > side {
            return None;
        }
        let at = (self.x, self.y);
        self.x += w + 1;
        self.row = self.row.max(h);
        Some(at)
    }
}

const WINDOWS_FACE: &str = "Segoe UI Variable";

fn fonts_folder() -> String {
    std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into()) + "\\Fonts\\"
}

pub struct Fonts {
    face: &'static str,
    sys: FontSystem,
    swash: SwashCache,
    shaped: HashMap<Key, (Rc<Shaped>, u64)>,
    slots: HashMap<CacheKey, Option<Slot>>,
    sheet: Shelf,
    pictures: Shelf,
    pub uploads: Vec<Upload>,
    system_fonts: bool,
    frame: u64,
    /// Goes up when the glyph sheet is started afresh; anything holding old glyphs must reshape.
    pub generation: u32,
}

impl Default for Fonts {
    fn default() -> Self {
        Self::new()
    }
}

impl Fonts {
    pub fn new() -> Fonts {
        let mut db = fontdb::Database::new();
        db.load_font_data(LATIN.to_vec());
        db.load_font_data(LATIN_EXT.to_vec());
        db.load_font_data(MONO.to_vec());
        db.load_font_data(MONO_BOLD.to_vec());
        // Windows 11 has the font its own apps are set in. Older ones get ours.
        let _ = db.load_font_file(fonts_folder() + "SegUIVar.ttf");
        let face = if db.faces().any(|f| f.families.iter().any(|(n, _)| n == WINDOWS_FACE)) { WINDOWS_FACE } else { "Inter" };
        db.set_sans_serif_family(face);
        Fonts {
            face,
            sys: FontSystem::new_with_locale_and_db("en-US".into(), db),
            swash: SwashCache::new(),
            shaped: HashMap::new(),
            slots: HashMap::new(),
            sheet: Shelf::default(),
            pictures: Shelf::default(),
            uploads: Vec::new(),
            system_fonts: false,
            frame: 0,
            generation: 0,
        }
    }

    fn open_system_fonts(&mut self) {
        self.system_fonts = true;
        let dir = fonts_folder();
        let db = self.sys.db_mut();
        for f in [
            "segoeui.ttf", "segoeuib.ttf", "seguisb.ttf", "seguisym.ttf", "seguiemj.ttf", "Nirmala.ttc", "Nirmala.ttf",
            "msyh.ttc", "YuGothR.ttc", "malgun.ttf", "LeelawUI.ttf", "ebrima.ttf", "gadugi.ttf",
        ] {
            let _ = db.load_font_file(format!("{dir}{f}"));
        }
        self.shaped.clear();
    }

    fn needs_system_fonts(text: &str) -> bool {
        text.chars().any(|c| {
            let u = c as u32;
            !(u < 0x0250 || (0x1E00..0x1F00).contains(&u) || (0x2000..0x2070).contains(&u) || (0x20A0..0x20C1).contains(&u))
        })
    }

    /// Call once per frame, so words that are no longer shown can be forgotten.
    pub fn begin_frame(&mut self) {
        self.frame += 1;
        if self.shaped.len() > 1500 {
            let old = self.frame.saturating_sub(90);
            self.shaped.retain(|_, v| v.1 > old);
        }
    }

    fn attrs(face: &'static str, t: Type, m: Mark, scale: f32, n: usize) -> Attrs<'static> {
        let mono = t.mono || m.mono;
        let bold = if m.bold { t.weight + 150 } else { t.weight };
        let mut a = Attrs::new()
            .family(Family::Name(if mono { "Glider Mono" } else { face }))
            .weight(Weight(if !mono { bold } else if m.bold { 500 } else { 400 }))
            .letter_spacing(if mono { 0.0 } else { t.track })
            .metadata(n);
        if m.italic {
            a = a.cache_key_flags(CacheKeyFlags::FAKE_ITALIC);
        }
        if m.mono && !t.mono {
            // This code font looks larger than Inter at the same size.
            a = a.metrics(Metrics::new(t.size * 0.93 * scale, t.line * scale));
        }
        if t.even {
            let mut f = FontFeatures::new();
            f.enable(FeatureTag::new(b"tnum"));
            a = a.font_features(f);
        }
        a
    }

    #[allow(clippy::too_many_arguments)]
    fn buffer(&mut self, text: &str, marks: &[Mark], t: Type, scale: f32, width: Option<f32>, lines: u16, fit: Fit) -> Buffer {
        if !self.system_fonts && Self::needs_system_fonts(text) {
            self.open_system_fonts();
        }
        let mut b = Buffer::new(&mut self.sys, Metrics::new(t.size * scale, t.line * scale));
        b.set_wrap(if fit == Fit::Wrap { Wrap::WordOrGlyph } else { Wrap::Word });
        if lines > 0 && width.is_some() {
            b.set_ellipsize(Ellipsize::End(EllipsizeHeightLimit::Lines(lines as usize)));
        }
        b.set_size(width, None);
        let face = self.face;
        let plain = Self::attrs(face, t, Mark::default(), scale, 0);
        if marks.is_empty() {
            b.set_text(text, &plain, Shaping::Advanced, None);
        } else {
            let mut parts: Vec<(&str, Attrs)> = Vec::with_capacity(marks.len() * 2 + 1);
            let mut at = 0;
            for (n, m) in marks.iter().enumerate() {
                let (from, to) = (m.from.max(at).min(text.len()), m.to.min(text.len()));
                if from >= to {
                    continue;
                }
                if from > at {
                    parts.push((&text[at..from], plain.clone()));
                }
                parts.push((&text[from..to], Self::attrs(face, t, *m, scale, n + 1)));
                at = to;
            }
            if at < text.len() {
                parts.push((&text[at..], plain.clone()));
            }
            b.set_rich_text(parts, &plain, Shaping::Advanced, None);
        }
        b.shape_until_scroll(&mut self.sys, false);
        b
    }

    /// Shapes words, or returns them from memory if they were shaped before.
    pub fn shape(&mut self, text: &str, t: Type, scale: f32, width: Option<f32>, max_lines: u16) -> Rc<Shaped> {
        self.shape_marked(text, &[], t, scale, width, max_lines, Fit::Wrap)
    }

    /// The same for text with bold, code, coloured or linked parts.
    #[allow(clippy::too_many_arguments)]
    pub fn shape_marked(
        &mut self,
        text: &str,
        marks: &[Mark],
        t: Type,
        scale: f32,
        width: Option<f32>,
        max_lines: u16,
        fit: Fit,
    ) -> Rc<Shaped> {
        let key = Key {
            text: text.to_owned(),
            marks: marks.to_vec(),
            size: (t.size * scale * 64.0) as u32,
            line: (t.line * scale * 64.0) as u32,
            weight: t.weight,
            track: t.track.to_bits(),
            flags: t.mono as u8 | (t.even as u8) << 1 | ((fit == Fit::Words) as u8) << 2,
            width: width.map_or(u32::MAX, |w| w.max(0.0).round() as u32),
            max_lines,
        };
        let frame = self.frame;
        if let Some(hit) = self.shaped.get_mut(&key) {
            hit.1 = frame;
            return hit.0.clone();
        }
        let b = self.buffer(text, marks, t, scale, width, max_lines, fit);
        let shaped = Rc::new(self.place(&b, marks, max_lines));
        self.shaped.insert(key, (shaped.clone(), frame));
        shaped
    }

    fn place(&mut self, b: &Buffer, marks: &[Mark], max_lines: u16) -> Shaped {
        let mut out = Shaped { glyphs: Vec::new(), boxes: Vec::new(), w: 0.0, h: 0.0, lines: 0, cut: false };
        let mut todo = Vec::new();
        let mut seen = 0;
        let words = WordCount::new(b);
        let mut last_line = usize::MAX;
        for run in b.layout_runs() {
            if max_lines > 0 && out.lines >= max_lines as usize {
                out.cut = true;
                break;
            }
            out.lines += 1;
            out.w = out.w.max(run.line_w);
            out.h = out.h.max(run.line_top + run.line_height);
            // A wrapped line must not begin with the space it was broken at.
            let blank = |g: &cosmic_text::LayoutGlyph| run.text.get(g.start..g.end).is_some_and(|t| t.chars().all(char::is_whitespace));
            let wrapped = last_line == run.line_i;
            last_line = run.line_i;
            let skip = if wrapped { run.glyphs.iter().take_while(|g| blank(g)).count() } else { 0 };
            let shift = if skip > 0 { run.glyphs.get(skip).map_or(0.0, |g| g.x) } else { 0.0 };
            for g in &run.glyphs[skip..] {
                let mark = marks.get(g.metadata.wrapping_sub(1));
                todo.push((g.physical((-shift, run.line_y), 1.0), mark.map_or(0, |m| m.tone), words.at(run.line_i, g.start)));
                seen = seen.max(g.end);
                if !mark.is_some_and(|m| m.mono || m.link > 0) {
                    continue;
                }
                let n = (g.metadata - 1) as u16;
                match out.boxes.last_mut() {
                    Some(l) if l.mark == n && l.y == run.line_top => l.w = (g.x - shift + g.w - l.x).max(l.w),
                    _ => out.boxes.push(MarkBox { mark: n, x: g.x - shift, y: run.line_top, w: g.w, h: run.line_height }),
                }
            }
            if max_lines > 0 && out.lines == max_lines as usize {
                out.cut |= seen < run.text.trim_end().len() || run.line_i + 1 < b.lines.len();
            }
            seen = if run.glyphs.is_empty() { 0 } else { seen };
        }
        for (p, tone, word) in todo {
            if let Some(s) = self.slot(p.cache_key) {
                out.glyphs.push(Glyph {
                    x: p.x as f32 + s.left,
                    y: p.y as f32 - s.top,
                    w: s.w,
                    h: s.h,
                    u: s.u,
                    v: s.v,
                    colour: s.colour,
                    tone,
                    word,
                });
            }
        }
        out
    }

    fn slot(&mut self, key: CacheKey) -> Option<Slot> {
        if let Some(s) = self.slots.get(&key) {
            return *s;
        }
        let made = self.raster(key);
        self.slots.insert(key, made);
        made
    }

    fn raster(&mut self, key: CacheKey) -> Option<Slot> {
        let img = self.swash.get_image_uncached(&mut self.sys, key)?;
        let (w, h) = (img.placement.width, img.placement.height);
        if w == 0 || h == 0 {
            return None;
        }
        let colour = img.content == SwashContent::Color;
        let side = if colour { PICTURES } else { SHEET };
        let shelf = if colour { &mut self.pictures } else { &mut self.sheet };
        let (x, y) = match shelf.place(w, h, side) {
            Some(p) => p,
            None => {
                // The sheet is full: start it again. Rare, and everything reshapes next frame.
                *shelf = Shelf::default();
                self.slots.clear();
                self.shaped.clear();
                self.generation += 1;
                shelf.place(w, h, side)?
            }
        };
        let data = match img.content {
            SwashContent::Mask => img.data,
            SwashContent::SubpixelMask => img.data.chunks_exact(4).map(|c| c[1]).collect(),
            SwashContent::Color => img
                .data
                .chunks_exact(4)
                .flat_map(|c| {
                    let a = c[3] as u32;
                    [(c[0] as u32 * a / 255) as u8, (c[1] as u32 * a / 255) as u8, (c[2] as u32 * a / 255) as u8, c[3]]
                })
                .collect(),
        };
        self.uploads.push(Upload { colour, x, y, w, h, data });
        Some(Slot {
            u: x as f32,
            v: y as f32,
            w: w as f32,
            h: h as f32,
            left: img.placement.left as f32,
            top: img.placement.top as f32,
            colour,
        })
    }

    /// One line of words as an SVG path, starting at 0 on the base line, and its width.
    pub fn outline(&mut self, text: &str, t: Type) -> (String, f32) {
        use cosmic_text::Command as Cmd;
        use std::fmt::Write;
        // Shaped large, so no rounding shows in the curves.
        const BIG: f32 = 200.0;
        let f = t.size / BIG;
        let b = self.buffer(text, &[], Type { size: BIG, line: BIG * 1.4, ..t }, 1.0, None, 1, Fit::Words);
        let mut keys = Vec::new();
        let mut wide = 0.0;
        for run in b.layout_runs() {
            wide = run.line_w * f;
            for g in run.glyphs {
                let p = g.physical((0.0, 0.0), 1.0);
                keys.push((p.cache_key, p.x as f32, p.y as f32));
            }
        }
        let mut d = String::new();
        for (key, x, y) in keys {
            let Some(cmds) = self.swash.get_outline_commands_uncached(&mut self.sys, key) else { continue };
            for c in cmds.iter() {
                let q = |vx: f32, vy: f32| format!("{:.3} {:.3} ", (x + vx) * f, (y - vy) * f);
                let _ = match c {
                    Cmd::MoveTo(a) => write!(d, "M{}", q(a.x, a.y)),
                    Cmd::LineTo(a) => write!(d, "L{}", q(a.x, a.y)),
                    Cmd::QuadTo(a, b) => write!(d, "Q{}{}", q(a.x, a.y), q(b.x, b.y)),
                    Cmd::CurveTo(a, b, c) => write!(d, "C{}{}{}", q(a.x, a.y), q(b.x, b.y), q(c.x, c.y)),
                    Cmd::Close => write!(d, "Z"),
                };
            }
        }
        (d, wide)
    }

    // ---------------------------------------------------------- text boxes

    /// Where the caret stands for a byte position: x, y and line height, in px.
    pub fn caret(&mut self, text: &str, t: Type, scale: f32, width: Option<f32>, at: usize) -> (f32, f32, f32) {
        let b = self.buffer(text, &[], t, scale, width, 0, Fit::Wrap);
        let (line, index) = line_index(text, at);
        let h = t.line * scale;
        let c = Cursor::new(line, index);
        for run in b.layout_runs() {
            if run.line_i == line
                && let Some(x) = run.cursor_position(&c)
            {
                return (x, run.line_top, h);
            }
        }
        (0.0, line as f32 * h, h)
    }

    /// The byte position nearest to a click.
    #[allow(clippy::too_many_arguments)]
    pub fn hit(&mut self, text: &str, marks: &[Mark], t: Type, scale: f32, width: Option<f32>, x: f32, y: f32) -> usize {
        let b = self.buffer(text, marks, t, scale, width, 0, Fit::Wrap);
        match b.hit(x, y.max(0.0)) {
            Some(c) => byte_index(text, c.line, c.index),
            None => text.len(),
        }
    }

    /// Boxes behind selected words, in px.
    #[allow(clippy::too_many_arguments)]
    pub fn selection(
        &mut self,
        text: &str,
        marks: &[Mark],
        t: Type,
        scale: f32,
        width: Option<f32>,
        from: usize,
        to: usize,
    ) -> Vec<[f32; 4]> {
        if from == to {
            return Vec::new();
        }
        let b = self.buffer(text, marks, t, scale, width, 0, Fit::Wrap);
        let (a, z) = (from.min(to), from.max(to));
        let ((l0, i0), (l1, i1)) = (line_index(text, a), line_index(text, z));
        let (c0, c1) = (Cursor::new(l0, i0), Cursor::new(l1, i1));
        let mut out = Vec::new();
        for run in b.layout_runs() {
            for (x, w) in run.highlight(c0, c1) {
                out.push([x, run.line_top, w, run.line_height]);
            }
        }
        out
    }
}

fn line_index(text: &str, at: usize) -> (usize, usize) {
    let at = at.min(text.len());
    let before = &text[..at];
    let line = before.matches('\n').count();
    let start = before.rfind('\n').map_or(0, |p| p + 1);
    (line, at - start)
}

fn byte_index(text: &str, line: usize, index: usize) -> usize {
    let mut start = 0;
    for (n, l) in text.split('\n').enumerate() {
        if n == line {
            return start + index.min(l.len());
        }
        start += l.len() + 1;
    }
    text.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: Type = Type { size: 13.0, line: 18.0, weight: 450, track: 0.0, mono: false, even: false };

    #[test]
    fn shapes_and_remembers() {
        let mut f = Fonts::new();
        let a = f.shape("Listening", T, 1.25, None, 0);
        assert!(a.w > 40.0 && a.lines == 1 && a.glyphs.len() == 9, "{} {} {}", a.w, a.lines, a.glyphs.len());
        assert!(!f.uploads.is_empty());
        let n = f.uploads.len();
        let b = f.shape("Listening", T, 1.25, None, 0);
        assert!(Rc::ptr_eq(&a, &b));
        assert_eq!(n, f.uploads.len());
    }

    #[test]
    fn wraps_and_cuts() {
        let mut f = Fonts::new();
        let long = "Open the budget sheet and add this week's food costs to the right row";
        let a = f.shape(long, T, 1.0, Some(120.0), 0);
        assert!(a.lines > 2 && a.w <= 121.0);
        let b = f.shape(long, T, 1.0, Some(120.0), 2);
        assert!(b.cut && b.lines == 2);
    }

    #[test]
    fn marks_change_only_their_part() {
        let mut f = Fonts::new();
        let text = "Press Save now";
        let marks = [Mark { from: 6, to: 10, bold: true, tone: 2, ..Mark::default() }];
        let a = f.shape_marked(text, &marks, T, 2.0, None, 0, Fit::Wrap);
        let tones: Vec<u8> = a.glyphs.iter().map(|g| g.tone).collect();
        assert_eq!(tones, [0, 0, 0, 0, 0, 2, 2, 2, 2, 0, 0, 0]);
        assert!(a.w > f.shape(text, T, 2.0, None, 0).w);

        let code = [Mark { from: 6, to: 10, mono: true, ..Mark::default() }];
        let b = f.shape_marked(text, &code, T, 2.0, None, 0, Fit::Wrap);
        assert_eq!(b.boxes.len(), 1);
        assert!(b.boxes[0].x > 60.0 && b.boxes[0].w > 40.0);
    }

    #[test]
    fn long_line_ends_in_dots() {
        let mut f = Fonts::new();
        let a = f.shape("Weekly food budget for the kitchen", T, 1.0, Some(90.0), 1);
        assert!(a.cut && a.lines == 1 && a.w <= 90.5, "{} {} {}", a.cut, a.lines, a.w);
        let b = f.shape("Short", T, 1.0, Some(90.0), 1);
        assert!(!b.cut);
    }

    #[test]
    fn heavier_words_are_wider() {
        let mut f = Fonts::new();
        let a = f.shape("Weight", T, 2.0, None, 0).w;
        let b = f.shape("Weight", Type { weight: 750, ..T }, 2.0, None, 0).w;
        assert!(b > a + 1.0, "variable weight has no effect: {a} {b}");
    }

    #[test]
    fn indian_scripts_and_emoji_have_glyphs() {
        let mut f = Fonts::new();
        for s in ["नमस्ते", "నమస్కారం", "🪁", "₹120"] {
            let a = f.shape(s, T, 2.0, None, 0);
            assert!(!a.glyphs.is_empty(), "nothing to draw for {s}");
        }
        assert!(f.uploads.iter().any(|u| u.colour), "emoji should be in colour");
    }

    #[test]
    fn caret_follows_text() {
        let mut f = Fonts::new();
        let s = "ab\ncd";
        let (x0, y0, _) = f.caret(s, T, 1.0, None, 0);
        let (x2, _, _) = f.caret(s, T, 1.0, None, 2);
        let (_, y1, _) = f.caret(s, T, 1.0, None, 4);
        assert!(x0 == 0.0 && x2 > 10.0 && y1 > y0);
        assert_eq!(f.hit(s, &[], T, 1.0, None, 500.0, 2.0), 2);
        assert_eq!(f.hit(s, &[], T, 1.0, None, 500.0, 25.0), 5);
    }
}
