//! Song covers and what's playing. The console shows the song, the artist and the cover of
//! what's playing on its main screen (`NOW`, `NOWART`); the faders' own covers (`ART`) are
//! kept for the window but no longer sent to the fader screens.
//!
//! A watcher thread per platform finds the players and their covers:
//! - **Windows:** the system's media sessions (`GlobalSystemMediaTransportControlsSessionManager`),
//!   woken by `SessionsChanged` and each session's `MediaPropertiesChanged` /
//!   `PlaybackInfoChanged`.
//! - **Linux:** every MPRIS player on the session bus (`org.mpris.MediaPlayer2.*`), woken by
//!   `NameOwnerChanged` and `PropertiesChanged`.
//!
//! The watcher works out which app keys each player belongs to (see [`aumid_keys`] and
//! [`mpris_keys`]) and sends the engine what changed: `app key -> Some(cover)` or `None` (the
//! app stopped having one). A player only has a cover while it's playing or paused, so covers go
//! when playback stops or the player closes.
//!
//! Covers are made exactly like icons ([`crate::icons::to_rgb565`]: 64x64, RGB565, on black);
//! the window gets a PNG of each through `cover://<key>`.

#[cfg(target_os = "linux")]
pub mod fake_player;
#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(windows)]
pub mod windows;

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, OnceLock};

use image::RgbaImage;
use sha1::{Digest, Sha1};
use tokio::sync::mpsc;

use crate::icons::{self, pil};

/// Biggest picture file read or downloaded for a cover.
pub const MAX_BYTES: u64 = 8 * 1024 * 1024;
/// The window's copy of a cover is at most this big (it's drawn at up to 52 px, on screens that
/// may be scaled 2x).
pub const WEB_SIZE: u32 = 128;
/// How many covers the watchers keep, so the same one isn't read or decoded twice.
pub const CACHE_SIZE: usize = 32;
/// The cover on a 240x320 main screen (inside the master dial).
pub const MAIN_SMALL: usize = 88;
/// The cover on a 320x480 main screen.
pub const MAIN_LARGE: usize = 128;

/// One song cover, ready for the console and the window.
#[derive(Clone)]
pub struct Cover {
    /// 16 hex characters of the SHA-1 of the console's pixels: the same picture has the same id.
    pub id: String,
    /// 64x64 RGB565 little-endian, as `ART` sends it.
    pub pixels: Arc<Vec<u8>>,
    /// The same at [`MAIN_SMALL`] and [`MAIN_LARGE`], for the main screen (`NOWART`).
    pub main_small: Arc<Vec<u8>>,
    pub main_large: Arc<Vec<u8>>,
    /// PNG for the window (up to 128x128).
    pub png: Arc<Vec<u8>>,
}

impl std::fmt::Debug for Cover {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Cover({})", self.id)
    }
}

impl PartialEq for Cover {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for Cover {}

impl Cover {
    /// A cover from a picture of any size, converted exactly like an icon.
    pub fn from_image(img: &RgbaImage) -> Cover {
        let pixels = icons::to_rgb565(img);
        let id = Sha1::digest(&pixels)[..8]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        Cover {
            id,
            pixels: Arc::new(pixels),
            main_small: Arc::new(icons::to_rgb565_sized(img, MAIN_SMALL as u32)),
            main_large: Arc::new(icons::to_rgb565_sized(img, MAIN_LARGE as u32)),
            png: Arc::new(icons::png(&pil::thumbnail(img, WEB_SIZE))),
        }
    }

    /// The cover's pixels at one of the sizes the console takes (64, [`MAIN_SMALL`],
    /// [`MAIN_LARGE`]).
    pub fn at_size(&self, size: usize) -> &[u8] {
        match size {
            MAIN_LARGE => &self.main_large,
            MAIN_SMALL => &self.main_small,
            _ => &self.pixels,
        }
    }

