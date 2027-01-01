//! Live pictures of other windows, drawn by the window manager on top of everything else in ours.
use smooth_motion::{Motion, Spring};
use smooth_shapes::{rect, Rect};
use std::ffi::c_void;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::WindowsAndMessaging::{GetWindowPlacement, GetWindowRect, IsIconic, SM_CXPADDEDBORDER, SM_CXSIZEFRAME, WINDOWPLACEMENT, WPF_RESTORETOMAXIMIZED};
use windows_numerics::Matrix3x2;

type Shared = unsafe extern "system" fn(HWND, HWND, u32, *const DWM_THUMBNAIL_PROPERTIES, *mut c_void, *mut *mut c_void, *mut isize) -> HRESULT;

/// Not in the documentation, but what the system's own window switcher is made of. Without it
/// the pictures still work, only their corners are square.
fn shared() -> Option<Shared> {
    unsafe {
        let f = GetProcAddress(GetModuleHandleW(w!("dwmapi.dll")).ok()?, PCSTR(147 as _))?;
        Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, Shared>(f))
    }
}

pub(crate) struct Tree {
    pub dev: IDCompositionDesktopDevice,
    pub host: IDCompositionVisual2,
    _target: IDCompositionTarget,
}

impl Tree {
    pub fn new(win: HWND) -> Option<Tree> {
        unsafe {
            (|| -> Result<Tree> {
                let dev: IDCompositionDesktopDevice = DCompositionCreateDevice2(None)?;
                let _target = dev.CreateTargetForHwnd(win, true)?;
                let host = dev.CreateVisual()?;
                host.SetBorderMode(DCOMPOSITION_BORDER_MODE_SOFT)?;
                _target.SetRoot(&host)?;
                Ok(Tree { dev, host, _target })
            })()
            .ok()
        }
    }
    /// How much there is to be seen: from so much to so much after a while.
    pub fn fade(&self, from: f32, to: f32, after: Duration, time: Duration) -> Result<IDCompositionAnimation> {
        let (after, time) = (after.as_secs_f64(), time.as_secs_f64());
        unsafe {
            let a = self.dev.CreateAnimation()?;
            if after > 0.0 {
                a.AddCubic(0.0, from, 0.0, 0.0, 0.0)?;
            }
            a.AddCubic(after, from, (to - from) / time as f32, 0.0, 0.0)?;
            a.End(after + time, to)?;
            Ok(a)
        }
    }
    fn valid(&self) -> bool {
        unsafe {
            match self.dev.cast::<IDCompositionDevice>() {
                Ok(d) => d.CheckDeviceState().is_ok_and(|ok| ok.as_bool()),
                Err(_) => true,
            }
        }
    }
}

pub struct Thumbs {
    win: HWND,
    tree: Option<Tree>,
    shown: Vec<Pic>,
    /// The last list applied on the current tree, including windows DWM refused to register.
    wanted: Vec<(isize, Rect)>,
    flight: Option<Flight>,
    /// The windows of the desktop, which lies under all screens, and the part of it that is shown.
    desktop: (Vec<isize>, Rect),
}

/// The way of one picture. Without a place to come from it appears where it is, and without one to go to it vanishes there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Trip {
    pub source: isize,
    pub from: Option<Rect>,
    pub to: Option<Rect>,
    /// How round its corners are there.
    pub round: (f32, f32),
}
/// Pictures on their way. Each is as large as the larger end of it and made smaller by the compositor, which moves it, too.
/// Those that stay are taken over by sharper ones once they are there.
struct Flight {
    pics: Vec<(IDCompositionVisual2, isize)>,
    until: Instant,
    radius: f32,
    /// The others are there already, below or above.
    landed: bool,
}
/// How long those that have arrived stay with the ones that take over, which need a moment for their first picture.
pub(crate) const TOGETHER: Duration = Duration::from_millis(60);
/// How long those take to vanish that are back on their windows.
pub(crate) const VANISH: Duration = Duration::from_millis(80);

