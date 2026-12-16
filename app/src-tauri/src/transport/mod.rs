//! Line-based links to the console: USB serial ([`serial`]) and Bluetooth LE ([`ble`]).
//!
//! A [`Link`] is the same whatever carries it: lines from the console arrive on `lines` (the
//! channel ends when the link is gone), lines for the console go into `out` (without the `\n`).
//! The engine finds links through a [`Connector`], so its tests can use fake ones.

use std::future::Future;
use std::pin::Pin;

use tokio::sync::mpsc;

pub mod ble;
#[cfg(target_os = "linux")]
pub mod pty;
pub mod serial;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// What carries a link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkKind {
    Usb,
    Ble,
}

impl LinkKind {
    /// "usb" or "ble", as the snapshot and the Python app name them.
    pub fn as_str(self) -> &'static str {
        match self {
            LinkKind::Usb => "usb",
            LinkKind::Ble => "ble",
        }
    }
}

/// An open link to the console.
pub struct Link {
    pub kind: LinkKind,
    /// The port ("COM5", "/dev/ttyACM0") or the Bluetooth address.
    pub name: String,
    /// Lines from the console, stripped, never empty. `None` = the link is gone.
    pub lines: mpsc::UnboundedReceiver<String>,
    /// Lines for the console (no `\n`), written in order.
    pub out: mpsc::UnboundedSender<String>,
    closer: Option<BoxFuture<'static, ()>>,
}

impl Link {
    /// `closer` runs when the link is closed and returns once the port / connection is let go.
    pub fn new(
        kind: LinkKind,
        name: &str,
        lines: mpsc::UnboundedReceiver<String>,
        out: mpsc::UnboundedSender<String>,
        closer: BoxFuture<'static, ()>,
    ) -> Link {
        Link {
            kind,
            name: name.to_string(),
            lines,
            out,
            closer: Some(closer),
        }
    }

    /// "USB (COM5)" or "Bluetooth (AA:BB:CC:DD:EE:FF)", as the status line shows it.
    pub fn description(&self) -> String {
        match self.kind {
            LinkKind::Usb => format!("USB ({})", self.name),
            LinkKind::Ble => format!("Bluetooth ({})", self.name),
        }
    }

    /// Let the port or connection go (waits until it is).
    pub async fn close(mut self) {
        let closer = self.closer.take();
        drop(self); // no more lines out: the writer finishes
        if let Some(closer) = closer {
            closer.await;
        }
    }
}

/// How a Bluetooth search went.
pub enum BleOutcome {
    /// No adapter, Bluetooth off, no permission…
    Unavailable(String),
    NotFound,
    /// Found the console but couldn't connect (e.g. it's paired to another PC).
    ConnectFailed(String),
    /// Connected; the address to remember.
    Connected(Link, String),
}

/// Finds and opens links. The real one probes serial ports and scans for Bluetooth; tests use
/// fakes.
pub trait Connector: Send + Sync + 'static {
    /// The console on USB: `preferred` port only if given, else every candidate port.
    fn find_usb(&self, preferred: String) -> BoxFuture<'static, Option<Link>>;
    /// While on Bluetooth: is the console plugged in over USB now?
    fn usb_available(&self, preferred: String) -> BoxFuture<'static, bool>;
    /// The console over Bluetooth: the remembered `address`, or a scan when it's empty.
    fn find_ble(&self, address: String) -> BoxFuture<'static, BleOutcome>;
}

/// The real thing: serial ports and Bluetooth LE.
#[derive(Default)]
pub struct RealConnector {
    serial: std::sync::Arc<serial::SerialFinder>,
}

impl RealConnector {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Connector for RealConnector {
    fn find_usb(&self, preferred: String) -> BoxFuture<'static, Option<Link>> {
        let finder = self.serial.clone();
        Box::pin(async move {
            let port = {
                let finder = finder.clone();
                let preferred = preferred.clone();
                tokio::task::spawn_blocking(move || finder.find_console(&preferred))
                    .await
                    .ok()
                    .flatten()
            }?;
            let opened = {
                let finder = finder.clone();
                let port = port.clone();
                tokio::task::spawn_blocking(move || finder.open_link(&port)).await
            };
            match opened {
                Ok(Ok(link)) => Some(link),
                Ok(Err(e)) => {
                    log::warn!("can't open {port}: {e}");
                    None
                }
                Err(e) => {
                    log::warn!("can't open {port}: {e}");
                    None
                }
            }
        })
    }

    fn usb_available(&self, preferred: String) -> BoxFuture<'static, bool> {
        let finder = self.serial.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                !finder.candidate_ports().is_empty() && finder.find_console(&preferred).is_some()
            })
            .await
            .unwrap_or(false)
        })
    }

    fn find_ble(&self, address: String) -> BoxFuture<'static, BleOutcome> {
        Box::pin(ble::find_and_connect(address))
    }
}