    /// A cover from the bytes of a picture file (PNG, JPEG, WebP, BMP, ICO). None if they don't
    /// make a picture.
    pub fn from_bytes(bytes: &[u8]) -> Option<Cover> {
        match image::load_from_memory(bytes) {
            Ok(img) => Some(Cover::from_image(&img.to_rgba8())),
            Err(e) => {
                log::debug!("cover picture can't be read: {e}");
                None
            }
        }
    }
}

/// What changed: app key -> its cover now (None: it has none any more).
pub type CoverUpdates = Vec<(String, Option<Cover>)>;

/// What's playing now, for the console's main screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NowPlaying {
    /// The app it belongs to (best match), for the window.
    pub key: String,
    pub title: String,
    pub artist: String,
    /// Playing (false: paused).
    pub playing: bool,
    pub cover: Option<Cover>,
}

/// What the watcher sends the engine: cover changes, and what's playing when that changed.
#[derive(Debug, Clone, Default)]
pub struct CoverNews {
    pub covers: CoverUpdates,
    /// Some: what's playing changed (to None: nothing is).
    pub now: Option<Option<NowPlaying>>,
}

/// Where the engine gets cover changes.
pub type CoverReceiver = mpsc::UnboundedReceiver<CoverNews>;

// ---------------------------------------------------------------- matching players to apps

/// The app keys a Windows media session belongs to, from its `SourceAppUserModelId`.
///
/// - A desktop app's id is usually its exe name, with or without `.exe`, in any case
///   (`Spotify.exe`, `Chrome`, `MSEdge`): the key is that name, lower case, ending in `.exe`.
///   An id that is a path counts by its file name.
/// - A Store app's id is `<package family name>!<app id>`: its keys are the exe names of the
///   running processes of that package (`package_exes`), then `<app id>.exe`.
/// - `registered_exes` gives exes known by other means (Firefox's id is a hash of its install
///   folder, listed in the registry): they come after the name itself.
pub fn aumid_keys(
    aumid: &str,
    mut package_exes: impl FnMut(&str) -> Vec<String>,
    mut registered_exes: impl FnMut(&str) -> Vec<String>,
) -> Vec<String> {
    let aumid = aumid.trim();
    let mut keys = Vec::new();
    if aumid.is_empty() {
        return keys;
    }
    let as_exe = |name: &str| {
        let name = name.to_lowercase();
        if name.ends_with(".exe") {
            name
        } else {
            format!("{name}.exe")
        }
    };
    if let Some((family, app)) = aumid.split_once('!') {
        keys.extend(package_exes(family).iter().map(|e| e.to_lowercase()));
        if !app.is_empty() {
            keys.push(as_exe(app));
        }
    } else {
        let name = aumid.rsplit(['\\', '/']).next().unwrap_or(aumid);
        keys.push(as_exe(name));
        keys.extend(registered_exes(aumid).iter().map(|e| e.to_lowercase()));
    }
    dedup(keys)
}

/// The app keys an MPRIS player belongs to (Linux), best first:
/// 1. its `DesktopEntry` property, lower case (`spotify`, `firefox`);
/// 2. the program owning its bus name: the file name of `/proc/<pid>/exe`, lower case, as the
///    audio backend keys apps by `application.process.binary` (`chrome`);
/// 3. its bus name, `org.mpris.MediaPlayer2.<name>[.instance…]`: `<name>`, lower case (what a
///    Flatpak player is left with, whose D-Bus traffic goes through a proxy).
pub fn mpris_keys(bus_name: &str, desktop_entry: Option<&str>, exe: Option<&str>) -> Vec<String> {
    let mut keys = Vec::new();
    if let Some(entry) = desktop_entry {
        let entry = entry.trim();
        let entry = entry.strip_suffix(".desktop").unwrap_or(entry);
        keys.push(entry.to_lowercase());
    }
    if let Some(exe) = exe {
        keys.push(exe_key(exe));
    }
    if let Some(rest) = bus_name.strip_prefix(MPRIS_PREFIX) {
        keys.push(rest.split('.').next().unwrap_or("").to_lowercase());
    }
    dedup(keys)
}

pub const MPRIS_PREFIX: &str = "org.mpris.MediaPlayer2.";

/// The key of a program from its executable's path (`/usr/lib/chromium/chrome` -> `chrome`),
/// as the Linux audio backend keys apps.
pub fn exe_key(path: &str) -> String {
    let path = path.trim().trim_end_matches(" (deleted)");
    path.rsplit('/').next().unwrap_or(path).to_lowercase()
}

