//! A live picture of a monitor without some windows in it, which every other program still sees.
//!
//! Windows.Graphics.Capture keeps a list of windows to leave out per session (`IDisplayGraphicsCaptureSession`), so nothing is
//! set on the windows themselves: screenshots, Desktop Duplication and other captures show them as always. It came with a
//! servicing update of Windows 11 24H2; where it is missing, `Behind::new` fails and says so.
//!
//! Windows also sends a picture when only a window that is left out has drawn. Glass that draws for every picture would so keep
//! itself awake for ever. That is why the places the glass needs are compared, and nobody is woken up when they are the same.
use crate::liquid::shader;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Graphics::Capture::*;
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::{E_NOINTERFACE, HWND, RECT, S_FALSE};
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::UI::WindowId;
use windows_collections::IIterable;

// `windows` 0.62 does not have these two yet. The first three of each are those of IInspectable.
#[interface("bb91f61b-218a-587d-8580-2701a74c0525")]
unsafe trait IDisplaySession: IUnknown {
    fn iids(&self) -> HRESULT;
    fn class_name(&self) -> HRESULT;
    fn trust(&self) -> HRESULT;
    fn set_excluded(&self, windows: *mut std::ffi::c_void, iteration: *mut u64) -> HRESULT;
}
#[interface("71616dc8-fea5-5741-a3d8-591acc39a9ee")]
unsafe trait IFrameIteration: IUnknown {
    fn iids(&self) -> HRESULT;
    fn class_name(&self) -> HRESULT;
    fn trust(&self) -> HRESULT;
    fn iteration(&self, value: *mut u64) -> HRESULT;
}

/// One picture is with the caller, one waits for it, and Windows draws into the third.
const BUFFERS: i32 = 3;
const FORMAT: DirectXPixelFormat = DirectXPixelFormat::B8G8R8A8UIntNormalized;

/// What the thread of the capture and ours share.
struct Shared {
    /// The newest picture nobody has fetched yet.
    fresh: Mutex<Option<Direct3D11CaptureFrame>>,
    /// The one that the caller has.
    shown: Mutex<Option<ID3D11Texture2D>>,
    /// None where it cannot be made: then every picture counts.
    eye: Option<Eye>,
    /// The places that count, in pixels of the monitor. Empty is all of it.
    watched: Mutex<Vec<RECT>>,
    /// Something was drawn at one of them since the last call of `poll`.
    touched: AtomicBool,
    /// Which list the last picture was made with. The first one of a new list is whole, whatever it says has changed.
    list: AtomicU64,
    /// Pictures from before this change of the list may show a window that has to be left out.
    since: AtomicU64,
    /// While the glass is out of sight over normal windows, keep the newest picture without comparing or waking anyone.
    paused: AtomicBool,
    wake: Box<dyn Fn() + Send + Sync>,
}
impl Shared {
    /// Never leaves pictures in the pool: when it is full Windows drops the newer ones, and a still screen sends no other.
    fn arrived(&self, pool: &Direct3D11CaptureFramePool) {
        let paused = self.paused.load(SeqCst);
        let (mut newest, mut touched) = (None, false);
        while let Ok(f) = pool.TryGetNextFrame() {
            let list = iteration(&f);
            if list < self.since.load(SeqCst) {
                continue;
            }
            let changed_list = self.list.swap(list, SeqCst) != list;
            if !paused {
                touched |= changed_list || self.touches(&f);
            }
            newest = Some(f);
        }
        let Some(f) = newest else { return };
        if paused {
            *self.fresh.lock().unwrap() = Some(f);
            return;
        }
        // Here and not in `poll`: the graphics card takes a moment for the answer, and the main thread has no time to wait.
        touched = touched && !self.touched.load(SeqCst) && self.differs(&f);
        *self.fresh.lock().unwrap() = Some(f);
        // Whoever has not come for the last one has been called already.
        if touched && !self.touched.swap(true, SeqCst) {
            (self.wake)();
        }
    }
    fn differs(&self, f: &Direct3D11CaptureFrame) -> bool {
        let (Some(eye), Some(old), Some(new)) = (&self.eye, self.shown.lock().unwrap().clone(), texture(f)) else { return true };
        let mut places = self.watched.lock().unwrap().clone();
        if places.is_empty() {
            let mut d = D3D11_TEXTURE2D_DESC::default();
            unsafe { new.GetDesc(&mut d) };
            places.push(RECT { left: 0, top: 0, right: d.Width as i32, bottom: d.Height as i32 });
        }
        eye.differ(&old, &new, &places)
    }
    fn touches(&self, f: &Direct3D11CaptureFrame) -> bool {
        let watched = self.watched.lock().unwrap();
        let Some(drawn) = f.DirtyRegions().ok().filter(|_| !watched.is_empty()) else { return true };
        // None at all does not mean that nothing has changed, only that Windows does not say.
        let mut any = false;
        for d in drawn {
            any = true;
            if watched.iter().any(|w| d.X < w.right && w.left < d.X + d.Width && d.Y < w.bottom && w.top < d.Y + d.Height) {
                return true;
            }
        }
        !any
    }
}
fn texture(f: &Direct3D11CaptureFrame) -> Option<ID3D11Texture2D> {
    unsafe { f.Surface().ok()?.cast::<IDirect3DDxgiInterfaceAccess>().ok()?.GetInterface().ok() }
}
fn iteration(f: &Direct3D11CaptureFrame) -> u64 {
    let mut v = 0;
    f.cast::<IFrameIteration>().map_or(0, |i| if unsafe { i.iteration(&mut v) }.is_ok() { v } else { 0 })
}

