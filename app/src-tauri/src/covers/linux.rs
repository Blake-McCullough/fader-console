//! Song covers on Linux: every MPRIS player on the session bus (`org.mpris.MediaPlayer2.*`).
//!
//! Each player is matched to app keys by [`super::mpris_keys`] (its `DesktopEntry`, the program
//! owning its bus name, its bus name), and its cover is `Metadata["mpris:artUrl"]`: a `file://`
//! address is read, an `http(s)://` one downloaded (time limits, at most [`super::MAX_BYTES`]).
//! The watcher wakes on `NameOwnerChanged` (players coming and going) and `PropertiesChanged`
//! (new track, play / pause / stop); it never polls the players.

use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dbus::arg::{prop_cast, PropMap};
use dbus::blocking::stdintf::org_freedesktop_dbus::Properties;
use dbus::blocking::Connection;
use dbus::message::MatchRule;

#[cfg(test)]
use super::covers_by_key;
use super::{mpris_keys, Cover, CoverCache, Playback, PlayerCover, Publisher};

pub const ROOT_IFACE: &str = "org.mpris.MediaPlayer2";
pub const PLAYER_IFACE: &str = "org.mpris.MediaPlayer2.Player";
pub const PATH: &str = "/org/mpris/MediaPlayer2";
const CALL_TIMEOUT: Duration = Duration::from_millis(1500);
/// Without a session bus, look again this often.
const RETRY: Duration = Duration::from_secs(30);
/// A download that failed isn't tried again for this long.
const DOWNLOAD_RETRY: Duration = Duration::from_secs(60);

/// One MPRIS player.
#[derive(Debug, Clone)]
struct Player {
    /// Its unique bus name (`:1.42`): signals come from it.
    owner: String,
    keys: Vec<String>,
    playback: Playback,
    art_url: Option<String>,
    title: String,
    artist: String,
}

enum Change {
    /// A player's name got a new owner ("" = it went away).
    Owner(String, String),
    /// A player's properties changed (its unique name).
    Props(String),
}

/// Runs the watcher until the engine is gone.
pub fn run(mut publisher: Publisher) {
    let mut said = String::new();
    loop {
        match watch(&mut publisher) {
            Ok(()) => return,
            Err(e) => {
                if e != said {
                    log::info!("song covers: {e}; trying again every {}s", RETRY.as_secs());
                    said = e;
                }
                // the players we knew are gone with the bus
                if !publisher.publish_players(&[]) {
                    return;
                }
                std::thread::sleep(RETRY);
            }
        }
    }
}

/// For `--diagnose`.
pub fn availability() -> Result<String, String> {
    let conn = Connection::new_session().map_err(|e| format!("no D-Bus session bus: {e}"))?;
    let players = player_names(&conn)?;
    Ok(format!("MPRIS, {} player(s) running", players.len()))
}

fn player_names(conn: &Connection) -> Result<Vec<String>, String> {
    let bus = conn.with_proxy(
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        CALL_TIMEOUT,
    );
    let (names,): (Vec<String>,) = bus
        .method_call("org.freedesktop.DBus", "ListNames", ())
        .map_err(|e| e.to_string())?;
    Ok(names
        .into_iter()
        .filter(|n| n.starts_with(super::MPRIS_PREFIX))
        .collect())
}

