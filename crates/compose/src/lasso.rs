//! A sheet of glass that is pulled over the desktop by one corner. What lies under it has to stay readable, so only its lip is
//! frosted, and nothing of it is a picture taken of the screen: the compositor puts it together, so it is as quick as the pointer.
use crate::effect::Effect;
use crate::gfx::Gfx;
use crate::glass::{self, ui_color};
use smooth_shapes::{color::Color, rect, Rect};
use std::time::Duration;
use windows::core::*;
use windows::Graphics::Effects::IGraphicsEffectSource;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

/// At 100 %: how round it is, how wide its lip is, and how far its shadow goes.
const ROUND: f32 = 8.0;
const LIP: f32 = 10.0;
const SHADE: f32 = 10.0;
/// The pictures of its corners are painted once, large enough for a screen at 200 %.
const FINE: f32 = 2.0;
/// The hairline from the upper left corner to the lower right one: how white it is where. The same from both ends, or one side
/// looks thicker than the one across.
const LINE: [(f32, f32); 5] = [(0.0, 0.40), (0.14, 0.24), (0.5, 0.20), (0.86, 0.24), (1.0, 0.40)];
const IN: Duration = Duration::from_millis(80);
pub const OUT: Duration = Duration::from_millis(180);

pub struct Lasso {
    pub root: ContainerVisual,
    lip: SpriteVisual,
    sheet: SpriteVisual,
    rim: ShapeVisual,
    line: CompositionRoundedRectangleGeometry,
    /// With how much of their size the corners of the two pictures are shown.
    nine: [CompositionNineGridBrush; 2],
}

