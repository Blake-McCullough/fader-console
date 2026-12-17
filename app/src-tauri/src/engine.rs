//! The engine: one task that owns the controller, the settings and the icons, keeps the link to
//! the console, reads the PC's volumes every `poll_interval` and carries out what the windows ask.
//!
//! Nothing else changes state or writes `config.json`: the windows send [`Command`]s through an
//! [`EngineHandle`] and draw the snapshots the engine publishes through [`Events`]. The audio
//! backend runs on its own thread, icon lookups on another, serial I/O on blocking threads.
//!
//! The link, like the Python app's `App`:
//! 1. Search (USB first in `auto`, then Bluetooth if allowed). Nothing found: say so, retry in 3 s.
//! 2. Connected: status "Connected over USB (COM5)", say `HELLO`, send everything.
//! 3. Then: lines from the console go to the controller; `PING` every 2 s, and the link is
//!    dropped when nothing has come for 6 s; over Bluetooth in `auto` mode, check for the console
//!    on USB every 15 s and switch to it.
//! 4. Link lost: "Console disconnected, looking again…", search again after 1 s.
//! 5. Changed connection settings drop the link and search at once.
//! 6. Unlike the Python app: when the console says `RESTART`, "The console is restarting…" and
//!    the link is dropped at once; the search starts again after 2 s. A console on a USB-serial
//!    port that reboots within the 6 s a silent link gets would otherwise keep its link and
//!    never be sent anything again.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use serde::Serialize;
use serde_json::{json, Value};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::audio::thread::AudioThread;
use crate::audio::{AudioBackend, AudioError, Session};
use crate::autostart::Autostart;
use crate::config::{self, Config, Group, KnownApp, Page, Slot, NUM_FADERS};
use crate::controller::{Connection, Controller, IconRequest, Overlay, Snapshot};
use crate::icons::{IconInfo, MemoryIconStore};
use crate::protocol::{self, SettingValue};
use crate::py;
use crate::transport::{BleOutcome, Connector, Link, LinkKind};
use crate::updater::{self, After, UpdateBackend, UpdateError, UpdateInfo};

pub const PING_EVERY: Duration = Duration::from_secs(2);
/// No line from the console for longer than this: the link is dropped (the console gives the PC
/// as long before it clears its channels).
pub const SILENT_LIMIT: Duration = Duration::from_secs(10);
pub const RETRY_EVERY: Duration = Duration::from_secs(3);
/// A Bluetooth link the console closes within this long counts as refused (it's locked to
/// another PC, or something's wrong with it)...
pub const BLE_QUICK_CLOSE: Duration = Duration::from_secs(3);
/// ...and after this many in a row, automatic mode leaves Bluetooth alone for [`BLE_REST`]
/// (USB is still looked for as usual).
pub const BLE_QUICK_CLOSES: u32 = 3;
pub const BLE_REST: Duration = Duration::from_secs(60);
/// Pause after a lost link before searching again.
pub const AFTER_LOST: Duration = Duration::from_secs(1);
/// Pause after the console said `RESTART` before searching again. The firmware restarts 0.8 s
/// after saying it; searching sooner could find the old firmware still answering.
pub const AFTER_RESTART: Duration = Duration::from_secs(2);
/// The first search waits for the first audio read (so the console isn't first shown faders
/// with nothing playing), but no longer than this.
pub const FIRST_SEARCH_LATEST: Duration = Duration::from_secs(2);
pub const USB_CHECK_WHILE_BLE: Duration = Duration::from_secs(15);
/// Over Bluetooth, at most one song cover picture this often.
pub const BLE_ART_GAP: Duration = Duration::from_secs(1);
/// The windows get at most 10 snapshots a second.
pub const PUBLISH_EVERY: Duration = Duration::from_millis(100);
/// The audio is never read more often than this.
pub const MIN_POLL: f64 = 0.05;

pub const LOOKING: &str = "Looking for the console…";
pub const DISCONNECTED: &str = "Console disconnected, looking again…";
pub const RESTARTING: &str = "The console is restarting…";
pub const BLE_CONNECT_FAILED: &str = "Found the console over Bluetooth but couldn't connect \
     (is it paired to another PC? Use 'Pair new PC' on the console)";

// ---------------------------------------------------------------- what the engine is given

/// Where the engine reads and changes volumes.
pub enum AudioSource {
    /// A backend on its own thread (the real ones).
    Thread(AudioThread),
    /// A backend called straight from the engine task (fakes: tests, `FADER_CONSOLE_FAKE_AUDIO`).
    Inline(Box<dyn AudioBackend>),
}

/// Finds an app's icon (runs on the icon thread; may take a while).
pub type IconLookup = Arc<dyn Fn(&IconRequest) -> Option<IconInfo> + Send + Sync>;

/// Where icon lookups run.
pub enum IconWorker {
    /// On a thread of their own, one after another.
    Thread(IconLookup),
    /// In the engine task (tests).
    Inline(IconLookup),
}

/// A picture of one console screen for the windows: RGB565 little-endian, base64.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ScreenFrame {
    pub width: i64,
    pub height: i64,
    pub data: String,
}

/// The `screens` event: what the console's screens show (0 = main, 1-4 = faders). Empty when
/// previews stopped.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Screens {
    pub screens: BTreeMap<usize, ScreenFrame>,
}

/// Where the engine's news goes: the windows (Tauri events) or, headless, nowhere.
pub trait Events: Send + Sync + 'static {
    /// The `state` event: something the windows show changed.
    fn state(&self, snapshot: &Snapshot);
    /// The `screens` event: new preview frames.
    fn screens(&self, screens: &Screens);
    /// The engine stopped because quitting was asked for: the app should end.
    fn quit(&self);
    /// The `overlay` event: the console changed a volume or a mute (with `volume_overlay` on).
    fn overlay(&self, _overlay: &Overlay) {}
}

/// Events that go nowhere.
pub struct NoEvents;

impl Events for NoEvents {
    fn state(&self, _snapshot: &Snapshot) {}
    fn screens(&self, _screens: &Screens) {}
    fn quit(&self) {}
}

pub struct Options {
    pub config: Config,
    pub audio: AudioSource,
    /// Shown in the snapshot (e.g. "PulseAudio", or why there is none).
    pub audio_name: String,
    pub connector: Arc<dyn Connector>,
    pub events: Arc<dyn Events>,
    pub icons: IconWorker,
    /// Presses media keys for buttons 5 and up (None: only logged).
    pub media: Option<crate::controller::MediaKeys>,
    /// Sent in `HELLO`.
    pub version: String,
    /// Song cover changes (None: no covers).
    pub covers: Option<crate::covers::CoverReceiver>,
    /// Checks for and installs updates (None: never checks).
    pub updates: Option<Arc<dyn UpdateBackend>>,
    /// The start-at-log-in entry (None: can't be changed here).
    pub autostart: Option<Autostart>,
}

// ---------------------------------------------------------------- commands

