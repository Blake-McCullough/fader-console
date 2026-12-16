//! `--diagnose`: what this build can do on this machine. The release builds run it as a smoke
//! test, and CI fails any build whose report says `FAILED`.
//!
//! The first line is exactly `fader-console <version>`. Then come the build, the settings path,
//! one `name: ok` / `name: FAILED <reason>` line for each native piece the app needs, the audio
//! channels found and the serial ports with their USB ids.

use std::path::PathBuf;

use crate::{config, version};

/// How one native piece of the app is doing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Check {
    /// It works; the text (may be empty) says which one, e.g. the WebView version.
    Ok(String),
    /// It's needed but doesn't work here.
    Failed(String),
    /// This build doesn't have that piece yet, so there is nothing to check.
    NotBuilt,
}

/// One serial port, as the report lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Port {
    pub name: String,
    pub vid: u16,
    pub pid: u16,
    pub description: String,
}

/// Everything the report says, gathered first so the wording can be tested on its own.
#[derive(Debug, Clone)]
pub struct Findings {
    pub version: String,
    pub build: String,
    pub settings: PathBuf,
    pub audio_backend: (String, Check),
    pub serial: Result<Vec<Port>, String>,
    pub bluetooth: Check,
    pub webview: (String, Check),
    /// Keys of the audio channels found, or why none could be read (no sound server or output
    /// device here: not a failure of the build).
    pub audio_channels: Result<Vec<String>, String>,
    /// Whether song covers can be read here (what was found), or why not (no session bus, no
    /// media sessions: not a failure of the build; no player running is fine).
    pub covers: Result<String, String>,
}

impl Findings {
    /// Looks at this machine. Starts no window and needs no display.
    pub fn gather() -> Self {
        Findings {
            version: version::VERSION.to_string(),
            build: build_line(),
            settings: config::config_path(),
            audio_backend: (crate::audio::BACKEND_NAME.to_string(), audio_backend()),
            serial: serial_ports(),
            bluetooth: bluetooth(),
            webview: (webview_name().to_string(), webview()),
            audio_channels: crate::audio::read_once()
                .map(|sessions| sessions.into_iter().map(|s| s.key).collect()),
            covers: crate::covers::availability(),
        }
    }

    pub fn render(&self) -> String {
        let mut lines = vec![
            format!("fader-console {}", self.version),
            format!("build: {}", self.build),
            format!("settings: {}", self.settings.display()),
        ];
        let (audio_name, audio) = &self.audio_backend;
        lines.push(piece(&format!("audio backend ({audio_name})"), audio));
        lines.push(piece(
            "serial ports",
            &match &self.serial {
                Ok(_) => Check::Ok(String::new()),
                Err(e) => Check::Failed(e.clone()),
            },
        ));
        lines.push(piece("bluetooth", &self.bluetooth));
        let (webview_name, webview) = &self.webview;
        lines.push(piece(&format!("webview ({webview_name})"), webview));
        lines.push(match &self.audio_channels {
            Ok(keys) => format!("audio channels: {}: {}", keys.len(), keys.join(", ")),
            Err(why) => format!("audio channels: unavailable ({})", one_line(why)),
        });
        lines.push(match &self.covers {
            Ok(found) => piece("song covers", &Check::Ok(found.clone())),
            Err(why) => format!("song covers: unavailable ({})", one_line(why)),
        });
        if let Ok(ports) = &self.serial {
            let listed: Vec<String> = ports
                .iter()
                .map(|p| format!("{} [{:04X}:{:04X}] {}", p.name, p.vid, p.pid, p.description))
                .collect();
            lines.push(format!(
                "serial ports found: {}",
                if listed.is_empty() {
                    "none".to_string()
                } else {
                    listed.join("; ")
                }
            ));
        }
        let mut text = lines.join("\n");
        text.push('\n');
        text
    }
}

fn piece(name: &str, check: &Check) -> String {
    match check {
        Check::Ok(detail) if detail.is_empty() => format!("{name}: ok"),
        Check::Ok(detail) => format!("{name}: ok ({detail})"),
        Check::Failed(reason) => format!("{name}: FAILED {}", one_line(reason)),
        Check::NotBuilt => format!("{name}: not in this build yet"),
    }
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn build_line() -> String {
    format!(
        "{}, {}, {}, rustc {}, tauri {}",
        if version::this_is_release() {
            "release build"
        } else {
            "dev build"
        },
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "optimised"
        },
        version::TARGET,
        version::RUSTC,
        tauri::VERSION,
    )
}

