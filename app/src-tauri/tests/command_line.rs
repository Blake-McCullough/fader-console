//! Runs the real binary the way CI's smoke test and the self-updater do: no window, no display.

use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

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

/// A single-instance lock of the test's own, so it never meets a copy of the app that's running.
fn instance_name() -> String {
    if cfg!(windows) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port().to_string()
    } else {
        static N: AtomicU32 = AtomicU32::new(0);
        format!(
            "fader-console-cli-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        )
    }
}

/// The app with its own settings folder and lock.
fn isolated(dir: &Path, instance: &str) -> Command {
    let mut cmd = app();
    cmd.env("XDG_CONFIG_HOME", dir)
        .env("APPDATA", dir)
        .env("FADER_CONSOLE_INSTANCE", instance)
        .env_remove("FADER_CONSOLE_FAKE_AUDIO")
        .env_remove("FADER_CONSOLE_RESTARTED")
        // never GitHub: nothing answers here
        .env("FADER_CONSOLE_UPDATE_API", "http://127.0.0.1:9/latest");
    cmd
}

fn settings_dir(dir: &Path) -> std::path::PathBuf {
    dir.join(if cfg!(windows) {
        "FaderConsole"
    } else {
        "fader-console"
    })
}

/// Waits for a child to end, up to `secs`.
fn wait(child: &mut Child, secs: u64) -> Option<std::process::ExitStatus> {
    let end = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < end {
        if let Some(status) = child.try_wait().unwrap() {
            return Some(status);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    None
}

#[test]
fn quit_with_nothing_running_fails() {
    let dir = tempfile::tempdir().unwrap();
    let out = isolated(dir.path(), &instance_name())
        .arg("--quit")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
}

#[test]
fn apps_lists_the_audio_sessions() {
    let dir = tempfile::tempdir().unwrap();
    let out = isolated(dir.path(), &instance_name())
        .arg("--apps")
        .output()
        .unwrap();
    // the system's audio: a table, or (no sound server / output device here) why not
    if out.status.success() {
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(text.starts_with("key "), "{text}");
    } else {
        assert_eq!(out.status.code(), Some(1));
        let err = String::from_utf8(out.stderr).unwrap();
        assert!(err.contains("can't read the audio"), "{err}");
    }

    let out = isolated(dir.path(), &instance_name())
        .arg("--apps")
        .env("FADER_CONSOLE_FAKE_AUDIO", "1")
        .output()
        .unwrap();
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    let mut lines = text.lines();
    assert_eq!(
        lines.next().unwrap(),
        "key                          name                     volume"
    );
    assert_eq!(
        lines.next().unwrap(),
        "master                       Master                    50%"
    );
}

#[test]
fn list_probes_usb_and_bluetooth() {
    let dir = tempfile::tempdir().unwrap();
    let out = isolated(dir.path(), &instance_name())
        .arg("--list")
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.starts_with("USB:\n  "), "{text}");
    let ble = text.find("\nBluetooth (scanning 6 s):\n  ").expect(&text);
    let last = &text[ble..];
    assert!(
        last.contains("none found") || last.contains("unavailable: ") || last.contains(':'),
        "{text}"
    );
}

#[test]
fn only_one_copy_runs_and_quit_stops_it() {
    let dir = tempfile::tempdir().unwrap();
    let name = instance_name();
    let mut first = isolated(dir.path(), &name)
        .args(["--no-tray", "--usb", "NO-SUCH-PORT"])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // wait until it holds the lock
    let settings = settings_dir(dir.path()).join("config.json");
    let end = Instant::now() + Duration::from_secs(20);
    while !settings.exists() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(Duration::from_millis(300));

    for flags in [&["--background"][..], &["--no-tray"][..]] {
        let second = isolated(dir.path(), &name).args(flags).output().unwrap();
        assert!(second.status.success(), "{flags:?}: {second:?}");
        assert!(String::from_utf8(second.stderr)
            .unwrap()
            .contains("Fader Console is already running"));
    }
    assert!(
        first.try_wait().unwrap().is_none(),
        "the first copy runs on"
    );

    let quit = isolated(dir.path(), &name).arg("--quit").output().unwrap();
    assert_eq!(quit.status.code(), Some(0));
    let status = wait(&mut first, 10).expect("--quit stops the running copy");
    assert!(status.success());
    let mut log = String::new();
    first
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut log)
        .unwrap();
    assert!(log.contains("No console found over USB"), "{log}");
    assert!(log.contains("asked to quit"), "{log}");
    // and the log file is beside them
    let logged =
        std::fs::read_to_string(settings_dir(dir.path()).join("fader-console.log")).unwrap();
    assert!(logged.contains("asked to quit"), "{logged}");
}

