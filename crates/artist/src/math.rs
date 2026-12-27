//! Small number tools: places in space, turning, colours, noise and dice.

use std::ops::{Add, AddAssign, Div, Mul, Neg, Sub};

/// A place, a direction or a colour (red, green, blue in linear light).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct V3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

pub const fn v(x: f32, y: f32, z: f32) -> V3 {
    V3 { x, y, z }
}

impl Add for V3 {
    type Output = V3;
    fn add(self, o: V3) -> V3 {
        v(self.x + o.x, self.y + o.y, self.z + o.z)
    }
}
impl AddAssign for V3 {
    fn add_assign(&mut self, o: V3) {
        *self = *self + o;
    }
}
impl Sub for V3 {
    type Output = V3;
    fn sub(self, o: V3) -> V3 {
        v(self.x - o.x, self.y - o.y, self.z - o.z)
    }
}
impl Neg for V3 {
    type Output = V3;
    fn neg(self) -> V3 {
        v(-self.x, -self.y, -self.z)
    }
}
impl Mul<f32> for V3 {
    type Output = V3;
    fn mul(self, k: f32) -> V3 {
        v(self.x * k, self.y * k, self.z * k)
    }
}
/// Colour times colour.
impl Mul<V3> for V3 {
    type Output = V3;
    fn mul(self, o: V3) -> V3 {
        v(self.x * o.x, self.y * o.y, self.z * o.z)
    }
}
impl Div<f32> for V3 {
    type Output = V3;
    fn div(self, k: f32) -> V3 {
        self * (1.0 / k)
    }
}

impl V3 {
    pub fn dot(self, o: V3) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }
    pub fn cross(self, o: V3) -> V3 {
        v(self.y * o.z - self.z * o.y, self.z * o.x - self.x * o.z, self.x * o.y - self.y * o.x)
    }
    pub fn len(self) -> f32 {
        self.dot(self).sqrt()
    }
    pub fn unit(self) -> V3 {
        self / (self.len() + 1e-9)
    }
    pub fn mix(self, o: V3, t: f32) -> V3 {
        self + (o - self) * t
    }
    pub fn grey(self) -> f32 {
        self.x * 0.3 + self.y * 0.59 + self.z * 0.11
    }
    /// The part of this direction that lies in the surface with normal `n`.
    pub fn along(self, n: V3) -> V3 {
        self - n * self.dot(n)
    }
    pub fn abs(self) -> V3 {
        v(self.x.abs(), self.y.abs(), self.z.abs())
    }
    pub fn max(self, o: V3) -> V3 {
        v(self.x.max(o.x), self.y.max(o.y), self.z.max(o.z))
    }
    pub fn min(self, o: V3) -> V3 {
        v(self.x.min(o.x), self.y.min(o.y), self.z.min(o.z))
    }
    pub fn most(self) -> f32 {
        self.x.max(self.y).max(self.z)
    }
    pub fn each(self, f: impl Fn(f32) -> f32) -> V3 {
        v(f(self.x), f(self.y), f(self.z))
    }
    /// Any direction at a right angle to this one.
    pub fn side(self) -> V3 {
        let o = if self.y.abs() < 0.9 { v(0.0, 1.0, 0.0) } else { v(1.0, 0.0, 0.0) };
        self.cross(o).unit()
    }
}

pub fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// 0 at `a`, 1 at `b`, soft at both ends. `a` may be larger than `b`.
pub fn step(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a + 1e-9 * (if b >= a { 1.0 } else { -1.0 }))).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Three rows: a turn in space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turn(pub V3, pub V3, pub V3);

impl Turn {
    pub const NONE: Turn = Turn(v(1.0, 0.0, 0.0), v(0.0, 1.0, 0.0), v(0.0, 0.0, 1.0));

    /// Degrees. `turn`: to the viewer's right, `tilt`: nod down, `roll`: lean to the right.
    pub fn new(turn: f32, tilt: f32, roll: f32) -> Turn {
        let (s, c) = turn.to_radians().sin_cos();
        let y = Turn(v(c, 0.0, s), v(0.0, 1.0, 0.0), v(-s, 0.0, c));
        let (s, c) = tilt.to_radians().sin_cos();
        let x = Turn(v(1.0, 0.0, 0.0), v(0.0, c, -s), v(0.0, s, c));
        let (s, c) = roll.to_radians().sin_cos();
        let z = Turn(v(c, s, 0.0), v(-s, c, 0.0), v(0.0, 0.0, 1.0));
        y.then_after(x).then_after(z)
    }
    pub fn on(&self, p: V3) -> V3 {
        v(self.0.dot(p), self.1.dot(p), self.2.dot(p))
    }
    /// The other way round.
    pub fn back(&self, p: V3) -> V3 {
        self.0 * p.x + self.1 * p.y + self.2 * p.z
    }
    /// First `o`, then this.
    pub fn then_after(&self, o: Turn) -> Turn {
        let col = |i: usize| {
            let e = [v(1.0, 0.0, 0.0), v(0.0, 1.0, 0.0), v(0.0, 0.0, 1.0)][i];
            self.on(o.on(e))
        };
        let (a, b, c) = (col(0), col(1), col(2));
        Turn(v(a.x, b.x, c.x), v(a.y, b.y, c.y), v(a.z, b.z, c.z))
    }
}

/// Where a thing stands: mirrored first, then turned, sized and moved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub turn: Turn,
    pub size: f32,
    pub at: V3,
}

impl Place {
    pub const HOME: Place = Place { turn: Turn::NONE, size: 1.0, at: v(0.0, 0.0, 0.0) };

