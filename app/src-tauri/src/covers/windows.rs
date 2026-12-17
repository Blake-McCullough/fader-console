//! Song covers on Windows: the system's media sessions (what the volume flyout's media controls
//! show), through `GlobalSystemMediaTransportControlsSessionManager`.
//!
//! Each session is matched to app keys by [`super::aumid_keys`] from its
//! `SourceAppUserModelId`; its cover is the media properties' `Thumbnail`, read and decoded with
//! the `image` crate (the same bytes are decoded once). The watcher wakes on the manager's
//! `SessionsChanged` and each session's `MediaPropertiesChanged` and `PlaybackInfoChanged`; it
//! never polls.

use std::sync::mpsc;
use std::time::Duration;

use sha1::{Digest, Sha1};
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as MediaSession,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionMediaProperties as MediaProps,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Storage::Streams::{DataReader, IRandomAccessStreamReference};

use super::{aumid_keys, Cover, CoverCache, Playback, PlayerCover, Publisher, MAX_BYTES};

/// News that comes in a burst (a new track changes several things) is handled once.
const SETTLE: Duration = Duration::from_millis(250);

/// Runs the watcher until the engine is gone.
pub fn run(mut publisher: Publisher) {
    unsafe {
        // this thread's own apartment; the events come on the system's threads
        let _ = windows::Win32::System::WinRT::RoInitialize(
            windows::Win32::System::WinRT::RO_INIT_MULTITHREADED,
        );
    }
    let manager = match Manager::RequestAsync().and_then(|op| op.join()) {
        Ok(m) => m,
        Err(e) => {
            log::info!("song covers: no media sessions here: {e}");
            return;
        }
    };
    let (wake, news) = mpsc::channel::<()>();
    let tx = wake.clone();
    let hooked = manager.SessionsChanged(&TypedEventHandler::new(move |_, _| {
        let _ = tx.send(());
        Ok(())
    }));
    if let Err(e) = hooked {
        log::warn!("song covers: can't follow the media sessions: {e}");
    }
    let mut w = Watcher::default();
    loop {
        w.rescan(&manager, &wake);
        if !publisher.publish_players(&w.players) {
            break;
        }
        // wait for news, checking now and then that the app still wants covers
        loop {
            match news.recv_timeout(Duration::from_secs(30)) {
                Ok(()) => break,
                Err(mpsc::RecvTimeoutError::Timeout) if publisher.is_open() => {}
                Err(_) => {
                    w.unhook();
                    return;
                }
            }
        }
        std::thread::sleep(SETTLE);
        while news.try_recv().is_ok() {}
    }
    w.unhook();
}

/// For `--diagnose`.
pub fn availability() -> Result<String, String> {
    let manager = Manager::RequestAsync()
        .and_then(|op| op.join())
        .map_err(|e| format!("no media sessions: {e}"))?;
    let sessions = manager.GetSessions().map_err(|e| e.to_string())?;
    let n = sessions.Size().map_err(|e| e.to_string())?;
    Ok(format!("media sessions, {n} running"))
}

#[derive(Default)]
struct Watcher {
    /// Sessions with our event handlers on them: (session, properties token, playback token).
    hooks: Vec<(MediaSession, Option<i64>, Option<i64>)>,
    players: Vec<PlayerCover>,
    /// Covers by the SHA-1 of the thumbnail's bytes.
    cache: CoverCache,
}

impl Watcher {
    fn unhook(&mut self) {
        for (s, props, playback) in self.hooks.drain(..) {
            if let Some(t) = props {
                let _ = s.RemoveMediaPropertiesChanged(t);
            }
            if let Some(t) = playback {
                let _ = s.RemovePlaybackInfoChanged(t);
            }
        }
    }

