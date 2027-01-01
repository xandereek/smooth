//! A piece of glass: backdrop, tint, rim, shadow and content that all follow one shape.
//!
//! The shape is five numbers in one property set. Springs run on those numbers inside the
//! compositor, and everything else is an expression of them, so no part can lag behind another.
use crate::effect::Effect;
use crate::gfx::Gfx;
use crate::neck::{Mouth, Neck};
use smooth_motion::{Animated, Motion, Spring};
use smooth_shapes::color::{Color, Palette};
use smooth_shapes::{rect, Rect};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Foundation::{IReference, PropertyValue, TimeSpan};
use windows::Graphics::Effects::IGraphicsEffectSource;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

pub fn ui_color(c: Color) -> windows::UI::Color {
    let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    windows::UI::Color { A: q(c.a), R: q(c.r), G: q(c.g), B: q(c.b) }
}
pub fn single(v: f32) -> Result<IReference<f32>> {
    PropertyValue::CreateSingle(v)?.cast()
}
pub fn span(d: Duration) -> TimeSpan {
    TimeSpan { Duration: (d.as_nanos() / 100) as i64 }
}

/// How the glass is made; shared by all pieces on one screen.
#[derive(Clone)]
pub enum Backdrop {
    /// What is behind the window, blurred live by the compositor.
    Live,
    /// Full-surface D3D11 Liquid Glass: crystal refraction, RGB chromatic dispersion, and specular rim.
    Liquid(CompositionBrush),
    /// The wallpaper, blurred once. Placed at the origin of the overlay.
    Wallpaper(CompositionBrush),
    Solid,
}

pub struct GlassStyle {
    pub backdrop: Backdrop,
    /// None at all, if nobody wants one.
    shadow: Option<[CompositionNineGridBrush; 2]>,
    shadow_reach: f32,
    /// How far it falls, and which way.
    shadow_drop: (f32, f32),
}

impl GlassStyle {
    /// `round`: 1 for a shadow of round corners, 0 for one of square ones. `way`: where it falls, `(0, 1)` is down.
    pub fn new(gfx: &Rc<Gfx>, backdrop: Backdrop, scale: f32, (strength, round): (f32, f32), way: (f32, f32)) -> Result<GlassStyle> {
        let reach = (34.0 * scale).round();
        let make = |corner: f32| -> Result<CompositionNineGridBrush> {
            let corner = (corner * scale * round).round();
            let inset = reach + corner;
            let n = (inset * 2.0) as u32 + 2;
            let px = shadow_pixels(n, reach, corner, strength);
            let layer = gfx.layer()?;
            layer.paint(n as f32, n as f32, 1.0, |p| p.raw(n, n, &px))?;
            layer.stretch()?;
            let nine = gfx.compositor.CreateNineGridBrush()?;
            nine.SetInsets(inset)?;
            nine.SetSource(layer.brush())?;
            Ok(nine)
        };
        let shadow = if strength > 0.0 { Some([make(CORNERS[0])?, make(CORNERS[1])?]) } else { None };
        let drop = (reach * 0.24).round();
        Ok(GlassStyle { backdrop, shadow, shadow_reach: reach, shadow_drop: (way.0 * drop, way.1 * drop) })
    }
}

/// How round the two shadows are at 100 %: that of islands and menus, and that of panels. One that is less round than its glass
/// looks out at the corners.
const CORNERS: [f32; 2] = [22.0, 34.0];

fn shadow_pixels(n: u32, reach: f32, corner: f32, strength: f32) -> Vec<u8> {
    let half = n as f32 / 2.0;
    let edge = half - reach;
    let mut out = Vec::with_capacity((n * n * 4) as usize);
    for y in 0..n {
        for x in 0..n {
            let (px, py) = ((x as f32 + 0.5 - half).abs(), (y as f32 + 0.5 - half).abs());
            let (qx, qy) = (px - edge + corner, py - edge + corner);
            let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - corner;
            // Wide and faint, and hardly darker right at the edge: any more of it is seen as an outline.
            let soft = (1.0 - (d / reach).clamp(0.0, 1.0)).powf(2.4) * 0.30;
            let tight = (1.0 - (d / (reach * 0.18)).clamp(0.0, 1.0)).powi(2) * 0.08;
            let a = ((soft + tight) * strength).clamp(0.0, 1.0);
            out.extend_from_slice(&[0, 0, 0, (a * 255.0).round() as u8]);
        }
    }
    out
}

/// Where a piece of glass is, in physical pixels of its overlay. `ax`/`ay` say which point of it
/// stays put while it grows: `(0.5, 1.0)` is the middle of the bottom edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub rect: Rect,
    pub radius: f32,
}

/// What takes glass along without changing its shape: the hover, the way over the edge of the screen. It mirrors what the
/// compositor runs, because what is seen through the glass is drawn by us.
pub struct Way {
    pub visual: Visual,
    /// How far it is from its place, and how large.
    at: Cell<[Animated; 3]>,
}
impl Way {
    pub fn new(visual: Visual) -> Way {
        Way { visual, at: Cell::new([Animated::new(0.0), Animated::new(0.0), Animated::new(1.0)]) }
    }
    /// The same as `go_at` was told: `i` is 0 and 1 for the place, 2 for the size.
    pub fn go(&self, i: usize, from: Option<f32>, to: f32, on: Option<Spring>, after: Duration, speed: Option<f32>) {
        let (mut at, start) = (self.at.get(), Instant::now() + after);
        if let Some(f) = from {
            at[i].set(f);
        }
        match (on, speed) {
            (Some(s), Some(v)) => at[i].throw(start, to, s, v),
            _ => drop(at[i].go(start, to, on)),
        }
        self.at.set(at);
    }
    fn now(&self, now: Instant) -> [f32; 3] {
        self.at.get().map(|a| a.value(now))
    }
    fn rests(&self, now: Instant) -> bool {
        self.at.get().iter().all(|a| a.settled(now))
    }
}

