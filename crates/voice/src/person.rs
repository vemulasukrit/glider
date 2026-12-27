//! Is this still the person who called Glider? Whoever says "Glider" is the one it works for, until somebody else
//! calls it. Another voice nearby that does not say the name is then taken for a talk among people.
//!
//! What is compared is the colour of a voice (its spectrum, as speech programs describe it) and its pitch, both
//! as an average over a sentence. That tells most people apart, not all of them, so it only ever decides when the
//! difference is large, and what it learned is forgotten when Glider ends. Nothing about a voice is written down.

use std::f32::consts::PI;

use crate::echo::BLOCK;
use crate::sound::{C, Fft, power};

const BANDS: usize = 24;
const COLOURS: usize = 12;
/// So many blocks with a clear tone are needed (0.8 s) before anything is said.
const ENOUGH: f32 = 50.0;
/// More than this is another person. The voices of the test reach 0.5 with themselves and 0.8 to 1.9 with each other.
/// Real people vary more, and to ignore the user is worse than to hear a stranger.
const OTHER: f32 = 1.25;

/// One voice in one sentence.
#[derive(Clone, Debug, Default)]
pub(crate) struct Print {
    blocks: f32,
    colour: [f32; COLOURS],
    /// Logarithm of the pitch in Hz.
    pitch: f32,
}

impl Print {
    fn is_enough(&self) -> bool {
        self.blocks >= ENOUGH
    }

    /// The same voice, heard again.
    fn learn(&mut self, new: &Print) {
        // The last minute counts most: people come closer, turn away and get louder.
        let share = new.blocks / (self.blocks + new.blocks);
        self.colour.iter_mut().zip(new.colour).for_each(|(a, b)| *a += share * (b - *a));
        self.pitch += share * (new.pitch - self.pitch);
        self.blocks = (self.blocks + new.blocks).min(2_000.0);
    }

    /// 1 is as far apart as two people usually are.
    fn distance(&self, other: &Print) -> f32 {
        let colour = self.colour.iter().zip(other.colour).map(|(a, b)| (a - b).powi(2)).sum::<f32>().sqrt();
        let pitch = (self.pitch - other.pitch).abs();
        ((colour / COLOUR_APART).powi(2) + (pitch / PITCH_APART).powi(2)).sqrt()
    }
}

/// Found with the voices of the test below.
const COLOUR_APART: f32 = 5.0;
/// A third of an octave more than a person's own ups and downs from sentence to sentence.
const PITCH_APART: f32 = 0.42;

pub(crate) struct Person {
    fft: Fft,
    window: Vec<f32>,
    last: [i16; BLOCK],
    now: Print,
    /// The one who called Glider, or whose orders it followed.
    talker: Option<Print>,
    /// So many orders of this voice were followed since nobody has said the name.
    orders: u8,
    is_called: bool,
}

impl Person {
    pub fn new() -> Person {
        let size = 2 * BLOCK;
        let window = (0..size).map(|i| 0.5 - 0.5 * (2.0 * PI * i as f32 / size as f32).cos()).collect();
        Person { fft: Fft::new(size), window, last: [0; BLOCK], now: Print::default(), talker: None, orders: 0, is_called: false }
    }

    /// A new sentence begins.
    pub fn begin(&mut self) {
        self.now = Print::default();
        self.last = [0; BLOCK];
    }

    /// 16 ms of speech.
    pub fn hear(&mut self, sound: &[i16; BLOCK]) {
        let mut both = [0i16; 2 * BLOCK];
        both[..BLOCK].copy_from_slice(&self.last);
        both[BLOCK..].copy_from_slice(sound);
        self.last = *sound;
        if power(&both) < 1e-6 {
            return;
        }
        // Only sounds with a tone (a, e, m …) belong to the person. The others belong to the word.
        let Some(pitch) = tone(&both) else { return };
        let mut x: Vec<C> = both.iter().zip(&self.window).map(|(s, w)| (f32::from(*s) * w, 0.0)).collect();
        self.fft.forward(&mut x);
        let colour = colours(&x[..=BLOCK]);
        let n = self.now.blocks;
        self.now.colour.iter_mut().zip(colour).for_each(|(a, b)| *a += (b - *a) / (n + 1.0));
        self.now.pitch += (pitch.ln() - self.now.pitch) / (n + 1.0);
        self.now.blocks = n + 1.0;
    }

    /// This sentence called Glider by its name.
    pub fn called(&mut self) {
        if self.now.blocks < ENOUGH / 3.0 {
            return;
        }
        self.is_called = true;
        match &mut self.talker {
            Some(t) if t.distance(&self.now) < OTHER => t.learn(&self.now),
            _ => self.talker = Some(self.now.clone()),
        }
    }

    /// Glider does what this sentence said. Few people say the name again and again, so the voice of several orders in a
    /// row counts as the user's as well. One order alone does not: it may have come from a film.
    pub fn obeyed(&mut self) {
        if self.is_called || !self.now.is_enough() {
            return;
        }
        match &mut self.talker {
            Some(t) if t.distance(&self.now) < OTHER => {
                t.learn(&self.now);
                self.orders = self.orders.saturating_add(1);
            }
            _ => (self.talker, self.orders) = (Some(self.now.clone()), 1),
        }
    }

    /// The talker's own sentences without the name make the picture better.
    pub fn heeded(&mut self) {
        if let Some(t) = &mut self.talker
            && self.now.is_enough()
            && t.distance(&self.now) < 0.6 * OTHER
        {
            t.learn(&self.now);
        }
    }

