//! Only one copy of the app at a time (two would fight over the console), plus `--quit`.
//!
//! The same lock as the Python app's, so a Python copy and a Rust copy keep each other out too:
//! on Windows TCP `127.0.0.1:47613` bound with exclusive use, on Linux the abstract Unix socket
//! `\0fader-console-<uid>`. Whoever holds it is the running copy and listens there: another
//! start connects and sends `show\n` (open the window) or `quit\n`.

use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The port the Windows lock is on.
pub const WIN_PORT: u16 = 47613;
/// Overrides where the lock is (a name on Linux, a port on Windows): for tests only, so they
/// don't meet a copy of the app that's really running.
pub const ADDRESS_ENV: &str = "FADER_CONSOLE_INSTANCE";
/// How often the listening thread checks whether it should stop.
const ACCEPT_POLL: Duration = Duration::from_millis(200);

/// Where the lock is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Address {
    /// Windows: a TCP port on 127.0.0.1.
    Tcp(u16),
    /// Linux: an abstract Unix socket name (without the leading NUL).
    Abstract(String),
}

impl Address {
    /// The app's lock: the same one the Python app uses.
    pub fn for_this_user() -> Address {
        Address::with(std::env::var(ADDRESS_ENV).ok(), cfg!(windows))
    }

    /// The lock for this system, or the one `custom` names.
    fn with(custom: Option<String>, windows: bool) -> Address {
        let custom = custom.filter(|v| !v.is_empty());
        if windows {
            Address::Tcp(custom.and_then(|v| v.parse().ok()).unwrap_or(WIN_PORT))
        } else {
            Address::Abstract(custom.unwrap_or_else(|| format!("fader-console-{}", uid())))
        }
    }
}

#[cfg(unix)]
fn uid() -> u32 {
    // SAFETY: getuid can't fail and touches no memory of ours
    unsafe { libc::getuid() }
}

#[cfg(not(unix))]
fn uid() -> u32 {
    0
}

enum Listener {
    #[cfg(windows)]
    Tcp(std::net::TcpListener),
    #[cfg(target_os = "linux")]
    Unix(std::os::unix::net::UnixListener),
}

enum Stream {
    #[cfg(windows)]
    Tcp(std::net::TcpStream),
    #[cfg(target_os = "linux")]
    Unix(std::os::unix::net::UnixStream),
}

impl Stream {
    fn connect(addr: &Address) -> io::Result<Stream> {
        match addr {
            #[cfg(windows)]
            Address::Tcp(port) => {
                let to = std::net::SocketAddr::from(([127, 0, 0, 1], *port));
                Ok(Stream::Tcp(std::net::TcpStream::connect_timeout(
                    &to,
                    Duration::from_secs(2),
                )?))
            }
            #[cfg(target_os = "linux")]
            Address::Abstract(name) => {
                use std::os::linux::net::SocketAddrExt;
                let to = std::os::unix::net::SocketAddr::from_abstract_name(name.as_bytes())?;
                Ok(Stream::Unix(std::os::unix::net::UnixStream::connect_addr(
                    &to,
                )?))
            }
            #[allow(unreachable_patterns)]
            _ => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "no such lock on this system",
            )),
        }
    }

    fn set_timeout(&self, t: Duration) -> io::Result<()> {
        match self {
            #[cfg(windows)]
            Stream::Tcp(s) => {
                s.set_read_timeout(Some(t))?;
                s.set_write_timeout(Some(t))
            }
            #[cfg(target_os = "linux")]
            Stream::Unix(s) => {
                s.set_read_timeout(Some(t))?;
                s.set_write_timeout(Some(t))
            }
        }
    }
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            #[cfg(windows)]
            Stream::Tcp(s) => s.read(buf),
            #[cfg(target_os = "linux")]
            Stream::Unix(s) => s.read(buf),
        }
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            #[cfg(windows)]
            Stream::Tcp(s) => s.write(buf),
            #[cfg(target_os = "linux")]
            Stream::Unix(s) => s.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn bind(addr: &Address) -> io::Result<Listener> {
    match addr {
        #[cfg(windows)]
        Address::Tcp(port) => {
            use socket2::{Domain, Socket, Type};
            let s = Socket::new(Domain::IPV4, Type::STREAM, None)?;
            // nobody else may bind it, not even with SO_REUSEADDR (as the Python app does it)
            s.set_exclusive_address(true)?;
            s.bind(&std::net::SocketAddr::from(([127, 0, 0, 1], *port)).into())?;
            s.listen(2)?;
            Ok(Listener::Tcp(s.into()))
        }
        #[cfg(target_os = "linux")]
        Address::Abstract(name) => {
            use std::os::linux::net::SocketAddrExt;
            let at = std::os::unix::net::SocketAddr::from_abstract_name(name.as_bytes())?;
            Ok(Listener::Unix(std::os::unix::net::UnixListener::bind_addr(
                &at,
            )?))
        }
        #[allow(unreachable_patterns)]
        _ => Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "no such lock on this system",
        )),
    }
}

