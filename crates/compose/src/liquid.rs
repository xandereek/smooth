//! Hardware Direct3D 11 Liquid Glass renderer: SDF lens refraction, RGB dispersion,
//! Fresnel specular rim, and event-driven DXGI Desktop Duplication with wallpaper fallback.
use smooth_shapes::color::{Color, Palette};
use smooth_shapes::Rect;
use std::ffi::c_void;
use std::mem::size_of;
use std::rc::Rc;
use windows::core::*;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::WinRT::Composition::ICompositorInterop;
use windows::UI::Composition::{CompositionBrush, CompositionStretch, Compositor};

const SHADER_SRC: &str = include_str!("liquid.hlsl");
/// Maximum simultaneous pills/panels rendered in one Liquid Glass pass per monitor.
pub const MAX_SHAPES: usize = 24;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct BlurCb {
    texel: [f32; 2],
    offset: f32,
    _pad: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct GlassRect {
    rect: [f32; 4],
    extra: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct LiquidCb {
    screen_size: [f32; 2],
    pointer_pos: [f32; 2],
    tint_top: [f32; 4],
    tint_bot: [f32; 4],
    params: [f32; 4],
    shapes: [GlassRect; MAX_SHAPES],
}

/// One rounded rectangle (in physical overlay pixels) to refract in the Liquid Glass pass.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LiquidShape {
    pub rect: Rect,
    pub radius: f32,
}

/// Visual parameters passed to the Liquid Glass shader for one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LiquidParams {
    pub tint: (Color, Color),
    pub scale: f32,
    pub rim_alpha: f32,
    pub dark: bool,
    pub pointer: Option<(f32, f32)>,
}

impl LiquidParams {
    pub fn from_palette(pal: &Palette, scale: f32, pointer: Option<(f32, f32)>) -> Self {
        // Respect Border::Off (rim.0.a == 0), keep Border::Normal Apple-subtle, and lift slightly for Border::Clear.
        let rim_alpha = if pal.rim.0.a <= 0.001 {
            0.0
        } else if pal.dark {
            if pal.rim.0.a >= 0.25 {
                0.78
            } else {
                0.42
            }
        } else if pal.rim.0.r <= 0.5 {
            0.82
        } else {
            0.55
        };
        Self { tint: pal.tint, scale, rim_alpha, dark: pal.dark, pointer }
    }
}

type D3DCompileFn = unsafe extern "system" fn(
    p_src_data: *const c_void,
    src_data_size: usize,
    p_source_name: PCSTR,
    p_defines: *const c_void,
    p_include: *const c_void,
    p_entrypoint: PCSTR,
    p_target: PCSTR,
    flags1: u32,
    flags2: u32,
    pp_code: *mut Option<ID3DBlob>,
    pp_error_msgs: *mut Option<ID3DBlob>,
) -> HRESULT;

fn compile_hlsl(entry: PCSTR, target: PCSTR) -> Result<Vec<u8>> {
    unsafe {
        let dll = LoadLibraryW(w!("d3dcompiler_47.dll"))?;
        let proc = GetProcAddress(dll, s!("D3DCompile")).ok_or_else(Error::from_thread)?;
        let compile: D3DCompileFn = std::mem::transmute(proc);
        let mut code: Option<ID3DBlob> = None;
        let mut errs: Option<ID3DBlob> = None;
        let hr = compile(
            SHADER_SRC.as_ptr().cast(),
            SHADER_SRC.len(),
            s!("liquid.hlsl"),
            std::ptr::null(),
            std::ptr::null(),
            entry,
            target,
            1 << 15, // D3DCOMPILE_OPTIMIZATION_LEVEL3
            0,
            &mut code,
            &mut errs,
        );
        if hr.is_err() {
            let msg = errs
                .as_ref()
                .map(|b| String::from_utf8_lossy(std::slice::from_raw_parts(b.GetBufferPointer().cast::<u8>(), b.GetBufferSize())).into_owned())
                .unwrap_or_else(|| "D3DCompile failed".into());
            return Err(Error::new(hr, msg));
        }
        let blob = code.ok_or_else(|| Error::new(hr, "D3DCompile returned no bytecode"))?;
        let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize()).to_vec();
        Ok(bytes)
    }
}

