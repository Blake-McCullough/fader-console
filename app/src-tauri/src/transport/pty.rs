//! A pretend console on a Linux pseudo-terminal, for trying the app without the hardware:
//! the app opens the pty's other end as its serial port (`--usb /dev/pts/N`).
//!
//! It answers `HELLO` like a console (so the probe finds it), `PING` with `PONG`, `GETSET` with
//! a few settings and `GETAREAS` with an empty list, and reports every line the app sends.
//! Used by `cargo run --example fake_console` and the command-line tests.

use std::ffi::CStr;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{FromRawFd, OwnedFd};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::serial::LineBuffer;

pub struct PtyConsole {
    /// The serial port to give the app, e.g. `/dev/pts/7`.
    pub path: String,
    writer: Arc<Mutex<File>>,
    lines: Mutex<mpsc::Receiver<String>>,
}

impl PtyConsole {
    /// Opens a pty and starts answering on it as a console with this firmware version.
    pub fn start(firmware: &str) -> io::Result<PtyConsole> {
        // SAFETY: plain libc calls; the name is copied out before anything else touches it
        let (master, path) = unsafe {
            let fd = libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY);
            if fd < 0 {
                return Err(io::Error::last_os_error());
            }
            let master = OwnedFd::from_raw_fd(fd);
            if libc::grantpt(fd) != 0 || libc::unlockpt(fd) != 0 {
                return Err(io::Error::last_os_error());
            }
            let mut name = [0 as libc::c_char; 128];
            if libc::ptsname_r(fd, name.as_mut_ptr(), name.len()) != 0 {
                return Err(io::Error::last_os_error());
            }
            let path = CStr::from_ptr(name.as_ptr()).to_string_lossy().into_owned();
            (master, path)
        };
        let mut reader = File::from(master);
        let writer = Arc::new(Mutex::new(reader.try_clone()?));
        let (tx, lines) = mpsc::channel();
        let answer = writer.clone();
        let firmware = firmware.to_string();
        std::thread::Builder::new()
            .name("fake-console".into())
            .spawn(move || {
                let mut buf = [0u8; 4096];
                let mut lb = LineBuffer::new();
                loop {
                    let n = match reader.read(&mut buf) {
                        Ok(0) => 0,
                        Ok(n) => n,
                        // EIO: nobody has the other end open right now
                        Err(e) if e.raw_os_error() == Some(libc::EIO) => 0,
                        Err(_) => return,
                    };
                    if n == 0 {
                        std::thread::sleep(Duration::from_millis(20));
                        continue;
                    }
                    for line in lb.push(&buf[..n]) {
                        let reply = replies(&line, &firmware);
                        if !reply.is_empty() {
                            let mut w = answer.lock().unwrap();
                            let _ = w.write_all(reply.as_bytes());
                        }
                        if tx.send(line).is_err() {
                            return;
                        }
                    }
                }
            })?;
        Ok(PtyConsole {
            path,
            writer,
            lines: Mutex::new(lines),
        })
    }

    /// The next line the app sent.
    pub fn recv_timeout(&self, timeout: Duration) -> Option<String> {
        self.lines.lock().unwrap().recv_timeout(timeout).ok()
    }

    /// Waits for a line the app sends that `want` accepts; returns it.
    pub fn wait_for(&self, timeout: Duration, want: impl Fn(&str) -> bool) -> Option<String> {
        let end = std::time::Instant::now() + timeout;
        while let Some(left) = end.checked_duration_since(std::time::Instant::now()) {
            let line = self.recv_timeout(left)?;
            if want(&line) {
                return Some(line);
            }
        }
        None
    }

    /// The console says something.
    pub fn send(&self, line: &str) -> io::Result<()> {
        self.writer
            .lock()
            .unwrap()
            .write_all(format!("{line}\n").as_bytes())
    }
}

/// What the pretend console answers to a line from the app.
fn replies(line: &str, firmware: &str) -> String {
    let word = line.split_whitespace().next().unwrap_or("");
    match word {
        "HELLO" => format!("HELLO FaderConsole {firmware} 4\nMODE pc\n"),
        "PING" => "PONG\n".into(),
        "GETSET" => "SET backlight 200\nSET encSteps 4\nSET bluetooth 1\nINFO wifi -\n\
                     INFO ha off\nINFO main 240x320\nSETEND\n"
            .into(),
        "GETAREAS" => "AREAEND\n".into(),
        _ => String::new(),
    }
}
