//! What is on two pages flies from its place on the one to that on the other while the glass turns from the first into the second:
//! the icons on the bar into Start, the song in the pill into the player, and back. On the page they fly to, and on the one they leave, their place is
//! empty until they have landed.
use crate::state::{IconRef, What};
use crate::surface::{px, Cx, Page, Poke};
use crate::ui::{draw_sprite, g, Drawn, Look, Moving, Ui};
use crate::views::bar::START;
use smooth_compose::glass::{fade, go_at, put};
use smooth_compose::parts::{Flier, Rise};
use smooth_compose::Glass;
use smooth_core::{rect, Rect};
use smooth_motion::{Motion, Spring};
use std::cell::Cell;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use windows::core::*;

/// Where one of these pictures is.
#[derive(Clone)]
pub struct Perch {
    /// The app it stands for, or what of the song.
    key: String,
    /// On the page, where it is seen: a square, see `Flier`.
    r: Rect,
    pub at: Spot,
}
#[derive(Clone, PartialEq)]
pub enum Spot {
    /// A layer of its own.
    Sprite(Rect, Drawn),
    /// Painted there on the page, or in its list.
    Painted { list: bool, icon: (Rect, IconRef) },
    /// A part of the song.
    Reel(&'static str, Rect, Look),
}
impl Perch {
    /// The mark of Start becomes the sign in front of its field.
    fn painted(list: bool, r: Rect, icon: (Rect, IconRef)) -> Option<Perch> {
        let key = match &icon.1 {
            IconRef::App(id) => id.clone(),
            IconRef::Glyph(g::SEARCH) => START.into(),
            _ => return None,
        };
        Some(Perch { key, r, at: Spot::Painted { list, icon } })
    }
    fn reel(m: &Moving, rtl: bool) -> Option<Perch> {
        let r = match &m.look {
            Look::Cover { playing, .. } => {
                let n = if *playing { 1.0 } else { Look::RESTING };
                m.r.center(m.r.w * n, m.r.h * n)
            }
            // As high as its letters, where it begins.
            Look::Line { style, .. } => rect(if rtl { m.r.right() - style.size } else { m.r.x }, m.r.cy() - style.size / 2.0, style.size, style.size),
            // The key around it is not seen.
            Look::Sign { size, .. } => m.r.center(*size, *size),
        };
        Some(Perch { key: m.key.into(), r, at: Spot::Reel(m.key, m.r, m.look.clone()) })
    }
    /// How long it takes until it looks as it does here. An app looks the same everywhere.
    fn turns(&self, cx: &Cx) -> Duration {
        if self.key == START || matches!(self.at, Spot::Reel(..)) {
            cx.motion.content_in()
        } else {
            Duration::ZERO
        }
    }
    fn dress(&self, cx: &Cx, f: &mut Flier) -> Result<()> {
        let k = cx.scale;
        let r = px(self.r, k);
        let whole = match &self.at {
            Spot::Reel(_, all, Look::Line { .. } | Look::Sign { .. }) => px(*all, k).offset(-r.x, -r.y),
            _ => rect(0.0, 0.0, r.w, r.h),
        };
        f.wear(cx.gfx, r.w, whole, k, self.turns(cx), |p| match &self.at {
            Spot::Sprite(_, d) => draw_sprite(p, &cx.st.pal, d, p.area()),
            Spot::Painted { icon: (_, IconRef::Glyph(gl)), .. } => p.icon(*gl, p.area(), Ui::FIELD_SIGN, cx.st.pal.dim),
            Spot::Painted { icon, .. } => {
                let a = p.area();
                Ui::new(p, cx.st, cx.ctx).picture(&icon.1, a)
            }
            Spot::Reel(_, _, look) => {
                p.mirror(cx.st.rtl);
                look.draw(p, p.area())
            }
        })
    }
}

/// One of them on its way to a place on the page that has it.
pub struct Flying {
    flier: Flier,
    to: Perch,
    /// The place of that, see `seat`.
    end: Rect,
    /// When, unless it is on its way back.
    lands: Option<Instant>,
    /// What has happened to it meanwhile.
    then: Cell<Option<Poke>>,
}
pub type Flock = HashMap<String, Flying>;

/// Those next to each other are painted again in one go.
fn rows(places: impl Iterator<Item = Rect>) -> Vec<Rect> {
    let mut out: Vec<Rect> = vec![];
    for r in places {
        match out.iter_mut().find(|o| o.y == r.y && o.h == r.h) {
            Some(o) => *o = rect(o.x.min(r.x), o.y, o.right().max(r.right()) - o.x.min(r.x), o.h),
            None => out.push(r),
        }
    }
    out
}
/// A place on a page as seen from the point that stays while the glass grows, in pixels.
fn seat(r: Rect, page: Rect, glass: &Glass, scale: f32) -> Rect {
    let (ax, ay) = glass.anchor();
    px(r, scale).offset(-page.w * ax, -page.h * ay)
}
/// The same place on a page that is so many times as large.
fn shrunk(r: Rect, k: f32) -> Rect {
    rect(r.x * k, r.y * k, r.w * k, r.h * k)
}
/// How loud it is and how far the song is: lines that are on both pages.
pub const LINES: [&str; 2] = ["loud", "progress"];
/// How long until nobody sees it move any more.
fn way(on: Spring) -> Duration {
    Duration::from_secs_f32(on.settle(0.0008))
}

impl Page {
    /// The pictures on it that may be on another page too, each of them once: the first that can be seen. `lens`: as large as
    /// they are under the pointer.
    fn perches(&self, cx: &Cx, lens: bool) -> Vec<Perch> {
        let (k, bar) = (cx.scale, &cx.st.cfg.bar);
        let mut out: Vec<Perch> = vec![];
        for s in self.out.sprites.iter().filter(|s| s.magnify) {
            let mut r = s.r;
            if lens && bar.magnify && !cx.motion.reduced {
                let n = cx.lens.grown(bar.edge.turn(r.center_point()).0 * k, 92.0 * k, bar.grows());
                // It stands on the edge of the screen.
                let (ax, ay) = bar.edge.anchor();
                r = rect(r.x - r.w * (n - 1.0) * ax, r.y - r.h * (n - 1.0) * ay, r.w * n, r.h * n);
            }
            out.push(Perch { key: s.key.clone(), r, at: Spot::Sprite(s.r, s.draw.clone()) });
        }
        let list = self.list_icons();
        let here = self.out.spots.iter().filter_map(|s| s.icon.clone()).map(|i| (i.0, false, i));
        for (r, list, icon) in list.into_iter().map(|(r, i)| (r, true, i)).chain(here) {
            out.extend(Perch::painted(list, r, icon).filter(|n| out.iter().all(|p| p.key != n.key)).into_iter().collect::<Vec<_>>());
        }
        out.extend(self.out.moving.iter().filter_map(|m| Perch::reel(m, cx.st.rtl)));
        out
    }

