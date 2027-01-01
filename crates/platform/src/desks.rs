//! The virtual desktops. Windows writes down for everybody which there are and which one is shown. To change something there
//! are only its shortcuts.
use crate::keys::shortcut;
use crate::{util, Post};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::HSTRING;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_EVENT, WAIT_OBJECT_0};
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForMultipleObjects, INFINITE};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_D, VK_F4, VK_LCONTROL, VK_LEFT, VK_LWIN, VK_RIGHT, VK_TAB};

const PLACE: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\VirtualDesktops";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Desk {
    /// As Windows writes it: `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}`.
    pub id: String,
    /// The one it was given, or nothing.
    pub name: String,
}
/// All of them in order; there is always one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Desks {
    pub all: Vec<Desk>,
    pub shown: usize,
}
impl Default for Desks {
    fn default() -> Self {
        Self { all: vec![Desk::default()], shown: 0 }
    }
}
impl Desks {
    /// Without that one. Whoever was there is then on the one before it, or on the new first one.
    pub fn leave(&mut self, n: usize) {
        if n < self.all.len() && self.all.len() > 1 {
            self.all.remove(n);
            self.shown -= (self.shown > 0 && n <= self.shown) as usize;
        }
    }
    /// How many steps it is to that one.
    fn way(&self, id: &str) -> Option<isize> {
        self.all.iter().position(|d| d.id == id).map(|n| n as isize - self.shown as isize)
    }
}

fn guid(b: &[u8; 16]) -> String {
    let (a, b, c, d) = (u32::from_le_bytes([b[0], b[1], b[2], b[3]]), u16::from_le_bytes([b[4], b[5]]), u16::from_le_bytes([b[6], b[7]]), &b[8..]);
    let hex = |b: &[u8]| b.iter().map(|b| format!("{b:02X}")).collect::<String>();
    format!("{{{a:08X}-{b:04X}-{c:04X}-{}-{}}}", hex(&d[..2]), hex(&d[2..]))
}
/// `ids` holds one after the other, `shown` one of them.
fn sort_out(ids: &[u8], shown: &[u8], name: impl Fn(&str) -> String) -> Desks {
    let ids = ids.as_chunks::<16>().0;
    let all: Vec<Desk> = ids.iter().map(guid).map(|id| Desk { name: name(&id), id }).collect();
    if all.is_empty() {
        return Desks::default();
    }
    Desks { all, shown: ids.iter().position(|i| i == shown).unwrap_or(0) }
}
/// Which there are right now. Quick enough to be asked when a panel opens.
pub fn read() -> Desks {
    let bytes = |name| util::reg_bytes(HKEY_CURRENT_USER, PLACE, name).unwrap_or_default();
    let name = |id: &str| util::reg_text(HKEY_CURRENT_USER, &format!(r"{PLACE}\Desktops\{id}"), "Name").unwrap_or_default().trim().into();
    sort_out(&bytes("VirtualDesktopIDs"), &bytes("CurrentVirtualDesktop"), name)
}

struct Event(HANDLE);
unsafe impl Send for Event {}
unsafe impl Sync for Event {}
impl Event {
    fn new() -> Option<Event> {
        unsafe { CreateEventW(None, false, false, None) }.ok().map(Event)
    }
}
impl Drop for Event {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}
/// Reports the desktops as long as it is kept.
pub struct Watch(Arc<Event>);
impl Drop for Watch {
    fn drop(&mut self) {
        unsafe {
            let _ = SetEvent(self.0 .0);
        }
    }
}
/// When another one was shown, as long as somebody watches.
static MOVED: Mutex<Option<Instant>> = Mutex::new(None);
/// How long ago that was.
pub fn moved() -> Option<Duration> {
    MOVED.lock().unwrap().map(|t| t.elapsed())
}

/// Tells at once which there are, and again after every change. Sleeps in between.
pub fn watch(post: Post<Desks>) -> Option<Watch> {
    let stop = Arc::new(Event::new()?);
    let watch = Watch(stop.clone());
    util::thread("desks", move || unsafe {
        let mut key = HKEY::default();
        let Some(changed) = Event::new() else { return };
        if RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(PLACE), None, KEY_NOTIFY, &mut key).is_err() {
            return;
        }
        let mut last = None;
        loop {
            // Before looking, or what changes in between would be missed.
            let armed = RegNotifyChangeKeyValue(key, true, REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET, Some(changed.0), true).is_ok();
            let now = read();
            if last.as_ref() != Some(&now) {
                if last.as_ref().is_some_and(|l: &Desks| l.shown != now.shown) {
                    *MOVED.lock().unwrap() = Some(Instant::now());
                }
                last = Some(now.clone());
                post(now);
            }
            if !armed || WaitForMultipleObjects(&[stop.0, changed.0], false, INFINITE) != WAIT_EVENT(WAIT_OBJECT_0.0 + 1) {
                break;
            }
        }
        let _ = RegCloseKey(key);
    });
    Some(watch)
}