/// What the windows (and the tray, and a second start of the app) ask the engine to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Answers the current snapshot.
    GetState,
    SetSlot {
        page: usize,
        fader: usize,
        slot: Value,
    },
    /// Answers the new page's index.
    AddPage {
        name: String,
    },
    RenamePage {
        page: usize,
        name: String,
    },
    RemovePage {
        page: usize,
    },
    MovePage {
        from: usize,
        to: usize,
    },
    GoToPage {
        page: i64,
    },
    SetFromWindow {
        page: i64,
        fader: i64,
        value: i64,
    },
    SetMaster {
        value: i64,
    },
    ToggleMute {
        keys: Vec<String>,
    },
    SetConfig {
        key: String,
        value: Value,
    },
    /// `kind` "joined" or "collection". Answers the new group's id.
    CreateGroup {
        kind: String,
        name: String,
    },
    /// `changes`: any of name, apps, color, folders.
    UpdateGroup {
        kind: String,
        id: String,
        changes: Value,
    },
    DeleteGroup {
        kind: String,
        id: String,
    },
    SetAppName {
        key: String,
        name: String,
    },
    SetAppColor {
        key: String,
        color: String,
    },
    SetHidden {
        key: String,
        hidden: bool,
    },
    /// Answers the program's key ("" if the name was empty).
    AddProgram {
        name: String,
    },
    ForgetApps {
        keys: Vec<String>,
    },
    ChangeSetting {
        key: String,
        value: Value,
    },
    ReloadConsoleSettings,
    /// Ask the console to check for new firmware now (and install it).
    CheckConsoleUpdates,
    /// Update the console's firmware from the app over USB (firmware from before that: the
    /// console checks over Wi-Fi itself, as `CheckConsoleUpdates`).
    UpdateConsole,
    /// The window shows the Faders page (previews stream only then, and only over USB).
    SetPreview {
        on: bool,
    },
    /// The main window was shown or hidden (previews stream only while it's shown).
    WindowShown {
        shown: bool,
    },
    /// The window shows these apps: look up their icons.
    WantIcons {
        keys: Vec<String>,
    },
    Reconnect,
    ForgetBle,
    SetAutostart {
        on: bool,
    },
    /// Answers once the check is done (the result is in the snapshot's `update`).
    CheckUpdates,
    /// Downloads and installs the update, or opens the release page for a build that can't.
    InstallUpdate,
    Quit,
}

type Reply = Result<Value, String>;

struct Request {
    cmd: Command,
    reply: Option<oneshot::Sender<Reply>>,
}

/// Talks to the engine from anywhere (windows, tray, the single-instance thread, tests).
#[derive(Clone)]
pub struct EngineHandle {
    tx: mpsc::UnboundedSender<Request>,
}

impl EngineHandle {
    /// Runs a command and waits for its answer.
    pub async fn call(&self, cmd: Command) -> Result<Value, String> {
        let (tx, rx) = oneshot::channel();
        self.tx
            .send(Request {
                cmd,
                reply: Some(tx),
            })
            .map_err(|_| "the app is shutting down".to_string())?;
        rx.await
            .map_err(|_| "the app is shutting down".to_string())?
    }

    /// Queues a command without waiting (works from any thread).
    pub fn send(&self, cmd: Command) {
        let _ = self.tx.send(Request { cmd, reply: None });
    }

    /// The current snapshot as JSON.
    pub async fn state(&self) -> Result<Value, String> {
        self.call(Command::GetState).await
    }
}

/// Starts the engine on the current tokio runtime.
pub fn start(opts: Options) -> (EngineHandle, JoinHandle<()>) {
    let (tx, rx) = mpsc::unbounded_channel();
    let engine = Engine::new(opts, rx);
    let task = tokio::spawn(engine.run());
    (EngineHandle { tx }, task)
}

// ---------------------------------------------------------------- searching

struct SearchParams {
    transport: String,
    serial_port: String,
    use_bluetooth: bool,
    ble_address: String,
}

enum Found {
    /// A link; for Bluetooth, the address to remember.
    Link(Link, Option<String>),
    /// Nothing; the status to show.
    Nothing(String),
}

async fn search(connector: Arc<dyn Connector>, p: SearchParams) -> Found {
    if p.transport == "auto" || p.transport == "usb" {
        if let Some(link) = connector.find_usb(p.serial_port.clone()).await {
            return Found::Link(link, None);
        }
    }
    if p.transport == "ble" || (p.transport == "auto" && p.use_bluetooth) {
        match connector.find_ble(p.ble_address.clone()).await {
            BleOutcome::Unavailable(e) => {
                return Found::Nothing(format!("Bluetooth unavailable: {e}"))
            }
            BleOutcome::Connected(link, address) => return Found::Link(link, Some(address)),
            BleOutcome::ConnectFailed(e) => {
                log::warn!("Bluetooth connect failed: {e}");
                return Found::Nothing(BLE_CONNECT_FAILED.into());
            }
            BleOutcome::NotFound => {}
        }
    }
    let place = match p.transport.as_str() {
        "usb" => "USB",
        "ble" => "Bluetooth",
        _ => "USB or Bluetooth",
    };
    Found::Nothing(format!("No console found over {place}"))
}

/// While on Bluetooth: checks for the console on USB every 15 s; returns once it's there.
async fn usb_watch(connector: Arc<dyn Connector>, preferred: String) {
    loop {
        tokio::time::sleep(USB_CHECK_WHILE_BLE).await;
        if connector.usb_available(preferred.clone()).await {
            return;
        }
    }
}

// ---------------------------------------------------------------- the engine task

enum Event {
    Command(Option<Request>),
    PollDue,
    Polled(Result<Vec<Session>, AudioError>),
    Icon(Option<(String, Option<IconInfo>)>),
    Found(Found),
    RetryDue,
    Line(Option<String>),
    PingDue,
    UsbFound,
    PublishDue,
    Covers(Option<crate::covers::CoverNews>),
    /// A song cover waiting for its turn (Bluetooth) may go now.
    ArtDue,
    /// Time for the regular check for updates.
    UpdateCheckDue,
    Update(UpdateNews),
}

/// What the update tasks tell the engine.
enum UpdateNews {
    Checked(Result<Option<UpdateInfo>, UpdateError>),
    Progress(String),
    Installed(Result<After, UpdateError>),
    /// Fraction of the console firmware downloaded.
    FirmwareProgress(f64),
    /// The console firmware (version, image), downloaded and checked.
    Firmware(Result<(String, Vec<u8>), UpdateError>),
}

/// Console firmware this new or newer takes firmware from the app (FWBEGIN, docs/protocol.md).
const FIRMWARE_FROM_APP_SINCE: (u64, u64, u64) = (0, 4, 7);

fn takes_firmware_from_app(console: &str) -> bool {
    updater::parse_version(console).is_some_and(|v| v >= FIRMWARE_FROM_APP_SINCE)
}

