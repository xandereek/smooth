//! Alt+Tab: live pictures of every window, numbered, filtered by typing. And Win+Tab: all of them spread out over the
//! screen, with the desktops, until something is chosen.
use crate::state::*;
use crate::ui::*;
use smooth_core::config::Edge;
use smooth_core::i18n::tr;
use smooth_core::{rect, Rect};

const PAD: f32 = 16.0;
/// How high the picture of a window gets at most, and how narrow and wide it is for that. What is beyond is cut off.
const HIGH: f32 = 194.0;
const SHAPES: (f32, f32) = (0.7, 2.4);
/// What a card has around the picture: its frame, the gap to the next one, and the name. And the same where there is a whole
/// screen for them.
const AROUND: (f32, f32) = (22.0, 45.0);
const WIDE: (f32, f32) = (64.0, 84.0);
/// The part of the screen that a window on its own gets there at most, and how much stays free at the sides.
const LARGE: f32 = 0.5;
const SIDES: (f32, f32) = (72.0, 22.0);
/// The room for the field there, between the desktops and the windows. It is always to be seen, so nothing moves for it.
const FILTER: f32 = 74.0;
/// How high the picture of a desktop is there, how far it is to the next one, and how high its name is.
const DESK: (f32, f32, f32) = (92.0, 18.0, 28.0);

/// Share things of these widths out among `n` rows in their order, so that the widest row is as narrow as it can be. How many
/// there are in each.
fn share_out(wide: &[f32], n: usize) -> Vec<usize> {
    let mut most = wide.iter().copied().fold(wide.iter().sum::<f32>() / n as f32, f32::max);
    loop {
        let mut rows: Vec<(usize, f32)> = vec![];
        for w in wide {
            match rows.last_mut().filter(|r| r.1 + w <= most * 1.001) {
                Some(r) => *r = (r.0 + 1, r.1 + w),
                None => rows.push((1, *w)),
            }
        }
        if rows.len() <= n {
            return rows.into_iter().map(|r| r.0).collect();
        }
        most *= 1.02;
    }
}
/// Where the cards of windows of these shapes go, and how large that is altogether: rows of the same height, each card as wide as
/// its window. A row that is not full stands in the middle. `most`: how high the pictures get.
fn cards(shapes: &[f32], room: (f32, f32), most: f32, around: (f32, f32)) -> (Vec<Rect>, (f32, f32)) {
    let shapes: Vec<f32> = shapes.iter().map(|s| s.clamp(SHAPES.0, SHAPES.1)).collect();
    let need: Vec<f32> = shapes.iter().map(|s| s + around.0 / most).collect();
    let row = |n: &usize, wide: f32, high: f32| wide * high + *n as f32 * around.0;
    // How high the pictures get in so many rows, and how wide the rows are.
    let tries = (1..=shapes.len()).map(|n| {
        let mut from = 0;
        let rows = share_out(&need, n).into_iter().map(|k| {
            from += k;
            (k, shapes[from - k..from].iter().sum::<f32>())
        });
        let rows: Vec<(usize, f32)> = rows.collect();
        let high = rows.iter().map(|(k, w)| (room.0 - *k as f32 * around.0) / w).fold((room.1 / n as f32 - around.1).min(most), f32::min);
        (high, rows)
    });
    let tries: Vec<_> = tries.collect();
    // Allow slightly smaller pictures to avoid an unnecessarily tall panel.
    // E.g. nine windows on a 1920x1080 screen fit 5+4 almost as large as 3+3+3.
    let most = tries.iter().map(|t| t.0).fold(0.0, f32::max);
    let shape = |(high, rows): &(f32, Vec<(usize, f32)>)| {
        let wide = rows.iter().map(|(k, w)| row(k, *w, *high)).fold(0.0, f32::max);
        let empty: f32 = rows.iter().map(|(k, w)| 1.0 - row(k, *w, *high) / wide).sum();
        (wide / (rows.len() as f32 * (high + around.1)) / 2.6).ln().abs() + 0.75 * empty
    };
    let Some((high, rows)) = tries.iter().filter(|t| t.0 >= most * 0.95).min_by(|a, b| shape(a).total_cmp(&shape(b))) else { return (vec![], (0.0, 0.0)) };
    let wide = rows.iter().map(|(k, w)| row(k, *w, *high)).fold(0.0, f32::max);
    let mut shapes = shapes.iter();
    let mut out = vec![];
    for (i, (k, w)) in rows.iter().enumerate() {
        let mut x = (wide - row(k, *w, *high)) / 2.0;
        for s in shapes.by_ref().take(*k) {
            out.push(rect(x, i as f32 * (high + around.1), s * high + around.0, high + around.1));
            x += s * high + around.0;
        }
    }
    (out, (wide, rows.len() as f32 * (high + around.1)))
}
fn placed(st: &State, ctx: Ctx) -> (Vec<Rect>, (f32, f32)) {
    let shapes = st.switch_on(ctx.monitor).iter().map(|w| st.shape(w.1)).collect::<Vec<_>>();
    if st.stays {
        let a = stage(st, ctx).1;
        return cards(&shapes, (a.w, a.h), ctx.h * LARGE, WIDE);
    }
    cards(&shapes, small(ctx), HIGH, AROUND)
}
fn small(ctx: Ctx) -> (f32, f32) {
    (ctx.w * 0.86 - 2.0 * PAD, ctx.h * 0.74 - 2.0 * PAD)
}
/// The one that stays has the whole screen, but for the bar: where the desktops are, and the windows.
fn stage(st: &State, ctx: Ctx) -> (Rect, Rect) {
    let (mut a, deep) = (rect(0.0, 0.0, ctx.w, ctx.h), crate::layout::strip(st));
    match st.cfg.bar.edge {
        Edge::Top => a.cut_top(deep),
        Edge::Bottom => a.cut_bottom(deep),
        Edge::Left => a.cut_left(deep),
        Edge::Right => a.cut_right(deep),
    };
    let mut a = a.inset(SIDES.0, SIDES.1);
    let desks = a.cut_top(DESK.0 + DESK.2);
    a.cut_top(FILTER);
    (desks, a)
}

