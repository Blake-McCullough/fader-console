//! A pretend MPRIS player on the session bus, for trying song covers without a real player
//! (`cargo run --example fake_mpris`) and for the live test. It answers `Get` / `GetAll` for
//! the `org.mpris.MediaPlayer2` and `.Player` interfaces and says `PropertiesChanged` when its
//! state is changed.

use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use dbus::arg::{PropMap, RefArg, Variant};
use dbus::blocking::Connection;
use dbus::channel::{MatchingReceiver, Sender};
use dbus::message::MatchRule;
use dbus::Message;

use super::linux::{PATH, PLAYER_IFACE, ROOT_IFACE};

/// What the player says about itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlayerState {
    pub desktop_entry: Option<String>,
    /// "Playing", "Paused" or "Stopped".
    pub status: String,
    pub art_url: Option<String>,
    pub title: String,
}

/// The running player; it leaves the bus when dropped.
pub struct FakePlayer {
    changes: Option<mpsc::Sender<PlayerState>>,
    state: Arc<Mutex<PlayerState>>,
    thread: Option<JoinHandle<()>>,
}

impl FakePlayer {
    /// Starts `org.mpris.MediaPlayer2.<name>` on the session bus.
    pub fn start(name: &str, state: PlayerState) -> Result<FakePlayer, String> {
        let shared = Arc::new(Mutex::new(state));
        let (tx, rx) = mpsc::channel::<PlayerState>();
        let (ready_tx, ready) = mpsc::channel::<Result<(), String>>();
        let answers = shared.clone();
        let bus_name = format!("{}{name}", super::MPRIS_PREFIX);
        let thread = std::thread::spawn(move || {
            let conn = match Connection::new_session()
                .and_then(|c| c.request_name(bus_name, false, true, true).map(|_| c))
            {
                Ok(c) => c,
                Err(e) => {
                    let _ = ready_tx.send(Err(e.to_string()));
                    return;
                }
            };
            conn.start_receive(
                MatchRule::new_method_call(),
                Box::new(move |msg, conn| {
                    let state = answers.lock().unwrap().clone();
                    let _ = conn.send(answer(&msg, &state));
                    true
                }),
            );
            let _ = ready_tx.send(Ok(()));
            loop {
                if conn.process(Duration::from_millis(20)).is_err() {
                    return;
                }
                match rx.try_recv() {
                    Ok(new) => {
                        let changed = player_props(&new);
                        if let Ok(sig) = Message::new_signal(
                            PATH,
                            "org.freedesktop.DBus.Properties",
                            "PropertiesChanged",
                        ) {
                            let _ =
                                conn.send(sig.append3(PLAYER_IFACE, changed, Vec::<String>::new()));
                        }
                    }
                    Err(mpsc::TryRecvError::Empty) => {}
                    Err(mpsc::TryRecvError::Disconnected) => return,
                }
            }
        });
        ready
            .recv()
            .map_err(|_| "the player thread stopped".to_string())??;
        Ok(FakePlayer {
            changes: Some(tx),
            state: shared,
            thread: Some(thread),
        })
    }

    /// Changes the player's state and says so on the bus. The change is made here, at once, so
    /// changes made one straight after the other all count (each starts from the one before).
    pub fn set(&self, change: impl FnOnce(&mut PlayerState)) {
        let state = {
            let mut shared = self.state.lock().unwrap();
            change(&mut shared);
            shared.clone()
        };
        if let Some(tx) = &self.changes {
            let _ = tx.send(state);
        }
    }
}

impl Drop for FakePlayer {
    fn drop(&mut self) {
        self.changes = None; // the thread ends, and its connection with it
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn var(v: impl RefArg + 'static) -> Variant<Box<dyn RefArg>> {
    Variant(Box::new(v))
}

fn metadata(state: &PlayerState) -> PropMap {
    let mut m = PropMap::new();
    m.insert(
        "mpris:trackid".into(),
        var(dbus::Path::from("/org/example/track/1")),
    );
    m.insert("xesam:title".into(), var(state.title.clone()));
    if let Some(url) = &state.art_url {
        m.insert("mpris:artUrl".into(), var(url.clone()));
    }
    m
}

fn player_props(state: &PlayerState) -> PropMap {
    let mut m = PropMap::new();
    m.insert("PlaybackStatus".into(), var(state.status.clone()));
    m.insert("Metadata".into(), var(metadata(state)));
    // playerctl only sends a command to a player that says it takes it
    for can in [
        "CanControl",
        "CanPlay",
        "CanPause",
        "CanGoNext",
        "CanGoPrevious",
    ] {
        m.insert(can.into(), var(true));
    }
    m
}

fn root_props(state: &PlayerState) -> PropMap {
    let mut m = PropMap::new();
    m.insert("Identity".into(), var("Fake player".to_string()));
    if let Some(d) = &state.desktop_entry {
        m.insert("DesktopEntry".into(), var(d.clone()));
    }
    m
}

fn answer(msg: &Message, state: &PlayerState) -> Message {
    let iface = msg.interface().map(|i| i.to_string()).unwrap_or_default();
    let member = msg.member().map(|m| m.to_string()).unwrap_or_default();
    let props = |which: &str| match which {
        ROOT_IFACE => Some(root_props(state)),
        PLAYER_IFACE => Some(player_props(state)),
        _ => None,
    };
    let unknown = || {
        msg.error(
            &"org.freedesktop.DBus.Error.UnknownProperty".into(),
            c"no such property",
        )
    };
    match (iface.as_str(), member.as_str()) {
        ("org.freedesktop.DBus.Properties", "Get") => {
            let Ok((which, prop)) = msg.read2::<String, String>() else {
                return unknown();
            };
            match props(&which).and_then(|mut m| m.remove(&prop)) {
                Some(v) => msg.method_return().append1(v),
                None => unknown(),
            }
        }
        ("org.freedesktop.DBus.Properties", "GetAll") => {
            let which: String = msg.read1().unwrap_or_default();
            msg.method_return()
                .append1(props(&which).unwrap_or_default())
        }
        (PLAYER_IFACE, _) => msg.method_return(), // PlayPause etc.: nothing to do
        _ => msg.error(
            &"org.freedesktop.DBus.Error.UnknownMethod".into(),
            c"unknown method",
        ),
    }
}
