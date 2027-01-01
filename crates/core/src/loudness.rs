//! The volume a player keeps for itself, as Spotify does, instead of the one Windows has for its programs. Whoever plays may be asked
//! about it, which takes a third of a second, so what it said last is kept.
use serde_json::Value;
use std::time::{Duration, Instant};

/// After that long somebody may have turned it elsewhere.
const FRESH: Duration = Duration::from_secs(10);
/// And so soon while it is in front, and while somebody holds the mouse there.
const AGAIN: Duration = Duration::from_millis(1500);
const HELD: Duration = Duration::from_millis(50);

/// From above this it does not get silent at once, but this quiet.
const SUDDEN: f32 = 0.15;
const HARDLY: f32 = 0.02;

/// This computer as one of the devices Spotify plays on.
#[derive(Clone, Debug, PartialEq)]
pub struct Here {
    pub name: String,
    pub volume: f32,
}
/// Find it in what `spotify_cli devices --format json` says. `None` if the music plays on another device, which is not ours to
/// make louder, if that cannot be done, or if the name would mean another one too.
pub fn here(answer: &str) -> Option<Here> {
    let v: Value = serde_json::from_str(answer).ok()?;
    let all = v["devices"].as_array()?;
    let me = all.iter().find(|d| d["is_self"] == true)?;
    let name = me["name"].as_str().filter(|n| !n.is_empty() && !n.starts_with('-'))?;
    let fits = me["is_active"] == true && me["capabilities"]["disable_volume"] != true && all.iter().filter(|d| d["name"] == name).count() == 1;
    let volume = me["volume"].as_f64()? as f32 / 100.0;
    fits.then(|| Here { name: name.into(), volume })
}
/// The song that comes next in what `spotify_cli queue --format json` says: what it is known by, its title and its artist.
pub fn after(answer: &str) -> Option<(String, String, String)> {
    let v: Value = serde_json::from_str(answer).ok()?;
    let next = v["next_tracks"].as_array()?.first()?;
    let text = |k: &str| next[k].as_str().map(String::from);
    Some((text("uri").filter(|u| u.starts_with("spotify:"))?, text("name").filter(|n| !n.is_empty())?, text("artist").unwrap_or_default()))
}
/// Where its cover is, in what `spotify_cli lookup --format json` says.
pub fn cover(answer: &str) -> Option<String> {
    let at = answer.find("\"image_url\"")?;
    let url = answer[at..].split('"').nth(3)?.replace("\\/", "/");
    url.starts_with("https://").then_some(url)
}
/// Whether it is as loud as it was told to be. It has 64 steps, and says it in whole hundredths.
pub fn heard(volume: f32, asked: f32) -> bool {
    (volume - asked).abs() < 0.03
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Turn {
    To(f32),
    /// By hundredths.
    By(i32),
}
#[derive(Debug, PartialEq)]
pub enum Do {
    /// First ask how loud it is. The turn is kept until then.
    Ask,
    Set(f32),
    /// It plays elsewhere, or does not say. That of Windows would be another volume than the one it shows, so that stays as it is.
    Nothing,
}
#[derive(Debug, PartialEq)]
pub enum Then {
    Nothing,
    /// The player does it by itself now, so Windows is to leave it as loud as it is.
    Full,
    Again(Turn),
}

/// What is known about the volume of one player.
#[derive(Debug, Default)]
pub struct Own {
    volume: Option<f32>,
    /// When it was asked last. `None`: it has to be asked anew.
    known: Option<Instant>,
    asking: bool,
    /// What it was told last, until it answers.
    told: Option<f32>,
    waits: Option<Turn>,
    playing: bool,
}
impl Own {
    pub fn volume(&self) -> Option<f32> {
        self.volume
    }
    /// Somebody looks at the volume from now on.
    pub fn look(&mut self, now: Instant) {
        self.known = self.known.filter(|_| self.fresh(now));
    }
    fn fresh(&self, now: Instant) -> bool {
        self.known.is_some_and(|t| now.saturating_duration_since(t) < FRESH)
    }
    /// It is shown while somebody looks. `true` when it should be asked: once, when it begins to play, maybe on another device, and again
    /// and again while the player is in `front`, as only there somebody can turn it.
    pub fn seen(&mut self, playing: bool, front: bool, held: bool, now: Instant) -> bool {
        let begins = playing && !std::mem::replace(&mut self.playing, playing);
        let old = front && self.known.is_none_or(|t| now.saturating_duration_since(t) > if held { HELD } else { AGAIN });
        let ask = (self.known.is_none() || begins || old) && !self.asking && self.told.is_none();
        self.asking |= ask;
        ask
    }
    pub fn turn(&mut self, t: Turn, now: Instant) -> Do {
        let to = match (t, self.volume) {
            (Turn::To(x), Some(_)) => Some(x),
            // From where it is, so that has to be right.
            (Turn::By(n), Some(v)) if self.told.is_some() || self.fresh(now) => Some(((v * 100.0).round() + n as f32) / 100.0),
            _ => None,
        };
        // Nobody goes from loud to silent in one step: that would be a mistake somewhere, and is heard as one. The next step may.
        let least = if self.volume.is_some_and(|v| v > SUDDEN) { HARDLY } else { 0.0 };
        if let Some(x) = to.map(|x| x.clamp(least, 1.0)) {
            (self.volume, self.told, self.waits) = (Some(x), Some(x), None);
            return Do::Set(x);
        }
        if self.volume.is_none() && self.fresh(now) {
            return Do::Nothing;
        }
        self.waits = Some(match (self.waits, t) {
            (Some(Turn::By(a)), Turn::By(b)) => Turn::By(a + b),
            (Some(Turn::To(a)), Turn::By(b)) => Turn::To(a + b as f32 / 100.0),
            _ => t,
        });
        self.asking = true;
        Do::Ask
    }
    /// The player has answered. `asked`: what it had been told before, if anything.
    pub fn answer(&mut self, volume: Option<f32>, asked: Option<f32>, now: Instant) -> Then {
        self.asking = false;
        if self.told.is_some() && self.told != asked {
            // It has been told something else since, and will answer to that.
            return Then::Nothing;
        }
        (self.volume, self.known, self.told) = (volume, Some(now), None);
        match (self.waits.take(), asked, volume) {
            (Some(t), ..) => Then::Again(t),
            (None, Some(x), None) => Then::Again(Turn::To(x)),
            (None, Some(_), Some(_)) => Then::Full,
            _ => Then::Nothing,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(name: &str, me: bool, active: bool, fixed: bool) -> String {
        format!(r#"{{"device_id":"x","name":"{name}","volume":72,"is_active":{active},"is_self":{me},"capabilities":{{"disable_volume":{fixed},"volume_steps":64}}}}"#)
    }
    fn answer(devices: &[String]) -> String {
        format!(r#"{{"active_device_id":"x","devices":[{}]}}"#, devices.join(","))
    }
    #[test]
    fn only_the_player_on_this_computer() {
        let phone = |active| device("Phone", false, active, true);
        let pc = |active, fixed| device("PC", true, active, fixed);
        assert_eq!(here(&answer(&[phone(false), pc(true, false)])), Some(Here { name: "PC".into(), volume: 0.72 }));
        assert_eq!(here(&answer(&[phone(true), pc(false, false)])), None, "the phone plays");
        assert_eq!(here(&answer(&[pc(true, true)])), None);
        assert_eq!(here(&answer(&[pc(true, false), device("PC", false, false, false)])), None, "which of the two?");
        assert_eq!(here(&answer(&[device("--help", true, true, false)])), None);
        for bad in ["", "Spotify desktop client is not running", "{}", r#"{"devices":[1,{"is_self":true}]}"#] {
            assert_eq!(here(bad), None);
        }
        assert!(heard(0.72, 0.73) && !heard(0.72, 0.6));
    }
    #[test]
    fn the_song_that_comes_next() {
        let said = r#"{"currently_playing":{"name":"Now"},"next_tracks":[{"uri":"spotify:track:1","name":"Slow Train","artist":"Northbound"},{"uri":"x","name":"y"}]}"#;
        assert_eq!(after(said), Some(("spotify:track:1".into(), "Slow Train".into(), "Northbound".into())));
        for bad in ["", "{}", r#"{"next_tracks":[]}"#, r#"{"next_tracks":[{"uri":"--help","name":"x"}]}"#] {
            assert_eq!(after(bad), None);
        }
        assert_eq!(cover(r#"{"tracks":[{"image_url": "https:\/\/i.scdn.co\/image\/ab"}]}"#).as_deref(), Some("https://i.scdn.co/image/ab"));
        assert_eq!(cover(r#"{"image_url":"file:///c:/x"}"#), None);
    }
    #[test]
    fn a_player_with_its_own_volume() {
        let (mut o, t) = (Own::default(), Instant::now());
        assert!(o.seen(true, false, false, t) && !o.seen(true, false, false, t), "asked once");
        assert_eq!(o.answer(Some(0.73), None, t), Then::Nothing);
        assert!(!o.seen(true, false, false, t));
        assert_eq!((o.turn(Turn::To(0.5), t), o.volume()), (Do::Set(0.5), Some(0.5)));
        assert_eq!(o.turn(Turn::By(4), t), Do::Set(0.54), "on top of what it was told");
        assert_eq!((o.answer(Some(0.5), Some(0.5), t), o.volume()), (Then::Nothing, Some(0.54)), "too late");
        assert_eq!((o.answer(Some(0.53), Some(0.54), t), o.volume()), (Then::Full, Some(0.53)));
        assert!(!o.seen(true, true, false, t) && o.seen(true, true, false, t + FRESH / 2), "what is turned in the player is turned here");
        o.answer(Some(0.53), None, t);
        let mut loud = Own::default();
        loud.answer(Some(0.8), None, t);
        assert_eq!([0.0, 0.0].map(|x| loud.turn(Turn::To(x), t)), [Do::Set(HARDLY), Do::Set(0.0)], "never silent at once");
        let later = t + FRESH;
        assert_eq!(o.turn(Turn::By(2), later), Do::Ask, "somebody may have turned it in the player");
        assert_eq!(o.turn(Turn::By(2), later), Do::Ask);
        assert_eq!(o.answer(Some(0.2), None, later), Then::Again(Turn::By(4)));
        assert_eq!(o.turn(Turn::By(4), later), Do::Set(0.24));
        assert_eq!(o.answer(Some(0.24), Some(0.24), later), Then::Full);
        assert_eq!((o.turn(Turn::By(2), later + FRESH), o.turn(Turn::To(0.6), later + FRESH)), (Do::Ask, Do::Set(0.6)), "that says it all");
        assert_eq!(o.answer(Some(0.6), Some(0.6), later + FRESH), Then::Full);
    }
    #[test]
    fn nothing_is_turned_where_the_player_does_not_say() {
        let (mut o, t) = (Own::default(), Instant::now());
        assert_eq!(o.turn(Turn::To(0.4), t), Do::Ask);
        assert_eq!(o.answer(None, None, t), Then::Again(Turn::To(0.4)));
        assert_eq!((o.turn(Turn::To(0.4), t), o.volume()), (Do::Nothing, None));
        // It said yes at first, but nothing came of it.
        o.answer(Some(0.7), None, t);
        assert_eq!(o.turn(Turn::To(0.3), t), Do::Set(0.3));
        assert_eq!(o.answer(None, Some(0.3), t), Then::Again(Turn::To(0.3)));
        assert_eq!(o.turn(Turn::To(0.3), t), Do::Nothing);
        // Asked again when somebody looks later, or when the music comes back to this computer.
        o.look(t + FRESH);
        assert!(o.seen(false, false, false, t));
        o.answer(None, None, t + FRESH);
        assert!(!o.seen(false, false, false, t) && o.seen(true, false, false, t));
    }
}
