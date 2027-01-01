//! The desktop picture: which it is, what it looks like, and changing it.
use crate::image::{self, Pixels};
use crate::util::{take, thread};
use crate::Post;
use windows::core::*;
use windows::Win32::Foundation::{RECT, WAIT_OBJECT_0};
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject, INFINITE};
use windows::Win32::UI::Shell::*;

fn desktop() -> Result<IDesktopWallpaper> {
    unsafe { CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL) }
}

/// All screens, by the names this interface has for them.
fn monitors(d: &IDesktopWallpaper) -> Vec<(HSTRING, RECT)> {
    unsafe {
        let all = (0..d.GetMonitorDevicePathCount().unwrap_or(0)).filter_map(|i| Some(HSTRING::from(take(d.GetMonitorDevicePathAt(i).ok()?))));
        all.map(|m| (m.clone(), d.GetMonitorRECT(&m).unwrap_or_default())).collect()
    }
}
/// The one at a point of the desktop.
fn monitor(d: &IDesktopWallpaper, x: i32, y: i32) -> Option<HSTRING> {
    monitors(d).into_iter().find(|m| holds(&m.1, x, y)).map(|m| m.0)
}
/// Where the screen at that point is in one picture for all of them.
fn spanned(screens: &[RECT], x: i32, y: i32) -> Option<Part> {
    let one = screens.iter().find(|r| holds(r, x, y))?;
    // Those that are off have no size.
    let there = || screens.iter().filter(|r| r.right > r.left);
    let (left, top) = (there().map(|r| r.left).min()?, there().map(|r| r.top).min()?);
    let whole = ((there().map(|r| r.right).max()? - left) as f32, (there().map(|r| r.bottom).max()? - top) as f32);
    Some(Part { whole, at: ((one.left - left) as f32, (one.top - top) as f32), wide: (one.right - one.left) as f32 })
}
fn holds(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

/// The picture shown at a point of the desktop, or a plain colour if there is none.
pub enum Picture {
    /// With the part that is on this screen, if one picture spans them all.
    File(String, Option<Part>),
    Colour(u8, u8, u8),
}
/// Where a screen is on the whole desktop.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    whole: (f32, f32),
    at: (f32, f32),
    wide: f32,
}
pub fn current(x: i32, y: i32) -> Picture {
    let read = || -> Result<Picture> {
        unsafe {
            let d = desktop()?;
            let span = d.GetPosition().is_ok_and(|p| p == DWPOS_SPAN);
            let part = span.then(|| spanned(&monitors(&d).iter().map(|m| m.1).collect::<Vec<_>>(), x, y)).flatten();
            let mut path = monitor(&d, x, y).and_then(|m| d.GetWallpaper(&m).ok()).map(take).unwrap_or_default();
            if path.is_empty() {
                path = d.GetWallpaper(PCWSTR::null()).map(take).unwrap_or_default();
            }
            if !path.is_empty() && std::path::Path::new(&path).is_file() {
                return Ok(Picture::File(path, part));
            }
            // Live wallpapers leave a copy of a frame here, and so does Windows itself.
            if let Some(a) = std::env::var_os("APPDATA") {
                let p = std::path::Path::new(&a).join(r"Microsoft\Windows\Themes\TranscodedWallpaper");
                if !path.is_empty() && p.is_file() {
                    return Ok(Picture::File(p.to_string_lossy().into_owned(), part));
                }
            }
            let c = d.GetBackgroundColor()?.0;
            Ok(Picture::Colour(c as u8, (c >> 8) as u8, (c >> 16) as u8))
        }
    };
    read().unwrap_or(Picture::Colour(20, 22, 30))
}

/// The desktop at `w`×`h`, cropped the way Windows fills the screen.
pub fn pixels(p: &Picture, w: u32, h: u32) -> Pixels {
    let plain = |r: u8, g: u8, b: u8| Pixels { w, h, bgra: [b, g, r, 255].repeat((w * h) as usize) };
    match p {
        Picture::Colour(r, g, b) => plain(*r, *g, *b),
        Picture::File(f, part) => {
            let part = part.unwrap_or(Part { whole: (w as f32, h as f32), at: (0.0, 0.0), wide: w as f32 });
            let most = part.whole.0.max(part.whole.1) * w as f32 / part.wide;
            match image::load(f, most as u32 * 2) {
                Ok(i) => crop(&i, part, w, h),
                Err(_) => plain(20, 22, 30),
            }
        }
    }
}
fn crop(i: &Pixels, part: Part, w: u32, h: u32) -> Pixels {
    // The picture fills the whole desktop, which is `small` times as large as what is wanted.
    let small = w as f32 / part.wide;
    let (all_w, all_h) = (part.whole.0 * small, part.whole.1 * small);
    let k = (all_w / i.w as f32).max(all_h / i.h as f32);
    let from = |have: u32, all: f32, at: f32| (((have as f32 - all / k) / 2.0).max(0.0) + at * small / k) as u32;
    let (x, y) = (from(i.w, all_w, part.at.0), from(i.h, all_h, part.at.1));
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for r in 0..h {
        let sy = (y + (r as f32 / k) as u32).min(i.h - 1);
        for c in 0..w {
            let sx = (x + (c as f32 / k) as u32).min(i.w - 1);
            let at = ((sy * i.w + sx) * 4) as usize;
            out.extend_from_slice(&i.bgra[at..at + 4]);
        }
    }
    Pixels { w, h, bgra: out }
}