/// Nobody else draws on this device until it is dropped.
pub(crate) struct Alone<'a>(&'a ID3D11Multithread);
impl<'a> Alone<'a> {
    pub fn new(m: &'a ID3D11Multithread) -> Self {
        unsafe { m.Enter() };
        Self(m)
    }
}
impl Drop for Alone<'_> {
    fn drop(&mut self) {
        unsafe { self.0.Leave() };
    }
}

/// Tells on the graphics card whether two pictures differ at some places.
struct Eye {
    device: ID3D11Device,
    ctx: ID3D11DeviceContext,
    /// Keeps others from drawing in between.
    alone: ID3D11Multithread,
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    any: ID3D11Query,
}
impl Eye {
    fn new(device: &ID3D11Device) -> Result<Eye> {
        unsafe {
            let (mut vs, mut ps, mut any) = (None, None, None);
            device.CreateVertexShader(shader("vs_main")?, None, Some(&mut vs))?;
            device.CreatePixelShader(shader("ps_differs")?, None, Some(&mut ps))?;
            device.CreateQuery(&D3D11_QUERY_DESC { Query: D3D11_QUERY_OCCLUSION_PREDICATE, MiscFlags: 0 }, Some(&mut any))?;
            let none = Error::empty;
            Ok(Eye { device: device.clone(), ctx: device.GetImmediateContext()?, alone: device.cast()?, vs: vs.ok_or_else(none)?, ps: ps.ok_or_else(none)?, any: any.ok_or_else(none)? })
        }
    }
    /// Waits for the answer, which takes a fraction of a millisecond, and never more than one: in doubt they differ. Does not give
    /// its turn away meanwhile, since on a busy computer it is long until the next.
    fn differ(&self, a: &ID3D11Texture2D, b: &ID3D11Texture2D, places: &[RECT]) -> bool {
        unsafe {
            let view = |t: &ID3D11Texture2D| {
                let mut v = None;
                self.device.CreateShaderResourceView(t, None, Some(&mut v)).ok().and(v)
            };
            let (Some(a), Some(b)) = (view(a), view(b)) else { return true };
            let c = &self.ctx;
            let alone = Alone::new(&self.alone);
            c.OMSetRenderTargets(None, None);
            c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            c.VSSetShader(&self.vs, None);
            c.PSSetShader(&self.ps, None);
            c.PSSetShaderResources(0, Some(&[Some(a), Some(b)]));
            c.Begin(&self.any);
            for r in places {
                c.RSSetViewports(Some(&[D3D11_VIEWPORT {
                    TopLeftX: r.left as f32,
                    TopLeftY: r.top as f32,
                    Width: (r.right - r.left) as f32,
                    Height: (r.bottom - r.top) as f32,
                    MinDepth: 0.0,
                    MaxDepth: 1.0,
                }]));
                c.RSSetScissorRects(Some(&[*r]));
                c.Draw(3, 0);
            }
            c.End(&self.any);
            c.PSSetShaderResources(0, Some(&[None, None]));
            drop(alone);
            let (mut yes, t) = (BOOL(1), Instant::now());
            // Not through the wrapper, for which "not yet" is as good as done.
            while (Interface::vtable(c).GetData)(c.as_raw(), self.any.as_raw(), (&mut yes as *mut BOOL).cast(), size_of::<BOOL>() as u32, 0) == S_FALSE {
                if t.elapsed() > Duration::from_millis(1) {
                    return true;
                }
                std::hint::spin_loop();
            }
            yes.as_bool()
        }
    }
}