/// The updater's state, as the Python app's `Updater` keeps it.
struct Updates {
    backend: Option<Arc<dyn UpdateBackend>>,
    info: Option<UpdateInfo>,
    /// Shown while busy, or the last error.
    state: String,
    busy: bool,
    /// Busy checking (not installing).
    checking: bool,
    /// The last version logged as available.
    announced: String,
    next_check: Option<Instant>,
    /// Asked to check: answered when the check is done.
    waiting: Vec<oneshot::Sender<Reply>>,
    tx: mpsc::UnboundedSender<UpdateNews>,
    rx: mpsc::UnboundedReceiver<UpdateNews>,
}

impl Updates {
    fn view(&self) -> crate::controller::UpdateState {
        let newer = self.info.as_ref().is_some_and(|i| i.newer);
        crate::controller::UpdateState {
            available: newer,
            version: self.info.as_ref().map(|i| i.version.clone()),
            busy: self.busy,
            message: self.state.clone(),
            can_install: self.backend.as_ref().is_some_and(|b| b.can_install()),
        }
    }
}

struct Engine {
    c: Controller,
    audio_read: Option<AudioThread>,
    connector: Arc<dyn Connector>,
    events: Arc<dyn Events>,
    version: String,
    audio_name: String,
    commands: mpsc::UnboundedReceiver<Request>,
    /// The controller's clock counts from here.
    started: Instant,
    covers: Option<crate::covers::CoverReceiver>,
    updates: Updates,
    autostart: Option<Autostart>,
    /// Whether the start-at-log-in entry is there (read at start and when the window opens).
    autostart_on: Option<bool>,

    status: String,
    link: Option<Link>,
    last_rx: Instant,
    next_ping: Option<Instant>,
    usb_watch: Option<JoinHandle<()>>,
    search: Option<JoinHandle<Found>>,
    /// The connection settings changed while searching: search again when it's done.
    kicked: bool,
    retry_at: Option<Instant>,
    /// When the link now was made.
    link_since: Option<Instant>,
    /// Bluetooth links the console closed at once, in a row.
    ble_quick_closes: u32,
    /// Automatic mode doesn't try Bluetooth until then.
    ble_rest_until: Option<Instant>,
    /// Console firmware is being downloaded.
    fw_downloading: bool,
    /// Update the console once the release check that was asked for is done.
    fw_after_check: bool,
    /// The version the console was last updated to automatically (tried once a run).
    fw_auto_tried: Option<String>,
    /// A link being closed; the next search waits for it (the port must be free to probe).
    closing: Option<JoinHandle<()>>,

    next_poll: Instant,
    polling: Option<oneshot::Receiver<Result<Vec<Session>, AudioError>>>,

    icon_jobs: Option<std::sync::mpsc::Sender<IconRequest>>,
    icon_inline: Option<IconLookup>,
    icon_tx: mpsc::UnboundedSender<(String, Option<IconInfo>)>,
    icon_rx: mpsc::UnboundedReceiver<(String, Option<IconInfo>)>,

    /// The window shows the Faders page.
    ui_preview: bool,
    /// The main window is on screen.
    window_shown: bool,
    /// What the controller was last told about previews.
    preview: bool,

    dirty: bool,
    last_publish: Option<Instant>,
    published: Option<Snapshot>,
    screens_published: u64,
    stopping: bool,
    /// The first audio read is in (the first search waits for it).
    first_read: bool,
}

impl Engine {
    fn new(opts: Options, commands: mpsc::UnboundedReceiver<Request>) -> Engine {
        let (control, audio_read): (Box<dyn AudioBackend>, Option<AudioThread>) = match opts.audio {
            AudioSource::Thread(t) => (Box::new(t.clone()), Some(t)),
            AudioSource::Inline(b) => (b, None),
        };
        let started = Instant::now();
        let mut c = Controller::new(control, opts.config, Box::new(MemoryIconStore::new()))
            .with_clock(Box::new(move || started.elapsed().as_secs_f64()));
        if let Some(media) = opts.media {
            c = c.with_media(media);
        }
        let (icon_tx, icon_rx) = mpsc::unbounded_channel();
        let (icon_jobs, icon_inline) = match opts.icons {
            IconWorker::Thread(lookup) => (Some(icon_thread(lookup, icon_tx.clone())), None),
            IconWorker::Inline(lookup) => (None, Some(lookup)),
        };
        let now = Instant::now();
        let (update_tx, update_rx) = mpsc::unbounded_channel();
        let autostart_on = opts.autostart.as_ref().map(Autostart::enabled);
        Engine {
            c,
            audio_read,
            connector: opts.connector,
            events: opts.events,
            version: opts.version,
            audio_name: opts.audio_name,
            commands,
            started,
            covers: opts.covers,
            updates: Updates {
                next_check: opts
                    .updates
                    .as_ref()
                    .map(|_| now + updater::FIRST_CHECK_AFTER),
                backend: opts.updates,
                info: None,
                state: String::new(),
                busy: false,
                checking: false,
                announced: String::new(),
                waiting: Vec::new(),
                tx: update_tx,
                rx: update_rx,
            },
            autostart: opts.autostart,
            autostart_on,
            status: LOOKING.into(),
            link: None,
            last_rx: now,
            next_ping: None,
            usb_watch: None,
            search: None,
            kicked: false,
            retry_at: None,
            link_since: None,
            ble_quick_closes: 0,
            ble_rest_until: None,
            fw_downloading: false,
            fw_after_check: false,
            fw_auto_tried: None,
            closing: None,
            next_poll: now,
            polling: None,
            icon_jobs,
            icon_inline,
            icon_tx,
            icon_rx,
            ui_preview: false,
            window_shown: true,
            preview: false,
            dirty: true,
            last_publish: None,
            published: None,
            screens_published: 0,
            stopping: false,
            first_read: false,
        }
    }

    async fn run(mut self) {
        // the first search starts once the first audio read is in, or after 2 s at the latest
        self.retry_at = Some(Instant::now() + FIRST_SEARCH_LATEST);
        while !self.stopping {
            let event = self.next_event().await;
            self.handle(event).await;
        }
    }

    async fn next_event(&mut self) -> Event {
        let publish_at = self.dirty.then(|| {
            self.last_publish
                .map_or(Instant::now(), |t| t + PUBLISH_EVERY)
        });
        let next_poll = self.polling.is_none().then_some(self.next_poll);
        let art_at = self
            .c
            .art_due()
            .map(|t| self.started + Duration::from_secs_f64(t.max(0.0)));
        tokio::select! {
            r = self.commands.recv() => Event::Command(r),
            _ = sleep_opt(next_poll) => Event::PollDue,
            r = recv_opt(&mut self.polling) => Event::Polled(r),
            r = self.icon_rx.recv() => Event::Icon(r),
            r = join_opt(&mut self.search) => Event::Found(r),
            _ = sleep_opt(self.retry_at) => Event::RetryDue,
            r = line_opt(self.link.as_mut()) => Event::Line(r),
            _ = sleep_opt(self.next_ping) => Event::PingDue,
            _ = join_opt(&mut self.usb_watch) => Event::UsbFound,
            _ = sleep_opt(publish_at) => Event::PublishDue,
            r = recv_covers(&mut self.covers) => Event::Covers(r),
            _ = sleep_opt(art_at) => Event::ArtDue,
            _ = sleep_opt(self.updates.next_check) => Event::UpdateCheckDue,
            Some(news) = self.updates.rx.recv() => Event::Update(news),
        }
    }

