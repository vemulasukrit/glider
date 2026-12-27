//! Reads the scene language. It never gives up on a picture: a word it does not
//! know is skipped and named once, everything else is still painted.

use crate::math::{V3, linear, v};
use crate::scene::MOST_TEXT;

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Word(String),
    Num(f32),
    Ink(V3),
    Comma,
    /// Letters between quotation marks.
    Text(String),
}

/// One line of the text: its number, how far it is indented, its first word and the rest.
#[derive(Clone, Debug)]
pub struct Row {
    pub no: usize,
    pub indent: usize,
    pub name: String,
    pub rest: Vec<Tok>,
}

/// Cuts the text into rows. SVG blocks come out separately: their text and whether they lie in front.
pub fn rows(text: &str) -> (Vec<Row>, Vec<(String, bool)>) {
    let mut cut = MOST_TEXT.min(text.len());
    while !text.is_char_boundary(cut) {
        cut -= 1;
    }
    let (text, flat) = take_svg(&text[..cut]);
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let indent = line.chars().take_while(|c| c.is_whitespace()).map(|c| if c == '\t' { 2 } else { 1 }).sum();
        let line = line.split("//").next().unwrap_or("");
        for piece in line.split(';') {
            let mut toks = tokens(piece).into_iter();
            // Lists and bold marks in front of the first word mean nothing.
            if let Some(name) = toks.find_map(|t| if let Tok::Word(w) = t { Some(w) } else { None }) {
                out.push(Row { no: i + 1, indent, name, rest: toks.collect() });
            }
        }
    }
    (out, flat)
}

fn take_svg(text: &str) -> (String, Vec<(String, bool)>) {
    let (mut rest, mut out, mut flat) = (text, String::new(), Vec::new());
    while let Some(a) = rest.find("<svg") {
        let Some(b) = rest[a..].find("</svg>").map(|b| a + b + 6) else { break };
        let before = rest[..a].rsplit('\n').take(2).any(|l| l.to_lowercase().contains("front"));
        if flat.len() < 4 {
            flat.push((rest[a..b].to_string(), before));
        }
        out.push_str(&rest[..a]);
        // Keep the line numbers right for the messages.
        out.extend(rest[a..b].chars().filter(|c| *c == '\n'));
        rest = &rest[b..];
    }
    out.push_str(rest);
    (out, flat)
}

fn tokens(line: &str) -> Vec<Tok> {
    let mut out = Vec::new();
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut Vec<Tok>| {
        if !word.is_empty() {
            out.extend(token(word));
            word.clear();
        }
    };
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' | '“' | '”' if chars.as_str().contains(['"', '”']) => {
                flush(&mut word, &mut out);
                out.push(Tok::Text(chars.by_ref().take_while(|c| !matches!(c, '"' | '”')).take(60).collect()));
            }
            ',' => {
                flush(&mut word, &mut out);
                out.push(Tok::Comma);
            }
            '#' => {
                flush(&mut word, &mut out);
                word.push('#');
            }
            c if c.is_alphanumeric() || matches!(c, '.' | '-' | '+' | '%' | '_') => word.push(c),
            '−' => word.push('-'),
            _ => flush(&mut word, &mut out),
        }
    }
    flush(&mut word, &mut out);
    out
}

fn token(w: &str) -> Vec<Tok> {
    if let Some(h) = w.strip_prefix('#') {
        return hex(h).map(Tok::Ink).into_iter().collect();
    }
    if let Some(n) = number(w) {
        return vec![Tok::Num(n)];
    }
    // 1200x800
    if let Some((a, b)) = w.split_once(['x', 'X'])
        && let (Some(a), Some(b)) = (number(a), number(b))
    {
        return vec![Tok::Num(a), Tok::Num(b)];
    }
    let w = w.trim_matches(|c| matches!(c, '-' | '.' | '+' | '%' | '_')).to_lowercase();
    if w.is_empty() { vec![] } else { vec![Tok::Word(w)] }
}

fn number(w: &str) -> Option<f32> {
    let (body, k) = match w.strip_suffix('%') {
        Some(b) => (b, 0.01),
        None => (w.strip_suffix("deg").unwrap_or(w), 1.0),
    };
    if !body.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '.' | '-' | '+')) {
        return None;
    }
    let n: f32 = body.parse().ok()?;
    n.is_finite().then(|| (n * k).clamp(-1e4, 1e4))
}

fn hex(h: &str) -> Option<V3> {
    let d: Vec<u32> = h.chars().map_while(|c| c.to_digit(16)).collect();
    let two = |i: usize| (d[i] * 16 + d[i + 1]) as f32 / 255.0;
    let one = |i: usize| d[i] as f32 / 15.0;
    match d.len() {
        6.. => Some(linear(v(two(0), two(2), two(4)))),
        3..=5 => Some(linear(v(one(0), one(1), one(2)))),
        _ => None,
    }
}

