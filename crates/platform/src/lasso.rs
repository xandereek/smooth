//! The rectangle Explorer draws while icons on the desktop are being selected. Smooth shows its own, so that one has to go.
//!
//! Nothing of Explorer's runs differently for it, and no colour of Windows is changed. Its list of icons decides how to draw the
//! rectangle when a pull begins: through its buffer in blue, or without one as a dotted line. Take the buffer away once a pull
//! has begun, and it draws neither, while everything else goes on: the icons are still selected by Explorer. But without any
//! buffer icons would be missing for a moment whenever one is painted, so Windows itself buffers the window meanwhile
//! (`WS_EX_COMPOSITED`). After the pull all is as before. Should that not happen, `restore` does it, or the next start of Explorer.
use crate::deskicons::list;
use crate::util::{id, reg_u32};
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Take the place of that rectangle. While this is off nothing is touched.
pub static ON: AtomicBool = AtomicBool::new(false);
/// The thread that `hear` was called on.
static EARS: AtomicU32 = AtomicU32::new(0);
/// Sent to it: a pull has begun, and somebody has called `wake`.
const BEGUN: u32 = WM_APP;
const LISTEN: u32 = WM_APP + 1;

thread_local! {
    static HOOK: Cell<Option<HWINEVENTHOOK>> = const { Cell::new(None) };
    static PRESS: Cell<Option<Press>> = const { Cell::new(None) };
    static PULL: RefCell<Option<Pull>> = const { RefCell::new(None) };
}

fn pointer() -> (i32, i32) {
    let mut p = POINT::default();
    let _ = unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}
/// Icons can be selected with either button.
fn held() -> bool {
    [VK_LBUTTON, VK_RBUTTON].iter().any(|k| unsafe { GetAsyncKeyState(k.0 as i32) } < 0)
}
/// How long after a press the list has taken the mouse for the second time at the latest, and how far the pointer may have gone.
const TOGETHER: Duration = Duration::from_millis(400);
const SAME: i32 = 8;
/// A button that is down: where that happened, and how often the list has taken the mouse since.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Press {
    from: (i32, i32),
    taken: u8,
    since: Instant,
}
/// The list takes the mouse (`takes`) or lets go of it. A click is two times: to see it, and to see whether it becomes a pull.
/// With the third time it has. An icon that is dragged is taken over by another window instead, so nobody has to ask what is
/// under the pointer. Says where a pull has begun.
///
/// The button may be down again by the time the last of a pull is heard. What is left of that one is known by its place and its
/// age, because the first two times come together: counted on, the next click would be a pull from where the last one ended.
fn heard(press: &mut Option<Press>, takes: bool, held: bool, at: (i32, i32), now: Instant) -> Option<(i32, i32)> {
    if !takes || !held {
        // A pull is over when the mouse is let go, also if the button is down again by now: the next one follows at once.
        *press = press.filter(|p| held && p.taken < 3);
        return None;
    }
    let left = |p: &Press| p.taken == 1 && (now - p.since > TOGETHER || (p.from.0 - at.0).abs().max((p.from.1 - at.1).abs()) > SAME);
    if press.as_ref().is_some_and(left) {
        *press = None;
    }
    let p = press.get_or_insert(Press { from: at, taken: 0, since: now });
    p.taken = p.taken.saturating_add(1);
    (p.taken == 3).then_some(p.from)
}

unsafe extern "system" fn hook(_: HWINEVENTHOOK, event: u32, h: HWND, _: i32, _: i32, _: u32, _: u32) {
    if !ON.load(Relaxed) || list() != Some(h) {
        return;
    }
    let (mut press, at) = (PRESS.get(), pointer());
    let begun = heard(&mut press, event == EVENT_SYSTEM_CAPTURESTART, held(), at, Instant::now());
    PRESS.set(press);
    if let Some(from) = begun {
        PULL.set(Some(Pull::new(h, from, at)));
        // Whoever waits for messages does not notice that this was called.
        let _ = unsafe { PostThreadMessageW(GetCurrentThreadId(), BEGUN, WPARAM(0), LPARAM(0)) };
    }
}

/// Icons are being selected. Ends when it is dropped.
pub struct Pull {
    list: HWND,
    pub from: (i32, i32),
}
impl Pull {
    fn new(list: HWND, from: (i32, i32), at: (i32, i32)) -> Pull {
        composed(list, true);
        if buffer(list, Some(false)) {
            // It may have drawn once already, and does not look after that any more.
            let mut r = [POINT { x: from.0.min(at.0) - 2, y: from.1.min(at.1) - 2 }, POINT { x: from.0.max(at.0) + 2, y: from.1.max(at.1) + 2 }];
            unsafe {
                windows::Win32::Graphics::Gdi::MapWindowPoints(None, Some(list), &mut r);
                let _ = InvalidateRect(Some(list), Some(&RECT { left: r[0].x, top: r[0].y, right: r[1].x, bottom: r[1].y }), true);
            }
        }
        Pull { list, from }
    }
    /// The window with the icons.
    pub fn desktop(&self) -> isize {
        id(unsafe { GetAncestor(self.list, GA_ROOT) })
    }
    /// Where the pointer is, until Explorer has let go of the mouse.
    pub fn at(&self) -> Option<(i32, i32)> {
        if another() {
            return None;
        }
        let mut t = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        let theirs = unsafe { GetGUIThreadInfo(GetWindowThreadProcessId(self.list, None), &mut t) }.is_ok() && t.hwndCapture == self.list;
        (theirs && held()).then(pointer)
    }
}
impl Drop for Pull {
    fn drop(&mut self) {
        // The next one has borrowed it already. Given back now, Windows would draw its rectangle in the middle of that.
        if !another() {
            give_back(self.list);
        }
    }
}
/// Whether the next pull has begun while somebody still has the last one.
fn another() -> bool {
    PULL.with_borrow(|p| p.is_some())
}

