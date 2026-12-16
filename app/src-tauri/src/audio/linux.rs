//! Linux: PulseAudio, or PipeWire through pipewire-pulse, like the Python app's
//! `audio/linux.py` (pulsectl): the default sink is the master volume, and the sink inputs
//! (playing streams) are grouped by program.
//!
//! The rules that turn a stream's properties into a program are plain functions
//! ([`stream_program`], [`group_streams`]) so they can be tested without a sound server.

use std::collections::HashMap;

use indexmap::IndexMap;

use super::Session;

/// PulseAudio's 100 % (`PA_VOLUME_NORM`).
pub const VOLUME_NORM: u32 = 0x10000;

/// Programs that are themselves volume controls: left out, like the Python app does.
const SKIPPED: [&str; 2] = ["pavucontrol", "pulseaudio-volume-control"];

/// The streams (index and number of channels) of each program.
pub type StreamGroups = IndexMap<String, Vec<(u32, u8)>>;

/// One playing stream (sink input), as read from the sound server.
#[derive(Debug, Clone, PartialEq)]
pub struct Stream {
    pub index: u32,
    /// Raw volume of each channel (`VOLUME_NORM` = 100 %).
    pub channels: Vec<u32>,
    pub muted: bool,
    /// Its properties (`application.name`, `application.process.binary`…).
    pub props: HashMap<String, String>,
}

/// The program a stream belongs to: (key, name, icon source), or None for the volume
/// controls the app leaves out.
pub fn stream_program(props: &HashMap<String, String>) -> Option<(String, String, Option<String>)> {
    let get = |k: &str| props.get(k).map(String::as_str).unwrap_or("");
    let binary = get("application.process.binary");
    let app = [get("application.name"), binary, "App"]
        .into_iter()
        .find(|s| !s.is_empty())
        .unwrap_or("App");
    let key = if binary.is_empty() { app } else { binary }.to_lowercase();
    if SKIPPED.contains(&key.as_str()) {
        return None;
    }
    let icon = [get("application.icon_name"), binary]
        .into_iter()
        .find(|s| !s.is_empty())
        .map(str::to_string);
    Some((key, app.to_string(), icon))
}

/// The average of the channels as 0.0 ..= (more than) 1.0, like pulsectl's
/// `volume_get_all_chans`.
pub fn average(channels: &[u32]) -> f64 {
    if channels.is_empty() {
        return 0.0;
    }
    channels
        .iter()
        .map(|&v| v as f64 / VOLUME_NORM as f64)
        .sum::<f64>()
        / channels.len() as f64
}

/// One channel's raw volume for a volume of 0.0 ..= 1.0 (pulsectl rounds half to even).
pub fn raw_volume(volume: f64) -> u32 {
    (volume.clamp(0.0, 1.0) * VOLUME_NORM as f64).round_ties_even() as u32
}

/// The programs playing, in order of their first stream, and the streams of each (index and
/// number of channels). The volume and mute shown are those of each program's first stream;
/// `exe_path` finds a program's file from its process id.
pub fn group_streams(
    streams: &[Stream],
    exe_path: impl Fn(&str) -> Option<String>,
) -> (Vec<Session>, StreamGroups) {
    let mut groups = StreamGroups::new();
    let mut sessions: IndexMap<String, Session> = IndexMap::new();
    for s in streams {
        let Some((key, name, icon)) = stream_program(&s.props) else {
            continue;
        };
        groups
            .entry(key.clone())
            .or_default()
            .push((s.index, s.channels.len().min(u8::MAX as usize) as u8));
        if !sessions.contains_key(&key) {
            let path = s
                .props
                .get("application.process.id")
                .and_then(|pid| exe_path(pid));
            let mut session = Session::new(&key, &name, average(&s.channels), s.muted);
            session.icon_source = icon;
            session.path = path;
            sessions.insert(key, session);
        }
    }
    (sessions.into_values().collect(), groups)
}

