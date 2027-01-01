//! Small things that move on top of painted content. The compositor runs all of them; once
//! started they cost the program nothing. Sizes are physical pixels.
use crate::gfx::{Gfx, Layer};
use crate::glass::{drive, fade, fade_late, go, go_at, put, scale, span, ui_color};
use crate::painter::{rim, Painter, TextStyle, ARROW, BEHIND, ROUND};
use smooth_motion::{Animated, Flow, Motion, Spring, PUSHES};
use smooth_shapes::color::Color;
use smooth_shapes::{rect, Rect};
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

fn v2(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}
fn v3(x: f32, y: f32) -> Vector3 {
    Vector3 { X: x, Y: y, Z: 0.0 }
}

/// Move a visual to a place, on a spring or at once.
pub fn glide(v: &impl Interface, x: f32, y: f32, on: Option<Spring>) -> Result<()> {
    let v: Visual = v.cast()?;
    match on {
        Some(s) => {
            go(&v, h!("Offset.X"), None, x, Some(s), Duration::ZERO)?;
            go(&v, h!("Offset.Y"), None, y, Some(s), Duration::ZERO)
        }
        None => {
            v.SetOffset(v3(x, y))?;
            put(&v, h!("Offset.X"), x)?;
            put(&v, h!("Offset.Y"), y)
        }
    }
}

/// What scrolls a list: its place is the sum of the pushes it was given (see `Flow`), each of them a spring in the
/// compositor. So it is as smooth as the screen is fast, and a new push never disturbs those before it. All in whole
/// pixels where it comes to rest, or the letters would be blurred.
pub struct Scroll {
    props: CompositionPropertySet,
    flow: Flow,
}
const PUSH: [&HSTRING; PUSHES] = [
    h!("a"),
    h!("b"),
    h!("c"),
    h!("d"),
    h!("e"),
    h!("f"),
    h!("g"),
    h!("h"),
    h!("i"),
    h!("j"),
    h!("k"),
    h!("l"),
    h!("m"),
    h!("n"),
    h!("o"),
    h!("q"),
    h!("r"),
    h!("s"),
    h!("t"),
    h!("u"),
    h!("v"),
    h!("w"),
    h!("x"),
    h!("y"),
];

impl Scroll {
    /// `v` is moved up by as much as is scrolled.
    pub fn new(v: &impl Interface) -> Result<Scroll> {
        let v: CompositionObject = v.cast()?;
        let c = v.Compositor()?;
        let props = c.CreatePropertySet()?;
        PUSH.iter().try_for_each(|n| props.InsertScalar(n, 0.0))?;
        let sum = PUSH.iter().map(|n| format!("p.{n}")).collect::<Vec<_>>().join(" + ");
        let e = c.CreateExpressionAnimationWithExpression(&HSTRING::from(format!("-({sum})")))?;
        e.SetReferenceParameter(h!("p"), &props)?;
        v.StartAnimation(h!("Offset.Y"), &e)?;
        Ok(Scroll { props, flow: Flow::new(0.0) })
    }
    /// Where it is on the screen.
    pub fn now(&self) -> f32 {
        self.flow.value(Instant::now())
    }
    /// Go on to `to`. `speed`: how fast it was let go, if a finger has done that.
    pub fn go(&mut self, to: f32, on: Option<Spring>, speed: f32) -> Result<()> {
        let by = to - self.flow.target();
        let Some(s) = on else {
            return self.flow.set(Instant::now(), to).into_iter().try_for_each(|(i, v)| put(&self.props, PUSH[i], v));
        };
        if by == 0.0 {
            return Ok(());
        }
        let p = self.flow.push(Instant::now(), by, s, speed);
        go_at(&self.props, PUSH[p.slot], Some(p.from), p.to, Some(s), Duration::ZERO, Some(speed))
    }
}

/// A rounded outline or highlight that glides from place to place.
pub struct Frame {
    pub visual: ShapeVisual,
    geo: CompositionRoundedRectangleGeometry,
    shape: CompositionSpriteShape,
    line: f32,
    at: Cell<Option<Rect>>,
    /// Where the light is, if it is a plate of glass, and what scrolls the list it is in.
    light: Option<(CompositionPropertySet, Option<ContainerVisual>)>,
}

