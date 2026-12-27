//! Getting the pixels of one screen out of Windows.
//!
//! Normally through Desktop Duplication: Windows hands over its finished image on the graphics
//! card and says which parts changed. Where Windows refuses that, the screen is copied the old way.

use std::fmt;
use std::time::{Duration, Instant};

use glider_core::Area;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::Graphics::Dxgi::Common::DXGI_MODE_ROTATION_IDENTITY;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::StationsAndDesktops::*;
use windows::core::Interface;

use crate::card::{self, Card};
use crate::gdi::Copier;
use crate::screens::Place;

/// The newest image of a screen. Good until the port is asked for the next one.
pub(crate) struct Fresh {
    pub texture: ID3D11Texture2D,
    /// How the image lies in memory, in quarter turns. Windows does not turn it upright for us.
    pub turn: u32,
    /// What may have changed since the last image, already upright. Never empty.
    pub parts: Vec<RECT>,
}

/// Where the pixels of one screen come from. Tests bring their own.
pub(crate) trait Port {
    /// Gets access to the screen. Allowed at any time, also to start over.
    fn open(&mut self) -> Result<(), Trouble>;
    /// Gives it back. The device stays, because making a new one takes long.
    fn close(&mut self);
    /// Waits for a change. `want` is what the caller needs, for ports that cannot tell what
    /// changed.
    fn next(&mut self, wait: Duration, want: &[RECT]) -> Result<Option<Fresh>, Trouble>;
    /// How long to wait for a change, after nobody listened for a while, to be sure that there
    /// was none.
    fn catch_up(&self) -> Duration;
    /// The device all images are on.
    fn card(&self) -> Option<&Card>;
    /// Why the screen has to be copied the old way, if it has to. Such a port does not wait
    /// for changes: somebody has to ask it again and again.
    fn copying(&self) -> Option<&str>;
}

/// Why there are no pixels right now.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Trouble {
    /// Windows took the image away: a new mode, a full-screen game, waking up. Asking again helps.
    Lost,
    /// The graphics driver started over. Everything on the old device is worthless.
    Device,
    /// The lock screen or a permission prompt is showing.
    Secure,
    /// The screen is gone, or has another size now.
    Moved,
    Other(String),
}

impl Trouble {
    /// True if it is over in a moment, so it is worth waiting.
    pub fn passes(&self) -> bool {
        matches!(self, Trouble::Lost | Trouble::Device | Trouble::Moved)
    }
}

impl std::error::Error for Trouble {}

impl fmt::Display for Trouble {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Trouble::Lost => "Windows took the picture of the screen away",
            Trouble::Device => "the graphics driver is starting over",
            Trouble::Secure => "Windows is showing the lock screen or a permission prompt, which no program may see",
            Trouble::Moved => "the screens are being rearranged",
            Trouble::Other(why) => why,
        })
    }
}

impl From<windows::core::Error> for Trouble {
    fn from(e: windows::core::Error) -> Trouble {
        match e.code() {
            DXGI_ERROR_ACCESS_LOST | DXGI_ERROR_INVALID_CALL | DXGI_ERROR_MODE_CHANGE_IN_PROGRESS => Trouble::Lost,
            DXGI_ERROR_DEVICE_REMOVED
            | DXGI_ERROR_DEVICE_RESET
            | DXGI_ERROR_DEVICE_HUNG
            | DXGI_ERROR_DRIVER_INTERNAL_ERROR => Trouble::Device,
            _ => Trouble::Other(e.message()),
        }
    }
}

impl From<anyhow::Error> for Trouble {
    fn from(e: anyhow::Error) -> Trouble {
        let e = match e.downcast::<Trouble>() {
            Ok(trouble) => return trouble,
            Err(e) => e,
        };
        match e.downcast::<windows::core::Error>() {
            Ok(e) => e.into(),
            Err(e) => Trouble::Other(format!("{e:#}")),
        }
    }
}

/// The real thing.
pub(crate) struct ScreenPort {
    place: Place,
    factory: Option<IDXGIFactory4>,
    card: Option<Card>,
    source: Source,
}

enum Source {
    Closed,
    Duplication(Duplication),
    Copying { copier: Copier, why: String },
}

enum Answer {
    Yes(Duplication),
    Refused(String),
}

