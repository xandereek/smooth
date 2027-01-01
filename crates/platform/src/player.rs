//! Changing the volume in a player itself. Spotify brings a program for that, `spotify_cli.exe`, which talks to the one that runs and
//! needs no sign-in of its own. No other player has such a thing, and the media controls of Windows know no volume.
use crate::ask::{talk, Next};
use crate::image::Pixels;
use smooth_core::loudness::{self, heard, here, Here};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Each call takes a third of a second. So often a slider that is dragged is passed on, and so many of them are on their way at once.
const EVERY: Duration = Duration::from_millis(150);
const AT_ONCE: usize = 2;

#[derive(Clone, Copy, Debug)]
pub enum Ask {
    Volume,
    Set(f32),
}

/// The program to ask, if this is a player that has one.
pub fn helper(exe: &str) -> Option<PathBuf> {
    let p = Path::new(exe);
    let named = p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("Spotify.exe"));
    named.then(|| p.with_file_name("spotify_cli.exe")).filter(|p| p.is_file())
}

fn run(cli: &Path, args: &[&str]) -> Option<String> {
    let mut out = String::new();
    let dir = cli.parent()?;
    let said = talk(cli, args, dir, Duration::from_secs(3), None, |l| {
        out.push_str(l);
        Next::Listen
    });
    said.ok().filter(|fine| *fine).map(|_| out)
}
fn look(cli: &Path) -> Option<Here> {
    here(&run(cli, &["devices", "--format", "json"])?)
}

/// The song a player has next, as far as it tells: title, artist and cover. Takes a second.
pub fn after(exe: &str) -> Option<(String, String, Option<Arc<Pixels>>)> {
    let cli = helper(exe)?;
    let (uri, title, artist) = loudness::after(&run(&cli, &["queue", "--format", "json"])?)?;
    let picture = || crate::image::decode(&crate::web::fetch(&loudness::cover(&run(&cli, &["lookup", &uri, "--format", "json"])?)?, 4 << 20, |_| ()).ok()?, 300).ok();
    Some((title, artist, picture().map(Arc::new)))
}

/// Runs until the sender is dropped, and sleeps while nobody asks. `tell` hears how loud the player is, or `None` if that is not for us to
/// change, and what it had been told before.
pub fn start(cli: PathBuf, tell: impl Fn(Option<f32>, Option<f32>) + Send + 'static) -> Sender<Ask> {
    let (tx, rx) = channel();
    crate::util::thread("player", move || {
        let mut me: Option<Here> = None;
        while let Ok(first) = rx.recv() {
            let (mut want, mut asked, mut under_way, mut mixed) = (None, None, vec![], false);
            let mut said = Instant::now() - EVERY;
            let mut next = Some(first);
            loop {
                // Only where the slider is now counts. What it was in between is never said, or the player would go over all of it again.
                for a in next.take().into_iter().chain(rx.try_iter()) {
                    if let Ask::Set(x) = a {
                        want = Some(x);
                    }
                }
                under_way.retain(|t: &JoinHandle<()>| !t.is_finished());
                if let Some(x) = want.take_if(|_| under_way.len() < AT_ONCE && said.elapsed() >= EVERY) {
                    (asked, said, mixed) = (Some(x), Instant::now(), !under_way.is_empty());
                    me = me.or_else(|| look(&cli));
                    // It changes what plays, and `me` is only there while that is this computer. Its other command, `devices volume`
                    // with a name, takes 0.3 for 0.3 percent, whatever its help says (1.3.14).
                    if me.is_some() {
                        let cli = cli.clone();
                        under_way.push(std::thread::spawn(move || drop(run(&cli, &["volume", &format!("{x:.3}")]))));
                    }
                }
                if want.is_none() && under_way.is_empty() {
                    break;
                }
                next = rx.recv_timeout(Duration::from_millis(10)).ok();
            }
            // The last two may have arrived in the wrong order.
            if let Some(x) = asked.filter(|_| mixed) {
                run(&cli, &["volume", &format!("{x:.3}")]);
            }
            me = look(&cli);
            if let Some(x) = asked {
                if me.as_ref().is_some_and(|h| !heard(h.volume, x)) {
                    std::thread::sleep(Duration::from_millis(300));
                    me = look(&cli).filter(|h| heard(h.volume, x));
                }
            }
            tell(me.as_ref().map(|h| h.volume), asked);
        }
    });
    tx
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_player_with_a_helper_beside_it() {
        let dir = std::env::temp_dir().join(format!("smooth-player-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = |n: &str| dir.join(n).to_string_lossy().into_owned();
        assert_eq!(helper(&exe("Spotify.exe")), None);
        std::fs::write(dir.join("spotify_cli.exe"), "").unwrap();
        assert_eq!(helper(&exe("spotify.exe")), Some(dir.join("spotify_cli.exe")));
        assert!(helper(&exe("chrome.exe")).is_none() && helper("").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn it_is_told_and_then_asked() {
        let dir = std::env::temp_dir().join(format!("smooth-player-asked-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // Speaks like that of Spotify, and keeps the volume in a file.
        let cli = dir.join("cli.cmd");
        let says = r#"{"devices":[{"name":"My PC","is_self":true,"is_active":true,"volume":%V:~2,2%}]}"#;
        std::fs::write(&cli, format!("@echo off\r\nif \"%1\"==\"volume\" (echo %2>\"%~dp0v\"& exit /b)\r\nset /p V=<\"%~dp0v\"\r\necho {says}\r\n")).unwrap();
        std::fs::write(dir.join("v"), "0.730").unwrap();
        let (tx, rx) = channel();
        let ask = start(cli, move |volume, asked| tx.send((volume, asked)).unwrap());
        let next = || rx.recv_timeout(Duration::from_secs(20)).unwrap();
        ask.send(Ask::Volume).unwrap();
        assert_eq!(next(), (Some(0.73), None));
        [0.2, 0.4, 0.6].iter().for_each(|x| ask.send(Ask::Set(*x)).unwrap());
        // However many answers there are, the last one is about the last thing it was told.
        let last = std::iter::repeat_with(next).find(|a| a.1 == Some(0.6)).unwrap();
        assert_eq!(last.0, Some(0.6));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
