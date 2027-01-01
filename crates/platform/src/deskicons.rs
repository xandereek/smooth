//! Where the icons on the desktop are. Explorer keeps them; the ones below the bar can be put aside, and go back to where they were.
use crate::taskbar::work_area;
use crate::util::{data_dir, monitors, thread};
use smooth_core::deskicons::{arrange, Area, Aside, Grid, Icon, Point};
use smooth_core::store;
use std::path::PathBuf;
use std::sync::mpsc::channel;
use std::sync::Mutex;
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::{E_FAIL, HWND, POINT};
use windows::Win32::Graphics::Gdi::MapWindowPoints;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, IServiceProvider, CLSCTX_ALL};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{AccessibleObjectFromWindow, IAccessible};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// The list they are in. It hangs below the desktop itself, or below a window next to it once a wallpaper has been faded in.
pub(crate) fn list() -> Option<HWND> {
    unsafe {
        let within = |top: HWND| FindWindowExW(Some(FindWindowExW(Some(top), None, w!("SHELLDLL_DefView"), None).ok()?), None, w!("SysListView32"), None).ok();
        let next = |h: &HWND| FindWindowExW(None, Some(*h), w!("WorkerW"), None).ok();
        within(GetShellWindow()).or_else(|| std::iter::successors(FindWindowExW(None, None, w!("WorkerW"), None).ok(), next).find_map(within))
    }
}
/// Is the desktop what is being worked on? Icons only change places then.
pub fn in_front() -> bool {
    list().is_some_and(|l| unsafe { GetAncestor(l, GA_ROOT) == GetForegroundWindow() })
}
/// Left, top, width and height of each, with its name, in pixels of the desktop. None while they are hidden. Takes some
/// milliseconds, or as long as Explorer is busy.
pub fn all() -> Vec<[i32; 4]> {
    let read = |l: HWND| unsafe {
        let mut found: Option<IAccessible> = None;
        AccessibleObjectFromWindow(l, OBJID_CLIENT.0 as u32, &IAccessible::IID, &mut found as *mut _ as _).ok()?;
        let icons = found?;
        let place = |n: i32| {
            let [mut x, mut y, mut w, mut h] = [0; 4];
            icons.accLocation(&mut x, &mut y, &mut w, &mut h, &VARIANT::from(n)).ok().map(|_| [x, y, w, h])
        };
        Some((1..=icons.accChildCount().ok()?).filter_map(place).filter(|r| r[2] > 0 && r[3] > 0).collect())
    };
    list().filter(|l| unsafe { IsWindowVisible(*l) }.as_bool()).and_then(read).unwrap_or_default()
}

/// Explorer's own view of the desktop, asked for the way Windows documents. Nothing of ours runs in Explorer for it.
fn view() -> Result<IFolderView2> {
    unsafe {
        let windows: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL)?;
        let (mut h, desktop) = (0, VARIANT::from(CSIDL_DESKTOP as i32));
        let found = windows.FindWindowSW(&desktop, &VARIANT::default(), SWC_DESKTOP, &mut h, SWFO_NEEDDISPATCH)?;
        let browser: IShellBrowser = found.cast::<IServiceProvider>()?.QueryService(&SID_STopLevelBrowser)?;
        browser.QueryActiveShellView()?.cast()
    }
}
/// Everything that says where icons are and may be.
#[derive(Clone, PartialEq)]
struct Places {
    icons: Vec<Icon>,
    grid: Grid,
    screens: Vec<Area>,
}
/// A part of the screen as the list of icons counts it, which begins at the upper left of all screens, and at the right in Arabic.
fn in_list(l: HWND, [left, top, right, bottom]: Area) -> Area {
    let mut p = [POINT { x: left, y: top }, POINT { x: right, y: bottom }];
    unsafe { MapWindowPoints(None, Some(l), &mut p) };
    [p[0].x.min(p[1].x), p[0].y, p[0].x.max(p[1].x), p[1].y]
}
/// Use one icon, with its name and how the view knows it.
fn each<T>(v: &IFolderView2, mut take: impl FnMut(String, *const ITEMIDLIST) -> Result<T>) -> Result<Vec<T>> {
    unsafe {
        let one = |n| {
            let id = v.Item(n)?;
            let name = SHGetNameFromIDList(id, SIGDN_DESKTOPABSOLUTEPARSING).map(|s| {
                let name = s.to_string().unwrap_or_default();
                CoTaskMemFree(Some(s.0 as _));
                name
            });
            let done = name.and_then(|name| take(name, id));
            CoTaskMemFree(Some(id as _));
            done
        };
        (0..v.ItemCount(SVGIO_ALLVIEW)?).map(one).collect()
    }
}
fn places(v: &IFolderView2, l: HWND) -> Result<Places> {
    unsafe {
        let (mut step, mut mode, mut picture) = (POINT::default(), FOLDERVIEWMODE::default(), 0);
        v.GetSpacing(&mut step)?;
        v.GetViewModeAndIconSize(&mut mode, &mut picture)?;
        let icons = each(v, |name, id| v.GetItemPosition(id).map(|p| Icon { name, at: (p.x, p.y) }))?;
        let screens = monitors().iter().filter_map(|m| work_area(m.id)).map(|(a, b, c, d)| in_list(l, [a, b, c, d])).collect();
        Ok(Places { icons, grid: Grid { step: (step.x, step.y), picture }, screens })
    }
}
/// Put these icons there. Nothing is selected by that, and no other one moves.
fn put(v: &IFolderView2, moves: &[(&str, Point)]) -> Result<()> {
    each(v, |name, id| match moves.iter().find(|m| m.0 == name) {
        Some((_, (x, y))) => unsafe { v.SelectAndPositionItems(1, &id, Some(&POINT { x: *x, y: *y }), SVSI_POSITIONITEM.0 as u32) },
        None => Ok(()),
    })
    .map(|_| ())
}

