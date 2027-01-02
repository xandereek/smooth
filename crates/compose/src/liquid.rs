//! Hardware Direct3D 11 Liquid Glass renderer: SDF lens refraction, RGB dispersion,
//! Fresnel specular rim, over the live desktop (`behind`) or the wallpaper.
use crate::behind::{Alone, Behind};
use crate::frames::{Clock, Wake};
use smooth_shapes::color::{Color, Palette};
use smooth_shapes::Rect;
use std::mem::size_of;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::{HMODULE, HWND, LUID, RECT};
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::WinRT::Composition::ICompositorInterop;
use windows::UI::Composition::{CompositionBrush, CompositionStretch, Compositor};

/// How far the shader goes on beyond a shape. The compositor cuts the glass out and draws its rim, exactly where it is; this
/// only has to be there already when it is a picture or two ahead of us. Glass that grows is drawn as far as it is going to
/// be, as painting what is in it can take longer than the first pictures of the movement.
const BEYOND: f32 = 14.0;
/// How long the live picture takes to come up in glass that was plain until then, and how long a theme change takes.
const COMES: Duration = Duration::from_millis(90);
pub const THEME: Duration = Duration::from_millis(220);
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
    neck: [f32; 4],
    shapes: [GlassRect; MAX_SHAPES],
}

/// One rounded rectangle (in physical overlay pixels) to refract in the Liquid Glass pass.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LiquidShape {
    pub rect: Rect,
    pub radius: f32,
    /// How much further it goes from here, to any side.
    pub grows: f32,
    /// How wide its narrower side is going to be. Glass that opens into a panel is frosted like one from the first picture on.
    pub narrow: f32,
    /// It comes out of other glass, and is one with it as long as it is inside.
    pub drop: bool,
}

/// Visual parameters passed to the Liquid Glass shader for one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LiquidParams {
    pub tint: (Color, Color),
    pub scale: f32,
    pub rim_alpha: f32,
    pub dark: bool,
    pub pointer: Option<(f32, f32)>,
    /// Where two shapes melt into one: the middle, and how far around it.
    pub neck: Option<(f32, f32, f32)>,
}

/// How softly they do, at 100 %. Across a gap of up to 1.4 times that there is glass.
const MELT: f32 = 9.0;

/// The hairline around the glass, from the upper left corner to the lower right one: how much of `rim_light` is left where. A
/// corner catches the light and the opposite one lets it out again. In between there is hardly a line, as on macOS 26.
pub(crate) const RIM: [(f32, f32); 6] = [(0.0, 0.30), (0.15, 0.15), (0.38, 0.075), (0.66, 0.06), (0.87, 0.10), (1.0, 0.22)];
/// How bright the rim of the glass is.
pub(crate) fn rim_light(pal: &Palette) -> f32 {
    // Respect Border::Off (rim.0.a == 0), keep Border::Normal Apple-subtle, and lift slightly for Border::Clear.
    if pal.rim.0.a <= 0.001 {
        0.0
    } else if pal.dark {
        if pal.rim.0.a >= 0.25 {
            0.92
        } else {
            0.66
        }
    } else if pal.rim.0.r <= 0.5 {
        0.88
    } else {
        0.72
    }
}

impl LiquidParams {
    pub fn from_palette(pal: &Palette, scale: f32, pointer: Option<(f32, f32)>) -> Self {
        Self { tint: pal.tint, scale, rim_alpha: rim_light(pal), dark: pal.dark, pointer, neck: None }
    }
}

/// What `build.rs` has made of them.
const SHADERS: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/shaders.rs"));
pub(crate) fn shader(name: &str) -> Result<&'static [u8]> {
    SHADERS.iter().find(|s| s.0 == name).map(|s| s.1).ok_or_else(Error::empty)
}

fn meets(a: &RECT, b: &RECT) -> Option<RECT> {
    let r = RECT { left: a.left.max(b.left), top: a.top.max(b.top), right: a.right.min(b.right), bottom: a.bottom.min(b.bottom) };
    (r.left < r.right && r.top < r.bottom).then_some(r)
}
fn within(a: &RECT, b: &RECT) -> bool {
    a.left >= b.left && a.top >= b.top && a.right <= b.right && a.bottom <= b.bottom
}
/// All pixels of a place, and so many around it.
fn around(r: Rect, by: f32) -> RECT {
    RECT { left: (r.x - by).floor() as i32, top: (r.y - by).floor() as i32, right: (r.right() + by).ceil() as i32, bottom: (r.bottom() + by).ceil() as i32 }
}
/// How far the shader looks around a shape: it bends the light at the rim, and the five-pass blur pyramid reaches out from there.
fn reach(scale: f32) -> f32 {
    52.0 * scale.max(0.5) + 28.0
}
/// A part of the desktop as it is now, from top to bottom.
pub fn snapshot(r: RECT) -> Option<Vec<u8>> {
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let head = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() };
        let mut bits = std::ptr::null_mut();
        let picture = CreateDIBSection(Some(dc), &BITMAPINFO { bmiHeader: head, ..Default::default() }, DIB_RGB_COLORS, &mut bits, None, 0);
        let out = picture.as_ref().ok().filter(|_| !bits.is_null()).and_then(|b| {
            let was = SelectObject(dc, (*b).into());
            let done = BitBlt(dc, 0, 0, w, h, Some(screen), r.left, r.top, SRCCOPY);
            let _ = GdiFlush();
            SelectObject(dc, was);
            done.ok().map(|_| std::slice::from_raw_parts(bits.cast::<u8>(), (w * h * 4) as usize).to_vec())
        });
        if let Ok(b) = picture {
            let _ = DeleteObject(b.into());
        }
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
        out
    }
}
/// Whether any active shape will sample `TexSoft` in `liquid.hlsl` (panels larger than `72 px`, or overlapping stacked glass).
/// While only resting bar pills are visible, skipping the 4 panel-only blur passes cuts per-frame GPU blur work by ~80%.
fn needs_soft_blur(shapes: &[LiquidShape], scale: f32) -> bool {
    let limit = 72.0 * scale.max(0.5);
    if shapes.iter().any(|s| s.rect.w.min(s.rect.h).max(s.narrow) > limit) {
        return true;
    }
    shapes.iter().enumerate().any(|(i, a)| shapes[i + 1..].iter().any(|b| a.rect.x < b.rect.right() && b.rect.x < a.rect.right() && a.rect.y < b.rect.bottom() && b.rect.y < a.rect.bottom()))
}

