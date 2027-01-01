//! Icons of the desktop make room for the bar: which of them have to go where, and back again once it is gone.
use serde::{Deserialize, Serialize};

/// Left, top, right and bottom, in pixels of the desktop.
pub type Area = [i32; 4];
pub type Point = (i32, i32);

/// An icon by the name of its file, and the corner of its picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Icon {
    pub name: String,
    pub at: Point,
}
/// One that was put aside.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Aside {
    pub name: String,
    pub from: Point,
    pub to: Point,
}
/// How Explorer lays them out: from one icon to the next, and how wide a picture is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    pub step: Point,
    pub picture: i32,
}
/// Explorer keeps this much free above a picture.
const ABOVE: i32 = 2;
impl Grid {
    /// The cell an icon fills with its name. The picture is in the middle of it, at the top.
    fn cell(&self, (x, y): Point) -> Area {
        let (left, top) = (x - (self.step.0 - self.picture).max(0) / 2, y - ABOVE);
        [left, top, left + self.step.0, top + self.step.1]
    }
    fn middle(&self, at: Point) -> Area {
        let [l, t, r, b] = self.cell(at);
        let (x, y) = ((l + r) / 2, (t + b) / 2);
        [x, y, x + 1, y + 1]
    }
}
fn meet(a: &Area, b: &Area) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}
fn within(a: &Area, b: &Area) -> bool {
    a[0] >= b[0] && a[1] >= b[1] && a[2] <= b[2] && a[3] <= b[3]
}

