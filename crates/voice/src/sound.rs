//! Small sound tools: changing the sample rate, loudness, and the Fourier transform. No memory is
//! requested while sound runs through them.

use std::f32::consts::PI;

use crate::Frame;

/// 10 ms at 16 kHz.
pub(crate) type Small = [i16; 160];

/// Turns 48 kHz into 16 kHz. Tones that 16 kHz cannot hold are filtered out first.
pub(crate) struct Down {
    taps: [f32; Self::TAPS],
    before: [f32; Self::TAPS],
}

impl Down {
    /// 48 taps are 0.5 ms of delay, too little to matter.
    const TAPS: usize = 48;

    pub fn new() -> Down {
        let mid = (Self::TAPS - 1) as f32 / 2.0;
        let cut = 2.0 * 7_200.0 / 48_000.0;
        let mut taps = std::array::from_fn(|i| {
            let x = i as f32 - mid;
            let wave = (PI * cut * x).sin() / (PI * x);
            let edge = 0.54 - 0.46 * (2.0 * PI * i as f32 / (Self::TAPS - 1) as f32).cos();
            wave * edge
        });
        let sum: f32 = taps.iter().sum();
        taps.iter_mut().for_each(|t| *t /= sum);
        Down { taps, before: [0.0; Self::TAPS] }
    }

    pub fn run(&mut self, frame: &Frame) -> Small {
        let mut all = [0.0f32; Self::TAPS + 480];
        all[..Self::TAPS].copy_from_slice(&self.before);
        for (to, s) in all[Self::TAPS..].iter_mut().zip(frame) {
            *to = f32::from(*s);
        }
        self.before.copy_from_slice(&all[480..]);
        std::array::from_fn(|i| {
            let from = 3 * i + 3;
            let sum: f32 = all[from..from + Self::TAPS].iter().zip(&self.taps).map(|(s, t)| s * t).sum();
            sum.round().clamp(-32768.0, 32767.0) as i16
        })
    }
}

/// Changes the sample rate of a whole piece of sound. Good enough for speech.
#[cfg(test)]
pub(crate) fn resample(sound: &[i16], from: u32, to: u32) -> Vec<i16> {
    if from == to || sound.is_empty() {
        return sound.to_vec();
    }
    let step = f64::from(from) / f64::from(to);
    let len = (sound.len() as f64 / step) as usize;
    // Going down needs a wider window, so that high tones do not fold back.
    let wide = step.max(1.0);
    let reach = (8.0 * wide).ceil() as i64;
    let window = |x: f64| 0.5 + 0.5 * (std::f64::consts::PI * x / (reach as f64)).cos();
    let sinc = |x: f64| if x.abs() < 1e-9 { 1.0 } else { (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x) };
    (0..len)
        .map(|i| {
            let at = i as f64 * step;
            let mid = at.floor() as i64;
            let (mut sum, mut weight) = (0.0, 0.0);
            for k in (mid - reach + 1)..=(mid + reach) {
                let d = at - k as f64;
                let w = sinc(d / wide) * window(d);
                weight += w;
                sum += w * f64::from(usize::try_from(k).ok().and_then(|k| sound.get(k)).copied().unwrap_or(0));
            }
            (sum / weight).round().clamp(-32768.0, 32767.0) as i16
        })
        .collect()
}

/// Average power of a piece of sound, where 1.0 is the loudest there is.
pub(crate) fn power(sound: &[i16]) -> f32 {
    let sum: f32 = sound.iter().map(|s| (f32::from(*s) / 32768.0).powi(2)).sum();
    sum / sound.len().max(1) as f32
}

/// Loudness from 0 (a quiet room) to 1 (loud speech), the way ears feel it.
pub(crate) fn loudness(power: f32) -> f32 {
    let db = 10.0 * (power + 1e-10).log10();
    ((db + 60.0) / 45.0).clamp(0.0, 1.0)
}

/// A complex number, as (real, imaginary).
pub(crate) type C = (f32, f32);

/// The fast Fourier transform for one fixed power of two.
pub(crate) struct Fft {
    turns: Vec<C>,
}

impl Fft {
    pub fn new(size: usize) -> Fft {
        assert!(size.is_power_of_two());
        let turns = (0..size / 2).map(|i| (-2.0 * PI * i as f32 / size as f32).sin_cos()).map(|(s, c)| (c, s)).collect();
        Fft { turns }
    }

    pub fn size(&self) -> usize {
        self.turns.len() * 2
    }

    pub fn forward(&self, x: &mut [C]) {
        let n = self.size();
        debug_assert_eq!(x.len(), n);
        let shift = usize::BITS - n.trailing_zeros();
        for i in 0..n {
            let j = i.reverse_bits() >> shift;
            if i < j {
                x.swap(i, j);
            }
        }
        let mut half = 1;
        while half < n {
            let step = n / (2 * half);
            for block in x.chunks_exact_mut(2 * half) {
                let (low, high) = block.split_at_mut(half);
                for (k, (a, b)) in low.iter_mut().zip(high).enumerate() {
                    let t = self.turns[k * step];
                    let m = (b.0 * t.0 - b.1 * t.1, b.0 * t.1 + b.1 * t.0);
                    *b = (a.0 - m.0, a.1 - m.1);
                    *a = (a.0 + m.0, a.1 + m.1);
                }
            }
            half *= 2;
        }
    }

    pub fn back(&self, x: &mut [C]) {
        x.iter_mut().for_each(|c| c.1 = -c.1);
        self.forward(x);
        let n = self.size() as f32;
        x.iter_mut().for_each(|c| *c = (c.0 / n, -c.1 / n));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f32, rate: f32, len: usize) -> Vec<i16> {
        (0..len).map(|i| ((2.0 * PI * hz * i as f32 / rate).sin() * 10_000.0) as i16).collect()
    }

    #[test]
    fn speech_tones_stay_and_too_high_tones_go() {
        let through = |hz| {
            let mut down = Down::new();
            let out: Vec<i16> = tone(hz, 48_000.0, 4_800).chunks_exact(480).flat_map(|f| down.run(f.try_into().unwrap())).collect();
            power(&out[160..]) / power(&tone(hz, 48_000.0, 4_800))
        };
        assert!((0.8..1.2).contains(&through(1_000.0)));
        assert!((0.6..1.2).contains(&through(4_000.0)));
        assert!(through(12_000.0) < 0.001);
    }

    #[test]
    fn a_new_rate_keeps_length_and_pitch() {
        let out = resample(&tone(440.0, 16_000.0, 16_000), 16_000, 48_000);
        assert_eq!(out.len(), 48_000);
        let want = tone(440.0, 48_000.0, 48_000);
        let wrong: Vec<i16> = out.iter().zip(&want).map(|(a, b)| a - b).collect();
        assert!(power(&wrong[500..47_500]) < power(&want) * 0.001);
    }

    #[test]
    fn fourier_there_and_back() {
        let f = Fft::new(512);
        let start: Vec<C> = (0..512).map(|i| (((i * 37) % 101) as f32, 0.0)).collect();
        let mut x = start.clone();
        f.forward(&mut x);
        assert!((x[0].0 - start.iter().map(|c| c.0).sum::<f32>()).abs() < 0.5);
        f.back(&mut x);
        assert!(x.iter().zip(&start).all(|(a, b)| (a.0 - b.0).abs() < 0.01 && a.1.abs() < 0.01));
    }
}
