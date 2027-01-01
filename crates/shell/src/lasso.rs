//! Selecting icons on the desktop pulls a sheet of glass over them, in place of the rectangle of Windows. It has a thread, a
//! window and a compositor of its own: nothing the rest of the program is busy with can hold it up. While nobody selects
//! anything the thread sleeps and the window is hidden.
use smooth_compose::lasso::{between, Lasso, OUT};
use smooth_platform::lasso::{self as theirs, Pull};
use smooth_platform::util::{hurry, hwnd, id};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{channel, Sender};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::*;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::Desktop::DesktopWindowTarget;

/// What is behind the glass may be seen blurred, and things may move.
static CLEAR: AtomicBool = AtomicBool::new(false);
static MOVES: AtomicBool = AtomicBool::new(false);
/// Another picture is on the screens.
const SHOWN: u32 = WM_APP + 100;

/// The first time it is wanted it starts the thread.
pub fn set(on: bool, clear: bool, moves: bool) {
    MOVES.store(moves, Relaxed);
    let other = CLEAR.swap(clear, Relaxed) != clear;
    theirs::ON.store(on, Relaxed);
    static RUNS: AtomicBool = AtomicBool::new(false);
    if on && !RUNS.swap(true, Relaxed) {
        let _ = std::thread::Builder::new().name("lasso".into()).stack_size(512 * 1024).spawn(|| drop(run()));
    } else if other {
        theirs::wake();
    }
}

fn run() -> Result<()> {
    hurry();
    let _queue =
        unsafe { CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA })? };
    let (window, clock) = (Window::new()?, Clock::new());
    let mut clear = CLEAR.load(Relaxed);
    let mut glass = window.hang(clear)?;
    let mut gone = None::<Instant>;
    theirs::hear();
    loop {
        let pull = theirs::next(gone.map(|t| t.saturating_duration_since(Instant::now())));
        if let Some(p) = pull {
            window.show(p.desktop());
            follow(&p, &window, &glass.0, &clock)?;
            glass.0.go(MOVES.load(Relaxed))?;
            // Explorer may be busy with what was selected, and the glass does not wait for it.
            clock.wait();
            drop(p);
            gone = Some(Instant::now() + OUT + Duration::from_millis(20));
        } else if gone.is_some_and(|t| t <= Instant::now()) {
            window.hide();
            gone = None;
        }
        if gone.is_none() && std::mem::replace(&mut clear, CLEAR.load(Relaxed)) != clear {
            glass = window.hang(clear)?;
        }
    }
}

/// Keep the other corner at the pointer, once for each picture of the compositor.
fn follow(pull: &Pull, window: &Window, glass: &Lasso, clock: &Clock) -> Result<()> {
    let (scale, mut last) = (scale_at(pull.from), None);
    while let Some(at) = pull.at() {
        if last != Some(at) {
            glass.cover(between(pull.from, at).offset(-window.at.get().0 as f32, -window.at.get().1 as f32), scale)?;
            if last.replace(at).is_none() {
                glass.come()?;
            }
        }
        smooth_compose::frames::moving(Duration::from_millis(100));
        clock.wait();
    }
    Ok(())
}
/// Tells the thread it is made on when the compositor has shown a picture, once for each time it is asked. The compositor gets
/// what was changed only while `GetMessageW` has nothing to do, so that is where to wait, and another thread waits for the picture.
pub(crate) struct Clock(Sender<()>);
impl Clock {
    pub(crate) fn new() -> Clock {
        let (ask, asked) = channel();
        let me = unsafe { GetCurrentThreadId() };
        let work = move || {
            hurry();
            while asked.recv().is_ok() {
                let _ = unsafe { DwmFlush() };
                let _ = unsafe { PostThreadMessageW(me, SHOWN, WPARAM(0), LPARAM(0)) };
            }
        };
        let _ = std::thread::Builder::new().name("lasso clock".into()).stack_size(256 * 1024).spawn(work);
        Clock(ask)
    }
    pub(crate) fn wait(&self) {
        let mut m = MSG::default();
        if self.0.send(()).is_ok() {
            while unsafe { GetMessageW(&mut m, None, 0, 0) }.as_bool() && !(m.hwnd.is_invalid() && m.message == SHOWN) {
                unsafe { DispatchMessageW(&m) };
            }
        }
    }
}
fn scale_at((x, y): (i32, i32)) -> f32 {
    let (mut dpi, mut same) = (96, 96);
    let _ = unsafe { GetDpiForMonitor(MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST), MDT_EFFECTIVE_DPI, &mut dpi, &mut same) };
    dpi as f32 / 96.0
}

/// Lies over all screens, right on the desktop, and lets every click through.
struct Window {
    h: HWND,
    /// Its left top on the desktop.
    at: std::cell::Cell<(i32, i32)>,
}
impl Window {
    fn new() -> Result<Window> {
        unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            unsafe { DefWindowProcW(h, m, w, l) }
        }
        unsafe {
            let (hi, name) = (GetModuleHandleW(None)?, w!("SmoothShellLasso"));
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: hi.into(), lpszClassName: name, ..Default::default() });
            let how = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED;
            let h = CreateWindowExW(how, name, None, WS_POPUP, 0, 0, 0, 0, None, None, Some(hi.into()), None)?;
            // As for the windows of the bar, see `win::pair`.
            if !smooth_platform::util::see_behind(id(h)) {
                SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_ALPHA)?;
            }
            let _ = SetPropW(h, w!("NonRudeHWND"), Some(HANDLE(1 as _)));
            for what in [DWMWA_USE_HOSTBACKDROPBRUSH, DWMWA_EXCLUDED_FROM_PEEK] {
                let _ = DwmSetWindowAttribute(h, what, &BOOL(1) as *const _ as _, 4);
            }
            Ok(Window { h, at: Default::default() })
        }
    }
    fn hang(&self, clear: bool) -> Result<(Lasso, DesktopWindowTarget)> {
        let glass = Lasso::new(clear && smooth_platform::util::live_glass())?;
        let target = unsafe { glass.root.Compositor()?.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(self.h, false)? };
        // Its size does not matter: nothing is cut off at it.
        target.SetRoot(&glass.root)?;
        Ok((glass, target))
    }
    fn show(&self, desktop: isize) {
        unsafe {
            let [x, y, w, h] = [SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN].map(|n| GetSystemMetrics(n));
            self.at.set((x, y));
            // Below what lies on the desktop, so behind the last window in front of it.
            let before = GetWindow(hwnd(desktop), GW_HWNDPREV).ok();
            let (after, how) = if before == Some(self.h) { (None, SWP_NOZORDER) } else { (Some(before.unwrap_or(HWND_TOP)), SWP_NOACTIVATE) };
            let _ = SetWindowPos(self.h, after, x, y, w, h, how | SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOOWNERZORDER | SWP_NOREDRAW);
        }
    }
    fn hide(&self) {
        let _ = unsafe { ShowWindow(self.h, SW_HIDE) };
    }
}
