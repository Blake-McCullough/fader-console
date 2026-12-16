//! Fader Console PC app: per-app volume on the console's motorised faders.

pub mod app;
pub mod audio;
pub mod autostart;
pub mod cli;
pub mod config;
pub mod controller;
pub mod covers;
pub mod diagnose;
pub mod engine;
pub mod flyout;
pub mod gui;
pub mod icons;
pub mod instance;
pub mod layout;
pub mod logging;
pub mod media;
pub mod protocol;
pub mod py;
pub mod transport;
pub mod tray;
pub mod updater;
pub mod version;
#[cfg(windows)]
mod win_console;

use std::process::ExitCode;

use cli::{Action, Args};

/// The whole program: reads the command line and does what it asks.
pub fn main() -> ExitCode {
    // Started by the Python app's updater (its last release installing this one): its unpacked
    // libraries are still in LD_LIBRARY_PATH. Start again without them.
    updater::leave_pyinstaller_env();
    let argv: Vec<std::ffi::OsString> = std::env::args_os().collect();
    // The Windows release build is a windowed program with nowhere to print; borrow the
    // terminal it was started from, if any, so --version, --help and errors show up there.
    #[cfg(windows)]
    if argv.len() > 1 {
        win_console::attach_parent_console();
    }

    let args = match Args::parse_from_os(&argv) {
        Ok(args) => args,
        Err(e) => {
            let _ = e.print();
            return ExitCode::from(e.exit_code().clamp(0, 255) as u8);
        }
    };

    let action = args.action();
    // The AppImage starts the app inside its own (read-only) folder, `$APPDIR/usr`. The window
    // needs it there (the bundled WebKit finds its helper programs from it), but the one-shot
    // actions go back to the folder they were started from, so relative paths
    // (`--diagnose diag.txt`) mean what they say.
    #[cfg(target_os = "linux")]
    if !matches!(action, Action::Run) {
        if let Some(owd) = updater::callers_folder() {
            let _ = std::env::set_current_dir(owd);
        }
    }

    match action {
        Action::Version => {
            println!("{}", version::VERSION);
            ExitCode::SUCCESS
        }
        Action::Diagnose(file) => match diagnose::run(file.clone()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                let file = file.unwrap_or_default();
                eprintln!("fader-console: can't write {}: {e}", file.display());
                ExitCode::FAILURE
            }
        },
        Action::Quit => {
            if instance::send_quit() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Action::List => {
            let _log = logging::init(args.verbose, &config::config_dir());
            app::list_devices()
        }
        Action::Apps => {
            let _log = logging::init(args.verbose, &config::config_dir());
            app::list_apps()
        }
        Action::Run => app::run(&args),
    }
}