/// Plain colour names, as a painter would mix them.
pub fn named(w: &str) -> Option<V3> {
    let h = match w {
        "black" => "17161a",
        "white" => "f3f1ec",
        "grey" | "gray" => "85858a",
        "silver" => "c2c6cc",
        "red" => "b8281f",
        "crimson" => "8f1526",
        "orange" => "d9731f",
        "amber" => "e09a2c",
        "gold" | "golden" => "cf9f35",
        "yellow" => "e8c33a",
        "cream" => "f0e3c4",
        "ivory" => "efe8d6",
        "beige" => "d6c3a0",
        "tan" => "c29a6b",
        "brown" => "6d4527",
        "chestnut" => "7c3f1f",
        "russet" => "9a4a20",
        "ochre" => "b8842f",
        "rust" => "8f4420",
        "green" => "4b7a35",
        "olive" => "6c6b30",
        "moss" => "5e6e30",
        "teal" => "2d7578",
        "turquoise" => "3aa6a4",
        "blue" => "33609f",
        "navy" => "1f2e4d",
        "sky" => "8fb6d9",
        "indigo" => "38376e",
        "purple" => "644078",
        "violet" => "7d5ba6",
        "lavender" => "a99bc9",
        "magenta" => "a83273",
        "pink" => "dd9aa4",
        "rose" => "c56b74",
        "salmon" => "db8a70",
        "peach" => "eab592",
        "copper" => "b06a3f",
        "bronze" => "8a6a3c",
        "brass" => "b5934a",
        "steel" => "8a929b",
        "iron" => "45464b",
        "charcoal" => "2f3035",
        "slate" => "5a6570",
        "sand" => "d8bf94",
        _ => return None,
    };
    hex(h)
}

