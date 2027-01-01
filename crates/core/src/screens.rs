//! Which screen is which, and what is to be done when one comes or goes.
use crate::config::{Bar, OnScreen};
use std::collections::BTreeMap;

/// A screen as Windows tells of it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plugged {
    /// Names the device and the socket it is plugged into.
    pub path: String,
    /// What the screen says it is: its make and number. Empty when it says nothing.
    pub edid: String,
}

/// What a screen says about itself (EDID), as far as it is about this one screen and not about what it can do: the make, the model,
/// the number and when it was built, and the number once more in words, which more of them fill in.
pub fn identity(edid: &[u8]) -> String {
    let Some(head) = edid.get(8..18) else { return String::new() };
    let hex: String = head.iter().map(|b| format!("{b:02x}")).collect();
    // Four descriptions of 18 bytes each. 0xFF is the one with the number.
    let number = (54..126).step_by(18).filter_map(|at| edid.get(at..at + 18)).find(|d| d[..4] == [0, 0, 0, 0xFF]);
    let words: String = number.into_iter().flat_map(|d| &d[5..]).take_while(|b| **b != b'\n').map(|b| *b as char).filter(|c| c.is_ascii_alphanumeric()).collect();
    if words.is_empty() {
        hex
    } else {
        format!("{hex}-{words}")
    }
}

/// The name under which the settings know each of these screens. The path stays the same over a restart, but not at another socket or
/// dock, and a laptop can have two for its own screen. Then the screen itself says who it is, unless two say the same.
pub fn recognise(now: &[Plugged], known: &BTreeMap<String, OnScreen>) -> Vec<String> {
    let there = |path: &str| now.iter().any(|p| p.path == path);
    let name = |p: &Plugged| {
        let alone = !p.edid.is_empty() && now.iter().filter(|o| o.edid == p.edid && !known.contains_key(&o.path)).count() == 1;
        let mut same = known.iter().filter(|(path, s)| s.edid == p.edid && !there(path)).map(|k| k.0);
        let other = same.next().filter(|_| alone && !known.contains_key(&p.path) && same.next().is_none());
        other.unwrap_or(&p.path).clone()
    };
    now.iter().map(name).collect()
}

/// What to do about the bars when Windows says that something about the screens has changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// They are as they should be.
    None,
    /// For a moment there is no screen at all, while the lid closes or a dock lets go. The next look will tell.
    Wait,
    /// Each screen gets its bar anew.
    Build,
}
/// `bars`: the screens that have a bar. `now`: those that should have one.
pub fn change<T: PartialEq>(bars: &[T], now: &[T]) -> Change {
    match () {
        _ if now.is_empty() => Change::Wait,
        _ if bars == now => Change::None,
        _ => Change::Build,
    }
}

