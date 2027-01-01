//! A piece of glass together with what is in it. Painting happens only here; everything that
//! moves is handed to the compositor.
use crate::flight::{Flock, LINES};
use crate::state::{Act, Field, IconRef, Quick, Slide, State, What};
use crate::ui::{draw_sprite, Ctx, Drawn, Glide, Grows, Look, Moving, Out, Spot, Sprite, Ui};
use crate::views;
use smooth_compose::glass::{fade, fade_late, go, put, scale, zoom};
use smooth_compose::parts::{glide, soft_edges, soft_end, Arc, Caret, Door, Flier, Frame, Glider, Lens, Low, Marquee, Plate, Reel, Rise, Scroll, Shown, Skips, Turn, Verse, Wave};
use smooth_compose::play;
use smooth_compose::reading::reads_rtl;
use smooth_compose::{Gfx, Glass, GlassStyle, Layer, Mouth, Painter, Shape};
use smooth_core::color::Color;
use smooth_core::config::Edge;
use smooth_core::date::Date;
use smooth_core::start::{Target, Tile, Zone};
use smooth_core::swipe;
use smooth_core::{rect, Rect};
use smooth_motion::{Motion, Spring};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

/// What painting needs to know.
pub struct Cx<'a> {
    pub gfx: &'a Rc<Gfx>,
    pub st: &'a State,
    pub motion: Motion,
    pub ctx: Ctx,
    pub scale: f32,
    pub lens: &'a Lens,
    /// What is different fades in; not while somebody types.
    pub soft: bool,
}
impl Cx<'_> {
    fn change(&self) -> Duration {
        if self.soft {
            self.motion.content_in()
        } else {
            Duration::ZERO
        }
    }
}

const TILE: f32 = 480.0;
/// Where strip `i` begins and how high it is. It ends on a whole pixel, or two strips would share one,
/// and what is translucent would show a line there.
fn strip(i: i32, total: f32, k: f32) -> (f32, f32) {
    let tile = tile(k);
    let y = i as f32 * tile;
    // A hair less than whole pixels, as layers round up.
    (y, (tile - 0.01 / k).min(total - y).max(1.0))
}
fn tile(k: f32) -> f32 {
    (TILE * k).round() / k
}
/// All strips of a list, where each begins and how high it is. At a seam one ends and the next begins, so that what is below
/// can move on its own.
fn strips(total: f32, seam: Option<f32>, k: f32) -> Vec<(f32, f32)> {
    let part = |from: f32, to: f32| {
        let n = ((to - from) / tile(k)).ceil().max(1.0) as i32;
        (0..n).map(move |i| strip(i, to - from, k)).map(move |(y, h)| (from + y, h))
    };
    match seam.filter(|s| (1.0..total - 1.0).contains(s)) {
        // It is on a whole pixel, and the strip above must not round up beyond it.
        Some(s) => part(0.0, s - 0.01 / k).chain(part(s, total)).collect(),
        None => part(0.0, total).collect(),
    }
}
/// Where the rows of a list part when some come or go, and how far those below move: down if more than 0. `None` if none of
/// those that can be seen has to move.
fn parting(old: &[Row], new: &[Row]) -> Option<(f32, f32)> {
    let same = old.iter().zip(new).take_while(|(a, b)| a.0 == b.0 && a.1 == b.1).count();
    // Even the first one may go. Then all of them move.
    let seam = same.checked_sub(1).map_or(0.0, |i| old[i].1 + old[i].2.min(new[i].2));
    // The first one below that is still there tells how far. If there is none, only the end has changed.
    let moved = old[same..].iter().find_map(|a| Some(new[same..].iter().find(|b| b.0 == a.0)?.1 - a.1));
    let end = |v: &[Row]| v.last().map_or(0.0, |r| r.1 + r.2);
    let by = moved.unwrap_or_else(|| end(new) - end(old));
    (by.abs() > 0.5).then_some((seam, by))
}
/// Where a page that is `by` higher than before has become so: all that lies below has gone down by as much. Both are told what
/// is on the page: what it is called and where it is.
fn seam(old: &[(&str, Rect)], new: &[(&str, Rect)], by: f32) -> Option<f32> {
    let lowered = |n: &(&str, Rect)| old.iter().any(|o| o.0 == n.0 && (o.1.y + by - n.1.y).abs() < 1.0 && (o.1.h - n.1.h).abs() < 1.0);
    let mut all = new.to_vec();
    // From the bottom up; what holds others comes before them.
    all.sort_by(|a, b| b.1.bottom().total_cmp(&a.1.bottom()).then(b.1.h.total_cmp(&a.1.h)));
    let n = all.iter().take_while(|x| lowered(x)).count();
    let top = all[..n].iter().map(|x| x.1.y).reduce(f32::min)?;
    Some(all.get(n).map_or(0.0, |x| x.1.bottom()).min(top))
}
/// A row of a list: what it is called, where it begins and how high it is.
type Row = (String, f32, f32);
/// How long a list goes on after a finger has pushed it, in seconds: by then it has lost two thirds of its speed.
const PUSHED: f32 = 0.3;
/// How wide the edge is that a list can be dragged by.
const GRIP: f32 = 8.0;

pub fn px(r: Rect, k: f32) -> Rect {
    let (x, y) = ((r.x * k).round(), (r.y * k).round());
    rect(x, y, (r.right() * k).round() - x, (r.bottom() * k).round() - y)
}

/// One of the clickable places of a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Chrome(usize),
    Body(usize),
    /// In the list of the day.
    Day(usize),
}

/// Compact context-menu rows are closely stacked (`32 px`), so their hover plate glides on a snappier spring
/// to stay smooth without lagging behind fast pointer movement.
fn hover_spring(motion: Motion, w: &What) -> Option<Spring> {
    let s = motion.hover()?;
    if matches!(w, What::Menu(_)) {
        Some(Spring::new(s.omega * 2.0, 1.0))
    } else {
        Some(s)
    }
}

/// How long to wait before clearing a highlight while passing over a separator or bare-glass gap.
pub fn hover_wait_ms(w: &What) -> u64 {
    if matches!(w, What::Menu(_)) {
        45
    } else {
        120
    }
}

/// Whether a pointer that comes from the place `lit` may only be on its way to another one like it. It is then on what lies
/// around both, or on nothing.
fn only_passing(lit: Option<Rect>, next: Option<Rect>) -> bool {
    let around = |a: Rect, b: Rect| a != b && a.x <= b.x && a.y <= b.y && a.right() >= b.right() && a.bottom() >= b.bottom();
    lit.is_some_and(|l| next.is_none_or(|n| around(n, l)))
}

/// Leave four units around the icon for the folder's shadow.
const DRAG_SIZE: f32 = views::start::ICON_SIZE + 8.0;

/// One small layer follows the pointer without repainting the grid. Losing capture drops it too.
pub struct DragIcon {
    host: ContainerVisual,
    layer: Layer,
}

impl DragIcon {
    pub fn grouping(&self, on: bool, motion: Motion) {
        let _ = fade(&self.layer.visual, None, if on { 0.0 } else { 0.85 }, motion.content_in(), Duration::ZERO);
    }

    pub fn move_to(&self, x: f32, y: f32, scale: f32) {
        let half = DRAG_SIZE / 2.0;
        let _ = self.layer.visual.SetOffset(Vector3 { X: ((x - half) * scale).round(), Y: ((y - half - 10.0) * scale).round(), Z: 0.0 });
    }
}

impl Drop for DragIcon {
    fn drop(&mut self) {
        let _ = self.host.Children().and_then(|c| c.Remove(&self.layer.visual));
    }
}

/// The scrolled part. It is painted in strips, and only the ones near the view exist.
struct Body {
    clip: ContainerVisual,
    /// Where that is on the page, in pixels, and what cuts it off there.
    top: f32,
    edge: InsetClip,
    scroller: ContainerVisual,
    strips: BTreeMap<usize, Layer>,
    /// What is below the place where rows came or went last, and that place.
    low: Option<(f32, Low)>,
    /// Only during a drag. The tile and its label travel together in the scroller.
    pins: HashMap<Tile, (Layer, Rect, bool)>,
    hover: Frame,
    ring: Option<Frame>,
    focus: Option<Frame>,
    risen: Option<Risen>,
    /// Still on their way here, see `flight.rs`.
    away: Vec<(Rect, IconRef)>,
    caret: Option<Caret>,
    /// The mark that shows how far down the list is.
    thumb: SpriteVisual,
    /// The pointer is at it, so it stays in sight and can be dragged.
    held: bool,
    area: Rect,
    total: f32,
    scroll: f32,
    /// Moves the scroller.
    wheel: Scroll,
    /// As far down as one may stay although the list has become shorter, or what was just clicked would jump away from under
    /// the pointer. Scrolling up gives it back.
    stay: f32,
    gliders: Gliders,
    /// Nothing has grown to its value yet.
    opens: bool,
    /// The rows as they are now, if the list tells.
    rows: Vec<Row>,
    /// What was brought into the middle last.
    centre: Option<Rect>,
    /// Whose list it is, if it is the list of a day.
    day: Option<Date>,
    /// Read from right to left, so its mark is on the left.
    rtl: bool,
    out: Out,
}

/// What has glided on a page since that was painted: each on a layer of its own, and left out of the picture. Then what does not
/// grow when the page opens, as it comes from the page before.
#[derive(Default)]
struct Gliders(HashMap<String, (Rect, Glider)>, Vec<String>);
impl Gliders {
    fn keys(&self) -> Vec<String> {
        self.0.keys().cloned().collect()
    }
    fn clear(&mut self) {
        for (_, g) in self.0.drain().map(|g| g.1) {
            let _ = g.visual.Parent().and_then(|p| p.Children()?.Remove(&g.visual));
        }
    }
    /// Send everything that is elsewhere now there. `host` puts a new one where it belongs. Returns the places that are to be
    /// painted again, without what moves on them now. `page`: how large what they are on is. `opens`: what shows a value grows,
    /// and was not painted.
    fn follow(&mut self, cx: &Cx, old: &[Glide], new: &[Glide], page: (f32, f32), opens: bool, host: impl Fn(Rect, &ContainerVisual) -> Result<()>) -> Result<Vec<Rect>> {
        let (k, mut anew) = (cx.scale, vec![]);
        if cx.motion.reduced || cx.st.pal.edge.is_some() {
            return Ok(anew);
        }
        // The plates, from the corner of the pixels they lie in.
        let plates = |g: &Glide| -> Vec<Plate> {
            let at = px(g.r, k);
            g.plates.iter().map(|p| Plate { r: rect(p.r.x * k - at.x, p.r.y * k - at.y, p.r.w * k, p.r.h * k), radius: p.radius * k, ..*p }).collect()
        };
        let arc = |g: &Glide| -> Option<Arc> {
            let at = px(g.r, k);
            g.arc.map(|a| Arc { at: (a.at.0 * k - at.x, a.at.1 * k - at.y), radius: a.radius * k, width: a.width * k, ..a })
        };
        let ink = |g: &Glide, r: Rect, p: &mut Painter| {
            let at = px(r, k);
            p.inner(rect(-at.x / k, -at.y / k, page.0, page.1), |p| {
                p.mirror(cx.st.rtl);
                g.ink.iter().for_each(|ink| ink(p));
            })
        };
        self.0.retain(|key, (_, g)| {
            let stays = new.iter().any(|n| n.key == *key);
            if !stays {
                let _ = g.visual.Parent().and_then(|p| p.Children()?.Remove(&g.visual));
            }
            stays
        });
        for n in new {
            if !self.0.contains_key(&n.key) {
                let grows = opens && n.grows != Grows::No;
                let moved = |o: &&Glide| o.key == n.key && o.plates.len() == n.plates.len() && ((plates(o), arc(o)) != (plates(n), arc(n)) || n.goes_along && o.r != n.r);
                let Some(o) = (if grows { Some(if self.1.contains(&n.key) { n.clone() } else { n.start() }) } else { old.iter().find(moved).cloned() }) else { continue };
                let at = if n.goes_along { o.r } else { n.r };
                let mut g = Glider::new(cx.gfx, px(at, k), &plates(&o))?;
                if let Some(a) = arc(&o) {
                    g.turn(a, None, Duration::ZERO, Duration::ZERO)?;
                }
                if n.ink.is_some() {
                    g.ink.paint(n.r.w, n.r.h, k, |p| ink(n, o.r, p))?;
                }
                host(n.r, &g.visual)?;
                if grows {
                    let (on, after) = cx.motion.rise(n.r.y / page.1.max(1.0));
                    g.go(&plates(n), on, Duration::ZERO, after, false)?;
                    arc(n).map_or(Ok(()), |a| g.turn(a, on, Duration::ZERO, after))?;
                    if n.grows == Grows::Across {
                        g.unroll(cx.st.rtl, on, after)?;
                    }
                } else {
                    anew.push(n.r);
                }
                self.0.insert(n.key.clone(), (at, g));
                if grows {
                    continue;
                }
            }
            let Some((at, g)) = self.0.get_mut(&n.key) else { continue };
            if *at != n.r {
                *at = n.r;
                let to = px(n.r, k);
                g.room(to.w, to.h)?;
                glide(&g.visual, to.x, to.y, cx.motion.panel())?;
            }
            // Under the pointer it is where that is.
            let spring = cx.motion.beat().map(|s| Spring::new(s.omega * 1.5, 0.85));
            g.go(&plates(n), spring, cx.motion.content_in(), Duration::ZERO, cx.st.sliding)?;
            let on = spring.filter(|_| !cx.st.sliding);
            arc(n).map_or(Ok(()), |a| g.turn(a, on, cx.motion.content_in(), Duration::ZERO))?;
            if n.ink.is_some() {
                g.ink.change(n.r.w, n.r.h, k, cx.change(), |p| ink(n, n.r, p))?;
            }
        }
        Ok(anew)
    }
    fn tick(&self, now: Instant) -> Option<Instant> {
        self.0.values().filter_map(|g| g.1.ink.tick(now)).min()
    }
}

/// Marks what is chosen: a plate behind it, or an outline where a plate would not be seen.
fn selection(cx: &Cx, kids: &VisualCollection, area: (f32, f32), plate: bool) -> Result<Frame> {
    let pal = &cx.st.pal;
    if plate && pal.edge.is_none() {
        let f = Frame::new(cx.gfx, area, 0.0, pal.raised)?;
        kids.InsertAtBottom(&f.visual)?;
        return Ok(f);
    }
    let f = Frame::new(cx.gfx, area, (2.0 * cx.scale).round(), pal.accent)?;
    kids.InsertAtTop(&f.visual)?;
    Ok(f)
}

/// What shows where the pointer is: a plate of glass, a plain one for those who want nothing to move, or a frame in a contrast
/// theme. `scroller`: see `Frame::plate`.
fn hover(cx: &Cx, area: (f32, f32), scroller: Option<&ContainerVisual>) -> Result<Frame> {
    let pal = &cx.st.pal;
    match pal.edge {
        Some(_) => Frame::new(cx.gfx, area, (2.0 * cx.scale).round(), pal.accent),
        None if cx.motion.reduced => Frame::new(cx.gfx, area, 0.0, pal.glow),
        None => {
            // It lies on the words too, and dark ones would fade in more light.
            let (light, rim) = if pal.dark { (0.10, 0.26) } else { (0.2, 0.7) };
            Frame::plate(cx.gfx, area, cx.scale, (pal.glow, Color::WHITE.alpha(light), Color::WHITE.alpha(rim)), scroller)
        }
    }
}

