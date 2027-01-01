//! A drop of glass under the pointer that shows the screen from close up, to pick a colour. It looks at a picture of the screens
//! that is painted once: following the pointer only tells the compositor which part of it to show, so the drop is as quick as that.
use crate::effect::Effect;
use crate::gfx::{Gfx, Layer};
use crate::glass::{fade, go, scale, ui_color};
use crate::painter::{Align, Bitmap, TextStyle};
use smooth_motion::Motion;
use smooth_shapes::color::{Color, Palette};
use smooth_shapes::{rect, Rect};
use std::rc::Rc;
use std::time::Duration;
use windows::core::*;
use windows::Graphics::Effects::IGraphicsEffectSource;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

/// How many pixels of the screen it shows side by side, an odd number, so that one is in the middle.
const ACROSS: i32 = 15;
/// At 100 %: a pixel of the screen, the lip of the drop, and the card with what the colour is called.
const CELL: f32 = 9.0;
const LIP: f32 = 8.0;
const CARD: (f32, f32) = (164.0, 46.0);
const GAP: f32 = 12.0;
/// How much larger the lip shows what is behind it.
const BENT: f32 = 1.7;
/// How long it takes to go.
pub const OUT: Duration = Duration::from_millis(140);

/// Where things are around the pointer, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sizes {
    cell: i32,
    lip: i32,
    card: (i32, i32),
    gap: i32,
}
impl Sizes {
    /// All of them whole, or the pixels would not be crisp.
    fn new(k: f32) -> Sizes {
        let px = |v: f32| (v * k).round() as i32;
        Sizes { cell: px(CELL), lip: px(LIP), card: (px(CARD.0), px(CARD.1)), gap: px(GAP) }
    }
    fn lens(&self) -> i32 {
        self.cell * ACROSS
    }
    /// From the pointer to the left and upper side of the lens.
    fn half(&self) -> i32 {
        self.lens() / 2
    }
    /// Where the picture of the screens begins in the lens, for the pixel under the pointer to be in the middle.
    fn from(&self, at: i32) -> i32 {
        (ACROSS / 2 - at) * self.cell
    }
    /// Where the card is, from the pointer: under the lens, or above it where there is no room, and never over a side of the screen.
    fn card_at(&self, (x, y): (i32, i32), screen: Rect) -> (i32, i32) {
        let (w, h) = self.card;
        let far = self.half() + self.lip + self.gap;
        let below = (y + far + h) as f32 <= screen.bottom();
        let left = (x - w / 2).min(screen.right() as i32 - w - self.gap).max(screen.x as i32 + self.gap);
        (left - x, if below { far } else { -far - h })
    }
}

pub struct Loupe {
    gfx: Rc<Gfx>,
    pal: Palette,
    motion: Motion,
    /// Its origin is that of the picture.
    pub root: ContainerVisual,
    picture: Layer,
    size: (i32, i32),
    worn: Option<Worn>,
}
/// What is made for a screen of one scale.
struct Worn {
    k: f32,
    s: Sizes,
    /// Its origin is the pointer.
    drop: ContainerVisual,
    near: CompositionSurfaceBrush,
    lip: CompositionSurfaceBrush,
    behind: CompositionSurfaceBrush,
    card: ContainerVisual,
    words: Layer,
    /// Where the card is heading, above or below.
    side: i32,
}

fn v2(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}
fn v3(x: f32, y: f32) -> Vector3 {
    Vector3 { X: x, Y: y, Z: 0.0 }
}

