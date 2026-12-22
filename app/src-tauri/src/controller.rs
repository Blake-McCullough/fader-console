//! Keeps the console's faders and the PC's volumes in step.
//!
//! The controller knows nothing about USB or Bluetooth: it gets lines from the console through
//! [`Controller::handle_line`] and talks back through the `send` sink it's given. What each fader
//! controls comes from [`layout::resolve`]. Everything here is synchronous; the engine owns the
//! controller and calls it from one task.
//!
//! Icons are looked up elsewhere: the controller asks for them ([`Controller::take_icon_requests`])
//! and is told when one is found ([`Controller::icon_loaded`]). Song covers are found elsewhere
//! too and handed in with [`Controller::set_covers`].
//!
//! ## What's playing (`NOW`, `NOWART`)
//!
//! With `show_covers` on, the console's main screen shows the song, the artist and the cover of
//! what's playing ([`covers::now_playing`]): the cover at the size the main screen takes
//! ([`covers::MAIN_SMALL`] for 240x320, [`covers::MAIN_LARGE`] for 320x480, 64 over Bluetooth).
//! Each is sent when it changes, and again to a console that (re)starts.
//!
//! ## Song covers on the faders (`ART`, off)
//!
//! The fader screens show icons, not covers: `fader_covers` is false (the tests turn it on).
//! With it on, a fader shows a cover in place of its icon when `show_covers` is on and one of the apps it
//! shows has one: the app whose icon it shows (`icon_key`) first, then the other apps it
//! controls in their order (so a joined fader shows the cover of any member that has one, a
//! collection the cover of the app it controls now). The master volume never has one.
//!
//! The console forgets a fader's cover on `CLR`, on a `CH` with another name or icon, and when
//! the link drops; the controller keeps track of that (`Sent::art`) and sends the cover again,
//! always after the `CH`. `ART n` alone takes a cover away. Over Bluetooth at most one picture
//! goes per second ([`Controller::set_art_gap`]); a fader waiting gets the latest cover when
//! its turn comes, and the faders take turns. Taking a cover away is a short line and isn't held
//! back.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::OnceLock;
use std::time::Instant;

use indexmap::IndexMap;
use serde::Serialize;
use serde_json::Value;

use crate::audio::{AudioBackend, AudioError, Session, MASTER};
use crate::config::{Config, KnownApp, Slot};
use crate::covers::{self, Cover};
use crate::icons::{fallback_color, IconStore};
use crate::layout::{self, Page, Resolved};
use crate::protocol::{self, SettingValue};
use crate::py;

const N: usize = protocol::NUM_FADERS;
/// Seconds after a hand move during which the PC's value isn't pushed back to that fader.
pub const HAND_HOLD: f64 = 1.0;
pub const MASTER_COLOR: u32 = 0x3DA5FF;

/// Where lines for the console go (the engine queues them for the link).
pub type Sink = Box<dyn FnMut(&str) + Send>;
/// Monotonic time in seconds.
pub type Clock = Box<dyn Fn() -> f64 + Send>;
/// Presses a media key: "play_pause", "next", "previous" or "stop".
pub type MediaKeys = Box<dyn FnMut(&str) + Send>;

/// Seconds since the app started, never going backwards.
pub fn monotonic() -> f64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

/// What the console was last told about one fader.
#[derive(Debug, Clone, PartialEq)]
pub struct Sent {
    pub ident: String,
    pub name: String,
    pub icon: Option<String>,
    pub volume: i64,
    pub muted: Option<bool>,
    pub idle: bool,
    pub note: String,
    pub color: Option<u32>,
    pub cleared: bool,
    pub hand_until: f64,
    /// The id of the cover the console shows for it (None: its icon).
    pub art: Option<String>,
}

impl Default for Sent {
    fn default() -> Self {
        Sent {
            ident: String::new(),
            name: String::new(),
            icon: None,
            volume: -1,
            muted: None,
            idle: false,
            note: String::new(),
            color: None,
            cleared: false,
            hand_until: 0.0,
            art: None,
        }
    }
}

/// What the main screen's master dial was last told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MasterSent {
    Off,
    On(i64, bool),
}

/// A Home Assistant area with lights.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Area {
    pub id: String,
    pub hidden: bool,
    pub name: String,
}

/// What one of the console's screens shows (0 = main, 1-4 = faders).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Screen {
    pub width: i64,
    pub height: i64,
    /// RGB565 little-endian, width * height * 2 bytes.
    pub pixels: Vec<u8>,
}

/// An icon to look up: the app's key and where to look (exe path, icon name, binary).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IconRequest {
    pub key: String,
    pub source: Option<String>,
}

// ---------------------------------------------------------------- snapshot for the windows

/// The console link, as the engine reports it.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Connection {
    /// "usb" or "ble".
    pub kind: String,
    /// e.g. "COM5" or "AA:BB:CC:DD:EE:FF".
    pub description: String,
    pub firmware: Option<String>,
}

/// The self-updater's state, as the engine reports it.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct UpdateState {
    pub available: bool,
    pub version: Option<String>,
    pub busy: bool,
    pub message: String,
    /// This build can install updates itself (else the window offers the release page).
    pub can_install: bool,
}

/// A console firmware update from the app, for the windows.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ConsoleUpdate {
    pub version: String,
    /// "downloading", "sending", "done" or "failed"
    pub stage: String,
    /// 0-1 through the stage
    pub progress: f64,
    pub message: String,
}

/// Seconds without an answer before the console is asked again, and how many times.
const FW_WAIT: f64 = 5.0;
const FW_TRIES: u32 = 3;
/// `FW NAK`s in a row (damaged pieces) before giving up.
const FW_NAKS: u32 = 10;

/// The firmware the app is sending the console (see docs/protocol.md): one piece at a time,
/// each only after the console has written the last one (on the USB-serial port, what comes
/// while it writes flash could be lost).
struct FwSend {
    version: String,
    data: std::sync::Arc<Vec<u8>>,
    /// Sent so far and acknowledged.
    acked: usize,
    /// Waiting for: `FW READY` (begun), each `FW ACK`, then `FW DONE` (ended).
    begun: bool,
    ended: bool,
    asked_at: f64,
    tries: u32,
    naks: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SessionView {
    pub key: String,
    pub name: String,
    pub volume: f64,
    pub muted: bool,
}

impl From<&Session> for SessionView {
    fn from(s: &Session) -> Self {
        SessionView {
            key: s.key.clone(),
            name: s.name.clone(),
            volume: s.volume,
            muted: s.muted,
        }
    }
}

/// One resolved fader as the windows draw it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FaderState {
    #[serde(rename = "type")]
    pub slot_type: String,
    pub label: String,
    pub name: String,
    pub keys: Vec<String>,
    pub icon_key: Option<String>,
    pub volume: f64,
    pub muted: bool,
    pub note: String,
    /// "RRGGBB": the colour the console shows for it.
    pub color: String,
    /// The colour chosen for the group or app in the settings ("" = from the icon).
    pub chosen_color: String,
    pub idle: bool,
    pub group_id: String,
    /// The song cover shown for it (`cover://<this>`), when there is one.
    pub cover: Option<String>,
}

/// What the volume overlay on the PC's screen shows after the console changed a volume or a
/// mute (a fader moved by hand, the knob, a mute button); never for changes made on the PC.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Overlay {
    pub name: String,
    /// The app whose icon it shows, or "master".
    pub icon_key: Option<String>,
    /// The window has that app's icon (else it shows a letter in `color`).
    pub has_icon: bool,
    /// "RRGGBB"
    pub color: String,
    /// 0-100
    pub volume: i64,
    pub muted: bool,
}

/// One position on a page: what the settings say it is, and what it controls right now.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FaderView {
    /// The slot from the settings (None on "More apps" pages).
    pub slot: Option<Slot>,
    /// None: nothing there right now.
    pub fader: Option<FaderState>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PageView {
    pub name: String,
    pub extra: bool,
    pub faders: Vec<FaderView>,
}

/// Everything the windows show, as JSON for the `state` event. The engine fills in `status`,
/// `connection` and `update`; the rest comes from the controller.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Snapshot {
    pub status: String,
    pub connection: Option<Connection>,
    /// "pc" or "home" (smart home mode).
    pub mode: String,
    /// A console is connected.
    pub attached: bool,
    pub console_version: Option<String>,
    pub pages: Vec<PageView>,
    /// The console's page.
    pub page: usize,
    /// Every program (not the master).
    pub sessions: Vec<SessionView>,
    pub master: Option<SessionView>,
    /// key -> value, see docs/protocol.md.
    pub console_settings: IndexMap<String, String>,
    /// wifi, ip, ha, main
    pub console_info: IndexMap<String, String>,
    /// The console answered GETSET (older firmware doesn't).
    pub settings_loaded: bool,
    pub areas: Vec<Area>,
    pub restarting: bool,
    pub update: UpdateState,
    /// A console firmware update from the app (None: none this run).
    pub console_update: Option<ConsoleUpdate>,
    /// The newest release when it's newer than the console's firmware (the engine fills it in).
    pub console_latest: Option<String>,
    /// Which audio backend reads the volumes (the engine fills it in).
    pub audio_backend: String,
    pub config: Config,
    /// "windows" or "linux".
    pub platform: String,
    /// Apps (known or playing) whose icon the window can load from `icon://<key>`.
    pub icons: Vec<String>,
    /// Collection id -> the app it controls right now (collections with none running left out).
    pub collections_running: IndexMap<String, String>,
    /// Whether the app starts at log-in (None: can't tell).
    pub autostart: Option<bool>,
}

// ---------------------------------------------------------------- the controller

pub struct Controller {
    audio: Box<dyn AudioBackend>,
    pub config: Config,
    pub icons: Box<dyn IconStore>,
    send: Option<Sink>,
    clock: Clock,
    media: MediaKeys,

    pub sessions: IndexMap<String, Session>,
    /// Order of first appearance this run.
    pub first_seen: HashMap<String, usize>,
    /// When each program last (re)appeared.
    pub appeared: HashMap<String, f64>,
    pub pages: Vec<Page>,
    pub page: usize,
    pub sent: Vec<Sent>,
    page_text: Option<String>,
    master_sent: Option<MasterSent>,
    /// What's playing (None: nothing), for the main screen.
    pub now_playing: Option<covers::NowPlaying>,
    /// The `NOW` line the console has (None: none sent to it yet).
    now_sent: Option<String>,
    /// The cover (id@size) the main screen has: None = nothing sent yet, Some(None) = none.
    now_art_sent: Option<Option<String>>,
    /// Covers on the fader screens too (`ART`). Off: they show icons.
    pub fader_covers: bool,
    /// What the volume overlay should show now (the console changed something).
    overlay: Option<Overlay>,
    /// Firmware being sent to the console: nothing else is sent meanwhile.
    fw: Option<FwSend>,
    /// The last console firmware update from the app (the engine sets the download stage).
    pub console_update: Option<ConsoleUpdate>,
    pub mode: String,
    pub console_version: Option<String>,
    icon_jobs: HashSet<String>,
    /// Apps whose icon was looked up when there was nothing to look in (not running and not
    /// known yet): looked up again once there is.
    icons_without_source: HashSet<String>,
    icon_requests: Vec<IconRequest>,
    audio_error: String,
    pub console_settings: IndexMap<String, String>,
    pub console_info: IndexMap<String, String>,
    pub settings_loaded: bool,
    pub areas: Vec<Area>,
    new_areas: Vec<Area>,
    pub restarting: bool,
    /// What the console's screens show: 0 = main, 1-4 faders.
    pub screens: BTreeMap<usize, Screen>,
    /// Goes up whenever `screens` changes.
    pub screen_version: u64,
    pub preview_wanted: bool,
    preview_sent: bool,
    status_changed: bool,
    /// Every app's song cover now (app key -> cover).
    pub covers: HashMap<String, Cover>,
    /// Seconds between two pictures sent (0: no limit; 1 over Bluetooth).
    art_gap: f64,
    /// When the last picture went.
    art_last: Option<f64>,
    /// The fader whose turn it is next when pictures wait.
    art_next: usize,
    /// Some fader waits for its picture.
    art_waiting: bool,
}