/// The icon of the place under the pointer, on a layer of its own above the painted ones.
struct Risen {
    icon: (Rect, IconRef),
    host: ContainerVisual,
    rise: Rise,
}
type Gone = (ContainerVisual, Visual, Instant);
impl Risen {
    /// Around a folder there is a shadow, too.
    const RIM: f32 = 4.0;
    fn new(cx: &Cx, icon: (Rect, IconRef), host: &ContainerVisual, plate: &Frame) -> Result<Risen> {
        let r = px(icon.0.inset(-Self::RIM, -Self::RIM), cx.scale);
        let s = Risen { icon, host: host.clone(), rise: Rise::new(cx.gfx, r, cx.scale, plate)? };
        s.paint(cx)?;
        host.Children()?.InsertAtTop(&s.rise.visual)?;
        s.rise.to(1.0, cx.motion.beat())?;
        Ok(s)
    }
    fn paint(&self, cx: &Cx) -> Result<()> {
        let (r, l) = (self.icon.0, &self.rise.layer);
        // Twice the pixels, as it grows.
        l.paint(r.w + 2.0 * Self::RIM, r.h + 2.0 * Self::RIM, cx.scale * 2.0, |p| {
            let a = p.area().inset(Self::RIM, Self::RIM);
            Ui::new(p, cx.st, cx.ctx).picture(&self.icon.1, a)
        })?;
        l.stretch()?;
        l.visual.SetSize(self.rise.visual.Size()?)
    }
    /// Let another one rise in the place of that in `slot`, or none. Returns what has to be painted again: where the one
    /// goes back to, and where the other is missing now.
    fn swap(slot: &mut Option<Risen>, cx: &Cx, icon: Option<&(Rect, IconRef)>, host: &ContainerVisual, plate: &Frame, gone: &mut Vec<Gone>) -> Result<Vec<Rect>> {
        let icon = icon.filter(|_| !cx.motion.reduced && cx.st.pal.edge.is_none());
        if slot.as_ref().map(|s| &s.icon) == icon {
            return Ok(vec![]);
        }
        let old = slot.take();
        let places = old.iter().map(|s| s.icon.0).chain(icon.map(|i| i.0)).collect();
        if let (Some(s), Some(on)) = (old, cx.motion.feedback()) {
            s.rise.to(0.0, Some(on))?;
            // The painted one is there again already, so it only has to be out of the way in the end.
            let time = Duration::from_secs_f32(on.settle(0.01));
            fade(&s.rise.visual, None, 0.0, time / 2, time / 2)?;
            gone.push((s.host, s.rise.visual.cast()?, Instant::now() + time));
        }
        *slot = icon.map(|i| Risen::new(cx, i.clone(), host, plate)).transpose()?;
        Ok(places)
    }
    /// After its place was painted anew: it may show something else now, or be gone.
    fn check(slot: &mut Option<Risen>, cx: &Cx, spots: &[Spot]) -> Result<()> {
        match slot {
            Some(s) if spots.iter().any(|p| p.icon.as_ref() == Some(&s.icon)) => s.paint(cx),
            Some(s) => {
                s.host.Children()?.Remove(&s.rise.visual)?;
                *slot = None;
                Ok(())
            }
            None => Ok(()),
        }
    }
}

impl Body {
    fn new(cx: &Cx, host: &ContainerVisual, area: Rect, total: f32, day: Option<Date>) -> Result<Body> {
        let c = &cx.gfx.compositor;
        let k = cx.scale;
        let a = px(area, k);
        let clip = c.CreateContainerVisual()?;
        clip.SetOffset(Vector3 { X: a.x, Y: a.y, Z: 0.0 })?;
        clip.SetSize(Vector2 { X: a.w, Y: a.h })?;
        let edge = c.CreateInsetClip()?;
        clip.SetClip(&edge)?;
        let scroller = c.CreateContainerVisual()?;
        clip.Children()?.InsertAtTop(&scroller)?;
        let hover = hover(cx, (a.w, total * k), Some(&scroller))?;
        scroller.Children()?.InsertAtTop(&hover.visual)?;
        let thumb = c.CreateSpriteVisual()?;
        thumb.SetBrush(&c.CreateColorBrushWithColor(smooth_compose::glass::ui_color(cx.st.pal.faint))?)?;
        thumb.SetOpacity(0.0)?;
        clip.Children()?.InsertAtTop(&thumb)?;
        host.Children()?.InsertAtTop(&clip)?;
        let wheel = Scroll::new(&scroller)?;
        Ok(Body {
            clip,
            top: a.y,
            edge,
            scroller,
            strips: BTreeMap::new(),
            low: None,
            pins: HashMap::new(),
            hover,
            ring: None,
            focus: None,
            risen: None,
            away: vec![],
            caret: None,
            thumb,
            held: false,
            area,
            total,
            scroll: 0.0,
            wheel,
            stay: 0.0,
            rows: vec![],
            gliders: Gliders::default(),
            opens: false,
            centre: None,
            day,
            rtl: cx.st.rtl,
            out: Out::default(),
        })
    }
    fn paint(&mut self, cx: &Cx, w: &What, again: bool) -> Result<()> {
        if !again {
            return self.brush(cx, w, false);
        }
        let old = std::mem::take(&mut self.out.glides);
        self.brush(cx, w, true)?;
        self.follow(cx, w, &old)
    }
    fn follow(&mut self, cx: &Cx, w: &What, old: &[Glide]) -> Result<()> {
        let (scroller, below, low) = (&self.scroller, &self.hover.visual, self.low.as_ref());
        let (k, more, opens) = (cx.scale, self.limit() > 0.0, std::mem::take(&mut self.opens));
        let anew = self.gliders.follow(cx, old, &self.out.glides, (self.area.w, self.total), opens, |r, v| {
            // It goes along with its row.
            match low.filter(|l| r.y >= l.0) {
                Some((_, l)) => {
                    go(v, h!("Offset.Y"), None, (r.y * cx.scale).round() - l.top, None, Duration::ZERO)?;
                    l.inner.Children()?.InsertAtTop(v)
                }
                None => {
                    if more {
                        soft_end(v, scroller, r.cy() * k, self.area.h * k, self.total * k, 26.0 * k)?;
                    }
                    scroller.Children()?.InsertBelow(v, below)
                }
            }
        })?;
        anew.into_iter().try_for_each(|r| self.patch(cx, w, r).map(drop))
    }
    /// Paint a place of the list again.
    fn patch(&self, cx: &Cx, w: &What, r: Rect) -> Result<Out> {
        let out = RefCell::new(Out::default());
        let all = strips(self.total, self.low.as_ref().map(|l| l.0), cx.scale);
        for (l, &(y, h)) in self.strips.iter().filter_map(|(i, l)| Some((l, all.get(*i)?))).filter(|(_, s)| r.y < s.0 + s.1 && r.bottom() > s.0) {
            l.patch(r.offset(0.0, -y), (self.area.w, h), cx.scale, |p| p.inner(rect(0.0, -y, self.area.w, self.total), |p| *out.borrow_mut() = self.draw(cx, w, p)))?;
        }
        Ok(out.into_inner())
    }
    fn draw(&self, cx: &Cx, w: &What, p: &mut Painter) -> Out {
        let mut ui = Ui::new(p, cx.st, cx.ctx);
        ui.gliding = self.gliders.keys();
        ui.opens = self.opens;
        ui.risen = self.risen.iter().map(|s| s.icon.clone()).chain(self.away.iter().cloned()).collect();
        if self.day.is_some() {
            views::day(&mut ui);
        } else {
            views::body(&mut ui, w);
        }
        ui.done()
    }
    /// The icon of the place under the pointer rises, and the one before goes back.
    fn raise(&mut self, cx: &Cx, w: &What, icon: Option<&(Rect, IconRef)>, gone: &mut Vec<Gone>) -> Result<()> {
        let places = Risen::swap(&mut self.risen, cx, icon, &self.scroller, &self.hover, gone)?;
        places.into_iter().try_for_each(|r| self.patch(cx, w, r.inset(-Risen::RIM, -Risen::RIM)).map(drop))
    }
    fn brush(&mut self, cx: &Cx, w: &What, again: bool) -> Result<()> {
        let k = cx.scale;
        // All that comes past on the way.
        let now = self.wheel.now() / k;
        let (top, end) = (now.min(self.scroll), now.max(self.scroll) + self.area.h);
        let all = strips(self.total, self.low.as_ref().map(|l| l.0), k);
        let near = |i: usize, by: f32| all.get(i).is_some_and(|(y, h)| y + h > top - by && *y < end + by);
        let kids = self.scroller.Children()?;
        self.strips.retain(|i, l| {
            let keep = near(*i, TILE * if again { 0.5 } else { 1.5 });
            if !keep {
                let _ = l.visual.Parent().and_then(|p| p.Children()?.Remove(&l.visual));
            }
            keep
        });
        for (i, &(y, h)) in all.iter().enumerate().filter(|(i, _)| near(*i, TILE * 0.5)) {
            if self.strips.contains_key(&i) && !again {
                continue;
            }
            let fresh = !self.strips.contains_key(&i);
            if fresh {
                self.strips.insert(i, cx.gfx.layer()?);
            }
            let l = &self.strips[&i];
            let mut out = Out::default();
            l.change(self.area.w, h, k, cx.change(), |p| p.inner(rect(0.0, -y, self.area.w, self.total), |p| out = self.draw(cx, w, p)))?;
            self.out = out;
            let l = &self.strips[&i];
            if fresh {
                let top = (y * k).round();
                let low = self.low.as_ref().filter(|l| y >= l.0 - 0.01).map(|l| &l.1);
                l.visual.SetOffset(Vector3 { X: 0.0, Y: top - low.map_or(0.0, |l| l.top), Z: 0.0 })?;
                if self.limit() > 0.0 {
                    soft_edges(cx.gfx, l, &self.scroller.cast()?, low, top, self.area.h * k, self.total * k, 26.0 * k)?;
                }
                match low {
                    Some(low) => low.inner.Children()?.InsertAtTop(&l.visual)?,
                    // What marks the chosen one lies behind the words.
                    None => match self.ring.as_ref().filter(|_| self.out.plate && cx.st.pal.edge.is_none()) {
                        Some(plate) => kids.InsertAbove(&l.visual, &plate.visual)?,
                        None => kids.InsertAtBottom(&l.visual)?,
                    },
                }
            }
        }
        if again {
            Risen::check(&mut self.risen, cx, &self.out.spots)?;
        }
        if !self.pins.is_empty() || !self.out.pin_cells.is_empty() && cx.st.pin_drag.is_some() {
            self.moving_pins(cx, w)?;
        }
        match self.out.ring {
            Some((r, q)) => {
                if self.ring.is_none() {
                    self.ring = Some(selection(cx, &kids, (self.area.w * k, self.total * k), self.out.plate)?);
                }
                self.ring.as_ref().unwrap().go(px(r, k), q * k, cx.motion.hover(), Duration::ZERO)?;
            }
            None => {
                if let Some(f) = self.ring.take() {
                    kids.Remove(&f.visual)?;
                }
            }
        }
        match (self.out.caret, &self.caret) {
            (Some(r), Some(c)) => c.place(px(r, k))?,
            (Some(r), None) => {
                let c = Caret::new(cx.gfx, cx.st.pal.accent)?;
                kids.InsertAtTop(&c.visual)?;
                c.place(px(r, k))?;
                self.caret = Some(c);
            }
            (None, _) => {
                if let Some(c) = self.caret.take() {
                    kids.Remove(&c.visual)?;
                }
            }
        }
        Ok(())
    }
    /// Keep in the middle what belongs there. A list that has only just come begins with it.
    fn middle(&mut self, cx: &Cx, w: &What) -> Result<()> {
        let before = std::mem::replace(&mut self.centre, self.out.centre);
        let Some(r) = self.centre.filter(|_| before != self.centre) else { return Ok(()) };
        let to = (r.cy() - self.area.h / 2.0).clamp(0.0, self.limit());
        if to == self.scroll {
            return Ok(());
        }
        self.scroll = to;
        self.paint(cx, w, false)?;
        let spring = cx.motion.follow().filter(|_| before.is_some()).map(|s| Spring::new(s.omega * 0.6, 1.0));
        self.wheel.go((to * cx.scale).round(), spring, 0.0)?;
        self.mark(cx.scale)
    }
    /// The same list with some rows more or less: those below them slide to their new places, and what goes away is
    /// covered by them. Returns what is left of the old picture, and for how long.
    fn part(&mut self, cx: &Cx, w: &What, total: f32, rows: Vec<Row>) -> Result<Option<(ContainerVisual, Duration)>> {
        let k = cx.scale;
        let moves = parting(&self.rows, &rows).zip(cx.motion.retreat());
        (self.total, self.rows) = (total, rows);
        // Nobody is taken away from what he has just clicked.
        self.stay = self.scroll;
        for f in [Some(&self.hover), self.ring.as_ref(), self.focus.as_ref()].into_iter().flatten() {
            f.visual.SetSize(Vector2 { X: self.area.w * k, Y: (total + self.area.h) * k })?;
        }
        self.gliders.clear();
        let kids = self.scroller.Children()?;
        let mut old = std::mem::take(&mut self.strips);
        let was = self.low.take();
        let mut left = None;
        if let Some(((seam, by), spring)) = moves {
            let seam = (seam * k).round() / k;
            let from = was.as_ref().map_or(0.0, |l| l.1.now()) - by * k;
            let low = Low::new(cx.gfx, (seam * k).round(), (self.area.w * k, (total - seam).max(1.0) * k))?;
            low.go(from, spring, was.as_ref().map_or(0.0, |l| l.1.speed()))?;
            kids.InsertAtBottom(&low.clip)?;
            self.low = Some((seam, low));
            if by < 0.0 {
                // The rows that go stay where they are until the ones from below have closed over them.
                let rest = cx.gfx.compositor.CreateContainerVisual()?;
                rest.SetOffset(Vector3 { X: 0.0, Y: (seam * k).round(), Z: 0.0 })?;
                rest.SetSize(Vector2 { X: self.area.w * k, Y: (-by * k).round() })?;
                let edge = cx.gfx.compositor.CreateInsetClip()?;
                rest.SetClip(&edge)?;
                go(&edge, h!("BottomInset"), Some(0.0), (-by * k).round(), Some(spring), Duration::ZERO)?;
                let inside = cx.gfx.compositor.CreateContainerVisual()?;
                inside.SetOffset(Vector3 { X: 0.0, Y: -(seam * k).round(), Z: 0.0 })?;
                rest.Children()?.InsertAtTop(&inside)?;
                for l in old.values() {
                    let v = &l.visual;
                    let at = v.Offset()?;
                    let host = v.Parent()?;
                    // Those of the last parting count from there.
                    let top = was.as_ref().filter(|w| host == w.1.inner).map_or(0.0, |w| w.1.top);
                    host.Children()?.Remove(v)?;
                    v.SetOffset(Vector3 { Y: at.Y + top, ..at })?;
                    inside.Children()?.InsertAtTop(v)?;
                }
                old.clear();
                let time = Duration::from_secs_f32(spring.settle(0.01));
                fade(&rest, None, 0.0, time.mul_f32(0.6), Duration::ZERO)?;
                kids.InsertAtBottom(&rest)?;
                left = Some((rest, time));
            }
        }
        for l in old.into_values() {
            let _ = l.visual.Parent().and_then(|p| p.Children()?.Remove(&l.visual));
        }
        if let Some((_, l)) = was {
            kids.Remove(&l.clip)?;
        }
        self.paint(cx, w, true)?;
        self.mark(k)?;
        Ok(left)
    }
    fn moving_pins(&mut self, cx: &Cx, w: &What) -> Result<()> {
        let kids = self.scroller.Children()?;
        let mut old = std::mem::take(&mut self.pins);
        if let Some(d) = cx.st.pin_drag.as_ref().filter(|d| d.folder.is_some() == matches!(w, What::StartFolder(_))) {
            for (i, tile) in d.tiles.iter().enumerate() {
                if i == d.from {
                    continue;
                }
                let Some(&cell) = self.out.pin_cells.get(d.position(i)) else { continue };
                if cell.bottom() < self.scroll - cell.h || cell.y > self.scroll + self.area.h + cell.h {
                    continue;
                }
                let r = px(cell, cx.scale);
                let group = d.target == Target::Group(i);
                let previous = old.remove(tile);
                let fresh = previous.is_none();
                let (layer, prev, was_group) = match previous {
                    Some(l) => l,
                    None => {
                        let l = cx.gfx.layer()?;
                        kids.InsertAtTop(&l.visual)?;
                        let start = px(self.out.pin_cells.get(i).copied().unwrap_or(cell), cx.scale);
                        glide(&l.visual, start.x, start.y, None)?;
                        l.visual.SetCenterPoint(Vector3 { X: r.w / 2.0, Y: r.h / 2.0, Z: 0.0 })?;
                        (l, start, false)
                    }
                };
                if fresh || was_group != group || layer.stale() || prev.w != r.w || prev.h != r.h {
                    layer.paint(cell.w, cell.h, cx.scale, |p| {
                        let ui = Ui::new(p, cx.st, cx.ctx);
                        views::start::paint_tile(&ui, ui.p.area(), tile, d.preview(i));
                    })?;
                }
                if prev != r {
                    glide(&layer.visual, r.x, r.y, cx.motion.follow())?;
                }
                if group && !was_group {
                    scale(&layer.visual, Some(0.62), 1.0, cx.motion.bounce(), Duration::ZERO)?;
                    fade(&layer.visual, Some(0.45), 1.0, cx.motion.content_in(), Duration::ZERO)?;
                }
                self.pins.insert(tile.clone(), (layer, r, group));
            }
        }
        for (layer, ..) in old.into_values() {
            kids.Remove(&layer.visual)?;
        }
        Ok(())
    }