struct Pic {
    source: isize,
    at: Rect,
    id: isize,
    /// Only with rounded corners.
    page: Option<IDCompositionVisual2>,
}

#[derive(Debug, PartialEq)]
enum Recovery {
    /// Committed cleanly, or nothing needed DirectComposition.
    Done,
    /// Device failed on first try: drop it, build a fresh one, and try rounded thumbnails again.
    Rebuild,
    /// Still failing after a rebuild: drop it and fall back to plain DWM thumbnails.
    Plain,
}

fn after_commit(ok: bool, rebuilt: bool) -> Recovery {
    if ok {
        Recovery::Done
    } else if !rebuilt {
        Recovery::Rebuild
    } else {
        Recovery::Plain
    }
}

fn settled(tree_valid: bool, wanted: &[(isize, Rect)], list: &[(isize, Rect)]) -> bool {
    tree_valid && wanted == list
}

impl Thumbs {
    pub fn new(win: isize) -> Thumbs {
        Thumbs { win: HWND(win as _), tree: None, shown: vec![], wanted: vec![], flight: None, desktop: Default::default() }
    }
    /// Whether the composition device, if created, is still valid.
    pub fn healthy(&self) -> bool {
        self.tree.as_ref().is_none_or(Tree::valid)
    }
    fn tree(&mut self) -> Option<&Tree> {
        if !self.healthy() {
            self.tree = None;
        }
        if self.tree.is_none() {
            self.tree = Tree::new(self.win);
        }
        self.tree.as_ref()
    }
    /// Whether this exact list has already been applied on a healthy device.
    pub fn shows(&self, list: &[(isize, Rect)]) -> bool {
        settled(self.healthy(), &self.wanted, list)
    }
    /// Show only that part of the desktop, which is made of these windows.
    pub fn keep_to(&mut self, desktop: Vec<isize>, part: Rect) {
        self.desktop = (desktop, part);
    }
    fn part_of(&self, source: isize) -> Option<Rect> {
        self.desktop.0.contains(&source).then_some(self.desktop.1)
    }
    /// Drop the composition device so the next preview builds a fresh one after a display or DWM reset.
    pub fn recover(&mut self) {
        self.clear();
        self.tree = None;
    }
    /// Show exactly these windows at these places, in pixels of our window. Each fills its place, and what does not have its shape is cut off.
    pub fn show(&mut self, list: &[(isize, Rect)], radius: f32) {
        if !self.healthy() {
            self.recover();
        }
        if self.wanted == list {
            return;
        }
        self.end_flight();
        self.put_down(list, radius);
    }
    fn put_down(&mut self, list: &[(isize, Rect)], radius: f32) {
        self.apply(list, radius, true);
        let mut rebuilt = false;
        loop {
            let ok = self.tree.as_ref().is_none_or(|t| unsafe { t.dev.Commit() }.is_ok());
            match after_commit(ok, rebuilt) {
                Recovery::Done => break,
                Recovery::Rebuild => {
                    rebuilt = true;
                    self.recover();
                    self.apply(list, radius, true);
                }
                Recovery::Plain => {
                    self.recover();
                    self.apply(list, radius, false);
                    break;
                }
            }
        }
        self.wanted.clear();
        self.wanted.extend_from_slice(list);
    }
    fn apply(&mut self, list: &[(isize, Rect)], radius: f32, rounded: bool) {
        let mut old = std::mem::take(&mut self.shown);
        for (source, at) in list {
            // Starting over makes it blink, so one that has only moved is moved. Rounding to whole
            // pixels may have changed its size by one.
            let same = |p: &Pic| p.source == *source && (p.at.w - at.w).abs() < 1.5 && (p.at.h - at.h).abs() < 1.5;
            let pic = match old.iter().position(same) {
                Some(i) => Some(old.remove(i).moved(*at)),
                None => self.add(*source, *at, radius, rounded),
            };
            self.shown.extend(pic);
        }
        for p in old {
            self.drop_pic(p);
        }
    }
    /// Send pictures on their way, the one in front first. What was on show makes way for them. `list` is what is on show in the
    /// end, and `radius` how round that is. Returns when they are almost there. With nothing on the list they stay where they have
    /// arrived for a moment longer: what is there by then may come out below them.
    pub fn fly(&mut self, trips: &[Trip], list: &[(isize, Rect)], radius: f32, on: Option<Spring>) -> Duration {
        let Some(on) = on.filter(|_| self.tree().is_some()) else {
            self.show(list, radius);
            return Duration::ZERO;
        };
        let mut pics: Vec<(IDCompositionVisual2, isize)> = vec![];
        for t in trips {
            let above = pics.last().map(|p| p.0.clone());
            let sent = self.tree.as_ref().and_then(|tree| send(tree, self.win, t, self.part_of(t.source), on, above.as_ref()));
            pics.extend(sent);
        }
        self.end_flight();
        for p in std::mem::take(&mut self.shown) {
            self.drop_pic(p);
        }
        let time = Duration::from_secs_f32(on.settle(ARRIVED));
        self.flight = Some(Flight { pics, until: Instant::now() + time, radius, landed: false });
        if self.tree.as_ref().is_some_and(|t| unsafe { t.dev.Commit() }.is_err()) {
            self.recover();
            self.show(list, radius);
            return Duration::ZERO;
        }
        self.wanted = list.to_vec();
        Duration::from_secs_f32(on.settle(NEAR))
    }
    /// Finish what `fly` began. Returns when to call again.
    pub fn tick(&mut self, now: Instant) -> Option<Instant> {
        let f = self.flight.as_mut()?;
        if now < f.until {
            return Some(f.until);
        }
        if f.landed {
            self.end_flight();
            self.commit();
            return None;
        }
        if self.wanted.is_empty() {
            (f.landed, f.until) = (true, now + TOGETHER + VANISH);
            let until = f.until;
            if let Some(t) = &self.tree {
                // All as one picture. Each on its own, they would show those below them through, although the windows do not.
                let _ = t.fade(1.0, 0.0, TOGETHER, VANISH).and_then(|a| unsafe { t.host.cast::<IDCompositionVisual3>()?.SetOpacity(&a) });
            }
            self.commit();
            return Some(until);
        }
        (f.landed, f.until) = (true, now + TOGETHER);
        let (list, radius) = (self.wanted.clone(), f.radius);
        self.put_down(&list, radius);
        self.flight.as_ref().map(|f| f.until)
    }
    /// Whether pictures are on their way to where nothing of them stays.
    pub fn leaving(&self) -> bool {
        self.flight.is_some() && self.wanted.is_empty()
    }
    fn end_flight(&mut self) {
        if let Some(t) = &self.tree {
            // What comes next is to be seen again.
            let _ = t.host.cast::<IDCompositionVisual3>().and_then(|h| unsafe { h.SetOpacity2(1.0) });
        }
        for (v, id) in self.flight.take().into_iter().flat_map(|f| f.pics) {
            unsafe {
                let _ = DwmUnregisterThumbnail(id);
                if let Some(t) = &self.tree {
                    let _ = t.host.RemoveVisual(&v);
                }
            }
        }
    }
    fn commit(&self) {
        if let Some(t) = &self.tree {
            let _ = unsafe { t.dev.Commit() };
        }
    }
    /// What is on show, and where.
    pub fn list(&self) -> &[(isize, Rect)] {
        &self.wanted
    }
    /// Whether any of these windows is on show.
    pub fn any(&self, list: &[(isize, Rect)]) -> bool {
        self.shown.iter().any(|p| list.iter().any(|l| l.0 == p.source))
    }
    pub fn clear(&mut self) {
        self.wanted.clear();
        if self.flight.is_some() {
            self.end_flight();
            self.commit();
        }
        if self.shown.is_empty() {
            if !self.healthy() {
                self.tree = None;
            }
            return;
        }
        for p in std::mem::take(&mut self.shown) {
            self.drop_pic(p);
        }
        if let Some(t) = &self.tree {
            if !t.valid() || unsafe { t.dev.Commit() }.is_err() {
                self.tree = None;
            }
        }
    }
    fn drop_pic(&self, p: Pic) {
        unsafe {
            let _ = DwmUnregisterThumbnail(p.id);
            if let (Some(v), Some(t)) = (p.page, &self.tree) {
                let _ = t.host.RemoveVisual(&v);
            }
        }
    }
    fn add(&mut self, src: isize, at: Rect, radius: f32, rounded: bool) -> Option<Pic> {
        let (win, only) = (self.win, self.part_of(src));
        let source = HWND(src as _);
        unsafe {
            let plain = DwmRegisterThumbnail(win, source).ok()?;
            let size = DwmQueryThumbnailSourceSize(plain).unwrap_or_default();
            if size.cx <= 0 || size.cy <= 0 {
                let _ = DwmUnregisterThumbnail(plain);
                return None;
            }
            let part = source_part(only.unwrap_or_else(|| seen_of(source, size)), (at.w, at.h));
            if let Some(t) = self.tree().filter(|_| rounded) {
                if let Some((v, id)) = picture(t, win, source, (at.w, at.h), only) {
                    if let Ok(page) = place(t, &v, at, radius) {
                        let _ = DwmUnregisterThumbnail(plain);
                        return Some(Pic { source: src, at, id, page: Some(page) });
                    }
                    let _ = DwmUnregisterThumbnail(id);
                }
            }
            let only = DWM_THUMBNAIL_PROPERTIES { dwFlags: DWM_TNP_RECTSOURCE, rcSource: part, ..Default::default() };
            let _ = DwmUpdateThumbnailProperties(plain, &only);
            let p = Pic { source: src, at, id: plain, page: None };
            p.put();
            Some(p)
        }
    }
}