fn dedup(keys: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for k in keys {
        if !k.is_empty() && !out.contains(&k) {
            out.push(k);
        }
    }
    out
}

/// A player's state as the watchers see it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Playback {
    Playing,
    Paused,
    /// Stopped, closed, opening: no cover.
    #[default]
    Other,
}

/// One player and the cover it shows now.
#[derive(Debug, Clone, Default)]
pub struct PlayerCover {
    /// The app keys it may belong to, best first.
    pub keys: Vec<String>,
    pub playback: Playback,
    pub cover: Option<Cover>,
    pub title: String,
    pub artist: String,
    /// The one the system shows as current (Windows' media flyout); Linux has no such thing.
    pub current: bool,
}

/// What's playing: a playing player before a paused one, the system's current one first, then
/// the first listed. Stopped players and ones with neither a title nor a cover don't count.
pub fn now_playing(players: &[PlayerCover]) -> Option<NowPlaying> {
    players
        .iter()
        .enumerate()
        .filter(|(_, p)| p.playback != Playback::Other)
        .filter(|(_, p)| !p.title.trim().is_empty() || p.cover.is_some())
        .min_by_key(|(i, p)| (p.playback.clone(), !p.current, *i))
        .map(|(_, p)| NowPlaying {
            key: p.keys.first().cloned().unwrap_or_default(),
            title: p.title.trim().to_string(),
            artist: p.artist.trim().to_string(),
            playing: p.playback == Playback::Playing,
            cover: p.cover.clone(),
        })
}

/// Every app's cover from the players: for each key, the cover of a player that's playing
/// before one that's paused, and of a player that has the key as a better match before one
/// that has it as a worse one; then the first player listed. Stopped players have none.
pub fn covers_by_key(players: &[PlayerCover]) -> HashMap<String, Cover> {
    let mut best: HashMap<String, (Playback, usize, usize, Cover)> = HashMap::new();
    for (pi, p) in players.iter().enumerate() {
        let Some(cover) = &p.cover else { continue };
        if p.playback == Playback::Other {
            continue;
        }
        for (rank, key) in p.keys.iter().enumerate() {
            let better = best
                .get(key)
                .is_none_or(|(pb, r, i, _)| (&p.playback, rank, pi) < (pb, *r, *i));
            if better {
                best.insert(key.clone(), (p.playback.clone(), rank, pi, cover.clone()));
            }
        }
    }
    best.into_iter().map(|(k, (.., c))| (k, c)).collect()
}

// ---------------------------------------------------------------- sending changes

/// Sends the engine what changed since the last call, and keeps the window's PNGs up to date.
pub struct Publisher {
    tx: mpsc::UnboundedSender<CoverNews>,
    last: HashMap<String, String>,
    last_now: Option<NowPlaying>,
}

impl Publisher {
    pub fn new(tx: mpsc::UnboundedSender<CoverNews>) -> Publisher {
        Publisher {
            tx,
            last: HashMap::new(),
            last_now: None,
        }
    }

    /// The players now: every app's cover and what's playing. False once the engine is gone.
    pub fn publish_players(&mut self, players: &[PlayerCover]) -> bool {
        let now = now_playing(players);
        let now_changed = now != self.last_now;
        if now_changed {
            match &now {
                Some(n) => log::debug!("now playing ({}): {} - {}", n.key, n.title, n.artist),
                None => log::debug!("nothing playing"),
            }
            self.last_now = now.clone();
        }
        self.send(&covers_by_key(players), now_changed.then_some(now))
    }

    /// The engine still takes covers.
    pub fn is_open(&self) -> bool {
        !self.tx.is_closed()
    }

    /// Every app's cover now (what's playing unchanged). False once the engine is gone.
    pub fn publish(&mut self, now: &HashMap<String, Cover>) -> bool {
        self.send(now, None)
    }