/// So many further to the right, or to the left if it is less than 0. `false` if Windows does not take it.
pub fn go(by: isize) -> bool {
    let step = move || shortcut(&[VK_LCONTROL, VK_LWIN], if by > 0 { VK_RIGHT } else { VK_LEFT });
    if by == 0 || !step() {
        return by == 0;
    }
    if by.abs() > 1 {
        util::thread("desk", move || {
            for _ in 1..by.abs() {
                // One after the other, so that Windows gets to see each of them.
                std::thread::sleep(Duration::from_millis(30));
                step();
            }
        });
    }
    true
}
pub fn add() -> bool {
    shortcut(&[VK_LCONTROL, VK_LWIN], VK_D)
}
/// Close the one that is shown. Its windows move to the one next to it.
pub fn close() -> bool {
    shortcut(&[VK_LCONTROL, VK_LWIN], VK_F4)
}
/// Close any of them. Windows can only close the one that is shown, so this goes there and back. Waits for Windows at each step,
/// so not for the thread of the interface.
pub fn close_one(id: &str) -> bool {
    let d = read();
    let home = d.all[d.shown].id.clone();
    let done = reach(id) && close() && settles(|d| d.way(id).is_none());
    // Back also if it did not work.
    if home != id {
        reach(&home);
    }
    done
}
fn reach(id: &str) -> bool {
    loop {
        let d = read();
        match d.way(id) {
            None => return false,
            Some(0) => return true,
            Some(by) => {
                if !shortcut(&[VK_LCONTROL, VK_LWIN], if by > 0 { VK_RIGHT } else { VK_LEFT }) || !settles(|now| now.shown != d.shown) {
                    return false;
                }
            }
        }
    }
}
/// Wait until Windows has written that down, a second at most.
fn settles(done: impl Fn(&Desks) -> bool) -> bool {
    (0..100).any(|_| {
        std::thread::sleep(Duration::from_millis(10));
        done(&read())
    })
}
pub fn task_view() -> bool {
    shortcut(&[VK_LWIN], VK_TAB)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktops_as_windows_writes_them_down() {
        let one = [0xE9, 0x7D, 0xC4, 0x1E, 0xD0, 0x7F, 0x08, 0x49, 0xBB, 0x01, 0x0D, 0x64, 0xAB, 0x0A, 0xFC, 0x7A];
        let two = [0x40, 0x21, 0x34, 0xC8, 0xF0, 0x4C, 0xD0, 0x47, 0xA2, 0xB2, 0x6C, 0xA1, 0x17, 0x0E, 0xB8, 0x86];
        let name = |id: &str| if id.starts_with("{C8") { "Work".to_string() } else { String::new() };
        // Something half written at the end does no harm.
        let d = sort_out(&[&one[..], &two, &[0xAA, 0xBB]].concat(), &two, name);
        assert_eq!(d.all[0], Desk { id: "{1EC47DE9-7FD0-4908-BB01-0D64AB0AFC7A}".into(), name: String::new() });
        assert_eq!(d.all[1], Desk { id: "{C8342140-4CF0-47D0-A2B2-6CA1170EB886}".into(), name: "Work".into() });
        assert_eq!((d.all.len(), d.shown), (2, 1));
        assert_eq!(sort_out(&one, &[], name).shown, 0);
        assert_eq!(sort_out(&[], &two, name), Desks::default(), "nobody has made a second one yet");
    }
    #[test]
    fn a_closed_desktop_leaves_its_neighbour() {
        let desk = |id: &str| Desk { id: id.into(), name: String::new() };
        let without = |shown, n| {
            let mut d = Desks { all: ["a", "b", "c"].map(desk).into(), shown };
            d.leave(n);
            (d.all.iter().map(|d| d.id.clone()).collect::<String>(), d.shown)
        };
        assert_eq!(without(1, 2), ("ab".into(), 1), "one behind it");
        assert_eq!(without(1, 0), ("bc".into(), 0), "one before it: still the same");
        assert_eq!(without(1, 1), ("ac".into(), 0), "itself: the one before");
        assert_eq!(without(0, 0), ("bc".into(), 0));
        let mut last = Desks::default();
        last.leave(0);
        assert_eq!(last, Desks::default(), "there is always one");
        let d = Desks { all: ["a", "b", "c"].map(desk).into(), shown: 2 };
        assert_eq!((d.way("a"), d.way("c"), d.way("x")), (Some(-2), Some(0), None));
    }
    #[test]
    fn watching_ends_when_nobody_cares() {
        let (tx, rx) = std::sync::mpsc::channel();
        let tx = std::sync::Mutex::new(tx);
        let w = watch(Arc::new(move |d: Desks| _ = tx.lock().unwrap().send(d))).unwrap();
        assert!(!rx.recv_timeout(Duration::from_secs(5)).unwrap().all.is_empty());
        drop(w);
        let end = loop {
            match rx.recv_timeout(Duration::from_secs(5)) {
                Ok(_) => {}
                Err(e) => break e,
            }
        };
        assert_eq!(end, std::sync::mpsc::RecvTimeoutError::Disconnected);
    }
}