    async fn handle(&mut self, event: Event) {
        let publish = matches!(event, Event::PublishDue);
        match event {
            Event::Command(None) => self.stop(),
            Event::Command(Some(Request {
                cmd: Command::CheckUpdates,
                reply,
            })) => {
                log::debug!("command CheckUpdates");
                self.check_updates(reply);
            }
            Event::Command(Some(req)) => {
                let reply = self.command(req.cmd);
                if let Some(tx) = req.reply {
                    let _ = tx.send(reply);
                }
            }
            Event::PollDue => self.poll(),
            Event::Polled(result) => {
                self.c.refresh_with(result);
                self.schedule_poll();
                self.first_read_done();
            }
            Event::Icon(Some((key, info))) => self.c.icon_loaded(&key, info),
            Event::Icon(None) => {}
            Event::Found(found) => self.found(found),
            Event::RetryDue => {
                self.retry_at = None;
                self.start_search();
            }
            Event::Line(Some(line)) => {
                self.last_rx = Instant::now();
                let was_restarting = self.c.restarting;
                self.c.handle_line(&line);
                if self.c.restarting && !was_restarting && self.link.is_some() {
                    // a console that reboots quickly on a USB-serial port answers pings again
                    // before the link would time out, so it would never get everything again:
                    // drop the link now and find the console again once it's back
                    log::info!("the console is restarting: dropping the link");
                    self.end_session(AFTER_RESTART);
                    self.set_status(RESTARTING);
                }
            }
            Event::Line(None) => {
                log::info!("{} closed", self.link_description());
                self.count_quick_close();
                self.end_session(AFTER_LOST);
            }
            Event::PingDue => {
                self.ping();
                self.c.fw_tick();
            }
            Event::UsbFound => {
                self.usb_watch = None;
                log::info!("console found on USB, switching from Bluetooth");
                self.end_session(AFTER_LOST);
            }
            Event::PublishDue => self.publish(),
            Event::Covers(Some(news)) => {
                if let Some(now) = news.now {
                    self.c.set_now_playing(now);
                }
                self.c.set_covers(news.covers);
            }
            Event::Covers(None) => self.covers = None,
            Event::ArtDue => self.c.sync(),
            Event::UpdateCheckDue => {
                self.updates.next_check = Some(Instant::now() + updater::CHECK_EVERY);
                if self.c.config.check_updates {
                    self.check_updates(None);
                }
            }
            Event::Update(news) => self.update_news(news),
        }
        if self.stopping {
            return;
        }
        self.after_event();
        if !publish {
            self.dirty = true;
        }
    }

    /// What every event may have changed: the status line, icons to look up, previews.
    fn after_event(&mut self) {
        self.maybe_update_console();
        if self.c.take_status_changed() && self.link.is_some() {
            self.update_status();
        }
        if let Some(overlay) = self.c.take_overlay() {
            if self.c.config.volume_overlay {
                self.events.overlay(&overlay);
            }
        }
        for req in self.c.take_icon_requests() {
            if let Some(jobs) = &self.icon_jobs {
                let _ = jobs.send(req);
            } else if let Some(lookup) = &self.icon_inline {
                let _ = self.icon_tx.send((req.key.clone(), lookup(&req)));
            }
        }
        self.update_preview();
    }

    // ------------------------------------------------------------ status

    fn set_status(&mut self, text: &str) {
        if text != self.status {
            self.status = text.to_string();
            log::info!("{text}");
        }
    }

    fn link_description(&self) -> String {
        self.link
            .as_ref()
            .map_or_else(|| "link".into(), Link::description)
    }

    /// The status while connected: firmware and smart home mode once the console said HELLO.
    fn update_status(&mut self) {
        let Some(link) = &self.link else { return };
        if self.c.restarting {
            self.set_status(RESTARTING);
            return;
        }
        let mode = if self.c.mode == "pc" {
            ""
        } else {
            " · console is in smart home mode"
        };
        let ver = self
            .c
            .console_version
            .as_ref()
            .map_or_else(String::new, |v| format!(" · firmware {v}"));
        let text = format!("Connected over {}{ver}{mode}", link.description());
        self.set_status(&text);
    }

    // ------------------------------------------------------------ audio

    fn poll(&mut self) {
        match &self.audio_read {
            Some(thread) => self.polling = Some(thread.read()),
            None => {
                self.c.refresh();
                self.schedule_poll();
                self.first_read_done();
            }
        }
    }

    fn first_read_done(&mut self) {
        if !std::mem::replace(&mut self.first_read, true) {
            self.start_search();
        }
    }

    fn schedule_poll(&mut self) {
        let every = self.c.config.poll_interval;
        let every = if every.is_finite() {
            every.clamp(MIN_POLL, 3600.0)
        } else {
            0.3
        };
        self.next_poll = Instant::now() + Duration::from_secs_f64(every);
    }

    // ------------------------------------------------------------ the link

    fn start_search(&mut self) {
        if self.search.is_some() || self.link.is_some() || self.stopping {
            return;
        }
        self.retry_at = None;
        let resting = self.ble_rest_until.is_some_and(|t| Instant::now() < t);
        let cfg = &self.c.config;
        let params = SearchParams {
            transport: cfg.transport.clone(),
            serial_port: cfg.serial_port.clone(),
            use_bluetooth: cfg.use_bluetooth && !resting,
            ble_address: cfg.ble_address.clone(),
        };
        let connector = self.connector.clone();
        let closing = self.closing.take();
        self.search = Some(tokio::spawn(async move {
            if let Some(closing) = closing {
                let _ = closing.await;
            }
            search(connector, params).await
        }));
    }

    fn found(&mut self, found: Found) {
        self.search = None;
        if std::mem::take(&mut self.kicked) {
            // the settings changed while searching: what was found may not be wanted any more
            if let Found::Link(link, _) = found {
                self.closing = Some(tokio::spawn(link.close()));
            }
            self.start_search();
            return;
        }
        match found {
            Found::Nothing(status) => {
                // a console that said RESTART and isn't back yet is just not found
                self.c.restarting = false;
                self.set_status(&status);
                self.retry_at = Some(Instant::now() + RETRY_EVERY);
            }
            Found::Link(link, address) => {
                if let Some(address) = address {
                    if self.c.config.ble_address != address {
                        self.c.config.ble_address = address;
                        self.c.config.save();
                    }
                }
                self.begin_session(link);
            }
        }
    }

