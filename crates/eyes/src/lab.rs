//! Making pictures and painting backdrops.
//!
//! This has a device of its own. The one that reads the screen is locked by Windows while it
//! waits for the next change, which can take forever.

use std::sync::{Arc, Weak};
use std::time::Duration;

use anyhow::{Result, ensure};
use glider_core::Area;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D11::{ID3D11PixelShader, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_FORMAT_R16G16B16A16_FLOAT};

use crate::card::{COLOURS, COMPARE, Card, Handle, Numbers, PLACE, Pass, SHRINK_X, SHRINK_Y, Sheet, Tray, Turns};
use crate::lock::Patience;
use crate::memory::Seen;
use crate::port::{Trouble, whole};
use crate::still::{Still, clip, empty};

pub(crate) struct Lab {
    card: Card,
    place: ID3D11PixelShader,
    shrink_x: ID3D11PixelShader,
    shrink_y: ID3D11PixelShader,
    compare: ID3D11PixelShader,
    /// Everything was used once already.
    warm: bool,
    stills: Vec<Opened>,
    // Textures to use again, so that the next picture needs no new memory.
    shots: Vec<Sheet>,
    trays: Vec<Tray>,
    middle: Option<Sheet>,
    small: Option<Sheet>,
}

/// A still as this device sees it.
struct Opened {
    id: u64,
    origin: Weak<Still>,
    sheet: Sheet,
    turns: Turns,
}

/// Part of a screen at one moment. Nobody else can change it any more.
pub(crate) struct Shot {
    /// The device it was made on.
    pub card: u64,
    pub sheet: Sheet,
    pub w: i32,
    pub h: i32,
}

/// How part of a shot is shrunk. `start` and `stride` are in pixels of the shot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Shrink {
    pub w: i32,
    pub h: i32,
    pub start: [f32; 2],
    pub stride: [f32; 2],
}

impl Shrink {
    /// The box of pixels to copy, if this does not shrink at all.
    fn as_copy(&self, shot: &Shot) -> Option<RECT> {
        let (left, top) = (self.start[0] as i32, self.start[1] as i32);
        let area = RECT { left, top, right: left + self.w, bottom: top + self.h };
        let exact = self.stride == [1.0, 1.0] && self.start == [left as f32, top as f32];
        (exact && clip(&area, shot.w, shot.h) == area).then_some(area)
    }

    /// The same, but starting further inside of the shot.
    pub fn moved(self, x: i32, y: i32) -> Shrink {
        Shrink { start: [self.start[0] + x as f32, self.start[1] + y as f32], ..self }
    }
}

/// The texture behind a [`crate::Backdrop`], as its painter sees it.
pub(crate) struct Canvas {
    /// The graphics card it is on, and the device that made it.
    pub luid: i64,
    card: u64,
    pub handle: Handle,
    sheet: Sheet,
    turns: Turns,
}

impl Lab {
    pub fn new(card: Card) -> Result<Lab> {
        Ok(Lab {
            place: card.shader(PLACE)?,
            shrink_x: card.shader(SHRINK_X)?,
            shrink_y: card.shader(SHRINK_Y)?,
            compare: card.shader(COMPARE)?,
            warm: false,
            stills: Vec::new(),
            shots: Vec::new(),
            trays: Vec::new(),
            middle: None,
            small: None,
            card,
        })
    }

    /// Makes a tiny picture that nobody sees. The graphics driver only gets a shader ready when it
    /// is used for the first time, and that takes long.
    pub fn warm_up(&mut self) -> Result<()> {
        const SIDE: i32 = 64;
        const LIMIT: Duration = Duration::from_secs(2);
        if std::mem::replace(&mut self.warm, true) {
            return Ok(());
        }
        let sheet = || Sheet::new(&self.card, SIDE as u32, SIDE as u32, COLOURS);
        let (one, two) = (sheet()?, sheet()?);
        self.card.draw(&Pass {
            shader: &self.place,
            source: &one.view,
            newer: None,
            target: &two.target,
            parts: &[whole(SIDE, SIDE)],
            numbers: Numbers { last: [SIDE - 1; 2], ..Numbers::default() },
        });
        let shot = Shot { card: self.card.id, sheet: two, w: SIDE, h: SIDE };
        let half = Shrink { w: SIDE / 2, h: SIDE / 2, start: [0.0; 2], stride: [2.0; 2] };
        let tray = self.develop(&shot, &half)?;
        let seen = self.remember(Area::new(0, 0, SIDE, SIDE), &shot)?;
        seen.compare(&self.card, &shot)?;
        ensure!(tray.wait(LIMIT) && seen.wait(LIMIT), "the graphics card does not answer");
        seen.differences(&self.card)?;
        self.read(tray, half.w, half.h, |_, _| ())
    }