impl Frame {
    /// `line`: thickness of the outline; 0 for a filled highlight.
    pub fn new(gfx: &Gfx, area: (f32, f32), line: f32, col: Color) -> Result<Frame> {
        let c = &gfx.compositor;
        let visual = c.CreateShapeVisual()?;
        visual.SetSize(v2(area.0, area.1))?;
        visual.SetOpacity(0.0)?;
        let geo = c.CreateRoundedRectangleGeometry()?;
        let shape = c.CreateSpriteShapeWithGeometry(&geo)?;
        if line > 0.0 {
            shape.SetStrokeThickness(line)?;
        }
        visual.Shapes()?.Append(&shape)?;
        let f = Frame { visual, geo, shape, line, at: Cell::new(None), light: None };
        f.color(gfx, col)?;
        Ok(f)
    }
    /// A highlight like a plate of glass: `light` falls on it around the pointer, and the `rim` shines on that side.
    /// `scroller`: what moves the list it is in, while the pointer stays where it is.
    pub fn plate(gfx: &Gfx, area: (f32, f32), scale: f32, (fill, light, rim): (Color, Color, Color), scroller: Option<&ContainerVisual>) -> Result<Frame> {
        let c = &gfx.compositor;
        let mut f = Frame::new(gfx, area, 0.0, fill)?;
        let props = c.CreatePropertySet()?;
        props.InsertVector2(h!("at"), v2(0.0, 0.0))?;
        let lit = |col: Color, reach: f32, rest: f32| -> Result<CompositionRadialGradientBrush> {
            let b = c.CreateRadialGradientBrush()?;
            b.SetMappingMode(CompositionMappingMode::Absolute)?;
            b.SetEllipseRadius(v2(reach * scale, reach * scale))?;
            for (at, k) in [(0.0, 1.0), (0.4, 0.55 + 0.45 * rest), (1.0, rest)] {
                b.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(at, ui_color(col.alpha(col.a * k)))?)?;
            }
            let e = c.CreateExpressionAnimationWithExpression(if scroller.is_some() { h!("Vector2(p.at.X, p.at.Y - s.Offset.Y)") } else { h!("p.at") })?;
            e.SetReferenceParameter(h!("p"), &props)?;
            if let Some(s) = scroller {
                e.SetReferenceParameter(h!("s"), s)?;
            }
            b.StartAnimation(h!("EllipseCenter"), &e)?;
            Ok(b)
        };
        let glow = c.CreateSpriteShapeWithGeometry(&f.geo)?;
        glow.SetFillBrush(&lit(light, 90.0, 0.0)?)?;
        // The line lies inside, on whole pixels.
        let w = scale.round().max(1.0);
        let edge = c.CreateRoundedRectangleGeometry()?;
        for (name, e) in [
            (h!("Offset"), format!("g.Offset + Vector2({0}, {0})", w / 2.0)),
            (h!("Size"), format!("Vector2(Max(g.Size.X - {w}, 0), Max(g.Size.Y - {w}, 0))")),
            (h!("CornerRadius"), format!("Vector2(Max(g.CornerRadius.X - {0}, 0), Max(g.CornerRadius.Y - {0}, 0))", w / 2.0)),
        ] {
            let e = c.CreateExpressionAnimationWithExpression(&HSTRING::from(e))?;
            e.SetReferenceParameter(h!("g"), &f.geo)?;
            edge.StartAnimation(name, &e)?;
        }
        let line = c.CreateSpriteShapeWithGeometry(&edge)?;
        line.SetStrokeThickness(w)?;
        line.SetStrokeBrush(&lit(rim, 110.0, 0.16)?)?;
        f.visual.Shapes()?.Append(&glow)?;
        f.visual.Shapes()?.Append(&line)?;
        f.light = Some((props, scroller.cloned()));
        Ok(f)
    }
    /// The pointer is there, in pixels of what the plate lies in.
    pub fn light(&self, x: f32, y: f32) -> Result<()> {
        self.light.as_ref().map_or(Ok(()), |l| l.0.InsertVector2(h!("at"), v2(x, y)))
    }
    pub fn color(&self, gfx: &Gfx, col: Color) -> Result<()> {
        let b = gfx.compositor.CreateColorBrushWithColor(ui_color(col))?;
        if self.line > 0.0 {
            self.shape.SetStrokeBrush(&b)
        } else {
            self.shape.SetFillBrush(&b)
        }
    }
    pub fn at(&self) -> Option<Rect> {
        self.at.get()
    }
    /// Glides when it is already showing, otherwise appears in place.
    pub fn go(&self, r: Rect, radius: f32, on: Option<Spring>, time: Duration) -> Result<()> {
        let was = self.at.replace(Some(r));
        if was == Some(r) {
            return Ok(());
        }
        let i = self.line / 2.0;
        let a = r.inset(i, i);
        let q = (radius - i).max(0.0).min(a.w / 2.0).min(a.h / 2.0);
        self.geo.SetCornerRadius(v2(q, q))?;
        match on.filter(|_| was.is_some()) {
            Some(k) => self.shape_to(a, k)?,
            None => {
                self.geo.SetOffset(v2(a.x, a.y))?;
                self.geo.SetSize(v2(a.w, a.h))?;
                Self::parts(a).into_iter().try_for_each(|(n, v)| put(&self.geo, n, v))?;
            }
        }
        if was.is_none() {
            fade(&self.visual, None, 1.0, time, Duration::ZERO)?;
        }
        Ok(())
    }
    fn shape_to(&self, a: Rect, on: Spring) -> Result<()> {
        Self::parts(a).into_iter().try_for_each(|(n, v)| go(&self.geo, n, None, v, Some(on), Duration::ZERO))
    }
    fn parts(a: Rect) -> [(&'static HSTRING, f32); 4] {
        [(h!("Offset.X"), a.x), (h!("Offset.Y"), a.y), (h!("Size.X"), a.w), (h!("Size.Y"), a.h)]
    }
    /// Draw in by `by` under a finger, and out again with 0.
    pub fn squeeze(&self, by: f32, on: Option<Spring>) -> Result<()> {
        let i = self.line / 2.0 + by;
        match (self.at.get(), on) {
            (Some(r), Some(s)) => self.shape_to(r.inset(i, i), s),
            _ => Ok(()),
        }
    }
    pub fn hide(&self, time: Duration) -> Result<()> {
        if self.at.take().is_some() {
            fade(&self.visual, None, 0.0, time, Duration::ZERO)?;
        }
        Ok(())
    }
}

/// A picture that comes up from its place towards the pointer: a little larger, with a shadow, and drawn to where the light is.
pub struct Rise {
    pub visual: ContainerVisual,
    pub layer: Layer,
    props: CompositionPropertySet,
}
impl Rise {
    /// How much larger it is there.
    pub const MORE: f32 = 0.14;
    /// `r`: its place in what `plate` lies in too.
    pub fn new(gfx: &Rc<Gfx>, r: Rect, scale: f32, plate: &Frame) -> Result<Rise> {
        let c = &gfx.compositor;
        let (visual, layer, props) = (c.CreateContainerVisual()?, gfx.layer()?, c.CreatePropertySet()?);
        visual.SetSize(v2(r.w, r.h))?;
        visual.SetCenterPoint(v3(r.w / 2.0, r.h / 2.0))?;
        visual.Children()?.InsertAtTop(&layer.visual)?;
        props.InsertScalar(h!("up"), 0.0)?;
        let expr = |e: String| -> Result<ExpressionAnimation> {
            let e = c.CreateExpressionAnimationWithExpression(&HSTRING::from(e))?;
            e.SetReferenceParameter(h!("p"), &props)?;
            Ok(e)
        };
        visual.StartAnimation(h!("Scale"), &expr(format!("Vector3(1 + {0} * p.up, 1 + {0} * p.up, 1)", Self::MORE))?)?;
        let (light, scroller) = plate.light.as_ref().map_or((None, None), |l| (Some(&l.0), l.1.as_ref()));
        let most = 2.5 * scale;
        let drawn = |to: &str, from: f32| if light.is_some() { format!("Clamp(({to} - {from}) * 0.06, -{most}, {most})") } else { "0".into() };
        let down = if scroller.is_some() { "l.at.Y - s.Offset.Y" } else { "l.at.Y" };
        let place = expr(format!("Vector3({} + p.up * {}, {} + p.up * ({} - {}), 0)", r.x, drawn("l.at.X", r.cx()), r.y, drawn(down, r.cy()), 1.5 * scale))?;
        if let Some(l) = light {
            place.SetReferenceParameter(h!("l"), l)?;
        }
        if let Some(s) = scroller {
            place.SetReferenceParameter(h!("s"), s)?;
        }
        visual.StartAnimation(h!("Offset"), &place)?;
        let shadow = c.CreateDropShadow()?;
        shadow.SetMask(layer.brush())?;
        shadow.SetBlurRadius(9.0 * scale)?;
        shadow.SetOffset(v3(0.0, 4.0 * scale))?;
        shadow.StartAnimation(h!("Opacity"), &expr("0.42 * Clamp(p.up, 0, 1)".into())?)?;
        layer.visual.SetShadow(&shadow)?;
        Ok(Rise { visual, layer, props })
    }
    /// How far up it is to come: 1 is all the way, 0 back to its place.
    pub fn to(&self, up: f32, on: Option<Spring>) -> Result<()> {
        go(&self.props, h!("up"), None, up, on, Duration::ZERO)
    }
}

/// Bars that dance to the music.
pub struct Wave {
    pub visual: ShapeVisual,
    props: CompositionPropertySet,
    shapes: Vec<CompositionSpriteShape>,
}
const BAR: [&HSTRING; 5] = [h!("a"), h!("b"), h!("c"), h!("d"), h!("e")];

