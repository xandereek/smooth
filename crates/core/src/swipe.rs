//! Pushing a notification away: with a held mouse button, a finger, or two of them on a touchpad. It goes with the hand, and
//! once it is let go it flies on, returns, or stays where notifications are to show from now on.
use crate::config::{Corner, Edge};
use std::time::{Duration, Instant};

/// Travel that is still a click, in units of the interface.
const TREMBLE: f32 = 8.0;
/// The same for a notification, which is grabbed more often than it is clicked.
const STILL: f32 = 4.0;
/// It goes along from here on, long before that is decided.
const GIVES: f32 = 3.0;
/// This much of its width or its height is far enough.
const FAR: (f32, f32) = (1.0 / 3.0, 0.5);
/// And this is fast enough, in units per second.
const FAST: f32 = 450.0;
/// What has rested this long before it is let go was not thrown.
const RESTED: Duration = Duration::from_millis(80);
/// Its speed is that of about so many seconds: a mouse reports every step, and those are uneven.
const LATELY: f32 = 0.02;
/// A throw is where it would be after this many seconds.
const THROWN: f32 = 0.12;
/// So much further to one side than to the other is a way out, and not one across the screen.
const STRAIGHT: f32 = 1.5;
/// What is put down this close to a place is meant for it.
const NEAR: f32 = 90.0;
/// But nobody moves house by accident: the pill may be right beside a corner.
const CARRIED: f32 = 200.0;
/// How much of it is left to see at the end of its way.
const FAINT: f32 = 0.35;
/// A notch of a wheel, and how far it goes sideways.
const NOTCH: f32 = 120.0;
const NOTCH_GOES: f32 = 100.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Up,
    Down,
}
impl Side {
    /// One step that way.
    pub fn step(self) -> (f32, f32) {
        match self {
            Side::Left => (-1.0, 0.0),
            Side::Right => (1.0, 0.0),
            Side::Up => (0.0, -1.0),
            Side::Down => (0.0, 1.0),
        }
    }
    /// How much of that goes there.
    pub fn along(self, (x, y): (f32, f32)) -> f32 {
        x * self.step().0 + y * self.step().1
    }
    /// Where that goes, if it is clearly to one side.
    fn of((x, y): (f32, f32)) -> Option<Side> {
        match (x.abs(), y.abs()) {
            (a, b) if a > b * STRAIGHT => Some(if x < 0.0 { Side::Left } else { Side::Right }),
            (a, b) if b > a * STRAIGHT => Some(if y < 0.0 { Side::Up } else { Side::Down }),
            _ => None,
        }
    }
}
/// The ways out for a notification.
pub type Ways = &'static [Side];
/// In a list.
pub const SIDEWAYS: Ways = &[Side::Left, Side::Right];
/// A card leaves over the edges it is next to.
pub fn ways_of_card(at: Corner) -> Ways {
    match at {
        Corner::TopLeft => &[Side::Left, Side::Up],
        Corner::BottomLeft => &[Side::Left, Side::Down],
        Corner::TopRight => &[Side::Right, Side::Up],
        _ => &[Side::Right, Side::Down],
    }
}
/// One above the end of the bar only goes back to where it came from: up or down there is something else.
pub fn way_of_side(left: bool) -> Ways {
    if left {
        &[Side::Left]
    } else {
        &[Side::Right]
    }
}
/// One in the pill goes to both sides and over the edge. Beside an upright bar one side is all of the screen.
pub fn ways_of_pill(edge: Edge) -> Ways {
    match edge {
        Edge::Left => &[Side::Left],
        Edge::Right => &[Side::Right],
        Edge::Top => &[Side::Left, Side::Right, Side::Up],
        Edge::Bottom => &[Side::Left, Side::Right, Side::Down],
    }
}

