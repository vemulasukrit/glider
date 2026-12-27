//! One scale for everything. Spacing steps grow by 1.5, type steps by 1.18, so
//! every gap and size on screen belongs to the same family.

use crate::canvas::{Color, Hues};
use crate::text::Type;

pub const S1: f32 = 2.0;
pub const S2: f32 = 3.0;
pub const S3: f32 = 5.0;
pub const S4: f32 = 7.0;
pub const S5: f32 = 10.0;
pub const S6: f32 = 15.0;
pub const S7: f32 = 22.0;
pub const S8: f32 = 33.0;

const fn ty(size: f32, line: f32, weight: u16, track: f32) -> Type {
    Type { size, line, weight, track, mono: false, even: false }
}

pub const TINY: Type = ty(10.0, 13.0, 440, 0.0);
pub const SMALL: Type = ty(11.0, 14.5, 400, 0.0);
pub const BODY: Type = ty(12.25, 16.5, 400, 0.0);
pub const STRONG: Type = ty(12.25, 16.5, 580, 0.0);
pub const LEAD: Type = ty(13.5, 19.0, 400, 0.0);
pub const TITLE: Type = ty(16.0, 21.0, 600, -0.004);
pub const BIG: Type = ty(22.0, 28.0, 600, -0.010);
/// Money, times and other running numbers.
pub const COUNT: Type = Type { even: true, ..ty(10.5, 14.5, 500, 0.0) };
pub const CODE: Type = Type { mono: true, ..ty(11.0, 16.0, 400, 0.0) };

/// Words on near-black.
pub const INK: Color = Color([1.0, 1.0, 1.0, 0.93]);
pub const INK2: Color = Color([1.0, 1.0, 1.0, 0.60]);
pub const INK3: Color = Color([1.0, 1.0, 1.0, 0.38]);
pub const LINE: Color = Color([1.0, 1.0, 1.0, 0.09]);
pub const LIFT: Color = Color([1.0, 1.0, 1.0, 0.055]);
pub const LIFT2: Color = Color([1.0, 1.0, 1.0, 0.105]);

/// What is on, chosen or moving in the window. White, not a colour.
pub const ACCENT: Color = Color::hex(0xECEDEE);
/// The only colours in the window are signals, and they stay small.
pub const CORAL: Color = Color::hex(0xE58B7B);
pub const AMBER: Color = Color::hex(0xDDB67A);
pub const GREEN: Color = Color::hex(0x8DB596);
pub const NIGHT: Color = Color::hex(0x0D0D0E);
pub const PANEL: Color = Color::hex(0x1A1A1B);

/// Glider's own colour: the orb, its ink, the light in its pointer. The main window
/// stays white and grey.
pub const OWN: Color = Color::hex(0xE0744F);

// Glass gradients for the orb, one for each mood: deep, body, light, pale edge.

/// Claude's own clay. Listening, resting and everything ordinary.
pub const CLAY: Hues = Hues::new(0xA83A16, 0xDC6F49, 0xFFA883, 0xFFF1E8);
/// Thinking.
pub const EMBER: Hues = Hues::new(0xC24C22, 0xF08A5F, 0xFFC9A6, 0xFFF8F1);
/// Something went wrong. Red, well away from the clay.
pub const RUBY: Hues = Hues::new(0x7E0A10, 0xCF2230, 0xF7685E, 0xFFE3DE);
/// The user has the mouse.
pub const DUSK: Hues = Hues::new(0x6E3324, 0xA85F49, 0xCF917B, 0xF6E4DB);