/// The icons that were put aside. As long as the file is there, there is something to give back.
fn file() -> PathBuf {
    data_dir().join("icons.json")
}
pub fn lent() -> bool {
    file().exists()
}
fn keep(aside: &[Aside]) {
    let _ = if aside.is_empty() { std::fs::remove_file(file()) } else { store::save(&file(), &aside) };
}
/// Somebody is moving an icon, selecting some or giving one a name.
fn busy(l: HWND) -> bool {
    let down = [VK_LBUTTON, VK_RBUTTON].iter().any(|k| unsafe { GetAsyncKeyState(k.0 as i32) } < 0);
    down && in_front() || unsafe { FindWindowExW(Some(l), None, w!("Edit"), None) }.is_ok()
}

/// What makes room, and for what.
#[derive(Clone, Default, PartialEq)]
pub struct Room {
    /// In pixels of the desktop: left, top, right and bottom. Without any, everybody goes back.
    pub bars: Vec<Area>,
    /// Only icons with this in their name, for tests on a desktop that is somebody's.
    pub only: Option<String>,
}
impl Room {
    fn may(&self, name: &str) -> bool {
        self.only.as_ref().is_none_or(|o| name.contains(o.as_str()))
    }
}
/// How everything lay at the last look, and whether that was after we had moved what there was to move for this room.
static SEEN: Mutex<Option<(Places, Option<Room>)>> = Mutex::new(None);

/// One look. Says whether another one is needed, because something lies elsewhere than it did at the last one: nobody gets an icon
/// taken away they have just let go, and after its start Explorer takes a while to have them all.
fn look(room: &Room) -> Result<bool> {
    let Some(l) = list() else { return Ok(true) };
    if !unsafe { IsWindowVisible(l) }.as_bool() {
        return Ok(false);
    }
    let v = view()?;
    // It arranges them itself then, and nobody else can.
    if unsafe { v.GetCurrentFolderFlags() }? & FWF_AUTOARRANGE.0 as u32 != 0 {
        return Ok(false);
    }
    let now = places(&v, l)?;
    let seen = SEEN.lock().unwrap().replace((now.clone(), None));
    let (same, done) = seen.map_or((false, None), |(p, done)| (p == now, done));
    if same && done.as_ref() == Some(room) {
        *SEEN.lock().unwrap() = Some((now, done));
        return Ok(false);
    }
    let bars: Vec<_> = room.bars.iter().map(|b| in_list(l, *b)).collect();
    let was: Vec<Aside> = store::load(&file());
    let (at, mut aside) = arrange(&now.icons, now.grid, &now.screens, &bars, &was, |n| room.may(n));
    let moves: Vec<_> = now.icons.iter().zip(&at).filter(|(i, at)| i.at != **at).map(|(i, at)| (i.name.as_str(), *at)).collect();
    if now.icons.is_empty() || !moves.is_empty() && (!same || busy(l)) {
        return Ok(true);
    }
    let mut after = now.clone();
    if !moves.is_empty() {
        // First of all, in case this ends halfway. Those that go back are still in it then.
        let back = was.iter().filter(|w| aside.iter().all(|a| a.name != w.name));
        keep(&aside.iter().chain(back).cloned().collect::<Vec<_>>());
        put(&v, &moves)?;
        // Explorer has the last word on where they are.
        after = places(&v, l)?;
        for a in &mut aside {
            if let Some(i) = after.icons.iter().find(|i| i.name == a.name) {
                a.to = i.at;
            }
        }
        aside.retain(|a| a.from != a.to);
    }
    if aside != was {
        keep(&aside);
    }
    *SEEN.lock().unwrap() = Some((after, Some(room.clone())));
    Ok(false)
}

/// What is wanted, and whether somebody is at it.
static WANTED: Mutex<(Option<Room>, bool)> = Mutex::new((None, false));
/// Icons make this room, soon. Explorer is asked on a thread of its own, as it may take its time.
pub fn make_room(room: Room) {
    let mut wanted = WANTED.lock().unwrap();
    wanted.0 = Some(room);
    if !std::mem::replace(&mut wanted.1, true) {
        thread("icons make room", || {
            let mut tries = 0;
            loop {
                let room = WANTED.lock().unwrap().0.clone().unwrap_or_default();
                let again = look(&room).unwrap_or(true) && tries < 20;
                let mut wanted = WANTED.lock().unwrap();
                if !again && wanted.0.as_ref() == Some(&room) {
                    wanted.1 = false;
                    return;
                }
                drop(wanted);
                tries += 1;
                if again {
                    std::thread::sleep(Duration::from_millis(1500));
                }
            }
        });
    }
}