    /// A link ended by the console: a Bluetooth one it closed at once counts towards resting
    /// Bluetooth (a console locked to another PC accepts the link and drops it straight away,
    /// and trying every few seconds only keeps its Bluetooth busy).
    fn count_quick_close(&mut self) {
        let quick = self.link.as_ref().is_some_and(|l| l.kind == LinkKind::Ble)
            && self
                .link_since
                .is_some_and(|t| t.elapsed() < BLE_QUICK_CLOSE);
        if !quick {
            self.ble_quick_closes = 0;
            return;
        }
        self.ble_quick_closes += 1;
        if self.ble_quick_closes >= BLE_QUICK_CLOSES {
            log::info!(
                "the console keeps closing Bluetooth at once (paired to another PC? Use 'Pair \
                 new PC' on the console): not trying Bluetooth again for a minute"
            );
            self.ble_quick_closes = 0;
            self.ble_rest_until = Some(Instant::now() + BLE_REST);
        }
    }

    fn begin_session(&mut self, link: Link) {
        self.link_since = Some(Instant::now());
        let out = link.out.clone();
        self.c.attach(Box::new(move |line: &str| {
            let _ = out.send(line.to_string());
        }));
        // over Bluetooth at most one song cover a second, so they don't crowd out the rest
        self.c.set_art_gap(if link.kind == LinkKind::Ble {
            BLE_ART_GAP.as_secs_f64()
        } else {
            0.0
        });
        let now = Instant::now();
        self.last_rx = now;
        self.next_ping = Some(now + PING_EVERY);
        let text = format!("Connected over {}", link.description());
        if link.kind == LinkKind::Ble && self.c.config.transport == "auto" {
            let connector = self.connector.clone();
            let preferred = self.c.config.serial_port.clone();
            self.usb_watch = Some(tokio::spawn(usb_watch(connector, preferred)));
        }
        let _ = link.out.send(protocol::hello(&self.version));
        self.link = Some(link);
        self.set_status(&text);
        self.update_preview();
        self.c.sync();
    }

    /// Drops the link; searches again after `wait` (unless the engine is stopping).
    fn end_session(&mut self, wait: Duration) {
        if let Some(watch) = self.usb_watch.take() {
            watch.abort();
        }
        self.next_ping = None;
        self.c.detach();
        if let Some(link) = self.link.take() {
            let previous = self.closing.take();
            self.closing = Some(tokio::spawn(async move {
                if let Some(previous) = previous {
                    let _ = previous.await;
                }
                link.close().await;
            }));
        }
        if self.stopping {
            return;
        }
        self.set_status(DISCONNECTED);
        if wait.is_zero() {
            self.start_search();
        } else {
            self.retry_at = Some(Instant::now() + wait);
        }
    }

    fn ping(&mut self) {
        let now = Instant::now();
        self.next_ping = Some(now + PING_EVERY);
        if now.duration_since(self.last_rx) > SILENT_LIMIT {
            log::info!("console stopped answering");
            self.end_session(AFTER_LOST);
            return;
        }
        if let Some(link) = &self.link {
            let _ = link.out.send(protocol::ping());
        }
    }

    /// Drop the link and search at once (the connection settings changed).
    fn reconnect(&mut self) {
        self.ble_rest_until = None;
        self.ble_quick_closes = 0;
        if self.link.is_some() {
            self.end_session(Duration::ZERO);
        } else if self.search.is_some() {
            self.kicked = true;
        } else {
            self.start_search();
        }
    }

    /// Previews stream while the window is shown on the Faders page, `live_screens` is on and the
    /// link is USB.
    fn update_preview(&mut self) {
        let usb = self.link.as_ref().is_some_and(|l| l.kind == LinkKind::Usb);
        let want = self.ui_preview && self.window_shown && self.c.config.live_screens && usb;
        if want != self.preview {
            self.preview = want;
            self.c.set_preview(want);
        }
    }

    fn stop(&mut self) {
        self.stopping = true;
        if let Some(search) = self.search.take() {
            search.abort();
        }
        self.end_session(Duration::ZERO);
        self.icon_jobs = None;
    }

    // ------------------------------------------------------------ the windows

    fn snapshot(&self) -> Snapshot {
        let mut snap = self.c.snapshot();
        snap.status = self.status.clone();
        snap.connection = self.link.as_ref().map(|l| Connection {
            kind: l.kind.as_str().into(),
            description: l.name.clone(),
            firmware: self.c.console_version.clone(),
        });
        snap.audio_backend = self.audio_name.clone();
        snap.update = self.updates.view();
        snap.console_latest = self.console_latest();
        snap.autostart = self.autostart_on;
        snap
    }

    // ------------------------------------------------------------ updates

    /// Looks for a new release in the background (unless already busy). `reply` is answered
    /// when it's done.
    fn check_updates(&mut self, reply: Option<oneshot::Sender<Reply>>) {
        let Some(backend) = self.updates.backend.clone() else {
            if let Some(tx) = reply {
                let _ = tx.send(Err("Updates aren't available here.".into()));
            }
            return;
        };
        if self.updates.checking {
            self.updates.waiting.extend(reply);
            return;
        }
        if self.updates.busy {
            // installing: no check now
            if let Some(tx) = reply {
                let _ = tx.send(Ok(Value::Null));
            }
            return;
        }
        self.updates.waiting.extend(reply);
        self.updates.busy = true;
        self.updates.checking = true;
        let tx = self.updates.tx.clone();
        tokio::spawn(async move {
            let result = backend.check().await;
            let _ = tx.send(UpdateNews::Checked(result));
        });
    }

    /// Downloads and installs the available update; a build that can't install updates opens
    /// the release page instead.
    fn install_update(&mut self) -> Reply {
        let Some(backend) = self.updates.backend.clone() else {
            return Err("Updates aren't available here.".into());
        };
        let Some(info) = self.updates.info.clone().filter(|i| i.newer) else {
            return Ok(Value::Null);
        };
        if !backend.can_install() {
            let url = if info.page_url.is_empty() {
                updater::RELEASES_PAGE
            } else {
                &info.page_url
            };
            log::info!("opening the release page {url}");
            return backend.open_page(url).map(|()| Value::Null);
        }
        if self.updates.busy {
            return Ok(Value::Null);
        }
        self.updates.busy = true;
        self.updates.state = "Downloading update…".into();
        log::info!("downloading version {}", info.version);
        let tx = self.updates.tx.clone();
        tokio::spawn(async move {
            let shown = Arc::new(std::sync::Mutex::new(-1i64));
            let progress_tx = tx.clone();
            let progress = Box::new(move |f: f64| {
                let percent = (f * 100.0) as i64;
                let mut last = shown.lock().unwrap();
                if *last != percent {
                    *last = percent;
                    let text = format!("Downloading update… {percent}%");
                    let _ = progress_tx.send(UpdateNews::Progress(text));
                }
            });
            let result = backend.install(info, progress).await;
            let _ = tx.send(UpdateNews::Installed(result));
        });
        Ok(Value::Null)
    }

    // ------------------------------------------------------------ the console's firmware

