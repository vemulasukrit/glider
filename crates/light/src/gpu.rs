//! The graphics chip works in small pieces, so the screen of the user never stutters.

use std::ptr::null;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_11_0, ID3DBlob};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R32G32_FLOAT, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC};
use windows::core::{HRESULT, PCSTR, s};

use crate::{Quality, program};

/// One piece of work may take so long. The desktop is drawn in between.
const PIECE: Duration = Duration::from_millis(24);
/// Smaller pieces are not quicker: the chip follows this many rays at the same time, and waits for the longest one.
const LEAST: u32 = 16_384;

pub struct Light {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
}

/// Light, colour of the surface and its direction for every point, as sums.
pub struct Raw {
    pub w: usize,
    pub h: usize,
    pub sum: Vec<[f32; 4]>,
    pub skin: Vec<[f32; 4]>,
    pub way: Vec<[f32; 4]>,
}

struct Sheet {
    buffer: ID3D11Buffer,
    view: ID3D11UnorderedAccessView,
    many: u32,
}

// Called by hand: the Windows crate would have to be built anew for this one function.
#[link(name = "d3dcompiler_47", kind = "raw-dylib")]
unsafe extern "system" {
    #[link_name = "D3DCompile"]
    fn d3d_compile(code: *const u8, long: usize, name: *const u8, defines: *const u8, include: *const u8, entry: PCSTR, target: PCSTR, how: u32, effect: u32, out: *mut Option<ID3DBlob>, errors: *mut Option<ID3DBlob>) -> HRESULT;
}
/// The driver improves the program by itself. Without this the compiler needs minutes for a large scene.
const SKIP_OPTIMIZATION: u32 = 1 << 2;

fn compile(code: &str, entry: PCSTR) -> Result<Vec<u8>> {
    let (mut out, mut errors): (Option<ID3DBlob>, Option<ID3DBlob>) = (None, None);
    let bytes = |b: &ID3DBlob| unsafe { std::slice::from_raw_parts(b.GetBufferPointer().cast::<u8>(), b.GetBufferSize()).to_vec() };
    let done = unsafe { d3d_compile(code.as_ptr(), code.len(), null(), null(), null(), entry, s!("cs_5_0"), SKIP_OPTIMIZATION, 0, &mut out, &mut errors) };
    if done.is_err() {
        let all = errors.map(|e| String::from_utf8_lossy(&bytes(&e)).into_owned()).unwrap_or_default();
        bail!("{}", all.lines().filter(|l| l.contains("error")).take(12).collect::<Vec<_>>().join("\n"));
    }
    Ok(bytes(&out.context("no program came back")?))
}

