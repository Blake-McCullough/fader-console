//! The engine against fake consoles and fake audio, in tokio's paused time: every wait below is
//! virtual, so the 2 s / 6 s / 15 s timings are checked exactly and the tests run instantly.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use serde_json::json;

use super::*;
use crate::audio::{FakeAudio, MASTER};
use crate::transport::BoxFuture;

const VERSION: &str = "9.9.9-test";

/// The console's end of a fake link.
struct ConsoleEnd {
    kind: LinkKind,
    from_app: mpsc::UnboundedReceiver<String>,
    to_app: mpsc::UnboundedSender<String>,
    closed: Arc<AtomicBool>,
}

impl ConsoleEnd {
    /// Everything the app sent since the last call.
    fn drain(&mut self) -> Vec<String> {
        let mut lines = Vec::new();
        while let Ok(line) = self.from_app.try_recv() {
            lines.push(line);
        }
        lines
    }

    fn say(&self, line: &str) {
        self.to_app.send(line.to_string()).unwrap();
    }

    fn closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }
}

/// Which consoles the fake connector finds.
#[derive(Default)]
struct World {
    /// Port name of a console plugged in over USB.
    usb: Option<String>,
    /// Address of a console in Bluetooth range.
    ble: Option<String>,
    ble_connect_fails: bool,
    ble_unavailable: Option<String>,
    /// How long a Bluetooth search takes.
    ble_delay: Duration,
    usb_searches: usize,
    usb_checks: usize,
    /// The address each Bluetooth search was asked for.
    ble_searches: Vec<String>,
}

struct FakeConnector {
    world: Mutex<World>,
    ends: mpsc::UnboundedSender<ConsoleEnd>,
}

fn fake_link(kind: LinkKind, name: &str) -> (Link, ConsoleEnd) {
    let (to_app, lines) = mpsc::unbounded_channel();
    let (out, from_app) = mpsc::unbounded_channel();
    let closed = Arc::new(AtomicBool::new(false));
    let flag = closed.clone();
    let closer = Box::pin(async move { flag.store(true, Ordering::SeqCst) });
    (
        Link::new(kind, name, lines, out, closer),
        ConsoleEnd {
            kind,
            from_app,
            to_app,
            closed,
        },
    )
}

impl Connector for FakeConnector {
    fn find_usb(&self, preferred: String) -> BoxFuture<'static, Option<Link>> {
        let mut w = self.world.lock().unwrap();
        w.usb_searches += 1;
        let found = w
            .usb
            .clone()
            .filter(|port| preferred.is_empty() || *port == preferred)
            .map(|port| {
                let (link, end) = fake_link(LinkKind::Usb, &port);
                self.ends.send(end).unwrap();
                link
            });
        Box::pin(async move { found })
    }

    fn usb_available(&self, _preferred: String) -> BoxFuture<'static, bool> {
        let mut w = self.world.lock().unwrap();
        w.usb_checks += 1;
        let there = w.usb.is_some();
        Box::pin(async move { there })
    }

    fn find_ble(&self, address: String) -> BoxFuture<'static, BleOutcome> {
        let mut w = self.world.lock().unwrap();
        w.ble_searches.push(address.clone());
        let delay = w.ble_delay;
        let outcome = if let Some(e) = &w.ble_unavailable {
            BleOutcome::Unavailable(e.clone())
        } else {
            match w.ble.clone() {
                Some(addr) if address.is_empty() || address == addr => {
                    if w.ble_connect_fails {
                        BleOutcome::ConnectFailed("timed out connecting".into())
                    } else {
                        let (link, end) = fake_link(LinkKind::Ble, &addr);
                        self.ends.send(end).unwrap();
                        BleOutcome::Connected(link, addr)
                    }
                }
                _ => BleOutcome::NotFound,
            }
        };
        Box::pin(async move {
            tokio::time::sleep(delay).await;
            outcome
        })
    }
}

/// What the engine published.
#[derive(Default)]
struct Recorder {
    states: Mutex<Vec<(Instant, Value)>>,
    screens: Mutex<Vec<Screens>>,
    quit: AtomicBool,
    overlays: Mutex<Vec<Overlay>>,
}

impl Events for Recorder {
    fn state(&self, snapshot: &Snapshot) {
        let v = serde_json::to_value(snapshot).unwrap();
        self.states.lock().unwrap().push((Instant::now(), v));
    }
    fn screens(&self, screens: &Screens) {
        self.screens.lock().unwrap().push(screens.clone());
    }
    fn quit(&self) {
        self.quit.store(true, Ordering::SeqCst);
    }
    fn overlay(&self, overlay: &Overlay) {
        self.overlays.lock().unwrap().push(overlay.clone());
    }
}

struct H {
    engine: EngineHandle,
    task: JoinHandle<()>,
    connector: Arc<FakeConnector>,
    ends: mpsc::UnboundedReceiver<ConsoleEnd>,
    audio: FakeAudio,
    events: Arc<Recorder>,
    dir: tempfile::TempDir,
    /// Song cover changes, as the watcher sends them.
    covers: mpsc::UnboundedSender<crate::covers::CoverNews>,
}

fn start(setup: impl FnOnce(&mut Config, &mut World)) -> H {
    start_with_icons(Arc::new(|_| None), setup)
}

fn start_with_icons(lookup: IconLookup, setup: impl FnOnce(&mut Config, &mut World)) -> H {
    start_full(lookup, None, None, setup)
}

fn start_full(
    lookup: IconLookup,
    updates: Option<Arc<dyn UpdateBackend>>,
    autostart: Option<Autostart>,
    setup: impl FnOnce(&mut Config, &mut World),
) -> H {
    let dir = tempfile::tempdir().unwrap();
    let mut config = Config::load_from(&dir.path().join("config.json"));
    let mut world = World::default();
    setup(&mut config, &mut world);
    let audio = FakeAudio::new([
        Session::new(MASTER, "Master", 0.5, false),
        Session::new("spotify", "Spotify", 0.8, false),
        Session::new("discord", "Discord", 0.3, false),
    ]);
    let (ends_tx, ends) = mpsc::unbounded_channel();
    let connector = Arc::new(FakeConnector {
        world: Mutex::new(world),
        ends: ends_tx,
    });
    let events = Arc::new(Recorder::default());
    let (covers, covers_rx) = mpsc::unbounded_channel();
    let (engine, task) = super::start(Options {
        config,
        audio: AudioSource::Inline(Box::new(audio.clone())),
        audio_name: "fake".into(),
        connector: connector.clone(),
        events: events.clone(),
        icons: IconWorker::Inline(lookup),
        media: None,
        version: VERSION.into(),
        covers: Some(covers_rx),
        updates,
        autostart,
    });
    H {
        engine,
        task,
        connector,
        ends,
        audio,
        events,
        dir,
        covers,
    }
}

impl H {
    /// The next link the engine opens.
    async fn link(&mut self) -> ConsoleEnd {
        tokio::time::timeout(Duration::from_secs(60), self.ends.recv())
            .await
            .expect("no link within 60 s")
            .unwrap()
    }

    async fn status(&self) -> String {
        self.engine.state().await.unwrap()["status"]
            .as_str()
            .unwrap()
            .to_string()
    }

    fn world<R>(&self, f: impl FnOnce(&mut World) -> R) -> R {
        f(&mut self.connector.world.lock().unwrap())
    }

    /// config.json as saved.
    fn saved(&self) -> Value {
        let text = std::fs::read_to_string(self.dir.path().join("config.json")).unwrap();
        serde_json::from_str(&text).unwrap()
    }

    async fn call(&self, cmd: Command) -> Result<Value, String> {
        self.engine.call(cmd).await
    }
}

/// Lets the engine handle what's waiting, with (almost) no time passing.
async fn settle() {
    tokio::time::sleep(Duration::from_millis(1)).await;
}

/// Waits until `t0 + secs` (virtual time).
async fn at(t0: Instant, secs: f64) {
    tokio::time::sleep_until(t0 + Duration::from_secs_f64(secs)).await;
}

#[tokio::test(start_paused = true)]
async fn connect_says_hello_then_sends_everything() {
    let mut h = start(|_, w| w.usb = Some("COM5".into()));
    let mut con = h.link().await;
    assert_eq!(con.kind, LinkKind::Usb);
    settle().await;
    let lines = con.drain();
    assert_eq!(lines[0], format!("HELLO FaderConsoleApp {VERSION}"));
    for want in [
        "PAGE Main|",
        "MASTER 50 0",
        "CH 1 - 80 0 Spotify",
        "CH 2 - 30 0 Discord",
        "CLR 3",
        "CLR 4",
    ] {
        assert!(lines.iter().any(|l| l == want), "{want} not in {lines:?}");
    }
    assert_eq!(h.status().await, "Connected over USB (COM5)");

    con.say("HELLO FaderConsole 0.3.0 4");
    settle().await;
    let lines = con.drain();
    assert!(lines.contains(&"GETSET".to_string()), "{lines:?}");
    assert!(lines.contains(&"GETAREAS".to_string()), "{lines:?}");
    assert_eq!(
        h.status().await,
        "Connected over USB (COM5) · firmware 0.3.0"
    );
    let state = h.engine.state().await.unwrap();
    assert_eq!(
        state["connection"],
        json!({"kind": "usb", "description": "COM5", "firmware": "0.3.0"})
    );
    assert_eq!(state["audio_backend"], "fake");

    con.say("MODE home");
    settle().await;
    assert_eq!(
        h.status().await,
        "Connected over USB (COM5) · firmware 0.3.0 · console is in smart home mode"
    );
    con.say("MODE pc");
    con.say("RESTART");
    settle().await;
    assert_eq!(h.status().await, "The console is restarting…");
}

