//! The graphics card: one device, one shader, one draw call per layer.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;

use anyhow::{Context, Result, anyhow};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::Interface;

use crate::canvas::{Canvas, Inst};
use crate::text::{Fonts, PICTURES, SHEET};

const VS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/vs_main.cso"));
const PS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/ps_main.cso"));

/// A buffer the processor fills and the graphics card reads. Grows when needed.
struct Feed {
    buf: ID3D11Buffer,
    view: ID3D11ShaderResourceView,
    cap: usize,
    stride: u32,
}

impl Feed {
    fn new(dev: &ID3D11Device, stride: u32, cap: usize) -> Result<Feed> {
        let desc = D3D11_BUFFER_DESC {
            ByteWidth: stride * cap as u32,
            Usage: D3D11_USAGE_DYNAMIC,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
            MiscFlags: D3D11_RESOURCE_MISC_BUFFER_STRUCTURED.0 as u32,
            StructureByteStride: stride,
        };
        let (mut buf, mut view) = (None, None);
        unsafe {
            dev.CreateBuffer(&desc, None, Some(&mut buf))?;
            let buf = buf.as_ref().context("buffer")?;
            dev.CreateShaderResourceView(buf, None, Some(&mut view))?;
        }
        Ok(Feed { buf: buf.unwrap(), view: view.context("view")?, cap, stride })
    }

    fn fill(&mut self, dev: &ID3D11Device, ctx: &ID3D11DeviceContext, bytes: &[u8]) -> Result<()> {
        let n = bytes.len() / self.stride as usize;
        if n > self.cap {
            *self = Feed::new(dev, self.stride, n.next_power_of_two())?;
        }
        if bytes.is_empty() {
            return Ok(());
        }
        let mut m = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe {
            ctx.Map(&self.buf, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut m))?;
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), m.pData as *mut u8, bytes.len());
            ctx.Unmap(&self.buf, 0);
        }
        Ok(())
    }
}

/// A picture on the graphics card that the shader can read.
#[derive(Clone)]
pub struct Sheet {
    pub tex: ID3D11Texture2D,
    pub view: ID3D11ShaderResourceView,
    pub w: u32,
    pub h: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Frame {
    viewport: [f32; 2],
    origin: [f32; 2],
    back: [f32; 2],
    time: f32,
    scale: f32,
    first: [u32; 4],
}

pub struct Gpu {
    pub dev: ID3D11Device,
    pub ctx: ID3D11DeviceContext,
    pub adapter: IDXGIAdapter,
    factory: IDXGIFactory2,
    pub dcomp: IDCompositionDevice,
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    frame: ID3D11Buffer,
    insts: Feed,
    points: Feed,
    sampler: ID3D11SamplerState,
    blend: ID3D11BlendState,
    raster: ID3D11RasterizerState,
    glyphs: Sheet,
    pictures: Sheet,
    arts: HashMap<u32, Sheet>,
    /// What lies under clear glass, copied just before the glass is drawn.
    own: RefCell<Option<Sheet>>,
}

/// What is behind a layer: a picture of the desktop and where the layer sits in it.
#[derive(Clone, Copy)]
pub struct Behind<'a> {
    pub sheet: &'a Sheet,
    pub x: f32,
    pub y: f32,
}

fn as_bytes<T: Copy>(v: &[T]) -> &[u8] {
    unsafe { std::slice::from_raw_parts(v.as_ptr().cast(), std::mem::size_of_val(v)) }
}

