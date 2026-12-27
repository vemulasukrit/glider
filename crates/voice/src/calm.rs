//! Takes steady noise (a fan, traffic, the hiss of a cheap microphone) out of speech before it goes to the
//! recogniser. It learns the noise while nobody speaks.

use std::f32::consts::PI;

use crate::echo::BLOCK;
use crate::sound::{C, Fft};

const WIDE: usize = 2 * BLOCK;
const BINS: usize = BLOCK + 1;
/// Noise is never taken out completely, because holes in the sound are worse than noise (-20 dB).
const LEAST: f32 = 0.1;

pub(crate) struct Calm {
    fft: Fft,
    window: [f32; WIDE],
    last_in: [f32; BLOCK],
    last_out: [f32; BLOCK],
    noise: [f32; BINS],
    gain: [f32; BINS],
}

impl Calm {
    pub fn new() -> Calm {
        Calm {
            fft: Fft::new(WIDE),
            window: std::array::from_fn(|i| (PI * (i as f32 + 0.5) / WIDE as f32).sin()),
            last_in: [0.0; BLOCK],
            last_out: [0.0; BLOCK],
            noise: [0.0; BINS],
            gain: [1.0; BINS],
        }
    }

    /// Forgets the last sound, but not the noise. Call this before a new stretch of speech.
    pub fn restart(&mut self) {
        self.last_in = [0.0; BLOCK];
        self.last_out = [0.0; BLOCK];
        self.gain = [1.0; BINS];
    }

    fn spectrum(&self, before: &[f32; BLOCK], now: &[f32; BLOCK]) -> [C; WIDE] {
        let mut x: [C; WIDE] =
            std::array::from_fn(|i| (self.window[i] * if i < BLOCK { before[i] } else { now[i - BLOCK] }, 0.0));
        self.fft.forward(&mut x);
        x
    }

    /// Two blocks in which nobody speaks. A look now and then is enough, and that keeps an idle Glider cheap.
    pub fn learn(&mut self, before: &[i16; BLOCK], now: &[i16; BLOCK]) {
        let x = self.spectrum(&before.map(f32::from), &now.map(f32::from));
        for (n, bin) in self.noise.iter_mut().zip(&x) {
            let p = bin.0 * bin.0 + bin.1 * bin.1;
            *n += if p < *n { 0.25 } else { 0.15 } * (p.min(*n * 20.0 + 1e4) - *n);
        }
    }

    /// Gives back the sound of one block earlier (16 ms).
    pub fn run(&mut self, sound: &[i16; BLOCK]) -> [i16; BLOCK] {
        let now = sound.map(f32::from);
        let mut x = self.spectrum(&self.last_in, &now);
        self.last_in = now;
        for (k, bin) in x[..BINS].iter().enumerate() {
            let p = bin.0 * bin.0 + bin.1 * bin.1;
            let n = &mut self.noise[k];
            // Almost not at all upwards, or it would learn the speaker away.
            *n += if p < *n { 0.05 } else { 0.0005 } * (p.min(*n * 20.0 + 1e4) - *n);
            let want = (1.0 - 2.5 * *n / (p + 1.0)).max(LEAST * LEAST).sqrt();
            let g = &mut self.gain[k];
            *g = if want > *g { 0.3 * *g + 0.7 * want } else { 0.6 * *g + 0.4 * want };
        }
        for k in 0..BINS {
            // The neighbours take part, or single tones would ring like water drops.
            let g = (self.gain[k.saturating_sub(1)] + self.gain[k] * 2.0 + self.gain[(k + 1).min(BINS - 1)]) / 4.0;
            x[k] = (x[k].0 * g, x[k].1 * g);
        }
        for k in 1..BLOCK {
            x[WIDE - k] = (x[k].0, -x[k].1);
        }
        self.fft.back(&mut x);
        let out = std::array::from_fn(|i| (self.last_out[i] + x[i].0 * self.window[i]).round().clamp(-32768.0, 32767.0) as i16);
        self.last_out = std::array::from_fn(|i| x[BLOCK + i].0 * self.window[BLOCK + i]);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sound::power;

    #[test]
    fn noise_goes_and_a_tone_stays() {
        let mut calm = Calm::new();
        let mut seed = 1u32;
        let mut noise = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) as i16 / 80
        };
        let mut rest = [0; BLOCK];
        for _ in 0..80 {
            calm.learn(&std::array::from_fn(|_| noise()), &std::array::from_fn(|_| noise()));
        }
        for _ in 0..10 {
            rest = calm.run(&std::array::from_fn(|_| noise()));
        }
        let loud: [i16; BLOCK] = std::array::from_fn(|_| noise());
        assert!(power(&rest) < power(&loud) * 0.12, "{} {}", power(&rest), power(&loud));
        let tone = |b: usize| std::array::from_fn(|i| ((2.0 * PI * 700.0 * (b * BLOCK + i) as f32 / 16_000.0).sin() * 6_000.0) as i16);
        for b in 0..30 {
            rest = calm.run(&tone(b));
        }
        let share = power(&rest) / power(&tone(29));
        assert!((0.8..1.1).contains(&share), "{share}");
    }
}