/// Reports possible wallpaper changes. Slideshow changes are not broadcast reliably, but Windows writes
/// them to this registry key.
pub fn watch(post: Post<()>) {
    thread("desktop", move || unsafe {
        let mut k = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, w!(r"Control Panel\Desktop"), None, KEY_NOTIFY, &mut k).is_err() {
            return;
        }
        let Ok(e) = CreateEventW(None, false, false, None) else { return };
        let arm = || RegNotifyChangeKeyValue(k, false, REG_NOTIFY_CHANGE_LAST_SET, Some(e), true).is_ok();
        if !arm() {
            return;
        }
        while WaitForSingleObject(e, INFINITE) == WAIT_OBJECT_0 {
            // One change is written in several steps, so wait for it to settle.
            loop {
                if !arm() {
                    return;
                }
                if WaitForSingleObject(e, 500) != WAIT_OBJECT_0 {
                    break;
                }
            }
            post(());
        }
    });
}

/// Change the picture of the screen at that point only.
pub fn set(path: &str, x: i32, y: i32) -> bool {
    let change = |d: IDesktopWallpaper| match monitor(&d, x, y) {
        Some(m) => unsafe { d.SetWallpaper(&m, &HSTRING::from(path)) },
        None => unsafe { d.SetWallpaper(PCWSTR::null(), &HSTRING::from(path)) },
    };
    desktop().and_then(change).is_ok()
}

/// Pictures to choose from: next to the current one, in Pictures\Wallpapers, and the ones that come with Windows.
pub fn choices(max: usize) -> Vec<String> {
    let mut dirs = vec![];
    if let Picture::File(f, _) = current(0, 0) {
        dirs.extend(std::path::Path::new(&f).parent().filter(|p| !p.ends_with("Themes")).map(|p| p.to_path_buf()));
    }
    if let Some(h) = std::env::var_os("USERPROFILE") {
        dirs.push(std::path::Path::new(&h).join(r"Pictures\Wallpapers"));
    }
    if let Some(w) = std::env::var_os("WINDIR") {
        let web = std::path::Path::new(&w).join(r"Web\Wallpaper");
        dirs.extend(std::fs::read_dir(web).into_iter().flatten().flatten().map(|d| d.path()));
    }
    let mut out: Vec<String> = vec![];
    for d in dirs {
        let mut v: Vec<_> = std::fs::read_dir(d)
            .into_iter()
            .flatten()
            .flatten()
            .map(|f| f.path())
            .filter(|p| p.extension().is_some_and(|e| ["jpg", "jpeg", "png", "bmp", "webp", "jxl"].contains(&e.to_string_lossy().to_lowercase().as_str())))
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        v.sort();
        for p in v {
            if !out.contains(&p) {
                out.push(p);
            }
        }
    }
    out.truncate(max);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_picture_for_all_screens_is_shared_out() {
        let r = |left, top, right, bottom| RECT { left, top, right, bottom };
        let screens = [r(0, 0, 200, 100), r(200, 0, 400, 120)];
        let (a, b) = (spanned(&screens, 10, 10).unwrap(), spanned(&screens, 300, 10).unwrap());
        assert_eq!((a, b), (Part { whole: (400.0, 120.0), at: (0.0, 0.0), wide: 200.0 }, Part { whole: (400.0, 120.0), at: (200.0, 0.0), wide: 200.0 }));
        // Red on the left half, blue on the right one.
        let row = [[0, 0, 255, 255].repeat(20), [255, 0, 0, 255].repeat(20)].concat();
        let i = Pixels { w: 40, h: 12, bgra: row.repeat(12) };
        assert!(crop(&i, a, 100, 50).bgra.chunks(4).all(|p| p[2] == 255));
        assert!(crop(&i, b, 100, 60).bgra.chunks(4).all(|p| p[0] == 255));
        // For one screen alone it is the middle of the picture.
        let one = crop(&i, Part { whole: (10.0, 10.0), at: (0.0, 0.0), wide: 10.0 }, 10, 10);
        assert_eq!((one.bgra[2], one.bgra[9 * 4]), (255, 255));
    }
    #[test]
    fn a_point_belongs_to_one_screen() {
        // A main screen above two others, as Windows numbers the desktop.
        let screens = [(0, 0, 2560, 1440), (-640, 1440, 1280, 2520), (1280, 1440, 3200, 2520)].map(|(left, top, right, bottom)| RECT { left, top, right, bottom });
        let at = |x, y| screens.iter().enumerate().filter(|(_, r)| holds(r, x, y)).map(|(n, _)| n).collect::<Vec<_>>();
        assert_eq!([at(1280, 720), at(320, 1980), at(2240, 1980)], [[0], [1], [2]]);
        assert_eq!((at(1279, 1440), at(1280, 1440)), (vec![1], vec![2]), "the edge between two screens");
        assert!(at(-700, 0).is_empty());
    }
}
