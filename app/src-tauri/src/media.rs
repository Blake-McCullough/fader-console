//! Media keys for the console's extra buttons (play/pause, next, previous, stop), like the
//! Python app's `media.py`: the media keys on Windows; on Linux the active MPRIS player over
//! D-Bus, or `playerctl` when no player answers.
//!
//! Presses run one after another on a thread of their own, so the engine never waits for them.

use std::sync::mpsc;

use crate::controller::MediaKeys;

/// The actions buttons can be set to, and their Windows virtual-key codes.
const VK: [(&str, u16); 4] = [
    ("play_pause", 0xB3),
    ("next", 0xB0),
    ("previous", 0xB1),
    ("stop", 0xB2),
];

/// The actions buttons 5 and up can run as media keys.
pub const MEDIA_ACTIONS: [&str; 4] = ["play_pause", "next", "previous", "stop"];

/// The Windows virtual-key code of an action.
pub fn virtual_key(action: &str) -> Option<u16> {
    VK.iter().find(|(a, _)| *a == action).map(|(_, vk)| *vk)
}

/// The MPRIS method of an action.
pub fn mpris_method(action: &str) -> Option<&'static str> {
    Some(match action {
        "play_pause" => "PlayPause",
        "next" => "Next",
        "previous" => "Previous",
        "stop" => "Stop",
        _ => return None,
    })
}

/// `playerctl`'s command for an action.
pub fn playerctl_command(action: &str) -> Option<&'static str> {
    Some(match action {
        "play_pause" => "play-pause",
        "next" => "next",
        "previous" => "previous",
        "stop" => "stop",
        _ => return None,
    })
}

/// Which MPRIS player to send to: one that's playing, else one that's paused, else the first
/// (names sorted). `players` are (bus name, playback status).
pub fn pick_player(players: &[(String, String)]) -> Option<&str> {
    let mut sorted: Vec<&(String, String)> = players.iter().collect();
    sorted.sort();
    ["Playing", "Paused"]
        .iter()
        .find_map(|want| sorted.iter().find(|(_, s)| s == want))
        .or(sorted.first())
        .map(|(n, _)| n.as_str())
}

/// Presses a media key now (blocking; the app calls it from the media thread). False if the
/// action isn't a media action or nothing could be sent.
pub fn press(action: &str) -> bool {
    if virtual_key(action).is_none() {
        return false;
    }
    #[cfg(windows)]
    return windows_press(action);
    #[cfg(target_os = "linux")]
    return linux_press(action);
    #[cfg(not(any(windows, target_os = "linux")))]
    false
}

/// The controller's hook: queues each press for the media thread.
pub fn keys() -> MediaKeys {
    let (tx, rx) = mpsc::channel::<String>();
    let spawned = std::thread::Builder::new()
        .name("media".into())
        .spawn(move || {
            for action in rx {
                if !press(&action) {
                    log::debug!("media key {action}: nothing sent");
                }
            }
        });
    if let Err(e) = spawned {
        log::warn!("can't start the media key thread: {e}");
    }
    Box::new(move |action: &str| {
        if virtual_key(action).is_none() {
            log::info!("button action {action:?} isn't a media key");
            return;
        }
        let _ = tx.send(action.to_string());
    })
}

#[cfg(windows)]
fn windows_press(action: &str) -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS,
        KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, VIRTUAL_KEY,
    };
    let Some(vk) = virtual_key(action) else {
        return false;
    };
    let key = |flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    // extended key, down then up
    let inputs = [
        key(KEYEVENTF_EXTENDEDKEY),
        key(KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP),
    ];
    let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
    if sent != inputs.len() as u32 {
        log::warn!(
            "media key {action} failed: {}",
            std::io::Error::last_os_error()
        );
        return false;
    }
    true
}

#[cfg(target_os = "linux")]
fn linux_press(action: &str) -> bool {
    match mpris_press(action) {
        Ok(player) => {
            log::debug!("media key {action}: sent to {player}");
            true
        }
        Err(why) => {
            log::debug!("media key {action}: {why}; trying playerctl");
            playerctl(action)
        }
    }
}

