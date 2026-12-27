//! The orb: four petals of glass, always full of Claude's clay, with the dark arrow
//! floating inside. While Glider thinks it rolls over, petal by petal.
//! It never lies about the microphone: closed into a still pebble without light around
//! it means that nobody is listening; open petals that glow and breathe mean it is on.

use std::f32::consts::FRAC_PI_2;

use glider_ui::theme::*;
use glider_ui::{Canvas, Hues, Orb, Spring};

use crate::mark::{Pose, REST};

/// What the orb is busy with. How loud somebody speaks comes on top of this.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mood {
    /// Awake with nothing to do.
    #[default]
    Calm,
    /// Waiting for the model.
    Thinking,
    /// Doing things on the screen.
    Working,
    /// Waiting for a word from the user.
    Asking,
    /// The user has the mouse; Glider holds still.
    Yours,
    Done,
    Trouble,
}

impl Mood {
    pub fn hues(self) -> Hues {
        match self {
            // Clay is its colour. Only a real change of state tints it.
            Mood::Calm | Mood::Working | Mood::Asking | Mood::Done => CLAY,
            Mood::Thinking => EMBER,
            Mood::Yours => DUSK,
            Mood::Trouble => RUBY,
        }
    }
}

/// What the orb should show. The bar fills this in every frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct Feel {
    pub mood: Mood,
    pub mic: bool,
    /// How loud the user is, and how loud Glider's own voice is, 0 to 1.
    pub voice: f32,
    pub speaking: f32,
    /// The glider has flown out onto the screen.
    pub away: bool,
    pub radius: f32,
}

/// How often the orb wants to be painted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Beat {
    /// Nothing moves. Paint again only when something changes.
    Still,
    /// Slow drifting. A few frames a second are enough.
    Slow,
    Full,
}

/// The orb between two frames. Everything is a spring, so any state can turn
/// into any other one half-way through.
pub struct Life {
    r: Spring,
    awake: Spring,
    voice: Spring,
    speaking: Spring,
    comet: Spring,
    halo: Spring,
    hues: Hues,
    home: Spring,
    nod: Spring,
    stir: Spring,
    /// The pebble rolls in quarter turns. `next` is when it tips over again.
    roll: Spring,
    next: f32,
    open: Spring,
    flow: f32,
    phase: f32,
    time: f32,
    mood: Mood,
    since: f32,
    quiet: f32,
}

impl Life {
    pub fn new(radius: f32) -> Life {
        Life {
            r: Spring::new(radius, 0.40, 0.66),
            awake: Spring::new(0.0, 0.62, 1.0),
            voice: Spring::new(0.0, 0.13, 1.0),
            speaking: Spring::new(0.0, 0.16, 1.0),
            comet: Spring::new(0.0, 0.34, 1.0),
            halo: Spring::new(0.0, 0.40, 1.0),
            hues: CLAY,
            home: Spring::new(1.0, 0.30, 0.74),
            nod: Spring::new(0.0, 0.46, 0.55),
            stir: Spring::new(0.3, 0.60, 1.0),
            roll: Spring::new(0.0, 0.62, 0.70),
            next: 0.0,
            open: Spring::new(0.55, 0.44, 0.58),
            flow: 11.0,
            phase: 0.0,
            time: 0.0,
            mood: Mood::Calm,
            since: 9.0,
            quiet: 0.0,
        }
    }

    pub fn radius(&self) -> f32 {
        self.r.x
    }

    pub fn hues(&self) -> Hues {
        self.hues
    }

    /// 1 = the glider is in the orb, 0 = it is out on the screen.
    pub fn home(&self) -> f32 {
        self.home.x.clamp(0.0, 1.0)
    }