/// The words of one row, sorted: numbers without a name, named numbers, colours.
#[derive(Clone, Debug, Default)]
pub struct Args {
    /// Numbers without a name, cut at the commas.
    pub points: Vec<Vec<f32>>,
    pub keys: Vec<Key>,
    pub inks: Vec<V3>,
    pub strange: Vec<String>,
    pub text: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Key {
    pub name: &'static str,
    pub nums: Vec<f32>,
    pub ink: Option<V3>,
    /// The axis word after `axis`: 0, 1, 2.
    pub axis: Option<usize>,
}

/// How many numbers a key takes. `INK`: it takes a colour of its own. `AXIS`: x, y or z.
pub type Known = [(&'static str, usize)];
pub const INK: usize = 100;
pub const AXIS: usize = 200;

fn other_name(w: &str) -> &str {
    match w {
        "radius" | "radii" => "r",
        "position" | "pos" | "center" | "centre" => "at",
        "rotate" | "yaw" | "heading" => "turn",
        "pitch" => "tilt",
        "lean" => "roll",
        "scale" => "size",
        "width" => "w",
        "length" | "hair" => "long",
        "opacity" => "alpha",
        "mirrored" | "both" | "symmetric" => "mirror",
        "smooth" | "melt" => "blend",
        "repeat" => "times",
        "direction" | "dir" | "flow" => "comb",
        "roughness" | "rough" => "rough",
        "shiny" | "polish" => "gloss",
        "strong" | "amount" => "strength",
        "thickness" => "thick",
        "shut" => "closed",
        w => w,
    }
}

/// Words that help to read a line but say nothing.
const FILLER: [&str; 14] = ["color", "colour", "the", "a", "an", "of", "to", "with", "and", "in", "is", "on", "degrees", "count"];

impl Row {
    /// The word right after one of `keys`, if it is no key itself.
    pub fn word_after(&self, keys: &[&str], known: &Known) -> Option<&str> {
        self.rest.windows(2).find_map(|w| match (&w[0], &w[1]) {
            (Tok::Word(a), Tok::Word(b)) if keys.contains(&a.as_str()) && !known.iter().any(|k| k.0 == b) => Some(b.as_str()),
            _ => None,
        })
    }
}

pub fn args(rest: &[Tok], known: &Known) -> Args {
    let mut a = Args { points: vec![vec![]], ..Args::default() };
    // The key that still waits for numbers, and how many.
    let mut open: Option<usize> = None;
    for t in rest {
        match t {
            Tok::Num(n) => match open {
                Some(left) if left > 0 => {
                    if let Some(k) = a.keys.last_mut() {
                        k.nums.push(*n);
                    }
                    open = Some(left - 1);
                }
                _ => {
                    if let Some(p) = a.points.last_mut() {
                        p.push(*n);
                    }
                }
            },
            Tok::Comma => {
                let inside = matches!((open, a.keys.last()), (Some(left), Some(k)) if left > 0 && !k.nums.is_empty());
                if !inside {
                    open = None;
                    if a.points.last().is_some_and(|p| !p.is_empty()) {
                        a.points.push(vec![]);
                    }
                }
            }
            Tok::Ink(c) => a.ink(*c, known),
            Tok::Text(t) => a.text = Some(t.clone()),
            Tok::Word(w) => word(&mut a, w, known, &mut open),
        }
    }
    a.points.retain(|p| !p.is_empty());
    a
}

fn word(a: &mut Args, w: &str, known: &Known, open: &mut Option<usize>) {
    if let Some(k) = a.keys.last_mut()
        && k.name == "axis"
        && k.nums.is_empty()
        && k.axis.is_none()
        && let Some(i) = ["x", "y", "z"].iter().position(|x| *x == w)
    {
        k.axis = Some(i);
        return;
    }
    let find = |w: &str| known.iter().find(|k| k.0 == w);
    let w = if find(w).is_some() { w } else { other_name(w) };
    // `r0.5` was meant as `r 0.5`
    let split = w.find(|c: char| c.is_ascii_digit() || c == '.' || c == '-').and_then(|i| Some((find(other_name(&w[..i]))?, number(&w[i..])?)));
    if let Some((name, takes)) = find(w) {
        a.keys.push(Key { name, nums: vec![], ink: None, axis: None });
        *open = Some(match *takes {
            AXIS => 3,
            n => n % INK,
        });
    } else if let Some((key, n)) = split {
        a.keys.push(Key { name: key.0, nums: vec![n], ink: None, axis: None });
        *open = Some((key.1 % INK).saturating_sub(1));
    } else if let Some(c) = named(w) {
        a.ink(c, known);
    } else if !FILLER.contains(&w) {
        a.strange.push(w.chars().take(24).collect());
    }
}

impl Args {
    fn ink(&mut self, c: V3, known: &Known) {
        match self.keys.last_mut() {
            Some(k) if k.ink.is_none() && known.iter().any(|q| q.0 == k.name && q.1 >= INK && q.1 < AXIS) => k.ink = Some(c),
            _ => self.inks.push(c),
        }
    }
    pub fn key(&self, name: &str) -> Option<&Key> {
        self.keys.iter().rev().find(|k| k.name == name)
    }
    pub fn has(&self, name: &str) -> bool {
        self.key(name).is_some()
    }
    pub fn num(&self, name: &str) -> Option<f32> {
        self.key(name)?.nums.first().copied()
    }
    pub fn or(&self, name: &str, other: f32) -> f32 {
        self.num(name).unwrap_or(other)
    }
    /// A key's number, or `named` if the key stands alone, or `none` if it is not there.
    pub fn flag(&self, name: &str, named: f32, none: f32) -> f32 {
        self.key(name).map_or(none, |k| k.nums.first().copied().unwrap_or(named))
    }
    pub fn v3(&self, name: &str) -> Option<V3> {
        let n = &self.key(name)?.nums;
        (n.len() >= 3).then(|| v(n[0], n[1], n[2]))
    }
    pub fn key_ink(&self, name: &str) -> Option<V3> {
        self.key(name)?.ink
    }
    /// All numbers without a name, commas forgotten.
    pub fn all(&self) -> Vec<f32> {
        self.points.iter().flatten().copied().collect()
    }
    /// Numbers of a shape, also when the model wrote `at 0 1 0 r 2`.
    pub fn shape(&self) -> Vec<f32> {
        let mut n: Vec<f32> = self.key("at").map(|k| k.nums.clone()).unwrap_or_default();
        n.extend(self.all());
        for k in ["r", "size"] {
            n.extend(self.key(k).map(|k| k.nums.clone()).unwrap_or_default());
        }
        n
    }
    /// Points of `n` numbers. Commas decide; without commas the numbers are counted off.
    pub fn list(&self, n: usize) -> Vec<Vec<f32>> {
        if self.points.len() > 1 {
            return self.points.clone();
        }
        let all = self.all();
        let n = if all.len() % n != 0 && n > 1 && all.len() % (n - 1) == 0 { n - 1 } else { n };
        all.chunks(n).map(<[f32]>::to_vec).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_find_their_names() {
        let (r, _) = rows("line #ff0000 w .02 1 2 3, 4 5 6 mirror wobble");
        let a = args(&r[0].rest, &[("w", 1), ("mirror", 0)]);
        assert_eq!(a.points, vec![vec![1.0, 2.0, 3.0], vec![4.0, 5.0, 6.0]]);
        assert_eq!(a.num("w"), Some(0.02));
        assert_eq!(a.inks, vec![v(1.0, 0.0, 0.0)]);
        assert!(a.has("mirror"));
        assert_eq!(a.strange, vec!["wobble"]);
    }

    #[test]
    fn a_flat_layer_is_taken_out() {
        let (r, f) = rows("time dawn\nsvg front <svg><rect/>\n</svg>\nfog .3");
        assert_eq!(f, vec![("<svg><rect/>\n</svg>".to_string(), true)]);
        assert_eq!(r.last().unwrap().no, 4);
    }
}