/// Where all icons belong, one place for each of `icons`, and which of them are aside then. `screens` are the parts of the screens
/// where Explorer puts icons, `bars` the strips that have to be free. One below a bar goes to the nearest free cell of its grid on the
/// same screen. One that was put aside goes back once its old place is free of bars and icons, unless somebody has moved it since:
/// then it is none of ours any more. All others stay, and so does everything that `may` not be moved.
pub fn arrange(icons: &[Icon], grid: Grid, screens: &[Area], bars: &[Area], aside: &[Aside], may: impl Fn(&str) -> bool) -> (Vec<Point>, Vec<Aside>) {
    let mut at: Vec<Point> = icons.iter().map(|i| i.at).collect();
    let below = |p| bars.iter().any(|b| meet(b, &grid.cell(p)));
    let screen = |p| screens.iter().find(|s| within(&grid.middle(p), s));
    let (mut lent, gone): (Vec<_>, Vec<_>) = aside.iter().map(|a| (icons.iter().position(|i| i.name == a.name), a)).partition(|(n, _)| n.is_some());
    lent.retain(|(n, a)| n.is_some_and(|n| at[n] == a.to) && may(&a.name));
    // The place one goes back to can be the one another has to leave first. Icons may have overlapped a little before.
    let (w, h) = grid.step;
    let free = |at: &[Point], n: usize, (x, y): Point| at.iter().enumerate().all(|(i, o)| i == n || (o.0 - x).abs() * 2 >= w || (o.1 - y).abs() * 2 >= h);
    while let Some(k) = lent.iter().position(|(n, a)| !below(a.from) && screen(a.from).is_some() && n.is_some_and(|n| free(&at, n, a.from))) {
        let (n, a) = lent.swap_remove(k);
        at[n.unwrap_or_default()] = a.from;
    }
    let mut from: Vec<Option<Point>> = vec![None; icons.len()];
    lent.iter().for_each(|(n, a)| from[n.unwrap_or_default()] = Some(a.from));
    let mut order: Vec<usize> = (0..icons.len()).filter(|n| below(at[*n]) && may(&icons[*n].name)).collect();
    order.sort_by_key(|n| at[*n]);
    for n in order {
        let Some(s) = screen(at[n]) else { continue };
        let (was, (w, h)) = (at[n], (w.max(1), h.max(1)));
        let steps = |a: i32, low: i32, high: i32, step: i32| (low - a) / step - 1..=(high - a) / step + 1;
        let cells = steps(was.0, s[0], s[2], w).flat_map(|x| steps(was.1, s[1], s[3], h).map(move |y| (was.0 + x * w, was.1 + y * h)));
        let fits = |p: &Point| {
            let c = grid.cell(*p);
            within(&c, s) && !below(*p) && at.iter().enumerate().all(|(i, o)| i == n || !meet(&c, &grid.cell(*o)))
        };
        let far = |p: &Point| (i64::from(p.0 - was.0).pow(2) + i64::from(p.1 - was.1).pow(2), p.1, p.0);
        if let Some(to) = cells.filter(fits).min_by_key(far) {
            at[n] = to;
            from[n] = from[n].or(Some(icons[n].at));
        }
    }
    // Explorer may only not have come to those that are missing.
    let now = (0..icons.len()).filter_map(|n| from[n].map(|from| Aside { name: icons[n].name.clone(), from, to: at[n] }));
    let all = now.chain(gone.into_iter().map(|(_, a)| a.clone())).collect();
    (at, all)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GRID: Grid = Grid { step: (75, 100), picture: 48 };
    const SCREEN: Area = [0, 0, 2560, 1440];
    const BARS: [Area; 4] = [[0, 1386, 2560, 1440], [0, 0, 2560, 54], [0, 0, 54, 1440], [2506, 0, 2560, 1440]];

    fn icons(at: &[Point]) -> Vec<Icon> {
        at.iter().enumerate().map(|(n, at)| Icon { name: n.to_string(), at: *at }).collect()
    }
    fn placed(icons: &[Icon], at: &[Point]) -> Vec<Icon> {
        icons.iter().zip(at).map(|(i, at)| Icon { at: *at, ..i.clone() }).collect()
    }
    /// Column and row on the screen that starts there.
    fn cell(left: i32, x: i32, y: i32) -> Point {
        (left + 13 + 75 * x, 2 + 100 * y)
    }

    #[test]
    fn whoever_is_below_the_bar_goes_to_the_nearest_free_cell_at_every_edge_and_back() {
        let (bottom, top, left, right) = (cell(0, 0, 13), cell(0, 9, 0), cell(0, 0, 6), cell(0, 33, 6));
        for (bar, from, to) in [(0, bottom, cell(0, 0, 12)), (1, top, cell(0, 9, 1)), (2, left, cell(0, 1, 6)), (3, right, cell(0, 32, 6))] {
            let was = icons(&[from, cell(0, 15, 7), cell(0, 20, 3)]);
            let (at, aside) = arrange(&was, GRID, &[SCREEN], &[BARS[bar]], &[], |_| true);
            assert_eq!(at, [to, was[1].at, was[2].at], "only that one, edge {bar}");
            assert_eq!(aside, [Aside { name: "0".into(), from, to }]);
            let now = placed(&was, &at);
            assert_eq!(arrange(&now, GRID, &[SCREEN], &[BARS[bar]], &aside, |_| true), (at.clone(), aside.clone()), "and that is all");
            assert_eq!(arrange(&now, GRID, &[SCREEN], &[], &aside, |_| true), (was.iter().map(|i| i.at).collect(), vec![]), "back");
        }
    }
    #[test]
    fn nobody_lands_on_another_one_below_a_bar_or_off_the_screen() {
        // All of the lowest row, with a full column above its left end.
        let mut at: Vec<_> = (0..34).map(|x| cell(0, x, 13)).collect();
        at.extend((0..13).map(|y| cell(0, 0, y)));
        for bar in BARS {
            let was = icons(&at);
            let (now, aside) = arrange(&was, GRID, &[SCREEN], &[bar], &[], |_| true);
            for (n, p) in now.iter().enumerate() {
                assert!(within(&GRID.cell(*p), &SCREEN) && !meet(&GRID.cell(*p), &bar), "{p:?}");
                assert!(now[..n].iter().all(|o| !meet(&GRID.cell(*o), &GRID.cell(*p))), "{p:?} twice");
                assert_eq!(*p != at[n], meet(&GRID.cell(at[n]), &bar), "nobody else moves");
            }
            assert_eq!(arrange(&placed(&was, &now), GRID, &[SCREEN], &[], &aside, |_| true), (at.clone(), vec![]), "all back");
        }
    }
    #[test]
    fn another_edge_gives_the_old_places_back_before_it_takes_its_own() {
        let was = icons(&[cell(0, 5, 13), cell(0, 0, 4), cell(0, 0, 13)]);
        let (at, aside) = arrange(&was, GRID, &[SCREEN], &[BARS[0]], &[], |_| true);
        let (at, aside) = arrange(&placed(&was, &at), GRID, &[SCREEN], &[BARS[2]], &aside, |_| true);
        assert_eq!(at, [cell(0, 5, 13), cell(0, 1, 4), cell(0, 1, 12)]);
        // The one in the corner is below both, and its place is still the first one.
        assert_eq!(arrange(&placed(&was, &at), GRID, &[SCREEN], &[], &aside, |_| true).0, [was[0].at, was[1].at, was[2].at]);
    }
    #[test]
    fn every_screen_has_its_own_bar_and_keeps_its_icons() {
        // A smaller one to the right that begins lower, and one to the left without a bar.
        let screens = [SCREEN, [2560, 300, 4480, 1380], [-1920, 0, 0, 1080]];
        let bars = [BARS[0], [2560, 1290, 4480, 1380]];
        let other = |x, y| (cell(2560, x, 0).0, 302 + 100 * y);
        let was = icons(&[cell(0, 33, 13), other(0, 9), (-1907, 980), other(0, 8)]);
        let at = arrange(&was, GRID, &screens, &bars, &[], |_| true).0;
        assert_eq!(at, [cell(0, 33, 12), other(1, 8), (-1907, 980), other(0, 8)], "never over to the screen next to it");
    }
    #[test]
    fn a_full_desktop_stays_as_it_is() {
        let small = [0, 0, 300, 440];
        let all: Vec<_> = (0..4).flat_map(|x| (0..4).map(move |y| cell(0, x, y))).collect();
        let bar = [0, 386, 300, 440];
        assert_eq!(arrange(&icons(&all), GRID, &[small], &[bar], &[], |_| true), (all.clone(), vec![]));
        // With room for one, one goes.
        let some: Vec<_> = all.iter().copied().filter(|p| *p != cell(0, 2, 0)).collect();
        let (at, aside) = arrange(&icons(&some), GRID, &[small], &[bar], &[], |_| true);
        assert_eq!((aside.len(), at.iter().zip(&some).filter(|(a, b)| a != b).count()), (1, 1));
    }
    #[test]
    fn what_somebody_has_moved_or_put_there_since_is_left_alone() {
        let was = icons(&[cell(0, 0, 13), cell(0, 4, 13)]);
        let (at, aside) = arrange(&was, GRID, &[SCREEN], &[BARS[0]], &[], |_| true);
        let mut now = placed(&was, &at);
        now[0].at = cell(0, 8, 8);
        now.push(Icon { name: "new".into(), at: cell(0, 4, 13) });
        let (at, left) = arrange(&now, GRID, &[SCREEN], &[], &aside, |_| true);
        assert_eq!(at, [cell(0, 8, 8), cell(0, 4, 12), cell(0, 4, 13)], "the old place of the second one is taken");
        assert_eq!(left.len(), 1, "it still goes back once that is free");
        // One that is not there yet is not forgotten, and comes from where it was first put.
        assert_eq!(arrange(&now[..1], GRID, &[SCREEN], &[], &aside, |_| true).1, [aside[1].clone()]);
    }
    #[test]
    fn only_those_that_may_be_moved_are() {
        let was = icons(&[cell(0, 0, 13), cell(0, 1, 13)]);
        let (at, aside) = arrange(&was, GRID, &[SCREEN], &[BARS[0]], &[], |n| n == "1");
        assert_eq!((at, aside.len()), (vec![cell(0, 0, 13), cell(0, 1, 12)], 1));
    }
    #[test]
    fn icons_beside_the_grid_keep_their_own() {
        let was = icons(&[(113, 1290), (100, 1195)]);
        let at = arrange(&was, GRID, &[SCREEN], &[BARS[0]], &[], |_| true).0;
        assert_eq!(at, [(188, 1190), (100, 1195)]);
    }
}
