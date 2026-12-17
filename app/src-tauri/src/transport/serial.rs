//! The console over USB: the ESP32-S3's own USB port, or a USB-serial chip on the board.
//!
//! Finding it: list the serial ports, keep the ones with a USB vendor id the console can have
//! (the ESP32-S3's own port first), and probe each: open at 921600 baud with DTR and RTS low,
//! clear the input, say `HELLO FaderConsoleApp probe` and wait up to 2 s for a line starting
//! `HELLO FaderConsole`. A USB-serial port that fails that 3 times is left alone until it's
//! unplugged, so another board on it isn't reset over and over.
//!
//! The link itself runs on two threads: one reads (100 ms timeouts, so it notices a close), one
//! writes.

use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::sync::{mpsc, oneshot};

use super::{Link, LinkKind};
use crate::{protocol, py};

/// The ESP32-S3's own USB port.
pub const ESPRESSIF_VID: u16 = 0x303A;
/// USB-serial chips: WCH (CH343/CH340), Silicon Labs, FTDI.
pub const USB_UART_VIDS: [u16; 3] = [0x1A86, 0x10C4, 0x0403];
pub const BAUD: u32 = 921_600;
/// Probes a USB-serial port may fail before it's left alone until unplugged.
pub const MAX_MISSES: u32 = 3;
/// How long a probe waits for the console's `HELLO`.
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(2);
/// Read timeout: how quickly the reader notices the link was closed.
const READ_TIMEOUT: Duration = Duration::from_millis(100);
/// A write that makes no progress for this long fails (like the Python app's write_timeout).
const WRITE_TIMEOUT: Duration = Duration::from_secs(2);
/// Big lines (a song cover is ~21 KB) go in pieces this size with [`PACE_GAP`] between them, ~340
/// KB/s: the console's USB port drops what doesn't fit in its buffer while it's busy drawing.
const PACE_CHUNK: usize = 2048;
const PACE_GAP: Duration = Duration::from_millis(6);
/// A "line" longer than this without a newline is garbage, not the console: it's dropped.
/// (The console's longest lines, `SCR` frames of the 3.5" main screen, stay well below it.)
pub const MAX_LINE: usize = 1 << 20;

/// One serial port as the system lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortInfo {
    /// "COM5", "/dev/ttyACM0"
    pub name: String,
    /// USB vendor id; None for ports that aren't USB.
    pub vid: Option<u16>,
    /// What identifies the hardware behind it (USB ids and serial number), like pyserial's hwid.
    pub hwid: String,
}

impl PortInfo {
    /// Key for counting failed probes: the port and the hardware on it.
    fn tag(&self) -> String {
        format!("{}|{}", self.name, self.hwid)
    }
}

/// An open serial port.
pub trait Port: Send {
    /// Reads what's there; `Ok(0)` or a `TimedOut` error when nothing came in time.
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize>;
    fn write(&mut self, data: &[u8]) -> io::Result<usize>;
    /// Throws away whatever came in but wasn't read yet.
    fn clear_input(&mut self) -> io::Result<()>;
    /// A second handle to the same port (one thread reads, the other writes).
    fn try_clone(&self) -> io::Result<Box<dyn Port>>;
}

/// The system's serial ports.
pub trait Ports: Send + Sync {
    fn list(&self) -> Vec<PortInfo>;
    /// Opens a port at 921600 baud with DTR and RTS low.
    fn open(&self, name: &str) -> io::Result<Box<dyn Port>>;
}

// ---------------------------------------------------------------- the real ports

/// Serial ports through the `serialport` crate.
pub struct SystemPorts;

impl Ports for SystemPorts {
    fn list(&self) -> Vec<PortInfo> {
        // serialport reads /sys/class/tty on Linux and panics if it isn't there
        #[cfg(target_os = "linux")]
        if !std::path::Path::new("/sys/class/tty").is_dir() {
            return vec![];
        }
        let ports = match std::panic::catch_unwind(serialport::available_ports) {
            Ok(Ok(ports)) => ports,
            Ok(Err(e)) => {
                log::debug!("listing serial ports failed: {e}");
                return vec![];
            }
            Err(_) => {
                log::debug!("listing serial ports crashed");
                return vec![];
            }
        };
        ports.into_iter().map(port_info).collect()
    }