    /// Everything that was on the page before as well comes from its place there, or from wherever it is on its way. `was`: what
    /// that page shows, if it can still be painted.
    pub fn fly_from(&mut self, cx: &Cx, w: &What, old: &mut Page, was: Option<&What>, glass: &Glass, on: Option<Spring>) -> Result<()> {
        let Some(on) = on.filter(|_| !cx.motion.reduced) else {
            return std::mem::take(&mut old.flock).into_values().try_for_each(|f| self.stray(cx, f));
        };
        if let Some(was) = was.filter(|_| old.scrolled()) {
            // They went along with a list that stays behind.
            old.land(cx, was, None)?;
        }
        self.stretch(cx, old, glass, on, true)?;
        old.stretch(cx, self, glass, on, false)?;
        let there = was.map_or(vec![], |_| old.perches(cx, true));
        let here: Vec<Perch> = self.perches(cx, false).into_iter().filter(|p| old.flock.contains_key(&p.key) || there.iter().any(|t| t.key == p.key)).collect();
        glass.lead(self.scroller())?;
        let mut left = vec![];
        for to in here {
            let end = seat(to.r, self.size, glass, cx.scale);
            let (mut flier, from) = match old.flock.remove(&to.key) {
                Some(f) => (f.flier, None),
                None => {
                    let Some(mut from) = there.iter().find(|t| t.key == to.key).cloned() else { continue };
                    left.push(from.clone());
                    if let Spot::Painted { icon, .. } = &from.at {
                        // Under the pointer it has come up from its place, and sets out from there.
                        if old.lower(icon)? {
                            let more = from.r.w * Rise::MORE / 2.0;
                            from.r = from.r.inset(-more, -more);
                        }
                    }
                    let mut f = Flier::new(cx.gfx, &glass.flock, end.w)?;
                    from.dress(cx, &mut f)?;
                    (f, Some(seat(from.r, old.size, glass, cx.scale)))
                }
            };
            to.dress(cx, &mut flier)?;
            flier.go(from, end, Some(on))?;
            self.flock.insert(to.key.clone(), Flying { flier, to, end, lands: Some(Instant::now() + way(on)), then: Cell::new(None) });
        }
        // The others have no place here.
        for f in old.flock.drain().map(|f| f.1) {
            self.stray(cx, f)?;
        }
        if let Some(was) = was {
            old.empty(cx, was, &left)?;
        }
        let here: Vec<Perch> = self.flock.values().map(|f| f.to.clone()).collect();
        self.empty(cx, w, &here)
    }
    /// The lines of the song come from where the other page has them, or go there. Only the page that is larger has them on a layer.
    fn stretch(&self, cx: &Cx, other: &Page, glass: &Glass, on: Spring, comes: bool) -> Result<()> {
        for key in LINES {
            let (Some((here, Some((room, glider)))), Some((there, _))) = (self.line(key), other.line(key)) else { continue };
            let (room, here, there) = (px(*room, cx.scale), seat(here, self.size, glass, cx.scale), seat(there, other.size, glass, cx.scale));
            // Its left end is not that of the layer. It is about as thick on both pages.
            let (wide, corner) = (there.w / here.w.max(1.0), -self.size.w * glass.anchor().0);
            let inside = here.x - corner - room.x;
            let corner = (there.x - corner - inside * wide, there.y - here.y + room.y);
            for (name, home, away) in [(h!("Offset.X"), room.x, corner.0), (h!("Offset.Y"), room.y, corner.1), (h!("Scale.X"), 1.0, wide)] {
                let (from, to) = if comes { (Some(away), home) } else { (None, away) };
                go_at(&glider.visual, name, from, to, Some(on), Duration::ZERO, from.map(|f| (to - f) * on.omega * Motion::KICK))?;
            }
        }
        Ok(())
    }
    /// The glass swells out of something `small`, and the page with it. Its apps go along with their names, and come up one
    /// after the other: the further they have to go, the later. `again`: the glass has turned around, and what was in it is still there.
    pub fn rise(&mut self, cx: &Cx, w: &What, glass: &Glass, small: Rect, again: bool) -> Result<()> {
        let Some(on) = cx.motion.panel() else { return Ok(()) };
        for f in self.flock.values_mut() {
            // They had been on their way back.
            f.flier.go(None, f.end, Some(on))?;
            f.flier.fade_in(cx.motion.content_in())?;
            f.lands = Some(Instant::now() + way(on));
        }
        if again || self.scrolled() {
            return Ok(());
        }
        glass.lead(self.scroller())?;
        let up: Vec<Perch> = self.perches(cx, false).into_iter().filter(|p| matches!(p.at, Spot::Painted { icon: (_, IconRef::App(_)), .. })).collect();
        for to in &up {
            let end = seat(to.r, self.size, glass, cx.scale);
            let after = cx.motion.wave(end.cx().hypot(end.cy()) / cx.scale);
            let mut flier = Flier::new(cx.gfx, &glass.flock, end.w)?;
            to.dress(cx, &mut flier)?;
            flier.go(Some(shrunk(end, small.w / self.size.w)), end, Some(on))?;
            flier.swell(cx.motion.follow(), cx.motion.content_in(), after)?;
            self.flock.insert(to.key.clone(), Flying { flier, to: to.clone(), end, lands: Some(Instant::now() + after + way(on)), then: Cell::new(None) });
        }
        self.empty(cx, w, &up)
    }
    /// The glass goes back into that before all of them have arrived.
    pub fn fall(&mut self, cx: &Cx, small: Rect) -> Result<()> {
        self.flock.values_mut().try_for_each(|f| {
            f.lands = None;
            f.flier.go(None, shrunk(f.end, small.w / self.size.w), cx.motion.retreat())?;
            f.flier.fade_out(cx.motion.content_in())
        })
    }
    fn stray(&mut self, cx: &Cx, f: Flying) -> Result<()> {
        let time = cx.motion.content_out();
        f.flier.fade_out(time)?;
        self.strays.push((f.flier, Instant::now() + time));
        Ok(())
    }
    /// The page has been painted again, and some of them may belong elsewhere now.
    pub fn redirect(&mut self, cx: &Cx, w: &What, glass: &Glass) -> Result<()> {
        if self.flock.is_empty() {
            return Ok(());
        }
        let (here, mut moved, mut free) = (self.perches(cx, false), vec![], vec![]);
        for (key, mut f) in std::mem::take(&mut self.flock) {
            match here.iter().find(|p| p.key == key) {
                Some(p) if p.at == f.to.at && seat(p.r, self.size, glass, cx.scale) == f.end => {
                    // A list that was made anew knows nothing of them.
                    if matches!(&p.at, Spot::Painted { list, icon } if !self.away(*list).contains(icon)) {
                        moved.push(p.clone());
                    }
                    drop(self.flock.insert(key, f))
                }
                Some(p) => {
                    let on = cx.motion.follow();
                    f.end = seat(p.r, self.size, glass, cx.scale);
                    p.dress(cx, &mut f.flier)?;
                    f.flier.go(None, f.end, on)?;
                    f.lands = f.lands.max(Some(Instant::now() + on.map_or(Duration::ZERO, way)));
                    free.push(std::mem::replace(&mut f.to, p.clone()));
                    moved.push(p.clone());
                    self.flock.insert(key, f);
                }
                None => {
                    free.push(f.to.clone());
                    self.stray(cx, f)?;
                }
            }
        }
        self.fill(cx, w, &free)?;
        self.empty(cx, w, &moved)
    }
    /// Those that have arrived become part of the page; all of them if no time is told. Whether there were any.
    pub fn land(&mut self, cx: &Cx, w: &What, now: Option<Instant>) -> Result<bool> {
        let down: Vec<String> = self.flock.iter().filter(|(_, f)| now.is_none_or(|t| f.lands.is_some_and(|l| l <= t))).map(|f| f.0.clone()).collect();
        let down: Vec<Flying> = down.iter().filter_map(|k| self.flock.remove(k)).collect();
        self.fill(cx, w, &down.iter().map(|f| f.to.clone()).collect::<Vec<_>>())?;
        let any = !down.is_empty();
        for f in down {
            if let Some(p) = f.then.take() {
                self.poke(cx, &f.to.key, p)?;
            }
            // One that runs by begins otherwise than the one that came.
            if matches!(f.to.at, Spot::Reel(_, _, Look::Line { runs: true, .. })) {
                self.stray(cx, f)?;
            }
        }
        Ok(any)
    }
    /// When the next one lands.
    pub fn landing(&self) -> Option<Instant> {
        self.flock.values().filter_map(|f| f.lands).min()
    }
    /// It hops once it is there.
    pub fn later(&self, key: &str, p: Poke) -> bool {
        self.flock.get(key).map(|f| f.then.set(Some(p))).is_some()
    }