/// The audio backend is built in (its library loaded, or the app wouldn't have started); whether
/// there is a sound server or output device here is what the channels line says.
fn audio_backend() -> Check {
    #[cfg(target_os = "linux")]
    return Check::Ok(format!(
        "libpulse {}",
        crate::audio::linux::library_version()
    ));
    #[cfg(windows)]
    return Check::Ok(String::new());
    #[cfg(not(any(windows, target_os = "linux")))]
    Check::NotBuilt
}

fn webview_name() -> &'static str {
    if cfg!(windows) {
        "WebView2"
    } else {
        "WebKitGTK"
    }
}

fn webview() -> Check {
    match tauri::webview_version() {
        Ok(v) if !v.trim().is_empty() => Check::Ok(v.trim().to_string()),
        Ok(_) => Check::Failed("no WebView runtime found".into()),
        Err(e) => Check::Failed(e.to_string()),
    }
}

/// Bluetooth is built in; whether this machine has an adapter is only reported (CI machines and
/// many desktops have none, and the app works over USB without one).
fn bluetooth() -> Check {
    let adapters = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())
        .and_then(|rt| {
            rt.block_on(async {
                use btleplug::api::Manager as _;
                let found = async {
                    let manager = btleplug::platform::Manager::new()
                        .await
                        .map_err(|e| e.to_string())?;
                    manager.adapters().await.map_err(|e| e.to_string())
                };
                tokio::time::timeout(std::time::Duration::from_secs(3), found)
                    .await
                    .map_err(|_| "no answer from the Bluetooth service".to_string())?
            })
        });
    Check::Ok(match adapters {
        Ok(a) if a.is_empty() => "no adapter here".into(),
        Ok(a) => format!("{} adapter(s)", a.len()),
        Err(e) => format!("no adapter here: {}", one_line(&e)),
    })
}

fn serial_ports() -> Result<Vec<Port>, String> {
    // serialport reads /sys/class/tty on Linux and panics if it isn't there
    #[cfg(target_os = "linux")]
    if !std::path::Path::new("/sys/class/tty").is_dir() {
        return Err("/sys/class/tty is missing".into());
    }
    let ports = std::panic::catch_unwind(serialport::available_ports)
        .map_err(|_| "listing the serial ports crashed".to_string())?
        .map_err(|e| e.to_string())?;
    Ok(ports.into_iter().map(port).collect())
}

fn port(info: serialport::SerialPortInfo) -> Port {
    use serialport::SerialPortType;
    let (vid, pid, description) = match info.port_type {
        SerialPortType::UsbPort(usb) => {
            let description = match (usb.manufacturer, usb.product) {
                (_, Some(product)) if !product.is_empty() => product,
                (Some(maker), _) if !maker.is_empty() => maker,
                _ => "USB serial".to_string(),
            };
            (usb.vid, usb.pid, description)
        }
        SerialPortType::BluetoothPort => (0, 0, "Bluetooth".to_string()),
        SerialPortType::PciPort => (0, 0, "PCI".to_string()),
        SerialPortType::Unknown => (0, 0, "n/a".to_string()),
    };
    Port {
        name: info.port_name,
        vid,
        pid,
        description,
    }
}