    /// Keeps a copy of a shot to compare later ones with.
    pub fn remember(&self, area: Area, shot: &Shot) -> Result<Seen> {
        self.same_device(shot.card)?;
        Seen::new(&self.card, &self.compare, area, shot)
    }

    pub fn alive(&self) -> bool {
        self.card.alive()
    }

    pub fn card(&self) -> &Card {
        &self.card
    }

    /// Freezes part of a screen. `None` if the still was busy for longer than `patience`.
    pub fn shoot(&mut self, still: &Arc<Still>, area: RECT, patience: Patience) -> Result<Option<Shot>> {
        let area = clip(&area, still.w, still.h);
        let (w, h) = (area.right - area.left, area.bottom - area.top);
        let sheet = match take_roomy(&mut self.shots, |s| s.has_room(w as u32, h as u32)) {
            Some(sheet) => sheet,
            None => Sheet::new(&self.card, w as u32, h as u32, COLOURS)?,
        };
        let n = self.open(still)?;
        let turns = &self.stills[n].turns;
        let Some(turn) = patience.wait_with(|limit| turns.take(limit))? else { return Ok(None) };
        self.card.copy(&self.stills[n].sheet.texture, area, &sheet.texture, 0, 0);
        drop(turn);
        Ok(Some(Shot { card: self.card.id, sheet, w, h }))
    }

    /// Paints private boxes black. Nothing of them can shine through later, because the shrinking
    /// only ever sees black there.
    pub fn blacken(&self, shot: &Shot, black: &[RECT]) -> Result<()> {
        self.same_device(shot.card)?;
        let black: Vec<RECT> = black.iter().map(|b| clip(b, shot.w, shot.h)).filter(|b| !empty(b)).collect();
        if !black.is_empty() {
            unsafe { self.card.context.ClearView(&shot.sheet.target, &[0.0, 0.0, 0.0, 1.0], Some(&black)) };
        }
        Ok(())
    }

    /// Shrinks part of a shot and starts bringing it into memory.
    pub fn develop(&mut self, shot: &Shot, to: &Shrink) -> Result<Tray> {
        self.same_device(shot.card)?;
        let tray = self.tray(to.w, to.h)?;
        if let Some(area) = to.as_copy(shot) {
            tray.fill(&self.card, &shot.sheet.texture, area);
        } else {
            let small = self.shrink(shot, to)?;
            tray.fill(&self.card, &small, whole(to.w, to.h));
        }
        tray.send(&self.card)?;
        Ok(tray)
    }

    /// Takes back a shot that nobody needs any more, to use its memory again.
    pub fn reuse(&mut self, shot: Shot) {
        if shot.card == self.card.id {
            self.shots.push(shot.sheet);
        }
    }

    fn shrink(&mut self, shot: &Shot, to: &Shrink) -> Result<ID3D11Texture2D> {
        // First sideways, then downwards: that needs far fewer steps than both at once.
        let last = [shot.w - 1, shot.h - 1];
        let numbers = Numbers { last, start: to.start, stride: to.stride, ..Numbers::default() };
        let (w, h) = (to.w as u32, to.h as u32);
        // Only the rows that the second step looks at.
        let (top, bottom) = (to.start[1] - 2.0 * to.stride[1], to.start[1] + (h as f32 + 2.0) * to.stride[1]);
        let rows = RECT { left: 0, top: top.floor() as i32, right: to.w, bottom: bottom.ceil() as i32 };
        let middle = roomy(&self.card, &mut self.middle, w, shot.h as u32, DXGI_FORMAT_R16G16B16A16_FLOAT)?;
        self.card.draw(&Pass {
            shader: &self.shrink_x,
            source: &shot.sheet.view,
            newer: None,
            target: &middle.target,
            parts: &[clip(&rows, to.w, shot.h)],
            numbers,
        });
        let small = roomy(&self.card, &mut self.small, w, h, COLOURS)?;
        self.card.draw(&Pass {
            shader: &self.shrink_y,
            source: &middle.view,
            newer: None,
            target: &small.target,
            parts: &[whole(to.w, to.h)],
            numbers,
        });
        Ok(small.texture.clone())
    }

    /// Hands out the finished rows of a tray. Wait for the tray first: this would wait, too, but
    /// keep everybody else from using the lab meanwhile.
    pub fn read(&mut self, tray: Tray, w: i32, h: i32, each: impl FnMut(usize, &[u8])) -> Result<()> {
        self.same_device(tray.card)?;
        tray.read(&self.card, w as usize * 4, h as usize, each)?;
        self.trays.push(tray);
        Ok(())
    }

    /// Makes the texture for a backdrop.
    pub fn canvas(&self, w: u32, h: u32) -> Result<Canvas> {
        let (sheet, handle) = Sheet::shared(&self.card, w, h)?;
        Ok(Canvas { luid: self.card.luid, card: self.card.id, handle, turns: Turns::of(&sheet.texture)?, sheet })
    }