pub(crate) struct Behind {
    device: IDirect3DDevice,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    display: IDisplaySession,
    shared: Arc<Shared>,
    size: SizeInt32,
    excluded: Vec<isize>,
    /// Windows writes into it again as soon as it is let go.
    held: Option<Direct3D11CaptureFrame>,
    /// The caller looks at other places now, so it gets the picture even if nothing has changed.
    again: bool,
    paused: bool,
}

// Everything in it may be used from any thread, though not by two at once.
unsafe impl Send for Behind {}

impl Behind {
    /// `wake` is called on another thread when a picture is there and must return at once; it is not called again before `poll`.
    /// Fails where Windows cannot leave out windows per capture.
    pub fn new(device: &ID3D11Device, monitor: HMONITOR, exclude: &[HWND], wake: impl Fn() + Send + Sync + 'static) -> Result<Self> {
        unsafe {
            // Windows uses the device on its own thread.
            let _ = device.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);
            let eye = Eye::new(device).ok();
            let item: GraphicsCaptureItem = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?.CreateForMonitor(monitor)?;
            let device: IDirect3DDevice = CreateDirect3D11DeviceFromDXGIDevice(&device.cast::<IDXGIDevice>()?)?.cast()?;
            let size = item.Size()?;
            let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&device, FORMAT, BUFFERS, size)?;
            let session = pool.CreateCaptureSession(&item)?;
            let display = session.cast::<IDisplaySession>();
            let shared = Arc::new(Shared {
                fresh: Mutex::new(None),
                shown: Mutex::new(None),
                eye,
                watched: Mutex::new(vec![]),
                touched: AtomicBool::new(false),
                list: AtomicU64::new(u64::MAX),
                since: AtomicU64::new(0),
                paused: AtomicBool::new(false),
                wake: Box::new(wake),
            });
            let Ok(display) = display else {
                let _ = (session.Close(), pool.Close());
                return Err(Error::new(E_NOINTERFACE, "this Windows cannot leave windows out of a capture"));
            };
            // From here on `drop` closes everything.
            let mut me = Self { device, pool, session, display, shared, size, excluded: vec![], held: None, again: false, paused: false };
            me.session.SetIsCursorCaptureEnabled(false)?;
            // Without it Windows draws a yellow frame around the whole screen, and that is worse than no live picture.
            me.session.SetIsBorderRequired(false)?;
            let _ = me.session.SetDirtyRegionMode(GraphicsCaptureDirtyRegionMode::ReportOnly);
            // As often as the monitor shows one. Zero would be taken for the default, which is 60 a second.
            let _ = me.session.SetMinUpdateInterval(TimeSpan { Duration: 10_000 });
            let s = me.shared.clone();
            me.pool.FrameArrived(&TypedEventHandler::<Direct3D11CaptureFramePool, IInspectable>::new(move |pool, _| {
                pool.as_ref().inspect(|p| s.arrived(p));
                Ok(())
            }))?;
            // Before the start, so not even the first picture has them.
            me.send(exclude)?;
            me.session.StartCapture()?;
            Ok(me)
        }
    }

    /// Leave these out. Each time Windows draws the whole monitor again.
    fn send(&mut self, windows: &[HWND]) -> Result<()> {
        let list: IIterable<WindowId> = windows.iter().map(|h| WindowId { Value: h.0 as usize as u64 }).collect::<Vec<_>>().into();
        let mut since = 0;
        unsafe { self.display.set_excluded(list.as_raw(), &mut since).ok()? };
        self.shared.since.store(since, SeqCst);
        // One that came in between may still show them.
        let mut fresh = self.shared.fresh.lock().unwrap();
        if fresh.as_ref().is_some_and(|f| iteration(f) < since) {
            *fresh = None;
        }
        self.excluded = windows.iter().map(|h| h.0 as isize).collect();
        Ok(())
    }

    pub fn update_excluded(&mut self, windows: &[HWND]) {
        if self.excluded.len() != windows.len() || self.excluded.iter().zip(windows).any(|(a, b)| *a != b.0 as isize) {
            let _ = self.send(windows);
        }
    }

    /// Rest while the glass is tucked away behind ordinary windows, and wake at full rate without restarting capture.
    pub fn set_paused(&mut self, paused: bool) {
        if self.paused == paused {
            return;
        }
        self.paused = paused;
        self.shared.paused.store(paused, SeqCst);
        let interval = if paused { 5_000_000 } else { 10_000 };
        let _ = self.session.SetMinUpdateInterval(TimeSpan { Duration: interval });
        if !paused {
            self.again = true;
        }
    }

    /// The places the glass needs, in pixels of the monitor and with all it bends and blurs into view. What is drawn anywhere
    /// else wakes nobody. None is the whole monitor.
    pub fn set_watched(&mut self, places: &[RECT]) {
        let whole = RECT { left: 0, top: 0, right: self.size.Width, bottom: self.size.Height };
        let cut = |r: &RECT| RECT { left: r.left.max(0), top: r.top.max(0), right: r.right.min(whole.right), bottom: r.bottom.min(whole.bottom) };
        let new: Vec<RECT> = places.iter().map(cut).filter(|r| r.left < r.right && r.top < r.bottom).collect();
        let mut old = self.shared.watched.lock().unwrap();
        if *old == new {
            return;
        }
        self.again = true;
        *old = new;
    }

    /// The newest picture, if the watched places have changed since the last one. Good until the next call, and it can be
    /// sampled as it is.
    pub fn poll(&mut self) -> Option<ID3D11Texture2D> {
        let touched = self.shared.touched.swap(false, SeqCst);
        if !touched && !self.again {
            return None;
        }
        let Some(f) = self.shared.fresh.lock().unwrap().take() else {
            return std::mem::take(&mut self.again).then(|| self.shared.shown.lock().unwrap().clone()).flatten();
        };
        let size = f.ContentSize().ok()?;
        if size != self.size {
            // Another resolution, or the monitor was turned. The pool keeps to the old one until it is told.
            drop((f, self.held.take()));
            if size.Width > 0 && size.Height > 0 && self.pool.Recreate(&self.device, FORMAT, BUFFERS, size).is_ok() {
                self.size = size;
                // Nothing on the screen may change after this, so ask for a picture.
                let ours: Vec<HWND> = self.excluded.iter().map(|h| HWND(*h as _)).collect();
                let _ = self.send(&ours);
            }
            return None;
        }
        self.again = false;
        let tex = texture(&f)?;
        self.held = Some(f);
        *self.shared.shown.lock().unwrap() = Some(tex.clone());
        Some(tex)
    }
}
impl Drop for Behind {
    fn drop(&mut self) {
        let _ = (self.session.Close(), self.pool.Close());
        self.held = None;
        *self.shared.shown.lock().unwrap() = None;
        // The handlers hold what is shared, not the other way round, so nothing keeps the last picture but this.
        *self.shared.fresh.lock().unwrap() = None;
    }
}
