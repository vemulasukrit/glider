//! Takes the PC's own sound out of the microphone, so Glider never hears itself, a video or a call.
//!
//! It learns how the room changes the sound between speaker and microphone (a filter over the last
//! 256 ms), subtracts that, and then says whether what is left can be a person in the room.

use std::collections::VecDeque;

use crate::sound::{C, Fft};

/// 16 ms at 16 kHz, the same step the speech check uses.
pub(crate) const BLOCK: usize = 256;
const WIDE: usize = 2 * BLOCK;
/// Only half of the numbers are needed: the other half mirrors them.
const BINS: usize = BLOCK + 1;
const PARTS: usize = 16;
/// Power of a reference that is as good as silence (about -65 dB).
const SILENT: f32 = 3e-7;

type Bins = [C; BINS];

/// One guess of the room.
struct Room {
    parts: Vec<Bins>,
    /// Smoothed power of what is left with this guess.
    left: f32,
}

impl Room {
    fn new() -> Room {
        Room { parts: vec![[(0.0, 0.0); BINS]; PARTS], left: 0.0 }
    }

    fn echo(&self, played: &VecDeque<Bins>, work: &mut [C; WIDE], fft: &Fft) -> [f32; BLOCK] {
        let mut sum = [(0.0f32, 0.0f32); BINS];
        for (w, x) in self.parts.iter().zip(played) {
            for ((s, w), x) in sum.iter_mut().zip(w).zip(x) {
                s.0 += w.0 * x.0 - w.1 * x.1;
                s.1 += w.0 * x.1 + w.1 * x.0;
            }
        }
        mirror(&sum, work);
        fft.back(work);
        std::array::from_fn(|i| work[BLOCK + i].0)
    }
}

fn mirror(half: &Bins, whole: &mut [C; WIDE]) {
    whole[..BINS].copy_from_slice(half);
    for i in 1..BLOCK {
        whole[WIDE - i] = (half[i].0, -half[i].1);
    }
}

fn mean_power(x: &[f32]) -> f32 {
    x.iter().map(|s| s * s).sum::<f32>() / x.len() as f32
}

/// The microphone after the PC's own sound was taken out.
pub(crate) struct Clean {
    pub sound: [i16; BLOCK],
    /// What is left may be a person. False = it is only the rest of the PC's own sound.
    pub person: bool,
}

pub(crate) struct Echo {
    fft: Fft,
    /// Spectra of what was played, newest first.
    played: VecDeque<Bins>,
    last_block: [f32; BLOCK],
    /// Used for the result. Only replaced when the other one is clearly better.
    good: Room,
    /// Learns all the time, also when that is wrong because somebody speaks.
    trial: Room,
    better_for: u8,
    /// Which part gets cleaned up next.
    turn: usize,
    /// Power of the PC's sound with the time a room needs to become quiet.
    tail: f32,
    /// How much of that power usually stays after subtracting.
    leak: f32,
    /// The microphone's own quiet hiss.
    hiss: f32,
}

impl Echo {
    pub fn new() -> Echo {
        Echo {
            fft: Fft::new(WIDE),
            played: std::iter::repeat_n([(0.0, 0.0); BINS], PARTS).collect(),
            last_block: [0.0; BLOCK],
            good: Room::new(),
            trial: Room::new(),
            better_for: 0,
            turn: 0,
            tail: 0.0,
            leak: 1.0,
            hiss: 1e-6,
        }
    }

    pub fn run(&mut self, mic: &[i16; BLOCK], pc: &[i16; BLOCK], speaking: bool) -> Clean {
        let pc: [f32; BLOCK] = std::array::from_fn(|i| f32::from(pc[i]) / 32768.0);
        let heard: [f32; BLOCK] = std::array::from_fn(|i| f32::from(mic[i]) / 32768.0);
        let now = mean_power(&pc);
        self.tail = now.max(self.tail * 0.93);
        if self.tail < SILENT {
            // Nothing plays, so there is nothing to take out and nothing to learn. This is the usual case.
            self.tail = 0.0;
            self.last_block = pc;
            self.note_hiss(mean_power(&heard));
            return Clean { sound: *mic, person: true };
        }

        let mut work = [(0.0f32, 0.0f32); WIDE];
        self.remember(&pc, &mut work);
        let rest = self.subtract(&heard, &mut work);
        let person = self.is_person(mean_power(&rest), now, speaking);
        Clean {
            sound: std::array::from_fn(|i| (rest[i] * 32768.0).round().clamp(-32768.0, 32767.0) as i16),
            person,
        }
    }

    fn remember(&mut self, pc: &[f32; BLOCK], work: &mut [C; WIDE]) {
        for i in 0..BLOCK {
            work[i] = (self.last_block[i], 0.0);
            work[BLOCK + i] = (pc[i], 0.0);
        }
        self.last_block = *pc;
        self.fft.forward(work);
        if let Some(mut oldest) = self.played.pop_back() {
            oldest.copy_from_slice(&work[..BINS]);
            self.played.push_front(oldest);
        }
    }

