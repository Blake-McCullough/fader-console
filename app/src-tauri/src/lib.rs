//! Fader Console PC app: per-app volume on the console's motorised faders.

pub mod audio;
pub mod cli;
pub mod config;
pub mod controller;
pub mod diagnose;
pub mod engine;
pub mod icons;
pub mod instance;
pub mod layout;
pub mod logging;
pub mod protocol;
pub mod py;
pub mod transport;
pub mod version;
#[cfg(windows)]
mod win_console;

use std::process::ExitCode;

use cli::{Action, Args};

/// The whole program: reads the command line and does what it asks.
pub fn main() -> ExitCode {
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

    match args.action() {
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
        Action::Quit => not_yet("--quit"),
        Action::List => not_yet("--list"),
        Action::Apps => not_yet("--apps"),
        Action::Run if args.headless => not_yet("--no-tray"),
        Action::Run if args.background => not_yet("--background"),
        Action::Run => run_gui(),
    }
}

fn not_yet(flag: &str) -> ExitCode {
    eprintln!("fader-console: {flag} is not implemented yet");
    ExitCode::FAILURE
}

/// The app's version for the window (x.y.z, or x.y.z-dev+sha).
#[tauri::command]
fn app_version() -> &'static str {
    version::VERSION
}

fn run_gui() -> ExitCode {
    #[cfg(target_os = "linux")]
    if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
        eprintln!("fader-console: no display to open the window on");
        return ExitCode::FAILURE;
    }
    let result = tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![app_version])
        .run(tauri::generate_context!());
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("fader-console: {e}");
            ExitCode::FAILURE
        }
    }
}