/// Has the pointer gone so far that it takes the notification along?
pub fn begins((x, y): (f32, f32)) -> bool {
    x.hypot(y) > GIVES
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum End {
    /// It has hardly moved: that was a click.
    Click,
    Back,
    Away(Side),
    /// Notifications are to show there from now on: in that corner, or in the pill.
    To(Corner),
}

/// Where a notification can show, as in the settings, and the middle of that place.
pub type Seat = (Corner, (f32, f32));

/// How far something gives way that cannot go there, `wide` as it is: less and less, as a rubber band does, and never beyond a fifth
/// of its width.
fn band(x: f32, wide: f32) -> f32 {
    let most = (wide * 0.2).clamp(1.0, 64.0);
    (1.0 - 1.0 / (x.abs() * 0.55 / most + 1.0)) * most * x.signum()
}

#[derive(Clone, Debug)]
pub struct Swipe {
    ways: Ways,
    size: (f32, f32),
    /// For one that can be carried anywhere: its own place first, and then the others.
    seats: Vec<Seat>,
    by: (f32, f32),
    /// Units per second, smoothed, and where it was when that was last known.
    speed: (f32, f32),
    was: (f32, f32),
    at: Instant,
    /// The furthest it has been away.
    most: f32,
    /// By two fingers on a touchpad.
    pad: bool,
}
impl Swipe {
    pub fn new(ways: Ways, size: (f32, f32), seats: Vec<Seat>, now: Instant) -> Swipe {
        Swipe { ways, size, seats, by: (0.0, 0.0), speed: (0.0, 0.0), was: (0.0, 0.0), at: now, most: 0.0, pad: false }
    }
    /// Caught on its way back, so far from its place.
    pub fn caught(&mut self, by: (f32, f32), now: Instant) {
        (self.by, self.was, self.at, self.speed) = (by, by, now, (0.0, 0.0));
    }
    /// Whoever holds it is this far from where they took it.
    pub fn to(&mut self, by: (f32, f32), now: Instant) {
        (self.by, self.most) = (by, self.most.max(by.0.hypot(by.1)));
        let time = now.saturating_duration_since(self.at).as_secs_f32();
        // Several reports can come at the same time. The next one makes up for the speed.
        if time >= 0.0005 {
            let k = 1.0 - (-time / LATELY).exp();
            let smooth = |v: f32, d: f32| v + (d / time - v) * k;
            self.speed = (smooth(self.speed.0, by.0 - self.was.0), smooth(self.speed.1, by.1 - self.was.1));
            (self.was, self.at) = (by, now);
        }
    }
    /// The same for a touchpad, which tells how much further.
    pub fn on(&mut self, x: f32, now: Instant) {
        self.pad = true;
        let to = self.by.0 + x;
        // Where it does not go on there is nothing to be gained by pulling, and the way back begins at once.
        let to = if self.leads(to) { to } else { to.clamp(-self.size.0, self.size.0) };
        self.to((to, self.by.1), now);
    }
    fn carried(&self) -> bool {
        !self.seats.is_empty()
    }
    /// Is there a way out on that side?
    fn leads(&self, x: f32) -> bool {
        self.ways.iter().any(|s| s.along((x, 0.0)) > 0.0)
    }
    /// Where it is now, from where it belongs. What cannot be carried only goes sideways, and hardly gives way where there is
    /// no way out.
    pub fn place(&self) -> (f32, f32) {
        match self.by {
            by if self.carried() => by,
            (x, _) if self.leads(x) => (x, 0.0),
            (x, _) => (band(x, self.size.0), 0.0),
        }
    }
    /// How fast it goes when it is let go.
    pub fn speed(&self, now: Instant) -> (f32, f32) {
        match self.speed {
            (x, _) if self.pad => (if x.abs() > FAST { x } else { 0.0 }, 0.0),
            _ if now.saturating_duration_since(self.at) >= RESTED => (0.0, 0.0),
            v if self.carried() => v,
            (x, _) => (x, 0.0),
        }
    }
    /// How much of it is to be seen there. What is carried may be on its way to another place.
    pub fn clear(&self) -> f32 {
        let gone = if self.carried() || !self.leads(self.by.0) { 0.0 } else { self.by.0.abs() / self.size.0 };
        1.0 - gone.min(1.0) * (1.0 - FAINT)
    }
    fn far_to(&self, s: Side) -> bool {
        s.along(self.by) > if s.step().0 != 0.0 { self.size.0 * FAR.0 } else { self.size.1 * FAR.1 }
    }
    /// After how long without news from the touchpad the fingers are taken to be off it.
    pub fn holds(&self) -> Duration {
        if self.speed.0.abs() > FAST {
            FLICKED
        } else {
            HOLDS
        }
    }
    /// Pushed out all the way, so there is nothing left to hold.
    pub fn out(&self) -> bool {
        self.ways.iter().any(|s| s.along((self.by.0, 0.0)) >= self.size.0)
    }
    /// Far enough to leave, even if it is not let go.
    pub fn far(&self) -> bool {
        self.ways.iter().any(|s| self.far_to(*s))
    }
    pub fn end(&self, now: Instant) -> End {
        if self.most <= STILL {
            return End::Click;
        }
        let (by, v) = (self.by, self.speed(now));
        let own = self.seats.first().map_or((0.0, 0.0), |s| s.1);
        let away = |s: &Seat, to: (f32, f32)| (own.0 + to.0 - s.1 .0).hypot(own.1 + to.1 - s.1 .1);
        let other = |to: (f32, f32)| {
            let nearest = self.seats.iter().min_by(|a, b| away(a, to).total_cmp(&away(b, to)));
            nearest.filter(|s| s.0 != self.seats[0].0 && to.0.hypot(to.1) > CARRIED)
        };
        // Put down in another place, whichever way that was.
        if let Some(s) = other(by).filter(|s| v == (0.0, 0.0) && away(s, by) < NEAR) {
            return End::To(s.0);
        }
        let to = (by.0 + v.0 * THROWN, by.1 + v.1 * THROWN);
        // Somebody who takes it back at the last moment has thought better of it.
        let out = |s: &Side| self.ways.contains(s) && s.along(by) > 0.0 && s.along(v) > -FAST / 2.0 && (self.far_to(*s) || s.along(v) > FAST);
        if let Some(s) = Side::of(if self.carried() { to } else { (to.0, 0.0) }).filter(out) {
            return End::Away(s);
        }
        other(to).map_or(End::Back, |s| End::To(s.0))
    }
}

/// What somebody does who pulls at a song.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aim {
    /// It may still be a click.
    Open,
    /// To the next one or back.
    Skip,
    /// Its island is taken somewhere else.
    Carry,
}
/// An island is carried by whoever held it for so long before, or sets out up or down. To the side it is the song that goes.
pub fn aim((x, y): (f32, f32), held: Duration, loose: bool) -> Aim {
    if x.hypot(y) <= TREMBLE {
        Aim::Open
    } else if loose && (held >= LONG || y.abs() > x.abs()) {
        Aim::Carry
    } else {
        Aim::Skip
    }
}
const LONG: Duration = Duration::from_millis(350);
/// A song goes with the hand, and a third of this is far enough. To the left is on to the next one in every language.
pub const SONG: (f32, f32) = (210.0, 42.0);
pub fn song(back: bool, next: bool, now: Instant) -> Swipe {
    let ways: Ways = match (back, next) {
        (true, true) => SIDEWAYS,
        (true, false) => &[Side::Right],
        (false, true) => &[Side::Left],
        (false, false) => &[],
    };
    Swipe::new(ways, SONG, vec![], now)
}