pub fn size(st: &State, ctx: Ctx) -> (f32, f32) {
    if st.stays {
        return (ctx.w, ctx.h);
    }
    let filter = if st.draft(Field::Filter).is_empty() { 0.0 } else { 40.0 };
    if st.switch_on(ctx.monitor).is_empty() {
        return (380.0, 130.0 + filter);
    }
    let (w, h) = placed(st, ctx).1;
    ((w + 2.0 * PAD).max(260.0), h + 2.0 * PAD + filter)
}

/// The desktops next to each other, and the button for a new one. Names and crosses are above the pictures, as with the windows:
/// those lie over everything that is painted.
fn desks(ui: &mut Ui, a: Rect) {
    let (st, c) = (ui.st, ui.c);
    let n = st.desks.all.len() as f32;
    // Smaller when there are many of them.
    let wide = (DESK.0 * ui.ctx.w / ui.ctx.h).min((a.w - 60.0) / n - DESK.1);
    let high = wide * ui.ctx.h / ui.ctx.w;
    let mut row = rect(a.cx() - (n * (wide + DESK.1) - DESK.1) / 2.0, a.y, a.w, a.h);
    let desktop = smooth_platform::wins::desktop();
    let mut close = None;
    for i in 0..st.desks.all.len() {
        let (mut all, on, name) = (rect(row.x, row.y, wide, DESK.2 + high), i == st.desks.shown, super::bar::desk_name(st, i));
        ui.spot(all.inset(-3.0, -3.0), &name, 14.0, Act::Desktop(i)).role = Role::Radio(on);
        let (mut head, r) = (all.cut_top(DESK.2), all);
        row.cut_left(wide + DESK.1);
        // Nothing lies below the picture that would be seen when it goes.
        if on {
            ui.p.stroke(r.inset(-1.0, -1.0), 14.0, 2.5, c.accent);
        }
        if desktop.is_empty() {
            ui.flat(r, 13.0, c.solid);
        }
        ui.out.thumbs.extend(desktop.iter().map(|h| (*h, r)));
        head.cut_bottom(4.0);
        if st.pointed_desk == Some(i) && st.desks.all.len() > 1 {
            close = Some((head.cut_right(22.0).center(22.0, 22.0), format!("{} {name}", tr("Close")), i));
            head.cut_left(22.0);
        }
        ui.center(&name, head, 12.0, if on { 600 } else { 400 }, if on { c.text } else { c.dim });
    }
    let new = rect(row.x, a.y + DESK.2, 36.0, high).center(36.0, 36.0);
    ui.plate(new, 18.0, c.track);
    ui.icon_button(new, g::ADD, tr("New desktop"), Act::NewDesktop);
    if let Some((r, label, i)) = close {
        ui.icon_button(r, g::CLOSE, &label, Act::CloseDesk(i));
    }
}

