//! The little bit of vector arithmetic that measuring needs.

use std::ops::{Add, Mul, Neg, Sub};

pub use kurbo::Point as P2;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct V3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

pub const fn v3(x: f64, y: f64, z: f64) -> V3 {
    V3 { x, y, z }
}

impl V3 {
    pub fn dot(self, o: V3) -> f64 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }
    pub fn cross(self, o: V3) -> V3 {
        v3(self.y * o.z - self.z * o.y, self.z * o.x - self.x * o.z, self.x * o.y - self.y * o.x)
    }
    pub fn len(self) -> f64 {
        self.dot(self).sqrt()
    }
    /// The same direction with length one. None for a vector that has no direction.
    pub fn unit(self) -> Option<V3> {
        let len = self.len();
        (len > 0.0 && len.is_finite()).then(|| self * (1.0 / len))
    }
    pub fn min(self, o: V3) -> V3 {
        v3(self.x.min(o.x), self.y.min(o.y), self.z.min(o.z))
    }
    pub fn max(self, o: V3) -> V3 {
        v3(self.x.max(o.x), self.y.max(o.y), self.z.max(o.z))
    }
    pub fn to_array(self) -> [f64; 3] {
        [self.x, self.y, self.z]
    }
    /// The biggest of the three numbers, without their signs.
    pub fn reach(self) -> f64 {
        self.x.abs().max(self.y.abs()).max(self.z.abs())
    }
    /// Which axis it follows most: 0 for x, 1 for y, 2 for z.
    pub fn main_axis(self) -> usize {
        let [x, y, z] = self.to_array().map(f64::abs);
        if x >= y && x >= z { 0 } else { 1 + usize::from(z > y) }
    }
}

impl Add for V3 {
    type Output = V3;
    fn add(self, o: V3) -> V3 {
        v3(self.x + o.x, self.y + o.y, self.z + o.z)
    }
}
impl Sub for V3 {
    type Output = V3;
    fn sub(self, o: V3) -> V3 {
        v3(self.x - o.x, self.y - o.y, self.z - o.z)
    }
}
impl Mul<f64> for V3 {
    type Output = V3;
    fn mul(self, k: f64) -> V3 {
        v3(self.x * k, self.y * k, self.z * k)
    }
}
impl Neg for V3 {
    type Output = V3;
    fn neg(self) -> V3 {
        self * -1.0
    }
}

/// A flat view along `axis`: turns points in space into points on paper and back.
#[derive(Clone, Copy, Debug)]
pub struct View {
    pub axis: V3,
    u: V3,
    v: V3,
}

impl View {
    /// `axis` must have length one.
    pub fn along(axis: V3) -> View {
        // Any direction that is clearly not the axis itself will do as a start.
        let other = [v3(0.0, 1.0, 0.0), v3(0.0, 0.0, 1.0), v3(1.0, 0.0, 0.0)][axis.main_axis()];
        let u = other.cross(axis).unit().unwrap_or(v3(1.0, 0.0, 0.0));
        View { axis, u, v: axis.cross(u) }
    }
    pub fn flat(&self, p: V3) -> P2 {
        P2::new(p.dot(self.u), p.dot(self.v))
    }
    pub fn space(&self, p: P2, along: f64) -> V3 {
        self.u * p.x + self.v * p.y + self.axis * along
    }
    /// The same view tilted a little, for fitting.
    pub fn tilted(&self, a: f64, b: f64) -> View {
        View::along((self.axis + self.u * a + self.v * b).unit().unwrap_or(self.axis))
    }
}

/// Points its strongest part to plus, so that the same axis always looks the same.
pub fn upward(axis: V3) -> V3 {
    if axis.to_array()[axis.main_axis()] < 0.0 { -axis } else { axis }
}

/// Distance from a point to the piece of line between `a` and `b`.
pub fn to_segment(p: P2, a: P2, b: P2) -> f64 {
    let ab = b - a;
    let t = if ab.hypot2() > 0.0 { ((p - a).dot(ab) / ab.hypot2()).clamp(0.0, 1.0) } else { 0.0 };
    (p - (a + ab * t)).hypot()
}

/// Solves `m * x = b` by elimination. None if there is no single answer.
pub fn solve<const N: usize>(mut m: [[f64; N]; N], mut b: [f64; N]) -> Option<[f64; N]> {
    for col in 0..N {
        let best = (col..N).max_by(|&i, &j| m[i][col].abs().total_cmp(&m[j][col].abs()))?;
        if m[best][col].abs() < 1e-300 {
            return None;
        }
        m.swap(col, best);
        b.swap(col, best);
        for row in col + 1..N {
            let k = m[row][col] / m[col][col];
            for i in col..N {
                m[row][i] -= k * m[col][i];
            }
            b[row] -= k * b[col];
        }
    }
    let mut x = [0.0; N];
    for row in (0..N).rev() {
        let known: f64 = (row + 1..N).map(|i| m[row][i] * x[i]).sum();
        x[row] = (b[row] - known) / m[row][row];
    }
    x.iter().all(|v| v.is_finite()).then_some(x)
}

/// Puts things that belong together into groups.
pub struct Groups(Vec<u32>);

impl Groups {
    pub fn new(count: usize) -> Groups {
        Groups((0..count as u32).collect())
    }
    pub fn of(&mut self, mut i: u32) -> u32 {
        while self.0[i as usize] != i {
            // Shortens the way for the next one who asks.
            self.0[i as usize] = self.0[self.0[i as usize] as usize];
            i = self.0[i as usize];
        }
        i
    }
    pub fn join(&mut self, a: u32, b: u32) {
        let (a, b) = (self.of(a), self.of(b));
        self.0[a.max(b) as usize] = a.min(b);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn views_go_there_and_back() {
        for axis in [v3(0.0, 0.0, 1.0), v3(-1.0, 0.0, 0.0), v3(0.3, -0.8, 0.2).unit().unwrap()] {
            let view = View::along(axis);
            let p = v3(3.0, -4.0, 5.0);
            assert!((view.space(view.flat(p), p.dot(axis)) - p).len() < 1e-12);
        }
        assert_eq!(upward(v3(0.1, 0.0, -1.0)), v3(-0.1, 0.0, 1.0));
    }

    #[test]
    fn equations_are_solved() {
        let x = solve([[0.0, 2.0], [4.0, 1.0]], [6.0, 11.0]).unwrap();
        assert_eq!(x, [2.0, 3.0]);
        assert!(solve([[1.0, 2.0], [2.0, 4.0]], [1.0, 2.0]).is_none());
    }
}
