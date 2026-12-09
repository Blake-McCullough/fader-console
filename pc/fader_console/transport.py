"""Line-based links to the console: USB serial and Bluetooth LE."""
from __future__ import annotations

import asyncio
import logging
import threading
import time
from concurrent.futures import ThreadPoolExecutor

from . import protocol

log = logging.getLogger(__name__)

ESPRESSIF_VID = 0x303A      # the ESP32-S3's own USB port
USB_UART_VIDS = {0x1A86, 0x10C4, 0x0403}   # WCH (CH343/CH340), Silicon Labs, FTDI
UART_BAUD = 921600


class Transport:
    description = "?"
    kind = "?"

    async def send(self, line: str) -> None:
        raise NotImplementedError

    async def readline(self) -> str:
        """Next line from the console; raises ConnectionError when the link is gone."""
        raise NotImplementedError

    async def close(self) -> None:
        pass


# ------------------------------------------------------------------ USB

def _open_serial(port: str):
    import serial
    s = serial.Serial()
    s.port = port
    s.baudrate = UART_BAUD
    s.timeout = 0.1
    s.write_timeout = 2
    # DTR/RTS low: on the USB-serial port they're wired to reset / boot mode
    s.dtr = False
    s.rts = False
    s.open()
    return s


# USB-serial ports that didn't answer a few times are left alone (they're probably some other
# board, and opening them again and again could reset it) until they're unplugged.
_misses: dict[str, int] = {}
MAX_MISSES = 3


def candidate_ports() -> list[str]:
    """Serial ports that could be a console, the ESP32-S3's own USB port first."""
    from serial.tools import list_ports
    native, uart, present = [], [], set()
    for p in list_ports.comports():
        tag = f"{p.device}|{p.hwid}"
        present.add(tag)
        if p.vid == ESPRESSIF_VID:
            native.append(p.device)
        elif p.vid in USB_UART_VIDS and _misses.get(tag, 0) < MAX_MISSES:
            uart.append(p.device)
    for tag in list(_misses):
        if tag not in present:
            del _misses[tag]
    return native + uart


def _note_miss(port: str) -> None:
    from serial.tools import list_ports
    for p in list_ports.comports():
        if p.device == port and p.vid != ESPRESSIF_VID:
            tag = f"{p.device}|{p.hwid}"
            _misses[tag] = _misses.get(tag, 0) + 1


def probe_port(port: str, timeout: float = 2.0) -> bool:
    """Say HELLO and see if a console answers (blocking)."""
    try:
        s = _open_serial(port)
    except Exception as e:
        log.debug("%s: %s", port, e)
        return False
    try:
        s.reset_input_buffer()
        s.write((protocol.hello("probe") + "\n").encode())
        end = time.monotonic() + timeout
        buf = b""
        while time.monotonic() < end:
            buf += s.read(256)
            while b"\n" in buf:
                line, buf = buf.split(b"\n", 1)
                if line.strip().startswith(b"HELLO FaderConsole"):
                    return True
        return False
    except Exception as e:
        log.debug("%s: %s", port, e)
        return False
    finally:
        try:
            s.close()
        except Exception:
            pass


def find_serial_console(preferred: str = "") -> str | None:
    ports = [preferred] if preferred else candidate_ports()
    for port in ports:
        if probe_port(port):
            return port
        if not preferred:
            _note_miss(port)
    return None


