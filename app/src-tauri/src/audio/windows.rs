//! Windows: master volume and per-app volume through Core Audio, like the Python app's
//! `audio/windows.py` (pycaw): the default output device's endpoint volume is the master, and
//! the device's audio sessions are grouped by program.
//!
//! The rule that names a program ([`program`]) is a plain function so it can be tested
//! anywhere; the COM part only builds on Windows.

/// (key, name) of a session's program from its exe's file name (`Spotify.exe` ->
/// `spotify.exe`, `Spotify`); None (no process, or the system sounds) -> `system`, `System`.
pub fn program(exe: Option<&str>) -> (String, String) {
    let Some(exe) = exe.filter(|e| !e.is_empty()) else {
        return ("system".into(), "System".into());
    };
    let exe = exe.rsplit(['\\', '/']).next().unwrap_or(exe);
    (exe.to_lowercase(), pretty(exe))
}

/// The exe's name without its extension, first letter in upper case (`os.path.splitext`).
fn pretty(exe: &str) -> String {
    let stem = match exe.rfind('.') {
        // a leading dot isn't an extension
        Some(dot) if exe[..dot].chars().any(|c| c != '.') => &exe[..dot],
        _ => exe,
    };
    let mut chars = stem.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

#[cfg(windows)]
pub use com::WindowsAudio;

#[cfg(windows)]
mod com {
    use std::time::{Duration, Instant};

    use indexmap::IndexMap;
    use windows::core::{Interface, PWSTR};
    use windows::Win32::Foundation::{CloseHandle, S_OK};
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::{
        eMultimedia, eRender, AudioSessionStateExpired, IAudioSessionControl2,
        IAudioSessionManager2, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
    };
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };

    use super::program;
    use crate::audio::{AudioBackend, AudioError, Session, MASTER};

    /// How often the default output device is looked up again (so a change of device is
    /// followed).
    const RELOOK: Duration = Duration::from_secs(3);

    struct Device {
        found: Instant,
        endpoint: IAudioEndpointVolume,
        sessions: IAudioSessionManager2,
    }

    /// The Core Audio backend. COM is set up on the thread that makes it (the audio thread);
    /// every call must come from that thread.
    pub struct WindowsAudio {
        com: bool,
        device: Option<Device>,
        groups: IndexMap<String, Vec<ISimpleAudioVolume>>,
    }

    // COM objects of a multithreaded apartment; the backend is made on the audio thread and
    // used only through `&mut self` from there.
    unsafe impl Send for WindowsAudio {}

    fn err(e: windows::core::Error) -> AudioError {
        AudioError(e.message().to_string().trim().to_string() + &format!(" ({:#010X})", e.code().0))
    }

    impl Default for WindowsAudio {
        fn default() -> Self {
            Self::new()
        }
    }

    impl WindowsAudio {
        pub fn new() -> WindowsAudio {
            // S_OK or S_FALSE (already set up on this thread) both need a CoUninitialize
            let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            if hr.is_err() {
                log::warn!(
                    "COM set-up failed: {}",
                    windows::core::Error::from(hr).message()
                );
            }
            WindowsAudio {
                com: hr.is_ok(),
                device: None,
                groups: IndexMap::new(),
            }
        }

        fn device(&mut self) -> Result<&Device, AudioError> {
            if self
                .device
                .as_ref()
                .is_some_and(|d| d.found.elapsed() <= RELOOK)
            {
                return Ok(self.device.as_ref().expect("checked"));
            }
            self.device = None;
            let device = unsafe {
                let enumerator: IMMDeviceEnumerator =
                    CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(err)?;
                let device = enumerator
                    .GetDefaultAudioEndpoint(eRender, eMultimedia)
                    .map_err(err)?;
                Device {
                    found: Instant::now(),
                    endpoint: device.Activate(CLSCTX_ALL, None).map_err(err)?,
                    sessions: device.Activate(CLSCTX_ALL, None).map_err(err)?,
                }
            };
            Ok(self.device.insert(device))
        }

        /// Runs `f` on the master endpoint; any error makes the device be looked up again.
        fn master<T>(
            &mut self,
            f: impl FnOnce(&IAudioEndpointVolume) -> windows::core::Result<T>,
        ) -> Result<T, AudioError> {
            let result = self.device().and_then(|d| f(&d.endpoint).map_err(err));
            if result.is_err() {
                self.device = None;
            }
            result
        }

        fn read(&mut self) -> Result<Vec<Session>, AudioError> {
            let mut out = vec![];
            match self.master(|m| unsafe { Ok((m.GetMasterVolumeLevelScalar()?, m.GetMute()?)) }) {
                Ok((volume, muted)) => out.push(Session::new(
                    MASTER,
                    "Master",
                    volume as f64,
                    muted.as_bool(),
                )),
                Err(e) => log::debug!("master volume: {e}"),
            }
            let manager = self.device()?.sessions.clone();
            let list = unsafe { manager.GetSessionEnumerator() };
            let list = match list {
                Ok(l) => l,
                Err(e) => {
                    self.device = None;
                    return Err(err(e));
                }
            };
            let count = unsafe { list.GetCount() }.map_err(err)?;
            let mut groups: IndexMap<String, Vec<ISimpleAudioVolume>> = IndexMap::new();
            let mut sessions: IndexMap<String, Session> = IndexMap::new();
            for i in 0..count {
                let Some((key, session, volume)) = (unsafe { read_session(&list, i) }) else {
                    continue;
                };
                groups.entry(key.clone()).or_default().push(volume);
                sessions.entry(key).or_insert(session);
            }
            self.groups = groups;
            out.extend(sessions.into_values());
            Ok(out)
        }
    }

    /// One session: its program's key, the session as shown, and its volume control. None for
    /// expired sessions and ones that can't be read.
    unsafe fn read_session(
        list: &windows::Win32::Media::Audio::IAudioSessionEnumerator,
        i: i32,
    ) -> Option<(String, Session, ISimpleAudioVolume)> {
        unsafe {
            let control = list.GetSession(i).ok()?;
            if control.GetState().ok()? == AudioSessionStateExpired {
                return None;
            }
            let control2: IAudioSessionControl2 = control.cast().ok()?;
            let volume: ISimpleAudioVolume = control.cast().ok()?;
            let pid = control2.GetProcessId().unwrap_or(0);
            let system = control2.IsSystemSoundsSession() == S_OK;
            let (exe, path) = if system || pid == 0 {
                (None, None)
            } else {
                match process_path(pid) {
                    Some(path) => (Some(path.clone()), Some(path)),
                    // no access to its path: the name alone; gone: like no process
                    None => (process_name(pid), None),
                }
            };
            let (key, name) = program(exe.as_deref());
            let level = volume.GetMasterVolume().ok()? as f64;
            let muted = volume.GetMute().ok()?.as_bool();
            let mut session = Session::new(&key, &name, level, muted);
            session.icon_source = path.clone();
            session.path = path;
            Some((key, session, volume))
        }
    }

    /// The full path of a process's exe.
    fn process_path(pid: u32) -> Option<String> {
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(
                handle,
                PROCESS_NAME_WIN32,
                PWSTR(buf.as_mut_ptr()),
                &mut len,
            );
            let _ = CloseHandle(handle);
            ok.ok()?;
            Some(String::from_utf16_lossy(&buf[..len as usize]))
        }
    }

    /// The exe name of a process from the process list (works without access to the process).
    fn process_name(pid: u32) -> Option<String> {
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
            let mut entry = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            let mut found = None;
            let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
            while more {
                if entry.th32ProcessID == pid {
                    let len = entry
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entry.szExeFile.len());
                    found = Some(String::from_utf16_lossy(&entry.szExeFile[..len]));
                    break;
                }
                more = Process32NextW(snapshot, &mut entry).is_ok();
            }
            let _ = CloseHandle(snapshot);
            found
        }
    }

    impl AudioBackend for WindowsAudio {
        fn sessions(&mut self) -> Result<Vec<Session>, AudioError> {
            let result = self.read();
            if result.is_err() {
                self.device = None;
            }
            result
        }

        fn set_volume(&mut self, key: &str, volume: f64) -> Result<(), AudioError> {
            let volume = volume.clamp(0.0, 1.0) as f32;
            if key == MASTER {
                return self
                    .master(|m| unsafe { m.SetMasterVolumeLevelScalar(volume, std::ptr::null()) });
            }
            for v in self.groups.get(key).into_iter().flatten() {
                if let Err(e) = unsafe { v.SetMasterVolume(volume, std::ptr::null()) } {
                    log::debug!("set volume of a {key} session: {}", e.message());
                }
            }
            Ok(())
        }

        fn set_mute(&mut self, key: &str, muted: bool) -> Result<(), AudioError> {
            if key == MASTER {
                return self.master(|m| unsafe { m.SetMute(muted, std::ptr::null()) });
            }
            for v in self.groups.get(key).into_iter().flatten() {
                if let Err(e) = unsafe { v.SetMute(muted, std::ptr::null()) } {
                    log::debug!("mute a {key} session: {}", e.message());
                }
            }
            Ok(())
        }
    }

    impl Drop for WindowsAudio {
        fn drop(&mut self) {
            // release every COM object before COM is shut down on this thread
            self.groups.clear();
            self.device = None;
            if self.com {
                unsafe { CoUninitialize() };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_and_name_like_the_python_app() {
        let p = |exe: Option<&str>| {
            let (k, n) = program(exe);
            (k, n)
        };
        assert_eq!(
            p(Some("Spotify.exe")),
            ("spotify.exe".into(), "Spotify".into())
        );
        assert_eq!(
            p(Some("discord.exe")),
            ("discord.exe".into(), "Discord".into())
        );
        assert_eq!(
            p(Some("C:\\Program Files\\Mozilla Firefox\\firefox.exe")),
            ("firefox.exe".into(), "Firefox".into())
        );
        assert_eq!(p(Some("obs64.EXE")), ("obs64.exe".into(), "Obs64".into()));
        assert_eq!(
            p(Some("my.game.exe")),
            ("my.game.exe".into(), "My.game".into())
        );
        assert_eq!(p(Some("noext")), ("noext".into(), "Noext".into()));
        assert_eq!(p(Some(".hidden")), (".hidden".into(), ".hidden".into()));
        assert_eq!(
            p(Some("éclair.exe")),
            ("éclair.exe".into(), "Éclair".into())
        );
        assert_eq!(
            p(Some("VALORANT.exe")),
            ("valorant.exe".into(), "VALORANT".into())
        );
        // no process: the system sounds
        assert_eq!(p(None), ("system".into(), "System".into()));
        assert_eq!(p(Some("")), ("system".into(), "System".into()));
    }
}