    /// Scroll no further than it takes to see all of `r`.
    fn show(&mut self, cx: &Cx, w: &What, r: Rect) -> Result<()> {
        let spring = cx.motion.follow().map(|s| Spring::new(s.omega, 1.0));
        // Clear of the edges, where everything fades. At the top the heading above it comes along.
        const EDGE: f32 = 24.0;
        if r.y < 60.0 {
            self.go(cx, w, 0.0, spring)
        } else if r.y - EDGE < self.scroll {
            self.go(cx, w, r.y - EDGE, spring)
        } else if r.bottom() + EDGE > self.scroll + self.area.h {
            self.go(cx, w, r.bottom() + EDGE - self.area.h, spring)
        } else {
            Ok(())
        }
    }
    fn limit(&self) -> f32 {
        (self.total - self.area.h).max(self.stay).max(0.0)
    }
    /// Put the mark on the edge where lines end. It goes along with the list by itself.
    fn mark(&self, k: f32) -> Result<()> {
        let (_, h) = self.marked();
        let w = if self.held { 6.0 } else { 3.0 };
        self.thumb.SetSize(Vector2 { X: (w * k).round(), Y: h * k })?;
        let x = if self.rtl { 1.0 } else { self.area.w - w - 1.0 };
        go(&self.thumb, h!("Offset.X"), None, (x * k).round(), None, Duration::ZERO)?;
        let e = self.thumb.Compositor()?.CreateExpressionAnimationWithExpression(h!("-s.Offset.Y * r"))?;
        e.SetReferenceParameter(h!("s"), &self.scroller)?;
        e.SetScalarParameter(h!("r"), (self.area.h - h) / self.limit().max(1.0))?;
        self.thumb.StartAnimation(h!("Offset.Y"), &e)
    }
    /// Where the mark is, and how long.
    fn marked(&self) -> (f32, f32) {
        let h = (self.area.h * self.area.h / self.total.max(1.0)).clamp(24.0, self.area.h.max(24.0));
        ((self.area.h - h) * self.scroll / self.limit().max(1.0), h)
    }
    fn go(&mut self, cx: &Cx, w: &What, to: f32, spring: Option<Spring>) -> Result<()> {
        self.send(cx, w, to, spring, 0.0)
    }
    /// `speed`: how fast a finger has let it go.
    fn send(&mut self, cx: &Cx, w: &What, to: f32, spring: Option<Spring>, speed: f32) -> Result<()> {
        let to = to.clamp(0.0, self.limit());
        if to == self.scroll {
            return Ok(());
        }
        self.scroll = to;
        // First the picture, then the way: time that painting takes is no part of it.
        self.paint(cx, w, false)?;
        self.wheel.go((to * cx.scale).round(), spring, speed * cx.scale)?;
        if to < self.stay {
            self.stay = to;
            self.mark(cx.scale)?;
        }
        self.glimpse(cx)
    }
    /// Go on as fast as a finger has pushed it, slower and slower, and no further than there is.
    fn push(&mut self, cx: &Cx, w: &What, speed: f32) -> Result<()> {
        let to = (self.scroll + speed * PUSHED).clamp(0.0, self.limit());
        if (to - self.scroll).abs() < 1.0 || cx.motion.reduced {
            return Ok(());
        }
        // With this one it neither jerks when the finger lifts nor runs over the end.
        let spring = Spring::new(speed / (to - self.scroll), 1.0);
        self.send(cx, w, to, Some(spring), speed)
    }
    /// A finger has come down on it. If it is still on its way, it stays where it is.
    fn stop(&mut self, cx: &Cx, w: &What) -> Result<bool> {
        let at = self.wheel.now() / cx.scale;
        let far = (at - self.scroll).abs() > 2.0;
        if far {
            self.go(cx, w, at, None)?;
        }
        Ok(far)
    }
    /// Show for a moment where we are.
    fn glimpse(&self, cx: &Cx) -> Result<()> {
        if self.held {
            return Ok(());
        }
        let a = cx.gfx.compositor.CreateScalarKeyFrameAnimation()?;
        for (t, v) in [(0.1, 1.0), (0.6, 1.0), (1.0, 0.0)] {
            a.InsertKeyFrame(t, v)?;
        }
        a.SetDuration(smooth_compose::glass::span(Duration::from_millis(900)))?;
        self.thumb.StartAnimation(h!("Opacity"), &a)
    }
    /// Begin where the page before this one had got to.
    fn resume(&mut self, cx: &Cx, w: &What, at: f32) -> Result<()> {
        self.scroll = at.clamp(0.0, self.limit());
        self.wheel.go((self.scroll * cx.scale).round(), None, 0.0)?;
        self.paint(cx, w, false)?;
        self.mark(cx.scale)
    }
}

/// A sprite on screen. A picture has two parts: the outer one glides to its place and grows under
/// the pointer, the picture inside gives way and hops.
struct Live {
    sprite: Sprite,
    pic: Option<(ContainerVisual, Layer)>,
    dot: Option<Frame>,
    /// On the picture, and a part of it, so it grows and hops along. Painted apart, for it reaches over the edge.
    badge: Option<Layer>,
}
impl Live {
    fn wear(&mut self, cx: &Cx, s: &Sprite) -> Result<()> {
        let Some((_, l)) = &self.pic else { return Ok(()) };
        let Some(b) = &s.badge else {
            return self.badge.take().map_or(Ok(()), |old| l.visual.Children()?.Remove(&old.visual));
        };
        let new = self.badge.is_none();
        if new {
            let v = cx.gfx.layer()?;
            l.visual.Children()?.InsertAtTop(&v.visual)?;
            self.badge = Some(v);
        }
        let Some(v) = &self.badge else { return Ok(()) };
        if new || self.sprite.badge != s.badge || self.sprite.r.w != s.r.w || v.stale() {
            let (k, at) = (cx.scale, b.place(s.r));
            v.paint(at.w, at.h, k * 2.0, |p| b.draw(p, p.area()))?;
            v.stretch()?;
            v.visual.SetSize(Vector2 { X: at.w * k, Y: at.h * k })?;
            v.visual.SetOffset(Vector3 { X: ((at.x - s.r.x) * k).round(), Y: ((at.y - s.r.y) * k).round(), Z: 0.0 })?;
        }
        Ok(())
    }
}

/// What a finger does to a list.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pull {
    /// It has come down.
    Stop,
    By(f32),
    /// Lifted while it was moving this fast.
    Push(f32),
}

/// What can happen to a picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Poke {
    Down,
    Up,
    /// So many units high.
    Hop(f32),
    Dip,
}
/// How far a hop goes when something opens, and when it only comes to the front.
pub const LEAP: f32 = 15.0;
pub const STEP: f32 = 6.0;

/// One content of the glass. Another panel is a new page fading in; another list under the
/// same chrome keeps this page and cross-fades only the list.
pub struct Page {
    root: ContainerVisual,
    above: ContainerVisual,
    chrome: Layer,
    pub size: Rect,
    /// The same in units of the interface.
    units: (f32, f32),
    body: Option<Body>,
    /// The list of the day, which scrolls apart from the other one.
    day: Option<Body>,
    hover: Option<Frame>,
    /// The place that is lit up.
    lit: Option<Place>,
    ring: Option<Frame>,
    focus: Option<Frame>,
    risen: Option<Risen>,
    away: Vec<(Rect, IconRef)>,
    /// On their way to this page, and those that have no place on it.
    pub flock: Flock,
    pub strays: Vec<(Flier, Instant)>,
    caret: Option<Caret>,
    wave: Option<(Rect, Color, Wave)>,
    marquee: Option<(Rect, String, Marquee)>,
    verse: Option<(Rect, String, Verse)>,
    /// What is there of the song: where, what it shows, and what moves it.
    reels: HashMap<&'static str, (Rect, Look, Reel)>,
    /// The last skip that was answered.
    skips: u32,
    /// The cover whose colour the page has.
    tint: Option<Color>,
    sprites: HashMap<String, Live>,
    gliders: Gliders,
    /// Nothing on it has grown to its value yet.
    opens: bool,
    /// While the page becomes higher or lower: what goes along with its lower edge.
    foot: Option<ContainerVisual>,
    /// On their way out: from where to take them, and when.
    gone: Vec<Gone>,
    turned: bool,
    /// It comes out of a tile of another page, and until when.
    door: Option<(Door, Instant)>,
    /// Follows the pointer, so it is not told where to be.
    pub held: Option<String>,
    pub out: Out,
}

/// Room before a line of text, so that its first letter is not cut off and a running one can fade out there.
const BEFORE: f32 = 8.0;
/// The window a part of the song moves in, in pixels.
fn reel_window(m: &Moving, rtl: bool, k: f32) -> Rect {
    let r = match m.look {
        Look::Line { .. } => rect(if rtl { m.r.x } else { m.r.x - BEFORE }, m.r.y, m.r.w + BEFORE, m.r.h),
        _ => m.r,
    };
    px(r, k)
}
/// Paint a part of the song for its window.
fn picture(cx: &Cx, m: &Moving, window: Rect) -> Result<Shown> {
    let k = cx.scale;
    if let Look::Line { text, style, runs: true } = &m.look {
        let r = px(rect(if cx.st.rtl { 0.0 } else { BEFORE }, 0.0, m.r.w, m.r.h), k);
        return Ok(Shown::Runs(Marquee::new(cx.gfx, r, k, text, *style, cx.st.rtl && reads_rtl(text))?));
    }
    if let Look::Sign { size, color, way, .. } = m.look {
        if way != 0.0 {
            return Ok(Shown::Skips(Skips::new(cx.gfx, (window.w, window.h), size * k, way, color)?));
        }
    }
    let l = cx.gfx.layer()?;
    l.paint(window.w / k, window.h / k, k, |p| {
        p.mirror(cx.st.rtl);
        let mut a = p.area();
        if matches!(m.look, Look::Line { .. }) {
            a.cut_left(BEFORE);
        }
        m.look.draw(p, a);
    })?;
    Ok(Shown::Still(l))
}

impl Page {
    fn new(cx: &Cx, glass: &Glass) -> Result<Page> {
        let c = &cx.gfx.compositor;
        let (root, above) = (c.CreateContainerVisual()?, c.CreateContainerVisual()?);
        let chrome = cx.gfx.layer()?;
        root.Children()?.InsertAtTop(&chrome.visual)?;
        glass.content.Children()?.InsertAtTop(&root)?;
        glass.above.Children()?.InsertAtTop(&above)?;
        Ok(Page {
            root,
            above,
            chrome,
            size: Rect::default(),
            units: (0.0, 0.0),
            body: None,
            day: None,
            hover: None,
            lit: None,
            ring: None,
            focus: None,
            risen: None,
            away: vec![],
            flock: Flock::new(),
            strays: vec![],
            caret: None,
            wave: None,
            marquee: None,
            verse: None,
            reels: HashMap::new(),
            skips: cx.st.skips.0,
            tint: cx.st.cover.as_ref().and_then(|c| c.2),
            sprites: HashMap::new(),
            gliders: Gliders::default(),
            opens: false,
            foot: None,
            gone: vec![],
            turned: false,
            door: None,
            held: None,
            out: Out::default(),
        })
    }

    /// Whether what shows a value on it comes up from nothing when it opens.
    fn grows(cx: &Cx, w: &What) -> bool {
        let panel = matches!(w, What::Home | What::Player | What::Calendar | What::Quick(_) | What::Widget(_) | What::Weather);
        panel && !cx.motion.reduced && cx.st.pal.edge.is_none()
    }
    fn drop_part(&self, v: &impl Interface) {
        if let Ok(v) = v.cast::<Visual>() {
            let _ = self.root.Children().and_then(|c| c.Remove(&v));
        }
    }

