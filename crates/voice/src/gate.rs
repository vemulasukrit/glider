//! Decides when somebody begins and ends to speak. Also finds a clap or a finger snap.

use std::collections::VecDeque;

use glider_core::Sound;

use crate::echo::BLOCK;
use crate::sound::power;

/// One step of the check, in seconds.
pub(crate) const STEP: f64 = BLOCK as f64 / 16_000.0;
/// Quiet for so many steps ends a stretch of speech (about 260 ms).
const END_AFTER: u32 = 16;
/// Quiet for so many steps is worth a first look at a short command (about 100 ms).
const PAUSE_AFTER: u32 = 6;
/// Speech that is so much quieter than the user's usual voice comes from somewhere else (18 dB).
const FAR: f32 = 0.016;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Edge {
    /// Speech began so many steps ago.
    Began { ago: u32 },
    /// A short quiet inside speech.
    Pause,
    Ended { ago: u32 },
    Sound(Sound),
}

pub(crate) struct Gate {
    detector: Box<earshot::Detector>,
    /// The last results of the check, newest first.
    voiced: VecDeque<bool>,
    speaking: bool,
    quiet: u32,
    /// Power of the user's usual speech. 0 = not known yet.
    usual: f32,
    /// Power and sharpness of the last steps, newest first, for claps.
    bangs: VecDeque<(f32, f32)>,
    clap_wait: u32,
}

impl Gate {
    pub fn new() -> Gate {
        Gate {
            detector: earshot::Detector::default_boxed(),
            voiced: VecDeque::from([false; 4]),
            speaking: false,
            quiet: 0,
            usual: 0.0,
            bangs: VecDeque::from([(0.0, 0.0); 12]),
            clap_wait: 0,
        }
    }

    pub fn is_speaking(&self) -> bool {
        self.speaking
    }

    /// `person` = this is not just the PC's own sound.
    pub fn step(&mut self, sound: &[i16; BLOCK], person: bool) -> Option<Edge> {
        let p = power(sound);
        let score = self.detector.predict(sound.as_slice()).as_f32();
        // Inside speech a weaker sign is enough, so soft endings are not cut off.
        let voiced = person && score > if self.speaking { 0.35 } else { 0.5 } && p > self.usual * FAR;
        self.voiced.pop_back();
        self.voiced.push_front(voiced);
        self.bangs.pop_back();
        self.bangs.push_front((p, sharpness(sound)));

        if self.speaking { self.inside(voiced, p) } else { self.outside(score, person) }
    }

    fn inside(&mut self, voiced: bool, p: f32) -> Option<Edge> {
        if voiced {
            self.quiet = 0;
            self.usual = if self.usual == 0.0 { p } else { self.usual + 0.01 * (p - self.usual) };
            return None;
        }
        self.quiet += 1;
        match self.quiet {
            PAUSE_AFTER => Some(Edge::Pause),
            END_AFTER => {
                self.speaking = false;
                self.voiced.iter_mut().for_each(|v| *v = false);
                Some(Edge::Ended { ago: END_AFTER })
            }
            _ => None,
        }
    }

    fn outside(&mut self, score: f32, person: bool) -> Option<Edge> {
        if self.voiced.iter().take(3).filter(|v| **v).count() >= 2 {
            self.speaking = true;
            self.quiet = 0;
            let ago = 1 + self.voiced.iter().rposition(|v| *v).unwrap_or(0) as u32;
            return Some(Edge::Began { ago });
        }
        self.clap(score, person).map(Edge::Sound)
    }

    /// A clap or snap is one very short, loud sound with quiet before and after it.
    fn clap(&mut self, score: f32, person: bool) -> Option<Sound> {
        const AFTER: usize = 6;
        self.clap_wait = self.clap_wait.saturating_sub(1);
        let (a, b) = (self.bangs[AFTER], self.bangs[AFTER - 1]);
        let (peak, sharp) = if a.0 > b.0 { a } else { b };
        let before = self.bangs.iter().skip(AFTER + 2).map(|b| b.0).sum::<f32>() / 4.0;
        let after = self.bangs.iter().take(3).map(|b| b.0).sum::<f32>() / 3.0;
        let short = peak > 2e-4 && peak > 60.0 * (before + 1e-7) && peak > 40.0 * (after + 1e-7);
        if self.clap_wait > 0 || !person || score > 0.5 || !short {
            return None;
        }
        self.clap_wait = 12;
        // A clap is strongest around 1 to 2 kHz, a snap around 3 kHz and higher.
        Some(if sharp > 0.9 { Sound::Snap } else { Sound::Clap })
    }
}

/// How high a sound is: power of its changes from sample to sample against its own power. A hum gives
/// nearly 0, a tone of 1.5 kHz 0.3, one of 3 kHz 1.2.
fn sharpness(sound: &[i16; BLOCK]) -> f32 {
    let changes: f32 = sound.windows(2).map(|w| (f32::from(w[1]) - f32::from(w[0])).powi(2)).sum();
    let own: f32 = sound.iter().map(|s| f32::from(*s).powi(2)).sum();
    changes / (own + 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sound::resample;
    use crate::tests::{fan, speech};

    /// One short burst that dies away, as a clap (many tones around 1.5 kHz) or a snap (higher) does.
    fn bang(tone: f32) -> Vec<i16> {
        let mut sound: Vec<i16> = fan(16_000, 60.0);
        for i in 0..400 {
            let t = i as f32 / 16_000.0;
            let mix = [0.8, 1.0, 1.27].iter().map(|k| (t * tone * k * std::f32::consts::TAU).sin()).sum::<f32>();
            sound[8_000 + i] = (mix * 7_000.0 * (-t * 250.0).exp()) as i16;
        }
        sound
    }

    fn edges(sound: &[i16]) -> Vec<Edge> {
        let mut gate = Gate::new();
        sound.chunks_exact(BLOCK).filter_map(|b| gate.step(b.try_into().unwrap(), true)).collect()
    }

    /// Made sounds only: with real hands it was never tried.
    #[test]
    fn a_clap_and_a_snap_are_told_apart() {
        assert_eq!(edges(&bang(1_400.0)), [Edge::Sound(Sound::Clap)]);
        assert_eq!(edges(&bang(3_600.0)), [Edge::Sound(Sound::Snap)]);
    }

    #[test]
    fn noise_is_not_speech_and_talk_is_not_a_clap() {
        assert_eq!(edges(&fan(16_000 * 20, 300.0)), []);
        let talk = resample(&speech("Microsoft David", "Pat kept ten tickets, cut the tape and packed it."), 48_000, 16_000);
        let mut sound = fan(16_000, 60.0);
        sound.extend(&talk);
        sound.extend(fan(16_000, 60.0));
        let all = edges(&sound);
        assert!(matches!(all.first(), Some(Edge::Began { .. })) && matches!(all.last(), Some(Edge::Ended { .. })), "{all:?}");
        assert!(!all.iter().any(|e| matches!(e, Edge::Sound(_))), "{all:?}");
    }
}