pub struct Glass {
    gfx: Rc<Gfx>,
    pub root: ContainerVisual,
    props: CompositionPropertySet,
    backdrop: SpriteVisual,
    tint: SpriteVisual,
    /// Hardly a trace of white, and only while the glass is drawn anew.
    veil: SpriteVisual,
    shadow: SpriteVisual,
    shades: RefCell<Option<[CompositionNineGridBrush; 2]>>,
    /// How far they reach, in pixels.
    reach: Cell<f32>,
    rim: ShapeVisual,
    /// Clipped to the shape; its origin is the overlay's origin.
    pub content: ContainerVisual,
    /// Not clipped; its origin is the overlay's origin too.
    pub above: ContainerVisual,
    /// Above everything else: what flies from one page to the next. Its origin is the point that stays while the glass grows,
    /// so that it is the same for all pages.
    pub flock: ContainerVisual,
    anchor: Cell<(f32, f32)>,
    values: RefCell<[Animated; 5]>,
    /// When each of them set out: by the clock, and in the time of its spring.
    began: Cell<[(Instant, Instant); 5]>,
    /// The compositor has not begun with these yet.
    waits: Cell<[bool; 5]>,
    visible: Cell<bool>,
    pressed: Cell<bool>,
    bare: Cell<bool>,
    /// What is seen through it is a picture of the whole screen.
    still: Cell<bool>,
    lifted: Way,
    carried: RefCell<Option<Rc<Way>>>,
    fade_until: Cell<Option<Instant>>,
    /// Blurs what other glass of the same window shows underneath.
    frost: RefCell<Option<SpriteVisual>>,
    /// The picture that it cuts its shape out of, if that is Liquid Glass.
    liquid: RefCell<Option<CompositionBrush>>,
    /// What holds it to the glass it comes out of.
    neck: RefCell<Option<Neck>>,
}

const NAMES: [&HSTRING; 5] = [h!("px"), h!("py"), h!("w"), h!("h"), h!("r")];

impl Glass {
    pub fn new(gfx: &Rc<Gfx>, overlay: (f32, f32)) -> Result<Glass> {
        let c = &gfx.compositor;
        let props = c.CreatePropertySet()?;
        for n in NAMES.iter().chain(&[h!("ax"), h!("ay")]) {
            props.InsertScalar(n, 0.0)?;
        }
        let expr = |e: &HSTRING| -> Result<ExpressionAnimation> {
            let x = c.CreateExpressionAnimationWithExpression(e)?;
            x.SetReferenceParameter(h!("g"), &props)?;
            Ok(x)
        };
        const POS: &str = "Vector2(g.px - g.w * g.ax, g.py - g.h * g.ay)";
        let pos2 = expr(&HSTRING::from(POS))?;
        let pos3 = expr(&HSTRING::from("Vector3(g.px - g.w * g.ax, g.py - g.h * g.ay, 0)"))?;
        let size = expr(h!("Vector2(g.w, g.h)"))?;
        let radius = expr(h!("Vector2(Min(g.r, Min(g.w, g.h) / 2), Min(g.r, Min(g.w, g.h) / 2))"))?;

        let geo = c.CreateRoundedRectangleGeometry()?;
        geo.StartAnimation(h!("Offset"), &pos2)?;
        geo.StartAnimation(h!("Size"), &size)?;
        geo.StartAnimation(h!("CornerRadius"), &radius)?;

        let root = c.CreateContainerVisual()?;
        let shadow = c.CreateSpriteVisual()?;
        let body = c.CreateContainerVisual()?;
        body.SetSize(Vector2 { X: overlay.0, Y: overlay.1 })?;
        body.SetClip(&c.CreateGeometricClipWithGeometry(&geo)?)?;
        let (backdrop, tint, veil) = (c.CreateSpriteVisual()?, c.CreateSpriteVisual()?, c.CreateSpriteVisual()?);
        veil.SetBrush(&c.CreateColorBrushWithColor(windows::UI::Color { A: 1, R: 255, G: 255, B: 255 })?)?;
        veil.SetOpacity(0.0)?;
        for v in [&backdrop, &tint, &veil] {
            v.StartAnimation(h!("Offset"), &pos3)?;
            v.StartAnimation(h!("Size"), &size)?;
            body.Children()?.InsertAtTop(v)?;
        }
        let content = c.CreateContainerVisual()?;
        body.Children()?.InsertAtTop(&content)?;
        let (above, flock) = (c.CreateContainerVisual()?, c.CreateContainerVisual()?);

        let rim = c.CreateShapeVisual()?;
        rim.SetSize(Vector2 { X: overlay.0, Y: overlay.1 })?;
        let line = c.CreateRoundedRectangleGeometry()?;
        line.StartAnimation(h!("Offset"), &expr(h!("Vector2(g.px - g.w * g.ax + 0.5, g.py - g.h * g.ay + 0.5)"))?)?;
        line.StartAnimation(h!("Size"), &expr(h!("Vector2(Max(g.w - 1, 0), Max(g.h - 1, 0))"))?)?;
        line.StartAnimation(h!("CornerRadius"), &expr(h!("Vector2(Max(Min(g.r, Min(g.w, g.h) / 2) - 0.5, 0), Max(Min(g.r, Min(g.w, g.h) / 2) - 0.5, 0))"))?)?;
        let shape = c.CreateSpriteShapeWithGeometry(&line)?;
        shape.SetStrokeThickness(1.0)?;
        rim.Shapes()?.Append(&shape)?;

        let kids = root.Children()?;
        kids.InsertAtTop(&shadow)?;
        kids.InsertAtTop(&body)?;
        kids.InsertAtTop(&rim)?;
        kids.InsertAtTop(&above)?;
        kids.InsertAtTop(&flock)?;
        root.SetIsVisible(false)?;
        let lifted = Way::new(root.cast()?);
        Ok(Glass {
            lifted,
            gfx: gfx.clone(),
            root,
            props,
            backdrop,
            tint,
            veil,
            shadow,
            shades: RefCell::default(),
            reach: Cell::new(34.0),
            rim,
            content,
            above,
            flock,
            anchor: Cell::new((0.0, 0.0)),
            values: RefCell::new([Animated::new(0.0); 5]),
            began: Cell::new([(Instant::now(), Instant::now()); 5]),
            waits: Cell::new([false; 5]),
            visible: Cell::new(false),
            pressed: Cell::new(false),
            bare: Cell::new(false),
            still: Cell::new(false),
            carried: RefCell::new(None),
            fade_until: Cell::new(None),
            frost: RefCell::new(None),
            liquid: RefCell::new(None),
            neck: RefCell::new(None),
        })
    }