impl ScreenPort {
    pub fn new(place: &Place) -> ScreenPort {
        ScreenPort { place: place.clone(), factory: None, card: None, source: Source::Closed }
    }

    fn duplicate(&mut self) -> Result<Answer, Trouble> {
        let Some((adapter, output)) = self.find_output()? else {
            return Ok(Answer::Refused("no graphics card says that it shows this screen".into()));
        };
        let card = match self.card_on(&adapter) {
            Ok(card) => card,
            Err(e) => return Ok(Answer::Refused(format!("the graphics card of this screen cannot be used ({e:#})"))),
        };
        match unsafe { output.DuplicateOutput(&card.device) } {
            Ok(link) => Ok(Answer::Yes(Duplication::new(link, &self.place))),
            Err(e) => refusal(e),
        }
    }

    /// The screen's output and the card it is plugged into, which is not always the first card.
    fn find_output(&mut self) -> Result<Option<(IDXGIAdapter, IDXGIOutput1)>, Trouble> {
        // A factory only knows the screens from when it was made.
        let old = self.factory.take().filter(|f| unsafe { f.IsCurrent() }.as_bool());
        let factory = old.map_or_else(card::factory, Ok)?;
        let factory = self.factory.insert(factory);
        for n in 0.. {
            let Ok(adapter) = (unsafe { factory.EnumAdapters1(n) }) else { break };
            for m in 0.. {
                let Ok(output) = (unsafe { adapter.EnumOutputs(m) }) else { break };
                if card::text(&unsafe { output.GetDesc()? }.DeviceName) == self.place.device {
                    return Ok(Some((adapter.cast()?, output.cast()?)));
                }
            }
        }
        Ok(None)
    }

    /// Our device, made anew if it sits on another card or died.
    fn card_on(&mut self, adapter: &IDXGIAdapter) -> anyhow::Result<&Card> {
        let luid = card::luid_number(unsafe { adapter.GetDesc()? }.AdapterLuid);
        let old = self.card.take().filter(|c| c.luid == luid && c.alive());
        Ok(self.card.insert(old.map_or_else(|| Card::new(adapter), Ok)?))
    }

    fn copier(&mut self) -> anyhow::Result<Copier> {
        // If the screen's own card cannot be used, any other one can hold a copy.
        let card = match self.card.take() {
            Some(card) => card,
            None => Card::any()?,
        };
        Copier::new(self.card.insert(card), self.place.screen.area)
    }
}

impl Port for ScreenPort {
    fn open(&mut self) -> Result<(), Trouble> {
        // Windows refuses to duplicate a screen twice, so the old one has to go first.
        self.source = Source::Closed;
        self.source = match self.duplicate()? {
            Answer::Yes(duplication) => Source::Duplication(duplication),
            Answer::Refused(_) if secure_desktop() => return Err(Trouble::Secure),
            Answer::Refused(why) => Source::Copying { copier: self.copier()?, why },
        };
        Ok(())
    }

    fn close(&mut self) {
        self.source = Source::Closed;
        if let Some(card) = &self.card {
            card.trim();
        }
    }

    fn next(&mut self, wait: Duration, want: &[RECT]) -> Result<Option<Fresh>, Trouble> {
        let Some(card) = &self.card else { return Err(Trouble::Lost) };
        match &mut self.source {
            Source::Closed => Err(Trouble::Lost),
            Source::Duplication(d) => d.next(card, wait),
            Source::Copying { .. } if secure_desktop() => Err(Trouble::Secure),
            Source::Copying { copier, .. } => copier.copy(card, want).map(Some),
        }
    }

    fn catch_up(&self) -> Duration {
        match &self.source {
            Source::Duplication(d) => d.catch_up,
            _ => Duration::ZERO,
        }
    }

    fn card(&self) -> Option<&Card> {
        self.card.as_ref()
    }

    fn copying(&self) -> Option<&str> {
        match &self.source {
            Source::Copying { why, .. } => Some(why),
            _ => None,
        }
    }
}

fn refusal(e: windows::core::Error) -> Result<Answer, Trouble> {
    let why = match e.code() {
        DXGI_ERROR_NOT_CURRENTLY_AVAILABLE => "four programs are capturing this screen already",
        DXGI_ERROR_UNSUPPORTED => "Windows does not support a faster way for this screen",
        E_ACCESSDENIED => "Windows does not allow a faster way",
        // Asked twice: our last duplication of this screen is still on its way out.
        E_INVALIDARG => return Err(Trouble::Lost),
        _ => return Err(e.into()),
    };
    Ok(Answer::Refused(why.into()))
}

