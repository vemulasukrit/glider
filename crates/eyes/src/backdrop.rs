//! A live copy of one part of the desktop, which the interface uses as glass.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Result, ensure};
use glider_core::Area;
use windows::Win32::Foundation::{HANDLE, RECT};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Device1, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::core::Interface;

use crate::ScreenEyes;
use crate::card::{Turns, luid_number, text};
use crate::lab::Canvas;
use crate::lock::lock;
use crate::screens::rect_on;

/// What `changed` is: a way to say "there are new pixels, draw again".
pub(crate) type Changed = Arc<dyn Fn() + Send + Sync>;

/// A shared texture with a live copy of one part of the desktop.
///
/// The texture is `B8G8R8A8_UNORM`, opaque, and guarded by a keyed mutex with key 0 on both
/// sides. [`Backdrop::open`] takes care of that. Dropping the backdrop ends the copying.
pub struct Backdrop {
    pub(crate) pane: Arc<Pane>,
    pub(crate) eyes: ScreenEyes,
}

impl Backdrop {
    /// The NT handle for `OpenSharedResource1`. Do not close it. After the graphics driver started
    /// over it is a new one, and the old texture shows nothing new any more.
    pub fn handle(&self) -> isize {
        self.pane.canvas().handle.raw()
    }

    pub fn size(&self) -> (u32, u32) {
        (self.pane.w, self.pane.h)
    }

    /// The part of the desktop it should show.
    pub fn area(&self) -> Area {
        self.pane.area()
    }

    /// The part of the desktop that the pixels in the texture are from. `None` at the start and
    /// after a pause, until the first new ones arrive. That takes a moment, and `changed` is called.
    pub fn shows(&self) -> Option<Area> {
        self.pane.shows()
    }

    /// Same size, new place. The texture is filled from the newest image at once, so there is no
    /// need to wait for `changed`. Cheap enough to call for every step while dragging.
    pub fn move_to(&self, area: Area) {
        self.pane.place(area);
        self.eyes.desk.refill(&self.pane);
    }

    /// No work at all while paused. Afterwards the texture is brought up to date.
    pub fn pause(&self, paused: bool) {
        if self.pane.pause(paused) && !paused {
            self.eyes.desk.refill(&self.pane);
        }
    }

    /// The graphics card the texture is on, as a number: `HighPart << 32 | LowPart` of its LUID.
    /// Only devices on the same card can open it.
    pub fn adapter(&self) -> i64 {
        self.pane.canvas().luid
    }

    /// Opens the texture on the device that will draw with it.
    pub fn open(&self, device: &ID3D11Device) -> Result<Glass> {
        let canvas = self.pane.canvas();
        let about = unsafe { device.cast::<IDXGIDevice>()?.GetAdapter()?.GetDesc()? };
        let card = luid_number(about.AdapterLuid);
        ensure!(
            card == canvas.luid,
            "the interface draws on another graphics card ({}, number {card}) than the backdrop is on (number {}). \
             Textures cannot be shared between two cards: start the eyes with `draws_on: Some({card})`",
            text(&about.Description),
            canvas.luid,
        );
        let handle = HANDLE(canvas.handle.raw() as *mut _);
        let texture: ID3D11Texture2D = unsafe { device.cast::<ID3D11Device1>()?.OpenSharedResource1(handle)? };
        Ok(Glass { turns: Turns::of(&texture)?, texture })
    }
}

impl Drop for Backdrop {
    fn drop(&mut self) {
        self.eyes.desk.forget(&self.pane);
    }
}

/// A backdrop on the device that draws with it.
pub struct Glass {
    texture: ID3D11Texture2D,
    turns: Turns,
}

impl Glass {
    /// To make a view of, once. Only draw with it inside [`Glass::read`].
    pub fn texture(&self) -> &ID3D11Texture2D {
        &self.texture
    }

    /// Calls `draw` while nobody else changes the texture. `None` if it is being painted for
    /// longer than `patience`; drawing the last frame again is fine then.
    ///
    /// Be quick in there, for example copy it to a texture of your own. An error means that the
    /// graphics driver started over: make a new device and open the backdrop again.
    pub fn read<R>(&self, patience: Duration, draw: impl FnOnce(&ID3D11Texture2D) -> R) -> Result<Option<R>> {
        let turn = self.turns.take(patience)?;
        Ok(turn.map(|_held| draw(&self.texture)))
    }
}

/// The part of a backdrop that its painters know.
pub(crate) struct Pane {
    pub w: u32,
    pub h: u32,
    changed: Changed,
    spot: Mutex<Spot>,
    canvas: Mutex<Arc<Canvas>>,
}

struct Spot {
    area: Area,
    paused: bool,
    shows: Option<Area>,
    /// There are newer pixels, or it is at another place now, and the texture does not show it yet.
    owed: bool,
}

impl Pane {
    pub fn new(area: Area, changed: Changed, canvas: Canvas) -> Pane {
        let spot = Spot { area, paused: false, shows: None, owed: true };
        Pane {
            w: area.w as u32,
            h: area.h as u32,
            changed,
            spot: Mutex::new(spot),
            canvas: Mutex::new(Arc::new(canvas)),
        }
    }

    pub fn area(&self) -> Area {
        lock(&self.spot).area
    }

    fn place(&self, area: Area) {
        let mut spot = lock(&self.spot);
        spot.area = Area::new(area.x, area.y, self.w as i32, self.h as i32);
        spot.owed = true;
    }

    /// True if that is a change.
    fn pause(&self, paused: bool) -> bool {
        let mut spot = lock(&self.spot);
        if spot.paused == paused {
            return false;
        }
        spot.paused = paused;
        if !paused {
            // Who knows how old the pixels in the texture are.
            (spot.shows, spot.owed) = (None, true);
        }
        true
    }

    pub fn is_paused(&self) -> bool {
        lock(&self.spot).paused
    }

    pub fn shows(&self) -> Option<Area> {
        lock(&self.spot).shows
    }

    pub fn is_owed(&self) -> bool {
        lock(&self.spot).owed
    }

    pub fn owe(&self) {
        lock(&self.spot).owed = true;
    }

    /// The texture now shows the newest pixels of this area. If it moved on meanwhile, that is
    /// still owed.
    pub fn painted(&self, area: Area) {
        let mut spot = lock(&self.spot);
        spot.shows = Some(area);
        spot.owed = spot.area != area;
    }

    pub fn canvas(&self) -> Arc<Canvas> {
        lock(&self.canvas).clone()
    }

    pub fn renew(&self, canvas: Canvas) {
        *lock(&self.canvas) = Arc::new(canvas);
        self.owe();
    }

    pub fn tell(&self) {
        (self.changed)();
    }

    /// The pixels of a screen that it shows, counted from the corner of that screen. There always
    /// are some, because outside of the screen the pixels at its edge repeat.
    pub fn seen(&self, screen: Area) -> RECT {
        let r = rect_on(screen, self.area());
        RECT {
            left: r.left.clamp(0, screen.w - 1),
            top: r.top.clamp(0, screen.h - 1),
            right: r.right.clamp(1, screen.w),
            bottom: r.bottom.clamp(1, screen.h),
        }
    }
}
