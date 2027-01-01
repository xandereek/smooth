//! What still holds a drop of glass to the one it came out of: a neck that gets thinner the further they are apart, and is gone
//! before the drop has come to rest. The compositor makes it out of the numbers of the drop, so it is never late, and the
//! shader lets the light run from one into the other there (`neck` in liquid.hlsl).
use crate::gfx::Gfx;
use crate::glass::Shape;
use smooth_shapes::Rect;
use windows::core::*;
use windows::Graphics::{IGeometrySource2D, IGeometrySource2D_Impl};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::System::WinRT::Graphics::Direct2D::*;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

/// The outline is made this large and shrunk, or its curves would have corners.
const FINE: f32 = 1000.0;
/// How far it reaches into both, over their hairlines.
const LAP: f32 = 2.0;
/// How wide it is at most, from its middle, as a part of the drop and in units of the interface.
const PART: f32 = 0.2;
const WIDE: f32 = 34.0;
/// While the drop is still inside there is none. It comes this far before they part, in units of the interface.
const BEFORE: f32 = 12.0;

/// Where a drop comes out, in pixels: on the side of the other glass that looks into the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mouth {
    /// That side, across the bar.
    pub foot: f32,
    /// From the edge of the screen into it.
    pub inward: (f32, f32),
    /// How far apart they are when it breaks.
    pub most: f32,
}
impl Mouth {
    fn upright(&self) -> bool {
        self.inward.0 != 0.0
    }
    /// How far the drop is from it, how wide the neck is then from its middle, and how deep it reaches.
    fn neck(&self, drop: Rect, radius: f32, scale: f32) -> (f32, f32, f32) {
        let gap = match self.inward {
            (x, _) if x > 0.0 => drop.x - self.foot,
            (x, _) if x < 0.0 => self.foot - drop.right(),
            (_, y) if y > 0.0 => drop.y - self.foot,
            _ => self.foot - drop.bottom(),
        };
        let half = (drop.w.min(drop.h) * PART).min(WIDE * scale) * (1.0 - gap / self.most).clamp(0.0, 1.0) * (1.0 + gap / (BEFORE * scale)).clamp(0.0, 1.0);
        let round = radius.min(drop.w.min(drop.h) / 2.0).max(1.0);
        (gap, half, gap.max(0.0) + 2.0 * LAP + half * half / (2.0 * round))
    }
}

pub(crate) struct Neck {
    pub visual: ContainerVisual,
    mouth: Mouth,
    scale: f32,
}
impl Neck {
    /// `g`: the numbers of the drop, which stays at the middle of its side towards the edge; `size`: of the screen.
    pub fn new(gfx: &Gfx, g: &CompositionPropertySet, brush: &CompositionBrush, size: Vector2, mouth: Mouth, scale: f32) -> Result<Neck> {
        let c = &gfx.compositor;
        let visual = c.CreateContainerVisual()?;
        visual.SetSize(size)?;
        let glass = c.CreateSpriteVisual()?;
        glass.SetSize(size)?;
        glass.SetBrush(brush)?;
        visual.Children()?.InsertAtTop(&glass)?;

        let (x, y) = mouth.inward;
        let outline = Outline { geometry: outline(&gfx.factory, mouth.inward)?.cast()? };
        let path = c.CreatePathGeometryWithPath(&CompositionPath::Create(&IGeometrySource2D::from(outline))?)?;
        let clip = c.CreateGeometricClipWithGeometry(&path)?;
        // The same as in `Mouth::neck`.
        let (foot, along, across) = (mouth.foot, if mouth.upright() { "g.py" } else { "g.px" }, if mouth.upright() { "g.px" } else { "g.py" });
        let sign = x + y;
        let gap = format!("({sign} * ({across} - {foot}))");
        let half = format!("(Min(Min(g.w, g.h) * {PART}, {}) * Clamp(1 - {gap} / {}, 0, 1) * Clamp(1 + {gap} / {}, 0, 1))", WIDE * scale, mouth.most, BEFORE * scale);
        let round = "Max(Min(g.r, Min(g.w, g.h) / 2), 1)";
        let deep = format!("(Max({gap}, 0) + {} + {half} * {half} / (2 * {round}))", 2.0 * LAP);
        let (wide, deep, base) = (format!("{half} / {FINE}"), format!("{deep} / {FINE}"), foot - sign * LAP);
        let pair = |a: &str, b: &str| if mouth.upright() { format!("Vector2({b}, {a})") } else { format!("Vector2({a}, {b})") };
        for (name, e) in [(h!("Offset"), pair(along, &base.to_string())), (h!("Scale"), pair(&wide, &deep))] {
            let e = c.CreateExpressionAnimationWithExpression(&HSTRING::from(e))?;
            e.SetReferenceParameter(h!("g"), g)?;
            clip.StartAnimation(name, &e)?;
        }
        visual.SetClip(&clip)?;
        visual.SetOffset(Vector3::default())?;
        Ok(Neck { visual, mouth, scale })
    }
    /// Where the light runs from one into the other while the drop is there: the middle, and how far around it.
    pub fn melts(&self, drop: Shape) -> Option<(f32, f32, f32)> {
        let (m, r) = (self.mouth, drop.rect);
        let (gap, half, _) = m.neck(r, drop.radius, self.scale);
        let (at, along) = (m.foot + (m.inward.0 + m.inward.1) * gap / 2.0, if m.upright() { r.cy() } else { r.cx() });
        let (x, y) = if m.upright() { (at, along) } else { (along, at) };
        (half > 0.5).then_some((x, y, 2.4 * half + gap.abs()))
    }
}

