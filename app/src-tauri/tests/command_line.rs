//! Runs the real binary the way CI's smoke test and the self-updater do: no window, no display.

use std::process::Command;

use fader_console::version::VERSION;

fn app() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_fader-console"));
    cmd.env_remove("DISPLAY").env_remove("WAYLAND_DISPLAY");
    cmd
}

#[test]
fn version_prints_the_version_alone() {
    let out = app().arg("--version").output().unwrap();
    assert!(out.status.success());
    assert_eq!(String::from_utf8(out.stdout).unwrap().trim_end(), VERSION);
}

#[test]
fn diagnose_prints_and_writes_the_report() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("diag.txt");
    let out = app()
        .arg("--diagnose")
        .arg(&file)
        .env("XDG_CONFIG_HOME", dir.path())
        .env("APPDATA", dir.path())
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let printed = String::from_utf8(out.stdout).unwrap();
    let written = std::fs::read_to_string(&file).unwrap();
    assert_eq!(printed, written);

    let mut lines = written.lines();
    assert_eq!(lines.next().unwrap(), format!("fader-console {VERSION}"));
    assert!(lines.next().unwrap().starts_with("build: "));
    let settings = dir.path().join(if cfg!(windows) {
        "FaderConsole"
    } else {
        "fader-console"
    });
    assert_eq!(
        lines.next().unwrap(),
        format!("settings: {}", settings.join("config.json").display())
    );
    // what CI checks: a build that works here reports nothing as FAILED
    assert!(!written.contains("FAILED"), "{written}");
    // and the settings folder isn't created just by looking
    assert!(!settings.exists());
}

#[test]
fn diagnose_without_a_file_only_prints() {
    let out = app().arg("--diagnose").output().unwrap();
    assert!(out.status.success());
    let printed = String::from_utf8(out.stdout).unwrap();
    assert_eq!(
        printed.lines().next().unwrap(),
        format!("fader-console {VERSION}")
    );
}

#[test]
fn bad_flags_are_refused_with_usage() {
    let out = app().arg("--usb").arg("--ble").output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8(out.stderr).unwrap().contains("--ble"));
}

#[test]
fn flags_not_built_yet_say_so() {
    for flag in ["--list", "--apps", "--quit", "--no-tray"] {
        let out = app().arg(flag).output().unwrap();
        assert_eq!(out.status.code(), Some(1), "{flag}");
        assert!(
            String::from_utf8(out.stderr)
                .unwrap()
                .contains("not implemented yet"),
            "{flag}"
        );
    }
}
