//! Motion. Every movement is a spring, so it can change its mind half-way
//! without a jump, the way iPhone animations do.

#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub x: f32,
    pub v: f32,
    pub to: f32,
    /// Seconds for one natural swing. Smaller is snappier.
    pub response: f32,
    /// 1 stops dead on the target, below 1 overshoots a little.
    pub damping: f32,
}

impl Spring {
    pub const fn new(x: f32, response: f32, damping: f32) -> Spring {
        Spring { x, v: 0.0, to: x, response, damping }
    }

    pub fn snap(&mut self, x: f32) {
        self.x = x;
        self.to = x;
        self.v = 0.0;
    }

    /// Moves forward by `dt` seconds using the exact solution, so a slow frame
    /// never makes it explode. Returns true while it is still moving.
    pub fn step(&mut self, dt: f32) -> bool {
        let d = self.x - self.to;
        if d.abs() < 0.002 && self.v.abs() < 0.01 {
            self.x = self.to;
            self.v = 0.0;
            return false;
        }
        let w = std::f32::consts::TAU / self.response.max(0.01);
        let z = self.damping;
        if z < 0.999 {
            let wd = w * (1.0 - z * z).sqrt();
            let e = (-z * w * dt).exp();
            let (s, c) = (wd * dt).sin_cos();
            let b = (self.v + z * w * d) / wd;
            self.x = self.to + e * (d * c + b * s);
            self.v = e * ((b * wd - z * w * d) * c - (d * wd + z * w * b) * s);
        } else {
            let e = (-w * dt).exp();
            let b = self.v + w * d;
            self.x = self.to + e * (d + b * dt);
            self.v = e * (b - w * (d + b * dt));
        }
        true
    }

    pub fn done(&self) -> bool {
        self.x == self.to && self.v == 0.0
    }
}

/// Slows down towards the end.
pub fn ease_out(t: f32) -> f32 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    1.0 - u * u * u
}

/// Speeds up, then slows down.
pub fn ease_in_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reaches_target_at_any_frame_rate() {
        for (dt, z) in [(1.0 / 240.0, 0.8), (1.0 / 60.0, 0.8), (0.25, 0.8), (1.0 / 60.0, 1.0), (0.25, 1.0)] {
            let mut s = Spring::new(0.0, 0.35, z);
            s.to = 100.0;
            let mut t = 0.0;
            while s.step(dt) && t < 5.0 {
                assert!(s.x > -20.0 && s.x < 130.0, "unstable at dt {dt}: {}", s.x);
                t += dt;
            }
            assert!(t < 2.5 && s.x == 100.0, "dt {dt} z {z} took {t}");
        }
    }

    #[test]
    fn same_path_whatever_the_frame_rate() {
        let run = |steps: u32| {
            let mut s = Spring::new(0.0, 0.4, 0.78);
            s.to = 1.0;
            s.v = 3.0;
            for _ in 0..steps {
                s.step(0.12 / steps as f32);
            }
            s.x
        };
        assert!((run(1) - run(48)).abs() < 1e-3);
    }
}