impl Wave {
    pub fn new(gfx: &Gfx, r: Rect, col: Color) -> Result<Wave> {
        let c = &gfx.compositor;
        let visual = c.CreateShapeVisual()?;
        visual.SetSize(v2(r.w, r.h))?;
        visual.SetOffset(v3(r.x, r.y))?;
        let props = c.CreatePropertySet()?;
        let step = r.w / BAR.len() as f32;
        let w = (step * 0.62).round().max(2.0);
        let mut shapes = vec![];
        for (i, n) in BAR.iter().enumerate() {
            props.InsertScalar(n, 0.0)?;
            let geo = c.CreateRoundedRectangleGeometry()?;
            geo.SetCornerRadius(v2(w / 2.0, w / 2.0))?;
            let x = (i as f32 * step + (step - w) / 2.0).round();
            let tall = format!("({w} + ({} - {w}) * p.{n})", r.h);
            for (name, e) in [(h!("Size"), format!("Vector2({w}, {tall})")), (h!("Offset"), format!("Vector2({x}, ({} - {tall}) / 2)", r.h))] {
                let e = c.CreateExpressionAnimationWithExpression(&HSTRING::from(e))?;
                e.SetReferenceParameter(h!("p"), &props)?;
                geo.StartAnimation(name, &e)?;
            }
            let s = c.CreateSpriteShapeWithGeometry(&geo)?;
            visual.Shapes()?.Append(&s)?;
            shapes.push(s);
        }
        let w = Wave { visual, props, shapes };
        w.color(gfx, col)?;
        Ok(w)
    }
    pub fn color(&self, gfx: &Gfx, col: Color) -> Result<()> {
        let b = gfx.compositor.CreateColorBrushWithColor(ui_color(col))?;
        self.shapes.iter().try_for_each(|s| s.SetFillBrush(&b))
    }
    /// Loudness of each bar, 0–1; it is reached in `time`.
    pub fn set(&self, levels: &[f32; 5], time: Duration) -> Result<()> {
        let c = self.props.Compositor()?;
        for (n, v) in BAR.iter().zip(levels) {
            let a = c.CreateScalarKeyFrameAnimation()?;
            a.InsertKeyFrameWithEasingFunction(1.0, v.clamp(0.0, 1.0), &c.CreateLinearEasingFunction()?)?;
            a.SetDuration(span(time))?;
            self.props.StartAnimation(n, &a)?;
        }
        Ok(())
    }
}

/// A line of text too long for its place, passing by with soft edges.
pub struct Marquee {
    pub visual: SpriteVisual,
    _text: Layer,
    _mask: Layer,
}
impl Marquee {
    /// `rtl`: the text is read from right to left, so it begins there and passes the other way.
    pub fn new(gfx: &Rc<Gfx>, r: Rect, scale: f32, text: &str, style: TextStyle, rtl: bool) -> Result<Marquee> {
        let c = &gfx.compositor;
        // The edge where it begins lies before the text, so its first letter is whole at rest.
        const SOFT: f32 = 8.0;
        let r = rect(if rtl { r.x } else { r.x - SOFT * scale }, r.y, r.w + SOFT * scale, r.h);
        let one = gfx.shared.measure(text, style.size, style.weight, None).0.ceil() + 36.0;
        let (w, h) = (r.w / scale, r.h / scale);
        let line = gfx.layer()?;
        line.paint(one + w, h, scale, |p| {
            p.mirror(rtl);
            p.text(text, rect(SOFT, 0.0, one, h), style);
            p.text(text, rect(SOFT + one, 0.0, one, h), style);
        })?;
        let mask = gfx.layer()?;
        mask.paint(w, h, scale, |p| {
            let white = Color::WHITE;
            p.mirror(rtl);
            p.fill_gradient(p.area(), 0.0, &[(0.0, white.alpha(0.0)), (SOFT / w, white), (0.9, white), (1.0, white.alpha(0.0))], true)
        })?;
        let b = c.CreateMaskBrush()?;
        b.SetSource(line.brush())?;
        b.SetMask(mask.brush())?;
        let visual = c.CreateSpriteVisual()?;
        visual.SetSize(v2(r.w, r.h))?;
        visual.SetOffset(v3(r.x, r.y))?;
        visual.SetBrush(&b)?;
        // Rest, pass by, rest again.
        let a = c.CreateScalarKeyFrameAnimation()?;
        let linear = c.CreateLinearEasingFunction()?;
        let (rest, go) = (3.0, one / 32.0);
        let away = -(one * scale).round();
        let (from, to) = if rtl { (away, 0.0) } else { (0.0, away) };
        a.InsertKeyFrame(0.0, from)?;
        a.InsertKeyFrame(rest / (rest + go), from)?;
        a.InsertKeyFrameWithEasingFunction(1.0, to, &linear)?;
        a.SetDuration(span(Duration::from_secs_f32(rest + go)))?;
        a.SetIterationBehavior(AnimationIterationBehavior::Forever)?;
        line.brush().StartAnimation(h!("Offset.X"), &a)?;
        Ok(Marquee { visual, _text: line, _mask: mask })
    }
}

/// One line of text that gives way to the next: the old one rises and fades while the new one comes up into its place.
pub struct Verse {
    pub visual: ContainerVisual,
    line: Option<Layer>,
    /// The one on its way out, kept until the next takes its turn.
    gone: Option<Layer>,
}
impl Verse {
    pub fn new(gfx: &Gfx, r: Rect) -> Result<Verse> {
        let c = &gfx.compositor;
        let visual = c.CreateContainerVisual()?;
        visual.SetSize(v2(r.w, r.h))?;
        visual.SetOffset(v3(r.x, r.y))?;
        visual.SetClip(&c.CreateInsetClip()?)?;
        Ok(Verse { visual, line: None, gone: None })
    }
    /// `on` and `time` are the way it moves and fades; without a spring the text is simply replaced. `rtl`: as `Painter::mirror`.
    #[allow(clippy::too_many_arguments)]
    pub fn show(&mut self, gfx: &Rc<Gfx>, scale: f32, text: &str, style: TextStyle, rtl: bool, on: Option<Spring>, time: Duration) -> Result<()> {
        let size = self.visual.Size()?;
        let kids = self.visual.Children()?;
        let new = gfx.layer()?;
        new.paint(size.X / scale, size.Y / scale, scale, |p| {
            p.mirror(rtl);
            p.text(text, p.area(), style)
        })?;
        if let Some(old) = self.gone.take() {
            kids.Remove(&old.visual)?;
        }
        let far = (size.Y * 0.7).round();
        let moves = on.filter(|_| self.line.is_some());
        if let Some(old) = self.line.take() {
            if moves.is_some() {
                go(&old.visual, h!("Offset.Y"), None, -far, moves, Duration::ZERO)?;
                fade(&old.visual, None, 0.0, time, Duration::ZERO)?;
                self.gone = Some(old);
            } else {
                kids.Remove(&old.visual)?;
            }
        }
        kids.InsertAtTop(&new.visual)?;
        if moves.is_some() {
            go(&new.visual, h!("Offset.Y"), Some(far), 0.0, moves, Duration::ZERO)?;
            fade(&new.visual, Some(0.0), 1.0, time, Duration::ZERO)?;
        }
        self.line = Some(new);
        Ok(())
    }
}