    fn open(&self, name: &str) -> io::Result<Box<dyn Port>> {
        // DTR/RTS low: on the USB-serial port they're wired to reset / boot mode
        let mut port = serialport::new(name, BAUD)
            .timeout(READ_TIMEOUT)
            .dtr_on_open(false)
            .flow_control(serialport::FlowControl::None)
            .open()
            .map_err(io::Error::from)?;
        // best effort: not every port has these lines (a pty doesn't)
        let _ = port.write_data_terminal_ready(false);
        let _ = port.write_request_to_send(false);
        Ok(Box::new(SystemPort(port)))
    }
}

fn port_info(info: serialport::SerialPortInfo) -> PortInfo {
    match info.port_type {
        serialport::SerialPortType::UsbPort(usb) => PortInfo {
            hwid: format!(
                "USB VID:PID={:04X}:{:04X} SER={}",
                usb.vid,
                usb.pid,
                usb.serial_number.unwrap_or_default()
            ),
            vid: Some(usb.vid),
            name: info.port_name,
        },
        other => PortInfo {
            hwid: format!("{other:?}"),
            vid: None,
            name: info.port_name,
        },
    }
}

struct SystemPort(Box<dyn serialport::SerialPort>);

impl Port for SystemPort {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        io::Read::read(&mut self.0, buf)
    }

    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        io::Write::write(&mut self.0, data)
    }

    fn clear_input(&mut self) -> io::Result<()> {
        self.0
            .clear(serialport::ClearBuffer::Input)
            .map_err(io::Error::from)
    }

    fn try_clone(&self) -> io::Result<Box<dyn Port>> {
        Ok(Box::new(SystemPort(
            self.0.try_clone().map_err(io::Error::from)?,
        )))
    }
}

// ---------------------------------------------------------------- lines

/// Cuts bytes from the console into lines: split at `\n`, UTF-8 (bad bytes replaced), surrounding
/// whitespace stripped, empty lines dropped. Copes with lines of any length up to [`MAX_LINE`]
/// (`ICON` and `SCR` lines are many kilobytes).
#[derive(Debug, Default)]
pub struct LineBuffer {
    buf: Vec<u8>,
}

impl LineBuffer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds what came in; returns the lines it completed.
    pub fn push(&mut self, data: &[u8]) -> Vec<String> {
        let mut lines = Vec::new();
        let mut rest = data;
        while let Some(i) = rest.iter().position(|&b| b == b'\n') {
            self.buf.extend_from_slice(&rest[..i]);
            rest = &rest[i + 1..];
            let line = std::mem::take(&mut self.buf);
            let text = String::from_utf8_lossy(&line);
            let text = text.trim_matches(py::is_space);
            if !text.is_empty() {
                lines.push(text.to_string());
            }
        }
        self.buf.extend_from_slice(rest);
        if self.buf.len() > MAX_LINE {
            log::warn!("dropped {} bytes with no end of line", self.buf.len());
            self.buf.clear();
        }
        lines
    }
}

/// Writes all of `data`, waiting while the port is busy, failing after [`WRITE_TIMEOUT`] without
/// progress.
fn write_all(port: &mut dyn Port, mut data: &[u8]) -> io::Result<()> {
    let mut last_progress = Instant::now();
    while !data.is_empty() {
        match port.write(data) {
            Ok(0) => {}
            Ok(n) => {
                data = &data[n..];
                last_progress = Instant::now();
                continue;
            }
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::TimedOut
                        | io::ErrorKind::Interrupted
                        | io::ErrorKind::WouldBlock
                ) => {}
            Err(e) => return Err(e),
        }
        if last_progress.elapsed() >= WRITE_TIMEOUT {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "write timed out"));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}

/// [`write_all`] in pieces of [`PACE_CHUNK`] with [`PACE_GAP`] between them.
fn write_paced(port: &mut dyn Port, data: &[u8]) -> io::Result<()> {
    let mut chunks = data.chunks(PACE_CHUNK).peekable();
    while let Some(chunk) = chunks.next() {
        write_all(port, chunk)?;
        if chunks.peek().is_some() {
            std::thread::sleep(PACE_GAP);
        }
    }
    Ok(())
}

fn timed_out(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::TimedOut | io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
    )
}

// ---------------------------------------------------------------- finding the console

