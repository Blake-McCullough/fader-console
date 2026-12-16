//! The command line: every flag the Python app has, with the same meaning.

use std::ffi::OsString;
use std::path::PathBuf;

use clap::Parser;

#[derive(Parser, Debug, Default, PartialEq, Eq)]
#[command(
    name = "fader-console",
    about = "Fader Console PC app",
    disable_version_flag = true
)]
pub struct Args {
    /// print the version and exit
    #[arg(long)]
    pub version: bool,

    /// start in the tray without opening the window
    #[arg(long)]
    pub background: bool,

    /// no window or tray icon: run in the terminal
    #[arg(long = "no-tray", visible_alias = "headless")]
    pub headless: bool,

    /// use USB only (optionally this port)
    #[arg(long, value_name = "PORT", num_args = 0..=1, conflicts_with = "ble")]
    pub usb: Option<Option<String>>,

    /// use Bluetooth only
    #[arg(long, value_name = "ADDRESS", num_args = 0..=1)]
    pub ble: Option<Option<String>>,

    /// look for consoles and exit
    #[arg(long)]
    pub list: bool,

    /// list audio apps and their keys
    #[arg(long)]
    pub apps: bool,

    /// check this install and exit
    // (an OsString rather than a PathBuf so an empty name is allowed, as in the Python app)
    #[arg(long, value_name = "FILE", num_args = 0..=1)]
    pub diagnose: Option<Option<OsString>>,

    /// close the running copy of the app
    #[arg(long)]
    pub quit: bool,

    /// log every message
    #[arg(short, long)]
    pub verbose: bool,
}

/// What one start of the program does, in the order the Python app checks the flags.
#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    /// Print the version alone and exit.
    Version,
    /// Ask the running copy to quit.
    Quit,
    /// Print the report (and write it to the file, if given) and exit.
    Diagnose(Option<PathBuf>),
    /// Probe for consoles, print them and exit.
    List,
    /// Print every audio session and exit.
    Apps,
    /// Run the app.
    Run,
}

impl Args {
    pub fn parse_from_os<I, T>(args: I) -> Result<Self, clap::Error>
    where
        I: IntoIterator<Item = T>,
        T: Into<OsString> + Clone,
    {
        Self::try_parse_from(args)
    }

    pub fn action(&self) -> Action {
        if self.version {
            Action::Version
        } else if self.quit {
            Action::Quit
        } else if let Some(file) = &self.diagnose {
            Action::Diagnose(file.clone().filter(|f| !f.is_empty()).map(PathBuf::from))
        } else if self.list {
            Action::List
        } else if self.apps {
            Action::Apps
        } else {
            Action::Run
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Args {
        Args::parse_from_os(std::iter::once("fader-console").chain(args.iter().copied()))
            .unwrap_or_else(|e| panic!("{args:?}: {e}"))
    }

    fn fails(args: &[&str]) -> bool {
        Args::parse_from_os(std::iter::once("fader-console").chain(args.iter().copied())).is_err()
    }

    #[test]
    fn no_flags_runs_the_app() {
        assert_eq!(parse(&[]), Args::default());
        assert_eq!(parse(&[]).action(), Action::Run);
    }

    #[test]
    fn version_wins_over_everything() {
        assert_eq!(parse(&["--version"]).action(), Action::Version);
        assert_eq!(
            parse(&["--quit", "--version", "--diagnose"]).action(),
            Action::Version
        );
    }

    #[test]
    fn diagnose_with_and_without_a_file() {
        assert_eq!(parse(&["--diagnose"]).action(), Action::Diagnose(None));
        assert_eq!(
            parse(&["--diagnose", "diag.txt"]).action(),
            Action::Diagnose(Some(PathBuf::from("diag.txt")))
        );
        assert_eq!(parse(&["--diagnose", ""]).action(), Action::Diagnose(None));
        // a flag after it is not taken as the file
        let args = parse(&["--diagnose", "-v"]);
        assert_eq!(args.action(), Action::Diagnose(None));
        assert!(args.verbose);
    }

    #[test]
    fn quit_comes_before_diagnose_list_and_apps() {
        assert_eq!(parse(&["--diagnose", "--quit"]).action(), Action::Quit);
        assert_eq!(parse(&["--list", "--apps"]).action(), Action::List);
        assert_eq!(parse(&["--apps"]).action(), Action::Apps);
    }

    #[test]
    fn usb_and_ble_take_an_optional_value() {
        assert_eq!(parse(&["--usb"]).usb, Some(None));
        assert_eq!(parse(&["--usb", "COM3"]).usb, Some(Some("COM3".into())));
        assert_eq!(
            parse(&["--usb=/dev/ttyACM0"]).usb,
            Some(Some("/dev/ttyACM0".into()))
        );
        assert_eq!(parse(&["--ble"]).ble, Some(None));
        assert_eq!(
            parse(&["--ble", "AA:BB:CC:DD:EE:FF"]).ble,
            Some(Some("AA:BB:CC:DD:EE:FF".into()))
        );
        assert_eq!(parse(&["--usb", "--background"]).usb, Some(None));
        assert_eq!(parse(&["--usb"]).action(), Action::Run);
    }

    #[test]
    fn usb_and_ble_cannot_be_used_together() {
        assert!(fails(&["--usb", "--ble"]));
    }

    #[test]
    fn headless_is_another_name_for_no_tray() {
        assert!(parse(&["--no-tray"]).headless);
        assert!(parse(&["--headless"]).headless);
    }

    #[test]
    fn short_and_long_verbose() {
        assert!(parse(&["-v"]).verbose);
        assert!(parse(&["--verbose"]).verbose);
        assert!(parse(&["--background"]).background);
    }

    #[test]
    fn unknown_flags_are_refused() {
        assert!(fails(&["--nope"]));
        assert!(fails(&["-V"]));
    }
}