impl Loupe {
    /// The calling thread needs a dispatcher queue. `size`: of all screens together.
    pub fn new(size: (i32, i32), pal: Palette, motion: Motion, font: &str) -> Result<Loupe> {
        let gfx = Gfx::new()?;
        gfx.shared.set_family(font);
        let (root, picture) = (gfx.compositor.CreateContainerVisual()?, gfx.layer()?);
        picture.paint(size.0 as f32, size.1 as f32, 1.0, |_| {})?;
        Ok(Loupe { gfx, pal, motion, root, picture, size, worn: None })
    }
    /// This part of the screens looks like that now.
    pub fn show(&self, r: Rect, bgra: Vec<u8>) -> Result<()> {
        let b = Bitmap::new(r.w as u32, r.h as u32, bgra);
        self.picture.patch(r, (self.size.0 as f32, self.size.1 as f32), 1.0, |p| p.image(&b, r, 0.0, 1.0))
    }
    /// The pointer is at that pixel of the picture, on a `screen` of the scale `k`.
    pub fn follow(&mut self, at: (i32, i32), screen: Rect, k: f32) -> Result<()> {
        if self.worn.as_ref().is_none_or(|w| w.k != k) {
            let first = self.worn.is_none();
            let new = self.make(k)?;
            if let Some(old) = self.worn.replace(new) {
                self.root.Children()?.Remove(&old.drop)?;
            }
            let drop = &self.worn.as_ref().unwrap().drop;
            self.root.Children()?.InsertAtTop(drop)?;
            if first {
                fade(drop, Some(0.0), 1.0, self.motion.content_in(), Duration::ZERO)?;
                scale(drop, Some(0.6), 1.0, self.motion.panel(), Duration::ZERO)?;
            }
        }
        let on = self.motion.follow();
        let Some(w) = &mut self.worn else { return Ok(()) };
        let (s, (x, y)) = (w.s, at);
        let card = s.card_at(at, screen);
        w.drop.SetOffset(v3(x as f32, y as f32))?;
        w.near.SetOffset(v2(s.from(x) as f32, s.from(y) as f32))?;
        let out = (s.half() + s.lip) as f32;
        w.lip.SetOffset(v2(out - (x as f32 + 0.5) * BENT, out - (y as f32 + 0.5) * BENT))?;
        w.behind.SetOffset(v2(-(x + card.0) as f32, -(y + card.1) as f32))?;
        go(&w.card, h!("Offset.X"), None, card.0 as f32, None, Duration::ZERO)?;
        if w.side != card.1 {
            go(&w.card, h!("Offset.Y"), None, card.1 as f32, on.filter(|_| w.side != 0), Duration::ZERO)?;
            w.side = card.1;
        }
        Ok(())
    }
    /// The colour in the middle, on the card.
    pub fn name(&self, c: Color) -> Result<()> {
        let Some(w) = &self.worn else { return Ok(()) };
        let p = &self.pal;
        let line = |size, weight, color| TextStyle { size, weight, align: Align::Left, color, wrap: false };
        let [r, g, b] = [c.r, c.g, c.b].map(|v| (v * 255.0).round() as u8);
        w.words.paint(CARD.0, CARD.1, w.k, |q| {
            q.circle(25.0, 23.0, 14.0, c);
            q.rim(rect(11.0, 9.0, 28.0, 28.0), 14.0, if p.dark { Color::WHITE.alpha(0.5) } else { Color::BLACK.alpha(0.25) });
            q.text(&c.hex().to_uppercase(), rect(50.0, 6.0, CARD.0 - 56.0, 19.0), line(14.0, 600, p.text));
            q.text(&format!("RGB {r} {g} {b}"), rect(50.0, 24.0, CARD.0 - 56.0, 16.0), line(11.5, 400, p.dim));
        })
    }
    /// It shrinks away into the pointer. Gone after `OUT`.
    pub fn leave(&self) -> Result<()> {
        let Some(w) = self.worn.as_ref().filter(|_| !self.motion.reduced) else { return self.root.SetIsVisible(false) };
        fade(&w.drop, None, 0.0, OUT, Duration::ZERO)?;
        scale(&w.drop, None, 0.6, self.motion.retreat(), Duration::ZERO)
    }

