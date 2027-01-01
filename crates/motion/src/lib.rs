//! Springs that can be interrupted at any moment without a jump, and the motion
//! tokens the shell is built from. No OS code.

use std::time::{Duration, Instant};

/// A mass-1 spring. `omega` is the undamped angular frequency in rad/s, `zeta` the damping ratio.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    pub omega: f32,
    pub zeta: f32,
}

impl Spring {
    pub const fn new(omega: f32, zeta: f32) -> Self {
        Self { omega, zeta }
    }

    /// What Windows calls the period of a spring animation. Despite the name it is not the time of
    /// one oscillation but the inverse of the angular frequency (measured, not documented).
    pub fn period(&self) -> Duration {
        Duration::from_secs_f32(1.0 / self.omega)
    }

    /// Position and velocity `t` seconds after starting at `x0` with velocity `v0`.
    pub fn sample(&self, x0: f32, v0: f32, target: f32, t: f32) -> (f32, f32) {
        let (w, z, d) = (self.omega, self.zeta, x0 - target);
        if t <= 0.0 {
            return (x0, v0);
        }
        if (z - 1.0).abs() < 1e-3 {
            let c = v0 + w * d;
            let e = (-w * t).exp();
            return (target + (d + c * t) * e, (c - w * (d + c * t)) * e);
        }
        if z < 1.0 {
            let wd = w * (1.0 - z * z).sqrt();
            let e = (-z * w * t).exp();
            let b = (v0 + z * w * d) / wd;
            let (s, c) = (wd * t).sin_cos();
            let x = e * (d * c + b * s);
            let v = -z * w * x + e * wd * (b * c - d * s);
            return (target + x, v);
        }
        let q = w * (z * z - 1.0).sqrt();
        let (r1, r2) = (-z * w + q, -z * w - q);
        let c2 = (v0 - r1 * d) / (r2 - r1);
        let c1 = d - c2;
        let (e1, e2) = ((r1 * t).exp(), (r2 * t).exp());
        (target + c1 * e1 + c2 * e2, c1 * r1 * e1 + c2 * r2 * e2)
    }

    /// Time until the envelope is within `eps` of the travelled distance.
    pub fn settle(&self, eps: f32) -> f32 {
        let decay = if self.zeta <= 1.0 { self.zeta * self.omega } else { self.omega * (self.zeta - (self.zeta * self.zeta - 1.0).sqrt()) };
        -eps.ln() / decay
    }

    pub fn overshoot(&self) -> f32 {
        if self.zeta >= 1.0 {
            0.0
        } else {
            (-self.zeta * std::f32::consts::PI / (1.0 - self.zeta * self.zeta).sqrt()).exp()
        }
    }
}

/// A value on a spring. Mirrors what the compositor runs, so a new target can start
/// from the exact position and velocity on screen.
#[derive(Clone, Copy, Debug)]
pub struct Animated {
    pub spring: Spring,
    from: f32,
    velocity: f32,
    target: f32,
    start: Instant,
    instant: bool,
}