    fn subtract(&mut self, heard: &[f32; BLOCK], work: &mut [C; WIDE]) -> [f32; BLOCK] {
        let echo = self.good.echo(&self.played, work, &self.fft);
        let good: [f32; BLOCK] = std::array::from_fn(|i| heard[i] - echo[i]);
        let echo = self.trial.echo(&self.played, work, &self.fft);
        let trial: [f32; BLOCK] = std::array::from_fn(|i| heard[i] - echo[i]);
        self.learn(&trial, work);

        let raw = mean_power(heard);
        self.good.left += 0.2 * (mean_power(&good) - self.good.left);
        self.trial.left += 0.2 * (mean_power(&trial) - self.trial.left);
        if !self.trial.left.is_finite() || self.trial.left > 8.0 * raw + 1e-3 {
            self.trial = Room::new();
            self.trial.left = raw;
        }
        let better = self.trial.left < 0.8 * self.good.left && self.trial.left < raw.max(1e-9) * 2.0;
        self.better_for = if better { self.better_for + 1 } else { 0 };
        if self.better_for >= 3 {
            self.better_for = 0;
            self.good.parts.clone_from(&self.trial.parts);
            self.good.left = self.trial.left;
            return trial;
        }
        // Never make it worse than it was.
        if mean_power(&good) > raw * 1.5 { *heard } else { good }
    }

    /// Moves the trial guess a little towards what would have left less.
    fn learn(&mut self, rest: &[f32; BLOCK], work: &mut [C; WIDE]) {
        for i in 0..BLOCK {
            work[i] = (0.0, 0.0);
            work[BLOCK + i] = (rest[i], 0.0);
        }
        self.fft.forward(work);
        let mut power = [1e-2f32; BINS];
        for x in &self.played {
            for (p, x) in power.iter_mut().zip(x) {
                *p += x.0 * x.0 + x.1 * x.1;
            }
        }
        for (w, x) in self.trial.parts.iter_mut().zip(&self.played) {
            for (((w, x), e), p) in w.iter_mut().zip(x).zip(work.iter()).zip(&power) {
                let step = 0.5 / p;
                w.0 += step * (x.0 * e.0 + x.1 * e.1);
                w.1 += step * (x.0 * e.1 - x.1 * e.0);
            }
        }
        // Each part may only describe its own 16 ms. Cleaning one part per step is enough and cheap.
        let part = &mut self.trial.parts[self.turn];
        self.turn = (self.turn + 1) % PARTS;
        mirror(part, work);
        self.fft.back(work);
        work[BLOCK..].fill((0.0, 0.0));
        self.fft.forward(work);
        part.copy_from_slice(&work[..BINS]);
    }

    fn note_hiss(&mut self, power: f32) {
        self.hiss += if power < self.hiss { 0.1 } else { 0.002 } * (power - self.hiss);
        self.hiss = self.hiss.clamp(1e-9, 1e-4);
    }

    /// `speaking` = a person was there a moment ago, so less proof is needed.
    fn is_person(&mut self, left: f32, now: f32, speaking: bool) -> bool {
        let expected = self.leak * self.tail + self.hiss;
        let person = left > expected * if speaking { 1.5 } else { 4.0 };
        // Only while something is really playing. In the pauses the rest says nothing about the filter.
        if now > 0.05 * self.tail {
            let share = (left / self.tail).min(1.0);
            // Up quickly, down slowly: this follows the loud moments of what is left, not the average.
            self.leak += (share - self.leak) * if share < self.leak { 0.03 } else if person { 0.002 } else { 0.5 };
            self.leak = self.leak.clamp(1e-5, 1.0);
        }
        person
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sound::{power, resample};
    use crate::tests::{speech, through_the_room};

    #[test]
    fn the_pcs_own_sound_gets_much_softer_and_a_person_stays() {
        let down = |s: &[i16]| resample(s, 48_000, 16_000);
        let text = "The first step is to open the settings. Then look for the button on the left side of the window. After that you can go on.";
        let played = speech("Microsoft Zira", text);
        let (mic, mut pc) = (down(&through_the_room(&played, 0.6)), down(&played));
        pc.resize(mic.len(), 0);
        let mut echo = Echo::new();
        let (mut before, mut after, mut wrong) = (0.0, 0.0, 0);
        for (i, (m, p)) in mic.chunks_exact(BLOCK).zip(pc.chunks_exact(BLOCK)).enumerate() {
            let m: &[i16; BLOCK] = m.try_into().unwrap();
            let c = echo.run(m, p.try_into().unwrap(), false);
            wrong += usize::from(c.person);
            // The first second is for learning.
            if i > 62 {
                before += power(m);
                after += power(&c.sound);
            }
        }
        let better = 10.0 * (before / after).log10();
        println!("the echo is {better:.1} dB softer, {wrong} of {} blocks taken for a person", mic.len() / BLOCK);
        assert!(better > 11.0, "{better} dB");
        assert!(wrong < 8, "{wrong} blocks");
    }
}