    fn send(&mut self, now: &HashMap<String, Cover>, playing: Option<Option<NowPlaying>>) -> bool {
        let mut changes: CoverUpdates = Vec::new();
        for (key, cover) in now {
            if self.last.get(key) != Some(&cover.id) {
                changes.push((key.clone(), Some(cover.clone())));
            }
        }
        for key in self.last.keys() {
            if !now.contains_key(key) {
                changes.push((key.clone(), None));
            }
        }
        if changes.is_empty() && playing.is_none() {
            return !self.tx.is_closed();
        }
        changes.sort_by(|a, b| a.0.cmp(&b.0));
        for (key, cover) in &changes {
            set_web_cover(key, cover.as_ref());
            match cover {
                Some(c) => log::debug!("song cover for {key}: {}", c.id),
                None => log::debug!("song cover for {key}: none"),
            }
        }
        self.last = now.iter().map(|(k, c)| (k.clone(), c.id.clone())).collect();
        self.tx
            .send(CoverNews {
                covers: changes,
                now: playing,
            })
            .is_ok()
    }
}

// ---------------------------------------------------------------- a small cache

/// Covers by where they came from (an address, or a hash of the bytes), the latest kept.
#[derive(Default)]
pub struct CoverCache {
    order: VecDeque<String>,
    items: HashMap<String, Option<Cover>>,
}

impl CoverCache {
    /// The cover for `source`, made by `make` only when it isn't known yet. A failure (None) is
    /// remembered too.
    pub fn get_or(&mut self, source: &str, make: impl FnOnce() -> Option<Cover>) -> Option<Cover> {
        if let Some(found) = self.items.get(source) {
            return found.clone();
        }
        let cover = make();
        self.items.insert(source.to_string(), cover.clone());
        self.order.push_back(source.to_string());
        while self.order.len() > CACHE_SIZE {
            if let Some(old) = self.order.pop_front() {
                self.items.remove(&old);
            }
        }
        cover
    }