/// The part of a list below a place where rows come or go. It slides to its new place, and what it uncovers or covers seems
/// to lie under the row above.
pub struct Low {
    /// Goes into the list; nothing is seen above its upper edge.
    pub clip: ContainerVisual,
    /// Holds the rows. Counts from `top`.
    pub inner: ContainerVisual,
    pub top: f32,
    at: Cell<Animated>,
}
impl Low {
    pub fn new(gfx: &Gfx, top: f32, size: (f32, f32)) -> Result<Low> {
        let c = &gfx.compositor;
        let (clip, inner) = (c.CreateContainerVisual()?, c.CreateContainerVisual()?);
        clip.SetOffset(v3(0.0, top))?;
        clip.SetSize(v2(size.0, size.1))?;
        // Only above: on its way it may reach further down than the list does in the end.
        let edge = c.CreateInsetClip()?;
        edge.SetBottomInset(-1e5)?;
        clip.SetClip(&edge)?;
        clip.Children()?.InsertAtTop(&inner)?;
        Ok(Low { clip, inner, top, at: Cell::new(Animated::new(0.0)) })
    }
    /// Come from there to where it belongs.
    pub fn go(&self, from: f32, on: Spring, speed: f32) -> Result<()> {
        let mut a = Animated::new(from);
        a.throw(Instant::now(), 0.0, on, speed);
        self.at.set(a);
        go_at(&self.inner, h!("Offset.Y"), Some(from), 0.0, Some(on), Duration::ZERO, Some(speed))
    }
    pub fn now(&self) -> f32 {
        self.at.get().at(Instant::now()).0
    }
    pub fn speed(&self) -> f32 {
        self.at.get().at(Instant::now()).1
    }
}

/// What a `Reel` can show.
pub enum Shown {
    Still(Layer),
    /// Too long for its place, so it runs past.
    Runs(Marquee),
    Skips(Skips),
}
impl Shown {
    fn visual(&self) -> Result<Visual> {
        match self {
            Shown::Still(l) => l.visual.cast(),
            Shown::Runs(m) => m.visual.cast(),
            Shown::Skips(s) => s.visual.cast(),
        }
    }
}

/// The sign that skips. Each time the arrow in front leaves, the other one takes its place, and a new one grows behind it. Three
/// of them take turns, and one number that grows by one says where all of them are.
pub struct Skips {
    visual: ContainerVisual,
    arrow: Layer,
    props: CompositionPropertySet,
    turn: Animated,
}
impl Skips {
    /// As `Painter::icon` paints it in the middle of `area`. `way`: where it points.
    pub fn new(gfx: &Rc<Gfx>, area: (f32, f32), size: f32, way: f32, col: Color) -> Result<Skips> {
        let c = &gfx.compositor;
        let (visual, arrow, props) = (c.CreateContainerVisual()?, gfx.layer()?, c.CreatePropertySet()?);
        props.InsertScalar(h!("n"), 0.0)?;
        // One pixel around it is for its smooth edge.
        let (long, half) = (ARROW.0 * size, (ARROW.1 * size).ceil() + 1.0);
        let (w, back) = (long.ceil() + 2.0, if way > 0.0 { 1.0 } else { long.ceil() + 1.0 });
        arrow.paint(w, half * 2.0, 1.0, |p| p.solid(&[(back, half - ARROW.1 * size), (back + long * way, half), (back, half + ARROW.1 * size)], size * ROUND, col))?;
        for i in 0..3 {
            let v = c.CreateSpriteVisual()?;
            v.SetSize(v2(w, half * 2.0))?;
            v.SetBrush(arrow.brush())?;
            v.SetCenterPoint(v3(back, half))?;
            v.SetOffset(v3(0.0, (area.1 / 2.0).round() - half))?;
            // From 0 to 1 it grows, then it comes forward, and from 2 to 3 it shrinks towards its tip.
            let s = format!("Mod(p.n + {i}, 3)");
            for (name, e) in [
                (h!("Offset.X"), format!("{} + {} * Clamp({s} - 1, 0, 1) + {} * Max({s} - 2, 0)", ((area.0 / 2.0) - BEHIND * size * way).round() - back, BEHIND * size * way, long * way)),
                (h!("Scale"), format!("Vector3(1, 1, 1) * Min(1, Min({s}, 3 - {s}))")),
            ] {
                let e = c.CreateExpressionAnimationWithExpression(&HSTRING::from(e))?;
                e.SetReferenceParameter(h!("p"), &props)?;
                v.StartAnimation(name, &e)?;
            }
            visual.Children()?.InsertAtTop(&v)?;
        }
        Ok(Skips { visual, arrow, props, turn: Animated::new(0.0) })
    }
    fn skip(&mut self, on: Option<Spring>) -> Result<()> {
        let to = self.turn.target() + 1.0;
        drive(&self.props.Compositor()?, &self.props, h!("n"), &mut self.turn, to, on, Instant::now())
    }
}
/// How the next picture of a `Reel` takes the place of the one before.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Turn {
    /// At once.
    Cut,
    /// One pushes the other out: to the left with 1, to the right with -1. Pictures do it side by side; of words the old ones
    /// fade away before the new ones are there.
    Slide(f32, bool),
    /// One shrinks away while the other grows in its place.
    Morph,
}