/// The program file of a process (`readlink /proc/<pid>/exe`).
pub fn exe_of_pid(pid: &str) -> Option<String> {
    let pid: u32 = pid.trim().parse().ok()?;
    std::fs::read_link(format!("/proc/{pid}/exe"))
        .ok()
        .map(|p| p.to_string_lossy().into_owned())
}

/// The version of libpulse this app runs with.
pub fn library_version() -> String {
    libpulse_binding::version::get_library_version()
        .to_string_lossy()
        .into_owned()
}

pub use pulse::LinuxAudio;

mod pulse {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use libpulse_binding as pa;
    use pa::callbacks::ListResult;
    use pa::context::{Context, FlagSet, State};
    use pa::mainloop::standard::Mainloop;
    use pa::operation::{Operation, State as OpState};
    use pa::volume::{ChannelVolumes, Volume};

    use super::{group_streams, raw_volume, Stream};
    use crate::audio::{AudioBackend, AudioError, Session, MASTER};

    /// How long one request to the sound server may take before the connection is dropped.
    const TIMEOUT: Duration = Duration::from_secs(3);

    struct Conn {
        mainloop: Mainloop,
        context: Context,
    }

    impl Conn {
        fn connect() -> Result<Conn, String> {
            let mut props = pa::proplist::Proplist::new().ok_or("no memory for a proplist")?;
            let _ = props.set_str(pa::proplist::properties::APPLICATION_NAME, "fader-console");
            let mainloop = Mainloop::new().ok_or("can't make a PulseAudio main loop")?;
            let mut context = Context::new_with_proplist(&mainloop, "fader-console", &props)
                .ok_or("can't make a PulseAudio context")?;
            context
                .connect(None, FlagSet::NOFLAGS, None)
                .map_err(|e| format!("can't reach the sound server: {e}"))?;
            let mut conn = Conn { mainloop, context };
            let until = Instant::now() + TIMEOUT;
            loop {
                match conn.context.get_state() {
                    State::Ready => return Ok(conn),
                    State::Failed | State::Terminated => {
                        return Err(format!(
                            "can't reach the sound server: {}",
                            conn.context.errno()
                        ))
                    }
                    _ => conn.turn(until)?,
                }
            }
        }

        /// Runs the main loop once (waiting at most until `until`).
        fn turn(&mut self, until: Instant) -> Result<(), String> {
            let now = Instant::now();
            if now >= until {
                return Err("the sound server didn't answer".into());
            }
            let wait = (until - now).min(Duration::from_millis(100));
            self.mainloop
                .prepare(Some(pa::time::MicroSeconds(wait.as_micros() as u64)))
                .and_then(|_| self.mainloop.poll())
                .and_then(|_| self.mainloop.dispatch())
                .map(|_| ())
                .map_err(|e| format!("sound server connection: {e}"))
        }

        /// Waits for a request to finish.
        fn wait<F: ?Sized>(&mut self, op: Operation<F>) -> Result<(), String> {
            let until = Instant::now() + TIMEOUT;
            loop {
                match op.get_state() {
                    OpState::Done => return Ok(()),
                    OpState::Cancelled => {
                        return Err(format!(
                            "sound server request failed: {}",
                            self.context.errno()
                        ))
                    }
                    OpState::Running => {}
                }
                if matches!(self.context.get_state(), State::Failed | State::Terminated) {
                    return Err(format!("lost the sound server: {}", self.context.errno()));
                }
                self.turn(until)?;
            }
        }

        fn default_sink_name(&mut self) -> Result<Option<String>, String> {
            let name = Rc::new(RefCell::new(None));
            let n = name.clone();
            let op = self.context.introspect().get_server_info(move |info| {
                *n.borrow_mut() = info.default_sink_name.as_ref().map(|s| s.to_string());
            });
            self.wait(op)?;
            let name = name.borrow_mut().take();
            Ok(name)
        }