/// How far from the pointer its light goes, at 100 %. The shader knows it too.
const SHIMMER: f32 = 180.0;
/// How far a point is from the edge of a shape, on either side.
fn to_rim(r: Rect, (x, y): (f32, f32)) -> f32 {
    let (dx, dy) = ((r.x - x).max(x - r.right()), (r.y - y).max(y - r.bottom()));
    if dx <= 0.0 && dy <= 0.0 {
        -dx.max(dy)
    } else {
        dx.max(0.0).hypot(dy.max(0.0))
    }
}
/// The graphics card that drives the main screen. On a laptop that changes when a screen is plugged in.
fn main_adapter() -> Option<LUID> {
    unsafe { Some(CreateDXGIFactory1::<IDXGIFactory1>().ok()?.EnumAdapters1(0).ok()?.GetDesc1().ok()?.AdapterLuid) }
}

/// Shared hardware Direct3D 11 device and compiled Liquid Glass shaders.
/// Created lazily only when `Glass::Liquid` is active, and dropped when disabled.
pub struct LiquidEngine {
    adapter: LUID,
    device: ID3D11Device,
    ctx: ID3D11DeviceContext1,
    /// `Behind` compares pictures on a thread of its own, so what belongs together has to stay together.
    alone: ID3D11Multithread,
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
    pub fn new() -> Result<Arc<Self>> {
        unsafe {
            let mut device = None;
            let mut ctx = None;
            let levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];
            D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, Some(&levels), D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut ctx))?;
            let device = device.ok_or_else(Error::empty)?;
            let ctx: ID3D11DeviceContext1 = ctx.ok_or_else(Error::empty)?.cast()?;
            let dxgi_dev: IDXGIDevice = device.cast()?;
            let adapter: IDXGIAdapter = dxgi_dev.GetAdapter()?;
            let factory: IDXGIFactory2 = adapter.GetParent()?;
            // Without a graphics card the processor would be busy with nothing else.
            let desc = adapter.cast::<IDXGIAdapter1>()?.GetDesc1()?;
            if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                return Err(DXGI_ERROR_UNSUPPORTED.into());
            }

            let vs_bytes = shader("vs_main")?;
            let down_bytes = shader("ps_blur_down")?;
            let up_bytes = shader("ps_blur_up")?;
            let liq_bytes = shader("ps_liquid")?;

            let mut vs = None;
            device.CreateVertexShader(vs_bytes, None, Some(&mut vs))?;
            let mut ps_down = None;
            device.CreatePixelShader(down_bytes, None, Some(&mut ps_down))?;
            let mut ps_up = None;
            device.CreatePixelShader(up_bytes, None, Some(&mut ps_up))?;
            let mut ps_liquid = None;
            device.CreatePixelShader(liq_bytes, None, Some(&mut ps_liquid))?;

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
            let rdesc = D3D11_RASTERIZER_DESC { FillMode: D3D11_FILL_SOLID, CullMode: D3D11_CULL_BACK, DepthClipEnable: true.into(), ScissorEnable: true.into(), ..Default::default() };
            let mut raster = None;
            device.CreateRasterizerState(&rdesc, Some(&mut raster))?;
            ctx.RSSetState(raster.as_ref());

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

            // A few small rectangles go before the next picture of a game, which hardly notices. Without that they would wait behind it.
            let _ = device.cast::<IDXGIDevice>().and_then(|d| d.SetGPUThreadPriority(7));
            Ok(Arc::new(Self {
                adapter: desc.AdapterLuid,
                alone: device.cast()?,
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

    /// Whether it still is on the graphics card that drives the main screen.
    pub fn at_home(&self) -> bool {
        main_adapter().is_none_or(|a| a == self.adapter)
    }

    /// Release driver scratch/staging GPU memory when panels are closed and idle.
    pub fn trim(&self) {
        let _alone = Alone::new(&self.alone);
        unsafe {
            if let Ok(d) = self.device.cast::<IDXGIDevice3>() {
                d.Trim();
            }
        }
    }
}

/// A picture that stays as it is, in rows of BGRA.
fn picture(device: &ID3D11Device, w: u32, h: u32, bgra: &[u8]) -> Option<ID3D11ShaderResourceView> {
    if w == 0 || h == 0 || bgra.len() < (w * h * 4) as usize {
        return None;
    }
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
    let (mut tex, mut srv) = (None, None);
    unsafe {
        device.CreateTexture2D(&desc, Some(&init), Some(&mut tex)).ok()?;
        device.CreateShaderResourceView(&tex?, None, Some(&mut srv)).ok()?;
    }
    srv
}

/// A smaller picture on the way to a wide blur.
struct Small {
    rtv: ID3D11RenderTargetView,
    srv: ID3D11ShaderResourceView,
    size: (f32, f32),
}
impl Small {
    fn new(device: &ID3D11Device, (w, h): (u32, u32), by: u32) -> Result<Small> {
        let (w, h) = ((w / by).max(1), (h / by).max(1));
        let (_, rtv, srv) = make_tex(device, w, h, DXGI_FORMAT_B8G8R8A8_UNORM, true)?;
        Ok(Small { rtv: rtv.ok_or_else(Error::empty)?, srv, size: (w as f32, h as f32) })
    }
}

/// Multi-level Dual-Kawase blur targets allocated lazily only when large panels (Start/Home/Settings) open.
struct SoftBlur {
    _blur_tex: ID3D11Texture2D,
    blur_rtv: ID3D11RenderTargetView,
    blur_srv: ID3D11ShaderResourceView,
    small: [Small; 3],
}
impl SoftBlur {
    fn new(device: &ID3D11Device, (w, h): (u32, u32)) -> Result<Self> {
        let (blur_tex, blur_rtv, blur_srv) = make_tex(device, (w / 2).max(1), (h / 2).max(1), DXGI_FORMAT_B8G8R8A8_UNORM, true)?;
        let small = [Small::new(device, (w, h), 4)?, Small::new(device, (w, h), 8)?, Small::new(device, (w, h), 4)?];
        Ok(Self { _blur_tex: blur_tex, blur_rtv: blur_rtv.ok_or_else(Error::empty)?, blur_srv, small })
    }
}

/// What the thread that draws is asked for.
enum Job {
    Draw { shapes: Vec<LiquidShape>, rest: Vec<Rect>, params: LiquidParams, moves: bool, most: u32, again: bool },
    Live(Option<Vec<isize>>),
    Wallpaper(ID3D11ShaderResourceView),
    Trim,
}

/// The Liquid Glass of one monitor. It is drawn on a thread of its own: next to a game the graphics card, or the one that
/// compares pictures on the same device, keeps whoever draws waiting for 15 ms at times, and ours has springs to start.
pub struct LiquidTarget {
    engine: Arc<LiquidEngine>,
    brush: CompositionBrush,
    jobs: Sender<Job>,
    state: Arc<State>,
    again: bool,
    last_shapes: Vec<LiquidShape>,
    last_rest: Vec<Rect>,
    last_params: Option<LiquidParams>,
}
#[derive(Default)]
struct State {
    /// Not through with the last picture.
    busy: AtomicBool,
    /// Somebody wanted another one meanwhile.
    missed: AtomicBool,
    /// It waits for the next picture of the screen.
    waits: Arc<AtomicBool>,
    desktop: AtomicBool,
    /// Set by `Behind`'s wake callback whenever a new desktop frame arrived behind glass.
    behind_dirty: AtomicBool,
    /// Set by `Canvas` while a backdrop fade-in, theme transition, or initial live capture is still in flight.
    animating: AtomicBool,
}
impl LiquidTarget {
    pub fn new(engine: Arc<LiquidEngine>, compositor: &Compositor, monitor: isize, width: u32, height: u32, wake: Wake) -> Result<Self> {
        let state = Arc::new(State::default());
        let (mut canvas, brush) = Canvas::new(engine.clone(), compositor, monitor, width, height, wake.clone(), state.clone())?;
        let state = Arc::new(State { waits: canvas.clock.waiting(), ..Default::default() });
        canvas.state = state.clone();
        let ((jobs, asked), told) = (channel(), state.clone());
        let work = move || {
            crate::frames::hurry();
            // Ends with the target.
            while let Ok(job) = asked.recv() {
                let drawn = matches!(job, Job::Draw { .. });
                canvas.work(job);
                told.desktop.store(canvas.desktop, SeqCst);
                if drawn {
                    told.busy.store(false, SeqCst);
                    if told.missed.swap(false, SeqCst) {
                        wake();
                    }
                }
            }
        };
        std::thread::Builder::new().name("glass".into()).spawn(work).map_err(|_| Error::empty())?;
        Ok(Self { engine, brush, jobs, state, again: true, last_shapes: vec![], last_rest: vec![], last_params: None })
    }
    pub fn brush(&self) -> CompositionBrush {
        self.brush.clone()
    }
    pub fn same_engine(&self, engine: &Arc<LiquidEngine>) -> bool {
        Arc::ptr_eq(&self.engine, engine)
    }
    /// Show the windows behind it, without `ours`, or stop with `None`. Until the first picture is there the glass is plain.
    pub fn set_live(&mut self, ours: Option<&[isize]>) {
        self.again = true;
        let _ = self.jobs.send(Job::Live(ours.map(|o| o.to_vec())));
    }
    /// It is the desktop that it shows, and not the wallpaper.
    pub fn shows_desktop(&self) -> bool {
        self.state.desktop.load(SeqCst)
    }
    /// Upload an unblurred wallpaper image as the backdrop (used in Wallpaper mode or as live fallback).
    pub fn set_wallpaper(&mut self, w: u32, h: u32, bgra: &[u8]) {
        if let Some(srv) = picture(&self.engine.device, w, h, bgra) {
            self.again = true;
            let _ = self.jobs.send(Job::Wallpaper(srv));
        }
    }
    /// Draw the next picture even if it is the same.
    pub fn redraw(&mut self) {
        self.again = true;
    }
    /// Release panel-only blur targets while idle with no panels open.
    pub fn trim(&self) {
        let _ = self.jobs.send(Job::Trim);
    }
    /// It is not time yet for another picture, unless new glass is opening right now (`urgent`). `wake` is called when it is.
    pub fn waits(&self, urgent: bool) -> bool {
        if !urgent && self.state.waits.load(SeqCst) {
            return true;
        }
        // Noted first: it may be done in between.
        self.state.missed.store(true, SeqCst);
        let busy = self.state.busy.load(SeqCst);
        if !busy {
            self.state.missed.store(false, SeqCst);
        }
        busy
    }
    /// Draw all visible shapes if the backdrop, shapes, or parameters changed. `rest` is where they are going.
    /// After that `wake` is called for the next picture, at most `most` times a second (0: at the rate of the screen).
    pub fn render(&mut self, shapes: &[LiquidShape], rest: &[Rect], mut params: LiquidParams, moves: bool, most: u32) {
        // Filter pointer outside any rim on the main thread so moving across a panel interior or unrelated events
        // (e.g. 30 Hz audio visualizer ticks) never wake the high-priority glass thread when nothing changed.
        params.pointer = params.pointer.filter(|p| shapes.iter().any(|s| to_rim(s.rect, *p) < SHIMMER * params.scale));
        let unchanged = !moves
            && !self.again
            && !self.state.behind_dirty.load(SeqCst)
            && !self.state.animating.load(SeqCst)
            && self.last_params == Some(params)
            && self.last_shapes == shapes
            && self.last_rest == rest;
        if unchanged {
            return;
        }
        self.last_shapes.clear();
        self.last_shapes.extend_from_slice(shapes);
        self.last_rest.clear();
        self.last_rest.extend_from_slice(rest);
        self.last_params = Some(params);
        self.state.busy.store(true, SeqCst);
        let _ = self.jobs.send(Job::Draw { shapes: shapes.to_vec(), rest: rest.to_vec(), params, moves, most, again: std::mem::take(&mut self.again) });
    }
}

/// What another theme changes about the glass.
#[derive(Clone, Copy)]
struct Look {
    tint: (Color, Color),
    rim: f32,
    /// From 0 in the light theme to 1 in the dark one.
    dark: f32,
    to_dark: bool,
}
impl Look {
    fn towards(&self, to: &Look, t: f32) -> Look {
        let between = |a: f32, b: f32| a + (b - a) * t;
        Look { tint: (self.tint.0.mix(to.tint.0, t), self.tint.1.mix(to.tint.1, t)), rim: between(self.rim, to.rim), dark: between(self.dark, to.dark), to_dark: to.to_dark }
    }
}

/// Swapchain, blur pyramid, and optional live desktop of a monitor. Belongs to the thread that draws.
struct Canvas {
    engine: Arc<LiquidEngine>,
    monitor: isize,
    size: (u32, u32),
    swap: IDXGISwapChain2,
    clock: Clock,
    wake: Wake,
    state: Arc<State>,
    rtv: ID3D11RenderTargetView,
    sharp_srv: ID3D11ShaderResourceView,
    _half_tex: ID3D11Texture2D,
    half_rtv: ID3D11RenderTargetView,
    half_srv: ID3D11ShaderResourceView,
    /// Panel-only blur pyramid (half + quarter + eighth + quarter), allocated lazily on first panel open and freed on idle trim.
    soft: Option<SoftBlur>,
    behind: Option<Behind>,
    /// Where that comes from. It stays when Windows cannot do it, so nobody asks for ever.
    starting: Option<Receiver<Option<Behind>>>,
    /// The first live picture is still to come.
    pending: bool,
    desktop: bool,
    has_backdrop: bool,
    /// How much of what is behind it the glass shows, from plain to all, and when that began.
    clear: f32,
    came: Option<Instant>,
    /// Where the blurred pictures are up to date, and whether `blur_srv` (soft panel blur) was computed for them.
    blurred: Vec<RECT>,
    blurred_soft: bool,
    /// Where something is drawn in the buffer that comes next and in the one on the screen. Nobody knows of a new one.
    drawn: [Option<Vec<RECT>>; 2],
    last_shapes: Vec<LiquidShape>,
    last_params: Option<LiquidParams>,
    /// Another theme does not come at once: the look it had, and since when it changes.
    theme: Option<(Look, Instant)>,
    look: Option<Look>,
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

impl Canvas {
    fn new(engine: Arc<LiquidEngine>, compositor: &Compositor, monitor: isize, width: u32, height: u32, wake: Wake, state: Arc<State>) -> Result<(Self, CompositionBrush)> {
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
                Flags: DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT.0 as u32,
                ..Default::default()
            };
            let swap: IDXGISwapChain2 = engine.factory.CreateSwapChainForComposition(&engine.device, &desc, None)?.cast()?;
            swap.SetMaximumFrameLatency(1)?;
            let back: ID3D11Texture2D = swap.GetBuffer(0)?;
            let mut rtv = None;
            engine.device.CreateRenderTargetView(&back, None, Some(&mut rtv))?;
            let rtv = rtv.ok_or_else(Error::empty)?;

            let surface = compositor.cast::<ICompositorInterop>()?.CreateCompositionSurfaceForSwapChain(&swap)?;
            let sb = compositor.CreateSurfaceBrushWithSurface(&surface)?;
            sb.SetStretch(CompositionStretch::Fill)?;
            let brush: CompositionBrush = sb.cast()?;

            // 1x1 placeholder avoids wasting 8-33 MB of VRAM per monitor before the first backdrop arrives.
            let (_, _, sharp_srv) = make_tex(&engine.device, 1, 1, DXGI_FORMAT_B8G8R8A8_UNORM, false)?;
            let (half_tex, half_rtv, half_srv) = make_tex(&engine.device, (w / 2).max(1), (h / 2).max(1), DXGI_FORMAT_B8G8R8A8_UNORM, true)?;

            let me = Self {
                engine,
                monitor,
                size: (w, h),
                clock: Clock::new(monitor, swap.GetFrameLatencyWaitableObject(), wake.clone()),
                wake,
                state,
                swap,
                rtv,
                sharp_srv,
                _half_tex: half_tex,
                half_rtv: half_rtv.ok_or_else(Error::empty)?,
                half_srv,
                soft: None,
                behind: None,
                starting: None,
                pending: false,
                desktop: false,
                has_backdrop: false,
                clear: 1.0,
                came: None,
                blurred: vec![],
                blurred_soft: false,
                drawn: [None, None],
                last_shapes: vec![],
                last_params: None,
                theme: None,
                look: None,
            };
            Ok((me, brush))
        }
    }

    fn work(&mut self, job: Job) {
        match job {
            Job::Draw { shapes, rest, params, moves, most, again } => {
                if again {
                    self.last_params = None;
                }
                let _ = self.render(&shapes, &rest, params, moves, most);
            }
            Job::Live(ours) => self.set_live(ours),
            Job::Wallpaper(srv) => {
                (self.sharp_srv, self.has_backdrop, self.desktop) = (srv, true, false);
                self.blurred.clear();
                self.blurred_soft = false;
            }
            Job::Trim => {
                let in_use = self.last_params.is_some_and(|p| needs_soft_blur(&self.last_shapes, p.scale));
                if !in_use && self.soft.take().is_some() {
                    self.blurred_soft = false;
                }
                self.engine.trim();
            }
        }
    }

    fn set_live(&mut self, ours: Option<Vec<isize>>) {
        let Some(ours) = ours else {
            (self.behind, self.starting, self.pending) = (None, None, false);
            // Nobody wants to see it again the next time.
            if std::mem::take(&mut self.desktop) {
                self.has_backdrop = false;
            }
            return;
        };
        if self.behind.is_some() || self.starting.is_some() {
            return;
        }
        // Windows takes up to 200 ms for it.
        let (tx, rx) = channel();
        let (device, monitor, wake, state) = (self.engine.device.clone(), self.monitor, self.wake.clone(), self.state.clone());
        let start = move || {
            let (ours, call, st): (Vec<_>, _, _) = (ours.iter().map(|h| HWND(*h as _)).collect(), wake.clone(), state.clone());
            let _ = tx.send(
                Behind::new(&device, HMONITOR(monitor as _), &ours, move || {
                    st.behind_dirty.store(true, SeqCst);
                    call();
                })
                .ok(),
            );
            state.behind_dirty.store(true, SeqCst);
            wake();
        };
        self.starting = std::thread::Builder::new().name("behind".into()).spawn(start).ok().map(|_| rx);
        self.pending = self.starting.is_some() && !self.desktop;
        self.state.animating.store(self.starting.is_some(), SeqCst);
        // Until it is there, what is on the screen right now stands in for it. Plain glass would be dark for as long.
        if self.pending {
            if let Some(srv) = self.at_once() {
                (self.sharp_srv, self.has_backdrop, self.pending, self.clear) = (srv, true, false, 1.0);
                self.blurred.clear();
                self.blurred_soft = false;
            }
        }
    }
    /// The monitor as it is now.
    fn at_once(&self) -> Option<ID3D11ShaderResourceView> {
        let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        unsafe { GetMonitorInfoW(HMONITOR(self.monitor as _), &mut m) }.ok().ok()?;
        let r = m.rcMonitor;
        let (w, h) = ((r.right - r.left) as u32, (r.bottom - r.top) as u32);
        (self.size == (w, h)).then(|| snapshot(r)).flatten().and_then(|px| picture(&self.engine.device, w, h, &px))
    }
    /// Take over what is new behind the glass, once it has arrived in these places.
    fn poll_desktop(&mut self, places: &[Rect]) {
        self.state.behind_dirty.store(false, SeqCst);
        if let Some(b) = self.starting.as_ref().and_then(|s| s.try_recv().ok()) {
            self.pending &= b.is_some();
            self.behind = b;
        }
        let Some(b) = &mut self.behind else { return };
        b.set_watched(&places.iter().map(|r| around(*r, 0.0)).collect::<Vec<_>>());
        let Some(srv) = b.poll() else { return };
        (self.sharp_srv, self.has_backdrop, self.desktop, self.pending) = (srv, true, true, false);
        self.blurred.clear();
        self.blurred_soft = false;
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

    /// Draw these parts only. Their pixels come out as if all of the picture had been drawn.
    fn draw_parts(&self, parts: &[RECT]) {
        for r in parts {
            unsafe {
                self.engine.ctx.RSSetScissorRects(Some(&[*r]));
                self.engine.ctx.Draw(3, 0);
            }
        }
    }

    fn run_blur(&mut self, places: &[RECT], soft: bool) -> Result<()> {
        if soft && self.soft.is_none() {
            self.soft = Some(SoftBlur::new(&self.engine.device, self.size)?);
        }
        unsafe {
            let ctx = &self.engine.ctx;
            let (fw, fh) = (self.size.0.max(1) as f32, self.size.1.max(1) as f32);
            let (hw, hh) = ((self.size.0 / 2).max(1) as f32, (self.size.1 / 2).max(1) as f32);
            // In a smaller picture, and so many of its pixels around: the next pass reads some that lie further out.
            let parts = |size: (f32, f32), by: f32| -> Vec<RECT> {
                let (kx, ky) = (size.0 / fw, size.1 / fh);
                let small = |r: &RECT| Rect { x: r.left as f32 * kx, y: r.top as f32 * ky, w: (r.right - r.left) as f32 * kx, h: (r.bottom - r.top) as f32 * ky };
                places.iter().map(|r| around(small(r), by)).collect()
            };
            ctx.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx.VSSetShader(&self.engine.vs, None);
            ctx.PSSetSamplers(0, Some(&[Some(self.engine.sampler.clone())]));

            let pass = |src: &ID3D11ShaderResourceView, src_sz: (f32, f32), dst: &ID3D11RenderTargetView, dst_sz: (f32, f32), ps: &ID3D11PixelShader, offset: f32, parts: &[RECT]| -> Result<()> {
                let vp = D3D11_VIEWPORT { TopLeftX: 0.0, TopLeftY: 0.0, Width: dst_sz.0, Height: dst_sz.1, MinDepth: 0.0, MaxDepth: 1.0 };
                let cb = BlurCb { texel: [1.0 / src_sz.0, 1.0 / src_sz.1], offset, _pad: 0.0 };
                self.write_cb(&self.engine.blur_cb, &cb)?;
                ctx.RSSetViewports(Some(&[vp]));
                ctx.PSSetShaderResources(0, Some(&[None]));
                ctx.OMSetRenderTargets(Some(&[Some(dst.clone())]), None);
                ctx.PSSetConstantBuffers(0, Some(&[Some(self.engine.blur_cb.clone())]));
                ctx.PSSetShaderResources(0, Some(&[Some(src.clone())]));
                ctx.PSSetShader(ps, None);
                self.draw_parts(parts);
                Ok(())
            };

            // Dual-Kawase pyramid: `half` for pills (~2.2 px, crisp), then down to an eighth and up again for panels
            // (~26 px), where text and stacked modules stand cleanly over whatever is behind.
            let (down, up, half) = (&self.engine.ps_down, &self.engine.ps_up, (hw, hh));
            pass(&self.sharp_srv, (fw, fh), &self.half_rtv, half, down, 1.0, &parts(half, 24.0))?;
            if let Some(sb) = self.soft.as_ref().filter(|_| soft) {
                let [a, b, c] = &sb.small;
                pass(&self.half_srv, half, &a.rtv, a.size, down, 1.25, &parts(a.size, 12.0))?;
                pass(&a.srv, a.size, &b.rtv, b.size, down, 1.35, &parts(b.size, 6.0))?;
                pass(&b.srv, b.size, &c.rtv, c.size, up, 1.35, &parts(c.size, 8.0))?;
                pass(&c.srv, c.size, &sb.blur_rtv, half, up, 1.25, &parts(half, 16.0))?;
            }
            ctx.PSSetShaderResources(0, Some(&[None]));
            Ok(())
        }
    }

    /// Plain glass shows nothing of what is behind it, and the first picture comes up in it gently. Never half of it, nor an old
    /// one. Says whether it is still on its way.
    fn clears(&mut self, now: Instant) -> bool {
        if !self.has_backdrop || self.pending {
            (self.clear, self.came) = (0.0, None);
        } else if self.clear < 1.0 {
            let t = now.saturating_duration_since(*self.came.get_or_insert(now)).as_secs_f32() / COMES.as_secs_f32();
            self.clear = t.clamp(0.0, 1.0);
            return true;
        }
        false
    }

    /// How the glass looks now, and whether it is still on its way to another theme.
    fn look_now(&mut self, params: &LiquidParams, now: Instant) -> (Look, bool) {
        let to = Look { tint: params.tint, rim: params.rim_alpha, dark: if params.dark { 1.0 } else { 0.0 }, to_dark: params.dark };
        if let Some(was) = self.look.filter(|l| l.to_dark != to.to_dark) {
            self.theme = Some((was, now));
        }
        let t = self.theme.map_or(1.0, |(_, since)| now.saturating_duration_since(since).as_secs_f32() / THEME.as_secs_f32());
        let look = match self.theme {
            Some((from, _)) if t < 1.0 => from.towards(&to, t * t * (3.0 - 2.0 * t)),
            _ => to,
        };
        self.theme = self.theme.filter(|_| t < 1.0);
        self.look = Some(look);
        (look, self.theme.is_some())
    }

    fn render(&mut self, shapes: &[LiquidShape], rest: &[Rect], mut params: LiquidParams, moves: bool, most: u32) -> Result<()> {
        // It shimmers only at a rim, so in the middle of a panel nothing has to be drawn for the pointer.
        params.pointer = params.pointer.filter(|p| shapes.iter().any(|s| to_rim(s.rect, *p) < SHIMMER * params.scale));
        let reach = reach(params.scale);
        self.poll_desktop(&rest.iter().map(|r| r.inset(-reach, -reach)).collect::<Vec<_>>());
        let now = Instant::now();
        let clears = self.clears(now);
        let (look, theming) = self.look_now(&params, now);
        self.state.animating.store(clears || theming || self.pending, SeqCst);
        let whole = RECT { left: 0, top: 0, right: self.size.0 as i32, bottom: self.size.1 as i32 };
        let places: Vec<RECT> = shapes.iter().filter_map(|s| meets(&around(s.rect, reach + s.grows), &whole)).collect();
        let need_soft = needs_soft_blur(shapes, params.scale);
        let blurred = places.iter().all(|p| self.blurred.iter().any(|b| within(p, b))) && (!need_soft || self.blurred_soft);
        if blurred && !clears && !theming && self.last_shapes == shapes && self.last_params == Some(params) {
            // It may only be about to set out.
            if moves {
                self.clock.next(most);
            }
            return Ok(());
        }
        self.clock.next(most);
        let engine = self.engine.clone();
        let _alone = Alone::new(&engine.alone);
        // Until all of it has worked, so it is tried again.
        self.last_params = None;
        if self.has_backdrop {
            if !blurred {
                self.run_blur(&places, need_soft)?;
                self.blurred = places;
                self.blurred_soft = need_soft;
            }
        } else {
            self.blurred.clear();
            self.blurred_soft = false;
        }
        let parts: Vec<RECT> = shapes.iter().filter_map(|s| meets(&around(s.rect, BEYOND * params.scale + s.grows + 1.0), &whole)).collect();
        let mut arr = [GlassRect::default(); MAX_SHAPES];
        let count = shapes.len().min(MAX_SHAPES);
        for (dst, s) in arr.iter_mut().zip(shapes.iter().take(count)) {
            dst.rect = [s.rect.x, s.rect.y, s.rect.w, s.rect.h];
            dst.extra = [s.radius, self.clear + if s.drop { 2.0 } else { 0.0 }, BEYOND * params.scale + s.grows, s.narrow];
        }
        let ptr = params.pointer.unwrap_or((-10_000.0, -10_000.0));
        let neck = params.neck.unwrap_or_default();
        let cb = LiquidCb {
            screen_size: [self.size.0 as f32, self.size.1 as f32],
            pointer_pos: [ptr.0, ptr.1],
            tint_top: [look.tint.0.r, look.tint.0.g, look.tint.0.b, look.tint.0.a],
            tint_bot: [look.tint.1.r, look.tint.1.g, look.tint.1.b, look.tint.1.a],
            params: [params.scale, look.rim, look.dark, count as f32],
            neck: [neck.0, neck.1, neck.2, MELT * params.scale],
            shapes: arr,
        };
        self.write_cb(&self.engine.liquid_cb, &cb)?;
        unsafe {
            let ctx = &self.engine.ctx;
            let vp = D3D11_VIEWPORT { TopLeftX: 0.0, TopLeftY: 0.0, Width: self.size.0 as f32, Height: self.size.1 as f32, MinDepth: 0.0, MaxDepth: 1.0 };
            ctx.RSSetViewports(Some(&[vp]));
            ctx.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx.OMSetRenderTargets(Some(&[Some(self.rtv.clone())]), None);
            // Plain glass and not nothing: the compositor cuts the glass out, and may be there before the next picture is.
            let plain = [params.tint.0.r, params.tint.0.g, params.tint.0.b, 1.0];
            match &self.drawn[0] {
                Some(old) if old.is_empty() => {}
                Some(old) => ctx.ClearView(&self.rtv, &plain, Some(old)),
                None => ctx.ClearRenderTargetView(&self.rtv, &plain),
            }
            ctx.VSSetShader(&self.engine.vs, None);
            ctx.PSSetShader(&self.engine.ps_liquid, None);
            ctx.PSSetConstantBuffers(0, Some(&[Some(self.engine.liquid_cb.clone())]));
            ctx.PSSetSamplers(0, Some(&[Some(self.engine.sampler.clone())]));
            let soft_srv = self.soft.as_ref().map_or(&self.half_srv, |sb| &sb.blur_srv);
            ctx.PSSetShaderResources(0, Some(&[Some(self.sharp_srv.clone()), Some(self.half_srv.clone()), Some(soft_srv.clone())]));
            self.draw_parts(&parts);
            ctx.PSSetShaderResources(0, Some(&[None, None, None]));
        }
        self.present(parts, whole)?;
        self.last_shapes.clear();
        self.last_shapes.extend_from_slice(shapes);
        self.last_params = Some(params);
        Ok(())
    }

    /// Hand it over with what is new in it, so that the compositor does not put the whole screen together again.
    fn present(&mut self, parts: Vec<RECT>, whole: RECT) -> Result<()> {
        // If it fails, nobody knows any more what is where.
        let [next, shown] = std::mem::take(&mut self.drawn);
        let mut new = match (&next, &shown) {
            (Some(_), Some(before)) => [parts.as_slice(), before].concat(),
            _ => vec![whole],
        };
        let how = DXGI_PRESENT_PARAMETERS { DirtyRectsCount: new.len() as u32, pDirtyRects: new.as_mut_ptr(), ..Default::default() };
        unsafe { self.swap.Present1(0, DXGI_PRESENT(0), &how).ok()? };
        self.drawn = [shown, Some(parts)];
        Ok(())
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
    fn the_pointer_shimmers_at_a_rim_only() {
        let r = Rect { x: 100.0, y: 100.0, w: 800.0, h: 600.0 };
        assert_eq!(to_rim(r, (500.0, 400.0)), 300.0, "in the middle of a panel");
        assert_eq!(to_rim(r, (890.0, 400.0)), 10.0);
        assert_eq!(to_rim(r, (97.0, 96.0)), 5.0, "outside of a corner");
    }

    /// What glass looks like over a picture as large as the screen, in rows of BGRA.
    fn over((w, h): (u32, u32), picture: &[u8], glass: LiquidShape, params: LiquidParams) -> Vec<u8> {
        use windows::Win32::System::WinRT::*;
        // The compositor wants one on its thread.
        let queue = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
        let _queue = unsafe { CreateDispatcherQueueController(queue) }.unwrap();
        let engine = LiquidEngine::new().unwrap();
        let mut t = Canvas::new(engine.clone(), &Compositor::new().unwrap(), 0, w, h, Arc::new(|| {}), Arc::new(State::default())).unwrap().0;
        t.work(Job::Wallpaper(super::picture(&engine.device, w, h, picture).unwrap()));
        t.render(&[glass], &[], params, false, 0).unwrap();
        let mut out = vec![];
        unsafe {
            // The one that is on the screen now.
            let shown: ID3D11Texture2D = t.swap.GetBuffer(1).unwrap();
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            shown.GetDesc(&mut desc);
            (desc.Usage, desc.BindFlags, desc.CPUAccessFlags, desc.MiscFlags) = (D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ.0 as u32, 0);
            let mut copy = None;
            engine.device.CreateTexture2D(&desc, None, Some(&mut copy)).unwrap();
            let copy = copy.unwrap();
            engine.ctx.CopyResource(&copy, &shown);
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            engine.ctx.Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut m)).unwrap();
            for y in 0..h {
                out.extend_from_slice(std::slice::from_raw_parts(m.pData.cast::<u8>().add((y * m.RowPitch) as usize), (w * 4) as usize));
            }
        }
        out
    }

    #[test]
    fn nothing_is_upside_down_in_the_glass() {
        let (w, h) = (640u32, 480u32);
        // Dark at the top and light at the bottom.
        let ramp: Vec<u8> = (0..h).flat_map(|y| (0..w).flat_map(move |_| [(y * 200 / h) as u8, (y * 200 / h) as u8, (y * 200 / h) as u8, 255])).collect();
        let clear = Color::BLACK.alpha(0.0);
        for (r, radius) in [(Rect { x: 40.0, y: 200.0, w: 300.0, h: 42.0 }, 21.0), (Rect { x: 40.0, y: 60.0, w: 500.0, h: 360.0 }, 34.0)] {
            // Without the light at the rim, which is brighter than what is seen through it.
            let params = LiquidParams { tint: (clear, clear), scale: 1.0, rim_alpha: 0.0, dark: true, pointer: None, neck: None };
            let px = over((w, h), &ramp, LiquidShape { rect: r, radius, grows: 0.0, narrow: 0.0, drop: false }, params);
            let down: Vec<i32> = (r.y as u32 + 1..r.bottom() as u32 - 1).map(|y| px[((y * w + r.cx() as u32) * 4) as usize] as i32).collect();
            let turned = down.windows(2).filter(|p| p[1] < p[0] - 1).count();
            assert!(turned == 0 && down[down.len() - 1] > down[0], "{}x{}: {down:?}", r.w, r.h);
        }
    }

    #[test]
    fn text_is_read_on_glass_over_white_and_dark_glass_is_not_black() {
        let (w, h) = (640u32, 480u32);
        // A low bar and a large panel, as strong as the glass is at first.
        for (r, radius) in [(Rect { x: 40.0, y: 200.0, w: 300.0, h: 42.0 }, 21.0), (Rect { x: 40.0, y: 60.0, w: 500.0, h: 360.0 }, 34.0)] {
            let seen = |dark, grey: u8| {
                let pal = Palette::new(dark, Color::parse("#2f7cf6").unwrap(), 0.62);
                let px =
                    over((w, h), &[grey, grey, grey, 255].repeat((w * h) as usize), LiquidShape { rect: r, radius, grows: 0.0, narrow: 0.0, drop: false }, LiquidParams::from_palette(&pal, 1.0, None));
                let at = ((r.cy() as u32 * w + r.cx() as u32) * 4) as usize;
                (Color { r: px[at + 2] as f32 / 255.0, g: px[at + 1] as f32 / 255.0, b: px[at] as f32 / 255.0, a: 1.0 }, pal.text)
            };
            for (dark, grey) in [(true, 255), (false, 0)] {
                let (glass, text) = seen(dark, grey);
                assert!(glass.contrast(text) >= 4.5, "{}x{} dark {dark}: {}", r.w, r.h, glass.contrast(text));
            }
            let (glass, _) = seen(true, 128);
            assert!(glass.g > 0.3, "{}x{}: {} of 0.5 is left", r.w, r.h, glass.g);
        }
    }

    #[test]
    fn tint_slider_spans_clear_to_nearly_solid() {
        let (w, h) = (640u32, 480u32);
        let accent = Color::parse("#2f7cf6").unwrap();
        for (r, radius) in [(Rect { x: 40.0, y: 200.0, w: 300.0, h: 42.0 }, 14.0), (Rect { x: 40.0, y: 60.0, w: 500.0, h: 360.0 }, 18.0)] {
            for (dark, bg_grey) in [(true, 220u8), (false, 35u8)] {
                let sample = |strength| {
                    let pal = Palette::new(dark, accent, strength);
                    let px = over(
                        (w, h),
                        &[bg_grey, bg_grey, bg_grey, 255].repeat((w * h) as usize),
                        LiquidShape { rect: r, radius, grows: 0.0, narrow: 0.0, drop: false },
                        LiquidParams::from_palette(&pal, 1.0, None),
                    );
                    let at = ((r.cy() as u32 * w + r.cx() as u32) * 4) as usize;
                    px[at + 1] as f32 / 255.0
                };
                let (clear, mid, solid) = (sample(0.30), sample(0.62), sample(0.95));
                if dark {
                    assert!(clear > mid + 0.08 && mid > solid + 0.15 && solid < 0.20, "{}x{} dark: clear={clear:.3} mid={mid:.3} solid={solid:.3}", r.w, r.h);
                } else {
                    assert!(clear < mid - 0.08 && mid < solid - 0.15 && solid > 0.80, "{}x{} light: clear={clear:.3} mid={mid:.3} solid={solid:.3}", r.w, r.h);
                }
            }
        }
    }

    #[test]
    fn needs_soft_blur_skips_panel_passes_for_bar_pills_only() {
        let shape = |x, y, w, h, narrow| LiquidShape { rect: Rect { x, y, w, h }, radius: 14.0, grows: 0.0, narrow, drop: false };
        let pills = [shape(8.0, 1030.0, 220.0, 42.0, 0.0), shape(700.0, 1030.0, 520.0, 42.0, 0.0), shape(1700.0, 1030.0, 212.0, 42.0, 0.0)];
        assert!(!needs_soft_blur(&pills, 1.0));
        assert!(needs_soft_blur(&[shape(40.0, 60.0, 384.0, 420.0, 0.0)], 1.0));
        assert!(needs_soft_blur(&[shape(8.0, 1030.0, 220.0, 42.0, 384.0)], 1.0), "panel opening from pill");
        assert!(needs_soft_blur(&[shape(8.0, 1030.0, 220.0, 42.0, 0.0), shape(100.0, 1030.0, 120.0, 42.0, 0.0)], 1.0), "stacked glass");
    }

    #[test]
    fn every_shader_was_compiled() {
        for entry in ["vs_main", "ps_blur_down", "ps_blur_up", "ps_liquid", "ps_differs"] {
            assert!(shader(entry).expect(entry).starts_with(b"DXBC"), "{entry}");
        }
    }
}
