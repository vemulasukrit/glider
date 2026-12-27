//! One device on a graphics card, and the few things every pass on it needs.

use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::LibraryLoader::{GET_MODULE_HANDLE_EX_FLAG_PIN, GetModuleHandleExW};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::core::{Interface, w};

pub(crate) const PLACE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/place.cso"));
pub(crate) const SHRINK_X: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/shrink_x.cso"));
pub(crate) const SHRINK_Y: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/shrink_y.cso"));
pub(crate) const COMPARE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/compare.cso"));
const COVER: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/cover.cso"));

/// Screens and pictures are always blue, green, red and one unused byte.
pub(crate) const COLOURS: DXGI_FORMAT = DXGI_FORMAT_B8G8R8A8_UNORM;

/// The largest texture every card in use today can hold.
pub(crate) const LARGEST: u32 = 16384;

/// A Windows handle that closes itself.
pub(crate) struct Handle(isize);

impl Handle {
    pub fn new(h: HANDLE) -> Handle {
        Handle(h.0 as isize)
    }
    pub fn raw(&self) -> isize {
        self.0
    }
    fn get(&self) -> HANDLE {
        HANDLE(self.0 as *mut c_void)
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // Nothing useful can be done if closing fails, and nothing is lost either.
        let _ = unsafe { CloseHandle(self.get()) };
    }
}

/// What the shaders need to know. The order must match `Numbers` in eyes.hlsl.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct Numbers {
    pub from: [i32; 2],
    pub last: [i32; 2],
    pub start: [f32; 2],
    pub stride: [f32; 2],
    pub turn: u32,
    pub pad: [u32; 3],
}

/// One drawing step: every pixel of `target` inside `parts` is worked out by `shader`.
pub(crate) struct Pass<'a> {
    pub shader: &'a ID3D11PixelShader,
    pub source: &'a ID3D11ShaderResourceView,
    pub newer: Option<&'a ID3D11ShaderResourceView>,
    pub target: &'a ID3D11RenderTargetView,
    pub parts: &'a [RECT],
    pub numbers: Numbers,
}

pub(crate) struct Card {
    /// Tells one device from all others. Nothing made on one works on another.
    pub id: u64,
    pub device: ID3D11Device1,
    pub context: ID3D11DeviceContext1,
    /// Which graphics card this is. Textures can only be shared on the same one.
    pub luid: i64,
    cover: ID3D11VertexShader,
    numbers: ID3D11Buffer,
    clip: ID3D11RasterizerState,
}