    /// Copies what is at `(x, y)` on the screen into a backdrop. Outside of the screen its edge
    /// repeats. False if somebody else was busy with one of the textures for too long.
    pub fn paint(&mut self, still: &Arc<Still>, x: i32, y: i32, canvas: &Canvas, patience: Duration) -> Result<bool> {
        self.same_device(canvas.card)?;
        let n = self.open(still)?;
        let Some(_canvas_turn) = canvas.turns.take(patience)? else { return Ok(false) };
        let Some(_still_turn) = self.stills[n].turns.take(patience)? else { return Ok(false) };
        self.place(n, still, x, y, &canvas.sheet);
        Ok(true)
    }

    /// The same for a backdrop on another graphics card: the pixels go through memory.
    pub fn cut(&mut self, still: &Arc<Still>, x: i32, y: i32, size: (u32, u32), patience: Duration) -> Result<Option<Tray>> {
        let (w, h) = (size.0 as i32, size.1 as i32);
        let n = self.open(still)?;
        let sheet = Sheet::new(&self.card, size.0, size.1, COLOURS)?;
        let tray = self.tray(w, h)?;
        {
            let Some(_turn) = self.stills[n].turns.take(patience)? else { return Ok(None) };
            self.place(n, still, x, y, &sheet);
        }
        tray.fill(&self.card, &sheet.texture, whole(w, h));
        tray.send(&self.card)?;
        Ok(Some(tray))
    }

    /// Fills a backdrop with pixels from memory.
    pub fn fill(&self, canvas: &Canvas, pixels: &[u8], patience: Duration) -> Result<bool> {
        self.same_device(canvas.card)?;
        let row = canvas.sheet.w * 4;
        ensure!(pixels.len() == (row * canvas.sheet.h) as usize, "the pixels do not fit the backdrop");
        let Some(_turn) = canvas.turns.take(patience)? else { return Ok(false) };
        unsafe {
            self.card.context.UpdateSubresource(&canvas.sheet.texture, 0, None, pixels.as_ptr().cast(), row, 0);
        }
        Ok(true)
    }

    /// After the graphics driver started over there is a new lab, but somebody may still come with
    /// things from the old one. Windows does not check that.
    pub fn same_device(&self, card: u64) -> Result<()> {
        ensure!(card == self.card.id, Trouble::Device);
        Ok(())
    }

    fn place(&self, n: usize, still: &Still, x: i32, y: i32, to: &Sheet) {
        self.card.draw(&Pass {
            shader: &self.place,
            source: &self.stills[n].sheet.view,
            newer: None,
            target: &to.target,
            parts: &[whole(to.w as i32, to.h as i32)],
            numbers: Numbers { from: [x, y], last: [still.w - 1, still.h - 1], ..Numbers::default() },
        });
    }

    /// Gives back the memory that only makes the next picture faster.
    pub fn rest(&mut self) {
        self.stills.retain(|s| s.origin.strong_count() > 0);
        self.shots.clear();
        self.trays.clear();
        self.middle = None;
        self.small = None;
        self.card.trim();
    }

    /// Finds a still among the opened ones, or opens it.
    fn open(&mut self, still: &Arc<Still>) -> Result<usize> {
        self.stills.retain(|s| s.origin.strong_count() > 0);
        if let Some(n) = self.stills.iter().position(|s| s.id == still.id) {
            return Ok(n);
        }
        let sheet = Sheet::open(&self.card, &still.handle)?;
        let turns = Turns::of(&sheet.texture)?;
        self.stills.push(Opened { id: still.id, origin: Arc::downgrade(still), sheet, turns });
        Ok(self.stills.len() - 1)
    }

    fn tray(&mut self, w: i32, h: i32) -> Result<Tray> {
        let (w, h) = (w as u32, h as u32);
        match take_roomy(&mut self.trays, |t| t.w >= w && t.h >= h) {
            Some(tray) => Ok(tray),
            None => Tray::new(&self.card, w, h, COLOURS),
        }
    }
}

/// Takes the first thing that is large enough. The others are too small for what is asked these
/// days, so they go.
fn take_roomy<T>(kept: &mut Vec<T>, fits: impl Fn(&T) -> bool) -> Option<T> {
    let found = kept.iter().position(fits).map(|n| kept.swap_remove(n));
    kept.clear();
    found
}

/// The sheet in `kept` if it is large enough, otherwise a new one.
fn roomy<'a>(card: &Card, kept: &'a mut Option<Sheet>, w: u32, h: u32, format: DXGI_FORMAT) -> Result<&'a Sheet> {
    let sheet = match kept.take().filter(|s| s.has_room(w, h)) {
        Some(sheet) => sheet,
        None => Sheet::new(card, w, h, format)?,
    };
    Ok(kept.insert(sheet))
}