/// Let Windows put all of the list together before it is shown. Never without either of the two buffers, or icons flicker.
fn composed(list: HWND, on: bool) {
    let (was, bit) = (unsafe { GetWindowLongW(list, GWL_EXSTYLE) }, WS_EX_COMPOSITED.0 as i32);
    let now = if on { was | bit } else { was & !bit };
    if now != was {
        unsafe { SetWindowLongW(list, GWL_EXSTYLE, now) };
    }
}
/// Whether the list draws through its buffer, and does from now on. Says whether it did.
fn buffer(list: HWND, on: Option<bool>) -> bool {
    let (mut was, bit) = (0, LVS_EX_DOUBLEBUFFER as usize);
    let ask = |m, w, l, out: &mut usize| unsafe { SendMessageTimeoutW(list, m, WPARAM(w), LPARAM(l), SMTO_ABORTIFHUNG, 500, Some(out)) };
    match on {
        Some(on) => ask(LVM_SETEXTENDEDLISTVIEWSTYLE, bit, if on { bit as isize } else { 0 }, &mut was),
        None => ask(LVM_GETEXTENDEDLISTVIEWSTYLE, 0, 0, &mut was),
    };
    was & bit != 0
}
/// Whoever has switched off "Show translucent selection rectangle" in Windows never had one.
fn give_back(list: HWND) {
    let wanted = reg_u32(HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced", "ListviewAlphaSelect") != Some(0);
    if wanted && !buffer(list, None) {
        buffer(list, Some(true));
    }
    composed(list, false);
}
/// For a copy that did not get to the end of a pull.
pub fn restore() {
    if let Some(l) = list() {
        give_back(l);
    }
}

/// From now on the desktop is left alone.
pub fn stop() {
    if ON.swap(false, Relaxed) {
        restore();
    }
}

/// Listen to the desktop, and only to that: from here on `next` tells when icons are being selected. It sleeps until then.
pub fn hear() {
    restore();
    EARS.store(unsafe { GetCurrentThreadId() }, Relaxed);
    listen();
}
fn listen() {
    unsafe {
        if let Some(old) = HOOK.take() {
            let _ = UnhookWinEvent(old);
        }
        let mut pid = 0;
        let thread = list().map_or(0, |l| GetWindowThreadProcessId(l, Some(&mut pid)));
        if thread != 0 {
            HOOK.set(Some(SetWinEventHook(EVENT_SYSTEM_CAPTURESTART, EVENT_SYSTEM_CAPTUREEND, None, Some(hook), pid, thread, WINEVENT_OUTOFCONTEXT)));
        }
    }
}
/// Explorer may have started again, so that the desktop is another one, or something was set.
pub fn wake() {
    let thread = EARS.load(Relaxed);
    if thread != 0 {
        let _ = unsafe { PostThreadMessageW(thread, LISTEN, WPARAM(0), LPARAM(0)) };
    }
}
/// Waits for messages, but not for longer than `most`, and for a pull.
pub fn next(most: Option<Duration>) -> Option<Pull> {
    unsafe {
        let timer = most.map(|t| SetTimer(None, 0, t.as_millis() as u32, None));
        let mut m = MSG::default();
        if GetMessageW(&mut m, None, 0, 0).as_bool() {
            if m.hwnd.is_invalid() && m.message == LISTEN {
                listen();
            }
            DispatchMessageW(&m);
        }
        if let Some(t) = timer {
            let _ = KillTimer(None, t);
        }
    }
    PULL.take()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As recorded on the desktop of build 26300: `true` is taking the mouse, and the button is up with the last one.
    #[test]
    fn a_pull_is_told_from_a_click() {
        let play = |events: &[bool]| {
            let (mut press, last) = (None, events.len() - 1);
            let begun: Vec<_> = events.iter().enumerate().filter_map(|(i, takes)| heard(&mut press, *takes, i < last, (100 + i as i32, 50), Instant::now())).collect();
            assert_eq!(press, None, "the next one starts over");
            begun
        };
        assert_eq!(play(&[true, false, true, false, true, false]), [(100, 50)], "from where the button went down");
        assert_eq!(play(&[true, false, true, false]), [], "a click, or an icon that is dragged");

        // One more is heard at the end of a pull, with the button down already for a click somewhere else.
        let t = Instant::now();
        let mut press = None;
        assert_eq!(heard(&mut press, true, true, (900, 700), t), None);
        for (i, takes) in [true, false, true, false].into_iter().enumerate() {
            assert_eq!(heard(&mut press, takes, i < 3, (300, 200), t + Duration::from_millis(30)), None, "no box from there to here");
        }
        assert_eq!(press, None);

        // Two pulls in a row, the end of the first heard with the button down for the second.
        let all: Vec<_> = (0..2).flat_map(|n| [true, false, true, false, true, false].map(|takes| heard(&mut press, takes, true, (100 * n, 50), t))).collect();
        assert_eq!(all.into_iter().flatten().collect::<Vec<_>>(), [(0, 50), (100, 50)], "both begin, each at its own place");
    }
}