/// How wide and high the knob of a switch is, at 100 %.
pub const KNOB: (f32, f32) = (26.0, 20.0);
/// A rounded shape on a page, such as the knob of a switch. The light on its edge may be of no colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plate {
    pub r: Rect,
    pub radius: f32,
    pub color: Color,
    pub rim: Color,
}
/// A part of a ring, from twelve o'clock: its middle, and how far around it goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Arc {
    pub at: (f32, f32),
    pub radius: f32,
    pub width: f32,
    /// 0–1.
    pub value: f32,
    pub color: Color,
}
impl Arc {
    /// Its round ends would leave a dot of one that is empty.
    fn ink(&self) -> Color {
        self.color.alpha(if self.value > 0.002 { self.color.a } else { 0.0 })
    }
}
/// Plates that glide from place to place, and above them what is written on them. Each side of a plate goes on a spring of its
/// own, the one in front a little faster, so it stretches on its way.
pub struct Glider {
    pub visual: ContainerVisual,
    pub ink: Layer,
    shapes: ShapeVisual,
    panes: Vec<Pane>,
    arc: Option<(Arc, CompositionEllipseGeometry, CompositionColorBrush)>,
}
struct Pane {
    at: Plate,
    /// Where the springs of its sides are heading. The rest of the way was gone at once.
    to: [f32; 4],
    props: CompositionPropertySet,
    fill: CompositionColorBrush,
}
fn recolor(b: &CompositionColorBrush, to: Color, time: Duration) -> Result<()> {
    let a = b.Compositor()?.CreateColorKeyFrameAnimation()?;
    // Straight from one to the other, not once around the rainbow.
    a.SetInterpolationColorSpace(CompositionColorSpace::Rgb)?;
    a.InsertKeyFrame(1.0, ui_color(to))?;
    a.SetDuration(span(time.max(Duration::from_millis(1))))?;
    b.StartAnimation(h!("Color"), &a)
}
/// The left, the upper, the right and the lower side: what springs, and what is put.
const SIDES: [(&HSTRING, &HSTRING); 4] = [(h!("ls"), h!("lp")), (h!("ts"), h!("tp")), (h!("rs"), h!("rp")), (h!("bs"), h!("bp"))];
fn sides(r: Rect) -> [f32; 4] {
    [r.x, r.y, r.right(), r.bottom()]
}
impl Glider {
    /// `r`: all of its room, `plates` count from its corner.
    pub fn new(gfx: &Rc<Gfx>, r: Rect, plates: &[Plate]) -> Result<Glider> {
        let c = &gfx.compositor;
        let (visual, shapes, ink) = (c.CreateContainerVisual()?, c.CreateShapeVisual()?, gfx.layer()?);
        visual.SetSize(v2(r.w, r.h))?;
        visual.SetOffset(v3(r.x, r.y))?;
        shapes.SetSize(v2(r.w, r.h))?;
        visual.Children()?.InsertAtTop(&shapes)?;
        visual.Children()?.InsertAtTop(&ink.visual)?;
        let mut panes = vec![];
        for p in plates {
            let (props, to) = (c.CreatePropertySet()?, sides(p.r));
            for ((spring, put), v) in SIDES.iter().zip(to) {
                props.InsertScalar(spring, v)?;
                props.InsertScalar(put, 0.0)?;
            }
            let tie = |o: &CompositionObject, name: &HSTRING, e: String| -> Result<()> {
                let e = c.CreateExpressionAnimationWithExpression(&HSTRING::from(e))?;
                e.SetReferenceParameter(h!("p"), &props)?;
                o.StartAnimation(name, &e)
            };
            let [x, y, right, bottom] = ["l", "t", "r", "b"].map(|n| format!("(p.{n}s + p.{n}p)"));
            let rounded = |inset: f32| -> Result<CompositionSpriteShape> {
                let geo = c.CreateRoundedRectangleGeometry()?;
                // What is round all the way stays so, however much it grows.
                match p.radius.min(p.r.w / 2.0).min(p.r.h / 2.0) {
                    q if p.radius < p.r.w.min(p.r.h) / 2.0 => geo.SetCornerRadius(v2(q - inset, q - inset))?,
                    _ => tie(&geo.cast()?, h!("CornerRadius"), format!("Vector2(1, 1) * Max(Min({right} - {x}, {bottom} - {y}) / 2 - {inset}, 0)"))?,
                }
                tie(&geo.cast()?, h!("Offset"), format!("Vector2({x} + {inset}, {y} + {inset})"))?;
                tie(&geo.cast()?, h!("Size"), format!("Vector2(Max({right} - {x} - {0}, 0), Max({bottom} - {y} - {0}, 0))", inset * 2.0))?;
                c.CreateSpriteShapeWithGeometry(&geo)
            };
            let (fill, shape) = (c.CreateColorBrushWithColor(ui_color(p.color))?, rounded(0.0)?);
            shape.SetFillBrush(&fill)?;
            shapes.Shapes()?.Append(&shape)?;
            if p.rim.a > 0.0 {
                // The same light as `Painter::rim`.
                let light = c.CreateLinearGradientBrush()?;
                light.SetMappingMode(CompositionMappingMode::Absolute)?;
                for (at, col) in rim(p.rim) {
                    light.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(at, ui_color(col))?)?;
                }
                let by = p.r.w.min(p.r.h) / 2.0;
                for (name, sign) in [(h!("StartPoint"), '-'), (h!("EndPoint"), '+')] {
                    tie(&light.cast()?, name, format!("Vector2(({x} + {right}) / 2 {sign} {by}, ({y} + {bottom}) / 2 {sign} {by})"))?;
                }
                let line = rounded(0.5)?;
                line.SetStrokeBrush(&light)?;
                shapes.Shapes()?.Append(&line)?;
            }
            panes.push(Pane { at: *p, to, props, fill });
        }
        Ok(Glider { visual, ink, shapes, panes, arc: None })
    }
    /// A part of a ring turns to its value. The first time it is there at once.
    pub fn turn(&mut self, to: Arc, on: Option<Spring>, time: Duration, after: Duration) -> Result<()> {
        if let Some((was, geo, ink)) = &mut self.arc {
            if was.value != to.value {
                go(geo, h!("TrimEnd"), None, to.value, on, after)?;
            }
            if was.ink() != to.ink() {
                recolor(ink, to.ink(), time)?;
            }
            *was = to;
            return Ok(());
        }
        let c = self.visual.Compositor()?;
        let (geo, ink) = (c.CreateEllipseGeometry()?, c.CreateColorBrushWithColor(ui_color(to.ink()))?);
        geo.SetCenter(v2(to.at.0, to.at.1))?;
        geo.SetRadius(v2(to.radius, to.radius))?;
        geo.SetTrimEnd(to.value)?;
        let line = c.CreateSpriteShapeWithGeometry(&geo)?;
        line.SetStrokeBrush(&ink)?;
        line.SetStrokeThickness(to.width)?;
        line.SetStrokeStartCap(CompositionStrokeCap::Round)?;
        line.SetStrokeEndCap(CompositionStrokeCap::Round)?;
        self.shapes.Shapes()?.Append(&line)?;
        self.arc = Some((to, geo, ink));
        Ok(())
    }
    /// What is written comes to light from the side where one begins to read.
    pub fn unroll(&self, rtl: bool, on: Option<Spring>, after: Duration) -> Result<()> {
        let edge = self.visual.Compositor()?.CreateInsetClip()?;
        self.ink.visual.SetClip(&edge)?;
        go(&edge, if rtl { h!("LeftInset") } else { h!("RightInset") }, Some(self.visual.Size()?.X), 0.0, on, after)
    }
    /// How large its room is now.
    pub fn room(&self, w: f32, h: f32) -> Result<()> {
        self.visual.SetSize(v2(w, h))?;
        self.shapes.SetSize(v2(w, h))
    }
    /// Send the plates there. Without a spring they are there at once, and what still glides goes on from there. `held`: a hand moves
    /// them, so only what gets thicker under it takes the spring.
    pub fn go(&mut self, plates: &[Plate], on: Option<Spring>, time: Duration, after: Duration, held: bool) -> Result<()> {
        for (pane, p) in self.panes.iter_mut().zip(plates) {
            let on = on.filter(|_| !held || p.r.h != pane.at.r.h);
            for (i, (v, was)) in sides(p.r).into_iter().zip(sides(pane.at.r)).enumerate().filter(|(_, (v, was))| v != was) {
                match on {
                    Some(s) => {
                        let first = (v > was) == (i > 1);
                        pane.to[i] += v - was;
                        go(&pane.props, SIDES[i].0, None, pane.to[i], Some(Spring::new(s.omega * if first { 1.25 } else { 0.9 }, s.zeta)), after)?;
                    }
                    None => put(&pane.props, SIDES[i].1, v - pane.to[i])?,
                }
            }
            if p.color != pane.at.color {
                recolor(&pane.fill, p.color, time)?;
            }
            pane.at = *p;
        }
        Ok(())
    }
}