/// How close to its place a picture is when the sharp one takes over, as a part of its way.
pub(crate) const ARRIVED: f32 = 0.0001;
/// How close it is when what lies below it may come out: no more than some pixels of that can be seen beside it.
const NEAR: f32 = 0.0015;
/// How large something is that appears or vanishes, for what it is in its place.
const SMALL: f32 = 0.9;

/// A number on its spring, as the compositor runs it: a curve for each short piece of the way.
fn sprung(t: &Tree, from: f32, to: f32, on: Spring) -> Result<IDCompositionAnimation> {
    let kick = (to - from) * on.omega * Motion::KICK;
    traced(t, on.settle(ARRIVED), to, |at| on.sample(from, kick, to, at))
}
/// The same for any way: where it is at a time and how fast, and where it ends.
pub(crate) fn traced(t: &Tree, end: f32, to: f32, way: impl Fn(f32) -> (f32, f32)) -> Result<IDCompositionAnimation> {
    const PIECE: f32 = 0.02;
    unsafe {
        let a = t.dev.CreateAnimation()?;
        for i in 0..(end / PIECE).ceil() as u32 {
            let at = i as f32 * PIECE;
            let [c, l, q, cube] = curve(way(at), way(at + PIECE), PIECE);
            a.AddCubic(at as f64, c, l, q, cube)?;
        }
        a.End(end as f64, to)?;
        Ok(a)
    }
}
/// The cubic that leaves one place at its speed and reaches the next at that one's, `h` seconds later.
fn curve((x0, v0): (f32, f32), (x1, v1): (f32, f32), h: f32) -> [f32; 4] {
    let mean = (x1 - x0) / h;
    [x0, v0, (3.0 * mean - 2.0 * v0 - v1) / h, (v0 + v1 - 2.0 * mean) / (h * h)]
}
/// Where a picture sets out and arrives, and how much of it is to be seen there. One that would change its shape on the way
/// appears in its place instead.
fn way(t: &Trip) -> Option<[(Rect, f32); 2]> {
    let small = |r: Rect| r.center(r.w * SMALL, r.h * SMALL);
    let alike = |a: Rect, b: Rect| ((a.w / a.h) / (b.w / b.h) - 1.0).abs() < 0.04;
    Some(match (t.from, t.to) {
        (Some(a), Some(b)) if alike(a, b) => [(a, 1.0), (b, 1.0)],
        (_, Some(b)) => [(small(b), 0.0), (b, 1.0)],
        (Some(a), None) => [(a, 1.0), (small(a), 0.0)],
        (None, None) => return None,
    })
}
/// Put a picture on its way, right below `above`.
fn send(t: &Tree, win: HWND, trip: &Trip, only: Option<Rect>, on: Spring, above: Option<&IDCompositionVisual2>) -> Option<(IDCompositionVisual2, isize)> {
    let [(a, seen), (b, sees)] = way(trip)?;
    let size = if a.w > b.w { (a.w, a.h) } else { (b.w, b.h) };
    let (v, id) = picture(t, win, HWND(trip.source as _), size, only)?;
    let make = || -> Result<IDCompositionVisual2> {
        unsafe {
            let run = |from: f32, to: f32| sprung(t, from, to, on);
            let (page, clip) = (t.dev.CreateVisual()?, t.dev.CreateRectangleClip()?);
            clip.SetRight2(size.0)?;
            clip.SetBottom2(size.1)?;
            // As round on the screen as it is to be, however small it is made.
            let round = run(trip.round.0 * size.0 / a.w, trip.round.1 * size.0 / b.w)?;
            clip.SetTopLeftRadiusX(&round)?;
            clip.SetTopLeftRadiusY(&round)?;
            clip.SetTopRightRadiusX(&round)?;
            clip.SetTopRightRadiusY(&round)?;
            clip.SetBottomLeftRadiusX(&round)?;
            clip.SetBottomLeftRadiusY(&round)?;
            clip.SetBottomRightRadiusX(&round)?;
            clip.SetBottomRightRadiusY(&round)?;
            let (large, there) = (t.dev.CreateScaleTransform()?, t.dev.CreateTranslateTransform()?);
            large.SetScaleX(&run(a.w / size.0, b.w / size.0)?)?;
            large.SetScaleY(&run(a.h / size.1, b.h / size.1)?)?;
            there.SetOffsetX(&run(a.x, b.x)?)?;
            there.SetOffsetY(&run(a.y, b.y)?)?;
            page.SetBorderMode(DCOMPOSITION_BORDER_MODE_SOFT)?;
            page.SetTransform(&t.dev.CreateTransformGroup(&[Some(large.cast()?), Some(there.cast()?)])?)?;
            page.SetClip(&clip)?;
            if seen != sees {
                page.cast::<IDCompositionVisual3>()?.SetOpacity(&run(seen, sees)?)?;
            }
            page.AddVisual(&v, false, None)?;
            let above = above.map(|v| v.cast::<IDCompositionVisual>()).transpose()?;
            t.host.AddVisual(&page, false, above.as_ref())?;
            Ok(page)
        }
    };
    make().inspect_err(|_| drop(unsafe { DwmUnregisterThumbnail(id) })).ok().map(|page| (page, id))
}