/// Watches the players on one connection to the bus. Ok when the engine is gone, Err when
/// the bus is.
fn watch(publisher: &mut Publisher) -> Result<(), String> {
    let conn = Connection::new_session().map_err(|e| format!("no D-Bus session bus: {e}"))?;
    let changes: Arc<Mutex<Vec<Change>>> = Arc::default();
    let queue = changes.clone();
    conn.add_match(
        MatchRule::new_signal("org.freedesktop.DBus", "NameOwnerChanged")
            .with_sender("org.freedesktop.DBus"),
        move |(name, _old, new): (String, String, String), _, _| {
            if name.starts_with(super::MPRIS_PREFIX) {
                queue.lock().unwrap().push(Change::Owner(name, new));
            }
            true
        },
    )
    .map_err(|e| e.to_string())?;
    let queue = changes.clone();
    conn.add_match(
        MatchRule::new_signal("org.freedesktop.DBus.Properties", "PropertiesChanged")
            .with_path(PATH),
        move |(), _, msg| {
            if let Some(sender) = msg.sender() {
                queue
                    .lock()
                    .unwrap()
                    .push(Change::Props(sender.to_string()));
            }
            true
        },
    )
    .map_err(|e| e.to_string())?;
    log::debug!("song covers: watching MPRIS players");

    let mut w = Watcher::default();
    for name in player_names(&conn)? {
        w.load(&conn, &name);
    }
    if !publisher.publish_players(&w.covers()) {
        return Ok(());
    }
    loop {
        conn.process(Duration::from_secs(5))
            .map_err(|e| format!("lost the D-Bus session bus: {e}"))?;
        let pending: Vec<Change> = std::mem::take(&mut *changes.lock().unwrap());
        for change in pending {
            match change {
                Change::Owner(name, new) if new.is_empty() => {
                    w.players.remove(&name);
                }
                Change::Owner(name, _) => w.load(&conn, &name),
                Change::Props(owner) => {
                    let names: Vec<String> = w
                        .players
                        .iter()
                        .filter(|(_, p)| p.owner == owner)
                        .map(|(n, _)| n.clone())
                        .collect();
                    for name in names {
                        w.refresh(&conn, &name);
                    }
                }
            }
        }
        if !publisher.publish_players(&w.covers()) {
            return Ok(());
        }
    }
}

#[derive(Default)]
struct Watcher {
    players: BTreeMap<String, Player>,
    cache: CoverCache,
    failed: HashMap<String, Instant>,
    http: Option<reqwest::blocking::Client>,
}

impl Watcher {
    /// A player appeared (or changed owner): who it is, then what it plays.
    fn load(&mut self, conn: &Connection, name: &str) {
        let bus = conn.with_proxy(
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            CALL_TIMEOUT,
        );
        let owner: Result<(String,), _> =
            bus.method_call("org.freedesktop.DBus", "GetNameOwner", (name,));
        let Ok((owner,)) = owner else {
            self.players.remove(name);
            return;
        };
        let pid: Option<u32> = bus
            .method_call(
                "org.freedesktop.DBus",
                "GetConnectionUnixProcessID",
                (name,),
            )
            .ok()
            .map(|(pid,): (u32,)| pid);
        let exe = pid.and_then(|pid| std::fs::read_link(format!("/proc/{pid}/exe")).ok());
        let exe = exe.map(|p| p.to_string_lossy().into_owned());
        let desktop: Option<String> = conn
            .with_proxy(name, PATH, CALL_TIMEOUT)
            .get(ROOT_IFACE, "DesktopEntry")
            .ok()
            .filter(|d: &String| !d.trim().is_empty());
        let keys = mpris_keys(name, desktop.as_deref(), exe.as_deref());
        log::debug!("song covers: player {name} ({owner}) is {keys:?}");
        self.players.insert(
            name.to_string(),
            Player {
                owner,
                keys,
                playback: Playback::Other,
                art_url: None,
                title: String::new(),
                artist: String::new(),
            },
        );
        self.refresh(conn, name);
    }

    /// Reads what a player plays now.
    fn refresh(&mut self, conn: &Connection, name: &str) {
        let proxy = conn.with_proxy(name, PATH, CALL_TIMEOUT);
        let status: String = proxy
            .get(PLAYER_IFACE, "PlaybackStatus")
            .unwrap_or_default();
        let metadata: Option<PropMap> = proxy.get(PLAYER_IFACE, "Metadata").ok();
        let art = metadata
            .as_ref()
            .and_then(|m| prop_cast::<String>(m, "mpris:artUrl").cloned())
            .filter(|u| !u.trim().is_empty());
        let title = metadata
            .as_ref()
            .and_then(|m| prop_cast::<String>(m, "xesam:title").cloned())
            .unwrap_or_default();
        let artist = metadata
            .as_ref()
            .and_then(|m| prop_cast::<Vec<String>>(m, "xesam:artist").cloned())
            .map(|a| a.join(", "))
            .unwrap_or_default();
        if let Some(p) = self.players.get_mut(name) {
            p.playback = playback(&status);
            p.art_url = art;
            p.title = title;
            p.artist = artist;
        }
    }

    /// Every player now, with its cover.
    fn covers(&mut self) -> Vec<PlayerCover> {
        let wanted: Vec<Player> = self.players.values().cloned().collect();
        wanted
            .into_iter()
            .map(|p| PlayerCover {
                cover: match (&p.playback, &p.art_url) {
                    (Playback::Other, _) | (_, None) => None,
                    (_, Some(url)) => self.cover(url),
                },
                keys: p.keys,
                playback: p.playback,
                title: p.title,
                artist: p.artist,
                current: false,
            })
            .collect()
    }