    /// For glass that lies on other glass. The live backdrop only knows what is behind the window, so
    /// without this the text underneath would shine through. Call it before `style`.
    pub fn over(&self) -> Result<()> {
        let v = self.gfx.compositor.CreateSpriteVisual()?;
        v.StartAnimation(h!("Offset"), &self.expr(h!("Vector3(g.px - g.w * g.ax, g.py - g.h * g.ay, 0)"))?)?;
        v.StartAnimation(h!("Size"), &self.expr(h!("Vector2(g.w, g.h)"))?)?;
        self.backdrop.Parent()?.Children()?.InsertAbove(&v, &self.backdrop)?;
        self.frost.replace(Some(v));
        Ok(())
    }
    /// A formula in which `g` is the shape.
    fn expr(&self, e: &HSTRING) -> Result<ExpressionAnimation> {
        let x = self.gfx.compositor.CreateExpressionAnimationWithExpression(e)?;
        x.SetReferenceParameter(h!("g"), &self.props)?;
        Ok(x)
    }

    pub fn style(&self, s: &GlassStyle, p: &Palette) -> Result<()> {
        let c = &self.gfx.compositor;
        let liquid = matches!(s.backdrop, Backdrop::Liquid(_)) && p.edge.is_none();
        let live_host = matches!(s.backdrop, Backdrop::Live);
        let screen_backdrop = matches!(s.backdrop, Backdrop::Wallpaper(_)) || liquid;
        self.liquid.replace(match &s.backdrop {
            Backdrop::Liquid(b) if liquid => Some(b.clone()),
            _ => None,
        });
        // It would show the old one.
        self.part()?;
        match &s.backdrop {
            Backdrop::Live => {
                if let Ok(behind) = c.CreateHostBackdropBrush() {
                    // Raw blur washes colours out; put some life back.
                    let src = CompositionEffectSourceParameter::Create(h!("behind"))?;
                    let fx = Effect::saturation(src.cast::<IGraphicsEffectSource>()?, if p.dark { 1.55 } else { 1.35 });
                    let brush = c.CreateEffectFactory(&fx)?.CreateBrush()?;
                    brush.SetSourceParameter(h!("behind"), &behind)?;
                    self.backdrop.SetBrush(&brush)?;
                } else {
                    self.backdrop.SetBrush(&c.CreateColorBrushWithColor(ui_color(p.solid))?)?;
                }
            }
            Backdrop::Liquid(b) if p.edge.is_none() => self.backdrop.SetBrush(b)?,
            Backdrop::Wallpaper(b) => self.backdrop.SetBrush(b)?,
            Backdrop::Liquid(_) | Backdrop::Solid => self.backdrop.SetBrush(&c.CreateColorBrushWithColor(ui_color(p.solid))?)?,
        }
        if let Some(f) = &*self.frost.borrow() {
            if live_host {
                let src = CompositionEffectSourceParameter::Create(h!("below"))?;
                let brush = c.CreateEffectFactory(&Effect::blur(src.cast::<IGraphicsEffectSource>()?, s.shadow_reach * 0.6))?.CreateBrush()?;
                brush.SetSourceParameter(h!("below"), &c.CreateBackdropBrush()?)?;
                f.SetBrush(&brush)?;
            }
            f.SetIsVisible(live_host)?;
        }
        // Wallpaper and Liquid backdrops span the whole overlay; live host backdrop follows the glass shape.
        let expr = |e: &HSTRING| self.expr(e);
        self.still.set(screen_backdrop);
        if screen_backdrop {
            self.backdrop.StopAnimation(h!("Offset"))?;
            self.backdrop.StopAnimation(h!("Size"))?;
            self.backdrop.SetSize(self.rim.Size()?)?;
            self.hold_still()?;
        } else {
            self.backdrop.StopAnimation(h!("Scale"))?;
            self.backdrop.SetScale(Vector3 { X: 1.0, Y: 1.0, Z: 1.0 })?;
            self.backdrop.StartAnimation(h!("Offset"), &expr(h!("Vector3(g.px - g.w * g.ax, g.py - g.h * g.ay, 0)"))?)?;
            self.backdrop.StartAnimation(h!("Size"), &expr(h!("Vector2(g.w, g.h)"))?)?;
        }
        let tint = c.CreateLinearGradientBrush()?;
        tint.SetStartPoint(Vector2 { X: 0.0, Y: 0.0 })?;
        tint.SetEndPoint(Vector2 { X: 0.0, Y: 1.0 })?;
        tint.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(0.0, ui_color(p.tint.0))?)?;
        tint.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(1.0, ui_color(p.tint.1))?)?;
        self.tint.SetBrush(&tint)?;
        self.tint.SetIsVisible(!liquid)?;
        self.tint.SetOpacity(1.0)?;

        let rim = c.CreateLinearGradientBrush()?;
        rim.SetStartPoint(Vector2 { X: 0.0, Y: 0.0 })?;
        if liquid {
            rim.SetEndPoint(Vector2 { X: 1.0, Y: 1.0 })?;
            for (at, a) in crate::liquid::RIM {
                rim.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(at, ui_color(Color::WHITE.alpha(a * crate::liquid::rim_light(p))))?)?;
            }
        } else {
            rim.SetEndPoint(Vector2 { X: 0.0, Y: 1.0 })?;
            rim.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(0.0, ui_color(p.rim.0))?)?;
            rim.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(1.0, ui_color(p.rim.1))?)?;
        }
        let line = self.rim.Shapes()?.GetAt(0)?.cast::<CompositionSpriteShape>()?;
        line.SetStrokeBrush(&rim)?;
        line.SetStrokeThickness(if p.edge.is_some() { 2.0 } else { 1.0 })?;

        self.shades.replace(s.shadow.clone());
        self.reach.set(s.shadow_reach);
        self.shade(self.target().radius)?;
        if s.shadow.is_none() {
            return Ok(());
        }
        let (r, (dx, dy)) = (s.shadow_reach, s.shadow_drop);
        self.shadow.StartAnimation(h!("Offset"), &expr(&HSTRING::from(format!("Vector3(g.px - g.w * g.ax - {}, g.py - g.h * g.ay - {}, 0)", r - dx, r - dy)))?)?;
        self.shadow.StartAnimation(h!("Size"), &expr(&HSTRING::from(format!("Vector2(g.w + {}, g.h + {})", r * 2.0, r * 2.0)))?)
    }

    /// A picture as large as the screen is seen through the glass. It has to stay where it is while the glass grows, hops or
    /// slides over the edge, or what lies behind would seem to move along. So it takes back whatever is done to the glass, in
    /// the compositor and with the same numbers.
    fn hold_still(&self) -> Result<()> {
        // Where `v` has a point that is at `x` without it.
        let back = |v: &str, x: &str| format!("({x} / {v}.Scale + {v}.CenterPoint - ({v}.CenterPoint + {v}.Offset) / {v}.Scale)");
        let carried = self.carried.borrow();
        let zero = "Vector3(0, 0, 0)";
        let (at, size) = match &*carried {
            Some(_) => (back("s", &back("c", zero)), "Vector3(1, 1, 1) / s.Scale / c.Scale"),
            None => (back("s", zero), "Vector3(1, 1, 1) / s.Scale"),
        };
        for (name, e) in [(h!("Offset"), at.as_str()), (h!("Scale"), size)] {
            let e = self.gfx.compositor.CreateExpressionAnimationWithExpression(&HSTRING::from(e))?;
            e.SetReferenceParameter(h!("s"), &self.root)?;
            if let Some(c) = &*carried {
                e.SetReferenceParameter(h!("c"), &c.visual)?;
            }
            self.backdrop.StartAnimation(name, &e)?;
        }
        Ok(())
    }
    /// It is taken along by that from now on.
    pub(crate) fn carry(&self, way: &Rc<Way>) -> Result<()> {
        self.carried.replace(Some(way.clone()));
        if self.still.get() {
            self.hold_still()?;
        }
        Ok(())
    }

    pub fn resize_overlay(&self, w: f32, h: f32) -> Result<()> {
        let s = Vector2 { X: w, Y: h };
        self.rim.SetSize(s)?;
        self.content.Parent()?.cast::<Visual>()?.SetSize(s)
    }

    /// Tie content of size `w`×`h` to the resting point: while the glass grows from its bottom
    /// edge the content stays on that edge and is only uncovered.
    pub fn pin(&self, v: &ContainerVisual, w: f32, h: f32) -> Result<()> {
        v.SetSize(Vector2 { X: w, Y: h })?;
        let x = self.gfx.compositor.CreateExpressionAnimationWithExpression(&HSTRING::from(format!("Vector3(g.px - {w} * g.ax, g.py - {h} * g.ay, 0)")))?;
        x.SetReferenceParameter(h!("g"), &self.props)?;
        v.StartAnimation(h!("Offset"), &x)
    }

    /// The same, but it goes along with the side of the glass where one begins to read, while that grows and shrinks.
    pub fn hug(&self, v: &ContainerVisual, w: f32, h: f32, right: bool) -> Result<()> {
        v.SetSize(Vector2 { X: w, Y: h })?;
        let far = if right { format!(" + g.w - {w}") } else { String::new() };
        let x = self.expr(&HSTRING::from(format!("Vector3(g.px - g.w * g.ax{far}, g.py - {h} * g.ay, 0)")))?;
        v.StartAnimation(h!("Offset"), &x)
    }

    /// The same, but its upper edge stays on that of the glass while that becomes higher or lower.
    pub fn ride(&self, v: &ContainerVisual, w: f32, h: f32) -> Result<()> {
        v.SetSize(Vector2 { X: w, Y: h })?;
        v.StartAnimation(h!("Offset"), &self.expr(&HSTRING::from(format!("Vector3(g.px - {w} * g.ax, g.py - g.h * g.ay, 0)")))?)
    }
    /// A number that is `at` once the glass is `h` high, and until then more by as much as the glass is higher, or less with
    /// a `way` of -1. Never below 0.
    pub fn along(&self, o: &impl Interface, name: &HSTRING, at: f32, way: f32, h: f32) -> Result<()> {
        o.cast::<CompositionObject>()?.StartAnimation(name, &self.expr(&HSTRING::from(format!("Max({at} + {way} * (g.h - {h}), 0)")))?)
    }

    /// Let content of size `w`×`h` that was pinned become smaller together with the glass, and fade until that is only `to` high.
    /// So there is never glass with nothing in it.
    pub fn shrink(&self, v: &ContainerVisual, w: f32, h: f32, to: f32) -> Result<()> {
        let (ax, ay) = self.anchor.get();
        v.SetCenterPoint(Vector3 { X: w * ax, Y: h * ay, Z: 0.0 })?;
        let k = format!("Min(g.w / {w}, 1)");
        v.StartAnimation(h!("Scale"), &self.expr(&HSTRING::from(format!("Vector3({k}, {k}, 1)")))?)?;
        v.StartAnimation(h!("Opacity"), &self.expr(&HSTRING::from(format!("Clamp((g.h - {to}) / {} * 1.3 - 0.3, 0, 1)", (h - to).max(1.0))))?)
    }

    /// The other way round: pinned content of width `w` and height `h` grows with the glass that becomes larger than it.
    pub fn swell(&self, v: &ContainerVisual, w: f32, h: f32) -> Result<()> {
        let (ax, ay) = self.anchor.get();
        v.SetCenterPoint(Vector3 { X: w * ax, Y: h * ay, Z: 0.0 })?;
        let k = format!("Max(g.w / {w}, 1)");
        v.StartAnimation(h!("Scale"), &self.expr(&HSTRING::from(format!("Vector3({k}, {k}, 1)")))?)
    }
    /// What flies goes along with the glass, and with the list it is to land in.
    pub fn lead(&self, list: Option<&ContainerVisual>) -> Result<()> {
        let x = self.expr(if list.is_some() { h!("Vector3(g.px, g.py + l.Offset.Y, 0)") } else { h!("Vector3(g.px, g.py, 0)") })?;
        if let Some(l) = list {
            x.SetReferenceParameter(h!("l"), l)?;
        }
        self.flock.StartAnimation(h!("Offset"), &x)
    }

    fn numbers(&self, s: Shape) -> [f32; 5] {
        let (ax, ay) = self.anchor.get();
        [s.rect.x + s.rect.w * ax, s.rect.y + s.rect.h * ay, s.rect.w, s.rect.h, s.radius]
    }

    /// Change the resting point without moving anything.
    pub fn set_anchor(&self, ax: f32, ay: f32) -> Result<()> {
        if self.anchor.get() == (ax, ay) {
            return Ok(());
        }
        let now = Instant::now();
        let shape = self.shape(now);
        self.anchor.set((ax, ay));
        self.props.InsertScalar(h!("ax"), ax)?;
        self.props.InsertScalar(h!("ay"), ay)?;
        self.move_to(shape, None)
    }

    /// Head for a shape. `None` jumps there.
    pub fn move_to(&self, s: Shape, spring: Option<Spring>) -> Result<()> {
        self.send(s, [spring; 5])
    }
    /// Wear the shadow that is as round as the glass is going to be.
    fn shade(&self, radius: f32) -> Result<()> {
        let between = (CORNERS[0] + CORNERS[1]) / 2.0 / 34.0;
        match &*self.shades.borrow() {
            // Told from how far it reaches, which is 34 at 100 %.
            Some(s) => self.shadow.SetBrush(&s[(radius > between * self.reach.get()) as usize]),
            None => self.shadow.SetBrush(None::<&CompositionBrush>),
        }
    }
    /// The same with a spring for each: the two of the point that stays, the width, the height and the radius.
    pub fn send(&self, s: Shape, springs: [Option<Spring>; 5]) -> Result<()> {
        self.shade(s.radius)?;
        let now = Instant::now();
        let target = self.numbers(s);
        let mut vals = self.values.borrow_mut();
        let (seen, mut began, mut waits) = (self.clocks(now), self.began.get(), self.waits.get());
        for (i, (a, spring)) in vals.iter_mut().zip(springs).enumerate() {
            if a.target() == target[i] && (spring.is_some() || a.settled(seen[i])) {
                continue;
            }
            (began[i], waits[i]) = ((now, seen[i]), true);
            self.began.set(began);
            self.waits.set(waits);
            drive(&self.gfx.compositor, &self.props, NAMES[i], a, target[i], spring, seen[i])?;
        }
        Ok(())
    }
    /// The same for what a hand has let go: it sets out as fast as it was going, in pixels per second.
    pub fn throw(&self, s: Shape, spring: Option<Spring>, speed: (f32, f32)) -> Result<()> {
        if let Some(on) = spring {
            let (now, target) = (self.clocks(Instant::now()), self.numbers(s));
            let mut vals = self.values.borrow_mut();
            for (i, v) in [speed.0, speed.1].into_iter().enumerate() {
                let at = vals[i].value(now[i]);
                // What is there already stays there.
                if at != target[i] {
                    vals[i].throw(now[i], at, on, v);
                }
            }
        }
        self.move_to(s, spring)
    }
    /// It moves, but the compositor has not begun with it yet.
    pub fn waits(&self) -> bool {
        self.waits.get().contains(&true)
    }
    /// The compositor has all changes now, and its springs start. With a lot to paint that is 20 ms after they were set.
    pub fn started(&self, now: Instant) {
        let mut began = self.began.get();
        began.iter_mut().zip(self.waits.replace([false; 5])).filter(|b| b.1).for_each(|(b, _)| b.0 = now);
        self.began.set(began);
    }
    /// What time it is for each spring. The compositor does not count exactly as our clock does.
    fn clocks(&self, now: Instant) -> [Instant; 5] {
        // Not for ever, should nobody say that they have started.
        let late = |waits| if waits { Duration::from_millis(100) } else { Duration::ZERO };
        let (pace, waits) = (crate::frames::pace(), self.waits.get());
        [0, 1, 2, 3, 4].map(|i| {
            let (real, spring) = self.began.get()[i];
            spring + now.saturating_duration_since(real + late(waits[i])).mul_f64(pace)
        })
    }
    /// Put what has arrived where it belongs once more. A spring that runs while the screen is off can get
    /// stuck on its way, and nothing tells.
    pub fn settle(&self) -> Result<()> {
        let clocks = self.clocks(Instant::now());
        for ((a, name), now) in self.values.borrow_mut().iter_mut().zip(NAMES).zip(clocks) {
            if a.settled(now) {
                let to = a.target();
                drive(&self.gfx.compositor, &self.props, name, a, to, None, now)?;
            }
        }
        Ok(())
    }
    /// It comes out of other glass there, and goes back. Only Liquid Glass holds on to it. `host`: what lies above both.
    pub fn joined(&self, mouth: Mouth, scale: f32, host: &ContainerVisual) -> Result<()> {
        self.part()?;
        let Some(brush) = &*self.liquid.borrow() else { return Ok(()) };
        let n = Neck::new(&self.gfx, &self.props, brush, self.rim.Size()?, mouth, scale)?;
        host.Children()?.InsertAtBottom(&n.visual)?;
        self.neck.replace(Some(n));
        Ok(())
    }
    /// Nothing holds it any more.
    pub fn part(&self) -> Result<()> {
        self.neck.take().map_or(Ok(()), |n| n.visual.Parent()?.Children()?.Remove(&n.visual))
    }
    /// Whether it comes out of other glass.
    pub fn holds(&self) -> bool {
        self.neck.borrow().is_some()
    }
    /// See `Neck::melts`.
    pub fn melts(&self, now: Instant) -> Option<(f32, f32, f32)> {
        self.neck.borrow().as_ref()?.melts(self.shape(now))
    }
    /// Where it is on screen right now.
    pub fn shape(&self, now: Instant) -> Shape {
        let (v, t) = (self.values.borrow(), self.clocks(now));
        let [px, py, w, h, r] = [0, 1, 2, 3, 4].map(|i| v[i].value(t[i]));
        let (ax, ay) = self.anchor.get();
        Shape { rect: rect(px - w * ax, py - h * ay, w, h), radius: r }
    }
    /// The same with everything that takes it along.
    pub fn seen(&self, now: Instant) -> Shape {
        let s = self.shape(now);
        let [x, y, _] = self.lifted.now(now);
        let r = s.rect.offset(x, y);
        let Some([x, y, k]) = self.carried.borrow().as_ref().map(|c| c.now(now)) else { return Shape { rect: r, ..s } };
        // Around the point that stays while it grows, see `rest`.
        let (ax, ay) = self.anchor.get();
        let (cx, cy) = (s.rect.x + s.rect.w * ax, s.rect.y + s.rect.h * ay);
        Shape { rect: rect(cx + (r.x - cx) * k + x, cy + (r.y - cy) * k + y, r.w * k, r.h * k), radius: s.radius * k }
    }
    /// Whether any of that moves.
    pub fn moves(&self, now: Instant) -> bool {
        !(self.settled(now) && self.lifted.rests(now) && self.carried.borrow().as_ref().is_none_or(|c| c.rests(now)))
    }
    pub fn target(&self) -> Shape {
        let v = self.values.borrow();
        let [px, py, w, h, r] = [0, 1, 2, 3, 4].map(|i| v[i].target());
        let (ax, ay) = self.anchor.get();
        Shape { rect: rect(px - w * ax, py - h * ay, w, h), radius: r }
    }
    /// How long until nothing of it is more than a pixel from where it belongs.
    pub fn left(&self, now: Instant) -> Duration {
        self.values.borrow().iter().zip(self.clocks(now)).map(|(v, t)| v.left(t, 1.0)).max().unwrap_or_default()
    }
    pub fn settled(&self, now: Instant) -> bool {
        self.values.borrow().iter().zip(self.clocks(now)).all(|(v, t)| v.settled(t))
    }
    pub fn visible(&self) -> bool {
        self.visible.get()
    }
    pub fn show(&self) -> Result<()> {
        self.visible.set(true);
        self.fade_until.set(None);
        self.root.SetIsVisible(true)?;
        fade(&self.root, None, 1.0, Duration::ZERO, Duration::ZERO)?;
        scale(&self.root, None, 1.0, None, Duration::ZERO)
    }
    pub fn hide(&self) -> Result<()> {
        self.visible.set(false);
        self.fade_until.set(None);
        self.root.SetIsVisible(false)
    }
    /// Have all of it drawn again for a moment. Windows keeps the blur it has until something in front of
    /// it changes, even one that was made while other glass was open.
    pub fn freshen(&self) -> Result<()> {
        fade(&self.veil, Some(1.0), 0.0, Duration::from_millis(1500), Duration::ZERO)
    }
    /// Only what is in it can be seen, because it lies on glass that is there for several.
    pub fn bare(&self, on: bool, time: Duration) -> Result<()> {
        if self.bare.replace(on) == on {
            return Ok(());
        }
        let parts: [Visual; 4] = [self.shadow.cast()?, self.backdrop.cast()?, self.tint.cast()?, self.rim.cast()?];
        parts.iter().try_for_each(|v| fade(v, None, if on { 0.0 } else { 1.0 }, time, Duration::ZERO))
    }
    pub fn is_bare(&self) -> bool {
        self.bare.get()
    }
    /// It ends where windows begin, so it throws no shadow on them.
    pub fn flat(&self) -> Result<()> {
        self.shadow.SetIsVisible(false)
    }
    /// Give way a little under the finger.
    pub fn press(&self, down: bool, on: Option<Spring>) -> Result<()> {
        if self.pressed.replace(down) == down {
            return Ok(());
        }
        let r = self.target().rect;
        self.root.SetCenterPoint(Vector3 { X: r.cx(), Y: r.cy(), Z: 0.0 })?;
        scale(&self.root, None, if down { 0.955 } else { 1.0 }, on, Duration::ZERO)
    }
    /// How far it is to rise.
    pub fn lifted(&self) -> (f32, f32) {
        let [x, y, _] = self.lifted.at.get().map(|a| a.target());
        (x, y)
    }
    /// Rise towards the pointer by so many pixels; none to lie down again.
    pub fn lift(&self, by: (f32, f32), on: Option<Spring>) -> Result<()> {
        for (i, name, to) in [(0, h!("Offset.X"), by.0), (1, h!("Offset.Y"), by.1)] {
            if self.lifted.at.get()[i].target() != to {
                self.lifted.go(i, None, to, on, Duration::ZERO, None);
                go(&self.root, name, None, to, on, Duration::ZERO)?;
            }
        }
        Ok(())
    }
    /// The point that stays while the glass grows, for expressions about it.
    pub(crate) fn rest(&self, v: &Visual) -> Result<()> {
        let x = self.gfx.compositor.CreateExpressionAnimationWithExpression(h!("Vector3(g.px, g.py, 0)"))?;
        x.SetReferenceParameter(h!("g"), &self.props)?;
        v.StartAnimation(h!("CenterPoint"), &x)
    }
    pub fn anchor(&self) -> (f32, f32) {
        self.anchor.get()
    }
    /// Fade and scale in from the point nearest its owner.
    pub fn pop_in(&self, from: (f32, f32), time: Duration) -> Result<()> {
        self.show()?;
        if time.is_zero() {
            return Ok(());
        }
        self.root.SetCenterPoint(Vector3 { X: from.0, Y: from.1, Z: 0.0 })?;
        fade(&self.root, Some(0.0), 1.0, time, Duration::ZERO)?;
        zoom(&self.root, Some(0.93), 1.0, time)
    }
    pub fn pop_out(&self, time: Duration) -> Result<()> {
        if time.is_zero() || !self.visible() {
            return self.hide();
        }
        self.fade_out(time)?;
        zoom(&self.root, None, 0.96, time)
    }
    /// Appear in place. On its way out it turns around where it is.
    pub fn fade_in(&self, time: Duration) -> Result<()> {
        let from = (!self.leaving()).then_some(0.0);
        self.visible.set(true);
        self.fade_until.set(None);
        self.root.SetIsVisible(true)?;
        fade(&self.root, from, 1.0, time, Duration::ZERO)
    }
    pub fn fade_out(&self, time: Duration) -> Result<()> {
        self.visible.set(false);
        self.fade_until.set(Some(Instant::now() + time));
        fade(&self.root, None, 0.0, time, Duration::ZERO)
    }
    /// On its way out, but still to be seen.
    pub fn leaving(&self) -> bool {
        self.fade_until.get().is_some()
    }
    /// Finish a `pop_out`. Returns when to call again.
    pub fn tick(&self, now: Instant) -> Result<Option<Instant>> {
        match self.fade_until.get() {
            Some(t) if now >= t => self.hide().map(|_| None),
            other => Ok(other),
        }
    }
}