/// The light on the sheet and its shadow, or how frosted it is, around all four corners: `n`×`n` pixels of premultiplied BGRA.
fn corners(shade: f32, dot: impl Fn(f32, (f32, f32)) -> [f32; 2]) -> (u32, Vec<u8>) {
    let half = (shade + ROUND + LIP) * FINE + 1.0;
    let n = (half * 2.0) as u32;
    let edge = half / FINE - shade - ROUND;
    let at = |v: u32| (v as f32 + 0.5 - half) / FINE;
    let mut out = Vec::with_capacity((n * n * 4) as usize);
    for (y, x) in (0..n).flat_map(|y| (0..n).map(move |x| (y, x))) {
        let (px, py) = (at(x), at(y));
        let (qx, qy) = (px.abs() - edge, py.abs() - edge);
        let far = qx.max(0.0).hypot(qy.max(0.0));
        let d = far + qx.max(qy).min(0.0) - ROUND;
        let out_of = match (qx > 0.0 && qy > 0.0, qx > qy) {
            (true, _) => (qx / far, qy / far),
            (_, true) => (1.0, 0.0),
            _ => (0.0, 1.0),
        };
        let [grey, a] = dot(d, (out_of.0 * px.signum(), out_of.1 * py.signum())).map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
        out.extend_from_slice(&[grey.min(a), grey.min(a), grey.min(a), a]);
    }
    (n, out)
}
fn soft(from: f32, to: f32, v: f32) -> f32 {
    let t = ((v - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
/// `d` is how far a point is outside of the edge, `(nx, ny)` which way is out. Premultiplied grey and how much covers.
fn sheet(d: f32, (nx, ny): (f32, f32)) -> [f32; 2] {
    let inside = (0.5 - d * FINE).clamp(0.0, 1.0);
    // Light comes in at the upper left corner and leaves at the opposite one, as on our other glass. All four sides are the same.
    let corner = soft(0.75, 1.0, (nx + ny).abs() * std::f32::consts::FRAC_1_SQRT_2);
    let light = (0.08 + corner * 0.16) * soft(4.0, 0.0, -d);
    let dark = 0.03 * soft(0.0, 3.0, -d) * soft(ROUND, 3.0, -d);
    let mut c = [0.62 * 0.22, 0.22];
    for (grey, a) in [(0.0, dark), (1.0, light)] {
        c = [grey * a + c[0] * (1.0 - a), a + c[1] * (1.0 - a)];
    }
    // Wide and soft, with a thin line close to it: a light wallpaper has to show where the glass ends.
    let shadow = 0.10 * (1.0 - d / SHADE).clamp(0.0, 1.0).powi(2) + 0.14 * (1.0 - d / 1.5).clamp(0.0, 1.0);
    [c[0] * inside, c[1] * inside + shadow * (1.0 - inside)]
}
fn frost(d: f32, _: (f32, f32)) -> [f32; 2] {
    let a = (0.5 - d * FINE).clamp(0.0, 1.0) * (1.0 + d / LIP).clamp(0.0, 1.0).powf(1.5) * 0.92;
    [a, a]
}

impl Lasso {
    /// The calling thread needs a dispatcher queue. `clear`: what is behind it may be seen blurred.
    pub fn new(clear: bool) -> Result<Lasso> {
        // Only for painting these two. Then it goes, and with it the memory it takes.
        let gfx = Gfx::new()?;
        let c = &gfx.compositor;
        let nine = |(n, px): (u32, Vec<u8>), shade: f32| -> Result<CompositionNineGridBrush> {
            let layer = gfx.layer()?;
            layer.paint(n as f32, n as f32, 1.0, |p| p.raw(n, n, &px))?;
            layer.stretch()?;
            let nine = c.CreateNineGridBrush()?;
            nine.SetInsets((shade + ROUND + LIP) * FINE)?;
            nine.SetSource(layer.brush())?;
            Ok(nine)
        };
        let nine = [nine(corners(0.0, frost), 0.0)?, nine(corners(SHADE, sheet), SHADE)?];
        let (root, lip, sheet, rim) = (c.CreateContainerVisual()?, c.CreateSpriteVisual()?, c.CreateSpriteVisual()?, c.CreateShapeVisual()?);
        if clear {
            let src = CompositionEffectSourceParameter::Create(h!("behind"))?;
            let grey = c.CreateEffectFactory(&Effect::saturation(src.cast::<IGraphicsEffectSource>()?, 0.5))?.CreateBrush()?;
            grey.SetSourceParameter(h!("behind"), &c.CreateHostBackdropBrush()?)?;
            let brush = c.CreateMaskBrush()?;
            brush.SetSource(&grey)?;
            brush.SetMask(&nine[0])?;
            lip.SetBrush(&brush)?;
        }
        sheet.SetBrush(&nine[1])?;
        let light = c.CreateLinearGradientBrush()?;
        light.SetEndPoint(Vector2 { X: 1.0, Y: 1.0 })?;
        for (at, a) in LINE {
            light.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(at, ui_color(Color::WHITE.alpha(a)))?)?;
        }
        let line = c.CreateRoundedRectangleGeometry()?;
        line.SetOffset(Vector2 { X: 0.5, Y: 0.5 })?;
        let shape = c.CreateSpriteShapeWithGeometry(&line)?;
        shape.SetStrokeThickness(1.0)?;
        shape.SetStrokeBrush(&light)?;
        rim.Shapes()?.Append(&shape)?;
        let kids = root.Children()?;
        kids.InsertAtTop(&lip)?;
        kids.InsertAtTop(&sheet)?;
        kids.InsertAtTop(&rim)?;
        root.SetOpacity(0.0)?;
        Ok(Lasso { root, lip, sheet, rim, line, nine })
    }
    /// Be there, at once. `scale` is that of the screen.
    pub fn cover(&self, r: Rect, scale: f32) -> Result<()> {
        // What is smaller than its corners has smaller ones.
        let k = (r.w.min(r.h) / 2.0 / (ROUND + LIP)).min(scale);
        self.nine.iter().try_for_each(|n| n.SetInsetScales(k / FINE))?;
        let (size, shade) = (Vector2 { X: r.w, Y: r.h }, SHADE * k);
        self.root.SetOffset(Vector3 { X: r.x, Y: r.y, Z: 0.0 })?;
        self.root.SetCenterPoint(Vector3 { X: r.w / 2.0, Y: r.h / 2.0, Z: 0.0 })?;
        self.lip.SetSize(size)?;
        self.sheet.SetOffset(Vector3 { X: -shade, Y: -shade, Z: 0.0 })?;
        self.sheet.SetSize(Vector2 { X: r.w + shade * 2.0, Y: r.h + shade * 2.0 })?;
        self.rim.SetSize(size)?;
        self.line.SetSize(Vector2 { X: (r.w - 1.0).max(0.0), Y: (r.h - 1.0).max(0.0) })?;
        let round = (ROUND * k - 0.5).max(0.0);
        self.line.SetCornerRadius(Vector2 { X: round, Y: round })
    }
    pub fn come(&self) -> Result<()> {
        glass::scale(&self.root, None, 1.0, None, Duration::ZERO)?;
        glass::fade(&self.root, Some(0.0), 1.0, IN, Duration::ZERO)
    }
    /// Takes `OUT`. `moves`: it may become smaller on the way.
    pub fn go(&self, moves: bool) -> Result<()> {
        if moves {
            glass::zoom(&self.root, None, 0.97, OUT)?;
        }
        glass::fade(&self.root, None, 0.0, OUT, Duration::ZERO)
    }
}

/// From one corner to the one across, whichever way it was pulled.
pub fn between(a: (i32, i32), b: (i32, i32)) -> Rect {
    rect(a.0.min(b.0) as f32, a.1.min(b.1) as f32, (a.0 - b.0).abs() as f32, (a.1 - b.1).abs() as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pull_goes_any_way() {
        assert_eq!(between((-50, 80), (30, 20)), rect(-50.0, 20.0, 80.0, 60.0));
        assert_eq!(between((30, 20), (-50, 80)), between((-50, 80), (30, 20)));
    }
    #[test]
    fn the_sheet_is_clear_in_the_middle_and_lit_at_two_corners() {
        let [grey, a] = sheet(-(ROUND + LIP), (0.0, -1.0));
        assert!((a - 0.22).abs() < 0.001 && grey > 0.0, "icons are seen through it");
        assert_eq!(frost(-LIP, (1.0, 0.0)), [0.0; 2]);
        let lit = |n| sheet(-0.5, n)[0];
        assert!(lit((-0.7, -0.7)) > lit((0.7, -0.7)) && lit((0.7, 0.7)) == lit((-0.7, -0.7)));
        assert!(sheet(SHADE + 1.0, (1.0, 0.0))[1] == 0.0);
    }
    #[test]
    fn all_four_sides_are_alike() {
        for (n, px) in [corners(SHADE, sheet), corners(0.0, frost)] {
            let at = |x: u32, y: u32| px[((y * n + x) * 4) as usize..][..4].to_vec();
            // From each side to the middle.
            for i in 0..n / 2 {
                let left = at(i, n / 2);
                assert_eq!([at(n - 1 - i, n / 2), at(n / 2, i), at(n / 2, n - 1 - i)], [(); 3].map(|_| left.clone()), "{i} pixels in");
            }
            // And the two corners the light goes through.
            assert!((0..n * n).all(|i| at(i % n, i / n) == at(n - 1 - i % n, n - 1 - i / n)));
        }
        assert!(LINE.iter().zip(LINE.iter().rev()).all(|(a, b)| (a.0 - (1.0 - b.0)).abs() < 1e-6 && a.1 == b.1));
    }
}
