//! A covered window gets in front of the others as a card does: it comes out from under them, turns around and goes over them
//! into its place, while they give way a little. All of it are live pictures on a window of its own, which lies over the real
//! ones. Those are in their new order below it from the beginning.
use crate::thumbs::{picture, place, traced, Tree};
use smooth_motion::{Motion, Spring};
use smooth_shapes::{rect, Rect};
use std::time::{Duration, Instant};
use windows::core::{Interface, Result};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dwm::{DwmFlush, DwmUnregisterThumbnail};

/// One of the windows, from front to back, in pixels of the screen.
#[derive(Clone, Copy, Debug)]
pub struct Card {
    pub source: isize,
    pub at: Rect,
    pub round: f32,
    pub role: Role,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Role {
    /// It comes to the front.
    Chosen,
    /// It lies above that and gives way.
    Above,
    /// It stays where it is: what always lies above all others, and what is below.
    Stays,
}
/// The way of the chosen one.
#[derive(Clone, Copy, Debug)]
pub struct Path {
    /// How far to the side.
    pub by: f32,
    /// It is there already, and only comes in from there.
    pub comes: bool,
    /// The chosen window stays in place (e.g. a game already visible in the background) while what covers it recedes cleanly.
    pub reveal: bool,
    /// How far the others give way, in pixels.
    pub give: f32,
    /// Of the screen.
    pub scale: f32,
    /// Out, and back.
    pub springs: (Spring, Spring),
}

/// How much larger the chosen one gets on its way, and how much smaller the others.
const LIFT: f32 = 0.018;
const SINK: f32 = 0.014;
/// What comes in from the side pushes what it is going to cover ahead of it, so much slower.
const PUSH: f32 = 0.24;
/// How far the shadow of a window reaches, at 100 %. The real ones would stay behind.
const SHADE: f32 = 36.0;
/// How long it takes until the real windows are all there is.
const VANISH: Duration = Duration::from_millis(60);

/// From 0 towards 1 on one spring until `turn`, and from there back to 0 on the other, without a stop. Where it is after that
/// time and how fast it goes.
fn swing((a, b): (Spring, Spring), turn: f32, t: f32) -> (f32, f32) {
    let out = |t: f32| a.sample(0.0, a.omega * Motion::KICK, 1.0, t);
    if t < turn {
        return out(t);
    }
    let (x, v) = out(turn);
    b.sample(x, v, 0.0, t - turn)
}
fn around(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    rect(x, y, a.right().max(b.right()) - x, a.bottom().max(b.bottom()) - y)
}
fn common(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    rect(x, y, a.right().min(b.right()) - x, a.bottom().min(b.bottom()) - y)
}
fn lies_in(a: Rect, b: Rect) -> bool {
    a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
}
fn covers(a: Rect, b: Rect) -> bool {
    a.x <= b.x + 1.0 && a.y <= b.y + 1.0 && a.right() >= b.right() - 1.0 && a.bottom() >= b.bottom() - 1.0
}
/// When it is nearly out.
fn turning(a: Spring) -> f32 {
    (1..500).map(|i| i as f32 * 0.001).find(|t| a.sample(0.0, a.omega * Motion::KICK, 1.0, *t).0 >= OUT).unwrap_or(0.5)
}
/// How close to rest a shuffled card is when the real windows take over.
const SETTLED: f32 = 0.0006;
/// The spring is aimed a little beyond the place where nothing lies on it any more, or the last bit would take too long.
const OUT: f32 = 0.93;

/// How close to rest a sliding covering window is when it has cleared the screen edge.
const SLIDE_SETTLED: f32 = 0.002;

/// Progress 0 -> 1 along a critically damped spring with immediate kick, matching `Shuffle`'s card-slide feel.
fn slide_out(s: Spring, t: f32) -> (f32, f32) {
    let (x, v) = s.sample(0.0, s.omega * Motion::KICK, 1.0, t);
    (x.clamp(0.0, 1.0), v)
}

pub struct Shuffle {
    /// The window it is on.
    pub win: isize,
    tree: Tree,
    pics: Vec<isize>,
    until: Instant,
    leaves: bool,
}
impl Shuffle {
    /// `desktop`: the windows it is made of, from the bottom up, and the part of them that is on this screen.
    pub fn new(win: isize, (desktop, screen): (&[isize], Rect), cards: &[Card], path: Path) -> Option<Shuffle> {
        let tree = Tree::new(HWND(win as _))?;
        let (a, b) = path.springs;
        if path.reveal {
            let first = cards.iter().position(|c| c.role == Role::Chosen)?;
            let chosen_at = cards[first].at;
            let covering: Vec<&Card> = cards[..first].iter().rev().filter(|c| c.role == Role::Above && lies_in(c.at, chosen_at)).collect();
            if covering.is_empty() {
                return None;
            }
            let ease_spring = Spring::new(b.omega, 1.0);
            let end = ease_spring.settle(SLIDE_SETTLED);
            let mut s = Shuffle { win, tree, pics: vec![], until: Instant::now(), leaves: true };
            let ease = |t: f32| slide_out(ease_spring, t);
            let pad = SHADE * path.scale;
            for c in covering {
                // Keep the live game untouched underneath; slide covering window(s) off the side on the same card-shuffle spring.
                let (left, right) = (-c.at.right() - pad, screen.w - c.at.x + pad);
                let by = if (left.abs() - right.abs()).abs() > screen.w * 0.1 {
                    if left.abs() < right.abs() {
                        left
                    } else {
                        right
                    }
                } else if path.by > 0.0 {
                    left
                } else {
                    right
                };
                s.lay_slide(c, end, by, -SINK, &ease)?;
            }
            unsafe { s.tree.dev.Commit() }.ok()?;
            s.until = Instant::now() + Duration::from_secs_f32(end);
            return Some(s);
        }
        let turn = if path.comes { 0.0 } else { turning(a) };
        let end = turn + b.settle(SETTLED);
        let mut s = Shuffle { win, tree, pics: vec![], until: Instant::now(), leaves: false };
        // Where the real ones would be seen twice there is the desktop.
        let moved = cards.iter().filter(|c| c.role != Role::Stays).map(|c| c.at.inset(-SHADE * path.scale, -SHADE * path.scale)).reduce(around)?;
        let moved = common(moved, rect(0.0, 0.0, screen.w, screen.h));
        for d in desktop {
            let (v, id) = picture(&s.tree, HWND(win as _), HWND(*d as _), (moved.w, moved.h), Some(moved.offset(screen.x, screen.y)))?;
            s.pics.push(id);
            place(&s.tree, &v, moved, 0.0).ok()?;
        }
        let first = cards.iter().position(|c| c.role == Role::Chosen)?;
        let over = |t: f32| swing(path.springs, turn, t);
        let chosen = |t: f32| if path.comes { b.sample(1.0, -b.omega * Motion::KICK, 0.0, t) } else { over(t) };
        let by = if path.comes { path.by } else { path.by / OUT };
        let away = -path.give * path.by.signum();
        // From back to front; the chosen one is there twice, below the others until it turns around, and above them after that.
        for (i, c) in cards.iter().enumerate().rev() {
            match c.role {
                Role::Chosen if !path.comes => s.lay(c, end, by, LIFT, &chosen, Some((turn, false)))?,
                // Only who is in the way moves. Under one that comes in it goes on, and is covered before it would have to be back.
                Role::Above if path.comes && covers(cards[first].at, c.at) => s.lay(c, end, -by * PUSH, 0.0, &|t| (1.0 - chosen(t).0, -chosen(t).1), None)?,
                Role::Above if !path.comes && lies_in(c.at, cards[first].at) => s.lay(c, end, away, -SINK, &over, None)?,
                Role::Above => s.lay(c, end, 0.0, 0.0, &over, None)?,
                Role::Stays if i > first && lies_in(c.at, moved) => s.lay(c, end, 0.0, 0.0, &over, None)?,
                _ => {}
            }
        }
        s.lay(&cards[first], end, by, if path.comes { 0.0 } else { LIFT }, &chosen, (!path.comes).then_some((turn, true)))?;
        for c in cards[..first].iter().rev().filter(|c| c.role == Role::Stays) {
            s.lay(c, end, 0.0, 0.0, &over, None)?;
        }
        unsafe { s.tree.dev.Commit() }.ok()?;
        s.until = Instant::now() + Duration::from_secs_f32(end);
        Some(s)
    }
    /// Put one on top of those that are there. It goes as `way` says, `by` so much to the side and so much larger where that is 1.
    /// `half`: when it turns around, and whether it is there before that or after.
    fn lay(&mut self, c: &Card, end: f32, by: f32, more: f32, way: &dyn Fn(f32) -> (f32, f32), half: Option<(f32, bool)>) -> Option<()> {
        let (v, id) = picture(&self.tree, HWND(self.win as _), HWND(c.source as _), (c.at.w, c.at.h), None)?;
        self.pics.push(id);
        let page = place(&self.tree, &v, c.at, c.round).ok()?;
        let t = &self.tree;
        let go = || -> Result<()> {
            unsafe {
                if by != 0.0 || more != 0.0 {
                    let run = |rest: f32, far: f32| {
                        traced(t, end, rest, |at| {
                            let (x, v) = way(at);
                            (rest + far * x, far * v)
                        })
                    };
                    let (large, there) = (t.dev.CreateScaleTransform()?, t.dev.CreateTranslateTransform()?);
                    large.SetCenterX2(c.at.w / 2.0)?;
                    large.SetCenterY2(c.at.h / 2.0)?;
                    let size = run(1.0, more)?;
                    large.SetScaleX(&size)?;
                    large.SetScaleY(&size)?;
                    there.SetOffsetX(&run(c.at.x, by)?)?;
                    there.SetOffsetY2(c.at.y)?;
                    page.SetTransform(&t.dev.CreateTransformGroup(&[Some(large.cast()?), Some(there.cast()?)])?)?;
                }
                if let Some((turn, after)) = half {
                    let a = t.dev.CreateAnimation()?;
                    a.AddCubic(0.0, !after as u8 as f32, 0.0, 0.0, 0.0)?;
                    a.AddCubic(turn as f64, after as u8 as f32, 0.0, 0.0, 0.0)?;
                    a.End(end as f64, after as u8 as f32)?;
                    page.cast::<IDCompositionVisual3>()?.SetOpacity(&a)?;
                }
                Ok(())
            }
        };
        go().ok()
    }
    /// Slide a covering window smoothly off to the side over the stationary live window underneath.
    fn lay_slide(&mut self, c: &Card, end: f32, by: f32, more: f32, way: &dyn Fn(f32) -> (f32, f32)) -> Option<()> {
        let (v, id) = picture(&self.tree, HWND(self.win as _), HWND(c.source as _), (c.at.w, c.at.h), None)?;
        self.pics.push(id);
        let page = place(&self.tree, &v, c.at, c.round).ok()?;
        let t = &self.tree;
        let go = || -> Result<()> {
            unsafe {
                let run = |start: f32, delta: f32| {
                    traced(t, end, start + delta, |at| {
                        let (x, v) = way(at);
                        (start + delta * x, delta * v)
                    })
                };
                let (large, there) = (t.dev.CreateScaleTransform()?, t.dev.CreateTranslateTransform()?);
                large.SetCenterX2(c.at.w / 2.0)?;
                large.SetCenterY2(c.at.h / 2.0)?;
                let size = run(1.0, more)?;
                large.SetScaleX(&size)?;
                large.SetScaleY(&size)?;
                there.SetOffsetX(&run(c.at.x, by)?)?;
                there.SetOffsetY2(c.at.y)?;
                page.SetTransform(&t.dev.CreateTransformGroup(&[Some(large.cast()?), Some(there.cast()?)])?)?;
                Ok(())
            }
        };
        go().ok()
    }
    /// Wait until it can be seen, if its window is.
    pub fn there(&self) {
        unsafe {
            let _ = self.tree.dev.WaitForCommitCompletion();
            let _ = DwmFlush();
        }
    }
    /// When to call again. Nothing once it is over.
    pub fn tick(&mut self, now: Instant) -> Option<Instant> {
        if now < self.until {
            return Some(self.until);
        }
        if std::mem::replace(&mut self.leaves, true) {
            return None;
        }
        // All as one picture, or those below would show through the others.
        let fade = self.tree.fade(1.0, 0.0, Duration::ZERO, VANISH);
        fade.and_then(|a| unsafe {
            self.tree.host.cast::<IDCompositionVisual3>()?.SetOpacity(&a)?;
            self.tree.dev.Commit()
        })
        .ok()?;
        self.until = now + VANISH;
        Some(self.until)
    }
}
impl Drop for Shuffle {
    fn drop(&mut self) {
        for p in &self.pics {
            let _ = unsafe { DwmUnregisterThumbnail(*p) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_out_when_it_turns_around_and_goes_on_without_a_jump() {
        let springs = Motion::default().shuffle().unwrap();
        let turn = turning(springs.0);
        assert!(turn < 0.2, "{turn}");
        assert!(swing(springs, turn, turn).0 >= OUT);
        let (a, b) = (swing(springs, turn, turn - 0.00005), swing(springs, turn, turn + 0.00005));
        assert!((a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.3, "{a:?} {b:?}");
        assert!(swing(springs, turn, 0.4).0.abs() < 0.05);
        let end = turn + springs.1.settle(SETTLED);
        assert!(swing(springs, turn, end).0.abs() < 0.002 && end < 0.33, "nobody waits for it: {end}");
    }

    #[test]
    fn slide_out_starts_at_zero_and_clears_the_screen_quickly() {
        let (_, b) = Motion::default().shuffle().unwrap();
        let s = Spring::new(b.omega, 1.0);
        let end = s.settle(SLIDE_SETTLED);
        assert_eq!(slide_out(s, 0.0).0, 0.0);
        assert!(slide_out(s, end * 0.35).0 > 0.45);
        assert!(slide_out(s, end).0 > 0.99 && end < 0.25);
    }
}