    /// The cover at an address, read or downloaded once.
    fn cover(&mut self, url: &str) -> Option<Cover> {
        if let Some(path) = file_path(url) {
            // the same file may be rewritten with another picture: its size and time count too
            let meta = std::fs::metadata(&path).ok()?;
            let stamp = format!(
                "{url}|{}|{:?}",
                meta.len(),
                meta.modified()
                    .ok()
                    .map(|t| t.duration_since(std::time::UNIX_EPOCH))
            );
            return self.cache.get_or(&stamp, || read_file(&path));
        }
        if url.starts_with("http://") || url.starts_with("https://") {
            if self
                .failed
                .get(url)
                .is_some_and(|t| t.elapsed() < DOWNLOAD_RETRY)
            {
                return None;
            }
            let http = self.http.get_or_insert_with(http_client).clone();
            let cover = self.cache.get_or(url, || download(&http, url));
            if cover.is_none() {
                self.cache.forget(url);
                self.failed.insert(url.to_string(), Instant::now());
            }
            return cover;
        }
        log::debug!("song cover address not supported: {url}");
        None
    }
}

/// MPRIS `PlaybackStatus` -> [`Playback`].
pub fn playback(status: &str) -> Playback {
    match status {
        "Playing" => Playback::Playing,
        "Paused" => Playback::Paused,
        _ => Playback::Other,
    }
}

/// The file a `file://` address points at (percent-decoded). None for other addresses.
pub fn file_path(url: &str) -> Option<std::path::PathBuf> {
    let rest = url.strip_prefix("file://")?;
    // file:///path or file://localhost/path
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    if !rest.starts_with('/') {
        return None;
    }
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    use std::os::unix::ffi::OsStringExt;
    Some(std::ffi::OsString::from_vec(out).into())
}

fn read_file(path: &std::path::Path) -> Option<Cover> {
    let file = std::fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.take(super::MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > super::MAX_BYTES {
        log::debug!("song cover {} is too big", path.display());
        return None;
    }
    Cover::from_bytes(&bytes)
}

fn http_client() -> reqwest::blocking::Client {
    // reqwest is built without a crypto provider of its own: use ring (rustls now prefers
    // aws-lc-rs for its post-quantum key exchange, which a picture download doesn't need, and
    // which needs more build tools)
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(10))
        .user_agent(format!("fader-console/{}", crate::version::VERSION))
        .build()
        .unwrap_or_else(|e| {
            log::warn!("song covers: can't make the download client: {e}");
            reqwest::blocking::Client::new()
        })
}