    /// The pictures in its list that can be seen, where they are on the page and in the list.
    pub fn list_icons(&self) -> Vec<(Rect, (Rect, IconRef))> {
        let Some(b) = &self.body else { return vec![] };
        let all = b.out.spots.iter().filter_map(|s| s.icon.clone()).map(|i| (i.0.offset(b.area.x, b.area.y - b.scroll), i));
        all.filter(|(r, _)| r.y >= b.area.y && r.bottom() <= b.area.bottom()).collect()
    }
    pub fn scroller(&self) -> Option<&ContainerVisual> {
        self.body.as_ref().map(|b| &b.scroller)
    }
    pub fn scrolled(&self) -> bool {
        self.body.as_ref().is_some_and(|b| b.scroll != 0.0 || b.wheel.now() != 0.0)
    }
    /// What is left out of its picture, or of that of its list.
    pub fn away(&mut self, list: bool) -> &mut Vec<(Rect, IconRef)> {
        match &mut self.body {
            Some(b) if list => &mut b.away,
            _ => &mut self.away,
        }
    }
    pub fn holder(&self, key: &str) -> Option<&ContainerVisual> {
        self.sprites.get(key)?.pic.as_ref().map(|p| &p.0)
    }
    pub fn badge(&self, key: &str) -> Option<&SpriteVisual> {
        self.sprites.get(key)?.badge.as_ref().map(|b| &b.visual)
    }
    /// A line of the song on the page, and the layer it has if it is not part of the picture.
    pub fn line(&self, key: &str) -> Option<(Rect, Option<&(Rect, Glider)>)> {
        let line = self.out.glides.iter().find(|g| g.key == key)?.plates.first()?.r;
        Some((line, self.gliders.0.get(key)))
    }
    pub fn reel(&self, key: &str) -> Option<&ContainerVisual> {
        self.reels.get(key).map(|r| &r.2.visual)
    }
    pub fn touch_up(&self, cx: &Cx, w: &What, r: Rect, list: bool) -> Result<()> {
        match &self.body {
            Some(b) if list => b.patch(cx, w, r).map(drop),
            _ => self.patch(cx, w, r).map(drop),
        }
    }
    /// The scrolled part a place is in.
    fn part(&self, p: Place) -> Option<&Body> {
        match p {
            Place::Chrome(_) => None,
            Place::Body(_) => self.body.as_ref(),
            Place::Day(_) => self.day.as_ref(),
        }
    }
    /// Put a scrolled part where the chrome has left room for it. It stays where it was scrolled to,
    /// unless it shows something else now.
    fn lay(&mut self, cx: &Cx, w: &What, was: Option<Body>, room: Option<(Rect, f32)>, day: Option<Date>, swap: bool) -> Result<Option<Body>> {
        let Some((area, total)) = room else {
            match was {
                Some(b) if swap => self.retire(cx, b)?,
                Some(b) => self.drop_part(&b.clip),
                None => {}
            }
            return Ok(None);
        };
        let rows = std::mem::take(&mut self.out.rows);
        let told = |b: &Body| !rows.is_empty() && !b.rows.is_empty();
        let mut b = match was {
            Some(mut b) if !swap && (b.area == area || told(&b) && b.area == (Rect { h: b.area.h, ..area })) && b.day == day && (b.total == total || told(&b)) => {
                if b.total != total || b.rows != rows {
                    // In Home the list is only as high as its rows.
                    if b.area != area {
                        b.area = area;
                        let a = px(area, cx.scale);
                        b.clip.SetSize(Vector2 { X: a.w, Y: a.h })?;
                    }
                    if let Some((v, time)) = b.part(cx, w, total, rows)? {
                        self.gone.push((b.scroller.clone(), v.cast()?, Instant::now() + time));
                    }
                    return Ok(Some(b));
                }
                b
            }
            was => {
                let mut b = Body::new(cx, &self.root, area, total, day)?;
                b.rows = rows;
                b.opens = self.opens;
                if swap {
                    b.scroll = 0.0;
                    fade(&b.clip, Some(0.0), 1.0, cx.motion.content_in(), Duration::ZERO)?;
                    if let Some(old) = was {
                        self.retire(cx, old)?;
                    }
                } else if let Some(old) = was {
                    self.drop_part(&old.clip);
                    b.scroll = if old.day == day { old.scroll.clamp(0.0, b.limit()) } else { 0.0 };
                    b.wheel.go((b.scroll * cx.scale).round(), None, 0.0)?;
                }
                // It must be in its place before it is seen for the first time.
                b.mark(cx.scale)?;
                b
            }
        };
        b.paint(cx, w, true)?;
        b.middle(cx, w)?;
        Ok(Some(b))
    }

    /// The list that was there fades out under the new one, then goes.
    fn retire(&mut self, cx: &Cx, old: Body) -> Result<()> {
        let out = cx.motion.content_out();
        fade(&old.clip, None, 0.0, out, Duration::ZERO)?;
        self.gone.push((self.root.clone(), old.clip.cast()?, Instant::now() + out));
        Ok(())
    }

    /// `at`: the glass' target in units of the interface. `swap`: another list under the same
    /// chrome, so the list cross-fades and starts at its top, however alike the two lists are.
    fn paint(&mut self, cx: &Cx, glass: &Glass, w: &What, at: Rect, swap: bool) -> Result<()> {
        let k = cx.scale;
        let p = px(at, k);
        let was = std::mem::replace(&mut self.size, p);
        // Only higher or lower than before.
        let grows = was.w == p.w && was.h != p.h && !matches!(w, What::Island(_)) && !cx.motion.reduced;
        if (p.w, p.h) != (was.w, was.h) {
            self.whole(glass)?;
            if grows {
                glass.ride(&self.root, p.w, p.h)?;
                glass.ride(&self.above, p.w, p.h)?;
            }
            // These are as large as the page.
            for f in [self.hover.take(), self.ring.take(), self.focus.take()].into_iter().flatten() {
                self.drop_part(&f.visual);
            }
        }
        // An island a little different: the new picture is there before the old one goes, so what is in both does not move.
        let soft = swap && matches!(w, What::Island(_) | What::Note) && !cx.motion.content_in().is_zero();
        if soft {
            let new = cx.gfx.layer()?;
            self.root.Children()?.InsertAbove(&new.visual, &self.chrome.visual)?;
            let old = std::mem::replace(&mut self.chrome, new);
            fade(&self.chrome.visual, Some(0.0), 1.0, cx.motion.content_in(), Duration::ZERO)?;
            self.part_out(cx, old.visual.cast()?, true)?;
        }
        // The colour of the next song comes in softly too.
        let tint = cx.st.cover.as_ref().and_then(|c| c.2);
        let other = std::mem::replace(&mut self.tint, tint) != tint && matches!(w, What::Home | What::Player | What::Windows(_) | What::Island(smooth_core::config::Island::Pill));
        if other && !soft && !cx.motion.reduced {
            let new = cx.gfx.layer()?;
            self.root.Children()?.InsertAbove(&new.visual, &self.chrome.visual)?;
            let old = std::mem::replace(&mut self.chrome, new);
            let time = cx.motion.verse().1;
            fade(&self.chrome.visual, Some(0.0), 1.0, time, Duration::ZERO)?;
            fade(&old.visual, None, 0.0, time, time.mul_f32(0.5))?;
            self.gone.push((self.root.clone(), old.visual.cast()?, Instant::now() + time.mul_f32(1.5)));
        }
        self.units = (at.w, at.h);
        let mut out = Out::default();
        // What is wider has all of it in another place. And numbers on the bar change all day long.
        let hard = was.w != p.w || matches!(w, What::Island(_)) && cx.st.saving();
        let time = if hard { Duration::ZERO } else { cx.change() };
        self.chrome.change(at.w, at.h, k, time, |p| out = self.draw(cx, w, p))?;
        let old = std::mem::replace(&mut self.out, out);
        self.follow(cx, w, &old.glides)?;
        Risen::check(&mut self.risen, cx, &self.out.spots)?;
        // The song keeps to the edge of its pill while that becomes as wide as the next title.
        if matches!(w, What::Island(_)) && !cx.st.cfg.bar.edge.upright() && !self.out.moving.is_empty() {
            glass.hug(&self.root, p.w, p.h, cx.st.rtl)?;
        }
        self.parts(cx, soft)?;
        self.song(cx, soft)?;
        self.sprites(cx)?;
        let (body, day) = (self.body.take(), self.day.take());
        self.body = self.lay(cx, w, body, self.out.body, None, swap)?;
        self.day = self.lay(cx, w, day, self.out.day, Some(cx.st.day), false)?;
        self.opens = false;
        if let Some(y) = seam(&old.places(), &self.out.places(), (p.h - was.h) / k).filter(|_| grows) {
            self.part_at((y * k).round(), was.h, glass, k)?;
        }
        if swap {
            // Places have new numbers: no frame may stay on the place it had.
            self.hover(cx, w, None)?;
            self.focus(cx, w, None)?;
        }
        Ok(())
    }

    fn draw(&self, cx: &Cx, w: &What, p: &mut Painter) -> Out {
        let mut ui = Ui::new(p, cx.st, cx.ctx);
        ui.gliding = self.gliders.keys();
        ui.opens = self.opens;
        ui.risen = self.risen.iter().map(|s| s.icon.clone()).chain(self.away.iter().cloned()).collect();
        views::draw(&mut ui, w);
        ui.done()
    }
    fn follow(&mut self, cx: &Cx, w: &What, old: &[Glide]) -> Result<()> {
        let (root, chrome) = (&self.root, &self.chrome.visual);
        let anew = self.gliders.follow(cx, old, &self.out.glides, self.units, self.opens, |_, v| root.Children()?.InsertAbove(v, chrome))?;
        anew.into_iter().try_for_each(|r| self.patch(cx, w, r).map(drop))
    }
    /// Paint a place of it again.
    fn patch(&self, cx: &Cx, w: &What, r: Rect) -> Result<Out> {
        let out = RefCell::new(Out::default());
        self.chrome.patch(r, self.units, cx.scale, |p| *out.borrow_mut() = self.draw(cx, w, p))?;
        Ok(out.into_inner())
    }
    /// A slider goes along with the pointer. Only its row is painted, so it does not wait for the rest of the page.
    pub fn slide(&mut self, cx: &Cx, w: &What, s: &Slide) -> Result<()> {
        let row = |out: &Out| out.spots.iter().find(|x| matches!(&x.act, Act::Slide(x) if x == s)).map(|x| rect(0.0, x.r.y, 1e4, x.r.h).inset(0.0, -30.0));
        if let Some(r) = row(&self.out) {
            let new = self.patch(cx, w, r)?.glides;
            let old = std::mem::replace(&mut self.out.glides, new);
            self.follow(cx, w, &old)?;
        } else if let Some((r, b)) = self.body.as_mut().and_then(|b| Some((row(&b.out)?, b))) {
            let new = b.patch(cx, w, r)?.glides;
            let old = std::mem::replace(&mut b.out.glides, new);
            b.follow(cx, w, &old)?;
        }
        Ok(())
    }
    /// The page has become higher or lower at `y`, in pixels. What is below goes along with the lower edge of the glass, and
    /// uncovers what is new above it, or covers what is gone.
    fn part_at(&mut self, y: f32, before: f32, glass: &Glass, k: f32) -> Result<()> {
        let (c, h) = (glass.root.Compositor()?, self.size.h);
        self.chrome.forget(y + before - h)?;
        let tall = h.max(before);
        self.chrome.visual.SetSize(Vector2 { X: self.size.w, Y: tall })?;
        let edge = c.CreateInsetClip()?;
        glass.along(&edge, h!("BottomInset"), tall - y, -1.0, h)?;
        self.chrome.visual.SetClip(&edge)?;
        let (foot, picture) = (c.CreateContainerVisual()?, self.chrome.twin()?);
        foot.SetSize(Vector2 { X: self.size.w, Y: h - y })?;
        foot.SetClip(&c.CreateInsetClip()?)?;
        picture.SetOffset(Vector3 { X: 0.0, Y: -y, Z: 0.0 })?;
        foot.Children()?.InsertAtTop(&picture)?;
        glass.along(&foot, h!("Offset.Y"), y, 1.0, h)?;
        self.root.Children()?.InsertAbove(&foot, &self.chrome.visual)?;
        self.foot = Some(foot);
        // What glides lies above the foot, and is covered by it all the same.
        for (r, g) in self.gliders.0.values().map(|g| (px(g.0, k), &g.1)).filter(|g| g.0.y < y) {
            let edge = c.CreateInsetClip()?;
            glass.along(&edge, h!("BottomInset"), r.bottom() - y, -1.0, h)?;
            g.visual.SetClip(&edge)?;
        }
        for b in [&self.body, &self.day].into_iter().flatten() {
            if b.top >= y {
                glass.along(&b.clip, h!("Offset.Y"), b.top, 1.0, h)?;
            } else {
                glass.along(&b.edge, h!("BottomInset"), b.top + b.clip.Size()?.Y - y, -1.0, h)?;
            }
        }
        Ok(())
    }
    /// It is as high as it is to be, and in one piece again.
    fn whole(&mut self, glass: &Glass) -> Result<()> {
        glass.pin(&self.root, self.size.w, self.size.h)?;
        glass.pin(&self.above, self.size.w, self.size.h)?;
        let Some(foot) = self.foot.take() else { return Ok(()) };
        self.drop_part(&foot);
        self.chrome.visual.SetClip(None::<&CompositionClip>)?;
        self.chrome.visual.SetSize(Vector2 { X: self.size.w, Y: self.size.h })?;
        self.gliders.0.values().try_for_each(|g| g.1.visual.SetClip(None::<&CompositionClip>))?;
        for b in [&self.body, &self.day].into_iter().flatten() {
            put(&b.edge, h!("BottomInset"), 0.0)?;
            put(&b.clip, h!("Offset.Y"), b.top)?;
        }
        Ok(())
    }
    /// Take a part away. `soft`: while another one comes in its place.
    fn part_out(&mut self, cx: &Cx, v: Visual, soft: bool) -> Result<()> {
        if !soft {
            self.drop_part(&v);
            return Ok(());
        }
        let time = cx.motion.content_in();
        fade(&v, None, 0.0, time, time.mul_f32(0.5))?;
        self.gone.push((self.root.clone(), v, Instant::now() + time.mul_f32(1.5)));
        Ok(())
    }

    /// The keys and the wave are in the same place, so the one is gone before the other is there.
    fn make_way(&mut self, cx: &Cx, v: Visual) -> Result<()> {
        let time = cx.motion.content_out();
        fade(&v, None, 0.0, time, Duration::ZERO)?;
        self.gone.push((self.root.clone(), v, Instant::now() + time));
        Ok(())
    }