/// Which ports could be the console, the ESP32-S3's own USB port first, then USB-serial chips
/// (in the system's order) that haven't failed [`MAX_MISSES`] probes. Forgets the misses of
/// ports that are gone (unplugged).
pub fn candidates(ports: &[PortInfo], misses: &mut HashMap<String, u32>) -> Vec<String> {
    let mut native = Vec::new();
    let mut uart = Vec::new();
    for p in ports {
        match p.vid {
            Some(ESPRESSIF_VID) => native.push(p.name.clone()),
            Some(vid)
                if USB_UART_VIDS.contains(&vid)
                    && misses.get(&p.tag()).copied().unwrap_or(0) < MAX_MISSES =>
            {
                uart.push(p.name.clone())
            }
            _ => {}
        }
    }
    let present: std::collections::HashSet<String> = ports.iter().map(PortInfo::tag).collect();
    misses.retain(|tag, _| present.contains(tag));
    native.extend(uart);
    native
}

/// Counts a failed probe of `port` (not for the ESP32-S3's own port, which a probe can't reset).
pub fn note_miss(ports: &[PortInfo], misses: &mut HashMap<String, u32>, port: &str) {
    for p in ports {
        if p.name == port && p.vid != Some(ESPRESSIF_VID) {
            *misses.entry(p.tag()).or_insert(0) += 1;
        }
    }
}

/// Says HELLO on an open port and waits up to `timeout` for the console to answer.
pub fn probe(port: &mut dyn Port, timeout: Duration) -> io::Result<bool> {
    port.clear_input()?;
    write_all(port, format!("{}\n", protocol::hello("probe")).as_bytes())?;
    let end = Instant::now() + timeout;
    let mut buf = [0u8; 256];
    let mut pending: Vec<u8> = Vec::new();
    while Instant::now() < end {
        let n = match port.read(&mut buf) {
            Ok(n) => n,
            Err(e) if timed_out(&e) => 0,
            Err(e) => return Err(e),
        };
        pending.extend_from_slice(&buf[..n]);
        while let Some(i) = pending.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = pending.drain(..=i).collect();
            let text = String::from_utf8_lossy(&line[..i]);
            if text
                .trim_matches(py::is_space)
                .starts_with("HELLO FaderConsole")
            {
                return Ok(true);
            }
        }
        if pending.len() > MAX_LINE {
            pending.clear();
        }
    }
    Ok(false)
}

/// Finds the console on the serial ports and opens links to it. Remembers failed probes.
pub struct SerialFinder {
    ports: Box<dyn Ports>,
    misses: Mutex<HashMap<String, u32>>,
    pub probe_timeout: Duration,
}

impl Default for SerialFinder {
    fn default() -> Self {
        SerialFinder::with_ports(Box::new(SystemPorts))
    }
}

impl SerialFinder {
    pub fn with_ports(ports: Box<dyn Ports>) -> Self {
        SerialFinder {
            ports,
            misses: Mutex::new(HashMap::new()),
            probe_timeout: PROBE_TIMEOUT,
        }
    }

    /// Ports that could be the console, best first.
    pub fn candidate_ports(&self) -> Vec<String> {
        let ports = self.ports.list();
        candidates(&ports, &mut self.misses.lock().unwrap())
    }

    /// Opens `port`, says HELLO and waits for the console's answer; closes it again.
    pub fn probe_port(&self, port: &str) -> bool {
        let mut p = match self.ports.open(port) {
            Ok(p) => p,
            Err(e) => {
                log::debug!("{port}: {e}");
                return false;
            }
        };
        match probe(p.as_mut(), self.probe_timeout) {
            Ok(found) => found,
            Err(e) => {
                log::debug!("{port}: {e}");
                false
            }
        }
    }

    /// The port the console is on: `preferred` only, if given; else the first candidate that
    /// answers (counting the ones that don't).
    pub fn find_console(&self, preferred: &str) -> Option<String> {
        if !preferred.is_empty() {
            return self.probe_port(preferred).then(|| preferred.to_string());
        }
        for port in self.candidate_ports() {
            if self.probe_port(&port) {
                return Some(port);
            }
            let ports = self.ports.list();
            note_miss(&ports, &mut self.misses.lock().unwrap(), &port);
        }
        None
    }

    /// Opens the link on `port`: a reader and a writer thread.
    pub fn open_link(&self, port: &str) -> io::Result<Link> {
        let reader = self.ports.open(port)?;
        let writer = reader.try_clone()?;
        Ok(start_link(port, reader, writer))
    }
}