impl Animated {
    pub fn new(value: f32) -> Self {
        Self { spring: Spring::new(15.0, 1.0), from: value, velocity: 0.0, target: value, start: Instant::now(), instant: true }
    }
    pub fn target(&self) -> f32 {
        self.target
    }
    pub fn at(&self, now: Instant) -> (f32, f32) {
        if self.instant {
            return (self.target, 0.0);
        }
        let t = now.saturating_duration_since(self.start).as_secs_f32();
        if t > self.spring.settle(0.0005) {
            return (self.target, 0.0);
        }
        self.spring.sample(self.from, self.velocity, self.target, t)
    }
    pub fn value(&self, now: Instant) -> f32 {
        self.at(now).0
    }
    /// How much is still missing, to the last bit: `at` calls it a day a little earlier.
    fn short(&self, now: Instant) -> f32 {
        if self.instant {
            return 0.0;
        }
        self.spring.sample(self.from, self.velocity, self.target, now.saturating_duration_since(self.start).as_secs_f32()).0 - self.target
    }
    /// How long until it is within `eps` of its target and stays there.
    pub fn left(&self, now: Instant, eps: f32) -> Duration {
        if self.settled(now) {
            return Duration::ZERO;
        }
        let gone = now.saturating_duration_since(self.start).as_secs_f32();
        const STEP: f32 = 0.004;
        let steps = ((self.spring.settle(0.0005) - gone) / STEP).max(0.0) as u32;
        let far = |i: &u32| (self.spring.sample(self.from, self.velocity, self.target, gone + *i as f32 * STEP).0 - self.target).abs() > eps;
        (0..=steps).rev().find(far).map_or(Duration::ZERO, |i| Duration::from_secs_f32((i + 1) as f32 * STEP))
    }
    pub fn settled(&self, now: Instant) -> bool {
        self.instant || now.saturating_duration_since(self.start).as_secs_f32() > self.spring.settle(0.0005)
    }
    pub fn set(&mut self, value: f32) {
        *self = Self { target: value, from: value, velocity: 0.0, instant: true, ..*self };
    }
    /// Head for `target` from where it is, but with that speed.
    pub fn throw(&mut self, now: Instant, target: f32, spring: Spring, speed: f32) {
        *self = Self { spring, from: self.value(now), velocity: speed, target, start: now, instant: false };
    }
    /// Head for `target`, keeping position and velocity. Returns the starting velocity.
    pub fn go(&mut self, now: Instant, target: f32, spring: Option<Spring>) -> f32 {
        let Some(spring) = spring else {
            self.set(target);
            return 0.0;
        };
        let (x, v) = self.at(now);
        *self = Self { spring, from: x, velocity: v, target, start: now, instant: (x - target).abs() < 1e-4 && v.abs() < 1e-3 };
        v
    }
}

/// How many pushes of a [`Flow`] can be under way at once.
pub const PUSHES: usize = 24;

/// A place that is pushed on again and again, as a list is by the wheel. Every push is a spring of its own that starts from
/// rest, and the place is the sum of them. Springs add up: the sum moves exactly as one spring would that is given a new
/// target each time. But nobody has to know where it is and how fast it moves when the next push comes. Whoever takes over
/// a running movement has to guess that, and is wrong by the frame or two the news takes to the compositor: the faster the
/// list, the larger the jolt.
#[derive(Clone, Debug)]
pub struct Flow {
    pushes: [Animated; PUSHES],
}

/// One push, as the compositor has to run it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Push {
    pub slot: usize,
    pub from: f32,
    pub to: f32,
    pub spring: Spring,
    pub speed: f32,
}