impl Listener {
    fn set_nonblocking(&self, on: bool) -> io::Result<()> {
        match self {
            #[cfg(windows)]
            Listener::Tcp(l) => l.set_nonblocking(on),
            #[cfg(target_os = "linux")]
            Listener::Unix(l) => l.set_nonblocking(on),
        }
    }

    /// The next connection (blocking, whatever the listener is).
    fn accept(&self) -> io::Result<Stream> {
        match self {
            #[cfg(windows)]
            Listener::Tcp(l) => {
                let s = l.accept()?.0;
                s.set_nonblocking(false)?;
                Ok(Stream::Tcp(s))
            }
            #[cfg(target_os = "linux")]
            Listener::Unix(l) => {
                let s = l.accept()?.0;
                s.set_nonblocking(false)?;
                Ok(Stream::Unix(s))
            }
        }
    }
}

/// What another start of the app asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Message {
    Show,
    Quit,
}

/// The lock: holding it means this is the running copy.
pub struct Instance {
    listener: Option<Listener>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Instance {
    /// Takes the app's lock (see [`Instance::acquire_at`]).
    pub fn acquire(wait: Duration) -> Option<Instance> {
        Instance::acquire_at(Address::for_this_user(), wait)
    }

    /// Takes the lock at `addr`; keeps trying for `wait` (used when restarting after an update,
    /// while the old copy is still closing). None: another copy holds it.
    pub fn acquire_at(addr: Address, wait: Duration) -> Option<Instance> {
        let deadline = Instant::now() + wait;
        loop {
            match bind(&addr) {
                Ok(listener) => {
                    return Some(Instance {
                        listener: Some(listener),
                        stop: Arc::new(AtomicBool::new(false)),
                        thread: None,
                    })
                }
                Err(e) => {
                    if Instant::now() >= deadline {
                        log::debug!("instance lock: {e}");
                        return None;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        }
    }

    /// Listens for `show` and `quit` from other starts of the app, on a thread of its own.
    pub fn serve<F>(&mut self, on_message: F)
    where
        F: Fn(Message) + Send + 'static,
    {
        let Some(listener) = self.listener.take() else {
            return;
        };
        let stop = self.stop.clone();
        // accept() polls, so release() can stop the thread without connecting to it
        if let Err(e) = listener.set_nonblocking(true) {
            log::warn!("can't listen for other starts of the app: {e}");
            return;
        }
        let spawned = std::thread::Builder::new()
            .name("instance".into())
            .spawn(move || {
                while !stop.load(Ordering::SeqCst) {
                    let mut conn = match listener.accept() {
                        Ok(conn) => conn,
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                            std::thread::sleep(ACCEPT_POLL);
                            continue;
                        }
                        Err(e) => {
                            log::warn!("stopped listening for other starts of the app: {e}");
                            return;
                        }
                    };
                    let _ = conn.set_timeout(Duration::from_secs(2));
                    let mut buf = [0u8; 64];
                    let Ok(n) = conn.read(&mut buf) else {
                        continue;
                    };
                    // let the other side close first (it does straight after sending), so no
                    // closed connection lingers on the lock's port
                    let mut rest = [0u8; 64];
                    for _ in 0..16 {
                        if !matches!(conn.read(&mut rest), Ok(1..)) {
                            break;
                        }
                    }
                    match buf[..n].trim_ascii() {
                        b"quit" => {
                            log::info!("asked to quit");
                            on_message(Message::Quit);
                        }
                        b"show" => on_message(Message::Show),
                        _ => {}
                    }
                }
                // the listener is dropped here: the name is free straight away
            });
        match spawned {
            Ok(t) => self.thread = Some(t),
            Err(e) => log::warn!("can't listen for other starts of the app: {e}"),
        }
    }

    /// Lets go of the lock now (before restarting after an update).
    pub fn release(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        self.listener = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        self.release();
    }
}

/// Sends `word` to the running copy at `addr`. True if one was running.
pub fn send_to(addr: &Address, word: &str) -> bool {
    let sent = Stream::connect(addr).and_then(|mut s| {
        s.set_timeout(Duration::from_secs(2))?;
        s.write_all(format!("{word}\n").as_bytes())
    });
    sent.is_ok()
}

/// How long `--quit` waits for the running copy to end.
pub const QUIT_WAIT: Duration = Duration::from_secs(10);

/// Asks the running copy to quit and waits (up to 10 s) until it has let go of the lock, which
/// it does as it ends: the uninstaller runs `--quit` and then removes the exe. True if one was
/// running.
pub fn send_quit() -> bool {
    quit_at(&Address::for_this_user(), QUIT_WAIT)
}

/// Asks the copy at `addr` to quit and waits up to `wait` for its lock to go.
pub fn quit_at(addr: &Address, wait: Duration) -> bool {
    if !send_to(addr, "quit") {
        return false;
    }
    let deadline = Instant::now() + wait;
    while Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
        if Stream::connect(addr).is_err() {
            break;
        }
    }
    true
}

/// Asks the running copy to open its window.
pub fn send_show() -> bool {
    send_to(&Address::for_this_user(), "show")
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    /// A lock of its own for each test, so they don't meet each other or a running app.
    fn test_address() -> Address {
        if cfg!(windows) {
            // a free port right now
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            Address::Tcp(l.local_addr().unwrap().port())
        } else {
            static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            Address::Abstract(format!(
                "fader-console-test-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::SeqCst)
            ))
        }
    }

    #[test]
    fn the_app_lock_is_the_python_apps() {
        assert_eq!(Address::with(None, true), Address::Tcp(47613));
        assert_eq!(
            Address::with(None, false),
            Address::Abstract(format!("fader-console-{}", uid()))
        );
        assert_eq!(
            Address::with(Some(String::new()), true),
            Address::Tcp(47613)
        );
        assert_eq!(
            Address::with(Some("x".into()), false),
            Address::Abstract("x".into())
        );
        assert_eq!(Address::with(Some("5000".into()), true), Address::Tcp(5000));
        #[cfg(unix)]
        assert_eq!(
            uid(),
            std::fs::metadata("/proc/self").map_or(uid(), |m| {
                use std::os::unix::fs::MetadataExt;
                m.uid()
            })
        );
    }

    #[test]
    fn only_one_holds_the_lock_and_hears_show_and_quit() {
        let addr = test_address();
        let mut first = Instance::acquire_at(addr.clone(), Duration::ZERO).unwrap();
        assert!(Instance::acquire_at(addr.clone(), Duration::ZERO).is_none());
        assert!(
            Instance::acquire_at(addr.clone(), Duration::from_millis(300)).is_none(),
            "kept trying, still held"
        );

        let (tx, rx) = mpsc::channel();
        first.serve(move |m| tx.send(m).unwrap());
        assert!(send_to(&addr, "show"));
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)), Ok(Message::Show));
        assert!(send_to(&addr, "nonsense"));
        assert!(send_to(&addr, "quit"));
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)), Ok(Message::Quit));
        assert!(rx.recv_timeout(Duration::from_millis(100)).is_err());
        // still the only one
        assert!(Instance::acquire_at(addr.clone(), Duration::ZERO).is_none());

        first.release();
        assert!(!send_to(&addr, "show"), "nobody running");
        let second = Instance::acquire_at(addr.clone(), Duration::ZERO);
        assert!(second.is_some(), "free straight after release");
    }

    #[test]
    fn quit_waits_until_the_running_copy_has_let_go() {
        let addr = test_address();
        assert!(!quit_at(&addr, Duration::from_secs(5)), "nobody running");
        let mut running = Instance::acquire_at(addr.clone(), Duration::ZERO).unwrap();
        let (tx, rx) = mpsc::channel();
        running.serve(move |m| tx.send(m).unwrap());
        // the running copy takes a while to end after it's asked
        let ending = std::thread::spawn(move || {
            assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok(Message::Quit));
            std::thread::sleep(Duration::from_millis(700));
            // the time before letting go: --quit may see the lock free (and answer) before this
            // thread runs again, so the time after would race it
            let letting_go = Instant::now();
            running.release();
            letting_go
        });
        assert!(quit_at(&addr, Duration::from_secs(5)));
        let answered = Instant::now();
        let letting_go = ending.join().unwrap();
        assert!(
            answered >= letting_go,
            "--quit answered before the lock went"
        );
        assert!(Instance::acquire_at(addr.clone(), Duration::ZERO).is_some());
    }

    #[test]
    fn a_restarted_copy_waits_for_the_old_one_to_close() {
        let addr = test_address();
        let first = Instance::acquire_at(addr.clone(), Duration::ZERO).unwrap();
        let waiting = {
            let addr = addr.clone();
            std::thread::spawn(move || Instance::acquire_at(addr, Duration::from_secs(10)))
        };
        std::thread::sleep(Duration::from_millis(300));
        drop(first);
        assert!(waiting.join().unwrap().is_some());
    }

    #[test]
    fn the_wire_format_is_one_word_and_a_newline() {
        let addr = test_address();
        let raw = bind(&addr).unwrap();
        let reader = std::thread::spawn(move || {
            let mut conn = raw.accept().unwrap();
            let mut got = Vec::new();
            conn.read_to_end(&mut got).unwrap();
            got
        });
        assert!(send_to(&addr, "show"));
        assert_eq!(reader.join().unwrap(), b"show\n");
    }
}