    /// Reads every session again (and listens to each).
    fn rescan(&mut self, manager: &Manager, wake: &mpsc::Sender<()>) {
        self.unhook();
        self.players.clear();
        let sessions = match manager.GetSessions() {
            Ok(s) => s,
            Err(e) => {
                log::debug!("song covers: can't list the media sessions: {e}");
                return;
            }
        };
        let mut packages: Option<Vec<(String, String)>> = None;
        // the session the system shows as current (its media flyout) counts first
        let current = manager
            .GetCurrentSession()
            .and_then(|s| s.SourceAppUserModelId())
            .map(|s| s.to_string())
            .ok();
        for i in 0..sessions.Size().unwrap_or(0) {
            let Ok(session) = sessions.GetAt(i) else {
                continue;
            };
            let tx = wake.clone();
            let props = session
                .MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
                    let _ = tx.send(());
                    Ok(())
                }))
                .ok();
            let tx = wake.clone();
            let playback = session
                .PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
                    let _ = tx.send(());
                    Ok(())
                }))
                .ok();
            self.hooks.push((session.clone(), props, playback));

            let aumid = session
                .SourceAppUserModelId()
                .map(|s| s.to_string())
                .unwrap_or_default();
            let keys = aumid_keys(
                &aumid,
                |family| {
                    let list = packages.get_or_insert_with(package_processes);
                    list.iter()
                        .filter(|(f, _)| f.eq_ignore_ascii_case(family))
                        .map(|(_, exe)| exe.clone())
                        .collect()
                },
                registered_exes,
            );
            let status = session
                .GetPlaybackInfo()
                .and_then(|p| p.PlaybackStatus())
                .ok();
            let playback = match status {
                Some(Status::Playing) => Playback::Playing,
                Some(Status::Paused) => Playback::Paused,
                _ => Playback::Other,
            };
            let props = if playback == Playback::Other {
                None
            } else {
                session
                    .TryGetMediaPropertiesAsync()
                    .and_then(|op| op.join())
                    .ok()
            };
            let text = |get: fn(&MediaProps) -> windows::core::Result<windows::core::HSTRING>| {
                props
                    .as_ref()
                    .and_then(|p| get(p).ok())
                    .map(|s| s.to_string())
                    .unwrap_or_default()
            };
            let title = text(MediaProps::Title);
            let artist = text(MediaProps::Artist);
            let cover = props.as_ref().and_then(|p| self.cover(p));
            log::debug!("song covers: session {aumid} is {keys:?}, {playback:?}");
            self.players.push(PlayerCover {
                keys,
                playback,
                cover,
                title,
                artist,
                current: current.as_deref() == Some(aumid.as_str()),
            });
        }
    }

    /// The cover in a session's media properties.
    fn cover(&mut self, props: &MediaProps) -> Option<Cover> {
        let thumb = props.Thumbnail().ok()?;
        let bytes = read_thumbnail(&thumb)?;
        let hash: String = Sha1::digest(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        self.cache.get_or(&hash, || Cover::from_bytes(&bytes))
    }
}

fn read_thumbnail(thumb: &IRandomAccessStreamReference) -> Option<Vec<u8>> {
    let stream = thumb.OpenReadAsync().ok()?.join().ok()?;
    let size = stream.Size().ok()?;
    if size == 0 || size > MAX_BYTES {
        return None;
    }
    let reader = DataReader::CreateDataReader(&stream).ok()?;
    let loaded = reader.LoadAsync(size as u32).ok()?.join().ok()?;
    let mut bytes = vec![0u8; loaded as usize];
    reader.ReadBytes(&mut bytes).ok()?;
    let _ = reader.Close();
    let _ = stream.Close();
    Some(bytes)
}

/// (package family name, exe name) of every running process that belongs to a package (Store
/// apps).
fn package_processes() -> Vec<(String, String)> {
    use windows::core::PWSTR;
    use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS};
    use windows::Win32::Storage::Packaging::Appx::GetPackageFamilyName;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

    let mut found = Vec::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return found;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            if let Ok(process) = OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION,
                false,
                entry.th32ProcessID,
            ) {
                let mut buf = [0u16; 256];
                let mut len = buf.len() as u32;
                let ok = GetPackageFamilyName(process, &mut len, Some(PWSTR(buf.as_mut_ptr())));
                let _ = CloseHandle(process);
                if ok == ERROR_SUCCESS {
                    let family = String::from_utf16_lossy(&buf[..(len as usize).saturating_sub(1)]);
                    let end = entry
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entry.szExeFile.len());
                    let exe = String::from_utf16_lossy(&entry.szExeFile[..end]);
                    found.push((family, exe));
                }
            }
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    found
}

/// Exes whose media sessions use an id that isn't their name: Firefox's is a hash of its
/// install folder, kept under `Software\Mozilla\Firefox\TaskBarIDs` (folder -> id).
fn registered_exes(aumid: &str) -> Vec<String> {
    use windows::core::{w, PWSTR};
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegEnumValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE,
        KEY_READ, REG_SZ,
    };

    let mut exes = Vec::new();
    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        unsafe {
            let mut key = HKEY::default();
            if RegOpenKeyExW(
                root,
                w!("Software\\Mozilla\\Firefox\\TaskBarIDs"),
                None,
                KEY_READ,
                &mut key,
            ) != ERROR_SUCCESS
            {
                continue;
            }
            let mut found = false;
            for index in 0..64 {
                let mut name = [0u16; 512];
                let mut name_len = name.len() as u32;
                let mut data = [0u16; 128];
                let mut data_len = (data.len() * 2) as u32;
                let mut kind = 0u32;
                let r = RegEnumValueW(
                    key,
                    index,
                    Some(PWSTR(name.as_mut_ptr())),
                    &mut name_len,
                    None,
                    Some(&mut kind),
                    Some(data.as_mut_ptr().cast()),
                    Some(&mut data_len),
                );
                if r != ERROR_SUCCESS {
                    break;
                }
                if kind != REG_SZ.0 {
                    continue;
                }
                let chars = (data_len as usize / 2).min(data.len());
                let id = String::from_utf16_lossy(&data[..chars]);
                if id.trim_end_matches('\0').eq_ignore_ascii_case(aumid) {
                    found = true;
                    break;
                }
            }
            let _ = RegCloseKey(key);
            if found {
                exes.push("firefox.exe".to_string());
                break;
            }
        }
    }
    exes
}
