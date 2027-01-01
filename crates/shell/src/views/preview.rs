//! Small pictures at the top of a page of the settings: what the bar looks like with them, painted by the views themselves.
use crate::layout;
use crate::render::view;
use crate::state::*;
use crate::ui::*;
use crate::views::{self, bar};
use smooth_compose::{Bitmap, Painter};
use smooth_core::color::{rgb, Color};
use smooth_core::config::*;
use smooth_core::layout::Seat;
use smooth_core::{rect, Rect};
use smooth_platform::image::Pixels;
use smooth_platform::media::Track;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

/// How high they are.
pub const STAGE: f32 = 104.0;
pub const SCREEN: f32 = 164.0;
/// How wide the screen in a picture is. Smaller than a real one, so that something can be made out on it.
const WIDE: f32 = 760.0;

/// Parts of the bar next to each other, in front of the desktop and a window.
pub fn stage(p: &mut Painter, ctx: Ctx, r: Rect, parts: &[(&State, What)]) {
    let (sh, Some(&(st, _))) = (p.shared(), parts.first()) else { return };
    let size = |(st, w): &(&State, What)| match w {
        What::Island(i) => bar::size(st, sh, ctx, *i),
        _ => bar::media_keys_size(st),
    };
    let sizes: Vec<_> = parts.iter().map(size).collect();
    let (gap, wide) = (layout::GAP, sizes.iter().map(|s| s.0 + layout::GAP).sum::<f32>() - layout::GAP);
    let k = ((r.w - 36.0) / wide.max(1.0)).min(1.0);
    real(p, st, r, 14.0, |p, st| {
        let all = p.area();
        scene(p, st, ctx, all, page(all));
        p.shrunk(all, k, |p| {
            let a = p.area();
            let mut x = (a.w - wide) / 2.0;
            // In the order one reads.
            let row: Vec<_> = if st.rtl { parts.iter().zip(&sizes).rev().collect() } else { parts.iter().zip(&sizes).collect() };
            for ((st, w), (pw, ph)) in row {
                let place = rect(x, a.cy() - ph / 2.0, *pw, *ph);
                glass(p, st, ctx, place, views::radius(st, w, (*pw, *ph)), (a, page(a)));
                view(p, st, ctx, w, place, 0.0);
                x += pw + gap;
            }
        });
    });
}
/// The pill at rest, and with music and its keys. Something plays there even when nothing does.
pub fn pill(p: &mut Painter, st: &State, ctx: Ctx, r: Rect) {
    let [rest, mut now] = [0, 1].map(|_| {
        let mut s = State::new(st.cfg.clone(), st.look);
        (s.pal, s.accent, s.rtl, s.user) = (st.pal, st.accent, st.rtl, st.user.clone());
        (s.desktops, s.frost, s.weather) = (st.desktops.clone(), st.frost.clone(), st.weather.clone());
        (s.cover, s.glow) = (st.cover.clone(), st.glow.clone());
        s
    });
    now.track = Some(match st.music() {
        Some(t) => Track { playing: true, ..t.clone() },
        None => {
            now.set_cover(sleeve(st.pal.accent));
            song()
        }
    });
    let keys = now.cfg.pill.music && now.cfg.pill.keys;
    if keys {
        now.keys = Some(Keys { monitor: ctx.monitor, hold: true });
    }
    let mut parts = vec![];
    if st.cfg.pill.at_rest != AtRest::Nothing {
        parts.push((&rest, What::Island(Island::Pill)));
    }
    if st.cfg.pill.music {
        parts.push((&now, What::Island(Island::Pill)));
    }
    if keys && now.cfg.pill.keys_pill {
        parts.push((&now, What::MediaKeys));
    }
    stage(p, ctx, r, &parts);
}
fn song() -> Track {
    let (title, artist) = ("Northern Lights".into(), "The Quiet Hours".into());
    Track {
        app: String::new(),
        title,
        artist,
        cover: None,
        playing: true,
        position: 80.0,
        duration: 200.0,
        at: Instant::now(),
        can_next: true,
        can_prev: true,
        can_seek: true,
        source: None,
        sources: 1,
    }
}
/// A cover for it, from one colour to another.
fn sleeve(from: Color) -> Arc<Pixels> {
    let to = from.mix(Color::BLACK, 0.7);
    let at = |i: u32| from.mix(to, ((i % 48 + i / 48) as f32 / 94.0).powi(2));
    let bgra = (0..48 * 48).map(at).flat_map(|c| [c.b, c.g, c.r, 1.0].map(|v| (v * 255.0) as u8)).collect();
    Arc::new(Pixels { w: 48, h: 48, bgra })
}

