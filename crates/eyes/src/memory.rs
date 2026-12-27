//! What somebody has seen of the screen so far, to show them only what is new.

use std::time::Duration;

use anyhow::Result;
use glider_core::{Area, Picture};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D11::ID3D11PixelShader;

use crate::LookTime;
use crate::card::{COLOURS, Card, Sheet};
use crate::grid::Grid;
use crate::lab::Shot;
use crate::marks::{Marker, cells_of};
use crate::motion::is_caret;
use crate::port::whole;
use crate::screens::{area, rect_on};
use crate::still::{bounds, empty};

/// Changes that are up to two cells apart are one: words of a line, letters of a word.
const REACH: usize = 2;
/// More places where a caret blinks than this are not worth remembering.
const CARETS: usize = 16;

/// Everything one conversation has been shown of the screen, pixel by pixel.
///
/// Start with an empty one and hand it to [`crate::ScreenEyes::look_again`] for every step. It
/// takes as much memory on the graphics card as the screen has pixels, so drop it when done.
#[derive(Default)]
pub struct Memory {
    covers: Area,
    screens: Vec<Seen>,
    /// Where a caret was shown or hidden before. It will blink there.
    carets: Vec<Area>,
}

/// What is new since the last look.
#[derive(Clone, Debug, Default)]
pub struct Change {
    /// The parts of the desktop that look different now. Empty if nothing does. The first time it
    /// is everything.
    pub areas: Vec<Area>,
    /// They show all of the areas with a little around them, usually one, at most three. Each one
    /// knows which part of the desktop it covers.
    pub pictures: Vec<Picture>,
    /// There is one picture and it shows everything that was asked for, because it is the first,
    /// or because so much changed.
    pub whole: bool,
    pub time: LookTime,
}

/// What was shown of one screen.
pub(crate) struct Seen {
    /// The part of the desktop.
    area: Area,
    /// The device it is on.
    card: u64,
    sheet: Sheet,
    marker: Marker,
}

impl Memory {
    /// Call this when the model does not have the earlier pictures any more, for example after its
    /// conversation was shortened. The next look shows everything again.
    pub fn forget(&mut self) {
        *self = Memory::default();
    }

    /// True if these shots can be compared to what was seen before.
    pub(crate) fn knows<'a>(&self, covers: Area, shots: impl ExactSizeIterator<Item = (Area, &'a Shot)>) -> bool {
        !self.screens.is_empty()
            && self.covers == covers
            && self.screens.len() == shots.len()
            && self.screens.iter().zip(shots).all(|(seen, (area, shot))| seen.area == area && seen.card == shot.card)
    }

    pub(crate) fn screens(&self) -> &[Seen] {
        &self.screens
    }

    /// From now on this is what was seen.
    pub(crate) fn begin(&mut self, covers: Area, screens: Vec<Seen>) {
        *self = Memory { covers, screens, carets: Vec::new() };
    }

    /// A caret is news the first time it shows up somewhere: it means that the user can type
    /// there now. After that it only blinks.
    pub(crate) fn judge(&self, change: Area, scale: f32) -> Novelty {
        if self.carets.contains(&change) {
            Novelty::Blinking
        } else if is_caret(&whole(change.w, change.h), scale) {
            Novelty::Caret
        } else {
            Novelty::New
        }
    }

    /// These carets were shown, so from now on they may blink.
    pub(crate) fn expect_carets(&mut self, carets: Vec<Area>) {
        self.carets.extend(carets);
        let too_many = self.carets.len().saturating_sub(CARETS);
        self.carets.drain(..too_many);
    }
}

/// What a change means to somebody who has seen the screen before.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Novelty {
    New,
    Caret,
    Blinking,
}

impl Seen {
    /// Remembers all of a shot.
    pub fn new(card: &Card, compare: &ID3D11PixelShader, area: Area, shot: &Shot) -> Result<Seen> {
        let sheet = Sheet::new(card, shot.w as u32, shot.h as u32, COLOURS)?;
        let seen = Seen { area, card: card.id, sheet, marker: Marker::new(card, compare, shot.w, shot.h)? };
        card.copy(&shot.sheet.texture, whole(shot.w, shot.h), &seen.sheet.texture, 0, 0);
        Ok(seen)
    }

    /// Remembers this part of a shot as well, given in desktop positions.
    pub fn add(&self, card: &Card, shot: &Shot, part: Area) {
        let part = rect_on(self.area, part.intersect(self.area));
        if !empty(&part) {
            card.copy(&shot.sheet.texture, part, &self.sheet.texture, part.left as u32, part.top as u32);
        }
    }

    /// Starts comparing a shot to what was seen.
    pub fn compare(&self, card: &Card, shot: &Shot) -> Result<()> {
        self.marker.compare(card, &self.sheet.view, (&shot.sheet.view, 0), (shot.w, shot.h), &self.cells());
        self.marker.send(card)
    }

    pub fn wait(&self, limit: Duration) -> bool {
        self.marker.wait(limit)
    }

    /// What is different, after [`Seen::wait`]: at most one box per cell, counted from the corner of
    /// the shot.
    pub fn differences(&self, card: &Card) -> Result<Vec<RECT>> {
        self.marker.read(card, &self.cells())
    }

    fn cells(&self) -> [RECT; 1] {
        [cells_of(&whole(self.area.w, self.area.h))]
    }

    /// Puts differences together that belong together, as parts of the desktop.
    pub fn group(&self, differences: &[RECT]) -> Vec<Area> {
        let on_desktop = |group: Vec<RECT>| {
            let a = area(&bounds(&group));
            Area::new(a.x + self.area.x, a.y + self.area.y, a.w, a.h)
        };
        Grid::new(self.area.w, self.area.h, REACH).groups(differences).into_iter().map(on_desktop).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_caret_is_news_once_per_place() {
        let mut memory = Memory::default();
        let caret = Area::new(-500, 300, 3, 30);
        assert_eq!(memory.judge(caret, 1.5), Novelty::Caret);
        assert_eq!(memory.judge(caret, 1.5), Novelty::Caret, "it was not shown yet");
        memory.expect_carets(vec![caret]);
        assert_eq!(memory.judge(caret, 1.5), Novelty::Blinking);
        assert_eq!(memory.judge(Area::new(-480, 300, 3, 30), 1.5), Novelty::Caret, "another place");
        assert_eq!(memory.judge(Area::new(-500, 300, 14, 30), 1.5), Novelty::New, "a letter");
        memory.expect_carets((0..100).map(|n| Area::new(n * 10, 0, 2, 20)).collect());
        assert_eq!(memory.carets.len(), CARETS);
        assert_eq!(memory.judge(caret, 1.5), Novelty::Caret, "forgotten after many others");
    }
}