/// Shared hardware Direct3D 11 device and compiled Liquid Glass shaders.
/// Created lazily only when `Glass::Liquid` is active, and dropped when disabled.
pub struct LiquidEngine {
    device: ID3D11Device,
    ctx: ID3D11DeviceContext,
    factory: IDXGIFactory2,
    vs: ID3D11VertexShader,
    ps_down: ID3D11PixelShader,
    ps_up: ID3D11PixelShader,
    ps_liquid: ID3D11PixelShader,
    sampler: ID3D11SamplerState,
    blur_cb: ID3D11Buffer,
    liquid_cb: ID3D11Buffer,
}

impl LiquidEngine {
    pub fn new() -> Result<Rc<Self>> {
        unsafe {
            let mut device = None;
            let mut ctx = None;
            let levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];
            D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, Some(&levels), D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut ctx))?;
            let device = device.ok_or_else(Error::empty)?;
            let ctx = ctx.ok_or_else(Error::empty)?;
            let dxgi_dev: IDXGIDevice = device.cast()?;
            let adapter: IDXGIAdapter = dxgi_dev.GetAdapter()?;
            let factory: IDXGIFactory2 = adapter.GetParent()?;

            let vs_bytes = compile_hlsl(s!("vs_main"), s!("vs_5_0"))?;
            let down_bytes = compile_hlsl(s!("ps_blur_down"), s!("ps_5_0"))?;
            let up_bytes = compile_hlsl(s!("ps_blur_up"), s!("ps_5_0"))?;
            let liq_bytes = compile_hlsl(s!("ps_liquid"), s!("ps_5_0"))?;

            let mut vs = None;
            device.CreateVertexShader(&vs_bytes, None, Some(&mut vs))?;
            let mut ps_down = None;
            device.CreatePixelShader(&down_bytes, None, Some(&mut ps_down))?;
            let mut ps_up = None;
            device.CreatePixelShader(&up_bytes, None, Some(&mut ps_up))?;
            let mut ps_liquid = None;
            device.CreatePixelShader(&liq_bytes, None, Some(&mut ps_liquid))?;

            let sdesc = D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                MaxLOD: f32::MAX,
                ..Default::default()
            };
            let mut sampler = None;
            device.CreateSamplerState(&sdesc, Some(&mut sampler))?;

            let make_cb = |size: usize| -> Result<ID3D11Buffer> {
                let desc = D3D11_BUFFER_DESC {
                    ByteWidth: size as u32,
                    Usage: D3D11_USAGE_DYNAMIC,
                    BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                    CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                    ..Default::default()
                };
                let mut buf = None;
                device.CreateBuffer(&desc, None, Some(&mut buf))?;
                buf.ok_or_else(Error::empty)
            };
            let blur_cb = make_cb(size_of::<BlurCb>())?;
            let liquid_cb = make_cb(size_of::<LiquidCb>())?;

            Ok(Rc::new(Self {
                device,
                ctx,
                factory,
                vs: vs.ok_or_else(Error::empty)?,
                ps_down: ps_down.ok_or_else(Error::empty)?,
                ps_up: ps_up.ok_or_else(Error::empty)?,
                ps_liquid: ps_liquid.ok_or_else(Error::empty)?,
                sampler: sampler.ok_or_else(Error::empty)?,
                blur_cb,
                liquid_cb,
            }))
        }
    }

    pub fn healthy(&self) -> bool {
        unsafe { self.device.GetDeviceRemovedReason().is_ok() }
    }

    /// Acquire DXGI Desktop Duplication for the output matching `monitor` (`HMONITOR`).
    fn duplicate_output(&self, monitor: isize) -> Option<IDXGIOutputDuplication> {
        unsafe {
            let dxgi_dev: IDXGIDevice = self.device.cast().ok()?;
            let adapter: IDXGIAdapter = dxgi_dev.GetAdapter().ok()?;
            let target = HMONITOR(monitor as _);
            let mut i = 0;
            while let Ok(out) = adapter.EnumOutputs(i) {
                i += 1;
                if out.GetDesc().is_ok_and(|d| d.Monitor == target) {
                    let out1: IDXGIOutput1 = out.cast().ok()?;
                    return out1.DuplicateOutput(&self.device).ok();
                }
            }
            None
        }
    }
}