    fn aim(&mut self, f: &Feel) {
        if f.mood != self.mood {
            self.mood = f.mood;
            self.since = 0.0;
            if f.mood == Mood::Asking {
                self.nod.v += 5.0; // Tilts its head, like somebody who is curious.
            }
        }
        let voice = if f.mic { f.voice.clamp(0.0, 1.0) } else { 0.0 };
        self.voice.to = voice;
        self.speaking.to = f.speaking.clamp(0.0, 1.0);
        self.awake.to = f.mic as u8 as f32;
        self.home.to = !f.away as u8 as f32;
        let (comet, pause, stir) = match f.mood {
            Mood::Thinking => (1.0, 0.95, 1.9),
            Mood::Working => (0.55, 2.4, 1.3),
            Mood::Yours => (0.0, 0.0, 0.20),
            _ => (0.0, 0.0, 0.70),
        };
        self.comet.to = comet;
        self.open.to = match f.mood {
            _ if !f.mic && comet == 0.0 => 0.55,
            Mood::Yours => 0.60,
            Mood::Trouble => 0.70,
            Mood::Working => 0.85,
            _ => 1.0 + 0.15 * voice.max(self.speaking.to),
        };
        if pause == 0.0 {
            self.next = self.time + 0.25;
        } else if self.time >= self.next {
            self.roll.to += FRAC_PI_2;
            self.next = self.time + pause;
        }
        self.stir.to = stir + voice * 2.6 + self.speaking.to * 1.4;
        let beat = if f.mood == Mood::Asking { 0.16 * (self.time * 3.4).sin() + 0.12 } else { 0.0 };
        self.halo.to = if f.mic { 0.26 + 0.34 * voice + 0.30 * self.speaking.to + beat } else { 0.0 };
        self.r.to = f.radius * (1.0 + 0.13 * voice + 0.07 * self.speaking.to);
        self.quiet = if voice + self.speaking.to + comet > 0.02 { 0.0 } else { self.quiet };
    }

    /// Moves everything on. Says how soon the next frame is needed.
    pub fn step(&mut self, f: &Feel, dt: f32, still: bool) -> Beat {
        self.aim(f);
        self.since += dt;
        self.quiet += dt;
        self.time += dt;
        let mut moving = false;
        for s in [
            &mut self.r,
            &mut self.awake,
            &mut self.voice,
            &mut self.speaking,
            &mut self.comet,
            &mut self.halo,
            &mut self.home,
            &mut self.nod,
            &mut self.stir,
            &mut self.roll,
            &mut self.open,
        ] {
            if still {
                s.snap(s.to);
            } else {
                moving |= s.step(dt);
            }
        }
        let want = self.mood.hues();
        if still {
            self.hues = want;
        }
        // Colours drift over instead of switching.
        self.hues = self.hues.mix(want, 1.0 - (-dt * 7.5).exp());
        self.flow += dt * self.stir.x;
        self.phase += dt * (1.6 + 6.0 * self.voice.x);
        if still {
            return Beat::Still;
        }
        let busy = moving || self.comet.x > 0.01 || self.voice.x > 0.01 || self.speaking.x > 0.01 || self.since < 0.8 || f.mood == Mood::Asking;
        match (busy, self.awake.x > 0.01) {
            (true, _) => Beat::Full,
            // After a while of silence even the slow currents stop, so waiting costs nothing.
            (false, true) if self.quiet < 20.0 => Beat::Slow,
            _ => Beat::Still,
        }
    }

    fn wobble(&self) -> f32 {
        self.voice.x * 6.0 + self.speaking.x * 3.0 + 0.8 * self.awake.x + self.r.v.abs().min(120.0) * 0.012
    }

    /// Radius with the slow breathing of somebody who is awake.
    fn breathing(&self) -> f32 {
        self.r.x + 0.55 * self.awake.x * (self.time * 1.55).sin()
    }

    /// Paints the petals and the arrow inside it.
    pub fn paint(&self, c: &mut Canvas, x: f32, y: f32) {
        let r = self.breathing();
        let flash = if self.mood == Mood::Done { (1.0 - self.since / 0.7).clamp(0.0, 1.0).powi(2) } else { 0.0 };
        let (sign, round, half) = self.arrow(x, y, r);
        let orb = Orb {
            at: (x, y),
            r,
            wobble: self.wobble(),
            phase: self.phase,
            flow: self.flow,
            halo: self.halo.x + flash * 0.5,
            voice: self.voice.x,
            speaking: self.speaking.x,
            awake: self.awake.x,
            head: self.roll.x + (self.time * 0.8).sin() * 0.045 * self.awake.x,
            busy: self.comet.x,
            open: self.open.x,
            hues: self.hues,
            flash: flash * 0.8,
        };
        // While the pointer is out on the screen its place stays visible, but faint.
        c.orb(&orb, &sign, round, half, 0.42 + 0.58 * self.home());
    }

    fn arrow(&self, x: f32, y: f32, r: f32) -> (Vec<[f32; 2]>, f32, f32) {
        let calm = self.awake.x;
        let float = (self.time * 1.7).sin() * 0.45 * calm - self.voice.x * 0.9;
        let heading = REST + self.nod.x * 0.35 + (self.time * 0.9).sin() * 0.05 * calm;
        Pose::around(x, y + float, r * 0.68, heading).shape()
    }
}