impl Light {
    pub fn new() -> Result<Light> {
        let (mut device, mut context) = (None, None);
        unsafe {
            D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, Default::default(), D3D11_CREATE_DEVICE_FLAG(0), Some(&[D3D_FEATURE_LEVEL_11_0]), D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context))?;
        }
        Ok(Light { device: device.context("no graphics")?, context: context.context("no graphics")? })
    }

    fn sheet(&self, many: u32) -> Result<Sheet> {
        let (mut buffer, mut view) = (None, None);
        let d = D3D11_BUFFER_DESC { ByteWidth: many * 16, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_UNORDERED_ACCESS.0 as u32, CPUAccessFlags: 0, MiscFlags: D3D11_RESOURCE_MISC_BUFFER_STRUCTURED.0 as u32, StructureByteStride: 16 };
        let v = D3D11_UNORDERED_ACCESS_VIEW_DESC {
            Format: DXGI_FORMAT_UNKNOWN,
            ViewDimension: D3D11_UAV_DIMENSION_BUFFER,
            Anonymous: D3D11_UNORDERED_ACCESS_VIEW_DESC_0 { Buffer: D3D11_BUFFER_UAV { FirstElement: 0, NumElements: many, Flags: 0 } },
        };
        unsafe {
            self.device.CreateBuffer(&d, None, Some(&mut buffer))?;
            let buffer = buffer.context("no memory")?;
            self.device.CreateUnorderedAccessView(&buffer, Some(&v), Some(&mut view))?;
            let view = view.context("no memory")?;
            self.context.ClearUnorderedAccessViewFloat(&view, &[0.0; 4]);
            self.context.ClearUnorderedAccessViewUint(&view, &[0; 4]);
            Ok(Sheet { buffer, view, many })
        }
    }

    fn read(&self, s: &Sheet) -> Result<Vec<[f32; 4]>> {
        let mut copy = None;
        let d = D3D11_BUFFER_DESC { ByteWidth: s.many * 16, Usage: D3D11_USAGE_STAGING, BindFlags: 0, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, MiscFlags: D3D11_RESOURCE_MISC_BUFFER_STRUCTURED.0 as u32, StructureByteStride: 16 };
        unsafe {
            self.device.CreateBuffer(&d, None, Some(&mut copy))?;
            let copy = copy.context("no memory")?;
            self.context.CopyResource(&copy, &s.buffer);
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            self.context.Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
            let all = std::slice::from_raw_parts(m.pData.cast::<[f32; 4]>(), s.many as usize).to_vec();
            self.context.Unmap(&copy, 0);
            Ok(all)
        }
    }

    /// Follows the light. `look` gets how far it is (0 to 1), and may say stop with false.
    pub fn render(&self, scene: &str, q: Quality, mut look: impl FnMut(f32) -> bool) -> Result<Raw> {
        let code = program(scene, q.bounces);
        let began = Instant::now();
        let tell = |what: &str| if std::env::var_os("LIGHT_TELL").is_some() { eprintln!("{:6.2} s  {what}", began.elapsed().as_secs_f32()) };
        let (light, dome) = std::thread::scope(|s| {
            let a = s.spawn(|| compile(&code, s!("Light")));
            let b = compile(&code, s!("Dome"));
            (a.join().unwrap_or_else(|_| bail!("the compiler broke")), b)
        });
        tell("compiled");
        let (mut light_, mut dome_) = (None, None);
        let (sum, skin, way, sky) = (self.sheet(q.w * q.h)?, self.sheet(q.w * q.h)?, self.sheet(q.w * q.h)?, self.sheet(512 * 257)?);
        let (mut frame, mut query) = (None, None);
        let d = D3D11_BUFFER_DESC { ByteWidth: 32, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default() };
        unsafe {
            self.device.CreateComputeShader(&light?, None, Some(&mut light_))?;
            self.device.CreateComputeShader(&dome?, None, Some(&mut dome_))?;
            self.device.CreateBuffer(&d, None, Some(&mut frame))?;
            self.device.CreateQuery(&D3D11_QUERY_DESC { Query: D3D11_QUERY_EVENT, MiscFlags: 0 }, Some(&mut query))?;
        }
        tell("the driver took it");
        // The table of random numbers. The second colour is the same table, moved: that makes noise in three directions.
        let mut table = vec![[0f32; 2]; 256 * 256];
        let mut s = 0x9E37_79B9u32;
        for t in &mut table {
            s = s.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
            let v = (s >> (s >> 28).wrapping_add(4) ^ s).wrapping_mul(277_803_737);
            t[0] = (v >> 22 ^ v) as f32 / u32::MAX as f32;
        }
        for i in 0..table.len() {
            table[i][1] = table[((i / 256 + 239) % 256) * 256 + (i % 256 + 37) % 256][0];
        }
        let (mut texture, mut numbers, mut wrap) = (None, None, None);
        let d = D3D11_TEXTURE2D_DESC { Width: 256, Height: 256, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_R32G32_FLOAT, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_IMMUTABLE, BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32, ..Default::default() };
        let from = D3D11_SUBRESOURCE_DATA { pSysMem: table.as_ptr().cast(), SysMemPitch: 256 * 8, SysMemSlicePitch: 0 };
        let round = D3D11_SAMPLER_DESC { Filter: D3D11_FILTER_MIN_MAG_MIP_POINT, AddressU: D3D11_TEXTURE_ADDRESS_WRAP, AddressV: D3D11_TEXTURE_ADDRESS_WRAP, AddressW: D3D11_TEXTURE_ADDRESS_WRAP, ComparisonFunc: D3D11_COMPARISON_NEVER, ..Default::default() };
        unsafe {
            self.device.CreateTexture2D(&d, Some(&from), Some(&mut texture))?;
            self.device.CreateShaderResourceView(&texture.context("no memory")?, None, Some(&mut numbers))?;
            self.device.CreateSamplerState(&round, Some(&mut wrap))?;
            self.context.CSSetShaderResources(0, Some(&[numbers]));
            self.context.CSSetSamplers(0, Some(&[wrap]));
        }
        let (frame, query) = (frame.context("no memory")?, query.context("no memory")?);
        let c = &self.context;
        let beat: f64;
        let wait = || -> Result<()> {
            unsafe {
                c.End(&query);
                c.Flush();
                let (since, mut done) = (Instant::now(), 0i32);
                while done == 0 {
                    c.GetData(&query, Some((&raw mut done).cast()), 4, 0)?;
                    if since.elapsed() > Duration::from_secs(20) {
                        bail!("the graphics chip hangs");
                    }
                    if done == 0 {
                        std::thread::sleep(Duration::from_micros(400));
                    }
                }
                Ok(())
            }
        };
        unsafe {
            c.CSSetUnorderedAccessViews(0, 4, Some([Some(sum.view.clone()), Some(skin.view.clone()), Some(way.view.clone()), Some(sky.view.clone())].as_ptr()), None);
            c.CSSetConstantBuffers(0, Some(&[Some(frame.clone())]));
            c.CSSetShader(&dome_.context("no program")?, None);
            c.Dispatch(64, 33, 1);
            wait()?;
            tell("sky is ready");
            // How fast its clock runs.
            let mut check = None;
            self.device.CreateQuery(&D3D11_QUERY_DESC { Query: D3D11_QUERY_TIMESTAMP_DISJOINT, MiscFlags: 0 }, Some(&mut check))?;
            let check = check.context("no clock")?;
            c.Begin(&check);
            c.End(&check);
            wait()?;
            let mut d = D3D11_QUERY_DATA_TIMESTAMP_DISJOINT::default();
            c.GetData(&check, Some((&raw mut d).cast()), size_of_val(&d) as u32, 0)?;
            beat = d.Frequency.max(1) as f64;
            c.CSSetShader(&light_.context("no program")?, None);
        }
        // Pieces grow and shrink with what the chip manages, by its own clock: this thread may be woken late.
        const QUEUE: usize = 4;
        let stamp = || -> Result<ID3D11Query> {
            let mut q = None;
            unsafe { self.device.CreateQuery(&D3D11_QUERY_DESC { Query: D3D11_QUERY_TIMESTAMP, MiscFlags: 0 }, Some(&mut q))? };
            q.context("no clock")
        };
        let clocks: Vec<(ID3D11Query, ID3D11Query)> = (0..QUEUE).map(|_| Ok((stamp()?, stamp()?))).collect::<Result<_>>()?;
        let read = |q: &ID3D11Query| -> Result<u64> {
            let (since, mut at) = (Instant::now(), 0u64);
            loop {
                // S_FALSE (not ready) is no error, and leaves the number alone.
                unsafe { c.GetData(q, Some((&raw mut at).cast()), 8, 0)? };
                if at != 0 {
                    return Ok(at);
                }
                if since.elapsed() > Duration::from_secs(20) {
                    bail!("the graphics chip hangs");
                }
                std::thread::sleep(Duration::from_micros(300));
            }
        };
        let (mut sent, mut seen) = (0usize, 0usize);
        // Points in one piece. Rows of 8, as the program works in squares of 8.
        let mut piece = LEAST;
        let mut longest = Duration::ZERO;
        for ray in 0..q.rays {
            let mut y = 0;
            while y < q.h {
                let mut x = 0;
                let high = (((piece as f32 / 3.0).sqrt() as u32).next_multiple_of(8)).min(q.h - y).max(1);
                while x < q.w {
                    let wide = (piece / high).next_multiple_of(8).clamp(8, 2048).min(q.w - x);
                    if sent - seen == QUEUE {
                        let k = &clocks[seen % QUEUE];
                        let took = Duration::from_secs_f64(read(&k.1)?.saturating_sub(read(&k.0)?) as f64 / beat);
                        seen += 1;
                        longest = longest.max(took);
                        if took > PIECE && piece > LEAST {
                            piece = (piece * 2 / 3).max(LEAST);
                        } else if took < PIECE / 3 && piece < 1 << 20 {
                            piece = piece * 5 / 4;
                        }
                    }
                    let k = &clocks[sent % QUEUE];
                    let numbers: [u32; 8] = [q.w, q.h, x, y, ray, 0, 0, 0];
                    unsafe {
                        c.UpdateSubresource(&frame, 0, None, numbers.as_ptr().cast(), 0, 0);
                        c.End(&k.0);
                        c.Dispatch(wide.div_ceil(8), high.div_ceil(8), 1);
                        c.End(&k.1);
                        c.Flush();
                    }
                    sent += 1;
                    x += wide;
                }
                y += high;
            }
            tell(&format!("round {} done, pieces of {piece}, the longest took {longest:.0?}", ray + 1));
            if !look((ray + 1) as f32 / q.rays as f32) {
                break;
            }
        }
        wait()?;
        unsafe { c.CSSetUnorderedAccessViews(0, 4, Some([None, None, None, None].as_ptr()), None) };
        Ok(Raw { w: q.w as usize, h: q.h as usize, sum: self.read(&sum)?, skin: self.read(&skin)?, way: self.read(&way)? })
    }
}
