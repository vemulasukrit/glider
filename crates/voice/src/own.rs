//! Five words in the user's own voice. Windows' recogniser was trained on American voices; three samples
//! of the user's own "stop" beat it for an accent. It compares sound with sound, no model is involved.
//! Samples are kept only as numbers from which the voice cannot be played again.

use std::f32::consts::PI;
use std::path::PathBuf;

use glider_core::paths;
use serde::{Deserialize, Serialize};

use crate::OwnWord;
use crate::sound::Fft;

/// Numbers for one step of 10 ms.
const COUNT: usize = 12;
const STEP: usize = 160;
const WIDE: usize = 512;
const BANDS: usize = 24;
const SAMPLES: usize = 3;
/// A word is between these many steps long.
const SHORT: usize = 12;
const LONG: usize = 130;

type Shape = Vec<[f32; COUNT]>;

#[derive(Serialize, Deserialize)]
struct Sample {
    word: OwnWord,
    shape: Shape,
}

pub(crate) struct Own {
    samples: Vec<Sample>,
    /// None = never written, for tests.
    file: Option<PathBuf>,
    maker: Maker,
}

impl Own {
    pub fn load() -> Own {
        let file = paths::file("own-words.json");
        let samples = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Own { samples, file: Some(file), maker: Maker::new() }
    }

    #[cfg(test)]
    pub fn empty() -> Own {
        Own { samples: Vec::new(), file: None, maker: Maker::new() }
    }

    pub fn forget(&mut self, word: OwnWord) {
        self.samples.retain(|s| s.word != word);
    }

    /// Takes one sample. After the third the answer is how many of them are alike enough to be useful.
    pub fn learn(&mut self, word: OwnWord, sound: &[i16]) -> Option<u8> {
        let shape = self.maker.shape(sound);
        if (SHORT..=LONG).contains(&shape.len()) {
            self.samples.push(Sample { word, shape });
        }
        let mine: Vec<&Shape> = self.samples.iter().filter(|s| s.word == word).map(|s| &s.shape).collect();
        if mine.len() < SAMPLES {
            return None;
        }
        let good = mine
            .iter()
            .enumerate()
            .filter(|(i, a)| mine.iter().enumerate().any(|(j, b)| *i != j && distance(a, b) < TOO_FAR))
            .count() as u8;
        if good < 2 {
            self.forget(word);
        }
        self.save();
        Some(good)
    }

    fn save(&self) {
        if let (Some(file), Ok(text)) = (&self.file, serde_json::to_vec(&self.samples)) {
            // Not saved means: asked again after the next start. Nothing is broken.
            _ = paths::save(file, &text);
        }
    }

    /// Which of the user's own words this is, if any, and how sure that is.
    pub fn find(&mut self, sound: &[i16]) -> Option<(&'static str, f32)> {
        if self.samples.is_empty() || sound.len() > STEP * (LONG + 80) {
            return None;
        }
        let shape = self.maker.shape(sound);
        if !(SHORT..=LONG).contains(&shape.len()) {
            return None;
        }
        let mut best: Vec<(OwnWord, f32)> = Vec::new();
        for s in &self.samples {
            let d = distance(&s.shape, &shape);
            match best.iter_mut().find(|b| b.0 == s.word) {
                Some(b) => b.1 = b.1.min(d),
                None => best.push((s.word, d)),
            }
        }
        best.sort_by(|a, b| a.1.total_cmp(&b.1));
        let (word, d) = *best.first()?;
        // The second best word must be clearly worse.
        let clear = best.get(1).is_none_or(|n| n.1 > d * 1.15);
        (d < TOO_FAR && clear).then(|| (name(word), 1.0 - 0.1 * d))
    }
}

/// Above this two sounds are different words. The test below measured 0.9 to 1.5 for the same word and 2.9
/// or more for others, with synthetic voices that always say a word alike. A person varies more, so this
/// lies close to the upper end, and `find` calls everything above 2.0 only a guess.
const TOO_FAR: f32 = 2.8;

fn name(w: OwnWord) -> &'static str {
    match w {
        OwnWord::Glider => "glider",
        OwnWord::Stop => "stop",
        OwnWord::Wait => "wait",
        OwnWord::Yes => "yes",
        OwnWord::No => "no",
    }
}

/// Turns sound into numbers that describe the shape of the mouth, not the pitch or the loudness.
struct Maker {
    fft: Fft,
    window: Vec<f32>,
    /// For each band: the first bin and its weights.
    bands: Vec<(usize, Vec<f32>)>,
}

impl Maker {
    fn new() -> Maker {
        let mel = |hz: f32| 1127.0 * (1.0 + hz / 700.0).ln();
        let hz = |mel: f32| 700.0 * ((mel / 1127.0).exp() - 1.0);
        let (low, high) = (mel(120.0), mel(7000.0));
        let edge = |i: usize| hz(low + (high - low) * i as f32 / (BANDS + 1) as f32) * WIDE as f32 / 16_000.0;
        let bands = (0..BANDS)
            .map(|b| {
                let (from, mid, to) = (edge(b), edge(b + 1), edge(b + 2));
                let first = from.floor() as usize;
                let weights = (first..=to.ceil() as usize)
                    .map(|k| ((k as f32 - from) / (mid - from)).min((to - k as f32) / (to - mid)).max(0.0))
                    .collect();
                (first, weights)
            })
            .collect();
        let window = (0..WIDE).map(|i| 0.54 - 0.46 * (2.0 * PI * i as f32 / WIDE as f32).cos()).collect();
        Maker { fft: Fft::new(WIDE), window, bands }
    }