impl Bar {
    /// Write down what the screens say they are, next to what was chosen for them. Says whether that was news.
    pub fn note_screens(&mut self, now: &[Plugged], names: &[String]) -> bool {
        let mut news = false;
        for (p, name) in now.iter().zip(names) {
            if let Some(s) = self.screens.get_mut(name).filter(|s| !p.edid.is_empty() && s.edid != p.edid) {
                s.edid = p.edid.clone();
                news = true;
            }
        }
        news
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{AppsOn, Config, Hide, Island, Others, Zone};

    const LID: (&str, &str) = ("lid-a", "SDC");
    const DESK: (&str, &str) = ("dp-1", "AUS-77");
    const TV: (&str, &str) = ("hdmi", "GSM");

    /// A computer with a bar on its screens, the main one first.
    struct Desk {
        bar: Bar,
        bars: Vec<(String, bool)>,
        built: u32,
    }
    impl Desk {
        fn new(others: Others) -> Desk {
            let mut bar = Config::default().bar;
            bar.others = others;
            bar.put(Island::Cpu, Some(Zone::Left));
            Desk { bar, bars: vec![], built: 0 }
        }
        /// These are on now. Says what each bar shows: a letter for each island, and how it hides.
        fn plug(&mut self, screens: &[(&str, &str)]) -> Vec<String> {
            let now: Vec<_> = screens.iter().map(|(p, e)| Plugged { path: p.to_string(), edid: e.to_string() }).collect();
            let names = recognise(&now, &self.bar.screens);
            self.bar.note_screens(&now, &names);
            let on = self.bar.bars(&names.iter().map(|n| n.as_str()).collect::<Vec<_>>());
            let want: Vec<_> = on.iter().enumerate().map(|(n, i)| (names[*i].clone(), n == 0)).collect();
            match change(&self.bars, &want) {
                Change::Build => (self.bars, self.built) = (want, self.built + 1),
                Change::Wait | Change::None => {}
            }
            self.bars.iter().map(|(name, main)| self.says(name, *main)).collect()
        }
        fn says(&self, name: &str, main: bool) -> String {
            let islands: String = self.bar.islands_on(name, main).map(|i| &format!("{i:?}")[..1] == "S").map(|clock| if clock { 'S' } else { '.' }).collect();
            let all: String = self.bar.islands_on(name, main).map(|i| format!("{i:?}").remove(0)).collect();
            debug_assert_eq!(all.len(), islands.len());
            format!("{all} {:?}", self.bar.hide_on(name)).to_lowercase()
        }
    }

    #[test]
    fn a_second_screen_adds_what_is_its_own() {
        let mut d = Desk::new(Others::Extend);
        assert_eq!(d.plug(&[LID]), ["pcas covered"]);
        assert_eq!(d.plug(&[DESK, LID]), ["pcas covered", "pas covered"], "apps and the clock, and a pill for what is new");
        assert_eq!(d.bar.whose_apps(), AppsOn::Own);
        d.bar.others = Others::Same;
        assert_eq!(d.plug(&[DESK, LID]), ["pcas covered", "pcas covered"]);
        assert_eq!(d.bar.whose_apps(), AppsOn::Everywhere);
    }
    #[test]
    fn closing_the_lid_and_opening_it_changes_no_arrangement() {
        let mut d = Desk::new(Others::Own);
        d.plug(&[DESK, LID]);
        d.bar.rows_mut("lid-a", false).put(Island::Status, None);
        d.bar.on_screen("lid-a", |s| s.hide = Some(Hide::Always));
        let both = ["pcas covered", "pca always"];
        assert_eq!(d.plug(&[DESK, LID]), both);
        assert_eq!(d.plug(&[DESK]), ["pcas covered"]);
        assert_eq!(d.plug(&[DESK, LID]), both);
        // Without the desk the laptop has the main bar, and hides it as it was told.
        assert_eq!(d.plug(&[LID]), ["pcas always"]);
        assert_eq!(d.plug(&[DESK, LID]), both);
        // Windows makes the other one the main screen.
        assert_eq!(d.plug(&[LID, DESK]), ["pcas always", "pcas covered"]);
        assert_eq!(d.plug(&[DESK, LID]), both);
    }
    #[test]
    fn while_no_screen_is_on_everything_stays() {
        let mut d = Desk::new(Others::Extend);
        let both = d.plug(&[DESK, LID]);
        let built = d.built;
        assert_eq!(d.plug(&[]), both);
        assert_eq!((d.plug(&[DESK, LID]), d.built), (both, built), "as after sleep");
    }
    #[test]
    fn a_screen_is_known_at_another_socket() {
        let mut d = Desk::new(Others::Own);
        d.plug(&[LID, DESK]);
        d.bar.on_screen("dp-1", |s| s.hide = Some(Hide::Never));
        d.bar.rows_mut("dp-1", false).put(Island::Cpu, None);
        let both = ["pcas covered", "pas never"];
        assert_eq!(d.plug(&[LID, DESK]), both);
        // Through a dock, and the laptop counts its own screen anew.
        assert_eq!(d.plug(&[("lid-b", "SDC"), ("dock-3", "AUS-77")]), both);
        assert_eq!(d.plug(&[LID, TV]), ["pcas covered", "pcas covered"], "another one at the same desk");
        // What is changed there is about the same screen.
        d.plug(&[LID, ("dock-3", "AUS-77")]);
        d.bar.on_screen("dp-1", |s| s.hide = Some(Hide::Always));
        assert_eq!(d.plug(&[LID, DESK])[1], "pas always");
        assert_eq!(d.bar.screens.len(), 1);
    }
    #[test]
    fn two_that_say_the_same_are_told_apart_by_their_sockets() {
        let mut d = Desk::new(Others::Extend);
        let (a, b) = (("dp-1", "DEL"), ("dp-2", "DEL"));
        d.plug(&[LID, a, b]);
        d.bar.on_screen("dp-2", |s| s.hide = Some(Hide::Always));
        assert_eq!(d.plug(&[LID, a, b]), ["pcas covered", "pas covered", "pas always"]);
        // Nobody can say which of them is at which socket now.
        assert_eq!(d.plug(&[LID, ("dock-1", "DEL"), ("dock-2", "DEL")]), ["pcas covered", "pas covered", "pas covered"]);
        assert_eq!(d.plug(&[LID, a, b])[2], "pas always");
        // Those that say nothing have only their path.
        assert_eq!(recognise(&[Plugged { path: "new".into(), ..Default::default() }], &BTreeMap::from([("old".into(), OnScreen::default())])), ["new"]);
    }
    #[test]
    fn a_screen_without_a_bar_stays_so() {
        let mut d = Desk::new(Others::Extend);
        d.plug(&[DESK, LID]);
        d.bar.toggle_screen("lid-a", &["dp-1", "lid-a"]);
        assert_eq!(d.plug(&[DESK, LID]).len(), 1);
        assert_eq!(d.plug(&[LID]), ["pcas covered"], "the only one there is has one");
        assert_eq!(d.plug(&[DESK, LID]).len(), 1);
    }
    #[test]
    fn a_screen_says_who_it_is() {
        let mut e = vec![0u8; 128];
        e[8..18].copy_from_slice(&[0x06, 0xb3, 0x4d, 0x27, 1, 1, 1, 1, 0x2d, 0x23]);
        assert_eq!(identity(&e), "06b34d27010101012d23");
        e[72..90].copy_from_slice(b"\0\0\0\xff\0R5LM 012345\n ");
        assert_eq!(identity(&e), "06b34d27010101012d23-R5LM012345");
        assert_eq!((identity(&[]), identity(&e[..60])), (String::new(), "06b34d27010101012d23".into()));
    }
}