/// Everybody goes back to where they were, but for those that somebody has moved since. Waits for Explorer, but not for longer than
/// that. When there is no Explorer, the file stays, and with it what is to be done.
pub fn restore() {
    if !lent() {
        return;
    }
    let (done, wait) = channel();
    thread("icons go back", move || {
        let back = || -> Result<()> {
            let (v, l) = (view()?, list().ok_or(E_FAIL)?);
            let now = places(&v, l)?;
            if now.icons.is_empty() {
                return Err(E_FAIL.into());
            }
            let at = arrange(&now.icons, now.grid, &now.screens, &[], &store::load::<Vec<Aside>>(&file()), |_| true).0;
            put(&v, &now.icons.iter().zip(&at).filter(|(i, at)| i.at != **at).map(|(i, at)| (i.name.as_str(), *at)).collect::<Vec<_>>())?;
            keep(&[]);
            Ok(())
        };
        let _ = back();
        let _ = done.send(());
    });
    let _ = wait.recv_timeout(Duration::from_secs(5));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::taskbar::strip_rect;
    use smooth_core::config::Edge;
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

    /// Run it with SMOOTH_HOME set to an empty folder, and with room left on the desktop.
    #[test]
    #[ignore = "puts a folder of its own on the real desktop, and deletes it again"]
    fn a_folder_makes_room_at_every_edge_and_nobody_else_moves() {
        const NAME: &str = "Smooth test icon";
        assert!(std::env::var_os("SMOOTH_HOME").is_some() && !lent());
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let (v, l) = (view().unwrap(), list().unwrap());
        let all = || places(&v, l).unwrap();
        let ours = || all().icons.into_iter().find(|i| i.name.contains(NAME));
        let others = || all().icons.into_iter().filter(|i| !i.name.contains(NAME)).collect::<Vec<_>>();
        let until = |what: &dyn Fn() -> bool| {
            (0..50).any(|_| {
                what() || {
                    std::thread::sleep(Duration::from_millis(200));
                    false
                }
            })
        };
        let before = others();
        let desktop = unsafe { SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None).unwrap().to_string().unwrap() };
        let folder = PathBuf::from(desktop).join(NAME);
        std::fs::create_dir(&folder).unwrap();
        let went = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            assert!(until(&|| ours().is_some()), "Explorer shows it");
            let (m, name, now) = (monitors().into_iter().find(|m| m.primary).unwrap(), ours().unwrap().name, all());
            let (w, h) = now.grid.step;
            for edge in [Edge::Bottom, Edge::Top, Edge::Left, Edge::Right] {
                let bar: Area = {
                    let r = strip_rect(&m, edge, 50);
                    [r.left, r.top, r.right, r.bottom]
                };
                // A free cell below it.
                let free = (0..m.w / w).flat_map(|x| (0..m.h / h).map(move |y| (x, y))).map(|(x, y)| (x * w + (w - now.grid.picture) / 2, y * h + 2));
                let covered = |p: &Point| match edge {
                    Edge::Bottom => p.1 - 2 + h > bar[1],
                    Edge::Top => p.1 < bar[3],
                    Edge::Left => p.0 < bar[2],
                    Edge::Right => p.0 + now.grid.picture + w / 4 > bar[0],
                };
                let Some(from) = free.filter(covered).find(|p| before.iter().all(|o| (o.at.0 - p.0).abs() >= w || (o.at.1 - p.1).abs() >= h)) else {
                    println!("{edge:?}: no free cell");
                    continue;
                };
                put(&v, &[(&name, from)]).unwrap();
                let from = ours().unwrap().at;
                let room = Room { bars: vec![bar], only: Some(NAME.into()) };
                let start = std::time::Instant::now();
                assert!(look(&room).unwrap(), "it has only just been put there");
                assert_eq!(ours().unwrap().at, from);
                assert!(until(&|| !look(&room).unwrap()), "somebody is holding the mouse");
                let to = ours().unwrap().at;
                println!("{edge:?}: {from:?} -> {to:?}, {:?}", start.elapsed());
                assert!(to != from && lent());
                assert!(!look(&room).unwrap() && ours().unwrap().at == to, "it stays there");
                assert_eq!(others(), before);
                if edge == Edge::Top {
                    restore();
                } else {
                    assert!(!look(&Room { bars: vec![], only: Some(NAME.into()) }).unwrap());
                }
                assert_eq!((ours().unwrap().at, lent()), (from, false), "and back");
            }
        }));
        std::fs::remove_dir(&folder).unwrap();
        assert!(until(&|| ours().is_none()));
        assert_eq!(others(), before);
        went.unwrap();
    }
}