    fn parts(&mut self, cx: &Cx, soft: bool) -> Result<()> {
        let (k, pal, kids) = (cx.scale, &cx.st.pal, self.root.Children()?);
        let area = (self.size.w, self.size.h);
        match self.out.ring {
            Some((r, q)) => {
                if self.ring.is_none() {
                    self.ring = Some(selection(cx, &kids, area, self.out.plate)?);
                }
                // Fast enough that nobody waits for it. Past live pictures of windows it goes behind them.
                self.ring.as_ref().unwrap().go(px(r, k), q * k, cx.motion.hover(), Duration::ZERO)?;
            }
            None => {
                if let Some(f) = self.ring.take() {
                    self.drop_part(&f.visual);
                }
            }
        }
        match self.out.wave {
            Some((r, c)) => {
                let r = px(r, k);
                match &mut self.wave {
                    Some((at, col, w)) if (at.y, at.w, at.h) == (r.y, r.w, r.h) => {
                        if at.x != r.x {
                            *at = r;
                            glide(&w.visual, r.x, r.y, cx.motion.panel())?;
                        }
                        if *col != c {
                            *col = c;
                            w.color(cx.gfx, c)?;
                        }
                    }
                    _ => {
                        if let Some(w) = self.wave.take() {
                            self.part_out(cx, w.2.visual.cast()?, soft)?;
                        }
                        let w = Wave::new(cx.gfx, r, c)?;
                        if soft {
                            fade(&w.visual, Some(0.0), 1.0, cx.motion.content_in(), Duration::ZERO)?;
                        }
                        kids.InsertAtTop(&w.visual)?;
                        self.wave = Some((r, c, w));
                    }
                }
            }
            None => {
                if let Some((_, _, w)) = self.wave.take() {
                    self.make_way(cx, w.visual.cast()?)?;
                }
            }
        }
        match self.out.marquee.clone() {
            Some((r, t, s)) => {
                let r = px(r, k);
                if self.marquee.as_ref().is_none_or(|m| m.0 != r || m.1 != t) {
                    if let Some(m) = self.marquee.take() {
                        self.part_out(cx, m.2.visual.cast()?, soft)?;
                    }
                    let m = Marquee::new(cx.gfx, r, k, &t, s, cx.st.rtl && reads_rtl(&t))?;
                    if soft {
                        fade(&m.visual, Some(0.0), 1.0, cx.motion.content_in(), Duration::ZERO)?;
                    }
                    kids.InsertAtTop(&m.visual)?;
                    self.marquee = Some((r, t, m));
                }
            }
            None => {
                if let Some(m) = self.marquee.take() {
                    self.part_out(cx, m.2.visual.cast()?, soft)?;
                }
            }
        }
        match self.out.verse.clone() {
            Some((r, t, s)) => {
                let r = px(r, k);
                if self.verse.as_ref().is_none_or(|v| v.0 != r) {
                    if let Some(v) = self.verse.take() {
                        self.part_out(cx, v.2.visual.cast()?, soft)?;
                    }
                    let v = Verse::new(cx.gfx, r)?;
                    if soft {
                        fade(&v.visual, Some(0.0), 1.0, cx.motion.content_in(), Duration::ZERO)?;
                    }
                    kids.InsertAtTop(&v.visual)?;
                    self.verse = Some((r, String::new(), v));
                }
                // Another theme writes the same words anew.
                let now = format!("{t}\n{:?}", s.color);
                if let Some(v) = self.verse.as_mut().filter(|v| v.1 != now) {
                    let (on, time) = cx.motion.verse();
                    v.2.show(cx.gfx, k, &t, s, cx.st.rtl, on, time)?;
                    v.1 = now;
                }
            }
            None => {
                if let Some(v) = self.verse.take() {
                    self.part_out(cx, v.2.visual.cast()?, soft)?;
                }
            }
        }
        match self.out.caret {
            Some(r) => {
                if self.caret.is_none() {
                    let c = Caret::new(cx.gfx, pal.accent)?;
                    kids.InsertAtTop(&c.visual)?;
                    self.caret = Some(c);
                }
                self.caret.as_ref().unwrap().place(px(r, k))?;
            }
            None => {
                if let Some(c) = self.caret.take() {
                    self.drop_part(&c.visual);
                }
            }
        }
        Ok(())
    }

    /// Show what there is of the song, each part giving way to that of the next.
    fn song(&mut self, cx: &Cx, soft: bool) -> Result<()> {
        let k = cx.scale;
        let list = std::mem::take(&mut self.out.moving);
        let mut old = std::mem::take(&mut self.reels);
        let skipped = std::mem::replace(&mut self.skips, cx.st.skips.0) != cx.st.skips.0;
        // The cover leads, the lines follow one after the other.
        let (mut lines, mut slid) = (0, false);
        for m in &list {
            let r = reel_window(m, cx.st.rtl, k);
            let was = old.remove(m.key);
            let fresh = was.is_none();
            let radius = match &m.look {
                Look::Cover { radius, .. } => Some(radius * k),
                Look::Line { .. } => Some(0.0),
                Look::Sign { .. } => None,
            };
            let (at, look, mut reel) = match was {
                Some(l) => l,
                None => (r, m.look.clone(), Reel::new(cx.gfx, r, radius)?),
            };
            let after = if matches!(m.look, Look::Line { .. }) {
                lines += 1;
                cx.motion.trail() * lines
            } else {
                Duration::ZERO
            };
            match m.look {
                Look::Cover { playing, .. } if at.w != r.w => reel.swell(at, r, if playing { 1.0 } else { Look::RESTING }, cx.motion.panel())?,
                _ if at != r => reel.place(r, cx.motion.panel())?,
                _ => {}
            }
            if fresh || look != m.look || reel.stale() || at.w != r.w && !matches!(m.look, Look::Sign { .. }) {
                let turn = match &m.look {
                    _ if !m.look.news(&look) => Turn::Cut,
                    Look::Sign { .. } => Turn::Morph,
                    Look::Line { .. } => Turn::Slide(cx.st.way, true),
                    Look::Cover { .. } => Turn::Slide(cx.st.way, false),
                };
                let (on, time) = if turn == Turn::Morph { (cx.motion.beat(), cx.motion.content_in()) } else { (cx.motion.song(), cx.motion.verse().1) };
                slid |= matches!(turn, Turn::Slide(..));
                reel.show(cx.gfx, picture(cx, m, r)?, turn, on, after, time)?;
            }
            match m.look {
                Look::Cover { playing, .. } => {
                    let before = matches!(look, Look::Cover { playing: true, .. });
                    if fresh || before != playing {
                        reel.grow(if playing { 1.0 } else { Look::RESTING }, cx.motion.beat().filter(|_| !fresh))?;
                    }
                }
                Look::Sign { way, .. } if skipped && way == cx.st.skips.1 => reel.skip(cx.motion.song())?,
                _ => {}
            }
            if fresh {
                if soft {
                    fade(&reel.visual, Some(0.0), 1.0, cx.motion.content_in(), Duration::ZERO)?;
                }
                self.root.Children()?.InsertAtTop(&reel.visual)?;
            }
            self.reels.insert(m.key, (r, m.look.clone(), reel));
        }
        if slid {
            // The cover may be the same as before, and is back in its place.
            self.reels.values_mut().try_for_each(|r| r.2.stays())?;
            self.pull(cx, 0.0, cx.motion.song())?;
        }
        for (_, look, reel) in old.into_values() {
            match look {
                Look::Sign { .. } => self.make_way(cx, reel.visual.cast()?)?,
                _ => self.part_out(cx, reel.visual.cast()?, soft)?,
            }
        }
        self.out.moving = list;
        Ok(())
    }

    /// Match the sprites on screen with the ones the view declared: move, change, add, remove.
    fn sprites(&mut self, cx: &Cx) -> Result<()> {
        let k = cx.scale;
        let kids = self.above.Children()?;
        let edge = cx.st.cfg.bar.edge;
        let (long, deep) = edge.turn((self.size.w, self.size.h));
        let list = std::mem::take(&mut self.out.sprites);
        let first = self.sprites.is_empty();
        let mut old = std::mem::take(&mut self.sprites);
        for s in &list {
            let r = px(s.r, k);
            let was = old.remove(&s.key);
            let fresh = was.is_none();
            let mut live = was.unwrap_or(Live { sprite: s.clone(), pic: None, dot: None, badge: None });
            let q = r.h / 2.0;
            match &s.draw {
                Drawn::Dot(col) => {
                    if live.dot.is_none() {
                        let f = Frame::new(cx.gfx, edge.turn((long * 4.0, deep * 2.0)), 0.0, *col)?;
                        // Part of what is cut off where the glass ends, as that may still be growing.
                        self.root.Children()?.InsertAtTop(&f.visual)?;
                        live.dot = Some(f);
                    }
                    let d = live.dot.as_ref().unwrap();
                    if live.sprite.draw != s.draw {
                        d.color(cx.gfx, *col)?;
                    }
                    d.go(r, q, cx.motion.follow(), cx.motion.content_in())?;
                }
                _ => {
                    let changed = live.sprite.draw != s.draw || live.sprite.r.w != s.r.w;
                    if live.pic.is_none() {
                        let (holder, l) = (cx.gfx.compositor.CreateContainerVisual()?, cx.gfx.layer()?);
                        holder.Children()?.InsertAtTop(&l.visual)?;
                        kids.InsertAtTop(&holder)?;
                        live.pic = Some((holder, l));
                    }
                    let (holder, l) = live.pic.as_ref().unwrap();
                    if fresh || changed || l.stale() {
                        // Twice the pixels where the picture may grow.
                        let more = if s.magnify { 2.0 } else { 1.0 };
                        l.paint(s.r.w, s.r.h, k * more, |p| {
                            let a = p.area();
                            draw_sprite(p, &cx.st.pal, &s.draw, a)
                        })?;
                        l.stretch()?;
                        l.visual.SetSize(Vector2 { X: r.w, Y: r.h })?;
                        holder.SetSize(Vector2 { X: r.w, Y: r.h })?;
                    }
                    if fresh {
                        // It stands on the edge of the screen; the mark turns around its middle.
                        let ground = if s.draw.turns() { (0.5, 0.5) } else { edge.anchor() };
                        l.visual.SetCenterPoint(Vector3 { X: r.w * ground.0, Y: r.h * ground.1, Z: 0.0 })?;
                    }
                    if fresh && s.magnify {
                        let ground = edge.anchor();
                        holder.SetCenterPoint(Vector3 { X: r.w * ground.0, Y: r.h * ground.1, Z: 0.0 })?;
                        if cx.st.cfg.bar.magnify && !cx.motion.reduced {
                            cx.lens.attach(&holder.cast()?, 92.0 * k, cx.st.cfg.bar.grows(), edge.upright())?;
                        }
                    }
                    if self.held.as_deref() != Some(&s.key) {
                        glide(holder, r.x, r.y, cx.motion.follow().filter(|_| !fresh))?;
                    }
                    if fresh && !first {
                        fade(holder, Some(0.0), 1.0, cx.motion.content_in(), Duration::ZERO)?;
                        scale(&l.visual, Some(0.35), 1.0, cx.motion.bounce(), Duration::ZERO)?;
                    }
                }
            }
            live.wear(cx, s)?;
            live.sprite = s.clone();
            self.sprites.insert(s.key.clone(), live);
        }
        let out = cx.motion.popover();
        for (_, l) in old {
            let v: Visual = match (&l.pic, &l.dot) {
                (Some((holder, l)), _) => {
                    zoom(&l.visual, None, 0.4, out)?;
                    holder.cast()?
                }
                (_, Some(d)) => d.visual.cast()?,
                _ => continue,
            };
            fade(&v, None, 0.0, out, Duration::ZERO)?;
            let host = if l.pic.is_some() { &self.above } else { &self.root };
            self.gone.push((host.clone(), v, Instant::now() + out));
        }
        self.out.sprites = list;
        // New ones came in on top.
        self.raise_held()
    }
    fn raise_held(&self) -> Result<()> {
        if let Some((holder, _)) = self.held.as_ref().and_then(|k| self.sprites.get(k)?.pic.as_ref()) {
            let kids = self.above.Children()?;
            kids.Remove(holder)?;
            kids.InsertAtTop(holder)?;
        }
        Ok(())
    }
    /// Hold a sprite under the pointer, in front of the others. `at`: where along the bar its middle is.
    pub fn carry(&mut self, edge: Edge, key: &str, at: f32, k: f32) -> Result<()> {
        if self.held.as_deref() != Some(key) {
            self.held = Some(key.into());
            self.raise_held()?;
        }
        if let Some((l, s)) = self.sprites.get(key).and_then(|l| Some((l.pic.as_ref()?, &l.sprite))) {
            let r = edge.slide(s.r, at - edge.turn((s.r.w, s.r.h)).0 / 2.0);
            glide(&l.0, (r.x * k).round(), (r.y * k).round(), None)?;
        }
        Ok(())
    }

    /// Let a picture feel what happened to it.
    pub fn poke(&self, cx: &Cx, key: &str, p: Poke) -> Result<()> {
        if self.later(key, p) {
            return Ok(());
        }
        let Some((_, l)) = self.sprites.get(key).and_then(|l| l.pic.as_ref()) else { return Ok(()) };
        let up = |by: f32| cx.st.cfg.bar.edge.inward(by * cx.scale);
        let v: Visual = l.visual.cast()?;
        match p {
            _ if cx.motion.reduced => Ok(()),
            Poke::Down => scale(&v, None, 0.8, cx.motion.feedback(), Duration::ZERO),
            Poke::Up => scale(&v, None, 1.0, cx.motion.bounce(), Duration::ZERO),
            Poke::Hop(_) if cx.motion.hop().is_zero() => scale(&v, None, 1.0, cx.motion.bounce(), Duration::ZERO),
            // A smaller hop takes less time.
            Poke::Hop(high) => play::hop(&v, up(high), cx.motion.hop().mul_f32((high / LEAP).sqrt().min(1.0))),
            Poke::Dip => play::dip(&v, up(-7.0), cx.motion.bounce()),
        }
    }
    /// The pictures come out one after another, starting at the pointer. `at` is where along the page that is.
    pub fn emerge(&self, cx: &Cx, at: f32, after: Duration) -> Result<()> {
        let edge = cx.st.cfg.bar.edge;
        let (x, y) = edge.inward(-30.0 * cx.scale);
        for l in self.sprites.values().filter(|l| l.sprite.magnify) {
            let Some((_, p)) = &l.pic else { continue };
            let far = (edge.turn(l.sprite.r.center_point()).0 - at).abs();
            let after = after + cx.motion.wave(far * 2.2);
            let on = cx.motion.emerge((1.0 - far / 400.0).max(0.0));
            let (offset, from) = if edge.upright() { (h!("Offset.X"), x) } else { (h!("Offset.Y"), y) };
            go(&p.visual, offset, on.map(|_| from), 0.0, on, after)?;
            scale(&p.visual, on.map(|_| 0.3), 1.0, on, after)?;
        }
        Ok(())
    }
    /// The mark lies on its side while Start is open.
    pub fn turn(&mut self, cx: &Cx, on: bool) -> Result<()> {
        if std::mem::replace(&mut self.turned, on) == on {
            return Ok(());
        }
        match self.sprites.values().find(|l| l.sprite.draw.turns()).and_then(|l| l.pic.as_ref()) {
            Some((_, l)) => go(&l.visual, h!("RotationAngleInDegrees"), None, if on { 90.0 } else { 0.0 }, cx.motion.panel(), Duration::ZERO),
            None => Ok(()),
        }
    }

    /// A place gives way under the finger and lights up from there; `None` when it is let go.
    pub fn press(&mut self, cx: &Cx, p: Place, at: Option<(f32, f32)>) -> Result<()> {
        let k = cx.scale;
        let frame = match p {
            Place::Chrome(_) => self.hover.as_ref(),
            _ => self.part(p).map(|b| &b.hover),
        };
        if let Some(f) = frame {
            let (by, on) = if at.is_some() { (2.0 * k, cx.motion.feedback()) } else { (0.0, cx.motion.bounce()) };
            f.squeeze(by, on)?;
        }
        if let Some(s) = self.body.as_ref().and_then(|b| b.risen.as_ref()).or(self.risen.as_ref()) {
            s.rise.to(if at.is_some() { -0.3 } else { 1.0 }, if at.is_some() { cx.motion.feedback() } else { cx.motion.bounce() })?;
        }
        let time = cx.motion.bloom();
        let Some(((x, y), (r, q))) = at.zip(self.spot(p).and_then(|s| Some((s.r, s.glow?)))).filter(|_| !time.is_zero()) else { return Ok(()) };
        let c = cx.st.pal.glow;
        let light = c.alpha((c.a * 3.2).min(0.5));
        // Above what is painted, below what moves.
        let (host, above, x, y): (_, Visual, _, _) = match self.part(p) {
            Some(b) => (b.scroller.clone(), b.hover.visual.cast()?, x - b.area.x, y - b.area.y + b.scroll),
            _ => (self.root.clone(), self.chrome.visual.cast()?, x, y),
        };
        let v = play::bloom(cx.gfx, px(r, k), q * k, (x * k, y * k), light, time)?;
        host.Children()?.InsertAbove(&v, &above)?;
        self.gone.push((host, v.cast()?, Instant::now() + time));
        Ok(())
    }