fn download(http: &reqwest::blocking::Client, url: &str) -> Option<Cover> {
    let response = match http.get(url).send().and_then(|r| r.error_for_status()) {
        Ok(r) => r,
        Err(e) => {
            log::debug!("song cover download failed: {e}");
            return None;
        }
    };
    if response
        .content_length()
        .is_some_and(|n| n > super::MAX_BYTES)
    {
        log::debug!("song cover at {url} is too big");
        return None;
    }
    let mut bytes = Vec::new();
    if let Err(e) = response.take(super::MAX_BYTES + 1).read_to_end(&mut bytes) {
        log::debug!("song cover download failed: {e}");
        return None;
    }
    if bytes.len() as u64 > super::MAX_BYTES {
        log::debug!("song cover at {url} is too big");
        return None;
    }
    Cover::from_bytes(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::covers::fake_player::{FakePlayer, PlayerState};
    use tokio::sync::mpsc;

    #[test]
    fn file_addresses() {
        assert_eq!(
            file_path("file:///tmp/a%20b.png"),
            Some("/tmp/a b.png".into())
        );
        assert_eq!(
            file_path("file://localhost/tmp/x.jpg"),
            Some("/tmp/x.jpg".into())
        );
        assert_eq!(file_path("https://i.scdn.co/image/ab67"), None);
        assert_eq!(file_path("file://host/x"), None);
        assert_eq!(file_path("file:///bad%zz"), None);
        assert_eq!(playback("Playing"), Playback::Playing);
        assert_eq!(playback("Paused"), Playback::Paused);
        assert_eq!(playback("Stopped"), Playback::Other);
    }

    #[test]
    fn cover_files_are_read_once_and_again_when_rewritten() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("art.png");
        let red = image::RgbaImage::from_pixel(40, 40, image::Rgba([255, 0, 0, 255]));
        std::fs::write(&path, crate::icons::png(&red)).unwrap();
        let url = format!("file://{}", path.display());
        let mut w = Watcher::default();
        let a = w.cover(&url).unwrap();
        assert_eq!(w.cover(&url).unwrap(), a);
        assert_eq!(w.cache.len(), 1);
        let big = image::RgbaImage::from_pixel(60, 60, image::Rgba([0, 0, 255, 255]));
        std::fs::write(&path, crate::icons::png(&big)).unwrap();
        assert_ne!(w.cover(&url).unwrap(), a);
        assert!(w.cover("file:///no/such/file.png").is_none());
        assert!(w.cover("data:image/png;base64,AAAA").is_none());
    }

    #[test]
    fn the_cover_is_always_the_players_current_art() {
        let dir = tempfile::tempdir().unwrap();
        let picture = |name: &str, rgb: [u8; 3]| {
            let path = dir.path().join(name);
            let img =
                image::RgbaImage::from_pixel(64, 64, image::Rgba([rgb[0], rgb[1], rgb[2], 255]));
            std::fs::write(&path, crate::icons::png(&img)).unwrap();
            (
                format!("file://{}", path.display()),
                Cover::from_image(&img),
            )
        };
        let (red_url, red) = picture("red.png", [220, 0, 0]);
        let (blue_url, blue) = picture("blue.png", [0, 0, 220]);
        let mut w = Watcher::default();
        let state = |w: &mut Watcher, status: &str, url: &str| {
            w.players.insert(
                "org.mpris.MediaPlayer2.spotify".into(),
                Player {
                    owner: ":1.1".into(),
                    keys: vec!["spotify".into()],
                    playback: playback(status),
                    art_url: Some(url.to_string()),
                    title: String::new(),
                    artist: String::new(),
                },
            );
            covers_by_key(&w.covers()).get("spotify").cloned()
        };
        assert_eq!(state(&mut w, "Playing", &red_url), Some(red.clone()));
        assert_eq!(state(&mut w, "Playing", &blue_url), Some(blue.clone()));
        // stopped: none; the art changes while stopped; playing again: the new art
        assert_eq!(state(&mut w, "Stopped", &blue_url), None);
        assert_eq!(state(&mut w, "Stopped", &red_url), None);
        assert_eq!(state(&mut w, "Playing", &red_url), Some(red.clone()));
        // paused: the next track's art shows while paused
        assert_eq!(state(&mut w, "Paused", &red_url), Some(red.clone()));
        assert_eq!(state(&mut w, "Paused", &blue_url), Some(blue.clone()));
    }

    /// Runs the watcher against a pretend MPRIS player on a private session bus. Needs
    /// `dbus-daemon`: `cargo test --lib live_mpris -- --ignored`.
    #[test]
    #[ignore]
    fn live_mpris() {
        let dir = tempfile::tempdir().unwrap();
        let (bus, address) = private_bus(dir.path());
        std::env::set_var("DBUS_SESSION_BUS_ADDRESS", &address);
        let art = dir.path().join("cover one.png");
        let img = image::RgbaImage::from_pixel(100, 100, image::Rgba([30, 215, 96, 255]));
        std::fs::write(&art, crate::icons::png(&img)).unwrap();
        let url = format!("file://{}", art.display()).replace(' ', "%20");

        let player = FakePlayer::start(
            "spotify",
            PlayerState {
                desktop_entry: Some("spotify".into()),
                status: "Playing".into(),
                art_url: Some(url.clone()),
                title: "Song".into(),
            },
        )
        .unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        std::thread::spawn(move || run(Publisher::new(tx)));
        let next = |rx: &mut crate::covers::CoverReceiver| {
            let until = Instant::now() + Duration::from_secs(10);
            loop {
                if let Ok(u) = rx.try_recv() {
                    if !u.covers.is_empty() {
                        return u;
                    }
                    continue;
                }
                assert!(Instant::now() < until, "no cover change within 10 s");
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        let first = next(&mut rx);
        // what's playing comes with it, for the main screen
        let playing = first.now.clone().flatten().expect("something playing");
        assert_eq!(
            (playing.key.as_str(), playing.title.as_str()),
            ("spotify", "Song")
        );
        assert!(playing.playing && playing.cover.is_some());
        let first = first.covers;
        let keys: Vec<&str> = first.iter().map(|(k, _)| k.as_str()).collect();
        assert!(keys.contains(&"spotify"), "{keys:?}");
        let cover = first
            .iter()
            .find(|(k, _)| k == "spotify")
            .unwrap()
            .1
            .clone();
        assert_eq!(cover.unwrap(), Cover::from_image(&img));
        assert!(availability().unwrap().contains("1 player(s)"));

        // stopped: no cover
        player.set(|s| s.status = "Stopped".into());
        let gone = next(&mut rx);
        assert_eq!(gone.now, Some(None), "nothing playing once it stops");
        let gone = gone.covers;
        assert!(gone.iter().all(|(_, c)| c.is_none()), "{gone:?}");
        // playing another song
        let art2 = dir.path().join("two.png");
        let img2 = image::RgbaImage::from_pixel(64, 64, image::Rgba([200, 30, 30, 255]));
        std::fs::write(&art2, crate::icons::png(&img2)).unwrap();
        player.set(|s| {
            s.status = "Playing".into();
            s.art_url = Some(format!("file://{}", art2.display()));
        });
        let back = next(&mut rx).covers;
        let c = back.iter().find(|(k, _)| k == "spotify").unwrap().1.clone();
        assert_eq!(c.unwrap(), Cover::from_image(&img2));

        // waits until spotify's cover is `want` (changes may come in more than one batch)
        let wait_for = |rx: &mut crate::covers::CoverReceiver, want: Option<&image::RgbaImage>| {
            let want = want.map(Cover::from_image);
            let mut now: Option<Cover> = None;
            let until = Instant::now() + Duration::from_secs(10);
            loop {
                while let Ok(u) = rx.try_recv() {
                    if let Some((_, c)) = u.covers.into_iter().find(|(k, _)| k == "spotify") {
                        now = c;
                    }
                }
                if now == want {
                    return;
                }
                assert!(
                    Instant::now() < until,
                    "spotify's cover is {now:?}, not {want:?}"
                );
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        let picture = |name: &str, rgb: [u8; 3]| {
            let path = dir.path().join(name);
            let img =
                image::RgbaImage::from_pixel(64, 64, image::Rgba([rgb[0], rgb[1], rgb[2], 255]));
            std::fs::write(&path, crate::icons::png(&img)).unwrap();
            (format!("file://{}", path.display()), img)
        };
        // paused, the next track: its cover shows while paused
        let (url3, img3) = picture("three.png", [10, 10, 200]);
        player.set(|s| s.status = "Paused".into());
        player.set(|s| s.art_url = Some(url3.clone()));
        wait_for(&mut rx, Some(&img3));
        // stopped, a new track is chosen, then it plays (one change straight after the other)
        player.set(|s| s.status = "Stopped".into());
        wait_for(&mut rx, None);
        let (url4, img4) = picture("four.png", [250, 120, 0]);
        player.set(|s| s.art_url = Some(url4.clone()));
        player.set(|s| s.status = "Playing".into());
        wait_for(&mut rx, Some(&img4));
        // back to an earlier cover (known to the cache) while stopped, then play
        player.set(|s| s.status = "Stopped".into());
        wait_for(&mut rx, None);
        player.set(|s| s.art_url = Some(url.clone()));
        player.set(|s| s.status = "Playing".into());
        wait_for(&mut rx, Some(&img));
        // the player closes
        drop(player);
        let closed = next(&mut rx).covers;
        assert!(closed.iter().all(|(_, c)| c.is_none()), "{closed:?}");
        drop(bus);
    }

    /// A session bus of our own: (the daemon, its address).
    fn private_bus(dir: &std::path::Path) -> (KillOnDrop, String) {
        let socket = dir.join("bus");
        let address = format!("unix:path={}", socket.display());
        let child = std::process::Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--address", &address])
            .stdout(std::process::Stdio::null())
            .spawn()
            .expect("dbus-daemon");
        let until = Instant::now() + Duration::from_secs(5);
        while !socket.exists() {
            assert!(Instant::now() < until, "dbus-daemon didn't start");
            std::thread::sleep(Duration::from_millis(20));
        }
        (KillOnDrop(child), address)
    }

    struct KillOnDrop(std::process::Child);

    impl Drop for KillOnDrop {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}