impl Flow {
    pub fn new(value: f32) -> Self {
        let mut pushes = [Animated::new(0.0); PUSHES];
        pushes[0].set(value);
        Self { pushes }
    }
    /// Where it comes to rest.
    pub fn target(&self) -> f32 {
        self.pushes.iter().map(|p| p.target).sum()
    }
    pub fn value(&self, now: Instant) -> f32 {
        self.pushes.iter().map(|p| p.target + p.short(now)).sum()
    }
    pub fn settled(&self, now: Instant) -> bool {
        self.pushes.iter().all(|p| p.settled(now))
    }
    /// Go on by so much, on top of what is under way. `speed`: what this push sets out with.
    pub fn push(&mut self, now: Instant, by: f32, spring: Spring, speed: f32) -> Push {
        // One that has arrived, or the one that is closest to it.
        let off = |p: &Animated| p.short(now).abs();
        let slot = (0..PUSHES).min_by(|a, b| off(&self.pushes[*a]).total_cmp(&off(&self.pushes[*b]))).unwrap_or(0);
        let from = self.pushes[slot].target;
        let to = from + by;
        self.pushes[slot] = Animated { spring, from, velocity: speed, target: to, start: now, instant: false };
        Push { slot, from, to, spring, speed }
    }
    /// Be there at once. Returns the numbers that have to be put in their place.
    pub fn set(&mut self, now: Instant, value: f32) -> Vec<(usize, f32)> {
        let by = value - self.target();
        let mut out = vec![];
        for (i, p) in self.pushes.iter_mut().enumerate() {
            if i == 0 || !p.settled(now) {
                let to = p.target + if i == 0 { by } else { 0.0 };
                p.set(to);
                out.push((i, to));
            }
        }
        out
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Style {
    #[default]
    Springy,
    Calm,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Speed {
    Relaxed,
    #[default]
    Normal,
    Snappy,
}

/// Every duration and spring in the shell comes from here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Motion {
    pub style: Style,
    pub speed: Speed,
    /// No animations are wanted: everything arrives at once.
    pub reduced: bool,
}

impl Motion {
    fn k(&self) -> f32 {
        match self.speed {
            Speed::Relaxed => 0.72,
            Speed::Normal => 1.0,
            Speed::Snappy => 1.4,
        }
    }
    fn spring(&self, omega: f32, zeta: f32) -> Option<Spring> {
        if self.reduced {
            return None;
        }
        let zeta = if self.style == Style::Calm { 1.0 } else { zeta };
        Some(Spring::new(omega * self.k(), zeta))
    }
    fn time(&self, ms: f32) -> Duration {
        if self.reduced {
            Duration::ZERO
        } else {
            Duration::from_secs_f32(ms / 1000.0 / self.k())
        }
    }
    /// The pill growing into a panel, an island opening.
    pub fn panel(&self) -> Option<Spring> {
        self.spring(18.0, 0.85)
    }
    /// How fast something at rest sets out, as a part of the way for each turn of its spring. A spring that starts from a
    /// standstill is late by the time it takes to get going; with this most of the way is behind it when the eye arrives, and
    /// it slows down from there, as the panels of Windows do.
    pub const KICK: f32 = 0.75;
    /// Shrinking back never overshoots: a bounce on the way out reads as a glitch.
    pub fn retreat(&self) -> Option<Spring> {
        self.spring(21.0, 1.0)
    }
    /// Selection rings, dragged things finding their place, icon magnification.
    pub fn follow(&self) -> Option<Spring> {
        self.spring(22.0, 0.82)
    }
    /// A list under the wheel. It never runs over its end, sets out softly, and one notch flows into the next.
    pub fn wheel(&self) -> Option<Spring> {
        self.spring(24.0, 1.0)
    }
    /// The same under two fingers: only as much as it takes to fill the frames between two reports of a touchpad, which are
    /// fewer than those of a fast screen.
    pub fn glide(&self) -> Option<Spring> {
        self.spring(85.0, 1.0).map(|s| Spring::new(s.omega.max(85.0), 1.0))
    }
    /// One song giving way to the next: a card pushed aside, with hardly a swing at the end.
    pub fn song(&self) -> Option<Spring> {
        self.spring(15.5, 0.86)
    }
    /// The next part of it follows this much later.
    pub fn trail(&self) -> Duration {
        self.time(35.0)
    }
    /// The cover grows when the music goes on, and sinks back when it stops.
    pub fn beat(&self) -> Option<Spring> {
        self.spring(17.0, 0.56)
    }
    /// One line of a song giving way to the next: slow enough to be seen, done long before the one after it.
    pub fn verse(&self) -> (Option<Spring>, Duration) {
        (self.spring(11.0, 0.85), self.time(240.0))
    }
    pub fn content_in(&self) -> Duration {
        self.time(150.0)
    }
    pub fn content_out(&self) -> Duration {
        self.time(80.0)
    }
    pub fn popover(&self) -> Duration {
        self.time(140.0)
    }
    /// What shows a value comes up to it when its panel opens, and how long it waits for that. `down`: how far below the top
    /// of the panel it is, 0–1.
    pub fn rise(&self, down: f32) -> (Option<Spring>, Duration) {
        (self.spring(11.5, 0.9), self.time(60.0 + 110.0 * down.clamp(0.0, 1.0)))
    }
    /// Coming over the edge of the screen. `near` is 1 at the pointer and falls to 0 far from it:
    /// what is close swings the most, so the bar looks fullest where the pointer is.
    pub fn emerge(&self, near: f32) -> Option<Spring> {
        self.spring(23.0 + 4.0 * near, 0.78 - 0.24 * near)
    }
    /// Going back over it.
    pub fn sink(&self) -> Option<Spring> {
        self.spring(18.0, 1.0)
    }
    /// Something that was thrown away. It keeps the speed of the hand for a while instead of rushing off.
    pub fn fling(&self) -> Option<Spring> {
        self.spring(12.0, 1.0)
    }
    /// A covered window on its way out to the side, and over the others back into its place.
    pub fn shuffle(&self) -> Option<(Spring, Spring)> {
        self.spring(48.0, 1.0).zip(self.spring(38.0, 0.95))
    }
    /// The run-up before that: how fast it sets out the other way, as a part of the whole way each second. With the spring it
    /// gets faster, so it goes equally far back at any speed. What is close to the pointer goes further, and nothing where
    /// it is to be calm.
    pub fn run_up(&self, near: f32) -> Option<f32> {
        self.sink().filter(|_| self.style != Style::Calm).map(|s| s.omega * (0.36 + 0.22 * near))
    }
    /// How long that can be seen.
    pub fn sinking(&self) -> Duration {
        self.time(260.0)
    }
    /// When the wave that starts at the pointer gets `far` away from it.
    pub fn wave(&self, far: f32) -> Duration {
        self.time((far / 8.0).clamp(0.0, 120.0))
    }
    /// Something small that was let go, or has just appeared.
    pub fn bounce(&self) -> Option<Spring> {
        self.spring(25.0, 0.42)
    }
    /// What hangs on the pointer swings back.
    pub fn swing(&self) -> Option<Spring> {
        self.spring(13.0, 0.5)
    }
    /// One hop of an icon, from the ground to the ground.
    pub fn hop(&self) -> Duration {
        if self.style == Style::Calm {
            Duration::ZERO
        } else {
            self.time(520.0)
        }
    }
    /// Light spreading from a click.
    pub fn bloom(&self) -> Duration {
        self.time(420.0)
    }
    /// The light at the edge of the screen, coming and going.
    pub fn glow(&self) -> Duration {
        self.time(720.0)
    }
    /// A picture on its way across the screen; not at all for those who like it calm.
    pub fn flight(&self) -> Duration {
        if self.style == Style::Calm {
            Duration::ZERO
        } else {
            self.time(560.0)
        }
    }
    /// The light under the pointer going from one place to the next: seen to move, but there before the hand has stopped.
    pub fn hover(&self) -> Option<Spring> {
        self.spring(62.0, 1.0)
    }
    /// Hover and press feedback drawn by the app itself.
    pub fn feedback(&self) -> Option<Spring> {
        self.spring(32.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pushes_add_up_to_one_spring_that_changes_its_mind() {
        let (s, start) = (Spring::new(24.0, 1.0), Instant::now());
        let at = |ms: u64| start + Duration::from_millis(ms);
        let (mut flow, mut one) = (Flow::new(0.0), Animated::new(0.0));
        let mut to = 0.0;
        for ms in 0..900 {
            // Down, faster and faster, then some of it back up.
            if let Some(by) = [(0, 92.0), (120, 92.0), (170, 92.0), (200, 184.0), (260, -92.0), (300, -92.0)].iter().find(|p| p.0 == ms).map(|p| p.1) {
                to += by;
                flow.push(at(ms), by, s, 0.0);
                one.go(at(ms), to, Some(s));
            }
            assert!((flow.value(at(ms)) - one.value(at(ms))).abs() < 1.0, "at {ms} ms: {} and {}", flow.value(at(ms)), one.value(at(ms)));
        }
        assert_eq!(flow.target(), to);
    }

    #[test]
    fn a_push_never_moves_what_is_there_already() {
        let (s, start) = (Spring::new(24.0, 1.0), Instant::now());
        let mut flow = Flow::new(40.0);
        // Many more than there is room for, as from a wheel that spins freely.
        for i in 0..200 {
            let now = start + Duration::from_millis(i * 14);
            let before = flow.value(now);
            flow.push(now, 30.0, s, 0.0);
            assert!((flow.value(now) - before).abs() < 0.5, "push {i} made it jump by {}", flow.value(now) - before);
        }
        assert_eq!(flow.target(), 40.0 + 200.0 * 30.0);
    }

    #[test]
    fn a_panel_is_there_at_once_and_does_not_swing_far() {
        let s = Motion::default().panel().unwrap();
        let at = |ms: f32| s.sample(0.0, Motion::KICK * s.omega, 1.0, ms / 1000.0).0;
        assert!(at(8.0) > 0.08 && at(50.0) > 0.5 && at(130.0) > 0.9, "{} {} {}", at(8.0), at(50.0), at(130.0));
        assert!((0..100).all(|i| at(i as f32 * 10.0) < 1.02));
    }
    #[test]
    fn a_list_stays_between_its_ends() {
        let (s, start) = (Spring::new(24.0, 1.0), Instant::now());
        let (mut flow, mut to, end) = (Flow::new(0.0), 0.0f32, 300.0);
        for ms in 0..2000u64 {
            let now = start + Duration::from_millis(ms);
            if ms % 40 == 0 && ms < 1000 {
                let next = (to + if ms % 400 < 240 { 92.0 } else { -92.0 }).clamp(0.0, end);
                flow.push(now, next - to, s, 0.0);
                to = next;
            }
            assert!((-0.2..=end + 0.2).contains(&flow.value(now)), "{} at {ms} ms", flow.value(now));
        }
    }

    #[test]
    fn a_place_can_be_taken_at_once() {
        let (s, now) = (Spring::new(24.0, 1.0), Instant::now());
        let mut flow = Flow::new(10.0);
        flow.push(now, 50.0, s, 0.0);
        flow.push(now, 50.0, s, 0.0);
        flow.set(now, 7.0);
        assert_eq!((flow.value(now), flow.target()), (7.0, 7.0));
        assert!(flow.settled(now));
        assert_eq!(flow.set(now, 9.0).len(), 1, "what lies still needs no attention");
    }

    #[test]
    fn arrives_and_overshoots_as_configured() {
        let s = Spring::new(15.0, 0.7);
        let peak = (0..2000).map(|i| s.sample(0.0, 0.0, 1.0, i as f32 / 1000.0).0).fold(0.0, f32::max);
        assert!((peak - 1.0 - s.overshoot()).abs() < 1e-3);
        assert!((s.sample(0.0, 0.0, 1.0, 3.0).0 - 1.0).abs() < 1e-4);
    }

    #[test]
    fn leaving_can_be_seen() {
        for speed in [Speed::Relaxed, Speed::Normal, Speed::Snappy] {
            let m = Motion { speed, ..Default::default() };
            let gone = |part: f32| m.sink().unwrap().sample(0.0, 0.0, 1.0, m.sinking().as_secs_f32() * part).0;
            assert!(gone(0.2) < 0.4 && gone(1.0) > 0.9, "{speed:?}: {} {}", gone(0.2), gone(1.0));
        }
    }

    #[test]
    fn the_bar_lifts_a_little_and_leaves_as_soon_as_before() {
        for speed in [Speed::Relaxed, Speed::Normal, Speed::Snappy] {
            let m = Motion { speed, ..Default::default() };
            for (near, height) in [(0.0, 2.0..4.0), (1.0, 5.0..8.0)] {
                let at = |part| m.sink().unwrap().sample(0.0, -76.0 * m.run_up(near).unwrap(), 76.0, m.sinking().as_secs_f32() * part);
                assert!(height.contains(&-at(0.08).0), "{:?}", at(0.08));
                assert!(at(0.25).1 > 0.0, "on its way after a quarter of the time");
                assert!((0.9..=1.0).contains(&(at(1.0).0 / 76.0)));
            }
        }
        for m in [Motion { reduced: true, ..Default::default() }, Motion { style: Style::Calm, ..Default::default() }] {
            assert_eq!(m.run_up(1.0), None);
        }
    }
    #[test]
    fn it_is_there_when_it_says_so() {
        let t0 = Instant::now();
        for z in [0.5, 0.78, 1.0, 1.6] {
            let mut a = Animated::new(0.0);
            assert_eq!(a.left(t0, 1.0), Duration::ZERO);
            a.go(t0, 300.0, Some(Spring::new(21.0, z)));
            let there = a.left(t0, 1.0);
            assert!((a.value(t0 + there - Duration::from_millis(4)) - 300.0).abs() > 1.0, "{z}: not sooner");
            for ms in (0..1000).step_by(5) {
                assert!((a.value(t0 + there + Duration::from_millis(ms)) - 300.0).abs() <= 1.0, "{z}: and it stays");
            }
            let later = a.left(t0 + there / 2, 1.0);
            assert!(later.abs_diff(there / 2) <= Duration::from_millis(5), "{z}: {later:?} of {there:?}");
        }
    }
    #[test]
    fn velocity_is_the_derivative() {
        for z in [0.5, 0.8, 1.0, 1.6] {
            let s = Spring::new(12.0, z);
            let h = 1e-3;
            for t in [0.05f32, 0.2, 0.5] {
                let d = (s.sample(3.0, -4.0, 8.0, t + h).0 - s.sample(3.0, -4.0, 8.0, t - h).0) / (2.0 * h);
                assert!((d - s.sample(3.0, -4.0, 8.0, t).1).abs() < 0.05, "zeta {z} t {t}");
            }
        }
    }

    #[test]
    fn interrupting_does_not_jump() {
        let t0 = Instant::now();
        let mut a = Animated::new(0.0);
        a.go(t0, 100.0, Some(Spring::new(15.0, 0.75)));
        let mid = t0 + Duration::from_millis(90);
        let (x, v) = a.at(mid);
        a.go(mid, 20.0, Some(Spring::new(19.0, 1.0)));
        let (x2, v2) = a.at(mid);
        assert!((x - x2).abs() < 1e-3 && (v - v2).abs() < 1e-2 && v > 0.0);
    }

    #[test]
    fn reduced_motion_is_instant() {
        let m = Motion { reduced: true, ..Default::default() };
        assert!(m.panel().is_none() && m.content_in().is_zero());
        let mut a = Animated::new(0.0);
        a.go(Instant::now(), 5.0, m.panel());
        assert_eq!(a.value(Instant::now()), 5.0);
    }

    #[test]
    fn what_shows_a_value_grows_from_top_to_bottom_and_soon() {
        let m = Motion::default();
        let (on, first) = m.rise(0.0);
        assert!(first < m.rise(1.0).1 && m.rise(1.0) == m.rise(7.0));
        assert!(on.unwrap().settle(0.02) < 0.45);
        assert_eq!(Motion { reduced: true, ..m }.rise(1.0), (None, Duration::ZERO));
    }

    #[test]
    fn the_wave_starts_at_the_pointer() {
        let m = Motion::default();
        assert!(m.wave(0.0).is_zero() && m.wave(-5.0).is_zero());
        assert!(m.wave(100.0) < m.wave(300.0) && m.wave(1e6) <= Duration::from_millis(121));
        assert!(m.emerge(1.0).unwrap().overshoot() > m.emerge(0.0).unwrap().overshoot());
    }

    #[test]
    fn calm_never_overshoots() {
        let m = Motion { style: Style::Calm, ..Default::default() };
        assert_eq!(m.panel().unwrap().overshoot(), 0.0);
        assert_eq!(m.emerge(1.0).unwrap().overshoot(), 0.0);
        assert!(m.hop().is_zero());
    }
}