/// Runs a link over an open port: lines in on one thread, lines out on another.
pub fn start_link(name: &str, reader: Box<dyn Port>, writer: Box<dyn Port>) -> Link {
    let stop = Arc::new(AtomicBool::new(false));
    let (lines_tx, lines_rx) = mpsc::unbounded_channel::<String>();
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<String>();
    let (read_done_tx, read_done_rx) = oneshot::channel::<()>();
    let (write_done_tx, write_done_rx) = oneshot::channel::<()>();

    let stop_r = stop.clone();
    let spawned = std::thread::Builder::new()
        .name("serial-read".into())
        .spawn(move || {
            let _done = Done(Some(read_done_tx));
            // a local after `_done`, so the port is let go before the closer hears it's done
            let mut reader = reader;
            let mut lines = LineBuffer::new();
            let mut buf = vec![0u8; 4096];
            while !stop_r.load(Ordering::Relaxed) {
                let n = match reader.read(&mut buf) {
                    Ok(n) => n,
                    Err(e) if timed_out(&e) => 0,
                    Err(e) => {
                        if !stop_r.load(Ordering::Relaxed) {
                            log::info!("USB link lost: {e}");
                        }
                        break;
                    }
                };
                for line in lines.push(&buf[..n]) {
                    if lines_tx.send(line).is_err() {
                        return;
                    }
                }
            }
            // dropping lines_tx tells the engine the link is gone
        });
    if let Err(e) = spawned {
        log::warn!("can't start the USB reader: {e}");
    }

    let stop_w = stop.clone();
    let spawned = std::thread::Builder::new()
        .name("serial-write".into())
        .spawn(move || {
            let _done = Done(Some(write_done_tx));
            let mut writer = writer; // let go before `_done`, like the reader
            while let Some(line) = out_rx.blocking_recv() {
                let data = format!("{line}\n");
                if let Err(e) = write_paced(writer.as_mut(), data.as_bytes()) {
                    log::info!("USB write failed: {e}");
                    stop_w.store(true, Ordering::Relaxed); // the reader stops, the link ends
                    return;
                }
            }
        });
    if let Err(e) = spawned {
        log::warn!("can't start the USB writer: {e}");
        stop.store(true, Ordering::Relaxed);
    }

    let closer = Box::pin(async move {
        stop.store(true, Ordering::Relaxed);
        // both threads let go of their handle before the port counts as closed
        let _ = read_done_rx.await;
        let _ = write_done_rx.await;
    });
    Link::new(LinkKind::Usb, name, lines_rx, out_tx, closer)
}

/// Says a thread has finished when it ends, however it ends.
struct Done(Option<oneshot::Sender<()>>);

impl Drop for Done {
    fn drop(&mut self) {
        if let Some(tx) = self.0.take() {
            let _ = tx.send(());
        }
    }
}

// ---------------------------------------------------------------- fakes for tests

/// A serial port in memory for tests: answers `HELLO` like a console when `console` is set,
/// records what was written, and can be given lines to "receive".
#[derive(Clone, Default)]
pub struct FakePort {
    pub state: Arc<(Mutex<FakePortState>, std::sync::Condvar)>,
}

#[derive(Default)]
pub struct FakePortState {
    /// Answers `HELLO` with this firmware version, like a console.
    pub console: Option<String>,
    /// Bytes waiting to be read.
    pub incoming: Vec<u8>,
    /// Everything written.
    pub written: Vec<u8>,
    /// Bytes handed out per read at most (to split lines across reads).
    pub read_size: usize,
    /// Reads and writes fail from now on (unplugged).
    pub broken: bool,
    /// Handles open right now.
    pub open_handles: usize,
    /// Times the port was opened.
    pub opens: usize,
    hellos_answered: usize,
}

impl FakePort {
    pub fn console(version: &str) -> FakePort {
        let port = FakePort::default();
        port.with(|s| s.console = Some(version.to_string()));
        port
    }

    pub fn with<R>(&self, f: impl FnOnce(&mut FakePortState) -> R) -> R {
        let (lock, cvar) = &*self.state;
        let r = f(&mut lock.lock().unwrap());
        cvar.notify_all();
        r
    }

    /// The console sends a line.
    pub fn feed(&self, data: &[u8]) {
        self.with(|s| s.incoming.extend_from_slice(data));
    }