/// From one side to the other and narrow in between, `FINE` wide to both sides and as deep, into the screen from 0.
fn outline(factory: &ID2D1Factory1, (ix, iy): (f32, f32)) -> Result<ID2D1PathGeometry1> {
    let at = |across: f32, deep: f32| {
        let (a, d) = (across * FINE, deep * FINE);
        Vector2 { X: if ix != 0.0 { d * ix } else { a }, Y: if ix != 0.0 { a } else { d * iy } }
    };
    const WAIST: f32 = 0.42;
    unsafe {
        let path = factory.CreatePathGeometry()?;
        let sink = path.Open()?;
        let to = |a: Vector2, b: Vector2, c: Vector2| sink.AddBezier(&D2D1_BEZIER_SEGMENT { point1: a, point2: b, point3: c });
        sink.BeginFigure(at(-1.0, 0.0), D2D1_FIGURE_BEGIN_FILLED);
        to(at(-0.55, 0.0), at(-WAIST, 0.2), at(-WAIST, 0.5));
        to(at(-WAIST, 0.8), at(-0.55, 1.0), at(-1.0, 1.0));
        sink.AddLine(at(1.0, 1.0));
        to(at(0.55, 1.0), at(WAIST, 0.8), at(WAIST, 0.5));
        to(at(WAIST, 0.2), at(0.55, 0.0), at(1.0, 0.0));
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
        Ok(path)
    }
}

/// An outline made by Direct2D, as the compositor takes it.
#[implement(IGeometrySource2D, IGeometrySource2DInterop)]
struct Outline {
    geometry: ID2D1Geometry,
}
impl IGeometrySource2D_Impl for Outline_Impl {}
impl IGeometrySource2DInterop_Impl for Outline_Impl {
    fn GetGeometry(&self) -> Result<ID2D1Geometry> {
        Ok(self.geometry.clone())
    }
    fn TryGetGeometryUsingFactory(&self, _: Ref<ID2D1Factory>) -> Result<ID2D1Geometry> {
        Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use smooth_shapes::rect;

    #[test]
    fn a_neck_gets_thinner_until_it_breaks() {
        let m = Mouth { foot: 1000.0, inward: (0.0, -1.0), most: 10.0 };
        let at = |gap: f32| m.neck(rect(400.0, 1000.0 - gap - 120.0, 120.0, 120.0), 60.0, 1.0);
        assert_eq!(at(-20.0).1, 0.0, "still inside");
        assert_eq!(at(0.0).1, 24.0);
        assert!(at(2.0).1 > at(6.0).1 && at(6.0).1 > 0.0);
        assert_eq!(at(10.0).1, 0.0);
        assert_eq!(at(4.0).0, 4.0);
        let left = Mouth { foot: 50.0, inward: (1.0, 0.0), most: 10.0 };
        assert_eq!(left.neck(rect(53.0, 0.0, 100.0, 100.0), 50.0, 1.0).0, 3.0);
    }
}