/// Run one number on a spring in the compositor, starting from where it is and how fast it moves.
pub fn drive(c: &Compositor, props: &CompositionPropertySet, name: &HSTRING, a: &mut Animated, target: f32, spring: Option<Spring>, now: Instant) -> Result<()> {
    let (from, rests) = (a.value(now), a.settled(now));
    let mut v = a.go(now, target, spring);
    if let Some(s) = spring.filter(|_| rests) {
        v = (target - from) * s.omega * Motion::KICK;
        a.throw(now, target, s, v);
    }
    match spring {
        Some(s) if !a.settled(now) => {
            let x = c.CreateSpringScalarAnimation()?;
            x.SetDampingRatio(s.zeta)?;
            x.SetPeriod(span(s.period()))?;
            // From where it is, which the compositor knows better: while we were painting, it may have gone on.
            x.SetInitialVelocity(v)?;
            x.SetFinalValue(&single(target)?)?;
            props.StartAnimation(name, &x)
        }
        _ => {
            props.InsertScalar(name, target)?;
            put(props, name, target)
        }
    }
}

pub fn fade(v: &impl Interface, from: Option<f32>, to: f32, time: Duration, delay: Duration) -> Result<()> {
    fade_by(ease, v, from, to, time, delay)
}
/// Stays in sight for most of the time, for what should be seen leaving.
pub fn fade_late(v: &impl Interface, to: f32, time: Duration, delay: Duration) -> Result<()> {
    fade_by(|c| c.CreateCubicBezierEasingFunction(Vector2 { X: 0.4, Y: 0.0 }, Vector2 { X: 0.85, Y: 1.0 }), v, None, to, time, delay)
}
fn fade_by(ease: impl Fn(&Compositor) -> Result<CubicBezierEasingFunction>, v: &impl Interface, from: Option<f32>, to: f32, time: Duration, delay: Duration) -> Result<()> {
    let v: Visual = v.cast()?;
    if time.is_zero() {
        v.SetOpacity(to)?;
        return put(&v, h!("Opacity"), to);
    }
    let c = v.Compositor()?;
    let a = c.CreateScalarKeyFrameAnimation()?;
    if let Some(f) = from {
        a.InsertKeyFrame(0.0, f)?;
    }
    a.InsertKeyFrameWithEasingFunction(1.0, to, &ease(&c)?)?;
    a.SetDuration(span(time))?;
    if !delay.is_zero() {
        a.SetDelayTime(span(delay))?;
        a.SetDelayBehavior(AnimationDelayBehavior::SetInitialValueBeforeDelay)?;
    }
    v.StartAnimation(h!("Opacity"), &a)
}