    /// Nothing is to be seen at these places.
    fn empty(&mut self, cx: &Cx, w: &What, at: &[Perch]) -> Result<()> {
        for p in at {
            match &p.at {
                Spot::Sprite(..) => self.holder(&p.key).map_or(Ok(()), |h| put(h, h!("Opacity"), 0.0))?,
                Spot::Reel(key, ..) => self.reel(key).map_or(Ok(()), |v| put(v, h!("Opacity"), 0.0))?,
                Spot::Painted { list, icon } => self.away(*list).push(icon.clone()),
            }
        }
        self.renew(cx, w, at)
    }
    /// They are there again.
    fn fill(&mut self, cx: &Cx, w: &What, at: &[Perch]) -> Result<()> {
        for p in at {
            match &p.at {
                Spot::Sprite(..) => {
                    self.holder(&p.key).map_or(Ok(()), |h| put(h, h!("Opacity"), 1.0))?;
                    // What it has to say comes after it.
                    self.badge(&p.key).map_or(Ok(()), |b| fade(b, Some(0.0), 1.0, cx.motion.content_in(), Duration::ZERO))?;
                }
                Spot::Reel(key, _, look) => {
                    let time = if matches!(look, Look::Line { runs: true, .. }) { cx.motion.content_out() } else { Duration::ZERO };
                    self.reel(key).map_or(Ok(()), |v| fade(v, None, 1.0, time, Duration::ZERO))?
                }
                Spot::Painted { list, icon } => self.away(*list).retain(|a| a != icon),
            }
        }
        self.renew(cx, w, at)
    }
    fn renew(&mut self, cx: &Cx, w: &What, at: &[Perch]) -> Result<()> {
        for inside in [false, true] {
            let places = at.iter().filter_map(|p| match &p.at {
                Spot::Painted { list, icon } if *list == inside => Some(icon.0),
                _ => None,
            });
            for r in rows(places) {
                self.touch_up(cx, w, r, inside)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_in_a_row_are_painted_together() {
        let at = |x: f32, y: f32| rect(x, y, 40.0, 40.0);
        assert_eq!(rows([at(100.0, 0.0), at(0.0, 0.0), at(0.0, 92.0), at(50.0, 0.0)].into_iter()), [rect(0.0, 0.0, 140.0, 40.0), at(0.0, 92.0)]);
        assert!(rows([].into_iter()).is_empty());
    }
    #[test]
    fn nobody_sees_the_last_bit_of_the_way() {
        for speed in [smooth_motion::Speed::Relaxed, smooth_motion::Speed::Normal, smooth_motion::Speed::Snappy] {
            let m = smooth_motion::Motion { speed, ..Default::default() };
            for s in [m.panel(), m.retreat(), m.follow()].into_iter().flatten() {
                let from = 800.0;
                let (at, _) = s.sample(from, -from * s.omega * smooth_motion::Motion::KICK, 0.0, way(s).as_secs_f32());
                assert!(at.abs() < 2.0, "{at} pixels off with {s:?}");
                assert!(way(s) < Duration::from_millis(700));
            }
        }
    }
}
