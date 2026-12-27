//! The arrow: one small, solid piece of dark glass with three round corners and
//! a shallow notch. It is the sign inside the orb and also Glider's own mouse
//! pointer. Its shape never stretches or bends; it only turns a little.

use glider_ui::{Canvas, Color, Gem};

/// How the arrow is held. `heading` is the direction of the tip in radians
/// (0 = right, clockwise).
#[derive(Clone, Copy, Debug)]
pub struct Pose {
    /// The very tip. That is the spot a pointer points at.
    pub nose: (f32, f32),
    /// Length from tip to tail.
    pub size: f32,
    pub heading: f32,
}

/// Up and to the left, like every mouse pointer.
pub const REST: f32 = -2.356_194_5;

/// Shape for a length of 1, pointing towards +x with the tip at 0. The corners
/// are circles of this radius around the points below.
const ROUND: f32 = 0.168;
const WING: (f32, f32) = (-0.832, 0.340);
/// How deep the hollow between the two back corners is.
const NOTCH: f32 = 0.135;

const GLASS: Color = Color::hex(0x120C09);
const LIGHT: Color = Color::hex(0xF09A75);

type P = [f32; 2];

impl Pose {
    /// Centred on a spot, for the sign in the orb.
    pub fn around(cx: f32, cy: f32, size: f32, heading: f32) -> Pose {
        let back = size * 0.60;
        Pose { nose: (cx + heading.cos() * back, cy + heading.sin() * back), size, heading }
    }

    fn place(&self, along: f32, across: f32) -> P {
        let (sin, cos) = self.heading.sin_cos();
        let (a, b) = (along * self.size, across * self.size);
        [self.nose.0 + a * cos - b * sin, self.nose.1 + a * sin + b * cos]
    }

    /// Middles of the round corners, with the notch as a gentle bend.
    fn corners(&self) -> Vec<P> {
        let mut out = vec![self.place(-ROUND, 0.0), self.place(WING.0, -WING.1)];
        for n in 1..12 {
            let t = n as f32 / 6.0 - 1.0;
            // A shallow hollow that runs smoothly into both corners.
            let deep = (t * std::f32::consts::FRAC_PI_2).cos().powi(2);
            out.push(self.place(WING.0 + NOTCH * deep, t * WING.1));
        }
        out.push(self.place(WING.0, WING.1));
        out
    }

    /// For the arrow in the orb: the middles of its corners, how round they are, and half its width.
    pub fn shape(&self) -> (Vec<P>, f32, f32) {
        (self.corners(), ROUND * self.size, 0.27 * self.size)
    }

    /// The pointer: solid, with a thin pale edge and a shadow, so it can be seen
    /// on white pages and on black ones.
    pub fn draw_pointer(&self, c: &mut Canvas, height: f32) {
        let g = Gem {
            body: GLASS,
            light: LIGHT.a(0.70),
            outline: 0.92,
            shadow: (2.6 + height * 4.5, 0.42 - height * 0.12, 1.6 + height * 4.5),
        };
        c.gem(&self.corners(), ROUND * self.size, &g);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_round_tip_points_exactly() {
        for heading in [REST, 0.0, 1.3] {
            let p = Pose { nose: (100.0, 80.0), size: 20.0, heading };
            let reach = p.corners().iter().map(|q| (q[0] - 100.0).hypot(q[1] - 80.0) - ROUND * 20.0).fold(f32::MAX, f32::min);
            assert!(reach.abs() < 0.01, "the tip is {reach} away from the spot");
        }
    }

    #[test]
    fn its_shape_never_changes_when_it_turns() {
        let sides = |heading| {
            let c = Pose { nose: (0.0, 0.0), size: 20.0, heading }.corners();
            let far = |a: P, b: P| (a[0] - b[0]).hypot(a[1] - b[1]);
            [far(c[0], c[1]), far(c[0], c[c.len() - 1]), far(c[1], c[c.len() - 1])]
        };
        let (a, b) = (sides(REST), sides(0.7));
        assert!(a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.001));
        assert!((a[0] - a[1]).abs() < 0.001, "both sides are the same length");
    }
}
