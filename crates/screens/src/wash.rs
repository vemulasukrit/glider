//! The first soft colours on the canvas while the real picture is still being thought up: broad wet strokes in the
//! light of the wish. It goes on for as long as it takes, and the picture is then painted over it.

use tiny_skia::Pixmap;

use crate::art::Work;

/// It is soft anyway, so a small canvas is enough and costs nothing.
const WIDE: f32 = 240.0;

/// Words of the wish, and the light from top to bottom that goes with them.
const LIGHTS: [(&[&str], [u32; 4]); 11] = [
    (&["neon", "vegas", "night city", "cyberpunk"], [0x1B1A33, 0x4A2C55, 0xB5532F, 0x17161F]),
    (&["night", "midnight", "stars", "space", "moon", "galaxy", "black hole"], [0x07080F, 0x141A33, 0x2E3A55, 0x0B0C12]),
    (&["dusk", "sunset", "evening", "golden hour"], [0x4B4467, 0xC8703F, 0xF0B265, 0x3A2A28]),
    (&["sunrise", "dawn", "morning"], [0x8FA9C4, 0xF2C48D, 0xF7DEB4, 0x6B6A58]),
    (&["snow", "ice", "winter", "arctic", "himalaya"], [0x9DB4C8, 0xDCE6EC, 0xF5F7F8, 0xA9B8C2]),
    (&["sea", "ocean", "beach", "underwater", "lake"], [0x9CC3D6, 0x4F93AE, 0x23657F, 0xD9C79E]),
    (&["forest", "jungle", "garden", "grass", "green"], [0xB9C9A0, 0x6F8F56, 0x3C5A36, 0x2A3A25]),
    (&["desert", "sand", "mexico", "highway", "dune"], [0x9CBAD0, 0xE8C48F, 0xCF8F55, 0x7C5638]),
    (&["fire", "lava", "volcano", "explosion"], [0x1C1213, 0x6B2217, 0xE8661F, 0x2A1512]),
    (&["rain", "storm", "fog", "mist", "cloud"], [0x6D7680, 0x949CA3, 0xB9BDBF, 0x4B5055]),
    (&["portrait", "person", "face", "cat", "dog", "room", "indoor"], [0xCDB79C, 0xB78F6C, 0x7E5B44, 0x3D2E27]),
];
const DAY: [u32; 4] = [0xA9BFCF, 0xE3D9C8, 0xB99F80, 0x5F5548];

pub struct Wash {
    canvas: Pixmap,
    light: [[f32; 3]; 4],
    time: f32,
    pace: f32,
    tip: (f32, f32),
    fresh: Option<[u32; 4]>,
    done: bool,
}

impl Wash {
    pub fn new(wish: &str, w: u32, h: u32) -> Option<Wash> {
        let wish = wish.to_lowercase();
        let light = LIGHTS.iter().find(|(words, _)| words.iter().any(|w| wish.contains(w))).map_or(DAY, |l| l.1);
        let k = (WIDE / w.max(1) as f32).min(1.0);
        let canvas = Pixmap::new(((w as f32 * k) as u32).max(8), ((h as f32 * k) as u32).max(8))?;
        let tip = (canvas.width() as f32 * 0.1, canvas.height() as f32 * 0.1);
        Some(Wash { canvas, light: light.map(|c| [(c >> 16) as f32, (c >> 8 & 255) as f32, (c & 255) as f32]), time: 0.0, pace: 1.0, tip, fresh: None, done: false })
    }

    /// The light at a place. It drifts slowly, so nothing stands still while somebody waits.
    fn colour(&self, x: f32, y: f32) -> [f32; 3] {
        let (u, v) = (x / self.canvas.width() as f32, y / self.canvas.height() as f32);
        let wave = (u * 5.1 + self.time * 0.31).sin() * 0.07 + (u * 11.7 - v * 4.0 + self.time * 0.17).sin() * 0.04;
        let at = ((v + wave).clamp(0.0, 1.0) * 3.0).min(2.999);
        let (n, f) = (at as usize, at.fract());
        let f = f * f * (3.0 - 2.0 * f);
        let bright = 1.0 + 0.07 * (u * 3.0 + v * 7.0 + self.time * 0.5).sin();
        std::array::from_fn(|i| ((self.light[n][i] * (1.0 - f) + self.light[n + 1][i] * f) * bright).min(255.0))
    }

