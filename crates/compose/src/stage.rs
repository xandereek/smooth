//! What the view of all windows stands on: the desktop without its windows, live. The glass over it is ours, as everywhere else.
use crate::thumbs::{picture, Tree, TOGETHER};
use smooth_shapes::Rect;
use std::time::Duration;
use windows::core::{Interface, Result};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::DirectComposition::IDCompositionVisual3;
use windows::Win32::Graphics::Dwm::*;

pub struct Stage {
    /// The window that shows the desktop. It lies right below ours, so that glass of ours has the desktop behind it.
    pub win: isize,
    pics: Vec<isize>,
    /// Only where its pictures belong to the compositor: then it can come and go softly.
    tree: Option<Tree>,
    leaves: bool,
}
/// How long it takes to come and to go. The pictures over it stay longer, so what they hide may change below them. They have no
/// shadow, and that of a window is to be seen beside them: it must not come all at once.
const COME: Duration = Duration::from_millis(40);
const GO: Duration = Duration::from_millis(120);
const _: () = assert!(COME.as_millis() < TOGETHER.as_millis());

impl Stage {
    /// `desktop`: the windows it is made of, from the bottom up, and the part of them that is on this screen.
    pub fn new(win: isize, desktop: &[isize], part: Rect) -> Stage {
        let tree = Tree::new(HWND(win as _));
        let soft = |t: &Tree| -> Option<Vec<isize>> {
            desktop
                .iter()
                .map(|d| {
                    let (v, id) = picture(t, HWND(win as _), HWND(*d as _), (part.w, part.h), Some(part))?;
                    unsafe { t.host.AddVisual(&v, false, None) }.ok().map(|_| id)
                })
                .collect()
        };
        match tree.and_then(|t| Some((soft(&t)?, t))) {
            Some((pics, t)) => Stage { win, pics, tree: Some(t), leaves: false },
            None => Stage { win, pics: desktop.iter().filter_map(|d| show(win, *d, part)).collect(), tree: None, leaves: false },
        }
    }
    /// Come out, also when it was about to go.
    pub fn enter(&mut self) {
        let from = if std::mem::take(&mut self.leaves) { 1.0 } else { 0.0 };
        let _ = self.fade(from, 1.0, COME);
    }
    /// Go. Returns how long that takes, and nothing once it was told before.
    pub fn leave(&mut self) -> Option<Duration> {
        let first = !std::mem::replace(&mut self.leaves, true);
        first.then(|| self.fade(1.0, 0.0, GO).ok()).flatten()
    }
    fn fade(&self, from: f32, to: f32, time: Duration) -> Result<Duration> {
        let Some(t) = &self.tree else { return Ok(Duration::ZERO) };
        unsafe {
            t.host.cast::<IDCompositionVisual3>()?.SetOpacity(&t.fade(from, to, Duration::ZERO, time)?)?;
            t.dev.Commit()?;
        }
        Ok(time)
    }
}
impl Drop for Stage {
    fn drop(&mut self) {
        for p in &self.pics {
            let _ = unsafe { DwmUnregisterThumbnail(*p) };
        }
    }
}

/// Fill a window with that part of another one.
fn show(win: isize, source: isize, part: Rect) -> Option<isize> {
    let edges = |x: f32, y: f32| RECT { left: x as i32, top: y as i32, right: (x + part.w) as i32, bottom: (y + part.h) as i32 };
    let p = DWM_THUMBNAIL_PROPERTIES {
        dwFlags: DWM_TNP_VISIBLE | DWM_TNP_RECTDESTINATION | DWM_TNP_RECTSOURCE,
        rcDestination: edges(0.0, 0.0),
        rcSource: edges(part.x, part.y),
        fVisible: true.into(),
        ..Default::default()
    };
    unsafe {
        let id = DwmRegisterThumbnail(HWND(win as _), HWND(source as _)).ok()?;
        let _ = DwmUpdateThumbnailProperties(id, &p);
        Some(id)
    }
}