    pub fn drag_icon(&self, cx: &Cx, tile: &smooth_core::start::Tile) -> Result<DragIcon> {
        let layer = cx.gfx.layer()?;
        layer.paint(DRAG_SIZE, DRAG_SIZE, cx.scale, |p| views::start::drag_icon(&Ui::new(p, cx.st, cx.ctx), tile))?;
        layer.visual.SetOpacity(0.85)?;
        self.above.Children()?.InsertAtTop(&layer.visual)?;
        Ok(DragIcon { host: self.above.clone(), layer })
    }

    pub fn levels(&self, v: &[f32; 5], time: Duration) {
        if let Some(w) = &self.wave {
            let _ = w.2.set(v, time);
        }
    }
    /// Cover, title and artist go aside with a hand that is `x` away. Their keys stay. The cover has less room than the words, and is
    /// gone when they are.
    /// The next one comes along beside it, or the one before.
    pub fn pull(&mut self, cx: &Cx, x: f32, on: Option<Spring>) -> Result<()> {
        let from = if x < 0.0 { 1.0 } else { -1.0 };
        for (key, (r, look, reel)) in &mut self.reels {
            if matches!(look, Look::Sign { .. }) || *key == "source" {
                continue;
            }
            let song = if x != 0.0 && reel.alone(from) { cx.st.neighbour(from) } else { None };
            let other = song.and_then(|s| match look {
                Look::Cover { radius, .. } => Some(Look::Cover { picture: s.cover?, radius: *radius, playing: true }),
                Look::Line { style, .. } => Some(Look::Line { text: if *key == "title" { s.title } else { s.artist }, style: *style, runs: false }),
                Look::Sign { .. } => None,
            });
            if let Some(look) = other {
                let at = self.out.moving.iter().find(|m| m.key == *key).map_or(rect(0.0, 0.0, r.w / cx.scale, r.h / cx.scale), |m| m.r);
                reel.beside(picture(cx, &Moving { key, r: at, look }, *r)?, from)?;
            }
            // All of them have gone as far as they are wide when the hand has gone as far as it has to.
            reel.pull(x * r.w * Reel::APART / swipe::SONG.0, on)?;
        }
        Ok(())
    }
    /// Where the song and its keys are.
    pub fn song_area(&self) -> Option<Rect> {
        self.out.moving.iter().map(|m| m.r).reduce(|a, b| {
            let (x, y) = (a.x.min(b.x), a.y.min(b.y));
            rect(x, y, a.right().max(b.right()) - x, a.bottom().max(b.bottom()) - y)
        })
    }
    pub fn has_wave(&self) -> bool {
        self.wave.is_some()
    }

    /// What is at a point of the page. Later spots lie on top of earlier ones.
    pub fn hit(&self, x: f32, y: f32) -> Option<Place> {
        for (b, place) in [(&self.body, Place::Body as fn(usize) -> Place), (&self.day, Place::Day)] {
            if let Some(b) = b.as_ref().filter(|b| b.area.contains(x, y)) {
                let (bx, by) = (x - b.area.x, y - b.area.y + b.scroll);
                return b.out.spots.iter().rposition(|s| s.takes(bx, by)).map(place);
            }
        }
        self.out.spots.iter().rposition(|s| s.takes(x, y)).map(Place::Chrome)
    }
    /// Grid position including the gutters, in the same coordinates as the painted cells.
    pub fn pin_cell(&self, x: f32, y: f32) -> Option<Zone> {
        let b = self.body.as_ref().filter(|b| b.area.contains(x, y))?;
        let (x, y) = (x - b.area.x, y - b.area.y + b.scroll);
        let (i, r) = b.out.pin_cells.iter().enumerate().find(|(_, r)| r.contains(x, y))?;
        let along = (x - r.x) / r.w;
        Some(Zone::at(i, if b.rtl { 1.0 - along } else { along }, (y - r.y) / r.h))
    }
    pub fn spot(&self, p: Place) -> Option<&Spot> {
        match p {
            Place::Chrome(i) => self.out.spots.get(i),
            Place::Body(i) | Place::Day(i) => self.part(p)?.out.spots.get(i),
        }
    }
    /// Where a spot is on the page, scrolling included.
    pub fn place(&self, p: Place) -> Option<Rect> {
        let r = self.spot(p)?.r;
        Some(self.part(p).map_or(r, |b| r.offset(b.area.x, b.area.y - b.scroll)))
    }
    /// Whether a place can be seen, or has been scrolled away. `r` is where it is on the page.
    pub fn in_view(&self, p: Place, r: Rect) -> bool {
        self.part(p).is_none_or(|b| r.bottom() > b.area.y + 2.0 && r.y < b.area.bottom() - 2.0)
    }
    /// All places in reading order: what is above a scrolled part, the part itself, the rest.
    pub fn order(&self) -> Vec<Place> {
        let mut chrome: Vec<usize> = (0..self.out.spots.len()).collect();
        let mut all = vec![];
        for (b, place) in [(&self.body, Place::Body as fn(usize) -> Place), (&self.day, Place::Day)] {
            let Some(b) = b else { continue };
            let (top, bottom) = chrome.into_iter().partition(|i| self.out.spots[*i].r.y < b.area.y);
            chrome = bottom;
            all.extend(Vec::into_iter(top).map(Place::Chrome).chain((0..b.out.spots.len()).map(place)));
        }
        all.extend(chrome.into_iter().map(Place::Chrome));
        all
    }
    /// The place of a field's text on the page and the size of its letters.
    pub fn edit(&self, f: Field) -> Option<(Rect, f32)> {
        let find = |o: &Out| o.edits.iter().find(|e| e.0 == f).map(|e| (e.1, e.2));
        find(&self.out).or_else(|| {
            let b = self.body.as_ref()?;
            find(&b.out).map(|(r, s)| (r.offset(b.area.x, b.area.y - b.scroll), s))
        })
    }
    /// The caret on the page, for input methods.
    pub fn caret(&self) -> Option<Rect> {
        self.out.caret.or_else(|| {
            let b = self.body.as_ref()?;
            b.out.caret.map(|r| r.offset(b.area.x, b.area.y - b.scroll))
        })
    }

    /// Whether the pointer has to stay at `p` before that lights up.
    pub fn lights_later(&self, p: Option<Place>) -> bool {
        let shown = |p: Option<Place>| p.filter(|p| self.spot(*p).is_some_and(|s| s.glow.is_some())).and_then(|p| self.place(p));
        only_passing(shown(self.lit), shown(p))
    }
    pub fn hover(&mut self, cx: &Cx, w: &What, p: Option<Place>) -> Result<()> {
        self.lit = p;
        let k = cx.scale;
        let glow = p.and_then(|p| self.spot(p).filter(|s| !self.swells(cx, s)).and_then(|s| Some((p, s.r, s.glow?))));
        let spring = hover_spring(cx.motion, w);
        let time = cx.motion.content_in().mul_f32(if matches!(w, What::Menu(_)) { 0.22 } else { 0.35 });
        match glow {
            Some((Place::Chrome(_), r, q)) => {
                if self.hover.is_none() {
                    let f = hover(cx, (self.size.w, self.size.h), None)?;
                    self.root.Children()?.InsertAbove(&f.visual, &self.chrome.visual)?;
                    self.hover = Some(f);
                }
                let f = self.hover.as_ref().unwrap();
                let r = px(r, k);
                f.go(r, q * k, spring, time)?;
            }
            Some((p, r, q)) => {
                if let Some(b) = self.part(p) {
                    let r = px(r, k);
                    b.hover.go(r, q * k, spring, time)?;
                }
            }
            None => {}
        }
        let on = glow.map(|g| g.0);
        if let Some(f) = self.hover.as_ref().filter(|_| !matches!(on, Some(Place::Chrome(_)))) {
            f.hide(time)?;
        }
        if let Some(b) = self.body.as_ref().filter(|_| !matches!(on, Some(Place::Body(_)))) {
            b.hover.hide(time)?;
        }
        if let Some(b) = self.day.as_ref().filter(|_| !matches!(on, Some(Place::Day(_)))) {
            b.hover.hide(time)?;
        }
        self.raise(cx, w, on)
    }
    /// Take away what has come up from that icon, which goes elsewhere. Whether there was any.
    pub fn lower(&mut self, icon: &(Rect, IconRef)) -> Result<bool> {
        for slot in [Some(&mut self.risen), self.body.as_mut().map(|b| &mut b.risen)].into_iter().flatten() {
            if let Some(s) = slot.take_if(|s| s.icon == *icon) {
                return s.host.Children()?.Remove(&s.rise.visual).map(|_| true);
            }
        }
        Ok(false)
    }
    /// Whether its picture grows under the pointer. That says enough: as on the Dock there is nothing around it then, which
    /// could only be too small for it, and the dot below stays.
    fn swells(&self, cx: &Cx, s: &Spot) -> bool {
        let grows = cx.st.cfg.bar.magnify && !cx.motion.reduced && cx.st.pal.edge.is_none();
        grows && s.pic.as_ref().is_some_and(|k| self.sprites.get(k).is_some_and(|l| l.sprite.magnify))
    }
    /// The icon of a place comes up from it, and the one before goes back.
    fn raise(&mut self, cx: &Cx, w: &What, p: Option<Place>) -> Result<()> {
        let flies = |i: &(Rect, IconRef)| self.away.iter().chain(self.body.iter().flat_map(|b| &b.away)).any(|a| a == i);
        let icon = p.and_then(|p| self.spot(p)?.icon.clone()).filter(|i| !flies(i));
        let in_list = matches!(p, Some(Place::Body(_)));
        if let Some(b) = &mut self.body {
            b.raise(cx, w, icon.as_ref().filter(|_| in_list), &mut self.gone)?;
        }
        let Some(plate) = &self.hover else { return Ok(()) };
        for r in Risen::swap(&mut self.risen, cx, icon.as_ref().filter(|_| !in_list), &self.root, plate, &mut self.gone)? {
            self.patch(cx, w, r.inset(-Risen::RIM, -Risen::RIM)).map(drop)?;
        }
        Ok(())
    }

    /// The pointer is there on the page, and the light under it goes along.
    pub fn light(&self, x: f32, y: f32, k: f32) -> Result<()> {
        self.hover.as_ref().map_or(Ok(()), |f| f.light(x * k, y * k))?;
        [&self.body, &self.day].into_iter().flatten().try_for_each(|b| b.hover.light((x - b.area.x) * k, (y - b.area.y) * k))
    }

    /// The frame that shows where the keyboard is.
    pub fn focus(&mut self, cx: &Cx, w: &What, p: Option<Place>) -> Result<()> {
        if let Some(f) = &self.focus {
            f.hide(Duration::ZERO)?;
        }
        for f in [&self.body, &self.day].into_iter().flatten().filter_map(|b| b.focus.as_ref()) {
            f.hide(Duration::ZERO)?;
        }
        let Some((p, r, q)) = p.and_then(|p| self.spot(p).map(|s| (p, s.r, s.glow.unwrap_or(10.0)))) else { return Ok(()) };
        let k = cx.scale;
        let make = |w: f32, h: f32| Frame::new(cx.gfx, (w, h), (2.0 * k).round(), cx.st.pal.text);
        match p {
            Place::Chrome(_) => {
                if self.focus.is_none() {
                    let f = make(self.size.w, self.size.h)?;
                    self.root.Children()?.InsertAtTop(&f.visual)?;
                    self.focus = Some(f);
                }
                self.focus.as_ref().unwrap().go(px(r, k), q * k, None, Duration::ZERO)
            }
            Place::Body(_) | Place::Day(_) => {
                if matches!(p, Place::Body(_)) {
                    self.settle_flock(cx, w)?;
                }
                let Some(b) = (if matches!(p, Place::Day(_)) { &mut self.day } else { &mut self.body }) else { return Ok(()) };
                if b.focus.is_none() {
                    let f = make(b.area.w * k, b.total * k)?;
                    b.scroller.Children()?.InsertAtTop(&f.visual)?;
                    b.focus = Some(f);
                }
                b.focus.as_ref().unwrap().go(px(r, k), q * k, None, Duration::ZERO)?;
                b.show(cx, w, r)
            }
        }
    }

    /// Anything still flying into the list lands before scrolling: `glass.flock` is unclipped and moves with `scroller`,
    /// so scrolling while app icons are still in flight would carry them out above the panel.
    fn settle_flock(&mut self, cx: &Cx, w: &What) -> Result<()> {
        if !self.flock.is_empty() {
            self.land(cx, w, None)?;
        }
        Ok(())
    }