    /// The newest release's version when it's newer than the console's firmware.
    fn console_latest(&self) -> Option<String> {
        let console = self.c.console_version.as_deref()?;
        let info = self.updates.info.as_ref()?;
        (updater::is_newer(&info.version, console) && !info.firmware_url.is_empty())
            .then(|| info.version.clone())
    }

    fn console_update_note(&mut self, version: &str, stage: &str, message: &str) {
        self.c.console_update = Some(crate::controller::ConsoleUpdate {
            version: version.into(),
            stage: stage.into(),
            progress: if stage == "done" { 1.0 } else { 0.0 },
            message: message.into(),
        });
    }

    /// Updates the console to the newest release: the app downloads the firmware and sends it
    /// over USB. Over Bluetooth, or with firmware from before updates from the app, the console
    /// is asked to check over Wi-Fi itself (`manual` only).
    fn update_console(&mut self, manual: bool) -> Reply {
        if self.c.fw_busy() || self.fw_downloading {
            return Ok(Value::Null);
        }
        let Some(console) = self.c.console_version.clone() else {
            return Err("The console isn't connected.".into());
        };
        let usb = self.link.as_ref().is_some_and(|l| l.kind == LinkKind::Usb);
        if !usb || !takes_firmware_from_app(&console) {
            if manual {
                self.c.check_console_updates();
            }
            return Ok(Value::Null);
        }
        let Some(info) = self.updates.info.clone() else {
            if manual {
                // no release known yet: look first, then update
                self.fw_after_check = true;
                self.check_updates(None);
            }
            return Ok(Value::Null);
        };
        if !updater::is_newer(&info.version, &console) {
            if manual {
                self.console_update_note(
                    &console,
                    "done",
                    &format!("The console is up to date ({console})."),
                );
            }
            return Ok(Value::Null);
        }
        let Some(backend) = self.updates.backend.clone() else {
            return Err("Updates aren't available here.".into());
        };
        self.fw_downloading = true;
        self.console_update_note(&info.version, "downloading", "");
        log::info!("downloading console firmware {}", info.version);
        let tx = self.updates.tx.clone();
        tokio::spawn(async move {
            let progress_tx = tx.clone();
            let shown = Arc::new(std::sync::Mutex::new(-1i64));
            let progress = Box::new(move |f: f64| {
                let percent = (f * 100.0) as i64;
                let mut last = shown.lock().unwrap();
                if *last != percent {
                    *last = percent;
                    let _ = progress_tx.send(UpdateNews::FirmwareProgress(f));
                }
            });
            let version = info.version.clone();
            let result = backend
                .firmware(info, progress)
                .await
                .map(|data| (version, data));
            let _ = tx.send(UpdateNews::Firmware(result));
        });
        Ok(Value::Null)
    }

    /// A console that's older than the newest release, connected over USB, with "Install
    /// console firmware updates automatically" on, is updated from the app (once a run for each
    /// version, so a failing update isn't tried again and again).
    fn maybe_update_console(&mut self) {
        if self.c.fw_busy() || self.fw_downloading || !self.c.settings_loaded {
            return;
        }
        if self
            .c
            .console_settings
            .get("autoUpdate")
            .map(String::as_str)
            != Some("1")
        {
            return;
        }
        let Some(latest) = self.console_latest() else {
            return;
        };
        let usb = self.link.as_ref().is_some_and(|l| l.kind == LinkKind::Usb);
        let console = self.c.console_version.clone().unwrap_or_default();
        if !usb
            || !takes_firmware_from_app(&console)
            || self.fw_auto_tried.as_deref() == Some(&latest)
        {
            return;
        }
        log::info!("the console has {console}, {latest} is out: updating it");
        self.fw_auto_tried = Some(latest);
        let _ = self.update_console(false);
    }

    fn update_news(&mut self, news: UpdateNews) {
        let u = &mut self.updates;
        match news {
            UpdateNews::Checked(result) => {
                u.busy = false;
                u.checking = false;
                match result {
                    Ok(info) => {
                        u.state.clear();
                        if let Some(i) = info.as_ref().filter(|i| i.newer) {
                            if u.announced != i.version {
                                u.announced = i.version.clone();
                                log::info!("update available: {} ({})", i.version, i.page_url);
                            }
                        }
                        u.info = info;
                    }
                    Err(e) => {
                        log::info!("{e}");
                        u.state = e.0;
                    }
                }
                if std::mem::take(&mut self.fw_after_check) {
                    let _ = self.update_console(true);
                }
                let u = &mut self.updates;
                for tx in u.waiting.drain(..) {
                    let _ = tx.send(Ok(Value::Null));
                }
                let now = u
                    .backend
                    .as_ref()
                    .is_some_and(|b| b.install_when_found() && b.can_install())
                    && u.info.as_ref().is_some_and(|i| i.newer);
                if now {
                    log::info!("installing the update at once ({})", updater::INSTALL_ENV);
                    if let Err(e) = self.install_update() {
                        log::warn!("{e}");
                    }
                }
            }
            UpdateNews::FirmwareProgress(f) => {
                if let Some(cu) = self
                    .c
                    .console_update
                    .as_mut()
                    .filter(|cu| cu.stage == "downloading")
                {
                    cu.progress = f;
                }
            }
            UpdateNews::Firmware(result) => {
                self.fw_downloading = false;
                let usb = self.link.as_ref().is_some_and(|l| l.kind == LinkKind::Usb);
                match result {
                    Ok((version, data)) if usb => self.c.send_firmware(&version, Arc::new(data)),
                    Ok((version, _)) => self.console_update_note(
                        &version,
                        "failed",
                        "The console isn't connected over USB any more.",
                    ),
                    Err(e) => {
                        log::warn!("{e}");
                        let version = self
                            .c
                            .console_update
                            .as_ref()
                            .map(|cu| cu.version.clone())
                            .unwrap_or_default();
                        self.console_update_note(&version, "failed", &e.0);
                    }
                }
            }
            UpdateNews::Progress(text) => {
                if u.busy {
                    u.state = text;
                }
            }
            UpdateNews::Installed(result) => {
                u.busy = false;
                match result {
                    Ok(after) => {
                        u.state.clear();
                        if let After::Restart(exe) = after {
                            log::info!("update installed: starting {} again", exe.display());
                            updater::restart_after_quit(exe);
                        } else {
                            log::info!("the installer takes over: quitting");
                        }
                        self.stop();
                        self.events.quit();
                    }
                    Err(e) => {
                        log::warn!("{e}");
                        u.state = e.0;
                    }
                }
            }
        }
    }

    fn set_autostart(&mut self, on: bool) -> Reply {
        let Some(a) = &self.autostart else {
            return Err("Start at log-in can't be changed here.".into());
        };
        let result = a.set_enabled(on);
        self.autostart_on = Some(a.enabled());
        match result {
            Ok(()) => {
                log::info!("start at log-in {}", on_off(on));
                Ok(Value::Null)
            }
            Err(e) => {
                log::warn!("can't change start at log-in: {e}");
                Err(e)
            }
        }
    }

