//! Sound that waited for the call to open is sent a little faster than life, so the call catches up. The
//! pitch stays: a few milliseconds are taken out where the sound repeats itself anyway, and the cut is
//! faded over.

use std::collections::VecDeque;

/// 20 ms at 16 kHz, what one packet of the call holds.
pub(crate) const PACKET: usize = 320;
/// The cut is faded over 8 ms.
const FADE: usize = 128;
/// So much may be taken out at once: one swing of a voice between 80 and 400 Hz.
const LEAST: usize = 40;
const MOST: usize = 200;

pub(crate) struct Faster {
    times: f32,
    /// How many samples it is behind the wanted speed.
    owed: f32,
}

impl Faster {
    pub fn new(times: f32) -> Faster {
        Faster { times: times.clamp(1.0, 2.0), owed: 0.0 }
    }

    /// The next 20 ms. None = nothing waits, so silence is sent. `whole` = the sentence is complete. Before
    /// that a packet that is only half full waits, or there would be a hole in the middle of a word.
    pub fn next(&mut self, waiting: &mut VecDeque<i16>, whole: bool) -> Option<[i16; PACKET]> {
        if waiting.is_empty() || (!whole && waiting.len() < PACKET) {
            self.owed = 0.0;
            return None;
        }
        let sound = waiting.make_contiguous();
        // With hardly anything waiting it has caught up.
        if sound.len() > 3 * PACKET {
            self.owed += PACKET as f32 * (self.times - 1.0);
        }
        let mut out = [0; PACKET];
        let skip = if self.owed >= LEAST as f32 && sound.len() >= PACKET + MOST { best_cut(sound) } else { 0 };
        for (i, o) in out.iter_mut().enumerate() {
            let new = f32::from(sound.get(i + skip).copied().unwrap_or(0));
            let old = f32::from(sound.get(i).copied().unwrap_or(0));
            let share = (i as f32 / FADE as f32).min(1.0);
            *o = (old + (new - old) * share) as i16;
        }
        self.owed -= skip as f32;
        waiting.drain(..(PACKET + skip).min(waiting.len()));
        Some(out)
    }
}

/// How many samples to leave out so that the sound after the cut fits best to the sound before it.
fn best_cut(sound: &[i16]) -> usize {
    let first = &sound[..FADE];
    let fit = |skip: usize| {
        let there = &sound[skip..skip + FADE];
        let (mut both, mut own) = (0.0f32, 1.0f32);
        for (a, b) in first.iter().zip(there) {
            let (a, b) = (f32::from(*a), f32::from(*b));
            both += a * b;
            own += b * b;
        }
        both / own.sqrt()
    };
    (LEAST..=MOST).map(|s| (s, fit(s))).max_by(|a, b| a.1.total_cmp(&b.1)).map_or(LEAST, |b| b.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(sound: &[i16]) -> Vec<i16> {
        let mut waiting: VecDeque<i16> = sound.iter().copied().collect();
        let mut f = Faster::new(1.25);
        std::iter::from_fn(|| f.next(&mut waiting, true)).flatten().collect()
    }

    #[test]
    fn a_quarter_faster_with_the_same_pitch() {
        // Four seconds of a tone of 200 Hz.
        let tone: Vec<i16> = (0..64_000).map(|i| ((i as f32 / 16_000.0 * 200.0 * std::f32::consts::TAU).sin() * 8_000.0) as i16).collect();
        let fast = run(&tone);
        let times = tone.len() as f32 / fast.len() as f32;
        assert!((1.2..1.27).contains(&times), "{times}");
        let up = |s: &[i16]| s.windows(2).filter(|w| w[0] < 0 && w[1] >= 0).count() as f32 / s.len() as f32 * 16_000.0;
        assert!((up(&fast) - 200.0).abs() < 4.0, "{} Hz", up(&fast));
        // No clicks: a cut never jumps further than the tone itself moves.
        let jump = fast[..fast.len() - PACKET].windows(2).map(|w| (i32::from(w[1]) - i32::from(w[0])).abs()).max().unwrap();
        assert!(jump < 900, "{jump}");
    }

    #[test]
    fn live_sound_is_not_changed() {
        let sound: Vec<i16> = (0..PACKET as i16 * 2).collect();
        assert_eq!(run(&sound), sound);
        assert_eq!(Faster::new(1.25).next(&mut VecDeque::from([5; 10]), false), None, "the rest of the word is still to come");
        assert_eq!(run(&[5; 10])[..12], [5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 0, 0]);
    }
}