    /// Forget one (e.g. a download that failed, to try again later).
    pub fn forget(&mut self, source: &str) {
        self.items.remove(source);
        self.order.retain(|s| s != source);
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

// ---------------------------------------------------------------- for the window

fn web_covers() -> &'static Mutex<HashMap<String, Arc<Vec<u8>>>> {
    static WEB: OnceLock<Mutex<HashMap<String, Arc<Vec<u8>>>>> = OnceLock::new();
    WEB.get_or_init(Default::default)
}

/// The PNG the window shows for an app's cover (`cover://<key>`).
pub fn web_cover(key: &str) -> Option<Arc<Vec<u8>>> {
    web_covers().lock().ok()?.get(key).cloned()
}

/// Set (or with None, remove) the window's copy of an app's cover.
pub fn set_web_cover(key: &str, cover: Option<&Cover>) {
    if let Ok(mut map) = web_covers().lock() {
        match cover {
            Some(c) if !c.png.is_empty() => {
                map.insert(key.to_string(), c.png.clone());
            }
            _ => {
                map.remove(key);
            }
        }
    }
}

/// What the snapshot names a cover by (`cover://<this>`): the app key, then `#` and the cover's
/// id, so the address changes with the picture and the window doesn't show an old one.
pub fn web_name(key: &str, cover: &Cover) -> String {
    format!("{key}#{}", cover.id)
}

/// The app key in a `cover://` name (see [`web_name`]).
pub fn key_of_web_name(name: &str) -> &str {
    if web_cover(name).is_some() {
        return name; // a key with a # of its own
    }
    name.rsplit_once('#').map_or(name, |(key, _)| key)
}

// ---------------------------------------------------------------- starting the watcher

/// Starts the platform's watcher on a thread of its own; it runs as long as the app does.
pub fn start() -> CoverReceiver {
    let (tx, rx) = mpsc::unbounded_channel();
    let publisher = Publisher::new(tx);
    #[cfg(any(windows, target_os = "linux"))]
    {
        let spawned = std::thread::Builder::new()
            .name("covers".into())
            .spawn(move || {
                #[cfg(windows)]
                windows::run(publisher);
                #[cfg(target_os = "linux")]
                linux::run(publisher);
            });
        if let Err(e) = spawned {
            log::warn!("can't start the song cover thread: {e}");
        }
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    drop(publisher);
    rx
}

/// For `--diagnose`: whether covers can be read here (Ok: what was found), or why not. No
/// player running is fine.
pub fn availability() -> Result<String, String> {
    // asked on a thread of its own, so a system service that never answers can't hold up the
    // report (CI runs it as a smoke test)
    let (tx, rx) = std::sync::mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("covers-check".into())
        .spawn(move || {
            #[cfg(windows)]
            let found = windows::availability();
            #[cfg(target_os = "linux")]
            let found = linux::availability();
            #[cfg(not(any(windows, target_os = "linux")))]
            let found: Result<String, String> = Err("not on this system".into());
            let _ = tx.send(found);
        });
    if let Err(e) = spawned {
        return Err(e.to_string());
    }
    rx.recv_timeout(std::time::Duration::from_secs(5))
        .unwrap_or_else(|_| Err("no answer within 5 s".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32, rgba: [u8; 4]) -> RgbaImage {
        RgbaImage::from_pixel(w, h, image::Rgba(rgba))
    }

    fn png_bytes(img: &RgbaImage) -> Vec<u8> {
        icons::png(img)
    }

    #[test]
    fn covers_are_converted_exactly_like_icons() {
        for img in [
            solid(64, 64, [255, 0, 0, 255]),
            solid(300, 300, [30, 215, 96, 255]),
            solid(640, 360, [10, 20, 200, 255]), // wide: letterboxed on black
            solid(50, 80, [200, 200, 0, 128]),   // small, see-through
        ] {
            let cover = Cover::from_image(&img);
            let (icon, _) = icons::IconInfo::from_image("x", &img);
            assert_eq!(*cover.pixels, icon.pixels);
            assert_eq!(cover.pixels.len(), 64 * 64 * 2);
            assert_eq!(cover.id.len(), 16);
        }
        // and like the Python app's icons (Pillow), on the icon tests' pictures
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../tests/fixtures/icon_pixels.json")).unwrap();
        use base64::Engine as _;
        let b64 = base64::engine::general_purpose::STANDARD;
        let mut checked = 0;
        for case in fixture["cases"].as_array().unwrap() {
            if case.get("solid").is_some() {
                continue;
            }
            let n = |k: &str| case[k].as_u64().unwrap() as u32;
            let img = icons::test_picture(
                n("width"),
                n("height"),
                n("seed"),
                case["alpha"].as_str().unwrap(),
            );
            let expected = b64.decode(case["rgb565"].as_str().unwrap()).unwrap();
            assert!(*Cover::from_image(&img).pixels == expected);
            checked += 1;
        }
        assert_eq!(checked, 20);
    }

    #[test]
    fn covers_from_files_and_their_window_png() {
        let img = solid(500, 500, [0, 0, 255, 255]);
        let cover = Cover::from_bytes(&png_bytes(&img)).unwrap();
        assert_eq!(cover, Cover::from_image(&img)); // same picture, same id
        let web = image::load_from_memory(&cover.png).unwrap();
        assert_eq!((web.width(), web.height()), (128, 128));
        assert_ne!(cover, Cover::from_image(&solid(10, 10, [0, 255, 0, 255])));
        assert!(Cover::from_bytes(b"not a picture").is_none());
        // a JPEG, as most players give
        let mut jpeg = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img)
            .to_rgb8()
            .write_to(&mut jpeg, image::ImageFormat::Jpeg)
            .unwrap();
        assert!(Cover::from_bytes(jpeg.get_ref()).is_some());
    }

    #[test]
    fn windows_session_ids_to_app_keys() {
        let none = |_: &str| Vec::<String>::new();
        // exe names with and without .exe, any case
        assert_eq!(aumid_keys("Spotify.exe", none, none), ["spotify.exe"]);
        assert_eq!(aumid_keys("Chrome", none, none), ["chrome.exe"]);
        assert_eq!(aumid_keys("MSEdge", none, none), ["msedge.exe"]);
        assert_eq!(aumid_keys("  VLC.EXE ", none, none), ["vlc.exe"]);
        assert_eq!(
            aumid_keys(r"C:\Program Files\Foo\Foo.exe", none, none),
            ["foo.exe"]
        );
        assert!(aumid_keys("", none, none).is_empty());
        // Store apps: by the package family name of the running processes
        let store = |family: &str| {
            assert_eq!(family, "SpotifyAB.SpotifyMusic_zpdnekdrzrea0");
            vec!["Spotify.exe".to_string()]
        };
        assert_eq!(
            aumid_keys("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", store, none),
            ["spotify.exe"]
        );
        let media_player = |_: &str| vec!["Microsoft.Media.Player.exe".to_string()];
        assert_eq!(
            aumid_keys(
                "Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic",
                media_player,
                none
            ),
            ["microsoft.media.player.exe", "microsoft.zunemusic.exe"]
        );
        // Firefox: a hash, found in the registry
        let firefox = |id: &str| {
            if id == "308046B0AF4A39CB" {
                vec!["firefox.exe".to_string()]
            } else {
                vec![]
            }
        };
        assert_eq!(
            aumid_keys("308046B0AF4A39CB", none, firefox),
            ["308046b0af4a39cb.exe", "firefox.exe"]
        );
    }

    #[test]
    fn mpris_players_to_app_keys() {
        let p = "org.mpris.MediaPlayer2.";
        // DesktopEntry first
        assert_eq!(
            mpris_keys(&format!("{p}spotify"), Some("spotify"), Some("spotify")),
            ["spotify"]
        );
        assert_eq!(
            mpris_keys(&format!("{p}firefox.instance_1_42"), Some("firefox"), None),
            ["firefox"]
        );
        // no DesktopEntry: the program owning the name, as the audio backend keys it
        assert_eq!(
            mpris_keys(
                &format!("{p}chromium.instance4021"),
                None,
                Some("/usr/lib/chromium/chromium")
            ),
            ["chromium"]
        );
        assert_eq!(
            mpris_keys(
                &format!("{p}chrome.instance77"),
                Some("google-chrome"),
                Some("/opt/google/chrome/chrome")
            ),
            ["google-chrome", "chrome"]
        );
        assert_eq!(exe_key("/usr/bin/MPV (deleted)"), "mpv");
        // a Flatpak: the bus name is what's left
        assert_eq!(
            mpris_keys(
                &format!("{p}spotify"),
                Some("com.spotify.Client"),
                Some("/usr/bin/xdg-dbus-proxy")
            ),
            ["com.spotify.client", "xdg-dbus-proxy", "spotify"]
        );
        assert!(mpris_keys("org.example.NotAPlayer", None, None).is_empty());
    }

    #[test]
    fn playing_players_win_and_stopped_ones_have_no_cover() {
        let a = Cover::from_image(&solid(8, 8, [255, 0, 0, 255]));
        let b = Cover::from_image(&solid(8, 8, [0, 255, 0, 255]));
        let player = |keys: &[&str], playback, cover: &Cover| PlayerCover {
            keys: keys.iter().map(|k| k.to_string()).collect(),
            playback,
            cover: Some(cover.clone()),
            ..Default::default()
        };
        let got = covers_by_key(&[
            player(&["firefox"], Playback::Paused, &a),
            player(&["firefox"], Playback::Playing, &b),
        ]);
        assert_eq!(got["firefox"], b);
        let got = covers_by_key(&[
            player(&["chrome"], Playback::Other, &a),
            PlayerCover {
                keys: vec!["vlc".into()],
                playback: Playback::Playing,
                cover: None,
                ..Default::default()
            },
        ]);
        assert!(got.is_empty());
        // the better match wins when both play
        let got = covers_by_key(&[
            player(&["xdg-dbus-proxy", "spotify"], Playback::Playing, &a),
            player(&["spotify"], Playback::Playing, &b),
        ]);
        assert_eq!(got["spotify"], b);
        assert_eq!(got["xdg-dbus-proxy"], a);
    }

    #[test]
    fn whats_playing_is_a_playing_player_first_then_the_current_one() {
        let a = Cover::from_image(&solid(8, 8, [200, 0, 0, 255]));
        let player = |key: &str, playback: Playback, title: &str, current: bool| PlayerCover {
            keys: vec![key.into()],
            playback,
            title: title.into(),
            artist: "Artist".into(),
            current,
            cover: Some(a.clone()),
        };
        // paused loses to playing, even when it's the current one
        let got = now_playing(&[
            player("firefox", Playback::Paused, "Video", true),
            player("spotify", Playback::Playing, "Song", false),
        ])
        .unwrap();
        assert_eq!(
            (got.key.as_str(), got.title.as_str(), got.playing),
            ("spotify", "Song", true)
        );
        // two playing: the current one
        let got = now_playing(&[
            player("firefox", Playback::Playing, "Video", false),
            player("spotify", Playback::Playing, "Song", true),
        ])
        .unwrap();
        assert_eq!(got.key, "spotify");
        // nothing but paused: that one
        assert!(
            !now_playing(&[player("vlc", Playback::Paused, "Film", false)])
                .unwrap()
                .playing
        );
        // stopped, or nothing to show: nothing
        assert!(now_playing(&[player("vlc", Playback::Other, "Film", false)]).is_none());
        let mut empty = player("vlc", Playback::Playing, " ", false);
        empty.cover = None;
        assert!(now_playing(&[empty]).is_none());
    }

    #[test]
    fn whats_playing_is_published_when_it_changes() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut p = Publisher::new(tx);
        let song = PlayerCover {
            keys: vec!["covers-test-player".into()],
            playback: Playback::Playing,
            title: "Song".into(),
            ..Default::default()
        };
        assert!(p.publish_players(std::slice::from_ref(&song)));
        let news = rx.try_recv().unwrap();
        assert_eq!(news.now.unwrap().unwrap().title, "Song");
        assert!(p.publish_players(std::slice::from_ref(&song)));
        assert!(rx.try_recv().is_err()); // nothing changed
        assert!(p.publish_players(&[]));
        assert_eq!(rx.try_recv().unwrap().now, Some(None));
    }

    #[test]
    fn only_changes_are_published_and_the_window_png_follows() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut p = Publisher::new(tx);
        let a = Cover::from_image(&solid(8, 8, [1, 2, 255, 255]));
        let key = "covers-test-app";
        let mut now = HashMap::new();
        now.insert(key.to_string(), a.clone());
        assert!(p.publish(&now));
        assert_eq!(
            rx.try_recv().unwrap().covers,
            vec![(key.to_string(), Some(a.clone()))]
        );
        assert_eq!(web_cover(key).as_deref(), Some(&*a.png));
        assert!(p.publish(&now));
        assert!(rx.try_recv().is_err()); // nothing changed
        assert!(p.publish(&HashMap::new()));
        assert_eq!(rx.try_recv().unwrap().covers, vec![(key.to_string(), None)]);
        assert!(web_cover(key).is_none());
        drop(rx);
        assert!(!p.publish(&now));
    }