/// A small window in which one thing gives way to the next: the cover of a song, its title, the sign on a button.
pub struct Reel {
    pub visual: ContainerVisual,
    window: Option<CompositionRoundedRectangleGeometry>,
    size: (f32, f32),
    /// Each in a holder of its own, as a running text moves by itself.
    now: Option<(ContainerVisual, Shown)>,
    gone: Vec<(ContainerVisual, Shown, Instant)>,
    /// How far somebody has pulled it aside.
    pulled: f32,
    /// What comes along then, and from which side.
    beside: Option<(ContainerVisual, Shown, f32)>,
}
impl Reel {
    /// `radius`: of the corners of the window; `None` if nothing is to be cut off.
    pub fn new(gfx: &Gfx, r: Rect, radius: Option<f32>) -> Result<Reel> {
        let c = &gfx.compositor;
        let visual = c.CreateContainerVisual()?;
        visual.SetSize(v2(r.w, r.h))?;
        visual.SetOffset(v3(r.x, r.y))?;
        visual.SetCenterPoint(v3(r.w / 2.0, r.h / 2.0))?;
        let window = match radius {
            Some(q) => {
                let geo = c.CreateRoundedRectangleGeometry()?;
                geo.SetSize(v2(r.w, r.h))?;
                geo.SetCornerRadius(v2(q, q))?;
                visual.SetClip(&c.CreateGeometricClipWithGeometry(&geo)?)?;
                Some(geo)
            }
            None => None,
        };
        Ok(Reel { visual, window, size: (r.w, r.h), now: None, gone: vec![], pulled: 0.0, beside: None })
    }
    /// Its place is another one now, or wider.
    pub fn place(&mut self, r: Rect, on: Option<Spring>) -> Result<()> {
        glide(&self.visual, r.x, r.y, on)?;
        if self.size != (r.w, r.h) {
            self.size = (r.w, r.h);
            self.visual.SetSize(v2(r.w, r.h))?;
            self.visual.SetCenterPoint(v3(r.w / 2.0, r.h / 2.0))?;
            if let Some(g) = &self.window {
                // What leaves is not cut off before the place has become as narrow as the next one.
                for (name, v) in [(h!("Size.X"), r.w), (h!("Size.Y"), r.h)] {
                    match on {
                        Some(_) => go(g, name, None, v, on, Duration::ZERO)?,
                        None => put(g, name, v)?,
                    }
                }
            }
        }
        Ok(())
    }
    /// It goes from one place to a larger or smaller one and is as large as it on the way. `to`: how much of that it fills.
    pub fn swell(&mut self, from: Rect, r: Rect, to: f32, on: Option<Spring>) -> Result<()> {
        self.place(rect(from.cx() - r.w / 2.0, from.cy() - r.h / 2.0, r.w, r.h), None)?;
        scale(&self.visual, on.map(|_| to * from.w / r.w), to, on, Duration::ZERO)?;
        self.place(r, on)
    }
    /// What it shows is lost, as the graphics device is another one.
    pub fn stale(&self) -> bool {
        self.now.as_ref().is_some_and(|n| match &n.1 {
            Shown::Still(l) => l.stale(),
            Shown::Runs(m) => m._text.stale(),
            Shown::Skips(s) => s.arrow.stale(),
        })
    }
    /// `after`: how long the new one waits; `time`: for the fades.
    pub fn show(&mut self, gfx: &Gfx, new: Shown, turn: Turn, on: Option<Spring>, after: Duration, time: Duration) -> Result<()> {
        let now = Instant::now();
        let kids = self.visual.Children()?;
        self.gone.retain(|g| {
            if now >= g.2 {
                let _ = kids.Remove(&g.0);
            }
            now < g.2
        });
        let holder = gfx.compositor.CreateContainerVisual()?;
        holder.SetSize(v2(self.size.0, self.size.1))?;
        holder.SetCenterPoint(v3(self.size.0 / 2.0, self.size.1 / 2.0))?;
        holder.Children()?.InsertAtTop(&new.visual()?)?;
        kids.InsertAtTop(&holder)?;
        let was = self.now.replace((holder.clone(), new));
        // The next one comes to its place, and this one leaves from where it was pulled to.
        let pulled = std::mem::take(&mut self.pulled);
        let turn = if on.is_none() || was.is_none() { Turn::Cut } else { turn };
        let Some((old, shown)) = was else { return Ok(()) };
        match turn {
            Turn::Cut => return kids.Remove(&old),
            Turn::Slide(way, words) => {
                // It may be there already, beside the one that was pulled away.
                let waited = self.beside.as_ref().filter(|b| b.2 == way).map(|b| pulled + b.2 * self.size.0 * Self::APART);
                self.lonely()?;
                if let Some(from) = waited {
                    let span = (self.size.0 * Self::APART).round();
                    go(&old, h!("Offset.X"), None, -way * span, on, Duration::ZERO)?;
                    go(&holder, h!("Offset.X"), Some(from), 0.0, on, Duration::ZERO)?;
                    fade_late(&old, 0.0, time, Duration::ZERO)?;
                } else {
                    // Cards lie a little apart. A line does not have to go all the way to be out of sight.
                    let far = if words { (self.size.1 * 7.0).min(self.size.0 * 0.7) } else { self.size.0 * 1.06 }.round();
                    go(&old, h!("Offset.X"), None, -way * far, on, after)?;
                    go(&holder, h!("Offset.X"), Some(way * far), 0.0, on, after)?;
                    if words {
                        // It is seen leaving, and not only the next one coming.
                        fade_late(&old, 0.0, time, after)?;
                        fade(&holder, Some(0.0), 1.0, time, after)?;
                    }
                }
            }
            Turn::Morph => {
                scale(&old, None, 0.35, on, after)?;
                scale(&holder, Some(0.35), 1.0, on, after)?;
                fade(&old, None, 0.0, time.mul_f32(0.5), after)?;
                fade(&holder, Some(0.0), 1.0, time, after)?;
            }
        }
        // Whoever is in a hurry sees at most two on their way out.
        while self.gone.len() > 1 {
            kids.Remove(&self.gone.remove(0).0)?;
        }
        self.gone.push((old, shown, now + after + time + Duration::from_millis(350)));
        Ok(())
    }
    /// Larger or smaller than its place.
    pub fn grow(&self, to: f32, on: Option<Spring>) -> Result<()> {
        scale(&self.visual, None, to, on, Duration::ZERO)
    }
    /// How far the one beside it is, in widths of its window.
    pub const APART: f32 = 1.06;
    /// Whether nothing waits on that side: the right (1) or the left.
    pub fn alone(&self, from: f32) -> bool {
        self.beside.as_ref().is_none_or(|b| b.2 != from)
    }
    /// What would come from that side, and goes along when this is pulled.
    pub fn beside(&mut self, new: Shown, from: f32) -> Result<()> {
        self.lonely()?;
        let Some((v, _)) = &self.now else { return Ok(()) };
        let holder = v.Compositor()?.CreateContainerVisual()?;
        holder.SetSize(v2(self.size.0, self.size.1))?;
        holder.Children()?.InsertAtTop(&new.visual()?)?;
        put(&holder, h!("Offset.X"), self.pulled + from * self.size.0 * Self::APART)?;
        self.visual.Children()?.InsertAtTop(&holder)?;
        self.beside = Some((holder, new, from));
        Ok(())
    }
    /// The next one looks the same and has come to its place: that is this one now.
    pub fn stays(&mut self) -> Result<()> {
        let Some((v, _)) = self.now.as_ref().filter(|_| self.beside.is_some() && self.pulled.abs() > self.size.0 * 0.5) else { return Ok(()) };
        put(v, h!("Offset.X"), 0.0)?;
        self.pulled = 0.0;
        self.lonely()
    }
    fn lonely(&mut self) -> Result<()> {
        self.beside.take().map_or(Ok(()), |b| self.visual.Children()?.Remove(&b.0))
    }
    /// It goes aside with a hand, or on a spring. The place it is seen through stays.
    pub fn pull(&mut self, x: f32, on: Option<Spring>) -> Result<()> {
        let Some((v, _)) = self.now.as_ref().filter(|_| self.pulled != x) else { return Ok(()) };
        self.pulled = x;
        let side = self.beside.as_ref().map(|b| (&b.0, x + b.2 * self.size.0 * Self::APART));
        for (v, x) in [(v, x)].into_iter().chain(side) {
            match on {
                Some(_) => go(v, h!("Offset.X"), None, x, on, Duration::ZERO)?,
                None => put(v, h!("Offset.X"), x)?,
            }
        }
        Ok(())
    }
    /// A sign that skips does so, if that is what it shows.
    pub fn skip(&mut self, on: Option<Spring>) -> Result<()> {
        match &mut self.now {
            Some((_, Shown::Skips(s))) => s.skip(on),
            _ => Ok(()),
        }
    }
}