    /// Everything written so far, as text.
    pub fn written(&self) -> String {
        self.with(|s| String::from_utf8_lossy(&s.written).into_owned())
    }

    fn handle(&self) -> Box<dyn Port> {
        self.with(|s| {
            s.open_handles += 1;
        });
        Box::new(FakeHandle(self.clone()))
    }
}

struct FakeHandle(FakePort);

impl Drop for FakeHandle {
    fn drop(&mut self) {
        self.0.with(|s| s.open_handles -= 1);
    }
}

impl Port for FakeHandle {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let (lock, cvar) = &*self.0.state;
        let mut s = lock.lock().unwrap();
        if s.incoming.is_empty() && !s.broken {
            s = cvar.wait_timeout(s, Duration::from_millis(20)).unwrap().0;
        }
        if s.broken {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "unplugged"));
        }
        let max = if s.read_size == 0 {
            buf.len()
        } else {
            s.read_size
        };
        let n = s.incoming.len().min(buf.len()).min(max);
        buf[..n].copy_from_slice(&s.incoming[..n]);
        s.incoming.drain(..n);
        Ok(n)
    }

    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0.with(|s| {
            if s.broken {
                return Err(io::Error::new(io::ErrorKind::BrokenPipe, "unplugged"));
            }
            s.written.extend_from_slice(data);
            if let Some(version) = s.console.clone() {
                let text = String::from_utf8_lossy(&s.written).into_owned();
                let hellos = text
                    .split_inclusive('\n')
                    .filter(|l| l.ends_with('\n') && l.starts_with("HELLO FaderConsoleApp"))
                    .count();
                while s.hellos_answered < hellos {
                    s.hellos_answered += 1;
                    s.incoming
                        .extend_from_slice(format!("HELLO FaderConsole {version} 4\n").as_bytes());
                }
            }
            Ok(data.len())
        })
    }

    fn clear_input(&mut self) -> io::Result<()> {
        self.0.with(|s| s.incoming.clear());
        Ok(())
    }

    fn try_clone(&self) -> io::Result<Box<dyn Port>> {
        Ok(self.0.handle())
    }
}

/// Serial ports in memory for tests.
#[derive(Clone, Default)]
pub struct FakePorts {
    pub ports: Arc<Mutex<Vec<(PortInfo, FakePort)>>>,
}

impl FakePorts {
    pub fn add(&self, name: &str, vid: Option<u16>, port: FakePort) {
        self.ports.lock().unwrap().push((
            PortInfo {
                name: name.into(),
                vid,
                hwid: format!("USB VID:PID={:04X}:0001", vid.unwrap_or(0)),
            },
            port,
        ));
    }

    pub fn remove(&self, name: &str) {
        self.ports.lock().unwrap().retain(|(p, _)| p.name != name);
    }

    pub fn port(&self, name: &str) -> FakePort {
        self.ports
            .lock()
            .unwrap()
            .iter()
            .find(|(p, _)| p.name == name)
            .map(|(_, port)| port.clone())
            .expect("no such port")
    }
}

impl Ports for FakePorts {
    fn list(&self) -> Vec<PortInfo> {
        self.ports
            .lock()
            .unwrap()
            .iter()
            .map(|(p, _)| p.clone())
            .collect()
    }

    fn open(&self, name: &str) -> io::Result<Box<dyn Port>> {
        let port = self
            .ports
            .lock()
            .unwrap()
            .iter()
            .find(|(p, _)| p.name == name)
            .map(|(_, port)| port.clone())
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no such port"))?;
        if port.with(|s| s.open_handles > 0) {
            return Err(io::Error::new(io::ErrorKind::ResourceBusy, "port busy"));
        }
        port.with(|s| s.opens += 1);
        Ok(port.handle())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn big_lines_go_in_paced_pieces() {
        /// Remembers the size of each write.
        struct Sizes(Vec<usize>);
        impl Port for Sizes {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Ok(0)
            }
            fn write(&mut self, data: &[u8]) -> io::Result<usize> {
                self.0.push(data.len());
                Ok(data.len())
            }
            fn clear_input(&mut self) -> io::Result<()> {
                Ok(())
            }
            fn try_clone(&self) -> io::Result<Box<dyn Port>> {
                Err(io::Error::other("no"))
            }
        }
        let mut port = Sizes(vec![]);
        let t0 = Instant::now();
        write_paced(&mut port, &[b'x'; 5000]).unwrap();
        assert_eq!(port.0, [2048, 2048, 904]);
        assert!(t0.elapsed() >= PACE_GAP * 2);
        // a short line: at once
        let mut port = Sizes(vec![]);
        let t0 = Instant::now();
        write_paced(&mut port, b"VOL 1 50\n").unwrap();
        assert_eq!(port.0, [9]);
        assert!(t0.elapsed() < PACE_GAP);
    }