    #[test]
    fn web_names_carry_the_key() {
        let a = Cover::from_image(&solid(8, 8, [9, 9, 9, 255]));
        let name = web_name("spotify.exe", &a);
        assert_eq!(name, format!("spotify.exe#{}", a.id));
        assert_eq!(key_of_web_name(&name), "spotify.exe");
        assert_eq!(key_of_web_name("spotify"), "spotify");
    }

    #[test]
    fn the_cache_makes_each_cover_once() {
        let mut cache = CoverCache::default();
        let a = Cover::from_image(&solid(8, 8, [9, 9, 9, 255]));
        let mut made = 0;
        for _ in 0..3 {
            let got = cache.get_or("file:///a.png", || {
                made += 1;
                Some(a.clone())
            });
            assert_eq!(got, Some(a.clone()));
        }
        assert_eq!(made, 1);
        assert_eq!(cache.get_or("bad", || None), None);
        assert_eq!(cache.get_or("bad", || Some(a.clone())), None); // failures are remembered
        cache.forget("bad");
        assert_eq!(cache.get_or("bad", || Some(a.clone())), Some(a.clone()));
        for i in 0..100 {
            cache.get_or(&i.to_string(), || None);
        }
        assert_eq!(cache.len(), CACHE_SIZE);
    }
}
