//! Devices shared by the whole process, and surfaces to paint on.
use crate::effect::{Effect, MIXED};
use crate::glass::span;
use crate::painter::{Painter, Shared};
use smooth_shapes::color::Color;
use smooth_shapes::{rect, Rect};
use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Foundation::Size;
use windows::Graphics::DirectX::{DirectXAlphaMode, DirectXPixelFormat};
use windows::Win32::Foundation::{HMODULE, POINT, RECT};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::WinRT::Composition::*;
use windows::UI::Composition::*;
use windows_numerics::{Matrix3x2, Vector2};

pub struct Gfx {
    pub compositor: Compositor,
    pub factory: ID2D1Factory1,
    device: RefCell<ID2D1Device>,
    d3d: RefCell<ID3D11Device>,
    surfaces: CompositionGraphicsDevice,
    pub shared: Rc<Shared>,
    /// Bumped when the graphics device is replaced; every surface must be painted again.
    generation: Cell<u64>,
    mixer: OnceCell<CompositionEffectFactory>,
    /// Those in use, as making one takes longer than all else about a card.
    pub(crate) gradients: RefCell<Vec<Gradient>>,
}

/// Its colours, and where each of them is.
type Gradient = (Vec<(f32, Color)>, ID2D1GradientStopCollection);

/// Painting happens on the processor: a page is a few milliseconds of work, once, and every
/// movement after that belongs to the system compositor. A device on the graphics card paints no
/// faster and costs some 80 MB of driver memory, a dozen threads, and on laptops an awake card.
fn d3d_device() -> Result<ID3D11Device> {
    unsafe {
        let mut dev = None;
        let mut last = Error::empty();
        for kind in [D3D_DRIVER_TYPE_WARP, D3D_DRIVER_TYPE_HARDWARE] {
            match D3D11CreateDevice(None, kind, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut dev), None, None) {
                Ok(()) => break,
                Err(e) => last = e,
            }
        }
        dev.ok_or(last)
    }
}

impl Gfx {
    /// The calling thread needs a dispatcher queue.
    pub fn new() -> Result<Rc<Gfx>> {
        unsafe {
            let compositor = Compositor::new()?;
            let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let d3d = d3d_device()?;
            let device = factory.CreateDevice(&d3d.cast::<IDXGIDevice>()?)?;
            let surfaces = compositor.cast::<ICompositorInterop>()?.CreateGraphicsDevice(&device)?;
            Ok(Rc::new(Gfx {
                compositor,
                shared: Rc::new(Shared::new(&factory)?),
                factory,
                device: RefCell::new(device),
                d3d: RefCell::new(d3d),
                surfaces,
                generation: Cell::new(1),
                mixer: OnceCell::new(),
                gradients: RefCell::default(),
            }))
        }
    }
    /// Only what is needed to measure text.
    pub fn fonts() -> Result<Shared> {
        unsafe { Shared::new(&D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?) }
    }
    pub fn generation(&self) -> u64 {
        self.generation.get()
    }
    /// Call when the display changes or painting fails. Returns true when everything must be repainted.
    pub fn recover(&self) -> bool {
        unsafe {
            if self.d3d.borrow().GetDeviceRemovedReason().is_ok() {
                return false;
            }
            let made = (|| -> Result<()> {
                let d3d = d3d_device()?;
                let device = self.factory.CreateDevice(&d3d.cast::<IDXGIDevice>()?)?;
                self.surfaces.cast::<ICompositionGraphicsDeviceInterop>()?.SetRenderingDevice(&device)?;
                self.gradients.borrow_mut().clear();
                *self.d3d.borrow_mut() = d3d;
                *self.device.borrow_mut() = device;
                Ok(())
            })();
            if made.is_ok() {
                self.generation.set(self.generation.get() + 1);
            }
            made.is_ok()
        }
    }
    /// Give back memory kept for speed; called when nothing is open.
    pub fn trim(&self) {
        unsafe {
            self.device.borrow().ClearResources(0);
            if let Ok(d) = self.d3d.borrow().cast::<IDXGIDevice3>() {
                d.Trim();
            }
        }
    }
    pub fn layer(self: &Rc<Self>) -> Result<Layer> {
        Ok(Layer {
            visual: self.compositor.CreateSpriteVisual()?,
            brush: self.compositor.CreateSurfaceBrush()?,
            gfx: self.clone(),
            surface: RefCell::new(None),
            size: Cell::new((0, 0)),
            painted: Cell::new(0),
            at: Cell::new(None),
            until: Cell::new(None),
            was: RefCell::new(None),
        })
    }
    /// A brush that shows `was` and becomes `now`.
    fn mix(&self, was: &CompositionSurfaceBrush, now: &CompositionSurfaceBrush, time: Duration) -> Result<CompositionEffectBrush> {
        let c = &self.compositor;
        if self.mixer.get().is_none() {
            let _ = self.mixer.set(c.CreateEffectFactoryWithProperties(&Effect::mix()?, &windows_collections::IIterable::from(vec![MIXED.clone()]))?);
        }
        let b = self.mixer.get().unwrap().CreateBrush()?;
        b.SetSourceParameter(h!("was"), was)?;
        b.SetSourceParameter(h!("now"), now)?;
        let a = c.CreateScalarKeyFrameAnimation()?;
        a.InsertKeyFrame(0.0, 0.0)?;
        // Begins at once, and does not rush: colours change with it.
        a.InsertKeyFrameWithEasingFunction(1.0, 1.0, &c.CreateCubicBezierEasingFunction(Vector2 { X: 0.2, Y: 0.6 }, Vector2 { X: 0.35, Y: 1.0 })?)?;
        a.SetDuration(span(time))?;
        b.Properties()?.StartAnimation(MIXED, &a)?;
        Ok(b)
    }
    /// Paint into memory instead of on screen. Pixels are premultiplied BGRA.
    pub fn offscreen(&self, w: u32, h: u32, scale: f32, draw: impl FnOnce(&mut Painter)) -> Result<Vec<u8>> {
        unsafe {
            let dc = self.device.borrow().CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let format = D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED };
            let mut props = D2D1_BITMAP_PROPERTIES1 { pixelFormat: format, dpiX: 96.0, dpiY: 96.0, bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET, ..Default::default() };
            let size = D2D_SIZE_U { width: w, height: h };
            let target = dc.CreateBitmap(size, None, 0, &props)?;
            props.bitmapOptions = D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW;
            let read = dc.CreateBitmap(size, None, 0, &props)?;
            dc.SetTarget(&target);
            dc.BeginDraw();
            dc.Clear(None);
            let base = Matrix3x2 { M11: scale, M12: 0.0, M21: 0.0, M22: scale, M31: 0.0, M32: 0.0 };
            draw(&mut Painter::new(&dc, self, base, scale, (w as f32 / scale, h as f32 / scale)));
            dc.EndDraw(None, None)?;
            read.CopyFromBitmap(None, &target, None)?;
            let m = read.Map(D2D1_MAP_OPTIONS_READ)?;
            let mut out = Vec::with_capacity((w * h * 4) as usize);
            for y in 0..h as usize {
                out.extend_from_slice(std::slice::from_raw_parts(m.bits.add(y * m.pitch as usize), w as usize * 4));
            }
            read.Unmap()?;
            Ok(out)
        }
    }
}

