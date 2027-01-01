//! Bringing a covered window to the front looks as with cards: it comes out from under the others to the side, and over them
//! into its place.
use crate::Rect;

/// Room between it and the others while it turns around.
const GAP: f32 = 14.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Way {
    /// So far to the side until nothing lies on it any more, and back.
    Out(f32),
    /// There is no room for that. It comes in over the others from so far away.
    In(f32),
}

fn shared(a: Rect, b: Rect) -> (f32, f32) {
    (a.right().min(b.right()) - a.x.max(b.x), a.bottom().min(b.bottom()) - a.y.max(b.y))
}
fn meet(a: Rect, b: Rect) -> bool {
    let (w, h) = shared(a, b);
    w > 0.0 && h > 0.0
}
/// How a window gets in front of those `above` it, on a screen of its own coordinates. None if hardly any of it is covered.
/// `last`: to which side the one before went. This one takes the other.
pub fn way(window: Rect, above: &[Rect], screen: Rect, last: f32) -> Option<Way> {
    let hidden = |a: &Rect| {
        let (w, h) = shared(window, *a);
        w.max(0.0) * h.max(0.0) / (window.w * window.h).max(1.0)
    };
    if !above.iter().any(|a| hidden(a) > 0.03) {
        return None;
    }
    let clear = |by: f32| !above.iter().any(|a| meet(window.offset(by, 0.0).inset(-GAP / 2.0, 0.0), *a));
    // One can still see that it is the same one.
    let there = |by: f32| shared(window.offset(by, 0.0), screen).0 > window.w * 0.2;
    let sides = above.iter().flat_map(|a| [a.right() + GAP - window.x, a.x - GAP - window.right()]);
    // Always to the other side than the last one, whichever window it is. Without room to come out there it comes in from there.
    let out = sides.filter(|by| clear(*by) && there(*by) && by * last <= 0.0).min_by(|a, b| a.abs().total_cmp(&b.abs()));
    let (left, right) = (screen.x - window.right(), screen.right() - window.x);
    let nearer = match left.abs() - right {
        _ if last > 0.0 => left,
        _ if last < 0.0 => right,
        d if d < 0.0 => left,
        _ => right,
    };
    Some(out.map_or(Way::In(nearer), Way::Out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rect;

    const SCREEN: Rect = Rect { x: 0.0, y: 0.0, w: 2560.0, h: 1440.0 };

    #[test]
    fn a_covered_window_comes_out_on_the_shorter_side() {
        let back = rect(500.0, 200.0, 1400.0, 900.0);
        let front = rect(900.0, 300.0, 1100.0, 600.0);
        assert_eq!(way(back, &[front], SCREEN, 0.0), Some(Way::Out(900.0 - 14.0 - 1900.0)));
        assert_eq!(way(front, &[], SCREEN, 0.0), None);
        // With room on both sides they take turns.
        let (low, high) = (rect(1000.0, 200.0, 500.0, 500.0), rect(1050.0, 250.0, 500.0, 500.0));
        let side = |last: f32| match way(low, &[high], SCREEN, last) {
            Some(Way::Out(by)) => by.signum(),
            other => panic!("{other:?}"),
        };
        assert_eq!((side(1.0), side(-1.0)), (-1.0, 1.0));
        assert!(matches!(way(back, &[front], SCREEN, -1.0), Some(Way::Out(by)) if by > 0.0), "the longer way, as it is the turn of that side");
        let far = rect(900.0, 300.0, 1500.0, 600.0);
        assert!(matches!(way(back, &[far], SCREEN, -1.0), Some(Way::In(by)) if by > 0.0), "no room on the right, and still from there");
        assert_eq!(way(back, &[rect(1890.0, 0.0, 600.0, 1000.0)], SCREEN, 0.0), None, "only its edge is covered");
    }
    #[test]
    fn it_gets_past_all_that_lie_on_it() {
        let back = rect(1000.0, 200.0, 400.0, 400.0);
        let above = [rect(1200.0, 200.0, 300.0, 400.0), rect(700.0, 200.0, 350.0, 400.0)];
        let Some(Way::Out(by)) = way(back, &above, SCREEN, 0.0) else { panic!() };
        assert!(above.iter().all(|a| !meet(back.offset(by, 0.0), *a)));
        assert_eq!(by, 514.0);
    }
    #[test]
    fn a_maximised_one_comes_in_from_the_side() {
        let mut last = 0.0;
        let all = [(); 4].map(|_| {
            let Some(Way::In(by)) = way(SCREEN, &[SCREEN], SCREEN, last) else { panic!() };
            last = by;
            by
        });
        assert_eq!(all, [2560.0, -2560.0, 2560.0, -2560.0], "there and back");
    }
}
