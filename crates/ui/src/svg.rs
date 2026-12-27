//! Our own SVG icons. Each one is turned into pen strokes once, then drawn by
//! the shader at any size, any thickness, and even stroke by stroke.

use std::sync::OnceLock;

use usvg::tiny_skia_path::{PathSegment, Point, Transform};

#[derive(Clone, Debug, Default)]
pub struct Icon {
    /// `[x, y, half width, pen down]` on a 24 by 24 grid.
    pub ink: Vec<[f32; 4]>,
    pub fills: Vec<Vec<[f32; 2]>>,
    length: f32,
}

impl Icon {
    pub fn parse(svg: &str) -> Icon {
        let opt = usvg::Options::default();
        let tree = usvg::Tree::from_str(svg, &opt, &usvg::Resolvers::default()).expect("built-in icon is valid SVG");
        let mut icon = Icon::default();
        walk(tree.root(), &mut icon);
        icon.length = icon.ink.windows(2).filter(|w| w[1][3] > 0.5).map(|w| dist(w[0], w[1])).sum();
        icon
    }

    /// The first `progress` of the drawing, placed on screen.
    pub fn partial(&self, progress: f32, x: f32, y: f32, f: f32, weight: f32) -> Vec<[f32; 4]> {
        let place = |p: &[f32; 4]| [x + p[0] * f, y + p[1] * f, p[2] * f * weight, p[3]];
        if progress >= 0.999 {
            return self.ink.iter().map(place).collect();
        }
        let mut left = self.length * progress.max(0.0);
        let mut out: Vec<[f32; 4]> = Vec::with_capacity(self.ink.len());
        for (n, p) in self.ink.iter().enumerate() {
            if n == 0 || p[3] < 0.5 {
                out.push(place(p));
                continue;
            }
            let a = self.ink[n - 1];
            let d = dist(a, *p);
            if d >= left {
                let t = if d > 0.0 { left / d } else { 0.0 };
                let mut q = *p;
                q[0] = a[0] + (p[0] - a[0]) * t;
                q[1] = a[1] + (p[1] - a[1]) * t;
                out.push(place(&q));
                break;
            }
            left -= d;
            out.push(place(p));
        }
        out
    }
}

fn dist(a: [f32; 4], b: [f32; 4]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

fn walk(group: &usvg::Group, icon: &mut Icon) {
    for node in group.children() {
        match node {
            usvg::Node::Group(g) => walk(g, icon),
            usvg::Node::Path(p) => {
                let lines = flatten(p.data(), p.abs_transform());
                if let Some(s) = p.stroke() {
                    let half = s.width().get() * 0.5;
                    for line in &lines {
                        for (n, q) in line.iter().enumerate() {
                            icon.ink.push([q[0], q[1], half, if n == 0 { 0.0 } else { 1.0 }]);
                        }
                    }
                }
                if p.fill().is_some() {
                    icon.fills.extend(lines.into_iter().filter(|l| l.len() > 2));
                }
            }
            _ => {}
        }
    }
}

/// Curves become short straight pieces, few enough to stay cheap and enough to look round.
pub fn flatten(path: &usvg::tiny_skia_path::Path, ts: Transform) -> Vec<Vec<[f32; 2]>> {
    let mut out: Vec<Vec<[f32; 2]>> = Vec::new();
    let mut cur: Vec<[f32; 2]> = Vec::new();
    let map = |p: Point| {
        let mut q = p;
        ts.map_point(&mut q);
        [q.x, q.y]
    };
    let mut start = [0.0; 2];
    for seg in path.segments() {
        match seg {
            PathSegment::MoveTo(p) => {
                if cur.len() > 1 {
                    out.push(std::mem::take(&mut cur));
                }
                cur.clear();
                start = map(p);
                cur.push(start);
            }
            PathSegment::LineTo(p) => cur.push(map(p)),
            PathSegment::QuadTo(c, p) => {
                let (a, c, p) = (*cur.last().unwrap(), map(c), map(p));
                let n = pieces(&[a, c, p]);
                for s in 1..=n {
                    let t = s as f32 / n as f32;
                    let u = 1.0 - t;
                    cur.push(std::array::from_fn(|i| u * u * a[i] + 2.0 * u * t * c[i] + t * t * p[i]));
                }
            }
            PathSegment::CubicTo(c1, c2, p) => {
                let (a, c1, c2, p) = (*cur.last().unwrap(), map(c1), map(c2), map(p));
                let n = pieces(&[a, c1, c2, p]);
                for s in 1..=n {
                    let t = s as f32 / n as f32;
                    let u = 1.0 - t;
                    cur.push(std::array::from_fn(|i| {
                        u * u * u * a[i] + 3.0 * u * u * t * c1[i] + 3.0 * u * t * t * c2[i] + t * t * t * p[i]
                    }));
                }
            }
            PathSegment::Close => {
                if cur.last() != Some(&start) {
                    cur.push(start);
                }
            }
        }
    }
    if cur.len() > 1 {
        out.push(cur);
    }
    out
}

fn pieces(p: &[[f32; 2]]) -> usize {
    let len: f32 = p.windows(2).map(|w| ((w[0][0] - w[1][0]).powi(2) + (w[0][1] - w[1][1]).powi(2)).sqrt()).sum();
    ((len * 1.5).ceil() as usize).clamp(3, 12)
}

macro_rules! icons {
    ($($name:ident = $file:literal),* $(,)?) => {
        /// Every icon Glider uses. The drawings are in `assets/icons`.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        #[allow(missing_docs)]
        pub enum Pic { $($name),* }

        impl Pic {
            pub const ALL: &'static [Pic] = &[$(Pic::$name),*];
            pub fn get(self) -> &'static Icon {
                static SET: OnceLock<Vec<Icon>> = OnceLock::new();
                let set = SET.get_or_init(|| vec![
                    $(Icon::parse(include_str!(concat!("../assets/icons/", $file, ".svg")))),*
                ]);
                &set[self as usize]
            }
        }
    };
}

icons! {
    Mic = "mic", MicOff = "mic-off", Stop = "stop", Send = "send", Close = "close", Check = "check",
    Tune = "tune", Keys = "keys", Bolt = "bolt", Pointer = "pointer", Eye = "eye", Brain = "brain",
    Coin = "coin", Shield = "shield", Clock = "clock", Down = "down", Up = "up", Left = "left", Right = "right", Plus = "plus",
    Bin = "bin", Path = "path", Globe = "globe", Terminal = "terminal", Folder = "folder", Hand = "hand",
    Ask = "ask", Warn = "warn", Sound = "sound", Plug = "plug", Bubble = "bubble", Pause = "pause",
    Play = "play", Lock = "lock", Minus = "minus", Pen = "pen", Memory = "memory", Refresh = "refresh",
    File = "file", Copy = "copy", Search = "search", Window = "window",
    Mail = "mail", Chat = "chat", Code = "code", Branch = "branch", Layers = "layers", Panel = "panel",
    Side = "side", List = "list", Helpers = "helpers", Flag = "flag", Diff = "diff", Calendar = "calendar",
}
