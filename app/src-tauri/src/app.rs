//! Starting the app: `--list`, `--apps`, and running it (with the window, in the background or
//! headless), like the Python app's `__main__`.

use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use crate::audio::thread::AudioThread;
use crate::audio::{self, AudioBackend, Session};
use crate::cli::Args;
use crate::config::{self, Config};
use crate::engine::{self, AudioSource, Command, EngineHandle, Events, IconWorker, Options};
use crate::instance::{self, Instance, Message};
use crate::transport::serial::SerialFinder;
use crate::transport::{ble, RealConnector};
use crate::{logging, version};

/// Set by the self-updater when it starts the new version: wait for the old one's lock.
pub const RESTARTED_ENV: &str = "FADER_CONSOLE_RESTARTED";
/// Use made-up audio instead of the system's (for trying the app out).
pub const FAKE_AUDIO_ENV: &str = "FADER_CONSOLE_FAKE_AUDIO";

fn fake_audio_wanted() -> bool {
    std::env::var_os(FAKE_AUDIO_ENV).is_some_and(|v| !v.is_empty())
}

/// The audio the engine uses, and how the snapshot names it.
fn audio_source() -> (AudioSource, String) {
    if fake_audio_wanted() {
        log::warn!("using made-up audio ({FAKE_AUDIO_ENV} is set)");
        return (
            AudioSource::Inline(Box::new(audio::demo_audio())),
            format!("fake ({FAKE_AUDIO_ENV})"),
        );
    }
    if audio::BACKEND_NAME == "none" {
        log::warn!("{}: volumes are not read or changed", audio::NO_BACKEND);
        return (
            AudioSource::Thread(AudioThread::start(|| Box::new(audio::NoAudio))),
            format!("none ({})", audio::NO_BACKEND),
        );
    }
    (
        AudioSource::Thread(AudioThread::start(audio::system_backend)),
        audio::BACKEND_NAME.to_string(),
    )
}

/// Looks up an app's icon (on the icon thread).
fn icon_lookup() -> engine::IconLookup {
    Arc::new(crate::icons::lookup)
}

// ---------------------------------------------------------------- --list

/// `--list`: probes the serial ports and scans for Bluetooth, and prints what it found.
pub fn list_devices() -> ExitCode {
    let finder = SerialFinder::default();
    let ports = finder.candidate_ports();
    println!("USB:");
    if ports.is_empty() {
        println!("  no candidate serial ports");
    }
    for p in &ports {
        let found = finder.probe_port(p);
        println!("  {p}: {}", if found { "console" } else { "no answer" });
    }
    println!("Bluetooth (scanning 6 s):");
    let scan = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())
        .and_then(|rt| rt.block_on(ble::scan()));
    match scan {
        Ok(Some((address, name))) => println!("  {address} {name}"),
        Ok(None) => println!("  none found"),
        Err(e) => println!("  unavailable: {e}"),
    }
    ExitCode::SUCCESS
}

// ---------------------------------------------------------------- --apps

/// The `--apps` table: key, name and volume of every audio session.
pub fn apps_table(sessions: &[Session]) -> String {
    let mut text = format!("{:28} {:24} volume\n", "key", "name");
    for s in sessions {
        text.push_str(&format!(
            "{:28} {:24} {:3}%{}\n",
            s.key,
            s.name,
            crate::py::round(s.volume * 100.0),
            if s.muted { "  muted" } else { "" }
        ));
    }
    text
}

/// `--apps`: prints every audio session.
pub fn list_apps() -> ExitCode {
    let sessions = if fake_audio_wanted() {
        audio::demo_audio().sessions().map_err(|e| e.to_string())
    } else {
        audio::read_once()
    };
    match sessions {
        Ok(sessions) => {
            print!("{}", apps_table(&sessions));
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!(
                "fader-console: can't read the audio ({}): {e}",
                audio::BACKEND_NAME
            );
            ExitCode::FAILURE
        }
    }
}

// ---------------------------------------------------------------- running

/// The settings with `--usb` / `--ble` applied. Like the Python app, the choice stays in the
/// settings (it's saved with them the next time they're saved).
pub fn apply_link_flags(cfg: &mut Config, args: &Args) {
    if let Some(port) = &args.usb {
        cfg.transport = "usb".into();
        if let Some(port) = port.as_deref().filter(|p| !p.is_empty()) {
            cfg.serial_port = port.into();
        }
    } else if let Some(address) = &args.ble {
        cfg.transport = "ble".into();
        if let Some(address) = address.as_deref().filter(|a| !a.is_empty()) {
            cfg.ble_address = address.into();
        }
    }
}

/// Engine options for the real app (the events are filled in by whoever shows them).
fn options(cfg: Config, events: Arc<dyn Events>) -> Options {
    let (audio, audio_name) = audio_source();
    Options {
        config: cfg,
        audio,
        audio_name,
        connector: Arc::new(RealConnector::new()),
        events,
        icons: IconWorker::Thread(icon_lookup()),
        media: Some(crate::media::keys()),
        version: version::VERSION.into(),
        covers: Some(crate::covers::start()),
        updates: Some(Arc::new(crate::updater::GitHub::system())),
        autostart: crate::autostart::Autostart::system(),
    }
}