#[tokio::test(start_paused = true)]
async fn restart_drops_the_link_and_the_console_gets_everything_again() {
    let mut h = start(|_, w| w.usb = Some("COM5".into()));
    let mut con = h.link().await;
    con.say("HELLO FaderConsole 0.3.0 4");
    con.say("SET backlight 200");
    con.say("SETEND");
    settle().await;
    con.drain();
    // the console restarts (e.g. after switching its main screen); on a USB-serial port it may
    // answer again within the 10 s a silent link is given, so the app lets go at once
    let t0 = Instant::now();
    con.say("RESTART");
    settle().await;
    assert!(con.closed(), "the link wasn't dropped");
    assert_eq!(h.status().await, RESTARTING);
    let state = h.engine.state().await.unwrap();
    assert_eq!(state["restarting"], true);
    assert_eq!(state["attached"], false);
    assert_eq!(h.world(|w| w.usb_searches), 1);
    // no search while the old firmware may still answer
    at(t0, 1.9).await;
    assert_eq!(h.world(|w| w.usb_searches), 1);
    // then it's found again: HELLO and everything, as for a new connection
    let mut con = h.link().await;
    assert!((Instant::now() - t0).as_secs_f64() >= 2.0);
    settle().await;
    let lines = con.drain();
    assert_eq!(lines[0], format!("HELLO FaderConsoleApp {VERSION}"));
    for want in ["PAGE Main|", "MASTER 50 0", "CH 1 - 80 0 Spotify", "CLR 3"] {
        assert!(lines.iter().any(|l| l == want), "{want} not in {lines:?}");
    }
    assert_eq!(h.status().await, "Connected over USB (COM5)");
    let state = h.engine.state().await.unwrap();
    assert_eq!(state["restarting"], false);
    assert_eq!(state["settings_loaded"], false);
    con.say("HELLO FaderConsole 0.3.0 4");
    settle().await;
    let lines = con.drain();
    assert!(lines.contains(&"GETSET".to_string()), "{lines:?}");
    assert_eq!(
        h.status().await,
        "Connected over USB (COM5) · firmware 0.3.0"
    );
}

#[tokio::test(start_paused = true)]
async fn a_console_slow_to_restart_is_searched_for_at_the_usual_pace() {
    let mut h = start(|c, w| {
        c.transport = "usb".into();
        w.usb = Some("COM5".into());
    });
    let con = h.link().await;
    settle().await;
    let t0 = Instant::now();
    h.world(|w| w.usb = None); // rebooting: not there yet
    con.say("RESTART");
    settle().await;
    assert_eq!(h.status().await, RESTARTING);
    at(t0, 2.1).await;
    assert_eq!(h.world(|w| w.usb_searches), 2);
    assert_eq!(h.status().await, "No console found over USB");
    assert_eq!(h.engine.state().await.unwrap()["restarting"], false);
    // every 3 s after that, not faster
    at(t0, 4.9).await;
    assert_eq!(h.world(|w| w.usb_searches), 2);
    at(t0, 5.2).await;
    assert_eq!(h.world(|w| w.usb_searches), 3);
    h.world(|w| w.usb = Some("COM5".into()));
    let mut con = h.link().await;
    settle().await;
    assert_eq!(con.drain()[0], format!("HELLO FaderConsoleApp {VERSION}"));
    assert_eq!(h.status().await, "Connected over USB (COM5)");
}

#[tokio::test(start_paused = true)]
async fn restart_over_bluetooth_drops_the_link_too() {
    let mut h = start(|c, w| {
        c.transport = "ble".into();
        w.ble = Some("AA:BB:CC:DD:EE:FF".into());
    });
    let con = h.link().await;
    settle().await;
    let t0 = Instant::now();
    con.say("RESTART");
    settle().await;
    assert!(con.closed());
    assert_eq!(h.status().await, RESTARTING);
    let mut con = h.link().await;
    assert!((Instant::now() - t0).as_secs_f64() >= 2.0);
    settle().await;
    assert_eq!(con.kind, LinkKind::Ble);
    assert_eq!(con.drain()[0], format!("HELLO FaderConsoleApp {VERSION}"));
}

/// The audio of `inner`, read slowly (as a sound server that takes a while to answer).
struct SlowAudio(FakeAudio, std::time::Duration);

impl AudioBackend for SlowAudio {
    fn sessions(&mut self) -> Result<Vec<Session>, AudioError> {
        std::thread::sleep(self.1);
        self.0.sessions()
    }
    fn set_volume(&mut self, key: &str, volume: f64) -> Result<(), AudioError> {
        self.0.set_volume(key, volume)
    }
    fn set_mute(&mut self, key: &str, muted: bool) -> Result<(), AudioError> {
        self.0.set_mute(key, muted)
    }
}