    fn info(name: &str, vid: Option<u16>) -> PortInfo {
        PortInfo {
            name: name.into(),
            vid,
            hwid: format!("USB VID:PID={:04X}:0001", vid.unwrap_or(0)),
        }
    }

    #[test]
    fn esp32_port_first_then_usb_serial_chips_in_system_order() {
        let ports = [
            info("/dev/ttyS0", None),
            info("/dev/ttyUSB0", Some(0x0403)),
            info("/dev/ttyUSB1", Some(0x1A86)),
            info("/dev/ttyACM1", Some(0x2341)), // an Arduino: never probed
            info("/dev/ttyACM0", Some(ESPRESSIF_VID)),
            info("/dev/ttyUSB2", Some(0x10C4)),
        ];
        let mut misses = HashMap::new();
        assert_eq!(
            candidates(&ports, &mut misses),
            [
                "/dev/ttyACM0",
                "/dev/ttyUSB0",
                "/dev/ttyUSB1",
                "/dev/ttyUSB2"
            ]
        );
    }

    #[test]
    fn usb_serial_port_is_skipped_after_three_misses_until_unplugged() {
        let mut ports = vec![
            info("COM3", Some(0x1A86)),
            info("COM4", Some(ESPRESSIF_VID)),
        ];
        let mut misses = HashMap::new();
        for _ in 0..2 {
            note_miss(&ports, &mut misses, "COM3");
            note_miss(&ports, &mut misses, "COM4"); // the ESP32-S3's port is never skipped
        }
        assert_eq!(candidates(&ports, &mut misses), ["COM4", "COM3"]);
        note_miss(&ports, &mut misses, "COM3");
        assert_eq!(candidates(&ports, &mut misses), ["COM4"]);
        // still skipped while plugged in
        assert_eq!(candidates(&ports, &mut misses), ["COM4"]);
        // unplugged (it's gone from the list once), plugged in again: tried again
        let com3 = ports.remove(0);
        assert_eq!(candidates(&ports, &mut misses), ["COM4"]);
        ports.push(com3);
        assert_eq!(candidates(&ports, &mut misses), ["COM4", "COM3"]);
    }

    #[test]
    fn another_board_on_the_same_port_name_is_counted_apart() {
        let mut misses = HashMap::new();
        let a = [info("COM3", Some(0x1A86))];
        for _ in 0..3 {
            note_miss(&a, &mut misses, "COM3");
        }
        assert!(candidates(&a, &mut misses).is_empty());
        let b = [info("COM3", Some(0x10C4))];
        assert_eq!(candidates(&b, &mut misses), ["COM3"]);
    }

    #[test]
    fn lines_are_split_stripped_and_can_be_long() {
        let mut lb = LineBuffer::new();
        assert!(lb.push(b"PO").is_empty());
        assert_eq!(lb.push(b"NG\r\n\n  \nFADER 1 50\n"), ["PONG", "FADER 1 50"]);
        let long = format!("ICON abc 64 64 {}", "A".repeat(16_384 - 15));
        assert_eq!(long.len(), 16_384);
        let mut got = Vec::new();
        for chunk in format!("{long}\nPONG\n").as_bytes().chunks(509) {
            got.extend(lb.push(chunk));
        }
        assert_eq!(got, [long, "PONG".to_string()]);
        // bad UTF-8 doesn't lose the line
        assert_eq!(lb.push(b"MODE \xffpc\n"), ["MODE \u{fffd}pc"]);
    }

    #[test]
    fn endless_garbage_is_dropped() {
        let mut lb = LineBuffer::new();
        lb.push(&vec![b'x'; MAX_LINE + 1]);
        assert_eq!(lb.push(b"\nPONG\n"), ["PONG"]);
    }

    fn finder(ports: &FakePorts) -> SerialFinder {
        let mut f = SerialFinder::with_ports(Box::new(ports.clone()));
        f.probe_timeout = Duration::from_millis(200);
        f
    }

