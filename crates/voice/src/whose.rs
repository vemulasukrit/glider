//! Whose voice was that, the user's or Glider's own? Asked only when somebody spoke while Glider did and used
//! nothing but words that Glider had just said: "send it" after "Shall I send it?".
//!
//! Glider's own voice obeys the loudspeaker. It comes back a fixed moment after it was played, it is never
//! louder than usual, and it goes up and down with what was played. So three things show the user: a voice
//! that is there although nothing was played, one that is far too loud for the way through the room, and one
//! that moves in another way than the sound that was played.
//!
//! Without a copy of what was played nothing can be said, and then the answer is `Unclear` and never `User`.

use std::collections::VecDeque;
use std::f32::consts::PI;

use crate::echo::BLOCK;
use crate::sound::{C, Fft, power};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Whose {
    User,
    Glider,
    /// Never a yes. The user is asked again.
    Unclear,
}

const BANDS: usize = 12;
/// How loud each part of the voice is, on a scale like that of the ear.
type Shape = [f32; BANDS];

/// About ten seconds of blocks of 16 ms.
const KEPT: usize = 600;
/// The longest way from the loudspeaker into the microphone, in blocks: 0.77 s. Wireless speakers need long.
const FARTHEST: usize = 48;
/// So many blocks the room itself goes on sounding (130 ms).
const ROOM: usize = 8;
/// Below this power nothing is played (-55 dB).
const PLAYED: f32 = 3e-6;
/// So much of a voice must be there before anything is said about it (100 ms).
const ENOUGH: usize = 6;
/// So much must have been played to learn the way through the room (0.5 s).
const TO_LEARN: usize = 30;
/// Louder than usual by this factor (6 dB) cannot come from the loudspeaker.
const TOO_LOUD: f32 = 4.0;
/// Two sounds that move together, and two that do not. The test below shows what lies in between.
const TOGETHER: f32 = 0.6;
const DOUBTFUL: f32 = 0.45;
const APART: f32 = 0.25;

/// One block of 16 ms.
struct Step {
    /// What the PC played.
    played: f32,
    played_shape: Shape,
    /// The microphone as it is, and after the echo filter.
    mic: f32,
    mic_shape: Shape,
    rest: f32,
    rest_shape: Shape,
    /// Somebody spoke, so it says nothing about the room.
    speech: bool,
}

/// How the PC's sound gets back into the microphone.
#[derive(Clone, Copy, Debug)]
enum Path {
    /// So many blocks later, with this share of its power at most.
    Loud { after: usize, share: f32 },
    /// Not at all: headphones, or the sound is off.
    Silent,
}

pub(crate) struct Witness {
    fft: Fft,
    window: Vec<f32>,
    /// Where each band begins, in steps of 62.5 Hz.
    edges: [usize; BANDS + 1],
    steps: VecDeque<Step>,
    /// The first block of the speech in question, and whether Glider was speaking then.
    from: usize,
    over: bool,
    /// A copy of what was played was there, in a block that is forgotten by now.
    copied: bool,
    path: Option<Path>,
}

impl Witness {
    pub fn new() -> Witness {
        let mel = |hz: f32| 1127.0 * (1.0 + hz / 700.0).ln();
        let (low, high) = (mel(150.0), mel(6000.0));
        let hz = |i: usize| 700.0 * (((low + (high - low) * i as f32 / BANDS as f32) / 1127.0).exp() - 1.0);
        let mut edges = std::array::from_fn(|i| (hz(i) * BLOCK as f32 / 16_000.0).round() as usize);
        for i in 1..=BANDS {
            edges[i] = edges[i].max(edges[i - 1] + 1);
        }
        let window = (0..BLOCK).map(|i| 0.5 - 0.5 * (2.0 * PI * i as f32 / BLOCK as f32).cos()).collect();
        Witness { fft: Fft::new(BLOCK), window, edges, steps: VecDeque::with_capacity(KEPT + 1), from: 0, over: false, copied: false, path: None }
    }

    /// Every block while Glider speaks, and until the speech over it has ended.
    pub fn note(&mut self, mic: &[i16; BLOCK], played: &[i16; BLOCK], rest: &[i16; BLOCK], speech: bool) {
        if self.steps.len() == KEPT
            && let Some(old) = self.steps.pop_front()
        {
            // A long answer pushes out the moment in which it began.
            self.copied |= self.from <= ROOM && old.played > PLAYED;
            self.from = self.from.saturating_sub(1);
        }
        let step = Step {
            played: power(played),
            played_shape: self.shape(played),
            mic: power(mic),
            mic_shape: self.shape(mic),
            rest: power(rest),
            rest_shape: self.shape(rest),
            speech,
        };
        self.steps.push_back(step);
    }

    /// Glider is silent and so is everybody else. Only the way through the room is remembered.
    pub fn rest(&mut self) {
        if !self.steps.is_empty() {
            self.learn(self.steps.len());
            self.steps.clear();
            self.from = 0;
        }
    }

    /// Speech began so many blocks ago. `over` = Glider was still speaking.
    pub fn begin(&mut self, ago: usize, over: bool) {
        self.over = over;
        self.copied = false;
        self.from = self.steps.len().saturating_sub(ago);
        self.learn(self.from);
    }

    fn shape(&self, sound: &[i16; BLOCK]) -> Shape {
        let mut x: [C; BLOCK] = std::array::from_fn(|i| (f32::from(sound[i]) / 32768.0 * self.window[i], 0.0));
        self.fft.forward(&mut x);
        std::array::from_fn(|b| {
            let bins = &x[self.edges[b]..self.edges[b + 1]];
            let sum: f32 = bins.iter().map(|c| c.0 * c.0 + c.1 * c.1).sum();
            (sum / (bins.len() * BLOCK) as f32 + 1e-9).ln()
        })
    }

