//! Picking a file, and picking a colour from the screen.
use crate::jobs::{Link, Msg};
use crate::lasso::Clock;
use smooth_compose::liquid::snapshot;
use smooth_compose::loupe::{Loupe, OUT};
use smooth_core::color::{rgb, Color, Palette};
use smooth_core::i18n::tr;
use smooth_core::{rect, Rect};
use smooth_motion::Motion;
use smooth_platform::util::{self, cursor, hurry, monitors, Monitor};
use std::sync::atomic::{AtomicU8, Ordering::SeqCst};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::*;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Blocks, so call it on its own thread.
fn ask(kind: &GUID, name: &str, pattern: PCWSTR, suggest: PCWSTR) -> Option<String> {
    unsafe {
        CoUninitialize();
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let d: IFileDialog = CoCreateInstance(kind, None, CLSCTX_ALL).ok()?;
        let name = HSTRING::from(name);
        d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: PCWSTR(name.as_ptr()), pszSpec: pattern }]).ok()?;
        if !suggest.is_null() {
            d.SetFileName(suggest).ok()?;
            d.SetDefaultExtension(w!("toml")).ok()?;
        }
        d.Show(None).ok()?;
        d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok().map(smooth_platform::util::take)
    }
}
pub fn picture() -> Option<String> {
    ask(&FileOpenDialog, tr("Picture"), w!("*.png;*.ico;*.jpg;*.jpeg;*.webp;*.bmp"), PCWSTR::null())
}
pub fn program() -> Option<String> {
    ask(&FileOpenDialog, tr("Programs"), w!("*.exe"), PCWSTR::null())
}
/// A file with settings, to write into or to read from.
pub fn settings(save: bool) -> Option<String> {
    let (kind, suggest) = if save { (&FileSaveDialog, w!("Smooth.toml")) } else { (&FileOpenDialog, PCWSTR::null()) };
    ask(kind, tr("Settings"), w!("*.toml"), suggest)
}

static STATE: AtomicU8 = AtomicU8::new(IDLE);
const IDLE: u8 = 0;
const LOOKING: u8 = 1;
const TAKEN: u8 = 2;
const DROPPED: u8 = 3;

unsafe extern "system" fn keys(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if code == HC_ACTION as i32 && (*(l.0 as *const KBDLLHOOKSTRUCT)).vkCode == VK_ESCAPE.0 as u32 {
            STATE.store(DROPPED, SeqCst);
            return LRESULT(1);
        }
        CallNextHookEx(None, code, w, l)
    }
}
unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let end = |how| {
        let _ = STATE.compare_exchange(LOOKING, how, SeqCst, SeqCst);
        LRESULT(0)
    };
    match m {
        // The drop is the pointer.
        WM_SETCURSOR if STATE.load(SeqCst) == LOOKING => unsafe {
            SetCursor(None);
            LRESULT(1)
        },
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_LBUTTONUP => end(TAKEN),
        WM_RBUTTONUP | WM_DISPLAYCHANGE => end(DROPPED),
        _ => unsafe { DefWindowProcW(h, m, w, l) },
    }
}