/// The whole screen with the bar on it, and a new notification if `told`.
pub fn screen(p: &mut Painter, st: &State, ctx: Ctx, r: Rect, told: bool) {
    if told && st.cfg.alerts.in_pill && st.cfg.alerts.corner() == Corner::Off {
        return on_the_bar(p, st, ctx, r);
    }
    let mut ctx = Ctx { w: WIDE, h: WIDE * ctx.h / ctx.w, ..ctx };
    let k = ((r.h - 20.0) / ctx.h).min((r.w - 20.0) / ctx.w);
    let r = r.center(ctx.w * k, ctx.h * k);
    real(p, st, r, 9.0, |p, st| p.shrunk(p.area(), k, |p| on_screen(p, st, &mut ctx, told)));
}
/// The part of the screen with the bar and the middle of the lower edge, as wide as it really is: a smaller one would have no gaps.
fn on_the_bar(p: &mut Painter, st: &State, mut ctx: Ctx, r: Rect) {
    let r = r.inset(10.0, 10.0);
    // With the bar at the upper edge all of its height is needed.
    let k = if st.cfg.bar.edge == Edge::Top { r.h / ctx.h } else { r.w / ctx.w };
    let r = r.center(ctx.w * k, r.h);
    let all = rect(0.0, r.h - ctx.h * k, r.w, ctx.h * k);
    real(p, st, r, 9.0, |p, st| p.shrunk(all, k, |p| on_screen(p, st, &mut ctx, true)));
}
/// Where a new notification shows.
fn news(st: &State, ctx: Ctx, places: &[(Island, Rect)]) -> Rect {
    let (cfg, screen, away) = (&st.cfg.bar, (ctx.w, ctx.h), st.cfg.bar.hide == Hide::Always);
    match st.cfg.alerts.corner() {
        Corner::Off if st.cfg.alerts.in_gap => layout::news(st, ctx, (330.0, 62.0), places, None, away),
        Corner::Off => {
            let alone = Seat { at: layout::alone(st, ctx, 60.0), len: 60.0, off: cfg.distance, deep: 46.0 };
            let pill = places.iter().find(|x| x.0 == Island::Pill).map_or_else(|| cfg.edge.place(screen, alone), |x| x.1);
            let (len, (dx, dy)) = (330.0, cfg.edge.inward(9.0));
            rect((pill.cx() - len / 2.0).clamp(8.0, ctx.w - len - 8.0), pill.cy() - 32.0, len, 64.0).offset(dx, dy)
        }
        c => layout::corner(st, ctx, c, (330.0, 92.0), away),
    }
}
fn on_screen(p: &mut Painter, st: &State, ctx: &mut Ctx, told: bool) {
    let (cfg, all, sh) = (&st.cfg.bar, p.area(), p.shared());
    desktop(p, st, *ctx, all);
    let places = layout::islands(st, sh, ctx, None);
    let (edge, deep, screen) = (cfg.edge, layout::strip(st), (all.w, all.h));
    let (long, high) = edge.turn(screen);
    let page = if cfg.hide == Hide::Never {
        // A maximised window, which leaves room for the bar or lies below it.
        let over = if cfg.reserve_space { deep } else { 0.0 };
        Seat { at: 0.0, len: long, off: over, deep: high - over }
    } else {
        // One that is not in the way.
        Seat { at: long * 0.2, len: long * 0.6, off: deep + 34.0, deep: high - deep - 70.0 }
    };
    let page = edge.place(screen, page);
    window(p, st, page, if cfg.hide == Hide::Never { 0.0 } else { 12.0 });
    let whole = cfg.backing == Backing::Always || cfg.backing == Backing::Filled && cfg.hide == Hide::Never;
    if whole {
        let r = edge.place(screen, Seat { at: 0.0, len: edge.turn(screen).0, off: 0.0, deep });
        glass(p, st, *ctx, r, 0.0, (all, page));
    }
    let (x, y) = edge.inward(if whole { -layout::sink(st) } else { 0.0 });
    for (i, r) in &places {
        let (r, what) = (r.offset(x, y), What::Island(*i));
        if !whole {
            glass(p, st, *ctx, r, views::radius(st, &what, (r.w, r.h)), (all, page));
        }
        view(p, st, *ctx, &what, r, 0.0);
    }
    if cfg.hide == Hide::Always {
        // Hardly there, until somebody touches the edge.
        let r = edge.place(screen, Seat { at: 0.0, len: long, off: 0.0, deep: deep + 24.0 });
        cover(p, st.desktops.get(&ctx.monitor), all, r, 0.62);
    }
    if cfg.hide != Hide::Never && cfg.line {
        let r = edge.place(screen, Seat { at: layout::alone(st, *ctx, 120.0), len: 120.0, off: 0.0, deep: 5.0 });
        p.fill(r, 2.5, st.pal.accent);
    }
    if !told {
        return;
    }
    let new = st.cfg.alerts.in_pill.then(|| news(st, *ctx, &places));
    if let Some(r) = new {
        signed(p, st, r);
        p.fill(rect(r.x + 18.0, r.cy() - 18.0, 36.0, 36.0), 11.0, st.pal.accent);
        p.fill(rect(r.x + 70.0, r.cy() - 16.0, 150.0, 11.0), 5.5, st.pal.text);
        p.fill(rect(r.x + 70.0, r.cy() + 6.0, 220.0, 9.0), 4.5, st.pal.faint);
    }
    // The volume, where it does not take the place of the other.
    let size = (250.0, 54.0);
    let pill = || places.iter().find(|x| x.0 == Island::Pill).map(|x| x.1.center(size.0, size.1)).filter(|r| new.is_none_or(|n| n.x >= r.right() || r.x >= n.right()));
    let short = match st.short_on() {
        Told::Alone => Some(layout::short(st, *ctx, size, new.as_slice(), cfg.hide == Hide::Always)),
        Told::Pill => pill(),
        Told::Gap => None,
    };
    if let Some(r) = short {
        signed(p, st, r);
        p.circle(r.x + 32.0, r.cy(), 10.0, st.pal.accent);
        p.fill(rect(r.x + 58.0, r.cy() - 5.0, 160.0, 10.0), 5.0, st.pal.faint);
        p.fill(rect(r.x + 58.0, r.cy() - 5.0, 95.0, 10.0), 5.0, st.pal.text);
    }
}
/// The glass of something that has just come, which stands out however small the picture is.
fn signed(p: &Painter, st: &State, r: Rect) {
    p.fill(r, 27.0, st.pal.solid);
    p.stroke(r, 27.0, 4.0, st.pal.accent);
}