    /// Bring what is selected in the scrolled part into view.
    pub fn reveal(&mut self, cx: &Cx, w: &What) -> Result<()> {
        let Some(r) = self.body.as_ref().and_then(|b| b.out.ring.map(|(r, _)| r)) else { return Ok(()) };
        self.settle_flock(cx, w)?;
        match &mut self.body {
            Some(b) => b.show(cx, w, r),
            None => Ok(()),
        }
    }
    /// Scroll to a height in the list. Returns the first app from there on.
    pub fn jump(&mut self, cx: &Cx, w: &What, y: f32) -> Result<Option<Place>> {
        if self.body.is_none() {
            return Ok(None);
        }
        self.settle_flock(cx, w)?;
        let Some(b) = &mut self.body else { return Ok(None) };
        b.go(cx, w, y, cx.motion.follow().map(|s| Spring::new(s.omega, 1.0)))?;
        Ok(b.out.spots.iter().position(|s| s.r.y >= y && matches!(s.act, Act::Launch(_) | Act::AppFolder(_))).map(Place::Body))
    }
    /// Bring row `i` of the list of the day into view.
    pub fn reveal_event(&mut self, cx: &Cx, w: &What, i: usize) -> Result<()> {
        match &mut self.day {
            Some(b) => b.show(cx, w, views::day_row(b.area.w, i)),
            None => Ok(()),
        }
    }
    /// Returns whether there was anything to scroll. The list of the day scrolls when the pointer is on it,
    /// the other one from anywhere on the page.
    pub fn scroll(&mut self, cx: &Cx, w: &What, at: Option<(f32, f32)>, turn: crate::win::Wheel) -> Result<bool> {
        // A touchpad brings its own momentum. A slower spring on top would let the list trail behind the fingers.
        let spring = if turn.fine { cx.motion.glide() } else { cx.motion.wheel() };
        let on_day = self.day.as_ref().is_some_and(|b| b.limit() > 0.0 && at.is_some_and(|(x, y)| b.area.contains(x, y)));
        if !on_day {
            if let Some(b) = self.body.as_ref().filter(|b| b.limit() > 0.0) {
                let next = (b.scroll + turn.distance(crate::win::wheel_lines(), b.area.h)).clamp(0.0, b.limit());
                if next != b.scroll {
                    self.settle_flock(cx, w)?;
                }
            }
        }
        match self.list(at) {
            Some(b) => b.go(cx, w, b.scroll + turn.distance(crate::win::wheel_lines(), b.area.h), spring).map(|_| true),
            None => Ok(false),
        }
    }
    fn list(&mut self, at: Option<(f32, f32)>) -> Option<&mut Body> {
        let day = self.day.as_mut().filter(|b| b.limit() > 0.0 && at.is_some_and(|(x, y)| b.area.contains(x, y)));
        day.or(self.body.as_mut()).filter(|b| b.limit() > 0.0)
    }
    /// The same with a finger that came down at `at`.
    pub fn finger(&mut self, cx: &Cx, w: &What, at: Option<(f32, f32)>, does: Pull) -> Result<bool> {
        let on_day = self.day.as_ref().is_some_and(|b| b.limit() > 0.0 && at.is_some_and(|(x, y)| b.area.contains(x, y)));
        if !on_day && !matches!(does, Pull::Stop) && self.body.as_ref().is_some_and(|b| b.limit() > 0.0) {
            self.settle_flock(cx, w)?;
        }
        match (self.list(at), does) {
            (None, _) => Ok(false),
            (Some(b), Pull::Stop) => b.stop(cx, w),
            (Some(b), Pull::By(d)) => b.go(cx, w, b.scroll + d, None).map(|_| true),
            (Some(b), Pull::Push(speed)) => b.push(cx, w, speed).map(|_| true),
        }
    }
    /// The edge a list is dragged by, if that is where the point is: how far down the mark it is held.
    pub fn edge(&self, x: f32, y: f32) -> Option<f32> {
        let b = self.body.as_ref().filter(|b| b.limit() > 0.0)?;
        let ((top, h), down) = (b.marked(), y - b.area.y);
        let on = rect(if b.rtl { b.area.x } else { b.area.right() - GRIP }, b.area.y, GRIP, b.area.h).contains(x, y);
        on.then(|| if (top..=top + h).contains(&down) { down - top } else { h / 2.0 })
    }
    /// The pointer has come to that edge, or left it.
    pub fn hold(&mut self, cx: &Cx, on: bool) -> Result<()> {
        let Some(b) = &mut self.body else { return Ok(()) };
        b.held = on;
        b.mark(cx.scale)?;
        fade(&b.thumb, None, on as u8 as f32, cx.motion.content_in(), Duration::ZERO)
    }
    /// Scroll until the mark is at `top`.
    pub fn drag(&mut self, cx: &Cx, w: &What, top: f32) -> Result<()> {
        if self.body.is_none() {
            return Ok(());
        }
        self.settle_flock(cx, w)?;
        let Some(b) = &mut self.body else { return Ok(()) };
        let room = (b.area.h - b.marked().1).max(1.0);
        b.go(cx, w, (top - b.area.y) / room * b.limit(), None)
    }

    fn enter(&self, motion: Motion, (ax, ay): (f32, f32)) -> Result<()> {
        let into = motion.content_in();
        if !into.is_zero() {
            for v in [&self.root, &self.above] {
                fade(v, Some(0.0), 1.0, into.mul_f32(0.7), Duration::ZERO)?;
                v.SetCenterPoint(Vector3 { X: self.size.w * ax, Y: self.size.h * ay, Z: 0.0 })?;
                zoom(v, Some(0.95), 1.0, into * 2)?;
            }
        }
        Ok(())
    }
    fn leave(&self, time: Duration) -> Result<()> {
        fade(&self.root, None, 0.0, time, Duration::ZERO)?;
        fade(&self.above, None, 0.0, time, Duration::ZERO)
    }
    /// The island becomes a panel: what was on it grows with the glass as it goes.
    fn go_along(&self, glass: &Glass, time: Duration) -> Result<()> {
        for v in [&self.root, &self.above] {
            glass.swell(v, self.size.w, self.size.h)?;
            fade(v, None, 0.0, time, Duration::ZERO)?;
        }
        Ok(())
    }
    /// Come out of a tile of another page, or go back into it. `tile`: where that is on this page, in pixels, and how round.
    fn pass(&mut self, cx: &Cx, glass: &Glass, tile: (Rect, f32), out: bool, on: Spring) -> Result<()> {
        let (fresh, time) = (self.door.is_none(), cx.motion.content_in());
        if fresh {
            let door = Door::new(&[&self.root, &self.above], (self.size.w, self.size.h), cx.st.pal.card, &glass.content)?;
            glass.pin(&door.plate.cast()?, self.size.w, self.size.h)?;
            self.door = Some((door, Instant::now()));
        }
        let Some((door, until)) = &mut self.door else { return Ok(()) };
        door.go(tile, glass.target().radius, out, fresh, on)?;
        *until = Instant::now() + Duration::from_secs_f32(on.settle(0.002));
        // The plate of the tile goes as the page comes, and the other way round.
        fade(&door.plate, (out && fresh).then_some(1.0), if out { 0.0 } else { 1.0 }, if out { time * 2 } else { time / 2 }, Duration::ZERO)?;
        for v in [&self.root, &self.above] {
            fade(v, (out && fresh).then_some(0.0), if out { 1.0 } else { 0.0 }, time, Duration::ZERO)?;
        }
        Ok(())
    }
    fn open_door(&mut self) {
        if let Some((d, _)) = self.door.take() {
            d.open();
        }
    }
    /// The widest tile that opens this.
    fn tile_of(&self, w: &What) -> Option<(Rect, f32)> {
        let opens = self.out.spots.iter().filter(|s| matches!(&s.act, Act::Open(o) | Act::Toggle(o) if o == w));
        opens.max_by(|a, b| a.r.w.total_cmp(&b.r.w)).and_then(|s| Some((s.r, s.glow?)))
    }
    /// The panel goes back into its island. What was in it goes along, and what is on the island comes once there is no room
    /// for the other any more.
    fn give_way(&self, next: &Page, glass: &Glass, time: Duration) -> Result<()> {
        for v in [&self.root, &self.above] {
            glass.shrink(v, self.size.w, self.size.h, next.size.h)?;
        }
        for v in [&next.root, &next.above] {
            fade(v, Some(0.0), 1.0, time.mul_f32(0.4), time.mul_f32(0.3))?;
        }
        Ok(())
    }
    /// All of it is as large as the glass is, and there as far as that is open, whichever way it goes.
    fn go_with(&mut self, glass: &Glass, small: f32) -> Result<()> {
        // Its lower edge would go on its own way.
        if self.foot.is_some() {
            self.whole(glass)?;
        }
        [&self.root, &self.above].into_iter().try_for_each(|v| glass.shrink(v, self.size.w, self.size.h, small))
    }
    /// It stays as it is from now on, whatever the glass does.
    fn stand(&self) -> Result<()> {
        for v in [&self.root, &self.above] {
            v.StopAnimation(h!("Scale"))?;
            v.SetScale(Vector3 { X: 1.0, Y: 1.0, Z: 1.0 })?;
            put(v, h!("Opacity"), 1.0)?;
        }
        Ok(())
    }
    fn remove(&self, glass: &Glass) {
        if let Some((d, _)) = &self.door {
            d.open();
        }
        let _ = glass.content.Children().and_then(|c| c.Remove(&self.root));
        let _ = glass.above.Children().and_then(|c| c.Remove(&self.above));
    }
    fn tick(&mut self, now: Instant) -> Option<Instant> {
        // Touching the compositor without need would wake this thread again, forever.
        self.gone.retain(|(host, v, t)| {
            if now >= *t {
                let _ = host.Children().and_then(|c| c.Remove(v));
            }
            now < *t
        });
        self.strays.retain(|s| now < s.1);
        if self.door.as_ref().is_some_and(|d| now >= d.1) {
            self.open_door();
        }
        let lists = || [&self.body, &self.day].into_iter().flatten();
        let fades = lists().flat_map(|b| b.strips.values()).chain([&self.chrome]).filter_map(|l| l.tick(now));
        let glides = lists().map(|b| &b.gliders).chain([&self.gliders]).filter_map(|g| g.tick(now));
        self.gone.iter().map(|g| g.2).chain(self.strays.iter().map(|s| s.1)).chain(self.landing()).chain(self.door.as_ref().map(|d| d.1)).chain(fades).chain(glides).min()
    }
}

/// Where a panel comes out of an island as a drop.
pub struct Spout {
    pub drop: Shape,
    pub mouth: Mouth,
}
impl Spout {
    /// One for all numbers of the glass, and another for the way out of the island.
    fn springs(&self, all: Option<Spring>, out: Option<Spring>) -> [Option<Spring>; 5] {
        let mut s = [all; 5];
        s[(self.mouth.inward.0 == 0.0) as usize] = out;
        s
    }
}

pub struct Surface {
    pub what: What,
    key: views::Key,
    /// The list under the chrome changed since anyone asked: places have new numbers.
    pub swapped: bool,
    pub glass: Glass,
    pub page: Page,
    old: Vec<(Page, Instant)>,
    /// Where it is or is heading, in units of the interface.
    pub rect: Rect,
    /// How high the drop was, as long as its page is as large as the glass, see `drip`.
    dripped: Option<f32>,
}