/// Let a strip of scrolled content fade out at the edges of its view instead of being cut off.
/// `scroller` moves the strips, and `low` those below a parting; `y` is the strip's place on it, `view` and `total` are heights.
#[allow(clippy::too_many_arguments)]
pub fn soft_edges(gfx: &Gfx, strip: &Layer, scroller: &Visual, low: Option<&Low>, y: f32, view: f32, total: f32, soft: f32) -> Result<()> {
    let c = &gfx.compositor;
    let g = c.CreateLinearGradientBrush()?;
    g.SetMappingMode(CompositionMappingMode::Absolute)?;
    g.SetStartPoint(v2(0.0, 0.0))?;
    g.SetEndPoint(v2(0.0, view))?;
    let expr = |e: String| -> Result<ExpressionAnimation> {
        let e = c.CreateExpressionAnimationWithExpression(&HSTRING::from(e))?;
        e.SetReferenceParameter(h!("s"), scroller)?;
        Ok(e)
    };
    // Nothing fades at an end that has been reached.
    let top = format!("Clamp(-s.Offset.Y, 0, {soft}) / {view}");
    let bottom = format!("1 - Clamp({total} - {view} + s.Offset.Y, 0, {soft}) / {view}");
    for (a, at) in [(0.0, None), (1.0, Some(top)), (1.0, Some(bottom)), (0.0, None)] {
        let last = g.ColorStops()?.Size()? == 3;
        let s = c.CreateColorGradientStopWithOffsetAndColor(last as u8 as f32, ui_color(Color::WHITE.alpha(a)))?;
        if let Some(e) = at {
            s.StartAnimation(h!("Offset"), &expr(e)?)?;
        }
        g.ColorStops()?.Append(&s)?;
    }
    let place = expr(format!("Vector2(0, -s.Offset.Y - {y}{})", if low.is_some() { " - l.Offset.Y" } else { "" }))?;
    if let Some(l) = low {
        place.SetReferenceParameter(h!("l"), &l.inner)?;
    }
    g.StartAnimation(h!("Offset"), &place)?;
    let b = c.CreateMaskBrush()?;
    b.SetSource(strip.brush())?;
    b.SetMask(&g)?;
    strip.visual.SetBrush(&b)
}

/// The same for something small in it that cannot wear a mask: all of it fades. `y`: its middle.
pub fn soft_end(v: &ContainerVisual, scroller: &ContainerVisual, y: f32, view: f32, total: f32, soft: f32) -> Result<()> {
    let from_top = format!("({y} + s.Offset.Y) / Clamp(-s.Offset.Y, 0.01, {soft})");
    let from_bottom = format!("({view} - {y} - s.Offset.Y) / Clamp({total} - {view} + s.Offset.Y, 0.01, {soft})");
    let e = v.Compositor()?.CreateExpressionAnimationWithExpression(&HSTRING::from(format!("Clamp(Min({from_top}, {from_bottom}), 0, 1)")))?;
    e.SetReferenceParameter(h!("s"), scroller)?;
    v.StartAnimation(h!("Opacity"), &e)
}

/// The blinking line in a text field.
pub struct Caret {
    pub visual: SpriteVisual,
}
impl Caret {
    pub fn new(gfx: &Gfx, col: Color) -> Result<Caret> {
        let visual = gfx.compositor.CreateSpriteVisual()?;
        visual.SetBrush(&gfx.compositor.CreateColorBrushWithColor(ui_color(col))?)?;
        Ok(Caret { visual })
    }
    /// Every move starts the blink over, so it is always visible while typing.
    pub fn place(&self, r: Rect) -> Result<()> {
        self.visual.SetOffset(v3(r.x.round(), r.y.round()))?;
        self.visual.SetSize(v2(r.w.max(1.0).round(), r.h.round()))?;
        let c = self.visual.Compositor()?;
        let a = c.CreateScalarKeyFrameAnimation()?;
        let step = c.CreateStepEasingFunctionWithStepCount(1)?;
        a.InsertKeyFrame(0.0, 1.0)?;
        a.InsertKeyFrameWithEasingFunction(0.5, 0.0, &step)?;
        a.InsertKeyFrameWithEasingFunction(1.0, 1.0, &step)?;
        a.SetDuration(span(Duration::from_millis(1060)))?;
        a.SetIterationBehavior(AnimationIterationBehavior::Forever)?;
        self.visual.StartAnimation(h!("Opacity"), &a)
    }
}

/// A picture that flies from its place on one page to that on the next, above both. It can be sent elsewhere at any moment.
/// Its place is that of a square: an icon, or the first letter of a line.
pub struct Flier {
    visual: ContainerVisual,
    /// What it looks like, and before that what it looked like.
    faces: Vec<Layer>,
    /// How large the square is at a scale of 1.
    unit: f32,
}
impl Flier {
    pub fn new(gfx: &Gfx, host: &ContainerVisual, unit: f32) -> Result<Flier> {
        let visual = gfx.compositor.CreateContainerVisual()?;
        host.Children()?.InsertAtTop(&visual)?;
        Ok(Flier { visual, faces: vec![], unit })
    }
    /// Look like this from now on. `size`: of the square in pixels, for which it is painted; `r`: where the picture is then,
    /// seen from the square. What it looked like goes in that time.
    pub fn wear(&mut self, gfx: &Rc<Gfx>, size: f32, r: Rect, scale: f32, time: Duration, draw: impl FnOnce(&mut Painter)) -> Result<()> {
        let (l, n, kids) = (gfx.layer()?, self.unit / size, self.visual.Children()?);
        l.paint(r.w / scale, r.h / scale, scale, draw)?;
        l.stretch()?;
        l.visual.SetSize(v2(r.w * n, r.h * n))?;
        l.visual.SetOffset(v3(r.x * n, r.y * n))?;
        if time.is_zero() {
            kids.RemoveAll()?;
            self.faces.clear();
        } else if !self.faces.is_empty() {
            // The new one is there before the old one goes, or one could see through both.
            self.faces.iter().try_for_each(|f| fade(&f.visual, None, 0.0, time, time.mul_f32(0.5)))?;
            fade(&l.visual, Some(0.0), 1.0, time, Duration::ZERO)?;
        }
        kids.InsertAtTop(&l.visual)?;
        self.faces.push(l);
        Ok(())
    }
    /// `from`: where it has been at rest. It sets out as the glass does, see `glass::drive`.
    pub fn go(&self, from: Option<Rect>, to: Rect, on: Option<Spring>) -> Result<()> {
        let all = |r: Rect| [r.x, r.y, r.w / self.unit, r.h / self.unit];
        for (i, name) in [h!("Offset.X"), h!("Offset.Y"), h!("Scale.X"), h!("Scale.Y")].into_iter().enumerate() {
            let (from, to) = (from.map(|r| all(r)[i]), all(to)[i]);
            let speed = from.zip(on).map(|(f, s)| (to - f) * s.omega * Motion::KICK);
            go_at(&self.visual, name, from, to, on, Duration::ZERO, speed)?;
        }
        Ok(())
    }
    pub fn fade_in(&self, time: Duration) -> Result<()> {
        fade(&self.visual, None, 1.0, time, Duration::ZERO)
    }
    /// What it looks like comes out of its middle on the way, `after` a while.
    pub fn swell(&self, on: Option<Spring>, time: Duration, after: Duration) -> Result<()> {
        self.faces.iter().try_for_each(|f| {
            let s = f.visual.Size()?;
            f.visual.SetCenterPoint(v3(s.X / 2.0, s.Y / 2.0))?;
            fade(&f.visual, Some(0.0), 1.0, time, after)?;
            crate::glass::scale(&f.visual, Some(0.3), 1.0, on, after)
        })
    }
    pub fn fade_out(&self, time: Duration) -> Result<()> {
        fade(&self.visual, None, 0.0, time, Duration::ZERO)
    }
}
impl Drop for Flier {
    fn drop(&mut self) {
        let _ = self.visual.Parent().and_then(|p| p.Children()?.Remove(&self.visual));
    }
}

