//! The tray icon: its two pictures (connected, not connected), its tooltip and menu, and the
//! notifications it shows, like the Python app's `ui/gui.py` and `art.py`. The Tauri side
//! (making the icon, reacting to clicks) is in `gui.rs`; this file is the parts that can be
//! tested without a desktop.

use std::collections::HashSet;

use crate::controller::Snapshot;

/// The menu's status line is cut to this many characters.
pub const STATUS_MAX: usize = 70;
pub const APP_NAME: &str = "Fader Console";
/// Shown the first time the window is closed (when there is a tray to open it from).
pub const STILL_RUNNING: &str = "Still running in the background. Open it again from this icon.";

/// What the tray shows; the tray is redrawn only when this changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayState {
    pub status: String,
    pub connected: bool,
    pub update: UpdateEntry,
    /// This build can install updates itself (else the menu item opens the Updates page).
    pub can_install: bool,
}

/// The update item of the menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateEntry {
    None,
    /// "Update to x.y.z"
    Offer(String),
    /// "Downloading update… 42%" and the like, while the updater works (not clickable).
    Busy(String),
}

impl TrayState {
    pub fn from_snapshot(snap: &Snapshot) -> TrayState {
        let u = &snap.update;
        let update = if u.busy && !u.message.is_empty() {
            UpdateEntry::Busy(u.message.clone())
        } else if let Some(v) = u.version.as_ref().filter(|_| u.available) {
            UpdateEntry::Offer(v.clone())
        } else {
            UpdateEntry::None
        };
        TrayState {
            status: snap.status.clone(),
            // as the Python app decides it
            connected: snap.status.starts_with("Connected"),
            update,
            can_install: u.can_install,
        }
    }

    pub fn tooltip(&self) -> String {
        format!("{APP_NAME}\n{}", self.status)
    }
}

/// The status line as the menu shows it: up to 70 characters.
pub fn cut_status(text: &str) -> String {
    if text.chars().count() < STATUS_MAX {
        text.to_string()
    } else {
        let mut cut: String = text.chars().take(STATUS_MAX - 3).collect();
        cut.push('…');
        cut
    }
}

/// One line of the tray menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    Item {
        id: &'static str,
        text: String,
        enabled: bool,
    },
    Separator,
}

pub const QUICK: &str = "quick";
pub const STATUS: &str = "status";
pub const OPEN: &str = "open";
pub const UPDATE: &str = "update";
pub const QUIT: &str = "quit";

fn item(id: &'static str, text: impl Into<String>, enabled: bool) -> Entry {
    Entry::Item {
        id,
        text: text.into(),
        enabled,
    }
}

/// The menu: status · separator · Open Fader Console · update · separator · Quit, with
/// "Quick controls" first where the tray can't be left-clicked (Linux).
pub fn menu(state: &TrayState, quick_controls: bool) -> Vec<Entry> {
    let mut out = Vec::new();
    if quick_controls {
        out.push(item(QUICK, "Quick controls", true));
    }
    out.push(item(STATUS, cut_status(&state.status), false));
    out.push(Entry::Separator);
    out.push(item(OPEN, "Open Fader Console", true));
    match &state.update {
        UpdateEntry::None => {}
        UpdateEntry::Offer(v) => out.push(item(UPDATE, format!("Update to {v}"), true)),
        UpdateEntry::Busy(text) => out.push(item(UPDATE, text.clone(), false)),
    }
    out.push(Entry::Separator);
    out.push(item(QUIT, "Quit", true));
    out
}

/// Says "there's a new version" once per version.
#[derive(Debug, Default)]
pub struct Announcer {
    told: HashSet<String>,
}