/// The engine with its audio read on a thread, `delay` per read, real time.
fn start_slow_audio(delay: std::time::Duration) -> H {
    let dir = tempfile::tempdir().unwrap();
    let config = Config::load_from(&dir.path().join("config.json"));
    let world = World {
        usb: Some("COM5".into()),
        ..World::default()
    };
    let audio = FakeAudio::new([
        Session::new(MASTER, "Master", 0.5, false),
        Session::new("spotify", "Spotify", 0.8, false),
    ]);
    let slow = SlowAudio(audio.clone(), delay);
    let (ends_tx, ends) = mpsc::unbounded_channel();
    let connector = Arc::new(FakeConnector {
        world: Mutex::new(world),
        ends: ends_tx,
    });
    let events = Arc::new(Recorder::default());
    let (covers, covers_rx) = mpsc::unbounded_channel();
    let (engine, task) = super::start(Options {
        config,
        audio: AudioSource::Thread(AudioThread::start(move || Box::new(slow))),
        audio_name: "fake".into(),
        connector: connector.clone(),
        events: events.clone(),
        icons: IconWorker::Inline(Arc::new(|_| None)),
        media: None,
        version: VERSION.into(),
        covers: Some(covers_rx),
        updates: None,
        autostart: None,
    });
    H {
        engine,
        task,
        connector,
        ends,
        audio,
        events,
        dir,
        covers,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_first_search_waits_for_the_first_audio_read() {
    // so a console found at once isn't first shown an idle master and empty faders
    let mut h = start_slow_audio(Duration::from_millis(400));
    let t0 = std::time::Instant::now();
    let mut con = h.link().await;
    assert!(
        t0.elapsed() >= Duration::from_millis(350),
        "searched before the audio was read"
    );
    tokio::time::sleep(Duration::from_millis(100)).await;
    let lines = con.drain();
    let ch: Vec<&String> = lines
        .iter()
        .filter(|l| l.starts_with("CH ") || l.starts_with("CLR "))
        .collect();
    assert_eq!(ch[0], "CH 1 - 80 0 Spotify", "{lines:?}");
    assert!(!lines.iter().any(|l| l.starts_with("CLR 1")), "{lines:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_first_search_waits_at_most_2_s_for_the_audio() {
    let mut h = start_slow_audio(Duration::from_secs(5));
    let t0 = std::time::Instant::now();
    let _con = h.link().await;
    let waited = t0.elapsed();
    assert!(
        waited >= Duration::from_millis(1900) && waited < Duration::from_secs(4),
        "{waited:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn console_lines_reach_the_controller() {
    let mut h = start(|_, w| w.usb = Some("COM5".into()));
    let mut con = h.link().await;
    settle().await;
    con.drain();
    con.say("FADER 1 40");
    settle().await;
    assert_eq!(h.audio.get("spotify").volume, 0.4);
    con.say("ENC 3"); // knob: master volume +6
    settle().await;
    assert_eq!(h.audio.get(MASTER).volume, 0.56);
    assert!(con.drain().contains(&"MASTER 56 0".to_string()));
}

#[tokio::test(start_paused = true)]
async fn ping_every_2s_and_a_silent_console_is_dropped_after_10s() {
    let mut h = start(|_, w| w.usb = Some("COM5".into()));
    let mut con = h.link().await;
    let t0 = Instant::now();
    settle().await;
    con.drain();
    let pings = |lines: Vec<String>| lines.iter().filter(|l| *l == "PING").count();

    at(t0, 1.9).await;
    assert_eq!(pings(con.drain()), 0);
    at(t0, 2.1).await;
    assert_eq!(pings(con.drain()), 1);
    at(t0, 10.1).await;
    // 4, 6, 8 and 10 s (10 s of silence isn't more than 10 s yet)
    assert_eq!(pings(con.drain()), 4);
    assert!(!con.closed());
    assert_eq!(h.status().await, "Connected over USB (COM5)");
    at(t0, 11.9).await;
    assert!(!con.closed());
    at(t0, 12.1).await;
    assert!(
        con.closed(),
        "dropped at the 12 s ping: nothing heard for more than 10 s"
    );
    assert_eq!(pings(con.drain()), 0);
    assert_eq!(h.status().await, DISCONNECTED);
    assert_eq!(h.world(|w| w.usb_searches), 1);

    // looks again 1 s later
    at(t0, 12.9).await;
    assert_eq!(h.world(|w| w.usb_searches), 1);
    let con2 = h.link().await;
    assert!((Instant::now() - t0).as_secs_f64() >= 13.0);
    assert_eq!(h.world(|w| w.usb_searches), 2);
    assert!(!con2.closed());
}

#[tokio::test(start_paused = true)]
async fn a_console_that_lost_everything_gets_it_again() {
    let mut h = start(|_, w| w.usb = Some("COM5".into()));
    let mut con = h.link().await;
    con.say("HELLO FaderConsole 0.4.3 4");
    settle().await;
    let first: Vec<String> = con
        .drain()
        .into_iter()
        .filter(|l| l.starts_with("CH ") || l.starts_with("PAGE "))
        .collect();
    assert!(!first.is_empty());
    // nothing changed, so nothing is sent again...
    con.say("PONG");
    settle().await;
    assert!(!con.drain().iter().any(|l| l.starts_with("CH ")));
    // ...until the console says it lost it all
    con.say("SENDALL");
    settle().await;
    let again: Vec<String> = con
        .drain()
        .into_iter()
        .filter(|l| l.starts_with("CH ") || l.starts_with("PAGE "))
        .collect();
    assert_eq!(again, first);
    assert!(!con.closed());
}

#[tokio::test(start_paused = true)]
async fn a_console_that_answers_stays_connected() {
    let mut h = start(|_, w| w.usb = Some("COM5".into()));
    let mut con = h.link().await;
    let t0 = Instant::now();
    let mut pings = 0;
    for i in 1..=15 {
        at(t0, 2.0 * i as f64 + 0.5).await;
        for line in con.drain() {
            if line == "PING" {
                pings += 1;
                con.say("PONG");
            }
        }
    }
    assert_eq!(pings, 15);
    assert!(!con.closed());
    assert_eq!(h.world(|w| w.usb_searches), 1);
}

#[tokio::test(start_paused = true)]
async fn unplugged_console_is_searched_for_again_after_1s() {
    let mut h = start(|_, w| w.usb = Some("COM5".into()));
    let con = h.link().await;
    let t0 = Instant::now();
    drop(con); // the link ends
    settle().await;
    assert_eq!(h.status().await, DISCONNECTED);
    h.world(|w| w.usb = None);
    at(t0, 1.1).await;
    assert_eq!(h.world(|w| w.usb_searches), 2);
    assert_eq!(h.status().await, "No console found over USB or Bluetooth");
    // then every 3 s
    at(t0, 4.0).await;
    assert_eq!(h.world(|w| w.usb_searches), 2);
    at(t0, 4.2).await;
    assert_eq!(h.world(|w| w.usb_searches), 3);
    h.world(|w| w.usb = Some("COM6".into()));
    let con = h.link().await;
    assert!((Instant::now() - t0).as_secs_f64() >= 7.0);
    settle().await;
    assert_eq!(h.status().await, "Connected over USB (COM6)");
    assert!(!con.closed());
}

#[tokio::test(start_paused = true)]
async fn nothing_found_says_where_it_looked() {
    let cases = [
        ("usb", true, "No console found over USB", 0),
        ("ble", true, "No console found over Bluetooth", 1),
        ("auto", true, "No console found over USB or Bluetooth", 1),
        ("auto", false, "No console found over USB or Bluetooth", 0),
    ];
    for (transport, use_ble, status, ble_searches) in cases {
        let h = start(|c, _| {
            c.transport = transport.into();
            c.use_bluetooth = use_ble;
        });
        settle().await;
        assert_eq!(h.status().await, status, "{transport} {use_ble}");
        assert_eq!(h.world(|w| w.ble_searches.len()), ble_searches);
        let usb = h.world(|w| w.usb_searches);
        assert_eq!(usb, usize::from(transport != "ble"));
    }
}

#[tokio::test(start_paused = true)]
async fn bluetooth_problems_are_shown() {
    let h = start(|c, w| {
        c.transport = "ble".into();
        w.ble_unavailable = Some("no Bluetooth adapter".into());
    });
    settle().await;
    assert_eq!(
        h.status().await,
        "Bluetooth unavailable: no Bluetooth adapter"
    );

    let h = start(|c, w| {
        c.transport = "ble".into();
        w.ble = Some("AA:BB:CC:DD:EE:FF".into());
        w.ble_connect_fails = true;
    });
    settle().await;
    assert_eq!(
        h.status().await,
        "Found the console over Bluetooth but couldn't connect (is it paired to another PC? \
         Use 'Pair new PC' on the console)"
    );
    // and tries again 3 s later
    tokio::time::sleep(Duration::from_millis(3100)).await;
    assert_eq!(h.world(|w| w.ble_searches.len()), 2);
}

#[tokio::test(start_paused = true)]
async fn a_console_that_keeps_closing_bluetooth_is_left_alone_for_a_minute() {
    let mut h = start(|c, w| {
        c.transport = "auto".into();
        w.ble = Some("AA:BB:CC:DD:EE:FF".into());
    });
    // the console takes the link and drops it at once, three times
    for _ in 0..3 {
        let con = h.link().await;
        drop(con);
        settle().await;
    }
    assert_eq!(h.world(|w| w.ble_searches.len()), 3);
    let usb = h.world(|w| w.usb_searches);
    // USB is still looked for, Bluetooth isn't, for a minute
    tokio::time::sleep(Duration::from_secs(55)).await;
    assert_eq!(h.world(|w| w.ble_searches.len()), 3);
    assert!(h.world(|w| w.usb_searches) > usb + 10);
    tokio::time::sleep(Duration::from_secs(10)).await;
    assert_eq!(h.world(|w| w.ble_searches.len()), 4);
}

#[tokio::test(start_paused = true)]
async fn bluetooth_address_is_remembered_and_can_be_forgotten() {
    let mut h = start(|c, w| {
        c.transport = "ble".into();
        w.ble = Some("AA:BB:CC:DD:EE:FF".into());
    });
    let con = h.link().await;
    settle().await;
    assert_eq!(con.kind, LinkKind::Ble);
    assert_eq!(
        h.status().await,
        "Connected over Bluetooth (AA:BB:CC:DD:EE:FF)"
    );
    assert_eq!(h.saved()["ble_address"], "AA:BB:CC:DD:EE:FF");
    assert_eq!(h.world(|w| w.ble_searches.clone()), [""]);

    // the next search asks for that console
    drop(con);
    let con = h.link().await;
    assert_eq!(
        h.world(|w| w.ble_searches.clone()),
        ["", "AA:BB:CC:DD:EE:FF"]
    );

    // "Forget Bluetooth console": cleared, dropped, searched for again at once
    let t = Instant::now();
    h.call(Command::ForgetBle).await.unwrap();
    settle().await;
    assert!(con.closed());
    assert_eq!(h.saved()["ble_address"], "AA:BB:CC:DD:EE:FF"); // found and saved again
    assert_eq!(
        h.world(|w| w.ble_searches.clone()),
        ["", "AA:BB:CC:DD:EE:FF", ""]
    );
    assert!(Instant::now() - t < Duration::from_millis(100));
}

#[tokio::test(start_paused = true)]
async fn auto_mode_switches_from_bluetooth_to_usb_when_plugged_in() {
    let mut h = start(|_, w| w.ble = Some("AA:BB:CC:DD:EE:FF".into()));
    let ble = h.link().await;
    let t0 = Instant::now();
    assert_eq!(ble.kind, LinkKind::Ble);
    let mut ble = ble;
    h.world(|w| w.usb = Some("COM5".into()));
    for i in 1..=7 {
        // (answer the pings so the link stays up)
        at(t0, 2.0 * i as f64 + 0.5).await;
        if ble.drain().contains(&"PING".to_string()) {
            ble.say("PONG");
        }
    }
    at(t0, 14.9).await;
    assert_eq!(h.world(|w| w.usb_checks), 0);
    assert!(!ble.closed());
    at(t0, 15.1).await;
    assert_eq!(h.world(|w| w.usb_checks), 1);
    assert!(ble.closed());
    assert_eq!(h.status().await, DISCONNECTED);
    let usb = h.link().await;
    assert_eq!(usb.kind, LinkKind::Usb);
    assert!((Instant::now() - t0).as_secs_f64() >= 16.0);
    settle().await;
    assert_eq!(h.status().await, "Connected over USB (COM5)");
}

#[tokio::test(start_paused = true)]
async fn bluetooth_only_mode_never_checks_usb() {
    let mut h = start(|c, w| {
        c.transport = "ble".into();
        w.ble = Some("AA:BB:CC:DD:EE:FF".into());
        w.usb = Some("COM5".into());
    });
    let mut ble = h.link().await;
    let t0 = Instant::now();
    for i in 1..=20 {
        at(t0, 2.0 * i as f64 + 0.5).await;
        if ble.drain().contains(&"PING".to_string()) {
            ble.say("PONG");
        }
    }
    assert_eq!(h.world(|w| (w.usb_checks, w.usb_searches)), (0, 0));
    assert!(!ble.closed());
}

#[tokio::test(start_paused = true)]
async fn changing_the_connection_settings_reconnects_at_once() {
    let mut h = start(|_, w| {
        w.usb = Some("COM5".into());
        w.ble = Some("AA:BB:CC:DD:EE:FF".into());
    });
    let usb = h.link().await;
    settle().await;
    let t = Instant::now();
    h.call(Command::SetConfig {
        key: "transport".into(),
        value: json!("ble"),
    })
    .await
    .unwrap();
    let ble = h.link().await;
    assert!(usb.closed());
    assert_eq!(ble.kind, LinkKind::Ble);
    assert!(
        Instant::now() - t < Duration::from_millis(100),
        "no 1 s wait"
    );
    assert_eq!(h.saved()["transport"], "ble");
    settle().await;
    assert_eq!(
        h.status().await,
        "Connected over Bluetooth (AA:BB:CC:DD:EE:FF)"
    );

    // "Reconnect" does the same
    h.call(Command::Reconnect).await.unwrap();
    let again = h.link().await;
    assert!(ble.closed());
    assert_eq!(again.kind, LinkKind::Ble);

    // a setting that isn't about the link leaves it alone
    h.call(Command::SetConfig {
        key: "knob_step".into(),
        value: json!(5),
    })
    .await
    .unwrap();
    settle().await;
    assert!(!again.closed());
}

#[tokio::test(start_paused = true)]
async fn settings_changed_during_a_search_start_a_new_one_after_it() {
    let mut h = start(|c, w| {
        c.transport = "ble".into();
        w.ble = Some("AA:BB:CC:DD:EE:FF".into());
        w.usb = Some("COM5".into());
        w.ble_delay = Duration::from_secs(6); // scanning
    });
    settle().await;
    h.call(Command::SetConfig {
        key: "transport".into(),
        value: json!("usb"),
    })
    .await
    .unwrap();
    let first = h.link().await; // the scan finishes and finds the console over Bluetooth…
    let second = h.link().await; // …which is let go for the USB one
    assert_eq!(first.kind, LinkKind::Ble);
    settle().await;
    assert!(first.closed());
    assert_eq!(second.kind, LinkKind::Usb);
    assert_eq!(h.status().await, "Connected over USB (COM5)");
}

#[tokio::test(start_paused = true)]
async fn audio_is_read_with_or_without_a_console() {
    let h = start(|c, _| c.transport = "usb".into());
    settle().await;
    let state = h.engine.state().await.unwrap();
    assert_eq!(state["sessions"][0]["key"], "spotify");
    assert_eq!(state["sessions"][0]["volume"], 0.8);
    assert_eq!(state["master"]["volume"], 0.5);
    h.audio.update("spotify", |s| s.volume = 0.25);
    tokio::time::sleep(Duration::from_millis(250)).await;
    let state = h.engine.state().await.unwrap();
    assert_eq!(state["sessions"][0]["volume"], 0.8, "not yet: every 0.3 s");
    tokio::time::sleep(Duration::from_millis(100)).await;
    let state = h.engine.state().await.unwrap();
    assert_eq!(state["sessions"][0]["volume"], 0.25);
    // the apps seen were remembered in the settings file
    assert_eq!(h.saved()["known_apps"]["discord"]["name"], "Discord");
}

#[tokio::test(start_paused = true)]
async fn previews_stream_only_over_usb_while_the_faders_page_is_shown() {
    let mut h = start(|c, w| {
        c.live_screens = true;
        w.usb = Some("COM5".into());
        w.ble = Some("AA:BB:CC:DD:EE:FF".into());
    });
    let previews = |lines: Vec<String>| -> Vec<String> {
        lines
            .into_iter()
            .filter(|l| l.starts_with("PREVIEW"))
            .collect()
    };
    let mut usb = h.link().await;
    usb.say("HELLO FaderConsole 0.3.0 4");
    settle().await;
    usb.drain();
    h.call(Command::SetPreview { on: true }).await.unwrap();
    assert_eq!(previews(usb.drain()), ["PREVIEW 1"]);
    // the console sends a frame; the windows get it
    let frame = base64::engine::general_purpose::STANDARD.encode([0x81u8, 0x00, 0xF8]);
    usb.say(&format!("SCR 1 1 3 {frame}"));
    tokio::time::sleep(Duration::from_millis(200)).await;
    let screens = h.events.screens.lock().unwrap().last().cloned().unwrap();
    assert_eq!(
        screens.screens[&1],
        ScreenFrame {
            width: 1,
            height: 3,
            data: base64::engine::general_purpose::STANDARD.encode([0x00, 0xF8].repeat(3)),
        }
    );
    // live_screens off stops them
    h.call(Command::SetConfig {
        key: "live_screens".into(),
        value: json!(false),
    })
    .await
    .unwrap();
    assert_eq!(previews(usb.drain()), ["PREVIEW 0"]);
    assert_eq!(h.saved()["live_screens"], json!(false));
    h.call(Command::SetConfig {
        key: "live_screens".into(),
        value: json!(true),
    })
    .await
    .unwrap();
    assert_eq!(previews(usb.drain()), ["PREVIEW 1"]);
    // the window hidden (closed to the tray) stops them, shown again starts them
    h.call(Command::WindowShown { shown: false }).await.unwrap();
    assert_eq!(previews(usb.drain()), ["PREVIEW 0"]);
    h.call(Command::WindowShown { shown: true }).await.unwrap();
    assert_eq!(previews(usb.drain()), ["PREVIEW 1"]);
    h.call(Command::SetPreview { on: false }).await.unwrap();
    assert_eq!(previews(usb.drain()), ["PREVIEW 0"]);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(h
        .events
        .screens
        .lock()
        .unwrap()
        .last()
        .unwrap()
        .screens
        .is_empty());

    // over Bluetooth: never
    h.call(Command::SetPreview { on: true }).await.unwrap();
    usb.drain();
    h.call(Command::SetConfig {
        key: "transport".into(),
        value: json!("ble"),
    })
    .await
    .unwrap();
    let mut ble = h.link().await;
    ble.say("HELLO FaderConsole 0.3.0 4");
    settle().await;
    let lines = ble.drain();
    assert!(!lines.iter().any(|l| l.starts_with("PREVIEW")), "{lines:?}");
    // and back on USB they start again once the console says HELLO
    h.call(Command::SetConfig {
        key: "transport".into(),
        value: json!("usb"),
    })
    .await
    .unwrap();
    let mut usb = h.link().await;
    settle().await;
    usb.say("HELLO FaderConsole 0.3.0 4");
    settle().await;
    let lines = usb.drain();
    assert_eq!(
        lines.iter().filter(|l| l.starts_with("PREVIEW")).count(),
        1,
        "{lines:?}"
    );
    assert!(lines.contains(&"PREVIEW 1".to_string()));
}

#[tokio::test(start_paused = true)]
async fn the_window_draws_the_screens_itself_unless_live_ones_are_asked_for() {
    // a settings file from before has show_screens on: that no longer means live pictures
    let mut h = start(|c, w| {
        c.show_screens = true;
        w.usb = Some("COM5".into());
    });
    let mut usb = h.link().await;
    usb.say("HELLO FaderConsole 0.4.3 4");
    settle().await;
    h.call(Command::SetPreview { on: true }).await.unwrap();
    assert!(!usb.drain().iter().any(|l| l.starts_with("PREVIEW")));
}

#[tokio::test(start_paused = true)]
async fn state_is_published_on_change_at_most_10_times_a_second() {
    let h = start(|_, _| {});
    tokio::time::sleep(Duration::from_secs(1)).await;
    let count = || h.events.states.lock().unwrap().len();
    let settled = count();
    assert!(settled >= 1);
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(count(), settled, "nothing changed, nothing sent");

    // A change every 20 ms for 1 s. Each one is a new master volume, so whichever way changes
    // and publishes that fall on the same instant are ordered, every 100 ms holds a change that
    // differs from what was last published: one state each 100 ms, 11 in all (0 to 1000 ms).
    // (Toggling a mute instead could undo itself within 100 ms, and then whether a state went
    // out depended on that ordering, which tokio::select! picks at random.)
    let t0 = Instant::now();
    for i in 0..50 {
        h.call(Command::SetMaster { value: 51 + i }).await.unwrap();
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    let states = h.events.states.lock().unwrap().clone();
    let burst: Vec<_> = states[settled..].iter().map(|(t, _)| *t - t0).collect();
    let expected: Vec<Duration> = (0..=10).map(|k| PUBLISH_EVERY * k).collect();
    assert_eq!(burst, expected, "one state per 100 ms while things change");
    let last = &states.last().unwrap().1;
    assert_eq!(
        last["master"]["volume"],
        json!(1.0),
        "the last change got out"
    );
}

#[tokio::test(start_paused = true)]
async fn quit_stops_the_engine_and_lets_go_of_the_console() {
    let mut h = start(|_, w| w.usb = Some("COM5".into()));
    let con = h.link().await;
    settle().await;
    h.call(Command::Quit).await.unwrap();
    tokio::time::timeout(Duration::from_secs(1), &mut h.task)
        .await
        .unwrap()
        .unwrap();
    settle().await;
    assert!(con.closed());
    assert!(h.events.quit.load(Ordering::SeqCst));
    assert!(h.call(Command::GetState).await.is_err());
}

// ---------------------------------------------------------------- settings commands

fn slot_types(saved: &Value, page: usize) -> Vec<String> {
    saved["pages"][page]["faders"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["type"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test(start_paused = true)]
async fn page_commands_save_the_settings() {
    let h = start(|_, _| {});
    settle().await;
    h.call(Command::SetSlot {
        page: 0,
        fader: 1,
        slot: json!({"type": "app", "app": "spotify"}),
    })
    .await
    .unwrap();
    h.call(Command::SetSlot {
        page: 0,
        fader: 2,
        slot: json!({"type": "nonsense"}),
    })
    .await
    .unwrap();
    let saved = h.saved();
    assert_eq!(
        saved["pages"][0]["faders"][1],
        json!({"type": "app", "app": "spotify"})
    );
    assert_eq!(slot_types(&saved, 0), ["auto", "app", "empty", "auto"]);
    assert!(h
        .call(Command::SetSlot {
            page: 3,
            fader: 0,
            slot: json!({"type": "master"})
        })
        .await
        .is_err());

    assert_eq!(
        h.call(Command::AddPage {
            name: "  Games ".into()
        })
        .await
        .unwrap(),
        1
    );
    assert_eq!(
        h.call(Command::AddPage { name: " ".into() }).await.unwrap(),
        2
    );
    let saved = h.saved();
    assert_eq!(saved["pages"][1]["name"], "Games");
    assert_eq!(saved["pages"][2]["name"], "Page 3");
    assert_eq!(slot_types(&saved, 2), ["empty"; 4]);

    h.call(Command::RenamePage {
        page: 2,
        name: " Chat ".into(),
    })
    .await
    .unwrap();
    h.call(Command::RenamePage {
        page: 1,
        name: "   ".into(),
    })
    .await
    .unwrap();
    h.call(Command::MovePage { from: 2, to: 0 }).await.unwrap();
    let names = |v: &Value| -> Vec<String> {
        v["pages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["name"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(names(&h.saved()), ["Chat", "Main", "Games"]);

    h.call(Command::RemovePage { page: 0 }).await.unwrap();
    h.call(Command::RemovePage { page: 1 }).await.unwrap();
    assert_eq!(names(&h.saved()), ["Main"]);
    assert_eq!(
        h.call(Command::RemovePage { page: 0 }).await,
        Err("There has to be at least one page.".into())
    );
    // the console follows: a page the console was on is gone, it's on page 1 again
    let state = h.engine.state().await.unwrap();
    assert_eq!(state["page"], 0);
    assert_eq!(state["config"]["pages"][0]["name"], "Main");
}

#[tokio::test(start_paused = true)]
async fn group_commands_save_the_settings() {
    let h = start(|_, _| {});
    settle().await;
    let id = h
        .call(Command::CreateGroup {
            kind: "joined".into(),
            name: " Voice ".into(),
        })
        .await
        .unwrap();
    let id = id.as_str().unwrap().to_string();
    assert!(id.starts_with('j') && id.len() == 7, "{id}");
    let coll = h
        .call(Command::CreateGroup {
            kind: "collection".into(),
            name: "".into(),
        })
        .await
        .unwrap();
    let coll = coll.as_str().unwrap().to_string();
    assert!(coll.starts_with('c'));

    h.call(Command::UpdateGroup {
        kind: "joined".into(),
        id: id.clone(),
        changes: json!({"apps": ["discord", "spotify"], "color": "#ff8800", "name": "Chat"}),
    })
    .await
    .unwrap();
    h.call(Command::UpdateGroup {
        kind: "collection".into(),
        id: coll.clone(),
        changes: json!({"folders": ["steamapps", "  ", " Games/Heroic "]}),
    })
    .await
    .unwrap();
    assert!(h
        .call(Command::UpdateGroup {
            kind: "joined".into(),
            id: id.clone(),
            changes: json!({"folders": []}),
        })
        .await
        .is_err());
    let saved = h.saved();
    assert_eq!(
        saved["joined"],
        json!([{"id": id, "name": "Chat", "apps": ["discord", "spotify"], "color": "FF8800"}])
    );
    let c = saved["collections"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert_eq!(
        c,
        json!({"id": coll, "name": "New collection", "apps": [], "color": "",
               "folders": ["steamapps", "Games/Heroic"]})
    );

    // on a fader, then deleted: the fader is emptied
    h.call(Command::SetSlot {
        page: 0,
        fader: 0,
        slot: json!({"type": "joined", "id": id}),
    })
    .await
    .unwrap();
    let state = h.engine.state().await.unwrap();
    let f = &state["pages"][0]["faders"][0]["fader"];
    assert_eq!(f["type"], "joined");
    assert_eq!(f["keys"], json!(["discord", "spotify"]));
    h.call(Command::DeleteGroup {
        kind: "joined".into(),
        id: id.clone(),
    })
    .await
    .unwrap();
    let saved = h.saved();
    assert_eq!(saved["joined"], json!([]));
    assert_eq!(saved["pages"][0]["faders"][0], json!({"type": "empty"}));
    assert!(h
        .call(Command::DeleteGroup {
            kind: "joined".into(),
            id
        })
        .await
        .is_err());
}

#[tokio::test(start_paused = true)]
async fn app_commands_save_the_settings() {
    let h = start(|c, _| c.hidden = vec!["System".into()]);
    settle().await;
    h.call(Command::SetAppName {
        key: "spotify".into(),
        name: " Music ".into(),
    })
    .await
    .unwrap();
    h.call(Command::SetAppColor {
        key: "spotify".into(),
        color: "#1db954".into(),
    })
    .await
    .unwrap();
    h.call(Command::SetHidden {
        key: "system".into(),
        hidden: false,
    })
    .await
    .unwrap();
    h.call(Command::SetHidden {
        key: "discord".into(),
        hidden: true,
    })
    .await
    .unwrap();
    let key = h
        .call(Command::AddProgram {
            name: " My-Game ".into(),
        })
        .await
        .unwrap();
    let want_key = if cfg!(windows) {
        "my-game.exe"
    } else {
        "my-game"
    };
    assert_eq!(key, want_key);
    let saved = h.saved();
    assert_eq!(saved["names"], json!({"spotify": "Music"}));
    assert_eq!(saved["colors"], json!({"spotify": "1DB954"}));
    assert_eq!(saved["hidden"], json!(["discord"]));
    assert_eq!(
        saved["known_apps"][want_key],
        json!({"name": "My-Game", "path": "", "icon": ""})
    );
    // the console shows the new name
    let state = h.engine.state().await.unwrap();
    assert_eq!(state["pages"][0]["faders"][0]["fader"]["name"], "Music");

    h.call(Command::SetAppName {
        key: "spotify".into(),
        name: "".into(),
    })
    .await
    .unwrap();
    h.call(Command::SetAppColor {
        key: "discord".into(),
        color: "00FF00".into(),
    })
    .await
    .unwrap();
    h.call(Command::ForgetApps {
        keys: vec!["discord".into(), want_key.into()],
    })
    .await
    .unwrap();
    let saved = h.saved();
    assert_eq!(saved["names"], json!({}));
    assert_eq!(saved["colors"], json!({"spotify": "1DB954"}));
    let known: Vec<&String> = saved["known_apps"].as_object().unwrap().keys().collect();
    assert_eq!(known, ["spotify"]);
}

#[tokio::test(start_paused = true)]
async fn set_config_checks_its_values() {
    let h = start(|_, _| {});
    settle().await;
    let set = |key: &str, value: Value| {
        h.engine.call(Command::SetConfig {
            key: key.into(),
            value,
        })
    };
    set("knob", json!("pages")).await.unwrap();
    set("knob_step", json!(4)).await.unwrap();
    set("extra_pages", json!(false)).await.unwrap();
    set("show_covers", json!(false)).await.unwrap();
    set("buttons", json!({"5": "next"})).await.unwrap();
    assert!(set("knob", json!("volume")).await.is_err());
    assert!(set("knob_step", json!(0)).await.is_err());
    assert!(set("knob_step", json!("x")).await.is_err());
    assert!(set("transport", json!("wifi")).await.is_err());
    assert!(set("pages", json!([])).await.is_err());
    assert!(set("made_up", json!(1)).await.is_err());
    assert!(set("check_updates", json!("yes")).await.is_err());
    let saved = h.saved();
    assert_eq!(saved["knob"], "pages");
    assert_eq!(saved["knob_step"], 4);
    assert_eq!(saved["extra_pages"], false);
    assert_eq!(saved["show_covers"], false);
    assert_eq!(saved["buttons"], json!({"5": "next"}));
    assert_eq!(saved["transport"], "auto");
    assert_eq!(saved["check_updates"], true);
}

#[tokio::test(start_paused = true)]
async fn window_actions_reach_the_controller() {
    let mut h = start(|_, w| w.usb = Some("COM5".into()));
    let mut con = h.link().await;
    settle().await;
    con.drain();
    h.call(Command::SetFromWindow {
        page: 0,
        fader: 0,
        value: 20,
    })
    .await
    .unwrap();
    assert_eq!(h.audio.get("spotify").volume, 0.2);
    assert!(con.drain().contains(&"VOL 1 20".to_string()));
    h.call(Command::SetMaster { value: 70 }).await.unwrap();
    assert_eq!(h.audio.get(MASTER).volume, 0.7);
    assert_eq!(con.drain(), ["MASTER 70 0"]);
    h.call(Command::ToggleMute {
        keys: vec!["discord".into()],
    })
    .await
    .unwrap();
    assert!(h.audio.get("discord").muted);
    assert_eq!(con.drain(), ["MUTE 2 1"]);
    h.call(Command::ChangeSetting {
        key: "backlight".into(),
        value: json!(120),
    })
    .await
    .unwrap();
    h.call(Command::ReloadConsoleSettings).await.unwrap();
    assert_eq!(con.drain(), ["SET backlight 120", "GETSET", "GETAREAS"]);
    let state = h.engine.state().await.unwrap();
    assert_eq!(state["console_settings"]["backlight"], "120");
}

#[tokio::test(start_paused = true)]
async fn the_window_gets_icons_and_what_collections_control() {
    let asked = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen = asked.clone();
    let lookup: IconLookup = Arc::new(move |req: &IconRequest| {
        seen.lock().unwrap().push(req.key.clone());
        (req.key != "nothing").then(|| IconInfo {
            id: crate::icons::icon_id(&req.key),
            pixels: vec![0; 64 * 64 * 2],
            color: None,
        })
    });
    let h = start_with_icons(lookup, |cfg, _| {
        cfg.collections[0].apps = vec!["discord".into()];
        for key in ["valorant.exe", "nothing"] {
            let mut app = KnownApp::default();
            app.0.insert("name".into(), json!(key));
            cfg.known_apps.insert(key.into(), app);
        }
    });
    settle().await;
    let state = h.engine.state().await.unwrap();
    assert_eq!(state["collections_running"], json!({"games": "discord"}));
    assert_eq!(
        state["platform"],
        if cfg!(windows) { "windows" } else { "linux" }
    );
    assert_eq!(state["autostart"], Value::Null);
    assert_eq!(
        state["pages"][0]["faders"][0]["fader"]["cover"],
        Value::Null
    );
    // apps on faders get their icons by themselves; others when the window asks
    assert!(!asked.lock().unwrap().contains(&"valorant.exe".to_string()));
    h.call(Command::WantIcons {
        keys: vec!["valorant.exe".into(), "nothing".into(), "master".into()],
    })
    .await
    .unwrap();
    settle().await;
    let state = h.engine.state().await.unwrap();
    assert_eq!(
        state["icons"],
        json!(["discord", "spotify", "valorant.exe"]),
        "keys with an icon, not the ones without"
    );
    let asked = asked.lock().unwrap().clone();
    assert!(asked.contains(&"nothing".to_string()) && !asked.contains(&"master".to_string()));
}

#[test]
fn program_names_like_the_python_app() {
    assert_eq!(normalise_program(" Valorant ", true), "valorant.exe");
    assert_eq!(normalise_program("game.EXE", true), "game.exe");
    assert_eq!(normalise_program("Spotify", false), "spotify");
    assert_eq!(normalise_program("  ", true), "");
}

// ---------------------------------------------------------------- song covers

fn test_cover(rgb: [u8; 3]) -> crate::covers::Cover {
    crate::covers::Cover::from_image(&image::RgbaImage::from_pixel(
        70,
        70,
        image::Rgba([rgb[0], rgb[1], rgb[2], 255]),
    ))
}

/// What the watcher sends when `key` plays `title` by `artist` with `cover` (None: nothing plays).
fn playing(
    key: &str,
    title: &str,
    artist: &str,
    cover: Option<&crate::covers::Cover>,
) -> crate::covers::CoverNews {
    let np = crate::covers::NowPlaying {
        key: key.into(),
        title: title.into(),
        artist: artist.into(),
        playing: true,
        cover: cover.cloned(),
    };
    crate::covers::CoverNews {
        covers: cover
            .map(|c| (key.to_string(), Some(c.clone())))
            .into_iter()
            .collect(),
        now: Some(Some(np)),
    }
}

fn nothing_playing(key: &str) -> crate::covers::CoverNews {
    crate::covers::CoverNews {
        covers: vec![(key.to_string(), None)],
        now: Some(None),
    }
}

/// The `NOWART` lines with pixels, as (size, the id of the cover they show).
fn main_covers(lines: &[String], covers: &[&crate::covers::Cover]) -> Vec<(usize, String)> {
    lines
        .iter()
        .filter(|l| l.starts_with("NOWART ") && l.len() > 12)
        .map(|l| {
            let size: usize = l.split(' ').nth(1).unwrap().parse().unwrap();
            let c = covers
                .iter()
                .find(|c| **l == protocol::now_art(size, Some(c.at_size(size))))
                .expect("a picture that wasn't sent to the engine");
            (size, c.id.clone())
        })
        .collect()
}

#[tokio::test(start_paused = true)]
async fn whats_playing_goes_to_the_main_screen_not_the_faders() {
    let mut h = start(|_, w| w.usb = Some("COM5".into()));
    let mut con = h.link().await;
    settle().await;
    con.drain();
    let a = test_cover([30, 215, 96]);
    h.covers
        .send(playing("spotify", "Song", "Band", Some(&a)))
        .unwrap();
    settle().await;
    let lines = con.drain();
    assert!(lines.contains(&"NOW Song|Band".to_string()), "{lines:?}");
    // a 240x320 main screen (the default until the console says otherwise)
    assert_eq!(
        main_covers(&lines, &[&a]),
        [(crate::covers::MAIN_SMALL, a.id.clone())]
    );
    assert!(
        !lines.iter().any(|l| l.starts_with("ART ")),
        "no covers on the faders: {lines:?}"
    );
    let state = h.engine.state().await.unwrap();
    assert_eq!(
        state["pages"][0]["faders"][0]["fader"]["cover"],
        Value::Null
    );

    // a 3.5" main screen gets the bigger picture
    con.say("INFO main 320x480");
    settle().await;
    assert_eq!(
        main_covers(&con.drain(), &[&a]),
        [(crate::covers::MAIN_LARGE, a.id.clone())]
    );

    // turned off in the window: taken off the console
    h.call(Command::SetConfig {
        key: "show_covers".into(),
        value: json!(false),
    })
    .await
    .unwrap();
    assert_eq!(con.drain(), ["NOW", "NOWART"]);
    assert_eq!(h.saved()["show_covers"], json!(false));
    h.call(Command::SetConfig {
        key: "show_covers".into(),
        value: json!(true),
    })
    .await
    .unwrap();
    let lines = con.drain();
    assert_eq!(lines[0], "NOW Song|Band");
    assert_eq!(
        main_covers(&lines, &[&a]),
        [(crate::covers::MAIN_LARGE, a.id.clone())]
    );
    // the player stops
    h.covers.send(nothing_playing("spotify")).unwrap();
    settle().await;
    assert_eq!(con.drain(), ["NOW", "NOWART"]);
    // a console that restarts is told again
    h.covers
        .send(playing("spotify", "Song", "Band", Some(&a)))
        .unwrap();
    settle().await;
    con.drain();
    con.say("HELLO FaderConsole 0.4.1 4");
    settle().await;
    let lines = con.drain();
    assert!(lines.contains(&"NOW Song|Band".to_string()), "{lines:?}");
    assert_eq!(main_covers(&lines, &[&a]).len(), 1);
}

#[tokio::test(start_paused = true)]
async fn over_bluetooth_the_main_screen_cover_is_small() {
    let mut h = start(|c, w| {
        c.transport = "ble".into();
        w.ble = Some("AA:BB:CC:DD:EE:FF".into());
    });
    let mut ble = h.link().await;
    settle().await;
    ble.drain();
    let a = test_cover([255, 0, 0]);
    h.covers
        .send(playing("spotify", "Song", "", Some(&a)))
        .unwrap();
    settle().await;
    let lines = ble.drain();
    assert!(lines.contains(&"NOW Song|".to_string()), "{lines:?}");
    assert_eq!(
        main_covers(&lines, &[&a]),
        [(crate::icons::SIZE, a.id.clone())]
    );
}

#[tokio::test(start_paused = true)]
async fn a_fader_moved_by_hand_shows_the_overlay_unless_it_is_off() {
    let mut h = start(|_, w| w.usb = Some("COM5".into()));
    let con = h.link().await;
    settle().await;
    let overlays = |h: &H| h.events.overlays.lock().unwrap().clone();
    con.say("ENC 1");
    settle().await;
    let shown = overlays(&h);
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert_eq!(shown[0].name, "Master volume");
    h.call(Command::SetConfig {
        key: "volume_overlay".into(),
        value: json!(false),
    })
    .await
    .unwrap();
    assert_eq!(h.saved()["volume_overlay"], json!(false));
    con.say("ENC 1");
    settle().await;
    assert_eq!(overlays(&h).len(), 1);
}

#[tokio::test(start_paused = true)]
async fn the_console_can_be_asked_to_update() {
    let mut h = start(|_, w| w.usb = Some("COM5".into()));
    let mut con = h.link().await;
    settle().await;
    con.drain();
    h.call(Command::CheckConsoleUpdates).await.unwrap();
    assert_eq!(con.drain(), ["UPDATE"]);
    let state = h.engine.state().await.unwrap();
    assert_eq!(
        state["console_info"]["update"],
        json!("Checking for updates...")
    );
    con.say("INFO update Up to date (0.4.1)");
    settle().await;
    let state = h.engine.state().await.unwrap();
    assert_eq!(state["console_info"]["update"], json!("Up to date (0.4.1)"));
}

// ---------------------------------------------------------------- updates

#[tokio::test(start_paused = true)]
async fn an_older_console_is_updated_from_the_app_over_usb() {
    let image: Vec<u8> = (0..6000u32).map(|i| i as u8).collect();
    let fake = Arc::new(FakeUpdates {
        answer: Mutex::new(Some(release("0.4.8", "https://example.invalid/r"))),
        firmware: Mutex::new(Some(image.clone())),
        ..FakeUpdates::default()
    });
    let mut h = start_updates(&fake, |_, w| w.usb = Some("COM5".into()));
    let mut con = h.link().await;
    con.say("HELLO FaderConsole 0.4.7 4");
    con.say("SET autoUpdate 1");
    con.say("SETEND");
    h.call(Command::CheckUpdates).await.unwrap();
    settle().await;
    let state = h.engine.state().await.unwrap();
    assert_eq!(state["console_latest"], json!("0.4.8"));
    let lines = con.drain();
    assert!(
        lines.contains(&"FWBEGIN 6000 0.4.8".to_string()),
        "{lines:?}"
    );
    con.say("FW READY");
    settle().await;
    assert_eq!(con.drain(), [protocol::fw_data(0, &image[..4096])]);
    con.say("FW ACK 4096");
    settle().await;
    assert_eq!(con.drain(), [protocol::fw_data(4096, &image[4096..])]);
    let state = h.engine.state().await.unwrap();
    assert_eq!(state["console_update"]["stage"], json!("sending"));
    con.say("FW ACK 6000");
    settle().await;
    assert_eq!(con.drain(), ["FWEND"]);
    con.say("FW DONE");
    con.say("RESTART");
    settle().await;
    let state = h.engine.state().await.unwrap();
    assert_eq!(state["console_update"]["stage"], json!("done"));
    assert!(con.closed(), "dropped to find the restarted console again");
    // a console that comes back older (the update didn't take) isn't updated again by itself
    let mut con = h.link().await;
    con.say("HELLO FaderConsole 0.4.7 4");
    con.say("SET autoUpdate 1");
    con.say("SETEND");
    settle().await;
    assert!(!con.drain().iter().any(|l| l.starts_with("FWBEGIN")));
}

#[tokio::test(start_paused = true)]
async fn older_firmware_or_automatic_updates_off_leave_it_to_the_console() {
    let fake = Arc::new(FakeUpdates {
        answer: Mutex::new(Some(release("0.4.8", "https://example.invalid/r"))),
        firmware: Mutex::new(Some(vec![0xE9; 5000])),
        ..FakeUpdates::default()
    });
    let mut h = start_updates(&fake, |_, w| w.usb = Some("COM5".into()));
    let mut con = h.link().await;
    // automatic updates off on the console: nothing by itself
    con.say("HELLO FaderConsole 0.4.7 4");
    con.say("SET autoUpdate 0");
    con.say("SETEND");
    h.call(Command::CheckUpdates).await.unwrap();
    settle().await;
    assert!(!con.drain().iter().any(|l| l.starts_with("FWBEGIN")));
    // firmware from before updates from the app: the button asks the console to update itself
    con.say("HELLO FaderConsole 0.4.6 4");
    settle().await;
    con.drain();
    h.call(Command::UpdateConsole).await.unwrap();
    settle().await;
    assert_eq!(con.drain(), ["UPDATE"]);
}

/// What the fake updater's install does next.
enum Step {
    Progress(f64),
    Done(Result<After, UpdateError>),
}

#[derive(Default)]
struct FakeUpdates {
    checks: std::sync::atomic::AtomicUsize,
    answer: Mutex<Option<UpdateInfo>>,
    can_install: bool,
    opened: Mutex<Vec<String>>,
    steps: Mutex<Option<mpsc::UnboundedReceiver<Step>>>,
    install_when_found: bool,
    /// The console firmware a release has.
    firmware: Mutex<Option<Vec<u8>>>,
}

impl UpdateBackend for FakeUpdates {
    fn check(&self) -> BoxFuture<'static, Result<Option<UpdateInfo>, UpdateError>> {
        self.checks.fetch_add(1, Ordering::SeqCst);
        let answer = self.answer.lock().unwrap().clone();
        Box::pin(async move { Ok(answer) })
    }

    fn install(
        &self,
        _info: UpdateInfo,
        progress: Box<dyn Fn(f64) + Send + Sync>,
    ) -> BoxFuture<'static, Result<After, UpdateError>> {
        let steps = self.steps.lock().unwrap().take();
        Box::pin(async move {
            let mut steps = steps.expect("one install at a time");
            loop {
                match steps.recv().await {
                    Some(Step::Progress(f)) => progress(f),
                    Some(Step::Done(result)) => return result,
                    None => return Err(UpdateError("stopped".into())),
                }
            }
        })
    }

    fn can_install(&self) -> bool {
        self.can_install
    }

    fn open_page(&self, url: &str) -> Result<(), String> {
        self.opened.lock().unwrap().push(url.into());
        Ok(())
    }

    fn install_when_found(&self) -> bool {
        self.install_when_found
    }

    fn firmware(
        &self,
        _info: UpdateInfo,
        progress: Box<dyn Fn(f64) + Send + Sync>,
    ) -> BoxFuture<'static, Result<Vec<u8>, UpdateError>> {
        let data = self.firmware.lock().unwrap().clone();
        Box::pin(async move {
            progress(1.0);
            data.ok_or_else(|| UpdateError("no firmware".into()))
        })
    }
}

fn release(version: &str, page: &str) -> UpdateInfo {
    UpdateInfo {
        version: version.into(),
        page_url: page.into(),
        download_url: "https://example.invalid/x".into(),
        sha256: String::new(),
        newer: true,
        firmware_url: "https://example.invalid/fw".into(),
        firmware_sha256: String::new(),
    }
}

fn start_updates(fake: &Arc<FakeUpdates>, setup: impl FnOnce(&mut Config, &mut World)) -> H {
    let backend: Arc<dyn UpdateBackend> = fake.clone();
    start_full(Arc::new(|_| None), Some(backend), None, setup)
}

async fn update_view(h: &H) -> Value {
    h.engine.state().await.unwrap()["update"].clone()
}

/// The update and start-at-log-in tests that set what the app starts after quitting.
static RESTART_TESTS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[tokio::test(start_paused = true)]
async fn updates_are_checked_10_s_after_start_then_every_6_hours() {
    let fake = Arc::new(FakeUpdates::default());
    let t0 = Instant::now();
    // few audio reads: 18 h of virtual time go by
    let h = start_updates(&fake, |c, _| c.poll_interval = 600.0);
    let checks = || fake.checks.load(Ordering::SeqCst);
    at(t0, 9.9).await;
    assert_eq!(checks(), 0);
    at(t0, 10.1).await;
    assert_eq!(checks(), 1);
    let hours = |n: f64| 10.0 + n * 3600.0;
    at(t0, hours(6.0) - 1.0).await;
    assert_eq!(checks(), 1);
    at(t0, hours(6.0) + 0.1).await;
    assert_eq!(checks(), 2);
    // "Check for updates automatically" off: the 6-hourly check is skipped
    h.call(Command::SetConfig {
        key: "check_updates".into(),
        value: json!(false),
    })
    .await
    .unwrap();
    at(t0, hours(12.0) + 0.1).await;
    assert_eq!(checks(), 2);
    // "Check now" still checks, and answers when it's done
    h.call(Command::CheckUpdates).await.unwrap();
    assert_eq!(checks(), 3);
    h.call(Command::SetConfig {
        key: "check_updates".into(),
        value: json!(true),
    })
    .await
    .unwrap();
    at(t0, hours(18.0) + 0.1).await;
    assert_eq!(checks(), 4);
}

#[tokio::test(start_paused = true)]
async fn update_progress_reaches_the_snapshot_and_the_tray() {
    let _one = RESTART_TESTS.lock().await;
    let fake = Arc::new(FakeUpdates {
        can_install: true,
        ..FakeUpdates::default()
    });
    *fake.answer.lock().unwrap() = Some(release("0.5.0", "https://example.invalid/r"));
    let h = start_updates(&fake, |_, _| {});
    use crate::tray::UpdateEntry;
    let tray = |u: &Value| {
        let mut snap = Controller::new(
            Box::new(FakeAudio::new([])),
            Config::default(),
            Box::new(MemoryIconStore::new()),
        )
        .snapshot();
        snap.update = crate::controller::UpdateState {
            available: u["available"].as_bool().unwrap(),
            version: u["version"].as_str().map(String::from),
            busy: u["busy"].as_bool().unwrap(),
            message: u["message"].as_str().unwrap().into(),
            can_install: u["can_install"].as_bool().unwrap(),
        };
        crate::tray::TrayState::from_snapshot(&snap).update
    };

    assert_eq!(
        update_view(&h).await,
        json!({"available": false, "version": null, "busy": false, "message": "", "can_install": true})
    );
    h.call(Command::CheckUpdates).await.unwrap();
    let u = update_view(&h).await;
    assert_eq!(
        u,
        json!({"available": true, "version": "0.5.0", "busy": false, "message": "", "can_install": true})
    );
    assert_eq!(tray(&u), UpdateEntry::Offer("0.5.0".into()));

    // a download that goes wrong
    let (steps, rx) = mpsc::unbounded_channel();
    *fake.steps.lock().unwrap() = Some(rx);
    h.call(Command::InstallUpdate).await.unwrap();
    let u = update_view(&h).await;
    assert_eq!(
        (u["busy"].clone(), u["message"].clone()),
        (json!(true), json!("Downloading update…"))
    );
    steps.send(Step::Progress(0.0)).unwrap();
    steps.send(Step::Progress(0.42)).unwrap();
    // long enough for the windows to get it (at most 10 snapshots a second)
    tokio::time::sleep(PUBLISH_EVERY * 2).await;
    let u = update_view(&h).await;
    assert_eq!(u["message"], "Downloading update… 42%");
    assert_eq!(
        tray(&u),
        UpdateEntry::Busy("Downloading update… 42%".into())
    );
    // a second install while busy does nothing; nor does a check
    h.call(Command::InstallUpdate).await.unwrap();
    h.call(Command::CheckUpdates).await.unwrap();
    assert_eq!(fake.checks.load(Ordering::SeqCst), 1);
    steps
        .send(Step::Done(Err(UpdateError(
            updater::CHECKSUM_MISMATCH.into(),
        ))))
        .unwrap();
    settle().await;
    let u = update_view(&h).await;
    assert_eq!(
        u,
        json!({"available": true, "version": "0.5.0", "busy": false,
               "message": "The download didn't match the published checksum. Nothing was installed.",
               "can_install": true})
    );
    // the error shows on the Updates page; the tray offers the update again
    assert_eq!(tray(&u), UpdateEntry::Offer("0.5.0".into()));
    assert!(!h.events.quit.load(Ordering::SeqCst));
    // the published snapshots carried the progress too
    let published: Vec<String> = h
        .events
        .states
        .lock()
        .unwrap()
        .iter()
        .map(|(_, s)| s["update"]["message"].as_str().unwrap().to_string())
        .collect();
    assert!(
        published.contains(&"Downloading update… 42%".to_string()),
        "{published:?}"
    );

    // one that works: the app quits and starts the new build
    let (steps, rx) = mpsc::unbounded_channel();
    *fake.steps.lock().unwrap() = Some(rx);
    h.call(Command::InstallUpdate).await.unwrap();
    steps.send(Step::Progress(1.0)).unwrap();
    let exe = std::path::PathBuf::from("/opt/fader-console-x86_64");
    steps
        .send(Step::Done(Ok(After::Restart(exe.clone()))))
        .unwrap();
    let _ = tokio::time::timeout(Duration::from_secs(10), h.task).await;
    assert!(h.events.quit.load(Ordering::SeqCst));
    assert_eq!(updater::take_restart(), Some(exe));
}

#[tokio::test(start_paused = true)]
async fn the_windows_installer_takes_over_without_a_restart() {
    let _one = RESTART_TESTS.lock().await;
    let fake = Arc::new(FakeUpdates {
        can_install: true,
        ..FakeUpdates::default()
    });
    *fake.answer.lock().unwrap() = Some(release("0.5.0", ""));
    let h = start_updates(&fake, |_, _| {});
    h.call(Command::CheckUpdates).await.unwrap();
    let (steps, rx) = mpsc::unbounded_channel();
    *fake.steps.lock().unwrap() = Some(rx);
    h.call(Command::InstallUpdate).await.unwrap();
    steps.send(Step::Done(Ok(After::Quit))).unwrap();
    let _ = tokio::time::timeout(Duration::from_secs(10), h.task).await;
    assert!(h.events.quit.load(Ordering::SeqCst));
    assert_eq!(updater::take_restart(), None);
}

#[tokio::test(start_paused = true)]
async fn a_build_that_cant_update_itself_opens_the_release_page() {
    let fake = Arc::new(FakeUpdates::default());
    let h = start_updates(&fake, |_, _| {});
    // nothing known yet: nothing to open
    h.call(Command::InstallUpdate).await.unwrap();
    assert!(fake.opened.lock().unwrap().is_empty());
    *fake.answer.lock().unwrap() =
        Some(release("0.5.0", "https://github.com/x/releases/tag/v0.5.0"));
    h.call(Command::CheckUpdates).await.unwrap();
    let u = update_view(&h).await;
    assert_eq!(
        (u["available"].clone(), u["can_install"].clone()),
        (json!(true), json!(false))
    );
    h.call(Command::InstallUpdate).await.unwrap();
    assert_eq!(
        *fake.opened.lock().unwrap(),
        ["https://github.com/x/releases/tag/v0.5.0"]
    );
    assert_eq!(update_view(&h).await["busy"], json!(false));
    // a release without a page address: the releases page
    *fake.answer.lock().unwrap() = Some(release("0.5.1", ""));
    h.call(Command::CheckUpdates).await.unwrap();
    h.call(Command::InstallUpdate).await.unwrap();
    assert_eq!(
        fake.opened.lock().unwrap()[1],
        "https://github.com/Blake-McCullough/fader-console/releases/latest"
    );
}

#[tokio::test]
async fn the_real_updater_opens_the_release_page_it_was_given() {
    use crate::updater::tests::{release_json, Server};
    let server = Server::start(64 * 1024, Duration::ZERO);
    let release = release_json(
        updater::asset_name().unwrap_or("x"),
        "http://127.0.0.1:9/never",
        "",
        "v99.0.0",
    );
    server.put("/latest", 200, release.to_string().as_bytes());
    let opened: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = opened.clone();
    let tmp = tempfile::tempdir().unwrap();
    let backend: Arc<dyn UpdateBackend> = Arc::new(updater::GitHub {
        api: format!("{}/latest", server.base),
        current: VERSION.into(),
        can_install: false,
        cache: tmp.path().join("update"),
        target: None,
        opener: Arc::new(move |url: &str| {
            seen.lock().unwrap().push(url.into());
            Ok(())
        }),
        install_when_found: false,
    });
    let h = start_full(Arc::new(|_| None), Some(backend), None, |_, _| {});
    h.call(Command::CheckUpdates).await.unwrap();
    assert_eq!(*server.asked.lock().unwrap(), ["/latest"]);
    let u = update_view(&h).await;
    assert_eq!(u["version"], "99.0.0");
    h.call(Command::InstallUpdate).await.unwrap();
    assert_eq!(*opened.lock().unwrap(), ["https://example.invalid/r"]);
    // nothing was downloaded
    assert_eq!(server.asked.lock().unwrap().len(), 1);
    assert!(!tmp.path().join("update").exists());
}

#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_real_update_downloads_with_progress_and_swaps_in_place() {
    use crate::updater::tests::{release_json, sha256_hex, Server};
    let _one = RESTART_TESTS.lock().await;
    // the new build: says its version; padded so the download takes a few steps
    let mut build = b"#!/bin/sh\necho 0.5.0\nexit 0\n".to_vec();
    build.extend(std::iter::repeat_n(b'#', 120_000));
    let server = Server::start(8192, Duration::from_millis(25));
    server.put("/asset", 200, &build);
    let release = release_json(
        updater::LINUX_ASSET,
        &format!("{}/asset", server.base),
        &format!("sha256:{}", sha256_hex(&build)),
        "v0.5.0",
    );
    server.put("/latest", 200, release.to_string().as_bytes());
    let tmp = tempfile::tempdir().unwrap();
    let target = tmp.path().join("Apps").join("fader-console-x86_64");
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    std::fs::write(&target, b"old build").unwrap();
    let backend: Arc<dyn UpdateBackend> = Arc::new(updater::GitHub {
        api: format!("{}/latest", server.base),
        current: "0.4.0".into(),
        can_install: true,
        cache: tmp.path().join("cache"),
        target: Some(target.clone()),
        opener: Arc::new(|_: &str| panic!("no release page for a build that installs")),
        // as with FADER_CONSOLE_INSTALL_UPDATE=1: no click needed
        install_when_found: true,
    });
    let h = start_full(Arc::new(|_| None), Some(backend), None, |_, _| {});
    h.call(Command::CheckUpdates).await.unwrap();
    tokio::time::timeout(Duration::from_secs(30), h.task)
        .await
        .expect("the update finished")
        .unwrap();
    assert!(h.events.quit.load(Ordering::SeqCst));
    assert_eq!(std::fs::read(&target).unwrap(), build);
    assert_eq!(updater::take_restart(), Some(target));
    let messages: Vec<String> = h
        .events
        .states
        .lock()
        .unwrap()
        .iter()
        .map(|(_, s)| s["update"]["message"].as_str().unwrap().to_string())
        .collect();
    let partway = messages.iter().filter(|m| {
        m.strip_prefix("Downloading update… ")
            .and_then(|p| p.strip_suffix('%'))
            .and_then(|n| n.parse::<u32>().ok())
            .is_some_and(|n| n > 0 && n < 100)
    });
    assert!(partway.count() >= 1, "{messages:?}");
    // the download is gone from the cache
    assert!(std::fs::read_dir(tmp.path().join("cache"))
        .unwrap()
        .next()
        .is_none());
}

// ---------------------------------------------------------------- start at log-in

#[cfg(not(windows))]
#[tokio::test(start_paused = true)]
async fn start_at_log_in_shows_and_changes_the_entry() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("autostart").join("fader-console.desktop");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    // made by the Python app
    let python = "[Desktop Entry]\nType=Application\nName=Fader Console\n\
                  Exec=/home/sam/fader-console --background\nX-GNOME-Autostart-enabled=true\n\
                  NoDisplay=true\n";
    std::fs::write(&file, python).unwrap();
    let a = Autostart {
        program: "/home/sam/My Apps/fader-console-x86_64".into(),
        file: file.clone(),
    };
    let h = start_full(Arc::new(|_| None), None, Some(a), |_, _| {});
    let on = |v: Value| v["autostart"].clone();
    assert_eq!(on(h.engine.state().await.unwrap()), json!(true));
    h.call(Command::SetAutostart { on: false }).await.unwrap();
    assert!(!file.exists());
    assert_eq!(on(h.engine.state().await.unwrap()), json!(false));
    h.call(Command::SetAutostart { on: true }).await.unwrap();
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "[Desktop Entry]\nType=Application\nName=Fader Console\n\
         Exec='/home/sam/My Apps/fader-console-x86_64' --background\n\
         X-GNOME-Autostart-enabled=true\nNoDisplay=true\n"
    );
    assert_eq!(on(h.engine.state().await.unwrap()), json!(true));
    // changed outside the app: read again when the window opens
    std::fs::remove_file(&file).unwrap();
    h.call(Command::WindowShown { shown: true }).await.unwrap();
    assert_eq!(on(h.engine.state().await.unwrap()), json!(false));
}

#[tokio::test(start_paused = true)]
async fn start_at_log_in_where_it_cant_be_changed() {
    let h = start(|_, _| {});
    assert_eq!(h.engine.state().await.unwrap()["autostart"], Value::Null);
    assert!(h.call(Command::SetAutostart { on: true }).await.is_err());
    // and without an updater, nothing is checked
    assert!(h.call(Command::CheckUpdates).await.is_err());
}

#[tokio::test(start_paused = true)]
async fn install_update_env_installs_at_once_only_where_it_can() {
    // a dev build: no release page popping up after every check
    let fake = Arc::new(FakeUpdates {
        install_when_found: true,
        ..FakeUpdates::default()
    });
    *fake.answer.lock().unwrap() = Some(release("0.5.0", "https://example.invalid/r"));
    let h = start_updates(&fake, |_, _| {});
    h.call(Command::CheckUpdates).await.unwrap();
    assert!(fake.opened.lock().unwrap().is_empty());
    assert_eq!(update_view(&h).await["busy"], json!(false));
    // a build that installs: downloading straight away
    let fake = Arc::new(FakeUpdates {
        install_when_found: true,
        can_install: true,
        ..FakeUpdates::default()
    });
    *fake.answer.lock().unwrap() = Some(release("0.5.0", "https://example.invalid/r"));
    let (_steps, rx) = mpsc::unbounded_channel();
    *fake.steps.lock().unwrap() = Some(rx);
    let h = start_updates(&fake, |_, _| {});
    h.call(Command::CheckUpdates).await.unwrap();
    let u = update_view(&h).await;
    assert_eq!(
        (u["busy"].clone(), u["message"].clone()),
        (json!(true), json!("Downloading update…"))
    );
}