/// The picture of a window as something the compositor can cut and move, `to` that size. `only`: a part of it, in its pixels.
pub(crate) fn picture(t: &Tree, win: HWND, source: HWND, to: (f32, f32), only: Option<Rect>) -> Option<(IDCompositionVisual2, isize)> {
    const ENABLE_3D: u32 = 0x400_0000;
    let f = shared()?;
    unsafe {
        let plain = DwmRegisterThumbnail(win, source).ok()?;
        let size = DwmQueryThumbnailSourceSize(plain).unwrap_or_default();
        let _ = DwmUnregisterThumbnail(plain);
        if size.cx <= 0 || size.cy <= 0 {
            return None;
        }
        // Windows makes it small. Shrunk by the compositor, text loses whole rows of pixels.
        let p = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_VISIBLE | DWM_TNP_RECTDESTINATION | DWM_TNP_RECTSOURCE | DWM_TNP_OPACITY | ENABLE_3D,
            rcDestination: RECT { left: 0, top: 0, right: to.0 as i32, bottom: to.1 as i32 },
            rcSource: source_part(only.unwrap_or_else(|| seen_of(source, size)), to),
            opacity: 255,
            fVisible: true.into(),
            ..Default::default()
        };
        let (mut v, mut id) = (std::ptr::null_mut(), 0isize);
        if f(win, source, 2, &p, t.dev.as_raw(), &mut v, &mut id).is_err() || v.is_null() {
            return None;
        }
        match IUnknown::from_raw(v).cast() {
            Ok(v) => Some((v, id)),
            Err(_) => {
                let _ = DwmUnregisterThumbnail(id);
                None
            }
        }
    }
}
/// What can be seen of a window, in its own pixels. Windows gives the size of that, but counts from the corner of the whole
/// window, which has an invisible edge to be grabbed.
fn seen_of(source: HWND, size: SIZE) -> Rect {
    let (mut all, mut seen) = (RECT::default(), RECT::default());
    let mut edge = (0, 0);
    unsafe {
        if GetWindowRect(source, &mut all).is_ok() && DwmGetWindowAttribute(source, DWMWA_EXTENDED_FRAME_BOUNDS, &mut seen as *mut _ as _, size_of::<RECT>() as u32).is_ok() {
            edge = ((seen.left - all.left).max(0), (seen.top - all.top).max(0));
        }
        let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        if edge.0 > 0 && IsIconic(source).as_bool() && GetWindowPlacement(source, &mut p).is_ok() && p.flags.contains(WPF_RESTORETOMAXIMIZED) {
            // Its last picture is from when it was maximised, with this edge beyond the screen on all sides.
            let dpi = GetDpiForWindow(source);
            let wide = GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
            edge = (wide, wide);
        }
    }
    rect(edge.0 as f32, edge.1 as f32, size.cx as f32, size.cy as f32)
}
fn source_part(seen: Rect, to: (f32, f32)) -> RECT {
    let part = part((seen.w, seen.h), to).offset(seen.x, seen.y);
    RECT { left: part.x as i32, top: part.y as i32, right: part.right() as i32, bottom: part.bottom() as i32 }
}
/// The part of a window of that size that fills a place without a gap. The upper end of a tall one says the most.
fn part((w, h): (f32, f32), to: (f32, f32)) -> Rect {
    let k = (to.0 / w).max(to.1 / h);
    let (pw, ph) = ((to.0 / k).round().clamp(1.0, w), (to.1 / k).round().clamp(1.0, h));
    rect(((w - pw) / 2.0).floor(), 0.0, pw, ph)
}

