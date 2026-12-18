//! The console over Bluetooth LE: the Nordic UART service.
//!
//! Finding it: the remembered address, or a scan of up to 6 s for a device named
//! `Fader Console` or advertising the Nordic UART service. Then connect (15 s at most), listen to
//! notifications on `6e400003-…` (console -> app) and write to `6e400002-…` (app -> console).
//!
//! Writes: each line is cut into chunks of the largest write-without-response the link allows
//! (20-509 bytes). When a line takes more than one chunk, its last chunk is written *with*
//! response, so icons and covers don't flood the console. One line at a time: a single task
//! writes them in order.

use std::ops::Range;
use std::time::Duration;

use btleplug::api::{
    Central, CentralEvent, Characteristic, Manager as _, Peripheral as _, ScanFilter, WriteType,
};
use btleplug::platform::{Adapter, Manager, Peripheral};
use futures::StreamExt;
use tokio::sync::{mpsc, Notify};
use uuid::Uuid;

use super::serial::LineBuffer;
use super::{BleOutcome, Link, LinkKind};
use crate::protocol;

/// How long a scan looks for the console.
pub const SCAN_TIME: Duration = Duration::from_secs(6);
/// How long connecting may take.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// The smallest write every link allows (ATT MTU 23 minus 3 bytes of header).
pub const MIN_CHUNK: usize = 20;
/// The largest write the console's stack takes.
pub const MAX_CHUNK: usize = 509;

/// Bytes per write for a link with this ATT MTU. `None` (the size couldn't be read) gives the
/// safe 20 bytes.
pub fn chunk_size(mtu: Option<u16>) -> usize {
    match mtu {
        Some(mtu) => (mtu as usize).saturating_sub(3).clamp(MIN_CHUNK, MAX_CHUNK),
        None => MIN_CHUNK,
    }
}

/// How to write `len` bytes in chunks of `size`: each chunk's range and whether it's written with
/// response. Only the last chunk of a line longer than one chunk waits for a response.
pub fn chunks(len: usize, size: usize) -> Vec<(Range<usize>, bool)> {
    let size = size.max(1);
    let multi = len > size;
    (0..len)
        .step_by(size)
        .map(|start| {
            let end = (start + size).min(len);
            (start..end, multi && end == len)
        })
        .collect()
}

fn uuid(text: &str) -> Uuid {
    Uuid::parse_str(text).expect("valid UUID")
}

/// Is an advertised device the console? By its name or by the service it offers.
pub fn is_console(name: Option<&str>, services: &[Uuid]) -> bool {
    name == Some(protocol::BLE_NAME) || services.contains(&uuid(protocol::NUS_SERVICE))
}