/// Per-monitor Liquid Glass swapchain, blur pyramid, and optional live desktop duplication.
pub struct LiquidTarget {
    engine: Rc<LiquidEngine>,
    monitor: isize,
    size: (u32, u32),
    swap: IDXGISwapChain1,
    rtv: ID3D11RenderTargetView,
    brush: CompositionBrush,
    sharp_tex: ID3D11Texture2D,
    sharp_srv: ID3D11ShaderResourceView,
    _half_tex: ID3D11Texture2D,
    half_rtv: ID3D11RenderTargetView,
    half_srv: ID3D11ShaderResourceView,
    _qtr_tex: ID3D11Texture2D,
    qtr_rtv: ID3D11RenderTargetView,
    qtr_srv: ID3D11ShaderResourceView,
    _eighth_tex: ID3D11Texture2D,
    eighth_rtv: ID3D11RenderTargetView,
    eighth_srv: ID3D11ShaderResourceView,
    _blur_tex: ID3D11Texture2D,
    blur_rtv: ID3D11RenderTargetView,
    blur_srv: ID3D11ShaderResourceView,
    dupl: Option<IDXGIOutputDuplication>,
    live_wanted: bool,
    has_backdrop: bool,
    backdrop_dirty: bool,
    last_has_backdrop: bool,
    last_shapes: Vec<LiquidShape>,
    last_params: Option<LiquidParams>,
}

fn make_tex(device: &ID3D11Device, w: u32, h: u32, format: DXGI_FORMAT, rtv: bool) -> Result<(ID3D11Texture2D, Option<ID3D11RenderTargetView>, ID3D11ShaderResourceView)> {
    unsafe {
        let mut bind = D3D11_BIND_SHADER_RESOURCE.0;
        if rtv {
            bind |= D3D11_BIND_RENDER_TARGET.0;
        }
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w.max(1),
            Height: h.max(1),
            MipLevels: 1,
            ArraySize: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: bind as u32,
            ..Default::default()
        };
        let mut tex = None;
        device.CreateTexture2D(&desc, None, Some(&mut tex))?;
        let tex = tex.ok_or_else(Error::empty)?;
        let mut srv = None;
        device.CreateShaderResourceView(&tex, None, Some(&mut srv))?;
        let rtv_view = if rtv {
            let mut r = None;
            device.CreateRenderTargetView(&tex, None, Some(&mut r))?;
            r
        } else {
            None
        };
        Ok((tex, rtv_view, srv.ok_or_else(Error::empty)?))
    }
}