/// A piece of painted content: one visual, one surface.
pub struct Layer {
    pub visual: SpriteVisual,
    brush: CompositionSurfaceBrush,
    gfx: Rc<Gfx>,
    surface: RefCell<Option<CompositionDrawingSurface>>,
    size: Cell<(i32, i32)>,
    painted: Cell<u64>,
    /// When it was painted last by `change`, and until when what was there before can still be seen.
    at: Cell<Option<Instant>>,
    until: Cell<Option<Instant>>,
    was: RefCell<Option<CompositionDrawingSurface>>,
}
/// What is painted again within this time changes at once. It would never be there otherwise while something is dragged.
pub const HURRY: Duration = Duration::from_millis(200);

impl Layer {
    /// Paint it again, and let what is different come in softly.
    pub fn change(&self, w: f32, h: f32, scale: f32, time: Duration, draw: impl FnOnce(&mut Painter)) -> Result<()> {
        let now = Instant::now();
        let hurries = self.at.replace(Some(now)).is_some_and(|t| now - t < HURRY);
        // In the middle of a change the new picture is painted over, or the old one would be gone at once.
        let was = if hurries || time.is_zero() || self.stale() || self.until.get().is_some() { None } else { self.surface.take() };
        self.paint(w, h, scale, draw)?;
        let Some(was) = was else { return Ok(()) };
        let old = self.gfx.compositor.CreateSurfaceBrush()?;
        Self::place(&old, &was)?;
        self.wear(&self.gfx.mix(&old, &self.brush, time)?.cast()?)?;
        self.until.set(Some(now + time));
        *self.was.borrow_mut() = Some(was);
        Ok(())
    }
    /// In the middle of a change nothing that was there is seen any more below `y`, in pixels.
    pub fn forget(&self, y: f32) -> Result<()> {
        let Some(s) = self.was.borrow().clone() else { return Ok(()) };
        let size = s.Size()?;
        let below = RECT { left: 0, top: (y as i32).max(0), right: size.Width as i32, bottom: size.Height as i32 };
        if below.top < below.bottom {
            unsafe { self.draw(&s.cast()?, Some(below), (0.0, 0.0), 1.0, |_| {})? };
        }
        Ok(())
    }
    /// The same picture once more.
    pub fn twin(&self) -> Result<SpriteVisual> {
        let v = self.gfx.compositor.CreateSpriteVisual()?;
        v.SetBrush(&self.brush)?;
        v.SetSize(self.visual.Size()?)?;
        Ok(v)
    }
    /// Forget what was there before, once it is out of sight. Returns until when it is not.
    pub fn tick(&self, now: Instant) -> Option<Instant> {
        if self.until.get().is_some_and(|t| now >= t) {
            self.until.set(None);
            *self.was.borrow_mut() = None;
            let _ = self.brush.cast().and_then(|b| self.wear(&b));
        }
        self.until.get()
    }
    /// The brush may be behind a mask.
    fn wear(&self, b: &CompositionBrush) -> Result<()> {
        match self.visual.Brush()?.cast::<CompositionMaskBrush>() {
            Ok(m) => m.SetSource(b),
            Err(_) => self.visual.SetBrush(b),
        }
    }
    /// Pixel by pixel, from the left top.
    fn place(b: &CompositionSurfaceBrush, s: &CompositionDrawingSurface) -> Result<()> {
        b.SetSurface(s)?;
        b.SetStretch(CompositionStretch::None)?;
        b.SetHorizontalAlignmentRatio(0.0)?;
        b.SetVerticalAlignmentRatio(0.0)
    }
    /// Paint `w`×`h` DIPs at `scale`. The surface is reused while the size stays the same.
    pub fn paint(&self, w: f32, h: f32, scale: f32, draw: impl FnOnce(&mut Painter)) -> Result<()> {
        let px = ((w * scale).ceil().max(1.0) as i32, (h * scale).ceil().max(1.0) as i32);
        unsafe {
            let mut slot = self.surface.borrow_mut();
            if slot.is_none() {
                let s = self.gfx.surfaces.CreateDrawingSurface(Size { Width: px.0 as f32, Height: px.1 as f32 }, DirectXPixelFormat::B8G8R8A8UIntNormalized, DirectXAlphaMode::Premultiplied)?;
                Self::place(&self.brush, &s)?;
                if self.painted.get() == 0 {
                    self.visual.SetBrush(&self.brush)?;
                }
                *slot = Some(s);
                self.size.set(px);
            }
            let interop: ICompositionDrawingSurfaceInterop = slot.as_ref().unwrap().cast()?;
            if self.size.get() != px {
                interop.Resize(windows::Win32::Foundation::SIZE { cx: px.0, cy: px.1 })?;
                self.size.set(px);
            }
            self.visual.SetSize(Vector2 { X: px.0 as f32, Y: px.1 as f32 })?;
            self.draw(&interop, None, (w, h), scale, draw)?;
            self.painted.set(self.gfx.generation());
            Ok(())
        }
    }
    /// Paint only `r` of it again, with the same `w`, `h` and `scale` as the whole. In the middle of a change it is no longer seen
    /// there what was before.
    pub fn patch(&self, r: Rect, (w, h): (f32, f32), scale: f32, draw: impl Fn(&mut Painter)) -> Result<()> {
        if self.stale() {
            return Ok(());
        }
        for s in [self.surface.borrow().as_ref(), self.was.borrow().as_ref()].into_iter().flatten() {
            let size = s.Size()?;
            let part = RECT {
                left: ((r.x * scale).floor() as i32).max(0),
                top: ((r.y * scale).floor() as i32).max(0),
                right: ((r.right() * scale).ceil() as i32).min(size.Width as i32),
                bottom: ((r.bottom() * scale).ceil() as i32).min(size.Height as i32),
            };
            if part.left >= part.right || part.top >= part.bottom {
                continue;
            }
            let seen = rect(part.left as f32 / scale, part.top as f32 / scale, (part.right - part.left) as f32 / scale, (part.bottom - part.top) as f32 / scale);
            unsafe {
                self.draw(&s.cast()?, Some(part), (w, h), scale, |p| {
                    p.clip(seen);
                    draw(p)
                })?;
            }
        }
        Ok(())
    }
    unsafe fn draw(&self, to: &ICompositionDrawingSurfaceInterop, part: Option<RECT>, size: (f32, f32), scale: f32, draw: impl FnOnce(&mut Painter)) -> Result<()> {
        let (mut at, from) = (POINT::default(), part.unwrap_or_default());
        unsafe {
            let dc: ID2D1DeviceContext = to.BeginDraw(part.as_ref().map(|r| r as *const RECT), &mut at)?;
            dc.SetDpi(96.0, 96.0);
            let base = Matrix3x2 { M11: scale, M12: 0.0, M21: 0.0, M22: scale, M31: (at.x - from.left) as f32, M32: (at.y - from.top) as f32 };
            dc.SetTransform(&base);
            dc.Clear(None);
            draw(&mut Painter::new(&dc, &self.gfx, base, scale, size));
            to.EndDraw()
        }
    }
    /// Pixels that scale with the visual, for things that get magnified.
    pub fn stretch(&self) -> Result<()> {
        self.brush.SetStretch(CompositionStretch::Fill)
    }
    /// The device was replaced since this was painted.
    pub fn stale(&self) -> bool {
        self.painted.get() != self.gfx.generation()
    }
    pub fn brush(&self) -> &CompositionSurfaceBrush {
        &self.brush
    }
}