impl Gpu {
    pub fn new() -> Result<Gpu> {
        let (mut dev, mut ctx) = (None, None);
        unsafe {
            D3D11CreateDevice(
                None::<&IDXGIAdapter>,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&[D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut dev),
                None,
                Some(&mut ctx),
            )?;
        }
        let dev = dev.context("no graphics device")?;
        let ctx = ctx.context("no graphics context")?;
        let dxgi: IDXGIDevice1 = dev.cast()?;
        let adapter = unsafe { dxgi.GetAdapter()? };
        let factory: IDXGIFactory2 = unsafe { adapter.GetParent()? };
        unsafe { dxgi.SetMaximumFrameLatency(1)? };
        let dcomp: IDCompositionDevice = unsafe { DCompositionCreateDevice(&dxgi)? };

        let (mut vs, mut ps, mut frame, mut sampler, mut blend, mut raster) = (None, None, None, None, None, None);
        unsafe {
            dev.CreateVertexShader(VS, None, Some(&mut vs))?;
            // While the glass is being worked on, a picture must not take a whole build.
            let other = if cfg!(debug_assertions) { std::env::var_os("GLIDER_PS").and_then(|f| std::fs::read(f).ok()) } else { None };
            dev.CreatePixelShader(other.as_deref().unwrap_or(PS), None, Some(&mut ps))?;
            dev.CreateBuffer(
                &D3D11_BUFFER_DESC {
                    ByteWidth: size_of::<Frame>() as u32,
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                    ..Default::default()
                },
                None,
                Some(&mut frame),
            )?;
            dev.CreateSamplerState(
                &D3D11_SAMPLER_DESC {
                    Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                    AddressU: D3D11_TEXTURE_ADDRESS_MIRROR,
                    AddressV: D3D11_TEXTURE_ADDRESS_MIRROR,
                    AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                    MaxLOD: f32::MAX,
                    ComparisonFunc: D3D11_COMPARISON_NEVER,
                    ..Default::default()
                },
                Some(&mut sampler),
            )?;
            let mut b = D3D11_BLEND_DESC::default();
            b.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: D3D11_BLEND_ONE,
                DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D11_BLEND_OP_ADD,
                SrcBlendAlpha: D3D11_BLEND_ONE,
                DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
            };
            dev.CreateBlendState(&b, Some(&mut blend))?;
            dev.CreateRasterizerState(
                &D3D11_RASTERIZER_DESC { FillMode: D3D11_FILL_SOLID, CullMode: D3D11_CULL_NONE, ..Default::default() },
                Some(&mut raster),
            )?;
        }
        let glyphs = sheet(&dev, SHEET, SHEET, DXGI_FORMAT_R8_UNORM, 1, false)?;
        let pictures = sheet(&dev, PICTURES, PICTURES, DXGI_FORMAT_R8G8B8A8_UNORM, 1, false)?;
        Ok(Gpu {
            insts: Feed::new(&dev, size_of::<Inst>() as u32, 512)?,
            points: Feed::new(&dev, 16, 1024)?,
            vs: vs.context("vs")?,
            ps: ps.context("ps")?,
            frame: frame.context("frame")?,
            sampler: sampler.context("sampler")?,
            blend: blend.context("blend")?,
            raster: raster.context("raster")?,
            glyphs,
            pictures,
            arts: HashMap::new(),
            own: RefCell::new(None),
            dev,
            ctx,
            adapter,
            factory,
            dcomp,
        })
    }

    /// A desktop-sized or region-sized picture. `mips` adds the smaller copies used for blur.
    pub fn sheet(&self, w: u32, h: u32, mips: bool) -> Result<Sheet> {
        sheet(&self.dev, w, h, DXGI_FORMAT_B8G8R8A8_UNORM, if mips { 0 } else { 1 }, mips)
    }

    /// A picture made from pixels, used by tests to stand in for the desktop.
    pub fn sheet_from_bgra(&self, w: u32, h: u32, px: &[u8]) -> Result<Sheet> {
        if px.len() != (w * h * 4) as usize {
            return Err(anyhow!("picture size does not match its pixels"));
        }
        let s = self.sheet(w, h, true)?;
        unsafe {
            self.ctx.UpdateSubresource(&s.tex, 0, None, px.as_ptr() as *const c_void, w * 4, 0);
            self.ctx.GenerateMips(&s.view);
        }
        Ok(s)
    }

    /// Keeps a drawing on the graphics card. `px` is the whole picture as RGBA, multiplied
    /// with its alpha; only `part` (x, y, w, h) of it has changed and is sent.
    pub fn put_art(&mut self, id: u32, w: u32, h: u32, px: &[u8], part: [u32; 4]) -> Result<()> {
        if px.len() != (w * h * 4) as usize {
            return Err(anyhow!("drawing size does not match its pixels"));
        }
        if self.arts.get(&id).is_none_or(|s| (s.w, s.h) != (w, h)) {
            self.arts.insert(id, sheet(&self.dev, w, h, DXGI_FORMAT_R8G8B8A8_UNORM, 1, false)?);
            return self.put_art(id, w, h, px, [0, 0, w, h]);
        }
        let (x, y) = (part[0].min(w), part[1].min(h));
        let (pw, ph) = (part[2].min(w - x), part[3].min(h - y));
        if pw == 0 || ph == 0 {
            return Ok(());
        }
        let b = D3D11_BOX { left: x, top: y, front: 0, right: x + pw, bottom: y + ph, back: 1 };
        let from = &px[((y * w + x) * 4) as usize..];
        unsafe {
            self.ctx.UpdateSubresource(&self.arts[&id].tex, 0, Some(&b), from.as_ptr() as *const c_void, w * 4, 0);
            // Sent off now: a long painting would otherwise pile up gigabytes of waiting
            // updates whenever nothing is being shown.
            self.ctx.Flush();
        }
        Ok(())
    }

    /// The graphics card was reset (driver update, sleep, another program crashed it).
    /// Everything made with this `Gpu` is gone; make a new one.
    pub fn is_lost(&self) -> bool {
        unsafe { self.dev.GetDeviceRemovedReason() }.is_err()
    }

    pub fn drop_art(&mut self, id: u32) {
        self.arts.remove(&id);
    }

    pub fn upload_glyphs(&self, fonts: &mut Fonts) {
        for u in fonts.uploads.drain(..) {
            let (tex, row) = if u.colour { (&self.pictures.tex, u.w * 4) } else { (&self.glyphs.tex, u.w) };
            let b = D3D11_BOX { left: u.x, top: u.y, front: 0, right: u.x + u.w, bottom: u.y + u.h, back: 1 };
            unsafe { self.ctx.UpdateSubresource(tex, 0, Some(&b), u.data.as_ptr() as *const c_void, row, 0) };
        }
    }

    /// Paints on top of a picture that stays on the graphics card. The picture must
    /// have been made with `mips`, and must not be the one behind.
    pub fn paint_on(&mut self, target: &Sheet, c: &Canvas, behind: Option<Behind>, time: f32) -> Result<()> {
        let mut view = None;
        unsafe { self.dev.CreateRenderTargetView(&target.tex, None, Some(&mut view))? };
        self.paint(&view.context("target view")?, target.w, target.h, c, behind, time, false)
    }

    /// Copies one picture over another one of the same size.
    pub fn copy(&self, from: &Sheet, to: &Sheet) {
        unsafe { self.ctx.CopySubresourceRegion(&to.tex, 0, 0, 0, 0, &from.tex, 0, None) };
    }

    /// Refreshes the smaller copies that glass uses for its blur.
    pub fn refresh_mips(&self, s: &Sheet) {
        unsafe { self.ctx.GenerateMips(&s.view) };
    }

    #[allow(clippy::too_many_arguments)]
    fn paint(&mut self, view: &ID3D11RenderTargetView, w: u32, h: u32, c: &Canvas, behind: Option<Behind>, time: f32, clear: bool) -> Result<()> {
        let frame = Frame {
            viewport: [w as f32, h as f32],
            origin: behind.map_or([0.0; 2], |b| [b.x, b.y]),
            back: behind.map_or([0.0; 2], |b| [b.sheet.w as f32, b.sheet.h as f32]),
            time,
            scale: c.scale,
            first: [0; 4],
        };
        self.insts.fill(&self.dev, &self.ctx, as_bytes(&c.insts))?;
        self.points.fill(&self.dev, &self.ctx, as_bytes(&c.points))?;
        let ctx = &self.ctx;
        unsafe {
            if clear {
                ctx.ClearRenderTargetView(view, &[0.0; 4]);
            }
            if c.insts.is_empty() {
                return Ok(());
            }
            ctx.OMSetRenderTargets(Some(&[Some(view.clone())]), None);
            ctx.OMSetBlendState(&self.blend, None, u32::MAX);
            ctx.RSSetState(&self.raster);
            ctx.RSSetViewports(Some(&[D3D11_VIEWPORT { Width: w as f32, Height: h as f32, MaxDepth: 1.0, ..Default::default() }]));
            ctx.IASetInputLayout(None);
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            ctx.VSSetShader(&self.vs, None);
            ctx.PSSetShader(&self.ps, None);
            let cb = [Some(self.frame.clone())];
            ctx.VSSetConstantBuffers(0, Some(&cb));
            ctx.PSSetConstantBuffers(0, Some(&cb));
            let views = [
                Some(self.insts.view.clone()),
                Some(self.points.view.clone()),
                Some(self.glyphs.view.clone()),
                Some(self.pictures.view.clone()),
                behind.map(|b| b.sheet.view.clone()),
            ];
            ctx.VSSetShaderResources(0, Some(&views[..1]));
            ctx.PSSetShaderResources(0, Some(&views));
            ctx.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
            // Everything in one go, unless there are drawings (each has its own
            // picture) or clear glass (it looks at what is painted already).
            let mut from = 0u32;
            for (n, i) in c.insts.iter().enumerate().filter(|(_, i)| i.params[0] == 11.0 || i.params[0] == 14.0) {
                let n = n as u32;
                self.run(&frame, from, n);
                if i.params[0] == 14.0 {
                    let own = self.look_below(view, w, h, i)?;
                    ctx.PSSetShaderResources(4, Some(&[Some(own)]));
                    self.run(&Frame { origin: [0.0; 2], back: [w as f32, h as f32], ..frame }, n, n + 1);
                    ctx.PSSetShaderResources(4, Some(&[views[4].clone()]));
                } else if let Some(a) = self.arts.get(&(i.params[1] as u32)) {
                    ctx.PSSetShaderResources(5, Some(&[Some(a.view.clone())]));
                    self.run(&frame, n, n + 1);
                }
                from = n + 1;
            }
            self.run(&frame, from, c.insts.len() as u32);
            ctx.PSSetShaderResources(0, Some(&[None, None, None, None, None, None]));
            ctx.OMSetRenderTargets(None, None);
        }
        Ok(())
    }

    /// A copy of what lies under a piece of clear glass, and only of that part.
    fn look_below(&self, view: &ID3D11RenderTargetView, w: u32, h: u32, i: &Inst) -> Result<ID3D11ShaderResourceView> {
        let mut own = self.own.borrow_mut();
        unsafe {
            let from: ID3D11Texture2D = view.GetResource()?.cast()?;
            if own.as_ref().is_none_or(|s| (s.w, s.h) != (w, h)) {
                let mut desc = D3D11_TEXTURE2D_DESC::default();
                from.GetDesc(&mut desc);
                *own = Some(sheet(&self.dev, w, h, desc.Format, 1, false)?);
            }
            let own = own.as_ref().context("copy for glass")?;
            let [x, y, wide, tall] = i.shape;
            let edge = |v: f32, most: u32| v.clamp(0.0, most as f32) as u32;
            let (left, top) = (edge(x - 2.0, w), edge(y - 2.0, h));
            let (right, bottom) = (edge(x + wide + 3.0, w), edge(y + tall + 3.0, h));
            if right > left && bottom > top {
                let b = D3D11_BOX { left, top, front: 0, right, bottom, back: 1 };
                self.ctx.CopySubresourceRegion(&own.tex, 0, left, top, 0, &from, 0, Some(&b));
            }
            Ok(own.view.clone())
        }
    }

    /// Draws the shapes from one number up to another.
    fn run(&self, frame: &Frame, from: u32, to: u32) {
        if to > from {
            // The card counts from zero in every run, so the shader has to be told.
            let frame = Frame { first: [from, 0, 0, 0], ..*frame };
            unsafe {
                self.ctx.UpdateSubresource(&self.frame, 0, None, &frame as *const Frame as *const c_void, 0, 0);
                self.ctx.DrawInstanced(4, to - from, 0, 0);
            }
        }
    }

    /// Draws into memory instead of the screen. Used by tests and by `glider shots`.
    pub fn snapshot(&mut self, w: u32, h: u32, c: &Canvas, behind: Option<Behind>, time: f32) -> Result<Vec<u8>> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            ..Default::default()
        };
        let (mut tex, mut view) = (None, None);
        unsafe {
            self.dev.CreateTexture2D(&desc, None, Some(&mut tex))?;
            self.dev.CreateRenderTargetView(tex.as_ref().context("target")?, None, Some(&mut view))?;
        }
        let tex = tex.unwrap();
        self.paint(&view.context("target view")?, w, h, c, behind, time, true)?;
        self.read_back(&tex, 0, 0, w, h)
    }

    /// Copies pixels from the graphics card to memory, tightly packed, blue-green-red-alpha.
    pub fn read_back(&self, tex: &ID3D11Texture2D, x: u32, y: u32, w: u32, h: u32) -> Result<Vec<u8>> {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { tex.GetDesc(&mut desc) };
        let d = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: desc.Format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        };
        let mut st = None;
        let mut out = vec![0u8; (w * h * 4) as usize];
        unsafe {
            self.dev.CreateTexture2D(&d, None, Some(&mut st))?;
            let st = st.context("staging")?;
            let b = D3D11_BOX { left: x, top: y, front: 0, right: x + w, bottom: y + h, back: 1 };
            self.ctx.CopySubresourceRegion(&st, 0, 0, 0, 0, tex, 0, Some(&b));
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            self.ctx.Map(&st, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
            for row in 0..h as usize {
                let src = (m.pData as *const u8).add(row * m.RowPitch as usize);
                std::ptr::copy_nonoverlapping(src, out.as_mut_ptr().add(row * w as usize * 4), w as usize * 4);
            }
            self.ctx.Unmap(&st, 0);
        }
        Ok(out)
    }
}