    fn dab(&mut self, (cx, cy): (f32, f32), r: f32) {
        let (w, h) = (self.canvas.width(), self.canvas.height());
        let (x0, x1) = ((cx - r).max(0.0) as u32, ((cx + r).max(0.0).ceil() as u32).min(w));
        let (y0, y1) = ((cy - r).max(0.0) as u32, ((cy + r).max(0.0).ceil() as u32).min(h));
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let colour = self.colour(cx.clamp(0.0, w as f32), cy.clamp(0.0, h as f32));
        let px = self.canvas.data_mut();
        for y in y0..y1 {
            for x in x0..x1 {
                let far = ((x as f32 + 0.5 - cx).hypot((y as f32 + 0.5 - cy) * 1.15)) / r;
                if far >= 1.0 {
                    continue;
                }
                // Bristles: some hold more paint than others.
                let hair = 0.94 + 0.06 * (y as f32 * 0.83 + (x as f32 * 0.061).sin() * 2.3).sin() * (y as f32 * 0.37 - x as f32 * 0.029).cos();
                let a = 0.26 * hair * (1.0 - far * far);
                let i = ((y * w + x) * 4) as usize;
                for (c, new) in colour.iter().enumerate() {
                    px[i + c] = (f32::from(px[i + c]) * (1.0 - a) + new * a).round().min(255.0) as u8;
                }
                px[i + 3] = (f32::from(px[i + 3]) * (1.0 - a) + 255.0 * a).ceil().min(255.0) as u8;
                // Colours are kept multiplied, so none may be brighter than its cover.
                let cover = px[i + 3];
                px[i..i + 3].iter_mut().for_each(|c| *c = (*c).min(cover));
            }
        }
        let new = [x0, y0, x1, y1];
        self.fresh = Some(self.fresh.map_or(new, |o| [o[0].min(new[0]), o[1].min(new[1]), o[2].max(new[2]), o[3].max(new[3])]));
    }
}

impl Work for Wash {
    fn step(&mut self, dt: f32) -> bool {
        if self.done {
            return false;
        }
        let (w, h) = (self.canvas.width() as f32, self.canvas.height() as f32);
        let mut left = (dt * self.pace).min(0.1);
        while left > 0.0 {
            left -= 0.008;
            self.time += 0.008;
            let t = self.time;
            // To and fro across the canvas, and slowly down. After the bottom it begins again at the top.
            let across = 0.5 - 0.56 * (t * 6.6).cos();
            let down = (t / 7.0).fract() * 1.1 - 0.05;
            let r = h * if t < 7.0 { 0.17 } else { 0.1 };
            self.tip = (across * w, down * h + (t * 5.0).sin() * h * 0.02);
            self.dab(self.tip, r);
        }
        true
    }
    fn tip(&self) -> (f32, f32) {
        (self.tip.0.clamp(0.0, self.canvas.width() as f32), self.tip.1.clamp(0.0, self.canvas.height() as f32))
    }
    fn finished(&self) -> bool {
        self.done
    }
    fn pixels(&self) -> &Pixmap {
        &self.canvas
    }
    fn take_change(&mut self) -> Option<[u32; 4]> {
        self.fresh.take().map(|f| [f[0], f[1], f[2] - f[0], f[3] - f[1]])
    }
    fn hurry(&mut self, times: f32) {
        self.pace *= times.clamp(0.05, 1000.0);
    }
    fn finish(&mut self) {
        self.done = true;
    }
    fn again(&mut self) {
        self.fresh = Some([0, 0, self.canvas.width(), self.canvas.height()]);
    }
    fn seconds(&self) -> f32 {
        35.0
    }
    fn progress(&self) -> f32 {
        (self.time / 35.0).min(0.99)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_covers_the_canvas_and_goes_on_until_the_picture_is_there() {
        let mut w = Wash::new("a red car in Vegas at dusk", 1200, 700).unwrap();
        for _ in 0..60 * 8 {
            assert!(w.step(1.0 / 60.0));
        }
        let bare = w.pixels().data().chunks_exact(4).filter(|p| p[3] < 200).count();
        assert!(bare * 20 < w.pixels().data().len() / 4, "{bare} bare");
        assert!(w.pixels().data().chunks_exact(4).all(|p| p[..3].iter().all(|c| *c <= p[3])));
        assert!(!w.finished());
        w.finish();
        assert!(w.finished() && !w.step(0.1));
    }
}