/// What a page comes through that grows out of a tile of another page, or goes back into it: it is as large as the tile then, and
/// cut off where that ends.
pub struct Door {
    shape: CompositionRoundedRectangleGeometry,
    /// The page, and a plate as the tile has one. That is below all pages.
    pages: Vec<ContainerVisual>,
    pub plate: SpriteVisual,
    /// How large the page is, in pixels.
    size: (f32, f32),
}
impl Door {
    pub fn new(pages: &[&ContainerVisual], size: (f32, f32), plate: Color, below: &ContainerVisual) -> Result<Door> {
        let c = below.Compositor()?;
        let shape = c.CreateRoundedRectangleGeometry()?;
        shape.SetSize(v2(size.0, size.1))?;
        let clip = c.CreateGeometricClipWithGeometry(&shape)?;
        let back = c.CreateSpriteVisual()?;
        back.SetBrush(&c.CreateColorBrushWithColor(ui_color(plate))?)?;
        back.SetSize(v2(size.0, size.1))?;
        back.SetOpacity(0.0)?;
        back.SetClip(&clip)?;
        below.Children()?.InsertAtBottom(&back)?;
        pages.iter().try_for_each(|p| p.SetClip(&clip))?;
        Ok(Door { shape, pages: pages.iter().map(|p| (*p).clone()).collect(), plate: back, size })
    }
    /// `tile`: where that is on the page, and how round. `out`: whether the page comes out of it.
    pub fn go(&self, tile: (Rect, f32), radius: f32, out: bool, fresh: bool, on: Spring) -> Result<()> {
        let ((w, h), (t, round)) = (self.size, tile);
        let k = (t.w / w).min(0.99);
        // Around this point a page of that size has its upper corner where the tile has its own.
        let middle = v3(t.x / (1.0 - k), t.y / (1.0 - k));
        let way = |small: f32, large: f32| if out { (fresh.then_some(small), large) } else { (None, small) };
        let all: Vec<Visual> = self.pages.iter().map(|p| p.cast()).chain([self.plate.cast()]).collect::<Result<_>>()?;
        for v in &all {
            v.SetCenterPoint(middle)?;
            let (from, to) = way(k, 1.0);
            crate::glass::scale(v, from, to, Some(on), Duration::ZERO)?;
        }
        for (name, small, large) in [(h!("Size.Y"), t.h / k, h), (h!("CornerRadius.X"), round / k, radius), (h!("CornerRadius.Y"), round / k, radius)] {
            let (from, to) = way(small, large);
            go(&self.shape, name, from, to, Some(on), Duration::ZERO)?;
        }
        Ok(())
    }
    /// Nothing is cut off any more.
    pub fn open(&self) {
        let _ = self.pages.iter().try_for_each(|p| p.SetClip(None::<&CompositionClip>));
        let _ = self.plate.Parent().and_then(|p| p.Children()?.Remove(&self.plate));
    }
}

/// How far the pointer reaches: icons near it grow. One per bar.
pub struct Lens {
    pub props: CompositionPropertySet,
    /// The same numbers, to know how large an icon is that is taken from there.
    at: Cell<(f32, f32)>,
}
impl Lens {
    pub fn new(gfx: &Gfx) -> Result<Lens> {
        let props = gfx.compositor.CreatePropertySet()?;
        props.InsertScalar(h!("x"), 0.0)?;
        props.InsertScalar(h!("k"), 0.0)?;
        Ok(Lens { props, at: Cell::default() })
    }
    /// How many times larger what is centred there is now, see `attach`.
    pub fn grown(&self, middle: f32, reach: f32, max: f32) -> f32 {
        let (x, k) = self.at.get();
        let near = (1.0 - (middle - x).abs() / reach).max(0.0);
        1.0 + k * (max - 1.0) * near * near * (3.0 - 2.0 * near)
    }
    /// Let a visual centred at `x` (in the lens' coordinates) grow up to `max` times. `down`: the icons stand below each
    /// other, and `x` is a height.
    pub fn attach(&self, v: &Visual, reach: f32, max: f32, down: bool) -> Result<()> {
        let c = v.Compositor()?;
        let d = if down { 'Y' } else { 'X' };
        let near = format!("Max(0, 1 - Abs(this.Target.Offset.{d} + this.Target.Size.{d} / 2 - l.x) / r)");
        let e = c.CreateExpressionAnimationWithExpression(&HSTRING::from(format!("Vector3(1 + l.k * m * {near} * {near} * (3 - 2 * {near}), 1 + l.k * m * {near} * {near} * (3 - 2 * {near}), 1)")))?;
        e.SetReferenceParameter(h!("l"), &self.props)?;
        e.SetScalarParameter(h!("r"), reach)?;
        e.SetScalarParameter(h!("m"), max - 1.0)?;
        v.StartAnimation(h!("Scale"), &e)
    }
    pub fn follow(&self, x: f32) -> Result<()> {
        self.at.set((x, self.at.get().1));
        self.props.InsertScalar(h!("x"), x)
    }
    /// 1 while the pointer is over the bar, 0 otherwise.
    pub fn strength(&self, k: f32, time: Duration) -> Result<()> {
        self.at.set((self.at.get().0, k));
        let c = self.props.Compositor()?;
        let a = c.CreateScalarKeyFrameAnimation()?;
        a.InsertKeyFrame(1.0, k)?;
        a.SetDuration(span(time.max(Duration::from_millis(1))))?;
        self.props.StartAnimation(h!("k"), &a)
    }
}
