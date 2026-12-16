//! What the controller needs from the operating system's audio: the Windows backend (Core
//! Audio) and the Linux one (PulseAudio / PipeWire), and [`FakeAudio`] for tests.

#[cfg(target_os = "linux")]
pub mod linux;
pub mod thread;
pub mod windows;

use indexmap::IndexMap;
use serde::Serialize;

/// The key of the master volume session.
pub const MASTER: &str = "master";

/// One program's audio (all its streams together), or the master volume.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Session {
    /// Stable id: "master", or the program, lower case (e.g. "spotify.exe", "spotify").
    pub key: String,
    /// Shown on the console.
    pub name: String,
    /// 0.0 ..= 1.0
    pub volume: f64,
    pub muted: bool,
    /// Exe path (Windows) / icon name or binary (Linux).
    pub icon_source: Option<String>,
    /// The program's file, used to spot games by their folder.
    pub path: Option<String>,
}

impl Session {
    pub fn new(key: &str, name: &str, volume: f64, muted: bool) -> Session {
        Session {
            key: key.into(),
            name: name.into(),
            volume,
            muted,
            icon_source: None,
            path: None,
        }
    }

    pub fn with_path(mut self, path: &str) -> Session {
        self.path = Some(path.into());
        self
    }
}

/// Reading or changing volumes failed (e.g. no output device).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioError(pub String);

impl std::fmt::Display for AudioError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for AudioError {}

/// The OS audio. Every call of one backend runs on the same thread (Windows COM objects must
/// stay on the thread that made them).
pub trait AudioBackend: Send {
    /// Master first, then every program currently playing / able to play sound.
    fn sessions(&mut self) -> Result<Vec<Session>, AudioError>;
    /// 0.0 ..= 1.0 (clamped). Applies to every stream of the program.
    fn set_volume(&mut self, key: &str, volume: f64) -> Result<(), AudioError>;
    fn set_mute(&mut self, key: &str, muted: bool) -> Result<(), AudioError>;
}

/// An audio backend in memory, for tests: what it holds is what `sessions()` returns.
/// Clones share the same sessions, so a test can keep one and hand the other to the controller.
#[derive(Debug, Clone, Default)]
pub struct FakeAudio {
    pub items: std::sync::Arc<std::sync::Mutex<IndexMap<String, Session>>>,
    /// When set, `sessions()` fails with this message.
    pub fail: std::sync::Arc<std::sync::Mutex<Option<String>>>,
}

impl FakeAudio {
    pub fn new(sessions: impl IntoIterator<Item = Session>) -> FakeAudio {
        let fake = FakeAudio::default();
        fake.items
            .lock()
            .unwrap()
            .extend(sessions.into_iter().map(|s| (s.key.clone(), s)));
        fake
    }

    /// A copy of one session.
    pub fn get(&self, key: &str) -> Session {
        self.items.lock().unwrap()[key].clone()
    }

    /// Change one session in place.
    pub fn update(&self, key: &str, f: impl FnOnce(&mut Session)) {
        f(self
            .items
            .lock()
            .unwrap()
            .get_mut(key)
            .expect("no such session"));
    }

    /// Add a session, or replace the one with its key (keeping its place).
    pub fn add(&self, s: Session) {
        self.items.lock().unwrap().insert(s.key.clone(), s);
    }

    /// The program stopped.
    pub fn remove(&self, key: &str) {
        self.items.lock().unwrap().shift_remove(key);
    }
}

impl AudioBackend for FakeAudio {
    fn sessions(&mut self) -> Result<Vec<Session>, AudioError> {
        if let Some(msg) = self.fail.lock().unwrap().clone() {
            return Err(AudioError(msg));
        }
        Ok(self.items.lock().unwrap().values().cloned().collect())
    }

    fn set_volume(&mut self, key: &str, volume: f64) -> Result<(), AudioError> {
        match self.items.lock().unwrap().get_mut(key) {
            Some(s) => {
                s.volume = volume.clamp(0.0, 1.0);
                Ok(())
            }
            None => Err(AudioError(format!("no session {key}"))),
        }
    }

    fn set_mute(&mut self, key: &str, muted: bool) -> Result<(), AudioError> {
        match self.items.lock().unwrap().get_mut(key) {
            Some(s) => {
                s.muted = muted;
                Ok(())
            }
            None => Err(AudioError(format!("no session {key}"))),
        }
    }
}

/// Stands in for the OS audio where this build has no backend for it: no sessions, and changing
/// a volume fails.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoAudio;

/// What [`NoAudio`] says when asked to change something.
pub const NO_BACKEND: &str = "no audio backend for this system";

/// The name of this system's audio backend, as the snapshot and `--diagnose` show it.
pub const BACKEND_NAME: &str = if cfg!(windows) {
    "Windows Core Audio"
} else if cfg!(target_os = "linux") {
    "PulseAudio"
} else {
    "none"
};

/// This system's audio backend. Make it on the thread that will use it (COM on Windows).
pub fn system_backend() -> Box<dyn AudioBackend> {
    #[cfg(windows)]
    return Box::new(windows::WindowsAudio::new());
    #[cfg(target_os = "linux")]
    return Box::new(linux::LinuxAudio::new());
    #[cfg(not(any(windows, target_os = "linux")))]
    Box::new(NoAudio)
}

/// Reads this system's audio once, saying why it can't (for `--diagnose` and `--apps`).
pub fn read_once() -> Result<Vec<Session>, String> {
    #[cfg(target_os = "linux")]
    return linux::LinuxAudio::new().check();
    #[cfg(not(target_os = "linux"))]
    system_backend().sessions().map_err(|e| e.to_string())
}

impl AudioBackend for NoAudio {
    fn sessions(&mut self) -> Result<Vec<Session>, AudioError> {
        Ok(vec![])
    }

    fn set_volume(&mut self, _key: &str, _volume: f64) -> Result<(), AudioError> {
        Err(AudioError(NO_BACKEND.into()))
    }

    fn set_mute(&mut self, _key: &str, _muted: bool) -> Result<(), AudioError> {
        Err(AudioError(NO_BACKEND.into()))
    }
}

/// A few made-up programs, for trying the app out without real audio
/// (`FADER_CONSOLE_FAKE_AUDIO=1`).
pub fn demo_audio() -> FakeAudio {
    FakeAudio::new([
        Session::new(MASTER, "Master", 0.5, false),
        Session::new("spotify", "Spotify", 0.8, false),
        Session::new("discord", "Discord", 0.3, false),
        Session::new("firefox", "Firefox", 1.0, false),
    ])
}