impl Pic {
    fn moved(mut self, at: Rect) -> Pic {
        self.at = rect(at.x, at.y, self.at.w, self.at.h);
        self.put();
        self
    }
    fn put(&self) {
        let q = self.at;
        unsafe {
            let _ = match &self.page {
                Some(v) => v.SetTransform2(&Matrix3x2::translation(q.x, q.y)),
                None => {
                    let to = RECT { left: q.x as i32, top: q.y as i32, right: q.right() as i32, bottom: q.bottom() as i32 };
                    let p = DWM_THUMBNAIL_PROPERTIES { dwFlags: DWM_TNP_VISIBLE | DWM_TNP_RECTDESTINATION, rcDestination: to, fVisible: true.into(), ..Default::default() };
                    DwmUpdateThumbnailProperties(self.id, &p)
                }
            };
        }
    }
}

pub(crate) fn place(t: &Tree, v: &IDCompositionVisual2, at: Rect, radius: f32) -> Result<IDCompositionVisual2> {
    unsafe {
        let clip = t.dev.CreateRectangleClip()?;
        clip.SetRight2(at.w)?;
        clip.SetBottom2(at.h)?;
        clip.SetTopLeftRadiusX2(radius)?;
        clip.SetTopLeftRadiusY2(radius)?;
        clip.SetTopRightRadiusX2(radius)?;
        clip.SetTopRightRadiusY2(radius)?;
        clip.SetBottomLeftRadiusX2(radius)?;
        clip.SetBottomLeftRadiusY2(radius)?;
        clip.SetBottomRightRadiusX2(radius)?;
        clip.SetBottomRightRadiusY2(radius)?;
        let page = t.dev.CreateVisual()?;
        page.SetBorderMode(DCOMPOSITION_BORDER_MODE_SOFT)?;
        page.SetTransform2(&Matrix3x2::translation(at.x, at.y))?;
        page.SetClip(&clip)?;
        page.AddVisual(v, false, None)?;
        t.host.AddVisual(&page, false, None)?;
        Ok(page)
    }
}