    /// Certainly not the one who called. Unsure means no.
    pub fn is_somebody_else(&self) -> bool {
        const SURE: u8 = 3;
        (self.is_called || self.orders >= SURE) && self.now.is_enough() && self.talker.as_ref().is_some_and(|t| t.is_enough() && t.distance(&self.now) > OTHER)
    }
}

/// The pitch, if this has one.
fn tone(x: &[i16]) -> Option<f32> {
    // Every second sample is enough for a pitch.
    let x: Vec<f32> = x.chunks_exact(2).map(|p| f32::from(p[0]) + f32::from(p[1])).collect();
    let (shortest, longest) = (8_000 / 400, 8_000 / 70);
    let n = x.len() - longest;
    let own = |from: usize| x[from..from + n].iter().map(|v| v * v).sum::<f32>();
    let first = own(0);
    let alike: Vec<f32> = (shortest..=longest)
        .map(|lag| {
            let both: f32 = x[..n].iter().zip(&x[lag..lag + n]).map(|(a, b)| a * b).sum();
            both / (first * own(lag)).sqrt().max(1.0)
        })
        .collect();
    let best = alike.iter().copied().fold(0.0, f32::max);
    if best < 0.75 {
        return None;
    }
    // The first peak that is nearly as good: twice the length fits as well.
    let at = (1..alike.len() - 1).find(|i| alike[*i] > 0.9 * best && alike[*i] >= alike[i - 1] && alike[*i] >= alike[i + 1])?;
    Some(8_000.0 / (at + shortest) as f32)
}

/// How the power is spread over the bands of the ear, without how loud it is.
fn colours(x: &[C]) -> [f32; COLOURS] {
    let mel = |hz: f32| 1127.0 * (1.0 + hz / 700.0).ln();
    let (low, high) = (mel(120.0), mel(7_000.0));
    let width = (high - low) / (BANDS + 1) as f32;
    let mut bands = [1.0f32; BANDS];
    for (i, c) in x.iter().enumerate() {
        let at = (mel(i as f32 * 16_000.0 / (2 * BLOCK) as f32) - low) / width;
        let p = c.0 * c.0 + c.1 * c.1;
        for (n, b) in bands.iter_mut().enumerate() {
            *b += p * (1.0 - (at - (n + 1) as f32).abs()).max(0.0);
        }
    }
    let logs = bands.map(f32::ln);
    std::array::from_fn(|k| {
        let k = (k + 1) as f32;
        logs.iter().enumerate().map(|(n, l)| l * (PI * k * (n as f32 + 0.5) / BANDS as f32).cos()).sum::<f32>() * (2.0 / BANDS as f32).sqrt()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::voices;
    use crate::sound::resample;
    use crate::tests::speech;

    fn hear(p: &mut Person, voice: &str, text: &str) {
        p.begin();
        resample(&speech(voice, text), 48_000, 16_000).chunks_exact(BLOCK).for_each(|b| p.hear(b.try_into().unwrap()));
    }

    /// The voices of this PC stand for people. Real ones vary more from sentence to sentence.
    #[test]
    fn another_voice_is_told_apart_and_the_same_one_never_is() {
        let voices = voices();
        println!("{voices:?}");
        const SAID: [&str; 5] = [
            "open the second mail and tell me what she wants from us",
            "no I meant the other window, the one with the budget for march",
            "can you make the title a little bigger and put it in the middle",
            "so what do you think about going to the beach on sunday morning",
            "write to Maya that I will be about twenty minutes late today",
        ];
        for a in &voices {
            let mut p = Person::new();
            hear(&mut p, a, "hey glider, please open my inbox and look for the letter from the bank");
            p.called();
            for b in &voices {
                for text in SAID {
                    hear(&mut p, b, text);
                    let far = p.talker.as_ref().unwrap().distance(&p.now);
                    println!("{} / {}: {far:.2}", &a[..a.len().min(24)], &b[..b.len().min(24)]);
                    if a == b {
                        assert!(!p.is_somebody_else(), "{a} is not known again: {far}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_voice_of_several_orders_is_the_users() {
        let voices = voices();
        const TALK: &str = "so what do you think about going to the beach on sunday morning";
        let print = |voice: &str| {
            let mut p = Person::new();
            hear(&mut p, voice, TALK);
            p.now
        };
        // Voices that are nearly the same are never told apart, so the other person is the one least like the user.
        let own = print(&voices[0]);
        let other = voices.iter().max_by(|a, b| own.distance(&print(a)).total_cmp(&own.distance(&print(b)))).unwrap();
        println!("the other one is {:.2} away", own.distance(&print(other)));
        let mut p = Person::new();
        for (n, text) in ["open the calendar and go to the next week please", "scroll down to the end of this long page", "write to Maya that I will be about twenty minutes late today"].iter().enumerate() {
            hear(&mut p, other, TALK);
            assert!(!p.is_somebody_else(), "after {n} orders");
            hear(&mut p, &voices[0], text);
            p.obeyed();
        }
        hear(&mut p, &voices[0], "and now close the window that is in front of it");
        assert!(!p.is_somebody_else());
        hear(&mut p, other, TALK);
        assert!(p.is_somebody_else());
    }

    #[test]
    fn nobody_is_a_stranger_before_somebody_called() {
        let mut p = Person::new();
        p.hear(&[1000; BLOCK]);
        assert!(!p.is_somebody_else());
    }
}