    fn publish(&mut self) {
        self.last_publish = Some(Instant::now());
        self.dirty = false;
        let snap = self.snapshot();
        if self.published.as_ref() != Some(&snap) {
            self.events.state(&snap);
            self.published = Some(snap);
        }
        if self.c.screen_version != self.screens_published {
            self.screens_published = self.c.screen_version;
            let b64 = base64::engine::general_purpose::STANDARD;
            let screens = Screens {
                screens: self
                    .c
                    .screens
                    .iter()
                    .map(|(n, s)| {
                        (
                            *n,
                            ScreenFrame {
                                width: s.width,
                                height: s.height,
                                data: b64.encode(&s.pixels),
                            },
                        )
                    })
                    .collect(),
            };
            self.events.screens(&screens);
        }
    }

    // ------------------------------------------------------------ commands

    fn command(&mut self, cmd: Command) -> Reply {
        log::debug!("command {cmd:?}");
        match cmd {
            Command::GetState => serde_json::to_value(self.snapshot()).map_err(|e| e.to_string()),
            Command::GoToPage { page } => {
                self.c.go_to_page(page);
                Ok(Value::Null)
            }
            Command::SetFromWindow { page, fader, value } => {
                self.c.set_from_window(page, fader, value);
                Ok(Value::Null)
            }
            Command::SetMaster { value } => {
                self.c.set_master(value);
                Ok(Value::Null)
            }
            Command::ToggleMute { keys } => {
                self.c.toggle_mute(&keys);
                Ok(Value::Null)
            }
            Command::ChangeSetting { key, value } => {
                self.c.change_setting(&key, SettingValue::from_json(&value));
                Ok(Value::Null)
            }
            Command::ReloadConsoleSettings => {
                self.c.reload_console_settings();
                Ok(Value::Null)
            }
            Command::UpdateConsole => self.update_console(true),
            Command::CheckConsoleUpdates => {
                self.c.check_console_updates();
                Ok(Value::Null)
            }
            Command::SetPreview { on } => {
                self.ui_preview = on;
                self.update_preview();
                Ok(Value::Null)
            }
            Command::WindowShown { shown } => {
                if shown {
                    // the entry may have changed outside the app (the installer, the Python app)
                    self.autostart_on = self.autostart.as_ref().map(Autostart::enabled);
                }
                self.window_shown = shown;
                self.update_preview();
                Ok(Value::Null)
            }
            Command::WantIcons { keys } => {
                for key in &keys {
                    self.c.want_icon(Some(key));
                }
                Ok(Value::Null)
            }
            Command::Reconnect => {
                self.reconnect();
                Ok(Value::Null)
            }
            Command::ForgetBle => {
                self.c.config.ble_address.clear();
                self.c.config.save();
                self.reconnect();
                Ok(Value::Null)
            }
            Command::SetAutostart { on } => self.set_autostart(on),
            Command::CheckUpdates => unreachable!("answered in handle()"),
            Command::InstallUpdate => self.install_update(),
            Command::Quit => {
                log::info!("quitting");
                self.stop();
                self.events.quit();
                Ok(Value::Null)
            }
            edit => {
                let reply = self.edit_config(edit);
                if reply.is_ok() {
                    self.c.sync();
                }
                reply
            }
        }
    }

    /// The commands that change the settings: each saves `config.json`.
    fn edit_config(&mut self, cmd: Command) -> Reply {
        let cfg = &mut self.c.config;
        let mut reconnect = false;
        let reply = match cmd {
            Command::SetSlot { page, fader, slot } => {
                if page >= cfg.pages.len() || fader >= NUM_FADERS {
                    return Err("no such fader".into());
                }
                let slot: Slot =
                    serde_json::from_value(slot).map_err(|e| format!("bad slot: {e}"))?;
                cfg.pages[page].faders[fader] = slot;
                cfg.tidy(); // an unknown slot type becomes "empty"
                Value::Null
            }
            Command::AddPage { name } => {
                let n = cfg.pages.len() + 1;
                let name = name.trim();
                let name = if name.is_empty() {
                    format!("Page {n}")
                } else {
                    name.to_string()
                };
                cfg.pages
                    .push(Page::new(&name, vec![Slot::empty(); NUM_FADERS]));
                json!(cfg.pages.len() - 1)
            }
            Command::RenamePage { page, name } => {
                let p = cfg.pages.get_mut(page).ok_or("no such page")?;
                let name = name.trim();
                if name.is_empty() {
                    return Ok(Value::Null);
                }
                p.name = name.to_string();
                Value::Null
            }
            Command::RemovePage { page } => {
                if page >= cfg.pages.len() {
                    return Err("no such page".into());
                }
                if cfg.pages.len() <= 1 {
                    return Err("There has to be at least one page.".into());
                }
                cfg.pages.remove(page);
                Value::Null
            }
            Command::MovePage { from, to } => {
                if from >= cfg.pages.len() || to >= cfg.pages.len() {
                    return Err("no such page".into());
                }
                let p = cfg.pages.remove(from);
                cfg.pages.insert(to, p);
                Value::Null
            }
            Command::SetConfig { key, value } => {
                reconnect = set_config(cfg, &key, &value)?;
                Value::Null
            }
            Command::CreateGroup { kind, name } => {
                let collection = group_kind(&kind)?;
                let noun = if collection { "collection" } else { "group" };
                let name = name.trim();
                let g = Group {
                    id: config::new_id(if collection { "c" } else { "j" }),
                    name: if name.is_empty() {
                        format!("New {noun}")
                    } else {
                        name.to_string()
                    },
                    apps: vec![],
                    color: String::new(),
                    folders: collection.then(Vec::new),
                };
                let id = g.id.clone();
                groups_mut(cfg, collection).push(g);
                json!(id)
            }
            Command::UpdateGroup { kind, id, changes } => {
                let collection = group_kind(&kind)?;
                let g = groups_mut(cfg, collection)
                    .iter_mut()
                    .find(|g| g.id == id)
                    .ok_or("no such group")?;
                update_group(g, collection, &changes)?;
                Value::Null
            }
            Command::DeleteGroup { kind, id } => {
                let collection = group_kind(&kind)?;
                let groups = groups_mut(cfg, collection);
                let before = groups.len();
                groups.retain(|g| g.id != id);
                if groups.len() == before {
                    return Err("no such group".into());
                }
                for p in &mut cfg.pages {
                    for f in &mut p.faders {
                        if f.kind() == kind && f.group_id() == Some(id.as_str()) {
                            *f = Slot::empty();
                        }
                    }
                }
                Value::Null
            }
            Command::SetAppName { key, name } => {
                let name = name.trim();
                let before = cfg.names.clone();
                if name.is_empty() {
                    cfg.names.shift_remove(&key);
                } else {
                    cfg.names.insert(key, name.to_string());
                }
                if cfg.names == before {
                    return Ok(Value::Null); // nothing to save
                }
                Value::Null
            }
            Command::SetAppColor { key, color } => {
                let color = color.trim().trim_start_matches('#').to_uppercase();
                if color.is_empty() {
                    cfg.colors.shift_remove(&key);
                } else {
                    cfg.colors.insert(key, color);
                }
                Value::Null
            }
            Command::SetHidden { key, hidden } => {
                cfg.hidden.retain(|h| h.to_lowercase() != key);
                if hidden {
                    cfg.hidden.push(key);
                }
                Value::Null
            }
            Command::AddProgram { name } => {
                let key = normalise_program(&name, cfg!(windows));
                if !key.is_empty() && !cfg.known_apps.contains_key(&key) {
                    let stem = key.rsplit_once('.').map_or(key.as_str(), |(s, _)| s);
                    let mut app = KnownApp::default();
                    app.0.insert("name".into(), json!(py::title(stem)));
                    app.0.insert("path".into(), json!(""));
                    app.0.insert("icon".into(), json!(""));
                    cfg.known_apps.insert(key.clone(), app);
                } else {
                    return Ok(json!(key)); // nothing to save
                }
                json!(key)
            }
            Command::ForgetApps { keys } => {
                cfg.known_apps.retain(|k, _| !keys.contains(k));
                cfg.names.retain(|k, _| !keys.contains(k));
                cfg.colors.retain(|k, _| !keys.contains(k));
                Value::Null
            }
            other => return Err(format!("not a settings command: {other:?}")),
        };
        cfg.save();
        if reconnect {
            self.reconnect();
        }
        Ok(reply)
    }
}