    pub fn out(&self, p: V3) -> V3 {
        self.turn.on(p) * self.size + self.at
    }
    pub fn inward(&self, p: V3) -> V3 {
        self.turn.back(p - self.at) / self.size
    }
    pub fn dir_out(&self, d: V3) -> V3 {
        self.turn.on(d)
    }
    pub fn dir_in(&self, d: V3) -> V3 {
        self.turn.back(d)
    }
    /// A place inside this place.
    pub fn with(&self, o: &Place) -> Place {
        Place { turn: self.turn.then_after(o.turn), size: self.size * o.size, at: self.out(o.at) }
    }
    /// Left and right swapped.
    pub fn mirrored(&self) -> Place {
        self.with(&Place { turn: Turn(v(-1.0, 0.0, 0.0), v(0.0, 1.0, 0.0), v(0.0, 0.0, 1.0)), size: 1.0, at: V3::default() })
    }
}

/// Numbers that look random but are the same every time.
#[derive(Clone)]
pub struct Dice(u64);

impl Dice {
    pub fn new(a: u64, b: u64) -> Dice {
        let mut d = Dice(a.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ b.wrapping_mul(0xD1B5_4A32_D192_ED03) ^ 0x5851_F42D_4C95_7F2D);
        d.bits();
        d
    }
    pub fn bits(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// 0 to 1
    pub fn one(&mut self) -> f32 {
        (self.bits() >> 40) as f32 / (1u64 << 24) as f32
    }
    pub fn from(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.one()
    }
    /// Around 0, mostly within `a`.
    pub fn off(&mut self, a: f32) -> f32 {
        (self.one() + self.one() + self.one() - 1.5) * a * 2.0
    }
    pub fn off3(&mut self, a: f32) -> V3 {
        v(self.off(a), self.off(a), self.off(a))
    }
    pub fn pick<T: Copy>(&mut self, list: &[T]) -> T {
        list[(self.one() * list.len() as f32) as usize % list.len()]
    }
}

fn hash(x: i32, y: i32, z: i32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x8DA6_B343) ^ (y as u32).wrapping_mul(0xD816_3841) ^ (z as u32).wrapping_mul(0xCB1A_B31F);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    h ^ (h >> 15)
}

fn corner(x: i32, y: i32, z: i32) -> f32 {
    (hash(x, y, z) >> 8) as f32 * (1.0 / 16_777_216.0)
}

/// Soft random hills between 0 and 1.
pub fn noise(p: V3) -> f32 {
    let (fx, fy, fz) = (p.x.floor(), p.y.floor(), p.z.floor());
    let (x, y, z) = (fx as i32, fy as i32, fz as i32);
    let s = |t: f32| t * t * (3.0 - 2.0 * t);
    let (u, w, t) = (s(p.x - fx), s(p.y - fy), s(p.z - fz));
    let (x1, y1, z1) = (x.wrapping_add(1), y.wrapping_add(1), z.wrapping_add(1));
    let a = mix(mix(corner(x, y, z), corner(x1, y, z), u), mix(corner(x, y1, z), corner(x1, y1, z), u), w);
    let b = mix(mix(corner(x, y, z1), corner(x1, y, z1), u), mix(corner(x, y1, z1), corner(x1, y1, z1), u), w);
    mix(a, b, t)
}

/// Noise of several sizes on top of each other, 0 to 1, mostly near the middle.
pub fn fbm(p: V3, octaves: u32) -> f32 {
    let (mut s, mut a, mut t, mut q) = (0.0, 0.5, 0.0, p);
    for _ in 0..octaves {
        s += a * noise(q);
        t += a;
        a *= 0.5;
        q = q * 2.03 + v(17.1, 5.3, 9.7);
    }
    s / t
}

/// Cells like stones or scales: distance to the nearest and second-nearest middle, and the cell's number.
pub fn cells(p: V3) -> (f32, f32, f32) {
    let (x, y, z) = (p.x.floor() as i32, p.y.floor() as i32, p.z.floor() as i32);
    let (mut a, mut b, mut id) = (9.0f32, 9.0f32, 0.0);
    for i in -1..=1 {
        for j in -1..=1 {
            for k in -1..=1 {
                let (cx, cy, cz) = (x.wrapping_add(i), y.wrapping_add(j), z.wrapping_add(k));
                let h = hash(cx, cy, cz);
                let m = v(cx as f32, cy as f32, cz as f32) + v((h & 1023) as f32, ((h >> 10) & 1023) as f32, ((h >> 20) & 1023) as f32) / 1023.0;
                let d = (p - m).dot(p - m);
                if d < a {
                    (b, a, id) = (a, d, corner(cz, cx, cy));
                } else if d < b {
                    b = d;
                }
            }
        }
    }
    (a.sqrt(), b.sqrt(), id)
}

/// Screen colour to linear light.
pub fn linear(c: V3) -> V3 {
    c.each(|x| x.max(0.0).powf(2.2))
}

/// Where the bright end of the tone curve begins to bend.
pub const SHOULDER: f32 = 0.70;

/// Linear light to screen colour, bright light rolls off softly as on film.
pub fn tone(c: V3) -> V3 {
    c.each(|x| {
        let x = x.max(0.0);
        let y = x / (1.0 + x * 0.30) * 1.13;
        // The brightest quarter bends over gently, so white snow keeps its warm and cold.
        let y = if y > SHOULDER { SHOULDER + (1.0 - SHOULDER) * ((y - SHOULDER) / (1.0 - SHOULDER)).tanh() } else { y };
        y.powf(1.0 / 2.2)
    })
}

/// More (above 1) or less (below 1) colourful.
pub fn vivid(c: V3, k: f32) -> V3 {
    let g = c.grey();
    (v(g, g, g) + (c - v(g, g, g)) * k).max(V3::default())
}