impl Controller {
    pub fn new(audio: Box<dyn AudioBackend>, config: Config, icons: Box<dyn IconStore>) -> Self {
        Controller {
            audio,
            config,
            icons,
            send: None,
            clock: Box::new(monotonic),
            media: Box::new(|action| log::info!("media key {action}: not available yet")),
            sessions: IndexMap::new(),
            first_seen: HashMap::new(),
            appeared: HashMap::new(),
            pages: Vec::new(),
            page: 0,
            sent: vec![Sent::default(); N],
            page_text: None,
            master_sent: None,
            now_playing: None,
            now_sent: None,
            now_art_sent: None,
            fader_covers: false,
            overlay: None,
            fw: None,
            console_update: None,
            mode: "pc".into(),
            console_version: None,
            icon_jobs: HashSet::new(),
            icons_without_source: HashSet::new(),
            icon_requests: Vec::new(),
            audio_error: String::new(),
            console_settings: IndexMap::new(),
            console_info: IndexMap::new(),
            settings_loaded: false,
            areas: Vec::new(),
            new_areas: Vec::new(),
            restarting: false,
            screens: BTreeMap::new(),
            screen_version: 0,
            preview_wanted: false,
            preview_sent: false,
            status_changed: false,
            covers: HashMap::new(),
            art_gap: 0.0,
            art_last: None,
            art_next: 0,
            art_waiting: false,
        }
    }

    /// Use another clock (tests).
    pub fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    /// What presses media keys for buttons 5 and up.
    pub fn with_media(mut self, media: MediaKeys) -> Self {
        self.media = media;
        self
    }

    // ------------------------------------------------------------ connection

    /// New connection: everything gets sent again.
    pub fn attach(&mut self, send: Sink) {
        self.send = Some(send);
        self.sent = vec![Sent::default(); N];
        self.page_text = None;
        self.master_sent = None;
        self.now_sent = None;
        self.now_art_sent = None;
        self.console_version = None;
        self.console_settings = IndexMap::new();
        self.console_info = IndexMap::new();
        self.settings_loaded = false;
        self.areas = Vec::new();
        self.new_areas = Vec::new();
        self.restarting = false;
        self.screens = BTreeMap::new();
        self.screen_version += 1;
        self.preview_sent = false;
        self.art_last = None;
        self.art_next = 0;
        self.art_waiting = false;
    }

    pub fn detach(&mut self) {
        self.send = None;
        self.art_waiting = false;
        if self.fw.is_some() {
            self.fw_failed("the link dropped (the console keeps its firmware)");
        }
    }

    /// Seconds between two pictures (`ART` with pixels) on this link: 1 over Bluetooth, so
    /// covers don't crowd out the rest, 0 (no limit) over USB.
    pub fn set_art_gap(&mut self, secs: f64) {
        self.art_gap = if secs.is_finite() { secs.max(0.0) } else { 0.0 };
    }

    /// When (on the controller's clock) a picture that waits may go: call [`Controller::sync`]
    /// then. None when nothing waits.
    pub fn art_due(&self) -> Option<f64> {
        if !self.art_waiting || self.send.is_none() {
            return None;
        }
        Some(self.art_last.map_or(0.0, |t| t + self.art_gap))
    }

    pub fn attached(&self) -> bool {
        self.send.is_some()
    }

    fn send(&mut self, line: &str) {
        if let Some(send) = &mut self.send {
            log::debug!("> {}", line.chars().take(120).collect::<String>());
            send(line);
        }
    }

    /// True once after the console said something the status line shows (HELLO, MODE, RESTART).
    pub fn take_status_changed(&mut self) -> bool {
        std::mem::take(&mut self.status_changed)
    }

    // ------------------------------------------------------------ firmware from the app

    /// Firmware is being sent to the console.
    pub fn fw_busy(&self) -> bool {
        self.fw.is_some()
    }

    /// Sends `data` (an app image) to the console to install; see docs/protocol.md.
    pub fn send_firmware(&mut self, version: &str, data: std::sync::Arc<Vec<u8>>) {
        if self.send.is_none() {
            self.console_update = Some(ConsoleUpdate {
                version: version.into(),
                stage: "failed".into(),
                message: "The console isn't connected.".into(),
                ..ConsoleUpdate::default()
            });
            return;
        }
        log::info!(
            "sending firmware {version} to the console ({} bytes)",
            data.len()
        );
        self.console_update = Some(ConsoleUpdate {
            version: version.into(),
            stage: "sending".into(),
            progress: 0.0,
            message: String::new(),
        });
        self.fw = Some(FwSend {
            version: version.into(),
            data,
            acked: 0,
            begun: false,
            ended: false,
            asked_at: (self.clock)(),
            tries: 0,
            naks: 0,
        });
        self.fw_ask();
    }

    /// (Again) what the console is waiting for: the start, the next piece or the end.
    fn fw_ask(&mut self) {
        let Some(fw) = &mut self.fw else { return };
        fw.asked_at = (self.clock)();
        let line = if !fw.begun {
            protocol::fw_begin(fw.data.len(), &fw.version)
        } else if fw.acked < fw.data.len() {
            let end = (fw.acked + protocol::FW_CHUNK).min(fw.data.len());
            protocol::fw_data(fw.acked, &fw.data[fw.acked..end])
        } else {
            fw.ended = true;
            protocol::fw_end()
        };
        self.send(&line);
    }

    /// `FW READY`, `FW ACK <n>`, `FW NAK <n>`, `FW DONE` or `FW ERR <why>` from the console.
    fn fw_answer(&mut self, args: &[String]) {
        let Some(fw) = &mut self.fw else { return };
        let n = args.get(1).and_then(|a| a.parse::<usize>().ok());
        match args[0].as_str() {
            "READY" => {
                fw.begun = true;
                fw.tries = 0;
                self.fw_ask();
            }
            "ACK" => {
                let Some(n) = n.filter(|&n| n > fw.acked && n <= fw.data.len()) else {
                    return;
                };
                fw.acked = n;
                fw.tries = 0;
                fw.naks = 0;
                let progress = n as f64 / fw.data.len() as f64;
                if let Some(u) = &mut self.console_update {
                    u.progress = progress;
                }
                self.fw_ask();
            }
            "NAK" => {
                // a piece came damaged (or out of turn): again from where the console is
                fw.naks += 1;
                if fw.naks > FW_NAKS {
                    self.fw_failed("too many pieces arrived damaged");
                    return;
                }
                if let Some(n) = n.filter(|&n| n <= fw.data.len()) {
                    fw.acked = n;
                }
                self.fw_ask();
            }
            "DONE" => {
                let version = fw.version.clone();
                log::info!("the console installed firmware {version}; it restarts");
                self.fw = None;
                self.console_update = Some(ConsoleUpdate {
                    version: version.clone(),
                    stage: "done".into(),
                    progress: 1.0,
                    message: format!("Installed {version}. The console is restarting."),
                });
            }
            "ERR" => {
                let why = args[1..].join(" ");
                self.fw_failed(&format!("the console said: {why}"));
            }
            _ => {}
        }
    }

    fn fw_failed(&mut self, why: &str) {
        let Some(fw) = self.fw.take() else { return };
        log::warn!("console firmware update failed: {why}");
        self.console_update = Some(ConsoleUpdate {
            version: fw.version,
            stage: "failed".into(),
            progress: 0.0,
            message: format!("The update didn't go through: {why}."),
        });
        if self.send.is_some() {
            self.send(&protocol::fw_abort());
            self.sync(); // everything that changed meanwhile
        }
    }

    /// Asks again what got no answer in [`FW_WAIT`] seconds; gives up after [`FW_TRIES`].
    pub fn fw_tick(&mut self) {
        let now = (self.clock)();
        let Some(fw) = &mut self.fw else { return };
        if now - fw.asked_at < FW_WAIT {
            return;
        }
        fw.tries += 1;
        if fw.tries > FW_TRIES {
            let why = if fw.begun {
                "the console stopped answering"
            } else {
                "the console didn't answer (its firmware may be too old to be updated from the app)"
            };
            self.fw_failed(why);
            return;
        }
        if fw.ended {
            fw.ended = false; // FWEND again (installing takes a moment; asking twice is harmless)
        }
        self.fw_ask();
    }

    /// What the volume overlay should show, once after the console changed a volume or a mute.
    pub fn take_overlay(&mut self) -> Option<Overlay> {
        self.overlay.take()
    }

    /// The overlay for what fader `i` (0-3) controls, as it is now (at `volume` if given: a
    /// hand move isn't in the faders' state until the next read).
    fn overlay_fader(&mut self, i: usize, volume: Option<i64>) {
        let Some(r) = self.visible().get(i).cloned().flatten() else {
            return;
        };
        if r.idle() {
            return;
        }
        if r.keys.iter().all(|k| k == MASTER) {
            self.overlay_master();
            return;
        }
        let has_icon = r
            .icon_key
            .as_deref()
            .is_some_and(|k| self.icons.get(k).is_some());
        self.overlay = Some(Overlay {
            name: r.name.clone(),
            icon_key: r.icon_key.clone(),
            has_icon,
            color: format!("{:06X}", self.color_of(&r)),
            volume: volume
                .unwrap_or_else(|| py::round(r.volume * 100.0))
                .clamp(0, 100),
            muted: r.muted,
        });
    }

    /// The overlay for the master volume, as it is now.
    fn overlay_master(&mut self) {
        let Some(m) = self.sessions.get(MASTER) else {
            return;
        };
        let color = self
            .config
            .colors
            .get(MASTER)
            .and_then(|c| py::hex24(c.trim_start_matches('#')))
            .unwrap_or(MASTER_COLOR);
        self.overlay = Some(Overlay {
            name: "Master volume".into(),
            icon_key: Some(MASTER.into()),
            has_icon: false,
            color: format!("{color:06X}"),
            volume: py::round(m.volume * 100.0).clamp(0, 100),
            muted: m.muted,
        });
    }

    // ------------------------------------------------------------ PC side

    /// Read the PC's volumes, work out the faders and update the console where something changed.
    pub fn refresh(&mut self) {
        let result = self.audio.sessions();
        self.refresh_with(result);
    }

    /// [`Controller::refresh`] with the volumes already read (by the engine, on the audio thread).
    pub fn refresh_with(&mut self, result: Result<Vec<Session>, AudioError>) {
        match result {
            Err(e) => {
                // e.g. no output device: say so once, not three times a second
                let msg = format!("reading volumes failed: {e}");
                if msg != self.audio_error {
                    log::warn!("{msg}");
                    self.audio_error = msg;
                }
            }
            Ok(sessions) => {
                self.audio_error.clear();
                self.set_sessions(sessions);
                self.sync();
            }
        }
    }

    pub fn set_sessions(&mut self, sessions: Vec<Session>) {
        let now = (self.clock)();
        let current: IndexMap<String, Session> =
            sessions.into_iter().map(|s| (s.key.clone(), s)).collect();
        for k in current.keys() {
            if !self.sessions.contains_key(k) {
                self.appeared.insert(k.clone(), now); // (re)started: newest for collections
            }
            let next = self.first_seen.len();
            self.first_seen.entry(k.clone()).or_insert(next);
        }
        self.sessions = current;
        self.remember();
    }