impl Surface {
    /// `anchor`: the point that stays while the glass grows.
    pub fn new(cx: &Cx, style: &GlassStyle, overlay: (f32, f32), what: &What, r: Rect, anchor: (f32, f32)) -> Result<Surface> {
        let glass = Glass::new(cx.gfx, overlay)?;
        if matches!(what, What::Menu(_) | What::StartFolder(_) | What::Short) {
            glass.over()?;
        }
        glass.style(style, &cx.st.pal)?;
        glass.set_anchor(anchor.0, anchor.1)?;
        let mut s = Surface { what: what.clone(), key: views::key(cx.st, what, cx.ctx.monitor), swapped: false, page: Page::new(cx, &glass)?, glass, old: vec![], rect: r, dripped: None };
        s.glass.move_to(s.shape(cx, r), None)?;
        s.page.opens = Page::grows(cx, what);
        s.page.paint(cx, &s.glass, what, r, false)?;
        Ok(s)
    }
    fn shape(&self, cx: &Cx, r: Rect) -> Shape {
        Shape { rect: px(r, cx.scale), radius: views::radius(cx.st, &self.what, (r.w, r.h)) * cx.scale }
    }
    /// Find the icon on the current page, including its scroll offset and monitor scale.
    pub fn folder_icon(&self, id: u32, scale: f32) -> Option<Shape> {
        let body = self.page.body.as_ref()?;
        let index = body.out.spots.iter().position(|s| matches!(s.act, Act::StartTile(Tile::Folder(f)) if f == id))?;
        let at = Place::Body(index);
        let icon = views::start::tile_icon(self.page.place(at)?);
        self.page.in_view(at, icon).then(|| Shape { rect: px(icon.offset(self.rect.x, self.rect.y), scale), radius: views::start::FOLDER_RADIUS * scale })
    }
    /// Go to the middle that it is to grow from, faster than it grows; at once without a spring.
    pub fn centre(&self, x: f32, scale: f32, on: Option<Spring>) -> Result<()> {
        let to = self.glass.target();
        let x = (x * scale - to.rect.w / 2.0).round();
        self.glass.move_to(Shape { rect: rect(x, to.rect.y, to.rect.w, to.rect.h), ..to }, on)
    }
    pub fn unfold(&self, cx: &Cx, icon: Option<Shape>) -> Result<()> {
        if self.glass.leaving() {
            // Reverse both fades and the shape spring without jumping back to the icon.
            for v in [&self.page.root, &self.page.above] {
                fade(v, None, 1.0, cx.motion.content_in(), Duration::ZERO)?;
            }
        } else {
            if let Some(from) = icon.filter(|_| !cx.motion.reduced) {
                self.glass.move_to(from, None)?;
            }
            self.page.enter(cx.motion, self.glass.anchor())?;
        }
        self.glass.move_to(self.shape(cx, self.rect), cx.motion.panel())?;
        self.glass.fade_in(cx.motion.content_in())
    }
    /// Whether one of two pages is behind a tile of the other: where that is on it, and whether it comes out.
    fn door(&self, cx: &Cx, old: &What, new: &What, next: &Page) -> Option<((Rect, f32), bool)> {
        let main = What::Quick(Quick::Main);
        let (from, to, what, comes) = match (old, new) {
            (o, What::Quick(_)) if *o == main => (&self.page, next, new, true),
            (What::Quick(_), n) if *n == main => (next, &self.page, old, false),
            _ => return None,
        };
        let (r, round) = from.tile_of(what)?;
        let (ax, ay) = self.glass.anchor();
        let r = px(r, cx.scale).offset((to.size.w - from.size.w) * ax, (to.size.h - from.size.h) * ay);
        Some(((r, round * cx.scale), comes))
    }
    /// The page has another size now. On its way it goes on as large as the glass is, and else it is left alone.
    fn regrow(&mut self, sized: bool) -> Result<()> {
        if sized {
            self.page.open_door();
        }
        match self.dripped.filter(|_| sized) {
            Some(small) if !self.glass.settled(Instant::now()) => self.page.go_with(&self.glass, small),
            Some(_) => {
                self.dripped = None;
                self.page.stand()
            }
            None => Ok(()),
        }
    }
    /// A drop swells out of an island, leaves it and becomes this. On its way back it turns around where it is. `host`: what
    /// lies above both.
    pub fn drip(&mut self, cx: &Cx, from: &Spout, host: &ContainerVisual) -> Result<()> {
        let again = self.glass.leaving();
        if !again {
            self.glass.joined(from.mouth, cx.scale, host)?;
            self.glass.move_to(from.drop, None)?;
        }
        let small = from.drop.rect;
        self.dripped = Some(small.h);
        self.page.go_with(&self.glass, small.h)?;
        self.page.rise(cx, &self.what, &self.glass, small, again)?;
        // It is out before it is wide, or it would not be a drop.
        self.glass.send(self.shape(cx, self.rect), from.springs(cx.motion.panel(), cx.motion.feedback()))?;
        self.glass.fade_in(cx.motion.content_out() / 2)
    }
    /// And back into it.
    pub fn drain(&mut self, cx: &Cx, to: &Spout) -> Result<()> {
        let small = to.drop.rect;
        self.page.go_with(&self.glass, small.h)?;
        self.page.fall(cx, small)?;
        // It is small before it is there.
        self.glass.send(to.drop, to.springs(cx.motion.retreat(), cx.motion.sink()))?;
        let time = self.glass.left(Instant::now());
        self.glass.fade_out(time)?;
        fade_late(&self.glass.root, 0.0, time, Duration::ZERO)
    }
    pub fn fold(&self, motion: Motion, icon: Option<Shape>) -> Result<()> {
        let out = motion.content_out();
        // When Start itself is going away, the icon is no longer there.
        let Some(to) = icon else { return self.glass.fade_out(out) };
        self.page.leave(out)?;
        self.glass.move_to(to, motion.retreat())?;
        self.glass.fade_out(self.glass.left(Instant::now()))
    }
    /// Show `what` at `r`. Paints only when `dirty` touches what is shown.
    pub fn update(&mut self, cx: &Cx, what: &What, r: Rect, dirty: u32, spring: Option<Spring>) -> Result<()> {
        let key = views::key(cx.st, what, cx.ctx.monitor);
        let mut change = views::change(&self.key, &key);
        let other = self.what != *what;
        // It can only be painted once more if it would still show the same.
        let was = Some(self.what.clone()).filter(|w| views::change(&self.key, &views::key(cx.st, w, cx.ctx.monitor)) == views::Change::InPlace);
        let island = |w: &What| matches!(w, What::Island(_));
        let turns = island(&self.what) != island(what);
        // The words of a bubble that stays where it is simply change.
        let stays = matches!(what, What::Tip(_)) && (self.rect.cx() - r.cx()).abs() < 1.0 && self.rect.y == r.y;
        if change == views::Change::InPlace && other && !stays {
            change = views::Change::Page;
        }
        let back = matches!(self.what, What::Quick(_)) && *what == What::Quick(Quick::Main);
        let old = std::mem::replace(&mut self.what, what.clone());
        let sized = (px(r, cx.scale).w, px(r, cx.scale).h) != (self.page.size.w, self.page.size.h);
        if change == views::Change::Content {
            // The chrome is painted again where it stands; only the list cross-fades.
            self.key = key;
            self.swapped = true;
            self.page.paint(cx, &self.glass, what, r, true)?;
            self.regrow(sized)?;
            self.page.redirect(cx, what, &self.glass)?;
        } else if change == views::Change::Page {
            self.key = key;
            self.dripped = None;
            let ring = self.page.ring.as_ref().and_then(|f| f.at());
            let mut next = Page::new(cx, &self.glass)?;
            // Back from one of its pages it is no new panel.
            next.opens = Page::grows(cx, what) && !back;
            if was.is_some() {
                next.gliders.1 = LINES.iter().filter(|k| self.page.line(k).is_some()).map(|k| k.to_string()).collect();
            }
            let mut fill = || -> Result<()> {
                // The selection frame crosses over from the old page.
                if let Some(at) = ring {
                    let f = selection(cx, &next.root.Children()?, (px(r, cx.scale).w, px(r, cx.scale).h), self.page.out.plate)?;
                    f.go(at, 12.0 * cx.scale, None, Duration::ZERO)?;
                    next.size = px(r, cx.scale);
                    self.glass.pin(&next.root, next.size.w, next.size.h)?;
                    self.glass.pin(&next.above, next.size.w, next.size.h)?;
                    next.ring = Some(f);
                }
                next.paint(cx, &self.glass, what, r, false)
            };
            // Half a page must not stay behind.
            fill().inspect_err(|_| next.remove(&self.glass))?;
            next.fly_from(cx, what, &mut self.page, was.as_ref(), &self.glass, spring.filter(|_| turns)).inspect_err(|_| next.remove(&self.glass))?;
            // One that is still on its way back would grow again with the glass.
            for (p, _) in &self.old {
                p.leave(cx.motion.content_out())?;
            }
            let closes = spring.filter(|_| matches!(what, What::Island(_) | What::News | What::Short) && next.size.h < self.page.size.h);
            let opens = turns && closes.is_none() && spring.is_some() && self.page.size.h < next.size.h;
            let door = spring.and_then(|on| self.door(cx, &old, what, &next).map(|d| (d, on)));
            let out =
                if door.is_some() { cx.motion.content_in() } else { closes.map_or(if opens { cx.motion.content_in() } else { cx.motion.content_out() }, |s| Duration::from_secs_f32(s.settle(0.02))) };
            // The pages change places even if they do not move: one of them would stay for good.
            let done = match closes {
                _ if door.is_some() => {
                    let ((tile, comes), on) = door.unwrap();
                    if comes {
                        self.page.leave(out).and(next.pass(cx, &self.glass, tile, true, on))
                    } else {
                        next.enter(cx.motion, self.glass.anchor()).and(self.page.pass(cx, &self.glass, tile, false, on))
                    }
                }
                Some(_) => self.page.give_way(&next, &self.glass, out),
                None if opens => next.enter(cx.motion, self.glass.anchor()).and(self.page.go_along(&self.glass, out)),
                None => next.enter(cx.motion, self.glass.anchor()).and(self.page.leave(out)),
            };
            self.old.push((std::mem::replace(&mut self.page, next), Instant::now() + out));
            done?;
        } else if sized || other || dirty & views::topics(what) != 0 {
            self.page.paint(cx, &self.glass, what, r, false)?;
            self.regrow(sized)?;
            self.page.redirect(cx, what, &self.glass)?;
        }
        self.rect = r;
        self.glass.move_to(self.shape(cx, r), spring)
    }
    /// Come to its place from there.
    pub fn slide_in(&self, cx: &Cx, from: Rect) -> Result<()> {
        self.glass.move_to(self.shape(cx, from), None)?;
        self.glass.fade_in(cx.motion.content_in())?;
        self.glass.move_to(self.shape(cx, self.rect), cx.motion.song())
    }
    /// Go there and be gone.
    pub fn slide_out(&self, cx: &Cx, to: Rect) -> Result<()> {
        let time = cx.motion.sinking();
        self.glass.move_to(self.shape(cx, to), cx.motion.sink())?;
        self.glass.fade_out(time)?;
        fade_late(&self.glass.root, 0.0, time, Duration::ZERO)
    }
    /// Go there as fast as it was going under a hand, in units of the interface per second.
    pub fn throw(&mut self, cx: &Cx, r: Rect, spring: Option<Spring>, speed: (f32, f32)) -> Result<()> {
        self.rect = r;
        self.glass.throw(self.shape(cx, r), spring, (speed.0 * cx.scale, speed.1 * cx.scale))
    }
    /// Whether it would be about something else now.
    pub fn stale(&self, cx: &Cx) -> bool {
        views::change(&self.key, &views::key(cx.st, &self.what, cx.ctx.monitor)) == views::Change::Page
    }
    /// Colours or sizes changed: start over. Another look fades in, and also while the last one still does, as Windows may tell of
    /// one change several times. Under a slider that is dragged it has to be there at once.
    pub fn redo(&mut self, cx: &Cx, style: &GlassStyle) -> Result<()> {
        self.glass.style(style, &cx.st.pal)?;
        let soft = !cx.motion.reduced && !cx.st.sliding;
        if !soft {
            self.old.drain(..).for_each(|(p, _)| p.remove(&self.glass));
        }
        let mut next = Page::new(cx, &self.glass)?;
        next.paint(cx, &self.glass, &self.what, self.rect, false).inspect_err(|_| next.remove(&self.glass))?;
        if let (Some(b), Some(old)) = (&mut next.body, &self.page.body) {
            b.resume(cx, &self.what, old.scroll).inspect_err(|_| next.remove(&self.glass))?;
        }
        if let (Some(b), Some(old)) = (&mut next.day, &self.page.day) {
            b.resume(cx, &self.what, old.scroll)?;
        }
        if soft && next.size == self.page.size {
            let time = smooth_compose::liquid::THEME;
            for v in [&next.root, &next.above] {
                fade(v, Some(0.0), 1.0, time, Duration::ZERO)?;
            }
            let old = std::mem::replace(&mut self.page, next);
            // It stays until the new one covers it. What looks the same on both, such as an icon, would be half gone in between.
            for v in [&old.root, &old.above] {
                fade(v, None, 0.0, time / 2, time)?;
            }
            self.old.push((old, Instant::now() + time * 3 / 2));
        } else {
            std::mem::replace(&mut self.page, next).remove(&self.glass);
        }
        Ok(())
    }
    /// A point of the overlay as a point of the page, if it is on this glass.
    pub fn local(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        self.rect.contains(x, y).then_some((x - self.rect.x, y - self.rect.y))
    }
    /// Pictures that fly to this page and are there by now become part of it. Whether there were any.
    pub fn land(&mut self, cx: &Cx, now: Instant) -> Result<bool> {
        if self.page.landing().is_none_or(|t| t > now) {
            return Ok(false);
        }
        let what = self.what.clone();
        self.page.land(cx, &what, Some(now))
    }
    pub fn tick(&mut self, now: Instant) -> Option<Instant> {
        let glass = &self.glass;
        self.old.retain(|(p, t)| {
            if now >= *t {
                p.remove(glass);
            }
            now < *t
        });
        if self.page.foot.is_some() && self.glass.settled(now) {
            let _ = self.page.whole(&self.glass);
        }
        let a = self.page.foot.as_ref().map(|_| now + self.glass.left(now)).into_iter().chain(self.glass.tick(now).ok().flatten()).min();
        let b = self.page.tick(now);
        self.old.iter().map(|o| o.1).chain(a).chain(b).min()
    }
}

#[cfg(test)]
fn hover_neighbors(a: Rect, r: Rect) -> bool {
    // Rounding both edges in px can give equal logical slots widths one pixel apart.
    let dx = (a.cx() - r.cx()).abs();
    let dy = (a.cy() - r.cy()).abs();
    (a.w - r.w).abs() <= 1.0 && dx.min(dy) < 1.0 && dx.hypot(dy) < r.w.max(r.h) * 1.6
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tray_hover_slides_in_both_directions_at_110_dpi() {
        let [a, b, c] = [5.0, 37.0, 69.0].map(|x| px(rect(x, 0.0, 32.0, 32.0), 110.0 / 96.0));
        for (from, to) in [(a, b), (b, a), (b, c), (c, b)] {
            assert!(hover_neighbors(from, to));
        }
        assert!(!hover_neighbors(a, c));
        assert!(!hover_neighbors(a, b.offset(0.0, 2.0)));
        assert!(!hover_neighbors(a, rect(b.x, b.y, a.w + 2.0, b.h)));
    }
    #[test]
    fn the_light_goes_from_key_to_key_and_not_to_what_is_around_them() {
        let (pill, prev, play) = (rect(0.0, 0.0, 250.0, 42.0), rect(150.0, 6.0, 30.0, 30.0), rect(190.0, 6.0, 30.0, 30.0));
        assert!(!only_passing(None, Some(pill)), "from outside at once");
        assert!(!only_passing(Some(pill), Some(prev)) && !only_passing(Some(prev), Some(play)));
        assert!(only_passing(Some(prev), Some(pill)));
        assert!(only_passing(Some(prev), None), "between keys on bare glass");
        assert!(!only_passing(Some(prev), Some(prev)) && !only_passing(None, None));
        assert!(!only_passing(Some(prev), Some(rect(160.0, 0.0, 90.0, 42.0))), "another place that only touches it");
    }
    #[test]
    fn context_menus_glide_on_a_snappier_spring() {
        use crate::state::{Menu, Page as SettingsPage};
        let m = Motion::default();
        let regular = hover_spring(m, &What::Settings(SettingsPage::Look)).unwrap();
        let menu = hover_spring(m, &What::Menu(Menu::Bar)).unwrap();
        assert!(menu.omega > regular.omega * 1.5 && menu.zeta == 1.0);
        assert_eq!(hover_spring(m, &What::Switcher), Some(regular));
        assert!(hover_wait_ms(&What::Menu(Menu::Bar)) < hover_wait_ms(&What::Island(smooth_core::config::Island::Pill)));
    }
    #[test]
    fn a_list_parts_where_rows_come_and_go() {
        let list = |rows: &[(&str, f32)]| {
            let mut y = 0.0;
            let row = |(n, h): &(&str, f32)| {
                y += h;
                (n.to_string(), y - h, *h)
            };
            rows.iter().map(row).collect::<Vec<Row>>()
        };
        let short = list(&[("Glass", 36.0), ("Music", 62.0), ("Lyrics", 50.0), ("Reset", 62.0)]);
        let long = list(&[("Glass", 36.0), ("Music", 62.0), ("Keys", 62.0), ("Line", 50.0), ("Lyrics", 50.0), ("Reset", 62.0)]);
        assert_eq!(parting(&short, &long), Some((98.0, 112.0)));
        assert_eq!(parting(&long, &short), Some((98.0, -112.0)));
        assert_eq!(parting(&long, &long), None);
        // Something more at the end moves nobody, but it comes out from under the last one.
        assert_eq!(parting(&short[..3], &short), Some((148.0, 62.0)));
        // One row grows: those below it move, it does not.
        let tall = list(&[("Glass", 36.0), ("Music", 74.0), ("Lyrics", 50.0), ("Reset", 62.0)]);
        assert_eq!(parting(&short, &tall), Some((98.0, 12.0)));
        // The first one goes, and all the others move up.
        assert_eq!(parting(&short, &list(&[("Music", 62.0), ("Lyrics", 50.0), ("Reset", 62.0)])), Some((0.0, -36.0)));
        assert_eq!(parting(&list(&[("One", 50.0)]), &list(&[("Other", 50.0)])), None);
    }
    #[test]
    fn a_page_grows_where_something_has_come_between() {
        let at = |y: f32, h: f32| rect(0.0, y, 100.0, h);
        let old = [("tabs", at(0.0, 30.0)), ("month", at(40.0, 20.0)), ("days", at(60.0, 40.0)), ("add", at(120.0, 40.0))];
        let new = [("tabs", at(0.0, 30.0)), ("month", at(40.0, 20.0)), ("days", at(60.0, 200.0)), ("31", at(220.0, 40.0)), ("add", at(280.0, 40.0))];
        assert_eq!(seam(&old, &new, 160.0), Some(260.0));
        assert_eq!(seam(&new, &old, -160.0), Some(100.0));
        // Another list is higher, and all below it goes down.
        let tall = [("tabs", at(0.0, 30.0)), ("month", at(90.0, 20.0)), ("days", at(110.0, 40.0)), ("add", at(170.0, 40.0))];
        assert_eq!(seam(&old, &tall, 50.0), Some(30.0));
        // Something has come at the end, or everything is another.
        assert_eq!(seam(&old[..3], &old, 60.0), None);
        assert_eq!(seam(&old, &[("other", at(0.0, 90.0))], 60.0), None);
    }
    #[test]
    fn strips_meet_at_a_seam_too() {
        for k in [1.0f32, 1.1, 1.25, 1.5, 1.75, 2.0, 2.25, 3.0] {
            for seam in [37.0, 480.0, 611.0, 1290.0] {
                let seam = (seam * k).round() / k;
                let all = strips(1800.0, Some(seam), k);
                assert!(all.iter().any(|s| (s.0 - seam).abs() < 1e-3));
                for pair in all.windows(2) {
                    let end = (pair[0].0 * k).round() + (pair[0].1 * k).ceil();
                    assert_eq!(end, (pair[1].0 * k).round(), "seam {seam} at {k}");
                }
                assert_eq!(strips(1800.0, None, k).len(), (1800.0 / tile(k)).ceil() as usize);
            }
        }
    }
    #[test]
    fn strips_meet_without_sharing_a_pixel() {
        for screen in [1.0, 1.25, 1.5, 1.75, 2.0, 2.25, 3.0] {
            for size in [0.88, 1.0, 1.14, 1.3] {
                let k: f32 = screen * size;
                for i in 0..20 {
                    let (y, h) = strip(i, 1e5, k);
                    let next = strip(i + 1, 1e5, k).0;
                    assert_eq!((y * k).round() + (h * k).ceil(), (next * k).round(), "strip {i} at {k}");
                    assert!(((y * k) - (y * k).round()).abs() < 0.01);
                }
            }
        }
    }
}