/// Bluetooth addresses compare without regard to case.
pub fn same_address(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

async fn adapter() -> Result<Adapter, String> {
    let manager = Manager::new().await.map_err(|e| e.to_string())?;
    let adapters = manager.adapters().await.map_err(|e| e.to_string())?;
    adapters
        .into_iter()
        .next()
        .ok_or_else(|| "no Bluetooth adapter".to_string())
}

/// Looks for the console: the device with `address`, or (when it's empty) one that looks like a
/// console. Gives up after `scan_time`.
async fn find_device(
    adapter: &Adapter,
    address: &str,
    scan_time: Duration,
) -> Result<Option<Peripheral>, String> {
    adapter
        .start_scan(ScanFilter::default())
        .await
        .map_err(|e| e.to_string())?;
    let deadline = tokio::time::Instant::now() + scan_time;
    let found = loop {
        if let Some(p) = pick(adapter, address).await {
            break Some(p);
        }
        if tokio::time::Instant::now() >= deadline {
            break None;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    };
    let _ = adapter.stop_scan().await;
    Ok(found)
}

async fn pick(adapter: &Adapter, address: &str) -> Option<Peripheral> {
    for p in adapter.peripherals().await.ok()? {
        if !address.is_empty() {
            if same_address(&p.address().to_string(), address) {
                return Some(p);
            }
            continue;
        }
        if let Ok(Some(props)) = p.properties().await {
            let name = props.local_name.or(props.advertisement_name);
            if is_console(name.as_deref(), &props.services) {
                return Some(p);
            }
        }
    }
    None
}

/// `--list`: the console's address and name, if a scan finds one.
pub async fn scan() -> Result<Option<(String, String)>, String> {
    let adapter = adapter().await?;
    let Some(p) = find_device(&adapter, "", SCAN_TIME).await? else {
        return Ok(None);
    };
    let name = match p.properties().await {
        Ok(Some(props)) => props
            .local_name
            .or(props.advertisement_name)
            .unwrap_or_default(),
        _ => String::new(),
    };
    Ok(Some((p.address().to_string(), name)))
}

/// Finds the console (remembered `address`, or a scan) and connects to it.
pub async fn find_and_connect(address: String) -> BleOutcome {
    let adapter = match adapter().await {
        Ok(a) => a,
        Err(e) => return BleOutcome::Unavailable(e),
    };
    let p = match find_device(&adapter, &address, SCAN_TIME).await {
        Ok(Some(p)) => p,
        Ok(None) => return BleOutcome::NotFound,
        Err(e) => return BleOutcome::Unavailable(e),
    };
    let address = p.address().to_string();
    match connect(&adapter, p.clone()).await {
        Ok(link) => BleOutcome::Connected(link, address),
        Err(e) => {
            let _ = p.disconnect().await;
            BleOutcome::ConnectFailed(e)
        }
    }
}

fn characteristic(p: &Peripheral, id: &str) -> Result<Characteristic, String> {
    let id = uuid(id);
    p.characteristics()
        .into_iter()
        .find(|c| c.uuid == id)
        .ok_or_else(|| format!("the console has no characteristic {id}"))
}

/// The link's ATT MTU, if the platform reports one beyond the default.
fn mtu_of(p: &Peripheral) -> Option<u16> {
    let mtu = p.mtu();
    (mtu > btleplug::api::DEFAULT_MTU_SIZE).then_some(mtu)
}

async fn connect(adapter: &Adapter, p: Peripheral) -> Result<Link, String> {
    let address = p.address().to_string();
    tokio::time::timeout(CONNECT_TIMEOUT, p.connect())
        .await
        .map_err(|_| "timed out connecting".to_string())?
        .map_err(|e| e.to_string())?;
    p.discover_services().await.map_err(|e| e.to_string())?;
    let rx = characteristic(&p, protocol::NUS_RX)?;
    let tx = characteristic(&p, protocol::NUS_TX)?;
    let mut notifications = p.notifications().await.map_err(|e| e.to_string())?;
    let mut events = adapter.events().await.map_err(|e| e.to_string())?;
    p.subscribe(&tx).await.map_err(|e| e.to_string())?;
    match mtu_of(&p) {
        Some(mtu) => log::info!("Bluetooth connected, {}-byte writes", chunk_size(Some(mtu))),
        None => log::info!(
            "Bluetooth connected, {MIN_CHUNK}-byte writes (the link didn't report a bigger size)"
        ),
    }

    let (lines_tx, lines_rx) = mpsc::unbounded_channel::<String>();
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<String>();
    let dead = std::sync::Arc::new(Notify::new());

    let id = p.id();
    let tx_uuid = tx.uuid;
    let dead_r = dead.clone();
    // On Windows the peripheral only holds a weak reference to the adapter's event hub: once the
    // last `Adapter` is dropped, `events` ends at once and the link would close straight after
    // connecting. The reader keeps a copy for as long as the link lives.
    let keep_adapter = adapter.clone();
    let reader = tokio::spawn(async move {
        let _adapter = keep_adapter;
        let mut lines = LineBuffer::new();
        loop {
            tokio::select! {
                n = notifications.next() => {
                    let Some(n) = n else {
                        log::info!("Bluetooth: the console's messages stopped");
                        break;
                    };
                    if n.uuid != tx_uuid {
                        continue;
                    }
                    for line in lines.push(&n.value) {
                        if lines_tx.send(line).is_err() {
                            return;
                        }
                    }
                }
                e = events.next() => match e {
                    Some(CentralEvent::DeviceDisconnected(gone)) if gone == id => {
                        log::info!("Bluetooth disconnected");
                        break;
                    }
                    Some(_) => {}
                    None => {
                        log::info!("Bluetooth: the adapter stopped reporting");
                        break;
                    }
                },
                _ = dead_r.notified() => break,
            }
        }
        // dropping lines_tx tells the engine the link is gone
    });

    let writer_p = p.clone();
    let writer = tokio::spawn(async move {
        while let Some(line) = out_rx.recv().await {
            let data = format!("{line}\n").into_bytes();
            let size = chunk_size(mtu_of(&writer_p));
            for (range, with_response) in chunks(data.len(), size) {
                let kind = if with_response {
                    WriteType::WithResponse
                } else {
                    WriteType::WithoutResponse
                };
                if let Err(e) = writer_p.write(&rx, &data[range], kind).await {
                    log::info!("Bluetooth write failed: {e}");
                    dead.notify_one();
                    return;
                }
            }
        }
    });

    let closer = Box::pin(async move {
        reader.abort();
        writer.abort();
        let _ = p.disconnect().await;
    });
    Ok(Link::new(LinkKind::Ble, &address, lines_rx, out_tx, closer))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunk_size_follows_the_link_within_20_to_509_bytes() {
        assert_eq!(chunk_size(None), 20);
        assert_eq!(chunk_size(Some(23)), 20);
        assert_eq!(chunk_size(Some(10)), 20);
        assert_eq!(chunk_size(Some(185)), 182);
        assert_eq!(chunk_size(Some(512)), 509);
        assert_eq!(chunk_size(Some(517)), 509);
    }

    #[test]
    fn short_lines_go_in_one_write_without_response() {
        assert_eq!(chunks(5, 20), [(0..5, false)]);
        assert_eq!(chunks(20, 20), [(0..20, false)]);
        assert_eq!(chunks(509, 509), [(0..509, false)]);
    }

    #[test]
    fn long_lines_end_with_a_write_with_response() {
        assert_eq!(chunks(21, 20), [(0..20, false), (20..21, true)]);
        assert_eq!(
            chunks(50, 20),
            [(0..20, false), (20..40, false), (40..50, true)]
        );
        assert_eq!(chunks(1018, 509), [(0..509, false), (509..1018, true)]);
        // an icon line (about 11 KB)
        let icon = protocol::icon("abcd1234", &[0u8; 64 * 64 * 2])
            .unwrap()
            .len()
            + 1;
        for size in [20, 509] {
            let plan = chunks(icon, size);
            assert_eq!(plan.len(), icon.div_ceil(size));
            assert!(plan.iter().all(|(r, _)| r.len() <= size));
            assert_eq!(plan.iter().map(|(r, _)| r.len()).sum::<usize>(), icon);
            assert_eq!(plan.iter().filter(|(_, resp)| *resp).count(), 1);
            assert!(plan.last().unwrap().1);
            // back to back, nothing skipped
            assert!(plan.windows(2).all(|w| w[0].0.end == w[1].0.start));
        }
        assert!(chunks(0, 20).is_empty());
    }

    #[test]
    fn console_is_known_by_name_or_service() {
        let nus = uuid(protocol::NUS_SERVICE);
        assert!(is_console(Some("Fader Console"), &[]));
        assert!(is_console(None, &[nus]));
        assert!(is_console(Some("ESP32"), &[Uuid::nil(), nus]));
        assert!(!is_console(Some("Fader Console 2"), &[]));
        assert!(!is_console(Some("Headphones"), &[Uuid::nil()]));
        assert!(!is_console(None, &[]));
    }

    #[test]
    fn addresses_match_in_any_case() {
        assert!(same_address("AA:BB:CC:DD:EE:0F", "aa:bb:cc:dd:ee:0f"));
        assert!(!same_address("AA:BB:CC:DD:EE:0F", "AA:BB:CC:DD:EE:00"));
    }
}