    /// Keep a list of every app seen, so it can be put on a fader while it isn't running.
    fn remember(&mut self) {
        let mut changed: Vec<(String, KnownApp)> = Vec::new();
        for s in self.sessions.values() {
            if s.key == MASTER {
                continue;
            }
            let info = [
                ("name", s.name.as_str()),
                ("path", s.path.as_deref().unwrap_or("")),
                ("icon", s.icon_source.as_deref().unwrap_or("")),
            ];
            let old = self.config.known_apps.get(&s.key);
            let differs = |k: &str, v: &str| {
                !v.is_empty() && old.and_then(|o| o.0.get(k)) != Some(&Value::String(v.into()))
            };
            if old.is_none() || info.iter().any(|(k, v)| differs(k, v)) {
                let mut merged = old.cloned().unwrap_or_default();
                for (k, v) in info.iter().filter(|(_, v)| !v.is_empty()) {
                    merged.0.insert(k.to_string(), Value::String(v.to_string()));
                }
                changed.push((s.key.clone(), merged));
            }
        }
        if !changed.is_empty() {
            self.config.known_apps.extend(changed);
            self.config.save();
        }
    }

    fn resolve(&mut self) {
        self.pages = layout::resolve(
            &self.config,
            &self.sessions,
            &self.first_seen,
            &self.appeared,
        );
        self.page = self.page.min(self.pages.len().saturating_sub(1));
    }

    /// The colour the console shows for a fader.
    pub fn color_of(&self, r: &Resolved) -> u32 {
        let icon_key = r.icon_key.as_deref().unwrap_or("");
        let chosen = self.config.colors.get(icon_key).map_or("", String::as_str);
        for c in [r.color.as_str(), chosen] {
            if !c.is_empty() {
                if let Some(rgb) = py::hex24(c.trim_start_matches('#')) {
                    return rgb;
                }
            }
        }
        if r.slot_type == "master" {
            return MASTER_COLOR;
        }
        if let Some(color) = r
            .icon_key
            .as_deref()
            .and_then(|k| self.icons.get(k))
            .and_then(|i| i.color)
        {
            return color;
        }
        let pick = [r.group_id.as_str(), icon_key, r.name.as_str()]
            .into_iter()
            .find(|s| !s.is_empty())
            .unwrap_or("");
        fallback_color(pick)
    }

    /// Ask for an app's icon to be looked up; the faders are updated when it's found.
    pub fn want_icon(&mut self, key: Option<&str>) {
        let Some(key) = key.filter(|k| !k.is_empty()) else {
            return;
        };
        if key == MASTER || self.icon_jobs.contains(key) {
            return;
        }
        let known = self.config.known_apps.get(key);
        let source = [
            self.sessions
                .get(key)
                .and_then(|s| s.icon_source.as_deref()),
            known.and_then(|a| a.get("icon")),
            known.and_then(|a| a.get("path")),
        ]
        .into_iter()
        .flatten()
        .find(|s| !s.is_empty())
        .map(str::to_string);
        // an app shown before it ever ran (e.g. at a connection made before the first audio
        // read) has no icon to find yet: look again once it runs (the Python app never does)
        if self.icons.known(key) && !(source.is_some() && self.icons_without_source.remove(key)) {
            return;
        }
        if source.is_none() {
            self.icons_without_source.insert(key.to_string());
        }
        self.icon_jobs.insert(key.to_string());
        self.icon_requests.push(IconRequest {
            key: key.to_string(),
            source,
        });
    }

    /// The icon lookups asked for since the last call.
    pub fn take_icon_requests(&mut self) -> Vec<IconRequest> {
        std::mem::take(&mut self.icon_requests)
    }

    /// An icon lookup finished (`info` None: the app has no icon).
    pub fn icon_loaded(&mut self, key: &str, info: Option<crate::icons::IconInfo>) {
        self.icons.insert(key, info);
        self.icon_jobs.remove(key);
        self.sync();
    }

    /// The faders on the console's page.
    pub fn visible(&self) -> Vec<Option<Resolved>> {
        self.pages
            .get(self.page)
            .map_or_else(|| vec![None; N], |p| p.faders.clone())
    }

    /// Work out the faders again and send the console whatever changed.
    pub fn sync(&mut self) {
        self.resolve();
        let wanted: Vec<String> = self
            .pages
            .iter()
            .flat_map(|p| p.faders.iter().flatten())
            .filter_map(|r| r.icon_key.clone())
            .collect();
        for key in wanted {
            self.want_icon(Some(&key));
        }
        if self.send.is_none() || self.fw.is_some() {
            return; // nothing else while firmware goes (it's all sent again after)
        }
        let page = self.pages[self.page].clone();
        let sub = if self.pages.len() > 1 {
            format!("page {} of {}", self.page + 1, self.pages.len())
        } else {
            String::new()
        };
        let text = protocol::page(&page.name, &sub);
        if self.page_text.as_deref() != Some(text.as_str()) {
            self.page_text = Some(text.clone());
            self.send(&text);
        }
        self.send_master();
        self.send_now_playing();

        let now = (self.clock)();
        for (i, r) in page.faders.iter().enumerate() {
            let n = i + 1;
            let Some(r) = r else {
                if !self.sent[i].cleared {
                    self.sent[i] = Sent {
                        cleared: true,
                        ..Sent::default()
                    };
                    self.send(&protocol::clear(n));
                }
                continue;
            };
            let icon = r
                .icon_key
                .as_deref()
                .and_then(|k| self.icons.get(k))
                .map(|info| info.id.clone());
            let mut vol = py::round(r.volume * 100.0).clamp(0, 100);
            let ident = r.ident();
            let old = &self.sent[i];
            let same = old.ident == ident;
            let hand = if same { old.hand_until } else { 0.0 };
            if same && now < hand {
                vol = old.volume; // keep the hand-set value while it settles
            }
            if !same || old.name != r.name || old.icon != icon || old.idle != r.idle() {
                self.sent[i] = Sent {
                    ident,
                    name: r.name.clone(),
                    icon: icon.clone(),
                    volume: vol,
                    muted: Some(r.muted),
                    idle: r.idle(),
                    note: String::new(),
                    color: None,
                    cleared: false,
                    hand_until: hand,
                    // the console keeps the cover only if the name and the icon stay the same
                    art: if old.name == r.name && old.icon == icon {
                        old.art.clone()
                    } else {
                        None
                    },
                };
                let shown = if r.idle() { None } else { Some(vol) };
                self.send(&protocol::channel(
                    n,
                    icon.as_deref(),
                    shown,
                    r.muted,
                    &r.name,
                ));
            } else {
                if !r.idle() && vol != old.volume && now >= old.hand_until {
                    self.sent[i].volume = vol;
                    self.send(&protocol::volume(n, vol));
                }
                if Some(r.muted) != self.sent[i].muted {
                    self.sent[i].muted = Some(r.muted);
                    self.send(&protocol::mute(n, r.muted));
                }
            }
            if r.note != self.sent[i].note {
                self.sent[i].note = r.note.clone();
                self.send(&protocol::note(n, &r.note));
            }
            let color = self.color_of(r);
            if Some(color) != self.sent[i].color {
                self.sent[i].color = Some(color);
                self.send(&protocol::color(n, color));
            }
        }
        self.sync_art(&page.faders, now);
    }

    /// The song covers have changed (app key -> its cover now, None: it has none any more).
    pub fn set_covers(&mut self, updates: covers::CoverUpdates) {
        for (key, cover) in updates {
            match cover {
                Some(c) => self.covers.insert(key, c),
                None => self.covers.remove(&key),
            };
        }
        self.sync();
    }

    /// What's playing has changed (None: nothing is).
    pub fn set_now_playing(&mut self, now: Option<covers::NowPlaying>) {
        self.now_playing = now;
        self.sync();
    }

    /// The size of the main screen's cover: 64 over Bluetooth (pictures are slow there), else
    /// what fits the console's main screen.
    fn now_art_size(&self) -> usize {
        if self.art_gap > 0.0 {
            return crate::icons::SIZE;
        }
        match self.console_info.get("main").map(String::as_str) {
            Some("320x480") => covers::MAIN_LARGE,
            _ => covers::MAIN_SMALL,
        }
    }

    /// Keep the main screen's song, artist and cover up to date (see the module's notes).
    fn send_now_playing(&mut self) {
        let playing = if self.config.show_covers {
            self.now_playing.clone()
        } else {
            None
        };
        let line = protocol::now(
            playing
                .as_ref()
                .map(|n| (n.title.as_str(), n.artist.as_str())),
        );
        if self.now_sent.as_deref() != Some(line.as_str()) {
            // a console that was never told anything has nothing to clear
            if self.now_sent.is_some() || line != protocol::now(None) {
                self.send(&line);
            }
            self.now_sent = Some(line);
        }
        let size = self.now_art_size();
        let cover = playing.and_then(|n| n.cover);
        let want = cover.as_ref().map(|c| format!("{}@{size}", c.id));
        if self.now_art_sent.as_ref() != Some(&want) {
            match &cover {
                Some(c) => self.send(&protocol::now_art(size, Some(c.at_size(size)))),
                None if matches!(self.now_art_sent, Some(Some(_))) => {
                    self.send(&protocol::now_art(size, None))
                }
                None => {}
            }
            self.now_art_sent = Some(want);
        }
    }