        /// The default sink: (index, channel volumes, muted).
        fn default_sink(&mut self) -> Result<Option<(u32, Vec<u32>, bool)>, String> {
            let Some(name) = self.default_sink_name()? else {
                return Ok(None);
            };
            let sinks = Rc::new(RefCell::new(Vec::new()));
            let s = sinks.clone();
            let op = self.context.introspect().get_sink_info_list(move |r| {
                if let ListResult::Item(info) = r {
                    let channels: Vec<u32> = info.volume.get().iter().map(|v| v.0).collect();
                    s.borrow_mut().push((
                        info.name.as_deref().unwrap_or("").to_string(),
                        info.index,
                        channels,
                        info.mute,
                    ));
                }
            });
            self.wait(op)?;
            let found = sinks
                .borrow()
                .iter()
                .find(|(n, ..)| *n == name)
                .map(|(_, i, c, m)| (*i, c.clone(), *m));
            Ok(found)
        }

        fn streams(&mut self) -> Result<Vec<Stream>, String> {
            let streams = Rc::new(RefCell::new(Vec::new()));
            let s = streams.clone();
            let op = self
                .context
                .introspect()
                .get_sink_input_info_list(move |r| {
                    if let ListResult::Item(info) = r {
                        let props = info
                            .proplist
                            .iter()
                            .filter_map(|k| info.proplist.get_str(&k).map(|v| (k, v)))
                            .collect();
                        s.borrow_mut().push(Stream {
                            index: info.index,
                            channels: info.volume.get().iter().map(|v| v.0).collect(),
                            muted: info.mute,
                            props,
                        });
                    }
                });
            self.wait(op)?;
            let out = std::mem::take(&mut *streams.borrow_mut());
            Ok(out)
        }

        /// Runs a change and reports whether the server accepted it.
        fn change(
            &mut self,
            start: impl FnOnce(&mut Context, Box<dyn FnMut(bool)>) -> Operation<dyn FnMut(bool)>,
        ) -> Result<(), String> {
            let ok = Rc::new(RefCell::new(false));
            let o = ok.clone();
            let op = start(
                &mut self.context,
                Box::new(move |success| *o.borrow_mut() = success),
            );
            self.wait(op)?;
            let accepted = *ok.borrow();
            if accepted {
                Ok(())
            } else {
                Err(format!(
                    "the sound server refused: {}",
                    self.context.errno()
                ))
            }
        }

        fn set_sink_volume(&mut self, index: u32, channels: u8, volume: f64) -> Result<(), String> {
            let cv = volumes(channels, volume);
            self.change(|c, cb| {
                c.introspect()
                    .set_sink_volume_by_index(index, &cv, Some(cb))
            })
        }

        fn set_sink_mute(&mut self, index: u32, muted: bool) -> Result<(), String> {
            self.change(|c, cb| {
                c.introspect()
                    .set_sink_mute_by_index(index, muted, Some(cb))
            })
        }

        fn set_stream_volume(
            &mut self,
            index: u32,
            channels: u8,
            volume: f64,
        ) -> Result<(), String> {
            let cv = volumes(channels, volume);
            self.change(|c, cb| c.introspect().set_sink_input_volume(index, &cv, Some(cb)))
        }

        fn set_stream_mute(&mut self, index: u32, muted: bool) -> Result<(), String> {
            self.change(|c, cb| c.introspect().set_sink_input_mute(index, muted, Some(cb)))
        }
    }

    impl Drop for Conn {
        fn drop(&mut self) {
            self.context.disconnect();
        }
    }

    /// Every channel at the same volume.
    fn volumes(channels: u8, volume: f64) -> ChannelVolumes {
        let mut cv = ChannelVolumes::default();
        cv.set(channels.max(1), Volume(raw_volume(volume)));
        cv
    }