/// The whole app, headless, against a pretend console on a pseudo-terminal.
#[cfg(target_os = "linux")]
#[test]
fn headless_app_talks_to_a_console_on_a_serial_port() {
    use fader_console::transport::pty::PtyConsole;

    let console = PtyConsole::start("0.3.0").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let name = instance_name();
    let mut app = isolated(dir.path(), &name)
        .args(["--no-tray", "-v", "--usb", &console.path])
        .env("FADER_CONSOLE_FAKE_AUDIO", "1")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let t = Duration::from_secs(20);
    assert_eq!(
        console.wait_for(t, |l| l.starts_with("HELLO")).unwrap(),
        "HELLO FaderConsoleApp probe"
    );
    assert_eq!(
        console.wait_for(t, |l| l.starts_with("HELLO")).unwrap(),
        format!("HELLO FaderConsoleApp {VERSION}")
    );
    assert_eq!(console.recv_timeout(t).unwrap(), "PAGE Main|");
    console
        .wait_for(t, |l| l == "CH 1 - 80 0 Spotify")
        .expect("the faders are sent");
    console
        .wait_for(t, |l| l == "GETSET")
        .expect("settings asked for");
    console.wait_for(t, |l| l == "PING").expect("kept alive");

    // the console moves a fader: the app takes it and doesn't push it back
    console.send("FADER 2 55").unwrap();
    console.send("BTN 1 1").unwrap();
    console
        .wait_for(t, |l| l == "MUTE 1 1")
        .expect("button 1 mutes fader 1");

    let quit = isolated(dir.path(), &name).arg("--quit").output().unwrap();
    assert!(quit.status.success());
    let status = wait(&mut app, 10).expect("quits");
    assert!(status.success());
    let mut log = String::new();
    app.stderr.take().unwrap().read_to_string(&mut log).unwrap();
    assert!(
        log.contains(&format!(
            "Connected over USB ({}) · firmware 0.3.0",
            console.path
        )),
        "{log}"
    );
    assert!(
        log.contains("< FADER 2 55"),
        "verbose logs every message: {log}"
    );
}

/// The running app asks `FADER_CONSOLE_UPDATE_API` (not GitHub) for the latest release, 10 s
/// after it starts, the way the Python app does.
#[test]
fn update_check_asks_the_address_in_the_environment_10_s_after_start() {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let api = format!(
        "http://{}/repos/x/releases/latest",
        listener.local_addr().unwrap()
    );
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut head = Vec::new();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                head.push(line.trim_end().to_string());
            }
            // no release yet
            let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n");
            let _ = tx.send((Instant::now(), head));
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let name = instance_name();
    let started = Instant::now();
    let mut app = isolated(dir.path(), &name)
        .args(["--no-tray", "--usb", "NO-SUCH-PORT"])
        .env("FADER_CONSOLE_UPDATE_API", &api)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let got = rx.recv_timeout(Duration::from_secs(30));
    let quit = isolated(dir.path(), &name).arg("--quit").output().unwrap();
    assert_eq!(quit.status.code(), Some(0));
    assert!(wait(&mut app, 10).is_some_and(|s| s.success()));
    let (when, head) = got.expect("the app asked for the latest release");
    assert_eq!(head[0], "GET /repos/x/releases/latest HTTP/1.1");
    let header = |name: &str| {
        head.iter()
            .find_map(|l| {
                l.split_once(':')
                    .filter(|(k, _)| k.eq_ignore_ascii_case(name))
                    .map(|(_, v)| v.trim().to_string())
            })
            .unwrap_or_default()
    };
    assert_eq!(header("user-agent"), format!("fader-console/{VERSION}"));
    assert_eq!(header("accept"), "application/vnd.github+json");
    let after = when.duration_since(started);
    assert!(
        after >= Duration::from_millis(9500) && after < Duration::from_secs(25),
        "{after:?}"
    );
}