/// Runs `--diagnose`: prints the report and writes it to `file` if one is given.
pub fn run(file: Option<PathBuf>) -> std::io::Result<()> {
    let text = Findings::gather().render();
    {
        use std::io::Write;
        // a windowed Windows build may have nowhere to print to; the file still gets written
        let _ = std::io::stdout().write_all(text.as_bytes());
        let _ = std::io::stdout().flush();
    }
    if let Some(file) = file {
        std::fs::write(&file, &text)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn findings() -> Findings {
        Findings {
            version: "1.2.3-dev+abcdef0".into(),
            build: "dev build, debug, x86_64-unknown-linux-gnu, rustc 1.97.0, tauri 2.13.1".into(),
            settings: PathBuf::from("/home/b/.config/fader-console/config.json"),
            audio_backend: ("PulseAudio".into(), Check::NotBuilt),
            serial: Ok(vec![]),
            bluetooth: Check::NotBuilt,
            webview: ("WebKitGTK".into(), Check::Ok("2.44.0".into())),
            audio_channels: Err("can't reach the sound server: Connection refused".into()),
            covers: Err("no D-Bus session bus: DBUS_SESSION_BUS_ADDRESS\nnot set".into()),
        }
    }

    #[test]
    fn first_line_is_the_name_and_version() {
        let text = findings().render();
        assert_eq!(text.lines().next(), Some("fader-console 1.2.3-dev+abcdef0"));
        assert!(text.ends_with('\n'));
    }

    #[test]
    fn pieces_this_build_lacks_are_not_failures() {
        let text = findings().render();
        assert!(!text.contains("FAILED"), "{text}");
        assert!(text.contains("audio backend (PulseAudio): not in this build yet\n"));
        assert!(text.contains("bluetooth: not in this build yet\n"));
        assert!(text.contains("serial ports: ok\n"));
        assert!(text.contains("webview (WebKitGTK): ok (2.44.0)\n"));
        assert!(text.contains("settings: /home/b/.config/fader-console/config.json\n"));
        assert!(text.contains(
            "audio channels: unavailable (can't reach the sound server: Connection refused)\n"
        ));
        assert!(text.contains("serial ports found: none\n"));
        assert!(text.contains(
            "song covers: unavailable (no D-Bus session bus: DBUS_SESSION_BUS_ADDRESS not set)\n"
        ));
    }

    #[test]
    fn song_covers_say_what_was_found() {
        let mut f = findings();
        f.covers = Ok("MPRIS, 0 player(s) running".into());
        assert!(f
            .render()
            .contains("song covers: ok (MPRIS, 0 player(s) running)\n"));
    }

    #[test]
    fn broken_pieces_say_failed_and_why_on_one_line() {
        let mut f = findings();
        f.webview = ("WebView2".into(), Check::Failed("not\ninstalled".into()));
        f.serial = Err("no access".into());
        let text = f.render();
        assert!(
            text.contains("webview (WebView2): FAILED not installed\n"),
            "{text}"
        );
        assert!(text.contains("serial ports: FAILED no access\n"), "{text}");
        assert!(!text.contains("serial ports found"));
    }

    #[test]
    fn serial_ports_show_their_usb_ids() {
        let mut f = findings();
        f.serial = Ok(vec![
            Port {
                name: "/dev/ttyACM0".into(),
                vid: 0x303A,
                pid: 0x1001,
                description: "USB JTAG/serial debug unit".into(),
            },
            Port {
                name: "/dev/ttyS0".into(),
                vid: 0,
                pid: 0,
                description: "n/a".into(),
            },
        ]);
        let text = f.render();
        assert!(
            text.contains(
                "serial ports found: /dev/ttyACM0 [303A:1001] USB JTAG/serial debug unit; /dev/ttyS0 [0000:0000] n/a\n"
            ),
            "{text}"
        );
    }

    #[test]
    fn audio_channels_are_listed_once_there_is_a_backend() {
        let mut f = findings();
        f.audio_backend.1 = Check::Ok(String::new());
        f.audio_channels = Ok(vec!["master".into(), "firefox".into()]);
        let text = f.render();
        assert!(text.contains("audio backend (PulseAudio): ok\n"));
        f.audio_backend.1 = Check::Ok("libpulse 16.1.0".into());
        assert!(f
            .render()
            .contains("audio backend (PulseAudio): ok (libpulse 16.1.0)\n"));
        assert!(text.contains("audio channels: 2: master, firefox\n"));
    }

    #[test]
    fn gather_works_without_a_window() {
        let f = Findings::gather();
        assert_eq!(f.version, version::VERSION);
        // Bluetooth is built in; a machine without an adapter isn't a failure
        assert!(matches!(f.bluetooth, Check::Ok(_)), "{:?}", f.bluetooth);
        assert!(f.settings.ends_with("config.json"));
        // the backend is built in; a machine without sound isn't a failure either
        assert!(
            matches!(f.audio_backend.1, Check::Ok(_)),
            "{:?}",
            f.audio_backend
        );
        let text = f.render();
        assert_eq!(
            text.lines().next().unwrap(),
            format!("fader-console {}", version::VERSION)
        );
    }

    #[test]
    fn writes_the_report_to_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("diag.txt");
        run(Some(file.clone())).unwrap();
        let text = std::fs::read_to_string(file).unwrap();
        assert_eq!(
            text.lines().next().unwrap(),
            format!("fader-console {}", version::VERSION)
        );
    }
}