fn sheet(dev: &ID3D11Device, w: u32, h: u32, format: DXGI_FORMAT, mips: u32, blur: bool) -> Result<Sheet> {
    let mut bind = D3D11_BIND_SHADER_RESOURCE.0;
    if blur {
        bind |= D3D11_BIND_RENDER_TARGET.0;
    }
    let desc = D3D11_TEXTURE2D_DESC {
        Width: w,
        Height: h,
        MipLevels: mips,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: bind as u32,
        CPUAccessFlags: 0,
        MiscFlags: if blur { D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32 } else { 0 },
    };
    let (mut tex, mut view) = (None, None);
    unsafe {
        dev.CreateTexture2D(&desc, None, Some(&mut tex))?;
        dev.CreateShaderResourceView(tex.as_ref().context("sheet")?, None, Some(&mut view))?;
    }
    Ok(Sheet { tex: tex.unwrap(), view: view.context("sheet view")?, w, h })
}

/// One see-through picture that Windows places over the desktop. Moving it costs
/// nothing: only its position changes, nothing is redrawn.
pub struct Layer {
    pub visual: IDCompositionVisual,
    swap: IDXGISwapChain1,
    view: Option<ID3D11RenderTargetView>,
    pub w: u32,
    pub h: u32,
}

impl Layer {
    pub fn new(gpu: &Gpu, w: u32, h: u32) -> Result<Layer> {
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: w.max(1),
            Height: h.max(1),
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
            ..Default::default()
        };
        unsafe {
            let swap = gpu.factory.CreateSwapChainForComposition(&gpu.dev, &desc, None)?;
            let visual = gpu.dcomp.CreateVisual()?;
            visual.SetContent(&swap)?;
            Ok(Layer { visual, swap, view: None, w: w.max(1), h: h.max(1) })
        }
    }

    pub fn resize(&mut self, w: u32, h: u32) -> Result<()> {
        if (w, h) == (self.w, self.h) {
            return Ok(());
        }
        self.view = None;
        unsafe { self.swap.ResizeBuffers(0, w.max(1), h.max(1), DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))? };
        (self.w, self.h) = (w.max(1), h.max(1));
        Ok(())
    }

    pub fn place(&self, x: f32, y: f32) -> Result<()> {
        unsafe {
            self.visual.SetOffsetX2(x)?;
            self.visual.SetOffsetY2(y)?;
        }
        Ok(())
    }

    pub fn draw(&mut self, gpu: &mut Gpu, c: &Canvas, behind: Option<Behind>, time: f32) -> Result<()> {
        if self.view.is_none() {
            unsafe {
                let back: ID3D11Texture2D = self.swap.GetBuffer(0)?;
                gpu.dev.CreateRenderTargetView(&back, None, Some(&mut self.view))?;
            }
        }
        let view = self.view.clone().context("layer target")?;
        gpu.paint(&view, self.w, self.h, c, behind, time, true)?;
        unsafe { self.swap.Present(0, DXGI_PRESENT(0)).ok()? };
        Ok(())
    }
}