/// Runs the app.
pub fn run(args: &Args) -> ExitCode {
    // taken out so a copy this one starts (after an update) doesn't see it
    let restarted = std::env::var_os(RESTARTED_ENV).is_some_and(|v| !v.is_empty());
    if restarted {
        std::env::remove_var(RESTARTED_ENV);
    }
    let _log = logging::init(args.verbose, &config::config_dir());

    let wait = if restarted {
        Duration::from_secs(10)
    } else {
        Duration::ZERO
    };
    let Some(lock) = Instance::acquire(wait) else {
        // already running: open its window instead (unless this was the log-in start)
        if !args.background && !args.headless {
            instance::send_show();
        }
        log::info!("Fader Console is already running");
        return ExitCode::SUCCESS;
    };

    let mut cfg = Config::load();
    apply_link_flags(&mut cfg, args);
    log::info!(
        "Fader Console app {}, settings in {}",
        version::VERSION,
        config::config_path().display()
    );

    let rt = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("engine")
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            log::error!("can't start: {e}");
            return ExitCode::FAILURE;
        }
    };

    if !args.headless {
        if let Some(why) = crate::gui::unavailable() {
            log::warn!("no window or tray available ({why}), running in the background only");
        } else {
            let code = crate::gui::run(rt, cfg, lock, args.background, options);
            restart_if_updated();
            return code;
        }
    }
    let code = run_headless(rt, cfg, lock);
    restart_if_updated();
    code
}

/// An update was installed: starts the new version (this copy has let go of everything).
fn restart_if_updated() {
    if let Some(exe) = crate::updater::take_restart() {
        crate::updater::restart(&exe);
    }
}

/// The engine with no window or tray: until `--quit`, Ctrl+C or the engine stops.
fn run_headless(rt: tokio::runtime::Runtime, cfg: Config, mut lock: Instance) -> ExitCode {
    let (quit_tx, mut quit_rx) = tokio::sync::mpsc::unbounded_channel::<()>();
    let events = Arc::new(Headless(quit_tx));
    let (engine, task) = {
        let _enter = rt.enter();
        engine::start(options(cfg, events))
    };
    serve_instance(&mut lock, engine.clone(), |_| {});
    rt.block_on(async {
        tokio::select! {
            _ = quit_rx.recv() => {}
            _ = tokio::signal::ctrl_c() => engine.send(Command::Quit),
        }
        let _ = tokio::time::timeout(Duration::from_secs(5), task).await;
    });
    rt.shutdown_timeout(Duration::from_secs(1));
    // last: `--quit` waits for the lock to go
    lock.release();
    ExitCode::SUCCESS
}

/// Listens for `show` / `quit` from other starts of the app.
pub fn serve_instance(
    lock: &mut Instance,
    engine: EngineHandle,
    on_show: impl Fn(()) + Send + 'static,
) {
    lock.serve(move |m| match m {
        Message::Quit => engine.send(Command::Quit),
        Message::Show => on_show(()),
    });
}

struct Headless(tokio::sync::mpsc::UnboundedSender<()>);

impl Events for Headless {
    fn state(&self, _snapshot: &crate::controller::Snapshot) {}
    fn screens(&self, _screens: &engine::Screens) {}
    fn quit(&self) {
        let _ = self.0.send(());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apps_table_like_the_python_app() {
        let mut muted = Session::new("discord.exe", "Discord", 0.305, true);
        muted.muted = true;
        let text = apps_table(&[Session::new("master", "Master", 0.5, false), muted]);
        // f"{'key':28} {'name':24} volume" and f"{key:28} {name:24} {round(v*100):3d}%"
        assert_eq!(
            text,
            "key                          name                     volume\n\
             master                       Master                    50%\n\
             discord.exe                  Discord                   30%  muted\n"
        );
    }

    #[test]
    fn usb_and_ble_flags_choose_the_link() {
        let parse = |a: &[&str]| {
            Args::parse_from_os(std::iter::once("x").chain(a.iter().copied())).unwrap()
        };
        let mut cfg = Config {
            serial_port: "COM3".into(),
            ble_address: "AA".into(),
            ..Config::default()
        };
        apply_link_flags(&mut cfg, &parse(&[]));
        assert_eq!(cfg.transport, "auto");
        apply_link_flags(&mut cfg, &parse(&["--usb"]));
        assert_eq!(
            (cfg.transport.as_str(), cfg.serial_port.as_str()),
            ("usb", "COM3")
        );
        apply_link_flags(&mut cfg, &parse(&["--usb", "/dev/ttyACM1"]));
        assert_eq!(cfg.serial_port, "/dev/ttyACM1");
        apply_link_flags(&mut cfg, &parse(&["--ble"]));
        assert_eq!(
            (cfg.transport.as_str(), cfg.ble_address.as_str()),
            ("ble", "AA")
        );
        apply_link_flags(&mut cfg, &parse(&["--ble", "BB"]));
        assert_eq!(cfg.ble_address, "BB");
    }
}