    /// Learns the way through the room from the blocks before this one, if they tell enough.
    fn learn(&mut self, to: usize) {
        let active = (0..to).filter(|t| self.steps[*t].played > PLAYED && !self.steps[*t].speech).count();
        if active < TO_LEARN {
            return;
        }
        let alike = |after: usize| {
            let pairs = (after..to).filter(|t| !self.steps[*t].speech).map(|t| (&self.steps[t].mic_shape, &self.steps[t - after].played_shape));
            together(pairs)
        };
        let best = (0..=FARTHEST).map(|after| (after, alike(after))).max_by(|a, b| a.1.total_cmp(&b.1));
        let Some((after, sure)) = best else { return };
        self.path = if sure >= TOGETHER {
            let mut shares: Vec<f32> = (after..to)
                .filter(|t| !self.steps[*t].speech && self.steps[t - after].played > PLAYED)
                .map(|t| self.steps[t].mic / self.loudest(t, after))
                .collect();
            shares.sort_by(f32::total_cmp);
            // Nearly the most that ever came back.
            shares.get(shares.len() * 9 / 10).map(|share| Path::Loud { after, share: *share })
        } else if self.is_even(to) {
            Some(Path::Silent)
        } else {
            // Something was in the microphone that does not fit. Better know nothing than something wrong.
            None
        };
    }

    /// The microphone heard the same quiet noise all the time, although the PC played.
    fn is_even(&self, to: usize) -> bool {
        let mut mic: Vec<f32> = (0..to).filter(|t| !self.steps[*t].speech).map(|t| self.steps[t].mic).collect();
        mic.sort_by(f32::total_cmp);
        mic[mic.len() * 9 / 10] < 3.0 * mic[mic.len() / 10] + 1e-9
    }

    /// The loudest sound that may be heard in this block.
    fn loudest(&self, t: usize, after: usize) -> f32 {
        let last = (t + 2).saturating_sub(after).min(self.steps.len() - 1);
        let first = (t + 1).saturating_sub(after + ROOM);
        (first..=last).map(|p| self.steps[p].played).fold(1e-12, f32::max)
    }

    pub fn whose(&self) -> Whose {
        if !self.has_copy() {
            return Whose::Unclear;
        }
        let peak = self.steps.range(self.from..).map(|s| s.rest).fold(0.0, f32::max);
        let voice: Vec<usize> = (self.from..self.steps.len()).filter(|t| self.steps[*t].rest > 0.03 * peak).collect();
        if voice.len() < ENOUGH {
            return Whose::Unclear;
        }
        // How late the sound may be. A little more than what was learned, because the laptop may have been moved.
        let (delays, reach) = match self.path {
            Some(Path::Loud { after, .. }) => (after.saturating_sub(2)..=after + 6, after),
            _ => (0..=FARTHEST, FARTHEST),
        };
        let alone = voice.iter().filter(|t| self.loudest(**t, reach) < PLAYED).count();
        let is_too_loud = |t: usize| match self.path {
            Some(Path::Loud { after, share }) => self.steps[t].rest > TOO_LOUD * share * self.loudest(t, after),
            Some(Path::Silent) => true,
            None => false,
        };
        let odd = voice.iter().filter(|t| is_too_loud(**t)).count();
        let like = |after: usize| together(voice.iter().filter(|t| **t >= after).map(|t| (&self.steps[*t].rest_shape, &self.steps[t - after].played_shape)));
        let alike = delays.map(like).fold(-1.0, f32::max);
        // What moves with the sound that was played is never the user's, however loud it is: somebody may have
        // turned the volume up.
        if alike >= TOGETHER {
            return if alone * 10 <= voice.len() * 2 { Whose::Glider } else { Whose::Unclear };
        }
        if alone * 10 >= voice.len() * 8 || (alike < DOUBTFUL && odd * 10 >= voice.len() * 7) {
            return Whose::User;
        }
        if self.path.is_some() && alike <= APART && voice.len() >= 2 * ENOUGH { Whose::User } else { Whose::Unclear }
    }

    /// What the PC played may still be in the room.
    pub fn may_sound(&self) -> bool {
        self.steps.iter().rev().take(FARTHEST + ROOM).any(|s| s.played > PLAYED)
    }

    /// Whether Windows really told what was played. If Glider was speaking when this voice began, its sound must be
    /// in the copy at that moment. A copy that has just stopped looks exactly like silence.
    fn has_copy(&self) -> bool {
        let first = if self.over { self.from.saturating_sub(ROOM) } else { 0 };
        self.copied || self.steps.range(first..).any(|s| s.played > PLAYED)
    }
}

/// How much two sounds move together, from -1 to 1. How a room colours a sound does not matter.
fn together<'a>(pairs: impl Iterator<Item = (&'a Shape, &'a Shape)>) -> f32 {
    let mut sums = [[0.0f32; 5]; BANDS];
    let mut count = 0.0f32;
    for (a, b) in pairs {
        count += 1.0;
        for (s, (a, b)) in sums.iter_mut().zip(a.iter().zip(b)) {
            for (s, v) in s.iter_mut().zip([*a, *b, a * a, b * b, a * b]) {
                *s += v;
            }
        }
    }
    if count < 2.0 {
        return 0.0;
    }
    let (mut aa, mut bb, mut ab) = (1e-6, 1e-6, 0.0);
    for [a, b, a2, b2, both] in sums {
        aa += a2 - a * a / count;
        bb += b2 - b * b / count;
        ab += both - a * b / count;
    }
    ab / (aa * bb).sqrt()
}