impl Card {
    pub fn new(adapter: &IDXGIAdapter) -> Result<Card> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let about = unsafe { adapter.GetDesc()? };
        let (mut device, mut context) = (None, None);
        unsafe {
            D3D11CreateDevice(
                adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                // Without the driver's own helper threads a device needs half the memory, and
                // our few small passes gain nothing from them.
                D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS,
                Some(&[D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_10_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
        }
        keep_driver_helper();
        let device: ID3D11Device1 = device.context("no graphics device")?.cast()?;
        let context: ID3D11DeviceContext1 = context.context("no graphics context")?.cast()?;
        let (mut cover, mut numbers, mut clip) = (None, None, None);
        unsafe {
            device.CreateVertexShader(COVER, None, Some(&mut cover))?;
            device.CreateBuffer(
                &D3D11_BUFFER_DESC {
                    ByteWidth: size_of::<Numbers>() as u32,
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                    ..Default::default()
                },
                None,
                Some(&mut numbers),
            )?;
            device.CreateRasterizerState(
                &D3D11_RASTERIZER_DESC {
                    FillMode: D3D11_FILL_SOLID,
                    CullMode: D3D11_CULL_NONE,
                    ScissorEnable: true.into(),
                    ..Default::default()
                },
                Some(&mut clip),
            )?;
        }
        Ok(Card {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            luid: luid_number(about.AdapterLuid),
            cover: cover.context("no vertex shader")?,
            numbers: numbers.context("no constant buffer")?,
            clip: clip.context("no rasterizer state")?,
            device,
            context,
        })
    }

    /// A device on the first graphics card that works. Windows itself brings one in software.
    pub fn any() -> Result<Card> {
        let factory = factory()?;
        first(&factory).and_then(|a| Card::new(&a)).or_else(|_| Card::new(&software(&factory)?))
    }

    /// False once the driver crashed, was updated, or the card was unplugged. Nothing on
    /// this device works any more then, and a new one has to be made.
    pub fn alive(&self) -> bool {
        unsafe { self.device.GetDeviceRemovedReason().is_ok() }
    }

    pub fn shader(&self, code: &[u8]) -> Result<ID3D11PixelShader> {
        let mut shader = None;
        unsafe { self.device.CreatePixelShader(code, None, Some(&mut shader))? };
        shader.context("no pixel shader")
    }

    pub fn view(&self, texture: &ID3D11Texture2D) -> Result<ID3D11ShaderResourceView> {
        let mut view = None;
        unsafe { self.device.CreateShaderResourceView(texture, None, Some(&mut view))? };
        view.context("no texture view")
    }

    pub fn draw(&self, pass: &Pass) {
        let c = &self.context;
        let right = pass.parts.iter().map(|p| p.right).max().unwrap_or(0);
        let bottom = pass.parts.iter().map(|p| p.bottom).max().unwrap_or(0);
        let port = D3D11_VIEWPORT { Width: right as f32, Height: bottom as f32, MaxDepth: 1.0, ..Default::default() };
        unsafe {
            c.UpdateSubresource(&self.numbers, 0, None, (&raw const pass.numbers).cast(), 0, 0);
            c.OMSetRenderTargets(Some(&[Some(pass.target.clone())]), None);
            c.RSSetState(&self.clip);
            c.RSSetViewports(Some(&[port]));
            c.IASetInputLayout(None);
            c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            c.VSSetShader(&self.cover, None);
            c.PSSetShader(pass.shader, None);
            c.PSSetConstantBuffers(0, Some(&[Some(self.numbers.clone())]));
            c.PSSetShaderResources(0, Some(&[Some(pass.source.clone()), pass.newer.cloned()]));
            for part in pass.parts {
                c.RSSetScissorRects(Some(&[*part]));
                c.Draw(3, 0);
            }
            // Let go of the textures, so the next step may use them the other way round.
            c.PSSetShaderResources(0, Some(&[None, None]));
            c.OMSetRenderTargets(None, None);
        }
    }

    /// Copies a box of pixels to `(x, y)` in another texture.
    pub fn copy(&self, from: &ID3D11Texture2D, area: RECT, to: &ID3D11Texture2D, x: u32, y: u32) {
        let area = D3D11_BOX {
            left: area.left as u32,
            top: area.top as u32,
            front: 0,
            right: area.right as u32,
            bottom: area.bottom as u32,
            back: 1,
        };
        unsafe { self.context.CopySubresourceRegion(to, 0, x, y, 0, from, 0, Some(&area)) };
    }

    /// Hands memory the driver keeps "just in case" back to Windows. For long pauses.
    pub fn trim(&self) {
        unsafe {
            self.context.ClearState();
            self.context.Flush();
            if let Ok(device) = self.device.cast::<IDXGIDevice3>() {
                device.Trim();
            }
        }
    }
}

/// A texture that can be read and drawn on.
pub(crate) struct Sheet {
    pub texture: ID3D11Texture2D,
    pub view: ID3D11ShaderResourceView,
    pub target: ID3D11RenderTargetView,
    pub w: u32,
    pub h: u32,
}

impl Sheet {
    pub fn new(card: &Card, w: u32, h: u32, format: DXGI_FORMAT) -> Result<Sheet> {
        Sheet::make(card, w, h, format, 0)
    }

    /// A texture that other devices on the same graphics card can open.
    pub fn shared(card: &Card, w: u32, h: u32) -> Result<(Sheet, Handle)> {
        let flags = D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX.0 | D3D11_RESOURCE_MISC_SHARED_NTHANDLE.0;
        let sheet = Sheet::make(card, w, h, COLOURS, flags as u32)?;
        let access = DXGI_SHARED_RESOURCE_READ.0 | DXGI_SHARED_RESOURCE_WRITE.0;
        let handle = unsafe { sheet.texture.cast::<IDXGIResource1>()?.CreateSharedHandle(None, access, None)? };
        Ok((sheet, Handle::new(handle)))
    }

    /// Opens a shared texture on another device.
    pub fn open(card: &Card, handle: &Handle) -> Result<Sheet> {
        Sheet::wrap(card, unsafe { card.device.OpenSharedResource1(handle.get())? })
    }

    pub fn has_room(&self, w: u32, h: u32) -> bool {
        self.w >= w && self.h >= h
    }

    fn make(card: &Card, w: u32, h: u32, format: DXGI_FORMAT, flags: u32) -> Result<Sheet> {
        let about = D3D11_TEXTURE2D_DESC {
            BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
            MiscFlags: flags,
            ..plain(w, h, format)
        };
        let mut texture = None;
        unsafe { card.device.CreateTexture2D(&about, None, Some(&mut texture))? };
        Sheet::wrap(card, texture.context("no texture")?)
    }

    fn wrap(card: &Card, texture: ID3D11Texture2D) -> Result<Sheet> {
        let (w, h) = size_of_texture(&texture);
        let mut target = None;
        unsafe { card.device.CreateRenderTargetView(&texture, None, Some(&mut target))? };
        Ok(Sheet { view: card.view(&texture)?, target: target.context("no render target")?, texture, w, h })
    }
}

/// A picture in ordinary memory that the graphics card can write and the processor can read.
pub(crate) struct Tray {
    /// The device it was made on.
    pub card: u64,
    texture: ID3D11Texture2D,
    done: Handle,
    pub w: u32,
    pub h: u32,
}

impl Tray {
    pub fn new(card: &Card, w: u32, h: u32, format: DXGI_FORMAT) -> Result<Tray> {
        let about = D3D11_TEXTURE2D_DESC {
            Usage: D3D11_USAGE_STAGING,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            ..plain(w, h, format)
        };
        let mut texture = None;
        unsafe {
            card.device.CreateTexture2D(&about, None, Some(&mut texture))?;
            let done = Handle::new(CreateEventW(None, false, false, None)?);
            Ok(Tray { card: card.id, texture: texture.context("no staging texture")?, done, w, h })
        }
    }

    /// Copies a box of pixels to the top left corner of the tray.
    pub fn fill(&self, card: &Card, from: &ID3D11Texture2D, area: RECT) {
        card.copy(from, area, &self.texture, 0, 0);
    }

    /// Sends all work so far to the graphics card and asks it to say when it is finished.
    pub fn send(&self, card: &Card) -> Result<()> {
        unsafe { card.device.cast::<IDXGIDevice2>()?.EnqueueSetEvent(self.done.get())? };
        Ok(())
    }

    /// Waits for the graphics card without holding on to the device. False if it takes too long.
    pub fn wait(&self, limit: Duration) -> bool {
        unsafe { WaitForSingleObject(self.done.get(), limit.as_millis() as u32) == WAIT_OBJECT_0 }
    }

    /// Hands out `h` rows of `row` bytes each, one by one.
    pub fn read(&self, card: &Card, row: usize, h: usize, mut each: impl FnMut(usize, &[u8])) -> Result<()> {
        let mut map = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe { card.context.Map(&self.texture, 0, D3D11_MAP_READ, 0, Some(&mut map))? };
        let fits = h <= self.h as usize && row <= map.RowPitch as usize;
        for y in 0..if fits { h } else { 0 } {
            // Safety: the mapping covers `self.h` rows of `RowPitch` bytes until Unmap.
            let start = unsafe { map.pData.cast::<u8>().add(y * map.RowPitch as usize) };
            each(y, unsafe { std::slice::from_raw_parts(start, row) });
        }
        unsafe { card.context.Unmap(&self.texture, 0) };
        ensure!(fits, "{h} rows of {row} bytes do not fit the tray");
        Ok(())
    }
}

/// The right to use a texture that two devices share. Only one side can have it at a time.
pub(crate) struct Turns(IDXGIKeyedMutex);

impl Turns {
    /// Both sides take and return the texture with this same key.
    pub const KEY: u64 = 0;

    pub fn of(texture: &ID3D11Texture2D) -> Result<Turns> {
        Ok(Turns(texture.cast()?))
    }

    /// Waits until the other side is finished, at most `limit`. `None` if it was not.
    pub fn take(&self, limit: Duration) -> Result<Option<Turn<'_>>> {
        const TOO_LATE: i32 = WAIT_TIMEOUT.0 as i32;
        // Called by hand: "too late" is a positive number, which the wrapper in the `windows`
        // crate reports as a success.
        let answer = unsafe { (self.0.vtable().AcquireSync)(self.0.as_raw(), Turns::KEY, limit.as_millis() as u32) };
        match answer.0 {
            TOO_LATE => Ok(None),
            code if code < 0 => bail!(windows::core::Error::from(answer)),
            // Zero, or "the other side is gone": either way the texture is ours now.
            _ => Ok(Some(Turn(&self.0))),
        }
    }
}

/// Our turn with a shared texture. Dropping it also sends off all drawing done meanwhile.
pub(crate) struct Turn<'a>(&'a IDXGIKeyedMutex);

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        // This only fails when the device is gone, which the next call notices.
        let _ = unsafe { self.0.ReleaseSync(Turns::KEY) };
    }
}