/// Both sides of a visual's size, each animated on its own: other movements touch only one of them.
const SIDES: [&HSTRING; 2] = [h!("Scale.X"), h!("Scale.Y")];

pub fn zoom(v: &impl Interface, from: Option<f32>, to: f32, time: Duration) -> Result<()> {
    let v: Visual = v.cast()?;
    let c = v.Compositor()?;
    let a = c.CreateScalarKeyFrameAnimation()?;
    if let Some(f) = from {
        a.InsertKeyFrame(0.0, f)?;
    }
    a.InsertKeyFrameWithEasingFunction(1.0, to, &ease(&c)?)?;
    a.SetDuration(span(time.max(Duration::from_millis(1))))?;
    SIDES.iter().try_for_each(|n| v.StartAnimation(n, &a))
}

/// Set one number of something that may be moving, at once. An animation surely takes the place of
/// the one before. A value set after stopping that one can get lost, because the compositor skips
/// what it believes to be there already and does not know where the animation has got to.
pub fn put(o: &impl Interface, name: &HSTRING, v: f32) -> Result<()> {
    let o: CompositionObject = o.cast()?;
    let a = o.Compositor()?.CreateScalarKeyFrameAnimation()?;
    a.InsertKeyFrame(0.0, v)?;
    a.InsertKeyFrame(1.0, v)?;
    a.SetDuration(span(Duration::from_millis(1)))?;
    o.StartAnimation(name, &a)
}