fn on_off(on: bool) -> &'static str {
    if on {
        "on"
    } else {
        "off"
    }
}

/// "collection" -> true, "joined" -> false.
fn group_kind(kind: &str) -> Result<bool, String> {
    match kind {
        "collection" => Ok(true),
        "joined" => Ok(false),
        _ => Err(format!("no group kind {kind:?}")),
    }
}

fn groups_mut(cfg: &mut Config, collection: bool) -> &mut Vec<Group> {
    if collection {
        &mut cfg.collections
    } else {
        &mut cfg.joined
    }
}

fn strings(v: &Value, what: &str) -> Result<Vec<String>, String> {
    v.as_array()
        .and_then(|a| a.iter().map(|s| s.as_str().map(str::to_string)).collect())
        .ok_or_else(|| format!("{what} must be a list of text"))
}

fn update_group(g: &mut Group, collection: bool, changes: &Value) -> Result<(), String> {
    let changes = changes.as_object().ok_or("changes must be an object")?;
    for (key, v) in changes {
        match key.as_str() {
            "name" => {
                let name = v.as_str().ok_or("name must be text")?.trim();
                if !name.is_empty() {
                    g.name = name.to_string();
                }
            }
            "apps" => g.apps = strings(v, "apps")?,
            "color" => {
                let c = v.as_str().ok_or("color must be text")?;
                g.color = c.trim().trim_start_matches('#').to_uppercase();
            }
            "folders" if collection => {
                g.folders = Some(
                    strings(v, "folders")?
                        .into_iter()
                        .map(|f| f.trim().to_string())
                        .filter(|f| !f.is_empty())
                        .collect(),
                );
            }
            other => return Err(format!("a group has no {other:?}")),
        }
    }
    Ok(())
}

/// The settings the windows change one at a time. Returns whether the link must be found again.
fn set_config(cfg: &mut Config, key: &str, value: &Value) -> Result<bool, String> {
    const KEYS: [&str; 14] = [
        "transport",
        "use_bluetooth",
        "serial_port",
        "ble_address",
        "extra_pages",
        "hidden",
        "names",
        "colors",
        "buttons",
        "knob",
        "knob_step",
        "show_screens",
        "poll_interval",
        "check_updates",
    ];
    if !KEYS.contains(&key) && !matches!(key, "show_covers" | "volume_overlay" | "live_screens") {
        return Err(format!("no setting {key:?}"));
    }
    match key {
        "transport" if !matches!(value.as_str(), Some("auto" | "usb" | "ble")) => {
            return Err("transport must be auto, usb or ble".into())
        }
        "knob" if !matches!(value.as_str(), Some("master" | "pages")) => {
            return Err("knob must be master or pages".into())
        }
        "knob_step" if !value.as_i64().is_some_and(|n| (1..=20).contains(&n)) => {
            return Err("knob_step must be 1 to 20".into())
        }
        "poll_interval" if !value.as_f64().is_some_and(|n| n > 0.0) => {
            return Err("poll_interval must be a positive number".into())
        }
        _ => {}
    }
    if !cfg.set_value(key, value) {
        return Err(format!("{key} can't be {value}"));
    }
    Ok(matches!(
        key,
        "transport" | "use_bluetooth" | "serial_port" | "ble_address"
    ))
}

/// A program name as typed: lower case, and on Windows `.exe` added when there's no extension.
pub fn normalise_program(text: &str, windows: bool) -> String {
    let mut key = text.trim().to_lowercase();
    if windows && !key.is_empty() && !key.contains('.') {
        key.push_str(".exe");
    }
    key
}

fn icon_thread(
    lookup: IconLookup,
    results: mpsc::UnboundedSender<(String, Option<IconInfo>)>,
) -> std::sync::mpsc::Sender<IconRequest> {
    let (tx, rx) = std::sync::mpsc::channel::<IconRequest>();
    let spawned = std::thread::Builder::new()
        .name("icons".into())
        .spawn(move || {
            for req in rx {
                let info = lookup(&req);
                if results.send((req.key, info)).is_err() {
                    return;
                }
            }
        });
    if let Err(e) = spawned {
        log::warn!("can't start the icon thread: {e}");
    }
    tx
}

// ---------------------------------------------------------------- select helpers

async fn sleep_opt(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

async fn recv_opt<T>(
    rx: &mut Option<oneshot::Receiver<Result<T, AudioError>>>,
) -> Result<T, AudioError> {
    let Some(r) = rx.as_mut() else {
        return std::future::pending().await;
    };
    let result = r
        .await
        .unwrap_or_else(|_| Err(AudioError("the audio thread stopped".into())));
    *rx = None;
    result
}

async fn join_opt<T>(handle: &mut Option<JoinHandle<T>>) -> T {
    let Some(h) = handle.as_mut() else {
        return std::future::pending().await;
    };
    match h.await {
        Ok(v) => {
            *handle = None;
            v
        }
        Err(e) => {
            // aborted or panicked: never finishes
            log::debug!("task ended: {e}");
            *handle = None;
            std::future::pending().await
        }
    }
}

async fn recv_covers(
    rx: &mut Option<crate::covers::CoverReceiver>,
) -> Option<crate::covers::CoverNews> {
    match rx {
        Some(rx) => rx.recv().await,
        None => std::future::pending().await,
    }
}

async fn line_opt(link: Option<&mut Link>) -> Option<String> {
    match link {
        Some(link) => link.lines.recv().await,
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests;