impl Announcer {
    /// The notification to show for this state, if any.
    pub fn check(&mut self, state: &TrayState) -> Option<String> {
        match &state.update {
            UpdateEntry::Offer(v) if self.told.insert(v.clone()) => Some(format!(
                "Version {v} is available. Update from this icon's menu."
            )),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------- the pictures (art.py)

const TILE: [u8; 3] = [30, 32, 38];
const GROOVE: [u8; 3] = [90, 94, 102];
const ON: [u8; 3] = [61, 165, 255];
const OFF: [u8; 3] = [120, 124, 132];

/// A rounded rectangle as Pillow draws it: corners inclusive.
fn in_rounded(x: f64, y: f64, rect: [f64; 4], r: f64) -> bool {
    let [x0, y0, x1, y1] = rect;
    let (x1, y1) = (x1 + 1.0, y1 + 1.0);
    if x < x0 || x >= x1 || y < y0 || y >= y1 {
        return false;
    }
    let cx = x.clamp(x0 + r, x1 - r);
    let cy = y.clamp(y0 + r, y1 - r);
    (x - cx).powi(2) + (y - cy).powi(2) <= r * r
}

/// The app's icon at `size` x `size` (RGBA): three fader caps on a dark tile, blue when the
/// console is connected and grey when not. Drawn like `art.py` (smoothed edges).
pub fn icon_rgba(connected: bool, size: u32) -> Vec<u8> {
    const SS: u32 = 4; // samples per pixel each way
    let s = size as f64;
    let k = s / 64.0;
    let tile = [2.0 * k, 2.0 * k, s - 3.0 * k, s - 3.0 * k];
    let accent = if connected { ON } else { OFF };
    let line_w = (3.0 * k).round().max(1.0);
    let caps: Vec<(f64, f64)> = [38.0, 20.0, 30.0]
        .iter()
        .enumerate()
        .map(|(i, y)| ((16.0 + i as f64 * 16.0) * k, *y))
        .collect();
    let colour_at = |x: f64, y: f64| -> Option<[u8; 3]> {
        let mut c = None;
        if in_rounded(x, y, tile, 12.0 * k) {
            c = Some(TILE);
        }
        for &(cx, cy) in &caps {
            if (x - cx).abs() <= line_w / 2.0 && y >= 12.0 * k && y < s - 13.0 * k + 1.0 {
                c = Some(GROOVE);
            }
            let cap = [cx - 7.0 * k, (cy - 4.0) * k, cx + 7.0 * k, (cy + 4.0) * k];
            if in_rounded(x, y, cap, 3.0 * k) {
                c = Some(accent);
            }
        }
        c
    };
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for py in 0..size {
        for px in 0..size {
            let (mut r, mut g, mut b, mut n) = (0u32, 0u32, 0u32, 0u32);
            for sy in 0..SS {
                for sx in 0..SS {
                    let x = px as f64 + (sx as f64 + 0.5) / SS as f64;
                    let y = py as f64 + (sy as f64 + 0.5) / SS as f64;
                    if let Some(c) = colour_at(x, y) {
                        r += c[0] as u32;
                        g += c[1] as u32;
                        b += c[2] as u32;
                        n += 1;
                    }
                }
            }
            if n == 0 {
                out.extend_from_slice(&[0, 0, 0, 0]);
            } else {
                let a = n * 255 / (SS * SS);
                out.extend_from_slice(&[(r / n) as u8, (g / n) as u8, (b / n) as u8, a as u8]);
            }
        }
    }
    out
}

// ---------------------------------------------------------------- the desktop

/// Whether there's a tray to put the icon in. Windows always has one; on Linux it takes a
/// StatusNotifier host (GNOME needs the AppIndicator extension for that).
pub fn available() -> bool {
    #[cfg(target_os = "linux")]
    {
        use std::time::Duration;
        let Ok(conn) = dbus::blocking::Connection::new_session() else {
            return false;
        };
        let bus = conn.with_proxy(
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            Duration::from_millis(500),
        );
        let owned: Result<(bool,), _> = bus.method_call(
            "org.freedesktop.DBus",
            "NameHasOwner",
            ("org.kde.StatusNotifierWatcher",),
        );
        owned.map(|(o,)| o).unwrap_or(false)
    }
    #[cfg(not(target_os = "linux"))]
    true
}

/// Shows a desktop notification (in the background; failures are only logged).
pub fn notify(body: &str) {
    let body = body.to_string();
    let spawned = std::thread::Builder::new()
        .name("notify".into())
        .spawn(move || {
            if let Err(e) = show_notification(&body) {
                log::info!("can't show a notification: {e}");
            }
        });
    if let Err(e) = spawned {
        log::info!("can't show a notification: {e}");
    }
}

#[cfg(target_os = "linux")]
fn show_notification(body: &str) -> Result<(), String> {
    use std::collections::HashMap;
    use std::time::Duration;

    use dbus::arg::{RefArg, Variant};
    let conn = dbus::blocking::Connection::new_session().map_err(|e| e.to_string())?;
    let proxy = conn.with_proxy(
        "org.freedesktop.Notifications",
        "/org/freedesktop/Notifications",
        Duration::from_secs(2),
    );
    let hints: HashMap<&str, Variant<Box<dyn RefArg>>> = HashMap::new();
    let _: (u32,) = proxy
        .method_call(
            "org.freedesktop.Notifications",
            "Notify",
            (
                APP_NAME,
                0u32,
                "io.github.blake_mccullough.fader_console",
                APP_NAME,
                body,
                Vec::<String>::new(),
                hints,
                6000i32,
            ),
        )
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(windows)]
fn show_notification(body: &str) -> Result<(), String> {
    use tauri_winrt_notification::Toast;
    Toast::new(Toast::POWERSHELL_APP_ID)
        .title(APP_NAME)
        .text1(body)
        .show()
        .map_err(|e| e.to_string())
}

#[cfg(not(any(windows, target_os = "linux")))]
fn show_notification(_body: &str) -> Result<(), String> {
    Err("not on this system".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::UpdateState;

    fn state(status: &str, update: UpdateEntry) -> TrayState {
        TrayState {
            status: status.into(),
            connected: status.starts_with("Connected"),
            update,
            can_install: true,
        }
    }

    fn texts(entries: &[Entry]) -> Vec<String> {
        entries
            .iter()
            .map(|e| match e {
                Entry::Item { text, enabled, .. } => {
                    format!("{text}{}", if *enabled { "" } else { " (off)" })
                }
                Entry::Separator => "-".into(),
            })
            .collect()
    }

    #[test]
    fn the_menu_has_the_python_apps_items() {
        let s = state("Looking for the console…", UpdateEntry::None);
        assert_eq!(
            texts(&menu(&s, false)),
            [
                "Looking for the console… (off)",
                "-",
                "Open Fader Console",
                "-",
                "Quit"
            ]
        );
        // Linux: the flyout opens from the menu
        assert_eq!(texts(&menu(&s, true))[0], "Quick controls");
        let s = state("x", UpdateEntry::Offer("1.2.3".into()));
        assert_eq!(texts(&menu(&s, false))[3], "Update to 1.2.3");
        let s = state("x", UpdateEntry::Busy("Downloading update… 42%".into()));
        assert_eq!(texts(&menu(&s, false))[3], "Downloading update… 42% (off)");
    }

    #[test]
    fn long_status_lines_are_cut_to_70_characters() {
        let short = "Connected over USB (COM5) · firmware 0.3.0";
        assert_eq!(cut_status(short), short);
        let exactly = "é".repeat(69);
        assert_eq!(cut_status(&exactly), exactly);
        let long = "é".repeat(70);
        let cut = cut_status(&long);
        assert_eq!(cut.chars().count(), 68);
        assert!(cut.ends_with("éé…"));
    }

    #[test]
    fn state_from_the_snapshot() {
        let c = crate::controller::Controller::new(
            Box::new(crate::audio::FakeAudio::new([])),
            crate::config::Config::default(),
            Box::new(crate::icons::MemoryIconStore::new()),
        );
        let mut snap = c.snapshot();
        snap.status = "Connected over USB (COM5)".into();
        let s = TrayState::from_snapshot(&snap);
        assert!(s.connected);
        assert_eq!(s.update, UpdateEntry::None);
        assert_eq!(s.tooltip(), "Fader Console\nConnected over USB (COM5)");
        snap.status = "No console found over USB".into();
        snap.update = UpdateState {
            available: true,
            version: Some("0.5.0".into()),
            busy: false,
            message: String::new(),
            can_install: true,
        };
        let s = TrayState::from_snapshot(&snap);
        assert!(!s.connected);
        assert_eq!(s.update, UpdateEntry::Offer("0.5.0".into()));
        snap.update.busy = true;
        snap.update.message = "Downloading update… 42%".into();
        assert_eq!(
            TrayState::from_snapshot(&snap).update,
            UpdateEntry::Busy("Downloading update… 42%".into())
        );
    }

    #[test]
    fn a_new_version_is_announced_once() {
        let mut a = Announcer::default();
        assert_eq!(a.check(&state("x", UpdateEntry::None)), None);
        let offer = state("x", UpdateEntry::Offer("0.5.0".into()));
        assert_eq!(
            a.check(&offer).as_deref(),
            Some("Version 0.5.0 is available. Update from this icon's menu.")
        );
        assert_eq!(a.check(&offer), None);
        assert!(a
            .check(&state("x", UpdateEntry::Offer("0.6.0".into())))
            .is_some());
    }

    #[test]
    fn icons_like_art_py() {
        let px = |img: &[u8], size: u32, x: u32, y: u32| -> [u8; 4] {
            let i = ((y * size + x) * 4) as usize;
            [img[i], img[i + 1], img[i + 2], img[i + 3]]
        };
        let on = icon_rgba(true, 64);
        let off = icon_rgba(false, 64);
        assert_eq!(on.len(), 64 * 64 * 4);
        // corners are clear, the tile is dark
        assert_eq!(px(&on, 64, 0, 0)[3], 0);
        assert_eq!(px(&on, 64, 8, 50), [30, 32, 38, 255]);
        // the middle fader's cap (x 32, y 20) is blue when connected, grey when not
        assert_eq!(px(&on, 64, 32, 20), [61, 165, 255, 255]);
        assert_eq!(px(&off, 64, 32, 20), [120, 124, 132, 255]);
        // the groove under it
        assert_eq!(px(&on, 64, 32, 40), [90, 94, 102, 255]);
        assert_eq!(icon_rgba(true, 32).len(), 32 * 32 * 4);
    }
}