/// What is on all screens, as it was a moment ago.
struct Sight {
    all: RECT,
    px: Vec<u8>,
}
impl Sight {
    fn new() -> Option<Sight> {
        let [x, y, w, h] = [SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN].map(|n| unsafe { GetSystemMetrics(n) });
        let all = RECT { left: x, top: y, right: x + w, bottom: y + h };
        Some(Sight { all, px: opaque(snapshot(all)?) })
    }
    fn wide(&self) -> usize {
        (self.all.right - self.all.left) as usize
    }
    fn color(&self, x: i32, y: i32) -> Color {
        let at = ((y - self.all.top) as usize * self.wide() + (x - self.all.left) as usize) * 4;
        self.px.get(at..at + 3).map_or(Color::BLACK, |p| rgb((p[2] as u32) << 16 | (p[1] as u32) << 8 | p[0] as u32))
    }
    /// Take over a part of it. `false` if it looks the same as before.
    fn take(&mut self, r: &RECT, new: &[u8]) -> bool {
        let (wide, line) = (self.wide(), (r.right - r.left) as usize * 4);
        let mut other = false;
        for (i, row) in new.chunks_exact(line).enumerate() {
            let at = (((r.top - self.all.top) as usize + i) * wide + (r.left - self.all.left) as usize) * 4;
            let old = &mut self.px[at..at + line];
            if old != row {
                old.copy_from_slice(row);
                other = true;
            }
        }
        other
    }
}
/// Windows leaves out how much covers.
fn opaque(mut px: Vec<u8>) -> Vec<u8> {
    px.iter_mut().skip(3).step_by(4).for_each(|a| *a = 255);
    px
}
/// The part of `all` within `SIDE` of a place.
fn near(all: &RECT, x: i32, y: i32) -> RECT {
    const SIDE: i32 = 240;
    let (x, y) = (x.clamp(all.left, all.right - 1), y.clamp(all.top, all.bottom - 1));
    RECT { left: (x - SIDE).max(all.left), top: (y - SIDE).max(all.top), right: (x + SIDE).min(all.right), bottom: (y + SIDE).min(all.bottom) }
}
/// Look at the screens again and again: around the pointer each time, and bit by bit at all the rest. Reading them can take a
/// whole frame, and the drop does not wait for that.
fn watch(all: RECT) -> Receiver<(RECT, Vec<u8>)> {
    const TILE: i32 = 480;
    let (tx, rx) = channel();
    util::thread("colour", move || {
        let (across, down) = ((all.right - all.left + TILE - 1) / TILE, (all.bottom - all.top + TILE - 1) / TILE);
        for n in (0..across * down).cycle() {
            let (x, y) = cursor();
            let tile = near(&all, all.left + n % across * TILE + TILE / 2, all.top + n / across * TILE + TILE / 2);
            for r in [near(&all, x, y), tile] {
                let Some(px) = snapshot(r) else { continue };
                if STATE.load(SeqCst) != LOOKING || tx.send((r, opaque(px))).is_err() {
                    return;
                }
            }
            std::thread::sleep(Duration::from_millis(8));
        }
    });
    rx
}

/// Over all screens. The pointer is over nothing else, so what is below neither lights up nor is clicked.
fn cover(all: &RECT) -> Result<HWND> {
    unsafe {
        let (hi, name) = (GetModuleHandleW(None)?, w!("SmoothShellLoupe"));
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: hi.into(), lpszClassName: name, ..Default::default() });
        let how = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST;
        let h = CreateWindowExW(how, name, None, WS_POPUP, all.left, all.top, all.right - all.left, all.bottom - all.top, None, None, Some(hi.into()), None)?;
        // As for the windows of the bar, see `win::pair`.
        let _ = SetPropW(h, w!("NonRudeHWND"), Some(HANDLE(1 as _)));
        let _ = DwmSetWindowAttribute(h, DWMWA_EXCLUDED_FROM_PEEK, &BOOL(1) as *const _ as _, 4);
        Ok(h)
    }
}