impl LiquidTarget {
    pub fn new(engine: Rc<LiquidEngine>, compositor: &Compositor, monitor: isize, width: u32, height: u32, live: bool) -> Result<Self> {
        let (w, h) = (width.max(1), height.max(1));
        unsafe {
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: w,
                Height: h,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                ..Default::default()
            };
            let swap = engine.factory.CreateSwapChainForComposition(&engine.device, &desc, None)?;
            let back: ID3D11Texture2D = swap.GetBuffer(0)?;
            let mut rtv = None;
            engine.device.CreateRenderTargetView(&back, None, Some(&mut rtv))?;
            let rtv = rtv.ok_or_else(Error::empty)?;

            let surface = compositor.cast::<ICompositorInterop>()?.CreateCompositionSurfaceForSwapChain(&swap)?;
            let sb = compositor.CreateSurfaceBrushWithSurface(&surface)?;
            sb.SetStretch(CompositionStretch::Fill)?;
            let brush: CompositionBrush = sb.cast()?;

            let (sharp_tex, _, sharp_srv) = make_tex(&engine.device, w, h, DXGI_FORMAT_B8G8R8A8_UNORM, false)?;
            let (half_tex, half_rtv, half_srv) = make_tex(&engine.device, (w / 2).max(1), (h / 2).max(1), DXGI_FORMAT_B8G8R8A8_UNORM, true)?;
            let (qtr_tex, qtr_rtv, qtr_srv) = make_tex(&engine.device, (w / 4).max(1), (h / 4).max(1), DXGI_FORMAT_B8G8R8A8_UNORM, true)?;
            let (eighth_tex, eighth_rtv, eighth_srv) = make_tex(&engine.device, (w / 8).max(1), (h / 8).max(1), DXGI_FORMAT_B8G8R8A8_UNORM, true)?;
            let (blur_tex, blur_rtv, blur_srv) = make_tex(&engine.device, (w / 2).max(1), (h / 2).max(1), DXGI_FORMAT_B8G8R8A8_UNORM, true)?;
            let dupl = live.then(|| engine.duplicate_output(monitor)).flatten();

            Ok(Self {
                engine,
                monitor,
                size: (w, h),
                swap,
                rtv,
                brush,
                sharp_tex,
                sharp_srv,
                _half_tex: half_tex,
                half_rtv: half_rtv.ok_or_else(Error::empty)?,
                half_srv,
                _qtr_tex: qtr_tex,
                qtr_rtv: qtr_rtv.ok_or_else(Error::empty)?,
                qtr_srv,
                _eighth_tex: eighth_tex,
                eighth_rtv: eighth_rtv.ok_or_else(Error::empty)?,
                eighth_srv,
                _blur_tex: blur_tex,
                blur_rtv: blur_rtv.ok_or_else(Error::empty)?,
                blur_srv,
                dupl,
                live_wanted: live,
                has_backdrop: false,
                backdrop_dirty: false,
                last_has_backdrop: false,
                last_shapes: vec![],
                last_params: None,
            })
        }
    }

    pub fn brush(&self) -> CompositionBrush {
        self.brush.clone()
    }

    pub fn live_active(&self) -> bool {
        self.live_wanted && self.dupl.is_some()
    }

    pub fn has_backdrop(&self) -> bool {
        self.has_backdrop
    }

    pub fn same_engine(&self, engine: &Rc<LiquidEngine>) -> bool {
        Rc::ptr_eq(&self.engine, engine)
    }

    pub fn set_live(&mut self, live: bool) {
        if self.live_wanted == live {
            return;
        }
        self.live_wanted = live;
        self.dupl = live.then(|| self.engine.duplicate_output(self.monitor)).flatten();
        self.backdrop_dirty = true;
    }

    /// Upload an unblurred wallpaper image as the backdrop (used in Wallpaper mode or as live fallback).
    pub fn set_wallpaper(&mut self, w: u32, h: u32, bgra: &[u8]) {
        if w == 0 || h == 0 || bgra.len() < (w * h * 4) as usize {
            return;
        }
        unsafe {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: w,
                Height: h,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_IMMUTABLE,
                BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                ..Default::default()
            };
            let init = D3D11_SUBRESOURCE_DATA { pSysMem: bgra.as_ptr().cast(), SysMemPitch: w * 4, SysMemSlicePitch: 0 };
            let mut tex = None;
            if self.engine.device.CreateTexture2D(&desc, Some(&init), Some(&mut tex)).is_err() {
                return;
            }
            let Some(tex) = tex else { return };
            let mut srv = None;
            if self.engine.device.CreateShaderResourceView(&tex, None, Some(&mut srv)).is_err() {
                return;
            }
            if let Some(srv) = srv {
                self.sharp_tex = tex;
                self.sharp_srv = srv;
                self.has_backdrop = true;
                self.backdrop_dirty = true;
            }
        }
    }

    /// Poll DXGI Desktop Duplication without blocking. Returns true if a new live desktop frame arrived.
    pub fn poll_desktop(&mut self) -> bool {
        if !self.live_wanted {
            return false;
        }
        if self.dupl.is_none() {
            self.dupl = self.engine.duplicate_output(self.monitor);
        }
        let Some(dupl) = &self.dupl else { return false };
        unsafe {
            let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut res = None;
            let timeout = if self.has_backdrop { 0 } else { 50 };
            match dupl.AcquireNextFrame(timeout, &mut info, &mut res) {
                Ok(()) => {
                    let mut updated = false;
                    if let Some(tex) = res.and_then(|r| r.cast::<ID3D11Texture2D>().ok()) {
                        let mut d = D3D11_TEXTURE2D_DESC::default();
                        tex.GetDesc(&mut d);
                        let mut sd = D3D11_TEXTURE2D_DESC::default();
                        self.sharp_tex.GetDesc(&mut sd);
                        if (d.Width, d.Height, d.Format) != (sd.Width, sd.Height, sd.Format) || sd.Usage != D3D11_USAGE_DEFAULT {
                            if let Ok((t, _, s)) = make_tex(&self.engine.device, d.Width, d.Height, d.Format, false) {
                                (self.sharp_tex, self.sharp_srv) = (t, s);
                            }
                        }
                        self.engine.ctx.CopyResource(&self.sharp_tex, &tex);
                        self.has_backdrop = true;
                        self.backdrop_dirty = true;
                        updated = true;
                    }
                    let _ = dupl.ReleaseFrame();
                    updated
                }
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => false,
                Err(e) if e.code() == DXGI_ERROR_ACCESS_LOST => {
                    self.dupl = None;
                    false
                }
                Err(_) => {
                    self.dupl = None;
                    false
                }
            }
        }
    }

    fn write_cb<T: Copy>(&self, buf: &ID3D11Buffer, data: &T) -> Result<()> {
        unsafe {
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            self.engine.ctx.Map(buf, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped))?;
            std::ptr::copy_nonoverlapping(data as *const T as *const u8, mapped.pData.cast::<u8>(), size_of::<T>());
            self.engine.ctx.Unmap(buf, 0);
            Ok(())
        }
    }

    fn run_blur(&self) -> Result<()> {
        unsafe {
            let ctx = &self.engine.ctx;
            let (fw, fh) = (self.size.0.max(1) as f32, self.size.1.max(1) as f32);
            let (hw, hh) = ((self.size.0 / 2).max(1) as f32, (self.size.1 / 2).max(1) as f32);
            let (qw, qh) = ((self.size.0 / 4).max(1) as f32, (self.size.1 / 4).max(1) as f32);
            let (ew, eh) = ((self.size.0 / 8).max(1) as f32, (self.size.1 / 8).max(1) as f32);
            ctx.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx.VSSetShader(&self.engine.vs, None);
            ctx.PSSetSamplers(0, Some(&[Some(self.engine.sampler.clone())]));

            let pass = |src: &ID3D11ShaderResourceView, src_sz: (f32, f32), dst: &ID3D11RenderTargetView, dst_sz: (f32, f32), ps: &ID3D11PixelShader, offset: f32| -> Result<()> {
                let vp = D3D11_VIEWPORT { TopLeftX: 0.0, TopLeftY: 0.0, Width: dst_sz.0, Height: dst_sz.1, MinDepth: 0.0, MaxDepth: 1.0 };
                let cb = BlurCb { texel: [1.0 / src_sz.0, 1.0 / src_sz.1], offset, _pad: 0.0 };
                self.write_cb(&self.engine.blur_cb, &cb)?;
                ctx.RSSetViewports(Some(&[vp]));
                ctx.PSSetShaderResources(0, Some(&[None]));
                ctx.OMSetRenderTargets(Some(&[Some(dst.clone())]), None);
                ctx.PSSetConstantBuffers(0, Some(&[Some(self.engine.blur_cb.clone())]));
                ctx.PSSetShaderResources(0, Some(&[Some(src.clone())]));
                ctx.PSSetShader(ps, None);
                ctx.Draw(3, 0);
                Ok(())
            };

            // 5-pass Dual-Kawase pyramid: sharp -> half (kept as soft frost) -> quarter -> eighth -> quarter -> blur (deep creamy blur).
            pass(&self.sharp_srv, (fw, fh), &self.half_rtv, (hw, hh), &self.engine.ps_down, 1.6)?;
            pass(&self.half_srv, (hw, hh), &self.qtr_rtv, (qw, qh), &self.engine.ps_down, 1.9)?;
            pass(&self.qtr_srv, (qw, qh), &self.eighth_rtv, (ew, eh), &self.engine.ps_down, 2.0)?;
            pass(&self.eighth_srv, (ew, eh), &self.qtr_rtv, (qw, qh), &self.engine.ps_up, 2.0)?;
            pass(&self.qtr_srv, (qw, qh), &self.blur_rtv, (hw, hh), &self.engine.ps_up, 1.9)?;
            ctx.PSSetShaderResources(0, Some(&[None]));
            Ok(())
        }
    }

    /// Render all visible Liquid Glass shapes if the backdrop, shapes, or parameters changed.
    pub fn render(&mut self, shapes: &[LiquidShape], params: LiquidParams) -> Result<bool> {
        let changed = self.backdrop_dirty || self.last_has_backdrop != self.has_backdrop || self.last_shapes != shapes || self.last_params != Some(params);
        if !changed {
            return Ok(false);
        }
        if self.has_backdrop && self.backdrop_dirty {
            self.run_blur()?;
            self.backdrop_dirty = false;
        }
        let mut arr = [GlassRect::default(); MAX_SHAPES];
        let count = shapes.len().min(MAX_SHAPES);
        let has_bg = if self.has_backdrop { 1.0 } else { 0.0 };
        for (dst, s) in arr.iter_mut().zip(shapes.iter().take(count)) {
            dst.rect = [s.rect.x, s.rect.y, s.rect.w, s.rect.h];
            dst.extra = [s.radius, has_bg, 0.0, 0.0];
        }
        let ptr = params.pointer.unwrap_or((-10_000.0, -10_000.0));
        let cb = LiquidCb {
            screen_size: [self.size.0 as f32, self.size.1 as f32],
            pointer_pos: [ptr.0, ptr.1],
            tint_top: [params.tint.0.r, params.tint.0.g, params.tint.0.b, params.tint.0.a],
            tint_bot: [params.tint.1.r, params.tint.1.g, params.tint.1.b, params.tint.1.a],
            params: [params.scale, params.rim_alpha, if params.dark { 1.0 } else { 0.0 }, count as f32],
            shapes: arr,
        };
        self.write_cb(&self.engine.liquid_cb, &cb)?;
        unsafe {
            let ctx = &self.engine.ctx;
            let vp = D3D11_VIEWPORT { TopLeftX: 0.0, TopLeftY: 0.0, Width: self.size.0 as f32, Height: self.size.1 as f32, MinDepth: 0.0, MaxDepth: 1.0 };
            ctx.RSSetViewports(Some(&[vp]));
            ctx.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx.OMSetRenderTargets(Some(&[Some(self.rtv.clone())]), None);
            ctx.ClearRenderTargetView(&self.rtv, &[0.0, 0.0, 0.0, 0.0]);
            ctx.VSSetShader(&self.engine.vs, None);
            ctx.PSSetShader(&self.engine.ps_liquid, None);
            ctx.PSSetConstantBuffers(0, Some(&[Some(self.engine.liquid_cb.clone())]));
            ctx.PSSetSamplers(0, Some(&[Some(self.engine.sampler.clone())]));
            ctx.PSSetShaderResources(0, Some(&[Some(self.sharp_srv.clone()), Some(self.half_srv.clone()), Some(self.blur_srv.clone())]));
            ctx.Draw(3, 0);
            ctx.PSSetShaderResources(0, Some(&[None, None, None]));
            let _ = self.swap.Present(0, DXGI_PRESENT(0));
        }
        self.last_has_backdrop = self.has_backdrop;
        self.last_shapes.clear();
        self.last_shapes.extend_from_slice(shapes);
        self.last_params = Some(params);
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_buffers_are_16_byte_aligned() {
        assert_eq!(size_of::<BlurCb>() % 16, 0);
        assert_eq!(size_of::<GlassRect>() % 16, 0);
        assert_eq!(size_of::<LiquidCb>() % 16, 0);
    }

    #[test]
    fn hlsl_shaders_compile_cleanly() {
        for (entry, target) in [("vs_main", "vs_5_0"), ("ps_blur_down", "ps_5_0"), ("ps_blur_up", "ps_5_0"), ("ps_liquid", "ps_5_0")] {
            let entry_c = std::ffi::CString::new(entry).unwrap();
            let target_c = std::ffi::CString::new(target).unwrap();
            let bytes = compile_hlsl(PCSTR(entry_c.as_ptr().cast()), PCSTR(target_c.as_ptr().cast())).expect(entry);
            assert!(!bytes.is_empty(), "{entry} produced empty DXBC");
        }
    }
}