/// Two fingers on a touchpad arrive as a wheel. Nothing tells when they lift, and what they have pushed runs out slowly, so
/// it ends when nothing more comes.
pub const QUIET: Duration = Duration::from_millis(130);
/// A notification stays with two fingers all the way, also while they rest for a moment. Nobody hears when they are lifted, but after a
/// flick nothing more comes at once.
const HOLDS: Duration = Duration::from_millis(280);
const FLICKED: Duration = Duration::from_millis(60);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Doing {
    #[default]
    Open,
    Sideways,
    UpAndDown,
    /// It has sent something away. What still comes is not meant for the next one.
    Spent,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Turn {
    /// A wheel like any other.
    Scroll,
    Nothing,
    /// Further to the right by this much.
    Sideways(f32),
}
#[derive(Debug, Default)]
pub struct Pad {
    by: (f32, f32),
    at: Option<Instant>,
    doing: Doing,
}
impl Pad {
    /// A wheel that turned, one that tilts to the right and one up and down. The page goes the other way.
    pub fn turned(&mut self, (x, y): (i32, i32), now: Instant) -> Turn {
        if self.at.replace(now).is_none_or(|t| now.saturating_duration_since(t) > QUIET) {
            (self.by, self.doing) = ((0.0, 0.0), Doing::Open);
        }
        let x = -x as f32 / NOTCH * NOTCH_GOES;
        self.by = (self.by.0 + x.abs(), self.by.1 + (y as f32 / NOTCH * NOTCH_GOES).abs());
        if self.doing == Doing::Open && self.by.0.max(self.by.1) > TREMBLE {
            self.doing = if self.by.0 > self.by.1 { Doing::Sideways } else { Doing::UpAndDown };
        }
        match self.doing {
            Doing::Open | Doing::UpAndDown if y != 0 => Turn::Scroll,
            Doing::Sideways if x != 0.0 => Turn::Sideways(x),
            _ => Turn::Nothing,
        }
    }
    pub fn spend(&mut self) {
        self.doing = Doing::Spent;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(t: Instant, n: u64) -> Instant {
        t + Duration::from_millis(n)
    }
    const SIZE: (f32, f32) = (360.0, 90.0);
    /// Pulled there in that time, and let go so much later.
    fn pulled(ways: Ways, seats: &[Seat], to: (f32, f32), time: u64, rest: u64) -> End {
        let t = Instant::now();
        let mut s = Swipe::new(ways, SIZE, seats.to_vec(), t);
        for i in 1..=10 {
            s.to((to.0 * i as f32 / 10.0, to.1 * i as f32 / 10.0), ms(t, time * i / 10));
        }
        s.end(ms(t, time + rest))
    }
    /// The four corners of a screen, and the pill of a bar at the bottom.
    const SEATS: [Seat; 5] =
        [(Corner::BottomRight, (1730.0, 970.0)), (Corner::TopRight, (1730.0, 53.0)), (Corner::BottomLeft, (190.0, 970.0)), (Corner::TopLeft, (190.0, 53.0)), (Corner::Off, (960.0, 1040.0))];
    /// The same with that one first.
    fn from(own: Corner) -> Vec<Seat> {
        let mut all = SEATS.to_vec();
        all.sort_by_key(|s| s.0 != own);
        all
    }

    #[test]
    fn far_or_fast_is_enough_to_leave() {
        let to = |x, time| pulled(&[Side::Right], &[], (x, 5.0), time, 5);
        assert_eq!(to(130.0, 900), End::Away(Side::Right), "slow, but far");
        assert_eq!(to(60.0, 50), End::Away(Side::Right), "a flick");
        assert_eq!(to(60.0, 600), End::Back);
        assert_eq!(to(-300.0, 100), End::Back, "that is not the way out");
        assert_eq!([130.0, -130.0].map(|x| pulled(SIDEWAYS, &[], (x, 0.0), 900, 5)), [End::Away(Side::Right), End::Away(Side::Left)]);
    }
    #[test]
    fn two_fingers_keep_it_until_it_is_out() {
        let t = Instant::now();
        let mut s = Swipe::new(SIDEWAYS, SIZE, vec![], t);
        let held = (1..=100).take_while(|i| {
            s.on(5.0, ms(t, 8 * i));
            !s.out()
        });
        assert_eq!(held.count(), 71, "all of its width");
        assert_eq!(s.place().0, SIZE.0);
        // A flick is one only when it is over, and a slow one that did not get far comes back.
        let after = |step: f32, every: u64, n: u64| {
            let mut s = Swipe::new(SIDEWAYS, SIZE, vec![], t);
            (1..=n).for_each(|i| s.on(step, ms(t, every * i)));
            (s.out(), s.holds(), s.end(ms(t, every * n) + s.holds()))
        };
        assert_eq!(after(8.0, 8, 8), (false, FLICKED, End::Away(Side::Right)));
        assert_eq!(after(2.0, 16, 40), (false, HOLDS, End::Back));
        assert_eq!(after(2.0, 16, 80), (false, HOLDS, End::Away(Side::Right)));
    }
    #[test]
    fn it_can_be_taken_back() {
        let t = Instant::now();
        let mut s = Swipe::new(&[Side::Right], SIZE, vec![], t);
        for (i, x) in [200.0, 170.0, 140.0].into_iter().enumerate() {
            s.to((x, 0.0), ms(t, 200 + 10 * i as u64));
        }
        assert_eq!(s.end(ms(t, 222)), End::Back);
        assert_eq!(s.end(ms(t, 400)), End::Away(Side::Right), "it rests there");
    }
    #[test]
    fn a_card_goes_to_the_place_it_is_carried_to() {
        let to = |by, time| pulled(ways_of_card(Corner::BottomRight), &from(Corner::BottomRight), by, time, 5);
        assert_eq!(to((-20.0, -600.0), 900), End::To(Corner::TopRight));
        assert_eq!(to((-1400.0, 10.0), 900), End::To(Corner::BottomLeft));
        assert_eq!(to((-1200.0, -700.0), 900), End::To(Corner::TopLeft));
        assert_eq!(to((-770.0, 60.0), 900), End::To(Corner::Off), "into the pill");
        assert_eq!(to((-100.0, -100.0), 900), End::Back);
        assert_eq!(to((-20.0, -300.0), 60), End::To(Corner::TopRight), "thrown there");
        assert_eq!(to((140.0, -30.0), 900), End::Away(Side::Right), "over the edge");
        assert_eq!(to((5.0, 60.0), 900), End::Away(Side::Down), "over the other one");
        assert_eq!(to((140.0, -600.0), 900), End::To(Corner::TopRight), "mostly up");
    }
    #[test]
    fn one_from_the_pill_leaves_to_the_sides_and_over_the_edge() {
        let to = |by, time, rest| pulled(ways_of_pill(Edge::Bottom), &from(Corner::Off), by, time, rest);
        assert_eq!([(130.0, -20.0), (-130.0, 20.0), (10.0, 60.0)].map(|by| to(by, 900, 5)), [Side::Right, Side::Left, Side::Down].map(End::Away));
        assert_eq!(to((-25.0, 5.0), 30, 5), End::Away(Side::Left), "a flick");
        assert_eq!(to((0.0, -250.0), 900, 5), End::Back, "there is nothing above it");
        assert_eq!(to((700.0, -950.0), 900, 5), End::To(Corner::TopRight));
        assert_eq!(to((-770.0, -70.0), 900, 200), End::To(Corner::BottomLeft), "put down there");
        assert_eq!(to((-770.0, -70.0), 300, 5), End::Away(Side::Left), "thrown past it");
    }
    #[test]
    fn a_corner_beside_the_pill_is_not_taken_by_accident() {
        let seats = [(Corner::Off, (140.0, 1040.0)), (Corner::BottomLeft, (190.0, 970.0)), (Corner::TopLeft, (190.0, 53.0))];
        let to = |by| pulled(ways_of_pill(Edge::Bottom), &seats, by, 900, 200);
        assert_eq!([(60.0, -170.0), (60.0, -250.0), (40.0, -900.0)].map(to), [End::Back, End::To(Corner::BottomLeft), End::To(Corner::TopLeft)]);
    }
    #[test]
    fn it_goes_with_the_hand_and_flies_on_as_fast() {
        let t = Instant::now();
        let mut s = Swipe::new(ways_of_pill(Edge::Bottom), SIZE, from(Corner::Off), t);
        for i in 1..=40 {
            s.to((i as f32 * 4.0, i as f32 * -3.0), ms(t, i * 5));
            assert_eq!((s.place(), s.clear()), ((i as f32 * 4.0, i as f32 * -3.0), 1.0));
        }
        let v = s.speed(ms(t, 205));
        assert!((v.0 - 800.0).abs() < 8.0 && (v.1 + 600.0).abs() < 6.0, "{v:?}");
        assert_eq!(s.speed(ms(t, 400)), (0.0, 0.0));
    }
    #[test]
    fn what_cannot_be_carried_fades_and_gives_way_a_little_in_the_wrong_direction() {
        let t = Instant::now();
        let mut s = Swipe::new(&[Side::Right], (100.0, 60.0), vec![], t);
        assert_eq!((s.place(), s.clear()), ((0.0, 0.0), 1.0));
        s.to((50.0, 20.0), ms(t, 10));
        assert_eq!(s.place(), (50.0, 0.0));
        assert!((FAINT..1.0).contains(&s.clear()));
        s.to((-50.0, 0.0), ms(t, 20));
        assert!((-20.0..-5.0).contains(&s.place().0) && s.clear() == 1.0, "{:?}", s.place());
        let pulls = [0.0, 20.0, 60.0, 200.0, 2000.0];
        let give = pulls.map(|x| -band(-x, 360.0));
        // How much each further unit gives.
        let each: Vec<f32> = (1..pulls.len()).map(|i| (give[i] - give[i - 1]) / (pulls[i] - pulls[i - 1])).collect();
        assert!(each.is_sorted_by(|a, b| a > b) && give[1] > 8.0 && give[4] < 64.0, "less and less, and never far: {give:?}");
    }
    #[test]
    fn a_wobble_is_a_click() {
        assert!(!begins((2.0, -2.0)) && begins((0.0, 4.0)));
        let to = |by| pulled(ways_of_pill(Edge::Bottom), &from(Corner::Off), by, 20, 5);
        assert_eq!(to((2.0, -3.0)), End::Click);
        assert_ne!(to((5.0, 0.0)), End::Click);
    }
    #[test]
    fn a_song_is_skipped_to_the_side_and_its_island_carried_up_or_down() {
        let ms = Duration::from_millis;
        assert_eq!(aim((5.0, 5.0), ms(900), true), Aim::Open);
        assert_eq!(aim((12.0, -4.0), ms(60), true), Aim::Skip);
        assert_eq!(aim((-12.0, 4.0), ms(500), true), Aim::Carry, "after a long press");
        assert_eq!(aim((4.0, -12.0), ms(60), true), Aim::Carry);
        assert_eq!([aim((4.0, -12.0), ms(60), false), aim((12.0, 0.0), ms(500), false)], [Aim::Skip; 2], "it has no other place");
    }
    #[test]
    fn a_song_goes_only_where_there_is_one() {
        let t = Instant::now();
        let pulled = |back, next, x: f32, time: u64| {
            let mut s = song(back, next, t);
            (1..=10).for_each(|i| s.to((x * i as f32 / 10.0, 0.0), t + Duration::from_millis(time * i / 10)));
            s.end(t + Duration::from_millis(time + 5))
        };
        assert_eq!([-80.0, 80.0].map(|x| pulled(true, true, x, 900)), [End::Away(Side::Left), End::Away(Side::Right)]);
        assert_eq!(pulled(true, true, -40.0, 900), End::Back);
        assert_eq!(pulled(true, true, -40.0, 50), End::Away(Side::Left), "a flick");
        assert_eq!([pulled(false, true, 90.0, 900), pulled(true, false, -90.0, 900), pulled(false, false, 90.0, 900)], [End::Back; 3]);
        let mut s = song(true, true, t);
        s.on(-100.0, t);
        assert!(s.far(), "one notch of a wheel that tilts");
    }
    #[test]
    fn a_touchpad_decides_once_which_way_it_goes() {
        let t = Instant::now();
        let mut p = Pad::default();
        assert_eq!(p.turned((-4, 0), ms(t, 0)), Turn::Nothing, "that may be nothing");
        assert_eq!(p.turned((-12, 0), ms(t, 10)), Turn::Sideways(10.0), "the page follows the fingers");
        assert_eq!(p.turned((0, 30), ms(t, 20)), Turn::Nothing, "it no longer turns the volume");
        p.spend();
        assert_eq!(p.turned((-60, 0), ms(t, 100)), Turn::Nothing, "what runs out is not for the next one");
        assert_eq!(p.turned((0, 5), ms(t, 200)), Turn::Nothing);
        assert_eq!(p.turned((0, 120), ms(t, 400)), Turn::Scroll);
        assert_eq!(p.turned((-60, 0), ms(t, 410)), Turn::Nothing, "a list that scrolls does not go sideways");
        assert_eq!(p.turned((-60, 0), ms(t, 700)), Turn::Sideways(50.0));
    }
}