/// Draw there, with places that count from the left in every language, as on the screen itself.
fn real(p: &mut Painter, st: &State, r: Rect, radius: f32, draw: impl FnOnce(&mut Painter, &State)) {
    p.within(r, radius, |p| {
        p.inner(r, |p| {
            p.mirror(false);
            draw(p, st)
        })
    });
    p.stroke(r.inset(0.5, 0.5), radius - 0.5, 1.0, st.pal.line);
}
fn cover(p: &Painter, picture: Option<&Rc<Bitmap>>, of: Rect, a: Rect, opacity: f32) {
    match picture {
        Some(b) => p.image_through(b, of, a, 0.0, opacity),
        None => p.fill_gradient(a, 0.0, &[(0.0, rgb(0x3a4a7a).alpha(opacity)), (1.0, rgb(0xb0688c).alpha(opacity))], true),
    }
}
fn desktop(p: &Painter, st: &State, ctx: Ctx, all: Rect) {
    cover(p, st.desktops.get(&ctx.monitor), all, all, 1.0);
}
/// A window with some lines of text, which shows what the glass does to it.
fn window(p: &Painter, st: &State, r: Rect, radius: f32) {
    let (page, ink) = if st.pal.dark { (rgb(0x24262e), Color::WHITE.alpha(0.42)) } else { (rgb(0xfbfbfd), Color::BLACK.alpha(0.42)) };
    p.fill(r, radius, page);
    let mut y = r.y + 13.0;
    let mut n = 0;
    while y < r.bottom() - 10.0 && n < 9 {
        let part = [0.62, 0.9, 0.78, 0.94, 0.5][n % 5];
        p.fill(rect(r.x + 16.0, y, (r.w - 32.0) * part, 5.0), 2.5, ink);
        (y, n) = (y + 15.0, n + 1);
    }
}
fn scene(p: &Painter, st: &State, ctx: Ctx, all: Rect, page: Rect) {
    desktop(p, st, ctx, all);
    window(p, st, page, 10.0);
}
/// Where the window of a stage is: behind the right half, so that the desktop is seen through the rest.
fn page(all: Rect) -> Rect {
    rect(all.x + all.w * 0.54, all.y + all.h * 0.13, all.w * 0.4, all.h * 1.1)
}
/// A piece of glass of the kind that is chosen, over the desktop on `all` and the window on `page`.
fn glass(p: &mut Painter, st: &State, ctx: Ctx, r: Rect, radius: f32, (all, page): (Rect, Rect)) {
    let (look, pal) = (&st.cfg.look, &st.pal);
    let radius = radius.min(r.w / 2.0).min(r.h / 2.0);
    if pal.edge.is_none() {
        let shade = look.shadows / 100.0 * if pal.dark { 0.022 } else { 0.01 };
        for g in (1..=10).rev().map(|i| i as f32 * 1.7) {
            p.fill(rect(r.x - g, r.y - g + 4.0, r.w + 2.0 * g, r.h + 2.0 * g), radius + g, Color::BLACK.alpha(shade));
        }
    }
    let kind = if pal.edge.is_some() || !st.look.transparency { Glass::Solid } else { look.glass };
    if kind == Glass::Solid {
        p.fill(r, radius, pal.solid);
    } else {
        let frost = st.frost.get(&ctx.monitor);
        p.within(r, radius, |p| match kind {
            // As through a drop: sharp, and a little larger.
            Glass::Liquid => {
                let m = 1.12;
                let of = rect(r.cx() - (r.cx() - all.x) * m, r.cy() - (r.cy() - all.y) * m, all.w * m, all.h * m);
                p.shrunk(of, m, |p| scene(p, st, ctx, rect(0.0, 0.0, all.w, all.h), page.offset(-all.x, -all.y)));
            }
            _ => {
                cover(p, frost, all, r, 1.0);
                if kind == Glass::Live {
                    // The window behind it, blurred.
                    let (w, col) = (page, if pal.dark { rgb(0x50535c) } else { rgb(0xd4d5d9) });
                    (0..8).map(|i| i as f32 * 2.6 - 10.0).for_each(|g| p.fill(w.inset(g, g), 14.0, col.alpha(0.24)));
                }
            }
        });
        // Liquid Glass is coloured much less.
        let part = if kind == Glass::Liquid { 0.6 } else { 1.0 };
        p.fill_gradient(r, radius, &[(0.0, pal.tint.0.alpha(pal.tint.0.a * part)), (1.0, pal.tint.1.alpha(pal.tint.1.a * part))], false);
    }
    let line = r.inset(0.5, 0.5);
    match look.border {
        _ if pal.edge.is_some() => p.stroke(r.inset(1.0, 1.0), radius - 1.0, 2.0, pal.rim.0),
        Border::Off => {}
        b => {
            let clear = if b == Border::Clear { 2.0 } else { 1.0 };
            if kind == Glass::Liquid {
                p.rim(r, radius, Color::WHITE.alpha(clear * if pal.dark { 0.12 } else { 0.4 }));
            } else {
                p.stroke(line, radius - 0.5, 1.0, pal.rim.0.alpha((pal.rim.0.a * 1.2 * clear).min(0.9)));
            }
        }
    }
}