/// Send one number of something to a value: on a spring that starts from where it is, as fast as it
/// moves, or from `from`; without a spring at once. It sets out `after` a while.
pub fn go(o: &impl Interface, name: &HSTRING, from: Option<f32>, to: f32, on: Option<Spring>, after: Duration) -> Result<()> {
    go_at(o, name, from, to, on, after, None)
}
/// The same with a speed of its own to set out with.
pub fn go_at(o: &impl Interface, name: &HSTRING, from: Option<f32>, to: f32, on: Option<Spring>, after: Duration, speed: Option<f32>) -> Result<()> {
    let o: CompositionObject = o.cast()?;
    let c = o.Compositor()?;
    // A spring without a way to go would not even start, and leave everything as it is.
    let Some(s) = on.filter(|_| from != Some(to)) else {
        return put(&o, name, to);
    };
    let a = c.CreateSpringScalarAnimation()?;
    a.SetDampingRatio(s.zeta)?;
    a.SetPeriod(span(s.period()))?;
    a.SetFinalValue(&single(to)?)?;
    if let Some(f) = from {
        a.SetInitialValue(&single(f)?)?;
    }
    if let Some(v) = speed {
        a.SetInitialVelocity(v)?;
    }
    if !after.is_zero() {
        a.SetDelayTime(span(after))?;
        a.SetDelayBehavior(AnimationDelayBehavior::SetInitialValueBeforeDelay)?;
    }
    o.StartAnimation(name, &a)
}
pub fn scale(v: &impl Interface, from: Option<f32>, to: f32, on: Option<Spring>, after: Duration) -> Result<()> {
    SIDES.iter().try_for_each(|n| go(v, n, from, to, on, after))
}

/// Quick start, long soft landing.
pub fn ease(c: &Compositor) -> Result<CubicBezierEasingFunction> {
    c.CreateCubicBezierEasingFunction(Vector2 { X: 0.16, Y: 1.0 }, Vector2 { X: 0.3, Y: 1.0 })
}