/// Sends the action to the active MPRIS player; says which one, or why not.
#[cfg(target_os = "linux")]
fn mpris_press(action: &str) -> Result<String, String> {
    use std::time::Duration;

    use dbus::blocking::stdintf::org_freedesktop_dbus::Properties;
    use dbus::blocking::Connection;

    const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
    let method = mpris_method(action).ok_or("not a media action")?;
    let timeout = Duration::from_millis(500);
    let conn = Connection::new_session().map_err(|e| e.to_string())?;
    let bus = conn.with_proxy("org.freedesktop.DBus", "/org/freedesktop/DBus", timeout);
    let (names,): (Vec<String>,) = bus
        .method_call("org.freedesktop.DBus", "ListNames", ())
        .map_err(|e| e.to_string())?;
    let players: Vec<(String, String)> = names
        .into_iter()
        .filter(|n| n.starts_with("org.mpris.MediaPlayer2."))
        .map(|n| {
            let status: String = conn
                .with_proxy(n.as_str(), "/org/mpris/MediaPlayer2", timeout)
                .get(PLAYER, "PlaybackStatus")
                .unwrap_or_default();
            (n, status)
        })
        .collect();
    let player = pick_player(&players).ok_or("no MPRIS player")?;
    conn.with_proxy(player, "/org/mpris/MediaPlayer2", timeout)
        .method_call::<(), _, _, _>(PLAYER, method, ())
        .map_err(|e| format!("{player}: {e}"))?;
    Ok(player.to_string())
}

/// Runs `playerctl <command>` without waiting for it.
#[cfg(target_os = "linux")]
fn playerctl(action: &str) -> bool {
    use std::process::{Command, Stdio};
    let Some(command) = playerctl_command(action) else {
        return false;
    };
    match Command::new("playerctl")
        .arg(command)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(mut child) => {
            // reap it in the background so it doesn't linger as a zombie
            std::thread::spawn(move || child.wait());
            true
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            log::info!("install playerctl to use media buttons on Linux");
            false
        }
        Err(e) => {
            log::warn!("media key {action} failed: {e}");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_actions_and_their_keys() {
        assert_eq!(virtual_key("play_pause"), Some(0xB3));
        assert_eq!(virtual_key("next"), Some(0xB0));
        assert_eq!(virtual_key("previous"), Some(0xB1));
        assert_eq!(virtual_key("stop"), Some(0xB2));
        assert_eq!(virtual_key("mute_master"), None);
        for a in MEDIA_ACTIONS {
            assert!(mpris_method(a).is_some() && playerctl_command(a).is_some());
        }
        assert_eq!(mpris_method("play_pause"), Some("PlayPause"));
        assert_eq!(playerctl_command("play_pause"), Some("play-pause"));
        assert!(!press("nothing"));
    }

    #[test]
    fn the_playing_player_is_picked() {
        let p = |list: &[(&str, &str)]| {
            let v: Vec<(String, String)> = list
                .iter()
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect();
            pick_player(&v).map(str::to_string)
        };
        let mpris = "org.mpris.MediaPlayer2.";
        assert_eq!(p(&[]), None);
        assert_eq!(
            p(&[
                (&format!("{mpris}vlc"), "Stopped"),
                (&format!("{mpris}spotify"), "Playing")
            ]),
            Some(format!("{mpris}spotify"))
        );
        assert_eq!(
            p(&[
                (&format!("{mpris}vlc"), "Paused"),
                (&format!("{mpris}firefox"), "Stopped")
            ]),
            Some(format!("{mpris}vlc"))
        );
        assert_eq!(
            p(&[
                (&format!("{mpris}vlc"), ""),
                (&format!("{mpris}firefox"), "Stopped")
            ]),
            Some(format!("{mpris}firefox"))
        );
    }
}