    fn shape(&self, sound: &[i16]) -> Shape {
        let sound = without_edges(sound);
        let mut shape: Shape = sound
            .windows(WIDE)
            .step_by(STEP)
            .map(|w| {
                let mut x: Vec<(f32, f32)> = w.iter().zip(&self.window).map(|(s, w)| (f32::from(*s) * w, 0.0)).collect();
                self.fft.forward(&mut x);
                let loud: Vec<f32> = self
                    .bands
                    .iter()
                    .map(|(first, weights)| {
                        let sum: f32 = weights.iter().zip(&x[*first..]).map(|(w, c)| w * (c.0 * c.0 + c.1 * c.1)).sum();
                        (sum + 1e3).ln()
                    })
                    .collect();
                std::array::from_fn(|c| {
                    let turn = PI * (c + 1) as f32 / BANDS as f32;
                    loud.iter().enumerate().map(|(b, l)| l * (turn * (b as f32 + 0.5)).cos()).sum::<f32>() * (2.0 / BANDS as f32).sqrt()
                })
            })
            .collect();
        // Taking out the average removes the sound of the room and the microphone.
        let count = shape.len().max(1) as f32;
        let mean: [f32; COUNT] = std::array::from_fn(|c| shape.iter().map(|s| s[c]).sum::<f32>() / count);
        shape.iter_mut().for_each(|s| s.iter_mut().zip(&mean).for_each(|(v, m)| *v -= m));
        shape
    }
}

/// Cuts the quiet before and after the word.
fn without_edges(sound: &[i16]) -> &[i16] {
    let loud: Vec<f32> = sound.chunks(STEP).map(crate::sound::power).collect();
    let peak = loud.iter().copied().fold(0.0, f32::max);
    let is_loud = |p: &f32| *p > peak * 0.003;
    let first = loud.iter().position(is_loud).unwrap_or(0).saturating_sub(2) * STEP;
    let last = ((loud.iter().rposition(is_loud).unwrap_or(0) + 4) * STEP).min(sound.len());
    sound.get(first..last).unwrap_or_default()
}

/// How different two words sound, however fast each was said. Words of very different length never fit.
fn distance(a: &Shape, b: &Shape) -> f32 {
    let (n, m) = (a.len(), b.len());
    if n == 0 || m == 0 || n > m * 2 || m > n * 2 {
        return f32::MAX;
    }
    let far = |x: &[f32; COUNT], y: &[f32; COUNT]| x.iter().zip(y).map(|(p, q)| (p - q) * (p - q)).sum::<f32>().sqrt();
    let mut row = vec![f32::INFINITY; m + 1];
    row[0] = 0.0;
    for x in a {
        let mut corner = row[0];
        row[0] = f32::INFINITY;
        for (j, y) in b.iter().enumerate() {
            let best = corner.min(row[j]).min(row[j + 1]);
            corner = row[j + 1];
            row[j + 1] = best + far(x, y);
        }
    }
    row[m] / n.max(m) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::Renderer;
    use crate::sound::resample;
    use crate::takes::SURE;

    const WORDS: [(OwnWord, &str); 5] =
        [(OwnWord::Glider, "glider"), (OwnWord::Stop, "stop"), (OwnWord::Wait, "wait"), (OwnWord::Yes, "yes"), (OwnWord::No, "no")];

    /// One voice says a word at another speed. That is the only way to make two samples differ here; a
    /// person differs more from time to time.
    fn said(voice: &str, text: &str, speed: f64) -> Vec<i16> {
        let r = Renderer::new(Some(voice)).unwrap();
        r.speed(speed).unwrap();
        let clip = r.render(text).unwrap();
        let noise = crate::tests::fan(clip.sound.len(), 120.0);
        let sound: Vec<i16> = clip.sound.iter().zip(noise).map(|(a, b)| a.saturating_add(b)).collect();
        resample(&sound, clip.rate, 16_000)
    }

    fn taught(voice: &str) -> Own {
        let mut own = Own::empty();
        for (word, text) in WORDS {
            assert_eq!(own.learn(word, &said(voice, text, 0.9)), None);
            assert_eq!(own.learn(word, &said(voice, text, 1.0)), None);
            assert_eq!(own.learn(word, &said(voice, text, 1.1)), Some(3), "{voice} {text}");
        }
        own
    }

    /// Shows where the border between "the same word" and "another word" lies, and keeps it there.
    #[test]
    fn the_five_words_are_found_and_others_are_not() {
        let (mut same, mut other): (Vec<f32>, Vec<f32>) = Default::default();
        for voice in ["Microsoft Mark", "Microsoft Zira"] {
            let mut own = taught(voice);
            for (word, text) in WORDS {
                let sound = said(voice, text, 1.2);
                same.push(nearest(&own, &sound));
                assert!(own.find(&sound).is_some_and(|f| f.0 == name(word) && f.1 >= SURE), "{voice} {text}");
            }
            for text in ["open", "mail", "next", "what", "go", "slow", "top", "guess", "slider", "it's a nice day"] {
                let sound = said(voice, text, 1.0);
                other.push(nearest(&own, &sound));
                // "Guess" rhymes with "yes" and may be taken for it now and then, but never as sure.
                let found = own.find(&sound);
                assert!(found.is_none_or(|f| f.1 < SURE), "{voice} {text}: {found:?}");
            }
        }
        same.sort_by(f32::total_cmp);
        other.sort_by(f32::total_cmp);
        println!("same word {same:.2?}\nother word {other:.2?}");
    }

    fn nearest(own: &Own, sound: &[i16]) -> f32 {
        let shape = own.maker.shape(sound);
        own.samples.iter().map(|s| distance(&s.shape, &shape)).fold(f32::MAX, f32::min)
    }
}