    /// The picture of the screens, so many times as large.
    fn look(&self, times: f32, crisp: bool) -> Result<CompositionSurfaceBrush> {
        let b = self.gfx.compositor.CreateSurfaceBrushWithSurface(&self.picture.brush().Surface()?)?;
        b.SetStretch(CompositionStretch::None)?;
        b.SetHorizontalAlignmentRatio(0.0)?;
        b.SetVerticalAlignmentRatio(0.0)?;
        b.SetScale(v2(times, times))?;
        b.SetBitmapInterpolationMode(if crisp { CompositionBitmapInterpolationMode::NearestNeighbor } else { CompositionBitmapInterpolationMode::Linear })?;
        Ok(b)
    }
    fn blurred(&self, b: &CompositionSurfaceBrush, by: f32) -> Result<CompositionEffectBrush> {
        let src = CompositionEffectSourceParameter::Create(h!("b"))?;
        let brush = self.gfx.compositor.CreateEffectFactory(&Effect::blur(src.cast::<IGraphicsEffectSource>()?, by))?.CreateBrush()?;
        brush.SetSourceParameter(h!("b"), b)?;
        Ok(brush)
    }
    /// A rounded piece of `brush` with its left top at `at`, and the shadow below it.
    fn piece(&self, host: &ContainerVisual, at: (f32, f32), (w, h): (f32, f32), radius: f32, k: f32, brush: &CompositionBrush) -> Result<ContainerVisual> {
        let c = &self.gfx.compositor;
        let shade = self.gfx.layer()?;
        shade.paint(w, h, 1.0, |p| p.fill(p.area(), radius, Color::BLACK))?;
        let shadow = c.CreateDropShadow()?;
        shadow.SetMask(shade.brush())?;
        shadow.SetBlurRadius(18.0 * k)?;
        shadow.SetOffset(v3(0.0, 5.0 * k))?;
        shadow.SetOpacity(0.38)?;
        shade.visual.SetShadow(&shadow)?;
        shade.visual.SetOffset(v3(at.0, at.1))?;
        host.Children()?.InsertAtTop(&shade.visual)?;
        let (all, geo, fill) = (c.CreateContainerVisual()?, c.CreateRoundedRectangleGeometry()?, c.CreateSpriteVisual()?);
        geo.SetSize(v2(w, h))?;
        geo.SetCornerRadius(v2(radius, radius))?;
        all.SetSize(v2(w, h))?;
        all.SetOffset(v3(at.0, at.1))?;
        all.SetClip(&c.CreateGeometricClipWithGeometry(&geo)?)?;
        fill.SetSize(v2(w, h))?;
        fill.SetBrush(brush)?;
        all.Children()?.InsertAtTop(&fill)?;
        host.Children()?.InsertAtTop(&all)?;
        Ok(all)
    }
    fn make(&self, k: f32) -> Result<Worn> {
        let (c, pal, s) = (&self.gfx.compositor, &self.pal, Sizes::new(k));
        let (near, lip, behind) = (self.look(s.cell as f32, true)?, self.look(BENT, false)?, self.look(1.0, false)?);
        let drop = c.CreateContainerVisual()?;
        let (d, all, out) = (s.lens() as f32, (s.lens() + s.lip * 2) as f32, -(s.half() + s.lip) as f32);

        let glass = self.piece(&drop, (out, out), (all, all), all / 2.0, k, &self.blurred(&lip, 2.0 * k)?.cast()?)?;
        let lens = self.piece(&glass, (s.lip as f32, s.lip as f32), (d, d), d / 2.0, 0.2 * k, &near.cast()?)?;
        let grid = self.gfx.layer()?;
        let cell = s.cell as f32;
        grid.paint(d, d, 1.0, |p| {
            for i in 1..ACROSS {
                let at = i as f32 * cell;
                p.fill(rect(at, 0.0, 1.0, d), 0.0, Color::BLACK.alpha(0.10));
                p.fill(rect(0.0, at, d, 1.0), 0.0, Color::BLACK.alpha(0.10));
            }
            // The one that is taken, to be seen on white and on black.
            let one = rect((ACROSS / 2) as f32 * cell, (ACROSS / 2) as f32 * cell, cell + 1.0, cell + 1.0);
            let w = (1.5 * k).round().max(1.0);
            p.stroke(one.inset(-w - 0.5, -w - 0.5), 3.0 * k, 1.0, Color::BLACK.alpha(0.55));
            p.stroke(one.inset(-w / 2.0, -w / 2.0), 2.5 * k, w, Color::WHITE);
        })?;
        lens.Children()?.InsertAtTop(&grid.visual)?;
        // Light from above, a bright edge, and a fine line where the drop begins to bend.
        let light = self.gfx.layer()?;
        light.paint(all, all, 1.0, |p| {
            let (a, lip) = (p.area(), s.lip as f32);
            p.stroke(a.inset(lip / 2.0, lip / 2.0), (all - lip) / 2.0, lip, Color::WHITE.alpha(if pal.dark { 0.16 } else { 0.30 }));
            p.stroke(a.inset(lip - 0.5, lip - 0.5), d / 2.0 + 0.5, 1.0, Color::BLACK.alpha(0.22));
            p.rim(a, all / 2.0, Color::WHITE.alpha(0.75));
        })?;
        glass.Children()?.InsertAtTop(&light.visual)?;

        let (w, h) = (s.card.0 as f32, s.card.1 as f32);
        let card = c.CreateContainerVisual()?;
        let plate = self.piece(&card, (0.0, 0.0), (w, h), h / 2.0, k, &self.blurred(&behind, 14.0 * k)?.cast()?)?;
        let (tint, words) = (c.CreateSpriteVisual()?, self.gfx.layer()?);
        tint.SetSize(v2(w, h))?;
        tint.SetBrush(&c.CreateColorBrushWithColor(ui_color(pal.solid.alpha(if pal.edge.is_some() { 1.0 } else { 0.62 })))?)?;
        let edge = self.gfx.layer()?;
        edge.paint(w, h, 1.0, |p| match pal.edge {
            Some(e) => p.stroke(p.area().inset(1.0, 1.0), h / 2.0 - 1.0, 2.0, e),
            None => p.rim(p.area(), h / 2.0, Color::WHITE.alpha(if pal.dark { 0.34 } else { 0.9 })),
        })?;
        for v in [&tint, &edge.visual, &words.visual] {
            plate.Children()?.InsertAtTop(v)?;
        }
        drop.Children()?.InsertAtTop(&card)?;
        Ok(Worn { k, s, drop, near, lip, behind, card, words, side: 0 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_pixel_under_the_pointer_is_in_the_middle() {
        for k in [1.0, 1.25, 1.5, 1.75, 2.0] {
            let s = Sizes::new(k);
            for x in [0, 1, 2559, -3] {
                let left = s.from(x) + x * s.cell;
                assert_eq!(left + s.cell / 2, s.half(), "{k} {x}");
            }
        }
    }
    #[test]
    fn the_card_stays_on_its_screen() {
        let (s, screen) = (Sizes::new(1.0), rect(1000.0, 0.0, 1920.0, 1080.0));
        let far = s.half() + s.lip + s.gap;
        assert_eq!(s.card_at((2000, 500), screen), (-s.card.0 / 2, far));
        assert_eq!(s.card_at((2000, 1070), screen), (-s.card.0 / 2, -far - s.card.1));
        assert_eq!(s.card_at((1000, 500), screen).0, s.gap);
        assert_eq!(s.card_at((2919, 500), screen).0 + 2919 + s.card.0 + s.gap, 2920);
    }
}