impl Drop for Thumbs {
    fn drop(&mut self) {
        self.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commit_failure_rebuilds_once_then_falls_back_to_plain() {
        assert_eq!(after_commit(true, false), Recovery::Done);
        assert_eq!(after_commit(true, true), Recovery::Done);
        assert_eq!(after_commit(false, false), Recovery::Rebuild);
        assert_eq!(after_commit(false, true), Recovery::Plain);
    }

    #[test]
    fn a_flight_keeps_to_its_spring() {
        let (on, from, to) = (Spring::new(18.0, 0.85), 900.0, 100.0);
        let v = (to - from) * on.omega * Motion::KICK;
        for i in 0..20 {
            let at = i as f32 * 0.02;
            let [c, l, q, cube] = curve(on.sample(from, v, to, at), on.sample(from, v, to, at + 0.02), 0.02);
            let is = c + l * 0.01 + q * 0.01f32.powi(2) + cube * 0.01f32.powi(3);
            assert!((is - on.sample(from, v, to, at + 0.01).0).abs() < 0.2, "piece {i}");
        }
    }
    #[test]
    fn what_has_no_place_appears_in_its_own() {
        let (a, b) = (rect(0.0, 0.0, 1600.0, 1000.0), rect(50.0, 50.0, 320.0, 200.0));
        let is = |from, to| way(&Trip { source: 1, from, to, round: (8.0, 11.0) });
        assert_eq!(is(Some(a), Some(b)), Some([(a, 1.0), (b, 1.0)]));
        assert_eq!(is(None, Some(b)).unwrap().map(|w| w.1), [0.0, 1.0]);
        assert_eq!(is(Some(rect(0.0, 0.0, 300.0, 1000.0)), Some(b)).unwrap()[0].1, 0.0, "it would be bent");
        assert_eq!(is(Some(b), None).unwrap().map(|w| w.1), [1.0, 0.0]);
        assert_eq!(is(None, None), None);
    }
    #[test]
    fn a_picture_fills_its_place() {
        assert_eq!(part((1600.0, 1000.0), (320.0, 200.0)), rect(0.0, 0.0, 1600.0, 1000.0));
        assert_eq!(part((500.0, 2000.0), (100.0, 200.0)), rect(0.0, 0.0, 500.0, 1000.0));
        assert_eq!(part((3000.0, 500.0), (400.0, 200.0)), rect(1000.0, 0.0, 1000.0, 500.0));
        assert_eq!(part((100.0, 50.0), (400.0, 200.0)), rect(0.0, 0.0, 100.0, 50.0), "a small one grows");
    }
    #[test]
    fn settled_list_requires_a_healthy_device_and_matching_targets() {
        let a = [(1, rect(0.0, 0.0, 100.0, 60.0))];
        let b = [(2, rect(0.0, 0.0, 100.0, 60.0))];
        assert!(settled(true, &a, &a));
        assert!(!settled(false, &a, &a), "a lost device must rebuild even for the same list");
        assert!(!settled(true, &a, &b));
        assert!(!settled(true, &[], &a));
    }
}