/// True while Windows shows something no program may see or touch.
pub(crate) fn secure_desktop() -> bool {
    unsafe {
        let Ok(desktop) = OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS) else { return true };
        let mut name = [0u16; 32];
        let named = GetUserObjectInformationW(
            HANDLE(desktop.0),
            UOI_NAME,
            Some(name.as_mut_ptr().cast()),
            size_of_val(&name) as u32,
            None,
        );
        // Not being able to close it would be a leak, but there is nothing else to try.
        let _ = CloseDesktop(desktop);
        named.is_ok() && !card::text(&name).eq_ignore_ascii_case("default")
    }
}

/// If Windows has nothing to show for this long, it never will before something moves.
const FIRST_IMAGE: Duration = Duration::from_millis(400);

/// What changed while an image was held is handed out at the next refresh. Measured at 60 Hz:
/// 18 ms at most, and up to 20 ms on a busy screen.
const CATCH_UP: Duration = Duration::from_millis(28);

struct Duplication {
    link: IDXGIOutputDuplication,
    turn: u32,
    area: Area,
    catch_up: Duration,
    first: bool,
    held: bool,
}

impl Duplication {
    fn new(link: IDXGIOutputDuplication, place: &Place) -> Duplication {
        let about = unsafe { link.GetDesc() };
        let turn = (about.Rotation.0 - DXGI_MODE_ROTATION_IDENTITY.0).clamp(0, 3) as u32;
        let rate = about.ModeDesc.RefreshRate;
        let refresh = Duration::from_secs(rate.Denominator as u64) / rate.Numerator.max(1);
        let catch_up = (refresh * 5 / 3).clamp(CATCH_UP, CATCH_UP * 4);
        Duplication { link, turn, area: place.screen.area, catch_up, first: true, held: false }
    }

    fn next(&mut self, card: &Card, wait: Duration) -> Result<Option<Fresh>, Trouble> {
        let wait = if self.first { wait.max(FIRST_IMAGE) } else { wait };
        match self.wait(wait)? {
            None if self.first => {
                // Some virtual screens only start when something moves. Get the first one ourselves.
                self.first = false;
                let mut copier = Copier::new(card, self.area)?;
                copier.copy(card, &[whole(self.area.w, self.area.h)]).map(Some)
            }
            fresh => Ok(fresh),
        }
    }

    fn wait(&mut self, wait: Duration) -> Result<Option<Fresh>, Trouble> {
        let start = Instant::now();
        loop {
            // Until now Windows only noted what changed. Letting go makes it copy those parts once,
            // however often they changed.
            self.let_go();
            let left = wait.saturating_sub(start.elapsed());
            let (mut about, mut image) = (DXGI_OUTDUPL_FRAME_INFO::default(), None);
            match unsafe { self.link.AcquireNextFrame(whole_ms(left), &mut about, &mut image) } {
                Ok(()) => self.held = true,
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(None),
                Err(e) => return Err(e.into()),
            }
            // Without a time, only the mouse pointer moved. It is not part of our pictures.
            if let Some(image) = image
                && about.LastPresentTime != 0
                && let Some(fresh) = self.fresh(&about, image.cast()?)?
            {
                return Ok(Some(fresh));
            }
            if left.is_zero() {
                return Ok(None);
            }
        }
    }

    fn fresh(&mut self, about: &DXGI_OUTDUPL_FRAME_INFO, texture: ID3D11Texture2D) -> Result<Option<Fresh>, Trouble> {
        let (w, h) = (self.area.w, self.area.h);
        let (stored_w, stored_h) = card::size_of_texture(&texture);
        let upright_size = if self.turn % 2 == 1 { (stored_h, stored_w) } else { (stored_w, stored_h) };
        if upright_size != (w as u32, h as u32) {
            return Err(Trouble::Moved);
        }
        let parts = if self.first || about.TotalMetadataBufferSize == 0 {
            vec![whole(w, h)]
        } else {
            let stored = self.changed_parts(about.TotalMetadataBufferSize)?;
            stored.into_iter().map(|r| upright(r, self.turn, w, h)).collect()
        };
        self.first = false;
        Ok((!parts.is_empty()).then_some(Fresh { texture, turn: self.turn, parts }))
    }