/// Keeps a part of Intel's driver in memory for good.
///
/// The driver loads it with the first device and unloads it with the last one, even while a thread
/// of its own is still running in there. That crashed the whole program now and then
/// (version 1.2.269, "IntelControlLib.dll_unloaded" in the event log).
fn keep_driver_helper() {
    let mut module = HMODULE::default();
    // Fails on PCs with another graphics card, where there is nothing to keep.
    let _ = unsafe { GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_PIN, w!("IntelControlLib.dll"), &mut module) };
}

fn plain(w: u32, h: u32, format: DXGI_FORMAT) -> D3D11_TEXTURE2D_DESC {
    D3D11_TEXTURE2D_DESC {
        Width: w,
        Height: h,
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        ..Default::default()
    }
}

pub(crate) fn size_of_texture(texture: &ID3D11Texture2D) -> (u32, u32) {
    let mut about = D3D11_TEXTURE2D_DESC::default();
    unsafe { texture.GetDesc(&mut about) };
    (about.Width, about.Height)
}

pub(crate) fn luid_number(luid: LUID) -> i64 {
    (luid.HighPart as i64) << 32 | luid.LowPart as i64
}

/// Text from a fixed-size field that ends at the first zero.
pub(crate) fn text(wide: &[u16]) -> String {
    let end = wide.iter().position(|c| *c == 0).unwrap_or(wide.len());
    String::from_utf16_lossy(&wide[..end])
}