/// Follow the pointer until a click, Esc or the right button.
pub fn colour(link: &Link, pal: Palette, motion: Motion, font: String) {
    if STATE.compare_exchange(IDLE, LOOKING, SeqCst, SeqCst).is_err() {
        return;
    }
    let link = link.clone();
    let _ = std::thread::Builder::new().name("loupe".into()).stack_size(512 * 1024).spawn(move || {
        hurry();
        let hook = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(keys), None, 0) };
        if let Ok(Some(c)) = look(pal, motion, &font) {
            link.send(Msg::Picked(c));
        }
        if let Ok(h) = hook {
            let _ = unsafe { UnhookWindowsHookEx(h) };
        }
        STATE.store(IDLE, SeqCst);
    });
}
fn look(pal: Palette, motion: Motion, font: &str) -> Result<Option<Color>> {
    let _queue =
        unsafe { CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA })? };
    let (mut sight, screens, clock) = (Sight::new().ok_or(E_FAIL)?, monitors(), Clock::new());
    let (left, top) = (sight.all.left, sight.all.top);
    let here = |r: &RECT| rect((r.left - left) as f32, (r.top - top) as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32);
    let whole = here(&sight.all);
    let mut loupe = Loupe::new((whole.w as i32, whole.h as i32), pal, motion, font)?;
    loupe.show(whole, sight.px.clone())?;
    let h = cover(&sight.all)?;
    let target = unsafe { loupe.root.Compositor()?.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(h, true)? };
    target.SetRoot(&loupe.root)?;
    // Where the drop would be in the picture too, that stays as it was at first.
    let parts = unsafe { SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE) }.is_ok().then(|| watch(sight.all));
    let screen = |x, y| -> (Rect, f32) {
        let on = |m: &&Monitor| (m.x..m.x + m.w).contains(&x) && (m.y..m.y + m.h).contains(&y);
        screens.iter().find(on).map_or((whole, 1.0), |m| (rect((m.x - left) as f32, (m.y - top) as f32, m.w as f32, m.h as f32), m.scale))
    };
    let (mut at, mut named) = (None, None);
    let _ = unsafe { ShowWindow(h, SW_SHOWNOACTIVATE) };
    while STATE.load(SeqCst) == LOOKING {
        for (r, px) in parts.iter().flat_map(|p| p.try_iter()) {
            if sight.take(&r, &px) {
                loupe.show(here(&r), px)?;
            }
        }
        let (x, y) = cursor();
        if at != Some((x, y)) {
            let (on, scale) = screen(x, y);
            // Another scale makes another card, with nothing on it yet.
            if at.is_none_or(|(x, y)| screen(x, y).1 != scale) {
                named = None;
            }
            loupe.follow((x - left, y - top), on, scale)?;
            at = Some((x, y));
        }
        let c = sight.color(x, y);
        if named.replace(c) != Some(c) {
            loupe.name(c)?;
        }
        smooth_compose::frames::moving(Duration::from_millis(100));
        clock.wait();
    }
    let taken = named.filter(|_| STATE.load(SeqCst) == TAKEN);
    unsafe { SetCursor(LoadCursorW(None, IDC_ARROW).ok()) };
    let _ = loupe.leave();
    let gone = Instant::now() + OUT;
    while Instant::now() < gone {
        clock.wait();
    }
    let _ = unsafe { DestroyWindow(h) };
    Ok(taken)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_part_that_changed_is_taken_over() {
        let mut s = Sight { all: RECT { left: -2, top: 1, right: 2, bottom: 4 }, px: opaque(vec![0; 48]) };
        let r = RECT { left: 0, top: 2, right: 1, bottom: 4 };
        assert!(!s.take(&r, &opaque(vec![0; 8])));
        assert!(s.take(&r, &[1, 2, 3, 255, 4, 5, 6, 255]));
        assert_eq!((s.color(0, 2), s.color(0, 3), s.color(1, 3)), (rgb(0x030201), rgb(0x060504), rgb(0)));
        assert_eq!(s.color(5, 50), Color::BLACK);
    }
    #[test]
    fn what_is_near_lies_within_the_screens() {
        let all = RECT { left: 0, top: -100, right: 2560, bottom: 1440 };
        assert_eq!(near(&all, 1000, 700), RECT { left: 760, top: 460, right: 1240, bottom: 940 });
        assert_eq!(near(&all, 2559, -100), RECT { left: 2319, top: -100, right: 2560, bottom: 140 });
        assert_eq!(near(&all, 9000, 9000), RECT { left: 2319, top: 1199, right: 2560, bottom: 1440 });
    }
}