    /// Everything that was drawn over or moved. Where it moved from does not matter to us: if
    /// that spot looks different now, Windows lists it too.
    fn changed_parts(&self, bytes: u32) -> windows::core::Result<Vec<RECT>> {
        const MOVE: usize = size_of::<DXGI_OUTDUPL_MOVE_RECT>();
        let mut moves = vec![DXGI_OUTDUPL_MOVE_RECT::default(); bytes as usize / MOVE + 1];
        let mut dirty = vec![RECT::default(); bytes as usize / size_of::<RECT>() + 1];
        let mut used = 0;
        unsafe { self.link.GetFrameMoveRects(size_of_val(&moves[..]) as u32, moves.as_mut_ptr(), &mut used)? };
        moves.truncate(used as usize / MOVE);
        unsafe { self.link.GetFrameDirtyRects(size_of_val(&dirty[..]) as u32, dirty.as_mut_ptr(), &mut used)? };
        dirty.truncate(used as usize / size_of::<RECT>());
        dirty.extend(moves.iter().map(|m| m.DestinationRect));
        Ok(dirty)
    }

    fn let_go(&mut self) {
        if std::mem::take(&mut self.held) {
            // If the image was taken away meanwhile, waiting for the next one says so.
            let _ = unsafe { self.link.ReleaseFrame() };
        }
    }
}

impl Drop for Duplication {
    fn drop(&mut self) {
        self.let_go();
    }
}

pub(crate) fn whole(w: i32, h: i32) -> RECT {
    RECT { left: 0, top: 0, right: w, bottom: h }
}

fn whole_ms(d: Duration) -> u32 {
    d.as_micros().div_ceil(1000) as u32
}

/// Where a box of the stored image is on the screen, which is `w` by `h` as the user sees it.
/// The shader function `turned` goes the other way.
fn upright(r: RECT, turn: u32, w: i32, h: i32) -> RECT {
    let (left, top, right, bottom) = match turn {
        1 => (w - r.bottom, r.left, w - r.top, r.right),
        2 => (w - r.right, h - r.bottom, w - r.left, h - r.top),
        3 => (r.top, h - r.right, r.bottom, h - r.left),
        _ => (r.left, r.top, r.right, r.bottom),
    };
    RECT { left, top, right, bottom }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The same sum as `turned` in the shader, which has its own test.
    fn stored(x: i32, y: i32, turn: u32, w: i32, h: i32) -> (i32, i32) {
        match turn {
            1 => (y, w - 1 - x),
            2 => (w - 1 - x, h - 1 - y),
            3 => (h - 1 - y, x),
            _ => (x, y),
        }
    }

    #[test]
    fn boxes_of_turned_screens_land_where_the_pixels_do() {
        let (w, h) = (90, 160);
        for turn in 0..4 {
            let r = RECT { left: 10, top: 20, right: 13, bottom: 60 };
            let up = upright(r, turn, w, h);
            assert_eq!((up.right - up.left) * (up.bottom - up.top), 3 * 40);
            for y in up.top..up.bottom {
                for x in up.left..up.right {
                    let (sx, sy) = stored(x, y, turn, w, h);
                    assert!((r.left..r.right).contains(&sx) && (r.top..r.bottom).contains(&sy), "turn {turn}");
                }
            }
        }
    }

    #[test]
    fn errors_are_sorted_by_what_helps() {
        let from = |code: windows::core::HRESULT| Trouble::from(windows::core::Error::from(code));
        assert_eq!(from(DXGI_ERROR_ACCESS_LOST), Trouble::Lost);
        assert_eq!(from(DXGI_ERROR_DEVICE_RESET), Trouble::Device);
        assert!(!from(E_OUTOFMEMORY).passes());
        assert_eq!(Trouble::from(anyhow::Error::from(windows::core::Error::from(DXGI_ERROR_DEVICE_HUNG))), Trouble::Device);
        assert!(matches!(refusal(DXGI_ERROR_UNSUPPORTED.into()), Ok(Answer::Refused(_))));
        assert!(matches!(refusal(E_INVALIDARG.into()), Err(Trouble::Lost)));
        assert!(Trouble::Secure.to_string().contains("lock screen"));
    }
}