    /// The PulseAudio backend. The connection is made on first use and dropped when the server
    /// goes away; the next read tries again (and reads nothing until it works).
    pub struct LinuxAudio {
        conn: Option<Conn>,
        groups: super::StreamGroups,
        /// Why the last connection attempt failed, logged once.
        last_error: Option<String>,
    }

    // The connection holds `Rc`s and libpulse objects, which must not be used from two threads
    // at once. The backend is only ever used through `&mut self` (the audio thread owns it) and
    // every `Rc` it makes stays inside it, so moving the whole backend to another thread is
    // sound.
    unsafe impl Send for LinuxAudio {}

    impl Default for LinuxAudio {
        fn default() -> Self {
            Self::new()
        }
    }

    impl LinuxAudio {
        pub fn new() -> LinuxAudio {
            LinuxAudio {
                conn: None,
                groups: super::StreamGroups::new(),
                last_error: None,
            }
        }

        fn conn(&mut self) -> Result<&mut Conn, String> {
            if self.conn.is_none() {
                self.conn = Some(Conn::connect()?);
                if self.last_error.take().is_some() {
                    log::info!("connected to the sound server");
                }
            }
            Ok(self.conn.as_mut().expect("just connected"))
        }

        /// Reads every session, or says why it can't (for `--diagnose`).
        pub fn check(&mut self) -> Result<Vec<Session>, String> {
            let result = self.read();
            if result.is_err() {
                self.conn = None; // sound server gone: reconnect next time
            }
            result
        }

        fn read(&mut self) -> Result<Vec<Session>, String> {
            let conn = self.conn()?;
            let mut out = vec![];
            if let Some((_, channels, muted)) = conn.default_sink()? {
                out.push(Session::new(
                    MASTER,
                    "Master",
                    super::average(&channels),
                    muted,
                ));
            }
            let streams = conn.streams()?;
            let (sessions, groups) = group_streams(&streams, super::exe_of_pid);
            self.groups = groups;
            out.extend(sessions);
            Ok(out)
        }

        fn fail(&mut self, e: String) -> AudioError {
            self.conn = None;
            AudioError(e)
        }
    }

    impl AudioBackend for LinuxAudio {
        fn sessions(&mut self) -> Result<Vec<Session>, AudioError> {
            match self.check() {
                Ok(s) => Ok(s),
                Err(e) => {
                    // like the Python app: no sessions while the sound server is away
                    if self.last_error.as_deref() != Some(e.as_str()) {
                        log::warn!("{e}");
                        self.last_error = Some(e);
                    }
                    self.groups.clear();
                    Ok(vec![])
                }
            }
        }

        fn set_volume(&mut self, key: &str, volume: f64) -> Result<(), AudioError> {
            let volume = volume.clamp(0.0, 1.0);
            let conn = self.conn().map_err(AudioError)?;
            if key == MASTER {
                let result = match conn.default_sink() {
                    Ok(Some((index, channels, _))) => {
                        conn.set_sink_volume(index, channels.len() as u8, volume)
                    }
                    Ok(None) => Ok(()),
                    Err(e) => Err(e),
                };
                return result.map_err(|e| self.fail(e));
            }
            let streams = self.groups.get(key).cloned().unwrap_or_default();
            let conn = self.conn().map_err(AudioError)?;
            for (index, channels) in streams {
                // a stream that just ended: carry on with the others
                if let Err(e) = conn.set_stream_volume(index, channels, volume) {
                    log::debug!("set volume of stream {index}: {e}");
                }
            }
            Ok(())
        }