class SerialTransport(Transport):
    kind = "usb"

    def __init__(self, port: str) -> None:
        self.port = port
        self.description = f"USB ({port})"
        self._serial = None
        self._queue: asyncio.Queue[str | None] = asyncio.Queue()
        self._writer = ThreadPoolExecutor(1, thread_name_prefix="serial-write")
        self._stop = threading.Event()
        self._loop: asyncio.AbstractEventLoop | None = None

    async def open(self) -> None:
        self._loop = asyncio.get_running_loop()
        self._serial = await self._loop.run_in_executor(self._writer, _open_serial, self.port)
        threading.Thread(target=self._reader, name="serial-read", daemon=True).start()

    def _reader(self) -> None:
        buf = b""
        try:
            while not self._stop.is_set():
                data = self._serial.read(4096)
                if not data:
                    continue
                buf += data
                while b"\n" in buf:
                    line, buf = buf.split(b"\n", 1)
                    text = line.decode("utf-8", "replace").strip()
                    if text:
                        self._loop.call_soon_threadsafe(self._queue.put_nowait, text)
        except Exception as e:
            if not self._stop.is_set():
                log.info("USB link lost: %s", e)
        finally:
            if self._loop and not self._loop.is_closed():
                self._loop.call_soon_threadsafe(self._queue.put_nowait, None)

    async def send(self, line: str) -> None:
        data = (line + "\n").encode("utf-8")
        try:
            await asyncio.get_running_loop().run_in_executor(self._writer, self._serial.write, data)
        except Exception as e:
            raise ConnectionError(f"USB write failed: {e}") from e

    async def readline(self) -> str:
        line = await self._queue.get()
        if line is None:
            raise ConnectionError("USB link closed")
        return line

    async def close(self) -> None:
        self._stop.set()
        if self._serial is not None:
            try:
                self._serial.close()
            except Exception:
                pass
        self._writer.shutdown(wait=False)


# ------------------------------------------------------------------ Bluetooth LE

async def find_ble_console(address: str = "", timeout: float = 6.0):
    from bleak import BleakScanner
    if address:
        return await BleakScanner.find_device_by_address(address, timeout=timeout)

    def match(dev, adv) -> bool:
        name = adv.local_name or dev.name or ""
        uuids = [u.lower() for u in (adv.service_uuids or [])]
        return name == protocol.BLE_NAME or protocol.NUS_SERVICE in uuids

    return await BleakScanner.find_device_by_filter(match, timeout=timeout)


class BleTransport(Transport):
    kind = "ble"

    def __init__(self, device) -> None:
        self.device = device
        self.address = device.address
        self.description = f"Bluetooth ({device.address})"
        self._client = None
        self._queue: asyncio.Queue[str | None] = asyncio.Queue()
        self._buf = b""
        self._chunk = 20
        self._lock = asyncio.Lock()

    async def open(self) -> None:
        from bleak import BleakClient
        loop = asyncio.get_running_loop()
        self._client = BleakClient(
            self.device, disconnected_callback=lambda _c: loop.call_soon_threadsafe(self._queue.put_nowait, None),
            timeout=15)
        await self._client.connect()
        await self._client.start_notify(protocol.NUS_TX, self._on_notify)
        char = self._client.services.get_characteristic(protocol.NUS_RX)
        size = getattr(char, "max_write_without_response_size", 20) if char else 20
        self._chunk = max(20, min(int(size), 509))
        log.info("Bluetooth connected, %d-byte writes", self._chunk)

    def _on_notify(self, _char, data: bytearray) -> None:
        self._buf += bytes(data)
        while b"\n" in self._buf:
            line, self._buf = self._buf.split(b"\n", 1)
            text = line.decode("utf-8", "replace").strip()
            if text:
                self._queue.put_nowait(text)

    async def send(self, line: str) -> None:
        data = (line + "\n").encode("utf-8")
        async with self._lock:
            try:
                for off in range(0, len(data), self._chunk):
                    last = off + self._chunk >= len(data)
                    # long lines (icons): the last piece waits for an ack so we don't flood the console
                    await self._client.write_gatt_char(protocol.NUS_RX, data[off:off + self._chunk],
                                                       response=last and len(data) > self._chunk)
            except Exception as e:
                raise ConnectionError(f"Bluetooth write failed: {e}") from e

    async def readline(self) -> str:
        line = await self._queue.get()
        if line is None:
            raise ConnectionError("Bluetooth disconnected")
        return line

    async def close(self) -> None:
        if self._client is not None:
            try:
                await self._client.disconnect()
            except Exception:
                pass