    /// The cover a fader shows, and whose it is; see the module's notes.
    pub fn art_for<'a>(&'a self, r: &'a Resolved) -> Option<(&'a str, &'a Cover)> {
        if !self.fader_covers || !self.config.show_covers || r.slot_type == "master" {
            return None;
        }
        r.icon_key
            .iter()
            .chain(r.keys.iter())
            .filter(|k| k.as_str() != MASTER)
            .find_map(|k| self.covers.get(k).map(|c| (k.as_str(), c)))
    }

    /// Song covers (`ART`) for the faders on the console's page, after their `CH`.
    fn sync_art(&mut self, faders: &[Option<Resolved>], now: f64) {
        let mut waiting: Vec<(usize, Cover)> = Vec::new();
        for (i, r) in faders.iter().enumerate() {
            let Some(r) = r else { continue };
            let want = self.art_for(r).map(|(_, c)| c.clone());
            match want {
                None if self.sent[i].art.is_some() => {
                    self.sent[i].art = None;
                    self.send(&protocol::art(i + 1, None));
                }
                Some(c) if self.sent[i].art.as_deref() != Some(c.id.as_str()) => {
                    waiting.push((i, c));
                }
                _ => {}
            }
        }
        // a millisecond's leeway so a wake-up right on time isn't taken for an early one
        let ready = self.art_gap <= 0.0
            || self
                .art_last
                .is_none_or(|t| now + 0.001 >= t + self.art_gap);
        if ready && !waiting.is_empty() {
            let take = if self.art_gap <= 0.0 {
                waiting.len()
            } else {
                1
            };
            let next = self.art_next;
            waiting.sort_by_key(|(i, _)| (i + N - next) % N);
            for (i, c) in waiting.drain(..take) {
                self.sent[i].art = Some(c.id.clone());
                self.send(&protocol::art(i + 1, Some(&c.pixels)));
                self.art_last = Some(now);
                self.art_next = (i + 1) % N;
            }
        }
        self.art_waiting = !waiting.is_empty();
    }

    /// Keep the main screen's master dial up to date (only while the knob sets the master volume).
    fn send_master(&mut self) {
        let want = match self.sessions.get(MASTER) {
            Some(m) if self.config.knob == "master" => {
                MasterSent::On(py::round(m.volume * 100.0).clamp(0, 100), m.muted)
            }
            _ => MasterSent::Off,
        };
        if Some(want) == self.master_sent {
            return;
        }
        if self.master_sent.is_none() && want == MasterSent::Off {
            self.master_sent = Some(want); // never turned it on for this console
            return;
        }
        self.master_sent = Some(want);
        let line = match want {
            MasterSent::Off => protocol::master(None, false),
            MasterSent::On(v, muted) => protocol::master(Some(v), muted),
        };
        self.send(&line);
    }

    /// The knob was turned: master volume up / down.
    pub fn turn_master(&mut self, clicks: i64) {
        let Some(m) = self.sessions.get(MASTER) else {
            return;
        };
        if clicks == 0 {
            return;
        }
        let step = if self.config.knob_step == 0 {
            2
        } else {
            self.config.knob_step
        }
        .clamp(1, 20);
        let value = py::round(m.volume * 100.0)
            .saturating_add(clicks.saturating_mul(step))
            .clamp(0, 100);
        self.apply_master(value);
    }

    /// The master volume from the window (0-100): the same as turning the knob to it.
    pub fn set_master(&mut self, value: i64) {
        if self.sessions.contains_key(MASTER) {
            self.apply_master(value.clamp(0, 100));
        }
    }

    /// Set the master volume, show it on the main screen's dial and on any fader showing it.
    fn apply_master(&mut self, value: i64) {
        if let Some(m) = self.sessions.get_mut(MASTER) {
            m.volume = value as f64 / 100.0;
        }
        if let Err(e) = self.audio.set_volume(MASTER, value as f64 / 100.0) {
            log::warn!("set master volume failed: {e}");
        }
        self.send_master();
        // a fader showing the master volume follows too
        for (i, r) in self.visible().iter().enumerate() {
            if let Some(r) = r {
                if r.keys.iter().any(|k| k == MASTER) && !r.idle() {
                    self.sent[i].volume = value;
                    self.send(&protocol::volume(i + 1, value));
                }
            }
        }
    }

    fn knob(&mut self, clicks: i64, pressed: bool) {
        // knob "master": turn = master volume, press + turn = pages; "pages": the other way round
        if (self.config.knob == "master") != pressed {
            self.turn_master(clicks);
            if clicks != 0 {
                self.overlay_master();
            }
        } else {
            self.turn_page(clicks);
        }
    }

    // ------------------------------------------------------------ console side

    pub fn handle_line(&mut self, line: &str) {
        let Some(msg) = protocol::parse(line) else {
            return;
        };
        log::debug!("< {}", line.chars().take(120).collect::<String>());
        let args = &msg.args;
        match msg.kind.as_str() {
            "HELLO" if args.first().is_some_and(|a| a == "FaderConsole") => {
                self.console_version = Some(args.get(1).cloned().unwrap_or_else(|| "?".into()));
                self.master_sent = None; // a console that (re)started has no dial yet
                self.now_sent = None; // nor what's playing
                self.now_art_sent = None;
                self.status_changed = true;
                self.send(&protocol::get_settings()); // older firmware ignores these
                self.send(&protocol::get_areas());
                if self.preview_wanted {
                    self.set_preview(true);
                }
                self.send_now_playing();
            }
            "SET" if !args.is_empty() => {
                self.console_settings
                    .insert(args[0].clone(), args[1..].join(" "));
            }
            "INFO" if !args.is_empty() => {
                // in the log: a crash or a power dip, the memory left, update checks that fail
                let value = args[1..].join(" ");
                match args[0].as_str() {
                    "reset" => log::info!("the console last started from: {value}"),
                    "heap" => log::info!("the console's memory: {value}"),
                    "update" if self.console_info.get("update") != Some(&value) => {
                        log::info!("the console's update check: {value}")
                    }
                    "ble" if self.console_info.get("ble") != Some(&value) => {
                        log::info!("the console's Bluetooth: {value}")
                    }
                    _ => {}
                }
                let old = self
                    .console_info
                    .insert(args[0].clone(), args[1..].join(" "));
                // the main screen's size decides the size of its cover
                if args[0] == "main"
                    && old.as_deref() != self.console_info.get("main").map(|v| v.as_str())
                {
                    self.send_now_playing();
                }
            }
            "SETEND" => self.settings_loaded = true,
            "FW" if !args.is_empty() => self.fw_answer(args),
            // the console lost what it showed (a long silence, or it restarted while the link
            // stayed up): everything again, as for a new connection
            "SENDALL" => {
                log::info!("the console asked for everything again");
                self.sent = vec![Sent::default(); N];
                self.page_text = None;
                self.master_sent = None;
                self.now_sent = None;
                self.now_art_sent = None;
                if self.preview_wanted {
                    self.preview_sent = false;
                    self.set_preview(true);
                }
                self.sync();
            }
            "RESTART" => {
                self.restarting = true;
                self.status_changed = true;
            }
            "AREA" if args.len() >= 2 => {
                let name = args[2..].join(" ");
                self.new_areas.push(Area {
                    id: args[0].clone(),
                    hidden: args[1] == "1",
                    name: if name.is_empty() {
                        args[0].clone()
                    } else {
                        name
                    },
                });
            }
            "AREAEND" => self.areas = std::mem::take(&mut self.new_areas),
            "SCR" if args.len() >= 4 => {
                let (n, w, h) = (msg.int_arg(0, -1), msg.int_arg(1, 0), msg.int_arg(2, 0));
                let area = w as i128 * h as i128;
                let ok = (0..=N as i64).contains(&n) && 0 < area && area <= 320 * 480;
                if let Some(pixels) = ok
                    .then(|| protocol::decode_screen(w, h, &args[3]))
                    .flatten()
                {
                    self.screens.insert(
                        n as usize,
                        Screen {
                            width: w,
                            height: h,
                            pixels,
                        },
                    );
                    self.screen_version += 1;
                }
            }
            "MODE" if !args.is_empty() => {
                self.mode = args[0].clone();
                self.status_changed = true;
            }
            "FADER" => self.fader(msg.int_arg(0, 0), msg.int_arg(1, 0)),
            "ENC" => self.knob(msg.int_arg(0, 0), false),
            "ENCP" => self.knob(msg.int_arg(0, 0), true),
            "ENCBTN" => {
                self.toggle_mute(&[MASTER.to_string()]);
                self.overlay_master();
            }
            "BTN" => {
                if msg.int_arg(1, 0) == 1 {
                    self.button(msg.int_arg(0, 0));
                }
            }
            "NEEDICON" if !args.is_empty() => {
                let id = &args[0];
                let line = self
                    .icons
                    .pixels(id)
                    .filter(|px| !px.is_empty())
                    .map(|px| protocol::icon(id, px));
                match line {
                    Some(Ok(line)) => self.send(&line),
                    Some(Err(e)) => log::warn!("icon {id}: {e}"),
                    None => {}
                }
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------ console settings (from the window)

    /// Change a console setting: shown at once, then sent. The Home Assistant token itself is
    /// never kept: it shows as `1` (set) or `0` (cleared with `-`).
    pub fn change_setting(&mut self, key: &str, value: SettingValue) {
        // secrets are never shown: only whether one is set (as the console answers)
        let secret = key == "haToken" || key == "wifiPass";
        let blank = matches!(&value, SettingValue::Text(t) if t.is_empty() || t == "-");
        let shown = if secret && !blank {
            "1".to_string()
        } else {
            value.as_text()
        };
        let cleared = matches!(&value, SettingValue::Text(t) if t == "-");
        let stored = if secret && cleared {
            "0".to_string()
        } else {
            shown
        };
        self.console_settings.insert(key.to_string(), stored);
        self.send(&protocol::set_setting(key, &value));
    }

    /// Ask the console to check for new firmware now (and install it); it answers `INFO update`.
    pub fn check_console_updates(&mut self) {
        if self.send.is_none() {
            return;
        }
        self.console_info
            .insert("update".into(), "Checking for updates...".into());
        self.send(&protocol::update());
    }

    pub fn reload_console_settings(&mut self) {
        self.send(&protocol::get_settings());
        self.send(&protocol::get_areas());
    }

    /// Turn the console's screen previews on or off (sent only when that changes).
    pub fn set_preview(&mut self, on: bool) {
        self.preview_wanted = on;
        if self.send.is_none() || on == self.preview_sent {
            return;
        }
        self.preview_sent = on;
        self.send(&protocol::preview(on));
        if !on {
            self.screens = BTreeMap::new();
            self.screen_version += 1;
        }
    }

    /// Set the volume of every key; stops at the first failure, like the Python app.
    fn apply_volume(&mut self, keys: &[String], value: f64) {
        for key in keys {
            if let Err(e) = self.audio.set_volume(key, value) {
                log::warn!("set volume failed: {e}");
                break;
            }
        }
    }

    /// Fader n was moved by hand.
    fn fader(&mut self, n: i64, value: i64) {
        if !(1..=N as i64).contains(&n) {
            return;
        }
        let i = n as usize - 1;
        let Some(r) = self.visible()[i].clone() else {
            return;
        };
        if r.idle() {
            return;
        }
        let value = value.clamp(0, 100);
        self.sent[i].volume = value;
        self.sent[i].hand_until = (self.clock)() + HAND_HOLD;
        for key in &r.keys {
            if let Some(s) = self.sessions.get_mut(key) {
                s.volume = value as f64 / 100.0;
            }
        }
        self.apply_volume(&r.keys, value as f64 / 100.0);
        self.overlay_fader(i, Some(value));
    }

    /// The fader was dragged in the settings window: set the volume (the motor fader follows).
    pub fn set_from_window(&mut self, page: i64, fader: i64, value: i64) {
        if !(0..self.pages.len() as i64).contains(&page) || !(0..N as i64).contains(&fader) {
            return;
        }
        let Some(r) = self.pages[page as usize].faders[fader as usize].clone() else {
            return;
        };
        if r.idle() {
            return;
        }
        let value = value.clamp(0, 100);
        let keys: Vec<String> = r
            .keys
            .iter()
            .filter(|k| self.sessions.contains_key(*k))
            .cloned()
            .collect();
        for k in &keys {
            self.sessions[k].volume = value as f64 / 100.0;
        }
        self.apply_volume(&keys, value as f64 / 100.0);
        self.sync();
    }

    pub fn turn_page(&mut self, steps: i64) {
        if steps != 0 {
            self.go_to_page((self.page as i64).saturating_add(steps));
        }
    }

    pub fn go_to_page(&mut self, index: i64) {
        let new = index.min(self.pages.len() as i64 - 1).max(0) as usize;
        if new != self.page {
            self.page = new;
            self.sync();
        }
    }

    /// Mute all of `keys`, or unmute them all if every one is muted already.
    pub fn toggle_mute(&mut self, keys: &[String]) {
        let found: Vec<String> = keys
            .iter()
            .filter(|k| self.sessions.contains_key(*k))
            .cloned()
            .collect();
        if found.is_empty() {
            return;
        }
        let muted = !found.iter().all(|k| self.sessions[k].muted);
        for k in &found {
            self.sessions[k].muted = muted;
        }
        for k in &found {
            if let Err(e) = self.audio.set_mute(k, muted) {
                log::warn!("mute failed: {e}");
                break;
            }
        }
        self.sync();
    }

    fn button(&mut self, n: i64) {
        if (1..=N as i64).contains(&n) {
            if let Some(r) = &self.visible()[n as usize - 1] {
                self.toggle_mute(&r.keys);
                self.overlay_fader(n as usize - 1, None);
            }
            return;
        }
        let action = self
            .config
            .buttons
            .get(&n.to_string())
            .cloned()
            .unwrap_or_default();
        match action.as_str() {
            "mute_master" => {
                self.toggle_mute(&[MASTER.to_string()]);
                self.overlay_master();
            }
            "page_next" => self.turn_page(1),
            "page_previous" => self.turn_page(-1),
            "" => {}
            other => (self.media)(other),
        }
    }

    // ------------------------------------------------------------ for the windows

    /// Everything the windows show (the engine adds status, connection and update state).
    pub fn snapshot(&self) -> Snapshot {
        let pages = self
            .pages
            .iter()
            .enumerate()
            .map(|(pi, p)| PageView {
                name: p.name.clone(),
                extra: p.extra,
                faders: p
                    .faders
                    .iter()
                    .enumerate()
                    .map(|(fi, r)| FaderView {
                        slot: if p.extra {
                            None
                        } else {
                            self.config
                                .pages
                                .get(pi)
                                .and_then(|cp| cp.faders.get(fi))
                                .cloned()
                        },
                        fader: r.as_ref().map(|r| FaderState {
                            slot_type: r.slot_type.clone(),
                            label: r.label.clone(),
                            name: r.name.clone(),
                            keys: r.keys.clone(),
                            icon_key: r.icon_key.clone(),
                            volume: r.volume,
                            muted: r.muted,
                            note: r.note.clone(),
                            color: format!("{:06X}", self.color_of(r)),
                            chosen_color: r.color.clone(),
                            idle: r.idle(),
                            group_id: r.group_id.clone(),
                            cover: self.art_for(r).map(|(k, c)| covers::web_name(k, c)),
                        }),
                    })
                    .collect(),
            })
            .collect();
        Snapshot {
            status: String::new(),
            connection: None,
            mode: self.mode.clone(),
            attached: self.attached(),
            console_version: self.console_version.clone(),
            pages,
            page: self.page,
            sessions: self
                .sessions
                .values()
                .filter(|s| s.key != MASTER)
                .map(SessionView::from)
                .collect(),
            master: self.sessions.get(MASTER).map(SessionView::from),
            console_settings: self.console_settings.clone(),
            console_info: self.console_info.clone(),
            settings_loaded: self.settings_loaded,
            areas: self.areas.clone(),
            restarting: self.restarting,
            update: UpdateState::default(),
            console_update: self.console_update.clone(),
            console_latest: None,
            audio_backend: String::new(),
            config: self.config.clone(),
            platform: if cfg!(windows) { "windows" } else { "linux" }.into(),
            icons: self.icon_keys(),
            collections_running: self.collections_running(),
            autostart: None,
        }
    }

    /// Known and playing apps that have an icon.
    fn icon_keys(&self) -> Vec<String> {
        let mut keys: Vec<String> = self
            .config
            .known_apps
            .keys()
            .chain(self.sessions.keys())
            .filter(|k| self.icons.get(k).is_some())
            .cloned()
            .collect();
        keys.sort();
        keys.dedup();
        keys
    }

    /// What each collection controls right now, by the same rule as its fader.
    fn collections_running(&self) -> IndexMap<String, String> {
        let hidden: HashSet<String> = self
            .config
            .hidden
            .iter()
            .map(|h| h.to_lowercase())
            .collect();
        self.config
            .collections
            .iter()
            .filter_map(|g| {
                layout::collection_pick(g, &self.sessions, &hidden, &self.appeared)
                    .map(|s| (g.id.clone(), s.key.clone()))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use base64::Engine as _;
    use serde_json::json;

    use super::*;
    use crate::audio::FakeAudio;
    use crate::icons::{IconInfo, MemoryIconStore};

    /// The lines sent to the console.
    #[derive(Clone, Default)]
    struct Lines(Arc<Mutex<Vec<String>>>);

    impl Lines {
        fn sink(&self) -> Sink {
            let lines = self.0.clone();
            Box::new(move |line| lines.lock().unwrap().push(line.to_string()))
        }
        fn all(&self) -> Vec<String> {
            self.0.lock().unwrap().clone()
        }
        fn clear(&self) {
            self.0.lock().unwrap().clear();
        }
        fn kind(&self, kind: &str) -> Vec<String> {
            let prefix = format!("{kind} ");
            self.all()
                .into_iter()
                .filter(|l| l.starts_with(&prefix))
                .collect()
        }
        fn has(&self, line: &str) -> bool {
            self.all().iter().any(|l| l == line)
        }
        fn count(&self, line: &str) -> usize {
            self.all().iter().filter(|l| *l == line).count()
        }
    }

    /// A clock the test moves by hand.
    #[derive(Clone)]
    struct FakeClock(Arc<Mutex<f64>>);

    impl FakeClock {
        fn now(&self) -> f64 {
            *self.0.lock().unwrap()
        }
        fn advance(&self, secs: f64) {
            *self.0.lock().unwrap() += secs;
        }
    }

    const APPS: [(&str, &str, f64); 6] = [
        (MASTER, "Master", 0.5),
        ("spotify.exe", "Spotify", 0.8),
        ("discord.exe", "Discord", 0.3),
        ("chrome.exe", "Chrome", 1.0),
        ("game.exe", "Game", 0.6),
        ("obs64.exe", "Obs64", 0.2),
    ];

    /// Master on fader 1, as the default was before the knob took over the master volume.
    fn old_default_pages() -> Vec<crate::config::Page> {
        vec![crate::config::Page::new(
            "Main",
            vec![Slot::master(), Slot::auto(), Slot::auto(), Slot::auto()],
        )]
    }

    struct T {
        c: Controller,
        fake: FakeAudio,
        sent: Lines,
        clock: FakeClock,
    }

    fn make_with(apps: &[(&str, &str, f64)], setup: impl FnOnce(&mut Config)) -> T {
        let fake = FakeAudio::new(apps.iter().map(|(k, n, v)| Session::new(k, n, *v, false)));
        let mut store = MemoryIconStore::new();
        for (k, _, _) in apps {
            store.insert(k, None); // pretend icon lookups already ran (no app has an icon)
        }
        let mut cfg = Config {
            pages: old_default_pages(),
            ..Config::default()
        };
        setup(&mut cfg);
        let clock = FakeClock(Arc::new(Mutex::new(1000.0)));
        let c2 = clock.clone();
        let mut c = Controller::new(Box::new(fake.clone()), cfg, Box::new(store))
            .with_clock(Box::new(move || c2.now()));
        let sent = Lines::default();
        c.attach(sent.sink());
        T {
            c,
            fake,
            sent,
            clock,
        }
    }

    fn make() -> T {
        make_with(&APPS, |_| {})
    }

    fn approx(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn test_first_page_sent() {
        let T { mut c, sent, .. } = make();
        c.refresh();
        assert_eq!(sent.all()[0], "PAGE Main|page 1 of 2");
        assert_eq!(
            sent.kind("CH"),
            [
                "CH 1 - 50 0 Master",
                "CH 2 - 80 0 Spotify",
                "CH 3 - 30 0 Discord",
                "CH 4 - 100 0 Chrome"
            ]
        );
        assert_eq!(sent.kind("COLOR").len(), 4);
        sent.clear();
        c.refresh();
        assert_eq!(sent.all(), Vec::<String>::new()); // nothing changed, nothing sent
    }

    #[test]
    fn test_press_and_turn_pages_and_clears_unused_faders() {
        let T { mut c, sent, .. } = make();
        c.refresh();
        sent.clear();
        c.handle_line("ENCP 1");
        assert_eq!(sent.all()[0], "PAGE More apps|page 2 of 2");
        assert_eq!(sent.kind("CH"), ["CH 1 - 60 0 Game", "CH 2 - 20 0 Obs64"]);
        assert_eq!(sent.kind("CLR"), ["CLR 3", "CLR 4"]);
        sent.clear();
        c.handle_line("ENCP 5"); // already on the last page
        assert!(sent.kind("PAGE").is_empty() && sent.kind("CH").is_empty());
        c.handle_line("ENCP -1");
        assert_eq!(sent.kind("CH")[0], "CH 1 - 50 0 Master");
    }

    #[test]
    fn test_knob_turns_master_volume_and_shows_the_dial() {
        let T {
            mut c, fake, sent, ..
        } = make();
        c.refresh();
        assert!(sent.has("MASTER 50 0")); // the main screen becomes the master dial
        sent.clear();
        c.handle_line("ENC 3"); // 3 clicks x 2% (the default step)
        assert!(approx(fake.get(MASTER).volume, 0.56));
        assert!(sent.has("MASTER 56 0"));
        assert!(sent.has("VOL 1 56")); // fader 1 shows the master volume: it follows
        assert_eq!(c.page, 0);
        sent.clear();
        c.handle_line("ENC -100"); // stops at 0
        assert_eq!(fake.get(MASTER).volume, 0.0);
        c.handle_line("ENCBTN");
        c.refresh();
        assert!(sent.has("MASTER 0 1")); // muted
                                         // swapped: turning pages, pressing and turning sets the master volume
        c.config.knob = "pages".into();
        sent.clear();
        c.refresh();
        assert_eq!(sent.count("MASTER -"), 1); // back to the plain page screen
        c.handle_line("ENC 1");
        assert_eq!(c.page, 1);
        c.handle_line("ENCP 5");
        assert!(approx(fake.get(MASTER).volume, 0.10));
    }

    #[test]
    fn test_master_dial_is_sent_again_after_the_console_restarts() {
        let T { mut c, sent, .. } = make();
        c.refresh();
        sent.clear();
        c.refresh();
        assert!(sent.kind("MASTER").is_empty()); // nothing changed
        c.handle_line("HELLO FaderConsole 0.4.0 4");
        c.refresh();
        assert!(sent.has("MASTER 50 0"));
    }

    #[test]
    fn test_knob_off_never_sends_the_dial() {
        let T { mut c, sent, .. } = make_with(&APPS, |cfg| cfg.knob = "pages".into());
        c.refresh();
        assert!(sent.kind("MASTER").is_empty());
    }

    #[test]
    fn test_hand_move_sets_volume_without_echo() {
        let T {
            mut c, fake, sent, ..
        } = make();
        c.refresh();
        sent.clear();
        c.handle_line("FADER 2 25");
        assert!(approx(fake.get("spotify.exe").volume, 0.25));
        c.refresh();
        assert!(sent.kind("VOL").is_empty());
    }

    #[test]
    fn firmware_goes_to_the_console_piece_by_piece() {
        let T { mut c, sent, .. } = make();
        c.refresh();
        let image: Vec<u8> = (0..10_000u32).map(|i| (i * 13) as u8).collect();
        let data = std::sync::Arc::new(image.clone());
        sent.clear();
        c.send_firmware("0.4.7", data);
        assert_eq!(sent.all(), ["FWBEGIN 10000 0.4.7"]);
        assert_eq!(c.snapshot().console_update.unwrap().stage, "sending");
        // nothing else goes meanwhile
        c.refresh();
        c.sync();
        assert_eq!(sent.all().len(), 1);
        sent.clear();
        c.handle_line("FW READY");
        assert_eq!(sent.all(), [protocol::fw_data(0, &image[..4096])]);
        sent.clear();
        c.handle_line("FW ACK 4096");
        assert_eq!(sent.all(), [protocol::fw_data(4096, &image[4096..8192])]);
        assert!((c.snapshot().console_update.unwrap().progress - 0.4096).abs() < 1e-9);
        // a damaged piece is sent again
        sent.clear();
        c.handle_line("FW NAK 4096");
        assert_eq!(sent.all(), [protocol::fw_data(4096, &image[4096..8192])]);
        sent.clear();
        c.handle_line("FW ACK 8192");
        assert_eq!(sent.all(), [protocol::fw_data(8192, &image[8192..])]);
        // an old ACK changes nothing
        sent.clear();
        c.handle_line("FW ACK 4096");
        assert!(sent.all().is_empty());
        c.handle_line("FW ACK 10000");
        assert_eq!(sent.all(), ["FWEND"]);
        c.handle_line("FW DONE");
        let done = c.snapshot().console_update.unwrap();
        assert_eq!((done.stage.as_str(), done.progress), ("done", 1.0));
        assert!(!c.fw_busy());
    }

    #[test]
    fn a_console_that_stops_answering_keeps_its_firmware() {
        let T {
            mut c, sent, clock, ..
        } = make();
        c.refresh();
        let data = std::sync::Arc::new(vec![0xE9u8; 5000]);
        // old firmware doesn't answer FWBEGIN: asked 3 more times, then given up
        sent.clear();
        c.send_firmware("0.4.7", data.clone());
        for _ in 0..3 {
            clock.advance(FW_WAIT + 0.1);
            c.fw_tick();
        }
        assert_eq!(sent.kind("FWBEGIN").len(), 4);
        clock.advance(FW_WAIT + 0.1);
        c.fw_tick();
        let failed = c.snapshot().console_update.unwrap();
        assert_eq!(failed.stage, "failed");
        assert!(failed.message.contains("too old"), "{}", failed.message);
        assert!(sent.has("FWABORT"));
        assert!(!c.fw_busy());
        // the console says no
        c.send_firmware("0.4.7", data.clone());
        c.handle_line("FW ERR can't start: Not Enough Space");
        assert!(c
            .snapshot()
            .console_update
            .unwrap()
            .message
            .contains("Not Enough Space"));
        // the link drops halfway
        c.send_firmware("0.4.7", data);
        c.handle_line("FW READY");
        c.detach();
        assert_eq!(c.snapshot().console_update.unwrap().stage, "failed");
    }

    #[test]
    fn the_overlay_follows_what_the_console_changes() {
        let T { mut c, fake, .. } = make();
        let info = IconInfo::from_rgb("spotify.exe", &[30, 215, 96].repeat(64 * 64), None).unwrap();
        c.icons.insert("spotify.exe", Some(info));
        c.refresh();
        assert_eq!(c.take_overlay(), None);
        // a fader moved by hand: its app, at the new level
        c.handle_line("FADER 2 25");
        let o = c.take_overlay().unwrap();
        assert_eq!(
            (
                o.name.as_str(),
                o.icon_key.as_deref(),
                o.has_icon,
                o.volume,
                o.muted
            ),
            ("Spotify", Some("spotify.exe"), true, 25, false)
        );
        assert_eq!(o.color.len(), 6);
        assert_eq!(c.take_overlay(), None); // once
                                            // its mute button
        c.handle_line("BTN 2 1");
        let o = c.take_overlay().unwrap();
        assert!(o.muted && fake.get("spotify.exe").muted);
        c.handle_line("BTN 2 0"); // let go: nothing
        assert_eq!(c.take_overlay(), None);
        // an app without an icon: a letter in its colour
        c.handle_line("FADER 3 40");
        let o = c.take_overlay().unwrap();
        assert_eq!((o.name.as_str(), o.has_icon), ("Discord", false));
        // the master fader and the knob: the master volume
        c.handle_line("FADER 1 60");
        let o = c.take_overlay().unwrap();
        assert_eq!(
            (o.name.as_str(), o.icon_key.as_deref(), o.volume),
            ("Master volume", Some(MASTER), 60)
        );
        assert_eq!(o.color, format!("{MASTER_COLOR:06X}"));
        c.handle_line("ENC 2");
        assert_eq!(c.take_overlay().unwrap().volume, 64);
        c.handle_line("ENCBTN");
        assert!(c.take_overlay().unwrap().muted);
        // pages (press and turn) aren't volumes
        c.handle_line("ENCP 1");
        assert_eq!(c.take_overlay(), None);
        // nor is anything done on the PC
        c.set_from_window(0, 1, 70);
        c.set_master(30);
        c.toggle_mute(&["discord.exe".into()]);
        assert_eq!(c.take_overlay(), None);
    }

    #[test]
    fn test_pc_change_moves_fader_but_not_right_after_hand_move() {
        let T {
            mut c,
            fake,
            sent,
            clock,
        } = make();
        c.refresh();
        sent.clear();
        fake.update("discord.exe", |s| s.volume = 0.9);
        c.refresh();
        assert_eq!(sent.kind("VOL"), ["VOL 3 90"]);

        c.handle_line("FADER 3 40");
        fake.update("discord.exe", |s| s.volume = 0.7); // e.g. the app changed it itself
        sent.clear();
        c.refresh();
        assert!(sent.kind("VOL").is_empty()); // still within the hand-move hold
        c.sent[2].hand_until = clock.now() - 1.0;
        c.refresh();
        assert_eq!(sent.kind("VOL"), ["VOL 3 70"]);
    }

    #[test]
    fn hand_hold_ends_after_one_second() {
        // the same as above, with the clock moving instead of the hold being cut short
        let T {
            mut c,
            fake,
            sent,
            clock,
        } = make();
        c.refresh();
        c.handle_line("FADER 3 40");
        fake.update("discord.exe", |s| s.volume = 0.7);
        sent.clear();
        clock.advance(0.99);
        c.refresh();
        assert!(sent.kind("VOL").is_empty());
        clock.advance(0.02);
        c.refresh();
        assert_eq!(sent.kind("VOL"), ["VOL 3 70"]);
    }

    #[test]
    fn test_buttons_mute_and_encoder_click_mutes_master() {
        let T {
            mut c, fake, sent, ..
        } = make();
        c.refresh();
        sent.clear();
        c.handle_line("BTN 2 1");
        assert!(fake.get("spotify.exe").muted);
        assert!(sent.has("MUTE 2 1"));
        c.handle_line("BTN 2 0"); // release does nothing
        assert!(fake.get("spotify.exe").muted);
        c.handle_line("ENCBTN");
        assert!(fake.get(MASTER).muted);
        assert!(sent.has("MUTE 1 1"));
    }

    #[test]
    fn test_joined_fader_moves_and_mutes_every_member() {
        let T {
            mut c, fake, sent, ..
        } = make_with(&APPS, |cfg| {
            cfg.pages = vec![crate::config::Page::new(
                "Chat",
                vec![
                    Slot::joined("j1"),
                    Slot::empty(),
                    Slot::empty(),
                    Slot::empty(),
                ],
            )];
            cfg.joined = serde_json::from_value(json!([{"id": "j1", "name": "Voice",
                "apps": ["discord.exe", "chrome.exe"], "color": "FF0000"}]))
            .unwrap();
            cfg.extra_pages = false;
        });
        c.refresh();
        assert_eq!(sent.kind("CH"), ["CH 1 - 100 0 Voice"]);
        assert!(sent.has("COLOR 1 FF0000"));
        c.handle_line("FADER 1 35");
        assert!(approx(fake.get("discord.exe").volume, 0.35));
        assert!(approx(fake.get("chrome.exe").volume, 0.35));
        c.handle_line("BTN 1 1");
        assert!(fake.get("discord.exe").muted && fake.get("chrome.exe").muted);
        assert!(!fake.get("spotify.exe").muted);
    }

    #[test]
    fn test_collection_waits_then_picks_up_a_game() {
        let game_path = "C:/Games/steamapps/common/Cool/cool.exe";
        let T {
            mut c, fake, sent, ..
        } = make_with(&APPS[..3], |cfg| {
            cfg.pages = vec![crate::config::Page::new(
                "Play",
                vec![
                    Slot::collection("games"),
                    Slot::auto(),
                    Slot::empty(),
                    Slot::empty(),
                ],
            )];
        });
        c.refresh();
        assert_eq!(sent.kind("CH")[0], "CH 1 - - 0 Games"); // nothing running: idle, fader stays put
        assert!(sent.has("NOTE 1 none running"));
        sent.clear();
        c.handle_line("FADER 1 70"); // ignored while idle
        assert!(sent.kind("VOL").is_empty());

        fake.add(Session::new("cool.exe", "Cool", 0.45, false).with_path(game_path));
        c.icons.insert("cool.exe", None);
        c.refresh();
        assert_eq!(sent.kind("CH")[0], "CH 1 - 45 0 Cool");
        assert!(sent.has("NOTE 1 Games"));
        c.handle_line("FADER 1 20");
        assert!(approx(fake.get("cool.exe").volume, 0.2));
    }

    #[test]
    fn test_needicon_gets_pixels() {
        let T { mut c, sent, .. } = make();
        let info = IconInfo::from_rgb("spotify.exe", &[30, 215, 96].repeat(64 * 64), None).unwrap();
        c.icons.insert("spotify.exe", Some(info.clone()));
        c.refresh();
        assert!(sent.has(&format!("CH 2 {} 80 0 Spotify", info.id)));
        sent.clear();
        c.handle_line(&format!("NEEDICON {}", info.id));
        let all = sent.all();
        assert_eq!(all.len(), 1);
        assert!(all[0].starts_with(&format!("ICON {} 64 64 ", info.id)));
        sent.clear();
        c.handle_line("NEEDICON unknown");
        assert!(sent.all().is_empty());
    }

    #[test]
    fn test_reattach_resends_everything_and_snapshot_without_console() {
        let T { mut c, .. } = make();
        c.detach();
        c.refresh();
        let snap = c.snapshot();
        assert!(!snap.attached);
        assert_eq!(
            snap.pages[0].faders[1].fader.as_ref().unwrap().name,
            "Spotify"
        );
        let sent2 = Lines::default();
        c.attach(sent2.sink());
        c.refresh();
        assert_eq!(sent2.kind("CH").len(), 4);
        assert!(sent2.all()[0].starts_with("PAGE"));
    }

    #[test]
    fn test_new_apps_are_remembered() {
        let T { mut c, .. } = make_with(&APPS[..2], |_| {});
        c.refresh();
        assert_eq!(
            c.config.known_apps["spotify.exe"].get("name"),
            Some("Spotify")
        );
        assert!(!c.config.known_apps.contains_key(MASTER));
    }

    #[test]
    fn test_console_info() {
        let T { mut c, .. } = make();
        c.handle_line("HELLO FaderConsole 0.1.0 4");
        c.handle_line("MODE home");
        assert_eq!(c.console_version.as_deref(), Some("0.1.0"));
        assert_eq!(c.mode, "home");
        assert!(c.take_status_changed() && !c.take_status_changed());
    }

    #[test]
    fn test_console_settings_areas_and_preview() {
        let T { mut c, sent, .. } = make();
        c.handle_line("HELLO FaderConsole 0.3.0 4");
        assert!(sent.has("GETSET") && sent.has("GETAREAS"));
        for line in [
            "SET backlight 180",
            "SET haUrl http://ha.local:8123",
            "SET hiddenAreas",
            "INFO ha online",
            "INFO wifi My Net",
            "SETEND",
            "AREA kitchen 0 Kitchen",
            "AREA garage 1 Big Garage",
            "AREAEND",
        ] {
            c.handle_line(line);
        }
        let s = c.snapshot();
        assert!(s.settings_loaded && s.console_settings["backlight"] == "180");
        assert_eq!(s.console_settings["haUrl"], "http://ha.local:8123");
        assert_eq!(s.console_settings["hiddenAreas"], "");
        assert_eq!(s.console_info["wifi"], "My Net");
        let area = |id: &str, hidden, name: &str| Area {
            id: id.into(),
            hidden,
            name: name.into(),
        };
        assert_eq!(
            s.areas,
            [
                area("kitchen", false, "Kitchen"),
                area("garage", true, "Big Garage")
            ]
        );

        c.change_setting("mainFlip", true.into());
        c.change_setting("haToken", "secret".into());
        assert_eq!(
            sent.all()[sent.all().len() - 2..],
            ["SET mainFlip 1", "SET haToken secret"]
        );
        assert_eq!(c.snapshot().console_settings["haToken"], "1"); // the token itself isn't kept

        c.set_preview(true);
        c.set_preview(true);
        assert_eq!(sent.count("PREVIEW 1"), 1);
        let pixel = 0x001Fu16.to_le_bytes();
        let mut raw = vec![0x80 | 127];
        raw.extend(pixel);
        raw.push(0x80 | 127);
        raw.extend(pixel); // 258 pixels
        let data = base64::engine::general_purpose::STANDARD.encode(raw);
        c.handle_line(&format!("SCR 2 2 129 {data}"));
        let screen = &c.screens[&2];
        assert_eq!((screen.width, screen.height), (2, 129));
        assert_eq!(screen.pixels.len(), 2 * 129 * 2);
        c.set_preview(false);
        assert_eq!(sent.all().last().unwrap(), "PREVIEW 0");
        assert!(c.screens.is_empty());

        c.handle_line("RESTART");
        assert!(c.snapshot().restarting);
        c.attach(Box::new(|_| {})); // new connection: settings start again
        assert!(!c.settings_loaded && c.console_settings.is_empty() && c.areas.is_empty());
    }

    #[test]
    fn ha_token_cleared_shows_zero() {
        let T { mut c, sent, .. } = make();
        c.change_setting("haToken", "-".into());
        assert_eq!(c.console_settings["haToken"], "0");
        assert!(sent.has("SET haToken -"));
        c.change_setting("haToken", "".into());
        assert_eq!(c.console_settings["haToken"], "");
        assert!(sent.has("SET haToken"));
    }

    #[test]
    fn window_actions() {
        let T {
            mut c, fake, sent, ..
        } = make();
        c.refresh();
        sent.clear();
        // drag fader 3 (Discord) in the window: the volume changes and the motor follows
        c.set_from_window(0, 2, 65);
        assert!(approx(fake.get("discord.exe").volume, 0.65));
        assert_eq!(sent.kind("VOL"), ["VOL 3 65"]);
        c.set_from_window(5, 0, 10); // no such page
        c.set_master(80);
        assert!(approx(fake.get(MASTER).volume, 0.8));
        assert!(sent.has("MASTER 80 0") && sent.has("VOL 1 80"));
        c.go_to_page(9);
        assert_eq!(c.page, 1);
        c.go_to_page(-3);
        assert_eq!(c.page, 0);
        c.toggle_mute(&["spotify.exe".into(), "discord.exe".into()]);
        assert!(fake.get("spotify.exe").muted && fake.get("discord.exe").muted);
        c.toggle_mute(&["spotify.exe".into(), "discord.exe".into()]);
        assert!(!fake.get("spotify.exe").muted && !fake.get("discord.exe").muted);
        sent.clear();
        c.reload_console_settings();
        assert_eq!(sent.all(), ["GETSET", "GETAREAS"]);
    }

    #[test]
    fn media_and_page_buttons() {
        let pressed = Arc::new(Mutex::new(Vec::<String>::new()));
        let p2 = pressed.clone();
        let T { c, fake, .. } = make();
        let mut c = c.with_media(Box::new(move |a| p2.lock().unwrap().push(a.into())));
        c.config.buttons.insert("9".into(), "page_next".into());
        c.refresh();
        c.handle_line("BTN 6 1");
        c.handle_line("BTN 7 0"); // release: nothing
        assert_eq!(*pressed.lock().unwrap(), ["play_pause"]);
        c.handle_line("BTN 8 1");
        assert!(fake.get(MASTER).muted);
        c.handle_line("BTN 9 1");
        assert_eq!(c.page, 1);
        c.handle_line("BTN 12 1"); // not set: nothing
        assert_eq!(pressed.lock().unwrap().len(), 1);
    }

    #[test]
    fn an_app_seen_before_it_ran_gets_its_icon_once_it_runs() {
        let fake = FakeAudio::new([Session::new(MASTER, "Master", 0.5, false)]);
        let mut cfg = Config::default();
        cfg.pages[0].faders[1] = Slot::app("spotify");
        let mut c = Controller::new(
            Box::new(fake.clone()),
            cfg,
            Box::new(MemoryIconStore::new()),
        );
        let sent = Lines::default();
        c.attach(sent.sink());
        c.refresh();
        // not running and never seen: nothing to look in
        let wanted = c.take_icon_requests();
        assert_eq!(wanted.len(), 1);
        assert_eq!(
            (wanted[0].key.as_str(), wanted[0].source.as_deref()),
            ("spotify", None)
        );
        c.icon_loaded("spotify", None);
        c.refresh();
        assert!(c.take_icon_requests().is_empty()); // not asked again while there's nothing
                                                    // it starts: looked up again, with its icon source this time
        let mut s = Session::new("spotify", "Spotify", 0.8, false);
        s.icon_source = Some("spotify-client".into());
        fake.add(s);
        c.refresh();
        let wanted = c.take_icon_requests();
        assert_eq!(wanted.len(), 1);
        assert_eq!(wanted[0].source.as_deref(), Some("spotify-client"));
        let info = IconInfo::from_rgb("spotify", &[0, 0, 0].repeat(64 * 64), None);
        c.icon_loaded("spotify", info.clone());
        assert!(sent.has(&format!("CH 2 {} 80 0 Spotify", info.unwrap().id)));
        // found or not, that was the last look
        c.refresh();
        assert!(c.take_icon_requests().is_empty());
    }

    #[test]
    fn icons_are_asked_for_once_and_resync_when_found() {
        let fake = FakeAudio::new(
            APPS[..2]
                .iter()
                .map(|(k, n, v)| Session::new(k, n, *v, false)),
        );
        let mut c = Controller::new(
            Box::new(fake),
            Config::default(),
            Box::new(MemoryIconStore::new()),
        );
        let sent = Lines::default();
        c.attach(sent.sink());
        c.refresh();
        let wanted = c.take_icon_requests();
        assert_eq!(wanted.len(), 1);
        assert_eq!(wanted[0].key, "spotify.exe");
        c.refresh();
        assert!(c.take_icon_requests().is_empty()); // already being looked up
        assert_eq!(sent.kind("CH"), ["CH 1 - 80 0 Spotify"]);
        let info = IconInfo::from_rgb("spotify.exe", &[0, 0, 0].repeat(64 * 64), Some(0x123456));
        c.icon_loaded("spotify.exe", info.clone());
        let id = info.unwrap().id;
        assert!(sent.has(&format!("CH 1 {id} 80 0 Spotify")));
        assert!(sent.has("COLOR 1 123456"));
    }

    #[test]
    fn reading_volumes_fails_quietly_and_keeps_the_last_state() {
        let T {
            mut c, fake, sent, ..
        } = make();
        c.refresh();
        sent.clear();
        *fake.fail.lock().unwrap() = Some("no output device".into());
        c.refresh();
        c.refresh();
        assert!(sent.all().is_empty());
        assert_eq!(c.sessions.len(), APPS.len());
        *fake.fail.lock().unwrap() = None;
        fake.update("chrome.exe", |s| s.volume = 0.5);
        c.refresh();
        assert_eq!(sent.kind("VOL"), ["VOL 4 50"]);
    }

    #[test]
    fn snapshot_has_what_the_windows_draw() {
        let T { mut c, .. } = make();
        c.refresh();
        let snap = c.snapshot();
        assert_eq!(snap.master.as_ref().unwrap().volume, 0.5);
        assert_eq!(snap.sessions.len(), APPS.len() - 1);
        assert_eq!(snap.pages.len(), 2);
        let first = &snap.pages[0].faders[0];
        assert_eq!(first.slot, Some(Slot::master()));
        let master = first.fader.as_ref().unwrap();
        assert_eq!(master.color, "3DA5FF");
        assert_eq!(snap.pages[1].faders[0].slot, None); // "More apps": nothing configured
        let v = serde_json::to_value(&snap).unwrap();
        assert_eq!(v["pages"][0]["faders"][1]["fader"]["type"], "auto");
        assert_eq!(v["pages"][0]["faders"][1]["slot"]["type"], "auto");
        assert_eq!(v["config"]["knob"], "master");
    }

    // ------------------------------------------------ song covers (new: no Python counterpart)

    /// Covers on the fader screens are off in the app; these tests turn them on.
    fn make_covers() -> T {
        let mut t = make();
        t.c.fader_covers = true;
        t
    }

    fn cover(rgb: [u8; 3]) -> Cover {
        Cover::from_image(&image::RgbaImage::from_pixel(
            80,
            80,
            image::Rgba([rgb[0], rgb[1], rgb[2], 255]),
        ))
    }

    fn art_line(n: usize, c: &Cover) -> String {
        protocol::art(n, Some(&c.pixels))
    }

    fn position(sent: &Lines, line: &str) -> usize {
        sent.all()
            .iter()
            .position(|l| l == line)
            .unwrap_or_else(|| panic!("{} not sent", &line[..line.len().min(40)]))
    }

    /// Lines with pictures, shortened to "ART n <id>".
    fn arts(sent: &Lines, covers: &[&Cover]) -> Vec<String> {
        sent.kind("ART")
            .iter()
            .map(|l| {
                let n = l.split(' ').nth(1).unwrap();
                match covers
                    .iter()
                    .find(|c| *l == art_line(n.parse().unwrap(), c))
                {
                    Some(c) => format!("ART {n} {}", c.id),
                    None => l.clone(),
                }
            })
            .collect()
    }

    #[test]
    fn art_is_sent_after_its_ch_and_not_again_when_nothing_changed() {
        let T { mut c, sent, .. } = make_covers();
        let a = cover([30, 215, 96]);
        c.covers.insert("spotify.exe".into(), a.clone());
        c.refresh();
        let ch = position(&sent, "CH 2 - 80 0 Spotify");
        assert!(position(&sent, &art_line(2, &a)) > ch);
        assert_eq!(arts(&sent, &[&a]), [format!("ART 2 {}", a.id)]);
        sent.clear();
        c.refresh();
        c.set_covers(vec![("spotify.exe".into(), Some(a.clone()))]); // the same cover again
        assert!(sent.all().is_empty());
        // a new console gets it again
        let sent2 = Lines::default();
        c.attach(sent2.sink());
        c.refresh();
        assert!(position(&sent2, &art_line(2, &a)) > position(&sent2, "CH 2 - 80 0 Spotify"));
    }

    #[test]
    fn art_follows_cover_changes_and_is_cleared_when_the_app_has_none() {
        let T { mut c, sent, .. } = make_covers();
        c.refresh();
        assert!(sent.kind("ART").is_empty());
        let (a, b) = (cover([255, 0, 0]), cover([0, 0, 255]));
        c.set_covers(vec![("discord.exe".into(), Some(a.clone()))]);
        assert_eq!(arts(&sent, &[&a]), [format!("ART 3 {}", a.id)]);
        sent.clear();
        c.set_covers(vec![("discord.exe".into(), Some(b.clone()))]);
        assert_eq!(arts(&sent, &[&b]), [format!("ART 3 {}", b.id)]);
        sent.clear();
        c.set_covers(vec![("discord.exe".into(), None)]);
        assert_eq!(sent.all(), ["ART 3"]);
        sent.clear();
        c.refresh();
        assert!(sent.all().is_empty());
    }

    #[test]
    fn art_is_sent_again_after_a_ch_that_changes_the_name_or_icon() {
        let T { mut c, sent, .. } = make_covers();
        let a = cover([30, 215, 96]);
        c.covers.insert("spotify.exe".into(), a.clone());
        c.refresh();
        // the icon arrives: CH with the icon id, which clears the cover on the console
        sent.clear();
        let info = IconInfo::from_rgb("spotify.exe", &[1, 2, 3].repeat(64 * 64), None).unwrap();
        c.icon_loaded("spotify.exe", Some(info.clone()));
        let ch = position(&sent, &format!("CH 2 {} 80 0 Spotify", info.id));
        assert!(position(&sent, &art_line(2, &a)) > ch);
        // renamed: the same
        sent.clear();
        c.config.names.insert("spotify.exe".into(), "Music".into());
        c.refresh();
        let ch = position(&sent, &format!("CH 2 {} 80 0 Music", info.id));
        assert!(position(&sent, &art_line(2, &a)) > ch);
        assert_eq!(sent.kind("ART").len(), 1);
    }

    #[test]
    fn a_ch_with_the_same_name_and_icon_keeps_the_art() {
        let T {
            mut c, fake, sent, ..
        } = make_with(&APPS, |cfg| {
            cfg.pages = vec![crate::config::Page::new(
                "Music",
                vec![
                    Slot::app("spotify.exe"),
                    Slot::empty(),
                    Slot::empty(),
                    Slot::empty(),
                ],
            )];
            cfg.extra_pages = false;
        });
        c.fader_covers = true;
        let a = cover([30, 215, 96]);
        c.covers.insert("spotify.exe".into(), a.clone());
        c.refresh();
        sent.clear();
        // the player is paused and its audio stream goes: the fader goes idle, name and icon stay
        fake.remove("spotify.exe");
        c.refresh();
        assert_eq!(sent.kind("CH"), ["CH 1 - - 0 Spotify"]);
        assert!(sent.kind("ART").is_empty()); // the console still shows it
        assert_eq!(
            c.snapshot().pages[0].faders[0]
                .fader
                .as_ref()
                .unwrap()
                .cover,
            Some(format!("spotify.exe#{}", a.id))
        );
    }

    #[test]
    fn art_waits_its_turn_over_bluetooth_and_the_latest_cover_goes() {
        let T {
            mut c, sent, clock, ..
        } = make_covers();
        c.set_art_gap(1.0);
        c.refresh();
        let t0 = clock.now();
        let (a, b, x, y, z) = (
            cover([255, 0, 0]),
            cover([0, 255, 0]),
            cover([0, 0, 255]),
            cover([9, 9, 9]),
            cover([200, 200, 0]),
        );
        let all = [&a, &b, &x, &y, &z];
        c.set_covers(vec![
            ("spotify.exe".into(), Some(a.clone())),
            ("discord.exe".into(), Some(x.clone())),
            ("chrome.exe".into(), Some(y.clone())),
        ]);
        assert_eq!(arts(&sent, &all), [format!("ART 2 {}", a.id)]);
        assert_eq!(c.art_due(), Some(t0 + 1.0));
        // the song changes twice within the second: only the last one counts
        c.set_covers(vec![("spotify.exe".into(), Some(b.clone()))]);
        clock.advance(0.5);
        c.set_covers(vec![("spotify.exe".into(), Some(z.clone()))]);
        assert_eq!(sent.kind("ART").len(), 1);
        for _ in 0..3 {
            clock.advance(0.5);
            c.sync();
        }
        clock.advance(10.0);
        c.sync();
        c.sync();
        assert_eq!(
            arts(&sent, &all),
            [
                format!("ART 2 {}", a.id),
                format!("ART 3 {}", x.id), // the faders take turns
                format!("ART 4 {}", y.id),
                format!("ART 2 {}", z.id), // the final cover, B never went
            ]
        );
        assert_eq!(c.art_due(), None);
        // taking a cover away isn't held back
        sent.clear();
        c.set_covers(vec![
            ("discord.exe".into(), None),
            ("chrome.exe".into(), None),
        ]);
        assert_eq!(sent.all(), ["ART 3", "ART 4"]);
        // USB: no limit
        c.set_art_gap(0.0);
        c.set_covers(vec![
            ("discord.exe".into(), Some(x.clone())),
            ("chrome.exe".into(), Some(y.clone())),
        ]);
        assert_eq!(sent.kind("ART").len(), 4);
    }

    #[test]
    fn the_wait_is_checked_on_the_clock() {
        let T {
            mut c, sent, clock, ..
        } = make_covers();
        c.set_art_gap(1.0);
        c.refresh();
        c.set_covers(vec![
            ("spotify.exe".into(), Some(cover([1, 1, 1]))),
            ("discord.exe".into(), Some(cover([2, 2, 2]))),
        ]);
        let due = c.art_due().unwrap();
        clock.advance(0.9);
        c.sync();
        assert_eq!(sent.kind("ART").len(), 1);
        clock.advance(due - clock.now()); // exactly on time
        c.sync();
        assert_eq!(sent.kind("ART").len(), 2);
        c.detach();
        assert_eq!(c.art_due(), None);
    }

    #[test]
    fn show_covers_off_sends_nothing_and_clears_what_was_sent() {
        let T { mut c, sent, .. } = make_with(&APPS, |cfg| cfg.show_covers = false);
        c.fader_covers = true;
        c.covers.insert("spotify.exe".into(), cover([30, 215, 96]));
        c.refresh();
        assert!(sent.kind("ART").is_empty());
        assert_eq!(
            c.snapshot().pages[0].faders[1]
                .fader
                .as_ref()
                .unwrap()
                .cover,
            None
        );
        c.config.show_covers = true;
        c.sync();
        assert_eq!(sent.kind("ART").len(), 1);
        sent.clear();
        c.config.show_covers = false;
        c.sync();
        assert_eq!(sent.all(), ["ART 2"]);
    }

    #[test]
    fn a_page_change_sends_the_new_pages_art() {
        let T { mut c, sent, .. } = make_covers();
        let (s, g) = (cover([30, 215, 96]), cover([200, 0, 0]));
        c.covers.insert("spotify.exe".into(), s.clone());
        c.covers.insert("game.exe".into(), g.clone());
        c.refresh();
        assert_eq!(arts(&sent, &[&s, &g]), [format!("ART 2 {}", s.id)]);
        sent.clear();
        c.handle_line("ENCP 1"); // "More apps": Game, Obs64
        assert!(position(&sent, &art_line(1, &g)) > position(&sent, "CH 1 - 60 0 Game"));
        // Obs64 took Spotify's place: its CH cleared the cover there, nothing to clear by hand
        assert_eq!(arts(&sent, &[&s, &g]), [format!("ART 1 {}", g.id)]);
        sent.clear();
        c.handle_line("ENCP -1");
        assert_eq!(arts(&sent, &[&s, &g]), [format!("ART 2 {}", s.id)]);
    }

    #[test]
    fn which_faders_show_an_apps_cover() {
        let game_path = "C:/Games/steamapps/common/Cool/cool.exe";
        let T {
            mut c, fake, sent, ..
        } = make_with(&APPS, |cfg| {
            cfg.pages = vec![crate::config::Page::new(
                "Mix",
                vec![
                    Slot::master(),
                    Slot::joined("j1"),
                    Slot::collection("games"),
                    Slot::app("spotify.exe"),
                ],
            )];
            cfg.joined = serde_json::from_value(json!([{"id": "j1", "name": "Voice",
                "apps": ["discord.exe", "chrome.exe"], "color": ""}]))
            .unwrap();
            cfg.extra_pages = false;
        });
        c.fader_covers = true;
        let (web, game) = (cover([1, 100, 200]), cover([200, 100, 1]));
        // the master never; a joined fader: any member's (here the second's)
        c.covers.insert(MASTER.into(), cover([5, 5, 5]));
        c.covers.insert("chrome.exe".into(), web.clone());
        c.covers.insert("cool.exe".into(), game.clone());
        c.refresh();
        assert_eq!(arts(&sent, &[&web, &game]), [format!("ART 2 {}", web.id)]);
        // a collection: the app it controls now
        fake.add(Session::new("cool.exe", "Cool", 0.45, false).with_path(game_path));
        c.icons.insert("cool.exe", None);
        sent.clear();
        c.refresh();
        assert!(position(&sent, &art_line(3, &game)) > position(&sent, "CH 3 - 45 0 Cool"));
        let snap = c.snapshot();
        let shown = |i: usize| {
            snap.pages[0].faders[i]
                .fader
                .as_ref()
                .unwrap()
                .cover
                .clone()
        };
        assert_eq!(shown(0), None);
        assert_eq!(shown(1), Some(format!("chrome.exe#{}", web.id)));
        assert_eq!(shown(2), Some(format!("cool.exe#{}", game.id)));
        assert_eq!(shown(3), None);
        // the member whose icon the fader shows comes first
        let mine = cover([7, 70, 170]);
        sent.clear();
        c.set_covers(vec![("discord.exe".into(), Some(mine.clone()))]);
        assert_eq!(arts(&sent, &[&mine]), [format!("ART 2 {}", mine.id)]);
    }

    /// Replays `tests/fixtures/controller_trace.json`: random runs of the Python app's controller
    /// (made by `gen_controller_trace.py`) with every line it sent after each step. This
    /// controller must send exactly the same lines and leave the same volumes and page.
    #[test]
    fn same_lines_as_the_python_controller() {
        let runs: Vec<Value> =
            serde_json::from_str(include_str!("../tests/fixtures/controller_trace.json")).unwrap();
        assert!(runs.len() >= 30);
        for run in runs {
            let seed = &run["seed"];
            let cfg_json = &run["config"];
            // like Python's Config(**cfg): taken as it is, not tidied
            let mut cfg = Config {
                pages: serde_json::from_value(cfg_json["pages"].clone()).unwrap(),
                joined: serde_json::from_value(cfg_json["joined"].clone()).unwrap(),
                collections: serde_json::from_value(cfg_json["collections"].clone()).unwrap(),
                ..Config::default()
            };
            for (k, v) in cfg_json.as_object().unwrap() {
                if !["pages", "joined", "collections"].contains(&k.as_str()) {
                    assert!(cfg.set_value(k, v), "{k}");
                }
            }
            let session = |key: &str, name: &str, vol: &Value, muted: &Value, path: &Value| {
                let s = Session::new(key, name, vol.as_f64().unwrap(), muted.as_bool().unwrap());
                match path.as_str() {
                    Some(p) => s.with_path(p),
                    None => s,
                }
            };
            let fake = FakeAudio::new(run["audio"].as_array().unwrap().iter().map(|a| {
                session(
                    a[0].as_str().unwrap(),
                    a[1].as_str().unwrap(),
                    &a[2],
                    &a[3],
                    &a[4],
                )
            }));
            let mut store = MemoryIconStore::new();
            store.insert(MASTER, None);
            for st in run["steps"].as_array().unwrap() {
                if let Some(k) = st["step"]["session"].as_str() {
                    store.insert(k, None);
                }
            }
            for a in run["audio"].as_array().unwrap() {
                store.insert(a[0].as_str().unwrap(), None);
            }
            let clock = FakeClock(Arc::new(Mutex::new(1000.0)));
            let c2 = clock.clone();
            let mut c = Controller::new(Box::new(fake.clone()), cfg, Box::new(store))
                .with_clock(Box::new(move || c2.now()))
                .with_media(Box::new(|_| {}));
            let sent = Lines::default();
            c.attach(sent.sink());
            let int = |v: &Value| v.as_i64().unwrap();
            for (i, rec) in run["steps"].as_array().unwrap().iter().enumerate() {
                let st = &rec["step"];
                sent.clear();
                if st.get("refresh").is_some() {
                    c.refresh();
                } else if let Some(key) = st["session"].as_str() {
                    if st["present"].as_bool().unwrap() {
                        let name = st["name"].as_str().unwrap();
                        fake.add(session(key, name, &st["volume"], &st["muted"], &st["path"]));
                    } else {
                        fake.remove(key);
                    }
                } else if let Some(v) = st["master"].as_f64() {
                    fake.update(MASTER, |m| {
                        m.volume = v;
                        m.muted = st["muted"].as_bool().unwrap();
                    });
                } else if let Some(secs) = st["advance"].as_f64() {
                    clock.advance(secs);
                } else if let Some(line) = st["line"].as_str() {
                    c.handle_line(line);
                } else if let Some(w) = st["window"].as_array() {
                    c.set_from_window(int(&w[0]), int(&w[1]), int(&w[2]));
                } else if let Some(p) = st.get("page") {
                    c.go_to_page(int(p));
                } else if let Some(keys) = st["mute"].as_array() {
                    let keys: Vec<String> = keys
                        .iter()
                        .map(|k| k.as_str().unwrap().to_string())
                        .collect();
                    c.toggle_mute(&keys);
                } else if let Some(knob) = st["knob"].as_str() {
                    c.config.knob = knob.into();
                } else {
                    panic!("unknown step {st}");
                }
                let want: Vec<String> = serde_json::from_value(rec["sent"].clone()).unwrap();
                let at = format!("seed {seed}, step {i}: {st}");
                assert_eq!(sent.all(), want, "{at}");
                assert_eq!(c.page as i64, int(&rec["page"]), "{at}");
                if let Some(audio) = rec["audio"].as_object() {
                    let ours = fake.items.lock().unwrap();
                    let keys: Vec<&String> = ours.keys().collect();
                    assert_eq!(keys, audio.keys().collect::<Vec<_>>(), "{at}");
                    for (k, v) in audio {
                        let s = &ours[k];
                        assert!(
                            (s.volume - v[0].as_f64().unwrap()).abs() < 1e-9,
                            "{at}: {k}"
                        );
                        assert_eq!(s.muted, v[1].as_bool().unwrap(), "{at}: {k}");
                    }
                }
            }
        }
    }
}