        fn set_mute(&mut self, key: &str, muted: bool) -> Result<(), AudioError> {
            let conn = self.conn().map_err(AudioError)?;
            if key == MASTER {
                let result = match conn.default_sink() {
                    Ok(Some((index, ..))) => conn.set_sink_mute(index, muted),
                    Ok(None) => Ok(()),
                    Err(e) => Err(e),
                };
                return result.map_err(|e| self.fail(e));
            }
            let streams = self.groups.get(key).cloned().unwrap_or_default();
            let conn = self.conn().map_err(AudioError)?;
            for (index, _) in streams {
                if let Err(e) = conn.set_stream_mute(index, muted) {
                    log::debug!("mute stream {index}: {e}");
                }
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn props(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    fn stream(index: u32, channels: &[u32], muted: bool, p: &[(&str, &str)]) -> Stream {
        Stream {
            index,
            channels: channels.to_vec(),
            muted,
            props: props(p),
        }
    }

    #[test]
    fn key_name_and_icon_of_a_stream() {
        let p = |pairs: &[(&str, &str)]| stream_program(&props(pairs));
        // the binary is the key, the application name the name
        assert_eq!(
            p(&[
                ("application.process.binary", "Spotify"),
                ("application.name", "Spotify Premium"),
                ("application.icon_name", "spotify-client"),
            ]),
            Some((
                "spotify".into(),
                "Spotify Premium".into(),
                Some("spotify-client".into())
            ))
        );
        // no binary: the name, lower case, is the key; the icon falls back to nothing
        assert_eq!(
            p(&[("application.name", "ALSA plug-in [mpv]")]),
            Some((
                "alsa plug-in [mpv]".into(),
                "ALSA plug-in [mpv]".into(),
                None
            ))
        );
        // no name: the binary is both; its icon is the binary
        assert_eq!(
            p(&[("application.process.binary", "mpv")]),
            Some(("mpv".into(), "mpv".into(), Some("mpv".into())))
        );
        // nothing at all
        assert_eq!(p(&[]), Some(("app".into(), "App".into(), None)));
        assert_eq!(
            p(&[("application.process.binary", ""), ("application.name", "")]),
            Some(("app".into(), "App".into(), None))
        );
        // the volume controls themselves are left out
        assert_eq!(p(&[("application.process.binary", "pavucontrol")]), None);
        assert_eq!(
            p(&[("application.name", "PulseAudio Volume Control")]),
            Some((
                "pulseaudio volume control".into(),
                "PulseAudio Volume Control".into(),
                None
            ))
        );
        assert_eq!(
            p(&[("application.name", "pulseaudio-volume-control")]),
            None
        );
        assert_eq!(p(&[("application.process.binary", "PAVUcontrol")]), None);
    }

    #[test]
    fn streams_of_one_program_are_one_session() {
        let streams = vec![
            stream(
                10,
                &[65536, 32768],
                false,
                &[
                    ("application.process.binary", "firefox"),
                    ("application.name", "Firefox"),
                    ("application.process.id", "1234"),
                ],
            ),
            stream(
                11,
                &[65536],
                true,
                &[
                    ("application.process.binary", "spotify"),
                    ("application.name", "Spotify"),
                ],
            ),
            // a second Firefox stream: grouped, its volume not shown
            stream(
                12,
                &[0, 0, 0, 0, 0, 0],
                true,
                &[
                    ("application.process.binary", "firefox"),
                    ("application.name", "Firefox"),
                    ("application.process.id", "1235"),
                ],
            ),
            stream(
                13,
                &[65536],
                false,
                &[("application.process.binary", "pavucontrol")],
            ),
        ];
        let (sessions, groups) = group_streams(&streams, |pid| Some(format!("/proc-{pid}")));
        let keys: Vec<&str> = sessions.iter().map(|s| s.key.as_str()).collect();
        assert_eq!(keys, ["firefox", "spotify"]);
        let ff = &sessions[0];
        assert_eq!(
            (ff.name.as_str(), ff.volume, ff.muted),
            ("Firefox", 0.75, false)
        );
        assert_eq!(ff.icon_source.as_deref(), Some("firefox"));
        assert_eq!(ff.path.as_deref(), Some("/proc-1234")); // the first stream's process
        assert_eq!(sessions[1].path, None);
        assert!(sessions[1].muted);
        assert_eq!(groups["firefox"], [(10, 2), (12, 6)]);
        assert_eq!(groups["spotify"], [(11, 1)]);
        assert!(!groups.contains_key("pavucontrol"));
    }

    #[test]
    fn volumes_like_pulsectl() {
        assert_eq!(average(&[65536, 32768]), 0.75);
        assert_eq!(average(&[98304]), 1.5); // above 100 %: the controller clamps it
        assert_eq!(average(&[]), 0.0);
        assert_eq!(raw_volume(0.5), 32768);
        assert_eq!(raw_volume(1.7), 65536);
        assert_eq!(raw_volume(-1.0), 0);
        // round(0.3 * 65536) = round(19660.8)
        assert_eq!(raw_volume(0.3), 19661);
        // ties go to even, like Python's round()
        assert_eq!(raw_volume(0.5 / 65536.0 * 3.0), 2);
    }

    #[test]
    fn exe_of_this_process() {
        let me = exe_of_pid(&std::process::id().to_string()).unwrap();
        assert!(me.starts_with('/'), "{me}");
        assert_eq!(exe_of_pid("not a pid"), None);
    }

    /// Against a real sound server with something playing (see the README): reads, sets and
    /// mutes, and checks every stream of a program with `pactl`.
    /// `cargo test --lib live_pulseaudio -- --ignored`
    #[test]
    #[ignore = "needs a PulseAudio or PipeWire server with streams playing"]
    fn live_pulseaudio() {
        use crate::audio::{AudioBackend, MASTER};

        let pactl_streams = || -> Vec<(String, Vec<u32>, bool)> {
            let out = std::process::Command::new("pactl")
                .args(["-f", "json", "list", "sink-inputs"])
                .output()
                .expect("pactl");
            let list: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
            list.as_array()
                .unwrap()
                .iter()
                .map(|s| {
                    let p = &s["properties"];
                    let key = p["application.process.binary"]
                        .as_str()
                        .or(p["application.name"].as_str())
                        .unwrap_or("app")
                        .to_lowercase();
                    let vols = s["volume"]
                        .as_object()
                        .unwrap()
                        .values()
                        .map(|c| c["value"].as_u64().unwrap() as u32)
                        .collect();
                    (key, vols, s["mute"].as_bool().unwrap())
                })
                .collect()
        };

        let mut audio = LinuxAudio::new();
        let sessions = audio.check().expect("a sound server");
        assert_eq!(sessions[0].key, MASTER);
        let key = sessions
            .iter()
            .skip(1)
            .max_by_key(|s| pactl_streams().iter().filter(|(k, ..)| *k == s.key).count())
            .expect("something playing")
            .key
            .clone();
        let before = sessions.iter().find(|s| s.key == key).unwrap().clone();

        audio.set_volume(&key, 0.3).unwrap();
        audio.set_mute(&key, true).unwrap();
        let now = audio.sessions().unwrap();
        let s = now.iter().find(|s| s.key == key).unwrap();
        assert!((s.volume - 0.3).abs() < 0.001 && s.muted, "{s:?}");
        for (k, vols, muted) in pactl_streams() {
            if k == key {
                assert!(vols.iter().all(|&v| v == 19661) && muted, "{k}: {vols:?}");
            }
        }

        let master = now[0].clone();
        audio.set_volume(MASTER, 0.42).unwrap();
        audio.set_mute(MASTER, true).unwrap();
        let m = audio.sessions().unwrap()[0].clone();
        assert!((m.volume - 0.42).abs() < 0.001 && m.muted, "{m:?}");

        // put things back
        audio.set_volume(&key, before.volume).unwrap();
        audio.set_mute(&key, before.muted).unwrap();
        audio.set_volume(MASTER, master.volume).unwrap();
        audio.set_mute(MASTER, master.muted).unwrap();
        let back = audio.sessions().unwrap();
        assert_eq!(back[0].muted, master.muted);
        eprintln!("live test on {key} ok: {back:?}");
    }
}