pub fn draw(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let filters = !st.draft(Field::Filter).is_empty();
    let (above, mut a) = if st.stays { stage(st, ui.ctx) } else { (Rect::default(), ui.p.area().inset(PAD, PAD)) };
    let field = rect(a.x, a.y - FILTER, a.w, FILTER).center(360.0, 38.0);
    if filters && !st.stays {
        let mut f = a.cut_top(34.0);
        a.cut_top(6.0);
        ui.p.icon(g::SEARCH, f.cut_left(28.0), 14.0, c.dim);
        ui.edit(f, Field::Filter, "", 14.0);
    }
    if st.switch_on(ui.ctx.monitor).is_empty() {
        ui.empty(a, g::WINDOW, tr("No windows"), if filters { tr("Nothing matches") } else { "" });
    } else if st.stays {
        spread(ui, a);
    } else {
        windows(ui, a);
    }
    // Behind the windows, which the arrow keys count from the first.
    if st.stays {
        desks(ui, above);
        ui.field(field, Field::Filter, tr("Search"), Some(g::SEARCH), 14.0);
    }
}
/// The windows on a screen of their own: large pictures, and their names above them.
fn spread(ui: &mut Ui, a: Rect) {
    let (st, c) = (ui.st, ui.c);
    let (cards, all) = placed(st, ui.ctx);
    let (left, top) = (a.cx() - all.0 / 2.0, a.cy() - all.1 / 2.0);
    let mut close = None;
    for ((i, hwnd), card) in st.switch_on(ui.ctx.monitor).iter().zip(cards) {
        let i = *i;
        let Some(win) = st.wins.iter().find(|x| x.hwnd == *hwnd) else { continue };
        let icon = IconRef::App(st.owner.get(hwnd).cloned().unwrap_or_default());
        let card = card.offset(left, top).inset(WIDE.0 / 2.0, 0.0);
        let shot = rect(card.x, card.y + 50.0, card.w, card.h - WIDE.1);
        let r = rect(shot.x - 9.0, shot.y - 36.0, shot.w + 18.0, shot.h + 45.0);
        let on = i == st.selected;
        if on {
            (ui.out.ring, ui.out.plate) = (Some((r, 22.0)), true);
        }
        let s = ui.spot(r, &win.title, 22.0, Act::Window(*hwnd));
        (s.role, s.glow) = (Role::Radio(on), None);
        // As on the desktops: only where there is no picture is something below it.
        if st.blank.contains(hwnd) {
            ui.flat(shot, 13.0, c.solid);
            ui.picture(&icon, shot.center(72.0, 72.0));
        } else {
            ui.out.thumbs.push((*hwnd, shot));
        }
        let mut name = rect(r.x + 12.0, r.y + 3.0, r.w - 18.0, 30.0);
        ui.picture(&icon, name.cut_left(18.0).center(18.0, 18.0));
        name.cut_left(8.0);
        if st.pointed == Some(*hwnd) {
            close = Some((name.cut_right(24.0).center(24.0, 24.0), format!("{} {}", tr("Close"), win.title), *hwnd));
        }
        ui.text(&win.title, name, 13.0, 600, if on { c.text } else { c.dim });
    }
    if let Some((r, label, hwnd)) = close {
        ui.icon_button(r, g::CLOSE, &label, Act::CloseWindow(hwnd));
    }
}
fn windows(ui: &mut Ui, a: Rect) {
    let (st, c) = (ui.st, ui.c);
    let (cards, all) = placed(st, ui.ctx);
    let left = a.cx() - all.0 / 2.0;
    let mut close = None;
    for ((i, hwnd), card) in st.switch_on(ui.ctx.monitor).iter().zip(cards) {
        let i = *i;
        let Some(win) = st.wins.iter().find(|x| x.hwnd == *hwnd) else { continue };
        let id = st.owner.get(hwnd).cloned().unwrap_or_default();
        let r = card.offset(left, a.y).inset(4.0, 4.0);
        let on = i == st.selected;
        if on {
            (ui.out.ring, ui.out.plate) = (Some((r, 18.0)), true);
        }
        let s = ui.spot(r, &win.title, 18.0, Act::Window(*hwnd));
        s.role = Role::Radio(on);
        // Where pointing does not choose, it still has to show what a click would hit.
        s.glow = st.cfg.switcher.by_click.then_some(18.0);
        let mut t = rect(r.x + 10.0, r.y + 5.0, r.w - 14.0, 22.0);
        ui.picture(&IconRef::App(id.clone()), t.cut_left(18.0).center(17.0, 17.0));
        t.cut_left(7.0);
        if st.pointed == Some(*hwnd) {
            close = Some((t.cut_right(24.0).center(24.0, 24.0), format!("{} {}", tr("Close"), win.title), *hwnd));
        } else if i < 9 {
            ui.center(&(i + 1).to_string(), t.cut_right(18.0), 11.0, 600, c.faint);
        }
        ui.text(&win.title, t, 12.0, if on { 600 } else { 400 }, if on { c.text } else { c.dim });
        let shot = rect(r.x + 7.0, r.y + 30.0, r.w - 14.0, r.h - 37.0);
        ui.flat(shot, 11.0, c.card);
        if win.minimized {
            // The window manager keeps the last picture of it, which covers this. One that was never open has none.
            ui.picture(&IconRef::App(id), shot.center(48.0, 48.0));
        }
        if !st.blank.contains(hwnd) {
            ui.out.thumbs.push((*hwnd, shot));
        }
    }
    // Behind all the others, which keep their numbers while the pointer goes from one to the next.
    if let Some((r, label, hwnd)) = close {
        ui.icon_button(r, g::CLOSE, &label, Act::CloseWindow(hwnd));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Draw the windows given as (window, app, minimized), and say which have a live picture.
    fn drawn(st: &mut State, windows: &[(isize, &str, bool)]) -> Vec<isize> {
        out(st, windows).thumbs.iter().map(|t| t.0).collect()
    }
    fn out(st: &mut State, windows: &[(isize, &str, bool)]) -> Out {
        use windows::Win32::System::WinRT::*;
        // The compositor wants one on its thread.
        let queue = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
        let _queue = unsafe { CreateDispatcherQueueController(queue) }.unwrap();
        for &(hwnd, id, minimized) in windows {
            st.wins.push(smooth_platform::wins::Win { hwnd, title: "Files".into(), aumid: id.into(), exe: String::new(), pid: 1, minimized, monitor: 0 });
            st.owner.insert(hwnd, id.into());
            st.switch.push(hwnd);
        }
        let st = &*st;
        let ctx = Ctx { apps: 0, monitor: 0, w: 1920.0, h: 1080.0 };
        let (w, h) = size(st, ctx);
        let mut out = Out::default();
        let gfx = smooth_compose::Gfx::new().unwrap();
        gfx.offscreen(w.ceil() as u32, h.ceil() as u32, 1.0, |p| {
            p.inner(rect(0.0, 0.0, w, h), |p| {
                let mut ui = Ui::new(p, st, ctx);
                draw(&mut ui);
                out = ui.done();
            })
        })
        .unwrap();
        out
    }
    fn state() -> State {
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        State::new(Default::default(), look)
    }
    #[test]
    fn minimized_windows_have_a_picture_too() {
        assert_eq!(drawn(&mut state(), &[(1, "", false), (2, "", true)]), [1, 2]);
    }
    #[test]
    fn an_empty_screen_has_room_for_its_message() {
        let mut st = state();
        st.stays = true;
        st.wins.push(smooth_platform::wins::Win { hwnd: 1, title: "Other".into(), aumid: String::new(), exe: String::new(), pid: 1, minimized: false, monitor: 2 });
        st.switch.push(1);
        assert!(st.switch_on(1).is_empty() && st.switch_on(2) == [(0, 1)]);
        assert!(!out(&mut st, &[]).spots.iter().any(|s| matches!(s.act, Act::Window(_))));
    }
    #[test]
    fn the_window_under_the_pointer_can_be_closed() {
        let mut st = state();
        st.pointed = Some(1);
        let is = out(&mut st, &[(1, "", false), (2, "", false)]).spots.into_iter().map(|s| s.act).collect::<Vec<_>>();
        assert!(matches!(is[..], [Act::Window(1), Act::Window(2), Act::CloseWindow(1)]), "the windows keep their places");
    }
    #[test]
    fn the_one_that_stays_has_the_desktops_behind_the_windows() {
        let mut st = state();
        st.stays = true;
        let acts = |o: Out| o.spots.into_iter().map(|s| s.act).collect::<Vec<_>>();
        assert!(matches!(acts(out(&mut st, &[]))[..], [Act::Desktop(0), Act::NewDesktop, Act::Field(Field::Filter)]), "there with no window at all");
        assert!(matches!(acts(out(&mut st, &[(1, "", false)]))[..], [Act::Window(1), Act::Desktop(0), Act::NewDesktop, Act::Field(Field::Filter)]));
    }
    #[test]
    fn a_cross_is_at_the_upper_right_and_never_below_a_picture() {
        let mut st = state();
        st.stays = true;
        st.desks.all.push(Default::default());
        (st.pointed, st.pointed_desk) = (Some(1), Some(1));
        let o = out(&mut st, &[(1, "", false), (2, "", false)]);
        let place = |is: fn(&Act) -> bool| o.spots.iter().find(|s| is(&s.act)).unwrap().r;
        for (card, cross) in
            [(place(|a| matches!(a, Act::Window(1))), place(|a| matches!(a, Act::CloseWindow(1)))), (place(|a| matches!(a, Act::Desktop(1))), place(|a| matches!(a, Act::CloseDesk(1))))]
        {
            assert!(card.right() - cross.right() < 10.0 && cross.y - card.y < 10.0, "{cross:?} in {card:?}");
            assert!(o.thumbs.iter().all(|(_, r)| cross.right() <= r.x || cross.x >= r.right() || cross.bottom() <= r.y || cross.y >= r.bottom()), "{cross:?}");
        }
    }
    #[test]
    fn the_only_desktop_cannot_be_closed() {
        let mut st = state();
        (st.stays, st.pointed_desk) = (true, Some(0));
        assert!(!out(&mut st, &[]).spots.iter().any(|s| matches!(s.act, Act::CloseDesk(_))));
    }
    #[test]
    fn a_chosen_icon_is_shown_here_too() {
        let mut st = state();
        st.cfg.bar.icons.insert("a".into(), r"C:\a.png".into());
        drawn(&mut st, &[(1, "a", false), (2, "b", false)]);
        let mut asked: Vec<String> = st.wanted.borrow_mut().drain().collect();
        asked.sort();
        assert_eq!(asked, [r"C:\a.png", "a", "b"], "its own one as well, until the chosen one is there");
    }

    /// How many there are in each row.
    fn rows(shapes: &[f32], ctx: Ctx) -> Vec<usize> {
        let mut out: Vec<(f32, usize)> = vec![];
        for r in cards(shapes, small(ctx), HIGH, AROUND).0 {
            match out.last_mut().filter(|o| o.0 == r.y) {
                Some(o) => o.1 += 1,
                None => out.push((r.y, 1)),
            }
        }
        out.into_iter().map(|o| o.1).collect()
    }
    const FULL: Ctx = Ctx { apps: 0, monitor: 0, w: 1920.0, h: 1080.0 };

    #[test]
    fn any_number_of_windows_fits_the_screen() {
        for (w, h) in [(1920.0, 1080.0), (1366.0, 768.0), (1080.0, 1920.0), (2560.0, 1440.0)] {
            let ctx = Ctx { w, h, ..FULL };
            for n in 1..60 {
                let mixed = (0..n).map(|i| [0.4, 1.6, 5.0, 1.3][i % 4]).collect();
                let whole = stage(&state(), ctx).1;
                for (shapes, room, most, around) in [(vec![1.6; n], small(ctx), HIGH, AROUND), (mixed, small(ctx), HIGH, AROUND), (vec![1.6; n], (whole.w, whole.h), h * LARGE, WIDE)] {
                    let (cards, all) = cards(&shapes, room, most, around);
                    assert_eq!(cards.len(), n);
                    assert!(all.0 <= room.0 + 1.0 && all.1 <= room.1 + 1.0, "{n} on {w}x{h}");
                    assert!(cards.iter().all(|c| c.w > 30.0 && c.x > -0.1 && c.right() < all.0 + 0.1), "{n} on {w}x{h}");
                }
            }
        }
    }

    #[test]
    fn a_card_has_the_shape_of_its_window() {
        let shapes = [1.78, 0.75, 1.0, 3.8, 0.2];
        for (r, s) in cards(&shapes, small(FULL), HIGH, AROUND).0.iter().zip(shapes) {
            assert!(((r.w - AROUND.0) / (r.h - AROUND.1) - s.clamp(SHAPES.0, SHAPES.1)).abs() < 0.01);
        }
    }

    #[test]
    fn a_short_last_row_stands_in_the_middle() {
        let (cards, all) = cards(&[1.6; 5], small(FULL), HIGH, AROUND);
        assert_eq!(rows(&[1.6; 5], FULL), [3, 2]);
        assert!((cards[3].x - cards[3].w / 2.0).abs() < 0.1 && (cards[4].right() + cards[4].w / 2.0 - all.0).abs() < 0.1);
        assert_eq!(rows(&[1.6; 4], FULL), [2, 2]);
    }

    #[test]
    fn nine_windows_use_two_rows_on_landscape_screens() {
        for (w, h) in [(1920.0, 1080.0), (1366.0, 768.0), (2560.0, 1440.0), (3840.0, 2160.0)] {
            let ctx = Ctx { w, h, ..FULL };
            assert_eq!((rows(&[1.6; 8], ctx), rows(&[1.6; 9], ctx)), (vec![4, 4], vec![5, 4]), "{w}x{h}");
            assert_eq!(rows(&[1.6; 10], ctx)[0], 5);
        }
    }

    #[test]
    fn wide_rather_than_tall() {
        let first = |n| rows(&vec![1.6; n], FULL)[0];
        assert_eq!((first(1), first(2), first(3), first(4)), (1, 2, 3, 2));
        assert_eq!((first(5), first(6), first(7), first(8), first(9)), (3, 3, 4, 4, 5));
    }
}