    #[test]
    fn probe_finds_a_console_that_answers_hello() {
        let ports = FakePorts::default();
        let console = FakePort::console("0.3.0");
        console.with(|s| s.read_size = 7); // the answer comes in pieces
        console.feed(b"old junk\n"); // cleared before the probe
        ports.add("/dev/ttyACM0", Some(ESPRESSIF_VID), console.clone());
        let f = finder(&ports);
        assert!(f.probe_port("/dev/ttyACM0"));
        assert_eq!(console.written(), "HELLO FaderConsoleApp probe\n");
        assert_eq!(console.with(|s| s.open_handles), 0, "closed after probing");
    }

    #[test]
    fn find_console_skips_silent_ports_and_counts_their_misses() {
        let ports = FakePorts::default();
        ports.add("/dev/ttyUSB0", Some(0x1A86), FakePort::default());
        ports.add("/dev/ttyUSB1", Some(0x10C4), FakePort::console("0.3.0"));
        let f = finder(&ports);
        assert_eq!(f.find_console(""), Some("/dev/ttyUSB1".into()));
        assert_eq!(f.find_console(""), Some("/dev/ttyUSB1".into()));
        assert_eq!(f.find_console(""), Some("/dev/ttyUSB1".into()));
        assert_eq!(ports.port("/dev/ttyUSB0").with(|s| s.opens), 3);
        // after three misses the silent board isn't opened (and reset) again
        assert_eq!(f.candidate_ports(), ["/dev/ttyUSB1"]);
        assert_eq!(f.find_console(""), Some("/dev/ttyUSB1".into()));
        assert_eq!(ports.port("/dev/ttyUSB0").with(|s| s.opens), 3);
    }

    #[test]
    fn preferred_port_is_the_only_one_tried_and_never_counted() {
        let ports = FakePorts::default();
        ports.add("COM3", Some(0x1A86), FakePort::default());
        ports.add("COM4", Some(ESPRESSIF_VID), FakePort::console("0.3.0"));
        let f = finder(&ports);
        assert_eq!(f.find_console("COM3"), None);
        assert_eq!(ports.port("COM4").with(|s| s.opens), 0);
        for _ in 0..3 {
            f.find_console("COM3");
        }
        assert_eq!(f.candidate_ports(), ["COM4", "COM3"]);
        assert_eq!(f.find_console("COM4"), Some("COM4".into()));
        assert_eq!(f.find_console("COM9"), None);
    }

    #[tokio::test]
    async fn link_carries_lines_both_ways_and_ends_when_unplugged() {
        let ports = FakePorts::default();
        let console = FakePort::console("0.3.0");
        ports.add("COM5", Some(ESPRESSIF_VID), console.clone());
        let f = finder(&ports);
        let mut link = f.open_link("COM5").unwrap();
        assert_eq!(link.description(), "USB (COM5)");
        assert_eq!(link.kind, LinkKind::Usb);

        link.out.send("PING".into()).unwrap();
        let icon = format!("ICON abcd1234 64 64 {}", "A".repeat(10_924));
        link.out.send(icon.clone()).unwrap();
        console.feed(b"PONG\nFADER 1 ");
        console.feed(b"40\n");
        assert_eq!(link.lines.recv().await.unwrap(), "PONG");
        assert_eq!(link.lines.recv().await.unwrap(), "FADER 1 40");
        let deadline = Instant::now() + Duration::from_secs(2);
        while !console.written().ends_with(&format!("{icon}\n")) && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(console.written(), format!("PING\n{icon}\n"));

        console.with(|s| s.broken = true);
        assert_eq!(link.lines.recv().await, None);
        link.close().await;
        assert_eq!(console.with(|s| s.open_handles), 0);
    }

    #[tokio::test]
    async fn closing_lets_go_of_the_port() {
        let ports = FakePorts::default();
        let console = FakePort::console("0.3.0");
        ports.add("COM5", Some(ESPRESSIF_VID), console.clone());
        let f = finder(&ports);
        let link = f.open_link("COM5").unwrap();
        assert_eq!(console.with(|s| s.open_handles), 2);
        link.close().await;
        assert_eq!(console.with(|s| s.open_handles), 0);
        // so it can be probed again straight away
        assert!(f.probe_port("COM5"));
    }
}