pub(crate) fn factory() -> Result<IDXGIFactory4> {
    Ok(unsafe { CreateDXGIFactory1::<IDXGIFactory4>()? })
}

/// Windows' own software renderer. Always there, only slower.
pub(crate) fn software(factory: &IDXGIFactory4) -> Result<IDXGIAdapter> {
    Ok(unsafe { factory.EnumWarpAdapter()? })
}

/// The card that programs get when they don't ask for a certain one.
pub(crate) fn first(factory: &IDXGIFactory4) -> Result<IDXGIAdapter> {
    Ok(unsafe { factory.EnumAdapters1(0)? }.cast()?)
}

pub(crate) fn adapter(factory: &IDXGIFactory4, luid: i64) -> Result<IDXGIAdapter> {
    let luid = LUID { LowPart: luid as u32, HighPart: (luid >> 32) as i32 };
    Ok(unsafe { factory.EnumAdapterByLuid(luid)? })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A software device: the same on every PC, silent, and nobody notices it.
    pub(crate) fn soft_card() -> Card {
        Card::new(&software(&factory().unwrap()).unwrap()).unwrap()
    }

    /// A texture made from a rule that gives the colour of each pixel as [blue, green, red].
    pub(crate) fn painted(card: &Card, w: u32, h: u32, colour: impl Fn(i32, i32) -> [u8; 3]) -> Sheet {
        let sheet = Sheet::new(card, w, h, COLOURS).unwrap();
        let mut pixels = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h as i32 {
            for x in 0..w as i32 {
                let [b, g, r] = colour(x, y);
                pixels.extend([b, g, r, 255]);
            }
        }
        unsafe { card.context.UpdateSubresource(&sheet.texture, 0, None, pixels.as_ptr().cast(), w * 4, 0) };
        sheet
    }

    pub(crate) fn whole(w: u32, h: u32) -> RECT {
        RECT { left: 0, top: 0, right: w as i32, bottom: h as i32 }
    }

    /// The colours in a texture, row by row, as [blue, green, red].
    pub(crate) fn pixels(card: &Card, texture: &ID3D11Texture2D) -> Vec<[u8; 3]> {
        let (w, h) = size_of_texture(texture);
        let tray = Tray::new(card, w, h, COLOURS).unwrap();
        tray.fill(card, texture, whole(w, h));
        let mut out = Vec::new();
        tray.read(card, w as usize * 4, h as usize, |_, row| {
            out.extend(row.as_chunks::<4>().0.iter().map(|p| [p[0], p[1], p[2]]));
        })
        .unwrap();
        out
    }

    #[test]
    fn turns_time_out_instead_of_pretending() {
        let (one, two) = (soft_card(), soft_card());
        let (a, handle) = Sheet::shared(&one, 8, 8).unwrap();
        let b = Sheet::open(&two, &handle).unwrap();
        let (a, b) = (Turns::of(&a.texture).unwrap(), Turns::of(&b.texture).unwrap());
        let held = a.take(Duration::from_millis(100)).unwrap();
        assert!(held.is_some());
        assert!(b.take(Duration::from_millis(5)).unwrap().is_none(), "the other side still has it");
        drop(held);
        assert!(b.take(Duration::from_millis(100)).unwrap().is_some());
    }

    #[test]
    fn place_moves_repeats_edges_and_turns() {
        let card = soft_card();
        let place = card.shader(PLACE).unwrap();
        let colour = |x: i32, y: i32| [x as u8, y as u8, 7];
        // An upright 6 x 4 image, stored the way Windows stores it for each way a screen can be turned.
        for turn in 0..4u32 {
            let (w, h) = (6, 4);
            let stored = match turn {
                0 => painted(&card, 6, 4, colour),
                1 => painted(&card, 4, 6, |x, y| colour(w - 1 - y, x)),
                2 => painted(&card, 6, 4, |x, y| colour(w - 1 - x, h - 1 - y)),
                _ => painted(&card, 4, 6, |x, y| colour(y, h - 1 - x)),
            };
            let target = Sheet::new(&card, 10, 7, COLOURS).unwrap();
            let numbers = Numbers { from: [-2, -1], last: [w - 1, h - 1], turn, ..Numbers::default() };
            card.draw(&Pass {
                shader: &place,
                source: &stored.view,
                newer: None,
                target: &target.target,
                parts: &[whole(10, 7)],
                numbers,
            });
            let got = pixels(&card, &target.texture);
            for y in 0..7 {
                for x in 0..10 {
                    let wanted = colour((x - 2).clamp(0, w - 1), (y - 1).clamp(0, h - 1));
                    assert_eq!(got[(y * 10 + x) as usize], wanted, "turn {turn} at {x},{y}");
                }
            }
        }
    }
}
